// Shell implementation
#![allow(static_mut_refs)]
use crate::fs;
use crate::io;
use crate::keyboard;
use crate::loader;
use crate::string::*;
use crate::vga;

const MAX_COMMAND_LEN: usize = 256;
#[allow(dead_code)]
const MAX_ARGS: usize = 16;

pub fn init() {
    // Nothing special to initialize
}

fn print_prompt() {
    let mut cwd = [0u8; 256];
    fs::get_cwd(&mut cwd);
    let cwd_str = cstr_to_str(cwd.as_ptr());

    vga::set_color(vga::Color::LightGreen, vga::Color::Black);
    vga::print("rix");
    vga::set_color(vga::Color::White, vga::Color::Black);
    vga::print(":");
    vga::set_color(vga::Color::LightBlue, vga::Color::Black);
    vga::print(cwd_str);
    vga::set_color(vga::Color::White, vga::Color::Black);
    vga::print("$ ");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);
}

pub fn run() -> ! {
    vga::set_color(vga::Color::LightCyan, vga::Color::Black);
    vga::print("\n=== Rix Shell ===\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);
    vga::print("Type 'help' for available commands.\n");
    vga::set_color(vga::Color::Yellow, vga::Color::Black);
    vga::print("*** Click this window and press a key to start ***\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);
    vga::print("\n");

    loop {
        print_prompt();

        let mut command_buffer = [0u8; MAX_COMMAND_LEN];
        keyboard::readline(&mut command_buffer, MAX_COMMAND_LEN);

        let cmd_str = cstr_to_str(command_buffer.as_ptr());
        if !cmd_str.is_empty() {
            execute(cmd_str);
        }
    }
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

pub fn execute(command: &str) {
    let (cmd, args) = parse_command(command);

    match cmd {
        "help" => cmd_help(),
        "clear" => cmd_clear(),
        "programs" | "apps" => cmd_apps(),
        "ls" => cmd_ls(if args.len() > 0 {
            args.get(0).copied()
        } else {
            None
        }),
        "cat" => {
            if args.len() > 0 {
                cmd_cat(args.get(0).unwrap());
            } else {
                vga::print("Usage: cat <filename>\n");
            }
        }
        "mkdir" => {
            if args.len() > 0 {
                cmd_mkdir(args.get(0).unwrap());
            } else {
                vga::print("Usage: mkdir <dirname>\n");
            }
        }
        "touch" => {
            if args.len() > 0 {
                cmd_touch(args.get(0).unwrap());
            } else {
                vga::print("Usage: touch <filename>\n");
            }
        }
        "rm" => {
            if args.len() > 0 {
                cmd_rm(args.get(0).unwrap());
            } else {
                vga::print("Usage: rm <path>\n");
            }
        }
        "cd" => {
            if args.len() > 0 {
                cmd_cd(args.get(0).unwrap());
            } else {
                fs::change_dir("/");
            }
        }
        "pwd" => cmd_pwd(),
        "echo" => cmd_echo(&args),
        "edit" => {
            if args.len() > 0 {
                cmd_edit(args.get(0).unwrap());
            } else {
                vga::print("Usage: edit <filename>\n");
            }
        }
        "reboot" => cmd_reboot(),
        _ => {
            // Try to execute as an app
            if loader::app_exists(cmd) {
                // Build C-style argv array
                // argv[0] = command name, argv[1...] = args, argv[argc] = null
                let argc = 1 + args.len();

                // Store null-terminated strings in a buffer
                static mut ARG_BUFFER: [[u8; 128]; 17] = [[0u8; 128]; 17];
                static mut ARGV_PTRS: [*const u8; 17] = [core::ptr::null(); 17];

                unsafe {
                    // Copy command name
                    let cmd_bytes = cmd.as_bytes();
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

                    let result = loader::app_execute(cmd, argc, ARGV_PTRS.as_ptr());
                    if result != 0 {
                        vga::error("Program exited with error code: ");
                        vga::print_dec(result as i64);
                        vga::print("\n");
                    }
                }
            } else {
                vga::error("Unknown command: ");
                vga::print(cmd);
                vga::print("\n");
            }
        }
    }
}

fn cmd_help() {
    vga::set_color(vga::Color::Yellow, vga::Color::Black);
    vga::print("\nAvailable commands:\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);
    vga::print("  help          - Show this help message\n");
    vga::print("  clear         - Clear the screen\n");
    vga::print("  apps          - List available apps\n");
    vga::print("  ls [path]     - List directory contents\n");
    vga::print("  cat <file>    - Display file contents\n");
    vga::print("  edit <file>   - Edit a file (simple line editor)\n");
    vga::print("  touch <file>  - Create empty file\n");
    vga::print("  mkdir <dir>   - Create a directory\n");
    vga::print("  rm <path>     - Remove a file or empty directory\n");
    vga::print("  cd <dir>      - Change current directory\n");
    vga::print("  pwd           - Print working directory\n");
    vga::print("  echo <text>   - Print text\n");
    vga::print("  reboot        - Reboot the system\n");
    vga::print("\n");
}

fn cmd_clear() {
    vga::clear();
}

fn cmd_apps() {
    let mut buffer = [0u8; 1024];
    if loader::app_list(&mut buffer) == 0 {
        let list = cstr_to_str(buffer.as_ptr());
        if !list.is_empty() {
            vga::set_color(vga::Color::Yellow, vga::Color::Black);
            vga::print("Available apps:\n");
            vga::set_color(vga::Color::LightCyan, vga::Color::Black);
            vga::print(list);
            vga::set_color(vga::Color::LightGray, vga::Color::Black);
        } else {
            vga::print("No apps available.\n");
        }
    } else {
        vga::error("Error: Could not list apps\n");
    }
}

fn cmd_ls(path: Option<&str>) {
    let path = path.unwrap_or_else(|| {
        let mut cwd = [0u8; 256];
        fs::get_cwd(&mut cwd);
        cstr_to_str(cwd.as_ptr())
    });

    if fs::exists(path) && fs::get_type(path) == fs::FsType::File {
        vga::print(path);
        vga::print("\n");
        return;
    }

    let mut buffer = [0u8; 1024];
    if fs::list_dir(path, &mut buffer) == 0 {
        let list = cstr_to_str(buffer.as_ptr());
        if !list.is_empty() {
            vga::print(list);
        } else {
            vga::print("(empty directory)\n");
        }
    } else {
        vga::error("Cannot list directory: ");
        vga::print(path);
        vga::print("\n");
    }
}

fn cmd_cat(filename: &str) {
    let mut buffer = [0u8; 4096];
    let result = fs::read_file(filename, &mut buffer);

    if result >= 0 {
        let content = cstr_to_str(buffer.as_ptr());
        vga::print(content);
        if !content.ends_with('\n') {
            vga::print("\n");
        }
    } else {
        vga::error("Cannot read file: ");
        vga::print(filename);
        vga::print("\n");
    }
}

fn cmd_mkdir(dirname: &str) {
    if fs::create_dir(dirname) == 0 {
        vga::print("Directory created.\n");
    } else {
        vga::error("Cannot create directory: ");
        vga::print(dirname);
        vga::print("\n");
    }
}

fn cmd_touch(filename: &str) {
    if !fs::exists(filename) {
        if fs::create_file(filename, "") == 0 {
            vga::print("File created.\n");
        } else {
            vga::error("Cannot create file: ");
            vga::print(filename);
            vga::print("\n");
        }
    }
}

fn cmd_rm(path: &str) {
    if fs::delete(path) == 0 {
        vga::print("Removed.\n");
    } else {
        vga::error("Cannot remove: ");
        vga::print(path);
        vga::print("\n");
    }
}

fn cmd_cd(dirname: &str) {
    if fs::change_dir(dirname) != 0 {
        vga::error("Cannot change to directory: ");
        vga::print(dirname);
        vga::print("\n");
    }
}

fn cmd_pwd() {
    let mut cwd = [0u8; 256];
    fs::get_cwd(&mut cwd);
    vga::print(cstr_to_str(cwd.as_ptr()));
    vga::print("\n");
}

fn cmd_echo(args: &Vec<&str, 16>) {
    for i in 0..args.len() {
        if i > 0 {
            vga::print_char(b' ');
        }
        if let Some(arg) = args.get(i) {
            vga::print(arg);
        }
    }
    vga::print("\n");
}

fn cmd_edit(filename: &str) {
    // Buffer for file content
    static mut CONTENT: [u8; 4096] = [0u8; 4096];
    let content = unsafe { &mut CONTENT };
    let mut content_len: usize = 0;

    // Load existing content if file exists
    if fs::exists(filename) && fs::get_type(filename) == fs::FsType::File {
        let len = fs::read_file(filename, content);
        if len >= 0 {
            content_len = len as usize;
        }
    }

    vga::set_color(vga::Color::Yellow, vga::Color::Black);
    vga::print("\n--- Editing: ");
    vga::print(filename);
    vga::print(" ---\n");
    vga::set_color(vga::Color::LightGray, vga::Color::Black);
    vga::print(
        "Enter text line by line. Type ':w' to save, ':q' to quit, ':wq' to save and quit.\n\n",
    );

    // Show current content if any
    if content_len > 0 {
        vga::print("Current content:\n");
        vga::set_color(vga::Color::DarkGray, vga::Color::Black);
        let s = unsafe { core::str::from_utf8_unchecked(&content[..content_len]) };
        vga::print(s);
        if content[content_len - 1] != b'\n' {
            vga::print("\n");
        }
        vga::set_color(vga::Color::LightGray, vga::Color::Black);
        vga::print("\nNew content (will replace existing):\n");
        content_len = 0;
    }

    let mut line = [0u8; 256];

    loop {
        vga::set_color(vga::Color::DarkGray, vga::Color::Black);
        vga::print("> ");
        vga::set_color(vga::Color::LightGray, vga::Color::Black);

        keyboard::readline(&mut line, 256);
        let line_str = cstr_to_str(line.as_ptr());

        if line_str == ":q" {
            vga::print("Quit without saving.\n");
            break;
        } else if line_str == ":w" {
            content[content_len] = 0;
            let s = unsafe { core::str::from_utf8_unchecked(&content[..content_len]) };
            if fs::write_file(filename, s) == 0 {
                vga::success("Saved.\n");
            } else {
                vga::error("Error saving file.\n");
            }
        } else if line_str == ":wq" {
            content[content_len] = 0;
            let s = unsafe { core::str::from_utf8_unchecked(&content[..content_len]) };
            if fs::write_file(filename, s) == 0 {
                vga::success("Saved and quit.\n");
            } else {
                vga::error("Error saving file.\n");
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
                vga::error("File too large!\n");
            }
        }
    }
}

fn cmd_reboot() {
    vga::print("Rebooting...\n");
    unsafe {
        loop {
            let good = io::inb(0x64);
            if good & 0x02 == 0 {
                break;
            }
        }
        io::outb(0x64, 0xFE);
    }
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}
