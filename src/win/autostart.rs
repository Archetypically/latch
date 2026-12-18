//! Start with Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! STUB: replaced by the system worker.

/// Whether the Run entry exists and points at this exe.
pub fn is_enabled() -> bool {
    false
}

/// Add or remove the Run entry.
pub fn set_enabled(_enabled: bool) -> Result<(), String> {
    Ok(())
}

/// On the very first launch, register; later launches respect the user's choice.
pub fn register_on_first_launch() {}
