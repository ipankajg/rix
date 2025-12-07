; Stage 2 bootloader - switches to 64-bit long mode
; Loaded at 0x7e00 by stage 1
; Loads up to 4MB kernel using protected mode disk I/O

[bits 16]
[org 0x7e00]

KERNEL_ADDR equ 0x100000     ; Kernel final address (1MB)
KERNEL_START_SECTOR equ 5    ; Kernel starts at sector 5
KERNEL_SECTORS equ 8192      ; 4MB kernel = 8192 sectors (4MB / 512)
APPTABLE_ADDR equ 0x500000   ; App table final at 5MB
APPTABLE_SECTOR equ 8197     ; Start sector for app table (5 + 8192)
APPTABLE_SECTORS equ 32768   ; 16MB for app table (32768 sectors)
APPTABLE_SIZE equ 0x1000000  ; 16MB

; Macro for serial output
%macro serial_out 1
    mov al, %1
    mov dx, 0x3f8
    out dx, al
%endmacro

stage2_start:
    ; CRITICAL: Save boot drive FIRST before any serial output (which clobbers DX)
    mov byte [boot_drive], dl
    
    serial_out '3'              ; 3: stage2 started
    
    ; Reset segments first
    xor ax, ax
    mov ds, ax
    mov es, ax
    
    ; App table will be loaded via ATA PIO in protected mode (too large for BIOS)
    serial_out '4'              ; 4: ready to enter protected mode
    
    ; Check long mode support
    mov eax, 0x80000000
    cpuid
    cmp eax, 0x80000001
    jb no_long
    mov eax, 0x80000001
    cpuid
    test edx, (1<<29)
    jz no_long
    
    serial_out '5'              ; 5: long mode check passed
    
    xor ax, ax
    mov es, ax
    
    ; Enable A20 via fast A20 gate
    in al, 0x92
    or al, 2
    out 0x92, al
    
    ; Disable interrupts and load 32-bit GDT
    cli
    lgdt [gdt32_ptr]
    
    ; Enter protected mode
    mov eax, cr0
    or eax, 1
    mov cr0, eax
    
    ; Far jump to 32-bit protected mode code
    jmp 0x08:pm32

no_long:
    mov ax, 0xb800
    mov es, ax
    mov word [es:4], 0x0c21   ; '!' red - no long mode
.halt:
    hlt
    jmp .halt

; Boot drive storage
boot_drive: db 0

;============================================================
; 32-bit protected mode
;============================================================
[bits 32]
pm32:
    ; Setup 32-bit segments
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov esp, 0x90000
    
    serial_out 'P'              ; P: protected mode
    
    ; Load kernel directly to 1MB using ATA PIO
    ; This allows loading up to 4MB since we're in protected mode
    mov edi, KERNEL_ADDR        ; Destination: 1MB
    mov eax, KERNEL_START_SECTOR ; Starting LBA sector
    mov ecx, KERNEL_SECTORS     ; Number of sectors to read
    call ata_read_sectors
    
    serial_out '6'              ; 6: kernel loaded via ATA PIO
    
    ; Load app table directly to 5MB using ATA PIO (16MB max)
    mov edi, APPTABLE_ADDR      ; Destination: 5MB
    mov eax, APPTABLE_SECTOR    ; Starting LBA sector
    mov ecx, APPTABLE_SECTORS   ; Number of sectors to read
    call ata_read_sectors
    
    serial_out '7'              ; 7: app table loaded to final address
    
    ; Setup page tables at 0x70000
    ; Clear 16KB for page tables
    mov edi, 0x70000
    xor eax, eax
    mov ecx, 0x4000
    rep stosd
    serial_out 'A'              ; A: page tables cleared
    
    ; PML4[0] -> PDPT at 0x71000 (present + writable)
    mov dword [0x70000], 0x71003
    ; PDPT[0] -> PD at 0x72000 (present + writable)
    mov dword [0x71000], 0x72003
    ; PD entries - 2MB pages (present + writable + page size bit)
    ; Map 0-24MB for kernel (1MB) and app table (5MB + 16MB = 21MB)
    mov dword [0x72000], 0x000083      ; 0-2MB
    mov dword [0x72008], 0x200083      ; 2-4MB
    mov dword [0x72010], 0x400083      ; 4-6MB
    mov dword [0x72018], 0x600083      ; 6-8MB
    mov dword [0x72020], 0x800083      ; 8-10MB
    mov dword [0x72028], 0xA00083      ; 10-12MB
    mov dword [0x72030], 0xC00083      ; 12-14MB
    mov dword [0x72038], 0xE00083      ; 14-16MB
    mov dword [0x72040], 0x1000083     ; 16-18MB
    mov dword [0x72048], 0x1200083     ; 18-20MB
    mov dword [0x72050], 0x1400083     ; 20-22MB
    mov dword [0x72058], 0x1600083     ; 22-24MB
    serial_out 'B'              ; B: page table setup done
    
    ; Enable PAE in CR4
    mov eax, cr4
    or eax, (1 << 5)
    mov cr4, eax
    
    ; Load PML4 address into CR3
    mov eax, 0x70000
    mov cr3, eax
    
    ; Enable long mode via EFER MSR
    mov ecx, 0xC0000080
    rdmsr
    or eax, (1 << 8)
    wrmsr
    
    ; Enable paging (this activates long mode)
    mov eax, cr0
    or eax, (1 << 31)
    mov cr0, eax
    
    ; Load 64-bit GDT
    lgdt [gdt64_ptr]
    
    serial_out 'C'              ; C: jump to 64-bit long mode
    ; Jump to 64-bit code
    jmp 0x08:lm64

;============================================================
; ATA PIO disk read routine (32-bit protected mode)
; Input: EAX = starting LBA sector
;        ECX = number of sectors to read
;        EDI = destination address
;============================================================
ata_read_sectors:
    push ebx
    push edx
    push esi
    
    mov esi, eax                ; Save starting LBA
    mov ebx, ecx                ; Save sector count
    
.read_loop:
    cmp ebx, 0
    je .done
    
    ; Calculate sectors to read this iteration (max 256 at a time)
    mov ecx, ebx
    cmp ecx, 256
    jbe .count_ok
    mov ecx, 256
.count_ok:
    sub ebx, ecx                ; Remaining sectors
    push ecx                    ; Save count for this batch
    
    ; Wait for drive ready
    call ata_wait_ready
    
    ; Send read command using LBA28
    mov dx, 0x1F6               ; Drive/Head register
    mov eax, esi
    shr eax, 24
    and al, 0x0F                ; LBA bits 24-27
    or al, 0xE0                 ; LBA mode, drive 0
    out dx, al
    
    mov dx, 0x1F2               ; Sector count register
    mov eax, [esp]              ; Get sector count from stack
    out dx, al
    
    mov dx, 0x1F3               ; LBA low (bits 0-7)
    mov eax, esi
    out dx, al
    
    mov dx, 0x1F4               ; LBA mid (bits 8-15)
    mov eax, esi
    shr eax, 8
    out dx, al
    
    mov dx, 0x1F5               ; LBA high (bits 16-23)
    mov eax, esi
    shr eax, 16
    out dx, al
    
    mov dx, 0x1F7               ; Command register
    mov al, 0x20                ; READ SECTORS command
    out dx, al
    
    ; Read sectors
    pop ecx                     ; Restore sector count for this batch
    add esi, ecx                ; Advance LBA for next batch
    
.read_sector_loop:
    push ecx
    
    ; Wait for data ready
    call ata_wait_data
    
    ; Read 256 words (512 bytes) from data port
    mov dx, 0x1F0
    mov ecx, 256
    rep insw
    
    ; Small delay between sectors
    mov ecx, 4
.delay:
    in al, 0x80
    loop .delay
    
    pop ecx
    loop .read_sector_loop
    
    jmp .read_loop
    
.done:
    pop esi
    pop edx
    pop ebx
    ret

;============================================================
; Wait for ATA drive to be ready (BSY=0, DRDY=1)
;============================================================
ata_wait_ready:
    push eax
    push edx
    mov dx, 0x1F7               ; Status register
.wait:
    in al, dx
    test al, 0x80               ; BSY bit
    jnz .wait
    test al, 0x40               ; DRDY bit
    jz .wait
    pop edx
    pop eax
    ret

;============================================================
; Wait for ATA data to be ready (DRQ=1)
;============================================================
ata_wait_data:
    push eax
    push edx
    mov dx, 0x1F7               ; Status register
.wait:
    in al, dx
    test al, 0x80               ; BSY bit - must be clear
    jnz .wait
    test al, 0x08               ; DRQ bit - must be set
    jz .wait
    pop edx
    pop eax
    ret

;============================================================
; 64-bit long mode
;============================================================
[bits 64]
lm64:
    ; Setup 64-bit segments
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov rsp, 0x90000
    
    serial_out 'D'              ; D: entered long mode
    
    ; Jump to kernel at 1MB
    mov rax, KERNEL_ADDR
    jmp rax
    
    ; Should never reach here
.halt:
    hlt
    jmp .halt

;============================================================
; GDT for 32-bit protected mode
;============================================================
align 16
gdt32:
    dq 0                        ; Null descriptor
    dq 0x00CF9A000000FFFF       ; 32-bit code: base=0, limit=4GB, exec/read
    dq 0x00CF92000000FFFF       ; 32-bit data: base=0, limit=4GB, read/write
gdt32_end:

gdt32_ptr:
    dw gdt32_end - gdt32 - 1    ; GDT size - 1
    dd gdt32                    ; GDT address

;============================================================
; GDT for 64-bit long mode
;============================================================
align 16
gdt64:
    dq 0                        ; Null descriptor
    dq 0x00209A0000000000       ; 64-bit code: long mode
    dq 0x0000920000000000       ; 64-bit data
gdt64_end:

gdt64_ptr:
    dw gdt64_end - gdt64 - 1    ; GDT size - 1
    dd gdt64                    ; GDT address (32-bit, gets extended when in long mode)

; Pad to exactly 2KB (4 sectors)
times 2048-($-$$) db 0
