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

- **The mark:** a keeper bracket and a bolt on a 16-unit grid, hinted to
  whole pixels at 16, 20, 24 and 32 px. Idle: bolt back. Engaged: bolt thrown
  into the keeper, brass. Attention: a square notch, bottom left. I dropped a
  knob on the bolt because at 16 px it read as a thumbs-up. The site and the
  settings window use the same geometry.
- **Numeric icon id, not a GUID**, because a GUID ties the icon to the exe
  path, which self-update keeps but a moved exe would not. If Windows loses
  the icon's taskbar position across restarts, switch to a GUID.
- **Straight alpha** in the icon bitmap. If you see dark fringes, premultiply.
- **Dark menus** use undocumented uxtheme ordinals 135, 104 and 136, looked up
  by ordinal and harmless if missing.
- **Hidden tool window, not message-only**, because message-only windows
  miss the TaskbarCreated and theme broadcasts.
- `latch.ico` is in `assets/`, rendered by a throwaway resvg program; there is
  no script for it in the repo yet.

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
  simulated tray flyout with a switch that "starts Overwatch" and throws the
  bolt, labelled as a simulation; it works without scripts and under reduced
  motion.
- **No tracking, strict CSP, no third-party requests.** `wrangler.toml`
  mirrors smolcast (`pages_build_output_dir = "public"`). Not deployed.
- **Focus rings are 2 px**, not DESIGN.md's 1 px, for visibility.
- **Download links to `releases/latest`**, not straight to `latch.exe`.
- **`og.png` uses Inter Display** because Segoe isn't available on Linux.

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

## Not verified (nothing has run on Windows)

Everything at runtime. Specifically: HDR switching and the struct layouts on
real drivers; Sonar against a live GG (routes, JSON shapes, TLS to its
certificate, timeouts); the tray icon, its menu, dark menus and position
after Explorer restarts; the settings window and flyout rendering, Mica,
fonts, focus, keyboard and DPI placement; toasts; self-update swap, restart
and rollback; autostart; sign-out release. The website has not been seen in a
browser. CI on `windows-latest` is the first real build.

