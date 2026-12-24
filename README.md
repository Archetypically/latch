# Latch

Latch engages per-game settings when a game starts and releases them when it
ends. Today that means Windows HDR and SteelSeries Sonar audio profiles.
More dimensions later.

A small Windows tray app written in Rust. Bespoke, quiet, precise. A latch
engages; a latch releases.

See [SPEC.md](SPEC.md) for the design and acceptance criteria,
[docs/DESIGN.md](docs/DESIGN.md) for the visual language, and
[DECISIONS.md](DECISIONS.md) for the choices made while building it.

## Install

Download `latch.exe` from the
[latest release](https://github.com/Archetypically/latch/releases/latest)
and run it. Its first start offers to install it in your user folder, with
a Start menu shortcut and an entry in Installed apps, or to run where it is.
`latch-portable.zip` holds the same exe with a `latch.portable` marker
beside it, so it never offers to install. No admin rights either way.

## Development

[Task](https://taskfile.dev) is the entry point. `task` lists everything.

```sh
task up          # install the pinned toolchain, crates and site tools; build
task style       # rustfmt, clippy (warnings are errors), site lint
task style:fix   # fix what can be fixed, then check again
task test
task run         # start Latch in the tray (Windows)
task build       # release latch.exe (Windows)
task smoke       # run that latch.exe on this desktop and check it (Windows, as admin)
task site:serve  # the site on http://localhost:8788
```

The toolchain is pinned in `rust-toolchain.toml`. Latch builds on Windows
only; on other systems the Rust tasks type-check and lint the Windows code
against the Windows target without linking.

### Game detection

By default Latch detects games by event (ETW), which needs one admin step:
Latch asks once to let your account start its own event session and see
processes start, and that works right away. If Windows still refuses, Latch
offers Performance Log Users membership instead (from your next sign-in).
Decline, and Latch polls every 1.5 seconds, so changes can lag slightly.
Switch modes, or remove the access, in Settings > General.
[SPEC.md](SPEC.md#game-detection) has the details.

CI runs `task style`, `task test`, `task build` and `task smoke` on
`windows-latest` for every push to `develop`. `task smoke` opens setup, checks
the tray icon, times how fast Latch sees a dummy `Overwatch.exe` start and
exit, and saves screenshots with the run. A merge to `main` publishes a GitHub
Release, which running copies install within a day. The website lives in [`site/`](site/README.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.
