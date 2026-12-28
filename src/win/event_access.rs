//! Event access: what lets an unelevated Latch start its ETW session.
//! See SPEC.md, "Event access".
//!
//! One UAC prompt: `EventAccessControl` gives the user's SID rights on
//! Latch's own session GUID and on the Kernel-Process provider, nothing else.
//! Windows checks them when the session starts, so it works at once.
//!
//! Membership of Performance Log Users does not help: Kernel-Process carries
//! its own rules, and they leave that group out.
//!
//! Latch starts itself elevated with one of the helper flags and the unelevated
//! user's own SID; that process makes the change and exits ([`run_elevated`]).
//! The elevated process may run as a different administrator (an "over the
//! shoulder" prompt), so Latch passes the SID instead of looking it up there.

use std::ffi::c_void;
use std::process::ExitCode;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_WMIGUID_OBJECT,
    SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACE_HEADER, ACL, ACL_REVISION, ACL_SIZE_INFORMATION, AclSizeInformation, AddAce,
    DACL_SECURITY_INFORMATION, GetAce, GetAclInformation, GetLengthSid, GetSecurityDescriptorDacl,
    GetTokenInformation, InitializeAcl, IsValidSid, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::System::Diagnostics::Etw::{
    EventAccessControl, EventAccessQuery, EventAccessRemove, EventSecurityAddDACL,
    TRACELOG_ACCESS_REALTIME, TRACELOG_CREATE_REALTIME, TRACELOG_GUID_ENABLE, WMIGUID_QUERY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, w};
use windows_registry::CURRENT_USER;

use crate::core::state::AccessStep;
use crate::win::events::{PROVIDER, SESSION_GUID};

/// The elevated helper's flags: `latch.exe <flag> <SID>`.
pub const GRANT_FLAG: &str = "--grant-event-access";
pub const REMOVE_FLAG: &str = "--remove-event-access";
pub const HELPER_FLAGS: [&str; 2] = [GRANT_FLAG, REMOVE_FLAG];

/// Latch's own key: the one-time ask marker and the grant marker.
const LATCH_KEY: &str = r"Software\Latch";
const ASKED: &str = "EventAccessAsked";
const GRANTED: &str = "EventAccessGranted";

/// `DefaultTraceSecurityGuid`: the rules Windows uses for every ETW GUID
/// with no entry of its own.
const DEFAULT_RULES: GUID = GUID::from_u128(0x0811_c1af_7a07_4a06_82ed_8694_55cd_f713);

/// Rights on Latch's session GUID: start it, read it in real time, and query
/// it (the lost-event counters). `StartTrace` also wants
/// `TRACELOG_GUID_ENABLE` here, which Microsoft documents for providers only;
/// without it Windows denies the call.
const SESSION_RIGHTS: u32 =
    TRACELOG_CREATE_REALTIME | TRACELOG_GUID_ENABLE | TRACELOG_ACCESS_REALTIME | WMIGUID_QUERY;
/// And on the Kernel-Process provider: enable it in that session.
const PROVIDER_RIGHTS: u32 = TRACELOG_GUID_ENABLE;

/// `ACCESS_ALLOWED_ACE_TYPE`.
const ALLOWED: u8 = 0;

/// How long a step waits for the elevated helper to finish.
const HELPER_WAIT_MS: u32 = 60_000;

/// Exit codes of the elevated helper.
const EXIT_OK: u8 = 0;
const EXIT_BAD_ARGS: u8 = 2;
const EXIT_FAILED: u8 = 3;
/// The grant replaced Windows' default rules, so the helper undid it.
const EXIT_ROLLED_BACK: u8 = 4;
/// Removal left some rules in place and took out the rest.
const EXIT_PARTIAL: u8 = 5;

/// Latch's admin step gave this account event access. Latch records the grant
/// when it succeeds, because only an administrator can read the rules
/// themselves.
pub fn granted() -> bool {
    flag(GRANTED)
}

/// Latch already showed the one-time ask.
pub fn asked() -> bool {
    flag(ASKED)
}

pub fn mark_asked() {
    set_flag(ASKED, true);
}

fn flag(name: &str) -> bool {
    CURRENT_USER
        .open(LATCH_KEY)
        .and_then(|key| key.get_u32(name))
        .is_ok_and(|v| v != 0)
}

fn set_flag(name: &str, on: bool) {
    let result = CURRENT_USER.create(LATCH_KEY).and_then(|key| {
        if on {
            key.set_u32(name, 1)
        } else {
            key.remove_value(name).or(Ok(()))
        }
    });
    if let Err(e) = result {
        log::warn!("event access: could not record {name}: {e}");
    }
}

/// How a step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The user said no to the admin prompt.
    Cancelled,
    Failed(String),
}

/// Ask Windows for admin approval and run `step` elevated. Blocks until the
/// user answers the prompt and the helper exits: call it off the UI thread.
pub fn run_step(step: AccessStep) -> Outcome {
    let flag = match step {
        AccessStep::Grant => GRANT_FLAG,
        AccessStep::Remove => REMOVE_FLAG,
    };
    let user = match current_user_sid().and_then(|sid| sid_string(&sid)) {
        Ok(sid) => sid,
        Err(e) => return Outcome::Failed(format!("Could not read your account: {e}")),
    };
    let Ok(exe) = std::env::current_exe() else {
        return Outcome::Failed("Could not find latch.exe.".to_owned());
    };
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(format!("{flag} {user}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    log::info!("event access: asking Windows for admin approval ({step:?})");
    // SAFETY: every string in `info` outlives the call.
    if let Err(e) = unsafe { ShellExecuteExW(&raw mut info) } {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            log::info!("event access: Windows got no admin approval");
            return Outcome::Cancelled;
        }
        return Outcome::Failed(format!(
            "Windows could not start the admin step: {}",
            e.message()
        ));
    }
    if info.hProcess.is_invalid() {
        return Outcome::Failed("Windows did not report on the admin step.".to_owned());
    }
    let process = Owned(info.hProcess);
    // SAFETY: the handle stays valid until `process` drops.
    if unsafe { WaitForSingleObject(process.0, HELPER_WAIT_MS) } != WAIT_OBJECT_0 {
        return Outcome::Failed("The admin step did not finish within a minute.".to_owned());
    }
    let mut code = 0u32;
    // SAFETY: the handle stays valid, and the process has exited.
    if unsafe { GetExitCodeProcess(process.0, &raw mut code) }.is_err() {
        return Outcome::Failed("Windows did not report how the admin step went.".to_owned());
    }
    log::info!("event access: {step:?} exited with {code}");
    let outcome = match u8::try_from(code) {
        Ok(EXIT_OK) => Outcome::Done,
        Ok(EXIT_ROLLED_BACK) => Outcome::Failed(
            "The grant would drop Windows' default trace rules, so it rolled back.".to_owned(),
        ),
        Ok(EXIT_PARTIAL) => {
            Outcome::Failed("Could not remove all event access. Try again.".to_owned())
        }
        _ => Outcome::Failed(format!("The admin step failed (code {code}).")),
    };
    if outcome == Outcome::Done {
        set_flag(GRANTED, step == AccessStep::Grant);
    }
    outcome
}

/// The elevated helper: one change for the SID in `args`, then exit. Runs
/// before logging, the tray or the single-instance check, and touches
/// nothing else.
pub fn run_elevated(args: &[String]) -> ExitCode {
    let found = args.iter().enumerate().find_map(|(i, a)| {
        HELPER_FLAGS
            .contains(&a.as_str())
            .then(|| (a.as_str(), args.get(i + 1)))
    });
    // Only a local, domain (S-1-5-21-…) or Microsoft Entra (S-1-12-1-…) SID,
    // never a built-in one such as Everyone.
    let Some((flag, Some(sid))) = found else {
        return ExitCode::from(EXIT_BAD_ARGS);
    };
    if !(sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-")) {
        return ExitCode::from(EXIT_BAD_ARGS);
    }
    let Ok(user) = sid_from_string(sid) else {
        return ExitCode::from(EXIT_BAD_ARGS);
    };
    ExitCode::from(if flag == GRANT_FLAG {
        grant(&user)
    } else {
        remove(&user)
    })
}

/// Give `user` both rules. If one fails, take back the other.
fn grant(user: &Sid) -> u8 {
    for (guid, rights) in [(SESSION_GUID, SESSION_RIGHTS), (PROVIDER, PROVIDER_RIGHTS)] {
        let code = add_rule(&guid, user, rights);
        if code != EXIT_OK {
            let _ = remove(user);
            return code;
        }
    }
    EXIT_OK
}

/// Add an allow rule for `user` on `guid`, then read it back. Every earlier
/// rule must survive: if adding one replaced Windows' defaults, put the old
/// rules back.
fn add_rule(guid: &GUID, user: &Sid, rights: u32) -> u8 {
    let Ok(before) = query_aces(guid) else {
        return EXIT_FAILED;
    };
    if before.iter().any(|a| a.grants(user, rights)) {
        return EXIT_OK;
    }
    // SAFETY: valid GUID and SID that outlive the call.
    let status = unsafe {
        EventAccessControl(
            guid,
            EventSecurityAddDACL.0.cast_unsigned(),
            user.psid(),
            rights,
            true,
        )
    };
    if status != 0 {
        return EXIT_FAILED;
    }
    let kept = query_aces(guid).is_ok_and(|after| {
        after.iter().any(|a| a.grants(user, rights)) && before.iter().all(|a| after.contains(a))
    });
    if kept {
        EXIT_OK
    } else {
        let _ = restore(guid, &before);
        EXIT_ROLLED_BACK
    }
}

/// Take out what [`grant`] added for `user`. Rules for other accounts, and
/// any other rule on the provider, stay.
fn remove(user: &Sid) -> u8 {
    let mut partial = false;
    for guid in [SESSION_GUID, PROVIDER] {
        let removed = query_aces(&guid).and_then(|aces| {
            let kept: Vec<Ace> = aces
                .iter()
                .filter(|a| {
                    let ours = a.kind == ALLOWED
                        && a.is_for(user)
                        && (guid == SESSION_GUID || a.mask == PROVIDER_RIGHTS);
                    !ours
                })
                .cloned()
                .collect();
            if kept.len() == aces.len() {
                Ok(())
            } else {
                restore(&guid, &kept)
            }
        });
        partial |= removed.is_err();
    }
    if partial { EXIT_PARTIAL } else { EXIT_OK }
}

/// Give `guid` exactly these rules. When they match Windows' defaults, drop
/// its entry instead: a GUID without one uses the defaults.
fn restore(guid: &GUID, aces: &[Ace]) -> Result<(), String> {
    if query_aces(&DEFAULT_RULES)? != aces {
        return write_aces(guid, aces);
    }
    // SAFETY: a valid GUID that outlives the call.
    let status = unsafe { EventAccessRemove(guid) };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("EventAccessRemove returned {status}"))
    }
}

/// One access control entry, whole, so Latch can rebuild a DACL exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ace {
    kind: u8,
    mask: u32,
    /// The SID, for allow and deny entries; empty for other kinds.
    sid: Vec<u8>,
    raw: Vec<u8>,
}

impl Ace {
    fn is_for(&self, user: &Sid) -> bool {
        self.sid == user.0
    }

    fn grants(&self, user: &Sid, rights: u32) -> bool {
        self.kind == ALLOWED && self.is_for(user) && self.mask & rights == rights
    }
}

/// The DACL ETW uses for `guid`: its explicit entry, or Windows' default.
fn query_aces(guid: &GUID) -> Result<Vec<Ace>, String> {
    let mut size = 0u32;
    // SAFETY: a size query.
    let _ = unsafe { EventAccessQuery(guid, None, &raw mut size) };
    if size == 0 {
        return Err("EventAccessQuery returned no descriptor".to_owned());
    }
    // u64 storage keeps the descriptor aligned.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let descriptor = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast::<c_void>());
    // SAFETY: `buffer` holds `size` bytes.
    let status = unsafe { EventAccessQuery(guid, Some(descriptor), &raw mut size) };
    if status != 0 {
        return Err(format!("EventAccessQuery returned {status}"));
    }
    let mut present = windows::core::BOOL(0);
    let mut defaulted = windows::core::BOOL(0);
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: a valid self-relative descriptor in `buffer`.
    unsafe {
        GetSecurityDescriptorDacl(
            descriptor,
            &raw mut present,
            &raw mut dacl,
            &raw mut defaulted,
        )
    }
    .map_err(|e| e.message())?;
    if !present.as_bool() || dacl.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: the DACL points inside `buffer`, alive for this call.
    unsafe { acl_aces(dacl) }
}

/// # Safety
/// `acl` must point to a valid ACL.
unsafe fn acl_aces(acl: *const ACL) -> Result<Vec<Ace>, String> {
    let mut info = ACL_SIZE_INFORMATION::default();
    // SAFETY: valid ACL; `info` has the size the class needs.
    unsafe {
        GetAclInformation(
            acl,
            (&raw mut info).cast::<c_void>(),
            u32::try_from(size_of::<ACL_SIZE_INFORMATION>()).unwrap_or(0),
            AclSizeInformation,
        )
    }
    .map_err(|e| e.message())?;
    let mut aces = Vec::new();
    for index in 0..info.AceCount {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: `index` stays below the ACL's count.
        unsafe { GetAce(acl, index, &raw mut ace) }.map_err(|e| e.message())?;
        // SAFETY: every ACE starts with a header giving its size.
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        // SAFETY: the ACE spans `AceSize` readable bytes.
        let raw =
            unsafe { std::slice::from_raw_parts(ace.cast::<u8>(), usize::from(header.AceSize)) }
                .to_vec();
        // Allow (0) and deny (1): header, a 4-byte mask, then the SID.
        let (mask, sid) = match (header.AceType, raw.get(4..8), raw.get(8..)) {
            (0 | 1, Some(mask), Some(sid)) => (
                u32::from_le_bytes([mask[0], mask[1], mask[2], mask[3]]),
                sid.to_vec(),
            ),
            _ => (0, Vec::new()),
        };
        aces.push(Ace {
            kind: header.AceType,
            mask,
            sid,
            raw,
        });
    }
    Ok(aces)
}

/// Replace `guid`'s DACL with `aces` in one write. Microsoft does not document
/// the object name format for ETW GUIDs, so Latch reads the DACL under each
/// candidate name and writes only through the one that matches what ETW
/// reports, then reads it back.
fn write_aces(guid: &GUID, aces: &[Ace]) -> Result<(), String> {
    let current = query_aces(guid)?;
    let plain = format!("{guid:?}").to_lowercase();
    let name = [plain.clone(), format!("{{{plain}}}")]
        .iter()
        .map(|c| HSTRING::from(c.as_str()))
        .find(|name| named_aces(name).is_ok_and(|named| named == current))
        .ok_or("no object name matched ETW's descriptor")?;
    let total = size_of::<ACL>() + aces.iter().map(|a| a.raw.len()).sum::<usize>();
    let total = u32::try_from(total.next_multiple_of(4)).map_err(|e| e.to_string())?;
    let mut buffer = vec![0u32; total as usize / 4];
    let acl = buffer.as_mut_ptr().cast::<ACL>();
    // SAFETY: `buffer` holds `total` bytes, 4-byte aligned.
    unsafe { InitializeAcl(acl, total, ACL_REVISION) }.map_err(|e| e.message())?;
    for ace in aces {
        // SAFETY: appends one well-formed ACE copied from a DACL; the buffer
        // has room for all of them.
        unsafe {
            AddAce(
                acl,
                ACL_REVISION,
                u32::MAX,
                ace.raw.as_ptr().cast::<c_void>(),
                u32::try_from(ace.raw.len()).unwrap_or(0),
            )
        }
        .map_err(|e| e.message())?;
    }
    // SAFETY: a valid name and ACL that outlive the call.
    let status = unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(name.as_ptr()),
            SE_WMIGUID_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(acl.cast_const()),
            None,
        )
    };
    if status.0 != 0 {
        return Err(format!("SetNamedSecurityInfoW returned {}", status.0));
    }
    if query_aces(guid)? == aces {
        Ok(())
    } else {
        Err("the DACL read back different rules".to_owned())
    }
}

fn named_aces(name: &HSTRING) -> Result<Vec<Ace>, String> {
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a valid name; Windows allocates `descriptor`, and LocalFree below
    // frees it.
    let status = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(name.as_ptr()),
            SE_WMIGUID_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw mut dacl),
            None,
            &raw mut descriptor,
        )
    };
    if status.0 != 0 {
        return Err(format!("GetNamedSecurityInfoW returned {}", status.0));
    }
    let aces = if dacl.is_null() {
        Ok(Vec::new())
    } else {
        // SAFETY: the DACL points inside `descriptor`, alive until LocalFree
        // below.
        unsafe { acl_aces(dacl) }
    };
    // SAFETY: GetNamedSecurityInfoW allocated it with LocalAlloc.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    aces
}

/// A SID in a buffer Latch owns.
struct Sid(Vec<u8>);

impl Sid {
    fn psid(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast::<c_void>())
    }

    /// Copy a SID Windows owns.
    fn copy(sid: PSID) -> Result<Self, String> {
        // SAFETY: `sid` came from Windows; IsValidSid checks it before anything
        // reads its length.
        if !unsafe { IsValidSid(sid) }.as_bool() {
            return Err("invalid SID".to_owned());
        }
        // SAFETY: IsValidSid accepted this SID above.
        let len = unsafe { GetLengthSid(sid) } as usize;
        // SAFETY: a valid SID spans `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(sid.0.cast::<u8>(), len) };
        Ok(Self(bytes.to_vec()))
    }
}

fn current_user_sid() -> Result<Sid, String> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo-handle needs no closing; `Owned` closes `token`.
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
    // inside the same buffer, which outlives the copy.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    Sid::copy(user.User.Sid)
}

fn sid_string(sid: &Sid) -> Result<String, String> {
    let mut text = PWSTR::null();
    // SAFETY: valid SID; Windows allocates `text`, and LocalFree below frees
    // it.
    unsafe { ConvertSidToStringSidW(sid.psid(), &raw mut text) }.map_err(|e| e.message())?;
    // SAFETY: Windows returned a null-terminated string.
    let result = unsafe { text.to_string() }.map_err(|e| e.to_string());
    // SAFETY: ConvertSidToStringSidW allocated it with LocalAlloc.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast::<c_void>()))) };
    result
}

fn sid_from_string(text: &str) -> Result<Sid, String> {
    let text = HSTRING::from(text);
    let mut sid = PSID::default();
    // SAFETY: `text` ends in a null; Windows allocates `sid`, and LocalFree
    // below frees it.
    unsafe { ConvertStringSidToSidW(PCWSTR(text.as_ptr()), &raw mut sid) }
        .map_err(|e| e.message())?;
    let copy = Sid::copy(sid);
    // SAFETY: ConvertStringSidToSidW allocated it with LocalAlloc.
    let _ = unsafe { LocalFree(Some(HLOCAL(sid.0))) };
    copy
}

/// Closes the handle on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: an open handle that only this drop closes.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}
