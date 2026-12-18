//! Latch engages per-game settings when a game starts and releases them when
//! it ends. See `SPEC.md` and `DECISIONS.md` at the repository root.

pub mod core;

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod ui;
#[cfg(windows)]
pub mod win;
