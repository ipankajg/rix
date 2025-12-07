; Kernel entry point - minimal assembly to setup C environment
; This is where the bootloader jumps to

[bits 64]
[extern kernel_main]
[extern usermode_return]
[extern syscall_handler]
[extern syscall_handler_ex]
[extern syscall_should_restore_parent]
[extern syscall_should_force_exit]
[extern syscall_get_parent_context]
[extern syscall_get_exit_code]
[extern loader_should_override_iret]
[extern loader_get_iret_override]
[extern loader_get_override_cr3]
[extern loader_get_override_tss_rsp0]
[extern update_tss_rsp0]
[extern process_is_background]
[extern process_exit_background]
[extern process_get_current_cr3]
[global _start]
[global serial_char]
[global gdt_load]
[global syscall_entry]
[global tss_load]
[extern kernel_cr3]

section .text

_start:
    ; Debug disabled: Output '8' to serial - entered kernel
    ; mov dx, 0x3f8
    ; mov al, '8'
    ; out dx, al
    
    ; Clear direction flag
    cld
    
    ; Setup stack FIRST (before any calls)
    mov rsp, 0x90000
    
    ; Setup basic IDT for exception handling
    call setup_idt
    
    ; Enable SSE/SSE2 support for user code compiled by modern compilers
    ; - Clear CR0.EM (bit 2) to enable FPU/SIMD instructions
    ; - Set  CR0.MP (bit 1) to monitor FPU WAIT instructions
    ; - Set  CR4.OSFXSR (bit 9) to enable FXSAVE/FXRSTOR and SSE support
    ; - Set  CR4.OSXMMEXCPT (bit 10) to enable unmasked SSE exceptions
    mov rax, cr0
    and rax, ~(1 << 2)        ; CR0.EM = 0
    or  rax,  (1 << 1)        ; CR0.MP = 1
    mov cr0, rax
    mov rax, cr4
    or  rax,  (1 << 9) | (1 << 10)   ; CR4.OSFXSR=1, CR4.OSXMMEXCPT=1
    mov cr4, rax
    
    ; Clear BSS section
    extern __bss_start
    extern __bss_end
    mov rdi, __bss_start
    mov rcx, __bss_end
    sub rcx, rdi
    xor al, al
    rep stosb
    
    ; Call Rust kernel main
    call kernel_main
    
    ; If kernel returns, halt
.halt:
    cli
    hlt
    jmp .halt

; Output character to serial port (callable from C)
; void serial_char(char c)
serial_char:
    mov dx, 0x3f8
    mov al, dil
    out dx, al
    ret

; Load GDT
; void gdt_load(uint64_t gdt_ptr_addr)
gdt_load:
    lgdt [rdi]          ; Load GDT from pointer
    
    ; Reload segment registers
    mov ax, 0x10        ; Kernel data segment
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    
    ; Do a far jump to reload CS
    push 0x08           ; Kernel code segment
    lea rax, [rel .reload_cs]
    push rax
    retfq
.reload_cs:
    ret

; Load TSS
; void tss_load(uint16_t tss_selector)
tss_load:
    mov ax, di          ; Load TSS selector into AX
    ltr ax              ; Load TSS register
    ret

; Syscall entry point (INT 0x80)
; Arguments: rax=syscall number, rdi=arg1, rsi=arg2, rdx=arg3
; Return value in rax
syscall_entry:
    ; Debug disabled: print 'S' to serial on syscall entry
    ; push rax
    ; push rdx
    ; mov dx, 0x3f8
    ; mov al, 'S'
    ; out dx, al
    ; pop rdx
    ; pop rax
    
    ; Save syscall number on stack first (we'll need it after the handler call)
    push rax              ; Save syscall number
    
    ; Save user context registers
    push rbx
    push rcx
    push rdx
    push rsi
    push rdi
    push rbp
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    
    ; Stack layout now (offsets from RSP):
    ; [RSP + 0]   = r15
    ; [RSP + 8]   = r14
    ; ...
    ; [RSP + 112] = syscall_num (rax)
    ; [RSP + 120] = user RIP (IRET frame)
    ; [RSP + 128] = user CS
    ; [RSP + 136] = user RFLAGS
    ; [RSP + 144] = user RSP
    ; [RSP + 152] = user SS
    
    ; Save IRET frame info to global variables for Rust to read
    mov rax, [rsp + 120]    ; user RIP
    mov [rel saved_user_rip], rax
    mov rax, [rsp + 144]    ; user RSP
    mov [rel saved_user_rsp], rax
    mov rax, [rsp + 136]    ; user RFLAGS
    mov [rel saved_user_rflags], rax
    
    ; Set up call to syscall_handler (4 args only):
    ; rdi = syscall_num, rsi = arg1, rdx = arg2, rcx = arg3
    mov rdi, [rsp + 112]    ; syscall_num
    mov rsi, [rsp + 72]     ; arg1 (saved rdi)
    mov rdx, [rsp + 80]     ; arg2 (saved rsi)
    mov rcx, [rsp + 88]     ; arg3 (saved rdx)
    
    ; Call C syscall handler
    call syscall_handler
    
    ; Debug disabled: print 'H' to serial after handler
    ; push rax
    ; push rdx
    ; mov dx, 0x3f8
    ; mov al, 'H'
    ; out dx, al
    ; pop rdx
    ; pop rax
    
    ; Check if this is SYS_EXIT (0) - syscall number is at [rsp + 14*8]
    ; Stack layout: r15, r14, r13, r12, r11, r10, r9, r8, rbp, rdi, rsi, rdx, rcx, rbx, syscall_num
    cmp qword [rsp + 14*8], 0    ; Check saved syscall number
    je .exit_to_kernel
    
    ; Check if we should force exit (e.g., kill self)
    push rax
    call syscall_should_force_exit
    test al, al
    pop rax
    jnz .exit_to_kernel
    
    ; Check if we need to override IRET frame (for returning to parent after nested exec)
    push rax
    call loader_should_override_iret
    test al, al
    pop rax
    jnz .override_iret
    
    ; Restore the current process's CR3 before returning to userspace
    ; This is necessary because some syscalls (like kill) may have switched
    ; to kernel page tables during execution
    push rax
    call process_get_current_cr3
    test rax, rax
    jz .skip_cr3_restore
    mov cr3, rax
.skip_cr3_restore:
    pop rax
    
    ; Restore user context
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rbp
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rbx
    
    ; Pop the saved syscall number (discard it)
    add rsp, 8
    
    ; Return to user mode
    iretq

.override_iret:
    ; We need to return to parent with modified IRET frame and CR3
    ; Save syscall return value FIRST before any debug output
    mov [rel iret_override_rax], rax
    
    ; Debug disabled: print 'O' to serial for IRET override
    ; push rdx
    ; mov dx, 0x3f8
    ; mov al, 'O'
    ; out dx, al
    ; pop rdx
    
    ; Get override values into static storage
    lea rdi, [rel iret_override_rip]
    lea rsi, [rel iret_override_rsp]
    lea rdx, [rel iret_override_rflags]
    call loader_get_iret_override
    
    ; Get the CR3 to restore for parent process
    call loader_get_override_cr3
    mov [rel iret_override_cr3], rax
    
    ; Get and restore TSS.RSP0 for parent process
    ; This is critical - without it, the next syscall/interrupt from the
    ; parent will use the child's (destroyed) kernel stack!
    call loader_get_override_tss_rsp0
    test rax, rax
    jz .skip_tss_restore
    mov rdi, rax
    call update_tss_rsp0
.skip_tss_restore:
    
    ; Restore syscall return value
    mov rax, [rel iret_override_rax]
    
    ; Restore all user context registers
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rbp
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rbx
    
    ; Pop syscall number
    add rsp, 8
    
    ; Now RSP points to IRET frame: [RIP, CS, RFLAGS, RSP, SS]
    ; Save rax, then use it to modify IRET frame
    push rax
    
    ; Modify IRET frame with override values
    mov rax, [rel iret_override_rip]
    mov [rsp + 8], rax           ; RIP is at rsp+8 because we pushed rax
    mov rax, [rel iret_override_rflags]
    mov [rsp + 24], rax          ; RFLAGS is at rsp+24
    mov rax, [rel iret_override_rsp]
    mov [rsp + 32], rax          ; RSP is at rsp+32
    
    ; Switch CR3 to parent's page tables before iretq
    mov rax, [rel iret_override_cr3]
    test rax, rax
    jz .no_cr3_switch
    mov cr3, rax
.no_cr3_switch:
    
    ; Restore rax
    pop rax
    
    ; Debug disabled: print 'X' to serial
    ; push rdx
    ; push rax
    ; mov dx, 0x3f8
    ; mov al, 'X'
    ; out dx, al
    ; pop rax
    ; pop rdx
    
    ; Return to parent usermode app with modified IRET frame
    iretq

.exit_to_kernel:
    ; Debug disabled: print 'E' to serial for exit path
    ; push rax
    ; push rdx
    ; mov dx, 0x3f8
    ; mov al, 'E'
    ; out dx, al
    ; pop rdx
    ; pop rax
    
    ; Return to kernel mode
    ; Reload kernel segments
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    
    ; Use a safe kernel stack (main kernel stack, not process-specific)
    mov rsp, 0x90000
    
    ; Check if this is a background process (parent == 0)
    ; Background processes don't have saved contexts to return to
    call process_is_background
    test al, al
    jnz .background_exit
    
    ; Foreground process exit - go through usermode_return
    ; Switch to the saved kernel stack for this process
    mov rax, [rel kernel_stack_save]
    mov rsp, rax
    
    ; Enable interrupts
    sti

    ; Tail transfer: jump to usermode_return.
    ; It will restore saved context and 'ret' to the original C continuation.
    jmp usermode_return

.background_exit:
    ; Background process exit - clean up and let scheduler run
    ; IMPORTANT: Use a separate stack (0x70000) for background exit handling
    ; to avoid corrupting the saved kernel frames at 0x90000 area
    mov rsp, 0x70000
    
    ; Get the exit code
    call syscall_get_exit_code
    movsx rdi, eax              ; exit code as first argument (sign-extend)
    
    ; Call process_exit_background which will clean up and halt
    ; This function does not return
    call process_exit_background
    
    ; Should never reach here, but just in case
    cli
    hlt
    jmp $

; Setup IDT with exception handlers
setup_idt:
    ; Clear IDT area
    mov rdi, idt
    mov rcx, 4096
    xor al, al
    rep stosb
    
    ; Setup handlers for common exceptions
    mov rdi, idt
    mov rsi, exc_handler_0    ; Division error
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_1    ; Debug
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_2    ; NMI
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_3    ; Breakpoint
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_4    ; Overflow
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_5    ; Bound range
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_6    ; Invalid opcode
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_7    ; Device not available
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_8    ; Double fault
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_9    ; Coprocessor Segment Overrun
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_10   ; Invalid TSS
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_11   ; Segment Not Present
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_12   ; Stack-Segment Fault
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_13   ; General protection fault
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_14   ; Page fault
    call set_idt_entry
    
    add rdi, 16               ; Skip 15 (reserved)
    
    add rdi, 16
    mov rsi, exc_handler_16   ; x87 FPU Error
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_17   ; Alignment Check
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_18   ; Machine Check
    call set_idt_entry
    
    add rdi, 16
    mov rsi, exc_handler_19   ; SIMD Floating-Point Exception
    call set_idt_entry
    
    ; Setup INT 0x80 for syscalls (at index 128)
    mov rdi, idt
    add rdi, 128 * 16         ; 128 entries * 16 bytes each
    mov rsi, syscall_entry
    mov byte [rdi+5], 0xEE    ; type = interrupt gate, present, DPL=3 (user can call)
    call set_idt_entry_core
    
    ; Setup timer IRQ handler (IRQ 0 = INT 0x20)
    mov rdi, idt
    add rdi, 0x20 * 16        ; INT 0x20 (IRQ 0 remapped)
    mov rsi, timer_irq_handler
    call set_idt_entry
    
    ; Setup keyboard IRQ handler (IRQ 1 = INT 0x21)
    mov rdi, idt
    add rdi, 0x21 * 16        ; INT 0x21 (IRQ 1 remapped)
    mov rsi, keyboard_irq_handler
    call set_idt_entry
    
    ; Load IDT
    lidt [rel idt_ptr]
    ret

; Set IDT entry: rdi = entry address, rsi = handler address
set_idt_entry:
    mov rax, rsi
    mov word [rdi], ax        ; offset low
    mov word [rdi+2], 0x08    ; code segment
    mov byte [rdi+4], 0       ; IST = 0
    mov byte [rdi+5], 0x8E    ; type = interrupt gate, present, DPL=0
    shr rax, 16
    mov word [rdi+6], ax      ; offset mid
    shr rax, 16
    mov dword [rdi+8], eax    ; offset high
    mov dword [rdi+12], 0     ; reserved
    ret

; Set IDT entry core (for custom access byte)
; rdi = entry address, rsi = handler address, [rdi+5] already set
set_idt_entry_core:
    mov rax, rsi
    mov word [rdi], ax        ; offset low
    mov word [rdi+2], 0x08    ; code segment
    mov byte [rdi+4], 0       ; IST = 0
    ; access byte already set by caller
    shr rax, 16
    mov word [rdi+6], ax      ; offset mid
    shr rax, 16
    mov dword [rdi+8], eax    ; offset high
    mov dword [rdi+12], 0     ; reserved
    ret

; Timer IRQ handler (INT 0x20) - Preemptive multitasking
; This is called 100 times per second by the PIT
global timer_irq_handler
extern timer_tick
extern scheduler_check
extern scheduler_switch
extern process_current_pid
extern process_get_kernel_stack_top
extern process_get_kernel_rsp
extern process_save_kernel_rsp
extern process_get_cr3
extern update_tss_rsp0

; =============================================================================
; SIMPLIFIED TIMER HANDLER - Uniform context switching
; =============================================================================
; When timer fires, CPU has already:
; - Switched to kernel stack (RSP0 from TSS) if coming from ring 3
; - Pushed SS, RSP, RFLAGS, CS, RIP onto the stack
;
; We save all registers on the current kernel stack, then save that RSP.
; To switch processes, we load another process's saved RSP and restore.
; IRET returns to wherever that process was - user mode OR kernel mode.
; =============================================================================

timer_irq_handler:
    ; Save all general-purpose registers
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    
    ; Save segment registers
    mov ax, ds
    push rax
    mov ax, es
    push rax
    
    ; Set kernel data segments
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    
    ; Stack layout now (from RSP):
    ; [RSP+0]   = ES
    ; [RSP+8]   = DS
    ; [RSP+16]  = R15
    ; ...
    ; [RSP+128] = RAX
    ; [RSP+136] = RIP (IRET frame)
    ; [RSP+144] = CS
    ; [RSP+152] = RFLAGS
    ; [RSP+160] = RSP (user/interrupted)
    ; [RSP+168] = SS
    
    ; Increment timer tick
    call timer_tick
    
    ; Wake up sleeping processes and check if switch needed
    call scheduler_check
    mov r15b, al              ; Save switch-needed flag
    
    ; Get current process PID
    call process_current_pid
    mov r12, rax              ; r12 = current PID
    
    ; Save current RSP to current process (if pid != 0)
    test r12, r12
    jz .timer_check_do_switch
    
    mov rdi, r12
    mov rsi, rsp
    call process_save_kernel_rsp
    
.timer_check_do_switch:
    ; Check if context switch is needed
    test r15b, r15b
    jz .timer_no_switch
    
    ; Get next process to run
    call scheduler_switch
    mov r13, rax              ; r13 = next PID
    
    ; If same process or kernel (0), no switch needed
    test r13, r13
    jz .timer_no_switch
    cmp r13, r12
    je .timer_no_switch
    
    ; === CONTEXT SWITCH ===
    ; Send EOI before switching (important!)
    mov al, 0x20
    out 0x20, al
    
    ; Update TSS.RSP0 to next process's kernel stack top
    mov rdi, r13
    call process_get_kernel_stack_top
    mov rdi, rax
    call update_tss_rsp0
    
    ; Load next process's saved kernel RSP
    mov rdi, r13
    call process_get_kernel_rsp
    mov rsp, rax
    
    ; Switch CR3 to next process's page tables
    mov rdi, r13
    call process_get_cr3
    test rax, rax
    jz .skip_cr3_switch
    mov cr3, rax
.skip_cr3_switch:
    
    ; Restore and return (EOI already sent)
    jmp timer_restore_and_iret

.timer_no_switch:
    ; Send EOI to PIC
    mov al, 0x20
    out 0x20, al

; Common timer exit - restore all registers and iretq
timer_restore_and_iret:
    ; Restore segment registers
    pop rax
    mov es, ax
    pop rax
    mov ds, ax
    
    ; Restore general-purpose registers
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    
    ; Return to the next process (user mode OR kernel mode)
    iretq

; Keyboard IRQ handler (INT 0x21)
; This is called when keyboard generates an interrupt
global keyboard_irq_handler
extern keyboard_irq_callback
extern keyboard_ctrl_c_pending
extern keyboard_kill_foreground
keyboard_irq_handler:
    push rax
    push rcx
    push rdx
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    
    ; Read scancode from keyboard port
    in al, 0x60
    movzx rdi, al             ; Pass scancode as first argument
    
    ; Call C callback function
    call keyboard_irq_callback
    
    ; Send EOI to PIC (must do this before potentially switching away)
    mov al, 0x20
    out 0x20, al
    
    ; Check if Ctrl+C kill is pending
    call keyboard_ctrl_c_pending
    test al, al
    jz .no_kill
    
    ; Ctrl+C kill is pending - kill the foreground process
    call keyboard_kill_foreground
    test al, al
    jz .no_kill                ; If kill failed, continue normally
    
    ; Process was killed successfully
    ; Print ^C to serial for debugging
    mov dx, 0x3f8
    mov al, '^'
    out dx, al
    mov al, 'C'
    out dx, al
    mov al, 10
    out dx, al
    
    ; Discard the pushed registers and IRQ frame
    ; We're going to switch stacks and jump to usermode_return
    add rsp, 72               ; Pop 9 registers we pushed
    
    ; The IRQ frame might be from kernel mode (if we interrupted idle loop)
    ; or user mode. Either way, we discard it since we're switching contexts.
    ; Check if it was user mode (5 entries) or kernel mode (3 entries)
    mov rax, [rsp + 8]        ; Get CS from frame
    and rax, 3
    cmp rax, 3
    je .was_usermode_ctrlc
    
    ; Was kernel mode - only 3 entries in frame (RIP, CS, RFLAGS)
    add rsp, 24               ; Discard 3-entry frame
    jmp .do_kill_return
    
.was_usermode_ctrlc:
    ; Was user mode - 5 entries in frame (RIP, CS, RFLAGS, RSP, SS)
    add rsp, 40               ; Discard 5-entry frame
    
.do_kill_return:
    ; Reload kernel segments
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    
    ; Switch to saved kernel stack (same as exception handlers)
    mov rax, [rel kernel_stack_save]
    mov rsp, rax
    
    ; Enable interrupts
    sti
    
    ; Jump to usermode_return to clean up and return to parent shell
    ; This is the same path used by exception handlers
    jmp usermode_return
    
.no_kill:
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rax
    iretq

; =============================================================================
; Exception handlers - check if from user mode and handle gracefully
; =============================================================================

; Print a hex nibble (value 0-15 in AL)
; Clobbers: AL
print_hex_nibble:
    and al, 0x0F
    cmp al, 10
    jl .is_digit
    add al, 'A' - 10
    jmp .do_out
.is_digit:
    add al, '0'
.do_out:
    mov dx, 0x3f8
    out dx, al
    ret

; Print 64-bit hex value in RAX
; Clobbers: RAX, RCX, RDX
print_hex64:
    mov rcx, 16
.loop:
    rol rax, 4
    push rax
    call print_hex_nibble
    pop rax
    dec rcx
    jnz .loop
    ret

; Common exception handler that checks privilege level
; BL register contains exception identifier character
exc_handle_common:
    ; Stack at this point (without error code):
    ; [rsp+0]  = RIP
    ; [rsp+8]  = CS
    ; [rsp+16] = RFLAGS
    ; [rsp+24] = RSP (if privilege change)
    ; [rsp+32] = SS  (if privilege change)
    
    ; Check if exception came from user mode (CS & 3 == 3)
    mov rax, [rsp+8]    ; Get CS from stack
    and rax, 3          ; Check privilege level (bits 0-1)
    cmp rax, 3          ; Is it ring 3 (user mode)?
    je .from_usermode
    
    ; Exception from kernel mode - halt system
    jmp exc_halt
    
.from_usermode:
    ; Exception from user mode - terminate program and return to kernel
    ; Print newline
    mov al, 10
    mov dx, 0x3f8
    out dx, al
    
    ; Discard exception frame and return to kernel like SYS_EXIT does
    ; Reload kernel segments
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    
    ; Switch to kernel stack
    mov rax, [rel kernel_stack_save]
    mov rsp, rax
    
    ; Enable interrupts for shell
    sti
    
    ; Jump to usermode_return to clean up and return
    jmp usermode_return

; Helper for exception handlers - outputs '!' + identifier + '@' + RIP
; BL = identifier character
exc_output_and_handle:
    mov dx, 0x3f8
    mov al, '!'
    out dx, al
    mov al, bl          ; Output identifier from BL
    out dx, al
    mov al, '@'
    out dx, al
    ; RIP is at [rsp+0] for exceptions without error code
    mov rax, [rsp]      ; Get RIP
    call print_hex64
    jmp exc_handle_common

; Exception handlers without error codes
exc_handler_0:
    mov bl, '0'
    jmp exc_output_and_handle

exc_handler_1:
    mov bl, '1'
    jmp exc_output_and_handle

exc_handler_2:
    mov bl, '2'
    jmp exc_output_and_handle

exc_handler_3:
    mov bl, '3'
    jmp exc_output_and_handle

exc_handler_4:
    mov bl, '4'
    jmp exc_output_and_handle

exc_handler_5:
    mov bl, '5'
    jmp exc_output_and_handle

exc_handler_6:
    mov bl, '6'
    jmp exc_output_and_handle

exc_handler_7:
    mov bl, '7'
    jmp exc_output_and_handle

exc_handler_9:
    mov bl, '9'
    jmp exc_output_and_handle

; Helper for 2-char exception codes: outputs !XY and jumps to common handler
; BL = first char, BH = second char
exc_output_2char:
    mov dx, 0x3f8
    mov al, '!'
    out dx, al
    mov al, bl
    out dx, al
    mov al, bh
    out dx, al
    jmp exc_handle_common

exc_handler_16:
    mov bx, 'PF'        ; FP for FPU (stored as 'P','F' in little endian = 'FP')
    xchg bl, bh         ; Swap to get 'F','P'
    jmp exc_output_2char

exc_handler_18:
    mov bl, 'M'
    mov bh, 'C'         ; MC for Machine Check
    jmp exc_output_2char

exc_handler_19:
    mov bl, 'X'
    mov bh, 'M'         ; XM for SIMD
    jmp exc_output_2char

; Exception handlers with error codes
; These need to pop the error code before handling
exc_handler_8:
    add rsp, 8          ; Pop error code
    mov bl, '8'
    jmp exc_output_and_handle

exc_handler_10:
    add rsp, 8          ; Pop error code
    mov bl, 'A'
    jmp exc_output_and_handle

exc_handler_11:
    add rsp, 8          ; Pop error code
    mov bl, 'B'
    jmp exc_output_and_handle

exc_handler_12:
    add rsp, 8          ; Pop error code
    mov bl, 'C'
    jmp exc_output_and_handle

exc_handler_13:
    add rsp, 8          ; Pop error code
    mov bl, 'G'
    mov bh, 'P'         ; GP for General Protection
    jmp exc_output_2char

exc_handler_14:
    ; Page fault - output !PF + error code nibble + @ + CR2 address
    mov dx, 0x3f8
    mov al, '!'
    out dx, al
    mov al, 'P'
    out dx, al
    mov al, 'F'
    out dx, al
    ; Print low nibble of error code
    mov al, byte [rsp]
    call print_hex_nibble
    ; Print CR2 (faulting address)
    mov al, '@'
    mov dx, 0x3f8
    out dx, al
    mov rax, cr2
    call print_hex64
    add rsp, 8          ; Pop error code
    jmp exc_handle_common

exc_handler_17:
    add rsp, 8          ; Pop error code
    mov bl, 'A'
    mov bh, 'C'         ; AC for Alignment Check
    jmp exc_output_2char

exc_halt:
    mov al, 10   ; newline
    mov dx, 0x3f8
    out dx, al
    cli
    hlt
    jmp exc_halt

section .data
align 16
idt:
    times 256 dq 0, 0   ; 256 entries, 16 bytes each

idt_ptr:
    dw 4095             ; limit
    dq idt              ; base

; Storage for kernel stack pointer during user mode execution
global kernel_stack_save
kernel_stack_save:
    dq 0

; Storage for user IRET frame info (for Rust to read)
global saved_user_rip
saved_user_rip:
    dq 0

global saved_user_rsp
saved_user_rsp:
    dq 0

global saved_user_rflags
saved_user_rflags:
    dq 0

; Temporary storage for IRET override values
iret_override_rax:
    dq 0

iret_override_rip:
    dq 0

iret_override_rsp:
    dq 0

iret_override_rflags:
    dq 0

iret_override_cr3:
    dq 0
