//! Self-update from GitHub Releases. See SPEC.md, Self-update and releases.
//!
//! The hand-off between the running (old) process and the new binary:
//!
//! 1. Old: download `latch.exe` to `%LOCALAPPDATA%\Latch\update`, run it with
//!    `--version` to prove it starts, write `pending.json`, rename the running
//!    exe to `latch.old.exe` (Windows allows renaming a running exe) and move
//!    the new file into its place.
//! 2. Old: start the new exe with [`RESTARTED_FLAG`] and wait up to 30 s for
//!    a `launched-<version>` marker. The new process writes that marker in
//!    [`on_startup`], which runs *before* it blocks on the single-instance
//!    mutex the old process still holds. So the old process never waits on
//!    something that is waiting on it.
//! 3. Marker seen: the old process returns true and quits, which releases
//!    the mutex; the new one takes it and starts. No marker, or the new
//!    process exited: the old one kills it, moves `latch.old.exe` back, and
//!    keeps running.
//! 4. New: [`mark_started`] (tray up) deletes `pending.json` and
//!    `latch.old.exe`. That is the "started successfully once" point.
//!    The new process waits up to [`RESTARTED_WAIT`] for the mutex, because
//!    the old one releases every dimension before it exits, which can be slow.
//! 5. If the new version dies after its marker but before [`mark_started`],
//!    `pending.json` stays behind. The old process has already exited, so
//!    nothing rolls back right away; Latch is simply not running until the
//!    next launch. The next launch of the new version (say,
//!    at logon) sees a stale pending update it never finished, puts the old
//!    binary back, starts it, and exits. Either way the failed version is
//!    remembered and not installed again.

use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS,
};

use crate::core::state::UpdateStatus;
use crate::core::version::Version;
use crate::win::paths;

/// Passed to the new binary after a swap, so it waits for the old one to exit.
pub const RESTARTED_FLAG: &str = "--restarted-after-update";
/// How long a just-updated process waits for the old one to free the
/// instance mutex. Generous: giving up here means the next launch rolls back
/// a good update.
pub const RESTARTED_WAIT: Duration = Duration::from_mins(3);

const LATEST_RELEASE: &str = "https://api.github.com/repos/Archetypically/latch/releases/latest";
const ASSET_NAME: &str = "latch.exe";
/// The release binary is a few MB; anything this large is not ours.
const MAX_DOWNLOAD: u64 = 50 * 1024 * 1024;
const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
/// A pending update older than this, met by a launch of the new version
/// without [`RESTARTED_FLAG`], means the first start never finished.
const STALE_PENDING: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(100);

const OLD_EXE: &str = "latch.old.exe";
const FAILED_EXE: &str = "latch.failed.exe";

/// What `pending.json` records while an update is between swap and first start.
#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    from: String,
    to: String,
    /// Where Latch lives; the new binary is here after the swap.
    exe_path: PathBuf,
    /// The previous binary, kept until the new one has started once.
    old_path: PathBuf,
    /// Seconds since the Unix epoch.
    started_at: u64,
}

impl Pending {
    fn age(&self) -> Duration {
        Duration::from_secs(now_secs().saturating_sub(self.started_at))
    }
}

/// The parts of a GitHub release we read.
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Run on startup with the process args. Finishes or rolls back an update
/// in progress. Returns false when this process should exit right away.
pub fn on_startup(args: &[String]) -> bool {
    let restarted = args.iter().any(|a| a == RESTARTED_FLAG);
    let current = Version::current().to_string();

    let Some(pending) = read_pending() else {
        remove_leftover_binaries();
        return true;
    };

    if pending.to != current {
        // The old version is running again: it stopped mid-update, or the
        // record is from some other build. Nothing to finish.
        log::info!(
            "update: clearing an unfinished update from {} to {}",
            pending.from,
            pending.to
        );
        clear_pending(&pending);
        remove_leftover_binaries();
        return true;
    }

    if restarted {
        // Tell the waiting old process we are alive. It quits on seeing this,
        // which frees the instance mutex we are about to wait for.
        match fs::write(launched_marker(&current), b"") {
            Ok(()) => log::info!("update: {current} launched; waiting for the old version to exit"),
            Err(e) => log::warn!("update: could not write the launch marker: {e}"),
        }
        return true;
    }

    if pending.age() < STALE_PENDING {
        // A first start may still be under way; let the instance mutex decide.
        return true;
    }

    log::warn!(
        "update: {} never finished starting; going back to {}",
        pending.to,
        pending.from
    );
    remember_failed(&pending.to);
    match restore_old(&pending) {
        Ok(()) => {
            clear_pending(&pending);
            if let Err(e) = crate::win::process::launch_detached::<&str>(&pending.exe_path, &[]) {
                log::warn!("update: could not start {}: {e}", pending.from);
            }
            false
        }
        Err(e) => {
            log::warn!("update: rollback failed, staying on {current}: {e}");
            clear_pending(&pending);
            true
        }
    }
}

/// Call once the tray is up: tells a waiting previous version that this one started.
pub fn mark_started() {
    let current = Version::current().to_string();
    let Some(pending) = read_pending() else {
        return;
    };
    if pending.to != current {
        return;
    }
    log::info!("update: {} started; removing {}", current, pending.from);
    clear_pending(&pending);
    let _ = fs::remove_file(failed_version_path());
    // The old process may take a moment to exit and unlock its file.
    let old = pending.old_path;
    let _ = thread::Builder::new()
        .name("latch-update-cleanup".into())
        .spawn(move || {
            for _ in 0..30 {
                if !old.exists() || fs::remove_file(&old).is_ok() {
                    return;
                }
                thread::sleep(Duration::from_secs(1));
            }
            log::warn!(
                "update: could not delete {}; the next start will try again",
                old.display()
            );
        });
}

/// How a [`check_and_install`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The new version is running: exit now.
    Restart,
    /// A newer version exists but `may_install` said no: try again later.
    Deferred,
    /// Up to date, or failed; the reported status says which.
    Done,
}

/// Check for a newer release and, if one exists, download, verify, swap and
/// restart. Blocking; call from a background thread. `report` receives each
/// status change. `may_install` is asked before the download and again right
/// before the swap (a game may have started meanwhile); when it says no, the
/// install waits and the result is [`Outcome::Deferred`].
pub fn check_and_install(report: &dyn Fn(UpdateStatus), may_install: &dyn Fn() -> bool) -> Outcome {
    report(UpdateStatus::Checking);
    log::info!("update: checking GitHub for a newer release");
    let current = Version::current();

    let agent = agent();
    let release = match latest_release(&agent) {
        Ok(release) => release,
        Err(e) => return fail(report, e),
    };
    let Some(version) = newer_version(&release, &current) else {
        log::info!("update: {current} is up to date");
        report(UpdateStatus::UpToDate);
        return Outcome::Done;
    };
    let version_text = version.to_string();
    if failed_version().as_deref() == Some(version_text.as_str()) {
        log::warn!("update: skipping {version_text}, which failed to start before");
        report(UpdateStatus::Failed(format!(
            "Latch {version_text} did not start last time, so Latch is staying on {current}."
        )));
        return Outcome::Done;
    }
    let defer = || {
        log::info!("update: {version_text} waits until no game is engaged");
        report(UpdateStatus::Deferred {
            version: version_text.clone(),
        });
        Outcome::Deferred
    };
    if !may_install() {
        return defer();
    }

    log::info!("update: installing {version_text}");
    report(UpdateStatus::Installing {
        version: version_text.clone(),
    });
    let staged = match download_and_verify(&agent, &release, &version_text) {
        Ok(path) => path,
        Err(e) => return fail(report, e),
    };
    if !may_install() {
        let _ = fs::remove_file(&staged);
        return defer();
    }
    match swap_and_restart(&staged, &current.to_string(), &version_text) {
        Ok(()) => Outcome::Restart,
        Err(e) => fail(report, e),
    }
}

fn fail(report: &dyn Fn(UpdateStatus), message: String) -> Outcome {
    log::warn!("update: {message}");
    report(UpdateStatus::Failed(message));
    Outcome::Done
}

fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .user_agent(format!(
            "Latch/{} (+https://github.com/Archetypically/latch)",
            env!("CARGO_PKG_VERSION")
        ))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .new_agent()
}

fn latest_release(agent: &ureq::Agent) -> Result<Release, String> {
    let mut response = agent
        .get(LATEST_RELEASE)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|e| {
            log::warn!("update: release check failed: {e}");
            "Latch could not reach GitHub to check for updates.".to_owned()
        })?;
    response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_json::<Release>()
        .map_err(|e| {
            log::warn!("update: unreadable release info: {e}");
            "GitHub sent release info Latch could not read.".to_owned()
        })
}

/// The release's version, if it is a published, final release newer than ours.
fn newer_version(release: &Release, current: &Version) -> Option<Version> {
    if release.draft || release.prerelease {
        return None;
    }
    let version: Version = match release.tag_name.parse() {
        Ok(v) => v,
        Err(e) => {
            log::warn!("update: ignoring release tag {e}");
            return None;
        }
    };
    (version.pre.is_none() && version > *current).then_some(version)
}

fn download_and_verify(
    agent: &ureq::Agent,
    release: &Release,
    version: &str,
) -> Result<PathBuf, String> {
    let asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(ASSET_NAME))
        .ok_or_else(|| format!("Release {version} has no {ASSET_NAME} to download."))?;
    if asset.size > MAX_DOWNLOAD {
        return Err(format!(
            "The download for {version} is too large to be Latch."
        ));
    }

    let dir = update_dir();
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Latch could not create {}: {e}", dir.display()))?;
    remove_stale_downloads(&dir);
    let staged = dir.join(format!("latch-{version}.exe"));

    log::info!("update: downloading {}", asset.browser_download_url);
    let bytes = agent
        .get(&asset.browser_download_url)
        .header("Accept", "application/octet-stream")
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(MAX_DOWNLOAD).read_to_vec())
        .map_err(|e| {
            log::warn!("update: download failed: {e}");
            format!("Latch could not download version {version}.")
        })?;
    fs::write(&staged, &bytes).map_err(|e| format!("Latch could not save the download: {e}"))?;
    log::info!("update: downloaded {} bytes", bytes.len());

    if let Err(e) = verify(&staged, version) {
        let _ = fs::remove_file(&staged);
        return Err(e);
    }
    log::info!("update: {version} verified");
    Ok(staged)
}

/// Run the download with `--version` and check it names the expected release.
fn verify(path: &Path, version: &str) -> Result<(), String> {
    let broken = || format!("The download for {version} did not run, so Latch kept this version.");
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| {
            log::warn!("update: could not run the download: {e}");
            broken()
        })?;

    if wait_for_exit(&mut child, VERIFY_TIMEOUT).is_none() {
        let _ = child.kill();
        let _ = child.wait();
        log::warn!("update: --version did not exit in time");
        return Err(broken());
    }
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut output);
    }
    let expected = format!("latch {version}");
    if output.trim() == expected {
        Ok(())
    } else {
        log::warn!(
            "update: --version printed {:?}, expected {expected:?}",
            output.trim()
        );
        Err(broken())
    }
}

/// Polls until the child exits; `None` on timeout.
fn wait_for_exit(child: &mut Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => thread::sleep(POLL),
            Err(_) => return None,
        }
    }
    None
}

fn swap_and_restart(staged: &Path, from: &str, to: &str) -> Result<(), String> {
    let exe_path =
        std::env::current_exe().map_err(|e| format!("Latch could not find its own file: {e}"))?;
    let old_path = exe_path.with_file_name(OLD_EXE);
    if old_path.exists() {
        fs::remove_file(&old_path)
            .map_err(|e| format!("Latch could not remove {}: {e}", old_path.display()))?;
    }

    let pending = Pending {
        from: from.to_owned(),
        to: to.to_owned(),
        exe_path: exe_path.clone(),
        old_path: old_path.clone(),
        started_at: now_secs(),
    };
    write_pending(&pending)?;
    let _ = fs::remove_file(launched_marker(to));

    // Up to here the running binary is untouched.
    if let Err(e) = fs::rename(&exe_path, &old_path) {
        clear_pending(&pending);
        return Err(format!("Latch could not set its current file aside: {e}"));
    }
    log::info!(
        "update: moved {} to {}",
        exe_path.display(),
        old_path.display()
    );
    if let Err(e) = move_file(staged, &exe_path) {
        clear_pending(&pending);
        if let Err(back) = retry(|| fs::rename(&old_path, &exe_path)) {
            // Both moves failed: there is no latch.exe any more, only the old copy.
            log::error!(
                "update: could not put {} back at {}: {back}",
                old_path.display(),
                exe_path.display()
            );
            return Err(format!(
                "Latch could not install the update or put itself back. \
                 Rename {} to {} to restore it.",
                old_path.display(),
                exe_path
                    .file_name()
                    .map_or_else(|| "latch.exe".into(), |n| n.to_string_lossy().into_owned())
            ));
        }
        return Err(format!("Latch could not put the new version in place: {e}"));
    }
    log::info!("update: {to} is in place; starting it");

    let started = Command::new(&exe_path)
        .arg(RESTARTED_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(exe_path.parent().unwrap_or_else(|| Path::new(".")))
        .creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0)
        .spawn();
    let launched = match started {
        Ok(mut child) => {
            let seen = wait_for_launch(&mut child, to);
            if !seen && matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
            }
            seen
        }
        Err(e) => {
            log::warn!("update: could not start the new version: {e}");
            false
        }
    };
    let _ = fs::remove_file(launched_marker(to));

    if launched {
        log::info!("update: {to} is running; exiting {from}");
        return Ok(());
    }

    log::warn!("update: {to} did not start; rolling back to {from}");
    remember_failed(to);
    match restore_old(&pending) {
        Ok(()) => {
            clear_pending(&pending);
            Err(format!(
                "The new version did not start, so Latch rolled back to {from}."
            ))
        }
        Err(e) => {
            log::warn!("update: rollback failed: {e}");
            clear_pending(&pending);
            Err(format!(
                "The new version did not start and Latch could not restore {from}. \
                 Download Latch again from GitHub."
            ))
        }
    }
}

/// True once the new process wrote its launch marker; false if it exited
/// first or the time ran out.
fn wait_for_launch(child: &mut Child, version: &str) -> bool {
    let marker = launched_marker(version);
    let deadline = Instant::now() + LAUNCH_TIMEOUT;
    while Instant::now() < deadline {
        if marker.exists() {
            return true;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                log::warn!("update: the new version exited early ({status})");
                return false;
            }
            Ok(None) => thread::sleep(POLL),
            Err(e) => {
                log::warn!("update: could not watch the new version: {e}");
                return false;
            }
        }
    }
    log::warn!("update: the new version did not report in within 30 seconds");
    marker.exists()
}

/// Put the previous binary back at `exe_path`. The failed one is renamed
/// aside first (renaming works even if it is still locked) and deleted later.
fn restore_old(pending: &Pending) -> Result<(), String> {
    if !pending.old_path.exists() {
        return Err(format!("{} is missing", pending.old_path.display()));
    }
    let failed = pending.exe_path.with_file_name(FAILED_EXE);
    let _ = fs::remove_file(&failed);
    if pending.exe_path.exists() {
        retry(|| fs::rename(&pending.exe_path, &failed))
            .map_err(|e| format!("could not move the failed version aside: {e}"))?;
    }
    retry(|| fs::rename(&pending.old_path, &pending.exe_path))
        .map_err(|e| format!("could not restore the previous version: {e}"))?;
    let _ = fs::remove_file(&failed);
    log::info!("update: restored {}", pending.exe_path.display());
    Ok(())
}

/// A just-killed process can hold its file for a moment.
fn retry(mut op: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..10 {
        last = op();
        if last.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(300));
    }
    last
}

/// Rename, or copy and delete when the two paths are on different volumes.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to)?;
    let _ = fs::remove_file(from);
    Ok(())
}

/// Delete `latch.old.exe` and `latch.failed.exe` left next to the exe when
/// they could not be removed earlier.
fn remove_leftover_binaries() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for name in [OLD_EXE, FAILED_EXE] {
        let path = exe.with_file_name(name);
        if path != exe && path.exists() {
            match fs::remove_file(&path) {
                Ok(()) => log::info!("update: removed {}", path.display()),
                Err(e) => log::debug!("update: {} still locked: {e}", path.display()),
            }
        }
    }
}

fn remove_stale_downloads(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("latch-") && name.ends_with(".exe") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn update_dir() -> PathBuf {
    paths::data_dir().join("update")
}

fn pending_path() -> PathBuf {
    update_dir().join("pending.json")
}

fn launched_marker(version: &str) -> PathBuf {
    update_dir().join(format!("launched-{version}"))
}

fn failed_version_path() -> PathBuf {
    update_dir().join("failed-version.txt")
}

fn read_pending() -> Option<Pending> {
    let text = fs::read_to_string(pending_path()).ok()?;
    match serde_json::from_str(&text) {
        Ok(pending) => Some(pending),
        Err(e) => {
            log::warn!("update: ignoring an unreadable pending.json: {e}");
            let _ = fs::remove_file(pending_path());
            None
        }
    }
}

fn write_pending(pending: &Pending) -> Result<(), String> {
    let json = serde_json::to_string_pretty(pending)
        .map_err(|e| format!("Latch could not record the update: {e}"))?;
    fs::write(pending_path(), json).map_err(|e| format!("Latch could not record the update: {e}"))
}

fn clear_pending(pending: &Pending) {
    let _ = fs::remove_file(pending_path());
    let _ = fs::remove_file(launched_marker(&pending.to));
}

fn remember_failed(version: &str) {
    if let Err(e) =
        fs::create_dir_all(update_dir()).and_then(|()| fs::write(failed_version_path(), version))
    {
        log::warn!("update: could not record the failed version: {e}");
    }
}

fn failed_version() -> Option<String> {
    fs::read_to_string(failed_version_path())
        .ok()
        .map(|s| s.trim().to_owned())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
