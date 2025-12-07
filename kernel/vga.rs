// VGA text mode driver
use crate::io::outb;
use core::ptr;

const VGA_ADDRESS: usize = 0xB8000;
const VGA_WIDTH: usize = 80;
const VGA_HEIGHT: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
#[allow(dead_code)]
pub enum Color {
    Black = 0,
    Blue = 1,
    Green = 2,
    Cyan = 3,
    Red = 4,
    Magenta = 5,
    Brown = 6,
    LightGray = 7,
    DarkGray = 8,
    LightBlue = 9,
    LightGreen = 10,
    LightCyan = 11,
    LightRed = 12,
    LightMagenta = 13,
    Yellow = 14,
    White = 15,
}

struct VgaState {
    buffer: *mut u16,
    cursor_x: usize,
    cursor_y: usize,
    color: u8,
}

static mut STATE: VgaState = VgaState {
    buffer: VGA_ADDRESS as *mut u16,
    cursor_x: 0,
    cursor_y: 0,
    color: 0x0F,
};

#[inline]
fn vga_entry(c: u8, color: u8) -> u16 {
    c as u16 | ((color as u16) << 8)
}

#[inline]
fn vga_color(fg: Color, bg: Color) -> u8 {
    (fg as u8) | ((bg as u8) << 4)
}

fn update_cursor() {
    unsafe {
        let pos = (STATE.cursor_y * VGA_WIDTH + STATE.cursor_x) as u16;
        outb(0x3D4, 0x0F);
        outb(0x3D5, (pos & 0xFF) as u8);
        outb(0x3D4, 0x0E);
        outb(0x3D5, ((pos >> 8) & 0xFF) as u8);
    }
}

pub fn init() {
    unsafe {
        STATE.cursor_x = 0;
        STATE.cursor_y = 0;
        STATE.color = vga_color(Color::LightGray, Color::Black);
    }
    clear();
}

pub fn clear() {
    unsafe {
        for i in 0..(VGA_WIDTH * VGA_HEIGHT) {
            ptr::write_volatile(STATE.buffer.add(i), vga_entry(b' ', STATE.color));
        }
        STATE.cursor_x = 0;
        STATE.cursor_y = 0;
    }
    update_cursor();
}

pub fn set_color(fg: Color, bg: Color) {
    unsafe {
        STATE.color = vga_color(fg, bg);
    }
}

fn scroll() {
    unsafe {
        // Move all lines up by one
        for y in 0..(VGA_HEIGHT - 1) {
            for x in 0..VGA_WIDTH {
                let src = STATE.buffer.add((y + 1) * VGA_WIDTH + x);
                let dst = STATE.buffer.add(y * VGA_WIDTH + x);
                ptr::write_volatile(dst, ptr::read_volatile(src));
            }
        }

        // Clear the last line
        for x in 0..VGA_WIDTH {
            let dst = STATE.buffer.add((VGA_HEIGHT - 1) * VGA_WIDTH + x);
            ptr::write_volatile(dst, vga_entry(b' ', STATE.color));
        }

        STATE.cursor_y = VGA_HEIGHT - 1;
    }
}

pub fn print_char(c: u8) {
    unsafe {
        match c {
            b'\n' => {
                STATE.cursor_x = 0;
                STATE.cursor_y += 1;
            }
            b'\r' => {
                STATE.cursor_x = 0;
            }
            b'\t' => {
                STATE.cursor_x = (STATE.cursor_x + 8) & !7;
            }
            b'\x08' => {
                // Backspace
                if STATE.cursor_x > 0 {
                    STATE.cursor_x -= 1;
                }
            }
            _ => {
                let offset = STATE.cursor_y * VGA_WIDTH + STATE.cursor_x;
                ptr::write_volatile(STATE.buffer.add(offset), vga_entry(c, STATE.color));
                STATE.cursor_x += 1;
            }
        }

        if STATE.cursor_x >= VGA_WIDTH {
            STATE.cursor_x = 0;
            STATE.cursor_y += 1;
        }

        if STATE.cursor_y >= VGA_HEIGHT {
            scroll();
        }
    }
    update_cursor();
}

pub fn print(s: &str) {
    // Manually iterate using raw pointer to avoid slice iterator
    let bytes = s.as_bytes();
    let ptr = bytes.as_ptr();
    let len = bytes.len();

    for i in 0..len {
        unsafe {
            let c = *ptr.add(i);
            print_char(c);
        }
    }
}

// Alternative that takes null-terminated string pointer (like C)
#[allow(dead_code)]
pub fn print_cstr(s: *const u8) {
    let mut ptr = s;
    unsafe {
        while *ptr != 0 {
            print_char(*ptr);
            ptr = ptr.add(1);
        }
    }
}

// Safe wrapper for compile-time string literals using raw pointer
pub fn print_literal(bytes: &'static [u8]) {
    unsafe {
        let ptr = bytes.as_ptr();
        for i in 0..bytes.len() {
            print_char(*ptr.add(i));
        }
    }
}

#[allow(dead_code)]
pub fn print_bytes(s: &[u8]) {
    for &byte in s {
        print_char(byte);
    }
}

#[allow(dead_code)]
pub fn print_hex(value: u64) {
    print("0x");
    let hex_chars = b"0123456789ABCDEF";
    let mut started = false;

    for i in (0..16).rev() {
        let digit = ((value >> (i * 4)) & 0xF) as usize;
        if digit != 0 || started || i == 0 {
            print_char(hex_chars[digit]);
            started = true;
        }
    }
}

pub fn print_dec(mut value: i64) {
    if value < 0 {
        print_char(b'-');
        value = -value;
    }

    if value == 0 {
        print_char(b'0');
        return;
    }

    let mut buffer = [0u8; 21];
    let mut i = 0;

    while value > 0 {
        buffer[i] = b'0' + (value % 10) as u8;
        value /= 10;
        i += 1;
    }

    while i > 0 {
        i -= 1;
        print_char(buffer[i]);
    }
}

#[allow(dead_code)]
pub fn set_cursor(x: usize, y: usize) {
    unsafe {
        STATE.cursor_x = x;
        STATE.cursor_y = y;
    }
    update_cursor();
}

#[allow(dead_code)]
pub fn get_cursor() -> (usize, usize) {
    unsafe { (STATE.cursor_x, STATE.cursor_y) }
}

pub fn backspace() {
    unsafe {
        if STATE.cursor_x > 0 {
            STATE.cursor_x -= 1;
            let offset = STATE.cursor_y * VGA_WIDTH + STATE.cursor_x;
            ptr::write_volatile(STATE.buffer.add(offset), vga_entry(b' ', STATE.color));
        }
    }
    update_cursor();
}

pub fn error(msg: &str) {
    let saved_color = unsafe { STATE.color };
    set_color(Color::Red, Color::Black);
    print(msg);
    unsafe {
        STATE.color = saved_color;
    }
}

pub fn success(msg: &str) {
    let saved_color = unsafe { STATE.color };
    set_color(Color::Green, Color::Black);
    print(msg);
    unsafe {
        STATE.color = saved_color;
    }
}

#[allow(dead_code)]
pub fn warning(msg: &str) {
    let saved_color = unsafe { STATE.color };
    set_color(Color::Yellow, Color::Black);
    print(msg);
    unsafe {
        STATE.color = saved_color;
    }
}
