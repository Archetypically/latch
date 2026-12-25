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

- Detect games by event when allowed, by polling otherwise; see "Game
  detection" below. Match configured executable names, case-insensitive. No
  WMI, no service. Admin rights only for the one-time event access step.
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

## Game detection

Two modes, picked in Settings > General > Game detection, stored as
`general.detection`:

- **Event-driven, faster** (`"events"`, the default): Latch hears about a
  game the moment it starts and the moment it exits.
- **Polling, slower** (`"polling"`): Latch reads the process list every
  `poll_ms` (1000–2000 ms, default 1500), so a start or exit can be noticed
  up to that late.

There is no hybrid. In event mode nothing reads the process list on a timer.
When event mode cannot run (no access yet, or Windows refuses the session),
Latch polls instead and says so in Settings, and switches to events as soon
as they work.

### Event-driven

- **Start.** A real-time ETW session, `Latch-Process-Events`, with the
  `Microsoft-Windows-Kernel-Process` provider
  (`{22FB2CD6-0E7B-422B-A0C7-2FAD1FD0E716}`), keyword
  `WINEVENT_KEYWORD_PROCESS` (`0x10`), level 4: event 1 is a process start,
  event 2 a process stop. Read the payload through TDH by property name
  (`ProcessID`, `CreateTime`, `ImageName`), never by offset, so a new event
  version still parses. The callback keeps only processes whose image file
  name is a configured exe.
- **Latency.** Real-time sessions hand buffers over once a second by default,
  which would be no better than polling. Set `EVENT_TRACE_USE_MS_FLUSH_TIMER`
  (`0x10`, Windows 7+) with `FlushTimer = 100`, so events arrive within about
  100 ms.
- **Exit.** Open each matched game with
  `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION` (or `SYNCHRONIZE` alone
  if that is refused) and wait on all the handles from one thread
  (`WaitForMultipleObjects`, 63 games at most). The handle signals the
  instant the process ends. A game that refuses even `SYNCHRONIZE` (some
  anti-cheat) ends by its process-stop event instead.
- **Resync.** One process-list read, never on a timer, when:
  - the session starts or restarts, which catches games already running
    when Latch starts;
  - the configured exes change, which catches a game added while it runs;
  - the session reports lost events. Latch reads the session's `EventsLost`
    and `RealTimeBuffersLost` counters every 5 s; that is a counter read, not
    a process scan.
- **Session loss.** If the session ends (another tool stopped it, an ETW
  error), poll until it is back and reconnect after 1, 2, 5, 10, then every
  30 s, then resync. If Windows refuses access on reconnect, stay on polling.
- **Orphans.** ETW sessions outlive the process that started them. On start,
  stop a session left with Latch's name (a crash) and start a fresh one.
  Stop the session on every exit, before the release finishes.
- **PID reuse.** Track games by PID and create time. A held handle keeps the
  PID from being reused; a stop event removes only the entry whose create
  time matches; a resync replaces an entry whose start time differs.
- **Session limit.** Windows allows about 64 sessions. If none is free, poll
  and retry every 30 s.
- **Housekeeping.** The runtime still wakes every `poll_ms` to check the
  config file and refresh dimension state. It reads no process list then.
- **Compatibility restart.** A game seen by event is at most 5 s old when the
  runtime sees it; that is the "just started" window, in place of polling's
  two intervals.

### Event access (the one-time admin step)

Windows lets only elevated administrators, members of the built-in
**Performance Log Users** group (`S-1-5-32-559`), service accounts, and
accounts granted rights through `EventAccessControl` start an ETW session
and enable a provider. Latch runs unelevated, so it needs one admin step.

- **The narrow grant (first choice).** `EventAccessControl`
  (`EventSecurityAddDACL`) adds an allow rule for the user's own SID on two
  GUIDs only:
  - Latch's session GUID (`Wnode.Guid` of `Latch-Process-Events`,
    `{6C1E7A52-3F0D-4B8E-9A61-5D2C8E4FB173}`): `TRACELOG_CREATE_REALTIME`,
    `TRACELOG_ACCESS_REALTIME`, `WMIGUID_QUERY` (start it, read it in real
    time, read its lost-event counters).
  - The Kernel-Process provider: `TRACELOG_GUID_ENABLE`.
  Windows checks these when the session starts, so it works at once, with
  no sign-out. Any program the user runs could use the same two rights, but
  nothing more.
- **Guarding Windows' defaults.** A GUID with no explicit entry uses
  Windows' default rules, and an explicit entry replaces them. So the
  elevated step reads each GUID's rules before and after (`EventAccessQuery`)
  and requires every earlier rule to still be there plus the new one. If not,
  it puts things back (`EventAccessRemove` when there was no entry before,
  else the earlier rules written back) and reports failure.
- **The group (fallback).** If the session is still refused after the narrow
  grant, Settings says which call Windows refused (`StartTrace`,
  `EnableTraceEx2` or `OpenTrace`) and offers the group instead: one more
  admin step, `NetLocalGroupAddMembers` on the group found by its well-known
  SID (names are localized). A sign-in's token gets its groups at sign-in,
  so it works from the next sign-in; until then Latch polls and Settings
  says "Sign out of Windows and back in to switch." The note says that
  membership also lets other apps the user runs read Windows performance
  traces.
- **The ask.** The first time Latch runs in event mode without access, it
  opens Settings at General, once ever (`HKCU\Software\Latch`,
  `EventAccessAsked`). The note says what the step is for and what happens
  without it ("Without it, Latch checks for games every 1.5 seconds, so HDR
  and Sonar can lag slightly behind a game starting or quitting."). Two
  buttons: **Allow…** and **Keep polling** (sets `detection = "polling"`).
- **How it runs.** Latch starts itself elevated (`ShellExecuteExW`, verb
  `runas`) with `--grant-event-access`, `--grant-event-access-group` or
  `--remove-event-access`, and the unelevated user's own SID, because the
  elevated process may run as a different administrator. That process makes
  the one change and exits. It accepts only an account SID. After a narrow
  grant succeeds, Latch records `EventAccessNarrow` in `HKCU\Software\Latch`.
- **Removing it.** Settings > General > Event access > **Remove…** (one admin
  step): drop Latch's session GUID entry (`EventAccessRemove`; nothing else
  uses that GUID), take only the user's rules off the Kernel-Process
  provider (the rest of its rules are written back unchanged, through
  `SetNamedSecurityInfoW` with `SE_WMIGUID_OBJECT`, only under the object
  name whose rules match `EventAccessQuery`'s), leave Performance Log Users,
  then switch to `detection = "polling"`. Latch is a single exe with no
  installer, so this is the uninstall step too.
- **Declined or failed.** Latch keeps polling; Settings shows why and offers
  the step again. Latch never asks again unprompted.
- These are the only UAC prompts Latch shows, and only when the user presses
  the button. No service.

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
[general]
detection = "events"           # or "polling"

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

Latch keeps where each game's exe was last seen in
`%LOCALAPPDATA%\Latch\game-paths.toml`, apart from the config: it is about this
PC, Latch learns it by itself, and deleting it loses nothing but the games'
icons until they run again. It learns a path when a configured game runs, when
its `.exe` or a shortcut is dropped on settings or picked with Browse, when it
is picked from "Running now", and when it is typed with its folder. It forgets
a game removed in settings.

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

## Install and portable use

One exe serves both ways of running Latch; nothing else is built.

- **First start offers setup.** When no config and no data folder exist yet
  and no `latch.portable` sits beside the exe, Latch opens its own setup
  window before the tray: Install (recommended) or Run without installing.
  `latch.exe --setup` opens it on purpose, for a portable copy.
- **Install** copies the exe to `%LOCALAPPDATA%\Programs\Latch` (or a folder
  the user picks, with `Latch` inside it), adds a Start menu shortcut, a
  desktop shortcut if asked, an entry in Settings > Apps > Installed apps
  under `HKCU`, and the Start with Windows choice, then starts the installed
  copy, which opens settings. No admin rights. The installed copy refreshes
  its Installed apps version on each start, since updates swap the exe.
- **Run without installing** writes `latch.portable` beside the exe and
  starts Latch there. Releases also ship `latch-portable.zip`: the same exe
  with the marker, which never offers setup.
- **Uninstall** (`latch.exe --uninstall`, which Installed apps runs) asks the
  running Latch to quit, so it releases a game's settings first, optionally
  removes event access (one admin prompt) and the settings and log, removes
  the shortcuts, the Start with Windows entry and the files setup added, and
  deletes the exe after its window closes.
- **Starting Latch again** while it runs (from Start, a shortcut, or the
  exe) opens settings in the running copy.

## Engineering bar

- Rust, stable toolchain, edition 2021 or later. `windows` crate for Win32.
  Small dependency set; every dependency earns its place. No async runtime
  unless something truly needs it; threads and channels are enough.
- [Task](https://taskfile.dev) is the entry point: `task up` installs the
  toolchain, crates and site tools and builds (idempotent); `task style`
  checks rustfmt, clippy and the site; `task style:fix` fixes what it can;
  `task test`, `task build`, `task run`, `task smoke`, `task site:serve`. CI
  runs the same tasks. `task smoke` runs the built exe on a real desktop.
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
7. With event access, HDR turns on within about a tenth of a second of
   Overwatch starting and restores the moment it exits. Without it, Latch
   polls and Settings says why.

## Out of scope for v1

Settings GUI, resolution/refresh-rate switching, default audio device
switching, launching or killing programs (beyond compatibility restart),
per-focus profiles, non-Windows platforms, code signing.
