//! Event access: what lets an unelevated Latch start its ETW session.
//! See SPEC.md, "Event access".
//!
//! Two grants, each one UAC prompt:
//! - **Narrow** (the default): `EventAccessControl` gives the user's SID
//!   rights on Latch's own session GUID and on the Kernel-Process provider,
//!   nothing else. Windows checks them when the session starts, so it works
//!   at once.
//! - **Group**: membership of Performance Log Users (S-1-5-32-559), offered
//!   only if Windows still refuses the session after the narrow grant. It
//!   takes effect at the next sign-in.
//!
//! Latch starts itself elevated with one of the helper flags and the
//! unelevated user's own SID; that process makes the change and exits
//! ([`run_elevated`]). The elevated process may run as a different
//! administrator (an "over the shoulder" prompt), which is why the SID is
//! passed rather than looked up there.

use std::ffi::c_void;
use std::process::ExitCode;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_MEMBER_IN_ALIAS, ERROR_MEMBER_NOT_IN_ALIAS, HANDLE, HLOCAL,
    LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, MAX_PREFERRED_LENGTH, NERR_Success, NetApiBufferFree,
    NetLocalGroupAddMembers, NetLocalGroupDelMembers, NetLocalGroupGetMembers,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_WMIGUID_OBJECT,
    SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACE_HEADER, ACL, ACL_REVISION, ACL_SIZE_INFORMATION, AclSizeInformation, AddAce,
    CheckTokenMembership, CreateWellKnownSid, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    GetAclInformation, GetLengthSid, GetSecurityDescriptorDacl, GetTokenInformation, InitializeAcl,
    IsValidSid, LookupAccountSidW, PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE, TOKEN_QUERY,
    TOKEN_USER, TokenUser, WinBuiltinPerfLoggingUsersSid,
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
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

use crate::core::state::AccessStep;
use crate::win::events::{PROVIDER, SESSION_GUID};

/// The elevated helper's flags: `latch.exe <flag> <SID>`.
pub const GRANT_FLAG: &str = "--grant-event-access";
pub const GROUP_FLAG: &str = "--grant-event-access-group";
pub const REMOVE_FLAG: &str = "--remove-event-access";
pub const HELPER_FLAGS: [&str; 3] = [GRANT_FLAG, GROUP_FLAG, REMOVE_FLAG];

/// Latch's own key: the one-time ask marker and the narrow grant marker.
const LATCH_KEY: &str = r"Software\Latch";
const ASKED: &str = "EventAccessAsked";
const NARROW: &str = "EventAccessNarrow";

/// Where Windows keeps explicit ETW security, one value per GUID.
const WMI_SECURITY_KEY: &str = r"SYSTEM\CurrentControlSet\Control\WMI\Security";

/// Rights the narrow grant gives on Latch's session GUID: start it, read
/// it in real time, and query it (the lost-event counters).
const SESSION_RIGHTS: u32 = TRACELOG_CREATE_REALTIME | TRACELOG_ACCESS_REALTIME | WMIGUID_QUERY;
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
/// The narrow grant would have replaced Windows' default rules; undone.
const EXIT_ROLLED_BACK: u8 = 4;
/// Removal could not take everything out; the rest was removed.
const EXIT_PARTIAL: u8 = 5;

/// What the current sign-in has from the group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// This sign-in's token is in Performance Log Users (or is elevated).
    Ready,
    /// The account is in the group, but this sign-in started before it was
    /// added. Takes effect at the next sign-in.
    NextSignIn,
    /// Not in the group. The narrow grant may still be in place.
    Missing,
}

/// Where the current sign-in stands with the group. Errors count as
/// [`Access::Missing`].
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
    let in_account = match (current_user_sid(), group_members(&group)) {
        (Ok(user), Ok(members)) => members.iter().any(|m| sid_eq(m, &user)),
        _ => false,
    };
    if in_account {
        Access::NextSignIn
    } else {
        Access::Missing
    }
}

/// Latch made the narrow grant on this PC (recorded after it succeeded).
pub fn narrow_granted() -> bool {
    flag(NARROW)
}

/// Latch has some event access to offer to remove.
pub fn granted_any() -> bool {
    narrow_granted() || check() != Access::Missing
}

/// The one-time ask was already shown.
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
/// prompt is answered and the helper exits: call it off the UI thread.
pub fn run_step(step: AccessStep) -> Outcome {
    let flag = match step {
        AccessStep::Narrow => GRANT_FLAG,
        AccessStep::Group => GROUP_FLAG,
        AccessStep::Remove => REMOVE_FLAG,
    };
    let user = match current_user_sid().and_then(|sid| sid_string(&sid)) {
        Ok(sid) => sid,
        Err(e) => return Outcome::Failed(format!("Latch could not read your account: {e}")),
    };
    let Ok(exe) = std::env::current_exe() else {
        return Outcome::Failed("Latch could not find its own file.".to_owned());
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
            log::info!("event access: admin prompt declined");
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
    // SAFETY: the handle is valid until `process` drops.
    if unsafe { WaitForSingleObject(process.0, HELPER_WAIT_MS) } != WAIT_OBJECT_0 {
        return Outcome::Failed("The admin step did not finish within a minute.".to_owned());
    }
    let mut code = 0u32;
    // SAFETY: the handle is valid and the process has exited.
    if unsafe { GetExitCodeProcess(process.0, &raw mut code) }.is_err() {
        return Outcome::Failed("Windows did not report how the admin step went.".to_owned());
    }
    log::info!("event access: {step:?} exited with {code}");
    let outcome = match u8::try_from(code) {
        Ok(EXIT_OK) => Outcome::Done,
        Ok(EXIT_ROLLED_BACK) => Outcome::Failed(
            "Windows would have dropped its default trace rules, so Latch undid the grant."
                .to_owned(),
        ),
        Ok(EXIT_PARTIAL) => Outcome::Failed(
            "Latch removed what it could, but its rule on the Kernel-Process provider or \
             your Performance Log Users membership is still there."
                .to_owned(),
        ),
        _ => Outcome::Failed(format!("The admin step failed (code {code}).")),
    };
    // Record what Latch did, for the next start and for Remove.
    match (step, &outcome) {
        (AccessStep::Narrow, Outcome::Done) => set_flag(NARROW, true),
        (AccessStep::Remove, Outcome::Done) => set_flag(NARROW, false),
        _ => {}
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
    // Only an account SID: S-1-5-21-… (local or domain) or S-1-12-1-…
    // (Microsoft Entra).
    let Some((flag, Some(sid))) = found else {
        return ExitCode::from(EXIT_BAD_ARGS);
    };
    if !(sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-")) {
        return ExitCode::from(EXIT_BAD_ARGS);
    }
    let Ok(user) = sid_from_string(sid) else {
        return ExitCode::from(EXIT_BAD_ARGS);
    };
    let code = match flag {
        GRANT_FLAG => grant_narrow(&user),
        GROUP_FLAG => {
            if change_group(&user, true).is_ok() {
                EXIT_OK
            } else {
                EXIT_FAILED
            }
        }
        _ => remove_all(&user),
    };
    ExitCode::from(code)
}

/// Add an allow rule for `user` on each GUID, then read it back. The rules
/// that were there before must all still be there: if adding one replaced
/// Windows' defaults, put things back as they were.
fn grant_narrow(user: &Sid) -> u8 {
    for (guid, rights) in [(SESSION_GUID, SESSION_RIGHTS), (PROVIDER, PROVIDER_RIGHTS)] {
        let Ok(before) = query_aces(&guid) else {
            return EXIT_FAILED;
        };
        if before.iter().any(|a| a.grants(user, rights)) {
            continue;
        }
        let had_entry = has_explicit_entry(&guid);
        // SAFETY: valid GUID and SID that outlive the call.
        let status = unsafe {
            EventAccessControl(
                &raw const guid,
                EventSecurityAddDACL.0.cast_unsigned(),
                user.psid(),
                rights,
                true,
            )
        };
        if status != 0 {
            return EXIT_FAILED;
        }
        let kept = query_aces(&guid).is_ok_and(|after| {
            after.iter().any(|a| a.grants(user, rights)) && before.iter().all(|a| after.contains(a))
        });
        if !kept {
            if had_entry {
                let _ = write_aces(&guid, &before);
            } else {
                // SAFETY: a valid GUID; drops the explicit entry, back to
                // Windows' defaults.
                let _ = unsafe { EventAccessRemove(&raw const guid) };
            }
            return EXIT_ROLLED_BACK;
        }
    }
    EXIT_OK
}

/// Remove the narrow grant and the group membership.
fn remove_all(user: &Sid) -> u8 {
    let mut partial = false;
    // Latch's own session GUID: nothing else uses it, so its whole entry goes.
    // SAFETY: a valid GUID.
    let _ = unsafe { EventAccessRemove(&SESSION_GUID) };
    // The provider is Windows': only Latch's rules come off.
    match query_aces(&PROVIDER) {
        Ok(aces) => {
            let kept: Vec<Ace> = aces.iter().filter(|a| !a.is_for(user)).cloned().collect();
            if kept.len() != aces.len() && write_aces(&PROVIDER, &kept).is_err() {
                partial = true;
            }
        }
        Err(_) => partial = true,
    }
    if change_group(user, false).is_err() {
        partial = true;
    }
    if partial { EXIT_PARTIAL } else { EXIT_OK }
}

/// One access control entry, kept whole so a DACL can be rebuilt exactly.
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
    // SAFETY: valid ACL; `info` is the size the class needs.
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
        // SAFETY: index is below the ACL's count.
        unsafe { GetAce(acl, index, &raw mut ace) }.map_err(|e| e.message())?;
        // SAFETY: every ACE starts with a header giving its size.
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        // SAFETY: the ACE is `AceSize` readable bytes.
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

/// Replace `guid`'s DACL with `aces` in one write. The object name format
/// for ETW GUIDs is not documented, so Latch reads the DACL under each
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
        // was sized for all of them.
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
        Err("the DACL did not read back as written".to_owned())
    }
}

fn named_aces(name: &HSTRING) -> Result<Vec<Ace>, String> {
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a valid name; Windows allocates `descriptor`, freed below.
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
        // SAFETY: the DACL points inside `descriptor`, alive until freed.
        unsafe { acl_aces(dacl) }
    };
    // SAFETY: allocated by GetNamedSecurityInfoW with LocalAlloc.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    aces
}

fn has_explicit_entry(guid: &GUID) -> bool {
    let name = format!("{guid:?}").to_lowercase();
    LOCAL_MACHINE
        .open(WMI_SECURITY_KEY)
        .and_then(|key| key.get_type(&name))
        .is_ok()
}

/// Add `user` to Performance Log Users, or take it out.
fn change_group(user: &Sid, add: bool) -> Result<(), String> {
    let group = perf_users_sid()?;
    let name = HSTRING::from(account_name(&group)?);
    let member = LOCALGROUP_MEMBERS_INFO_0 {
        lgrmi0_sid: user.psid(),
    };
    let buf = (&raw const member).cast::<u8>();
    // SAFETY: `member` and the SID it points to outlive the call; level 0
    // takes an array of LOCALGROUP_MEMBERS_INFO_0.
    let status = unsafe {
        if add {
            NetLocalGroupAddMembers(PCWSTR::null(), PCWSTR(name.as_ptr()), 0, buf, 1)
        } else {
            NetLocalGroupDelMembers(PCWSTR::null(), PCWSTR(name.as_ptr()), 0, buf, 1)
        }
    };
    // Already a member, or already not: done.
    if status == NERR_Success
        || status == ERROR_MEMBER_IN_ALIAS.0
        || status == ERROR_MEMBER_NOT_IN_ALIAS.0
    {
        Ok(())
    } else {
        Err(format!("changing Performance Log Users returned {status}"))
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
        let len = unsafe { GetLengthSid(sid) } as usize;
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
    let mut members = Vec::new();
    if status == NERR_Success && !buffer.is_null() {
        // SAFETY: level 0 returns `read` LOCALGROUP_MEMBERS_INFO_0 entries.
        let entries = unsafe {
            std::slice::from_raw_parts(buffer.cast::<LOCALGROUP_MEMBERS_INFO_0>(), read as usize)
        };
        members.extend(entries.iter().filter_map(|e| Sid::copy(e.lgrmi0_sid).ok()));
    }
    if !buffer.is_null() {
        // SAFETY: allocated by NetLocalGroupGetMembers; the SIDs were copied.
        let _ = unsafe { NetApiBufferFree(Some(buffer.cast_const().cast::<c_void>())) };
    }
    if status == NERR_Success {
        Ok(members)
    } else {
        Err(format!("NetLocalGroupGetMembers returned {status}"))
    }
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
