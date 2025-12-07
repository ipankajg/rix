// I/O port operations
use core::arch::asm;

#[inline(always)]
pub unsafe fn outb(port: u16, value: u8) {
    asm!("out dx, al", in("dx") port, in("al") value, options(nostack, preserves_flags));
}

#[inline(always)]
#[allow(dead_code)]
pub unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    asm!("in al, dx", out("al") value, in("dx") port, options(nostack, preserves_flags));
    value
}

// Serial port logging (debug output)
const SERIAL_PORT: u16 = 0x3F8;

pub fn log_char(c: u8) {
    unsafe {
        outb(SERIAL_PORT, c);
    }
}

pub fn log(s: &str) {
    for byte in s.bytes() {
        log_char(byte);
    }
}

#[allow(dead_code)]
pub fn log_str(s: &str) {
    log(s);
}

#[allow(dead_code)]
pub fn log_hex(val: u64) {
    log("0x");
    for i in (0..16).rev() {
        let digit = ((val >> (i * 4)) & 0xf) as u8;
        let c = if digit < 10 {
            b'0' + digit
        } else {
            b'a' + digit - 10
        };
        log_char(c);
    }
}

pub fn log_bytes(s: &[u8]) {
    for &byte in s {
        if byte == 0 {
            break;
        }
        log_char(byte);
    }
}

pub fn log_dec(val: usize) {
    if val == 0 {
        log_char(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut n = val;
    let mut i = 0;
    while n > 0 {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }
    while i > 0 {
        i -= 1;
        log_char(buf[i]);
    }
}
