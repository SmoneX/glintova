// SPDX-License-Identifier: GPL-3.0-or-later
//! File access for the playback engine.
//!
//! Instead of handing a path to mpv (which would make FFmpeg open the file with the
//! Windows CRT defaults: `FILE_SHARE_READ | FILE_SHARE_WRITE`, *without*
//! `FILE_SHARE_DELETE`), we open the file ourselves with full sharing and expose it
//! to mpv through a private stream protocol (`glintova://<id>`, see mpv's
//! `stream_cb.h`).
//!
//! Consequences:
//! * On Windows the file can be deleted / renamed / moved **while it is playing**
//!   (`FILE_SHARE_DELETE`), which is stronger than "released when the window closes".
//! * On Linux unlinking an open file was never an issue.
//! * When the window closes, mpv is terminated synchronously and the registry is
//!   cleared, so every handle is closed before the process exits.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::ffi::{
    MpvStreamCbInfo, MpvStreamCbOpenRoFn, MPV_ERROR_GENERIC, MPV_ERROR_INVALID_PARAMETER,
    MPV_ERROR_LOADING_FAILED,
};

/// Protocol prefix registered with `mpv_stream_cb_add_ro`.
pub const PROTOCOL: &str = "glintova";

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
#[cfg(windows)]
const FILE_SHARE_DELETE: u32 = 0x0000_0004;

/// An opened media file that stays deletable while it is being read.
pub struct SharedFile {
    file: File,
    len: u64,
}

impl SharedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
        }
        let file = opts.open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Positional read: does not use or modify the file cursor.
    pub fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        loop {
            #[cfg(unix)]
            let res = {
                use std::os::unix::fs::FileExt;
                self.file.read_at(buf, offset)
            };
            #[cfg(windows)]
            let res = {
                use std::os::windows::fs::FileExt;
                self.file.seek_read(buf, offset)
            };
            match res {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => return other,
            }
        }
    }
}

/// Maps numeric stream ids (used in `glintova://<id>` URIs) to opened files.
pub struct SourceRegistry {
    entries: Mutex<HashMap<u64, Arc<SharedFile>>>,
    next_id: AtomicU64,
}

impl SourceRegistry {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    pub fn register(&self, file: SharedFile) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut map) = self.entries.lock() {
            map.insert(id, Arc::new(file));
        }
        id
    }

    /// Drop every file handle we keep alive. Idempotent.
    pub fn clear(&self) {
        if let Ok(mut map) = self.entries.lock() {
            map.clear();
        }
    }

    pub fn count(&self) -> usize {
        self.entries.lock().map(|m| m.len()).unwrap_or(0)
    }

    fn get(&self, id: u64) -> Option<Arc<SharedFile>> {
        self.entries.lock().ok()?.get(&id).cloned()
    }
}

impl Default for SourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// State behind the opaque `cookie` handed to libmpv's stream callbacks.
struct StreamState {
    file: Arc<SharedFile>,
    pos: AtomicU64,
    cancelled: AtomicBool,
}

/// Entry point registered through `mpv_stream_cb_add_ro`. `user_data` is the
/// `Arc<SourceRegistry>` pointer owned by `Player`.
pub(crate) unsafe extern "C" fn stream_open(
    user_data: *mut c_void,
    uri: *mut c_char,
    info: *mut MpvStreamCbInfo,
) -> c_int {
    if user_data.is_null() || uri.is_null() || info.is_null() {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    let registry = &*(user_data as *const SourceRegistry);
    let Ok(uri) = CStr::from_ptr(uri).to_str() else {
        return MPV_ERROR_LOADING_FAILED;
    };
    let Some(rest) = uri.strip_prefix("glintova://") else {
        return MPV_ERROR_LOADING_FAILED;
    };
    let digits = rest.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("");
    let Ok(id) = digits.parse::<u64>() else {
        return MPV_ERROR_LOADING_FAILED;
    };
    let Some(file) = registry.get(id) else {
        return MPV_ERROR_LOADING_FAILED;
    };
    let state = Arc::new(StreamState {
        file,
        pos: AtomicU64::new(0),
        cancelled: AtomicBool::new(false),
    });
    *info = MpvStreamCbInfo {
        cookie: Arc::into_raw(state) as *mut c_void,
        read_fn: Some(stream_read),
        seek_fn: Some(stream_seek),
        size_fn: Some(stream_size),
        close_fn: Some(stream_close),
        cancel_fn: Some(stream_cancel),
    };
    0
}

unsafe extern "C" fn stream_read(cookie: *mut c_void, buf: *mut c_char, nbytes: u64) -> i64 {
    if cookie.is_null() {
        return -1;
    }
    let state = &*(cookie as *const StreamState);
    if state.cancelled.load(Ordering::Acquire) {
        return -1;
    }
    if nbytes == 0 || buf.is_null() {
        return 0;
    }
    // mpv never asks for more than a few MB at once; clamp defensively.
    let len = usize::try_from(nbytes).unwrap_or(usize::MAX).min(1 << 30);
    let slice = std::slice::from_raw_parts_mut(buf as *mut u8, len);
    let pos = state.pos.load(Ordering::Relaxed);
    match state.file.read_at(slice, pos) {
        Ok(0) => 0, // EOF
        Ok(n) => {
            state.pos.fetch_add(n as u64, Ordering::Relaxed);
            n as i64
        }
        Err(_) => -1,
    }
}

unsafe extern "C" fn stream_seek(cookie: *mut c_void, offset: i64) -> i64 {
    if cookie.is_null() || offset < 0 {
        return MPV_ERROR_GENERIC as i64;
    }
    let state = &*(cookie as *const StreamState);
    if state.cancelled.load(Ordering::Acquire) {
        return MPV_ERROR_GENERIC as i64;
    }
    state.pos.store(offset as u64, Ordering::Relaxed);
    offset
}

unsafe extern "C" fn stream_size(cookie: *mut c_void) -> i64 {
    if cookie.is_null() {
        return MPV_ERROR_GENERIC as i64;
    }
    let state = &*(cookie as *const StreamState);
    state.file.len() as i64
}

unsafe extern "C" fn stream_close(cookie: *mut c_void) {
    if !cookie.is_null() {
        drop(Arc::from_raw(cookie as *const StreamState));
    }
}

unsafe extern "C" fn stream_cancel(cookie: *mut c_void) {
    if !cookie.is_null() {
        let state = &*(cookie as *const StreamState);
        state.cancelled.store(true, Ordering::Release);
    }
}

pub(crate) fn open_fn() -> MpvStreamCbOpenRoFn {
    stream_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_file_reads_and_registry_clears() {
        let p = std::env::temp_dir().join(format!("glintova-source-{}.bin", std::process::id()));
        std::fs::write(&p, b"hello world").unwrap();

        let f = SharedFile::open(&p).unwrap();
        assert_eq!(f.len(), 11);
        assert!(!f.is_empty());
        let mut buf = [0u8; 5];
        assert_eq!(f.read_at(&mut buf, 6).unwrap(), 5);
        assert_eq!(&buf, b"world");
        assert_eq!(f.read_at(&mut buf, 20).unwrap(), 0);

        let reg = SourceRegistry::new();
        let id = reg.register(SharedFile::open(&p).unwrap());
        assert_eq!(reg.count(), 1);
        assert!(reg.get(id).is_some());
        reg.clear();
        assert_eq!(reg.count(), 0);
        assert!(reg.get(id).is_none());

        let _ = std::fs::remove_file(&p);
    }
}