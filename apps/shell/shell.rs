//! RIX User Shell - A shell running in user mode (ring 3)
//!
//! This shell provides the same functionality as the kernel shell but runs
//! in user mode. If it crashes, the kernel will automatically restart it.

#![no_std]
#![no_main]
#![allow(dead_code)]
#![allow(static_mut_refs)]

#[path = "../userlib.rs"]
mod userlib;

use userlib::*;

// Simple Vec implementation for no_std
struct Vec<T, const N: usize> {
    data: [Option<T>; N],
    len: usize,
}

impl<T: Copy, const N: usize> Vec<T, N> {
    fn new() -> Self {
        Vec {
            data: [None; N],
            len: 0,
        }
    }

    fn push(&mut self, value: T) {
        if self.len < N {
            self.data[self.len] = Some(value);
            self.len += 1;
        }
    }

    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, index: usize) -> Option<&T> {
        if index < self.len {
            self.data[index].as_ref()
        } else {
            None
        }
    }
}

fn print_hex_digit(val: u8) {
    let c = if val < 10 {
        b'0' + val
    } else {
        b'a' + val - 10
    };
    let s = [c, 0];
    print_cstr(s.as_ptr());
}

fn print_hex(val: u64) {
    print("0x");
    for i in (0..16).rev() {
        let digit = ((val >> (i * 4)) & 0xf) as u8;
        print_hex_digit(digit);
    }
}

fn print_prompt() {
    let mut cwd = [0u8; 256];
    getcwd(cwd.as_mut_ptr(), 256);

set_color(COLOR_LIGHT_GREEN, COLOR_BLACK);
    print("rix");
    set_color(COLOR_WHITE, COLOR_BLACK);
    print(":");
    set_color(COLOR_LIGHT_BLUE, COLOR_BLACK);
    print_cstr(cwd.as_ptr());
    set_color(COLOR_WHITE, COLOR_BLACK);
    print("$ ");
    set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
}

fn parse_command<'a>(cmd: &'a str) -> (&'a str, Vec<&'a str, 16>) {
    let mut args = Vec::new();
    let mut parts = cmd.split_whitespace();

    let command = parts.next().unwrap_or("");
    for part in parts {
        if args.len() < 16 {
            args.push(part);
        }
    }

    (command, args)
}

fn execute(command: &str) {
    // Check for background execution (ends with &)
    let (cmd_clean, run_background) = if command.trim().ends_with('&') {
        let trimmed = command.trim();
        // Remove the trailing & and also trim any space before it
        (trimmed[..trimmed.len()-1].trim(), true)
    } else {
        (command.trim(), false)
    };
    
    let (cmd, args) = parse_command(cmd_clean);

    match cmd {
        "help" => cmd_help(),
        "clear" => cmd_clear(),
        "programs" | "apps" => cmd_apps(),
        "ps" => cmd_ps(),
        "kill" => {
            if args.len() > 0 {
                cmd_kill(args.get(0).unwrap());
            } else {
                print("Usage: kill <pid or name>\n");
            }
        }
        "ls" => cmd_ls(if args.len() > 0 {
            args.get(0).copied()
        } else {
            None
        }),
        "cat" => {
            if args.len() > 0 {
                cmd_cat(args.get(0).unwrap());
            } else {
                print("Usage: cat <filename>\n");
            }
        }
        "mkdir" => {
            if args.len() > 0 {
                cmd_mkdir(args.get(0).unwrap());
            } else {
                print("Usage: mkdir <dirname>\n");
            }
        }
        "touch" => {
            if args.len() > 0 {
                cmd_touch(args.get(0).unwrap());
            } else {
                print("Usage: touch <filename>\n");
            }
        }
        "rm" => {
            if args.len() > 0 {
                cmd_rm(args.get(0).unwrap());
            } else {
                print("Usage: rm <file or directory>\n");
            }
        }
        "cd" => {
            if args.len() > 0 {
                cmd_cd(args.get(0).unwrap());
            } else {
                // Go to root
                let root = b"/\0";
                chdir(root.as_ptr());
            }
        }
        "pwd" => cmd_pwd(),
        "echo" => cmd_echo(&args),
        "colors" => cmd_colors(),
        "edit" => {
            if args.len() > 0 {
                cmd_edit(args.get(0).unwrap());
            } else {
                print("Usage: edit <filename>\n");
            }
        }
        "reboot" => cmd_reboot(),
        _ => {
            // Try to execute as an app
            let mut name_buf = [0u8; 64];
            let cmd_bytes = cmd.as_bytes();
            for (i, &b) in cmd_bytes.iter().enumerate() {
                if i < 63 {
                    name_buf[i] = b;
                }
            }
            name_buf[cmd_bytes.len().min(63)] = 0;

            if appexists(name_buf.as_ptr()) {
                if run_background {
                    // Spawn as background process
                    let pid = spawn(name_buf.as_ptr());
                    if pid > 0 {
                        set_color(COLOR_LIGHT_GREEN, COLOR_BLACK);
                        print("[");
                        print_num(pid as i64);
                        print("] ");
                        print(cmd);
                        print(" started in background\n");
                        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
                    } else {
                        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
                        print("Failed to spawn background process\n");
                        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
                    }
                } else {
                    // Run in foreground (original behavior)
                    // Build argv array
                    static mut ARG_BUFFER: [[u8; 128]; 17] = [[0u8; 128]; 17];
                    static mut ARGV_PTRS: [*const u8; 17] = [core::ptr::null(); 17];

                    let argc = 1 + args.len();

                    unsafe {
                        // Copy command name
                        for (i, &b) in cmd_bytes.iter().enumerate() {
                            if i < 127 {
                                ARG_BUFFER[0][i] = b;
                            }
                        }
                        ARG_BUFFER[0][cmd_bytes.len().min(127)] = 0;
                        ARGV_PTRS[0] = ARG_BUFFER[0].as_ptr();

                        // Copy arguments
                        for i in 0..args.len() {
                            if let Some(arg) = args.get(i) {
                                let arg_bytes = arg.as_bytes();
                                // Clear the buffer first
                                for j in 0..128 {
                                    ARG_BUFFER[i + 1][j] = 0;
                                }
                                for (j, &b) in arg_bytes.iter().enumerate() {
                                    if j < 127 {
                                        ARG_BUFFER[i + 1][j] = b;
                                    }
                                }
                                ARG_BUFFER[i + 1][arg_bytes.len().min(127)] = 0;
                                ARGV_PTRS[i + 1] = ARG_BUFFER[i + 1].as_ptr();
                            }
                        }
                        ARGV_PTRS[argc] = core::ptr::null();

                        let result = exec(name_buf.as_ptr(), argc, ARGV_PTRS.as_ptr());
                        // Always reset color first after any app execution
                        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
                        if result != 0 && result != -1i64 {
                            set_color(COLOR_LIGHT_RED, COLOR_BLACK);
                            print("Program exited with error code: ");
                            print_num(result);
                            set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
                            print("\n");
                        }
                    }
                }
            } else {
                set_color(COLOR_LIGHT_RED, COLOR_BLACK);
                print("Unknown command: ");
                print(cmd);
                set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
                print("\n");
            }
        }
    }
}

fn cmd_help() {
    set_color(COLOR_YELLOW, COLOR_BLACK);
    print("\nAvailable commands:\n");
    set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    print("  help          - Show this help message\n");
    print("  clear         - Clear the screen\n");
    print("  apps          - List available apps\n");
    print("  ps            - List running processes\n");
    print("  kill <pid|name> - Kill a process by PID or name\n");
    print("  ls [path]     - List directory contents\n");
    print("  cat <file>    - Display file contents\n");
    print("  edit <file>   - Edit a file (simple line editor)\n");
    print("  mkdir <dir>   - Create a directory\n");
    print("  touch <file>  - Create an empty file\n");
    print("  rm <path>     - Remove a file or directory\n");
    print("  cd <dir>      - Change current directory\n");
    print("  pwd           - Print working directory\n");
    print("  echo <text>   - Print text\n");
    print("  colors        - Show available VGA colors\n");
    print("  reboot        - Reboot the system\n");
    print("\nTo run an app, just type its name (e.g., 'calc 2+2').\n");
    print("Add & to run in background (e.g., 'ping &').\n");
    print("\n");
}

fn cmd_ps() {
    set_color(COLOR_YELLOW, COLOR_BLACK);
    print("PID   NAME            STATE\n");
    set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    
    // Buffer to receive process list
    let mut buf = [0u8; 2048];
    let len = ps(buf.as_mut_ptr(), buf.len());
    
    if len > 0 {
        // Print the buffer contents (null-terminated)
        print_cstr(buf.as_ptr());
    }
}

fn cmd_kill(target: &str) {
    // Try to parse as PID first
    let mut is_num = true;
    let mut pid: u64 = 0;
    
    for c in target.chars() {
        if c >= '0' && c <= '9' {
            pid = pid * 10 + (c as u64 - '0' as u64);
        } else {
            is_num = false;
            break;
        }
    }
    
    let result = if is_num && pid > 0 {
        kill_pid(pid)
    } else {
        // Kill by name
        let mut name_buf = [0u8; 64];
        let bytes = target.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            if i < 63 {
                name_buf[i] = b;
            }
        }
        name_buf[bytes.len().min(63)] = 0;
        kill_name(name_buf.as_ptr())
    };
    
    if result == 0 {
        set_color(COLOR_LIGHT_GREEN, COLOR_BLACK);
        print("Process killed\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    } else if result == -1 {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Process not found\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    } else if result == -2 {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot kill kernel process\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_clear() {
    clear();
}

fn cmd_apps() {
    let mut buffer = [0u8; 1024];
    if listapps(buffer.as_mut_ptr(), 1024) == 0 {
        if strlen(buffer.as_ptr()) > 0 {
            set_color(COLOR_YELLOW, COLOR_BLACK);
            print("Available apps:\n");
            set_color(COLOR_LIGHT_CYAN, COLOR_BLACK);

            // Filter out "shell" from the list since we're already in shell
            let s = cstr_to_str(buffer.as_ptr());
            for line in s.lines() {
                let trimmed = line.trim();
                // Each app is listed with "  name" format, so check if it's "shell"
                if !trimmed.is_empty() && trimmed != "shell" {
                    print("  ");
                    print(trimmed);
                    print("\n");
                }
            }

            set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
        } else {
            print("No apps available.\n");
        }
    } else {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Error: Could not list apps\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_ls(path: Option<&str>) {
    let mut buffer = [0u8; 1024];

    let result = if let Some(p) = path {
        let mut path_buf = [0u8; 256];
        let p_bytes = p.as_bytes();
        for (i, &b) in p_bytes.iter().enumerate() {
            if i < 255 {
                path_buf[i] = b;
            }
        }
        path_buf[p_bytes.len().min(255)] = 0;
        listdir(path_buf.as_ptr(), buffer.as_mut_ptr(), 1024)
    } else {
        listdir(core::ptr::null(), buffer.as_mut_ptr(), 1024)
    };

    if result == 0 {
        if strlen(buffer.as_ptr()) > 0 {
            print_cstr(buffer.as_ptr());
        } else {
            print("(empty directory)\n");
        }
    } else {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot list directory\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_cd(dirname: &str) {
    let mut path_buf = [0u8; 256];
    let d_bytes = dirname.as_bytes();
    for (i, &b) in d_bytes.iter().enumerate() {
        if i < 255 {
            path_buf[i] = b;
        }
    }
    path_buf[d_bytes.len().min(255)] = 0;

    if chdir(path_buf.as_ptr()) != 0 {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot change to directory: ");
        print(dirname);
        print("\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_pwd() {
    let mut cwd = [0u8; 256];
    getcwd(cwd.as_mut_ptr(), 256);
    print_cstr(cwd.as_ptr());
    print("\n");
}

fn cmd_echo(args: &Vec<&str, 16>) {
    for i in 0..args.len() {
        if i > 0 {
            print(" ");
        }
        if let Some(arg) = args.get(i) {
            print(arg);
        }
    }
    print("\n");
}

fn cmd_cat(filename: &str) {
    let mut path_buf = [0u8; 256];
    let f_bytes = filename.as_bytes();
    for (i, &b) in f_bytes.iter().enumerate() {
        if i < 255 {
            path_buf[i] = b;
        }
    }
    path_buf[f_bytes.len().min(255)] = 0;

    let mut buffer = [0u8; 4096];
    let result = readfile(path_buf.as_ptr(), buffer.as_mut_ptr(), 4095);

    if result >= 0 {
        buffer[result as usize] = 0;
        print_cstr(buffer.as_ptr());
        // Add newline if file doesn't end with one
        if result > 0 && buffer[(result - 1) as usize] != b'\n' {
            print("\n");
        }
    } else {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot read file: ");
        print(filename);
        print("\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_mkdir(dirname: &str) {
    let mut path_buf = [0u8; 256];
    let d_bytes = dirname.as_bytes();
    for (i, &b) in d_bytes.iter().enumerate() {
        if i < 255 {
            path_buf[i] = b;
        }
    }
    path_buf[d_bytes.len().min(255)] = 0;

    if mkdir(path_buf.as_ptr()) != 0 {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot create directory: ");
        print(dirname);
        print("\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_touch(filename: &str) {
    let mut path_buf = [0u8; 256];
    let f_bytes = filename.as_bytes();
    for (i, &b) in f_bytes.iter().enumerate() {
        if i < 255 {
            path_buf[i] = b;
        }
    }
    path_buf[f_bytes.len().min(255)] = 0;

    // Create empty file
    if writefile(path_buf.as_ptr(), core::ptr::null(), 0) != 0 {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot create file: ");
        print(filename);
        print("\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_rm(path: &str) {
    let mut path_buf = [0u8; 256];
    let p_bytes = path.as_bytes();
    for (i, &b) in p_bytes.iter().enumerate() {
        if i < 255 {
            path_buf[i] = b;
        }
    }
    path_buf[p_bytes.len().min(255)] = 0;

    if delete(path_buf.as_ptr()) != 0 {
        set_color(COLOR_LIGHT_RED, COLOR_BLACK);
        print("Cannot remove: ");
        print(path);
        print("\n");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    }
}

fn cmd_edit(filename: &str) {
    // Buffer for file content
    static mut CONTENT: [u8; 4096] = [0u8; 4096];
    let content = unsafe { &mut CONTENT };
    let mut content_len: usize = 0;

    // Build null-terminated filename
    let mut path_buf = [0u8; 256];
    let f_bytes = filename.as_bytes();
    for (i, &b) in f_bytes.iter().enumerate() {
        if i < 255 {
            path_buf[i] = b;
        }
    }
    path_buf[f_bytes.len().min(255)] = 0;

    // Load existing content if file exists
    if exists(path_buf.as_ptr()) {
        let len = readfile(path_buf.as_ptr(), content.as_mut_ptr(), 4095);
        if len >= 0 {
            content_len = len as usize;
            content[content_len] = 0;
        }
    }

    set_color(COLOR_YELLOW, COLOR_BLACK);
    print("\n--- Editing: ");
    print(filename);
    print(" ---\n");
    set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    print("Enter text line by line. Type ':w' to save, ':q' to quit, ':wq' to save and quit.\n\n");

    // Show current content if any
    if content_len > 0 {
        print("Current content:\n");
        set_color(COLOR_DARK_GRAY, COLOR_BLACK);
        print_cstr(content.as_ptr());
        if content[content_len - 1] != b'\n' {
            print("\n");
        }
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
        print("\nNew content (will replace existing):\n");
        content_len = 0;
    }

    let mut line = [0u8; 256];

    loop {
        set_color(COLOR_DARK_GRAY, COLOR_BLACK);
        print("> ");
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);

        let len = readline(line.as_mut_ptr(), 255);
        if len <= 0 {
            continue;
        }

        let line_str = cstr_to_str(line.as_ptr());

        if line_str == ":q" {
            print("Quit without saving.\n");
            break;
        } else if line_str == ":w" {
            if writefile(path_buf.as_ptr(), content.as_ptr(), content_len) == 0 {
                set_color(COLOR_LIGHT_GREEN, COLOR_BLACK);
                print("Saved.\n");
                set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
            } else {
                set_color(COLOR_LIGHT_RED, COLOR_BLACK);
                print("Error saving file.\n");
                set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
            }
        } else if line_str == ":wq" {
            if writefile(path_buf.as_ptr(), content.as_ptr(), content_len) == 0 {
                set_color(COLOR_LIGHT_GREEN, COLOR_BLACK);
                print("Saved and quit.\n");
                set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
            } else {
                set_color(COLOR_LIGHT_RED, COLOR_BLACK);
                print("Error saving file.\n");
                set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
            }
            break;
        } else {
            // Add line to content
            let line_len = line_str.len();
            if content_len + line_len + 2 < 4096 {
                for (i, b) in line_str.bytes().enumerate() {
                    content[content_len + i] = b;
                }
                content_len += line_len;
                content[content_len] = b'\n';
                content_len += 1;
            } else {
                set_color(COLOR_LIGHT_RED, COLOR_BLACK);
                print("File too large!\n");
                set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
            }
        }
    }
}

fn cmd_colors() {
    print("\nVGA Text Mode Colors:\n\n");
    
    // Array of color names matching their index
    let colors: [(&str, u8); 16] = [
        ("Black", COLOR_BLACK),
        ("Blue", COLOR_BLUE),
        ("Green", COLOR_GREEN),
        ("Cyan", COLOR_CYAN),
        ("Red", COLOR_RED),
        ("Magenta", COLOR_MAGENTA),
        ("Brown", COLOR_BROWN),
        ("Light Gray", COLOR_LIGHT_GRAY),
        ("Dark Gray", COLOR_DARK_GRAY),
        ("Light Blue", COLOR_LIGHT_BLUE),
        ("Light Green", COLOR_LIGHT_GREEN),
        ("Light Cyan", COLOR_LIGHT_CYAN),
        ("Light Red", COLOR_LIGHT_RED),
        ("Pink", COLOR_PINK),
        ("Yellow", COLOR_YELLOW),
        ("White", COLOR_WHITE),
    ];
    
    for (name, color) in colors.iter() {
        // Print color code
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
        if *color < 10 {
            print(" ");
        }
        print_num(*color as i64);
        print(": ");
        
        // Print sample text in that color (use light gray bg for black text)
        let bg = if *color == 0 { 7u8 } else { 0u8 };
        set_color(*color, bg);
        print("##"); // Sample colored text
        print(" ");
        print(name);
        
        // Reset and newline
        set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
        print("\n");
    }
    print("\n");
}

fn cmd_reboot() {
    // Use PS/2 keyboard controller reset
    // Write 0xFE to port 0x64
    unsafe {
        core::arch::asm!("mov al, 0xFE", "out 0x64, al", options(nostack, nomem));
    }
    // If that doesn't work, loop forever
    loop {}
}

fn print_num(mut n: i64) {
    if n < 0 {
        print("-");
        n = -n;
    }
    if n == 0 {
        print("0");
        return;
    }

    let mut buf = [0u8; 20];
    let mut i = 0;
    while n > 0 {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }

    // Print in reverse
    while i > 0 {
        i -= 1;
        let s = [buf[i], 0];
        print(unsafe { core::str::from_utf8_unchecked(&s[..1]) });
    }
}

// String helper trait
trait StrExt {
    fn split_whitespace(&self) -> SplitWhitespace<'_>;
    fn lines(&self) -> Lines<'_>;
    fn trim(&self) -> &str;
}

impl StrExt for str {
    fn split_whitespace(&self) -> SplitWhitespace<'_> {
        SplitWhitespace { s: self, pos: 0 }
    }

    fn lines(&self) -> Lines<'_> {
        Lines { s: self, pos: 0 }
    }

    fn trim(&self) -> &str {
        let bytes = self.as_bytes();
        let mut start = 0;
        let mut end = bytes.len();

        while start < end
            && (bytes[start] == b' '
                || bytes[start] == b'\t'
                || bytes[start] == b'\n'
                || bytes[start] == b'\r')
        {
            start += 1;
        }
        while end > start
            && (bytes[end - 1] == b' '
                || bytes[end - 1] == b'\t'
                || bytes[end - 1] == b'\n'
                || bytes[end - 1] == b'\r')
        {
            end -= 1;
        }

        &self[start..end]
    }
}

struct SplitWhitespace<'a> {
    s: &'a str,
    pos: usize,
}

impl<'a> Iterator for SplitWhitespace<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.s.as_bytes();

        // Skip whitespace
        while self.pos < bytes.len() && (bytes[self.pos] == b' ' || bytes[self.pos] == b'\t') {
            self.pos += 1;
        }

        if self.pos >= bytes.len() {
            return None;
        }

        let start = self.pos;

        // Find end of word
        while self.pos < bytes.len() && bytes[self.pos] != b' ' && bytes[self.pos] != b'\t' {
            self.pos += 1;
        }

        Some(&self.s[start..self.pos])
    }
}

struct Lines<'a> {
    s: &'a str,
    pos: usize,
}

impl<'a> Iterator for Lines<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.s.as_bytes();

        if self.pos >= bytes.len() {
            return None;
        }

        let start = self.pos;

        // Find end of line
        while self.pos < bytes.len() && bytes[self.pos] != b'\n' {
            self.pos += 1;
        }

        let end = self.pos;

        // Skip the newline
        if self.pos < bytes.len() {
            self.pos += 1;
        }

        Some(&self.s[start..end])
    }
}

/// Non-blocking readline that yields CPU while waiting for input
/// This allows background processes to run while waiting for user input
fn nb_readline(buffer: &mut [u8], max_len: usize) -> usize {
    let mut pos = 0;

    loop {
        // Try to read a character (non-blocking, no echo)
        let c = try_read_char();
        
        if c == 0 {
            // No key available - yield CPU to let other processes run
            yield_cpu();
            continue;
        }

        if c == b'\n' {
            print("\n");
            if pos < max_len {
                buffer[pos] = 0;
            }
            return pos;
        } else if c == b'\x08' || c == 127 {
            // Backspace or DEL
            if pos > 0 {
                pos -= 1;
                // Erase character on screen
                print("\x08 \x08");
            }
        } else if c >= 32 && c < 127 {
            if pos < max_len - 1 {
                buffer[pos] = c;
                pos += 1;
                // Echo character
                let s = [c];
                print(unsafe { core::str::from_utf8_unchecked(&s) });
            }
        }
    }
}

fn print_banner() {
    set_color(COLOR_LIGHT_CYAN, COLOR_BLACK);
    print(" ____  ___ __  __\n");
    print("|  _ \\|_ _|\\ \\/ /\n");
    print("| |_) || |  \\  / \n");
    print("|  _ < | |  /  \\ \n");
    print("|_| \\_\\___|/_/\\_\\\n");
    print("\n");

    set_color(COLOR_WHITE, COLOR_BLACK);
    print("RIX - A minimal x64 Operating System in Rust\n");
    set_color(COLOR_DARK_GRAY, COLOR_BLACK);
    print("Created by ");
    set_color(COLOR_YELLOW, COLOR_BLACK);
    print("Intelligentia Artificialis");
    set_color(COLOR_DARK_GRAY, COLOR_BLACK);
    print(", guided by ");
    set_color(COLOR_YELLOW, COLOR_BLACK);
    print("Homo Sapiens");
    set_color(COLOR_DARK_GRAY, COLOR_BLACK);
    print("!\n");
    print("User Shell - Running in ");
    set_color(COLOR_WHITE, COLOR_BLACK);
    print("Ring 3 (User Mode)\n");
    set_color(COLOR_DARK_GRAY, COLOR_BLACK);
    print("Version 1.0 - Built ");
    print(env!("BUILD_DATE"));
    print(" ");
    print(env!("BUILD_TIME"));
    print("\n\n");
    set_color(COLOR_LIGHT_GRAY, COLOR_BLACK);
    print("Type 'help' for available commands.\n\n");
}

#[no_mangle]
pub extern "C" fn _start(_argc: i32, _argv: *const *const u8, _api_ptr: usize) -> i32 {
    clear();
    print_banner();

    let mut command_buf = [0u8; 256];

    loop {
        print_prompt();

        // Use non-blocking readline that yields to allow background processes
        // This is more efficient than kernel-blocking because preemption 
        // happens in user mode where context switching is clean
        let len = nb_readline(&mut command_buf, 255);

        if len == 0 {
            continue;
        }

        // Convert to string
        let cmd = unsafe { core::str::from_utf8_unchecked(&command_buf[..len]) };

        execute(cmd.trim());
    }
}
