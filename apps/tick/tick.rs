//! Tick - Prints "tick" every 2 seconds for 10 seconds
//! A simple background task to demonstrate preemptive multitasking

#![no_std]
#![no_main]

#[path = "../userlib.rs"]
mod userlib;

use userlib::*;

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    // Print startup message
    print("tick started (will run for 10 seconds)\n");
    
    // Loop 5 times, printing "tick" every 2 seconds (10 seconds total)
    for _ in 0..5 {
        set_color(COLOR_LIGHT_CYAN, COLOR_BLACK);
        print("tick\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
        sleep(2000);  // Sleep for 2000ms = 2 seconds
    }
    
    print("tick finished\n");
    exit(0);
}
