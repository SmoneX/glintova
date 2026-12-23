// SPDX-License-Identifier: GPL-3.0-or-later
//! Tiny append-only logger. Writes to a file when `--log <path>` is given, and
//! always mirrors to stderr (visible when launched from a terminal or with
//! redirected handles in debug builds).

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static SINK: OnceLock<Mutex<File>> = OnceLock::new();

pub fn init_file(path: &Path) -> std::io::Result<()> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = SINK.set(Mutex::new(file));
    Ok(())
}

pub fn write_line(args: Arguments<'_>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let line = format!("[{now}] {args}\n");
    if let Some(sink) = SINK.get() {
        if let Ok(mut f) = sink.lock() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }
    let _ = std::io::stderr().write_all(line.as_bytes());
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::logging::write_line(format_args!($($arg)*)) };
}