//! One Latch per user session. STUB: replaced by the system worker.

/// Held for the life of the process.
#[derive(Debug)]
pub struct InstanceGuard;

/// `None` when another Latch already runs. `wait` gives a just-updated
/// instance time for the old one to exit.
pub fn acquire(_wait: std::time::Duration) -> Option<InstanceGuard> {
    Some(InstanceGuard)
}
