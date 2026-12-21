//! One Latch per user session, enforced with a named mutex, and a named
//! event another Latch (setup or uninstall) sets to ask it to quit.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

const MUTEX_NAME: PCWSTR = w!("Local\\Latch.SingleInstance");
const QUIT_NAME: PCWSTR = w!("Local\\Latch.Quit");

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
    let handle = unsafe { CreateMutexW(None, false, MUTEX_NAME)? };
    // SAFETY: GetLastError reads this thread's last error, set by the call above.
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = InstanceGuard(Some(handle));
    Ok((!already).then_some(guard))
}

/// Call once the app runs: `on_quit` runs on a worker thread each time
/// another Latch asks this one to quit ([`take_over`]). Quitting this way
/// releases every dimension first, like Quit in the tray menu.
pub fn listen_for_quit(on_quit: impl Fn() + Send + 'static) {
    // SAFETY: default security, auto-reset, not signalled, a static name.
    let event = match unsafe { CreateEventW(None, false, false, QUIT_NAME) } {
        Ok(event) => event,
        Err(e) => {
            log::warn!("could not create the quit event: {e}");
            return;
        }
    };
    // The handle lives as long as the process; a HANDLE is not Send.
    let raw = event.0 as usize;
    let spawned = thread::Builder::new()
        .name("latch-quit".into())
        .spawn(move || {
            let event = HANDLE(raw as *mut std::ffi::c_void);
            // SAFETY: the event handle is never closed while the process runs.
            while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
                log::info!("another Latch asked this one to quit");
                on_quit();
            }
        });
    if let Err(e) = spawned {
        log::warn!("could not start the quit listener: {e}");
    }
}

/// Take the single-instance mutex from a running Latch: ask it to quit (it
/// releases its game settings first), then wait up to `wait` for it to go.
/// `None` when it is still running, for example a version from before the
/// quit event existed.
pub fn take_over(wait: Duration) -> Option<InstanceGuard> {
    if let Some(guard) = acquire(Duration::ZERO) {
        return Some(guard);
    }
    // SAFETY: a static name; only the right to set the event is asked for.
    match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, QUIT_NAME) } {
        Ok(event) => {
            // SAFETY: the handle came from OpenEventW and is closed once.
            unsafe {
                if let Err(e) = SetEvent(event) {
                    log::warn!("could not ask the running Latch to quit: {e}");
                }
                let _ = CloseHandle(event);
            }
        }
        Err(e) => log::info!("the running Latch does not listen for quit: {e}"),
    }
    acquire(wait)
}
