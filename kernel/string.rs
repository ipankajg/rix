// String utilities without std
use core::slice;

pub fn strlen(s: *const u8) -> usize {
    let mut len = 0;
    unsafe {
        while *s.add(len) != 0 {
            len += 1;
        }
    }
    len
}

#[allow(dead_code)]
pub fn strcmp(s1: *const u8, s2: *const u8) -> i32 {
    let mut i = 0;
    unsafe {
        loop {
            let c1 = *s1.add(i);
            let c2 = *s2.add(i);
            if c1 != c2 {
                return c1 as i32 - c2 as i32;
            }
            if c1 == 0 {
                return 0;
            }
            i += 1;
        }
    }
}

pub fn strcpy(dst: *mut u8, src: *const u8) -> *mut u8 {
    let mut i = 0;
    unsafe {
        loop {
            let c = *src.add(i);
            *dst.add(i) = c;
            if c == 0 {
                break;
            }
            i += 1;
        }
    }
    dst
}

pub fn strcat(dst: *mut u8, src: *const u8) {
    let dst_len = strlen(dst);
    strcpy(unsafe { dst.add(dst_len) }, src);
}

pub fn strncpy(dst: *mut u8, src: *const u8, n: usize) {
    let mut i = 0;
    unsafe {
        while i < n {
            let c = *src.add(i);
            *dst.add(i) = c;
            if c == 0 {
                break;
            }
            i += 1;
        }
        while i < n {
            *dst.add(i) = 0;
            i += 1;
        }
    }
}

#[allow(dead_code)]
pub fn memset(dst: *mut u8, value: u8, n: usize) {
    for i in 0..n {
        unsafe {
            *dst.add(i) = value;
        }
    }
}

pub fn memcpy(dst: *mut u8, src: *const u8, n: usize) {
    for i in 0..n {
        unsafe {
            *dst.add(i) = *src.add(i);
        }
    }
}

#[allow(dead_code)]
pub fn str_to_cstr(s: &str, buf: &mut [u8]) -> *const u8 {
    let len = s.len().min(buf.len() - 1);
    buf[..len].copy_from_slice(&s.as_bytes()[..len]);
    buf[len] = 0;
    buf.as_ptr()
}

pub fn cstr_to_str(s: *const u8) -> &'static str {
    let len = strlen(s);
    unsafe { core::str::from_utf8_unchecked(slice::from_raw_parts(s, len)) }
}
