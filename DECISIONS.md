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

## Architecture
