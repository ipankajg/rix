// Keyboard driver
use crate::process;
use crate::scheduler;
use crate::vga;
use crate::io::{log, log_dec};
use crate::loader;

const KEYBOARD_BUFFER_SIZE: usize = 256;

static mut KEYBOARD_BUFFER: [u8; KEYBOARD_BUFFER_SIZE] = [0; KEYBOARD_BUFFER_SIZE];
static mut BUFFER_READ_POS: usize = 0;
static mut BUFFER_WRITE_POS: usize = 0;

// Process waiting for keyboard input (0 = none)
static mut WAITING_PID: usize = 0;

// Scancode to ASCII mapping (US keyboard layout)
const SCANCODE_TO_ASCII: [u8; 128] = [
    0, 27, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'0', b'-', b'=', b'\x08', b'\t',
    b'q', b'w', b'e', b'r', b't', b'y', b'u', b'i', b'o', b'p', b'[', b']', b'\n', 0, b'a', b's',
    b'd', b'f', b'g', b'h', b'j', b'k', b'l', b';', b'\'', b'`', 0, b'\\', b'z', b'x', b'c', b'v',
    b'b', b'n', b'm', b',', b'.', b'/', 0, b'*', 0, b' ', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, // 8 more zeros to reach 128 elements
];

const SCANCODE_TO_ASCII_SHIFT: [u8; 128] = [
    0, 27, b'!', b'@', b'#', b'$', b'%', b'^', b'&', b'*', b'(', b')', b'_', b'+', b'\x08', b'\t',
    b'Q', b'W', b'E', b'R', b'T', b'Y', b'U', b'I', b'O', b'P', b'{', b'}', b'\n', 0, b'A', b'S',
    b'D', b'F', b'G', b'H', b'J', b'K', b'L', b':', b'"', b'~', 0, b'|', b'Z', b'X', b'C', b'V',
    b'B', b'N', b'M', b'<', b'>', b'?', 0, b'*', 0, b' ', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, // 8 more zeros to reach 128 elements
];

static mut SHIFT_PRESSED: bool = false;
static mut CTRL_PRESSED: bool = false;

// Flag set by keyboard IRQ when Ctrl+C is pressed and a foreground process is running
// The assembly handler checks this to determine if it should kill the process
static mut CTRL_C_KILL_PENDING: bool = false;

// PID of process to kill (set when Ctrl+C is detected)
static mut CTRL_C_KILL_PID: usize = 0;

/// Check if a Ctrl+C kill is pending (called from assembly)
#[no_mangle]
pub extern "C" fn keyboard_ctrl_c_pending() -> bool {
    unsafe { CTRL_C_KILL_PENDING }
}

/// Get the PID to kill (called from assembly)
#[no_mangle]
pub extern "C" fn keyboard_get_kill_pid() -> usize {
    unsafe { CTRL_C_KILL_PID }
}

/// Clear the Ctrl+C kill pending flag (called from assembly after handling)
#[no_mangle]
pub extern "C" fn keyboard_clear_ctrl_c() {
    unsafe { 
        CTRL_C_KILL_PENDING = false;
        CTRL_C_KILL_PID = 0;
    }
}

/// Find the foreground process that can be killed by Ctrl+C
/// Returns the PID if found, 0 otherwise
/// 
/// A killable foreground process is one that:
/// 1. Has a parent waiting for it (saved in loader's parent stack)
/// 2. Is not a background process
fn find_killable_foreground_process() -> usize {
    // Check if there's a saved parent context - this means a foreground
    // child process is running (or blocked/sleeping)
    if !loader::has_saved_context() {
        return 0;  // No foreground process
    }
    
    // Find the child process by looking for a non-background process
    // whose parent is waiting for it
    // We iterate through processes to find one that matches
    for pid in 1..process::MAX_PROCESSES {
        if let Some(proc) = process::get_process(pid) {
            // Check if this process is not background and has state Ready/Running/Blocked
            if !proc.is_background && 
               (proc.state == process::ProcessState::Ready || 
                proc.state == process::ProcessState::Running ||
                proc.state == process::ProcessState::Blocked) {
                // This is likely the foreground process
                // Check it has a parent (not kernel)
                if proc.parent_pid > 0 {
                    return pid;
                }
            }
        }
    }
    
    0
}

/// Kill the foreground process due to Ctrl+C
/// This is called from the keyboard IRQ handler when Ctrl+C is detected
/// Returns true if a process was killed
#[no_mangle]
pub extern "C" fn keyboard_kill_foreground() -> bool {
    unsafe {
        if !CTRL_C_KILL_PENDING || CTRL_C_KILL_PID == 0 {
            return false;
        }
        
        let pid = CTRL_C_KILL_PID;
        log("[KEYBOARD] Killing foreground process ");
        log_dec(pid);
        log("\r\n");
        
        // Get parent PID before destroying process
        let parent_pid = process::get_parent_pid(pid);
        
        // Exit and destroy the process (exit code -2 = killed by signal)
        process::exit_process(pid, -2);
        process::destroy_process(pid);
        
        // Clear the kill flag
        CTRL_C_KILL_PENDING = false;
        CTRL_C_KILL_PID = 0;
        
        // Clear keyboard buffer
        clear_buffer();
        
        // Unblock the parent if it was blocked waiting for this child
        if parent_pid > 0 {
            process::unblock_process(parent_pid);
            process::set_current(parent_pid);
        }
        
        // NOTE: We do NOT call restore_parent_and_setup_return() here.
        // The assembly code will jump to usermode_return which handles
        // popping the saved context and returning to the parent.
        
        true
    }
}

pub fn init() {
    unsafe {
        BUFFER_READ_POS = 0;
        BUFFER_WRITE_POS = 0;
        
        // Flush the keyboard controller's buffer
        // This clears any keys pressed during boot before interrupts were enabled
        flush_keyboard_buffer();
    }
}

/// Clear the software keyboard buffer
/// Call this before starting a new foreground process to clear stale input
pub fn clear_buffer() {
    unsafe {
        BUFFER_READ_POS = 0;
        BUFFER_WRITE_POS = 0;
        
        // Also clear the hardware buffer
        flush_keyboard_buffer();
    }
}

/// Flush the keyboard controller's hardware buffer
/// This reads and discards any pending scancodes from the keyboard controller
unsafe fn flush_keyboard_buffer() {
    // Read status register (port 0x64) and check bit 0 (output buffer full)
    // Keep reading from port 0x60 until the buffer is empty
    for _ in 0..16 {
        // Small delay to let the controller settle
        for _ in 0..1000 {
            core::arch::asm!("nop");
        }
        
        // Check if output buffer has data (bit 0 of status register)
        let status: u8;
        core::arch::asm!("in al, 0x64", out("al") status, options(nomem, nostack));
        
        if status & 0x01 == 0 {
            // Buffer is empty, we're done
            break;
        }
        
        // Read and discard the scancode
        let _scancode: u8;
        core::arch::asm!("in al, 0x60", out("al") _scancode, options(nomem, nostack));
    }
}

#[no_mangle]
pub extern "C" fn keyboard_irq_callback(scancode: u8) {
    // Handle modifier keys
    if scancode == 0x2A || scancode == 0x36 {
        unsafe {
            SHIFT_PRESSED = true;
        }
        return;
    }
    if scancode == 0xAA || scancode == 0xB6 {
        unsafe {
            SHIFT_PRESSED = false;
        }
        return;
    }
    if scancode == 0x1D {
        unsafe {
            CTRL_PRESSED = true;
        }
        return;
    }
    if scancode == 0x9D {
        unsafe {
            CTRL_PRESSED = false;
        }
        return;
    }

    // Ignore key release events
    if scancode & 0x80 != 0 {
        return;
    }

    // Handle Ctrl+C: kill foreground process
    // Scancode 0x2E is 'C' key
    if scancode == 0x2E {
        unsafe {
            if CTRL_PRESSED {
                let kill_pid = find_killable_foreground_process();
                if kill_pid != 0 {
                    log("[KEYBOARD] Ctrl+C detected - killing PID ");
                    log_dec(kill_pid);
                    log("\r\n");
                    CTRL_C_KILL_PID = kill_pid;
                    CTRL_C_KILL_PENDING = true;
                    // Don't buffer this keypress - it's consumed by the kill
                    return;
                }
            }
        }
    }

    // Convert scancode to ASCII
    let ascii = unsafe {
        if SHIFT_PRESSED {
            SCANCODE_TO_ASCII_SHIFT[scancode as usize]
        } else {
            SCANCODE_TO_ASCII[scancode as usize]
        }
    };

    if ascii != 0 {
        unsafe {
            let next_pos = (BUFFER_WRITE_POS + 1) % KEYBOARD_BUFFER_SIZE;
            if next_pos != BUFFER_READ_POS {
                KEYBOARD_BUFFER[BUFFER_WRITE_POS] = ascii;
                BUFFER_WRITE_POS = next_pos;
                
                // Wake up any process waiting for keyboard input
                if WAITING_PID != 0 {
                    process::unblock_process(WAITING_PID);
                    WAITING_PID = 0;
                }
            }
        }
    }
}

pub fn has_key() -> bool {
    unsafe { BUFFER_READ_POS != BUFFER_WRITE_POS }
}

/// Non-blocking getchar - returns 0 if no key available
pub fn try_getchar() -> u8 {
    if !has_key() {
        return 0;
    }
    unsafe {
        let c = KEYBOARD_BUFFER[BUFFER_READ_POS];
        BUFFER_READ_POS = (BUFFER_READ_POS + 1) % KEYBOARD_BUFFER_SIZE;
        c
    }
}

pub fn getchar() -> u8 {
    loop {
        // Check if there's already a key in the buffer
        if has_key() {
            unsafe {
                let c = KEYBOARD_BUFFER[BUFFER_READ_POS];
                BUFFER_READ_POS = (BUFFER_READ_POS + 1) % KEYBOARD_BUFFER_SIZE;
                return c;
            }
        }
        
        // No key available - block this process and yield to scheduler
        let current = process::current_pid();
        if current != 0 {
            // User process - block it and yield
            unsafe {
                WAITING_PID = current;
            }
            process::block_process(current);
            
            // Yield to scheduler - this will switch to another process
            // When we're woken up by keyboard_irq_callback, we'll continue here
            scheduler::yield_to_scheduler();
        } else {
            // Kernel-mode blocking is simple: enable interrupts and halt
            // The keyboard IRQ will wake us when a key is pressed
            unsafe {
                core::arch::asm!("sti; hlt");
            }
        }
    }
}

pub fn readline(buffer: &mut [u8], max_len: usize) {
    let mut pos = 0;

    loop {
        let c = getchar();

        if c == b'\n' {
            vga::print_char(b'\n');
            if pos < max_len {
                buffer[pos] = 0;
            }
            break;
        } else if c == b'\x08' {
            // Backspace
            if pos > 0 {
                pos -= 1;
                vga::backspace();
            }
        } else if c >= 32 && c < 127 {
            if pos < max_len - 1 {
                buffer[pos] = c;
                pos += 1;
                vga::print_char(c);
            }
        }
    }
}
