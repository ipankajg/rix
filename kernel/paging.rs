// Paging support for x86-64 with per-process page tables
//
// Memory Layout:
// - 0x000000 - 0x100000: Low memory (BIOS, VGA, etc.) - identity mapped
// - 0x100000 - 0x800000: Kernel code, data, and app table - identity mapped
// - 0x800000 - 0x900000: User app code (virtual, mapped per-process)
// - 0x900000 - 0x1000000: Reserved for future use
// - 0x1000000+: Physical frames for user processes
//
// Page table hierarchy (4-level, 4KB pages):
// - PML4 (Page Map Level 4) - 512 entries, each covers 512GB
// - PDPT (Page Directory Pointer Table) - 512 entries, each covers 1GB
// - PD (Page Directory) - 512 entries, each covers 2MB
// - PT (Page Table) - 512 entries, each covers 4KB
//
// Strategy:
// - Kernel uses identity mapping (virtual = physical) for lower 16MB
// - Each process gets its own page tables with:
//   - Kernel pages (identity mapped, supervisor only)
//   - User pages at 0x800000-0xA00000 mapped to separate physical frames

#![allow(dead_code)]
#![allow(static_mut_refs)]

use crate::io::{log, log_char, log_dec};

// User space virtual address constants (must match usermode.rs)
pub const USER_VIRT_START: u64 = 0x800000; // 8MB
pub const USER_VIRT_END: u64 = 0xA00000; // 10MB

// Page table entry flags
pub const PAGE_PRESENT: u64 = 1 << 0;
pub const PAGE_WRITE: u64 = 1 << 1;
pub const PAGE_USER: u64 = 1 << 2;
pub const PAGE_WRITE_THROUGH: u64 = 1 << 3;
pub const PAGE_CACHE_DISABLE: u64 = 1 << 4;
pub const PAGE_ACCESSED: u64 = 1 << 5;
pub const PAGE_DIRTY: u64 = 1 << 6;
pub const PAGE_SIZE_2MB: u64 = 1 << 7; // For PD entries to use 2MB pages
pub const PAGE_GLOBAL: u64 = 1 << 8;
pub const PAGE_NO_EXECUTE: u64 = 1 << 63;

// Physical memory constants
const PAGE_SIZE: usize = 4096;
const ENTRIES_PER_TABLE: usize = 512;

// Physical memory allocator
// We start allocating from 16MB onwards for user processes
const PHYS_ALLOC_START: usize = 0x1000000; // 16MB
const PHYS_ALLOC_END: usize = 0x10000000; // 256MB (QEMU default)
const MAX_PHYS_PAGES: usize = (PHYS_ALLOC_END - PHYS_ALLOC_START) / PAGE_SIZE;

// Bitmap for tracking allocated physical pages
// Each bit represents one 4KB page
static mut PHYS_BITMAP: [u64; MAX_PHYS_PAGES / 64 + 1] = [0; MAX_PHYS_PAGES / 64 + 1];
static mut PHYS_ALLOCATOR_INIT: bool = false;
static mut PHYS_PAGES_ALLOCATED: usize = 0;

// Kernel page tables (static, shared by all processes as supervisor-only)
// These identity-map the lower 16MB
#[repr(C, align(4096))]
pub struct PageTable {
    pub entries: [u64; ENTRIES_PER_TABLE],
}

impl PageTable {
    pub const fn new() -> Self {
        PageTable {
            entries: [0; ENTRIES_PER_TABLE],
        }
    }

    pub fn clear(&mut self) {
        for entry in self.entries.iter_mut() {
            *entry = 0;
        }
    }
}

// Static kernel page tables for identity mapping
static mut KERNEL_PML4: PageTable = PageTable::new();
static mut KERNEL_PDPT: PageTable = PageTable::new();
static mut KERNEL_PD: PageTable = PageTable::new();
// Page tables for fine-grained 4KB mappings (for first 2MB and user area)
static mut KERNEL_PT_0: PageTable = PageTable::new(); // 0-2MB
static mut KERNEL_PT_2: PageTable = PageTable::new(); // 2-4MB
static mut KERNEL_PT_4: PageTable = PageTable::new(); // 4-6MB (user space region)

// The kernel's CR3 value
static mut KERNEL_CR3: u64 = 0;

/// Initialize the physical memory allocator
pub fn init_phys_allocator() {
    unsafe {
        if PHYS_ALLOCATOR_INIT {
            return;
        }

        // Clear the bitmap (all pages free)
        for i in 0..PHYS_BITMAP.len() {
            PHYS_BITMAP[i] = 0;
        }

        PHYS_ALLOCATOR_INIT = true;
        log("[PAGING] Physical memory allocator initialized\r\n");
    }
}

/// Allocate a physical page (4KB), returns physical address or 0 on failure
pub fn alloc_phys_page() -> u64 {
    unsafe {
        for i in 0..PHYS_BITMAP.len() {
            if PHYS_BITMAP[i] != !0u64 {
                // Found a word with free pages
                for bit in 0..64 {
                    if (PHYS_BITMAP[i] & (1u64 << bit)) == 0 {
                        // Found a free page
                        PHYS_BITMAP[i] |= 1u64 << bit;
                        let page_index = i * 64 + bit;
                        let phys_addr = PHYS_ALLOC_START + page_index * PAGE_SIZE;

                        // Zero the page
                        let ptr = phys_addr as *mut u8;
                        for j in 0..PAGE_SIZE {
                            *ptr.add(j) = 0;
                        }

                        PHYS_PAGES_ALLOCATED += 1;
                        return phys_addr as u64;
                    }
                }
            }
        }
        log("[PAGING] OUT OF MEMORY! Allocated pages: ");
        log_dec(PHYS_PAGES_ALLOCATED);
        log("\r\n");
        0 // Out of memory
    }
}

/// Free a physical page
pub fn free_phys_page(phys_addr: u64) {
    let addr = phys_addr as usize;
    if addr < PHYS_ALLOC_START || addr >= PHYS_ALLOC_END {
        return; // Not in allocatable range
    }

    let page_index = (addr - PHYS_ALLOC_START) / PAGE_SIZE;
    let word_index = page_index / 64;
    let bit_index = page_index % 64;

    unsafe {
        PHYS_BITMAP[word_index] &= !(1u64 << bit_index);
        if PHYS_PAGES_ALLOCATED > 0 {
            PHYS_PAGES_ALLOCATED -= 1;
        }
    }
}

/// Allocate multiple contiguous physical pages
pub fn alloc_phys_pages(count: usize) -> u64 {
    if count == 0 {
        return 0;
    }
    if count == 1 {
        return alloc_phys_page();
    }

    // For simplicity, just allocate pages one by one and hope they're contiguous
    // A real OS would search for contiguous free regions
    let first = alloc_phys_page();
    if first == 0 {
        return 0;
    }

    for i in 1..count {
        let page = alloc_phys_page();
        if page == 0 {
            // Failed - free what we allocated
            for j in 0..i {
                free_phys_page(first + (j * PAGE_SIZE) as u64);
            }
            return 0;
        }
        // Check if contiguous
        if page != first + (i * PAGE_SIZE) as u64 {
            // Not contiguous - for now, just accept non-contiguous allocation
            // since we map pages individually anyway
        }
    }

    first
}

/// Initialize kernel page tables with identity mapping for lower memory
pub fn init_kernel_page_tables() {
    unsafe {
        log("[PAGING] Setting up kernel page tables\r\n");

        // Clear all tables
        KERNEL_PML4.clear();
        KERNEL_PDPT.clear();
        KERNEL_PD.clear();
        KERNEL_PT_0.clear();
        KERNEL_PT_2.clear();
        KERNEL_PT_4.clear();

        // PML4[0] -> PDPT (covers first 512GB, supervisor only)
        KERNEL_PML4.entries[0] =
            (&KERNEL_PDPT as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE;

        // PDPT[0] -> PD (covers first 1GB)
        KERNEL_PDPT.entries[0] =
            (&KERNEL_PD as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE;

        // For PD entries 0-1, use 4KB pages for fine-grained control
        // PD[0] -> PT_0 (0-2MB with 4KB pages)
        KERNEL_PD.entries[0] =
            (&KERNEL_PT_0 as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE;

        // PD[1] -> PT_2 (2-4MB with 4KB pages)
        KERNEL_PD.entries[1] =
            (&KERNEL_PT_2 as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE;

        // PD[2-3] use 2MB pages for kernel data (4-8MB)
        KERNEL_PD.entries[2] = (2u64 * 0x200000) | PAGE_PRESENT | PAGE_WRITE | PAGE_SIZE_2MB;
        KERNEL_PD.entries[3] = (3u64 * 0x200000) | PAGE_PRESENT | PAGE_WRITE | PAGE_SIZE_2MB;

        // PD[4] -> PT_4 (8-10MB - user space area)
        KERNEL_PD.entries[4] =
            (&KERNEL_PT_4 as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE | PAGE_USER;

        // Map 0-2MB with 4KB pages (identity mapped, supervisor only)
        for i in 0..512 {
            KERNEL_PT_0.entries[i] = (i as u64 * PAGE_SIZE as u64) | PAGE_PRESENT | PAGE_WRITE;
        }

        // Map 2-4MB with 4KB pages (identity mapped, supervisor only)
        for i in 0..512 {
            let phys = 0x200000 + i as u64 * PAGE_SIZE as u64;
            KERNEL_PT_2.entries[i] = phys | PAGE_PRESENT | PAGE_WRITE;
        }

        // Map 8-10MB with 4KB pages (identity mapped, user accessible for user apps)
        // This is the user space region where apps run
        for i in 0..512 {
            let phys = 0x800000 + i as u64 * PAGE_SIZE as u64;
            KERNEL_PT_4.entries[i] = phys | PAGE_PRESENT | PAGE_WRITE | PAGE_USER;
        }

        // Use 2MB pages for rest of kernel space (10MB-24MB, PD entries 5-11)
        for i in 5..12 {
            let phys = (i as u64) * 0x200000; // i * 2MB
            KERNEL_PD.entries[i] = phys | PAGE_PRESENT | PAGE_WRITE | PAGE_SIZE_2MB;
        }

        // Store kernel CR3
        KERNEL_CR3 = &KERNEL_PML4 as *const PageTable as u64;

        log("[PAGING] Kernel page tables ready, CR3=");
        log_hex(KERNEL_CR3);
        log("\r\n");
    }
}

/// Activate kernel page tables (switches CR3)
pub fn activate_kernel_page_tables() {
    unsafe {
        let pml4_addr = &KERNEL_PML4 as *const PageTable as u64;

        core::arch::asm!(
            "mov cr3, {0}",
            in(reg) pml4_addr,
            options(nostack, preserves_flags)
        );

        log("[PAGING] Kernel page tables activated\r\n");
    }
}

/// Get the kernel's CR3 value
pub fn get_kernel_cr3() -> u64 {
    unsafe { KERNEL_CR3 }
}

// ============================================================================
// Per-Process Page Tables
// ============================================================================

/// Maximum number of processes
pub const MAX_PROCESSES: usize = 16;

/// Process page table set - each process has its own set
#[repr(C)]
pub struct ProcessPageTables {
    pub pml4_phys: u64,              // Physical address of PML4
    pub pdpt_phys: u64,              // Physical address of PDPT
    pub pd_phys: u64,                // Physical address of PD
    pub user_pt_phys: u64,           // Physical address of user PT (4-6MB virtual)
    pub allocated_pages: [u64; 256], // List of physical pages allocated to this process
    pub num_allocated: usize,
    pub in_use: bool,
}

impl ProcessPageTables {
    pub const fn new() -> Self {
        ProcessPageTables {
            pml4_phys: 0,
            pdpt_phys: 0,
            pd_phys: 0,
            user_pt_phys: 0,
            allocated_pages: [0; 256],
            num_allocated: 0,
            in_use: false,
        }
    }
}

static mut PROCESS_PAGE_TABLES: [ProcessPageTables; MAX_PROCESSES] = [
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
    ProcessPageTables::new(),
];

/// Create page tables for a new process
/// Returns the CR3 value (physical address of PML4) or 0 on failure
pub fn create_process_page_tables(pid: usize) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }

    unsafe {
        let pt = &mut PROCESS_PAGE_TABLES[pid];
        if pt.in_use {
            // Already allocated - return existing CR3
            return pt.pml4_phys;
        }

        // Allocate page tables
        pt.pml4_phys = alloc_phys_page();
        pt.pdpt_phys = alloc_phys_page();
        pt.pd_phys = alloc_phys_page();
        pt.user_pt_phys = alloc_phys_page();

        if pt.pml4_phys == 0 || pt.pdpt_phys == 0 || pt.pd_phys == 0 || pt.user_pt_phys == 0 {
            // Allocation failed - clean up
            if pt.pml4_phys != 0 {
                free_phys_page(pt.pml4_phys);
            }
            if pt.pdpt_phys != 0 {
                free_phys_page(pt.pdpt_phys);
            }
            if pt.pd_phys != 0 {
                free_phys_page(pt.pd_phys);
            }
            if pt.user_pt_phys != 0 {
                free_phys_page(pt.user_pt_phys);
            }
            pt.pml4_phys = 0;
            pt.pdpt_phys = 0;
            pt.pd_phys = 0;
            pt.user_pt_phys = 0;
            return 0;
        }

        // Get pointers to the page tables
        let pml4 = pt.pml4_phys as *mut PageTable;
        let pdpt = pt.pdpt_phys as *mut PageTable;
        let pd = pt.pd_phys as *mut PageTable;
        let user_pt = pt.user_pt_phys as *mut PageTable;

        // Clear all tables (should already be zeroed, but be safe)
        (*pml4).clear();
        (*pdpt).clear();
        (*pd).clear();
        (*user_pt).clear();

        // PML4[0] -> PDPT
        (*pml4).entries[0] = pt.pdpt_phys | PAGE_PRESENT | PAGE_WRITE | PAGE_USER;

        // PDPT[0] -> PD
        (*pdpt).entries[0] = pt.pd_phys | PAGE_PRESENT | PAGE_WRITE | PAGE_USER;

        // PD[0] -> Kernel PT_0 (0-2MB, supervisor only, shared from kernel)
        (*pd).entries[0] = (&KERNEL_PT_0 as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE;

        // PD[1] -> Kernel PT_2 (2-4MB, supervisor only, shared from kernel)
        (*pd).entries[1] = (&KERNEL_PT_2 as *const PageTable as u64) | PAGE_PRESENT | PAGE_WRITE;

        // PD[2-3] use 2MB pages for kernel data (4-8MB, includes app table at 5MB)
        (*pd).entries[2] = (2u64 * 0x200000) | PAGE_PRESENT | PAGE_WRITE | PAGE_SIZE_2MB;
        (*pd).entries[3] = (3u64 * 0x200000) | PAGE_PRESENT | PAGE_WRITE | PAGE_SIZE_2MB;

        // PD[4] -> User PT (8-10MB, user accessible, process-specific)
        (*pd).entries[4] = pt.user_pt_phys | PAGE_PRESENT | PAGE_WRITE | PAGE_USER;

        // Use 2MB pages for kernel data region (10MB-24MB)
        for i in 5..12 {
            let phys = (i as u64) * 0x200000; // i * 2MB
            (*pd).entries[i] = phys | PAGE_PRESENT | PAGE_WRITE | PAGE_SIZE_2MB;
        }

        // User PT: map user virtual addresses to allocated physical pages
        // Initially, map nothing - will be filled when app is loaded
        // The user area 0x800000-0xA00000 corresponds to PT entries 0-511

        pt.num_allocated = 0;
        pt.in_use = true;

        log("[PAGING] Created PT for PID ");
        log_dec(pid);
        log(", total allocated: ");
        log_dec(PHYS_PAGES_ALLOCATED);
        log("\r\n");

        pt.pml4_phys
    }
}

/// Allocate physical memory for user space and map it in the process's page tables
/// virt_start: virtual address start (should be 0x800000 aligned)
/// size: number of bytes to allocate
/// Returns number of pages allocated, or 0 on failure
pub fn map_user_pages(pid: usize, virt_start: u64, size: usize) -> usize {
    if pid >= MAX_PROCESSES {
        return 0;
    }

    unsafe {
        let pt = &mut PROCESS_PAGE_TABLES[pid];
        if !pt.in_use || pt.user_pt_phys == 0 {
            return 0;
        }

        let user_pt = pt.user_pt_phys as *mut PageTable;
        let num_pages = (size + PAGE_SIZE - 1) / PAGE_SIZE;

        // Calculate the PT index from virtual address
        // Virtual 0x800000 is PD entry 4, PT entry 0
        // Virtual 0x801000 is PD entry 4, PT entry 1, etc.
        let start_index = ((virt_start as usize) - USER_VIRT_START as usize) / PAGE_SIZE;

        for i in 0..num_pages {
            let pt_index = start_index + i;
            if pt_index >= 512 {
                break; // Out of user PT range
            }

            // Allocate a physical page for this virtual page
            let phys_page = alloc_phys_page();
            if phys_page == 0 {
                log("[PAGING] Failed to allocate physical page\r\n");
                return i;
            }

            // Map the virtual page to the physical page
            (*user_pt).entries[pt_index] = phys_page | PAGE_PRESENT | PAGE_WRITE | PAGE_USER;

            // Track the allocation
            if pt.num_allocated < pt.allocated_pages.len() {
                pt.allocated_pages[pt.num_allocated] = phys_page;
                pt.num_allocated += 1;
            }
        }

        num_pages
    }
}

/// Get the physical address for a user virtual address in a process's page tables
pub fn virt_to_phys(pid: usize, virt_addr: u64) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }

    unsafe {
        let pt = &PROCESS_PAGE_TABLES[pid];
        if !pt.in_use || pt.user_pt_phys == 0 {
            return 0;
        }

        // Check if in user space range (8MB-10MB)
        if virt_addr < USER_VIRT_START || virt_addr >= USER_VIRT_END {
            // For kernel addresses, it's identity mapped
            return virt_addr;
        }

        let user_pt = pt.user_pt_phys as *const PageTable;
        let pt_index = ((virt_addr as usize) - USER_VIRT_START as usize) / PAGE_SIZE;

        if pt_index >= 512 {
            return 0;
        }

        let entry = (*user_pt).entries[pt_index];
        
        if (entry & PAGE_PRESENT) == 0 {
            return 0;
        }

        // Physical frame address + offset within page
        (entry & !0xFFF) + (virt_addr & 0xFFF)
    }
}
/// Copy data to a process's user space (kernel -> user)
/// Uses the process's page tables to translate addresses
pub fn copy_to_user(pid: usize, user_virt: u64, src: *const u8, len: usize) {
    let mut copied = 0;
    for i in 0..len {
        let phys = virt_to_phys(pid, user_virt + i as u64);
        if phys != 0 {
            unsafe {
                *(phys as *mut u8) = *src.add(i);
                copied += 1;
            }
        }
    }
    // Only log for non-trivial copies (skip shell loading spam)
    if len < 1000 && len > 0 {
        log("[COPY] pid=");
        log_dec(pid);
        log(" virt=0x");
        log_hex(user_virt);
        log(" len=");
        log_dec(len);
        log(" copied=");
        log_dec(copied);
        log("\r\n");
    }
}

/// Free all memory allocated for a process's page tables
pub fn destroy_process_page_tables(pid: usize) {
    if pid >= MAX_PROCESSES {
        return;
    }

    unsafe {
        let pt = &mut PROCESS_PAGE_TABLES[pid];
        if !pt.in_use {
            return;
        }

        let freed_user_pages = pt.num_allocated;

        // Free all allocated user pages
        for i in 0..pt.num_allocated {
            if pt.allocated_pages[i] != 0 {
                free_phys_page(pt.allocated_pages[i]);
                pt.allocated_pages[i] = 0;
            }
        }
        pt.num_allocated = 0;

        // Free page table pages
        let mut freed_pt_pages = 0;
        if pt.pml4_phys != 0 {
            free_phys_page(pt.pml4_phys);
            pt.pml4_phys = 0;
            freed_pt_pages += 1;
        }
        if pt.pdpt_phys != 0 {
            free_phys_page(pt.pdpt_phys);
            pt.pdpt_phys = 0;
            freed_pt_pages += 1;
        }
        if pt.pd_phys != 0 {
            free_phys_page(pt.pd_phys);
            pt.pd_phys = 0;
            freed_pt_pages += 1;
        }
        if pt.user_pt_phys != 0 {
            free_phys_page(pt.user_pt_phys);
            pt.user_pt_phys = 0;
            freed_pt_pages += 1;
        }

        pt.in_use = false;

        log("[PAGING] Destroyed PID ");
        log_dec(pid);
        log(" freed ");
        log_dec(freed_user_pages);
        log("+");
        log_dec(freed_pt_pages);
        log(" pages, total allocated: ");
        log_dec(PHYS_PAGES_ALLOCATED);
        log("\r\n");
    }
}

/// Switch to a process's page tables (change CR3)
#[inline]
pub fn switch_to_process(pid: usize) {
    if pid >= MAX_PROCESSES {
        return;
    }

    unsafe {
        let pt = &PROCESS_PAGE_TABLES[pid];
        if !pt.in_use || pt.pml4_phys == 0 {
            return;
        }

        core::arch::asm!(
            "mov cr3, {0}",
            in(reg) pt.pml4_phys,
            options(nostack, preserves_flags)
        );
    }
}

/// Get CR3 value for a process
pub fn get_process_cr3(pid: usize) -> u64 {
    if pid >= MAX_PROCESSES {
        return 0;
    }
    unsafe { PROCESS_PAGE_TABLES[pid].pml4_phys }
}

/// Switch back to kernel page tables
#[inline]
pub fn switch_to_kernel() {
    unsafe {
        if KERNEL_CR3 != 0 {
            core::arch::asm!(
                "mov cr3, {0}",
                in(reg) KERNEL_CR3,
                options(nostack, preserves_flags)
            );
        }
    }
}

// ============================================================================
// Debug/logging helpers
// ============================================================================

fn log_hex(val: u64) {
    for i in (0..16).rev() {
        let nibble = ((val >> (i * 4)) & 0xF) as u8;
        let c = if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + nibble - 10
        };
        log_char(c);
    }
}

/// Initialize the paging system
pub fn init() {
    log("[PAGING] Initializing paging system\r\n");
    init_phys_allocator();
    init_kernel_page_tables();
    activate_kernel_page_tables();
    log("[PAGING] Paging system ready\r\n");
}
