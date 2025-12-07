// User mode support
#![allow(static_mut_refs)]
use crate::io::{log, log_dec};
use crate::paging;
use crate::syscall;

#[allow(dead_code)]
const USER_CODE_SELECTOR: u64 = 0x18;
#[allow(dead_code)]
const USER_DATA_SELECTOR: u64 = 0x20;

pub const USER_SPACE_START: usize = 0x800000; // User code loads at 8MB (above kernel data)
                                              // User stack at 8MB + 1MB - 8 (within user space)
                                              // Subtract 8 to simulate "after a CALL" alignment (16-byte aligned + 8)
                                              // This ensures that function prologues can use SSE aligned instructions
pub const USER_STACK_TOP: usize = 0x8F0000 - 8;

// Saved state for returning from usermode
// Support up to MAX_NESTING_DEPTH nested usermode calls
const MAX_NESTING_DEPTH: usize = 4;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SavedContext {
    rbp: u64,
    rbx: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    tss_rsp0: u64,
}

static mut SAVED_CONTEXTS: [SavedContext; MAX_NESTING_DEPTH] = [SavedContext {
    rbp: 0,
    rbx: 0,
    r12: 0,
    r13: 0,
    r14: 0,
    r15: 0,
    tss_rsp0: 0,
}; MAX_NESTING_DEPTH];
static mut NESTING_DEPTH: usize = 0;

/// Push current context onto the stack (called before going to usermode)
#[no_mangle]
pub extern "C" fn push_saved_context(
    rbp: u64,
    rbx: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    tss_rsp0: u64,
) {
    unsafe {
        log("[CTX] push_saved_context: depth ");
        log_dec(NESTING_DEPTH);
        log(" -> ");
        log_dec(NESTING_DEPTH + 1);
        log("\r\n");
        if NESTING_DEPTH < MAX_NESTING_DEPTH {
            SAVED_CONTEXTS[NESTING_DEPTH] = SavedContext {
                rbp,
                rbx,
                r12,
                r13,
                r14,
                r15,
                tss_rsp0,
            };
            NESTING_DEPTH += 1;
        } else {
            log("[CTX] ERROR: max nesting depth exceeded!\r\n");
        }
    }
}

/// Pop context from the stack (called when returning from usermode)
/// Returns (rbp, rbx, r12, r13, r14, r15, tss_rsp0) packed in order
#[no_mangle]
pub extern "C" fn pop_saved_context() -> *const SavedContext {
    unsafe {
        log("[CTX] pop_saved_context: depth ");
        log_dec(NESTING_DEPTH);
        log(" -> ");
        if NESTING_DEPTH > 0 {
            NESTING_DEPTH -= 1;
            log_dec(NESTING_DEPTH);
            log("\r\n");
            &SAVED_CONTEXTS[NESTING_DEPTH] as *const SavedContext
        } else {
            log("0 (ERROR: underflow!)\r\n");
            core::ptr::null()
        }
    }
}

static mut EXIT_CODE_TEMP: i32 = 0;

// External symbol defined in entry.asm
#[allow(improper_ctypes)]
extern "C" {
    #[allow(dead_code)]
    static mut kernel_stack_save: u64;
}

// Expose kernel CR3 so assembly can restore it after usermode returns
#[no_mangle]
pub static mut kernel_cr3: u64 = 0;

// Current process CR3 for user mode execution
#[no_mangle]
pub static mut current_process_cr3: u64 = 0;

// Current PID being executed
static mut CURRENT_EXEC_PID: usize = 0;

// Naked function called by assembly when usermode exits via syscall
#[unsafe(naked)]
#[no_mangle]
pub unsafe extern "C" fn usermode_return() -> ! {
    core::arch::naked_asm!(
        // First set up data segments
        "mov ax, 0x10",
        "mov ds, ax",
        "mov es, ax",

        // Get exit code FIRST, before restoring registers
        "xor eax, eax",
        "call {syscall_get_exit_code}",
        "mov [{exit_code_temp}], eax",

        // Pop saved context from nesting stack
        "call {pop_saved_context}",
        // RAX now points to SavedContext struct or null
        "test rax, rax",
        "jz 2f",                // If null, something went wrong - just halt

        // Restore TSS.rsp0 first (field at offset 48)
        "mov rdi, [rax + 48]",  // tss_rsp0
        "push rax",             // Save context pointer
        "call {update_tss_rsp0}",
        "pop rax",              // Restore context pointer

        // Restore callee-saved registers from SavedContext
        // struct SavedContext { rbp, rbx, r12, r13, r14, r15, tss_rsp0 }
        "mov rbp, [rax + 0]",   // rbp
        "mov rbx, [rax + 8]",   // rbx
        "mov r12, [rax + 16]",  // r12
        "mov r13, [rax + 24]",  // r13
        "mov r14, [rax + 32]",  // r14
        "mov r15, [rax + 40]",  // r15

        // Use leave to unwind: mov rsp, rbp; pop rbp
        "leave",

        // Restore return value to eax from the temp location
        "mov eax, [{exit_code_temp}]",

        "ret",

        "2:",
        // Error case - halt
        "cli",
        "hlt",
        "jmp 2b",

        exit_code_temp = sym EXIT_CODE_TEMP,
        update_tss_rsp0 = sym update_tss_rsp0,
        pop_saved_context = sym pop_saved_context,
        syscall_get_exit_code = sym syscall::syscall_get_exit_code,
    );
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct GdtEntry {
    limit_low: u16,
    base_low: u16,
    base_mid: u8,
    access: u8,
    granularity: u8,
    base_high: u8,
}

#[repr(C, packed)]
struct GdtPtr {
    limit: u16,
    base: u64,
}

#[repr(C, packed)]
struct Tss {
    reserved0: u32,
    rsp0: u64,
    rsp1: u64,
    rsp2: u64,
    reserved1: u64,
    ist1: u64,
    ist2: u64,
    ist3: u64,
    ist4: u64,
    ist5: u64,
    ist6: u64,
    ist7: u64,
    reserved2: u64,
    reserved3: u16,
    iomap_base: u16,
}

static mut GDT: [GdtEntry; 7] = [GdtEntry {
    limit_low: 0,
    base_low: 0,
    base_mid: 0,
    access: 0,
    granularity: 0,
    base_high: 0,
}; 7];

static mut GDT_PTR: GdtPtr = GdtPtr { limit: 0, base: 0 };
static mut TSS: Tss = Tss {
    reserved0: 0,
    rsp0: 0x80000, // Separate stack for syscall/interrupt from ring 3 (not 0x90000 to avoid collision with kernel stack)
    rsp1: 0,
    rsp2: 0,
    reserved1: 0,
    ist1: 0,
    ist2: 0,
    ist3: 0,
    ist4: 0,
    ist5: 0,
    ist6: 0,
    ist7: 0,
    reserved2: 0,
    reserved3: 0,
    iomap_base: 0,
};

/// Update TSS.rsp0 to a new value (used for nested usermode calls)
#[no_mangle]
pub extern "C" fn update_tss_rsp0(new_rsp0: u64) {
    unsafe {
        TSS.rsp0 = new_rsp0;
    }
}

/// Get current TSS.rsp0 value
#[no_mangle]
pub extern "C" fn get_tss_rsp0() -> u64 {
    unsafe { TSS.rsp0 }
}

extern "C" {
    fn gdt_load(gdt_ptr_addr: u64);
    fn tss_load(tss_selector: u16);
}

fn gdt_set_entry(num: usize, base: u32, limit: u32, access: u8, gran: u8) {
    unsafe {
        GDT[num].base_low = (base & 0xFFFF) as u16;
        GDT[num].base_mid = ((base >> 16) & 0xFF) as u8;
        GDT[num].base_high = ((base >> 24) & 0xFF) as u8;

        GDT[num].limit_low = (limit & 0xFFFF) as u16;
        GDT[num].granularity = ((limit >> 16) & 0x0F) as u8 | (gran & 0xF0);
        GDT[num].access = access;
    }
}

pub fn init() {
    log("[USERMODE] Initializing user mode support\r\n");

    // Setup GDT
    gdt_set_entry(0, 0, 0, 0, 0);
    gdt_set_entry(1, 0, 0xFFFFF, 0x9A, 0xAF);
    gdt_set_entry(2, 0, 0xFFFFF, 0x92, 0xCF);
    gdt_set_entry(3, 0, 0xFFFFF, 0xFA, 0xAF);
    gdt_set_entry(4, 0, 0xFFFFF, 0xF2, 0xCF);

    unsafe {
        // Setup TSS descriptor (entries 5 and 6)
        let tss_base = &TSS as *const Tss as u64;
        let tss_limit = core::mem::size_of::<Tss>() as u32 - 1;

        GDT[5].limit_low = (tss_limit & 0xFFFF) as u16;
        GDT[5].base_low = (tss_base & 0xFFFF) as u16;
        GDT[5].base_mid = ((tss_base >> 16) & 0xFF) as u8;
        GDT[5].access = 0x89;
        GDT[5].granularity = ((tss_limit >> 16) & 0x0F) as u8;
        GDT[5].base_high = ((tss_base >> 24) & 0xFF) as u8;

        GDT[6].limit_low = ((tss_base >> 32) & 0xFFFF) as u16;
        GDT[6].base_low = ((tss_base >> 48) & 0xFFFF) as u16;

        GDT_PTR.limit = (core::mem::size_of::<GdtEntry>() * 7 - 1) as u16;
        GDT_PTR.base = GDT.as_ptr() as u64;

        gdt_load(&GDT_PTR as *const GdtPtr as u64);
        tss_load(0x28);

        // Store kernel CR3 (set by paging::init())
        core::arch::asm!(
            "mov {0}, cr3",
            out(reg) kernel_cr3,
            options(nostack, preserves_flags)
        );
    }

    log("[USERMODE] GDT loaded and TSS active\r\n");
    // Note: Page tables are now set up by paging::init() called before us
    log("[USERMODE] Initialization complete\r\n");
}

/// Execute a usermode program with per-process page tables.
/// pid: Process ID with page tables already set up
/// entry_point: Virtual address to jump to
/// user_stack_top: Virtual stack top
/// argc, argv: Arguments for the program
#[inline(never)]
pub fn usermode_exec_with_pid(
    pid: usize,
    entry_point: usize,
    user_stack_top: usize,
    argc: usize,
    argv: *const *const u8,
) -> i32 {
    use crate::process;
    
    log("[USERMODE] Switching to ring 3 for PID ");
    log_dec(pid);
    log("\r\n");

    unsafe {
        // Store the process CR3 for the context switch
        current_process_cr3 = paging::get_process_cr3(pid);
        CURRENT_EXEC_PID = pid;
        
        // Get the process's kernel stack top for TSS.RSP0
        let kernel_stack_top = match process::get_process(pid) {
            Some(proc) => proc.kernel_stack_top(),
            None => 0,
        };

        // Call the inner implementation which will set up proper frame
        usermode_exec_inner_with_cr3(entry_point, user_stack_top, argc, argv, current_process_cr3, kernel_stack_top)
    }
}

/// Execute a usermode program (legacy, uses kernel page tables for now).
/// This is kept for backward compatibility.
#[allow(dead_code)]
#[inline(never)]
pub fn usermode_exec(
    entry_point: usize,
    user_stack_top: usize,
    argc: usize,
    argv: *const *const u8,
) -> i32 {
    log("[USERMODE] Switching to ring 3 (legacy)\r\n");

    // Call the inner implementation which will set up proper frame
    unsafe { usermode_exec_inner(entry_point, user_stack_top, argc, argv) }
}

/// Inner naked function with CR3 switching support
/// Arguments: rdi=entry_point, rsi=user_stack_top, rdx=argc, rcx=argv, r8=process_cr3, r9=kernel_stack_top
#[unsafe(naked)]
unsafe extern "C" fn usermode_exec_inner_with_cr3(
    entry_point: usize,
    user_stack_top: usize,
    argc: usize,
    argv: *const *const u8,
    process_cr3: u64,
    kernel_stack_top: u64,
) -> i32 {
    core::arch::naked_asm!(
        // Set up proper frame: push rbp, mov rbp, rsp
        "push rbp",
        "mov rbp, rsp",

        // Save callee-saved registers on stack
        "push rbx",
        "push r12",
        "push r13",
        "push r14",
        "push r15",

        // Arguments: rdi = entry_point, rsi = user_stack_top, rdx = argc, rcx = argv, r8 = cr3, r9 = kernel_stack_top
        // Save them to callee-saved registers and stack
        "mov r14, rdi",        // entry_point
        "mov r15, rsi",        // user_stack_top
        "mov r12, rdx",        // argc
        "push rcx",            // argv - save to stack (rbp - 48)
        "push r8",             // cr3 - save to stack (rbp - 56)
        "push r9",             // kernel_stack_top - save to stack (rbp - 64)

        // Save current RSP before building IRET frame
        "mov r13, rsp",

        // Get current TSS.rsp0 to save it (this is the PARENT's kernel stack)
        "call {get_tss_rsp0}",
        "mov rbx, rax",        // rbx = parent's tss_rsp0

        // NOW update TSS.rsp0 to the NEW process's kernel stack
        "mov rdi, [rbp - 64]", // kernel_stack_top
        "call {update_tss_rsp0}",

        // Save context (for returning when process exits via SYS_EXIT)
        // SavedContext contains the PARENT's tss_rsp0 (in rbx)
        "mov rdi, rbp",
        "mov rsi, [rbp - 8]",  // original rbx
        "mov rdx, [rbp - 16]", // original r12
        "mov rcx, [rbp - 24]", // original r13
        "mov r8, [rbp - 32]",  // original r14
        "mov r9, [rbp - 40]",  // original r15
        "push rbx",            // parent's tss_rsp0 as 7th arg
        "call {push_saved_context}",
        "add rsp, 8",

        // Restore argv and cr3 from stack
        // Stack layout from rbp:
        // rbp - 8 = rbx (saved)
        // rbp - 16 = r12 (saved)
        // rbp - 24 = r13 (saved)
        // rbp - 32 = r14 (saved)
        // rbp - 40 = r15 (saved)
        // rbp - 48 = argv (rcx)
        // rbp - 56 = cr3 (r8)
        // rbp - 64 = kernel_stack_top (r9)
        "mov r11, [rbp - 48]", // argv
        "mov rax, [rbp - 56]", // cr3

        // Switch to process page tables BEFORE building IRET frame
        "mov cr3, rax",

        // Build IRET frame
        "mov rax, 0x23",       // user SS
        "push rax",
        "push r15",            // user RSP
        "mov rax, 0x202",      // RFLAGS
        "push rax",
        "mov rax, 0x1b",       // user CS
        "push rax",
        "push r14",            // user RIP

        // Save kernel stack
        "mov [kernel_stack_save], r13",

        // Set user data segments
        "mov ax, 0x23",
        "mov ds, ax",
        "mov es, ax",

        // Set up arguments for user app
        "mov rdi, r12",        // argc
        "mov rsi, r11",        // argv
        "xor rdx, rdx",        // api_ptr = 0

        // Clear registers
        "xor rax, rax",
        "xor rcx, rcx",
        "xor r8, r8",
        "xor r9, r9",
        "xor r10, r10",
        "xor r11, r11",
        "xor rbx, rbx",
        "xor r12, r12",

        // Switch to user mode!
        "iretq",

        get_tss_rsp0 = sym get_tss_rsp0,
        update_tss_rsp0 = sym update_tss_rsp0,
        push_saved_context = sym push_saved_context,
    );
}

/// Inner naked function that has full control over stack frame setup.
/// Stack at entry: [return_addr]  <- RSP points here
/// Arguments: rdi=entry_point, rsi=user_stack_top, rdx=argc, rcx=argv
#[allow(dead_code)]
#[unsafe(naked)]
unsafe extern "C" fn usermode_exec_inner(
    entry_point: usize,
    user_stack_top: usize,
    argc: usize,
    argv: *const *const u8,
) -> i32 {
    core::arch::naked_asm!(
        // Set up proper frame: push rbp, mov rbp, rsp
        "push rbp",
        "mov rbp, rsp",

        // Save callee-saved registers on stack
        "push rbx",
        "push r12",
        "push r13",
        "push r14",
        "push r15",

        // Arguments: rdi = entry_point, rsi = user_stack_top, rdx = argc, rcx = argv
        // Save them to callee-saved registers (preserved across function calls)
        // r11 is caller-saved and gets clobbered by function calls!
        "mov r14, rdi",        // entry_point (callee-saved)
        "mov r15, rsi",        // user_stack_top (callee-saved)
        "mov r12, rdx",        // argc (callee-saved)
        "push rcx",            // argv - save to stack since we're out of callee-saved regs

        // Save current RSP before building IRET frame
        "mov r13, rsp",        // will use this for kernel_stack_save

        // Get current TSS.rsp0 to save it
        "call {get_tss_rsp0}",
        "mov rbx, rax",        // rbx = current tss_rsp0 (callee-saved)

        // Update TSS.rsp0 to point below our current usage
        // This ensures nested usermode calls don't clobber our stack frame
        "mov rdi, rsp",        // Current RSP
        "sub rdi, 4096",       // Reserve 4KB for this frame
        "call {update_tss_rsp0}",

        // Now save context: (rbp, rbx, r12, r13, r14, r15, tss_rsp0)
        // We need to pass original callee-saved values, which we pushed on stack
        "mov rdi, rbp",        // rbp (frame pointer)
        "mov rsi, [rbp - 8]",  // rbx (original value)
        "mov rdx, [rbp - 16]", // r12 (original value)
        "mov rcx, [rbp - 24]", // r13
        "mov r8, [rbp - 32]",  // r14
        "mov r9, [rbp - 40]",  // r15
        "push rbx",            // Push tss_rsp0 as 7th arg on stack (per ABI)
        "call {push_saved_context}",
        "add rsp, 8",          // Pop the 7th arg

        // Restore argv from stack (it was pushed after r15)
        // Stack layout from rbp: [rbx][r12][r13][r14][r15][argv]
        // argv is at rbp - 48
        "mov r11, [rbp - 48]", // argv - restore from stack

        // Build IRET frame - push in reverse order for iretq
        "mov rax, 0x23",       // user SS (0x20 | 3)
        "push rax",
        "push r15",            // user RSP (user_stack_top)
        "mov rax, 0x202",      // RFLAGS (IF set)
        "push rax",
        "mov rax, 0x1b",       // user CS (0x18 | 3)
        "push rax",
        "push r14",            // user RIP (entry_point)

        // Save original RSP to kernel_stack_save (before IRET frame)
        "mov [kernel_stack_save], r13",

        // Set user data segments
        "mov ax, 0x23",
        "mov ds, ax",
        "mov es, ax",

        // Set up function arguments for user app's _start(argc, argv, api_ptr)
        // x64 ABI: rdi=arg1, rsi=arg2, rdx=arg3
        "mov rdi, r12",        // argc
        "mov rsi, r11",        // argv (restored from stack)
        "xor rdx, rdx",        // api_ptr = 0 (not used for usermode)

        // Clear remaining registers for security
        "xor rax, rax",
        "xor rcx, rcx",
        "xor r8, r8",
        "xor r9, r9",
        "xor r10, r10",
        "xor r11, r11",
        "xor rbx, rbx",
        "xor r12, r12",

        // Switch to user mode!
        "iretq",

        // Code after iretq is never reached - usermode_return will return for us

        get_tss_rsp0 = sym get_tss_rsp0,
        update_tss_rsp0 = sym update_tss_rsp0,
        push_saved_context = sym push_saved_context,
    );
}

/// Run a user process from its saved context (for cooperative multitasking)
/// Returns the exit code if process exited, or -1 if it yielded
#[allow(dead_code)]
pub fn run_user_process(pid: usize) -> i32 {
    use crate::process;
    
    // Get the process context
    let ctx = match process::get_context(pid) {
        Some(c) => c,
        None => return -1,
    };
    
    // Run the process from its saved state
    usermode_exec_with_pid(
        pid,
        ctx.rip as usize,
        ctx.rsp as usize,
        ctx.rdi as usize,  // argc in rdi
        ctx.rsi as *const *const u8,  // argv in rsi
    )
}
