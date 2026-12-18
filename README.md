# Latch

Latch engages per-game settings when a game starts and releases them when it
ends. Today that means Windows HDR and SteelSeries Sonar audio profiles.
More dimensions later.

A small Windows tray app written in Rust. Bespoke, quiet, precise. A latch
engages; a latch releases.

See [SPEC.md](SPEC.md) for the design and acceptance criteria,
[docs/DESIGN.md](docs/DESIGN.md) for the visual language, and
[DECISIONS.md](DECISIONS.md) for the choices made while building it.

## Development

The toolchain is pinned in `rust-toolchain.toml`. Latch builds on Windows
only; on other systems the Windows code can still be linted:

```sh
cargo fmt --check
cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings
```

CI builds and smoke-tests `latch.exe` on `windows-latest` for every push to
`develop`. A merge to `main` publishes a GitHub Release, which running copies
install within a day. The website lives in [`site/`](site/README.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.
