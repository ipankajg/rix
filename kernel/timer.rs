// Timer driver using PIT (Programmable Interval Timer)
// Used for preemptive multitasking

use crate::io;

/// PIT frequency is 1193182 Hz
const PIT_FREQUENCY: u32 = 1193182;

/// Target tick frequency (100 Hz = 10ms per tick)
pub const TICK_FREQUENCY: u32 = 100;

/// Milliseconds per tick
pub const MS_PER_TICK: u32 = 1000 / TICK_FREQUENCY;

/// System tick counter (incremented by timer IRQ)
static mut SYSTEM_TICKS: u64 = 0;

/// Initialize the PIT timer for periodic interrupts
pub fn init() {
    // Calculate divisor for desired frequency
    let divisor = PIT_FREQUENCY / TICK_FREQUENCY;
    
    unsafe {
        // Channel 0, lobyte/hibyte, rate generator mode
        io::outb(0x43, 0x36);
        
        // Send divisor low byte then high byte
        io::outb(0x40, (divisor & 0xFF) as u8);
        io::outb(0x40, ((divisor >> 8) & 0xFF) as u8);
    }
}

/// Called by timer IRQ handler
#[no_mangle]
pub extern "C" fn timer_tick() {
    unsafe {
        SYSTEM_TICKS += 1;
    }
}

/// Get current system tick count
pub fn get_ticks() -> u64 {
    unsafe { SYSTEM_TICKS }
}

/// Get uptime in milliseconds
pub fn get_uptime_ms() -> u64 {
    unsafe { SYSTEM_TICKS * MS_PER_TICK as u64 }
}

/// Sleep for given number of ticks
pub fn sleep_ticks(ticks: u64) {
    let target = get_ticks() + ticks;
    while get_ticks() < target {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}

/// Sleep for given number of milliseconds
pub fn sleep_ms(ms: u64) {
    let ticks = (ms + MS_PER_TICK as u64 - 1) / MS_PER_TICK as u64;
    sleep_ticks(ticks);
}
