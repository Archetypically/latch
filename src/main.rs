// A GUI-subsystem binary: no console window flashes up when Windows starts
// Latch. `--help` and `--version` attach to the parent console instead.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

const USAGE: &str = "\
Latch engages per-game settings when a game starts and releases them when it ends.

Usage: latch [OPTIONS]

Options:
  -h, --help       Print this help and exit
  -V, --version    Print the version and exit
      --setup      Open setup, to install a portable copy
      --uninstall  Remove the installed copy (Settings > Apps runs this)

With no options Latch starts in the notification area. Its config lives in
%APPDATA%\\Latch\\config.toml and its log in %LOCALAPPDATA%\\Latch\\latch.log.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        attach_console();
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        attach_console();
        println!("latch {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    run(&args)
}

#[cfg(windows)]
fn run(args: &[String]) -> ExitCode {
    // The elevated helper for event access: it changes one grant and exits,
    // before anything else runs.
    if args
        .iter()
        .any(|a| latch::win::event_access::HELPER_FLAGS.contains(&a.as_str()))
    {
        return latch::win::event_access::run_elevated(args);
    }
    latch::app::run(args)
}

#[cfg(not(windows))]
fn run(_args: &[String]) -> ExitCode {
    eprintln!("Latch runs on Windows only.");
    ExitCode::FAILURE
}

/// Print to the terminal that started us, if any. Output piped to a file or
/// another process already works without this.
#[cfg(windows)]
fn attach_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: AttachConsole has no preconditions; failure (no parent console,
    // or stdout already redirected) is harmless and ignored.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(not(windows))]
fn attach_console() {}
