//! Where Latch keeps its files.

use std::path::PathBuf;

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// `%APPDATA%\Latch\config.toml`
pub fn config_path() -> PathBuf {
    env_dir("APPDATA").join("Latch").join("config.toml")
}

/// `%LOCALAPPDATA%\Latch`: the log, update downloads, markers.
pub fn data_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join("Latch")
}

/// `%LOCALAPPDATA%\Latch\game-paths.toml`
pub fn game_paths_path() -> PathBuf {
    data_dir().join("game-paths.toml")
}

/// `%LOCALAPPDATA%\Latch\latch.log`
pub fn log_path() -> PathBuf {
    data_dir().join("latch.log")
}
