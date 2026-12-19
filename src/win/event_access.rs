//! Event access: membership of the built-in Performance Log Users group
//! (S-1-5-32-559), which lets an unelevated Latch start its ETW session.
//! See SPEC.md, "Event access".
//!
//! Granting it is the one UAC prompt Latch ever shows. Latch starts itself
//! elevated with [`GRANT_FLAG`] and the unelevated user's own SID; that
//! process adds the SID to the group and exits ([`run_elevated`]). The
//! elevated process may run as a different administrator (an "over the
//! shoulder" prompt), which is why the SID is passed rather than looked up
//! there. Windows builds a sign-in's token once, so the membership takes
//! effect at the next sign-in.

use std::ffi::c_void;
use std::process::ExitCode;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_MEMBER_IN_ALIAS, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, MAX_PREFERRED_LENGTH, NERR_Success, NetApiBufferFree,
    NetLocalGroupAddMembers, NetLocalGroupGetMembers,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, EqualSid, GetTokenInformation, IsValidSid,
    LookupAccountSidW, PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
    WinBuiltinPerfLoggingUsersSid,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};
use windows_registry::CURRENT_USER;

/// The elevated helper's flag: `latch.exe --grant-event-access <SID>`.
pub const GRANT_FLAG: &str = "--grant-event-access";

/// Latch's own key and the marker that the one-time ask was shown.
const LATCH_KEY: &str = r"Software\Latch";
const ASKED: &str = "EventAccessAsked";

/// How long the grant waits for the elevated helper to finish.
const HELPER_WAIT_MS: u32 = 60_000;

/// Exit codes of the elevated helper.
const EXIT_OK: u8 = 0;
const EXIT_BAD_ARGS: u8 = 2;
const EXIT_FAILED: u8 = 3;

/// What the current sign-in has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// This sign-in's token is in the group (or is elevated): events can run.
    Ready,
    /// The account is in the group, but this sign-in started before it was
    /// added. Takes effect at the next sign-in.
    NextSignIn,
    /// Not in the group.
    Missing,
}

/// Where the current sign-in stands. Errors count as [`Access::Missing`].
pub fn check() -> Access {
    let Ok(group) = perf_users_sid() else {
        return Access::Missing;
    };
    let mut member = windows::core::BOOL(0);
    // SAFETY: `group` is a valid SID buffer that outlives the call; `None`
    // checks the calling thread's effective token.
    let in_token = unsafe { CheckTokenMembership(None, group.psid(), &raw mut member) }.is_ok()
        && member.as_bool();
    if in_token {
        return Access::Ready;
    }
    match (current_user_sid(), group_members(&group)) {
        (Ok(user), Ok(members)) if members.iter().any(|m| sid_eq(m, &user)) => Access::NextSignIn,
        _ => Access::Missing,
    }
}

/// The one-time ask was already shown.
pub fn asked() -> bool {
    CURRENT_USER
        .open(LATCH_KEY)
        .and_then(|key| key.get_u32(ASKED))
        .is_ok_and(|v| v != 0)
}

pub fn mark_asked() {
    if let Err(e) = CURRENT_USER
        .create(LATCH_KEY)
        .and_then(|key| key.set_u32(ASKED, 1))
    {
        log::warn!("event access: could not record the ask: {e}");
    }
}

/// How a grant ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    Done,
    /// The user said no to the admin prompt.
    Cancelled,
    Failed(String),
}

/// Ask Windows for admin approval and add this account to the group.
/// Blocks until the prompt is answered and the helper exits: call it off
/// the UI thread.
pub fn grant() -> Grant {
    let user = match current_user_sid().and_then(|sid| sid_string(&sid)) {
        Ok(sid) => sid,
        Err(e) => return Grant::Failed(format!("Latch could not read your account: {e}")),
    };
    let Ok(exe) = std::env::current_exe() else {
        return Grant::Failed("Latch could not find its own file.".to_owned());
    };
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(format!("{GRANT_FLAG} {user}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    log::info!("event access: asking Windows for admin approval");
    // SAFETY: every string in `info` outlives the call.
    if let Err(e) = unsafe { ShellExecuteExW(&raw mut info) } {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            log::info!("event access: admin prompt declined");
            return Grant::Cancelled;
        }
        return Grant::Failed(format!(
            "Windows could not start the admin step: {}",
            e.message()
        ));
    }
    if info.hProcess.is_invalid() {
        return Grant::Failed("Windows did not report on the admin step.".to_owned());
    }
    let process = Owned(info.hProcess);
    // SAFETY: the handle is valid until `process` drops.
    if unsafe { WaitForSingleObject(process.0, HELPER_WAIT_MS) } != WAIT_OBJECT_0 {
        return Grant::Failed("The admin step did not finish within a minute.".to_owned());
    }
    let mut code = 0u32;
    // SAFETY: the handle is valid and the process has exited.
    if unsafe { GetExitCodeProcess(process.0, &raw mut code) }.is_err() {
        return Grant::Failed("Windows did not report how the admin step went.".to_owned());
    }
    if code == u32::from(EXIT_OK) {
        log::info!("event access: granted; takes effect at the next sign-in");
        Grant::Done
    } else {
        log::warn!("event access: the admin step exited with {code}");
        Grant::Failed(format!(
            "Windows did not add your account to Performance Log Users (code {code})."
        ))
    }
}

/// The elevated helper: add the SID in `args` to the group and exit.
/// Runs before logging, the tray or the single-instance check, and touches
/// nothing else.
pub fn run_elevated(args: &[String]) -> ExitCode {
    let sid = args
        .iter()
        .position(|a| a == GRANT_FLAG)
        .and_then(|i| args.get(i + 1));
    // Only an account SID: S-1-5-21-… (local or domain) or S-1-12-1-…
    // (Microsoft Entra).
    let Some(sid) = sid.filter(|s| s.starts_with("S-1-5-21-") || s.starts_with("S-1-12-1-")) else {
        return ExitCode::from(EXIT_BAD_ARGS);
    };
    match add_to_group(sid) {
        Ok(()) => ExitCode::from(EXIT_OK),
        Err(_) => ExitCode::from(EXIT_FAILED),
    }
}

fn add_to_group(sid: &str) -> Result<(), String> {
    let user = sid_from_string(sid)?;
    let group = perf_users_sid()?;
    let name = HSTRING::from(account_name(&group)?);
    let member = LOCALGROUP_MEMBERS_INFO_0 {
        lgrmi0_sid: user.psid(),
    };
    // SAFETY: `member` and the SID it points to outlive the call; level 0
    // takes an array of LOCALGROUP_MEMBERS_INFO_0.
    let status = unsafe {
        NetLocalGroupAddMembers(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            0,
            (&raw const member).cast::<u8>(),
            1,
        )
    };
    if status == NERR_Success || status == ERROR_MEMBER_IN_ALIAS.0 {
        Ok(())
    } else {
        Err(format!("NetLocalGroupAddMembers returned {status}"))
    }
}

/// A SID in a buffer Latch owns.
struct Sid(Vec<u8>);

impl Sid {
    fn psid(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast::<c_void>())
    }

    /// Copy a SID Windows owns.
    fn copy(sid: PSID) -> Result<Self, String> {
        // SAFETY: `sid` came from Windows; IsValidSid checks it before the
        // length is read.
        if !unsafe { IsValidSid(sid) }.as_bool() {
            return Err("invalid SID".to_owned());
        }
        // SAFETY: valid SID, checked above.
        let len = unsafe { windows::Win32::Security::GetLengthSid(sid) } as usize;
        // SAFETY: a valid SID is `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(sid.0.cast::<u8>(), len) };
        Ok(Self(bytes.to_vec()))
    }
}

fn sid_eq(a: &Sid, b: &Sid) -> bool {
    // SAFETY: both are valid SID buffers that outlive the call.
    unsafe { EqualSid(a.psid(), b.psid()) }.is_ok()
}

fn perf_users_sid() -> Result<Sid, String> {
    let mut size = 0u32;
    // SAFETY: a size query: no buffer, `size` receives the length.
    let _ = unsafe { CreateWellKnownSid(WinBuiltinPerfLoggingUsersSid, None, None, &raw mut size) };
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: `buffer` holds `size` bytes.
    unsafe {
        CreateWellKnownSid(
            WinBuiltinPerfLoggingUsersSid,
            None,
            Some(PSID(buffer.as_mut_ptr().cast::<c_void>())),
            &raw mut size,
        )
    }
    .map_err(|e| e.message())?;
    Ok(Sid(buffer))
}

fn current_user_sid() -> Result<Sid, String> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo-handle needs no closing; `token` is closed below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }
        .map_err(|e| e.message())?;
    let token = Owned(token);
    let mut size = 0u32;
    // SAFETY: a size query.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &raw mut size) };
    // u64 storage keeps TOKEN_USER's pointer field aligned.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: `buffer` holds at least `size` bytes.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            size,
            &raw mut size,
        )
    }
    .map_err(|e| e.message())?;
    // SAFETY: Windows filled the buffer with a TOKEN_USER whose SID points
    // inside the same buffer, which lives until the copy is made.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    Sid::copy(user.User.Sid)
}

fn sid_string(sid: &Sid) -> Result<String, String> {
    let mut text = PWSTR::null();
    // SAFETY: valid SID; Windows allocates `text`, freed below.
    unsafe { ConvertSidToStringSidW(sid.psid(), &raw mut text) }.map_err(|e| e.message())?;
    // SAFETY: Windows returned a null-terminated string.
    let result = unsafe { text.to_string() }.map_err(|e| e.to_string());
    // SAFETY: allocated by ConvertSidToStringSidW with LocalAlloc.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast::<c_void>()))) };
    result
}

fn sid_from_string(text: &str) -> Result<Sid, String> {
    let text = HSTRING::from(text);
    let mut sid = PSID::default();
    // SAFETY: `text` is null-terminated; Windows allocates `sid`, freed below.
    unsafe { ConvertStringSidToSidW(PCWSTR(text.as_ptr()), &raw mut sid) }
        .map_err(|e| e.message())?;
    let copy = Sid::copy(sid);
    // SAFETY: allocated by ConvertStringSidToSidW with LocalAlloc.
    let _ = unsafe { LocalFree(Some(HLOCAL(sid.0))) };
    copy
}

/// The group's name in this Windows's language ("Performance Log Users").
fn account_name(sid: &Sid) -> Result<String, String> {
    let mut name = [0u16; 256];
    let mut domain = [0u16; 256];
    let mut name_len = 256u32;
    let mut domain_len = 256u32;
    let mut kind = SID_NAME_USE::default();
    // SAFETY: both buffers hold the lengths passed.
    unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid.psid(),
            Some(PWSTR(name.as_mut_ptr())),
            &raw mut name_len,
            Some(PWSTR(domain.as_mut_ptr())),
            &raw mut domain_len,
            &raw mut kind,
        )
    }
    .map_err(|e| e.message())?;
    Ok(String::from_utf16_lossy(&name[..name_len as usize]))
}

/// The group's members, as SIDs. Readable without admin.
fn group_members(group: &Sid) -> Result<Vec<Sid>, String> {
    let name = HSTRING::from(account_name(group)?);
    let mut buffer: *mut u8 = std::ptr::null_mut();
    let mut read = 0u32;
    let mut total = 0u32;
    // SAFETY: Windows allocates `buffer`, freed below.
    let status = unsafe {
        NetLocalGroupGetMembers(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            0,
            &raw mut buffer,
            MAX_PREFERRED_LENGTH,
            &raw mut read,
            &raw mut total,
            None,
        )
    };
    if status != NERR_Success {
        if !buffer.is_null() {
            // SAFETY: allocated by NetLocalGroupGetMembers.
            let _ = unsafe { NetApiBufferFree(Some(buffer.cast_const().cast::<c_void>())) };
        }
        return Err(format!("NetLocalGroupGetMembers returned {status}"));
    }
    let mut members = Vec::new();
    if !buffer.is_null() {
        // SAFETY: level 0 returns `read` LOCALGROUP_MEMBERS_INFO_0 entries.
        let entries = unsafe {
            std::slice::from_raw_parts(buffer.cast::<LOCALGROUP_MEMBERS_INFO_0>(), read as usize)
        };
        members.extend(entries.iter().filter_map(|e| Sid::copy(e.lgrmi0_sid).ok()));
        // SAFETY: allocated by NetLocalGroupGetMembers; the SIDs were copied.
        let _ = unsafe { NetApiBufferFree(Some(buffer.cast_const().cast::<c_void>())) };
    }
    Ok(members)
}

/// Closes the handle when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: an open handle, closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}
