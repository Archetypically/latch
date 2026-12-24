//! Windows HDR through `DisplayConfigSetDeviceInfo`. See SPEC.md, HDR implementation.
//!
//! Two layers:
//!
//! 1. [`ffi`]: a small safe wrapper over the display-config API. It lists the
//!    active targets, names them, and reads or writes one target's HDR state.
//!    It picks the 24H2 (build 26100+) device-info types or the older
//!    advanced-color ones by OS build number, once.
//! 2. [`Hdr`]: the [`Dimension`] on top. It selects displays for a profile,
//!    remembers their prior state on the first engage, sets and verifies, and
//!    restores on release.
//!
//! Everything here is unverified on real hardware: it was written and
//! type-checked on Linux.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::thread;
use std::time::Duration;

use crate::core::dimension::{Dimension, DimensionError, DimensionKind, DimensionState, Profile};

/// A display as the settings window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    /// Monitor friendly name, the value `monitor = "..."` matches.
    pub name: String,
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
}

/// Every active display.
pub fn list_displays() -> Result<Vec<DisplayInfo>, DimensionError> {
    Ok(ffi::targets()?
        .into_iter()
        .map(|t| DisplayInfo {
            name: t.name,
            hdr_supported: t.hdr_supported,
            hdr_enabled: t.hdr_enabled,
        })
        .collect())
}

/// How long to wait before the one retry when a read-back disagrees. Some
/// drivers switch HDR asynchronously after `DisplayConfigSetDeviceInfo`
/// returns.
const VERIFY_RETRY_DELAY: Duration = Duration::from_millis(250);

/// The value reported when no connected display can do HDR.
const NO_HDR_DISPLAY: &str = "No HDR display";

/// What a display looked like before the first engage, to restore on release.
#[derive(Debug, Clone)]
struct Remembered {
    /// For logs only; the map key is the [`ffi::TargetKey`].
    name: String,
    hdr_enabled: bool,
}

/// The HDR dimension.
#[derive(Debug, Default)]
pub struct Hdr {
    /// `Some` while a game engage is in effect: each engaged display's state
    /// from before the first engage. Cleared by release.
    prior: Option<HashMap<ffi::TargetKey, Remembered>>,
}

impl Hdr {
    pub fn new() -> Self {
        Self::default()
    }

    fn engaged(&self) -> bool {
        self.prior.is_some()
    }

    /// Remember the current state of `selected` displays not yet remembered.
    /// The first engage after a release starts the map; a later engage (a
    /// second game, perhaps naming another monitor) only adds to it, so the
    /// state from before the first game is kept.
    fn remember(&mut self, selected: &[&ffi::Target]) {
        let prior = self.prior.get_or_insert_with(HashMap::new);
        for target in selected {
            prior.entry(target.key.clone()).or_insert_with(|| {
                log::debug!(
                    "HDR: remembering {} as {}",
                    target.name,
                    on_off(target.hdr_enabled)
                );
                Remembered {
                    name: target.name.clone(),
                    hdr_enabled: target.hdr_enabled,
                }
            });
        }
    }
}

impl Dimension for Hdr {
    fn kind(&self) -> DimensionKind {
        DimensionKind::Hdr
    }

    fn engage(&mut self, profile: &Profile) -> Result<DimensionState, DimensionError> {
        let targets = ffi::targets()?;
        if !targets.iter().any(|t| t.hdr_supported) {
            log::debug!("HDR: no HDR-capable display, nothing to engage");
            return Ok(DimensionState::new(NO_HDR_DISPLAY));
        }
        let selected = select(&targets, profile.monitor.as_deref())?;
        self.remember(&selected);

        let failures: Vec<DimensionError> = match profile.hdr {
            Some(want) => selected
                .iter()
                .filter_map(|target| set_verified(target, want).err())
                .collect(),
            None => Vec::new(),
        };
        let engaged = self.engaged();
        finish(failures, || {
            Ok(summarize(&reread(&selected)?).engaged(engaged))
        })
    }

    fn holds_engage(&self) -> bool {
        self.engaged()
    }

    fn release(&mut self, desktop: &Profile) -> Result<DimensionState, DimensionError> {
        // Latch only undoes what it did: with nothing engaged, leave every
        // display as the user has it, whatever the desktop profile says.
        let Some(prior) = self.prior.as_ref() else {
            return self.current_state();
        };
        let targets = ffi::targets()?;
        if !targets.iter().any(|t| t.hdr_supported) {
            log::debug!("HDR: no HDR-capable display, nothing to release");
            self.prior = None;
            return Ok(DimensionState::new(NO_HDR_DISPLAY));
        }
        for (key, remembered) in prior {
            if !targets.iter().any(|t| t.key == *key) {
                log::debug!(
                    "HDR: {} is no longer connected; not restoring it",
                    remembered.name
                );
            }
        }

        // Each display to touch, with the state it should end in.
        let plan: Vec<(&ffi::Target, bool)> = match desktop.hdr {
            Some(want) => present(&targets, prior).map(|(t, _)| (t, want)).collect(),
            None => present(&targets, prior)
                .map(|(t, r)| (t, r.hdr_enabled))
                .collect(),
        };

        let failures: Vec<DimensionError> = plan
            .iter()
            .filter_map(|&(target, want)| set_verified(target, want).err())
            .collect();
        let touched: Vec<&ffi::Target> = plan.iter().map(|&(t, _)| t).collect();
        let state = finish(failures, || {
            if touched.is_empty() {
                Ok(state_of_capable(&targets))
            } else {
                Ok(summarize(&reread(&touched)?))
            }
        })?;
        // Forgotten only once restored, so a failed release can be retried.
        self.prior = None;
        Ok(state)
    }

    fn current_state(&mut self) -> Result<DimensionState, DimensionError> {
        let targets = ffi::targets()?;
        // While engaged, report the engaged displays; otherwise every
        // HDR-capable one.
        let engaged: Vec<&ffi::Target> = match &self.prior {
            Some(prior) => present(&targets, prior).map(|(t, _)| t).collect(),
            None => Vec::new(),
        };
        let state = if engaged.is_empty() {
            state_of_capable(&targets)
        } else {
            summarize(&engaged)
        };
        Ok(state.engaged(self.engaged()))
    }

    fn needs_relaunch(&mut self, profile: &Profile) -> bool {
        if profile.hdr != Some(true) {
            return false;
        }
        let Ok(targets) = ffi::targets() else {
            return false;
        };
        select(&targets, profile.monitor.as_deref())
            .is_ok_and(|selected| selected.iter().any(|t| !t.hdr_enabled))
    }
}

/// The displays a profile targets. `None` is every HDR-capable display
/// (possibly none). A name matches case-insensitively; two identical monitors
/// share a name and are both selected.
fn select<'a>(
    targets: &'a [ffi::Target],
    monitor: Option<&str>,
) -> Result<Vec<&'a ffi::Target>, DimensionError> {
    let Some(wanted) = monitor else {
        return Ok(targets.iter().filter(|t| t.hdr_supported).collect());
    };
    let wanted = wanted.trim();
    let named: Vec<&ffi::Target> = targets
        .iter()
        .filter(|t| names_match(&t.name, wanted))
        .collect();
    if named.is_empty() {
        return Err(DimensionError::new(format!(
            "No connected display is named \"{wanted}\"."
        )));
    }
    let capable: Vec<&ffi::Target> = named.into_iter().filter(|t| t.hdr_supported).collect();
    if capable.is_empty() {
        return Err(DimensionError::new(format!(
            "The display \"{wanted}\" does not support HDR."
        )));
    }
    Ok(capable)
}

fn names_match(name: &str, wanted: &str) -> bool {
    name.trim().to_lowercase() == wanted.to_lowercase()
}

/// Remembered displays that are still connected, paired with what was
/// remembered.
fn present<'a>(
    targets: &'a [ffi::Target],
    prior: &'a HashMap<ffi::TargetKey, Remembered>,
) -> impl Iterator<Item = (&'a ffi::Target, &'a Remembered)> {
    targets
        .iter()
        .filter_map(move |t| prior.get(&t.key).map(|r| (t, r)))
}

/// Set one display's HDR and verify it took. Idempotent: a display already in
/// `want` is left alone. A display that rejects the set as unsupported is
/// skipped, not failed.
fn set_verified(target: &ffi::Target, want: bool) -> Result<(), DimensionError> {
    if target.hdr_enabled == want {
        log::debug!("HDR: {} is already {}", target.name, on_off(want));
        return Ok(());
    }
    if write(target, want)? == ffi::WriteOutcome::NotSupported {
        return Ok(());
    }
    if read_enabled(target)? == want {
        log::debug!("HDR: {} switched {}", target.name, on_off(want));
        return Ok(());
    }
    // The switch may still be in flight: wait and look again; if it still
    // disagrees, ask once more and give it one more wait.
    log::debug!(
        "HDR: {} did not read back {} yet; retrying",
        target.name,
        on_off(want)
    );
    thread::sleep(VERIFY_RETRY_DELAY);
    if read_enabled(target)? != want {
        if write(target, want)? == ffi::WriteOutcome::NotSupported {
            return Ok(());
        }
        thread::sleep(VERIFY_RETRY_DELAY);
        if read_enabled(target)? != want {
            log::warn!("HDR: {} did not switch {}", target.name, on_off(want));
            return Err(DimensionError::new(format!(
                "HDR did not turn {} for \"{}\".",
                on_off(want).to_lowercase(),
                target.name
            )));
        }
    }
    log::debug!("HDR: {} switched {} on retry", target.name, on_off(want));
    Ok(())
}

fn write(target: &ffi::Target, want: bool) -> Result<ffi::WriteOutcome, DimensionError> {
    let outcome = ffi::set_hdr(target.id, want).map_err(|code| {
        log::warn!(
            "HDR: setting {} {} failed with Win32 error {code}",
            target.name,
            on_off(want)
        );
        DimensionError::new(format!(
            "Windows refused to turn HDR {} for \"{}\" (error {code}).",
            on_off(want).to_lowercase(),
            target.name
        ))
    })?;
    if outcome == ffi::WriteOutcome::NotSupported {
        log::debug!(
            "HDR: {} rejected the switch as unsupported; skipping it",
            target.name
        );
    }
    Ok(outcome)
}

fn read_enabled(target: &ffi::Target) -> Result<bool, DimensionError> {
    ffi::read_color(target.id)
        .map(|c| c.hdr_enabled)
        .map_err(|code| ffi::read_error(&target.name, code))
}

/// Fresh copies of `targets` with their HDR state read again.
fn reread(targets: &[&ffi::Target]) -> Result<Vec<ffi::Target>, DimensionError> {
    targets
        .iter()
        .map(|&t| {
            let color = ffi::read_color(t.id).map_err(|code| ffi::read_error(&t.name, code))?;
            Ok(ffi::Target {
                hdr_supported: color.hdr_supported,
                hdr_enabled: color.hdr_enabled,
                ..t.clone()
            })
        })
        .collect()
}

/// Every per-display failure joined into one error, or the success state.
fn finish(
    failures: Vec<DimensionError>,
    ok: impl FnOnce() -> Result<DimensionState, DimensionError>,
) -> Result<DimensionState, DimensionError> {
    if failures.is_empty() {
        return ok();
    }
    let message = failures
        .into_iter()
        .map(|e| e.message)
        .collect::<Vec<_>>()
        .join(" ");
    Err(DimensionError::new(message))
}

fn state_of_capable(targets: &[ffi::Target]) -> DimensionState {
    let capable: Vec<&ffi::Target> = targets.iter().filter(|t| t.hdr_supported).collect();
    summarize(&capable)
}

/// "On" / "Off" / "Mixed" / "No HDR display", with the display name or count.
fn summarize<T: Borrow<ffi::Target>>(targets: &[T]) -> DimensionState {
    let Some(first) = targets.first() else {
        return DimensionState::new(NO_HDR_DISPLAY);
    };
    let first_on = first.borrow().hdr_enabled;
    let value = if targets.iter().all(|t| t.borrow().hdr_enabled == first_on) {
        on_off(first_on)
    } else {
        "Mixed"
    };
    let detail = match targets {
        [only] => only.borrow().name.clone(),
        many => format!("{} displays", many.len()),
    };
    DimensionState::new(value).with_detail(detail)
}

const fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

/// The safe wrapper over the display-config API.
mod ffi {
    use std::mem::size_of;
    use std::sync::OnceLock;

    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_DEVICE_INFO_TYPE,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
        QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows::Win32::Foundation::{
        ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_SUPPORTED, ERROR_SUCCESS, LUID, WIN32_ERROR,
    };
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

    use crate::core::dimension::DimensionError;

    // ---- Device-info types and packets -----------------------------------
    //
    // Windows 11 24H2 (build 26100) split HDR from wide color gamut. The new
    // types are not in the windows crate. Values and layouts are pinned from
    // mingw-w64 `mingw-w64-headers/include/wingdi.h` (master, read
    // 2026-12-18: the `_DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2` and
    // `_DISPLAYCONFIG_SET_HDR_STATE` typedefs and the
    // `DISPLAYCONFIG_DEVICE_INFO_TYPE` enum), as SPEC.md pins them from
    // there and from Kodi's `SDK_26100.h` shim:
    //
    //   DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2 = 15
    //   DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE             = 16
    //   DISPLAYCONFIG_DEVICE_INFO_SET_WCG_STATE             = 17  (never used)
    //
    //   GET_ADVANCED_COLOR_INFO_2 { header; union { bitfield; UINT32 value };
    //     DISPLAYCONFIG_COLOR_ENCODING colorEncoding; UINT32 bitsPerColorChannel;
    //     DISPLAYCONFIG_ADVANCED_COLOR_MODE activeColorMode; }      // 36 bytes
    //   bitfield, LSB first: advancedColorSupported:1, advancedColorActive:1,
    //     reserved1:1, advancedColorLimitedByPolicy:1,
    //     highDynamicRangeSupported:1 (bit 4),
    //     highDynamicRangeUserEnabled:1 (bit 5),
    //     wideColorSupported:1, wideColorUserEnabled:1, reserved:24
    //
    //   SET_HDR_STATE { header; union { enableHdr:1, reserved:31; UINT32 value } }
    //                                                                // 24 bytes
    //
    // MSVC allocates UINT32 bitfields from the least significant bit, so
    // "bit N" is `1 << N` of the union's `value` word.

    const GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE =
        DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
    const SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);

    /// First build with the split HDR/WCG device-info types (24H2).
    const FIRST_SPLIT_HDR_BUILD: u32 = 26100;

    const INFO2_HDR_SUPPORTED: u32 = 1 << 4;
    const INFO2_HDR_USER_ENABLED: u32 = 1 << 5;
    const SET_HDR_ENABLE: u32 = 1 << 0;

    // Pre-24H2 layout (in the windows crate; mirrored here as a plain `value`
    // word), from `_DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO` in the Windows SDK
    // `wingdi.h` (same in mingw-w64's): advancedColorSupported:1,
    // advancedColorEnabled:1, wideColorEnforced:1,
    // advancedColorForceDisabled:1, reserved:28; and
    // SET_ADVANCED_COLOR_STATE { enableAdvancedColor:1, reserved:31 }.
    //
    // Before 24H2, Auto Color Management on an SDR display also reports
    // advanced color as supported and enabled, with wideColorEnforced set.
    // That is wide color gamut, not HDR, and SPEC says Latch must not change
    // WCG, so a display with wideColorEnforced set counts as neither
    // HDR-capable nor HDR-on.
    const INFO_ADVANCED_COLOR_SUPPORTED: u32 = 1 << 0;
    const INFO_ADVANCED_COLOR_ENABLED: u32 = 1 << 1;
    const INFO_WIDE_COLOR_ENFORCED: u32 = 1 << 2;
    const SET_ADVANCED_COLOR_ENABLE: u32 = 1 << 0;

    #[repr(C)]
    #[derive(Default)]
    struct AdvancedColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        value: u32,
        _color_encoding: i32,
        _bits_per_color_channel: u32,
        _active_color_mode: i32,
    }
    const _: () = assert!(size_of::<AdvancedColorInfo2>() == 36);

    #[repr(C)]
    #[derive(Default)]
    struct SetHdrState {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        value: u32,
    }
    const _: () = assert!(size_of::<SetHdrState>() == 24);

    #[repr(C)]
    #[derive(Default)]
    struct AdvancedColorInfo {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        value: u32,
        _color_encoding: i32,
        _bits_per_color_channel: u32,
    }
    const _: () = assert!(size_of::<AdvancedColorInfo>() == 32);
    const _: () = assert!(
        size_of::<AdvancedColorInfo>() == size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>()
    );

    #[repr(C)]
    #[derive(Default)]
    struct SetAdvancedColorState {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        value: u32,
    }
    const _: () = assert!(size_of::<SetAdvancedColorState>() == 24);
    const _: () = assert!(
        size_of::<SetAdvancedColorState>() == size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>()
    );

    const _: () = assert!(size_of::<DISPLAYCONFIG_DEVICE_INFO_HEADER>() == 20);

    /// A device-info packet for `DisplayConfig{Get,Set}DeviceInfo`.
    ///
    /// # Safety
    ///
    /// Implementors must be `#[repr(C)]`, begin with a
    /// `DISPLAYCONFIG_DEVICE_INFO_HEADER`, and have exactly the size and
    /// layout Windows uses for `KIND`: Windows reads or writes `header.size`
    /// bytes through the header pointer.
    unsafe trait Packet: Default {
        const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE;
        fn header_mut(&mut self) -> &mut DISPLAYCONFIG_DEVICE_INFO_HEADER;
    }

    // SAFETY: repr(C), header first, 36 bytes as pinned above for type 15.
    unsafe impl Packet for AdvancedColorInfo2 {
        const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = GET_ADVANCED_COLOR_INFO_2;
        fn header_mut(&mut self) -> &mut DISPLAYCONFIG_DEVICE_INFO_HEADER {
            &mut self.header
        }
    }
    // SAFETY: repr(C), header first, 24 bytes as pinned above for type 16.
    unsafe impl Packet for SetHdrState {
        const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = SET_HDR_STATE;
        fn header_mut(&mut self) -> &mut DISPLAYCONFIG_DEVICE_INFO_HEADER {
            &mut self.header
        }
    }
    // SAFETY: repr(C), header first, same size as the windows crate's
    // DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO (asserted above).
    unsafe impl Packet for AdvancedColorInfo {
        const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE =
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
        fn header_mut(&mut self) -> &mut DISPLAYCONFIG_DEVICE_INFO_HEADER {
            &mut self.header
        }
    }
    // SAFETY: repr(C), header first, same size as the windows crate's
    // DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE (asserted above).
    unsafe impl Packet for SetAdvancedColorState {
        const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE =
            DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
        fn header_mut(&mut self) -> &mut DISPLAYCONFIG_DEVICE_INFO_HEADER {
            &mut self.header
        }
    }
    // SAFETY: the windows crate's own repr(C) definition for type 2.
    unsafe impl Packet for DISPLAYCONFIG_TARGET_DEVICE_NAME {
        const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        fn header_mut(&mut self) -> &mut DISPLAYCONFIG_DEVICE_INFO_HEADER {
            &mut self.header
        }
    }

    /// `size_of::<T>()` as a Win32 `u32` size field.
    #[allow(clippy::cast_possible_truncation)] // guarded by the assert on the line above the cast
    const fn size_u32<T>() -> u32 {
        assert!(size_of::<T>() <= u32::MAX as usize);
        size_of::<T>() as u32
    }

    /// A zeroed packet of type `P` addressed to `target`.
    fn packet<P: Packet>(target: TargetId) -> P {
        let mut packet = P::default();
        *packet.header_mut() = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: P::KIND,
            size: size_u32::<P>(),
            adapterId: target.luid(),
            id: target.id,
        };
        packet
    }

    /// `DisplayConfigGetDeviceInfo`; `Err` is the Win32 error code.
    fn get<P: Packet>(target: TargetId) -> Result<P, u32> {
        let mut packet = packet::<P>(target);
        // SAFETY: `P: Packet` guarantees a repr(C) struct that starts with a
        // header whose type and size match its layout; the pointer is valid
        // and exclusive for the duration of the call.
        let code = unsafe { DisplayConfigGetDeviceInfo(packet.header_mut()) };
        if code == 0 {
            Ok(packet)
        } else {
            Err(code.cast_unsigned())
        }
    }

    /// `DisplayConfigSetDeviceInfo`; `Err` is the Win32 error code.
    fn set<P: Packet>(mut packet: P) -> Result<(), u32> {
        // SAFETY: as in `get`; Windows only reads through the pointer.
        let code = unsafe { DisplayConfigSetDeviceInfo(&raw const *packet.header_mut()) };
        if code == 0 {
            Ok(())
        } else {
            Err(code.cast_unsigned())
        }
    }

    // ---- OS build ----------------------------------------------------------

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Api {
        /// 24H2+: `GET_ADVANCED_COLOR_INFO_2` / `SET_HDR_STATE`.
        SplitHdr,
        /// Older: `GET_ADVANCED_COLOR_INFO` / `SET_ADVANCED_COLOR_STATE`.
        AdvancedColor,
    }

    fn api() -> Api {
        static API: OnceLock<Api> = OnceLock::new();
        *API.get_or_init(|| {
            let api = match os_build() {
                Some(build) if build >= FIRST_SPLIT_HDR_BUILD => Api::SplitHdr,
                Some(_) => Api::AdvancedColor,
                None => {
                    log::warn!("HDR: could not read the Windows build; using the pre-24H2 API");
                    Api::AdvancedColor
                }
            };
            log::debug!("HDR: using the {api:?} API");
            api
        })
    }

    /// The real build number. `RtlGetVersion` ignores the compatibility shims
    /// that make `GetVersionEx` lie to unmanifested apps.
    fn os_build() -> Option<u32> {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_u32::<OSVERSIONINFOW>(),
            ..Default::default()
        };
        // SAFETY: `info` is a valid, writable OSVERSIONINFOW with its size
        // field set, as RtlGetVersion requires.
        let status = unsafe { RtlGetVersion(&raw mut info) };
        status.is_ok().then(|| {
            log::debug!(
                "HDR: Windows {}.{} build {}",
                info.dwMajorVersion,
                info.dwMinorVersion,
                info.dwBuildNumber
            );
            info.dwBuildNumber
        })
    }

    // ---- Targets -----------------------------------------------------------

    /// One display target: adapter LUID plus target id. Stable while the
    /// display stays on the same adapter output.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub(super) struct TargetId {
        adapter_low: u32,
        adapter_high: i32,
        id: u32,
    }

    impl TargetId {
        fn luid(self) -> LUID {
            LUID {
                LowPart: self.adapter_low,
                HighPart: self.adapter_high,
            }
        }
    }

    /// What identifies a display across a driver reset or GPU change, for
    /// remembering its prior state: the monitor's device path, which a TDR
    /// does not change (the adapter LUID does). Falls back to the
    /// [`TargetId`] when Windows gives no path.
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    pub(super) enum TargetKey {
        DevicePath(String),
        Id(TargetId),
    }

    /// An active display and its HDR state as read just now.
    #[derive(Debug, Clone)]
    pub(super) struct Target {
        /// For calls; valid until the topology changes.
        pub(super) id: TargetId,
        /// For remembering across topology changes.
        pub(super) key: TargetKey,
        pub(super) name: String,
        pub(super) hdr_supported: bool,
        pub(super) hdr_enabled: bool,
    }

    #[derive(Debug, Clone, Copy)]
    pub(super) struct ColorState {
        pub(super) hdr_supported: bool,
        pub(super) hdr_enabled: bool,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum WriteOutcome {
        Done,
        /// Error 50: WCG-capable but not HDR-capable. Not a failure.
        NotSupported,
    }

    pub(super) fn read_error(name: &str, code: u32) -> DimensionError {
        log::warn!("HDR: reading {name} failed with Win32 error {code}");
        DimensionError::new(format!(
            "Windows could not read the HDR state of \"{name}\" (error {code})."
        ))
    }

    /// Every active display with its name and HDR state. A display whose
    /// color state cannot be read (virtual and indirect displays, or one
    /// mid mode change) is listed as not HDR-capable rather than failing the
    /// whole list.
    pub(super) fn targets() -> Result<Vec<Target>, DimensionError> {
        Ok(active_target_ids()?
            .into_iter()
            .enumerate()
            .map(|(index, id)| {
                let names = device_names(id);
                let name = names
                    .friendly
                    .unwrap_or_else(|| format!("Display {}", index + 1));
                let key = names.path.map_or(TargetKey::Id(id), TargetKey::DevicePath);
                let color = read_color(id).unwrap_or_else(|code| {
                    log::warn!(
                        "HDR: reading {name} failed with Win32 error {code}; treating it as not HDR-capable"
                    );
                    ColorState {
                        hdr_supported: false,
                        hdr_enabled: false,
                    }
                });
                Target {
                    id,
                    key,
                    name,
                    hdr_supported: color.hdr_supported,
                    hdr_enabled: color.hdr_enabled,
                }
            })
            .collect())
    }

    /// Distinct targets of the active paths, in path order.
    fn active_target_ids() -> Result<Vec<TargetId>, DimensionError> {
        let paths = query_active_paths().map_err(|code| {
            log::warn!("HDR: QueryDisplayConfig failed with Win32 error {code}");
            DimensionError::new(format!(
                "Windows could not list the connected displays (error {code})."
            ))
        })?;
        let mut ids: Vec<TargetId> = Vec::with_capacity(paths.len());
        for path in &paths {
            let target = &path.targetInfo;
            let id = TargetId {
                adapter_low: target.adapterId.LowPart,
                adapter_high: target.adapterId.HighPart,
                id: target.id,
            };
            // Guard against one target appearing on more than one path.
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// `QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)`, retrying if the topology
    /// grows between sizing and querying.
    fn query_active_paths() -> Result<Vec<DISPLAYCONFIG_PATH_INFO>, u32> {
        const ATTEMPTS: usize = 3;
        for _ in 0..ATTEMPTS {
            let (mut path_count, mut mode_count) = (0u32, 0u32);
            // SAFETY: both out-pointers point at live, writable u32s.
            let sized = unsafe {
                GetDisplayConfigBufferSizes(
                    QDC_ONLY_ACTIVE_PATHS,
                    &raw mut path_count,
                    &raw mut mode_count,
                )
            };
            check(sized)?;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            // SAFETY: the arrays hold exactly the element counts passed in;
            // Windows writes at most that many and updates the counts. The
            // topology id must be null with QDC_ONLY_ACTIVE_PATHS.
            let queried = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &raw mut path_count,
                    paths.as_mut_ptr(),
                    &raw mut mode_count,
                    modes.as_mut_ptr(),
                    None,
                )
            };
            if queried == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            check(queried)?;
            paths.truncate(path_count as usize);
            return Ok(paths);
        }
        Err(ERROR_INSUFFICIENT_BUFFER.0)
    }

    fn check(code: WIN32_ERROR) -> Result<(), u32> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(code.0)
        }
    }

    /// A target's names from `GET_TARGET_NAME`; each `None` when Windows
    /// has none.
    struct DeviceNames {
        /// Usually from EDID; missing on some built-in panels.
        friendly: Option<String>,
        /// `monitorDevicePath`.
        path: Option<String>,
    }

    fn device_names(target: TargetId) -> DeviceNames {
        let Ok(info) = get::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(target)
            .inspect_err(|code| log::debug!("HDR: GET_TARGET_NAME failed with error {code}"))
        else {
            return DeviceNames {
                friendly: None,
                path: None,
            };
        };
        DeviceNames {
            friendly: wide_str(&info.monitorFriendlyDeviceName),
            path: wide_str(&info.monitorDevicePath),
        }
    }

    /// A NUL-terminated UTF-16 buffer as a trimmed string, `None` if empty.
    fn wide_str(raw: &[u16]) -> Option<String> {
        let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
        let text = String::from_utf16_lossy(&raw[..len]);
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// One target's HDR support and state.
    pub(super) fn read_color(target: TargetId) -> Result<ColorState, u32> {
        Ok(match api() {
            Api::SplitHdr => {
                let info = get::<AdvancedColorInfo2>(target)?;
                ColorState {
                    hdr_supported: info.value & INFO2_HDR_SUPPORTED != 0,
                    hdr_enabled: info.value & INFO2_HDR_USER_ENABLED != 0,
                }
            }
            Api::AdvancedColor => {
                let info = get::<AdvancedColorInfo>(target)?;
                let wcg = info.value & INFO_WIDE_COLOR_ENFORCED != 0;
                ColorState {
                    hdr_supported: !wcg && info.value & INFO_ADVANCED_COLOR_SUPPORTED != 0,
                    hdr_enabled: !wcg && info.value & INFO_ADVANCED_COLOR_ENABLED != 0,
                }
            }
        })
    }

    /// Turn one target's HDR on or off. Never touches WCG (type 17).
    pub(super) fn set_hdr(target: TargetId, on: bool) -> Result<WriteOutcome, u32> {
        let result = match api() {
            Api::SplitHdr => {
                let mut packet = packet::<SetHdrState>(target);
                packet.value = if on { SET_HDR_ENABLE } else { 0 };
                set(packet)
            }
            Api::AdvancedColor => {
                let mut packet = packet::<SetAdvancedColorState>(target);
                packet.value = if on { SET_ADVANCED_COLOR_ENABLE } else { 0 };
                set(packet)
            }
        };
        match result {
            Ok(()) => Ok(WriteOutcome::Done),
            Err(code) if code == ERROR_NOT_SUPPORTED.0 => Ok(WriteOutcome::NotSupported),
            Err(code) => Err(code),
        }
    }
}
