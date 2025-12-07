; Stage 1 bootloader - MBR (512 bytes)
; Loads stage 2, then jumps to stage 2 which handles kernel loading
; Supports up to 4MB kernel (loaded in protected mode by stage 2)

[bits 16]
[org 0x7c00]

STAGE2_ADDR equ 0x7e00       ; Stage 2 right after MBR
KERNEL_START_SECTOR equ 5    ; Kernel starts at sector 5
KERNEL_SECTORS equ 8192      ; 4MB kernel = 8192 sectors (4MB / 512)
APPTABLE_SECTOR equ 8197     ; Start sector for app table (5 + 8192)
APPTABLE_SECTORS equ 64      ; 32KB for app table

; Macro for serial output
%macro serial_out 1
    mov al, %1
    mov dx, 0x3f8
    out dx, al
%endmacro

start:
    cli
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov sp, 0x7c00
    sti
    mov [boot_drv], dl
    
    serial_out '1'              ; 1: stage1 started
    
    ; Load stage2 (sectors 2-5, 4 sectors = 2KB)
    mov bx, STAGE2_ADDR
    mov ah, 0x02
    mov al, 4
    mov ch, 0
    mov cl, 2
    mov dh, 0
    mov dl, [boot_drv]
    int 0x13
    jc err
    
    serial_out '2'              ; 2: stage2 loaded

    ; Pass boot drive to stage2 via DL register
    mov dl, [boot_drv]
    
    ; Reset ES and jump to stage 2
    xor ax, ax
    mov es, ax
    jmp 0x0000:STAGE2_ADDR
    
err:
    mov ah, 0x0e
    mov al, 'E'
    int 0x10
    jmp $

boot_drv: db 0

; Disk Address Packet for extended read (used by stage2)
align 4
dap_size:      dw 0x10
dap_sectors:   dw 0
dap_offset:    dw 0
dap_segment:   dw 0
dap_lba_low:   dd 0
dap_lba_high:  dd 0

times 510-($-$$) db 0
dw 0xaa55
