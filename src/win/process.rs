//! Stop and launch processes for the compatibility restart.

use std::ffi::{OsStr, OsString};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, OpenProcess, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

use crate::core::runtime::ProcessControl;

/// How long `kill` waits for the process to be gone.
const EXIT_WAIT_MS: u32 = 5_000;

#[derive(Debug, Default)]
pub struct WinProcessControl;

impl ProcessControl for WinProcessControl {
    fn kill(&mut self, pid: u32) -> Result<(), String> {
        // SAFETY: plain call with a pid; a failure is returned as an error.
        let handle =
            match unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) } {
                Ok(handle) => OwnedHandle(handle),
                // No such process any more: it is already stopped.
                Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(()),
                Err(e) => return Err(format!("Latch could not stop the game: {}", e.message())),
            };
        // SAFETY: the handle is valid and has PROCESS_TERMINATE access.
        unsafe { TerminateProcess(handle.0, 1) }
            .map_err(|e| format!("Latch could not stop the game: {}", e.message()))?;
        // SAFETY: the handle is valid and has SYNCHRONIZE access.
        let waited = unsafe { WaitForSingleObject(handle.0, EXIT_WAIT_MS) };
        if waited == WAIT_OBJECT_0 {
            log::debug!("process {pid} stopped");
            Ok(())
        } else {
            Err("The game did not close within 5 seconds.".to_owned())
        }
    }

    fn launch(&mut self, path: &Path, args: &[OsString]) -> Result<(), String> {
        launch_detached(path, args)
    }
}

/// Start `path` detached from Latch, with its own folder as the working
/// directory and the user's normal rights.
pub fn launch_detached<S: AsRef<OsStr>>(path: &Path, args: &[S]) -> Result<(), String> {
    let mut command = Command::new(path);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0);
    if let Some(dir) = path.parent() {
        command.current_dir(dir);
    }
    command
        .spawn()
        .map(|child| log::debug!("launched {} as {}", path.display(), child.id()))
        .map_err(|e| format!("Latch could not start {}: {e}", path.display()))
}

/// Closes the handle when dropped.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
