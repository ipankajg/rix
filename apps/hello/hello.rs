#![no_std]
#![no_main]

#[path = "../userlib.rs"]
mod userlib;

use userlib::{exit, print};

#[no_mangle]
pub extern "C" fn _start(_argc: i32, _argv: *const *const u8, _api_ptr: usize) -> i32 {
    print("Hello from user mode!\n");
    print("This program is running in ring 3.\n");
    print("Syscalls work! Exiting now...\n");
    exit(0);
}
