//! Opening files and web pages with the app Windows has for them.

use std::path::Path;
use std::thread;

use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::setup::Com;

/// Open a file, a folder or a web address with its default app.
///
/// On a thread of its own: Windows handles this thread's window messages
/// while it looks for the app. On the UI thread they would reach gpui in the
/// middle of a click, and it would drop every frame until then.
pub fn open(target: &Path) {
    let path = target.to_owned();
    let spawned = thread::Builder::new()
        .name("open".to_owned())
        .spawn(move || {
            if let Err(e) = execute(&path) {
                log::warn!("could not open {}: {e}", path.display());
            }
        });
    if let Err(e) = spawned {
        log::warn!("could not open {}: {e}", target.display());
    }
}

fn execute(target: &Path) -> Result<()> {
    let _com = Com::enter()?;
    let target = HSTRING::from(target.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
        // Finish before returning, since this thread ends right after, and
        // leave errors to the log.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(target.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every string in `info` outlives the call.
    unsafe { ShellExecuteExW(&raw mut info) }
}
