# Latch spec

Latch, a small Rust app for the Windows tray, engages per-game settings when a
game starts and releases them when it ends.

Latch serves one user. Its scope stays small and its finish does not. It
should feel careful and never kitschy: no RGB glow, no noise.

## What it does today

Two dimensions. The running game process decides both:

1. **HDR.** Turn Windows HDR on when a configured game starts, off when it
   ends. First game: Overwatch (`Overwatch.exe`).
2. **SteelSeries Sonar profile.** Switch the Sonar Game channel to a named
   preset when a configured game starts, back to a named default preset when
   it ends.

The design must leave room for more dimensions later (power plan, default
audio device, notifications, refresh rate) without restructuring. Each
dimension implements one trait: `engage(profile)`, `release()`,
`current_state()`. Games map to profiles; profiles name dimension settings.
Adding a dimension means adding one module and one optional config field.

## Behavior

- Detect games by event when Windows allows it, by polling otherwise; see
  "Game detection" below. Match configured executable names, case-insensitive.
  No WMI, no service. Admin rights only for the one-time event access step.
- On game start: engage each configured dimension. On game end: release each
  one back to the desktop defaults in the config.
- If two configured games run at once, the most recently started wins. When it
  ends, fall back to the other if it still runs, else desktop defaults.
- Focus changes do nothing. Only start and end matter. Alt-tabbing to Discord
  must not toggle HDR.
- Repeating an engage or release changes nothing. Verify each one: read state
  back after setting it, log the result. If a dimension fails (GG not running,
  display gone), log it, show it in the tray menu, keep the others working.
  Never crash on a dimension failure.
- Compatibility restart (per game, opt-in in config, default off): some games
  only expose HDR options if they launch with HDR already on. With the option
  on and HDR off, kill the game process on first sight, enable HDR, relaunch
  it from its original path. Guard against loops: at most once per game per 10
  minutes. Overwatch may not need this; leave it off there until a test shows
  otherwise.

## Game detection

Two modes. You pick one in Settings > General > Game detection, and Latch
stores it as `general.detection`:

- **Event-driven, faster** (`"events"`, the default): Latch hears about a
  game the moment it starts and the moment it exits.
- **Polling, slower** (`"polling"`): Latch reads the process list every
  `poll_ms` (1000 to 2000 ms, default 1500), so Latch can notice a start or
  exit up to that late.

Latch has no hybrid mode. In event mode nothing reads the process list on a
timer. When event mode cannot run (no access yet, or Windows refuses the
session), Latch polls instead and says so in Settings, and switches to events
as soon as they work.

### Event-driven

- **Start.** A real-time ETW session, `Latch-Process-Events`, with the
  `Microsoft-Windows-Kernel-Process` provider
  (`{22FB2CD6-0E7B-422B-A0C7-2FAD1FD0E716}`), keyword
  `WINEVENT_KEYWORD_PROCESS` (`0x10`), level 4: event 1 marks a process start,
  event 2 a process stop. Read the payload through TDH by property name
  (`ProcessID`, `CreateTime`, `ImageName`), never by offset, so a new event
  version still parses. The callback keeps only processes whose image file
  name matches a configured exe.
- **Latency.** Real-time sessions hand buffers over once a second by default,
  which would gain nothing over polling. Set `EVENT_TRACE_USE_MS_FLUSH_TIMER`
  (`0x10`, Windows 7+) with `FlushTimer = 100`, so events arrive within about
  100 ms.
- **Exit.** Open each matched game with
  `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION` (or `SYNCHRONIZE` alone if Windows
  refuses that) and wait on all the handles from one thread
  (`WaitForMultipleObjects`, 63 games at most). The handle signals the instant
  the process ends. A game that refuses even `SYNCHRONIZE` (some anti-cheat)
  ends by its process-stop event instead.
- **Resync.** One process-list read, never on a timer, when:
  - the session starts or restarts, which catches games already running
    when Latch starts;
  - the configured exes change, which catches a game you add while it runs;
  - the session reports lost events. Latch reads the session's `EventsLost`
    and `RealTimeBuffersLost` counters every 5 s, which reads a counter and
    scans no processes.
- **Session loss.** If the session ends (another tool stopped it, an ETW
  error), poll until it returns and reconnect after 1, 2, 5, 10, then every 30
  s, then resync. If Windows refuses access on reconnect, stay on polling.
- **Orphans.** ETW sessions outlive the process that started them. On start,
  stop any session that still has Latch's name (after a crash) and start a
  fresh one. Stop the session on every exit, before the release finishes.
- **PID reuse.** Track games by PID and create time. A held handle keeps the
  PID from going to another process; a stop event removes only the entry whose
  create time matches; a resync replaces an entry whose start time differs.
- **Session limit.** Windows allows about 64 sessions. With none free, poll
  and retry every 30 s.
- **Housekeeping.** The runtime still wakes every `poll_ms` to check the
  config file and refresh dimension state. It reads no process list then.
- **Compatibility restart.** The runtime sees a game that an event found
  within 5 s of its start; that sets the "just started" window, in place of
  polling's two intervals.

### Event access (the one-time admin step)

Two sets of rules decide who can use Latch's event session: the rules on the
session's own GUID, and the rules on the Kernel-Process provider. Without a
rule of its own, a GUID uses Windows' defaults, which let administrators,
service accounts and the **Performance Log Users** group (`S-1-5-32-559`)
start a session. Kernel-Process has its own rules, and they name only SYSTEM,
LOCAL SERVICE and administrators. So a member of that group can start a
session, yet `EnableTraceEx2` on Kernel-Process fails with access denied.
Latch runs unelevated, so it needs one admin step.

- **The grant.** `EventAccessControl` (`EventSecurityAddDACL`) adds an allow
  rule for the user's own SID on two GUIDs only:
  - Latch's session GUID (`Wnode.Guid` of `Latch-Process-Events`,
    `{6C1E7A52-3F0D-4B8E-9A61-5D2C8E4FB173}`): `TRACELOG_CREATE_REALTIME`,
    `TRACELOG_GUID_ENABLE`, `TRACELOG_ACCESS_REALTIME`, `WMIGUID_QUERY`
    (start it, read it in real time, read its lost-event counters).
    Microsoft documents `TRACELOG_GUID_ENABLE` for providers only, but
    `StartTrace` fails with access denied without it here.
  - The Kernel-Process provider: `TRACELOG_GUID_ENABLE`.
  Windows checks these when the session starts, so it works at once, with
  no sign-out, in or out of Performance Log Users. Any program the user runs
  could use the same two rules, but nothing more.
- **Guarding Windows' defaults.** An explicit entry replaces the default
  rules for its GUID. So the elevated step reads each GUID's rules before and
  after (`EventAccessQuery`) and requires every earlier rule to remain, plus
  the new one. If not, it puts things back and reports failure. A step that
  fails halfway leaves neither rule behind.
- **If Windows refuses again.** An update to Windows could reset the
  provider's rules. Settings then offers the same step again.
- **The ask.** The first time Latch runs in event mode without access, it
  opens Settings at General, once ever (`HKCU\Software\Latch`,
  `EventAccessAsked`). The note says what the step does and what happens
  without it ("Without it, changes can lag up to 1.5 seconds."). Two buttons:
  **Allow…** and **Keep polling** (sets `detection = "polling"`).
- **How it runs.** Latch starts itself elevated (`ShellExecuteExW`, verb
  `runas`) with `--grant-event-access` or `--remove-event-access`, and the unelevated user's own SID, because the
  elevated process may run as a different administrator. That process makes
  the one change and exits. It accepts only a local, domain or Entra
  SID, never a built-in one such as Everyone. After the grant
  succeeds, Latch records `EventAccessGranted` in `HKCU\Software\Latch`,
  because only an administrator can read the rules themselves.
- **Removing it.** Settings > General > Event access > **Remove…** (one admin
  step) shows only after Latch's own grant. It takes out the user's rules on
  Latch's session GUID and the one rule the grant added on Kernel-Process,
  then switches to `detection = "polling"`. Every other rule stays, and so
  does membership of Performance Log Users, which Latch never touches. A GUID
  whose remaining rules equal Windows' defaults loses its entry
  (`EventAccessRemove`); otherwise Latch writes the rest back unchanged,
  through `SetNamedSecurityInfoW` with `SE_WMIGUID_OBJECT`, only under the
  object name whose rules match `EventAccessQuery`'s. Uninstall offers the
  same step.
- **If you decline, or it fails.** Latch keeps polling; Settings shows why and
  offers the step again. Latch never raises it again by itself.
- Latch shows no other UAC prompts, and shows these only when the user presses
  the button. No service.

## HDR implementation

- Use `DisplayConfigSetDeviceInfo` via the `windows` crate. No vendor APIs,
  no registry hacks, no shelling out to utilities.
- Windows 11 24H2 (build 26100+) split HDR from wide color gamut. On 24H2+,
  use `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE` and read state with
  `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2`
  (`highDynamicRangeSupported`, `highDynamicRangeUserEnabled`). Microsoft
  documents little of this; the pinned values below come from mingw-w64's
  `wingdi.h` and Kodi's `SDK_26100.h` shim. Do not guess them.
  - `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2 = 15`, struct 36
    bytes: header, `Value` (bitfield; bit 4 means HDR support), color
    encoding, bits per color channel.
  - `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE = 16`, struct 24 bytes:
    header plus `Value` (uint32, bit 0 = enableHdr).
  - `DISPLAYCONFIG_DEVICE_INFO_SET_WCG_STATE = 17`. Latch never touches
    WCG; toggling HDR must not change wide color gamut.
  - Validate struct sizes at compile time. A display with WCG but without HDR
    rejects `SET_HDR_STATE` with Win32 error 50 (`ERROR_NOT_SUPPORTED`); treat
    that as "not an HDR display", not a failure.
- On older builds, fall back to `SET_ADVANCED_COLOR_STATE` /
  `GET_ADVANCED_COLOR_INFO`. Branch on OS build number only.
- Find displays through `QueryDisplayConfig`. Config may name a monitor by
  friendly name; by default Latch switches every HDR-capable display. Remember
  each display's prior state and restore that, not a hardcoded off, unless
  config says otherwise.

## Sonar implementation

SteelSeries GG exposes an unofficial local HTTP API. It has no documentation
and can change in any GG update; code defensively and fail soft.

1. Read `%PROGRAMDATA%\SteelSeries\GG\coreProps.json`. It contains
   `ggEncryptedAddress` (e.g. `127.0.0.1:6327`, HTTPS, self-signed cert).
2. `GET https://<ggEncryptedAddress>/subApps` → `subApps.sonar`. Check
   `isEnabled` / `isReady` / `isRunning`; read `metadata.webServerAddress`
   (e.g. `http://127.0.0.1:52xxx`). The port changes on every GG start.
3. On the Sonar server: `GET /configs` lists audio configs (presets) per
   channel. Select one with `PUT /configs/{configId}/select` (no body; the
   reference library below verified it live against GG in August 2026).
   `GET /configs/selected` returns the currently selected config per channel and
   gives a cheap way to verify a switch. Channel ids include `master`, `game`,
   `chatRender`, `media`, `aux`, `chatCapture`. Latch only touches the `game`
   channel.
4. `GET /configs` returns over 1 MB, because every preset embeds its full EQ
   twice. Fetch it only when resolving a preset name to an id, read only the
   header fields (id, name, channel), and never poll it. Verify state through
   `/configs/selected` instead.
5. Resolve the address fresh after any failed call; GG restarts move the
   port. Accept the self-signed cert for the loopback GG address only.
6. Config names presets by their display name. Resolve name → id at engage
   time. If no preset has that name, log and surface it; do not guess.
7. Keep every Sonar route string in one module. GG has begun to move routes to
   a `/v1/` prefix (chatMix moved in a 2026 update and the unprefixed route
   now 404s), so the next route break should take a one-file fix.

Reference implementations to read before writing this module:
`AlperenNyKs/Warden` (does per-game Sonar switching today),
`DataNext27/SteelSeries-NET-API` (route documentation), and the
`steelseries-sonar` Rust crate (volume/mute only, but shows client shape).

## Config

One TOML file, `%APPDATA%\Latch\config.toml`, which Latch creates with a
commented example on first run. Hot-reload on change; a bad edit keeps the
last good config and says so in the tray menu.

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

Latch keeps the last place it saw each game's exe in
`%LOCALAPPDATA%\Latch\game-paths.toml`, apart from the config: it describes
this PC, Latch learns it by itself, and deleting it loses nothing but the
games' icons until they run again. Latch learns a path when a configured game
runs, and when you drop its `.exe` or a shortcut on settings, pick it in the
search or with Browse, or type it with its folder. It forgets a game you remove
in settings.

## Interface

Most use of Latch happens in the tray, so design it with care.

- **Icon:** its own drawing, not a stock glyph. It shows state at a glance:
  idle, engaged (Latch holds a game's profile), attention (a dimension
  failed). Subtle differences, legible at 16px, correct in light and dark
  taskbars.
- **Menu:** current game and profile at the top; per-dimension state lines
  (HDR on/off and which display, Sonar preset name); one-click manual
  overrides (force HDR on/off, re-apply profile, release all); pause/resume
  watching; open config; check for updates; quit. Clean typography and
  spacing. If the platform menu cannot reach the bar, build a small custom
  popup in Windows 11 design language: mica, proper dark mode, real padding.
- **Toasts:** one quiet toast per engage/release naming what changed
  ("Overwatch: HDR on, Sonar: Overwatch"). No sounds. Never steal focus. The
  config can turn toasts off.
- **Settings window:** only if config editing proves painful. If you build it,
  hold the same design bar. Do not build it in v1.
- **Dropdowns:** each has a search field that forgives left-out letters and
  slips, on the same matcher as Add a game (`src/core/search.rs`).
- **Add a game:** one search field with a list of installed games and running
  apps. See "Finding installed games".
- **About:** the version, updates, source, license, config file and log.
- **Autostart:** register in `HKCU\...\Run` on first launch, toggleable from
  the menu. Standard user only. No service, no UAC, ever.

### Finding installed games

Opening Add a game reads what the stores recorded on this PC, in the
background. Nothing goes online, and Latch reads none of it while it sits in
the tray. A store without records, or with a file Latch cannot read, adds no
games and stops nothing else. The log says once per run which records Latch
found missing and why it skipped an entry.

| Store | Install folders | What names the exe |
| --- | --- | --- |
| Steam | `libraryfolders.vdf`, `appmanifest_*.acf` | the launch options in `appcache\appinfo.vdf`, or in `appcache\appinfo\` since November 2026 |
| Battle.net | `Battle.net\Agent\product.db` | a list of its games in `src/core/stores/battle_net.rs` |
| Epic | `com.epicgames.eglv2\installations.jsonl`, or the old launcher's `EpicGamesLauncher\Data\Manifests\*.item` | `launchExecutable` there |
| GOG | the registry | the play tasks in `goggame-*.info`, or the registry |
| Xbox | `.GamingRoot` on each fixed drive | `MicrosoftGame.config` |

A store often names a program that only starts the game. Latch then looks, in
this order, for the exe that keeps running:

1. The game in the settings of Easy Anti-Cheat or BattlEye.
2. Unreal's `*-Shipping.exe`, also when it sits beside the launcher the store
   names.
3. The store's own exe, unless its name says launcher or another exe in the
   folder fits better: a name closer to the title, or a larger file.
4. The game's folder, five levels deep, without crash handlers, installers,
   anti-cheat and tools. Order: a name like the game's, then 64-bit, then size.

When one exe remains, picking the game adds it. When several could run the game,
the row says so ("bg3.exe or 2 others") and picking it asks which file runs it,
best guess first, with Browse as the way out. An exe that runs right now from
the game's folder becomes the best guess.

## Self-update and releases

- GitHub Actions builds on every merge to `main`: `cargo build --release` for
  `x86_64-pc-windows-msvc`, then publishes a GitHub Release with the unsigned
  `latch.exe`. The version comes from `Cargo.toml`; the release workflow or a
  person bumps it, and the workflow tags it.
- Personal use does not need a signature. SmartScreen may warn on the first
  run of a new build. Expect no other friction.
- The app checks GitHub Releases once a day (and on demand from the menu).
  If a newer version exists, download the exe, verify it runs
  (`latch.exe --version`), swap it in place of the running binary, restart.
  Keep the previous binary until the new one has started successfully once;
  roll back automatically if it fails to start.
- The public repo lets the update check run without a token. Respect GitHub
  API rate limits: once a day stays well inside them. Send a proper
  User-Agent.
- Dependabot watches Cargo dependencies weekly. Maintenance needs only a merge
  of a green Dependabot PR: that builds and releases, and the app updates
  itself within a day. CI must run `cargo test`, `cargo clippy -D warnings`,
  and `cargo fmt --check` on every PR so green means mergeable.

## Install and portable use

One exe serves both ways of running Latch; CI builds nothing else.

- **First start offers setup.** When no config and no data folder exist yet
  and no `latch.portable` sits beside the exe, Latch opens its own setup
  window before the tray: Install (recommended) or Run without installing.
  `latch.exe --setup` opens it on purpose, for a portable copy.
- **Install** copies the exe to `%LOCALAPPDATA%\Programs\Latch` (or a folder
  the user picks, with `Latch` inside it), adds a Start menu shortcut, a
  desktop shortcut on request, an entry in Settings > Apps > Installed apps
  under `HKCU`, and the Start with Windows choice, then starts the installed
  copy, which opens settings. No admin rights. The installed copy refreshes
  its Installed apps version on each start, since updates swap the exe.
- **A newer exe upgrades the installed copy.** Opening one by hand, from any
  folder and whether or not Latch runs, shows one page: Upgrade or Cancel.
  Upgrade closes the running Latch, replaces the installed exe in the folder it
  already uses, and keeps the config, the shortcuts and the Start with Windows
  choice. The new exe decides, by comparing its version with `DisplayVersion`
  in the Uninstall entry, so upgrading from an older version works too. The
  same or an older version, and a copy with `latch.portable` beside it, never
  offer this. `--setup` shows the full setup instead, with the installed copy's
  folder and choices filled in.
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
  Keep the dependency set small. No async runtime unless something needs it;
  threads and channels suffice.
- [Task](https://taskfile.dev) runs everything: `task up` installs the
  toolchain, crates and site tools and builds (safe to repeat); `task style`
  checks rustfmt, clippy and the site; `task style:fix` fixes what it can;
  `task test`, `task build`, `task run`, `task smoke`, `task site:serve`. CI
  runs the same tasks. `task smoke` runs the built exe on a real desktop.
- Single binary, no installer. Logs to `%LOCALAPPDATA%\Latch\latch.log`, with
  a new file at 1 MB. Log every engage, release, failure, and update.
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
4. Edit config while Latch runs: new mappings apply without restart. Break the
   config: last good config stays active, menu says so.
5. Merge a Dependabot PR: release publishes, and within a day the running
   app has updated itself and restarted cleanly.
6. The tray icon and menu look finished, in light and dark mode, at 100% and
   150% scaling. Screenshots in the README prove it.
7. With event access, HDR turns on within about a tenth of a second of
   Overwatch starting and restores the moment it exits. Without it, Latch
   polls and Settings says why.

## Out of scope for v1

Settings GUI, resolution/refresh-rate switching, default audio device
switching, launching or killing programs (beyond compatibility restart),
per-focus profiles, non-Windows platforms, code signing.
