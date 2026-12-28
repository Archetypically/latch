//! Start with Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! Per-user only, so no admin rights and no UAC prompt are ever involved.
//! Latch adds itself once, on its first launch; after that the user's choice
//! (from the menu or Task Manager's Startup tab) sticks.

use std::path::{Path, PathBuf};

use windows_registry::CURRENT_USER;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Latch";
/// Latch's own key, holding the first-run marker.
const LATCH_KEY: &str = r"Software\Latch";
const FIRST_RUN_DONE: &str = "FirstRunDone";

/// Whether the Run entry exists and points at this exe.
pub fn is_enabled() -> bool {
    let (Some(entry), Some(exe)) = (run_entry(), current_exe()) else {
        return false;
    };
    same_path(&entry, &exe)
}

/// Whether Windows starts any copy of Latch at sign-in, this one or not.
pub fn starts_any_copy() -> bool {
    run_entry().is_some_and(|entry| is_latch_exe(&entry))
}

/// Add or remove the Run entry.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = current_exe().ok_or("Could not find latch.exe.")?;
        write_entry(&exe)
    } else {
        remove_entry()
    }
}

/// Setup's choice for the copy it installed at `exe`. Also records the first
/// launch, so the installed copy keeps this choice instead of registering.
pub fn set_for(exe: &Path, enabled: bool) -> Result<(), String> {
    if enabled {
        write_entry(exe)?;
    } else if run_entry().is_some_and(|entry| is_latch_exe(&entry)) {
        remove_entry()?;
    }
    mark_first_run_done();
    Ok(())
}

/// Uninstall: remove the Run entry if it starts `exe`.
pub fn remove_if_starts(exe: &Path) -> Result<(), String> {
    if run_entry().is_some_and(|entry| same_path(&entry, exe)) {
        remove_entry()?;
    }
    Ok(())
}

/// Uninstall that deletes settings: the next Latch counts as a first launch.
pub fn forget_first_run() {
    if let Ok(key) = CURRENT_USER.create(LATCH_KEY) {
        let _ = key.remove_value(FIRST_RUN_DONE);
    }
}

fn mark_first_run_done() {
    if let Err(e) = CURRENT_USER
        .create(LATCH_KEY)
        .and_then(|key| key.set_u32(FIRST_RUN_DONE, 1))
    {
        log::warn!("autostart: could not record the first launch: {e}");
    }
}

/// On the very first launch, register; later launches respect the user's choice.
/// If the entry points at a Latch that is no longer there (the exe was
/// moved), point it here quietly. An entry for a Latch that still exists,
/// such as the installed copy while a portable one runs, is left alone.
pub fn register_on_first_launch() {
    let Some(exe) = current_exe() else {
        log::warn!("autostart: could not find the running exe");
        return;
    };

    if !first_run_done() {
        match write_entry(&exe) {
            Ok(()) => log::info!("autostart: added the entry on first launch"),
            Err(e) => log::warn!("autostart: {e}"),
        }
        mark_first_run_done();
        return;
    }

    if let Some(entry) = run_entry()
        && !same_path(&entry, &exe)
        && is_latch_exe(&entry)
        && !entry.exists()
    {
        match write_entry(&exe) {
            Ok(()) => log::info!(
                "autostart: moved the entry from {} to {}",
                entry.display(),
                exe.display()
            ),
            Err(e) => log::warn!("autostart: {e}"),
        }
    }
}

fn first_run_done() -> bool {
    CURRENT_USER
        .open(LATCH_KEY)
        .and_then(|key| key.get_u32(FIRST_RUN_DONE))
        .is_ok_and(|v| v != 0)
}

fn current_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// The path the Run value starts, with quotes and arguments removed.
fn run_entry() -> Option<PathBuf> {
    let raw = CURRENT_USER
        .open(RUN_KEY)
        .and_then(|key| key.get_string(VALUE_NAME))
        .ok()?;
    let raw = raw.trim();
    let path = match raw.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => raw,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn write_entry(exe: &Path) -> Result<(), String> {
    let value = format!("\"{}\"", exe.display());
    CURRENT_USER
        .create(RUN_KEY)
        .and_then(|key| key.set_string(VALUE_NAME, &value))
        .map_err(|e| format!("Could not turn on Start with Windows: {e}"))?;
    log::debug!("autostart: Run\\{VALUE_NAME} = {value}");
    Ok(())
}

fn remove_entry() -> Result<(), String> {
    let Ok(key) = CURRENT_USER.create(RUN_KEY) else {
        return Ok(());
    };
    if key.get_type(VALUE_NAME).is_err() {
        // Already gone.
        return Ok(());
    }
    key.remove_value(VALUE_NAME)
        .map_err(|e| format!("Could not turn off Start with Windows: {e}"))
}

/// Windows paths compare case-insensitively.
fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

/// Only repoint an entry that looks like ours, so a value some other tool
/// wrote under the same name is never silently replaced.
fn is_latch_exe(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("latch.exe"))
}
