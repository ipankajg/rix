#![no_std]
#![no_main]

#[path = "../userlib.rs"]
mod userlib;

use userlib::{exit, print, read_char};

#[no_mangle]
pub extern "C" fn _start(_argc: i32, _argv: *const *const u8, _api_ptr: usize) -> i32 {
    print("\nUCRASH - User Mode Crash Tester\n");
    print("================================\n\n");
    print("Select a crash type to trigger:\n\n");
    print("  0 - Divide by zero (#DE)\n");
    print("  1 - Invalid opcode (#UD)\n");
    print("  2 - General protection fault (#GP)\n");
    print("  3 - Page fault - read (#PF)\n");
    print("  4 - Page fault - write (#PF)\n");
    print("  5 - Breakpoint (#BP)\n");
    print("  6 - Overflow (#OF)\n");
    print("  q - Quit\n\n");
    print("Enter your choice: ");

    // Read user input
    let choice = read_char();
    print("\n\n");

    match choice {
        b'0' => {
            // Divide by zero - Exception #DE (0)
            print("Triggering: Divide by zero (#DE)\n\n");
            unsafe {
                core::arch::asm!(
                    "mov eax, 42",
                    "xor edx, edx",
                    "xor ecx, ecx",
                    "div ecx",
                    out("eax") _,
                    out("edx") _,
                    out("ecx") _,
                );
            }
        }
        b'1' => {
            // Invalid opcode - Exception #UD (6)
            print("Triggering: Invalid opcode (#UD)\n\n");
            unsafe {
                core::arch::asm!("ud2");
            }
        }
        b'2' => {
            // General protection fault - Exception #GP (13)
            print("Triggering: General protection fault (#GP)\n\n");
            unsafe {
                core::arch::asm!("hlt"); // HLT is privileged
            }
        }
        b'3' => {
            // Page fault (read) - Exception #PF (14)
            print("Triggering: Page fault - read (#PF)\n\n");
            unsafe {
                let ptr = 0xDEADBEEF as *const i32;
                let _ = core::ptr::read_volatile(ptr);
            }
        }
        b'4' => {
            // Page fault (write) - Exception #PF (14)
            print("Triggering: Page fault - write (#PF)\n\n");
            unsafe {
                let ptr = 0xBADCAFE as *mut i32;
                core::ptr::write_volatile(ptr, 42);
            }
        }
        b'5' => {
            // Breakpoint - Exception #BP (3)
            print("Triggering: Breakpoint (#BP)\n\n");
            unsafe {
                core::arch::asm!("int 3");
            }
        }
        b'6' => {
            // Overflow - Exception #OF (4)
            print("Triggering: Overflow (#OF)\n\n");
            unsafe {
                core::arch::asm!("int 4"); // Manual overflow interrupt
            }
        }
        b'q' | b'Q' => {
            print("Exiting without crash.\n");
            exit(0);
        }
        _ => {
            print("Invalid choice! Exiting.\n");
            exit(1);
        }
    }

    // Should never reach here if crash occurred
    print("\nERROR: Expected crash did not occur!\n");
    exit(1);
}
