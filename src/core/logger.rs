//! A small file logger: `%LOCALAPPDATA%\Latch\latch.log`.
//!
//! It rotates at 1 MB and keeps one previous file, `latch.log.1`. Lines look
//! like `2026-12-18T03:04:05Z INFO  hdr: message`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{LevelFilter, Log, Metadata, Record};

const ROTATE_AT: u64 = 1024 * 1024;

struct FileLogger {
    path: PathBuf,
    file: Mutex<Option<File>>,
}

/// Install the logger. If the file does not open, skip logging silently: a
/// missing log must never stop Latch from starting.
pub fn init(path: &Path, level: LevelFilter) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let logger = FileLogger {
        path: path.to_owned(),
        file: Mutex::new(open(path).ok()),
    };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

impl FileLogger {
    fn rotate_if_needed(&self, slot: &mut Option<File>) {
        let big = slot
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|m| m.len() >= ROTATE_AT);
        if big {
            *slot = None;
            let old = self.path.with_extension("log.1");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(&self.path, &old);
            *slot = open(&self.path).ok();
        }
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
            && (metadata.target().starts_with("latch") || metadata.level() <= log::Level::Warn)
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let Ok(mut slot) = self.file.lock() else {
            return;
        };
        self.rotate_if_needed(&mut slot);
        if let Some(file) = slot.as_mut() {
            let target = record
                .target()
                .strip_prefix("latch::")
                .unwrap_or(record.target());
            let _ = writeln!(
                file,
                "{} {:<5} {}: {}",
                timestamp(),
                record.level(),
                target,
                record.args()
            );
        }
    }

    fn flush(&self) {
        if let Ok(mut slot) = self.file.lock()
            && let Some(file) = slot.as_mut()
        {
            let _ = file.flush();
        }
    }
}

/// UTC timestamp without a date-time dependency.
fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(i64::try_from(days).unwrap_or(0));
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}
