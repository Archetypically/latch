//! Windows' own file window, for finding a game's exe. gpui can open one too,
//! but not one that lists only exes, and a game's folder holds hundreds of
//! other files.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_NOCHANGEDIR, FileOpenDialog, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN_FILESYSPATH,
};
use windows::core::{GUID, HSTRING, Result, w};

use super::setup::{Com, take_string};

/// Windows keeps the last folder under this id, apart from other windows'.
const DIALOG: GUID = GUID::from_u128(0x3b7f_4d0a_92c1_4e6d_8a55_c0d1_7e2f_6b94);

/// Ask for one or more exes, or shortcuts to them, in a window over `owner`.
/// Empty when the user cancels. Opens in `folder`, or without one where the
/// user last left it. Blocks until the window closes, so call it on a thread of
/// its own.
pub fn pick_exes(owner: Option<isize>, folder: Option<&Path>) -> Result<Vec<PathBuf>> {
    let _com = Com::enter()?;
    let types = [COMDLG_FILTERSPEC {
        pszName: w!("Games and shortcuts"),
        pszSpec: w!("*.exe;*.lnk"),
    }];
    // SAFETY: COM stays up on this thread until `_com` drops, after the dialog;
    // every string outlives the call that reads it, and Windows treats `owner`
    // as only a window handle and refuses one whose window no longer exists.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetClientGuid(&DIALOG)?;
        dialog.SetOptions(
            FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
        )?;
        dialog.SetFileTypes(&types)?;
        dialog.SetTitle(w!("Add a game"))?;
        dialog.SetOkButtonLabel(w!("Add game"))?;
        // Where it opens the first time; after that, where the user last left
        // it.
        if let Ok(folder) =
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)
        {
            let _ = dialog.SetDefaultFolder(&folder);
        }
        if let Some(folder) = folder
            && let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                &HSTRING::from(folder.as_os_str()),
                None,
            )
        {
            let _ = dialog.SetFolder(&folder);
        }
        match dialog.Show(owner.map(|hwnd| HWND(hwnd as *mut _))) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(Vec::new()),
            shown => shown?,
        }
        let picked = dialog.GetResults()?;
        (0..picked.GetCount()?)
            .map(|at| {
                let path = picked.GetItemAt(at)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                Ok(PathBuf::from(take_string(path)))
            })
            .collect()
    }
}
