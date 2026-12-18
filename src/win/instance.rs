//! One Latch per user session, enforced with a named mutex.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::w;

const RETRY_STEP: Duration = Duration::from_millis(100);

/// Held for the life of the process. Dropping it closes the mutex handle,
/// which lets the next instance start.
#[derive(Debug)]
pub struct InstanceGuard(Option<HANDLE>);

// SAFETY: a mutex handle is a process-wide kernel object reference; closing it
// from another thread is fine.
unsafe impl Send for InstanceGuard {}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let Some(handle) = self.0.take() else {
            return;
        };
        // SAFETY: the handle came from CreateMutexW and is closed exactly once.
        if let Err(e) = unsafe { CloseHandle(handle) } {
            log::warn!("could not close the instance mutex: {e}");
        }
    }
}

/// `None` when another Latch already runs. `wait` gives a just-updated
/// instance time for the old one to exit.
pub fn acquire(wait: Duration) -> Option<InstanceGuard> {
    let deadline = Instant::now() + wait;
    loop {
        match try_acquire() {
            Ok(Some(guard)) => return Some(guard),
            Ok(None) if Instant::now() < deadline => thread::sleep(RETRY_STEP),
            Ok(None) => return None,
            Err(e) => {
                // Without the mutex we cannot tell; running beats refusing to start.
                log::warn!("could not create the instance mutex: {e}");
                return Some(InstanceGuard(None));
            }
        }
    }
}

/// `Ok(None)` when another instance holds the name.
fn try_acquire() -> windows::core::Result<Option<InstanceGuard>> {
    // SAFETY: the name is a static null-terminated wide string; default
    // security attributes; we do not request initial ownership because the
    // object's existence alone marks a running instance.
    let handle = unsafe { CreateMutexW(None, false, w!("Local\\Latch.SingleInstance"))? };
    // SAFETY: GetLastError reads this thread's last error, set by the call above.
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = InstanceGuard(Some(handle));
    Ok((!already).then_some(guard))
}
