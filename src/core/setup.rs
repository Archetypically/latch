//! First-run setup and uninstall: the choices, kept free of Windows APIs.
//! See SPEC.md, "Install and portable use".
//!
//! Latch stays one exe. Its first start on a PC (no config and no data
//! folder yet, no portable marker beside it) opens a setup window that
//! copies the exe to `%LOCALAPPDATA%\Programs\Latch`, adds a Start menu
//! shortcut and an entry in Settings > Apps, and starts the installed copy.
//! "Run without installing" writes the portable marker and runs in place.
//! Updates swap the exe in place wherever it runs, so both keep working.
//! Opening a newer exe by hand offers to upgrade the installed copy.

use std::fmt::Write as _;

use crate::core::version::Version;

/// A file beside the exe that keeps it portable: it never offers setup.
/// The portable zip ships one; "Run without installing" writes one.
pub const PORTABLE_MARKER: &str = "latch.portable";
/// The marker's text, for anyone who opens it.
pub const PORTABLE_NOTE: &str =
    "This file keeps Latch portable: no install offer, no shortcuts.\r\n";
/// An uninstall that kept settings leaves this in `%LOCALAPPDATA%\Latch`, so
/// the next download offers setup again although Latch has run before.
pub const UNINSTALLED_MARKER: &str = "uninstalled";
/// Opens setup even where a first start would not, to install a portable copy.
pub const SETUP_FLAG: &str = "--setup";
/// The command Settings > Apps runs: confirm, then remove the installed copy.
pub const UNINSTALL_FLAG: &str = "--uninstall";
/// Setup passes this to the copy it starts: wait for setup's window to close
/// (setup holds the single-instance mutex until then).
pub const AFTER_SETUP_FLAG: &str = "--after-setup";
/// With [`AFTER_SETUP_FLAG`]: open settings instead of starting quietly.
pub const OPEN_SETTINGS_FLAG: &str = "--open-settings";
/// The per-user Uninstall entry, under `HKEY_CURRENT_USER`.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Latch";
/// Our own value in the Uninstall entry: 1 when setup created the install
/// folder, so uninstall removes the folder only then.
pub const CREATED_FOLDER_VALUE: &str = "LatchCreatedFolder";
/// The shortcut in the Start menu and, if the user asks, on the desktop.
pub const SHORTCUT_NAME: &str = "Latch.lnk";
/// The installed exe's name, whatever name the download had.
pub const EXE_NAME: &str = "latch.exe";
/// The previous binary, which the updater keeps until the new one starts.
pub const OLD_EXE: &str = "latch.old.exe";
/// A new binary that failed to start; the updater's rollback sets it aside.
pub const FAILED_EXE: &str = "latch.failed.exe";
/// Setup's copy before setup renames it into place.
pub const NEW_EXE: &str = "latch.exe.new";
/// Files setup may put in the install folder, and the only ones uninstall
/// deletes there: the exe, the updater's leftovers and setup's own temporary
/// copy. The folder goes only if setup created it and nothing remains, so
/// picking an existing folder never loses anything.
pub const INSTALLED_FILES: [&str; 4] = [EXE_NAME, OLD_EXE, FAILED_EXE, NEW_EXE];

/// What a start knows before deciding whether to offer setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent facts, each read once
pub struct FirstStart {
    /// [`PORTABLE_MARKER`] sits beside the exe.
    pub portable: bool,
    /// Latch has run here before: the config or the data folder exists, and
    /// no uninstall left [`UNINSTALLED_MARKER`]. So setup never interrupts an
    /// updated copy that predates it.
    pub used_before: bool,
    /// The Uninstall entry names this exe.
    pub installed_here: bool,
    /// An installed copy exists, with an older version than this exe.
    pub upgrades: bool,
    /// The updater or setup itself started this exe.
    pub relaunched: bool,
    /// The command line has [`SETUP_FLAG`].
    pub asked: bool,
}

/// What setup offers before Latch starts in the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Install or run portable, then the options.
    Install,
    /// Replace the older installed copy, keeping its choices.
    Upgrade,
}

/// Whether to show setup before Latch starts in the tray, and which one. The
/// new exe decides this before it looks for a running Latch, since an older
/// one knows nothing about upgrades.
pub fn offer_setup(start: FirstStart) -> Option<Offer> {
    if start.installed_here || start.relaunched {
        return None;
    }
    if start.asked {
        return Some(Offer::Install);
    }
    if start.portable {
        return None;
    }
    if start.upgrades {
        return Some(Offer::Upgrade);
    }
    (!start.used_before).then_some(Offer::Install)
}

/// Whether this exe has a newer version than the `installed` one. False when
/// that version makes no sense, so a same or older exe never replaces it.
pub fn is_upgrade(installed: &str) -> bool {
    installed
        .parse::<Version>()
        .is_ok_and(|installed| Version::current() > installed)
}

/// The default install folder under `%LOCALAPPDATA%`.
pub fn default_install_dir(local_app_data: &str) -> String {
    format!(
        "{}\\Programs\\Latch",
        local_app_data.trim_end_matches(['\\', '/'])
    )
}

/// Whether two Windows paths name the same place, ignoring case, slash
/// direction and a trailing separator.
pub fn same_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| {
        p.trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// Whether `path` names `folder` or a place inside it, comparing as Windows
/// does.
pub fn within(path: &str, folder: &str) -> bool {
    let norm = |p: &str| {
        p.trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    let (path, folder) = (norm(path), norm(folder));
    path == folder || path.starts_with(&format!("{folder}\\"))
}

/// A registry value in the Uninstall entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Text(String),
    Number(u32),
}

/// The Uninstall entry's values for an exe of `exe_bytes` installed in
/// `dir`. Settings > Apps shows the name, publisher, version and size, and
/// its Uninstall button runs `UninstallString`.
pub fn uninstall_values(
    dir: &str,
    exe_bytes: u64,
    created_folder: bool,
) -> Vec<(&'static str, RegValue)> {
    let exe = format!("{dir}\\{EXE_NAME}");
    let text = |s: &str| RegValue::Text(s.to_owned());
    let mut values = refreshed_values(exe_bytes);
    values.extend([
        ("DisplayName", text("Latch")),
        ("Publisher", text(env!("CARGO_PKG_AUTHORS"))),
        ("DisplayIcon", RegValue::Text(format!("{exe},0"))),
        ("InstallLocation", text(dir)),
        (
            "UninstallString",
            RegValue::Text(format!("\"{exe}\" {UNINSTALL_FLAG}")),
        ),
        ("URLInfoAbout", text(env!("CARGO_PKG_HOMEPAGE"))),
        ("HelpLink", text(env!("CARGO_PKG_REPOSITORY"))),
        ("NoModify", RegValue::Number(1)),
        ("NoRepair", RegValue::Number(1)),
        (
            CREATED_FOLDER_VALUE,
            RegValue::Number(created_folder.into()),
        ),
    ]);
    values
}

/// The values that change with each version: the installed copy rewrites
/// them on each start, since updates replace the exe without setup.
pub fn refreshed_values(exe_bytes: u64) -> Vec<(&'static str, RegValue)> {
    vec![
        (
            "DisplayVersion",
            RegValue::Text(env!("CARGO_PKG_VERSION").to_owned()),
        ),
        ("EstimatedSize", RegValue::Number(size_kib(exe_bytes))),
    ]
}

/// Bytes as whole KiB, rounded up, as `EstimatedSize` wants.
fn size_kib(bytes: u64) -> u32 {
    u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
}

/// Megabytes to one decimal, for the size line on the options page.
#[allow(clippy::cast_precision_loss)] // an exe stays far below 2^52 bytes
pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// A PowerShell script for `-EncodedCommand`: base64 of its UTF-16LE text,
/// so paths reach PowerShell without a second layer of quoting.
pub fn encode_powershell(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A PowerShell single-quoted string. PowerShell ends such a string at `'`
/// and at the typographic single quotes, as in a folder named O’Brien;
/// doubling one escapes it.
pub fn powershell_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// The script that deletes the installed exe once process `pid` has exited
/// (Windows won't delete a running exe), then `created_dir` if empty. It
/// waits 30 seconds at most, so a stuck or reused pid cannot keep it alive.
pub fn cleanup_script(pid: u32, exe: &str, created_dir: Option<&str>) -> String {
    let mut script = format!(
        "Wait-Process -Id {pid} -Timeout 30 -ErrorAction SilentlyContinue; \
         Remove-Item -LiteralPath {} -Force -ErrorAction SilentlyContinue",
        powershell_literal(exe),
    );
    if let Some(dir) = created_dir {
        let dir = powershell_literal(dir);
        let _ = write!(
            script,
            "; if (-not (Get-ChildItem -LiteralPath {dir} -Force -ErrorAction SilentlyContinue)) \
             {{ Remove-Item -LiteralPath {dir} -ErrorAction SilentlyContinue }}"
        );
    }
    script
}
