// Round-robin scheduler for preemptive multitasking

#![allow(static_mut_refs)]

use crate::io::{log, log_dec};
use crate::process::{self, ProcessState, MAX_PROCESSES};
use crate::timer;
use crate::usermode::update_tss_rsp0;

/// Time slice in ticks (each tick is 10ms, so 5 ticks = 50ms)
pub const TIME_SLICE_TICKS: u64 = 5;

/// Scheduler state
static mut SCHEDULER_ENABLED: bool = false;
static mut LAST_SCHEDULE_TICK: u64 = 0;
static mut KERNEL_IDLE: bool = false;

/// Initialize the scheduler
pub fn init() {
    unsafe {
        SCHEDULER_ENABLED = false;
        LAST_SCHEDULE_TICK = 0;
        KERNEL_IDLE = false;
    }
    log("[SCHEDULER] Scheduler initialized\r\n");
}

/// Enable preemptive scheduling
pub fn enable() {
    unsafe {
        SCHEDULER_ENABLED = true;
        LAST_SCHEDULE_TICK = timer::get_ticks();
    }
    log("[SCHEDULER] Preemptive scheduling enabled\r\n");
}

/// Disable preemptive scheduling
#[allow(dead_code)]
pub fn disable() {
    unsafe {
        SCHEDULER_ENABLED = false;
    }
}

/// Check if scheduling is enabled
#[allow(dead_code)]
pub fn is_enabled() -> bool {
    unsafe { SCHEDULER_ENABLED }
}

/// Mark kernel as idle (safe to switch away from PID 0)
#[no_mangle]
pub extern "C" fn scheduler_enter_idle() {
    unsafe {
        KERNEL_IDLE = true;
    }
}

/// Mark kernel as busy (not safe to switch away from PID 0)
#[no_mangle] 
pub extern "C" fn scheduler_exit_idle() {
    unsafe {
        KERNEL_IDLE = false;
    }
}

/// Check if kernel is in idle state
#[no_mangle]
pub extern "C" fn scheduler_is_idle() -> bool {
    unsafe { KERNEL_IDLE }
}

/// Check if a context switch is needed (called from timer IRQ)
/// Also wakes up sleeping processes whose time has come
#[no_mangle]
pub extern "C" fn scheduler_check() -> bool {
    unsafe {
        if !SCHEDULER_ENABLED {
            return false;
        }
        
        let current_tick = timer::get_ticks();
        
        // Wake up any sleeping processes whose wake time has passed
        for pid in 1..MAX_PROCESSES {
            if let Some(proc) = process::get_process_mut(pid) {
                if proc.state == ProcessState::Blocked && proc.wake_tick > 0 {
                    if current_tick >= proc.wake_tick {
                        log("[SCHED] Waking pid=");
                        log_dec(pid);
                        log(" tick=");
                        log_dec(current_tick as usize);
                        log("\r\n");
                        proc.wake_tick = 0;
                        proc.state = ProcessState::Ready;
                    }
                }
            }
        }
        
        if current_tick - LAST_SCHEDULE_TICK >= TIME_SLICE_TICKS {
            LAST_SCHEDULE_TICK = current_tick;
            return true;
        }
        
        false
    }
}

/// Select the next process to run (round-robin)
/// Returns the PID of the next process, or 0 if only kernel should run
pub fn select_next() -> usize {
    // Simple round-robin: check processes 1 through MAX
    let current = process::current_pid();
    let start = if current == 0 { 1 } else { current };
    
    // First pass: look for Ready processes starting after current
    for i in 1..MAX_PROCESSES {
        let pid = ((start - 1 + i) % (MAX_PROCESSES - 1)) + 1;
        if let Some(proc) = process::get_process(pid) {
            if proc.state == ProcessState::Ready || proc.state == ProcessState::Running {
                return pid;
            }
        }
    }
    
    0
}

/// Perform a context switch (called from timer IRQ handler in assembly)
/// Returns: (new_pid, should_switch)
#[no_mangle]
pub extern "C" fn scheduler_switch() -> usize {
    let current = process::current_pid();
    
    // When in kernel mode (PID 0), only switch if we're in the idle loop
    // This prevents switching away during critical kernel operations
    if current == 0 {
        unsafe {
            if !KERNEL_IDLE {
                // Kernel is doing real work, don't interrupt it
                return 0;
            }
        }
        
        // We're in idle, safe to switch to a ready process
        let next = select_next();
        if next != 0 {
            // Clear idle flag since we're leaving idle
            unsafe { KERNEL_IDLE = false; }
            
            // Update TSS.RSP0 for the new process
            if let Some(proc) = process::get_process(next) {
                update_tss_rsp0(proc.kernel_stack_top());
            }
            
            process::set_current(next);
            return next;
        }
        return 0;
    }
    
    let next = select_next();
    
    if next != current && next != 0 {
        // Switch to new process
        if let Some(proc) = process::get_process_mut(current) {
            if proc.state == ProcessState::Running {
                proc.state = ProcessState::Ready;
            }
        }
        
        // Update TSS.RSP0 to point to the new process's kernel stack
        // This is where the CPU will switch to when transitioning from ring 3 to ring 0
        if let Some(proc) = process::get_process(next) {
            update_tss_rsp0(proc.kernel_stack_top());
        }
        
        process::set_current(next);
        return next;
    }
    
    // Stay with current process (or kernel if next == 0)
    current
}

/// Yield CPU voluntarily
#[allow(dead_code)]
pub fn yield_cpu() {
    // Force a reschedule on next timer tick
    unsafe {
        LAST_SCHEDULE_TICK = 0;
    }
    // Halt until next interrupt
    unsafe {
        core::arch::asm!("hlt");
    }
}

/// Run other ready processes (cooperative multitasking from kernel mode)
/// For now, just HLT to let timer tick - actual multitasking happens
/// when user processes are running (timer-based preemption in user mode)
#[allow(dead_code)]
pub fn run_other_processes() {
    // Just enable interrupts and halt to let timer tick
    // The timer will handle context switches between user mode processes
    unsafe {
        core::arch::asm!("sti; hlt");
    }
}

/// Yield to scheduler - block current process and let timer switch to another
/// 
/// This is called when a kernel-mode process needs to wait (e.g., sleep).
/// It saves the kernel state and lets the timer interrupt handle switching
/// to the next ready process. When this process is later woken and selected
/// by the scheduler, the timer will restore its kernel state and return here.
pub fn yield_to_scheduler() {
    let current = process::current_pid();
    if current == 0 {
        // Can't yield from kernel context (pid 0)
        return;
    }
    
    log("[YIELD] pid=");
    log_dec(current);
    log("\r\n");
    
    // Note: caller already set state to Blocked and wake_tick
    // We need to wait for the timer to switch us out and back.
    //
    // Loop:
    // 1. Enable interrupts + halt (waits for timer)
    // 2. Timer fires, saves our state, may switch to another process
    // 3. If we're still blocked (wake_tick not reached), we stay in loop
    // 4. Eventually wake_tick passes, scheduler sets us Ready, timer switches to us
    // 5. We resume here and check - if Ready/Running, we break out
    
    loop {
        // Enable interrupts and halt
        unsafe {
            core::arch::asm!("sti; hlt", options(nomem, nostack));
        }
        
        // After any interrupt, check if we're still blocked
        // (Note: timer may not have switched us out if we're the only Ready process)
        if let Some(proc) = process::get_process(current) {
            if proc.state != ProcessState::Blocked {
                // We've been woken up, break out
                break;
            }
        } else {
            break;
        }
    }
    
    log("[YIELD] Resumed pid=");
    log_dec(current);
    log("\r\n");
}

/// Wake up a blocked process
#[allow(dead_code)]
pub fn wake_process(pid: usize) {
    if let Some(proc) = process::get_process_mut(pid) {
        if proc.state == ProcessState::Blocked {
            proc.state = ProcessState::Ready;
        }
    }
}

/// Block current process
#[allow(dead_code)]
pub fn block_current() {
    let pid = process::current_pid();
    if let Some(proc) = process::get_process_mut(pid) {
        proc.state = ProcessState::Blocked;
    }
}

/// Get number of running/ready processes
#[allow(dead_code)]
pub fn count_active_processes() -> usize {
    let mut count = 0;
    for pid in 1..MAX_PROCESSES {
        if let Some(proc) = process::get_process(pid) {
            if proc.state == ProcessState::Ready || proc.state == ProcessState::Running {
                count += 1;
            }
        }
    }
    count
}
