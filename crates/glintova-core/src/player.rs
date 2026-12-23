// SPDX-License-Identifier: GPL-3.0-or-later
//! Player lifecycle on top of libmpv.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::ffi::*;
use crate::source::{open_fn, SharedFile, SourceRegistry, PROTOCOL};

/// Options applied before `mpv_initialize`.
///
/// Everything here is chosen for a single purpose: be a *file preview* player.
/// No config files, no scripts, no ytdl, no network, no on-screen controller,
/// no resume/watch-later state written to disk.
const BASE_OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("terminal", "no"),
    ("input-default-bindings", "no"),
    ("input-vo-keyboard", "no"),
    ("input-builtin-bindings", "no"),
    ("osc", "no"),
    ("load-scripts", "no"),
    ("load-osd-console", "no"),
    ("load-stats-overlay", "no"),
    ("load-auto-profiles", "no"),
    ("ytdl", "no"),
    ("audio-display", "no"),
    // libmpv must stay alive between "no file" and "loadfile", otherwise a
    // fresh core with idle=no would shut down immediately. Glintova itself
    // decides to close the window when playback ends (see PlayerEvent::EndFile).
    ("idle", "yes"),
    // Keep the last frame on screen at EOF: the playlist decides whether to
    // advance to the next item or to rest paused at the end.
    ("keep-open", "yes"),
    ("force-window", "no"),
    ("vo", "libmpv"),
    ("cache", "no"),
    ("osd-level", "0"),
    ("osd-on-seek", "no"),
    ("title", "Glintova"),
    ("audio-client-name", "Glintova"),
    // Kept for future-proofing: libmpv's render API currently always targets
    // SDR (pl_color_space_monitor), so this is a no-op there. 10-bit output
    // precision comes from the app's R10G10B10A2 D3D11 swap chain instead.
    ("target-colorspace-hint", "yes"),
    ("resume-playback", "no"),
    ("save-position-on-quit", "no"),
    ("prefetch-playlist", "no"),
    ("volume-max", "200"),
    // Screenshots (on-demand only, no cost while playing): lossless PNG.
    ("screenshot-format", "png"),
];

/// Options introduced in newer mpv releases, applied best-effort: an older
/// libmpv rejects unknown options with `MPV_ERROR_OPTION_NOT_FOUND`, and
/// skipping the option is equivalent because the feature it guards does not
/// exist there either.
///
/// `autocreate-playlist` is mpv 0.38+; Ubuntu 24.04 ships 0.37.
const OPTIONAL_OPTIONS: &[(&str, &str)] = &[
    ("autocreate-playlist", "no"),
    // Keep the source bit depth in screenshots (16-bit PNG for 10-bit video).
    ("screenshot-high-bit-depth", "yes"),
    // Still images rest on screen instead of ending after mpv's default 1 s
    // (mpv 0.33+, so also available on Ubuntu 24.04's 0.37).
    ("image-display-duration", "inf"),
];

#[derive(Clone, Debug)]
pub struct PlayerOptions {
    /// mpv `--hwdec` value. On Windows `auto-safe` picks D3D11VA/DXVA2 when the
    /// codec/profile is supported; on Linux it is handed to mpv as is (VAAPI /
    /// NVDEC probing with software fallback). Unsupported profiles silently fall
    /// back to multi-threaded software decoding (e.g. 10-bit 4:2:2 on GPUs that
    /// cannot decode it in hardware).
    pub hwdec: String,
    /// When set ("info", "v", "debug", ...), libmpv log messages are forwarded
    /// through `PlayerEvent::Log`.
    pub log_level: Option<String>,
}

impl Default for PlayerOptions {
    fn default() -> Self {
        Self {
            hwdec: "auto-safe".to_string(),
            log_level: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    /// mpv core is shutting down (file finished, error, or `quit` was sent).
    Shutdown,
    /// mpv finished loading a file. `stream_id` identifies which `load_path`
    /// call it belongs to (from the `path` property, e.g. `glintova://7`):
    /// `loadfile` is asynchronous, so this can be the file that was just
    /// replaced when the user switches quickly. `has_video` is false for
    /// audio-only files; `visualizer` reports whether the mpv core exposes its
    /// native `audio-visualizer` (spectrum) facility (most builds do not, and
    /// the app then draws its own overlay animation).
    FileLoaded {
        stream_id: Option<u64>,
        has_video: bool,
        visualizer: bool,
    },
    EndFile { reason: i32, error: i32 },
    /// Natural size of the current video stream, reported once per file.
    VideoSize(u32, u32),
    /// Playback state snapshot, sampled by the event pump (never on the UI
    /// thread — see `pump_loop` for why that matters).
    State(PlaybackState),
    Log { level: String, prefix: String, text: String },
    /// Audio track list (and currently selected track) changed, e.g. after a
    /// file finished loading or `cycle audio` switched tracks.
    Tracks(TrackList),
}

/// One selectable audio track of the current file (raw metadata; the UI
/// formats the display label in the active language).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioTrack {
    pub id: i64,
    pub title: String,
    pub lang: String,
    pub channels: String,
}

/// Audio tracks of the current file plus the selected index (into `audio`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackList {
    pub audio: Vec<AudioTrack>,
    pub current: Option<usize>,
}

/// Snapshot of the mpv properties the HUD needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackState {
    pub time_pos: Option<f64>,
    pub duration: Option<f64>,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    /// mpv `eof-reached`: with `keep-open=yes` playback has reached the end and
    /// rests on the last frame (mpv does not emit END_FILE in that case).
    pub eof_reached: bool,
}

pub struct Player {
    api: Arc<MpvApi>,
    handle: *mut MpvHandle,
    registry: Arc<SourceRegistry>,
}

// The mpv_handle is internally thread-safe for the calls we use (command,
// observe_property, wait_event). We only ever touch it from the owner thread
// and from the event pump.
unsafe impl Send for Player {}

impl Player {
    pub fn new(api: Arc<MpvApi>, opts: &PlayerOptions) -> Result<Player, String> {
        let handle = unsafe { (api.mpv_create)() };
        if handle.is_null() {
            return Err("mpv_create() failed".to_string());
        }
        let registry = Arc::new(SourceRegistry::new());
        let mut player = Player {
            api,
            handle,
            registry,
        };

        if let Err(e) = player.apply_initial_options(opts) {
            player.abort_init();
            return Err(e);
        }
        let rc = unsafe { (player.api.mpv_initialize)(player.handle) };
        if rc < 0 {
            let msg = player.api.error_string(rc);
            player.abort_init();
            return Err(format!("mpv_initialize failed: {msg}"));
        }

        let rc = unsafe {
            (player.api.mpv_stream_cb_add_ro)(
                player.handle,
                c"glintova".as_ptr(),
                Arc::as_ptr(&player.registry) as *mut c_void,
                open_fn(),
            )
        };
        if rc < 0 {
            let msg = player.api.error_string(rc);
            player.shutdown();
            return Err(format!("mpv_stream_cb_add_ro failed: {msg}"));
        }

        // Observe video size so the UI can adapt the window to the first frame.
        for name in ["dwidth", "dheight"] {
            let cname = CString::new(name).unwrap();
            unsafe {
                (player.api.mpv_observe_property)(
                    player.handle,
                    0,
                    cname.as_ptr(),
                    MPV_FORMAT_INT64,
                );
            }
        }

        if let Some(level) = &opts.log_level {
            if let Ok(c) = CString::new(level.as_str()) {
                unsafe {
                    (player.api.mpv_request_log_messages)(player.handle, c.as_ptr());
                }
            }
        }
        Ok(player)
    }

    fn apply_initial_options(&self, opts: &PlayerOptions) -> Result<(), String> {
        for (k, v) in BASE_OPTIONS {
            self.set_option(k, v)?;
        }
        for (k, v) in OPTIONAL_OPTIONS {
            self.set_option_impl(k, v, true)?;
        }
        self.set_option("hwdec", &opts.hwdec)?;
        if let Ok(level) = std::env::var("GLINTOVA_MPV_LOG") {
            // e.g. GLINTOVA_MPV_LOG=all=v
            self.set_option("msg-level", &level)?;
        }
        Ok(())
    }

    fn abort_init(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.api.mpv_terminate_destroy)(self.handle) };
            self.handle = ptr::null_mut();
        }
    }

    pub fn raw_handle(&self) -> *mut MpvHandle {
        self.handle
    }

    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        self.set_option_impl(name, value, false)
    }

    fn set_option_impl(
        &self,
        name: &str,
        value: &str,
        tolerate_missing: bool,
    ) -> Result<(), String> {
        let (Ok(n), Ok(v)) = (CString::new(name), CString::new(value)) else {
            return Err("option contains NUL byte".to_string());
        };
        let rc = unsafe { (self.api.mpv_set_option_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        if rc >= 0 || (tolerate_missing && rc == MPV_ERROR_OPTION_NOT_FOUND) {
            Ok(())
        } else {
            Err(format!(
                "mpv option `{name}`={value} rejected: {}",
                self.api.error_string(rc)
            ))
        }
    }

    /// Set a property at runtime (after `mpv_initialize`).
    ///
    /// Uses the *async* API on purpose: this is called from the UI thread, and
    /// with `MPV_RENDER_PARAM_ADVANCED_CONTROL` the mpv core can be waiting for
    /// the client to present the next frame. A blocking set would deadlock
    /// (UI thread waits for the core, the core waits for the UI thread to
    /// render); the async `set` command only queues the change.
    pub fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        self.command(&["set", name, value])
    }

    /// Set (`Some(ass_events)`) or clear (`None`) an mpv OSD overlay drawn on top of
    /// the video with libass. This is mpv's `osd-overlay` command in the
    /// `ass-events` format (`ass_events` is a newline-separated list of ASS
    /// event *text* lines — override tags + text, without any `Dialogue:`
    /// prefix, since mpv turns every line into the Text part of its own event).
    ///
    /// `res_x` / `res_y` become the ASS `PlayResX` / `PlayResY` header fields.
    /// Callers pass the window's logical size, so ASS coordinates map 1:1 to
    /// the logical coordinate space and libass scales the overlay to the
    /// physical output on HiDPI displays.
    ///
    /// Sent as a positional array (`[name, id, format, data, res_x, res_y]`).
    /// The named-argument map form is deliberately avoided: the command-name
    /// key was renamed from `_name` (git master, 0.41+) to `name` in the
    /// v0.41.0 release (shipped by Ubuntu 26.04), so a map only works on one
    /// of the two. Strings are used for every value — mpv parses them for
    /// int/choice arguments in both versions.
    pub fn osd_overlay(
        &self,
        id: i64,
        res_x: u32,
        res_y: u32,
        ass_events: Option<&str>,
    ) -> Result<(), String> {
        if self.handle.is_null() {
            return Err("player is shut down".to_string());
        }
        let c_cmd = CString::new("osd-overlay").unwrap();
        let c_id = CString::new(id.to_string()).unwrap();
        let c_fmt = CString::new(if ass_events.is_some() { "ass-events" } else { "none" })
            .unwrap();
        // `data` is mandatory even for format=none ("required argument data not set").
        let c_data = match ass_events {
            Some(s) => CString::new(s).map_err(|_| "overlay data contains NUL".to_string())?,
            None => CString::new("").unwrap(),
        };
        let c_rx = CString::new(res_x.to_string()).unwrap();
        let c_ry = CString::new(res_y.to_string()).unwrap();
        let str_node = |p: *const c_char| MpvNode {
            u: MpvNodeData {
                string: p as *mut c_char,
            },
            format: MPV_FORMAT_STRING,
        };
        let mut values: Vec<MpvNode> = vec![
            str_node(c_cmd.as_ptr()),
            str_node(c_id.as_ptr()),
            str_node(c_fmt.as_ptr()),
            str_node(c_data.as_ptr()),
            str_node(c_rx.as_ptr()),
            str_node(c_ry.as_ptr()),
        ];
        let mut array = MpvNodeList {
            num: values.len() as c_int,
            values: values.as_mut_ptr(),
            keys: ptr::null_mut(),
        };
        let mut args = MpvNode {
            u: MpvNodeData {
                list: &mut array as *mut MpvNodeList,
            },
            format: MPV_FORMAT_NODE_ARRAY,
        };
        // Async: the node tree is copied by mpv before this returns, and the
        // UI thread never waits on the core (see `set_property`).
        let rc = unsafe { (self.api.mpv_command_node_async)(self.handle, 0, &mut args) };
        if rc < 0 {
            Err(format!(
                "mpv command `osd-overlay` failed: {}",
                self.api.error_string(rc)
            ))
        } else {
            Ok(())
        }
    }

    /// Run an mpv command, e.g. `command(&["seek", "5", "relative"])`.
    ///
    /// Async (`mpv_command_async`): never blocks the UI thread waiting for the
    /// core — see `set_property` for why a blocking call can deadlock while a
    /// frame is pending. mpv copies the argument strings before returning.
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        if self.handle.is_null() {
            return Err("player is shut down".to_string());
        }
        let mut owned: Vec<CString> = Vec::with_capacity(args.len());
        for a in args {
            owned.push(CString::new(*a).map_err(|_| "argument contains NUL byte".to_string())?);
        }
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.api.mpv_command_async)(self.handle, 0, ptrs.as_ptr()) };
        if rc < 0 {
            Err(format!(
                "mpv command `{}` failed: {}",
                args.join(" "),
                self.api.error_string(rc)
            ))
        } else {
            Ok(())
        }
    }

    /// Open `path` through our share-delete stream protocol and start playing.
    /// Any previously loaded file is replaced (and its handle dropped by mpv).
    /// Load `path` and start playing it. Returns the stream id assigned to
    /// this load; the matching `PlayerEvent::FileLoaded` carries the same id.
    pub fn load_path(&self, path: &Path) -> Result<u64, String> {
        let file = SharedFile::open(path)
            .map_err(|e| format!("cannot open `{}`: {e}", path.display()))?;
        if file.is_empty() {
            return Err(format!("`{}` is empty", path.display()));
        }
        // Drop our references to any previous file first. A stream mpv is
        // still winding down keeps its own Arc via the stream callback
        // cookie, so this is safe; it just makes sure we never accumulate
        // handles when the user swaps files with drag-drop / Ctrl+O.
        self.registry.clear();
        let id = self.registry.register(file);
        let uri = format!("{PROTOCOL}://{id}");
        self.command(&["loadfile", &uri, "replace"])?;
        // `pause` is core state, not per-file. keep-open pauses on EOF and a
        // paused player stays paused across loadfile, so without this the
        // next playlist item would start frozen at 00:00 with the HUD showing
        // a play button. Switching to a file always means "play it".
        self.set_property("pause", "no")?;
        Ok(id)
    }

    /// Ask mpv to stop; the event pump will observe `MPV_EVENT_SHUTDOWN`.
    pub fn request_quit(&self) {
        let _ = self.command(&["quit"]);
    }

    /// Stop playback and drop our references to the open file right away.
    /// mpv closes its stream (releasing the final `SharedFile` Arc held by the
    /// stream callback) as soon as it processes `stop`, so the OS handle is
    /// gone and the file can be deleted. Used when the quick-preview window
    /// closes or the resident agent goes idle: the engine stays warm, the
    /// file does not stay open.
    pub fn stop_and_release(&self) {
        let _ = self.command(&["stop"]);
        self.registry.clear();
    }

    pub fn toggle_pause(&self) {
        let _ = self.command(&["cycle", "pause"]);
    }

    pub fn seek_relative(&self, seconds: f64) {
        let _ = self.command(&["seek", &format!("{seconds}"), "relative"]);
    }

    pub fn toggle_mute(&self) {
        let _ = self.command(&["cycle", "mute"]);
    }

    /// Synchronously tear the mpv core down. After this returns, every stream
    /// callback has finished, `close_fn` has run, and all file handles are closed.
    pub fn shutdown(&mut self) {
        if self.handle.is_null() {
            return;
        }
        let _ = self.command(&["quit"]);
        unsafe { (self.api.mpv_terminate_destroy)(self.handle) };
        self.handle = ptr::null_mut();
        self.registry.clear();
    }

    /// Spawn the thread that drains mpv events. Returns a handle used to stop it
    /// before `shutdown()`.
    pub fn spawn_event_pump<F>(&self, handler: F) -> EventPump
    where
        F: Fn(PlayerEvent) + Send + 'static,
    {
        let api = Arc::clone(&self.api);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = self.handle as usize;
        let join = std::thread::Builder::new()
            .name("glintova-mpv-events".to_string())
            .spawn(move || pump_loop(api, handle, stop_thread, handler))
            .ok();
        EventPump { stop, join }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct EventPump {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl EventPump {
    /// Signal the pump to stop and wait for it (it wakes up at least every 50 ms,
    /// or immediately when mpv emits `SHUTDOWN`).
    pub fn stop_and_join(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for EventPump {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn read_double(api: &MpvApi, handle: *mut MpvHandle, name: &str) -> Option<f64> {
    let n = CString::new(name).ok()?;
    let mut v: f64 = 0.0;
    let rc = unsafe {
        (api.mpv_get_property)(
            handle,
            n.as_ptr(),
            MPV_FORMAT_DOUBLE,
            &mut v as *mut f64 as *mut c_void,
        )
    };
    (rc >= 0).then_some(v)
}

fn read_flag(api: &MpvApi, handle: *mut MpvHandle, name: &str) -> Option<bool> {
    let n = CString::new(name).ok()?;
    let mut v: c_int = 0;
    let rc = unsafe {
        (api.mpv_get_property)(
            handle,
            n.as_ptr(),
            MPV_FORMAT_FLAG,
            &mut v as *mut c_int as *mut c_void,
        )
    };
    (rc >= 0).then_some(v != 0)
}

fn read_string(api: &MpvApi, handle: *mut MpvHandle, name: &str) -> Option<String> {
    let n = CString::new(name).ok()?;
    let p = unsafe { (api.mpv_get_property_string)(handle, n.as_ptr()) };
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { (api.mpv_free)(p as *mut c_void) };
    Some(s)
}

/// Queue an async mpv command from the pump thread (`mpv_command_async` only
/// copies the strings while this call runs, so temporaries are fine).
fn set_async(api: &MpvApi, handle: *mut MpvHandle, args: &[&str]) {
    let mut owned: Vec<CString> = Vec::with_capacity(args.len());
    for a in args {
        match CString::new(*a) {
            Ok(c) => owned.push(c),
            Err(_) => return,
        }
    }
    let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
    ptrs.push(ptr::null());
    unsafe {
        (api.mpv_command_async)(handle, 0, ptrs.as_ptr());
    }
}

/// Whether the current file has a real video stream. `video/out` provides a
/// black dummy frame for audio-only files (`force-window=yes`), which also
/// reports a natural size — but the window must not be fitted to that dummy.
fn has_video_track(api: &MpvApi, handle: *mut MpvHandle) -> bool {
    match read_string(api, handle, "vid").as_deref() {
        Some(v) => !matches!(v, "" | "no" | "auto" | "0"),
        None => false,
    }
}

/// Stream id of the file mpv just finished loading, read from the `path`
/// property (`glintova://<id>`). `None` if mpv reports something else.
fn loaded_stream_id(api: &MpvApi, handle: *mut MpvHandle) -> Option<u64> {
    let prefix = format!("{PROTOCOL}://");
    read_string(api, handle, "path")?
        .strip_prefix(&prefix)?
        .parse()
        .ok()
}

/// Sample the HUD-relevant properties on the pump thread.
///
/// This must NOT run on the UI thread: with `MPV_RENDER_PARAM_ADVANCED_CONTROL`
/// mpv's core can be blocked waiting for the client to present the next frame.
/// A blocking `mpv_get_property` on the UI thread would then deadlock (the UI
/// thread waits for the core, the core waits for the UI thread to render) —
/// observed with software-decoded 4:2:2 10-bit sources. Here the UI thread
/// stays free to service the redraw that releases the core.
fn sample_state(api: &MpvApi, handle: *mut MpvHandle) -> PlaybackState {
    PlaybackState {
        time_pos: read_double(api, handle, "time-pos"),
        duration: read_double(api, handle, "duration"),
        paused: read_flag(api, handle, "pause").unwrap_or(false),
        volume: read_double(api, handle, "volume").unwrap_or(100.0),
        muted: read_flag(api, handle, "mute").unwrap_or(false),
        eof_reached: read_flag(api, handle, "eof-reached").unwrap_or(false),
    }
}

unsafe fn node_string(node: &MpvNode) -> Option<String> {
    if node.format != MPV_FORMAT_STRING {
        return None;
    }
    let p = node.u.string;
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

unsafe fn node_int(node: &MpvNode) -> Option<i64> {
    if node.format == MPV_FORMAT_INT64 {
        Some(node.u.int64)
    } else {
        None
    }
}

unsafe fn node_flag(node: &MpvNode) -> bool {
    node.format == MPV_FORMAT_FLAG && node.u.flag != 0
}

/// Look up a key in an mpv node map (parallel `keys` / `vals` arrays).
unsafe fn map_get<'a>(
    vals: &'a [MpvNode],
    keys: &[*mut c_char],
    name: &str,
) -> Option<&'a MpvNode> {
    for (i, kp) in keys.iter().enumerate() {
        if kp.is_null() {
            continue;
        }
        if CStr::from_ptr(*kp).to_str().ok() == Some(name) {
            return vals.get(i);
        }
    }
    None
}

/// Read the audio entries of mpv's `track-list` property (MPV_FORMAT_NODE) on
/// the pump thread. Returns an empty list when the property is unavailable.
fn read_audio_tracks(api: &MpvApi, handle: *mut MpvHandle) -> TrackList {
    let mut list = TrackList::default();
    let Ok(name) = CString::new("track-list") else {
        return list;
    };
    let mut root: MpvNode = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        (api.mpv_get_property)(
            handle,
            name.as_ptr(),
            MPV_FORMAT_NODE,
            &mut root as *mut MpvNode as *mut c_void,
        )
    };
    if rc < 0 {
        return list;
    }
    unsafe {
        if root.format == MPV_FORMAT_NODE_ARRAY && !root.u.list.is_null() {
            let arr = &*root.u.list;
            let n = arr.num.max(0) as usize;
            if !arr.values.is_null() {
                for entry in std::slice::from_raw_parts(arr.values, n) {
                    if entry.format != MPV_FORMAT_NODE_MAP || entry.u.list.is_null() {
                        continue;
                    }
                    let map = &*entry.u.list;
                    let mn = map.num.max(0) as usize;
                    if map.values.is_null() || map.keys.is_null() {
                        continue;
                    }
                    let vals = std::slice::from_raw_parts(map.values, mn);
                    let keys = std::slice::from_raw_parts(map.keys, mn);
                    let kind = map_get(vals, keys, "type").and_then(|n| node_string(n));
                    if kind.as_deref() != Some("audio") {
                        continue;
                    }
                    let id = map_get(vals, keys, "id").and_then(|n| node_int(n)).unwrap_or(0);
                    let selected = map_get(vals, keys, "selected")
                        .map(|n| node_flag(n))
                        .unwrap_or(false);
                    let title = map_get(vals, keys, "title")
                        .and_then(|n| node_string(n))
                        .unwrap_or_default();
                    let lang = map_get(vals, keys, "lang")
                        .and_then(|n| node_string(n))
                        .unwrap_or_default();
                    let channels = map_get(vals, keys, "demux-channels")
                        .and_then(|n| node_string(n))
                        .unwrap_or_default();
                    let channels = channels.trim();
                    let channels = if channels.to_ascii_lowercase().starts_with("unknown") {
                        String::new()
                    } else {
                        channels.to_string()
                    };
                    if selected {
                        list.current = Some(list.audio.len());
                    }
                    list.audio.push(AudioTrack {
                        id,
                        title: title.trim().to_string(),
                        lang: lang.trim().to_string(),
                        channels,
                    });
                }
            }
        }
        (api.mpv_free_node_contents)(&mut root);
    }
    if list.current.is_none() && !list.audio.is_empty() {
        list.current = Some(0);
    }
    list
}

fn pump_loop<F>(api: Arc<MpvApi>, handle: usize, stop: Arc<AtomicBool>, handler: F)
where
    F: Fn(PlayerEvent),
{
    let handle = handle as *mut MpvHandle;
    let mut dwidth: i64 = 0;
    let mut dheight: i64 = 0;
    let mut size_sent = false;
    let mut last_state: Option<PlaybackState> = None;
    let mut aid_cache: Option<String> = None;
    while !stop.load(Ordering::Acquire) {
        let ev = unsafe { (api.mpv_wait_event)(handle, 0.05) };
        if ev.is_null() {
            continue;
        }
        let event = unsafe { &*ev };
        match event.event_id {
            MPV_EVENT_SHUTDOWN => {
                handler(PlayerEvent::Shutdown);
                break;
            }
            MPV_EVENT_START_FILE => {
                // A new file is starting: forget the previous natural size so
                // the UI gets a fresh `VideoSize` for this file.
                dwidth = 0;
                dheight = 0;
                size_sent = false;
                aid_cache = None;
            }
            MPV_EVENT_FILE_LOADED => {
                let has_video = has_video_track(&api, handle);
                let mut visualizer = false;
                if !has_video {
                    // Audio-only file: let mpv synthesize a black dummy video
                    // frame so the client's OSD overlay (the whole UI, incl. the
                    // visualizer) gets composited. Enabled here, after the
                    // render context exists — force-window at initialize time
                    // fails with "vo/libmpv: No render context set", and
                    // enabling it before the first file makes mpv create the
                    // dummy ahead of the real video and report the wrong
                    // natural size.
                    set_async(&api, handle, &["set", "force-window", "yes"]);
                    // Native mpv spectrum visualization, when this core has it.
                    if read_string(&api, handle, "audio-visualizer").is_some() {
                        set_async(&api, handle, &["set", "audio-visualizer", "spectrum"]);
                        visualizer = true;
                    }
                }
                if !size_sent && dwidth > 0 && dheight > 0 && has_video {
                    size_sent = true;
                    handler(PlayerEvent::VideoSize(dwidth as u32, dheight as u32));
                }
                handler(PlayerEvent::FileLoaded {
                    stream_id: loaded_stream_id(&api, handle),
                    has_video,
                    visualizer,
                });
            }
            MPV_EVENT_END_FILE => {
                let end = unsafe { &*(event.data as *const MpvEventEndFile) };
                handler(PlayerEvent::EndFile {
                    reason: end.reason,
                    error: end.error,
                });
            }
            MPV_EVENT_PROPERTY_CHANGE => {
                let prop = unsafe { &*(event.data as *const MpvEventProperty) };
                if prop.name.is_null() || prop.data.is_null() || prop.format != MPV_FORMAT_INT64 {
                    continue;
                }
                let name = unsafe { CStr::from_ptr(prop.name) }.to_str().unwrap_or("");
                let value = unsafe { *(prop.data as *const i64) };
                match name {
                    "dwidth" => dwidth = value,
                    "dheight" => dheight = value,
                    _ => continue,
                }
                if !size_sent && dwidth > 0 && dheight > 0 && has_video_track(&api, handle) {
                    size_sent = true;
                    handler(PlayerEvent::VideoSize(dwidth as u32, dheight as u32));
                }
            }
            MPV_EVENT_LOG_MESSAGE => {
                let m = unsafe { &*(event.data as *const MpvEventLogMessage) };
                let cstr = |p: *const c_char| -> String {
                    if p.is_null() {
                        String::new()
                    } else {
                        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
                    }
                };
                handler(PlayerEvent::Log {
                    level: cstr(m.level),
                    prefix: cstr(m.prefix),
                    text: cstr(m.text),
                });
            }
            _ => {}
        }
        // Sample the selected audio track cheaply; reload the track list only
        // when the selected track id changes (file load / `cycle audio`).
        let aid_now = read_string(&api, handle, "aid");
        if aid_now != aid_cache {
            aid_cache = aid_now;
            let tracks = read_audio_tracks(&api, handle);
            handler(PlayerEvent::Tracks(tracks));
        }
        // Sample after the wait (which paces us at ~50 ms) so the HUD keeps
        // tracking the position even when mpv emits no events.
        let st = sample_state(&api, handle);
        let changed = match &last_state {
            None => true,
            Some(prev) => {
                let near = |a: Option<f64>, b: Option<f64>| match (a, b) {
                    (Some(x), Some(y)) => (x - y).abs() < 1e-3,
                    (None, None) => true,
                    _ => false,
                };
                !(near(prev.time_pos, st.time_pos)
                    && near(prev.duration, st.duration)
                    && near(Some(prev.volume), Some(st.volume))
                    && prev.paused == st.paused
                    && prev.muted == st.muted
                    && prev.eof_reached == st.eof_reached)
            }
        };
        if changed {
            last_state = Some(st);
            handler(PlayerEvent::State(st));
        }
    }
}

pub fn describe_end_reason(reason: i32) -> &'static str {
    match reason {
        MPV_END_FILE_REASON_EOF => "eof",
        MPV_END_FILE_REASON_STOP => "stop",
        MPV_END_FILE_REASON_QUIT => "quit",
        MPV_END_FILE_REASON_ERROR => "error",
        5 => "redirect",
        _ => "unknown",
    }
}