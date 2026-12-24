// SPDX-License-Identifier: GPL-3.0-or-later
//! winit application: window, event routing, playlist, key bindings and
//! shutdown ordering.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glintova_core::ffi::{MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR};
use glintova_core::{
    describe_end_reason, is_subtitle_path, probe_duration, sidecar_subtitles, EventPump, MpvApi,
    PlaybackState, Player, PlayerEvent, PlayerOptions, TrackList, SUBTITLE_EXTS,
};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId, WindowLevel};

use crate::i18n::{self, tr, Lang};
use crate::logging::write_line;
use crate::overlay::{self, Hit, HitCtx, HudMode, HudState, PlaylistRow, SettingsValues};
use crate::painter::{self, Painter};
use crate::raw;
use crate::store;
use crate::{log, CliOptions};

/// mpv `osd-overlay` id used for the whole UI overlay (int64).
const HUD_ID: i64 = 1;
/// How long the controls stay visible after the last activity (Auto mode).
const HUD_IDLE_HIDE: Duration = Duration::from_millis(2500);
/// HUD refresh / scheduling period (progress, hide timeout, cursor).
const HUD_TICK: Duration = Duration::from_millis(150);
/// How long a toast message stays on screen.
const TOAST_MS: u64 = 2600;
/// Upper bound of files pulled into a playlist when opening a folder/file.
const PLAYLIST_MAX: usize = 3000;

/// Translate a UI hardware-decoding choice into the mpv `hwdec` value.
///
/// On Windows we never hand mpv the bare `auto-safe` / `auto` strings: when the
/// GPU cannot decode a profile (e.g. 4:2:2 10-bit on consumer AMD/NVIDIA) mpv
/// falls back to probing CUDA, and on machines without an NVIDIA driver that
/// probe stalls the core (observed as a frozen window). Naming the D3D11
/// decoders explicitly keeps the fallback clean: D3D11VA/DXVA2 if possible,
/// otherwise pure software decoding.
fn hwdec_engine_value(v: &str) -> &str {
    #[cfg(windows)]
    if v == "auto-safe" || v == "auto" {
        return "d3d11va,dxva2";
    }
    v
}

/// Settings-panel choices for hardware decoding.
///
/// On Windows `auto-safe` and `auto` both resolve to `d3d11va,dxva2` (see
/// `hwdec_engine_value`), so the panel offers a single "auto" entry there
/// instead of pretending two different modes exist.
#[cfg(windows)]
const HWDEC_CHOICES: [(&str, &str, &str); 2] = [
    ("auto-safe", "自动（D3D11VA/DXVA2）", "Auto (D3D11VA/DXVA2)"),
    ("no", "关闭（软解）", "Off (software)"),
];
#[cfg(not(windows))]
const HWDEC_CHOICES: [(&str, &str, &str); 3] = [
    ("auto-safe", "自动（安全）", "Auto (safe)"),
    ("no", "关闭（软解）", "Off (software)"),
    ("auto", "自动（全部）", "Auto (all)"),
];

fn hwdec_choice_label(idx: usize, lang: Lang) -> String {
    let (_, zh, en) = HWDEC_CHOICES[idx.min(HWDEC_CHOICES.len() - 1)];
    tr(lang, zh, en).to_string()
}

const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
const SPEED_DEFAULT_IDX: usize = 2;

pub(crate) const MEDIA_EXTS: &[&str] = &[
    "mp4", "mkv", "mov", "m4v", "avi", "webm", "ts", "m2ts", "mts", "flv", "wmv", "mpg", "mpeg",
    "vob", "ogv", "3gp", "mxf", "rmvb", "rm", "asf", "f4v", "mp3", "flac", "wav", "aac", "m4a",
    "ogg", "oga", "opus", "wma", "ape", "alac", "aiff", "aif", "dsf", "dff", "ac3", "dts", "mka",
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "tif", "tiff", "tga", "ico",
    "psd", "qoi", "avif", "heic", "heif", "jxl", "pcx", "ppm", "pgm", "pbm", "pnm", "sgi", "dds",
    "cr2", "cr3", "crw", "nef", "nrw", "nefx", "arw", "sr2", "srf", "raf", "orf", "rw2", "raw",
    "pef", "srw", "dng", "rwl", "3fr", "fff", "iiq", "x3f", "erf", "kdc", "mef", "mos", "mrw",
];

/// Image/artwork formats + camera RAW (previews only). Keep in sync with
/// `is_image_name` in `overlay.rs` and `raw::RAW_EXTS` in `raw.rs`.
const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "tif", "tiff", "tga", "ico",
    "psd", "qoi", "avif", "heic", "heif", "jxl", "pcx", "ppm", "pgm", "pbm", "pnm", "sgi", "dds",
    "cr2", "cr3", "crw", "nef", "nrw", "nefx", "arw", "sr2", "srf", "raf", "orf", "rw2", "raw",
    "pef", "srw", "dng", "rwl", "3fr", "fff", "iiq", "x3f", "erf", "kdc", "mef", "mos", "mrw",
];

pub(crate) fn is_media_path(p: &Path) -> bool {
    let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    MEDIA_EXTS.contains(&ext.as_str())
}

fn is_image_path(p: &Path) -> bool {
    let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    IMAGE_EXTS.contains(&ext.as_str())
}

fn is_psd_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("psd"))
        .unwrap_or(false)
}

fn is_gif_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gif"))
        .unwrap_or(false)
}

/// Map an EXIF orientation (1..=8) to the clockwise rotation mpv needs to
/// display a RAW preview upright. Mirrored variants keep only their rotation.
fn exif_rotation_deg(orientation: u16) -> u16 {
    match orientation {
        3 => 180,
        5 | 6 => 90,
        7 | 8 => 270,
        _ => 0,
    }
}

fn file_display_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// Media files directly inside `dir`, sorted by name (case-insensitive).
fn scan_media_dir(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            // `DirEntry::file_type` does not follow symlinks and avoids a
            // second metadata call per entry on Windows.
            if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let p = e.path();
            if is_media_path(&p) {
                files.push(p);
                if files.len() >= PLAYLIST_MAX {
                    break;
                }
            }
        }
    }
    files.sort_by_cached_key(|p| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    files
}

#[derive(Clone, Debug)]
struct PlaylistItem {
    path: PathBuf,
    name: String,
    duration: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LoopMode {
    List,
    One,
    Off,
}

impl LoopMode {
    fn next(self) -> LoopMode {
        match self {
            LoopMode::List => LoopMode::One,
            LoopMode::One => LoopMode::Off,
            LoopMode::Off => LoopMode::List,
        }
    }
    fn label(self, lang: Lang) -> &'static str {
        match self {
            LoopMode::List => tr(lang, "列表循环", "Loop list"),
            LoopMode::One => tr(lang, "单曲循环", "Loop one"),
            LoopMode::Off => tr(lang, "不循环", "No loop"),
        }
    }
}

pub struct RenderWake {
    proxy: EventLoopProxy<UserEvent>,
    pub dirty: AtomicBool,
}

#[derive(Debug, Clone)]
pub enum UserEvent {
    MpvUpdate,
    VideoSize(u32, u32),
    /// Playback state snapshot from the event pump (time, duration, pause…).
    State(PlaybackState),
    /// mpv reported end-of-file / error for the current item.
    EndFile(i32),
    /// Background duration probe results (path, seconds).
    Durations(Vec<(PathBuf, f64)>),
    /// Files chosen in the "add media" dialog (opened on a worker thread).
    FilesPicked(Vec<PathBuf>),
    /// Subtitle chosen in the "load subtitle" dialog (worker thread result).
    SubtitlePicked(PathBuf),
    /// Background directory scan for the playlist (`open_path` on a file).
    DirScanned {
        /// Matches `App::open_gen`; stale scans (a newer open happened) are ignored.
        gen: u64,
        dir: PathBuf,
        files: Vec<PathBuf>,
        target: PathBuf,
    },
    /// mpv finished loading a file; `stream_id` identifies the `load_path`
    /// call (late loads of a replaced file carry the old id and are ignored).
    FileLoaded {
        stream_id: Option<u64>,
        has_video: bool,
        visualizer: bool,
    },
    /// Folder chosen in the "import folder" dialog (worker thread result).
    FolderPicked(PathBuf),
    /// Folder chosen in the screenshot-location picker.
    ScreenshotDirPicked(PathBuf),
    /// Background PSD → PNG conversion finished (`source` is the playlist
    /// entry, `png` the temp file to load instead).
    PsdConverted {
        source: PathBuf,
        png: PathBuf,
        result: Result<(), String>,
    },
    /// Background RAW embedded-JPEG extraction finished (`source` is the
    /// playlist entry, `jpg` the temp preview file to load instead).
    RawPreviewReady {
        source: PathBuf,
        jpg: PathBuf,
        orientation: u16,
        result: Result<(), String>,
    },
    /// Audio tracks of the current file changed (file load / track cycle).
    Tracks(TrackList),
    /// Windows: Explorer selection changed while a preview is open (Quick Look
    /// style follow: switch the preview to the newly clicked file).
    #[cfg(windows)]
    ExplorerSelection(PathBuf),
    /// Windows: the native title bar menu asked to open a file / folder.
    #[cfg(windows)]
    TitlebarImport { folder: bool },
    /// Command line received from the resident agent (IPC forward or tray).
    #[cfg(windows)]
    AgentLine(String),
    /// A screenshot write attempt finished (`path`, whether a non-empty file appeared).
    ScreenshotSaved { path: PathBuf, ok: bool },
    Shutdown,
}

/// Called by libmpv (from its render thread) whenever a new frame is ready.
pub unsafe extern "C" fn render_update_cb(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let wake = &*(ctx as *const RenderWake);
    wake.dirty.store(true, Ordering::Release);
    let _ = wake.proxy.send_event(UserEvent::MpvUpdate);
}

pub struct App {
    api: Arc<MpvApi>,
    cli: CliOptions,
    player: Option<Player>,
    pump: Option<EventPump>,
    window: Option<Arc<Window>>,
    painter: Option<Box<dyn Painter>>,
    wake: Box<RenderWake>,
    pump_proxy: Option<EventLoopProxy<UserEvent>>,
    /// Proxy usable from background threads (duration probing).
    ui_proxy: EventLoopProxy<UserEvent>,
    started: bool,
    closing: bool,
    initial_file: Option<PathBuf>,
    video_size: Option<(u32, u32)>,
    /// Size of a programmatic resize (peek window creation / promotion) so the
    /// matching `Resized` event is not treated as user input.
    programmatic_size: Option<(u32, u32)>,
    fullscreen: bool,
    /// Sidebar visibility saved when entering fullscreen (restored on exit).
    sidebar_on_exit_fullscreen: Option<bool>,
    focused: bool,
    cursor_visible: bool,
    last_activity: Instant,
    ctrl_down: bool,
    auto_close_deadline: Option<Instant>,
    maximized_before_fullscreen: bool,
    /// X11/GNOME does not reliably restore the windowed inner size on
    /// fullscreen exit (the window ends up maximized / 731 px tall), so the
    /// pre-fullscreen size is remembered and restored once the WM settles.
    #[cfg(not(windows))]
    pre_fullscreen_size: Option<(u32, u32)>,
    #[cfg(not(windows))]
    windowed_restore_at: Option<Instant>,

    // ---- playlist ----
    playlist: Vec<PlaylistItem>,
    current: Option<usize>,
    playlist_scroll: usize,
    sidebar_visible: bool,
    sort_desc: bool,
    loop_mode: LoopMode,
    speed_idx: usize,
    speed: f64,
    /// Incremented on every `open_path`; background dir scans carry the value
    /// they were started for and are dropped if it changed in the meantime.
    open_gen: u64,

    // ---- HUD state ----
    hud_mode: HudMode,
    settings_open: bool,
    settings_sel: usize,
    hwdec_choice: usize,
    /// Quick-seek step in seconds (← / → keys).
    seek_step: f64,
    /// The control bar / sidebar is currently on screen.
    hud_visible: bool,
    /// Sidebar is drawn right now (hud visible && enabled && fits).
    sidebar_shown: bool,
    hud_last_ass: Option<String>,
    /// `time_pos` last drawn into the overlay (adaptive HUD refresh throttle).
    hud_time: Option<f64>,
    /// Last periodic (150 ms tick) overlay refresh.
    last_tick_refresh: Instant,
    cursor: Option<(f64, f64)>,
    hover: Option<Hit>,
    /// Preview-window mouse press on bare video (click = play/pause, drag = move window).
    peek_press: Option<(f32, f32)>,
    dragging_seek: bool,
    drag_pos: Option<f64>,
    last_seek_sent: Instant,
    dragging_volume: bool,
    /// Settings-panel numeric row whose mini slider is being dragged (2/3).
    dragging_setting: Option<usize>,
    last_volume_sent: Instant,
    last_wheel_nav: Instant,
    time_pos: Option<f64>,
    duration: Option<f64>,
    paused: bool,
    /// mpv reached EOF with keep-open and is resting on the last frame.
    eof_reached: bool,
    /// Last observed mpv `eof-reached` (edge detector for `on_eof`).
    eof_latched: bool,
    /// Stream id of the most recent `load_path` call.
    expected_stream: Option<u64>,
    /// The current file's load has completed (its sidecars are in, and only
    /// now may `eof-reached` be trusted — right after a `loadfile` mpv can
    /// still report the previous file's EOF).
    file_ready: bool,
    volume: f64,
    muted: bool,
    always_on_top: bool,
    toast: Option<(String, Instant)>,
    /// Last `video-margin-ratio-right` sent to mpv (reserves the sidebar area
    /// so the picture is letterboxed inside the video area, not under it).
    video_margin: f32,
    /// `force-window=yes` was sent so the empty-state welcome / logo has a
    /// video output to composite the OSD overlay onto before any file plays.
    idle_vo: bool,
    /// Last accepted `osd-overlay` push (throttles the audio visualizer).
    last_hud_push: Instant,

    // ---- quick preview / resident agent / history ----
    /// Borderless Quick Look style preview window is active.
    peek_mode: bool,
    /// Running as the resident tray agent (Windows `--agent`).
    agent: bool,
    /// Record opened files into "最近播放" (default off, persisted).
    history_enabled: bool,
    /// Windows: allow multiple independent player windows (default off, persisted).
    multi_window: bool,
    /// Windows: resident Space quick-preview agent enabled (default on, persisted).
    space_preview_enabled: bool,
    /// Custom screenshot folder (empty = default `Pictures\Glintova`, persisted).
    screenshot_dir: String,
    /// UI language preference ("system"/"zh"/"en", persisted).
    language: String,
    /// Active resolved UI language (from `language`).
    lang: Lang,
    /// "最近播放" entries, newest first (empty while history is off).
    history: Vec<PathBuf>,
    /// Sidebar currently shows the history list instead of the playlist.
    history_view: bool,
    /// Brand-logo import menu ("导入文件…" / "导入文件夹…") is open.
    import_menu: bool,
    /// Current file has no video track (audio-only): draw the visualizer scene.
    audio_only: bool,
    /// mpv's native `audio-visualizer` is active (then no overlay scene).
    mpv_visualizer: bool,
    /// Audio tracks of the current file (for the「音轨」settings row / cycle).
    audio_tracks: TrackList,
    /// Clockwise rotation applied to the current RAW preview (degrees); reset
    /// to zero before loading any other file.
    raw_rotation: u16,
    /// Temp files (PSD / RAW fallback conversions) to remove once mpv lets go.
    temp_files: Vec<PathBuf>,
    /// PSD source already sent through the fallback conversion for this load.
    psd_attempted: Option<PathBuf>,
}

impl App {
    pub fn new(
        api: Arc<MpvApi>,
        cli: CliOptions,
        wake_proxy: EventLoopProxy<UserEvent>,
        pump_proxy: EventLoopProxy<UserEvent>,
    ) -> Self {
        let initial_file = cli.path.clone();
        let hwdec_choice = HWDEC_CHOICES
            .iter()
            .position(|(key, _, _)| *key == cli.hwdec.as_str())
            .unwrap_or(0);
        let initial_volume = cli.volume.unwrap_or(100.0);
        let initial_muted = cli.mute;
        let ui_proxy = wake_proxy.clone();
        let prefs = store::load_prefs();
        let history = if prefs.history_enabled { store::load_history() } else { Vec::new() };
        let language = if i18n::PREF_VALUES.contains(&prefs.language.as_str()) {
            prefs.language.clone()
        } else {
            "system".to_string()
        };
        let lang = i18n::resolve(&language);
        let agent = cli.agent;
        Self {
            api,
            cli,
            player: None,
            pump: None,
            window: None,
            painter: None,
            wake: Box::new(RenderWake {
                proxy: wake_proxy,
                dirty: AtomicBool::new(false),
            }),
            pump_proxy: Some(pump_proxy),
            ui_proxy,
            started: false,
            closing: false,
            initial_file,
            video_size: None,
            programmatic_size: None,
            fullscreen: false,
            sidebar_on_exit_fullscreen: None,
            focused: true,
            cursor_visible: true,
            last_activity: Instant::now(),
            ctrl_down: false,
            auto_close_deadline: None,
            maximized_before_fullscreen: false,
            #[cfg(not(windows))]
            pre_fullscreen_size: None,
            #[cfg(not(windows))]
            windowed_restore_at: None,
            playlist: Vec::new(),
            current: None,
            playlist_scroll: 0,
            sidebar_visible: true,
            sort_desc: false,
            loop_mode: LoopMode::List,
            speed_idx: SPEED_DEFAULT_IDX,
            speed: SPEEDS[SPEED_DEFAULT_IDX],
            open_gen: 0,
            hud_mode: HudMode::Auto,
            settings_open: false,
            settings_sel: 0,
            hwdec_choice,
            seek_step: 5.0,
            hud_visible: false,
            sidebar_shown: false,
            hud_last_ass: None,
            hud_time: None,
            last_tick_refresh: Instant::now() - Duration::from_secs(1),
            cursor: None,
            hover: None,
            peek_press: None,
            dragging_seek: false,
            drag_pos: None,
            last_seek_sent: Instant::now() - Duration::from_secs(1),
            dragging_volume: false,
            dragging_setting: None,
            last_volume_sent: Instant::now() - Duration::from_secs(1),
            last_wheel_nav: Instant::now() - Duration::from_secs(1),
            time_pos: None,
            duration: None,
            paused: false,
            eof_reached: false,
            eof_latched: false,
            expected_stream: None,
            file_ready: false,
            volume: initial_volume,
            muted: initial_muted,
            always_on_top: false,
            toast: None,
            video_margin: 0.0,
            idle_vo: false,
            last_hud_push: Instant::now() - Duration::from_secs(1),
            peek_mode: false,
            agent,
            history_enabled: prefs.history_enabled,
            multi_window: prefs.multi_window,
            space_preview_enabled: prefs.space_preview_enabled,
            screenshot_dir: prefs.screenshot_dir,
            language,
            lang,
            history,
            history_view: false,
            import_menu: false,
            audio_only: false,
            mpv_visualizer: false,
            audio_tracks: TrackList::default(),
            raw_rotation: 0,
            temp_files: Vec::new(),
            psd_attempted: None,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn start_engine(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let opts = PlayerOptions {
            hwdec: hwdec_engine_value(&self.cli.hwdec).to_string(),
            log_level: if self.cli.log_file.is_some() {
                // Verbosity can be raised for debugging: GLINTOVA_MPV_LOG_LEVEL=v
                Some(std::env::var("GLINTOVA_MPV_LOG_LEVEL").unwrap_or_else(|_| "info".to_string()))
            } else {
                None
            },
        };
        let player = match Player::new(Arc::clone(&self.api), &opts) {
            Ok(p) => p,
            Err(e) => {
                self.fatal(event_loop, &format!("Failed to start the playback engine.\n\n{e}"));
                return false;
            }
        };

        let log_on = self.cli.log_file.is_some();
        let proxy = self.pump_proxy.take().expect("pump proxy created once");
        let pump = player.spawn_event_pump(move |ev| match ev {
            PlayerEvent::VideoSize(w, h) => {
                let _ = proxy.send_event(UserEvent::VideoSize(w, h));
            }
            PlayerEvent::Shutdown => {
                let _ = proxy.send_event(UserEvent::Shutdown);
            }
            PlayerEvent::FileLoaded { stream_id, has_video, visualizer } => {
                if log_on {
                    write_line(format_args!(
                        "media loaded (has_video={has_video}, mpv visualizer={visualizer})"
                    ));
                }
                let _ = proxy.send_event(UserEvent::FileLoaded {
                    stream_id,
                    has_video,
                    visualizer,
                });
            }
            PlayerEvent::EndFile { reason, error } => {
                if log_on {
                    write_line(format_args!(
                        "end of file: reason={}, error={}",
                        describe_end_reason(reason),
                        error
                    ));
                }
                // STOP / QUIT are consequences of switching files or shutting
                // down; only natural end and failures drive the playlist.
                if reason == MPV_END_FILE_REASON_EOF || reason == MPV_END_FILE_REASON_ERROR {
                    let _ = proxy.send_event(UserEvent::EndFile(reason));
                }
            }
            PlayerEvent::State(st) => {
                let _ = proxy.send_event(UserEvent::State(st));
            }
            PlayerEvent::Tracks(tracks) => {
                let _ = proxy.send_event(UserEvent::Tracks(tracks));
            }
            PlayerEvent::Log { level, prefix, text } => {
                if log_on {
                    write_line(format_args!("[{level}] {prefix}: {}", text.trim_end()));
                }
            }
        });
        self.player = Some(player);
        self.pump = Some(pump);
        true
    }

    // -----------------------------------------------------------------------
    // Playlist
    // -----------------------------------------------------------------------

    /// Open a file (or a folder): start playing the file that was picked and
    /// build the playlist from its directory.
    ///
    /// A picked **file** starts playing immediately; the directory is scanned
    /// on a background thread (`UserEvent::DirScanned`) so a huge or slow
    /// (network) folder can't delay the first frame. A **folder** argument is
    /// scanned synchronously (there is no single file to prioritize).
    fn open_path(&mut self, path: &Path, play: bool) {
        if path.is_dir() {
            let files = scan_media_dir(path);
            if files.is_empty() {
                self.show_toast(tr(self.lang, "文件夹里没有可播放的媒体文件", "No playable media in this folder"));
                return;
            }
            self.sort_desc = false;
            self.playlist = files
                .iter()
                .map(|p| PlaylistItem { path: p.clone(), name: file_display_name(p), duration: None })
                .collect();
            self.playlist_scroll = 0;
            self.spawn_probe(self.playlist.iter().map(|it| it.path.clone()).collect());
            log!("playlist: {} items from {}", self.playlist.len(), path.display());
            if play {
                self.play_index(0);
            }
            return;
        }

        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let target = path.to_path_buf();
        self.open_gen = self.open_gen.wrapping_add(1);
        let gen = self.open_gen;
        self.sort_desc = false;
        self.playlist = vec![PlaylistItem {
            path: target.clone(),
            name: file_display_name(&target),
            duration: None,
        }];
        self.playlist_scroll = 0;
        if play {
            self.play_index(0);
        }
        self.spawn_dir_scan(gen, dir, target);
    }

    fn spawn_dir_scan(&self, gen: u64, dir: PathBuf, target: PathBuf) {
        let proxy = self.ui_proxy.clone();
        let _ = std::thread::Builder::new()
            .name("glintova-scan".to_string())
            .spawn(move || {
                let files = scan_media_dir(&dir);
                let _ = proxy.send_event(UserEvent::DirScanned { gen, dir, files, target });
            });
    }

    fn on_dir_scanned(&mut self, gen: u64, dir: PathBuf, files: Vec<PathBuf>, target: PathBuf) {
        if gen != self.open_gen {
            return; // a newer open_path superseded this scan
        }
        let cur_path = self.current.and_then(|c| self.playlist.get(c)).map(|it| it.path.clone());
        let cur_dur = self.current.and_then(|c| self.playlist.get(c)).and_then(|it| it.duration);
        // Anything the user added while the scan was running (Ctrl+O, drag &
        // drop) is not part of the directory listing — keep it after the scan.
        let scanned: std::collections::HashSet<&Path> = files.iter().map(|p| p.as_path()).collect();
        let extras: Vec<PlaylistItem> = self
            .playlist
            .iter()
            .filter(|it| it.path != target && !scanned.contains(it.path.as_path()))
            .cloned()
            .collect();

        let mut playlist: Vec<PlaylistItem> = Vec::with_capacity(files.len() + 1 + extras.len());
        for p in files {
            let is_cur = cur_path.as_ref().map(|c| *c == p).unwrap_or(false);
            playlist.push(PlaylistItem {
                duration: if is_cur { cur_dur } else { None },
                name: file_display_name(&p),
                path: p,
            });
        }
        // The picked file is normally in the scan; if it wasn't recognized as
        // media (odd extension) keep it at the top like the old code did.
        if !playlist.iter().any(|it| it.path == target) {
            playlist.insert(
                0,
                PlaylistItem {
                    path: target.clone(),
                    name: file_display_name(&target),
                    duration: cur_dur,
                },
            );
        }
        playlist.extend(extras);
        self.playlist = playlist;
        self.current = cur_path.and_then(|c| self.playlist.iter().position(|it| it.path == c));
        self.playlist_scroll = 0;
        self.ensure_current_visible();
        log!("playlist: {} items from {}", self.playlist.len(), dir.display());
        self.spawn_probe(self.playlist.iter().map(|it| it.path.clone()).collect());
        self.refresh_hud(true);
    }

    fn spawn_probe(&self, paths: Vec<PathBuf>) {
        // Images have no timeline to probe (mpv reports GIF durations itself).
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| !is_image_path(p)).collect();
        if paths.is_empty() {
            return;
        }
        let proxy = self.ui_proxy.clone();
        let _ = std::thread::Builder::new()
            .name("glintova-probe".to_string())
            .spawn(move || {
                let mut batch: Vec<(PathBuf, f64)> = Vec::new();
                for p in paths {
                    if let Some(d) = probe_duration(&p) {
                        batch.push((p, d));
                    }
                    if batch.len() >= 24
                        && proxy.send_event(UserEvent::Durations(std::mem::take(&mut batch))).is_err()
                    {
                        return;
                    }
                }
                if !batch.is_empty() {
                    let _ = proxy.send_event(UserEvent::Durations(batch));
                }
            });
    }

    fn ensure_current_visible(&mut self) {
        let Some(i) = self.current else { return };
        let Some((_, h)) = self.logical_size() else { return };
        let vis = overlay::sidebar_visible_rows(h);
        if i < self.playlist_scroll {
            self.playlist_scroll = i;
        } else if i >= self.playlist_scroll + vis {
            self.playlist_scroll = i + 1 - vis;
        }
        let max_scroll = self.playlist.len().saturating_sub(vis);
        self.playlist_scroll = self.playlist_scroll.min(max_scroll);
    }

    /// Load playlist entry `i` into mpv and update the window title.
    fn play_index(&mut self, i: usize) {
        let Some(item) = self.playlist.get(i) else { return };
        let path = item.path.clone();
        let name = item.name.clone();
        let dur_hint = item.duration;
        self.current = Some(i);
        self.load_file(&path, &name);
        if self.duration.is_none() {
            self.duration = dur_hint;
        }
        self.ensure_current_visible();
        log!("play index {i}: {name}");
        self.refresh_hud(true);
    }

    fn load_file(&mut self, path: &Path, name: &str) {
        let is_temp = self.temp_files.iter().any(|p| p == path);
        if !is_temp {
            // A fresh user-visible file: earlier temp conversions can go.
            self.psd_attempted = None;
            self.cleanup_temp_files();
        }
        // Camera RAW never reaches mpv directly: extract the embedded JPEG
        // preview in the background (culling flow, see `raw.rs`).
        if !is_temp && raw::is_raw_path(path) {
            self.load_raw_preview(path, name);
            return;
        }
        if !is_temp && self.raw_rotation != 0 {
            if let Some(p) = self.player.as_ref() {
                let _ = p.set_property("video-rotate", "0");
            }
            self.raw_rotation = 0;
        }
        let Some(player) = self.player.as_ref() else {
            return;
        };
        match player.load_path(path) {
            Ok(id) => {
                log!("opening {}", path.display());
                self.expected_stream = Some(id);
                self.file_ready = false;
                self.video_size = None;
                self.programmatic_size = None;
                self.time_pos = Some(0.0);
                self.duration = None;
                self.paused = false;
                self.eof_reached = false;
                self.eof_latched = false;
                self.dragging_seek = false;
                self.drag_pos = None;
                self.hud_last_ass = None;
                self.import_menu = false;
                self.audio_only = false;
                self.mpv_visualizer = false;
                self.audio_tracks = TrackList::default();
                self.last_activity = Instant::now();
                if let Some(w) = &self.window {
                    if self.peek_mode {
                        w.set_title(&format!("{name} - {}", tr(self.lang, "预览", "Preview")));
                    } else {
                        w.set_title(&format!("{name} - Glintova"));
                    }
                    w.request_redraw();
                }
                if !is_temp {
                    self.record_history(path);
                }
            }
            Err(e) => {
                log!("cannot load file: {e}");
                self.expected_stream = None;
                self.file_ready = false;
                self.show_toast(format!("{}: {name}", tr(self.lang, "无法打开", "Cannot open")));
            }
        }
    }

    /// Best-effort removal of temp PSD conversions; files mpv still holds
    /// (Windows locks open files) stay queued for the next attempt / shutdown.
    fn cleanup_temp_files(&mut self) {
        self.temp_files.retain(|p| std::fs::remove_file(p).is_err());
    }

    /// mpv rejected the file. PSD goes through a bundled fallback decoder once
    /// (its merged composite is re-encoded as PNG); everything else takes the
    /// normal error path.
    fn on_playback_error(&mut self, item: &PlaylistItem) {
        if !self.temp_files.contains(&item.path)
            && is_psd_path(&item.path)
            && self.psd_attempted.as_deref() != Some(item.path.as_path())
        {
            self.psd_attempted = Some(item.path.clone());
            log!("psd: engine decoder failed, trying fallback for {}", item.path.display());
            self.spawn_psd_fallback(item.path.clone());
            return;
        }
        self.fail_playback(&item.name);
    }

    /// Report a file that could not be played and move on like the playlist
    /// does at EOF (or rest at the end if it was the last item).
    fn fail_playback(&mut self, name: &str) {
        log!("playback error: {name}");
        self.show_toast(format!("{}: {name}", tr(self.lang, "无法播放", "Cannot play")));
        let n = self.playlist.len();
        match self.current {
            Some(c) if c + 1 < n => self.play_index(c + 1),
            _ => {
                self.eof_reached = true;
                self.paused = true;
            }
        }
    }

    fn spawn_psd_fallback(&self, source: PathBuf) {
        let proxy = self.ui_proxy.clone();
        let _ = std::thread::Builder::new()
            .name("glintova-psd".to_string())
            .spawn(move || {
                let (png, result) = match create_temp_file("psd", "png") {
                    Ok((path, file)) => {
                        let r = convert_psd_to_png_file(&source, file);
                        if r.is_err() {
                            let _ = std::fs::remove_file(&path);
                        }
                        (path, r)
                    }
                    Err(e) => (
                        std::env::temp_dir().join(format!("glintova-psd-{}-none.png", std::process::id())),
                        Err(format!("create temp preview: {e}")),
                    ),
                };
                let _ = proxy.send_event(UserEvent::PsdConverted { source, png, result });
            });
    }

    /// Show a RAW file through its embedded JPEG preview: stop whatever mpv
    /// was playing, reset the display state, and extract the preview on a
    /// worker thread (`UserEvent::RawPreviewReady` continues the load).
    fn load_raw_preview(&mut self, path: &Path, name: &str) {
        if self.raw_rotation != 0 {
            if let Some(p) = self.player.as_ref() {
                let _ = p.set_property("video-rotate", "0");
            }
            self.raw_rotation = 0;
        }
        if let Some(p) = &self.player {
            p.stop_and_release();
        }
        log!("opening {} (raw embedded preview)", path.display());
        self.expected_stream = None;
        self.file_ready = false;
        self.video_size = None;
        self.programmatic_size = None;
        self.time_pos = None;
        self.duration = None;
        self.paused = false;
        self.eof_reached = false;
        self.eof_latched = false;
        self.dragging_seek = false;
        self.drag_pos = None;
        self.hud_last_ass = None;
        self.import_menu = false;
        self.audio_only = false;
        self.mpv_visualizer = false;
        self.audio_tracks = TrackList::default();
        self.last_activity = Instant::now();
        if let Some(w) = &self.window {
            if self.peek_mode {
                w.set_title(&format!("{name} - {}", tr(self.lang, "预览", "Preview")));
            } else {
                w.set_title(&format!("{name} - Glintova"));
            }
            w.request_redraw();
        }
        self.record_history(path);
        self.spawn_raw_preview(path.to_path_buf());
    }

    fn spawn_raw_preview(&self, source: PathBuf) {
        let proxy = self.ui_proxy.clone();
        let _ = std::thread::Builder::new()
            .name("glintova-raw".to_string())
            .spawn(move || {
                let (jpg, result, orientation) = match create_temp_file("raw", "jpg") {
                    Ok((path, mut file)) => {
                        let mut orientation = 1u16;
                        let r = match raw::extract_preview(&source) {
                            Ok(preview) => {
                                orientation = preview.orientation;
                                use std::io::Write;
                                file.write_all(&preview.jpeg)
                                    .map_err(|e| format!("write temp preview: {e}"))
                            }
                            Err(e) => Err(e),
                        };
                        if r.is_err() {
                            let _ = std::fs::remove_file(&path);
                        }
                        (path, r, orientation)
                    }
                    Err(e) => (
                        std::env::temp_dir()
                            .join(format!("glintova-raw-{}-none.jpg", std::process::id())),
                        Err(format!("create temp preview: {e}")),
                        1u16,
                    ),
                };
                let _ = proxy.send_event(UserEvent::RawPreviewReady {
                    source,
                    jpg,
                    orientation,
                    result,
                });
            });
    }

    fn next_track(&mut self) {
        let n = self.playlist.len();
        if n == 0 {
            return;
        }
        let i = match self.current {
            Some(c) => (c + 1) % n,
            None => 0,
        };
        self.play_index(i);
    }

    fn prev_track(&mut self) {
        let n = self.playlist.len();
        if n == 0 {
            return;
        }
        let i = match self.current {
            Some(0) | None => n - 1,
            Some(c) => c - 1,
        };
        self.play_index(i);
    }

    /// EOF handling: loop modes and playlist advance.
    fn on_eof(&mut self) {
        let n = self.playlist.len();
        let Some(cur) = self.current else { return };
        // An animated GIF is a tiny looping clip: in the looping modes it
        // repeats itself instead of hopping to the next playlist entry.
        if self.loop_mode != LoopMode::Off
            && self.playlist.get(cur).map(|it| is_gif_path(&it.path)).unwrap_or(false)
        {
            log!("end of file (eof), animated GIF replays");
            self.restart_current();
            self.refresh_hud(true);
            return;
        }
        log!("end of file (eof), loop mode: {}", self.loop_mode.label(self.lang));
        match self.loop_mode {
            LoopMode::One => self.restart_current(),
            LoopMode::List => {
                if n <= 1 {
                    // Single item: restart in place. Reloading the same file
                    // would drop manually loaded subtitle tracks.
                    self.restart_current();
                } else {
                    let next = (cur + 1) % n;
                    self.play_index(next);
                }
            }
            LoopMode::Off => {
                if cur + 1 < n {
                    self.play_index(cur + 1);
                } else {
                    // rest on the last frame; Space restarts from the beginning
                    self.eof_reached = true;
                    self.paused = true;
                }
            }
        }
        self.refresh_hud(true);
    }

    /// Seek back to the start of the current file without reloading it.
    fn restart_current(&mut self) {
        if let Some(p) = &self.player {
            let _ = p.command(&["seek", "0", "absolute"]);
            let _ = p.set_property("pause", "no");
        }
        self.eof_reached = false;
        self.paused = false;
        self.time_pos = Some(0.0);
    }

    fn clear_playlist(&mut self) {
        if let Some(c) = self.current {
            if let Some(it) = self.playlist.get(c).cloned() {
                self.playlist = vec![it];
                self.current = Some(0);
            }
        } else {
            self.playlist.clear();
        }
        self.playlist_scroll = 0;
        log!("playlist cleared, {} left", self.playlist.len());
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn sort_playlist(&mut self) {
        self.sort_desc = !self.sort_desc;
        let cur_path = self.current.and_then(|c| self.playlist.get(c)).map(|it| it.path.clone());
        self.playlist.sort_by(|a, b| {
            let an = a.name.to_lowercase();
            let bn = b.name.to_lowercase();
            if self.sort_desc { bn.cmp(&an) } else { an.cmp(&bn) }
        });
        if let Some(p) = cur_path {
            if let Some(i) = self.playlist.iter().position(|it| it.path == p) {
                self.current = Some(i);
                self.ensure_current_visible();
            }
        }
        log!("playlist sorted {}", if self.sort_desc { "desc" } else { "asc" });
        self.refresh_hud(true);
    }

    fn refresh_playlist(&mut self) {
        for it in self.playlist.iter_mut() {
            it.duration = None;
        }
        let paths: Vec<PathBuf> = self.playlist.iter().map(|it| it.path.clone()).collect();
        self.spawn_probe(paths);
        self.show_toast(tr(self.lang, "已刷新时长", "Durations refreshed"));
    }

    /// Append picked files to the playlist; start the first one if idle.
    fn add_files(&mut self, files: Vec<PathBuf>) {
        let mut first_new: Option<usize> = None;
        let mut new_paths: Vec<PathBuf> = Vec::new();
        for f in files {
            if !f.is_file() || !is_media_path(&f) {
                continue;
            }
            if let Some(i) = self.playlist.iter().position(|it| it.path == f) {
                if first_new.is_none() {
                    first_new = Some(i);
                }
                continue;
            }
            let name = file_display_name(&f);
            self.playlist.push(PlaylistItem { path: f.clone(), name, duration: None });
            if first_new.is_none() {
                first_new = Some(self.playlist.len() - 1);
            }
            new_paths.push(f);
        }
        // One background probe thread for the whole batch (it batches its
        // `Durations` events), not one thread per picked file.
        if !new_paths.is_empty() {
            self.spawn_probe(new_paths);
        }
        if let Some(i) = first_new {
            // Imports are reflected in the playlist view (not history).
            self.history_view = false;
            self.sidebar_visible = true;
            self.playlist_scroll = 0;
            if self.current.is_none() {
                self.play_index(i);
            } else {
                self.ensure_current_visible();
                self.refresh_hud(true);
            }
        }
    }

    /// Empty-state「打开」menu / Windows title bar menu action: "打开文件…" or
    /// "打开文件夹…" (append to the playlist and show it in the sidebar).
    fn import_from_menu(&mut self, files: bool) {
        self.history_view = false;
        self.sidebar_visible = true;
        self.playlist_scroll = 0;
        if files {
            self.pick_and_add();
        } else {
            self.pick_and_add_folder();
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn pick_and_add_folder(&mut self) {
        let start = self.current_path().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let title = tr(self.lang, "打开文件夹", "Open Folder");
        let proxy = self.ui_proxy.clone();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new().set_title(title);
            if let Some(d) = start {
                if d.is_dir() {
                    dlg = dlg.set_directory(d);
                }
            }
            if let Some(folder) = dlg.pick_folder() {
                let _ = proxy.send_event(UserEvent::FolderPicked(folder));
            }
        });
    }

    /// Append every supported file in `folder` to the playlist.
    fn import_folder(&mut self, folder: &Path) {
        let files = scan_media_dir(folder);
        if files.is_empty() {
            log!("import folder: no media in {}", folder.display());
            self.show_toast(tr(self.lang, "文件夹里没有可播放的媒体文件", "No playable media in this folder"));
            self.mark_activity();
            self.refresh_hud(true);
            return;
        }
        log!("import folder: {} files from {}", files.len(), folder.display());
        self.add_files(files);
        self.refresh_hud(true);
    }

    fn toggle_open_menu(&mut self) {
        self.import_menu = !self.import_menu;
        if self.import_menu {
            self.settings_open = false;
        }
        log!("import menu: {}", if self.import_menu { "open" } else { "closed" });
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// The native dialog blocks its calling thread until the user answers, so
    /// it runs on a worker thread: blocking the winit loop would freeze the
    /// window, and GNOME turns a silent client into a "not responding" prompt.
    fn pick_and_add(&mut self) {
        let start = self.current_path().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let title = tr(self.lang, "打开文件", "Open File");
        let filter = tr(self.lang, "媒体 / 图片 / RAW", "Media / Images / RAW");
        let proxy = self.ui_proxy.clone();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new()
                .set_title(title)
                .add_filter(filter, MEDIA_EXTS)
                .add_filter("All files", &["*"]);
            if let Some(d) = start {
                if d.is_dir() {
                    dlg = dlg.set_directory(d);
                }
            }
            let files = dlg.pick_files().unwrap_or_default();
            if !files.is_empty() {
                let _ = proxy.send_event(UserEvent::FilesPicked(files));
            }
        });
    }

    // -----------------------------------------------------------------------
    // External subtitles
    // -----------------------------------------------------------------------

    /// Run once mpv reports the current file as loaded. mpv's built-in
    /// `sub-auto` only works for files opened by path, and our media comes
    /// through `glintova://`, so same-directory subtitles are discovered and
    /// added here instead (`sidecar_subtitles`).
    fn on_file_loaded(&mut self) {
        let Some(path) = self.current.and_then(|c| self.playlist.get(c)).map(|it| it.path.clone())
        else {
            return;
        };
        let subs = sidecar_subtitles(&path);
        if subs.is_empty() {
            return;
        }
        let Some(player) = self.player.as_ref() else {
            return;
        };
        for (i, sub) in subs.iter().enumerate() {
            // The best candidate becomes the active track; the rest are added
            // unselected so `V` can cycle through all of them.
            let flags = if i == 0 { "select" } else { "auto" };
            let p = sub.to_string_lossy();
            if let Err(e) = player.command(&["sub-add", &p, flags]) {
                log!("sub-add failed for {}: {e}", sub.display());
            }
        }
        log!(
            "sidecar subtitles: {} found for {}",
            subs.len(),
            file_display_name(&path)
        );
        if subs.len() == 1 {
            self.show_toast(format!(
                "{}: {}",
                tr(self.lang, "已加载字幕", "Subtitle loaded"),
                file_display_name(&subs[0])
            ));
        } else {
            self.show_toast(format!(
                "{} {} {}",
                tr(self.lang, "已加载", "Loaded"),
                subs.len(),
                tr(self.lang, "条同名字幕", "matching subtitles")
            ));
        }
        self.refresh_hud(true);
    }

    /// Load one subtitle file into the current media (`sub-add … select`).
    fn load_subtitle_file(&mut self, path: &Path) {
        if self.current.is_none() {
            self.show_toast(tr(self.lang, "先打开一个媒体文件", "Open a media file first"));
            return;
        }
        if !path.is_file() {
            self.show_toast(tr(self.lang, "字幕文件不存在", "Subtitle file not found"));
            return;
        }
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let p = path.to_string_lossy();
        match player.command(&["sub-add", &p, "select"]) {
            Ok(()) => {
                log!("subtitle loaded: {}", path.display());
                self.show_toast(format!(
                    "{}: {}",
                    tr(self.lang, "已加载字幕", "Subtitle loaded"),
                    file_display_name(path)
                ));
            }
            Err(e) => {
                log!("sub-add failed for {}: {e}", path.display());
                self.show_toast(tr(self.lang, "字幕加载失败", "Failed to load subtitle"));
            }
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn pick_and_load_subtitle(&mut self) {
        let title = tr(self.lang, "加载字幕", "Load Subtitle");
        let filter = tr(self.lang, "字幕文件", "Subtitle files");
        let mut dlg = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter, SUBTITLE_EXTS)
            .add_filter("All files", &["*"]);
        if let Some(dir) = self
            .current
            .and_then(|c| self.playlist.get(c))
            .and_then(|it| it.path.parent().map(|p| p.to_path_buf()))
        {
            dlg = dlg.set_directory(dir);
        }
        // Worker thread: see `pick_and_add`.
        let proxy = self.ui_proxy.clone();
        std::thread::spawn(move || {
            if let Some(path) = dlg.pick_file() {
                let _ = proxy.send_event(UserEvent::SubtitlePicked(path));
            }
        });
    }

    /// `V`: cycle through subtitle tracks (off → each loaded subtitle → off).
    fn cycle_subtitle(&mut self) {
        if let Some(p) = &self.player {
            let _ = p.command(&["cycle", "sub"]);
            log!("subtitle track cycled");
        }
        self.mark_activity();
        self.refresh_hud(false);
    }

    // -----------------------------------------------------------------------
    // Recent history ("最近播放")
    // -----------------------------------------------------------------------

    fn prefs(&self) -> store::Prefs {
        store::Prefs {
            history_enabled: self.history_enabled,
            multi_window: self.multi_window,
            space_preview_enabled: self.space_preview_enabled,
            screenshot_dir: self.screenshot_dir.clone(),
            language: self.language.clone(),
        }
    }

    /// Settings row「语言 / Language」: cycle System → 中文 → English.
    fn cycle_language(&mut self, delta: i32) {
        let cur = i18n::PREF_VALUES
            .iter()
            .position(|&v| v == self.language.as_str())
            .unwrap_or(0) as i32;
        let next = (cur + if delta < 0 { -1 } else { 1 }).rem_euclid(i18n::PREF_VALUES.len() as i32)
            as usize;
        self.language = i18n::PREF_VALUES[next].to_string();
        self.lang = i18n::resolve(&self.language);
        store::save_prefs(&self.prefs());
        log!("language: {}", self.language);
        #[cfg(windows)]
        crate::agent::refresh_tray_language();
        let label = i18n::pref_label(self.lang, &self.language);
        self.show_toast(format!("{}: {label}", tr(self.lang, "语言", "Language")));
    }

    /// Settings row「截图保存位置」: pick a folder for future screenshots.
    fn pick_screenshot_dir(&mut self) {
        let cur = store::resolve_screenshot_dir(&self.screenshot_dir);
        let title = tr(self.lang, "选择截图保存位置", "Choose Screenshot Folder");
        let proxy = self.ui_proxy.clone();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new().set_title(title);
            if cur.is_dir() {
                dlg = dlg.set_directory(&cur);
            }
            if let Some(dir) = dlg.pick_folder() {
                let _ = proxy.send_event(UserEvent::ScreenshotDirPicked(dir));
            }
        });
    }

    /// Settings row「设为默认播放器」(Windows): register ProgID + Capabilities
    /// under HKCU and open the system Default Apps page so the user can pick
    /// Glintova (Windows has no API to set UserChoice silently).
    #[cfg(windows)]
    fn register_default_player(&mut self) {
        match crate::assoc::register() {
            Ok(()) => {
                log!("default player: capabilities registered");
                match crate::assoc::open_default_apps_settings() {
                    Ok(()) => self.show_toast(tr(
                        self.lang,
                        "已注册，请在系统「默认应用」中选择 Glintova",
                        "Registered — choose Glintova in Default Apps",
                    )),
                    Err(e) => {
                        log!("default player: settings page failed: {e}");
                        self.show_toast(tr(
                            self.lang,
                            "已注册，请手动打开 设置 → 默认应用",
                            "Registered — open Settings → Default apps",
                        ));
                    }
                }
            }
            Err(e) => {
                log!("default player: register failed: {e}");
                self.show_toast(tr(self.lang, "设为默认播放器失败", "Failed to set default player"));
            }
        }
    }

    fn record_history(&mut self, path: &Path) {
        if !self.history_enabled {
            return;
        }
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if store::push_history(&mut self.history, &abs) {
            store::save_history(&self.history);
        }
    }

    fn set_history_enabled(&mut self, on: bool) {
        self.history_enabled = on;
        if on {
            self.history = store::load_history();
            if let Some(p) = self.current_path() {
                self.record_history(&p);
            }
        } else {
            self.history.clear();
            store::clear_history();
            if self.history_view {
                self.history_view = false;
                self.playlist_scroll = 0;
            }
        }
        store::save_prefs(&self.prefs());
        log!("play history: {}", if on { "on" } else { "off" });
    }

    fn clear_history(&mut self) {
        self.history.clear();
        store::clear_history();
        self.playlist_scroll = 0;
        log!("history cleared");
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn toggle_history_view(&mut self) {
        self.history_view = !self.history_view;
        self.playlist_scroll = 0;
        if self.history_view {
            self.sidebar_visible = true;
            if !self.history_enabled {
                self.show_toast(tr(
                    self.lang,
                    "播放历史未开启，可在设置中开启",
                    "Play history is off — enable it in Settings",
                ));
            }
        }
        log!("sidebar view: {}", if self.history_view { "history" } else { "playlist" });
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// Clock icon: open the history view, or — when it is already showing —
    /// close it and hide the sidebar entirely (video-only main window).
    fn toggle_history_sidebar(&mut self) {
        if self.sidebar_visible && self.history_view {
            self.sidebar_visible = false;
            self.history_view = false;
            self.playlist_scroll = 0;
            log!("sidebar view: hidden");
            self.mark_activity();
            self.refresh_hud(true);
        } else {
            self.history_view = true;
            self.playlist_scroll = 0;
            self.sidebar_visible = true;
            if !self.history_enabled {
                self.show_toast(tr(
                    self.lang,
                    "播放历史未开启，可在设置中开启",
                    "Play history is off — enable it in Settings",
                ));
            }
            log!("sidebar view: history");
            self.mark_activity();
            self.refresh_hud(true);
        }
    }

    /// Screenshot button: ask mpv to write the current video frame as a
    /// lossless, native-resolution PNG (`video` flag = no subtitles/OSD) into
    /// the configured screenshot folder (default `Pictures\Glintova`). Nothing
    /// runs while playing — the command and the short file watcher only exist
    /// for this one click.
    fn take_screenshot(&mut self) {
        let Some(player) = &self.player else { return };
        if self.video_size.is_none() {
            self.show_toast(tr(self.lang, "当前没有画面可截图", "Nothing to capture on screen"));
            self.mark_activity();
            self.refresh_hud(true);
            return;
        }
        let Some(media) = self.current.and_then(|i| self.playlist.get(i)).map(|it| it.path.clone())
        else {
            return;
        };
        let dir = store::resolve_screenshot_dir(&self.screenshot_dir);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log!("screenshot: cannot create {}: {e}", dir.display());
            self.show_toast(tr(
                self.lang,
                "截图失败：无法创建保存文件夹",
                "Screenshot failed: cannot create folder",
            ));
            self.mark_activity();
            self.refresh_hud(true);
            return;
        }
        let stem = media.file_stem().and_then(|s| s.to_str()).unwrap_or("screenshot");
        let mut path = dir.join(format!("{stem}_screenshot_1.png"));
        for n in 2..=9999 {
            if !path.exists() {
                break;
            }
            path = dir.join(format!("{stem}_screenshot_{n}.png"));
        }
        let Some(path_str) = path.to_str() else {
            self.show_toast(tr(self.lang, "截图失败：路径无效", "Screenshot failed: invalid path"));
            return;
        };
        match player.command(&["screenshot-to-file", path_str, "video"]) {
            Ok(()) => {
                log!("screenshot: requested {}", path.display());
                let proxy = self.ui_proxy.clone();
                let watch = path.clone();
                let _ = std::thread::Builder::new()
                    .name("glintova-shot".to_string())
                    .spawn(move || {
                        let mut ok = false;
                        for _ in 0..40 {
                            std::thread::sleep(Duration::from_millis(75));
                            if std::fs::metadata(&watch).map(|m| m.len() > 0).unwrap_or(false) {
                                ok = true;
                                break;
                            }
                        }
                        let _ = proxy.send_event(UserEvent::ScreenshotSaved { path: watch, ok });
                    });
            }
            Err(e) => {
                log!("screenshot: command failed: {e}");
                self.show_toast(tr(self.lang, "截图失败", "Screenshot failed"));
            }
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    #[cfg(windows)]
    fn set_space_preview(&mut self, on: bool, event_loop: &ActiveEventLoop) {
        self.space_preview_enabled = on;
        store::save_prefs(&self.prefs());
        if on {
            crate::agent::ensure_always_on(self.agent);
            log!("space preview: on");
        } else {
            crate::agent::set_autostart(false);
            if self.agent {
                log!("space preview: off (agent exiting)");
                self.begin_shutdown(event_loop);
                return;
            }
            crate::agent::stop_agent();
            log!("space preview: off");
        }
    }

    // -----------------------------------------------------------------------
    // Quick preview ("peek") + resident agent
    // -----------------------------------------------------------------------

    fn current_path(&self) -> Option<PathBuf> {
        self.current.and_then(|c| self.playlist.get(c)).map(|it| it.path.clone())
    }

    fn center_window(&self, window: &Window, size: PhysicalSize<u32>) {
        let Some(mon) = window.current_monitor() else { return };
        let ms = mon.size();
        let mp = mon.position();
        let x = mp.x + ((ms.width as i64 - size.width as i64) / 2).max(0) as i32;
        let y = mp.y + ((ms.height as i64 - size.height as i64) / 2).max(0) as i32;
        window.set_outer_position(PhysicalPosition::new(x, y));
    }

    /// Enter the borderless Quick Look style preview of `path`.
    fn enter_peek(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if !path.is_file() || !is_media_path(&path) {
            return;
        }
        self.peek_mode = true;
        self.sidebar_visible = false;
        self.sidebar_shown = false;
        self.settings_open = false;
        self.import_menu = false;
        self.history_view = false;
        self.fullscreen = false;
        self.peek_press = None;
        #[cfg(windows)]
        crate::agent::ensure_selection_monitor(self.ui_proxy.clone());
        if let Some(w) = self.window.clone() {
            w.set_decorations(false);
            w.set_window_level(WindowLevel::Normal);
            w.set_title(&format!("{} - {}", file_display_name(&path), tr(self.lang, "预览", "Preview")));
            let scale = w.scale_factor();
            let phys = PhysicalSize::new(
                ((800.0 * scale) as u32).max(480),
                ((450.0 * scale) as u32).max(270),
            );
            self.programmatic_size = Some((phys.width, phys.height));
            let _ = w.request_inner_size(phys);
            self.center_window(&w, phys);
            w.set_visible(true);
            w.focus_window();
        }
        log!("peek: {}", path.display());
        self.open_path(&path, true);
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// Close the preview: stop playback, release the file handle and hide the
    /// window. A standalone `--peek` process exits; the resident agent stays.
    fn close_peek(&mut self, event_loop: &ActiveEventLoop) {
        if !self.peek_mode {
            return;
        }
        log!("peek closed");
        self.peek_mode = false;
        self.peek_press = None;
        self.stop_and_reset();
        self.sidebar_visible = true;
        if let Some(w) = &self.window {
            w.set_decorations(true);
            w.set_title("Glintova");
            w.set_visible(false);
        }
        #[cfg(windows)]
        crate::agent::refocus_last_explorer();
        if self.agent {
            log!("agent: idle (window hidden)");
            self.trim_idle_memory("agent: idle");
        } else {
            self.begin_shutdown(event_loop);
        }
    }

    /// Quick Look style follow: a different file was selected in Explorer while
    /// the preview window is open — switch the preview in place and auto-play,
    /// without stealing focus back from Explorer.
    #[cfg(windows)]
    fn follow_peek_selection(&mut self, path: PathBuf) {
        if !self.peek_mode {
            return;
        }
        let path = std::path::absolute(&path).unwrap_or(path);
        if !path.is_file() || !is_media_path(&path) {
            return;
        }
        if self.current_path().as_deref() == Some(path.as_path()) {
            return;
        }
        log!("peek follow: {}", path.display());
        self.peek_press = None;
        self.import_menu = false;
        self.settings_open = false;
        if let Some(w) = &self.window {
            w.set_title(&format!("{} - {}", file_display_name(&path), tr(self.lang, "预览", "Preview")));
        }
        self.open_path(&path, true);
        if let Some(w) = self.window.as_deref() {
            crate::titlebar::raise_no_activate(w);
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// Resident agent went idle: hand the working set back to the OS shortly
    /// after playback stops (the warm engine stays, just paged out).
    fn trim_idle_memory(&self, tag: &'static str) {
        #[cfg(windows)]
        crate::agent::trim_working_set_later(tag);
        #[cfg(not(windows))]
        let _ = tag;
    }

    /// Turn the preview window into a normal framed player window.
    fn promote_peek(&mut self) {
        if !self.peek_mode {
            return;
        }
        self.peek_mode = false;
        self.peek_press = None;
        self.sidebar_visible = true;
        if let Some(w) = self.window.clone() {
            w.set_decorations(true);
            // Fixed default player size (never fitted to the media).
            let scale = w.scale_factor();
            let phys = PhysicalSize::new(
                (1280.0 * scale).round() as u32,
                (720.0 * scale).round() as u32,
            );
            self.programmatic_size = Some((phys.width, phys.height));
            let _ = w.request_inner_size(phys);
            self.center_window(&w, phys);
        }
        if let Some(it) = self.current.and_then(|c| self.playlist.get(c)) {
            if let Some(w) = &self.window {
                w.set_title(&format!("{} - Glintova", it.name));
            }
        }
        log!("peek promoted to player window");
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// Stop playback, drop the open file and reset per-session state while the
    /// engine, render context and window stay warm.
    fn stop_and_reset(&mut self) {
        if let Some(p) = &self.player {
            p.stop_and_release();
        }
        self.expected_stream = None;
        self.file_ready = false;
        self.open_gen = self.open_gen.wrapping_add(1);
        self.playlist.clear();
        self.current = None;
        self.playlist_scroll = 0;
        self.history_view = false;
        self.import_menu = false;
        self.audio_only = false;
        self.mpv_visualizer = false;
        self.psd_attempted = None;
        self.cleanup_temp_files();
        self.time_pos = None;
        self.duration = None;
        self.paused = false;
        self.eof_reached = false;
        self.eof_latched = false;
        self.hud_visible = false;
        self.hud_last_ass = None;
        self.hud_time = None;
        self.video_size = None;
        self.programmatic_size = None;
        self.cursor = None;
        self.hover = None;
        self.peek_press = None;
        self.audio_tracks = TrackList::default();
        self.dragging_seek = false;
        self.drag_pos = None;
        self.dragging_volume = false;
        self.dragging_setting = None;
        self.toast = None;
        self.settings_open = false;
        if let Some(p) = &self.player {
            if self.video_margin != 0.0 {
                let _ = p.set_property("video-margin-ratio-right", "0.0000");
                self.video_margin = 0.0;
            }
            if self.raw_rotation != 0 {
                let _ = p.set_property("video-rotate", "0");
                self.raw_rotation = 0;
            }
        }
    }

    #[cfg(windows)]
    fn show_normal_window(&mut self) {
        if self.peek_mode {
            self.promote_peek();
        }
        self.sidebar_visible = true;
        if let Some(w) = self.window.clone() {
            w.set_decorations(true);
            w.set_visible(true);
            w.focus_window();
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    #[cfg(windows)]
    fn agent_open(&mut self, path: Option<PathBuf>) {
        self.show_normal_window();
        match path {
            Some(p) => {
                let p = std::path::absolute(&p).unwrap_or(p);
                if self.current_path().as_deref() != Some(p.as_path()) {
                    self.open_path(&p, true);
                } else if let Some(pl) = &self.player {
                    let _ = pl.set_property("pause", "no");
                }
            }
            None => {
                // No auto file dialog on launch: an idle window shows the
                // empty-state welcome and waits for logo / Ctrl+O / drag-drop.
            }
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    #[cfg(windows)]
    fn on_agent_line(&mut self, event_loop: &ActiveEventLoop, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let (cmd, rest) = match line.split_once(' ') {
            Some((c, r)) => (c, r.trim()),
            None => (line, ""),
        };
        match cmd {
            "OPEN" if !rest.is_empty() => {
                log!("agent: open {}", rest);
                self.agent_open(Some(PathBuf::from(rest)));
            }
            "OPEN" | "SHOW" => {
                log!("agent: show");
                self.agent_open(None);
            }
            "PEEK" if !rest.is_empty() => {
                let p = PathBuf::from(rest);
                if self.peek_mode && self.current_path().as_deref() == Some(p.as_path()) {
                    self.close_peek(event_loop);
                } else {
                    self.enter_peek(&p);
                }
            }
            // Liveness probe from `agent::ensure_always_on`.
            "PING" => {}
            "QUIT_DISABLE" => {
                // Tray menu "Quit and disable": remember the choice, remove
                // the logon entry and exit the resident agent.
                log!("agent: quit and disable requested");
                self.space_preview_enabled = false;
                store::save_prefs(&self.prefs());
                crate::agent::set_autostart(false);
                self.begin_shutdown(event_loop);
            }
            "QUIT" => {
                log!("agent: quit requested");
                self.begin_shutdown(event_loop);
            }
            _ => log!("agent: unknown command `{line}`"),
        }
    }

    /// Window close while running as the resident agent: release the file and
    /// go back to the hidden warm state instead of exiting.
    fn go_resident(&mut self) {
        log!("agent: window closed, staying resident");
        self.stop_and_reset();
        if let Some(w) = &self.window {
            w.set_decorations(true);
            w.set_title("Glintova");
            w.set_visible(false);
        }
        log!("agent: idle (window hidden)");
        self.trim_idle_memory("agent: idle");
    }

    // -----------------------------------------------------------------------
    // Window / playback helpers
    // -----------------------------------------------------------------------

    /// DPI scale factor of the current window (1.0 at 96 DPI / 100%).
    fn scale(&self) -> f64 {
        self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0)
    }

    /// Client size in logical pixels — the coordinate space of the overlay,
    /// hit-testing and cursor positions. The overlay is drawn by libass with
    /// `PlayResX/Y` set to this size, so 1 logical pixel maps to `scale`
    /// physical pixels on HiDPI displays.
    fn logical_size(&self) -> Option<(f32, f32)> {
        let w = self.window.as_ref()?;
        let size = w.inner_size();
        if size.width == 0 || size.height == 0 {
            return None;
        }
        let scale = w.scale_factor();
        Some(((size.width as f64 / scale) as f32, (size.height as f64 / scale) as f32))
    }

    /// Width of the progress track in logical pixels (0 without a window).
    fn track_px(&self) -> f32 {
        match self.logical_size() {
            Some((w, _)) => overlay::track_width(w, self.sidebar_shown),
            None => 0.0,
        }
    }

    fn redraw(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(painter) = self.painter.as_ref() else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.wake.dirty.store(false, Ordering::Release);
        window.pre_present_notify();
        unsafe {
            painter.render(size.width, size.height);
        }
    }

    fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        if self.fullscreen {
            // Fullscreen is video-only: hide the playlist sidebar and restore
            // the previous visibility when leaving fullscreen.
            self.sidebar_on_exit_fullscreen = Some(self.sidebar_visible);
            self.sidebar_visible = false;
            self.sidebar_shown = false;
        } else if let Some(prev) = self.sidebar_on_exit_fullscreen.take() {
            self.sidebar_visible = prev;
        }
        if let Some(w) = &self.window {
            if self.fullscreen {
                self.maximized_before_fullscreen = w.is_maximized();
                #[cfg(not(windows))]
                {
                    let s = w.inner_size();
                    if s.width > 0 && s.height > 0 {
                        self.pre_fullscreen_size = Some((s.width, s.height));
                    }
                    self.windowed_restore_at = None;
                }
                w.set_fullscreen(Some(Fullscreen::Borderless(None)));
            } else {
                let rezoom = std::mem::take(&mut self.maximized_before_fullscreen);
                w.set_fullscreen(None);
                #[cfg(windows)]
                if rezoom {
                    w.set_maximized(false);
                    w.set_maximized(true);
                }
                #[cfg(not(windows))]
                {
                    let _ = rezoom;
                    if self.pre_fullscreen_size.is_some() {
                        self.windowed_restore_at = Some(Instant::now() + Duration::from_millis(140));
                    }
                }
            }
        }
        log!("fullscreen: {}", self.fullscreen);
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn mark_activity(&mut self) {
        self.last_activity = Instant::now();
    }

    /// Space / play button / click on the picture: toggle playback. When mpv is
    /// resting at the end of the last item, play restarts it from the beginning.
    fn toggle_play(&mut self) {
        if self.current.is_none() {
            return;
        }
        if self.eof_reached {
            if let Some(p) = &self.player {
                let _ = p.command(&["seek", "0", "absolute"]);
                let _ = p.set_property("pause", "no");
            }
            self.eof_reached = false;
            self.paused = false;
            self.time_pos = Some(0.0);
            log!("play from start (was at eof)");
        } else if let Some(p) = &self.player {
            p.toggle_pause();
            self.paused = !self.paused;
            log!("toggle play -> paused={}", self.paused);
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn is_paused(&self) -> bool {
        self.paused || self.eof_reached
    }

    fn cycle_hud_mode(&mut self, forward: bool) {
        self.hud_mode = if forward { self.hud_mode.next() } else { self.hud_mode.prev() };
        log!("hud mode: {}", self.hud_mode.label(self.lang));
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
        self.settings_sel = 0;
        self.dragging_setting = None;
        if self.settings_open {
            self.import_menu = false;
        }
        log!("settings panel: {}", if self.settings_open { "open" } else { "closed" });
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn toggle_sidebar(&mut self) {
        self.sidebar_visible = !self.sidebar_visible;
        log!("playlist sidebar: {}", self.sidebar_visible);
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn cycle_loop(&mut self) {
        self.loop_mode = self.loop_mode.next();
        log!("loop mode: {}", self.loop_mode.label(self.lang));
        self.show_toast(format!(
            "{}: {}",
            tr(self.lang, "循环模式", "Loop mode"),
            self.loop_mode.label(self.lang)
        ));
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn cycle_speed(&mut self) {
        self.speed_idx = (self.speed_idx + 1) % SPEEDS.len();
        self.speed = SPEEDS[self.speed_idx];
        if let Some(p) = &self.player {
            let _ = p.set_property("speed", &format!("{:.2}", self.speed));
        }
        log!("speed: {:.2}x", self.speed);
        self.show_toast(format!("{}: {:.2}x", tr(self.lang, "播放速度", "Speed"), self.speed));
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn nudge_volume(&mut self, delta: f64) {
        self.set_volume(self.volume + delta, true);
    }

    fn set_seek_step(&mut self, v: f64) {
        let v = v.round().clamp(overlay::SEEK_STEP_MIN, overlay::SEEK_STEP_MAX);
        if (self.seek_step - v).abs() >= 0.5 {
            log!("seek step: {v:.0} s");
        }
        self.seek_step = v;
    }

    /// Apply a click / drag on the settings-panel mini slider for row `idx`
    /// (`2` = seek step, `3` = volume); `frac` is the 0..=1 knob position.
    fn apply_settings_slider(&mut self, idx: usize, frac: f64) {
        match idx {
            2 => {
                self.set_seek_step(
                    overlay::SEEK_STEP_MIN
                        + frac * (overlay::SEEK_STEP_MAX - overlay::SEEK_STEP_MIN),
                );
                self.mark_activity();
                self.refresh_hud(true);
            }
            3 => self.set_volume(frac * overlay::VOLUME_MAX as f64, true),
            _ => {}
        }
    }

    /// Set the volume (percent, 0–200). Slider drags pass `force = false` to
    /// throttle the mpv commands; the final value is flushed with `force`.
    fn set_volume(&mut self, v: f64, force: bool) {
        let v = v.round().clamp(0.0, overlay::VOLUME_MAX as f64);
        if (self.volume - v).abs() >= 0.5 {
            log!("volume: {v:.0}");
        }
        self.volume = v;
        if force || self.last_volume_sent.elapsed() >= Duration::from_millis(30) {
            self.last_volume_sent = Instant::now();
            if let Some(p) = &self.player {
                let _ = p.set_property("volume", &format!("{v:.0}"));
            }
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// Display label of audio track `i` in the active language.
    fn audio_track_label(&self, i: usize) -> String {
        let l = self.lang;
        let Some(t) = self.audio_tracks.audio.get(i) else {
            return String::new();
        };
        let base = if !t.title.trim().is_empty() {
            t.title.trim().to_string()
        } else if !t.lang.trim().is_empty() {
            i18n::lang_name(l, t.lang.trim())
        } else {
            format!("{} {}", tr(l, "音轨", "Track"), i + 1)
        };
        if t.channels.trim().is_empty() {
            base
        } else {
            format!("{base} · {}", t.channels.trim())
        }
    }

    /// Summary shown in the settings panel「音轨」row.
    fn audio_track_summary(&self) -> String {
        let n = self.audio_tracks.audio.len();
        if n == 0 {
            return tr(self.lang, "无音频", "No audio").to_string();
        }
        let i = self.audio_tracks.current.unwrap_or(0).min(n - 1);
        let base = format!("{}/{}", i + 1, n);
        let label = self.audio_track_label(i);
        if label.is_empty() {
            base
        } else {
            format!("{base} · {label}")
        }
    }

    /// Cycle the selected audio track (mpv `cycle audio`) and toast the result.
    fn cycle_audio_track(&mut self, delta: i32) {
        let n = self.audio_tracks.audio.len();
        if n == 0 {
            self.show_toast(tr(self.lang, "当前文件没有音轨", "No audio tracks in this file"));
            return;
        }
        if n == 1 {
            self.show_toast(tr(self.lang, "当前文件只有一条音轨", "Only one audio track"));
            return;
        }
        let cur = self.audio_tracks.current.unwrap_or(0).min(n - 1) as i32;
        let step = if delta < 0 { -1 } else { 1 };
        let next = (cur + step).rem_euclid(n as i32) as usize;
        let label = self.audio_track_label(next);
        if let Some(p) = &self.player {
            let dir = if step < 0 { "down" } else { "up" };
            if let Err(e) = p.command(&["cycle", "audio", dir]) {
                log!("cycle audio failed: {e}");
                return;
            }
        }
        log!("audio track -> {}/{} {}", next + 1, n, label);
        let prefix = tr(self.lang, "音轨", "Audio track");
        if label.is_empty() {
            self.show_toast(format!("{prefix} {}/{}", next + 1, n));
        } else {
            self.show_toast(format!("{prefix} {}/{}: {label}", next + 1, n));
        }
    }

    fn settings_values(&self) -> SettingsValues {
        let idx = self.hwdec_choice.min(HWDEC_CHOICES.len() - 1);
        SettingsValues {
            hwdec: hwdec_choice_label(idx, self.lang),
            hud: self.hud_mode.label(self.lang),
            seek_step: self.seek_step as f32,
            volume: self.volume.clamp(0.0, overlay::VOLUME_MAX as f64) as f32,
            mute: self.muted,
            fullscreen: self.fullscreen,
            on_top: self.always_on_top,
            audio_track: self.audio_track_summary(),
            history: self.history_enabled,
            #[cfg(windows)]
            multi_window: self.multi_window,
            #[cfg(windows)]
            space_preview: self.space_preview_enabled,
            screenshot_dir: store::resolve_screenshot_dir(&self.screenshot_dir)
                .display()
                .to_string(),
            language: i18n::pref_label(self.lang, &self.language).to_string(),
        }
    }

    fn change_setting(&mut self, idx: usize, delta: i32, event_loop: &ActiveEventLoop) {
        let _ = event_loop;
        match idx {
            0 => {
                let n = HWDEC_CHOICES.len() as i32;
                let next = (self.hwdec_choice as i32 + delta).rem_euclid(n) as usize;
                self.hwdec_choice = next;
                let (val, _, _) = HWDEC_CHOICES[next];
                let val = hwdec_engine_value(val);
                if let Some(p) = &self.player {
                    match p.set_property("hwdec", val) {
                        Ok(()) => log!("hwdec -> {val}"),
                        Err(e) => log!("hwdec change rejected: {e}"),
                    }
                }
            }
            1 => {
                self.hud_mode = if delta >= 0 { self.hud_mode.next() } else { self.hud_mode.prev() };
                log!("hud mode: {}", self.hud_mode.label(self.lang));
            }
            // Quick-seek step in whole seconds (1–30): ← / → skip this amount.
            2 => self.set_seek_step(self.seek_step + delta as f64),
            3 => {
                self.nudge_volume(delta as f64 * 5.0);
                return;
            }
            4 => {
                if let Some(p) = &self.player {
                    p.toggle_mute();
                    self.muted = !self.muted;
                }
            }
            5 => {
                self.toggle_fullscreen();
                return;
            }
            6 => {
                self.always_on_top = !self.always_on_top;
                if let Some(w) = &self.window {
                    w.set_window_level(if self.always_on_top {
                        WindowLevel::AlwaysOnTop
                    } else {
                        WindowLevel::Normal
                    });
                }
                log!("always on top: {}", self.always_on_top);
            }
            // Action row: pick a subtitle file for the current media.
            7 => self.pick_and_load_subtitle(),
            // 音轨: cycle the selected audio track.
            overlay::ROW_AUDIO_TRACK => self.cycle_audio_track(delta),
            // 播放历史: default off; turning it off clears the local history file.
            overlay::ROW_HISTORY => {
                let on = !self.history_enabled;
                self.set_history_enabled(on);
                self.show_toast(if on {
                    tr(self.lang, "播放历史：已开启", "Play history: on")
                } else {
                    tr(
                        self.lang,
                        "播放历史：已关闭，记录已清空",
                        "Play history: off, history cleared",
                    )
                });
            }
            // 多开窗口 (Windows): allow several independent player windows.
            #[cfg(windows)]
            overlay::ROW_MULTI_WINDOW => {
                self.multi_window = !self.multi_window;
                store::save_prefs(&self.prefs());
                log!("multi window: {}", self.multi_window);
                self.show_toast(if self.multi_window {
                    tr(self.lang, "多开窗口：已开启", "Multiple windows: on")
                } else {
                    tr(self.lang, "多开窗口：已关闭", "Multiple windows: off")
                });
            }
            // 空格快速预览 (Windows only): default-on resident agent; can be
            // turned off here or from the tray.
            #[cfg(windows)]
            overlay::ROW_SPACE_PREVIEW => {
                let on = !self.space_preview_enabled;
                self.set_space_preview(on, event_loop);
                self.show_toast(if on {
                    tr(self.lang, "空格快速预览：已开启", "Space quick preview: on")
                } else {
                    tr(self.lang, "空格快速预览：已关闭", "Space quick preview: off")
                });
            }
            // 截图保存位置: pick a folder for future screenshots.
            i if i == overlay::ROW_SCREENSHOT_DIR => self.pick_screenshot_dir(),
            // 设为默认播放器 (Windows only): register + open Default Apps.
            #[cfg(windows)]
            overlay::ROW_DEFAULT_PLAYER => self.register_default_player(),
            // 语言 / Language: follow system / 中文 / English.
            overlay::ROW_LANGUAGE => self.cycle_language(delta),
            _ => {}
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    /// Sidebar has something to show: playlist entries or the history view.
    fn sidebar_content(&self) -> bool {
        self.history_view || !self.playlist.is_empty()
    }

    /// Whether the overlay (control bar + sidebar) should be on screen now.
    fn hud_should_show(&self, w: f32, h: f32) -> bool {
        if self.settings_open {
            return true;
        }
        match self.hud_mode {
            HudMode::Always => true,
            HudMode::Hidden => false,
            HudMode::Auto => {
                if self.is_paused() || self.dragging_seek || self.dragging_volume {
                    return true;
                }
                if self.last_activity.elapsed() < HUD_IDLE_HIDE {
                    return true;
                }
                // Keep the controls up while the pointer rests on them.
                if let Some((x, y)) = self.cursor {
                    let has_side = self.sidebar_visible && self.sidebar_content();
                    let sbw = if has_side {
                        overlay::sidebar_w(w, true)
                    } else {
                        0.0
                    };
                    if sbw > 0.0 && x >= (w - sbw) as f64 {
                        return true;
                    }
                    if self.sidebar_content() && y >= (h - overlay::BAR_H) as f64 && x < (w - sbw) as f64 {
                        return true;
                    }
                }
                false
            }
        }
    }

    fn build_hit_ctx(&self, w: f32, h: f32) -> HitCtx {
        HitCtx {
            w,
            h,
            sidebar: self.sidebar_shown,
            hud: self.hud_visible,
            rows: if self.history_view { self.history.len() } else { self.playlist.len() },
            scroll: self.playlist_scroll,
            empty: self.current.is_none(),
            import_menu: self.import_menu,
            volume_hot: matches!(self.hover, Some(Hit::Mute) | Some(Hit::VolumeSlider(_))),
        }
    }

    /// Recompute the overlay and push it to mpv when it changed.
    fn refresh_hud(&mut self, force: bool) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let size = window.inner_size();
        let (wp, hp) = (size.width, size.height);
        if wp == 0 || hp == 0 {
            return;
        }
        // Overlay coordinates are logical pixels; libass scales them up to the
        // physical output, so the UI keeps its apparent size on HiDPI screens.
        let scale = window.scale_factor();
        let w = ((wp as f64 / scale).round() as u32).max(1);
        let h = ((hp as f64 / scale).round() as u32).max(1);
        let visible = self.hud_should_show(w as f32, h as f32);
        let empty = self.current.is_none();
        if empty && !self.idle_vo {
            self.idle_vo = true;
            match player.set_property("force-window", "yes") {
                Ok(()) => log!("empty state: idle video output enabled"),
                Err(e) => log!("force-window (idle): {e}"),
            }
        }
        let sidebar_on = visible
            && self.sidebar_visible
            && self.sidebar_content()
            && overlay::sidebar_w(w as f32, true) > 0.0;
        let toast_active = self
            .toast
            .as_ref()
            .map(|(_, t)| t.elapsed() < Duration::from_millis(TOAST_MS))
            .unwrap_or(false);
        if !toast_active {
            self.toast = None;
        }
        let vis_rows = overlay::sidebar_visible_rows(h as f32);
        let view_len = if self.history_view { self.history.len() } else { self.playlist.len() };
        let max_scroll = view_len.saturating_sub(vis_rows);
        let scroll = self.playlist_scroll.min(max_scroll);
        self.sidebar_shown = sidebar_on;

        // Keep the picture inside the video area (left of the sidebar).
        let margin = if sidebar_on {
            overlay::sidebar_w(w as f32, true) / w as f32
        } else {
            0.0
        };
        if (margin - self.video_margin).abs() > 0.0004 {
            match player.set_property("video-margin-ratio-right", &format!("{margin:.4}")) {
                Ok(()) => self.video_margin = margin,
                // transient "event queue full" etc. — retried on the next refresh
                Err(e) => log!("video margin rejected: {e}"),
            }
        }

        let audio_scene = self.audio_only && !empty;
        // The audio visualizer animates from time_pos. Each `osd-overlay`
        // completion wakes the event pump, which samples a new time_pos and
        // would schedule the next push (~250 Hz feedback loop), so animated
        // frames are capped to ~22 fps; paused frames are static and free.
        if audio_scene
            && !self.mpv_visualizer
            && !self.is_paused()
            && !force
            && self.last_hud_push.elapsed() < Duration::from_millis(55)
        {
            return;
        }
        let payload: Option<String> = if visible || empty || toast_active || audio_scene {
            let values = self.settings_values();
            let rows: Vec<PlaylistRow> = self
                .playlist
                .iter()
                .map(|it| PlaylistRow { name: &it.name, duration: it.duration })
                .collect();
            let hist_names: Vec<String> = self.history.iter().map(|p| file_display_name(p)).collect();
            let history_rows: Vec<PlaylistRow> = hist_names
                .iter()
                .map(|n| PlaylistRow { name: n.as_str(), duration: None })
                .collect();
            let title = self
                .current
                .and_then(|c| self.playlist.get(c))
                .map(|it| it.name.clone())
                .unwrap_or_default();
            let state = HudState {
                w,
                h,
                time_pos: self.time_pos,
                duration: self.duration,
                paused: self.is_paused(),
                hud_visible: visible && !empty,
                settings_open: self.settings_open,
                settings_sel: self.settings_sel,
                values: &values,
                sidebar_visible: sidebar_on && !empty,
                playlist: &rows,
                history: &history_rows,
                history_view: self.history_view,
                history_enabled: self.history_enabled,
                current: self.current,
                scroll,
                hover: self.hover,
                seek_preview: if self.dragging_seek { self.drag_pos } else { None },
                speed: self.speed as f32,
                loop_active: self.loop_mode != LoopMode::Off,
                loop_one: self.loop_mode == LoopMode::One,
                muted: self.muted,
                volume: self.volume as f32,
                toast: self.toast.as_ref().map(|(m, _)| m.as_str()),
                empty,
                import_menu: self.import_menu,
                audio_only: audio_scene,
                mpv_visualizer: self.mpv_visualizer,
                title: &title,
                lang: self.lang,
            };
            Some(overlay::build_hud(&state))
        } else {
            None
        };

        if !force && self.hud_visible == visible && self.hud_last_ass == payload {
            self.hud_time = self.time_pos;
            return;
        }
        let was_visible = self.hud_visible;
        let res = match &payload {
            Some(s) => player.osd_overlay(HUD_ID, w, h, Some(s)),
            None => player.osd_overlay(HUD_ID, w, h, None),
        };
        match res {
            Ok(()) => {
                self.hud_visible = visible;
                self.hud_last_ass = payload;
                self.hud_time = self.time_pos;
                self.last_hud_push = Instant::now();
            }
            Err(e) => {
                if force || was_visible != visible {
                    log!("osd-overlay: {e}");
                }
            }
        }
        window.request_redraw();
    }

    // -----------------------------------------------------------------------
    // Mouse / keyboard
    // -----------------------------------------------------------------------

    fn on_mouse_press(&mut self, event_loop: &ActiveEventLoop) {
        let Some((cx, cy)) = self.cursor else {
            return;
        };
        let Some((w, h)) = self.logical_size() else {
            return;
        };
        let (cx, cy) = (cx as f32, cy as f32);
        self.mark_activity();

        if self.settings_open {
            if let Some(i) = overlay::settings_hit(w, h, cx, cy) {
                self.settings_sel = i;
                if let Some(frac) = overlay::settings_slider_hit(w, h, i, cx, cy) {
                    // Numeric rows: clicking on the mini slider jumps straight
                    // to that position (left = smaller, right = larger) and
                    // dragging keeps adjusting it.
                    self.dragging_setting = Some(i);
                    self.apply_settings_slider(i, frac);
                } else {
                    self.change_setting(i, 1, event_loop);
                }
            } else {
                // Clicking outside the rows dismisses the panel.
                self.toggle_settings();
            }
            return;
        }

        // An open import menu swallows the click: items act, anything else
        // just closes the menu.
        if self.import_menu {
            let ctx = self.build_hit_ctx(w, h);
            match overlay::hit_test(&ctx, cx, cy) {
                Some(Hit::ImportFile) => {
                    self.import_menu = false;
                    self.import_from_menu(true);
                }
                Some(Hit::ImportFolder) => {
                    self.import_menu = false;
                    self.import_from_menu(false);
                }
                _ => {
                    self.import_menu = false;
                    self.refresh_hud(true);
                }
            }
            return;
        }

        let ctx = self.build_hit_ctx(w, h);
        let Some(hit) = overlay::hit_test(&ctx, cx, cy) else {
            if self.peek_mode {
                // Preview window: defer the click to mouse release so a drag
                // can move the borderless window instead.
                self.peek_press = Some((cx, cy));
            } else {
                // Click on the bare picture toggles play / pause.
                self.toggle_play();
            }
            return;
        };
        match hit {
            Hit::Settings => self.toggle_settings(),
            Hit::PlaylistToggle => {
                if self.history_view {
                    self.history_view = false;
                    self.playlist_scroll = 0;
                    self.refresh_hud(true);
                } else {
                    self.toggle_sidebar();
                }
            }
            Hit::HistoryToggle => self.toggle_history_sidebar(),
            Hit::Screenshot => self.take_screenshot(),
            Hit::OpenButton => self.toggle_open_menu(),
            Hit::ImportFile => {
                self.import_menu = false;
                self.import_from_menu(true);
            }
            Hit::ImportFolder => {
                self.import_menu = false;
                self.import_from_menu(false);
            }
            Hit::MenuBlank => {
                self.import_menu = false;
                self.refresh_hud(true);
            }
            Hit::PlayPause => self.toggle_play(),
            Hit::Prev => self.prev_track(),
            Hit::Next => self.next_track(),
            Hit::Loop => self.cycle_loop(),
            Hit::Speed => self.cycle_speed(),
            Hit::Fullscreen => self.toggle_fullscreen(),
            Hit::Mute => {
                if let Some(p) = &self.player {
                    p.toggle_mute();
                    self.muted = !self.muted;
                }
                self.mark_activity();
                self.refresh_hud(true);
            }
            Hit::Seek(frac) => {
                self.dragging_seek = true;
                if let Some(dur) = self.duration {
                    let target = frac * dur;
                    self.drag_pos = Some(target);
                    self.last_seek_sent = Instant::now();
                    if let Some(p) = &self.player {
                        let _ = p.command(&["seek", &format!("{target:.3}"), "absolute"]);
                    }
                }
                self.refresh_hud(true);
            }
            Hit::VolumeSlider(frac) => {
                self.dragging_volume = true;
                self.hover = Some(Hit::VolumeSlider(frac));
                self.set_volume(frac * overlay::VOLUME_MAX as f64, true);
            }
            Hit::Row(i) => {
                if self.history_view {
                    if let Some(p) = self.history.get(i).cloned() {
                        self.open_path(&p, true);
                    }
                } else {
                    self.play_index(i);
                }
            }
            Hit::SidebarAdd => {
                if self.history_view {
                    self.history_view = false;
                    self.playlist_scroll = 0;
                }
                self.pick_and_add();
            }
            Hit::SidebarRefresh => {
                if self.history_view {
                    self.history_view = false;
                    self.playlist_scroll = 0;
                }
                self.refresh_playlist();
            }
            Hit::SidebarSort => {
                if self.history_view {
                    self.history_view = false;
                    self.playlist_scroll = 0;
                }
                self.sort_playlist();
            }
            Hit::SidebarClear => {
                if self.history_view {
                    self.clear_history();
                } else {
                    self.clear_playlist();
                }
            }
            Hit::BarBlank | Hit::SidebarBlank => {}
        }
    }

    fn on_mouse_release(&mut self) {
        if self.dragging_setting.take().is_some() {
            return;
        }
        if self.dragging_volume {
            self.dragging_volume = false;
            // flush a value that was held back by the drag throttle
            self.set_volume(self.volume, true);
        }
        if self.peek_press.take().is_some() {
            // Preview-window click without a drag: play / pause.
            self.toggle_play();
            return;
        }
        if !self.dragging_seek {
            return;
        }
        self.dragging_seek = false;
        if let (Some(target), Some(p)) = (self.drag_pos.take(), self.player.as_ref()) {
            let _ = p.command(&["seek", &format!("{target:.3}"), "absolute"]);
        }
        self.mark_activity();
        self.refresh_hud(true);
    }

    fn on_key(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) {
        if event.state != ElementState::Pressed || event.repeat {
            return;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        log!("key pressed: {code:?}");
        self.mark_activity();

        // Settings panel navigation takes precedence over the global bindings.
        if self.settings_open {
            match code {
                KeyCode::Escape | KeyCode::KeyS => {
                    self.toggle_settings();
                    return;
                }
                KeyCode::ArrowUp => {
                    let n = overlay::SETTING_COUNT;
                    self.settings_sel = (self.settings_sel + n - 1) % n;
                    self.refresh_hud(true);
                    return;
                }
                KeyCode::ArrowDown => {
                    self.settings_sel = (self.settings_sel + 1) % overlay::SETTING_COUNT;
                    self.refresh_hud(true);
                    return;
                }
                KeyCode::ArrowLeft => {
                    self.change_setting(self.settings_sel, -1, event_loop);
                    return;
                }
                KeyCode::ArrowRight | KeyCode::Enter | KeyCode::NumpadEnter => {
                    self.change_setting(self.settings_sel, 1, event_loop);
                    return;
                }
                KeyCode::Space => {
                    self.toggle_settings();
                    return;
                }
                _ => {}
            }
        }

        // Esc closes the empty-state import menu first.
        if self.import_menu && code == KeyCode::Escape {
            self.import_menu = false;
            log!("import menu: closed");
            self.refresh_hud(true);
            return;
        }

        // Quick-preview window: Space / Esc close it, Enter promotes it to a
        // normal player window, ← / → step through the same folder.
        if self.peek_mode {
            match code {
                KeyCode::Space | KeyCode::Escape => {
                    self.close_peek(event_loop);
                    return;
                }
                KeyCode::Enter | KeyCode::NumpadEnter => {
                    self.promote_peek();
                    return;
                }
                KeyCode::ArrowLeft => {
                    self.prev_track();
                    return;
                }
                KeyCode::ArrowRight => {
                    self.next_track();
                    return;
                }
                _ => {}
            }
        }

        match code {
            // Space is play / pause. While paused, pressing Space starts the
            // quick-preview playback (the default, browser-like mode).
            KeyCode::Space | KeyCode::KeyP => self.toggle_play(),
            KeyCode::Escape => {
                if self.fullscreen {
                    self.toggle_fullscreen();
                }
            }
            KeyCode::KeyS => self.toggle_settings(),
            KeyCode::KeyL => self.toggle_sidebar(),
            KeyCode::KeyR => self.toggle_history_view(),
            KeyCode::Tab | KeyCode::KeyH => self.cycle_hud_mode(true),
            KeyCode::KeyF | KeyCode::F11 => self.toggle_fullscreen(),
            KeyCode::ArrowLeft => {
                if let Some(p) = &self.player {
                    p.seek_relative(-self.seek_step);
                }
            }
            KeyCode::ArrowRight => {
                if let Some(p) = &self.player {
                    p.seek_relative(self.seek_step);
                }
            }
            KeyCode::ArrowUp => self.nudge_volume(5.0),
            KeyCode::ArrowDown => self.nudge_volume(-5.0),
            KeyCode::KeyM => {
                if let Some(p) = &self.player {
                    p.toggle_mute();
                    self.muted = !self.muted;
                }
            }
            KeyCode::Home => {
                if let Some(p) = &self.player {
                    let _ = p.command(&["seek", "0", "absolute"]);
                }
                self.eof_reached = false;
            }
            KeyCode::PageDown => self.next_track(),
            KeyCode::PageUp => self.prev_track(),
            KeyCode::KeyV => self.cycle_subtitle(),
            KeyCode::KeyA => self.cycle_audio_track(1),
            KeyCode::KeyO if self.ctrl_down => self.pick_and_add(),
            _ => {}
        }
        let _ = event_loop;
        self.refresh_hud(false);
    }

    fn on_mouse_wheel(&mut self, delta: &MouseScrollDelta) {
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, y) => -*y,
            MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 40.0,
        };
        if dy == 0.0 {
            return;
        }
        let Some((w, h)) = self.logical_size() else { return };
        let sbw = overlay::sidebar_w(w, self.sidebar_shown);
        let over_sidebar = sbw > 0.0
            && self.cursor.map(|(x, _)| x as f32 >= w - sbw).unwrap_or(false);
        if over_sidebar {
            let vis = overlay::sidebar_visible_rows(h);
            let view_len = if self.history_view { self.history.len() } else { self.playlist.len() };
            let max_scroll = view_len.saturating_sub(vis);
            let step = dy.round() as i32;
            let next = (self.playlist_scroll as i32 + step).clamp(0, max_scroll as i32) as usize;
            if next != self.playlist_scroll {
                self.playlist_scroll = next;
                self.mark_activity();
                self.refresh_hud(true);
            }
            return;
        }
        // Wheel over the video area: previous / next track (debounced so one
        // notch on a free-spinning wheel doesn't skip several items).
        if self.settings_open || self.current.is_none() {
            return;
        }
        if self.last_wheel_nav.elapsed() >= Duration::from_millis(250) {
            self.last_wheel_nav = Instant::now();
            self.mark_activity();
            // `dy < 0` = wheel up = earlier item (same as scrolling the list up).
            if dy < 0.0 {
                self.prev_track();
            } else {
                self.next_track();
            }
        }
    }

    /// Tear everything down in the only safe order:
    /// stop events → free render context → terminate mpv core (closes streams
    /// and file handles) → drop window.
    fn cleanup(&mut self) {
        if let Some(p) = self.player.as_ref() {
            p.request_quit();
        }
        if let Some(pump) = self.pump.take() {
            pump.stop_and_join();
        }
        if let Some(mut painter) = self.painter.take() {
            unsafe { painter.release() };
        }
        if let Some(mut player) = self.player.take() {
            player.shutdown();
        }
        self.cleanup_temp_files();
        self.window.take();
    }

    fn begin_shutdown(&mut self, event_loop: &ActiveEventLoop) {
        if self.closing {
            return;
        }
        self.closing = true;
        log!("closing window: stopping engine and releasing file handles");
        self.cleanup();
        event_loop.exit();
    }

    fn fatal(&mut self, event_loop: &ActiveEventLoop, msg: &str) {
        log!("fatal: {msg}");
        self.cleanup();
        let _ = rfd::MessageDialog::new()
            .set_title("Glintova")
            .set_description(msg)
            .set_level(rfd::MessageLevel::Error)
            .show();
        event_loop.exit();
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
        if let Some(ms) = self.cli.auto_close_ms {
            self.auto_close_deadline = Some(Instant::now() + Duration::from_millis(ms));
        }

        if !self.start_engine(event_loop) {
            return;
        }

        let wake_ctx = (&*self.wake as *const RenderWake) as *mut c_void;
        let Some(player) = self.player.as_ref() else {
            return;
        };
        // The resident agent starts hidden; a `--peek` launch opens without
        // flashing a framed window first.
        let start_hidden = self.agent || (self.cli.peek && self.initial_file.is_some());
        let (window, painter) = match painter::create_surface(
            event_loop,
            Arc::clone(&self.api),
            player,
            self.cli.force_gl,
            self.cli.ten_bit,
            !start_hidden,
            render_update_cb,
            wake_ctx,
        ) {
            Ok(v) => v,
            Err(e) => {
                self.fatal(event_loop, &format!("Failed to create the video window.\n\n{e}"));
                return;
            }
        };
        self.window = Some(Arc::clone(&window));
        self.painter = Some(painter);
        #[cfg(windows)]
        crate::titlebar::install(&window, self.ui_proxy.clone());
        // Space quick preview is a core feature: force the resident agent on
        // at every launch (no opt-in, self-heals autostart / agent process).
        #[cfg(windows)]
        crate::agent::ensure_always_on(self.agent);

        if self.agent {
            #[cfg(windows)]
            crate::agent::start(self.ui_proxy.clone());
            log!("agent: ready (warm engine)");
            self.trim_idle_memory("agent: ready");
            return;
        }
        if self.cli.peek {
            if let Some(file) = self.initial_file.take() {
                self.cli.peek = false;
                self.enter_peek(&file);
                if let Some(deadline) = self.auto_close_deadline {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                }
                return;
            }
        }

        // No file argument: stay on the empty-state welcome window (no file
        // dialog pops up on launch; open via the「打开」button, titlebar menu,
        // Ctrl+O or drag).
        if let Some(file) = self.initial_file.take() {
            self.open_path(&file, true);
        }

        if let Some(p) = self.player.as_ref() {
            if let Some(v) = self.cli.volume {
                let _ = p.set_property("volume", &format!("{v}"));
            }
            if self.cli.mute {
                let _ = p.set_property("mute", "yes");
            }
            if let Some(s) = self.cli.start {
                let _ = p.command(&["seek", &format!("{s}"), "absolute"]);
            }
        }

        self.mark_activity();
        self.refresh_hud(true);
        window.request_redraw();
        if let Some(deadline) = self.auto_close_deadline {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::MpvUpdate => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            UserEvent::VideoSize(w, h) => {
                log!("video size: {w}x{h}");
                // The window never resizes to fit the media; only remember the
                // displayed size (rotated RAW previews swap width/height).
                let (vw, vh) = if self.raw_rotation % 180 == 90 {
                    (h, w)
                } else {
                    (w, h)
                };
                self.video_size = Some((vw, vh));
            }
            UserEvent::State(st) => {
                let prev_paused = self.paused;
                let prev_volume = self.volume;
                let prev_muted = self.muted;
                let prev_duration = self.duration;
                if let Some(t) = st.time_pos {
                    self.time_pos = Some(t);
                }
                if let Some(d) = st.duration {
                    if d > 0.0 {
                        self.duration = Some(d);
                        if let Some(c) = self.current {
                            if let Some(it) = self.playlist.get_mut(c) {
                                if it.duration.is_none() {
                                    it.duration = Some(d);
                                }
                            }
                        }
                    }
                }
                self.paused = st.paused;
                if !self.dragging_volume {
                    self.volume = st.volume;
                }
                self.muted = st.muted;
                if !st.paused && self.eof_reached && !st.eof_reached {
                    // playback resumed (e.g. Loop One restart): clear the flag
                    self.eof_reached = false;
                }
                // With keep-open=yes mpv does not emit END_FILE at the end: it
                // raises the `eof-reached` property and rests on the last frame.
                // Only trust it once the current file is loaded: until mpv
                // processes a `loadfile` it still reports the replaced file's
                // EOF, which would otherwise advance the playlist twice.
                if st.eof_reached && self.file_ready && !self.eof_latched {
                    self.eof_latched = true;
                    self.on_eof();
                } else if !st.eof_reached {
                    self.eof_latched = false;
                }
                // Adaptive HUD throttle: the pump samples ~20 Hz, but the
                // overlay is only rebuilt when the rendered picture would
                // actually change — a discrete state flipped, the displayed
                // second ticked, or the progress knob moved >= 0.5 px.
                let mut dirty = prev_paused != self.paused
                    || (prev_volume - self.volume).abs() > 0.01
                    || prev_muted != self.muted
                    || prev_duration != self.duration
                    // Audio-only visualizer animates from time_pos: refresh on
                    // every sample while playing (still ~20 Hz, text overlay only).
                    || (self.audio_only && self.current.is_some() && !self.paused);
                if let Some(t) = self.time_pos {
                    match self.hud_time {
                        Some(drawn) => {
                            let second = (t as i64) != (drawn as i64);
                            let frac_delta = match self.duration {
                                Some(d) if d > 0.0 => (t - drawn).abs() / d,
                                _ => 1.0,
                            };
                            if second || frac_delta * self.track_px() as f64 >= 0.5 {
                                dirty = true;
                            }
                        }
                        None => dirty = true,
                    }
                }
                if dirty {
                    self.refresh_hud(false);
                }
            }
            UserEvent::DirScanned { gen, dir, files, target } => {
                self.on_dir_scanned(gen, dir, files, target);
            }
            UserEvent::FileLoaded { stream_id, has_video, visualizer } => {
                if stream_id.is_some() && stream_id == self.expected_stream {
                    self.file_ready = true;
                    self.audio_only = !has_video;
                    self.mpv_visualizer = visualizer && !has_video;
                    if !has_video {
                        log!(
                            "audio-only file: {}",
                            if self.mpv_visualizer {
                                "mpv spectrum visualizer"
                            } else {
                                "mpv has no spectrum visualizer, using overlay equalizer"
                            }
                        );
                    }
                    self.on_file_loaded();
                    self.refresh_hud(true);
                } else {
                    log!(
                        "ignoring stale file-loaded event (got {stream_id:?}, expected {:?})",
                        self.expected_stream
                    );
                }
            }
            UserEvent::FolderPicked(folder) => self.import_folder(&folder),
            UserEvent::ScreenshotDirPicked(dir) => {
                self.screenshot_dir = dir.to_string_lossy().into_owned();
                store::save_prefs(&self.prefs());
                log!("screenshot dir: {}", dir.display());
                self.show_toast(tr(self.lang, "截图保存位置已更新", "Screenshot folder updated"));
                self.mark_activity();
                self.refresh_hud(true);
            }
            UserEvent::PsdConverted { source, png, result } => {
                let still_current = self
                    .current
                    .and_then(|c| self.playlist.get(c))
                    .map(|it| it.path == source)
                    .unwrap_or(false);
                match result {
                    Ok(()) if still_current => {
                        log!("psd fallback: converted {} -> {}", source.display(), png.display());
                        self.temp_files.push(png.clone());
                        let name = self
                            .current
                            .and_then(|c| self.playlist.get(c))
                            .map(|it| it.name.clone())
                            .unwrap_or_else(|| file_display_name(&source));
                        self.load_file(&png, &name);
                    }
                    Ok(()) => {
                        let _ = std::fs::remove_file(&png);
                    }
                    Err(e) => {
                        log!("psd fallback failed for {}: {e}", source.display());
                        if still_current {
                            let name = self
                                .current
                                .and_then(|c| self.playlist.get(c))
                                .map(|it| it.name.clone())
                                .unwrap_or_else(|| file_display_name(&source));
                            self.fail_playback(&name);
                        }
                    }
                }
                self.refresh_hud(true);
            }
            UserEvent::RawPreviewReady { source, jpg, orientation, result } => {
                let still_current = self
                    .current
                    .and_then(|c| self.playlist.get(c))
                    .map(|it| it.path == source)
                    .unwrap_or(false);
                match result {
                    Ok(()) if still_current => {
                        let degrees = exif_rotation_deg(orientation);
                        log!(
                            "raw preview: {} (orientation {} -> rotate {} deg)",
                            source.display(),
                            orientation,
                            degrees
                        );
                        self.temp_files.push(jpg.clone());
                        let name = self
                            .current
                            .and_then(|c| self.playlist.get(c))
                            .map(|it| it.name.clone())
                            .unwrap_or_else(|| file_display_name(&source));
                        self.load_file(&jpg, &name);
                        if degrees != 0 {
                            if let Some(p) = &self.player {
                                if let Err(e) = p.set_property("video-rotate", &degrees.to_string()) {
                                    log!("raw preview: video-rotate rejected: {e}");
                                }
                            }
                            self.raw_rotation = degrees;
                        }
                    }
                    Ok(()) => {
                        let _ = std::fs::remove_file(&jpg);
                    }
                    Err(e) => {
                        log!("raw preview failed for {}: {e}", source.display());
                        if still_current {
                            let name = self
                                .current
                                .and_then(|c| self.playlist.get(c))
                                .map(|it| it.name.clone())
                                .unwrap_or_else(|| file_display_name(&source));
                            self.fail_playback(&name);
                        }
                    }
                }
                self.refresh_hud(true);
            }
            UserEvent::Tracks(tracks) => {
                if tracks != self.audio_tracks {
                    self.audio_tracks = tracks;
                    log!("audio tracks: {}", self.audio_track_summary());
                    self.refresh_hud(true);
                }
            }
            #[cfg(windows)]
            UserEvent::ExplorerSelection(path) => {
                if self.peek_mode {
                    self.follow_peek_selection(path);
                }
            }
            #[cfg(windows)]
            UserEvent::TitlebarImport { folder } => self.import_from_menu(!folder),
            UserEvent::EndFile(reason) => {
                if self.closing {
                    return;
                }
                if reason == MPV_END_FILE_REASON_EOF {
                    self.on_eof();
                } else if reason == MPV_END_FILE_REASON_ERROR {
                    if let Some(item) = self.current.and_then(|c| self.playlist.get(c)).cloned() {
                        self.on_playback_error(&item);
                    }
                    self.refresh_hud(true);
                }
            }
            UserEvent::Durations(batch) => {
                for (p, d) in batch {
                    if let Some(it) = self.playlist.iter_mut().find(|it| it.path == p) {
                        it.duration = Some(d);
                    }
                }
                self.refresh_hud(false);
            }
            UserEvent::FilesPicked(files) => self.add_files(files),
            UserEvent::SubtitlePicked(path) => self.load_subtitle_file(&path),
            UserEvent::ScreenshotSaved { path, ok } => {
                if ok {
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(tr(self.lang, "截图", "Screenshot"));
                    log!("screenshot saved: {} ({size} bytes)", path.display());
                    self.show_toast(format!("{}: {name}", tr(self.lang, "截图已保存", "Screenshot saved")));
                } else {
                    log!("screenshot failed: {}", path.display());
                    self.show_toast(tr(self.lang, "截图失败", "Screenshot failed"));
                }
                self.mark_activity();
                self.refresh_hud(true);
            }
            #[cfg(windows)]
            UserEvent::AgentLine(line) => self.on_agent_line(event_loop, &line),
            UserEvent::Shutdown => self.begin_shutdown(event_loop),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.peek_mode {
                    self.close_peek(event_loop);
                } else if self.agent {
                    self.go_resident();
                } else {
                    self.begin_shutdown(event_loop);
                }
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    return;
                }
                if self.programmatic_size == Some((size.width, size.height)) {
                    self.programmatic_size = None;
                }
                if let Some(painter) = self.painter.as_mut() {
                    unsafe { painter.resize(size.width, size.height) };
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
                // layout depends on size (sidebar visibility, rows, bar)
                self.hud_last_ass = None;
                self.refresh_hud(true);
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.hud_last_ass = None;
                self.refresh_hud(true);
            }
            WindowEvent::KeyboardInput { event, .. } => self.on_key(event_loop, &event),
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.ctrl_down = s.control_key() || s.super_key();
            }
            WindowEvent::DroppedFile(path) => {
                if is_subtitle_path(&path) {
                    self.load_subtitle_file(&path);
                } else if path.is_file() && is_media_path(&path) {
                    if let Some(i) = self.playlist.iter().position(|it| it.path == path) {
                        self.play_index(i);
                    } else {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.to_string_lossy().into_owned());
                        self.playlist.push(PlaylistItem { path: path.clone(), name, duration: None });
                        let i = self.playlist.len() - 1;
                        self.spawn_probe(vec![path]);
                        self.play_index(i);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.on_mouse_wheel(&delta),
            WindowEvent::CursorMoved { position, .. } => {
                // Cursor positions arrive in physical pixels; the overlay works
                // in logical pixels (see `logical_size`).
                let scale = self.scale();
                let lx = (position.x / scale) as f32;
                let ly = (position.y / scale) as f32;
                self.cursor = Some((lx as f64, ly as f64));
                if !self.cursor_visible {
                    if let Some(w) = &self.window {
                        w.set_cursor_visible(true);
                    }
                    self.cursor_visible = true;
                }
                // Preview window: dragging the picture far enough moves the
                // borderless window (short clicks stay play / pause).
                if self.peek_mode {
                    if let Some((sx, sy)) = self.peek_press {
                        let dx = lx - sx;
                        let dy = ly - sy;
                        if dx * dx + dy * dy > 36.0 {
                            self.peek_press = None;
                            if let Some(w) = self.window.clone() {
                                let _ = w.drag_window();
                            }
                            return;
                        }
                    }
                }
                self.last_activity = Instant::now();
                let Some((w, h)) = self.logical_size() else { return };
                if let Some(row) = self.dragging_setting {
                    if let Some(frac) = overlay::settings_slider_fraction(w, h, row, lx) {
                        self.apply_settings_slider(row, frac);
                    }
                    return;
                }
                if self.dragging_seek {
                    if let Some(dur) = self.duration {
                        let frac = overlay::seek_fraction(w, self.sidebar_shown, lx);
                        let target = frac * dur;
                        self.drag_pos = Some(target);
                        if self.last_seek_sent.elapsed() >= Duration::from_millis(80) {
                            self.last_seek_sent = Instant::now();
                            if let Some(p) = &self.player {
                                let _ = p.command(&["seek", &format!("{target:.3}"), "absolute"]);
                            }
                        }
                        self.refresh_hud(true);
                    }
                    return;
                }
                if self.dragging_volume {
                    let frac = overlay::volume_fraction(w, h, self.sidebar_shown, ly);
                    self.hover = Some(Hit::VolumeSlider(frac));
                    self.set_volume(frac * overlay::VOLUME_MAX as f64, false);
                    return;
                }
                let new_hover = if self.settings_open {
                    None
                } else {
                    let ctx = self.build_hit_ctx(w, h);
                    overlay::hit_test(&ctx, lx, ly)
                };
                if new_hover != self.hover {
                    self.hover = new_hover;
                }
                self.refresh_hud(false);
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                if self.hover.is_some() {
                    self.hover = None;
                    self.refresh_hud(false);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => self.on_mouse_press(event_loop),
                ElementState::Released => self.on_mouse_release(),
            },
            WindowEvent::Focused(focused) => {
                log!("window focused: {focused}");
                self.focused = focused;
                if focused {
                    self.last_activity = Instant::now();
                    if !self.cursor_visible {
                        if let Some(w) = &self.window {
                            w.set_cursor_visible(true);
                        }
                        self.cursor_visible = true;
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(deadline) = self.auto_close_deadline {
            if Instant::now() >= deadline {
                self.begin_shutdown(event_loop);
                return;
            }
        }
        if self.closing {
            return;
        }
        #[cfg(not(windows))]
        if let Some(at) = self.windowed_restore_at {
            if Instant::now() >= at {
                self.windowed_restore_at = None;
                if let Some(w) = &self.window {
                    if w.is_maximized() {
                        w.set_maximized(false);
                    }
                }
                if let Some((pw, ph)) = self.pre_fullscreen_size.take() {
                    if let Some(w) = &self.window {
                        let _ = w.request_inner_size(PhysicalSize::new(pw, ph));
                        log!("fullscreen exit: restore windowed size {pw}x{ph}");
                    }
                }
            }
        }

        // `about_to_wait` runs after every event — including an `MpvUpdate`
        // per decoded video frame — so the periodic overlay re-evaluation
        // (auto-hide timeout, toast expiry) is rate-limited instead of running
        // at video frame rate.
        if self.last_tick_refresh.elapsed() >= Duration::from_millis(100) {
            self.last_tick_refresh = Instant::now();
            self.refresh_hud(false);
        }

        if self.cursor_visible
            && self.focused
            && self.current.is_some()
            && !self.settings_open
            && self.last_activity.elapsed() >= Duration::from_millis(1800)
        {
            if let Some(w) = &self.window {
                w.set_cursor_visible(false);
            }
            self.cursor_visible = false;
        }

        let now = Instant::now();
        let mut next: Option<Instant> = self.auto_close_deadline;
        let toast_wait = self
            .toast
            .as_ref()
            .map(|(_, t)| *t + Duration::from_millis(TOAST_MS + 50));
        if let Some(t) = toast_wait {
            next = Some(match next {
                Some(d) if d < t => d,
                _ => t,
            });
        }
        let need_tick = match self.hud_mode {
            HudMode::Hidden => self.settings_open || self.toast.is_some(),
            HudMode::Always => true,
            HudMode::Auto => self.hud_visible || self.settings_open || self.toast.is_some(),
        };
        if need_tick {
            let t = now + HUD_TICK;
            next = Some(match next {
                Some(d) if d < t => d,
                _ => t,
            });
        }
        match next {
            Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if !self.closing {
            self.closing = true;
            self.cleanup();
        }
    }
}

/// Fallback PSD composite decoder: mpv's FFmpeg build rejected the file, so
/// decode the merged image with the pure-Rust `psd` crate and re-encode it as
/// a temp PNG that mpv can display.
/// Create a fresh temporary preview file exclusively (`create_new`), so a
/// pre-existing symlink/file in a shared temp directory is never followed or
/// overwritten.
fn create_temp_file(prefix: &str, ext: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("glintova-{prefix}-{pid}-{seq}.{ext}"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique temp preview file",
    ))
}

#[cfg(test)]
fn convert_psd_to_png(src: &Path, dst: &Path) -> Result<(), String> {
    let file = std::fs::File::create(dst).map_err(|e| format!("create: {e}"))?;
    convert_psd_to_png_file(src, file)
}

fn convert_psd_to_png_file(src: &Path, file: std::fs::File) -> Result<(), String> {
    let bytes = std::fs::read(src).map_err(|e| format!("read: {e}"))?;
    let psd = psd::Psd::from_bytes(&bytes).map_err(|e| format!("psd: {e}"))?;
    let (w, h) = (psd.width(), psd.height());
    if w == 0 || h == 0 {
        return Err("empty PSD canvas".to_string());
    }
    let rgba = psd.rgba();
    let expect = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4));
    if expect != Some(rgba.len()) {
        return Err(format!(
            "unexpected RGBA size {} for {w}x{h}",
            rgba.len()
        ));
    }
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| format!("png header: {e}"))?;
    writer
        .write_image_data(&rgba)
        .map_err(|e| format!("png data: {e}"))?;
    writer.finish().map_err(|e| format!("png finish: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_paths_include_images_and_psd() {
        for name in ["a.JPG", "b.png", "c.psd", "d.gif", "e.webp", "f.mp4", "g.flac"] {
            assert!(is_media_path(Path::new(name)), "{name}");
        }
        assert!(is_image_path(Path::new("c.psd")));
        assert!(is_image_path(Path::new("d.GIF")));
        assert!(!is_image_path(Path::new("f.mp4")));
        assert!(!is_media_path(Path::new("notes.txt")));
        assert!(is_psd_path(Path::new("x.PSD")));
        assert!(is_gif_path(Path::new("x.gif")));
        assert!(MEDIA_EXTS.contains(&"psd"));
        assert!(MEDIA_EXTS.contains(&"gif"));
    }

    #[test]
    fn raw_extensions_are_media_images() {
        for name in [
            "a.CR2", "b.CR3", "c.NEF", "d.ARW", "e.RAF", "f.ORF", "g.RW2", "h.PEF", "i.DNG",
            "j.SRW", "k.3FR", "l.IIQ", "m.X3F",
        ] {
            assert!(is_media_path(Path::new(name)), "{name}");
            assert!(is_image_path(Path::new(name)), "{name}");
            assert!(raw::is_raw_path(Path::new(name)), "{name}");
        }
        assert!(MEDIA_EXTS.contains(&"cr3"));
        assert!(MEDIA_EXTS.contains(&"dng"));
        assert!(IMAGE_EXTS.contains(&"nef"));
        assert!(!raw::is_raw_path(Path::new("clip.mp4")));
        assert_eq!(exif_rotation_deg(1), 0);
        assert_eq!(exif_rotation_deg(3), 180);
        assert_eq!(exif_rotation_deg(6), 90);
        assert_eq!(exif_rotation_deg(8), 270);
    }

    /// Minimal raw-composite PSD (big-endian header + planar RGB data).
    fn tiny_psd(r: u8, g: u8, b: u8) -> Vec<u8> {
        let (w, h): (u32, u32) = (3, 2);
        let mut out = Vec::new();
        out.extend_from_slice(b"8BPS");
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        out.extend_from_slice(&3u16.to_be_bytes());
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&8u16.to_be_bytes());
        out.extend_from_slice(&3u16.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        let n = (w * h) as usize;
        out.extend(std::iter::repeat_n(r, n));
        out.extend(std::iter::repeat_n(g, n));
        out.extend(std::iter::repeat_n(b, n));
        out
    }

    #[test]
    fn psd_fallback_converts_to_png() {
        let pid = std::process::id();
        let src = std::env::temp_dir().join(format!("glintova-test-{pid}.psd"));
        let dst = std::env::temp_dir().join(format!("glintova-test-{pid}.png"));
        std::fs::write(&src, tiny_psd(200, 50, 10)).unwrap();
        let res = convert_psd_to_png(&src, &dst);
        let _ = std::fs::remove_file(&src);
        assert!(res.is_ok(), "{res:?}");
        let bytes = std::fs::read(&dst).unwrap();
        let _ = std::fs::remove_file(&dst);
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (3, 2));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(&buf[..4], &[200, 50, 10, 255]);
        // Garbage input reports an error instead of writing a bogus PNG.
        let bad = std::env::temp_dir().join(format!("glintova-test-{pid}-bad.psd"));
        std::fs::write(&bad, b"not a psd").unwrap();
        assert!(convert_psd_to_png(&bad, &dst).is_err());
        let _ = std::fs::remove_file(&bad);
    }
}