// App loader with per-process memory isolation
use crate::io::{log, log_bytes, log_dec, log_hex};
use crate::keyboard;
use crate::paging;
use crate::process;
use crate::string::*;
use crate::usermode;
use crate::vga;

const APP_TABLE_ADDR: usize = 0x500000;
const APP_MAGIC: u32 = 0x4150505F;
const APP_VERSION: u32 = 1;
const APP_FLAG_USERMODE: u32 = 1;

#[repr(C)]
struct AppTableHeader {
    magic: u32,
    version: u32,
    num_apps: u32,
    _reserved: u32,
}

#[repr(C)]
struct AppHeader {
    name: [u8; 64],
    size: u32,
    offset: u32,
    entry_offset: u32,
    flags: u32,
}

static mut APP_TABLE: *const AppTableHeader = core::ptr::null();
static mut APP_HEADERS: *const AppHeader = core::ptr::null();
static mut APP_DATA: *const u8 = core::ptr::null();

const MAX_NESTING: usize = 8;

#[derive(Clone, Copy)]
pub(crate) struct ParentInfo {
    pid: usize,
    cr3: u64,
    user_rip: u64,
    user_rsp: u64,
    user_rflags: u64,
    tss_rsp0: u64,  // Parent's TSS.RSP0 to restore when returning
    active: bool,
}

impl ParentInfo {
    const fn new() -> Self {
        ParentInfo {
            pid: 0,
            cr3: 0,
            user_rip: 0,
            user_rsp: 0,
            user_rflags: 0,
            tss_rsp0: 0,
            active: false,
        }
    }
}

static mut PARENT_STACK: [ParentInfo; MAX_NESTING] = [ParentInfo::new(); MAX_NESTING];
static mut PARENT_STACK_TOP: usize = 0;

static mut OVERRIDE_IRET: bool = false;
static mut OVERRIDE_RIP: u64 = 0;
static mut OVERRIDE_RSP: u64 = 0;
static mut OVERRIDE_RFLAGS: u64 = 0;
static mut OVERRIDE_CR3: u64 = 0;
static mut OVERRIDE_TSS_RSP0: u64 = 0;

pub fn push_parent_context(pid: usize, cr3: u64, user_rip: u64, user_rsp: u64, user_rflags: u64, tss_rsp0: u64) {
    unsafe {
        log("[PARENT] push_parent_context: pid=");
        log_dec(pid);
        log(" depth ");
        log_dec(PARENT_STACK_TOP);
        log(" -> ");
        log_dec(PARENT_STACK_TOP + 1);
        log("\r\n");
        if PARENT_STACK_TOP >= MAX_NESTING {
            log("[PARENT] ERROR: max nesting exceeded!\r\n");
            return;
        }
        PARENT_STACK[PARENT_STACK_TOP] = ParentInfo {
            pid,
            cr3,
            user_rip,
            user_rsp,
            user_rflags,
            tss_rsp0,
            active: true,
        };
        PARENT_STACK_TOP += 1;
    }
}

pub fn pop_parent_context() -> Option<ParentInfo> {
    unsafe {
        log("[PARENT] pop_parent_context: depth ");
        log_dec(PARENT_STACK_TOP);
        log(" -> ");
        if PARENT_STACK_TOP == 0 {
            log("0 (ERROR: underflow!)\r\n");
            return None;
        }
        PARENT_STACK_TOP -= 1;
        log_dec(PARENT_STACK_TOP);
        log(" (returning pid=");
        log_dec(PARENT_STACK[PARENT_STACK_TOP].pid);
        log(")\r\n");
        let info = PARENT_STACK[PARENT_STACK_TOP];
        PARENT_STACK[PARENT_STACK_TOP].active = false;
        Some(info)
    }
}

pub fn has_saved_context() -> bool {
    unsafe { PARENT_STACK_TOP > 0 }
}

pub fn restore_parent_and_setup_return() {
    // Peek the saved parent context instead of popping it here.
    // The actual pop should happen when the IRET override is consumed
    // (in `loader_get_iret_override`) to avoid de-synchronizing the
    // parent stack if the override path is not immediately followed
    // by the IRET handling in assembly.
    unsafe {
        if PARENT_STACK_TOP > 0 {
            let parent = PARENT_STACK[PARENT_STACK_TOP - 1];
            log("[PARENT] restore_parent_and_setup_return: cr3=0x");
            log_hex(parent.cr3);
            log(" rip=0x");
            log_hex(parent.user_rip);
            log("\r\n");
            OVERRIDE_IRET = true;
            OVERRIDE_RIP = parent.user_rip;
            OVERRIDE_RSP = parent.user_rsp;
            OVERRIDE_RFLAGS = parent.user_rflags;
            OVERRIDE_CR3 = parent.cr3;
            OVERRIDE_TSS_RSP0 = parent.tss_rsp0;
            process::set_current(parent.pid);
        }
    }
}

#[no_mangle]
pub extern "C" fn loader_should_override_iret() -> bool {
    unsafe { OVERRIDE_IRET }
}

#[no_mangle]
pub extern "C" fn loader_get_iret_override(
    out_rip: *mut u64,
    out_rsp: *mut u64,
    out_rflags: *mut u64,
) {
    unsafe {
        if OVERRIDE_IRET {
            *out_rip = OVERRIDE_RIP;
            *out_rsp = OVERRIDE_RSP;
            *out_rflags = OVERRIDE_RFLAGS;
            OVERRIDE_IRET = false;
            // We've now handed the override values to assembly; consume the
            // saved parent context so the parent stack stays in sync.
            let _ = pop_parent_context();
            // Note: DO NOT clear OVERRIDE_CR3 here - assembly still needs to
            // call loader_get_override_cr3() to get the CR3 value!
        }
    }
}

#[no_mangle]
pub extern "C" fn loader_get_override_cr3() -> u64 {
    unsafe { OVERRIDE_CR3 }
}

#[no_mangle]
pub extern "C" fn loader_get_override_tss_rsp0() -> u64 {
    unsafe { 
        log("[PARENT] get_override_tss_rsp0: returning 0x");
        log_hex(OVERRIDE_TSS_RSP0);
        log("\r\n");
        OVERRIDE_TSS_RSP0 
    }
}

pub fn save_parent_context(user_rip: u64, user_rsp: u64, user_rflags: u64) {
    use crate::usermode::get_tss_rsp0;
    use crate::paging;
    let current_pid = process::current_pid();
    // Use paging::get_process_cr3 instead of process::get_cr3 because
    // process::get_cr3 reads from context.cr3 which may be stale after
    // IRET override returns us to this process. The paging module's
    // PROCESS_PAGE_TABLES always has the correct CR3 value.
    let cr3 = paging::get_process_cr3(current_pid);
    let tss_rsp0 = get_tss_rsp0();
    log("[PARENT] save_parent_context: pid=");
    log_dec(current_pid);
    log(" cr3=0x");
    log_hex(cr3);
    log(" tss_rsp0=0x");
    log_hex(tss_rsp0);
    log(" rip=0x");
    log_hex(user_rip);
    log("\r\n");
    push_parent_context(current_pid, cr3, user_rip, user_rsp, user_rflags, tss_rsp0);
}

pub fn restore_parent_context() -> (u64, u64, u64) {
    if let Some(parent) = pop_parent_context() {
        (parent.user_rip, parent.user_rsp, parent.user_rflags)
    } else {
        (0, 0, 0)
    }
}

pub fn restore_parent_code_only() {
    restore_parent_and_setup_return();
}

#[allow(dead_code)]
pub fn app_puts(s: &str) {
    vga::print(s);
}

#[no_mangle]
pub extern "C" fn app_puts_c(s: *const u8) {
    if s.is_null() {
        return;
    }
    unsafe {
        let len = strlen(s);
        let slice = core::slice::from_raw_parts(s, len);
        if let Ok(str_slice) = core::str::from_utf8(slice) {
            vga::print(str_slice);
        }
    }
}

pub fn init() {
    unsafe {
        APP_TABLE = APP_TABLE_ADDR as *const AppTableHeader;
        if (*APP_TABLE).magic != APP_MAGIC {
            vga::error("Warning: No app table found or invalid magic");
            APP_TABLE = core::ptr::null();
            return;
        }
        if (*APP_TABLE).version != APP_VERSION {
            vga::error("Warning: Unsupported app table version");
            APP_TABLE = core::ptr::null();
            return;
        }
        APP_HEADERS =
            (APP_TABLE as usize + core::mem::size_of::<AppTableHeader>()) as *const AppHeader;
        let after_headers = (APP_HEADERS as usize
            + core::mem::size_of::<AppHeader>() * (*APP_TABLE).num_apps as usize)
            as usize;
        let aligned = (after_headers + 15) & !15;
        APP_DATA = aligned as *const u8;
        vga::success("OK");
        vga::set_color(vga::Color::DarkGray, vga::Color::Black);
        vga::print_literal(b" (");
        vga::print_dec((*APP_TABLE).num_apps as i64);
        vga::print_literal(b" apps)");
        vga::set_color(vga::Color::LightGray, vga::Color::Black);
    }
}

pub fn app_exists(name: &str) -> bool {
    unsafe {
        if APP_TABLE.is_null() {
            return false;
        }
        let num_apps = (*APP_TABLE).num_apps;
        for i in 0..num_apps {
            let header = &*APP_HEADERS.add(i as usize);
            let header_name = cstr_to_str(header.name.as_ptr());
            if header_name == name {
                return true;
            }
        }
    }
    false
}

pub fn app_execute(name: &str, _argc: usize, _argv: *const *const u8) -> i32 {
    unsafe {
        if APP_TABLE.is_null() {
            vga::error("Error: App table not initialized\n");
            return -1;
        }

        // Prevent launching shell from within a user process (no nested shells)
        let current_pid = process::current_pid();
        if name == "shell" && current_pid > 0 {
            vga::error("Cannot launch shell from within shell\n");
            return -1;
        }

        let num_apps = (*APP_TABLE).num_apps;
        let mut header: Option<&AppHeader> = None;
        for i in 0..num_apps {
            let h = &*APP_HEADERS.add(i as usize);
            let header_name = cstr_to_str(h.name.as_ptr());
            if header_name == name {
                header = Some(h);
                break;
            }
        }
        let header = match header {
            Some(h) => h,
            None => return -1,
        };
        let app_code = APP_DATA.add(header.offset as usize);

        if header.flags & APP_FLAG_USERMODE != 0 {
            log("[LOADER] Launching usermode app: ");
            log_bytes(&header.name);
            log("\r\n");

            // Clear keyboard buffer before starting foreground app
            // This prevents stale input from previous apps bleeding through
            keyboard::clear_buffer();

            let parent_pid = process::current_pid();
            let pid = process::create_process(name, parent_pid);
            if pid == 0 {
                vga::error("Failed to create process\n");
                return -1;
            }

            let app_pages = (header.size as usize + 4095) / 4096;
            // Calculate pages needed to cover from code start to stack top
            // USER_SPACE_START is 0x400000, USER_STACK_TOP is 0x4EFFF8
            // So we need to map 0x400000 to at least 0x4F0000 (240 pages = 0xF0 pages)
            let stack_pages =
                (usermode::USER_STACK_TOP - usermode::USER_SPACE_START + 0x1000) / 0x1000;
            let total_pages = if stack_pages > app_pages + 20 {
                stack_pages
            } else {
                app_pages + 20
            };
            let mapped =
                paging::map_user_pages(pid, usermode::USER_SPACE_START as u64, total_pages * 4096);
            if mapped == 0 {
                vga::error("Failed to map user pages\n");
                process::destroy_process(pid);
                return -1;
            }

            paging::copy_to_user(
                pid,
                usermode::USER_SPACE_START as u64,
                app_code,
                header.size as usize,
            );

            // Place argv data in user space (below the stack, within mapped region)
            // USER_SPACE_START = 0x800000, mapped pages cover up to 0x8F0000
            // Stack is at 0x8EFFF8, so put argv at 0x8EE000 (4KB below stack top)
            let user_argv_base: u64 = (usermode::USER_STACK_TOP as u64 & !0xFFF) - 0x1000;
            let mut argv_data = [0u8; 4096];
            let argv_ptrs = argv_data.as_mut_ptr() as *mut u64;
            let mut string_offset = (_argc + 1) * 8;

            for i in 0.._argc {
                let src_ptr = *_argv.add(i);
                if !src_ptr.is_null() {
                    let dest_offset = string_offset;
                    let mut j = 0;
                    while *src_ptr.add(j) != 0 && j < 255 {
                        argv_data[dest_offset + j] = *src_ptr.add(j);
                        j += 1;
                    }
                    argv_data[dest_offset + j] = 0;
                    *argv_ptrs.add(i) = user_argv_base + string_offset as u64;
                    string_offset += j + 1;
                } else {
                    *argv_ptrs.add(i) = 0;
                }
            }
            *argv_ptrs.add(_argc) = 0;
            paging::copy_to_user(pid, user_argv_base, argv_data.as_ptr(), string_offset);

            let entry = usermode::USER_SPACE_START + header.entry_offset as usize;
            process::setup_process_context(
                pid,
                entry as u64,
                usermode::USER_STACK_TOP as u64,
                _argc,
                user_argv_base as *const *const u8,
            );
            
            // Block the parent process while child runs (it's waiting for child to exit)
            // This prevents the scheduler from trying to switch back to parent
            if parent_pid > 0 {
                process::block_process(parent_pid);
            }
            
            process::set_current(pid);
            
            // Note: TSS.RSP0 is updated inside usermode_exec_with_pid's naked function
            // after saving the parent's TSS.RSP0 value for later restoration

            let result = usermode::usermode_exec_with_pid(
                pid,
                entry,
                usermode::USER_STACK_TOP,
                _argc,
                user_argv_base as *const *const u8,
            );

            process::exit_process(pid, result);
            process::destroy_process(pid);
            
            // Clear keyboard buffer again before returning to parent
            // This ensures no input from the child process bleeds into parent
            keyboard::clear_buffer();
            
            if parent_pid > 0 {
                // Unblock parent and make it current again
                process::unblock_process(parent_pid);
                process::set_current(parent_pid);
            }
            return result;
        } else {
            log("[KERNEL] Launching kernel app: ");
            log_bytes(&header.name);
            log("\r\n");

            // Switch to kernel page tables for kernel app execution
            log("[KERNEL] Switching to kernel page tables\r\n");
            paging::activate_kernel_page_tables();

            // Kernel apps are linked at 0x400000 using kernel_app.ld
            // This is in kernel space (4-6MB) which is identity-mapped
            let kernel_app_space = 0x400000 as *mut u8;
            let zero_size = ((header.size as usize + 0x10000) & !0xFFFF).min(0x100000);
            log("[KERNEL] Zeroing kernel app space at 0x400000\r\n");
            for i in 0..zero_size {
                *kernel_app_space.add(i) = 0;
            }
            log("[KERNEL] Copying app code\r\n");
            memcpy(kernel_app_space, app_code, header.size as usize);
            let entry_addr = kernel_app_space.add(header.entry_offset as usize);
            log("[KERNEL] Calling entry point\r\n");
            type AppEntry = extern "C" fn(i32, *const *const u8, usize) -> i32;
            let entry: AppEntry = core::mem::transmute(entry_addr);
            let result = entry(_argc as i32, _argv, app_puts_c as *const () as usize);
            log("[KERNEL] Kernel app returned\r\n");
            return result;
        }
    }
}

#[allow(dead_code)]
pub fn app_execute_child(
    name: &str,
    argc: usize,
    argv: *const *const u8,
    parent_rip: u64,
    parent_rsp: u64,
    parent_rflags: u64,
) -> i32 {
    save_parent_context(parent_rip, parent_rsp, parent_rflags);
    app_execute(name, argc, argv)
}

pub fn app_list(buffer: &mut [u8]) -> i32 {
    unsafe {
        if APP_TABLE.is_null() {
            return -1;
        }
        buffer[0] = 0;
        let mut offset = 0;
        let num_apps = (*APP_TABLE).num_apps;
        for i in 0..num_apps {
            let header = &*APP_HEADERS.add(i as usize);
            let name_len = strlen(header.name.as_ptr());
            if offset + name_len + 2 < buffer.len() {
                strcpy(buffer[offset..].as_mut_ptr(), header.name.as_ptr());
                offset += name_len;
                buffer[offset] = b'\n';
                offset += 1;
                buffer[offset] = 0;
            }
        }
    }
    0
}

/// Spawn an app in the background (for preemptive multitasking)
/// Returns the PID of the spawned process, or 0 on failure
pub fn spawn_background(name: &str) -> usize {
    unsafe {
        if APP_TABLE.is_null() {
            return 0;
        }

        // Find the app
        let num_apps = (*APP_TABLE).num_apps;
        let mut header: Option<&AppHeader> = None;
        for i in 0..num_apps {
            let h = &*APP_HEADERS.add(i as usize);
            let header_name = cstr_to_str(h.name.as_ptr());
            if header_name == name {
                header = Some(h);
                break;
            }
        }
        
        let header = match header {
            Some(h) => h,
            None => return 0,
        };
        
        // Only support user mode apps for background execution
        if header.flags & APP_FLAG_USERMODE == 0 {
            log("[LOADER] Cannot spawn kernel app in background\r\n");
            return 0;
        }
        
        let app_code = APP_DATA.add(header.offset as usize);
        
        log("[LOADER] Spawning background app: ");
        log_bytes(&header.name);
        log("\r\n");
        
        // Create process (parent is 0 = kernel, since it's independent)
        let pid = process::create_process(name, 0);
        if pid == 0 {
            return 0;
        }
        
        // Mark as background process
        if let Some(proc) = process::get_process_mut(pid) {
            proc.is_background = true;
        }
        
        // Map user pages
        let app_pages = (header.size as usize + 4095) / 4096;
        let stack_pages = (usermode::USER_STACK_TOP - usermode::USER_SPACE_START + 0x1000) / 0x1000;
        let total_pages = if stack_pages > app_pages + 20 {
            stack_pages
        } else {
            app_pages + 20
        };
        
        let mapped = paging::map_user_pages(pid, usermode::USER_SPACE_START as u64, total_pages * 4096);
        if mapped == 0 {
            process::destroy_process(pid);
            return 0;
        }
        
        // Copy app code to user space
        paging::copy_to_user(
            pid,
            usermode::USER_SPACE_START as u64,
            app_code,
            header.size as usize,
        );
        
        // Setup initial context
        let entry = usermode::USER_SPACE_START + header.entry_offset as usize;
        process::setup_process_context(
            pid,
            entry as u64,
            usermode::USER_STACK_TOP as u64,
            0,  // argc = 0
            core::ptr::null(),  // argv = null
        );
        
        // Also set up CR3 in context
        if let Some(proc) = process::get_process_mut(pid) {
            proc.context.cr3 = paging::get_process_cr3(pid);
            
            // Debug: print context values
            log("[LOADER] Context: RIP=");
            log_hex(proc.context.rip);
            log(" RSP=");
            log_hex(proc.context.rsp);
            log(" CR3=");
            log_hex(proc.context.cr3);
            log(" CS=");
            log_hex(proc.context.cs);
            log("\r\n");
        }
        
        // Process is now Ready and will be picked up by the scheduler
        log("[LOADER] Background process ");
        log_dec(pid);
        log(" ready\r\n");
        
        pid
    }
}
