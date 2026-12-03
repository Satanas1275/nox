//! Nox Shell - Interactive command line interpreter

use rustyline::{Editor, Result as RlResult};
use std::process::Command;
use std::env;

fn main() -> RlResult<()> {
    println!("=== Nox Shell v0.1 ===");
    println!("Type 'help' for commands, 'exit' to quit");

    let mut rl = Editor::<()>::new()?;

    // Load history
    let _ = rl.load_history("history.txt");

    loop {
        let prompt = format!("nox:{}> ", env::current_dir().unwrap_or_default().display());
        let readline = rl.readline(&prompt);

        match readline {
            Ok(line) => {
                let line = line.trim();
                if line.is_empty() { continue; }

                rl.add_history_entry(line);

                if let Err(e) = execute_line(line) {
                    eprintln!("Error: {}", e);
                }
            }
            Err(rustyline::error::ReadlineError::Interrupted) => {
                println!("^C");
                continue;
            }
            Err(rustyline::error::ReadlineError::Eof) => {
                println!("exit");
                break;
            }
            Err(err) => {
                eprintln!("Error: {:?}", err);
                break;
            }
        }
    }

    rl.save_history("history.txt")?;
    Ok(())
}

fn execute_line(line: &str) -> Result<(), String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.is_empty() { return Ok(()); }

    match parts[0] {
        "help" => print_help(),
        "exit" | "quit" => std::process::exit(0),
        "clear" => print!("\x1B[2J\x1B[1;1H"),
        "echo" => println!("{}", parts[1..].join(" ")),
        "pwd" => println!("{}", env::current_dir().unwrap().display()),
        "cd" => {
            let path = parts.get(1).unwrap_or("/");
            env::set_current_dir(path).map_err(|e| e.to_string())?;
        }
        "ls" => {
            let path = parts.get(1).unwrap_or(".");
            list_dir(path)?;
        }
        "cat" => {
            for file in &parts[1..] {
                cat_file(file)?;
            }
        }
        "mkdir" => {
            for dir in &parts[1..] {
                std::fs::create_dir(dir).map_err(|e| e.to_string())?;
            }
        }
        "rm" => {
            for file in &parts[1..] {
                std::fs::remove_file(file).map_err(|e| e.to_string())?;
            }
        }
        "ps" => {
            list_processes()?;
        }
        "top" => {
            show_top()?;
        }
        "free" => {
            show_memory()?;
        }
        "df" => {
            show_disk()?;
        }
        "uname" => {
            println!("Nox Kernel 0.1.0 aarch64");
        }
        "reboot" => {
            println!("Rebooting...");
            std::process::exit(0);
        }
        "poweroff" => {
            println!("Powering off...");
            std::process::exit(0);
        }
        cmd => {
            // Try to execute as external command
            let status = Command::new(cmd)
                .args(&parts[1..])
                .status()
                .map_err(|e| format!("Command not found: {}", cmd))?;
            if !status.success() {
                eprintln!("Command exited with: {}", status);
            }
        }
    }
    Ok(())
}

fn print_help() {
    println!("Built-in commands:");
    println!("  help          - Show this help");
    println!("  exit, quit    - Exit shell");
    println!("  clear         - Clear screen");
    println!("  echo <args>   - Print arguments");
    println!("  pwd           - Print working directory");
    println!("  cd <dir>      - Change directory");
    println!("  ls [dir]      - List directory");
    println!("  cat <file>    - Show file contents");
    println!("  mkdir <dir>   - Create directory");
    println!("  rm <file>     - Remove file");
    println!("  ps            - List processes");
    println!("  top           - Show process table");
    println!("  free          - Show memory usage");
    println!("  df            - Show disk usage");
    println!("  uname         - Show system info");
    println!("  reboot        - Reboot system");
    println!("  poweroff      - Power off system");
}

fn list_dir(path: &str) -> Result<(), String> {
    let entries = std::fs::read_dir(path).map_err(|e| e.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let metadata = entry.metadata().map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = if metadata.is_dir() { "d" } else { "-" };
        let size = metadata.len();
        println!("{} {:>10} {}", file_type, size, name);
    }
    Ok(())
}

fn cat_file(path: &str) -> Result<(), String> {
    let content = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    print!("{}", content);
    Ok(())
}

fn list_processes() -> Result<(), String> {
    // Read /proc
    let proc = std::fs::read_dir("/proc").map_err(|e| e.to_string())?;
    println!("PID  STAT  CMD");
    for entry in proc {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if let Ok(pid) = name.parse::<u32>() {
            let stat_path = format!("/proc/{}/stat", pid);
            if let Ok(stat) = std::fs::read_to_string(stat_path) {
                let parts: Vec<&str> = stat.split_whitespace().collect();
                if parts.len() > 2 {
                    let state = parts[2];
                    let cmd = parts[1].trim_matches('(').trim_matches(')');
                    println!("{:<5} {}  {}", pid, state, cmd);
                }
            }
        }
    }
    Ok(())
}

fn show_top() -> Result<(), String> {
    println!("top - not fully implemented");
    list_processes()
}

fn show_memory() -> Result<(), String> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").map_err(|e| e.to_string())?;
    for line in meminfo.lines().take(10) {
        println!("{}", line);
    }
    Ok(())
}

fn show_disk() -> Result<(), String> {
    println!("Filesystem     1K-blocks    Used Available Use% Mounted on");
    // TODO: Implement statfs
    Ok(())
}