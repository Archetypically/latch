//! First-run setup and uninstall on Windows: copy the running exe into a
//! per-user folder, add its shortcuts and its Uninstall entry under
//! `HKEY_CURRENT_USER`, and take all of that away again. Nothing here needs
//! admin rights or writes outside the user's profile, except a folder the
//! user picked. The decisions live in [`crate::core::setup`].

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_System, IShellLinkW,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR};
use windows_registry::CURRENT_USER;

use crate::core::setup::{
    self, AFTER_SETUP_FLAG, CREATED_FOLDER_VALUE, EXE_NAME, FirstStart, INSTALLED_FILES, NEW_EXE,
    OLD_EXE, OPEN_SETTINGS_FLAG, PORTABLE_MARKER, PORTABLE_NOTE, RegValue, SETUP_FLAG,
    SHORTCUT_NAME, UNINSTALL_KEY, UNINSTALLED_MARKER,
};
use crate::win::{autostart, paths, update};

/// `CREATE_NO_WINDOW`: the cleanup script runs without a console.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What this start knows for [`setup::offer_setup`]. Call before anything
/// creates the data folder (the logger does).
pub fn first_start(args: &[String]) -> FirstStart {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let data = paths::data_dir();
    let uninstalled = data.join(UNINSTALLED_MARKER).exists();
    FirstStart {
        portable: exe_dir().is_some_and(|dir| dir.join(PORTABLE_MARKER).exists()),
        used_before: (paths::config_path().exists() || data.exists()) && !uninstalled,
        installed_here: is_installed_copy(),
        upgrades: installed_exe().is_some()
            && installed_version().is_some_and(|version| setup::is_upgrade(&version)),
        relaunched: has(update::RESTARTED_FLAG) || has(AFTER_SETUP_FLAG),
        asked: has(SETUP_FLAG),
    }
}

/// The folder holding the running exe.
fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_owned)
}

/// The default install folder, `%LOCALAPPDATA%\Programs\Latch`.
pub fn default_dir() -> String {
    known_folder(&FOLDERID_LocalAppData).map_or_else(String::new, |dir| {
        setup::default_install_dir(&dir.to_string_lossy())
    })
}

/// The running exe's size, for the options page and `EstimatedSize`.
pub fn exe_size() -> u64 {
    std::env::current_exe()
        .and_then(std::fs::metadata)
        .map_or(0, |meta| meta.len())
}

/// What the user chose in setup.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // three checkboxes
pub struct InstallChoices {
    pub dir: String,
    pub start_menu: bool,
    pub desktop: bool,
    pub autostart: bool,
}

impl InstallChoices {
    /// What the installed copy uses now, so installing again changes only the
    /// exe; without one, the defaults.
    pub fn current() -> Self {
        let Some(exe) = installed_exe() else {
            return Self {
                dir: default_dir(),
                start_menu: true,
                desktop: false,
                autostart: true,
            };
        };
        let com = Com::enter().ok();
        let has_shortcut = |folder: &GUID| {
            com.as_ref()
                .zip(known_folder(folder))
                .and_then(|(com, dir)| link_target(com, &dir.join(SHORTCUT_NAME)))
                .is_some_and(|target| setup::same_path(&target, &exe.to_string_lossy()))
        };
        Self {
            dir: exe
                .parent()
                .map_or_else(default_dir, |dir| dir.to_string_lossy().into_owned()),
            start_menu: has_shortcut(&FOLDERID_Programs),
            desktop: has_shortcut(&FOLDERID_Desktop),
            autostart: autostart::starts_any_copy(),
        }
    }
}

/// One install or uninstall step, as the progress line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Closing,
    Copying,
    Shortcuts,
    Registering,
    Removing,
    EventAccess,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Self::Closing => "Closing the running Latch…",
            Self::Copying => "Copying latch.exe…",
            Self::Shortcuts => "Adding shortcuts…",
            Self::Registering => "Adding Latch to Installed apps…",
            Self::Removing => "Removing Latch…",
            Self::EventAccess => "Waiting for Windows to approve…",
        }
    }
}

/// Install as `choices` say and return the installed exe. A failure names the
/// step; the earlier steps stay in place, and setup can run again over them.
pub fn install(choices: &InstallChoices, progress: &dyn Fn(Step)) -> Result<PathBuf, String> {
    let source = std::env::current_exe().map_err(|e| format!("Could not find latch.exe: {e}"))?;
    let dir = PathBuf::from(&choices.dir);
    let target = dir.join(EXE_NAME);

    // Uninstall may remove the folder only if setup made it, now or in an
    // earlier setup into the same folder.
    let created_folder = !dir.exists()
        || (installed_location()
            .is_some_and(|installed| setup::same_path(&installed, &choices.dir))
            && created_folder());
    if !setup::same_path(&source.to_string_lossy(), &target.to_string_lossy()) {
        progress(Step::Copying);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        copy_exe(&source, &target)?;
    }

    progress(Step::Shortcuts);
    let com = Com::enter().map_err(|e| format!("Could not add shortcuts: {e}"))?;
    for (wanted, folder) in [
        (choices.start_menu, FOLDERID_Programs),
        (choices.desktop, FOLDERID_Desktop),
    ] {
        let Some(link) = known_folder(&folder).map(|dir| dir.join(SHORTCUT_NAME)) else {
            continue;
        };
        if wanted {
            create_shortcut(&com, &link, &target)
                .map_err(|e| format!("Could not add {}: {e}", link.display()))?;
        } else {
            // Unticked on a second setup: drop the shortcut the first made.
            remove_shortcut_to(&com, &link, &target);
        }
    }
    drop(com);

    progress(Step::Registering);
    write_uninstall_entry(&setup::uninstall_values(
        &choices.dir,
        exe_size(),
        created_folder,
    ))
    .map_err(|e| format!("Could not add Latch to Installed apps: {e}"))?;
    autostart::set_for(&target, choices.autostart)?;
    let _ = std::fs::remove_file(paths::data_dir().join(UNINSTALLED_MARKER));
    Ok(target)
}

/// Copy `source` over `target`. Moves an existing `target` aside first, as the
/// updater does, because Windows may still run it, then removes that old copy.
fn copy_exe(source: &Path, target: &Path) -> Result<(), String> {
    let new = target.with_file_name(NEW_EXE);
    let old = target.with_file_name(OLD_EXE);
    let failed = |e: std::io::Error| format!("Could not copy latch.exe: {e}");
    std::fs::copy(source, &new).map_err(failed)?;
    let _ = std::fs::remove_file(&old);
    if target.exists()
        && let Err(e) = std::fs::rename(target, &old)
    {
        let _ = std::fs::remove_file(&new);
        return Err(failed(e));
    }
    if let Err(e) = std::fs::rename(&new, target) {
        let _ = std::fs::rename(&old, target);
        let _ = std::fs::remove_file(&new);
        return Err(failed(e));
    }
    let _ = std::fs::remove_file(&old);
    Ok(())
}

/// "Run without installing": a marker beside the exe keeps it portable. A
/// folder Latch cannot write to gets no marker, but the copy's first run
/// creates Latch's data folder, so it does not offer setup again anyway.
pub fn keep_portable() {
    if let Some(dir) = exe_dir()
        && let Err(e) = std::fs::write(dir.join(PORTABLE_MARKER), PORTABLE_NOTE)
    {
        log::warn!("setup: could not write the portable marker: {e}");
    }
}

/// Start `exe` to take over from this process. It waits for this one to exit
/// (the single-instance mutex), then opens settings if `open_settings` says so.
pub fn start(exe: &Path, open_settings: bool) -> Result<(), String> {
    let mut command = Command::new(exe);
    command.arg(AFTER_SETUP_FLAG);
    if open_settings {
        command.arg(OPEN_SETTINGS_FLAG);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("Could not start {}: {e}", exe.display()))
}

/// The folder the Uninstall entry names, if that entry exists.
pub fn installed_location() -> Option<String> {
    let location = CURRENT_USER
        .open(UNINSTALL_KEY)
        .and_then(|key| key.get_string("InstallLocation"))
        .ok()?;
    (!location.is_empty()).then_some(location)
}

/// The installed `latch.exe`, if the Uninstall entry names one that exists.
fn installed_exe() -> Option<PathBuf> {
    let exe = PathBuf::from(installed_location()?).join(EXE_NAME);
    exe.is_file().then_some(exe)
}

/// The installed copy's version. That copy rewrites it on each start, so it
/// also holds after an update.
pub fn installed_version() -> Option<String> {
    CURRENT_USER
        .open(UNINSTALL_KEY)
        .and_then(|key| key.get_string("DisplayVersion"))
        .ok()
}

/// After an update swapped the installed exe in place, bring the Uninstall
/// entry's version and size up to date. A portable copy leaves it alone.
pub fn refresh_uninstall_entry() {
    if is_installed_copy()
        && let Err(e) = write_uninstall_entry(&setup::refreshed_values(exe_size()))
    {
        log::warn!("setup: could not refresh the Installed apps entry: {e}");
    }
}

fn created_folder() -> bool {
    CURRENT_USER
        .open(UNINSTALL_KEY)
        .and_then(|key| key.get_u32(CREATED_FOLDER_VALUE))
        .is_ok_and(|value| value == 1)
}

fn write_uninstall_entry(values: &[(&str, RegValue)]) -> windows_registry::Result<()> {
    let key = CURRENT_USER.create(UNINSTALL_KEY)?;
    for (name, value) in values {
        match value {
            RegValue::Text(text) => key.set_string(name, text)?,
            RegValue::Number(n) => key.set_u32(name, *n)?,
        }
    }
    Ok(())
}

/// Why `dir` cannot hold the installed exe: it sits in one of Latch's own data
/// folders, which uninstall may delete as settings.
pub fn unusable_dir(dir: &str) -> Option<&'static str> {
    let config = paths::config_path();
    let folders = [config.parent().map(Path::to_owned), Some(paths::data_dir())];
    folders
        .into_iter()
        .flatten()
        .any(|folder| setup::within(dir, &folder.to_string_lossy()))
        .then_some("That folder holds Latch's settings and log. Pick another one.")
}

/// Whether this process runs the installed copy: `latch.exe` in the folder the
/// Uninstall entry names. Uninstall runs only from it.
pub fn is_installed_copy() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    exe.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(EXE_NAME))
        && exe
            .parent()
            .zip(installed_location())
            .is_some_and(|(dir, installed)| setup::same_path(&dir.to_string_lossy(), &installed))
}

/// Remove the installed copy: shortcuts, its Start with Windows entry, the
/// files setup put in the folder (nothing else), the settings and log if
/// `remove_data` says so, and last the Uninstall entry, so a failure part way
/// leaves an uninstall to run again. The running Latch must already have quit.
/// Returns the install folder if setup created it, for
/// [`remove_self_after_exit`].
pub fn uninstall(remove_data: bool, progress: &dyn Fn(Step)) -> Result<Option<PathBuf>, String> {
    if !is_installed_copy() {
        return Err("Nothing to remove here.".to_owned());
    }
    let exe = std::env::current_exe().map_err(|e| format!("Could not find latch.exe: {e}"))?;
    let dir = exe.parent().map_or_else(PathBuf::new, Path::to_owned);
    let created = created_folder().then(|| dir.clone());

    progress(Step::Removing);
    if let Ok(com) = Com::enter() {
        for folder in [FOLDERID_Programs, FOLDERID_Desktop] {
            if let Some(link) = known_folder(&folder).map(|dir| dir.join(SHORTCUT_NAME)) {
                remove_shortcut_to(&com, &link, &exe);
            }
        }
    }
    autostart::remove_if_starts(&exe)?;
    for name in INSTALLED_FILES.iter().filter(|&&name| name != EXE_NAME) {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let data = paths::data_dir();
    if remove_data {
        let config = paths::config_path();
        for folder in [config.parent(), Some(data.as_path())]
            .into_iter()
            .flatten()
        {
            match std::fs::remove_dir_all(folder) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(format!("Could not delete {}: {e}", folder.display()));
                }
            }
        }
        autostart::forget_first_run();
    } else {
        // Settings stay; a later download should still offer setup.
        let _ = std::fs::create_dir_all(&data);
        let _ = std::fs::write(data.join(UNINSTALLED_MARKER), "");
    }
    CURRENT_USER
        .remove_tree(UNINSTALL_KEY)
        .or_else(|e| {
            if e.code().0
                == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND
                    .to_hresult()
                    .0
            {
                Ok(())
            } else {
                Err(e)
            }
        })
        .map_err(|e| format!("Could not remove Latch from Installed apps: {e}"))?;
    Ok(created)
}

/// Delete the running exe once this process exits, then `created_dir` if empty,
/// through a hidden PowerShell that waits for the exit.
pub fn remove_self_after_exit(created_dir: Option<&Path>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let created_dir = created_dir.map(|dir| dir.to_string_lossy().into_owned());
    let script = setup::cleanup_script(
        std::process::id(),
        &exe.to_string_lossy(),
        created_dir.as_deref(),
    );
    let powershell = known_folder(&FOLDERID_System)
        .map(|system| system.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .ok_or("Could not find PowerShell.")?;
    Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden"])
        .args(["-EncodedCommand", &setup::encode_powershell(&script)])
        // Runs outside the folder it deletes.
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Could not remove latch.exe: {e}"))
}

/// The exe a dropped shortcut opens, for adding a game by its shortcut.
pub fn shortcut_target(link: &Path) -> Option<PathBuf> {
    let com = Com::enter().ok()?;
    link_target(&com, link).map(PathBuf::from)
}

/// A Windows known folder, such as the Start menu's Programs.
fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: a valid folder id; `take_string` frees the returned string.
    let raw = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: we own the string, and nothing uses it after this.
    Some(PathBuf::from(unsafe { take_string(raw) }))
}

/// Copy a string Windows allocated for us, and free it.
///
/// # Safety
/// `raw` must point to a null-terminated string from the COM allocator, and
/// nothing else may use it.
pub(super) unsafe fn take_string(raw: PWSTR) -> OsString {
    // SAFETY: the caller promises a null-terminated string.
    let text = OsString::from_wide(unsafe { raw.as_wide() });
    // SAFETY: the caller promises a string from the COM allocator, and only
    // this call frees it.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    text
}

/// COM for this thread while it lives. Shortcuts and the file window need it.
pub(super) struct Com {
    owned: bool,
}

impl Com {
    pub(super) fn enter() -> windows::core::Result<Self> {
        // SAFETY: plain initialization; CoUninitialize on drop balances it when
        // it succeeds. S_FALSE (COM already runs here) also needs that.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(Self { owned: true })
        } else if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            // COM already runs on this thread in another mode: use that.
            Ok(Self { owned: false })
        } else {
            Err(hr.into())
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balances the successful CoInitializeEx in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

/// A shortcut at `link` that opens `target` from its folder.
fn create_shortcut(_com: &Com, link: &Path, target: &Path) -> windows::core::Result<()> {
    let target_w = HSTRING::from(target.as_os_str());
    let dir_w = HSTRING::from(target.parent().unwrap_or(target).as_os_str());
    let description = HSTRING::from("Latch, in the notification area");
    let link_w = HSTRING::from(link.as_os_str());
    // SAFETY: `_com` keeps COM up on this thread; every string outlives the
    // calls that read it.
    unsafe {
        let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell_link.SetPath(PCWSTR(target_w.as_ptr()))?;
        shell_link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))?;
        shell_link.SetDescription(PCWSTR(description.as_ptr()))?;
        shell_link.SetIconLocation(PCWSTR(target_w.as_ptr()), 0)?;
        shell_link
            .cast::<IPersistFile>()?
            .Save(PCWSTR(link_w.as_ptr()), true)
    }
}

/// Delete the shortcut at `link` if it opens `target`; one the user made for
/// something else under the same name stays.
fn remove_shortcut_to(com: &Com, link: &Path, target: &Path) {
    if link_target(com, link).is_some_and(|t| setup::same_path(&t, &target.to_string_lossy())) {
        let _ = std::fs::remove_file(link);
    }
}

/// The file a shortcut opens.
fn link_target(_com: &Com, link: &Path) -> Option<String> {
    if !link.exists() {
        return None;
    }
    let link_w = HSTRING::from(link.as_os_str());
    let mut buffer = vec![0u16; 32 * 1024];
    // SAFETY: `_com` keeps COM up on this thread; the buffer outlives GetPath.
    unsafe {
        let shell_link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shell_link
            .cast::<IPersistFile>()
            .ok()?
            .Load(PCWSTR(link_w.as_ptr()), STGM_READ)
            .ok()?;
        shell_link
            .GetPath(&mut buffer, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0)
            .ok()?;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    let target = String::from_utf16_lossy(&buffer[..len]);
    (!target.is_empty()).then_some(target)
}
