// In-memory filesystem
#![allow(static_mut_refs)]
use crate::string::*;

const FS_MAX_FILES: usize = 128;
const FS_MAX_NAME_LEN: usize = 64;
const FS_MAX_PATH_LEN: usize = 256;
const FS_MAX_CONTENT_SIZE: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FsType {
    File = 0,
    Dir = 1,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FsEntry {
    used: bool,
    fs_type: FsType,
    name: [u8; FS_MAX_NAME_LEN],
    parent_idx: i32,
    size: usize,
    content: [u8; FS_MAX_CONTENT_SIZE],
}

// Don't initialize - will be in BSS (zeroed by entry.asm)
// Using a raw array with no initializer to avoid putting in .data section
#[link_section = ".bss"]
static mut FILESYSTEM: [FsEntry; FS_MAX_FILES] = unsafe { core::mem::zeroed() };

static mut CURRENT_DIR: [u8; FS_MAX_PATH_LEN] = [0; FS_MAX_PATH_LEN];

impl FsEntry {
    #[allow(dead_code)]
    const fn new() -> Self {
        FsEntry {
            used: false,
            fs_type: FsType::File,
            name: [0; FS_MAX_NAME_LEN],
            parent_idx: -1,
            size: 0,
            content: [0; FS_MAX_CONTENT_SIZE],
        }
    }
}

fn fs_find(path: &str) -> isize {
    let mut normalized = [0u8; FS_MAX_PATH_LEN];
    normalize_path(path, &mut normalized);
    let normalized_str = cstr_to_str(normalized.as_ptr());

    if normalized_str == "/" {
        return 0;
    }

    unsafe {
        for i in 0..FS_MAX_FILES {
            if !FILESYSTEM[i].used {
                continue;
            }

            let mut fullpath = [0u8; FS_MAX_PATH_LEN];
            build_full_path(i, &mut fullpath);
            let fullpath_str = cstr_to_str(fullpath.as_ptr());

            if fullpath_str == normalized_str {
                return i as isize;
            }
        }
    }

    -1
}

fn build_full_path(idx: usize, buffer: &mut [u8]) {
    unsafe {
        if idx == 0 {
            buffer[0] = b'/';
            buffer[1] = 0;
            return;
        }

        let mut parts: [[u8; FS_MAX_NAME_LEN]; 16] = [[0; FS_MAX_NAME_LEN]; 16];
        let mut depth = 0;
        let mut current_idx = idx;

        while current_idx > 0 && depth < 16 {
            for j in 0..FS_MAX_NAME_LEN {
                parts[depth][j] = FILESYSTEM[current_idx].name[j];
            }
            depth += 1;
            current_idx = FILESYSTEM[current_idx].parent_idx as usize;
        }

        buffer[0] = 0;
        for i in (0..depth).rev() {
            strcat(buffer.as_mut_ptr(), b"/\0".as_ptr());
            strcat(buffer.as_mut_ptr(), parts[i].as_ptr());
        }
    }
}

fn fs_find_free() -> isize {
    unsafe {
        for i in 1..FS_MAX_FILES {
            if !FILESYSTEM[i].used {
                return i as isize;
            }
        }
    }
    -1
}

fn get_parent_path(path: &str, parent: &mut [u8]) {
    let mut normalized = [0u8; FS_MAX_PATH_LEN];
    normalize_path(path, &mut normalized);

    strcpy(parent.as_mut_ptr(), normalized.as_ptr());

    let len = strlen(parent.as_ptr());
    for i in (0..len).rev() {
        if parent[i] == b'/' {
            if i == 0 {
                parent[1] = 0;
                return;
            } else {
                parent[i] = 0;
                return;
            }
        }
    }

    parent[0] = b'/';
    parent[1] = 0;
}

fn get_filename(path: &str, filename: &mut [u8]) {
    let mut normalized = [0u8; FS_MAX_PATH_LEN];
    normalize_path(path, &mut normalized);

    let len = strlen(normalized.as_ptr());
    for i in (0..len).rev() {
        if normalized[i] == b'/' {
            strcpy(filename.as_mut_ptr(), unsafe {
                normalized.as_ptr().add(i + 1)
            });
            return;
        }
    }

    strcpy(filename.as_mut_ptr(), normalized.as_ptr());
}

pub fn normalize_path(path: &str, normalized: &mut [u8]) {
    let mut temp = [0u8; FS_MAX_PATH_LEN];

    // Handle absolute vs relative path
    if path.starts_with("/") {
        for (i, &byte) in path.as_bytes().iter().enumerate() {
            if i >= FS_MAX_PATH_LEN - 1 {
                break;
            }
            temp[i] = byte;
        }
    } else {
        unsafe {
            strcpy(temp.as_mut_ptr(), CURRENT_DIR.as_ptr());
            let len = strlen(temp.as_ptr());
            if len > 1 {
                temp[len] = b'/';
                for (i, &byte) in path.as_bytes().iter().enumerate() {
                    if len + 1 + i >= FS_MAX_PATH_LEN - 1 {
                        break;
                    }
                    temp[len + 1 + i] = byte;
                }
            } else {
                for (i, &byte) in path.as_bytes().iter().enumerate() {
                    if len + i >= FS_MAX_PATH_LEN - 1 {
                        break;
                    }
                    temp[len + i] = byte;
                }
            }
        }
    }

    // Parse into components and handle . and ..
    let mut parts: [[u8; FS_MAX_NAME_LEN]; 32] = [[0; FS_MAX_NAME_LEN]; 32];
    let mut num_parts = 0;
    let mut pos = if temp[0] == b'/' { 1 } else { 0 };

    while temp[pos] != 0 && num_parts < 32 {
        let mut component = [0u8; FS_MAX_NAME_LEN];
        let mut clen = 0;

        while temp[pos] != 0 && temp[pos] != b'/' && clen < FS_MAX_NAME_LEN - 1 {
            component[clen] = temp[pos];
            clen += 1;
            pos += 1;
        }

        if clen > 0 {
            if component[0] == b'.' && component[1] == 0 {
                // Skip .
            } else if component[0] == b'.' && component[1] == b'.' && component[2] == 0 {
                // Go up
                if num_parts > 0 {
                    num_parts -= 1;
                }
            } else {
                for k in 0..=clen {
                    parts[num_parts][k] = component[k];
                }
                num_parts += 1;
            }
        }

        if temp[pos] == b'/' {
            pos += 1;
        }
    }

    // Build normalized path
    if num_parts == 0 {
        normalized[0] = b'/';
        normalized[1] = 0;
    } else {
        let mut npos = 0;
        for i in 0..num_parts {
            normalized[npos] = b'/';
            npos += 1;
            let mut k = 0;
            while parts[i][k] != 0 && npos < FS_MAX_PATH_LEN - 1 {
                normalized[npos] = parts[i][k];
                npos += 1;
                k += 1;
            }
        }
        normalized[npos] = 0;
    }
}

pub fn init() {
    unsafe {
        // BSS is already zeroed
        // Create root directory
        FILESYSTEM[0].used = true;
        FILESYSTEM[0].fs_type = FsType::Dir;
        FILESYSTEM[0].name[0] = b'/';
        FILESYSTEM[0].parent_idx = -1;

        CURRENT_DIR[0] = b'/';
        CURRENT_DIR[1] = 0;

        // Create some default files
        create_file(
            "/readme.txt",
            "Welcome to Rix!\nType 'help' for commands.\n",
        );
        create_file("/hello.txt", "Hello, World!\n");
        create_dir("/home");
        create_dir("/tmp");
    }
}

pub fn create_file(path: &str, content: &str) -> i32 {
    if fs_find(path) >= 0 {
        return write_file(path, content);
    }

    let slot = fs_find_free();
    if slot < 0 {
        return -1;
    }

    let mut parent_path = [0u8; FS_MAX_PATH_LEN];
    get_parent_path(path, &mut parent_path);

    let parent_idx = fs_find(cstr_to_str(parent_path.as_ptr()));
    if parent_idx < 0 {
        return -1;
    }

    unsafe {
        if FILESYSTEM[parent_idx as usize].fs_type != FsType::Dir {
            return -1;
        }

        let mut filename = [0u8; FS_MAX_NAME_LEN];
        get_filename(path, &mut filename);

        let slot = slot as usize;
        FILESYSTEM[slot].used = true;
        FILESYSTEM[slot].fs_type = FsType::File;
        FILESYSTEM[slot].parent_idx = parent_idx as i32;
        strncpy(
            FILESYSTEM[slot].name.as_mut_ptr(),
            filename.as_ptr(),
            FS_MAX_NAME_LEN - 1,
        );

        let len = content.len().min(FS_MAX_CONTENT_SIZE - 1);
        for i in 0..len {
            FILESYSTEM[slot].content[i] = content.as_bytes()[i];
        }
        FILESYSTEM[slot].content[len] = 0;
        FILESYSTEM[slot].size = len;
    }

    0
}

pub fn create_dir(path: &str) -> i32 {
    if fs_find(path) >= 0 {
        return -1;
    }

    let slot = fs_find_free();
    if slot < 0 {
        return -1;
    }

    let mut parent_path = [0u8; FS_MAX_PATH_LEN];
    get_parent_path(path, &mut parent_path);

    let parent_idx = fs_find(cstr_to_str(parent_path.as_ptr()));
    if parent_idx < 0 {
        return -1;
    }

    unsafe {
        if FILESYSTEM[parent_idx as usize].fs_type != FsType::Dir {
            return -1;
        }

        let mut dirname = [0u8; FS_MAX_NAME_LEN];
        get_filename(path, &mut dirname);

        let slot = slot as usize;
        FILESYSTEM[slot].used = true;
        FILESYSTEM[slot].fs_type = FsType::Dir;
        FILESYSTEM[slot].parent_idx = parent_idx as i32;
        strncpy(
            FILESYSTEM[slot].name.as_mut_ptr(),
            dirname.as_ptr(),
            FS_MAX_NAME_LEN - 1,
        );
        FILESYSTEM[slot].size = 0;
    }

    0
}

pub fn read_file(path: &str, buffer: &mut [u8]) -> isize {
    let idx = fs_find(path);
    if idx < 0 {
        return -1;
    }

    unsafe {
        if FILESYSTEM[idx as usize].fs_type != FsType::File {
            return -1;
        }

        let len = FILESYSTEM[idx as usize].size.min(buffer.len() - 1);
        for i in 0..len {
            buffer[i] = FILESYSTEM[idx as usize].content[i];
        }
        buffer[len] = 0;

        len as isize
    }
}

pub fn write_file(path: &str, content: &str) -> i32 {
    let idx = fs_find(path);
    if idx < 0 {
        return create_file(path, content);
    }

    unsafe {
        if FILESYSTEM[idx as usize].fs_type != FsType::File {
            return -1;
        }

        let len = content.len().min(FS_MAX_CONTENT_SIZE - 1);
        for i in 0..len {
            FILESYSTEM[idx as usize].content[i] = content.as_bytes()[i];
        }
        FILESYSTEM[idx as usize].content[len] = 0;
        FILESYSTEM[idx as usize].size = len;
    }

    0
}

pub fn delete(path: &str) -> i32 {
    let idx = fs_find(path);
    if idx <= 0 {
        return -1;
    }

    unsafe {
        // If directory, check if empty
        if FILESYSTEM[idx as usize].fs_type == FsType::Dir {
            for i in 1..FS_MAX_FILES {
                if FILESYSTEM[i].used && FILESYSTEM[i].parent_idx == idx as i32 {
                    return -1;
                }
            }
        }

        FILESYSTEM[idx as usize].used = false;
    }

    0
}

pub fn list_dir(path: &str, buffer: &mut [u8]) -> i32 {
    let dir_idx = fs_find(path);
    if dir_idx < 0 {
        return -1;
    }

    unsafe {
        if FILESYSTEM[dir_idx as usize].fs_type != FsType::Dir {
            return -1;
        }

        buffer[0] = 0;
        let mut pos = 0;

        for i in 1..FS_MAX_FILES {
            if FILESYSTEM[i].used && FILESYSTEM[i].parent_idx == dir_idx as i32 {
                let name_len = strlen(FILESYSTEM[i].name.as_ptr());
                if pos + name_len + 3 < buffer.len() {
                    strcat(buffer.as_mut_ptr(), FILESYSTEM[i].name.as_ptr());
                    if FILESYSTEM[i].fs_type == FsType::Dir {
                        strcat(buffer.as_mut_ptr(), b"/\n\0".as_ptr());
                    } else {
                        strcat(buffer.as_mut_ptr(), b"\n\0".as_ptr());
                    }
                    pos = strlen(buffer.as_ptr());
                }
            }
        }
    }

    0
}

pub fn exists(path: &str) -> bool {
    fs_find(path) >= 0
}

pub fn get_type(path: &str) -> FsType {
    let idx = fs_find(path);
    if idx >= 0 {
        unsafe { FILESYSTEM[idx as usize].fs_type }
    } else {
        FsType::File
    }
}

pub fn get_cwd(buffer: &mut [u8]) {
    unsafe {
        let len = strlen(CURRENT_DIR.as_ptr()).min(buffer.len() - 1);
        for i in 0..len {
            buffer[i] = CURRENT_DIR[i];
        }
        buffer[len] = 0;
    }
}

pub fn change_dir(path: &str) -> i32 {
    let mut normalized = [0u8; FS_MAX_PATH_LEN];
    normalize_path(path, &mut normalized);

    let idx = fs_find(cstr_to_str(normalized.as_ptr()));
    if idx < 0 {
        return -1;
    }

    unsafe {
        if FILESYSTEM[idx as usize].fs_type != FsType::Dir {
            return -1;
        }

        strcpy(CURRENT_DIR.as_mut_ptr(), normalized.as_ptr());
    }

    0
}
