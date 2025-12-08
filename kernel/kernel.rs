#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

mod fs;
mod io;
mod keyboard;
mod kshell;
mod loader;
mod paging;
mod process;
mod scheduler;
mod string;
mod syscall;
mod timer;
mod usermode;
mod vga;

use core::panic::PanicInfo;
use io::log;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn kernel_main() -> ! {
    log("\r\n[BOOT] Kernel entry point reached\r\n");

    // Initialize VGA text mode
    vga::init();
    log("[BOOT] VGA initialized\r\n");

    // Print boot banner
    vga::set_color(vga::Color::LightCyan, vga::Color::Black);
    vga::print("  ____  ___ __  __\n");
    vga::print(" |  _ \\|_ _|\\ \\/ /\n");
    vga::print(" | |_) || |  \\  / \n");
    vga::print(" |  _ < | |  /  \\ \n");
    vga::print(" |_| \\_\\___|/_/\\_\\\n");
    vga::print("\n");

    vga::set_color(vga::Color::White, vga::Color::Black);
    vga::print("Rix - A minimal x64 Operating System in Rust\n");
    vga::set_color(vga::Color::DarkGray, vga::Color::Black);
    vga::print("Created by ");
    vga::set_color(vga::Color::Cyan, vga::Color::Black);
    vga::print("Intelligentia Artificialis");
    vga::set_color(vga::Color::DarkGray, vga::Color::Black);
    vga::print(", guided by ");
    vga::set_color(vga::Color::Cyan, vga::Color::Black);
    vga::print("Homo Sapiens");
    vga::set_color(vga::Color::DarkGray, vga::Color::Black);
    vga::print("!\n");
    vga::print("Version 1.0 - Built ");
    vga::print(env!("BUILD_DATE"));
    vga::print(" ");
    vga::print(env!("BUILD_TIME"));
    vga::print("\n\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize PIC - enable IRQ0 (timer) and IRQ1 (keyboard)
    vga::print("Initializing PIC... ");
    unsafe {
        io::outb(0x20, 0x11);
        io::outb(0xA0, 0x11);
        io::outb(0x21, 0x20);
        io::outb(0xA1, 0x28);
        io::outb(0x21, 0x04);
        io::outb(0xA1, 0x02);
        io::outb(0x21, 0x01);
        io::outb(0xA1, 0x01);
        // Enable IRQ0 (timer) and IRQ1 (keyboard): mask = 0xFC
        io::outb(0x21, 0xFC);
        io::outb(0xA1, 0xFF);
    }
    log("[BOOT] PIC initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize timer (PIT)
    vga::print("Initializing timer... ");
    timer::init();
    log("[BOOT] Timer initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize paging system (must be before user mode)
    vga::print("Initializing paging... ");
    paging::init();
    log("[BOOT] Paging initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize process management
    vga::print("Initializing processes... ");
    process::init();
    log("[BOOT] Process management initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize scheduler
    vga::print("Initializing scheduler... ");
    scheduler::init();
    log("[BOOT] Scheduler initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize keyboard
    vga::print("Initializing keyboard... ");
    keyboard::init();
    log("[BOOT] Keyboard initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize filesystem
    vga::print("Initializing filesystem... ");
    fs::init();
    log("[BOOT] Filesystem initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize user mode
    vga::print("Initializing user mode... ");
    usermode::init();
    log("[BOOT] User mode initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Initialize syscalls
    vga::print("Initializing syscalls... ");
    syscall::init();
    log("[BOOT] Syscalls initialized\r\n");
    vga::set_color(vga::Color::Green, vga::Color::Black);
    vga::print("OK\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Load apps
    vga::print("Loading apps... ");
    loader::init();
    log("[BOOT] App loader initialized\r\n");
    vga::print("\n");

    // Start shell
    kshell::init();
    log("[BOOT] Shell starting...\r\n");

    // Enable interrupts
    unsafe {
        core::arch::asm!("sti");
    }

    // Enable preemptive scheduling
    scheduler::enable();

    vga::set_color(vga::Color::LightCyan, vga::Color::Black);
    vga::print("\nStarting user shell...\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);

    // Try to launch user shell; if it doesn't exist or crashes, fall back to kernel shell
    loop {
        if loader::app_exists("shell") {
            // Launch user shell
            let result = loader::app_execute("shell", 0, core::ptr::null());

            // If we get here, the user shell exited or crashed
            vga::set_color(vga::Color::Yellow, vga::Color::Black);
            vga::print("\n[KERNEL] User shell exited with code: ");
            vga::print_dec(result as i64);
            vga::print("\n");
            vga::set_color(vga::Color::LightGray, vga::Color::Black);
            vga::print("Restarting user shell in 1 second...\n");

            // Use timer-based delay
            timer::sleep_ms(1000);
        } else {
            // Fall back to kernel shell if shell doesn't exist
            vga::set_color(vga::Color::Yellow, vga::Color::Black);
            vga::print("[KERNEL] User shell not found, starting kernel shell...\n");
            vga::set_color(vga::Color::LightGray, vga::Color::Black);
            kshell::run();
        }
    }
}
