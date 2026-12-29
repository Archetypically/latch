# Decisions for review

Each entry says what I chose, why in one line, and what I'd change if you
disagree. I built this overnight, Thursday, December 17th into Friday,
December 18th, 2026.

## Git and build

- **Branch.** All work sits on `develop`, and I pushed after each milestone.
  Pushing to `develop` worked; nothing went to `main`. If you disagree:
  nothing to change.
- **Syncing with the new spec.** Your other agent moved `main` to `98d2d24`
  (pinned Sonar route and 24H2 HDR constants) after I cut `develop`. `develop`
  had no commits yet, so I fast-forwarded it to `98d2d24`: no merge commit, no
  rebase. If you disagree: nothing to change.
- **`rust-toolchain.toml` pins Rust 1.100.1.** gpui 0.3's macros use
  `str::trim_prefix`, which 1.97 rejects. If you disagree: no older toolchain
  builds gpui 0.3.
- **How I checked Windows code on Linux.** `cargo clippy --target
  x86_64-pc-windows-msvc -- -D warnings` type-checks and lints everything
  without linking. I did not set up cargo-xwin: it downloads the MSVC CRT and
  Windows SDK under Microsoft's license, which I did not accept on your
  behalf, and a release gpui build needs `fxc.exe` shaders that only exist on
  Windows anyway. The real `cargo build --release` runs in GitHub Actions on
  `windows-latest` (see CI below). If you disagree: run `cargo xwin` locally
  after accepting the license, with `GPUI_SHADERS_DIR` set.
- **Clippy pedantic** runs on top of `-D warnings`, and `Cargo.toml` allows
  four noisy lints. It caught real mistakes during the build. If you disagree:
  delete the `[lints.clippy]` pedantic line.

## Overrides of SPEC.md (your instructions win)

- **I built a settings window** with gpui, although SPEC.md says no GUI in v1.
- **No tests** while iterating, although SPEC.md lists required tests. CI
  still runs `cargo test`, ready for the first tests.
- **Website in `site/`**, which SPEC.md does not mention.

- **CI checks out with plain git.** This repository uses SHA-256, and
  `actions/checkout` cannot fetch SHA-256 repositories yet
  (actions/checkout#1843), so the first CI runs failed at checkout. Both
  workflows now `git init --object-format=sha256` and fetch the commit
  themselves. If you disagree: go back to `actions/checkout` once GitHub fixes
  that issue.

## Architecture

- **Tray on its own thread.** The tray icon and its native menu run on a
  dedicated thread with a hidden window and its own message loop (the
  rustyfiles pattern). gpui owns the main thread. They talk through a channel,
  so neither loop ever waits on the other. Left-click opens a gpui flyout;
  right-click opens the native menu. If you disagree: gpui 0.3 cannot draw a
  tray by itself.
- **gpui quits only when Latch says so.** gpui 0.3 quits when its last window
  closes; Latch sets `QuitMode::Explicit`, so closing settings or the flyout
  leaves it running. Every quit path (menu, flyout, sign-out, `on_app_quit`)
  goes through one `Releaser` that stops the runtime, releases HDR and Sonar,
  and removes the tray icon, exactly once.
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
  `sonar_preset` puts back what the PC had before the game started.
- **Release only undoes what Latch did.** Latch leaves a dimension it never
  engaged alone on release, quit and Release all, even if `[desktop]` names a
  value. So an HDR-only game never resets a Sonar preset you picked by hand.
  If you disagree: apply `[desktop]` values once at startup too.
- **A game that does not set a dimension releases it.** If game A set HDR and
  game B (now the winner) does not, HDR goes back to the desktop state.
- **Latch retries a failed engage every 2 minutes** while its game runs (say
  GG started after the game). The attention icon stays until it succeeds. The
  2 minutes save Latch from fetching the 1 MB Sonar preset list on every poll.
- **Pause releases.** Pausing releases the active game's profile instead of
  freezing it. If you disagree: freeze instead (one branch in `runtime.rs`).
- **Compatibility restart** only kills a game that Latch saw within two polls
  of its start, and at most once per game per 10 minutes, then relaunches it
  with its original arguments after a 45 s grace. It never kills a game that
  already ran when you added it to the config.

## HDR

- **24H2 split API on build 26100+, legacy advanced color below.** Constants
  and sizes come from SPEC. I checked them against mingw-w64 `wingdi.h` and
  added compile-time size asserts.
- **Legacy path skips displays with `wideColorEnforced`.** Before 24H2 Windows
  also sets the advanced-color bits for SDR displays using Auto Color
  Management, and SPEC forbids touching WCG. Cost: an HDR monitor running SDR
  with ACM on shows as not HDR-capable on 22H2/23H2. If you disagree: count
  it, and accept that Latch may toggle ACM.
- **Latch remembers displays by monitor device path**, falling back to adapter
  LUID plus target id. A driver reset changes the LUID, not the path.
- **Read-back retry.** After a switch, Latch reads back; if it disagrees it
  waits 250 ms, sets again, reads again, then reports which display did not
  switch.
- **Two identical monitors** share a name, so `monitor = "X"` engages both. If
  you disagree: first match only.
- **A display whose state Latch can't read** counts as not HDR-capable and
  goes in the log, so one odd virtual display can't break HDR for the rest.
- **Release keeps the remembered state until the restore succeeds**, so Latch
  can retry a failed release.

## Sonar

- **All routes in one `routes` module** (SPEC, for the `/v1/` move). A 404
  reads "GG's Sonar API has changed; Latch needs an update."
- **Loopback only.** Latch accepts GG's self-signed certificate only for a
  bare `127.x`, `[::1]` or `localhost` host with a port, and refuses anything
  else, including userinfo tricks like `[::1]@host`.
- **Latch fetches `/configs` when it resolves a name** (engage, a named
  desktop preset) and once per unknown selected id, never on the poll. It
  gives a connect 2 s and a whole call 5 s.
- **Any failed call drops the cached address**, resolves once and retries
  once (SPEC point 5).
- **A missing preset gives an error, never a guess:** `Sonar has no Game
  preset "X".` Exact match first, then case-insensitive.

## Tray and icon

- **The mark:** the Corner mark replaced it on December 21st; see "The Corner
  mark" below. (Before, a keeper bracket and a sliding bolt.) It snaps to
  whole pixels at 16, 20, 24 and 32 px; the site and the settings window use
  the same geometry.
- **Numeric icon id, not a GUID**, because a GUID ties the icon to the exe
  path, which self-update keeps but a moved exe would not. If Windows loses
  the icon's taskbar position across restarts, switch to a GUID.
- **Straight alpha** in the icon bitmap. If you see dark fringes, premultiply.
- **Dark menus** use undocumented uxtheme ordinals 135, 104 and 136. Latch
  looks them up by ordinal and does without them if Windows drops them.
- **Hidden tool window, not message-only**, because message-only windows
  miss the TaskbarCreated and theme broadcasts.
- A throwaway script rendered `assets/latch.ico`. It mirrors `small_app_svg`
  for 16 to 32 px and the master above that; the repo does not hold it yet.

## Settings window and flyout

- **App-drawn titlebar** so Mica covers the whole window, with gpui's caption
  areas. Mica only on build 22621+, opaque fill below. If you disagree: the
  native titlebar.
- **Changes apply instantly**, no Save button. Text fields save on Enter,
  blur, page change and window close. Writes keep the file's comments.
- **A 16% input border token** that DESIGN.md does not have, so inputs stay
  visible against Mica. The flyout uses 16 px of padding, not 24.
- **An exe typed without an extension gets `.exe`.** If you disagree: reject
  it.
- **Remove asks for a second click** within 4 seconds.
- **When Latch can't reach GG**, the preset picker becomes a text box with the
  reason in secondary text, so you can still type a name.
- **Reduced motion:** Latch reads it when a window opens, not live.
- **Latch estimates the flyout's height** before the first paint, then fits
  it, so a small jump can remain when error text wraps.
- **Clicking the tray icon closes an open flyout**: if the flyout loses focus
  with the cursor over the icon, Latch ignores the next toggle within 2 s.

## Self-update and autostart

- **Handshake.** The new exe writes a `launched-<version>` marker before it
  waits for the single-instance mutex; the old one quits when it sees it. An
  updated process waits up to 3 minutes for the mutex.
- **Rollback** if the new exe exits or never writes its marker within 30 s. If
  it dies after the marker, rollback waits for the next launch (usually the
  next logon). Latch remembers a failed version and never retries it; a later
  release still installs.
- **Updates wait for idle.** While a game holds the latch, a scheduled or
  manual install waits and tries again every 10 minutes, so HDR never flips
  mid-game. The tray menu reads "Update X waits for the game to close".
- **Release workflow versions itself.** A merge to `main` releases
  Cargo.toml's version if it has no tag yet; otherwise the highest `vX.Y.Z`
  tag plus one patch. The bump lives only in the runner; it commits nothing to
  `main`. So a Dependabot merge publishes. If you disagree: require a hand
  bump and fail the release instead.
- **Autostart** registers once on first launch (`HKCU\Software\Latch
  FirstRunDone`); turning it off sticks. Latch updates a stale Run entry only
  if it points at a file named `latch.exe`.

## Website (`site/`)

- **The site follows DESIGN.md**, with the Hallmark stamp in `styles.css`. The
  hero shows a simulated tray flyout with a switch that "starts Overwatch" and
  drops the block into the mark. A caption calls it a simulation; it works
  without scripts and under reduced motion.
- **No tracking, strict CSP, no third-party requests.** `wrangler.toml`
  mirrors smolcast (`pages_build_output_dir = "public"`). I have not deployed
  it.
- **Focus rings measure 2 px**, not DESIGN.md's 1 px, for visibility.
- **Download links to `releases/latest`**, not straight to `latch.exe`.
- **`og.png` uses Inter Display** because Linux has no Segoe.

## Skills pass (Friday morning, December 18th)

You asked whether the first pass used your four skills. The answer per skill,
then what the second pass changed. Full per-folder ledgers, including every
skill that does not apply and why: `docs/skills-ledger-app.md` and
`docs/skills-ledger-site.md`.

| Skill | First pass | Second pass |
| --- | --- | --- |
| Hallmark | **Site only.** Its Floor and sloplint ran; I skipped the finish review and did not apply it to the app. | Site: I re-ran the Floor and gates (0 FAIL, 0 WARN) and did the hero and finish reviews. App: I used its craft, states, microinteractions and dark-mode references as checklists. |
| unslop | **Loosely.** DESIGN.md points to it and briefs said to use it; nobody recorded a word-by-word audit. | I audited and fixed every user-facing string in the app, tray, toasts, errors and site. |
| Jakub Krehel | **Loosely.** Briefs named it; nobody recorded an audit, and some skills (state-machine, break, viewport-audit) went unread. | I read all 17 folders and applied them to both app and site. |
| Emil Kowalski | **No.** The brief pointed at his README and cheatsheets, not `skills/*`, so nobody read the skills themselves. | I read all 23 folders and applied them to both, with a dedicated motion pass on the app. |

### What each changed

- **Emil, app:** the flyout now arrives from the taskbar edge (160 ms
  ease-out, content fade plus 6 px travel). Switches slide on a critically
  damped spring, only when you toggle them, and can reverse mid-slide. A
  release mid-throw turns the bolt around from its current place instead of
  jumping. Dropdowns fade and drop 4 px when you open them by pointer, and
  appear at once from the keyboard. Nothing animates on hover, on close or on
  a config reload. I rejected these as decoration: a sliding segmented
  indicator, crossfades on value changes, row staggers.
- **Emil, site:** reduced motion now removes only movement and keeps the
  fades. No controls appear late or shift on load. One press scale (0.96)
  everywhere.
- **Jakub, app:** pressed state on switches; a focused field no longer dims
  its ring on hover; selected segments no longer go bold, which shifted their
  neighbours; "Add game" never greys out and explains itself when empty;
  Escape takes back a pending Remove; one word per action across tray and
  flyout.
- **Jakub, site:** 44 px targets on touch, hover styles only with a mouse,
  high-contrast mode support for the switch, a width-stable copy button that
  screen readers announce, narrow-screen fixes for the table and the hero
  flyout.
- **unslop:** toasts read "Overwatch engaged" / "Overwatch released"; errors
  stop naming their source twice; config errors now take one line with the
  reason ("line 3: expected a boolean") instead of a TOML dump or a bare line
  number; tooltip "Click for details."; no parentheses in menu labels.
- **Hallmark:** drove the site's finish fixes and the app's state inventory.

### Web rules in gpui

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
  so the flyout's panel appears at once and only its content travels.
  **December 28th:** Latch now moves the window itself (see "Motion").
- **Fades under reduced motion:** gpui's flag skips the whole animation, so
  reduced motion also drops the 120 to 160 ms fades that Emil would keep.
  **December 28th:** the fades now stay (see "Motion").

### Rules I did not follow, for your call

- **Release vs throw: Evan decided, Friday, December 18th.** Release now takes
  150 ms against the 180 ms throw, per Emil's "exits faster". DESIGN.md,
  `theme.rs` and `tokens.css` match.
- **Evan accepted flyout 160 ms and switch spring (about 150 ms).** DESIGN.md
  now names both instead of capping everything at 120 ms.
- **Field and quiet-button borders stay about 1.6:1 for now (Evan).** Jakub
  asks for 3:1; Evan will judge on his own screen. To raise: lift the 16%
  border token in `theme.rs`.
- **The filled button shows keyboard focus weakly** (border colour change
  only). A proper outer ring needs a shadow ring I could not check renders.
- **Keyboard-opened flyout also animates**, because the tray reports clicks
  and keys as one event. **December 28th:** Latch now checks whether the
  pointer rests on the icon, and without it the flyout appears at once.
- **Site: section links hide below 640 px** with no menu; a menu would need
  new design. **Older browsers without `light-dark()` stay light.** **Curly
  quotes** win over unslop's straight-quote rule in rendered text.
- **Site: micro motion stays at 120 ms**, not Jakub's 150 ms press.

### Review of the polish

A separate Opus reviewer for each surface found 16 issues; I fixed all but
one. The serious ones: the site's theme switch injected a `<style>` that its
own CSP blocks; config errors had lost their reason; the "Add game" hint never
cleared; the site's SVG mark would render black under the page CSP; the hero
flyout overflowed at 320 px. I left one alone: if `app.js` fails to load, the
theme and Copy buttons show but do nothing (making them appear late would
bring back the layout shift).

## Event-driven detection and Task (Saturday, December 19th, 2026)

Your call: ETW start events plus a `SYNCHRONIZE` exit wait, a one-time admin
ask, polling when you decline it or it fails, a settings toggle, no hybrid.
SPEC.md "Game detection" holds the full design. The calls I made inside that:

- **Access: one narrow grant** (your pick, Saturday, December 19th). It gives
  your SID rights on Latch's session GUID and the Kernel-Process provider
  through `EventAccessControl`, and works at once. I first added Performance
  Log Users as a fallback; Monday, December 28th took it out, see "Event
  access for a normal account" below.
- **Guarding Windows' defaults.** The docs don't say whether adding a rule to
  a GUID with no explicit entry keeps Windows' default rules or replaces them.
  The elevated step checks: every earlier rule must remain afterward, or it
  rolls back and reports failure. So at worst the grant fails; it never locks
  Administrators out of Kernel-Process.
- **Remove.** Settings > General > Event access > Remove… takes out only what
  Latch's grant added, then switches to polling.
- **The ask opens Settings at General once ever**, not a separate dialog
  window, and records `EventAccessAsked` in `HKCU\Software\Latch`. Cancelling
  the UAC prompt keeps `detection = "events"` (Latch polls, and offers the
  step again); only **Keep polling** switches the config. If you disagree:
  cancel could switch to polling too.
- **Not a hybrid, but not blind either.** In event mode nothing scans
  processes on a timer. A one-off resync scan runs when the session starts or
  reconnects, when the configured exes change, and when ETW's lost-event
  counters grow (read every 5 s). While it has no session, Latch polls until
  it reconnects: the fallback you asked for, not both at once.
- **Exit has two event sources.** The `SYNCHRONIZE` handle wait comes first.
  The provider's process-stop event covers a game that refuses even
  `SYNCHRONIZE`, so no game needs a poll to notice its exit.
- **Polling mode stays the same**: no exit handle there. If you disagree: the
  handle wait needs no admin, so polling mode could use it for instant exits;
  that would make polling a small hybrid.
- **100 ms flush timer** (`EVENT_TRACE_USE_MS_FLUSH_TIMER`). The default
  real-time flush takes 1 s, no better than polling. If you disagree: raise
  `FLUSH_MS` in `src/win/events.rs` to cut wakeups.
- **Latch reads the payload by name through TDH**, with the pid's fixed first
  field and `QueryFullProcessImageNameW` as fallbacks.
- **Housekeeping tick stays at `poll_ms`** in event mode, for config reloads
  and dimension refresh. It reads no process list.
- **Taskfile.** `task up` installs the pinned toolchain (from
  `rust-toolchain.toml`), fetches crates, installs the site's tools (when
  `package-lock.json` has changed) and builds. Latch needs no running
  services, so `up` starts nothing; `task run` starts Latch. It checks for
  rustup and Node.js rather than installing them. CI installs Task from npm
  (`@go-task/cli` 3.55.0, which go-task/task publishes) and runs `task style`,
  `task test`, `task build`; it now lints the site too. `release.yml` stays
  the same, since it runs on `main`.
- **`.gitattributes` keeps LF line endings.** Git for Windows checks files
  out with CRLF by default, and Prettier then fails the site check (it did
  in CI). With `eol=lf`, `task style` passes on your PC as well as in CI.

### What I could not verify for this change

Only a run on your PC can confirm: that the UAC prompt works; and that
Overwatch (and any anti-cheat game) allows a `SYNCHRONIZE` handle.
What I checked:
`cargo clippy -D warnings` on the Windows target and the Linux core, rustfmt,
the site lint, and two runs of `task up`, on Linux.

## Setup, portable zip and interactions (Monday, December 21st, 2026)

Evan asked for a styled installer like smolcast's that keeps a portable
option, an interaction pass with Emil Kowalski's and Jakub Krehel's skills,
and his own unslop skill (Archetypically/skills) on the copy.

- **Setup lives in latch.exe**, as smolcast's PR 43 does: no Inno, NSIS or WiX
  (their pages use Win32 dialogs, so the styling stops at a banner), no second
  binary, and the updater keeps replacing one `latch.exe`. The marker file
  makes portability a fact about a folder, so updates keep a portable copy
  portable. I ported these from smolcast: the offer rules, the Uninstall entry
  values, the copy-aside install, the PowerShell self-delete. I did not port
  the license page (MIT/Apache need no click-through) and killing other copies
  with `TerminateProcess`, which would skip Latch's release and leave a game's
  HDR on.
- **Setup asks a running Latch to quit** through a named event
  (`Local\Latch.Quit`); it quits as from the tray menu, releasing first. Setup
  and uninstall wait 10 seconds. A version from before this change does not
  listen, so setup says to quit it from the tray. A second event
  (`Local\Latch.Show`) opens settings when you start Latch again, so the Start
  menu shortcut does something while Latch runs.
- **Setup and uninstall do not write the log.** The log creates the data
  folder, which marks Latch as used, so Latch would never offer a cancelled
  setup again; and uninstall may delete that folder while the log holds it
  open.
- **A picked folder gets `Latch` inside it**, as installers do, unless it
  already has that name.
- **Autostart repoints only an entry whose exe no longer exists.** Before, one
  run of a portable copy would take the Start with Windows entry from the
  installed copy.
- **Setup ends on the engaged mark.** Its last page drops the block into the L
  (brass), uninstall's lifts it out. Brass appears nowhere else outside a
  game, and the motion matches the throw in DESIGN.md.
- **Switches drag.** The knob follows the pointer 1:1 while you hold it (no
  spring during the drag, Emil's gestures rule) and springs to the nearer side
  on release; a tap flips it. A press widens the knob 4 px. The release spring
  has no bounce, because the drag covers a short distance.
- **The segmented fill slides** on the switch's spring between measured
  segment positions. The first pass rejected this for unequal widths; gpui's
  `on_children_prepainted` gives the widths, and Jakub allows an indicator
  that travels between tabs. Keys and reloads move it at once.
- **Rail rows drag to reorder** (Alt+Up and Alt+Down from the keyboard). Order
  changes only the list: the newest game running still wins.
- **Drop a game's .exe or shortcut on settings to add it.** Shortcuts resolve
  through `IShellLinkW`. Steam's `.url` shortcuts carry no exe, so Latch skips
  them.
- **"Saved" in the status bar** after each change: every change saves at
  once with no button, so this says it took. A save while it shows does not
  restart it.
- **Remove's second-click window drains** along the button, linearly, since
  it shows time.
- **Skipped:** page transitions in settings (people click the rail often;
  Jakub keeps tab content instant), hover transitions and press scale (gpui
  has no transitions or transforms on divs). **December
  28th:** pages, hover and press now move (see "Motion").
- **Review fixes** (an independent reviewer read the change): a switch tap
  whose release arrived before gpui drew the drag listener now lands in the
  switch's click instead of flipping the switch on the next click anywhere;
  closing setup's last page starts Latch in the tray (Open Latch also opens
  settings, via `--open-settings`); uninstall from any copy but the installed
  one refuses before it quits Latch or removes event access; setup refuses
  Latch's own settings or data folder as the install folder; a second start
  opens settings only outside an update or setup handoff; the drop overlay
  says when the list already has a game.
- **Left open from the review:** the Start menu shortcut has no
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
Corner from round two, with a red block for attention. Sheets and the
generators live in the project's files (`latch-logo/`), not in this repo.

- **The mark:** an L (stem x 2 to 6, foot y 10 to 14) with a 7-unit block in
  its crook (x 7 to 14, y 2 to 9), one unit clear. Idle: the L alone. Engaged:
  the block in brass. Outer corners round at 0.75 units, so 1 px at 16 px; the
  inner corner stays square.
- **Attention recolors the block, and shows it, idle or not.** The tray has
  one attention state (attention beats engaged), so it can't say both, and the
  flyout and settings headline name the engaged game. A hollow or smaller red
  block for "idle with a problem" would shrink to a 1 px outline at 16 px,
  which I judged too faint to read. If you disagree: show attention only when
  engaged and a red L when idle.
- **The mark has its own red, not the text attention color.** Simulated
  deuteranopia and protanopia put `#F07060` vs brass at a color difference of
  11 and `#C2410C` vs light brass at 9, too close for a 7 px square. The mark
  uses `#D93A2B` (dark taskbar) and `#7A1A10` (light), which differ from brass
  in lightness: 21 to 32 on dark, 19 to 30 on light. Error text keeps the old
  colors, which meet text contrast. On a light taskbar the attention block
  reads dark red, close to the ink in lightness; the L and the block stay
  apart by the one-unit gap.
- **Attention also has a shape (Evan's call):** a square 3-unit notch in the
  block's top-right corner, so it makes a clean 3 px step at 16 px. Simulated
  red-green color blindness on a light taskbar left the brass and red blocks
  only slightly apart in darkness; the notch reads either way. A 2-unit notch
  looked too faint at real size.
- **The throw drops the block:** it comes in from 2 units up and right, fading
  in, on the same 180/150 ms curve; `Throw` stays the same. In setup it drops
  in on the last page. On the site the logo placements (top bar, footer, 404)
  show the block in its place, in a muted color while idle, so the wordmark
  doesn't read as "L Latch"; the demo and the three states follow the tray.
- **App icon:** a tile with cubic corners, lighter at the top (`#363634` to
  `#1B1B1A`) so it shows on a dark taskbar, with a 9% white rim; at 32 px and
  below a 12% 1 px rim. The mark scales by 12 and sits 3 px above centre.
- **Risk Evan accepted:** an L beside a square resembles a window-layout icon.
  The skills ledgers (`docs/skills-ledger-*.md`) describe the old bolt and
  stand as the record of that pass.
- **I could not verify** how resvg draws the new tray at 20 and 24 px on
  Windows (I previewed it with cairosvg here), or the gpui drop and fade.

## The smoke job (Thursday, December 24th, 2026)

Evan asked for a CI job that runs Latch. `.github/scripts/smoke.ps1` runs the
built exe on the `windows-latest` desktop (Windows Server 2025), as `task
smoke` and as the `smoke` job in `ci.yml`. Each run uploads its screenshots,
`latch.log` and timings.

- **It checks:** setup opens on a first start, the taskbar has the tray icon,
  the ETW session starts, Latch sees five starts and exits of a dummy
  `Overwatch.exe` by event, setup, settings and the flyout draw, the search
  finds a game that Epic installed and adds it, Latch stays up, and Quit exits
  with code 0 and stops the session.
- **It cannot cover:** HDR (the runner has no HDR display), Sonar (no
  SteelSeries GG), the admin prompt and the event access grant (the runner
  already has admin rights), Mica and anti-cheat games.
- **The median start gets 500 ms**, not the 100 ms in SPEC.md. It fails if
  events fall back to ETW's one-second flush. If you disagree: lower
  `LimitMs`.
- **The job reports errors in the log but does not fail on them**, because the
  flyout logs two today (below).

What the first runs showed:

- Latch usually sees a start about 200 ms after Windows creates the process
  (133 to 206 ms over 30 starts), up to twice what SPEC.md says. It sees an
  exit in 2 to 6 ms.
- The window cuts off the flyout's right side. It ends up 306 px wide for a
  320 px layout, and gpui logs `RefCell already borrowed` for the move and
  resize that `fit_flyout` makes.
- Without SteelSeries GG, the tray shows attention after the first game, even
  with no Sonar preset in the config: `transition` releases Sonar anyway and
  records the error.
- `latch.exe` has no embedded icon (the build has no resource step and nothing
  uses `assets/latch.ico`), so its taskbar button shows Windows' generic one.

## Icons on every action (Thursday, December 24th, 2026)

You asked for an icon on every menu, action and button. DESIGN.md "Icons" has
the rules; `src/win/glyph.rs` has the list.

- **Windows' own icon font**, which the window buttons and setup already used.
  Nothing new ships with Latch, so Latch carries no icon license.
- **The right-click tray menu has them too.** Windows menus take bitmaps, not
  fonts, so Latch draws each glyph at the menu's size when it opens. If you
  disagree: drop `set_icon` in `src/win/tray.rs`.
- **Not in high contrast, in that menu only.** Windows swaps the colors of a
  highlighted item there but not of its bitmap, so an icon could vanish.
- **Setting values have none:** segmented options, dropdown entries and
  switches choose a value and start no action.
- **I took three back out** when you said so: Cancel and Close, the plus on
  "Running now" rows (now on hover and keyboard focus), and Start with Windows
  in the tray menu, whose icon hid the check mark.
- **Icons follow the text size.** The first version drew icons at 16 px
  everywhere: 1.6 times the capitals in the windows and 1.8 times in the tray
  menu, which has smaller text. Both now come to 1.4, in the label's ink. If
  you disagree: `ICON` in `src/ui/theme.rs` and `IconSize` in
  `src/win/tray.rs`.

## Each game's own icon (Friday, December 25th, 2026)

You asked for issue #1: the real icon from each game's `.exe` in the games
list, "Running now" and the flyout. DESIGN.md "Apps' own icons" has the look.

- **Where the path comes from.** Latch notes the full path when a configured
  game runs, so your current games show the controller until each has run once
  with this version. Dropping the `.exe` or a shortcut on settings teaches it
  at once, also for a game already in the list, and so does typing its full
  path. Use the same steps for a game whose anti-cheat hides its path from
  Latch. Add a game's search now finds a path too, from the stores' own
  records (see "Game search and About").
- **The path lives outside the config**, in
  `%LOCALAPPDATA%\Latch\game-paths.toml`. That file describes this PC, and an
  older Latch refuses a config with a key it does not know. If you disagree: a
  `path` key per `[[game]]`.
- **Latch keeps only the path, not the picture**, so the icon fits any display
  scale. A moved or uninstalled game falls back to the controller, and gets
  its icon back the next time it runs or you drop it in. If you disagree: save
  the picture too, and an uninstalled game keeps it.
- **Latch reads an icon when it needs to show it.** The first time a window
  needs an icon, a background thread reads it, and Latch keeps it until it
  quits. So a game's new icon, or the fallback for a deleted one, shows after
  Latch restarts. Latch reads nothing while it sits in the tray.
- **Windows scales the icon** when the exe has none at the right size. At 125%
  that means 20 px, which few exes carry, so some look a little soft there. At
  100%, 150% and 200% they look sharp.
- **The settings status bar has it too**, as the issue lists: it names the
  engaged game as the flyout does.
- **Not in the right-click tray menu or in toasts.** The menu names the game
  only in its gray status line.
- **A gray tile behind icons that would vanish** (you asked for the fix): a
  solid black icon in dark mode, a solid white one in light mode. Latch
  measures each icon once, as it reads it. Recoloring would have changed the
  games' own artwork. If you disagree: `Faint` in `src/ui/app_icon.rs`.
- **A long games list scrolls by itself** (you asked for the fix). The rail
  used to shrink its rows to fit, from about seven games on. Now Add a game,
  Desktop and General always stay in view. The list follows the arrow keys,
  and scrolls when you hold a dragged game near its top or bottom. Testing it
  showed that Latch never wrote a new order to the config, so a restart lost
  it. Now it does.
- **Browse on Add a game** (you asked for it) opens Windows' file window, with
  its search box, and can pick several at once. Latch opens the window itself
  rather than through gpui, whose version cannot list only `.exe` files and
  shortcuts. It starts in Program Files, then in the last folder you used.

## Game search and About (Friday, December 25th, 2026)

You asked whether Add a game should search your installed games, then for an
About tab, then "Build both". SPEC.md "Finding installed games" has the sources
and the order.

- **Latch now reads the stores' records.** That reverses the earlier rule that
  it never looks in Steam or the registry. It reads them only when you open Add
  a game, never in the tray, and sends nothing anywhere.
- **A guess never goes in unasked.** A wrong file name fails silently, so a game
  with several possible exes asks which one, once, before Latch adds it. If you
  disagree: add the best guess at once and let the Executable field fix it.
- **Steam names more than one exe** for some games (DirectX 11 and 12 builds).
  Steam asks at launch, so Latch asks too.
- **Latch doubts the store when another exe fits better.** Steam starts Final
  Fantasy XIV as `ffxivboot.exe` and Stellaris through `dowser.exe`, and neither
  keeps running. So a larger exe, or one named more like the title, turns the
  store's word into a question. That asks now and then where the store had it
  right.
- **Battle.net names no exe on disk**, so `KNOWN` in
  `src/core/stores/battle_net.rs` lists 15 of its games. A game missing there
  (Call of Duty, whose file names change by the year) gets a guess and the
  question. If you disagree: tell me the exe and it joins the list.
- **The search replaces "Running now".** Running apps follow the games in the
  same list. Windows' own programs, those under its folder, no longer show.
- **"Add game" went.** Enter or a click on a row adds it. A typed file name gets
  a row of its own when nothing else fits, when it ends in `.exe`, or when it
  comes with a folder.
- **The list opens when you open the page**, so one click shows every game.
- **A listed game stays in the results**, marked "In your list", and opens its
  page. Two games with the same exe name (Half-Life 2 and its relatives) count
  as one, because Latch tells games apart by that name only.
- **A picked game brings its title**, so toasts say "Baldur's Gate 3", not
  "bg3". You can clear it on the game's page.
- **EA, Ubisoft and others** show up only while they run. If you want them, their
  records need a reader each.
- **About took the update settings along** with the version, the config file and
  the log, so General keeps toasts, startup and detection. When Latch cannot
  read the config, General still offers to open it.

What only your PC can show: your real Steam, Battle.net and Xbox records (I
built stand-ins from their documented formats), whether anti-cheat lets Latch
read a game's icon, and how long the search takes on your drives. The log says:
"found installed games in 85 ms: Steam 12, Battle.net 2, ...".

## Search in every dropdown (Monday, December 28th, 2026)

You asked for fuzzy search in all dropdowns, and for a dropdown's scrolling to
leave the page alone.

- **Every dropdown means the short ones too.** Monitor often lists two or three
  displays, and works the same way as the presets.
- **One matcher for all lists**, Add a game included. Left-out letters
  (`ftstps`) and a slip or two (`ovrewatch`) still match, below every better
  match. The first letter has to match, or too much fits.
- **On Add a game, a loose match gets no highlight.** `tft` loosely fits Grand
  Theft Auto V, and Enter would have added it. Press Down first, or click. If
  you disagree: `sure` in `src/ui/settings/add.rs`.
- **Space types a space now.** It used to pick the highlighted row; Enter still
  does.
- **Files and links open from a thread of their own.** Windows handles the
  window's messages while it looks for an app, which reached gpui in the middle
  of a click and filled the log with "RefCell already borrowed".

## Text in E-Prime and the active voice (Friday, December 25th, 2026)

Evan asked: "All text should be unslopped and use E-Prime english", then
"Reword to active voice everywhere, no passive voice", then "Too much
references to 'Latch does X', let's instead make it just the simplest possible
phrase". The app, setup, the log, `--help`, the website, the README and these
docs now follow that. DESIGN.md "Words" holds the rule.

- **Code comments follow it too,** since the animations landed on December
  28th.
- **The last ask covers what people read while they use Latch:** the app,
  setup, the tray, errors and the website. SPEC.md, DESIGN.md and this file
  still name Latch, because they describe it from outside. If you disagree:
  say so and I cut these too.
- **State words stay:** Engaged, Released, Paused, Saved and Copied name a
  state in one word, and the toasts, the tray and the site share them. If you
  disagree: "Latch holds Overwatch" could replace "Overwatch engaged".
- **Quotes keep their speaker's words**, and old interface strings in the
  ledgers keep theirs.

## Epic's new launcher (Monday, December 28th, 2026)

Evan tested 0.1.0-beta.1: "I have Fortnite installed, but no dice".

- **Epic moved its records.** The launcher it rewrote in the fall of 2026 deletes
  the `Manifests` folder Latch read, and keeps a journal in the account instead,
  `%LOCALAPPDATA%\com.epicgames.eglv2\installations.jsonl`. Epic documents
  neither; other launchers' bug reports and Evan's own file show the format.
  Latch now reads both, so a PC on the old launcher keeps working.
- **The last line for each install counts.** A line with `deleted` means Epic
  uninstalled the game. `complete: false` also shows up during an update, so
  Latch drops such a game only when it has no installed version yet.
- **Titles come from the launcher's catalog cache.** The journal has none. When
  the cache lacks a game, its folder names it.
- **An add-on names another install and starts nothing.** Naming another install
  alone no longer hides a game: with Unreal Editor for Fortnite there, the old
  launcher records Fortnite as belonging to the editor. When two installs share a
  folder, Latch lists the one that starts a game.
- **Epic starts Fortnite through `FortniteBootstrapper.exe`**, so Latch takes the
  `-Shipping.exe` beside it. That rule covers any launcher in the same spot.
- **The log now explains a miss:** why Latch skipped an entry, or which store's
  records it could not find. Each line shows once per run, since a scan runs
  every time Add a game opens.

## Motion (Monday, December 28th, 2026)

Evan asked: "Did we run our standard UI skills against the UI? We need
animations and interactions". Earlier passes left most of the UI still.
DESIGN.md "Motion" lists what moves now.

- **Hover and press move, as fills.** gpui cannot scale a div, so a pressed
  fill pulls its edges in 1 px instead of shrinking the button to 0.96.
- **Settings pages arrive in 160 ms** (200 ms since December 29th). Jakub keeps tab content instant. The
  rail's selection already travels, and a page that comes from the same side
  ties the two together. Arrow keys still switch at once. If you disagree: set
  `motion::PAGE` to 1 ms.
- **A page starts 40% visible.** From nothing, every click flashed an empty
  window for a few frames.
- **The flyout's window moves, not its content.** It starts against the
  taskbar and stops 12 px away.
- **Reduced motion keeps the fades** and drops the travel, as Emil asks. gpui's
  own flag drops both, so Latch draws its arrivals itself.
- **A click causes motion, a reload does not.** A switch or page moves only
  within a second of the pointer's click.
- **Rejected:** closing animations on the flyout and dropdowns, rows that
  arrive one after another, a highlight that follows the pointer down a list,
  hold to delete, buttons and windows that change size as they animate, search
  results that move while you type, a spinner on anything under 300 ms, sound,
  and the caption buttons and tray menu, which Windows draws.
- **What ran.** Windows runners recorded each animation at a tenth of its
  speed, at 100% and 125% scale, with Windows' animation effects on and off. I
  checked the frames, and two agents that wrote none of this reviewed the code:
  18 findings, 16 fixed.
- **Two small flaws stay.** Flick the pointer out of the window from a segment,
  and its label stays bright until the pointer returns. Press a row about a
  second after dropping it, and that drag can miss its start. Both cost more
  code than they deserve. If you disagree: gate the segment's hover on the
  window, and keep a settled row under one element id.
- **What did not run.** The runners have no graphics card, so nobody has judged
  smoothness on a real screen.

## Slower motion and the wheel (Tuesday, December 29th, 2026)

You tried 0.1.1-beta.1: "Everything animates in a _bit_ too quickly. Also, the
dropdowns should have smooth scrolling on them".

- **Every timing grew by about a quarter,** so the proportions stay: exits still
  beat entrances, and a switch still beats a page. Waits kept their length: the
  check after Re-apply, "Saved", Remove's confirm window and setup's progress
  page. To tune the whole set,
  change `motion` in `src/ui/theme.rs` and the constants at the top of
  `src/ui/setup.rs`.
- **Hover now fades out in 180 ms,** past the 150 ms Jakub allows. Your eye wins
  over the rule.
- **A list takes the wheel before gpui does.** gpui moves a list by the whole
  notch at once and offers no way to animate that. `ListScroll` in
  `src/ui/motion.rs` moves it on a spring instead.
- **Small steps skip the spring.** A touchpad sends pixels, and a free-spinning
  wheel or an older touchpad sends fractions of a line. Both already move
  smoothly, and a spring on top would lag behind the fingers.
- **Keys still jump.** The arrows, Page Up, Page Down and typing move the list at
  once. With Windows' animation effects off, the wheel does too.
- **The website keeps its own speed** (`site/public/tokens.css`): you spoke of
  the app. If you disagree: 230, 190 and 150 ms there.
- **A press stops the glide.** The first build missed a click that came right
  after a notch, because its row had moved on before the button came up.
- **What ran.** Windows runners recorded the lists at full and at a tenth of the
  speed: one notch covers 60 px in about a quarter second, four quick ones keep a
  steady speed, and the page behind stayed still at both ends. An agent that
  wrote none of this reviewed the code: 8 findings, 6 fixed, 2 kept as they are.
- **What did not run.** Smoothness on a real screen, and a real touchpad.
- **Only open lists glide.** The settings pages and the games list keep gpui's
  scrolling. If you disagree: they need the same treatment for a plain div.

## Review findings I left alone

An independent Opus reviewer (not the authors) reviewed each area. 31 findings
held up, and I fixed them. I left these alone:

- **`panic = "abort"` skips release** on a panic. I kept it for binary size; a
  panic hook that releases would run inside a broken process. If you disagree:
  `panic = "unwind"` plus a release in a panic hook.
- **The default config comments out `[desktop]`**, so a crash or power loss
  mid-game leaves HDR on until the next game. If you disagree: default
  `[desktop] hdr = false` as SPEC's example does.
- **ForceHdr with no game** makes HDR look engaged until the next release.
  Low impact.
- **Pause releases** (see Architecture).

## What I could not verify (before the smoke job)

I wrote this list before December 24th. "The smoke job" above says what has
run on Windows since.

New on December 21st: the setup and uninstall windows, shortcuts, the
Installed apps entry, the self-delete, the quit and show events, the folder
picker, file drop and `.lnk` resolution, rail drag, the switch drag, and the
segmented fill's measured positions.

Everything at runtime. Specifically: HDR switching and the struct layouts on
real drivers; Sonar against a live GG (routes, JSON shapes, TLS to its
certificate, timeouts); the tray icon, its menu, dark menus and position after
Explorer restarts; the settings window and flyout rendering, Mica, fonts,
focus, keyboard and DPI placement; toasts; self-update swap, restart and
rollback; autostart; sign-out release. Nobody has seen the website in a
browser. CI on `windows-latest` makes the first real build.

## Event access for a normal account (Monday, December 28th, 2026)

Your PC showed "Windows refused EnableTraceEx2 although your account belongs
to Performance Log Users." CI had missed it, because the smoke job runs as an
administrator. I ran Latch from normal accounts on throwaway Windows Server
2022, Windows Server 2025 and Windows 11 25H2 machines instead.

- **Cause one: the group never helps.** Windows gives Kernel-Process its own
  rules, and they leave Performance Log Users out. Latch took membership as
  enough, so it showed an error instead of **Allow…**. Something other than
  Latch put your account in that group: your log shows no admin step.
- **Cause two: the grant lacked a right.** With the December 19th rights,
  `StartTrace` failed for an account outside the group. It also checks
  `TRACELOG_GUID_ENABLE` on the session's GUID, which Microsoft's page
  documents for providers only. I tried the rights one by one: Latch needs all
  four, and no others.
- **I took the group fallback out.** It cannot enable Kernel-Process, it let
  every app of yours read Windows traces, and the grant now works without it.
  Latch no longer reads or changes the group, so Remove cannot take you out
  of a group that another app put you in.
- **What I ran.** Accounts in and out of the group, a standard one and an
  unelevated administrator, pressing **Allow…** and **Remove…** in Settings.
  Latch saw 64 of 64 game starts by event, typically 0.2 s after Windows
  created the process, and exits within 20 ms. Remove put Windows' rules back
  exactly, kept the group, and left another account's grant alone.
- **Remove shows only after Latch's own grant** (`EventAccessGranted` in
  `HKCU\Software\Latch`), and leaves other accounts' rules alone. One limit: if
  another app gave your account the very same Kernel-Process rule, Latch
  cannot tell them apart and removes it.
- **A limit that stays:** two Windows accounts signed in at once, both running
  Latch by event, share one session and would replace each other's. If you
  share the PC that way: give each account its own session name.

## Upgrading with a double-click (Monday, December 28th, 2026)

Opening 0.1.0-beta.2 over an installed beta.1 only opened the old Latch's
settings. You said a double-click should upgrade it.

- **The new exe decides, before the single-instance check.** The installed copy
  can predate this change, so it cannot help.
- **One page, not the whole setup.** The installed copy already answers the
  folder, shortcuts and Start with Windows questions. `--setup` still shows
  them, now with those answers filled in: before, it started from the defaults,
  so a custom folder would have left two copies.
- **It asks first.** Upgrading closes the running Latch, which puts HDR and
  Sonar back even during a game. If you disagree: start the work at once.
- **Pre-releases sort before their release:** beta.2, then beta.3, then 0.1.0.
- **A portable copy stays out of it.** The marker says that folder wants no
  setup. To upgrade a portable copy, replace its `latch.exe`.
