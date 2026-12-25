# Decisions for review

Each entry: what I chose, why in one line, and what I'd change if you disagree.
Built overnight Thursday, December 17th into Friday, December 18th, 2026.

## Git and build

- **Branch.** All work is on `develop`, pushed after each milestone. Pushing
  to `develop` worked; nothing went to `main`. If you disagree: nothing to
  change.
- **Syncing with the new spec.** Your other agent moved `main` to `98d2d24`
  (pinned Sonar route and 24H2 HDR constants) after `develop` was cut.
  `develop` had no commits yet, so I fast-forwarded it to `98d2d24`: no
  merge commit, no rebase. If you disagree: nothing to change.
- **Toolchain pinned to Rust 1.100.1** (`rust-toolchain.toml`). gpui 0.3's
  macros use `str::trim_prefix`, which 1.97 rejects. If you disagree: there
  is no older toolchain that builds gpui 0.3.
- **How I checked Windows code on Linux.** `cargo clippy --target
  x86_64-pc-windows-msvc -- -D warnings` type-checks and lints everything
  without linking. I did not set up cargo-xwin: it downloads the MSVC CRT and
  Windows SDK under Microsoft's license, which I did not accept on your
  behalf, and a release gpui build needs `fxc.exe` shaders that only exist on
  Windows anyway. The real `cargo build --release` runs in GitHub Actions on
  `windows-latest` (see CI below). If you disagree: run `cargo xwin` locally
  after accepting the license, with `GPUI_SHADERS_DIR` set.
- **Clippy pedantic** is on, on top of `-D warnings`, with four noisy lints
  allowed in `Cargo.toml`. It caught real things during the build. If you
  disagree: delete the `[lints.clippy]` pedantic line.

## Overrides of SPEC.md (your instructions win)

- **Settings window built** with gpui, although SPEC.md says no GUI in v1.
- **No tests** while iterating, although SPEC.md lists required tests. CI
  still runs `cargo test` so the pipeline is ready when tests land.
- **Website in `site/`**, which SPEC.md does not mention.

- **CI checks out with plain git.** This repository is SHA-256, and
  `actions/checkout` cannot fetch SHA-256 repositories yet
  (actions/checkout#1843), so the first CI runs failed at checkout. Both
  workflows now `git init --object-format=sha256` and fetch the commit
  themselves. If you disagree: go back to `actions/checkout` once that issue
  is fixed.

## Architecture

- **Tray on its own thread.** The tray icon and its native menu run on a
  dedicated thread with a hidden window and its own message loop (the
  rustyfiles pattern). gpui owns the main thread. They talk through a
  channel, so neither loop ever waits on the other. Left-click opens a gpui
  flyout; right-click opens the native menu. If you disagree: a gpui-only
  tray is not possible in gpui 0.3.
- **gpui quits only when told.** gpui 0.3 quits when its last window closes;
  Latch sets `QuitMode::Explicit`, so closing settings or the flyout leaves it
  running. Every quit path (menu, flyout, sign-out, `on_app_quit`) goes through
  one `Releaser` that stops the runtime, releases HDR and Sonar, and removes
  the tray icon, exactly once.
- **Runtime thread.** One thread polls processes every `poll_ms` (clamped to
  1 to 2 s) and owns the dimensions, so a slow GG never stalls the UI. The UI
  only sends `Command`s and receives `Snapshot`s.
- **Toasts through gpui.** `show_system_notification` with the app id
  `Archetypically.Latch`; no extra crate. If you disagree: the `winrt-toast`
  route gives buttons in toasts, at the cost of a dependency.
- **TLS via SChannel.** `ureq` with `native-tls`, because the rustls default
  pulls `aws-lc-sys`, which needs a C toolchain for the Windows target. If you
  disagree: rustls with the `ring` provider.
- **Desktop value `None` restores.** An unset `[desktop] hdr` or
  `sonar_preset` puts back what was there before the game started.
- **Release only undoes what Latch did.** A dimension that Latch never
  engaged is left alone on release, quit and Release all, even if `[desktop]`
  names a value. So an HDR-only game never resets a Sonar preset you picked by
  hand. If you disagree: apply `[desktop]` values once at startup too.
- **A game that does not set a dimension releases it.** If game A set HDR and
  game B (now the winner) does not, HDR goes back to the desktop state.
- **A failed engage is retried every 2 minutes** while its game runs (say GG
  started after the game). The attention icon stays until it succeeds. The 2
  minutes keep the 1 MB Sonar preset list from being fetched every poll.
- **Pause releases.** Pausing releases the active game's profile instead of
  freezing it. If you disagree: freeze instead (one branch in `runtime.rs`).
- **Compatibility restart** only kills a game that started within two polls
  of being seen, and at most once per game per 10 minutes, then relaunches it
  with its original arguments after a 45 s grace. A game that was already
  running when you added it to the config is never killed.

## HDR

- **24H2 split API on build 26100+, legacy advanced color below.** Constants
  and sizes are SPEC's, checked against mingw-w64 `wingdi.h`, with
  compile-time size asserts.
- **Legacy path skips displays with `wideColorEnforced`.** Before 24H2 the
  advanced-color bits are also set for SDR displays using Auto Color
  Management, and SPEC forbids touching WCG. Cost: an HDR monitor running SDR
  with ACM on shows as not HDR-capable on 22H2/23H2. If you disagree: count
  it, and accept that Latch may toggle ACM.
- **Displays are remembered by monitor device path**, falling back to adapter
  LUID plus target id. A driver reset changes the LUID, not the path.
- **Read-back retry.** After a switch, Latch reads back; if it disagrees it
  waits 250 ms, sets again, reads again, then reports which display did not
  switch.
- **Two identical monitors** share a name, so `monitor = "X"` engages both. If
  you disagree: first match only.
- **A display whose state can't be read** is treated as not HDR-capable and
  logged, so one odd virtual display can't break HDR for the rest.
- **Release keeps the remembered state until the restore succeeds**, so a
  failed release can be retried.

## Sonar

- **All routes in one `routes` module** (SPEC, for the `/v1/` move). A 404
  reads "GG's Sonar API has changed; Latch needs an update."
- **Loopback only.** GG's self-signed certificate is accepted only for a bare
  `127.x`, `[::1]` or `localhost` host with a port; anything else, including
  userinfo tricks like `[::1]@host`, is refused.
- **`/configs` is fetched when resolving a name** (engage, a named desktop
  preset) and once per unknown selected id, never on the poll. Timeouts are 2
  s connect and 5 s total.
- **Any failed call drops the cached address**, resolves once and retries
  once (SPEC point 5).
- **Missing preset is an error, never a guess:** `Sonar has no Game preset
  named "X".` Exact match first, then case-insensitive.

## Tray and icon

- **The mark:** replaced on December 21st by the Corner mark; see "The
  Corner mark" below. (It was a keeper bracket and a sliding bolt.) Hinted
  to whole pixels at 16, 20, 24 and 32 px; the site and the settings window
  use the same geometry.
- **Numeric icon id, not a GUID**, because a GUID ties the icon to the exe
  path, which self-update keeps but a moved exe would not. If Windows loses
  the icon's taskbar position across restarts, switch to a GUID.
- **Straight alpha** in the icon bitmap. If you see dark fringes, premultiply.
- **Dark menus** use undocumented uxtheme ordinals 135, 104 and 136, looked up
  by ordinal and harmless if missing.
- **Hidden tool window, not message-only**, because message-only windows
  miss the TaskbarCreated and theme broadcasts.
- `latch.ico` is in `assets/`, rendered by a throwaway script that mirrors
  `small_app_svg` for 16 to 32 px and the master above that; there is no
  script for it in the repo yet.

## Settings window and flyout

- **App-drawn titlebar** so Mica covers the whole window, with gpui's caption
  areas. Mica only on build 22621+, opaque fill below. If you disagree: the
  native titlebar.
- **Changes apply instantly**, no Save button. Text fields save on Enter,
  blur, page change and window close. Writes keep the file's comments.
- **A 16% input border token** that DESIGN.md does not have, so inputs stay
  visible against Mica. Flyout padding is 16, not 24.
- **An exe typed without an extension gets `.exe`.** If you disagree: reject
  it.
- **Remove asks for a second click** within 4 seconds.
- **When GG isn't reachable**, the preset picker becomes a text box with the
  reason in secondary text, so you can still type a name.
- **Reduced motion** is read when a window opens, not live.
- **Flyout height is estimated** before the first paint, then fitted, so a
  small jump can remain when error text wraps.
- **Clicking the tray icon while the flyout is open closes it**: if focus is
  lost with the cursor over the icon, the next toggle within 2 s is swallowed.

## Self-update and autostart

- **Handshake.** The new exe writes a `launched-<version>` marker before it
  waits for the single-instance mutex; the old one quits when it sees it. An
  updated process waits up to 3 minutes for the mutex.
- **Rollback** if the new exe exits or never writes its marker within 30 s.
  If it dies after the marker, rollback waits for the next launch (usually
  the next logon). A failed version is remembered and never retried; a later
  release still installs.
- **Updates wait for idle.** A scheduled or manual install is deferred while a
  game is engaged and retried every 10 minutes, so HDR never flips mid-game.
  The tray menu reads "Update X waits for the game to close".
- **Release workflow versions itself.** A merge to `main` releases Cargo.toml's
  version if untagged; otherwise the highest `vX.Y.Z` tag plus one patch. The
  bump lives only in the runner; nothing is committed to `main`. So a
  Dependabot merge publishes. If you disagree: require a hand bump and fail
  the release instead.
- **Autostart** registers once on first launch (`HKCU\Software\Latch
  FirstRunDone`); turning it off sticks. A stale Run entry is updated only if
  it points at a file named `latch.exe`.

## Website (`site/`)

- **Locked to DESIGN.md**, Hallmark stamp in `styles.css`. The hero is a
  simulated tray flyout with a switch that "starts Overwatch" and drops the
  block into the mark, labelled as a simulation; it works without scripts and under reduced
  motion.
- **No tracking, strict CSP, no third-party requests.** `wrangler.toml`
  mirrors smolcast (`pages_build_output_dir = "public"`). Not deployed.
- **Focus rings are 2 px**, not DESIGN.md's 1 px, for visibility.
- **Download links to `releases/latest`**, not straight to `latch.exe`.
- **`og.png` uses Inter Display** because Segoe isn't available on Linux.

## Skills pass (Friday morning, December 18th)

You asked whether the first pass used your four skills. Honest answer, per
skill, then what the second pass changed. Full per-folder ledgers, including
every skill judged not applicable and why: `docs/skills-ledger-app.md` and
`docs/skills-ledger-site.md`.

| Skill | First pass | Second pass |
| --- | --- | --- |
| Hallmark | **Site only.** Its Floor and sloplint ran; the finish review was skipped. Not applied to the app. | Site: Floor and gates re-run (0 FAIL, 0 WARN), hero and finish reviews done. App: its craft, states, microinteractions and dark-mode references used as checklists. |
| unslop | **Loosely.** DESIGN.md points to it and briefs said to use it; no word-by-word audit was recorded. | Every user-facing string in the app, tray, toasts, errors and site audited and fixed. |
| Jakub Krehel | **Loosely.** Briefs named it; no audit was recorded and some skills (state-machine, break, viewport-audit) were not read. | All 17 folders read and applied to both app and site. |
| Emil Kowalski | **No.** The brief pointed at his README and cheatsheets, not `skills/*`, so the skills themselves were never read. | All 23 folders read and applied to both, with a dedicated motion pass on the app. |

### What each changed

- **Emil, app:** the flyout now arrives from the taskbar edge (160 ms
  ease-out, content fade plus 6 px travel). Switches slide on a critically
  damped spring, only when you toggle them, and can be reversed mid-slide.
  The bolt throw is interruptible: a release mid-throw turns around from where
  the bolt is instead of jumping. Dropdowns fade and drop 4 px when opened by
  pointer, instantly from the keyboard. Nothing animates on hover, on close or
  on a config reload. Rejected as decoration: a sliding segmented indicator,
  crossfades on value changes, row staggers.
- **Emil, site:** reduced motion now removes only movement and keeps the
  fades. No controls appear late or shift on load. One press scale (0.96)
  everywhere.
- **Jakub, app:** pressed state on switches; a focused field no longer dims its
  ring on hover; selected segments no longer go bold, which shifted their
  neighbours; "Add game" is never greyed out and explains itself when empty;
  Escape takes back a pending Remove; one word per action across tray and
  flyout.
- **Jakub, site:** 44 px targets on touch, hover styles only with a mouse,
  high-contrast mode support for the switch, a width-stable copy button that
  is announced to screen readers, narrow-screen fixes for the table and the
  hero flyout.
- **unslop:** toasts read "Overwatch engaged" / "Overwatch released"; errors
  stop naming their source twice; config errors are now one line with the
  reason ("line 3: expected a boolean") instead of a TOML dump or a bare line
  number; tooltip "Click for details."; no parentheses in menu labels.
- **Hallmark:** drove the site's finish fixes and the app's state inventory.

### Web rules translated to gpui

`prefers-reduced-motion` → Windows "Animation effects" via gpui's
reduce-motion flag. `:focus-visible` → gpui focus rings on a transparent
border so nothing shifts. Hit areas → minimum control bounds (32 to 40 px
rows, a 46 × 26 switch). CSS transitions → `with_spring` for the switch and
change-counter-keyed `with_animation` for one-shot entrances. `aria-disabled`
→ a disabled control drops its tab stop and dims. Layout shift → fixed sizes,
relative offsets for every animation.

### What gpui could not express

- **Press scale** (`scale(0.97)`): gpui cannot transform a div; pressed fills
  stand in.
- **Window-level motion:** gpui cannot animate a window or its Mica backdrop,
  so the flyout's panel appears at once and only its content travels. Needs a
  feel check on Windows.
- **Fades under reduced motion:** gpui's flag skips the whole animation, so
  reduced motion also drops the 120 to 160 ms fades that Emil would keep.

### Rules not followed, for your call

- **Release vs throw: decided (Evan, Friday, December 18th).** Release is now
  150 ms against the 180 ms throw, per Emil's "exits faster". DESIGN.md,
  `theme.rs` and `tokens.css` match.
- **Flyout 160 ms and switch spring (about 150 ms): accepted (Evan).**
  DESIGN.md now names both instead of capping everything at 120 ms.
- **Field and quiet-button borders stay about 1.6:1 for now (Evan).** Jakub
  asks for 3:1; Evan will judge on his own screen. To raise: lift the 16%
  border token in `theme.rs`.
- **The filled button's keyboard focus is weak** (border colour change only).
  A proper outer ring needs a shadow ring I could not check renders.
- **Keyboard-opened flyout also animates**, because the tray reports clicks
  and keys as one event. If you disagree: pass a keyboard flag from the tray.
- **Site: section links hide below 640 px** with no menu; a menu would be new
  design. **Older browsers without `light-dark()` stay light.** **Curly
  quotes** win over unslop's straight-quote rule in rendered text.
- **Site: micro motion stays at 120 ms**, not Jakub's 150 ms press.

### Review of the polish

A separate Opus reviewer for each surface found 16 issues; all but one were
fixed. The serious ones: the site's theme switch injected a `<style>` that its
own CSP blocks; config errors had lost their reason; the "Add game" hint never
cleared; the site's SVG mark would render black under the page CSP; the hero
flyout overflowed at 320 px. Not acted on: if `app.js` fails to load, the
theme and Copy buttons show but do nothing (making them appear late would
bring back the layout shift).

## Event-driven detection and Task (Saturday, December 19th, 2026)

Your call: ETW start events plus a `SYNCHRONIZE` exit wait, a one-time admin
ask, polling when that is declined or fails, a settings toggle, no hybrid.
SPEC.md "Game detection" is the full design. The calls I made inside that:

- **Access: the narrow grant first, the group as fallback** (your pick,
  Saturday, December 19th). The narrow grant gives your SID rights on
  Latch's session GUID and the Kernel-Process provider through
  `EventAccessControl`; it works at once. The documented rights map
  (create and consume on the session GUID, enable on the provider GUID)
  says that is enough, but I could not confirm StartTrace checks nothing
  else. If Windows still refuses, Settings names the refused call and
  offers Performance Log Users (works from the next sign-in, broader).
- **Guarding Windows' defaults.** The docs don't say whether adding a rule to
  a GUID with no explicit entry keeps Windows' default rules or replaces
  them. The elevated step checks: every rule before must still be there
  after, or it rolls back and reports failure. So the worst case is a
  failed grant, never locking Administrators out of Kernel-Process.
- **Remove.** Settings > General > Event access > Remove… takes out the
  session entry, only your rules on the provider, and the group membership,
  then switches to polling. If the provider had no explicit entry before,
  Remove leaves an explicit copy of the defaults rather than deleting it:
  deleting would be wrong if something else added rules since. If you
  disagree: Remove could delete the provider entry when its rules equal the
  defaults.
- **The ask opens Settings at General once ever**, not a separate dialog
  window, and records `EventAccessAsked` in `HKCU\Software\Latch`.
  Cancelling the UAC prompt keeps `detection = "events"` (Latch polls, and
  the step is offered again); only **Keep polling** switches the config. If
  you disagree: cancel could switch to polling too.
- **Not a hybrid, but not blind either.** In event mode nothing scans
  processes on a timer. A one-off resync scan runs when the session starts
  or reconnects, when the configured exes change, and when ETW's
  lost-event counters grow (read every 5 s). While the session is down,
  Latch polls until it reconnects; that is the fallback you asked for, not
  both at once.
- **Exit has two event sources.** The `SYNCHRONIZE` handle wait is the main
  one. The provider's process-stop event covers a game that refuses even
  `SYNCHRONIZE`, so no game needs a poll to notice its exit.
- **Polling mode is unchanged**: no exit handle there. If you disagree: the
  handle wait needs no admin, so polling mode could use it for instant
  exits; that would make polling a small hybrid.
- **100 ms flush timer** (`EVENT_TRACE_USE_MS_FLUSH_TIMER`). The default
  real-time flush is 1 s, no better than polling. If you disagree: raise
  `FLUSH_MS` in `src/win/events.rs` to cut wakeups.
- **Payload read by name through TDH**, with the pid's fixed first field and
  `QueryFullProcessImageNameW` as fallbacks.
- **Housekeeping tick stays at `poll_ms`** in event mode, for config reloads
  and dimension refresh. It reads no process list.
- **Taskfile.** `task up` installs the pinned toolchain (from
  `rust-toolchain.toml`), fetches crates, installs the site's tools (skipped
  when `package-lock.json` is unchanged) and builds. Nothing needs to be
  started for Latch to run, so `up` starts nothing; `task run` starts Latch.
  rustup and Node.js are prerequisites it checks for rather than installs.
  CI installs Task from npm (`@go-task/cli` 3.55.0, published from
  go-task/task) and runs `task style`, `task test`, `task build`; it now
  lints the site too. `release.yml` is unchanged, since it runs on `main`.
- **`.gitattributes` keeps LF line endings.** Git for Windows checks files
  out with CRLF by default, and Prettier then fails the site check (it did
  in CI). With `eol=lf`, `task style` passes on your PC as well as in CI.

### Not verified for this change

Only a run on your PC can confirm: that the narrow grant alone lets an
unelevated Latch start the session, enable Kernel-Process and consume it
(the log says which call is refused if not); that the elevated step keeps
Windows' default rules (or rolls back); that Remove finds the object name
for `SetNamedSecurityInfoW` (undocumented; Remove reports partial if not);
that the group fallback works for an unelevated member and the
next-sign-in switch happens; that the UAC flow works; that events arrive within about 100 ms; that
`TdhGetProperty` reads `ProcessID`, `CreateTime` and `ImageName`; that
Overwatch (and any anti-cheat game) allows a `SYNCHRONIZE` handle; and that
`ProcessTrace` returns when the session is stopped at quit. What I checked:
`cargo clippy -D warnings` on the Windows target and the Linux core, rustfmt,
the site lint, and `task up` run twice, on Linux.

## Setup, portable zip and interactions (Monday, December 21st, 2026)

Evan asked for a styled installer like smolcast's that keeps a portable
option, an interaction pass with Emil Kowalski's and Jakub Krehel's skills,
and his own unslop skill (Archetypically/skills) on the copy.

- **Setup lives in latch.exe**, as smolcast's PR 43 does: no Inno, NSIS or
  WiX (their pages are Win32 dialogs, so the styling stops at a banner), no
  second binary, and the updater keeps replacing one `latch.exe`. The marker
  file makes portability a fact about a folder, so updates keep a portable
  copy portable. Ported from smolcast: the offer rules, the Uninstall entry
  values, the copy-aside install, the PowerShell self-delete. Not ported:
  the license page (MIT/Apache need no click-through) and killing other
  copies with `TerminateProcess`, which would skip Latch's release and leave
  a game's HDR on.
- **A running Latch is asked to quit** through a named event
  (`Local\Latch.Quit`); it quits as from the tray menu, releasing first.
  Setup and uninstall wait 10 seconds. A version from before this change does
  not listen, so setup says to quit it from the tray. A second event
  (`Local\Latch.Show`) opens settings when Latch is started again, so the
  Start menu shortcut does something while Latch runs.
- **Setup and uninstall do not write the log.** The log creates the data
  folder, which marks Latch as used, so a cancelled setup would never be
  offered again; and uninstall may delete that folder while the log holds it
  open.
- **A picked folder gets `Latch` inside it**, as installers do, unless it is
  already named Latch.
- **Autostart repoints only an entry whose exe is gone.** Before, a portable
  copy run once would take the Start with Windows entry from the installed
  copy.
- **The installed mark is engaged.** Setup's last page drops the block into
  the L (brass), uninstall's lifts it out. That is the one place brass
  appears outside a game, and it is the throw DESIGN.md calls the moment of
  delight.
- **Switches drag.** The knob follows the pointer 1:1 while held (no spring
  during the drag, Emil's gestures rule) and springs to the nearer side on
  release; a tap flips it. A press widens the knob 4 px. The release spring
  has no bounce: the drag is short and the knob small.
- **The segmented fill slides** on the switch's spring between measured
  segment positions. The first pass rejected this for unequal widths; gpui's
  `on_children_prepainted` gives the widths, and Jakub allows an indicator
  that travels between tabs. Keys and reloads move it at once.
- **Rail rows drag to reorder** (Alt+Up and Alt+Down from the keyboard).
  Order is cosmetic: the newest game running still wins.
- **Drop a game's .exe or shortcut on settings to add it.** Shortcuts resolve
  through `IShellLinkW`. Steam's `.url` shortcuts carry no exe and are
  skipped.
- **"Saved" in the status bar** after each change: every change saves at
  once with no button, so this says it took. A save while it shows does not
  restart it.
- **Remove's second-click window drains** along the button, linearly, since
  it shows time.
- **Not done:** page transitions in settings (rail clicks are frequent; Jakub
  keeps tab content instant), hover transitions and press scale (gpui has
  no transitions or transforms on divs).
- **Review fixes** (an independent reviewer read the change): a switch tap
  whose release arrived before the drag listener was drawn now lands in the
  switch's click instead of flipping the switch on the next click anywhere;
  closing setup's last page starts Latch in the tray (Open Latch also opens
  settings, via `--open-settings`); uninstall from a copy that is not the
  installed one refuses before it quits Latch or removes event access; a
  picked install folder cannot be Latch's own settings or data folder; a
  second start opens settings only when it is not an update or setup
  handoff; the drop overlay says when a game is already listed.
- **Not done from the review:** the Start menu shortcut has no
  AppUserModelID, so a pinned shortcut and Latch's windows may group apart on
  the taskbar. Toasts use the app id the app sets for itself.
- **Copy:** Evan's unslop skill. Descriptions became whole sentences with an
  actor ("Latch watches for this file name."), "lag slightly" became the
  polling interval, "the moment" became "as", and the site's install steps,
  admin-rights answer and process-list claim now match event detection and
  setup.

## The Corner mark (Monday, December 21st, 2026)

Evan ran kaankiziltug's logo-design skill on the mark. Round one refined the
keeper and bolt; he asked for ideas as if that mark didn't exist, and picked
Corner from round two, with attention shown as a red block. Sheets and the
generators are in the project's files (`latch-logo/`), not in this repo.

- **The mark:** an L (stem x 2 to 6, foot y 10 to 14) with a 7-unit block
  seated in its crook (x 7 to 14, y 2 to 9), one unit clear. Idle: the L
  alone. Engaged: the block in brass. Outer corners round at 0.75 units,
  so 1 px at 16 px; the inner corner is square.
- **Attention recolors the block, and shows it, idle or not.** The tray has
  one attention state (attention beats engaged), so it can't say both, and
  the flyout and settings headline say whether a game is engaged. A hollow
  or smaller red block for "idle with a problem" would be a 1 px outline at
  16 px, which I judged too faint to read. If you disagree: show attention
  only when engaged and a red L when idle.
- **The mark's red is its own, not the text attention color.** Simulated
  deuteranopia and protanopia put `#F07060` vs brass at a color difference
  of 11 and `#C2410C` vs light brass at 9, too close for a 7 px square. The
  mark uses `#D93A2B` (dark taskbar) and `#7A1A10` (light), which differ from
  brass in lightness: 21 to 32 on dark, 19 to 30 on light. Error text keeps
  the old colors, which meet text contrast. On a light taskbar the
  attention block reads dark red, close to the ink in lightness; the L and
  the block stay apart by the one-unit gap.
- **Attention also has a shape (Evan's call):** a 3-unit notch cut from the
  block's top-right corner, square-edged, so it is a clean 3 px step at
  16 px. Simulated red-green color blindness on a light taskbar left the
  brass and red blocks only slightly apart in darkness; the notch reads
  either way. A 2-unit notch was too faint at real size.
- **The throw is a drop:** the block comes in from 2 units up and right,
  fading in, on the same 180/150 ms curve; `Throw` is unchanged. In setup
  it drops in on the last page. On the site the logo placements (top bar,
  footer, 404) keep the block seated, muted while idle, so the wordmark
  doesn't read as "L Latch"; the demo and the three states follow the tray.
- **App icon:** the tile is a cubic-cornered squircle, lighter at the top
  (`#363634` to `#1B1B1A`) so it shows on a dark taskbar, with a 9% white
  rim; at 32 px and below a 12% 1 px rim. The mark is scaled by 12 and sits
  3 px above centre.
- **Risk Evan accepted:** an L beside a square resembles a window-layout
  icon. The skills ledgers (`docs/skills-ledger-*.md`) describe the old
  bolt and are left as the record of that pass.
- **Not verified:** how resvg draws the new tray at 20 and 24 px on Windows
  (previewed with cairosvg here), and the gpui drop and fade.

## The smoke job (Thursday, December 24th, 2026)

Evan asked for a CI job that runs Latch. `.github/scripts/smoke.ps1` runs the
built exe on the `windows-latest` desktop (Windows Server 2025), as `task
smoke` and as the `smoke` job in `ci.yml`. Screenshots, `latch.log` and the
timings are uploaded with each run.

- **Checked:** setup opens on a first start, the taskbar has the tray icon,
  the ETW session starts, five starts and exits of a dummy `Overwatch.exe` are
  seen by event, setup, settings and the flyout draw, Latch stays up, and Quit
  exits with code 0 and stops the session.
- **Not covered:** HDR (the runner has no HDR display), Sonar (no SteelSeries
  GG), the admin prompt and the event access grant (the runner is already
  admin), Mica and anti-cheat games.
- **The time limit is 500 ms for the median**, not the 100 ms in SPEC.md. It
  fails if events fall back to ETW's one-second flush. If you disagree: lower
  `LimitMs`.
- **Errors in the log are reported, not failed on**, because the flyout logs
  two today (below).

What the first runs showed:

- A start is usually seen about 200 ms after Windows creates the process (133
  to 206 ms over 30 starts), up to twice what SPEC.md says. An exit is seen in
  2 to 6 ms.
- The flyout's right side is cut off. Its window ends up 306 px wide for a
  320 px layout, and gpui logs `RefCell already borrowed` for the move and
  resize that `fit_flyout` makes.
- Without SteelSeries GG, the tray shows attention after the first game, even
  though no Sonar preset is set: `transition` releases Sonar anyway and
  records the error.
- `latch.exe` has no embedded icon (there is no resource step and nothing uses
  `assets/latch.ico`), so its taskbar button shows Windows' generic one.

## Icons on every action (Thursday, December 24th, 2026)

You asked for an icon on every menu, action and button. DESIGN.md "Icons" has
the rules; `src/win/glyph.rs` has the list.

- **Windows' own icon font**, which the window buttons and setup already used.
  Nothing new ships with Latch, so there is no icon license to carry.
- **The right-click tray menu has them too.** Windows menus take bitmaps, not
  fonts, so Latch draws each glyph at the menu's size when it opens. If you
  disagree: drop `set_icon` in `src/win/tray.rs`.
- **Not in high contrast, in that menu only.** Windows swaps the colors of a
  highlighted item there but not of its bitmap, so an icon could vanish.
- **Setting values have none:** segmented options, dropdown entries and
  switches choose a value and are not actions.
- **Three taken back out** when you said so: Cancel and Close, the plus on
  "Running now" rows (now on hover and keyboard focus), and Start with Windows
  in the tray menu, whose icon hid the check mark.
- **Sized to the text.** The first version drew icons at 16 px everywhere: 1.6
  times the capitals in the windows and 1.8 times in the tray menu, whose text
  is smaller. Both now come to 1.4, in the label's ink. If you disagree:
  `ICON` in `src/ui/theme.rs` and `IconSize` in `src/win/tray.rs`.

## Each game's own icon (Friday, December 25th, 2026)

You asked for issue #1: the real icon from each game's `.exe` in the games
list, "Running now" and the flyout. DESIGN.md "Apps' own icons" has the look.

- **Where the path comes from.** Latch notes the full path when a configured
  game runs, so your current games show the controller until each has run once
  with this version. Dropping the `.exe` or a shortcut on settings teaches it
  at once, also for a game already in the list, and so does typing its full
  path. That is also the way for a game whose anti-cheat hides its path from
  Latch. Latch does not search the disk, Steam or the registry for games.
- **Kept outside the config**, in `%LOCALAPPDATA%\Latch\game-paths.toml`. It is
  about this PC, and an older Latch refuses a config with a key it does not
  know. If you disagree: a `path` key per `[[game]]`.
- **Only the path is kept, not the picture**, so the icon is right at any
  display scale. A moved or uninstalled game falls back to the controller, and
  gets its icon back the next time it runs or is dropped in. If you disagree:
  save the picture too, and an uninstalled game keeps it.
- **Read when shown.** The first time a window needs an icon, a background
  thread reads it, and Latch keeps it until it quits. So a game's new icon, or
  the fallback for one that is gone, shows after Latch restarts. Nothing is
  read while Latch sits in the tray.
- **Windows scales the icon** when the exe has none at the size needed. At
  125% that means 20 px, which few exes carry, so some look a little soft
  there. At 100%, 150% and 200% they were sharp.
- **The settings status bar has it too**, as the issue lists: it names the
  engaged game as the flyout does.
- **Not in the right-click tray menu or in toasts.** The menu names the game
  only in its gray status line.
- **A gray tile behind icons that would vanish** (you asked for the fix): a
  solid black icon in dark mode, a solid white one in light mode. Latch
  measures each icon once, as it reads it. Recoloring was the other way, and
  would have changed the games' own artwork. If you disagree: `Faint` in
  `src/ui/app_icon.rs`.
- **A long games list scrolls by itself** (you asked for the fix). The rail
  used to shrink its rows to fit, from about seven games on. Now Add a game,
  Desktop and General always stay in view. The list follows the arrow keys,
  and scrolls when a dragged game is held near its top or bottom. Testing it
  showed that a new order was never written to the config, so it was lost when
  Latch restarted. That is fixed too.
- **Browse on Add a game** (you asked for it) opens Windows' file window, with
  its search box, and can pick several at once. Latch opens the window itself
  rather than through gpui, whose version cannot list only `.exe` files and
  shortcuts. It starts in Program Files, then where it was last.

## Review findings not acted on

An independent Opus reviewer (not the authors) reviewed each area. 31
findings held up and were fixed. Not acted on:

- **`panic = "abort"` skips release** on a panic. Kept for binary size; a
  panic hook that releases would run inside a broken process. If you
  disagree: `panic = "unwind"` plus a release in a panic hook.
- **Default config leaves `[desktop]` commented**, so a crash or power loss
  mid-game leaves HDR on until the next game. If you disagree: default
  `[desktop] hdr = false` as SPEC's example does.
- **ForceHdr with no game** makes HDR look engaged until the next release.
  Low impact.
- **Pause releases** (see Architecture).

## Not verified (before the smoke job)

This list is from before December 24th. "The smoke job" above says what has
run on Windows since.

New on December 21st: the setup and uninstall windows, shortcuts, the
Installed apps entry, the self-delete, the quit and show events, the folder
picker, file drop and `.lnk` resolution, rail drag, the switch drag, and the
segmented fill's measured positions.

Everything at runtime. Specifically: HDR switching and the struct layouts on
real drivers; Sonar against a live GG (routes, JSON shapes, TLS to its
certificate, timeouts); the tray icon, its menu, dark menus and position
after Explorer restarts; the settings window and flyout rendering, Mica,
fonts, focus, keyboard and DPI placement; toasts; self-update swap, restart
and rollback; autostart; sign-out release. The website has not been seen in a
browser. CI on `windows-latest` is the first real build.

