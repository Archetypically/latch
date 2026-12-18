# Latch — spec

Latch is a small Windows tray app, written in Rust, that engages per-game
settings when a game starts and releases them when it ends.

It is bespoke software for one user. Scope stays small. Finish quality does
not. It should feel delightful, well designed, and elevated, without feeling
kitschy. No gaming-RGB energy. Quiet, precise, mechanical. A latch engages;
a latch releases.

## What it does today

Two dimensions, both driven by which game process is running:

1. **HDR.** Turn Windows HDR on when a configured game starts, off when it
   ends. First game: Overwatch (`Overwatch.exe`).
2. **SteelSeries Sonar profile.** Switch the Sonar Game channel to a named
   preset when a configured game starts, back to a named default preset when
   it ends.

The design must leave room for more dimensions later (power plan, default
audio device, notifications, refresh rate) without restructuring. A dimension
is a trait: `engage(profile)`, `release()`, `current_state()`. Games map to
profiles; profiles name dimension settings. Adding a dimension means adding
one module and one optional config field.

## Behavior

- Poll the process list every 1–2 seconds (`sysinfo` crate is fine). Match
  configured executable names, case-insensitive. No WMI, no ETW, no service,
  no admin rights.
- On game start: engage each configured dimension. On game end: release each
  one back to the desktop defaults named in config.
- If two configured games run at once, the most recently started wins. When
  it ends, fall back to the other if still running, else desktop defaults.
- Focus changes do nothing. Only start and end matter. Alt-tabbing to Discord
  must not toggle HDR.
- Every engage/release is idempotent and verified: read state back after
  setting it, log the result. If a dimension fails (GG not running, display
  gone), log it, show it in the tray menu, keep the others working. Never
  crash on a dimension failure.
- Compatibility restart (per game, opt-in in config, default off): some games
  only expose HDR options if HDR was already on before launch. When enabled
  and HDR was off, kill the game process on first sight, enable HDR, relaunch
  it from its original path. Guard against loops: at most once per game per
  10 minutes. Overwatch may not need this; leave it off there until proven.

## HDR implementation

- Use `DisplayConfigSetDeviceInfo` via the `windows` crate. No vendor APIs,
  no registry hacks, no shelling out to utilities.
- Windows 11 24H2 (build 26100+) split HDR from wide color gamut. On 24H2+,
  use `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE` and read state with
  `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2`
  (`highDynamicRangeSupported`, `highDynamicRangeUserEnabled`). These are
  largely undocumented; the pinned values below come from mingw-w64's
  `wingdi.h` and Kodi's `SDK_26100.h` shim. Do not guess them.
  - `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2 = 15`, struct
    36 bytes: header, `Value` (bitfield; HDR support is bit 4), color
    encoding, bits per color channel.
  - `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE = 16`, struct 24 bytes:
    header plus `Value` (uint32, bit 0 = enableHdr).
  - `DISPLAYCONFIG_DEVICE_INFO_SET_WCG_STATE = 17`. Latch never touches
    WCG; toggling HDR must not change wide color gamut.
  - Validate struct sizes at compile time. A display that is WCG-capable
    but not HDR-capable rejects `SET_HDR_STATE` with Win32 error 50
    (`ERROR_NOT_SUPPORTED`); treat that as "not an HDR display", not a
    failure.
- On older builds, fall back to `SET_ADVANCED_COLOR_STATE` /
  `GET_ADVANCED_COLOR_INFO`. Branch on OS build number only.
- Find displays through `QueryDisplayConfig`. Config may name a monitor by
  friendly name; default is every HDR-capable display. Remember each
  display's prior state and restore that, not a hardcoded off, unless config
  says otherwise.

## Sonar implementation

SteelSeries GG exposes an unofficial local HTTP API. It is undocumented and
can change in any GG update; code defensively and fail soft.

1. Read `%PROGRAMDATA%\SteelSeries\GG\coreProps.json`. It contains
   `ggEncryptedAddress` (e.g. `127.0.0.1:6327`, HTTPS, self-signed cert).
2. `GET https://<ggEncryptedAddress>/subApps` → `subApps.sonar`. Check
   `isEnabled` / `isReady` / `isRunning`; read `metadata.webServerAddress`
   (e.g. `http://127.0.0.1:52xxx`). The port changes on every GG start.
3. On the Sonar server: `GET /configs` lists audio configs (presets) per
   channel. Select one with `PUT /configs/{configId}/select` (no body;
   verified live against GG in August 2026 by the reference library
   below). `GET /configs/selected` returns the currently selected config
   per channel and is the cheap read for verifying a switch. Channel ids
   include `master`, `game`, `chatRender`, `media`, `aux`, `chatCapture`.
   Latch only touches the `game` channel.
4. `GET /configs` is a large payload (over 1 MB; every preset embeds its
   full EQ twice). Fetch it only when resolving a preset name to an id,
   read only the header fields (id, name, channel), and never poll it.
   Verify state through `/configs/selected` instead.
5. Resolve the address fresh after any failed call; GG restarts move the
   port. Accept the self-signed cert for the loopback GG address only.
6. Config names presets by their display name. Resolve name → id at engage
   time. If the name is missing, log and surface it; do not guess.
7. Keep every Sonar route string in one module. GG is migrating routes to
   a `/v1/` prefix (chatMix already moved in a 2026 update and the
   unprefixed route now 404s), so the next route break should be a
   one-file fix.

Reference implementations to read before writing this module:
`AlperenNyKs/Warden` (does per-game Sonar switching today),
`DataNext27/SteelSeries-NET-API` (route documentation), and the
`steelseries-sonar` Rust crate (volume/mute only, but shows client shape).

## Config

One TOML file, `%APPDATA%\Latch\config.toml`, created with a commented
example on first run. Hot-reload on change; a bad edit keeps the last good
config and says so in the tray menu.

```toml
[desktop]
hdr = false
sonar_preset = "Flat"          # preset name to restore

[[game]]
exe = "Overwatch.exe"
hdr = true
sonar_preset = "Overwatch"
# monitor = "AW3225QF"         # optional; default: all HDR-capable
# compatibility_restart = false
```

## Interface

The tray is the interface. Design it like it matters, because it is the
whole product surface.

- **Icon:** drawn for Latch, not a stock glyph. It shows state at a glance:
  idle, engaged (a game profile is active), attention (a dimension failed).
  Subtle differences, legible at 16px, correct in light and dark taskbars.
- **Menu:** current game and profile at the top; per-dimension state lines
  (HDR on/off and which display, Sonar preset name); one-click manual
  overrides (force HDR on/off, re-apply profile, release all); pause/resume
  watching; open config; check for updates; quit. Clean typography and
  spacing. If the platform menu cannot reach the bar, build a small custom
  popup in Windows 11 design language: mica, proper dark mode, real padding.
- **Toasts:** one quiet toast per engage/release naming what changed
  ("Overwatch — HDR on, Sonar: Overwatch"). No sounds. Never steal focus.
  Toasts can be turned off in config.
- **Settings window:** only if config editing proves painful. If built, same
  design bar. Do not build it in v1.
- **Autostart:** register in `HKCU\...\Run` on first launch, toggleable from
  the menu. Standard user only. No service, no UAC, ever.

## Self-update and releases

- GitHub Actions builds on every merge to `main`: `cargo build --release`
  for `x86_64-pc-windows-msvc`, then publishes a GitHub Release with the
  unsigned `latch.exe` attached. Version from `Cargo.toml`, bumped by the
  release workflow or by hand; the workflow tags it.
- Unsigned is acceptable; personal use. SmartScreen may warn on first run of
  a new build. That is the only expected friction.
- The app checks GitHub Releases once a day (and on demand from the menu).
  If a newer version exists, download the exe, verify it runs
  (`latch.exe --version`), swap it in place of the running binary, restart.
  Keep the previous binary until the new one has started successfully once;
  roll back automatically if it fails to start.
- The repo is public, so the update check needs no token. Respect GitHub API
  rate limits: once a day is well inside them. Send a proper User-Agent.
- Dependabot watches Cargo dependencies weekly. Merging a green Dependabot PR
  is the whole maintenance loop: merge → build → release → app updates
  itself within a day. CI must run `cargo test`, `cargo clippy -D warnings`,
  and `cargo fmt --check` on every PR so green means mergeable.

## Engineering bar

- Rust, stable toolchain, edition 2021 or later. `windows` crate for Win32.
  Small dependency set; every dependency earns its place. No async runtime
  unless something truly needs it; threads and channels are enough.
- Single binary, no installer. Logs to `%LOCALAPPDATA%\Latch\latch.log`,
  rotated at 1 MB. Log every engage, release, failure, and update.
- Tests: config parsing and validation, game/profile resolution, the
  two-games-running fallback, version comparison for updates. Hardware
  dimensions sit behind traits with fakes in tests.
- `--help` prints usage and exits with no side effects. `--version` prints
  the version. Both work without a tray or config present.

## Acceptance criteria

1. Launch Overwatch: HDR turns on, Sonar Game preset switches, one toast
   names both. Quit Overwatch: both restore to desktop defaults.
2. Alt-tab, minimize, and focus changes cause no toggles.
3. Kill GG mid-game: Latch logs it, tray shows attention state, HDR keeps
   working. Restart GG: next engage resolves the new port and works.
4. Edit config while running: new mappings apply without restart. Break the
   config: last good config stays active, menu says so.
5. Merge a Dependabot PR: release publishes, and within a day the running
   app has updated itself and restarted cleanly.
6. The tray icon and menu look designed, in light and dark mode, at 100% and
   150% scaling. Screenshots in the README prove it.

## Out of scope for v1

Settings GUI, resolution/refresh-rate switching, default audio device
switching, launching or killing programs (beyond compatibility restart),
per-focus profiles, non-Windows platforms, code signing.
