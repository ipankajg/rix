// Syscall handler
#![allow(unused_unsafe)]
#![allow(static_mut_refs)]

use crate::fs;
use crate::io::{log, log_char, log_dec, log_hex};
use crate::keyboard;
use crate::loader;
use crate::process::{self, ProcessState, MAX_PROCESSES};
use crate::scheduler;
use crate::string::*;
use crate::timer;
use crate::usermode;
use crate::vga;

const SYS_EXIT: u64 = 0;
const SYS_WRITE: u64 = 1;
const SYS_READ: u64 = 2;
const SYS_EXEC: u64 = 3;
const SYS_GETCWD: u64 = 4;
const SYS_CHDIR: u64 = 5;
const SYS_LISTDIR: u64 = 6;
const SYS_LISTAPPS: u64 = 7;
const SYS_APPEXISTS: u64 = 8;
const SYS_READLINE: u64 = 9;
const SYS_SETCOLOR: u64 = 10;
const SYS_CLEAR: u64 = 11;
const SYS_READFILE: u64 = 12;
const SYS_WRITEFILE: u64 = 13;
const SYS_MKDIR: u64 = 14;
const SYS_DELETE: u64 = 15;
const SYS_EXISTS: u64 = 16;
// New syscalls for multitasking
const SYS_SLEEP: u64 = 17;
const SYS_GETPID: u64 = 18;
const SYS_SPAWN: u64 = 19;
const SYS_KILL: u64 = 20;
const SYS_PS: u64 = 21;
const SYS_GETTIME: u64 = 22;
const SYS_YIELD: u64 = 23;  // Yield CPU to other processes
const SYS_HASKEY: u64 = 24; // Check if keyboard has key available
const SYS_TRYREAD: u64 = 25; // Non-blocking read (returns 0 if no data, no echo)
const SYS_GETTICKS: u64 = 26; // Get raw tick count (for sleep polling)

/// Check if a pointer is in valid user space
#[inline]
fn is_valid_user_ptr(ptr: u64) -> bool {
    ptr >= usermode::USER_SPACE_START as u64 && ptr < (usermode::USER_SPACE_START + 0x100000) as u64
}

static mut USER_EXIT_CODE: i32 = 0;

// Flag to signal we should restore parent context instead of normal return
static mut RESTORE_PARENT_ON_EXIT: bool = false;

// Flag to signal we should exit (e.g., when kill self)
static mut FORCE_EXIT: bool = false;

// External references to assembly-defined variables holding IRET frame info
extern "C" {
    static saved_user_rip: u64;
    static saved_user_rsp: u64;
    static saved_user_rflags: u64;
}

/// Read the saved IRET frame info from assembly globals
fn get_saved_iret_info() -> (u64, u64, u64) {
    unsafe { (saved_user_rip, saved_user_rsp, saved_user_rflags) }
}

#[allow(dead_code)]
pub fn get_exit_code() -> i32 {
    unsafe { USER_EXIT_CODE }
}

#[no_mangle]
pub extern "C" fn syscall_get_exit_code() -> i32 {
    unsafe { USER_EXIT_CODE }
}

/// Check if we should force exit (e.g., kill self)
#[no_mangle]
pub extern "C" fn syscall_should_force_exit() -> bool {
    unsafe { 
        let result = FORCE_EXIT;
        FORCE_EXIT = false;  // Clear the flag
        result
    }
}

/// Check if we should restore parent context on exit
#[no_mangle]
pub extern "C" fn syscall_should_restore_parent() -> bool {
    if loader::has_saved_context() {
        unsafe { RESTORE_PARENT_ON_EXIT }
    } else {
        false
    }
}

/// Get the saved parent context (returns via out params)
#[no_mangle]
pub extern "C" fn syscall_get_parent_context(
    out_rip: *mut u64,
    out_rsp: *mut u64,
    out_rflags: *mut u64,
) {
    let (rip, rsp, rflags) = loader::restore_parent_context();
    unsafe {
        *out_rip = rip;
        *out_rsp = rsp;
        *out_rflags = rflags;
        RESTORE_PARENT_ON_EXIT = false;
    }
}

#[no_mangle]
pub extern "C" fn syscall_handler_ex(
    syscall_num: u64,
    arg1: u64,
    arg2: u64,
    arg3: u64,
    user_rip: u64,
    user_rsp: u64,
    user_rflags: u64,
) -> u64 {
    syscall_handler_inner(
        syscall_num,
        arg1,
        arg2,
        arg3,
        user_rip,
        user_rsp,
        user_rflags,
    )
}

#[no_mangle]
pub extern "C" fn syscall_handler(syscall_num: u64, arg1: u64, arg2: u64, arg3: u64) -> u64 {
    // Read IRET info from assembly globals
    let (user_rip, user_rsp, user_rflags) = get_saved_iret_info();
    syscall_handler_inner(
        syscall_num,
        arg1,
        arg2,
        arg3,
        user_rip,
        user_rsp,
        user_rflags,
    )
}

fn syscall_handler_inner(
    syscall_num: u64,
    arg1: u64,
    arg2: u64,
    arg3: u64,
    user_rip: u64,
    user_rsp: u64,
    user_rflags: u64,
) -> u64 {
    match syscall_num {
        SYS_EXIT => {
            let exit_code = arg1 as i32;
            log("[SYSCALL] exit(");
            log_char(b'0' + ((exit_code % 10) as u8));
            log(")\r\n");
            unsafe {
                USER_EXIT_CODE = exit_code;
            }
            // The .exit_to_kernel path in assembly will handle returning to kernel/parent
            0
        }
        SYS_WRITE => {
            let fd = arg1 as i32;
            let buf = arg2 as *const u8;
            let count = arg3 as usize;

            // Validate buffer is in user space
            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX; // Error
            }

            if fd == 1 {
                // Write to VGA
                for i in 0..count {
                    unsafe {
                        let c = *buf.add(i);
                        if c == 0 {
                            break;
                        }
                        vga::print_char(c);
                    }
                }
            } else if fd == 2 {
                // Write to serial
                for i in 0..count {
                    unsafe {
                        let c = *buf.add(i);
                        if c == 0 {
                            break;
                        }
                        log_char(c);
                    }
                }
            }

            count as u64
        }
        SYS_READ => {
            let fd = arg1 as i32;
            let buf = arg2 as *mut u8;
            let count = arg3 as usize;

            // Validate buffer is in user space
            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX; // Error
            }

            if fd == 0 {
                // Read from keyboard (stdin)
                // Enable interrupts so keyboard IRQs can fire while we wait
                unsafe {
                    core::arch::asm!("sti");
                }

                let mut bytes_read = 0;
                for i in 0..count {
                    // Wait for a key
                    let c = keyboard::getchar();
                    unsafe {
                        *buf.add(i) = c;
                    }
                    bytes_read += 1;
                    // Echo the character
                    vga::print_char(c);
                    // Stop on newline
                    if c == b'\n' {
                        break;
                    }
                }
                bytes_read as u64
            } else {
                u64::MAX // Error - only stdin supported
            }
        }
        SYS_EXEC => {
            // Execute an app: arg1 = app name ptr, arg2 = argc, arg3 = argv ptr
            let name_ptr = arg1 as *const u8;
            let argc = arg2 as usize;
            let argv = arg3 as *const *const u8;

            // Validate pointers are in user space
            if !is_valid_user_ptr(name_ptr as u64) {
                return u64::MAX;
            }

            let name = unsafe { cstr_to_str(name_ptr) };

            if loader::app_exists(name) {
                // Copy argv to kernel space before loading child app
                // (because loading child overwrites parent's user space)
                static mut KERNEL_ARGV_BUFS: [[u8; 256]; 16] = [[0u8; 256]; 16];
                static mut KERNEL_ARGV_PTRS: [*const u8; 17] = [core::ptr::null(); 17];

                let kernel_argc = argc.min(16);
                unsafe {
                    for i in 0..kernel_argc {
                        let src_ptr = *argv.add(i);
                        if !src_ptr.is_null() {
                            // Copy string to kernel buffer
                            let mut j = 0;
                            while j < 255 {
                                let c = *src_ptr.add(j);
                                KERNEL_ARGV_BUFS[i][j] = c;
                                if c == 0 {
                                    break;
                                }
                                j += 1;
                            }
                            KERNEL_ARGV_BUFS[i][255] = 0; // Ensure null termination
                            KERNEL_ARGV_PTRS[i] = KERNEL_ARGV_BUFS[i].as_ptr();
                        } else {
                            KERNEL_ARGV_PTRS[i] = core::ptr::null();
                        }
                    }
                    KERNEL_ARGV_PTRS[kernel_argc] = core::ptr::null();
                }

                // Save parent context before loading child app
                // user_rip points to instruction AFTER int 0x80, which is where we want to return
                loader::save_parent_context(user_rip, user_rsp, user_rflags);

                // Execute child app with kernel-space argv
                let result =
                    unsafe { loader::app_execute(name, kernel_argc, KERNEL_ARGV_PTRS.as_ptr()) };

                // Child app has exited. Now restore parent's code.
                if loader::has_saved_context() {
                    loader::restore_parent_code_only();
                }

                // Return child's exit code to parent
                result as u64
            } else {
                u64::MAX // App not found
            }
        }
        SYS_GETCWD => {
            // Get current working directory: arg1 = buffer ptr, arg2 = buffer size
            let buf = arg1 as *mut u8;
            let size = arg2 as usize;

            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX;
            }

            let mut temp = [0u8; 256];
            fs::get_cwd(&mut temp);

            unsafe {
                let len = strlen(temp.as_ptr());
                let copy_len = len.min(size - 1);
                for i in 0..copy_len {
                    *buf.add(i) = temp[i];
                }
                *buf.add(copy_len) = 0;
            }
            0
        }
        SYS_CHDIR => {
            // Change directory: arg1 = path ptr
            let path_ptr = arg1 as *const u8;

            if !is_valid_user_ptr(path_ptr as u64) {
                return u64::MAX;
            }

            let path = unsafe { cstr_to_str(path_ptr) };
            fs::change_dir(path) as u64
        }
        SYS_LISTDIR => {
            // List directory: arg1 = path ptr (or null for cwd), arg2 = buffer ptr, arg3 = buffer size
            let path_ptr = arg1 as *const u8;
            let buf = arg2 as *mut u8;
            let size = arg3 as usize;

            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX;
            }

            let path = if path_ptr.is_null() || !is_valid_user_ptr(path_ptr as u64) {
                let mut cwd = [0u8; 256];
                fs::get_cwd(&mut cwd);
                cstr_to_str(cwd.as_ptr())
            } else {
                unsafe { cstr_to_str(path_ptr) }
            };

            let mut temp = [0u8; 1024];
            let result = fs::list_dir(path, &mut temp);

            if result == 0 {
                unsafe {
                    let len = strlen(temp.as_ptr());
                    let copy_len = len.min(size - 1);
                    for i in 0..copy_len {
                        *buf.add(i) = temp[i];
                    }
                    *buf.add(copy_len) = 0;
                }
            }
            result as u64
        }
        SYS_LISTAPPS => {
            // List apps: arg1 = buffer ptr, arg2 = buffer size
            let buf = arg1 as *mut u8;
            let size = arg2 as usize;

            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX;
            }

            let mut temp = [0u8; 1024];
            let result = loader::app_list(&mut temp);

            if result == 0 {
                unsafe {
                    let len = strlen(temp.as_ptr());
                    let copy_len = len.min(size - 1);
                    for i in 0..copy_len {
                        *buf.add(i) = temp[i];
                    }
                    *buf.add(copy_len) = 0;
                }
            }
            result as u64
        }
        SYS_APPEXISTS => {
            // Check if app exists: arg1 = app name ptr
            let name_ptr = arg1 as *const u8;

            if !is_valid_user_ptr(name_ptr as u64) {
                return 0;
            }

            let name = unsafe { cstr_to_str(name_ptr) };
            if loader::app_exists(name) {
                1
            } else {
                0
            }
        }
        SYS_READLINE => {
            // Read a line: arg1 = buffer ptr, arg2 = buffer size
            let buf = arg1 as *mut u8;
            let size = arg2 as usize;

            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX;
            }

            // Enable interrupts for keyboard
            unsafe {
                core::arch::asm!("sti");
            }

            // Use kernel's readline function
            let mut temp = [0u8; 256];
            keyboard::readline(&mut temp, size.min(256));

            // Copy to user buffer
            let len = unsafe {
                let len = strlen(temp.as_ptr());
                let copy_len = len.min(size - 1);
                for i in 0..copy_len {
                    *buf.add(i) = temp[i];
                }
                *buf.add(copy_len) = 0;
                copy_len
            };
            len as u64 // Return the length
        }
        SYS_SETCOLOR => {
            // Set VGA color: arg1 = foreground, arg2 = background
            let fg = arg1 as u8;
            let bg = arg2 as u8;

            // Map to VGA colors (0-15 range)
            let fg_color = match fg {
                0 => vga::Color::Black,
                1 => vga::Color::Blue,
                2 => vga::Color::Green,
                3 => vga::Color::Cyan,
                4 => vga::Color::Red,
                5 => vga::Color::Magenta,
                6 => vga::Color::Brown,
                7 => vga::Color::LightGray,
                8 => vga::Color::DarkGray,
                9 => vga::Color::LightBlue,
                10 => vga::Color::LightGreen,
                11 => vga::Color::LightCyan,
                12 => vga::Color::LightRed,
                13 => vga::Color::LightMagenta,
                14 => vga::Color::Yellow,
                _ => vga::Color::White,
            };

            let bg_color = match bg {
                0 => vga::Color::Black,
                1 => vga::Color::Blue,
                2 => vga::Color::Green,
                3 => vga::Color::Cyan,
                4 => vga::Color::Red,
                5 => vga::Color::Magenta,
                6 => vga::Color::Brown,
                7 => vga::Color::LightGray,
                _ => vga::Color::Black,
            };

            vga::set_color(fg_color, bg_color);
            0
        }
        SYS_CLEAR => {
            // Clear screen
            vga::clear();
            0
        }
        SYS_READFILE => {
            // Read file: arg1 = path ptr, arg2 = buffer ptr, arg3 = buffer size
            let path_ptr = arg1 as *const u8;
            let buf = arg2 as *mut u8;
            let size = arg3 as usize;

            if !is_valid_user_ptr(path_ptr as u64) {
                return u64::MAX;
            }
            if !is_valid_user_ptr(buf as u64) {
                return u64::MAX;
            }

            let path = unsafe { cstr_to_str(path_ptr) };
            let mut temp = [0u8; 4096];
            let result = fs::read_file(path, &mut temp);

            if result >= 0 {
                let copy_len = (result as usize).min(size - 1);
                unsafe {
                    for i in 0..copy_len {
                        *buf.add(i) = temp[i];
                    }
                    *buf.add(copy_len) = 0;
                }
                copy_len as u64
            } else {
                u64::MAX
            }
        }
        SYS_WRITEFILE => {
            // Write/create file: arg1 = path ptr, arg2 = content ptr
            let path_ptr = arg1 as *const u8;
            let content_ptr = arg2 as *const u8;

            if !is_valid_user_ptr(path_ptr as u64) {
                return u64::MAX;
            }
            if !is_valid_user_ptr(content_ptr as u64) {
                return u64::MAX;
            }

            let path = unsafe { cstr_to_str(path_ptr) };
            let content = unsafe { cstr_to_str(content_ptr) };

            fs::create_file(path, content) as u64
        }
        SYS_MKDIR => {
            // Create directory: arg1 = path ptr
            let path_ptr = arg1 as *const u8;

            if !is_valid_user_ptr(path_ptr as u64) {
                return u64::MAX;
            }

            let path = unsafe { cstr_to_str(path_ptr) };
            fs::create_dir(path) as u64
        }
        SYS_DELETE => {
            // Delete file/dir: arg1 = path ptr
            let path_ptr = arg1 as *const u8;

            if !is_valid_user_ptr(path_ptr as u64) {
                return u64::MAX;
            }

            let path = unsafe { cstr_to_str(path_ptr) };
            fs::delete(path) as u64
        }
        SYS_EXISTS => {
            // Check if path exists: arg1 = path ptr
            let path_ptr = arg1 as *const u8;

            if !is_valid_user_ptr(path_ptr as u64) {
                return u64::MAX;
            }

            let path = unsafe { cstr_to_str(path_ptr) };
            if fs::exists(path) {
                1
            } else {
                0
            }
        }
        SYS_SLEEP => {
            // Sleep for milliseconds: arg1 = milliseconds
            // This yields to other processes while sleeping
            let ms = arg1;
            log("[SYSCALL] sleep(");
            log_dec(ms as usize);
            log(")\r\n");
            
            // Calculate wake time
            let wake_tick = timer::get_ticks() + (ms / timer::MS_PER_TICK as u64);
            
            let current = process::current_pid();
            if current != 0 {
                // Set wake time and block process
                if let Some(proc) = process::get_process_mut(current) {
                    proc.wake_tick = wake_tick;
                }
                process::block_process(current);
                
                // Yield to scheduler - this saves our kernel state and switches
                // to another process. Timer will wake us when wake_tick passes.
                scheduler::yield_to_scheduler();
                
                // We return here after being woken up and switched back
                if let Some(proc) = process::get_process_mut(current) {
                    proc.wake_tick = 0;
                }
            }
            
            0 // Return 0 on completion
        }
        SYS_GETPID => {
            // Get current process ID
            process::current_pid() as u64
        }
        SYS_SPAWN => {
            // Spawn app in background: arg1 = app name ptr
            // Returns PID on success, 0 on failure
            let name_ptr = arg1 as *const u8;
            
            if !is_valid_user_ptr(name_ptr as u64) {
                return 0;
            }
            
            let name = unsafe { cstr_to_str(name_ptr) };
            
            if loader::app_exists(name) {
                log("[SYSCALL] spawn(");
                log(name);
                log(")\r\n");
                
                // Spawn as background process
                let pid = loader::spawn_background(name);
                pid as u64
            } else {
                0
            }
        }
        SYS_KILL => {
            // Kill process: arg1 = pid or name ptr, arg2 = 0 for pid, 1 for name
            let by_name = arg2 != 0;
            let current = process::current_pid();
            
            if by_name {
                // Kill by name
                let name_ptr = arg1 as *const u8;
                if !is_valid_user_ptr(name_ptr as u64) {
                    return u64::MAX;
                }
                let name = unsafe { cstr_to_str(name_ptr) };
                log("[SYSCALL] kill by name: ");
                log(name);
                log("\r\n");
                
                // Check if killing self by name
                if let Some(proc) = process::get_process(current) {
                    let mut matches = true;
                    let name_bytes = name.as_bytes();
                    for (i, &b) in name_bytes.iter().enumerate() {
                        if i >= proc.name.len() || proc.name[i] != b {
                            matches = false;
                            break;
                        }
                    }
                    if matches && (name_bytes.len() >= proc.name.len() || proc.name[name_bytes.len()] == 0) {
                        // Killing self - trigger exit instead
                        log("[SYSCALL] kill self by name, triggering exit\r\n");
                        unsafe {
                            USER_EXIT_CODE = -9;
                            FORCE_EXIT = true;
                        }
                        return 0;
                    }
                }
                
                kill_by_name(name) as u64
            } else {
                // Kill by PID
                let pid = arg1 as usize;
                log("[SYSCALL] kill pid ");
                log_dec(pid);
                log("\r\n");
                
                // Check if killing self
                if pid == current {
                    log("[SYSCALL] kill self, triggering exit\r\n");
                    unsafe {
                        USER_EXIT_CODE = -9;
                        FORCE_EXIT = true;
                    }
                    return 0;
                }
                
                if pid > 0 && pid < MAX_PROCESSES {
                    if let Some(proc) = process::get_process_mut(pid) {
                        if proc.state != ProcessState::Free {
                            proc.state = ProcessState::Zombie;
                            proc.exit_code = -9; // SIGKILL
                            process::destroy_process(pid);
                            return 0;
                        }
                    }
                }
                u64::MAX
            }
        }
        SYS_PS => {
            // List processes: arg1 = buffer ptr, arg2 = buffer size
            let user_buf = arg1;
            let size = arg2 as usize;
            
            log("[PS] Starting, user_buf=");
            log_dec(user_buf as usize);
            log(" size=");
            log_dec(size);
            log("\r\n");
            
            if !is_valid_user_ptr(user_buf) {
                log("[PS] Invalid user ptr!\r\n");
                return u64::MAX;
            }
            
            // Use a kernel-side buffer first
            let mut kbuf = [0u8; 1024];
            let mut offset = 0usize;
            let max_size = size.min(1024);
            
            for pid in 1..MAX_PROCESSES {
                if let Some(proc) = process::get_process(pid) {
                    if proc.state != ProcessState::Free && proc.state != ProcessState::Zombie {
                        // Format: "PID   NAME            STATE\n" (aligned columns)
                        // PID column: 6 chars, NAME column: 16 chars, STATE: rest
                        let pid_str = format_num(pid);
                        let state_str = match proc.state {
                            ProcessState::Ready => "ready",
                            ProcessState::Running => "running",
                            ProcessState::Blocked => "blocked",
                            _ => "?",
                        };
                        
                        // Copy PID (left-aligned in 6 char column)
                        let pid_len = pid_str.len();
                        for b in pid_str.as_bytes() {
                            if offset < max_size - 1 {
                                kbuf[offset] = *b;
                                offset += 1;
                            }
                        }
                        // Pad to 6 chars
                        for _ in pid_len..6 {
                            if offset < max_size - 1 {
                                kbuf[offset] = b' ';
                                offset += 1;
                            }
                        }
                        
                        // Copy name (left-aligned in 16 char column)
                        let mut name_len = 0;
                        for &b in &proc.name {
                            if b == 0 { break; }
                            if offset < max_size - 1 {
                                kbuf[offset] = b;
                                offset += 1;
                                name_len += 1;
                            }
                        }
                        // Pad to 16 chars
                        for _ in name_len..16 {
                            if offset < max_size - 1 {
                                kbuf[offset] = b' ';
                                offset += 1;
                            }
                        }
                        
                        // Copy state
                        for b in state_str.as_bytes() {
                            if offset < max_size - 1 {
                                kbuf[offset] = *b;
                                offset += 1;
                            }
                        }
                        
                        // Newline
                        if offset < max_size - 1 {
                            kbuf[offset] = b'\n';
                            offset += 1;
                        }
                    }
                }
            }
            
            // Null terminate
            if offset < max_size {
                kbuf[offset] = 0;
            }
            
            log("[PS] Buffer filled, offset=");
            log_dec(offset);
            log(" first=");
            log_char(kbuf[0]);
            log_char(kbuf[1]);
            log_char(kbuf[2]);
            log_char(kbuf[3]);
            log("\r\n");
            
            // Copy to user space using proper page table translation
            let current_pid = process::current_pid();
            log("[PS] copy_to_user pid=");
            log_dec(current_pid);
            log(" user_buf=0x");
            log_hex(user_buf);
            log(" len=");
            log_dec(offset + 1);
            log("\r\n");
            crate::paging::copy_to_user(current_pid, user_buf, kbuf.as_ptr(), offset + 1);
            log("[PS] copy_to_user returned\r\n");
            
            offset as u64
        }
        SYS_GETTIME => {
            // Get system uptime in milliseconds
            timer::get_uptime_ms()
        }
        SYS_YIELD => {
            // Yield CPU - just return immediately to userspace
            // Timer preemption will handle switching when we're back in user mode
            0
        }
        SYS_HASKEY => {
            // Check if keyboard has a key available (non-blocking)
            if keyboard::has_key() { 1 } else { 0 }
        }
        SYS_TRYREAD => {
            // Non-blocking read from keyboard - returns 0 if no key, doesn't echo
            // arg1 = fd (must be 0 for stdin)
            let fd = arg1 as i32;
            if fd == 0 {
                let c = keyboard::try_getchar();
                c as u64
            } else {
                0
            }
        }
        SYS_GETTICKS => {
            // Get raw tick count for sleep polling
            timer::get_ticks()
        }
        _ => {
            log("[SYSCALL] Unknown: ");
            log_dec(syscall_num as usize);
            log("\r\n");
            u64::MAX
        }
    }
}

/// Kill all processes with matching name
fn kill_by_name(name: &str) -> i32 {
    let mut killed = 0;
    for pid in 1..MAX_PROCESSES {
        if let Some(proc) = process::get_process_mut(pid) {
            if proc.state != ProcessState::Free && proc.state != ProcessState::Zombie {
                // Compare name
                let proc_name = cstr_to_str(proc.name.as_ptr());
                if proc_name == name {
                    proc.state = ProcessState::Zombie;
                    proc.exit_code = -9;
                    process::destroy_process(pid);
                    killed += 1;
                }
            }
        }
    }
    if killed > 0 { 0 } else { -1 }
}

/// Format a number as string (simple implementation)
fn format_num(n: usize) -> &'static str {
    static mut BUF: [u8; 16] = [0; 16];
    unsafe {
        let mut num = n;
        let mut i = 15;
        
        if num == 0 {
            BUF[i] = b'0';
            return core::str::from_utf8_unchecked(&BUF[i..i+1]);
        }
        
        while num > 0 && i > 0 {
            BUF[i] = b'0' + (num % 10) as u8;
            num /= 10;
            i -= 1;
        }
        
        // Return slice from first digit to last digit (excluding any trailing null)
        // i+1 is the first digit, find where digits end
        let start = i + 1;
        let mut end = start;
        while end < 16 && BUF[end] >= b'0' && BUF[end] <= b'9' {
            end += 1;
        }
        core::str::from_utf8_unchecked(&BUF[start..end])
    }
}

pub fn init() {
    log("[SYSCALL] Syscall handler initialized\r\n");
}
