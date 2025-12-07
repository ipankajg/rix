// Process management for RIX
//
// Each process has:
// - A unique PID
// - Its own page tables (CR3)
// - Saved CPU context (registers, RSP, RIP)
// - Parent PID for returning after exit
// - State (running, ready, blocked, zombie)

#![allow(dead_code)]
#![allow(static_mut_refs)]

use crate::io::{log, log_dec, log_hex};
use crate::paging;

/// Maximum number of processes
pub const MAX_PROCESSES: usize = 16;

/// Process states
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum ProcessState {
    Free = 0,    // Slot is available
    Ready = 1,   // Process can run
    Running = 2, // Currently executing
    Blocked = 3, // Waiting for I/O or event
    Zombie = 4,  // Exited, waiting for parent to collect
}

/// Saved CPU context for context switching
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Context {
    // General purpose registers
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,

    // Segment registers (will be set for user mode)
    pub ds: u64,
    pub es: u64,

    // IRET frame
    pub rip: u64,    // User instruction pointer
    pub cs: u64,     // Code segment (user or kernel)
    pub rflags: u64, // Flags
    pub rsp: u64,    // User stack pointer
    pub ss: u64,     // Stack segment

    // CR3 for this process
    pub cr3: u64,
}

impl Context {
    pub const fn new() -> Self {
        Context {
            rax: 0,
            rbx: 0,
            rcx: 0,
            rdx: 0,
            rsi: 0,
            rdi: 0,
            rbp: 0,
            r8: 0,
            r9: 0,
            r10: 0,
            r11: 0,
            r12: 0,
            r13: 0,
            r14: 0,
            r15: 0,
            ds: 0x23,
            es: 0x23, // User data segment
            rip: 0,
            cs: 0x1b,      // User code segment (0x18 | 3)
            rflags: 0x202, // IF set
            rsp: 0,
            ss: 0x23, // User stack segment (0x20 | 3)
            cr3: 0,
        }
    }
}

/// Kernel stack size per process (16KB - generous to avoid overflow)
pub const KERNEL_STACK_SIZE: usize = 16384;

/// Guard size between processes (1KB of padding)
pub const GUARD_SIZE: usize = 1024;

/// Process Control Block
/// IMPORTANT: kernel_stack is placed LAST so any overflow goes into guard/padding
/// rather than corrupting other process fields
#[repr(C, align(16))]
pub struct Process {
    // Critical fields first (protected from stack overflow of THIS process)
    pub pid: usize,
    pub parent_pid: usize, // PID of parent process
    pub state: ProcessState,
    pub context: Context,
    pub exit_code: i32,
    pub name: [u8; 32], // Process name (app name)
    pub wake_tick: u64, // Tick count when sleeping process should wake
    pub kernel_rsp: u64, // Saved kernel stack pointer (for context switching)
    pub is_background: bool, // True if spawned as background process (no one waits for it)
    // Guard area BEFORE the stack (stack grows down, so overflow goes here)
    pub _guard_before: [u8; GUARD_SIZE],
    // Kernel stack LAST - if it overflows downward, it hits guard_before
    pub kernel_stack: [u8; KERNEL_STACK_SIZE], // Per-process kernel stack
    // Guard area AFTER to separate from next process
    pub _guard_after: [u8; GUARD_SIZE],
}

impl Process {
    pub const fn new() -> Self {
        Process {
            pid: 0,
            parent_pid: 0,
            state: ProcessState::Free,
            context: Context::new(),
            exit_code: 0,
            name: [0; 32],
            wake_tick: 0,
            kernel_rsp: 0,
            is_background: false,
            _guard_before: [0xDE; GUARD_SIZE], // Fill with pattern to detect overflow
            kernel_stack: [0; KERNEL_STACK_SIZE],
            _guard_after: [0xAD; GUARD_SIZE], // Fill with pattern to detect overflow
        }
    }
    
    /// Get the top of the kernel stack (stack grows down)
    /// Returns 16-byte aligned address for System V ABI compliance
    pub fn kernel_stack_top(&self) -> u64 {
        // Stack pointer should point to the top of the stack area, 16-byte aligned
        let top = (self.kernel_stack.as_ptr() as u64) + KERNEL_STACK_SIZE as u64;
        // Align down to 16 bytes
        top & !0xF
    }
}

// Process table
static mut PROCESS_TABLE: [Process; MAX_PROCESSES] = [
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
    Process::new(),
];

// Current running process PID
static mut CURRENT_PID: usize = 0;

// PID 0 is reserved for kernel/idle
// PIDs 1+ are for user processes

/// Initialize process management
pub fn init() {
    unsafe {
        // Initialize process 0 (kernel)
        PROCESS_TABLE[0].pid = 0;
        PROCESS_TABLE[0].parent_pid = 0;
        PROCESS_TABLE[0].state = ProcessState::Running;
        PROCESS_TABLE[0].context.cr3 = paging::get_kernel_cr3();

        let name = b"kernel";
        for i in 0..name.len() {
            PROCESS_TABLE[0].name[i] = name[i];
        }

        CURRENT_PID = 0;

        log("[PROCESS] Process management initialized\r\n");
    }
}

/// Allocate a new PID
fn alloc_pid() -> Option<usize> {
    unsafe {
        for i in 1..MAX_PROCESSES {
            if PROCESS_TABLE[i].state == ProcessState::Free {
                return Some(i);
            }
        }
        None
    }
}

/// Create a new process
/// Returns the PID or 0 on failure
pub fn create_process(name: &str, parent_pid: usize) -> usize {
    let pid = match alloc_pid() {
        Some(p) => p,
        None => {
            log("[PROCESS] No free process slots\r\n");
            return 0;
        }
    };

    // Create page tables for this process
    let cr3 = paging::create_process_page_tables(pid);
    if cr3 == 0 {
        log("[PROCESS] Failed to create page tables\r\n");
        return 0;
    }

    unsafe {
        let proc = &mut PROCESS_TABLE[pid];
        proc.pid = pid;
        proc.parent_pid = parent_pid;
        proc.state = ProcessState::Ready;
        proc.exit_code = 0;
        proc.context = Context::new();
        proc.context.cr3 = cr3;
        
        // Initialize per-process kernel stack
        // kernel_rsp points to top of stack (stack grows down)
        // Note: setup_process_context will build the initial stack frame
        proc.kernel_rsp = proc.kernel_stack_top();

        // Copy name
        let name_bytes = name.as_bytes();
        let len = name_bytes.len().min(31);
        for i in 0..len {
            proc.name[i] = name_bytes[i];
        }
        proc.name[len] = 0;

        log("[PROCESS] Created process ");
        log_dec(pid);
        log(" '");
        log(name);
        log("' parent=");
        log_dec(parent_pid);
        log(" proc_addr=");
        log_hex(proc as *const Process as u64);
        log(" state_addr=");
        log_hex(&proc.state as *const ProcessState as u64);
        log("\r\n");
    }

    pid
}

/// Set up process context for execution
/// This builds the initial stack frame on the kernel stack that the timer
/// handler can restore via pop + IRET
pub fn setup_process_context(
    pid: usize,
    entry_point: u64,
    stack_top: u64,
    argc: usize,
    argv: *const *const u8,
) {
    if pid >= MAX_PROCESSES {
        return;
    }

    unsafe {
        let proc = &mut PROCESS_TABLE[pid];

        // Also store in context for debugging/compatibility
        proc.context.rip = entry_point;
        proc.context.rsp = stack_top;
        proc.context.rflags = 0x202; // IF set
        proc.context.cs = 0x1b; // User code (0x18 | 3)
        proc.context.ss = 0x23; // User stack (0x20 | 3)
        proc.context.ds = 0x23;
        proc.context.es = 0x23;
        proc.context.rdi = argc as u64;
        proc.context.rsi = argv as u64;
        proc.context.rdx = 0;
        proc.context.rax = 0;
        proc.context.rbx = 0;
        proc.context.rcx = 0;
        proc.context.rbp = 0;
        proc.context.r8 = 0;
        proc.context.r9 = 0;
        proc.context.r10 = 0;
        proc.context.r11 = 0;
        proc.context.r12 = 0;
        proc.context.r13 = 0;
        proc.context.r14 = 0;
        proc.context.r15 = 0;

        // Build the initial stack frame on the kernel stack
        // Timer handler expects this layout (from low to high address):
        //   ES, DS, R15, R14, R13, R12, R11, R10, R9, R8,
        //   RDI, RSI, RBP, RBX, RDX, RCX, RAX,
        //   RIP, CS, RFLAGS, RSP, SS
        //
        // Total: 2 + 15 + 5 = 22 qwords = 176 bytes
        
        let stack_top_ptr = proc.kernel_stack_top() as *mut u64;
        
        // Build from top (high address) down
        // IRET frame first (at the top)
        *stack_top_ptr.offset(-1) = 0x23;        // SS (user stack segment)
        *stack_top_ptr.offset(-2) = stack_top;   // RSP (user stack pointer)
        *stack_top_ptr.offset(-3) = 0x202;       // RFLAGS (IF set)
        *stack_top_ptr.offset(-4) = 0x1b;        // CS (user code segment)
        *stack_top_ptr.offset(-5) = entry_point; // RIP (entry point)
        
        // General purpose registers
        *stack_top_ptr.offset(-6) = 0;           // RAX
        *stack_top_ptr.offset(-7) = 0;           // RCX
        *stack_top_ptr.offset(-8) = 0;           // RDX
        *stack_top_ptr.offset(-9) = 0;           // RBX
        *stack_top_ptr.offset(-10) = 0;          // RBP
        *stack_top_ptr.offset(-11) = argv as u64; // RSI = argv
        *stack_top_ptr.offset(-12) = argc as u64; // RDI = argc
        *stack_top_ptr.offset(-13) = 0;          // R8
        *stack_top_ptr.offset(-14) = 0;          // R9
        *stack_top_ptr.offset(-15) = 0;          // R10
        *stack_top_ptr.offset(-16) = 0;          // R11
        *stack_top_ptr.offset(-17) = 0;          // R12
        *stack_top_ptr.offset(-18) = 0;          // R13
        *stack_top_ptr.offset(-19) = 0;          // R14
        *stack_top_ptr.offset(-20) = 0;          // R15
        
        // Segment registers
        *stack_top_ptr.offset(-21) = 0x23;       // DS (user data segment)
        *stack_top_ptr.offset(-22) = 0x23;       // ES (user data segment)
        
        // Set kernel_rsp to point to the built stack frame
        // This is where the timer handler will start popping from
        proc.kernel_rsp = (stack_top_ptr.offset(-22)) as u64;
        
        // Debug: show stack addresses
        log("[SETUP] pid=");
        log_dec(pid);
        log(" kstack_top=");
        log_hex(stack_top_ptr as u64);
        log(" kernel_rsp=");
        log_hex(proc.kernel_rsp);
        log("\r\n");
    }
}

/// Get the currently running process PID
pub fn current_pid() -> usize {
    unsafe { CURRENT_PID }
}

/// Get the currently running process PID (callable from assembly)
#[no_mangle]
pub extern "C" fn process_current_pid() -> usize {
    unsafe { CURRENT_PID }
}

/// Check if the current process is a background process
/// Background processes are started by spawn() and have no parent to return to.
#[no_mangle]
pub extern "C" fn process_is_background() -> bool {
    unsafe {
        if CURRENT_PID >= MAX_PROCESSES {
            return false;
        }
        PROCESS_TABLE[CURRENT_PID].is_background
    }
}

/// Set the current running process
pub fn set_current(pid: usize) {
    if pid >= MAX_PROCESSES {
        return;
    }
    unsafe {
        if CURRENT_PID < MAX_PROCESSES {
            if PROCESS_TABLE[CURRENT_PID].state == ProcessState::Running {
                PROCESS_TABLE[CURRENT_PID].state = ProcessState::Ready;
            }
        }
        CURRENT_PID = pid;
        PROCESS_TABLE[pid].state = ProcessState::Running;
    }
}

/// Get a process by PID
pub fn get_process(pid: usize) -> Option<&'static Process> {
    if pid >= MAX_PROCESSES {
        return None;
    }
    unsafe {
        if PROCESS_TABLE[pid].state != ProcessState::Free {
            Some(&PROCESS_TABLE[pid])
        } else {
            None
        }
    }
}

/// Get a mutable process by PID  
pub fn get_process_mut(pid: usize) -> Option<&'static mut Process> {
    if pid >= MAX_PROCESSES {
        return None;
    }
    unsafe {
        if PROCESS_TABLE[pid].state != ProcessState::Free {
            Some(&mut PROCESS_TABLE[pid])
        } else {
            None
        }
    }
}

/// Get process state directly (for debugging)
pub fn get_state_raw(pid: usize) -> u8 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe {
        PROCESS_TABLE[pid].state as u8
    }
}

/// Save current process context (called from syscall handler)
pub fn save_context(pid: usize, ctx: &Context) {
    if pid >= MAX_PROCESSES {
        return;
    }
    unsafe {
        PROCESS_TABLE[pid].context = *ctx;
    }
}

/// Get process context
pub fn get_context(pid: usize) -> Option<&'static Context> {
    if pid >= MAX_PROCESSES {
        return None;
    }
    unsafe {
        if PROCESS_TABLE[pid].state != ProcessState::Free {
            Some(&PROCESS_TABLE[pid].context)
        } else {
            None
        }
    }
}

/// Exit current process
pub fn exit_process(pid: usize, exit_code: i32) {
    if pid >= MAX_PROCESSES || pid == 0 {
        // Can't exit kernel
        return;
    }

    unsafe {
        let proc = &mut PROCESS_TABLE[pid];
        proc.state = ProcessState::Zombie;
        proc.exit_code = exit_code;

        log("[PROCESS] Process ");
        log_dec(pid);
        log(" exited with code ");
        log_dec(exit_code as usize);
        log("\r\n");
    }
}

/// Handle exit for background processes (called from assembly)
/// This cleans up the process and switches to the next ready process
#[no_mangle]
pub extern "C" fn process_exit_background(exit_code: i32) -> ! {
    use crate::scheduler;
    use crate::usermode::update_tss_rsp0;
    
    let pid = current_pid();
    log("[PROCESS] Background process ");
    log_dec(pid);
    log(" exiting with code ");
    log_dec(exit_code as usize);
    log("\r\n");
    
    // Mark process as exited and destroy it
    exit_process(pid, exit_code);
    destroy_process(pid);
    
    // Find the next ready process
    let next = scheduler::select_next();
    
    if next != 0 {
        // Switch to the next process
        log("[PROCESS] Switching to process ");
        log_dec(next);
        log(" after background exit\r\n");
        
        if let Some(proc) = get_process(next) {
            // Update TSS.RSP0 for the next process
            update_tss_rsp0(proc.kernel_stack_top());
            
            // Set as current
            set_current(next);
            
            // Get the saved kernel RSP and CR3
            let saved_rsp = proc.kernel_rsp;
            let cr3 = paging::get_process_cr3(next);
            
            // Switch to the next process by loading its context
            // This is similar to what the timer handler does
            unsafe {
                core::arch::asm!(
                    // Switch CR3
                    "mov cr3, {cr3}",
                    // Switch stack
                    "mov rsp, {rsp}",
                    // Restore segment registers
                    "pop rax",
                    "mov es, ax",
                    "pop rax",
                    "mov ds, ax",
                    // Restore general-purpose registers
                    "pop r15",
                    "pop r14",
                    "pop r13",
                    "pop r12",
                    "pop r11",
                    "pop r10",
                    "pop r9",
                    "pop r8",
                    "pop rdi",
                    "pop rsi",
                    "pop rbp",
                    "pop rbx",
                    "pop rdx",
                    "pop rcx",
                    "pop rax",
                    // Return via IRET
                    "iretq",
                    cr3 = in(reg) cr3,
                    rsp = in(reg) saved_rsp,
                    options(noreturn)
                );
            }
        }
    }
    
    // No other process to run - idle
    log("[PROCESS] No other processes, idling\r\n");
    unsafe {
        CURRENT_PID = 0;
        // Mark kernel as idle so scheduler can switch away when a process wakes
        scheduler::scheduler_enter_idle();
        core::arch::asm!(
            "sti",
            "2:",
            "hlt",
            "jmp 2b",
            options(noreturn)
        );
    }
}

/// Destroy a process (after parent has collected exit code)
pub fn destroy_process(pid: usize) {
    if pid >= MAX_PROCESSES || pid == 0 {
        return;
    }

    // Switch to kernel page tables BEFORE freeing process's page tables
    // This is critical - if we're on the process's CR3, freeing it would crash
    paging::activate_kernel_page_tables();

    unsafe {
        let proc = &mut PROCESS_TABLE[pid];

        // Free page tables and memory
        paging::destroy_process_page_tables(pid);

        // Mark slot as free and reset all fields
        proc.state = ProcessState::Free;
        proc.pid = 0;
        proc.parent_pid = 0;
        proc.exit_code = 0;
        proc.is_background = false;  // Reset background flag for reuse
        proc.wake_tick = 0;
        proc.context = Context::new();
        for i in 0..proc.name.len() {
            proc.name[i] = 0;
        }

        // If this was the current process, reset to kernel (PID 0)
        if CURRENT_PID == pid {
            CURRENT_PID = 0;
        }

        log("[PROCESS] Destroyed process ");
        log_dec(pid);
        log("\r\n");
    }
}

/// Block a process (e.g., parent waiting for child)
pub fn block_process(pid: usize) {
    if pid >= MAX_PROCESSES || pid == 0 {
        return;
    }
    unsafe {
        if PROCESS_TABLE[pid].state != ProcessState::Free {
            PROCESS_TABLE[pid].state = ProcessState::Blocked;
        }
    }
}

/// Unblock a process 
pub fn unblock_process(pid: usize) {
    if pid >= MAX_PROCESSES || pid == 0 {
        return;
    }
    unsafe {
        if PROCESS_TABLE[pid].state == ProcessState::Blocked {
            PROCESS_TABLE[pid].state = ProcessState::Ready;
        }
    }
}

/// Get the parent PID of a process
pub fn get_parent_pid(pid: usize) -> usize {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe { PROCESS_TABLE[pid].parent_pid }
}

/// Get exit code of a zombie process
pub fn get_exit_code(pid: usize) -> Option<i32> {
    if pid >= MAX_PROCESSES {
        return None;
    }
    unsafe {
        if PROCESS_TABLE[pid].state == ProcessState::Zombie {
            Some(PROCESS_TABLE[pid].exit_code)
        } else {
            None
        }
    }
}

/// Check if a process is a zombie
pub fn is_zombie(pid: usize) -> bool {
    if pid >= MAX_PROCESSES {
        return false;
    }
    unsafe { PROCESS_TABLE[pid].state == ProcessState::Zombie }
}

/// Get process CR3
pub fn get_cr3(pid: usize) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    // Use paging module's authoritative CR3 value instead of context.cr3
    // because context.cr3 may be stale after IRET override returns
    paging::get_process_cr3(pid)
}

/// Get process CR3 (callable from assembly)
#[no_mangle]
pub extern "C" fn process_get_cr3(pid: usize) -> u64 {
    get_cr3(pid)
}

/// Get the current process's CR3 (callable from assembly)
#[no_mangle]
pub extern "C" fn process_get_current_cr3() -> u64 {
    get_cr3(current_pid())
}

/// Set wake tick for a sleeping process
pub fn set_wake_tick(pid: usize, wake_tick: u64) {
    if pid >= MAX_PROCESSES {
        return;
    }
    unsafe {
        PROCESS_TABLE[pid].wake_tick = wake_tick;
    }
}

/// Get wake tick for a process
pub fn get_wake_tick(pid: usize) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe { PROCESS_TABLE[pid].wake_tick }
}

/// Get the kernel stack top for a process (callable from assembly)
#[no_mangle]
pub extern "C" fn process_get_kernel_stack_top(pid: usize) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe {
        PROCESS_TABLE[pid].kernel_stack_top()
    }
}

/// Get the saved kernel RSP for a process (callable from assembly)
#[no_mangle]
pub extern "C" fn process_get_kernel_rsp(pid: usize) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe {
        PROCESS_TABLE[pid].kernel_rsp
    }
}

/// Save the kernel RSP for a process (callable from assembly)
#[no_mangle]
pub extern "C" fn process_save_kernel_rsp(pid: usize, rsp: u64) {
    if pid >= MAX_PROCESSES || pid == 0 {
        return;
    }
    unsafe {
        PROCESS_TABLE[pid].kernel_rsp = rsp;
    }
}

/// Get process state as u8 (callable from assembly)
#[no_mangle]
pub extern "C" fn process_get_state(pid: usize) -> u8 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe {
        PROCESS_TABLE[pid].state as u8
    }
}

/// Put a process to sleep until a specific tick
pub fn sleep_until(pid: usize, wake_tick: u64) {
    if pid >= MAX_PROCESSES || pid == 0 {
        return;
    }
    unsafe {
        PROCESS_TABLE[pid].wake_tick = wake_tick;
        PROCESS_TABLE[pid].state = ProcessState::Blocked;
    }
}
