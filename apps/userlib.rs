//! RIX User Library - Common syscall wrappers for user mode applications

#![allow(dead_code)]

use core::panic::PanicInfo;

// Syscall numbers (must match kernel)
pub const SYS_EXIT: u64 = 0;
pub const SYS_WRITE: u64 = 1;
pub const SYS_READ: u64 = 2;
pub const SYS_EXEC: u64 = 3;
pub const SYS_GETCWD: u64 = 4;
pub const SYS_CHDIR: u64 = 5;
pub const SYS_LISTDIR: u64 = 6;
pub const SYS_LISTAPPS: u64 = 7;
pub const SYS_APPEXISTS: u64 = 8;
pub const SYS_READLINE: u64 = 9;
pub const SYS_SETCOLOR: u64 = 10;
pub const SYS_CLEAR: u64 = 11;
pub const SYS_READFILE: u64 = 12;
pub const SYS_WRITEFILE: u64 = 13;
pub const SYS_MKDIR: u64 = 14;
pub const SYS_DELETE: u64 = 15;
pub const SYS_EXISTS: u64 = 16;
// New syscalls for multitasking
pub const SYS_SLEEP: u64 = 17;
pub const SYS_GETPID: u64 = 18;
pub const SYS_SPAWN: u64 = 19;
pub const SYS_KILL: u64 = 20;
pub const SYS_PS: u64 = 21;
pub const SYS_GETTIME: u64 = 22;
pub const SYS_YIELD: u64 = 23;
pub const SYS_HASKEY: u64 = 24;
pub const SYS_TRYREAD: u64 = 25;
pub const SYS_GETTICKS: u64 = 26;

// VGA Colors
pub const COLOR_BLACK: u8 = 0;
pub const COLOR_BLUE: u8 = 1;
pub const COLOR_GREEN: u8 = 2;
pub const COLOR_CYAN: u8 = 3;
pub const COLOR_RED: u8 = 4;
pub const COLOR_MAGENTA: u8 = 5;
pub const COLOR_BROWN: u8 = 6;
pub const COLOR_LIGHT_GRAY: u8 = 7;
pub const COLOR_DARK_GRAY: u8 = 8;
pub const COLOR_LIGHT_BLUE: u8 = 9;
pub const COLOR_LIGHT_GREEN: u8 = 10;
pub const COLOR_LIGHT_CYAN: u8 = 11;
pub const COLOR_LIGHT_RED: u8 = 12;
pub const COLOR_PINK: u8 = 13;
pub const COLOR_YELLOW: u8 = 14;
pub const COLOR_WHITE: u8 = 15;

/// Panic handler for user mode applications
#[panic_handler]
pub fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

/// Exit the program with the given code
pub fn exit(code: i32) -> ! {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") SYS_EXIT,
            in("rdi") code as u64,
            options(noreturn)
        );
    }
}

/// Write to a file descriptor
pub fn write(fd: i32, buf: *const u8, count: usize) -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_WRITE => ret,
            in("rdi") fd as u64,
            in("rsi") buf as u64,
            in("rdx") count as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret
}

/// Read from a file descriptor
pub fn read(fd: i32, buf: *mut u8, count: usize) -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_READ => ret,
            in("rdi") fd as u64,
            in("rsi") buf as u64,
            in("rdx") count as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret
}

/// Print a string to stdout
pub fn print(s: &str) {
    write(1, s.as_ptr(), s.len());
}

/// Print a single char to serial (fd=2) for debugging
pub fn debug_char(c: u8) {
    write(2, &c as *const u8, 1);
}

/// Print a null-terminated C string
pub fn print_cstr(s: *const u8) {
    let mut len = 0;
    unsafe {
        while *s.add(len) != 0 {
            len += 1;
        }
    }
    write(1, s, len);
}

/// Read a single character from stdin
pub fn read_char() -> u8 {
    let mut buf: [u8; 1] = [0];
    read(0, buf.as_mut_ptr(), 1);
    buf[0]
}

/// Execute an app
pub fn exec(name: *const u8, argc: usize, argv: *const *const u8) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_EXEC => ret,
            in("rdi") name as u64,
            in("rsi") argc as u64,
            in("rdx") argv as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Get current working directory
pub fn getcwd(buf: *mut u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_GETCWD => ret,
            in("rdi") buf as u64,
            in("rsi") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Change directory
pub fn chdir(path: *const u8) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_CHDIR => ret,
            in("rdi") path as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// List directory contents
pub fn listdir(path: *const u8, buf: *mut u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_LISTDIR => ret,
            in("rdi") path as u64,
            in("rsi") buf as u64,
            in("rdx") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// List available apps
pub fn listapps(buf: *mut u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_LISTAPPS => ret,
            in("rdi") buf as u64,
            in("rsi") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Check if an app exists
pub fn appexists(name: *const u8) -> bool {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_APPEXISTS => ret,
            in("rdi") name as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret != 0
}

/// Read a line from stdin
pub fn readline(buf: *mut u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_READLINE => ret,
            in("rdi") buf as u64,
            in("rsi") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Set VGA text color
pub fn set_color(fg: u8, bg: u8) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") SYS_SETCOLOR,
            in("rdi") fg as u64,
            in("rsi") bg as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
}

/// Clear the screen
pub fn clear() {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") SYS_CLEAR,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
}

/// Helper to get string length
pub fn strlen(s: *const u8) -> usize {
    let mut len = 0;
    unsafe {
        while *s.add(len) != 0 {
            len += 1;
        }
    }
    len
}

/// Helper to convert byte slice to str
pub fn cstr_to_str(s: *const u8) -> &'static str {
    let len = strlen(s);
    unsafe {
        let slice = core::slice::from_raw_parts(s, len);
        core::str::from_utf8_unchecked(slice)
    }
}

/// Read contents of a file
pub fn readfile(path: *const u8, buf: *mut u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_READFILE => ret,
            in("rdi") path as u64,
            in("rsi") buf as u64,
            in("rdx") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Write contents to a file
pub fn writefile(path: *const u8, data: *const u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_WRITEFILE => ret,
            in("rdi") path as u64,
            in("rsi") data as u64,
            in("rdx") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Create a directory
pub fn mkdir(path: *const u8) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_MKDIR => ret,
            in("rdi") path as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Delete a file or directory
pub fn delete(path: *const u8) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_DELETE => ret,
            in("rdi") path as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Check if a file or directory exists
pub fn exists(path: *const u8) -> bool {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_EXISTS => ret,
            in("rdi") path as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret != 0
}

/// Sleep for the given number of milliseconds
/// This is now a blocking syscall - the kernel will block the process
/// and wake it when the time has elapsed.
pub fn sleep(ms: u64) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_SLEEP => _,
            in("rdi") ms,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
}

/// Get current tick count (for sleep polling)
pub fn getticks() -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_GETTICKS => ret,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret
}

/// Get current process ID
pub fn getpid() -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_GETPID => ret,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret
}

/// Spawn an app in the background, returns PID or 0 on failure
pub fn spawn(name: *const u8) -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_SPAWN => ret,
            in("rdi") name as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret
}

/// Kill a process by PID
pub fn kill_pid(pid: u64) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_KILL => ret,
            in("rdi") pid,
            in("rsi") 0u64,  // 0 = by PID
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Kill all processes with the given name
pub fn kill_name(name: *const u8) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_KILL => ret,
            in("rdi") name as u64,
            in("rsi") 1u64,  // 1 = by name
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// List running processes into buffer
pub fn ps(buf: *mut u8, size: usize) -> i64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_PS => ret,
            in("rdi") buf as u64,
            in("rsi") size as u64,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as i64
}

/// Get system uptime in milliseconds
pub fn gettime() -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_GETTIME => ret,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret
}

/// Yield CPU to allow other processes to run
pub fn yield_cpu() {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") SYS_YIELD,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
}

/// Check if keyboard has a key available (non-blocking)
pub fn has_key() -> bool {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_HASKEY => ret,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret != 0
}

/// Non-blocking read char - returns 0 if no key available, doesn't echo
pub fn try_read_char() -> u8 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") SYS_TRYREAD => ret,
            in("rdi") 0u64, // fd = 0 (stdin)
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    ret as u8
}
