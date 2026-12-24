// SPDX-License-Identifier: GPL-3.0-or-later
//! Player chrome drawn by mpv itself through the `osd-overlay` command
//! (`ass-events` format, rendered by libass into the same GPU pipeline as the
//! video). Layout follows a desktop "universal player":
//!
//! * right-hand **playlist sidebar** — solid dark panel with a header
//!   (title + item count + add / refresh / sort / clear icons), rows with a
//!   media-type icon, truncated file name and duration; the playing row is
//!   highlighted in brand green with an equalizer glyph; wheel-scrollable with
//!   a slim scrollbar;
//! * bottom **control bar** over the video area — progress track with time
//!   read-outs and a hover bubble ("播放(Space)"), and the transport buttons:
//!   settings, playlist toggle, history, screenshot | prev, play/pause, next,
//!   loop | mute, speed, fullscreen;
//! * a top-left **brand logo button** (HUD visibility) that opens a small
//!   import menu ("导入文件…" / "导入文件夹…");
//! * an **audio-only visualizer** (animated equalizer bars + cover tile) over
//!   the dummy video surface;
//! * a frosted-glass **settings popover** (base rows incl. "加载字幕", "播放
//!   历史", "空格快速预览" on Windows, "截图保存位置", and "设为默认播放器" on
//!   Windows);
//! * an empty-state welcome (brand mark is clickable too) and a toast.
//!
//! All coordinates are in logical client pixels — the cursor/window sizes are
//! divided by the window's DPI scale factor in `app.rs`, and `osd-overlay` gets
//! the logical size as `res_x`/`res_y`, so libass scales the whole overlay to
//! the physical output and the UI keeps its apparent size on HiDPI displays.
//! The geometry helpers (`hit_test`, `seek_fraction`, `volume_fraction`,
//! `settings_hit`, `sidebar_visible_rows`) are shared between drawing and
//! hit-testing so the two can never drift apart.

use crate::i18n::{tr, Lang};

#[cfg(windows)]
pub const SETTING_COUNT: usize = 15;
#[cfg(not(windows))]
pub const SETTING_COUNT: usize = 12;

/// Settings row index of「音轨」(cycle audio tracks).
pub const ROW_AUDIO_TRACK: usize = 8;
/// Settings row index of「播放历史」.
pub const ROW_HISTORY: usize = 9;
/// Settings row index of「多开窗口」(Windows only).
#[cfg(windows)]
pub const ROW_MULTI_WINDOW: usize = 10;
/// Settings row index of「空格快速预览」(Windows only).
#[cfg(windows)]
pub const ROW_SPACE_PREVIEW: usize = 11;
/// Settings row index of「截图保存位置」(action row, all platforms).
#[cfg(windows)]
pub const ROW_SCREENSHOT_DIR: usize = 12;
#[cfg(not(windows))]
pub const ROW_SCREENSHOT_DIR: usize = 10;
/// Settings row index of「设为默认播放器」(action row, Windows only).
#[cfg(windows)]
pub const ROW_DEFAULT_PLAYER: usize = 13;
/// Settings row index of「语言 / Language」(follow system / 中文 / English).
#[cfg(windows)]
pub const ROW_LANGUAGE: usize = 14;
#[cfg(not(windows))]
pub const ROW_LANGUAGE: usize = 11;

#[cfg(windows)]
const SETTING_LABELS_ZH: [&str; SETTING_COUNT] = [
    "硬件解码",
    "进度条",
    "快进 / 快退",
    "音量",
    "静音",
    "全屏",
    "窗口置顶",
    "加载字幕",
    "音轨",
    "播放历史",
    "多开窗口",
    "空格快速预览",
    "截图保存位置",
    "设为默认播放器",
    "语言",
];
#[cfg(not(windows))]
const SETTING_LABELS_ZH: [&str; SETTING_COUNT] = [
    "硬件解码",
    "进度条",
    "快进 / 快退",
    "音量",
    "静音",
    "全屏",
    "窗口置顶",
    "加载字幕",
    "音轨",
    "播放历史",
    "截图保存位置",
    "语言",
];
#[cfg(windows)]
const SETTING_LABELS_EN: [&str; SETTING_COUNT] = [
    "Hardware decoding",
    "Progress bar",
    "Seek step",
    "Volume",
    "Mute",
    "Fullscreen",
    "Always on top",
    "Load subtitle",
    "Audio track",
    "History",
    "Multiple windows",
    "Space quick preview",
    "Screenshot folder",
    "Default player",
    "Language",
];
#[cfg(not(windows))]
const SETTING_LABELS_EN: [&str; SETTING_COUNT] = [
    "Hardware decoding",
    "Progress bar",
    "Seek step",
    "Volume",
    "Mute",
    "Fullscreen",
    "Always on top",
    "Load subtitle",
    "Audio track",
    "History",
    "Screenshot folder",
    "Language",
];

/// Localized settings row labels for the active UI language.
pub fn setting_labels(lang: Lang) -> &'static [&'static str; SETTING_COUNT] {
    match lang {
        Lang::Zh => &SETTING_LABELS_ZH,
        Lang::En => &SETTING_LABELS_EN,
    }
}

/// Quick-seek step limits (seconds) — ← / → skip by this amount.
pub const SEEK_STEP_MIN: f64 = 1.0;
pub const SEEK_STEP_MAX: f64 = 30.0;
/// Volume range of the UI controls in percent (matches mpv's `volume-max`).
/// Both the settings mini-slider and the hover slider map 0..=200 onto the
/// full track, so the knob position always matches the percentage label.
pub const VOLUME_MAX: f32 = 200.0;

// ---- layout metrics (logical pixels) ---------------------------------------
pub const BAR_H: f32 = 88.0;
const TIME_W: f32 = 58.0;
const SIDEBAR_WIDE: f32 = 300.0;
const SIDEBAR_MID: f32 = 240.0;
const HEADER_H: f32 = 58.0;
const ROW_H: f32 = 40.0;
const BTN: f32 = 34.0;
const VOL_POP_W: f32 = 48.0;
const VOL_POP_H: f32 = 168.0;
const VOL_PAD: f32 = 16.0;

// ---- settings popover -----------------------------------------------------
const PANEL_W: f32 = 420.0;
const PANEL_R: f32 = 16.0;
const PANEL_TITLE_H: f32 = 58.0;
const ROW_SET_H: f32 = 38.0;
const PANEL_PAD_BOTTOM: f32 = 10.0;

/// Progress-bar visibility policy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HudMode {
    /// Show on activity, auto-hide after a short idle period while playing.
    Auto,
    /// Always visible.
    Always,
    /// Never shown (toggle back with H / Tab or the settings panel).
    Hidden,
}

impl HudMode {
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            HudMode::Auto => tr(lang, "自动隐藏", "Auto-hide"),
            HudMode::Always => tr(lang, "常显", "Always"),
            HudMode::Hidden => tr(lang, "隐藏", "Hidden"),
        }
    }
    pub fn next(self) -> HudMode {
        match self {
            HudMode::Auto => HudMode::Always,
            HudMode::Always => HudMode::Hidden,
            HudMode::Hidden => HudMode::Auto,
        }
    }
    pub fn prev(self) -> HudMode {
        match self {
            HudMode::Auto => HudMode::Hidden,
            HudMode::Always => HudMode::Auto,
            HudMode::Hidden => HudMode::Always,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SettingsValues {
    pub hwdec: String,
    pub hud: &'static str,
    /// Quick-seek step in seconds (← / →).
    pub seek_step: f32,
    /// Volume in percent (0–200).
    pub volume: f32,
    pub mute: bool,
    pub fullscreen: bool,
    pub on_top: bool,
    /// Current audio track summary (e.g. `1/2 · 中文 · 5.1`).
    pub audio_track: String,
    /// Record opened files into the local "最近播放" list.
    pub history: bool,
    /// Windows: allow multiple independent player windows/instances.
    #[cfg(windows)]
    pub multi_window: bool,
    /// Windows: resident Space quick-preview agent enabled (default on).
    #[cfg(windows)]
    pub space_preview: bool,
    /// Resolved folder screenshots are saved into (full path).
    pub screenshot_dir: String,
    /// Display label of the UI language preference (System / 中文 / English).
    pub language: String,
}

impl SettingsValues {
    fn common_value(&self, idx: usize, lang: Lang) -> String {
        let on = |b: bool| tr(lang, if b { "开" } else { "关" }, if b { "On" } else { "Off" }).to_string();
        match idx {
            0 => self.hwdec.clone(),
            1 => self.hud.to_string(),
            2 => format!("{:.0} {}", self.seek_step, tr(lang, "秒", "s")),
            3 => format!("{:.0}%", self.volume),
            4 => on(self.mute),
            5 => on(self.fullscreen),
            6 => on(self.on_top),
            // Action row: opens a subtitle file picker (`App::pick_and_load_subtitle`).
            7 => tr(lang, "选择文件…", "Choose file…").to_string(),
            _ => String::new(),
        }
    }

    pub fn value(&self, idx: usize, lang: Lang) -> String {
        let on = |b: bool| tr(lang, if b { "开" } else { "关" }, if b { "On" } else { "Off" }).to_string();
        match idx {
            0..=7 => self.common_value(idx, lang),
            ROW_AUDIO_TRACK => truncate(&self.audio_track, 15.0, 214.0),
            ROW_HISTORY => on(self.history),
            #[cfg(windows)]
            ROW_MULTI_WINDOW => on(self.multi_window),
            #[cfg(windows)]
            ROW_SPACE_PREVIEW => on(self.space_preview),
            // Action row: opens a folder picker (`App::pick_screenshot_dir`).
            i if i == ROW_SCREENSHOT_DIR => truncate_left(&self.screenshot_dir, 15.0, 232.0),
            // Action row: register file associations + open Windows Default Apps.
            #[cfg(windows)]
            ROW_DEFAULT_PLAYER => tr(lang, "打开系统设置", "Open Settings").to_string(),
            ROW_LANGUAGE => self.language.clone(),
            _ => String::new(),
        }
    }
}

/// One row of the playlist sidebar (borrowed from the app's playlist).
#[derive(Clone, Copy)]
pub struct PlaylistRow<'a> {
    pub name: &'a str,
    pub duration: Option<f64>,
}

/// Clickable regions of the chrome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Settings,
    PlaylistToggle,
    /// Toggle the "最近播放" history sidebar (closing it hides the sidebar).
    HistoryToggle,
    /// Save the current video frame as a lossless native-resolution PNG.
    Screenshot,
    /// Empty-state「打开」button: toggles the import menu.
    OpenButton,
    /// Import menu: pick files to append to the playlist.
    ImportFile,
    /// Import menu: pick a folder to append to the playlist.
    ImportFolder,
    /// Import menu card background / outside click (closes the menu).
    MenuBlank,
    Prev,
    PlayPause,
    Next,
    Loop,
    Mute,
    Speed,
    Fullscreen,
    /// Click landed on the progress track; `fraction` is the seek target 0..=1.
    Seek(f64),
    /// Click landed on the volume slider popover; fraction 0..=1 over 0–200%.
    VolumeSlider(f64),
    /// Empty part of the control bar (click consumed, nothing to do).
    BarBlank,
    SidebarAdd,
    SidebarRefresh,
    SidebarSort,
    SidebarClear,
    /// Absolute index into the playlist.
    Row(usize),
    /// Empty part of the sidebar (click consumed).
    SidebarBlank,
}

/// Everything needed to draw one overlay frame.
pub struct HudState<'a> {
    pub w: u32,
    pub h: u32,
    pub time_pos: Option<f64>,
    pub duration: Option<f64>,
    pub paused: bool,
    /// Draw the control bar + sidebar (false = auto-hidden).
    pub hud_visible: bool,
    pub settings_open: bool,
    pub settings_sel: usize,
    pub values: &'a SettingsValues,
    /// Sidebar is enabled and currently on screen.
    pub sidebar_visible: bool,
    pub playlist: &'a [PlaylistRow<'a>],
    /// Rows of the "最近播放" history (name only, no duration).
    pub history: &'a [PlaylistRow<'a>],
    /// Sidebar is showing the history instead of the playlist.
    pub history_view: bool,
    /// Play-history recording is enabled (shown in the empty-history hint).
    pub history_enabled: bool,
    pub current: Option<usize>,
    pub scroll: usize,
    pub hover: Option<Hit>,
    /// Seek preview position (seconds) while dragging the track.
    pub seek_preview: Option<f64>,
    pub speed: f32,
    /// Loop button state: active (not "off") and single-item mode.
    pub loop_active: bool,
    pub loop_one: bool,
    pub muted: bool,
    /// Current volume in percent (0–200).
    pub volume: f32,
    pub toast: Option<&'a str>,
    /// No file loaded: draw the welcome hint.
    pub empty: bool,
    /// Import menu (opened from the brand logo) is on screen.
    pub import_menu: bool,
    /// Current file is audio-only: draw the overlay visualizer scene.
    pub audio_only: bool,
    /// mpv's own spectrum visualizer is active (skip the overlay scene).
    pub mpv_visualizer: bool,
    /// Display name of the current file (audio visualizer title).
    pub title: &'a str,
    /// Active UI language.
    pub lang: Lang,
}

// ---------------------------------------------------------------------------
// Geometry (shared by drawing and hit-testing)
// ---------------------------------------------------------------------------

/// Sidebar width for a given window width; 0 = not drawn (too narrow / off).
pub fn sidebar_w(w: f32, visible: bool) -> f32 {
    if !visible {
        return 0.0;
    }
    if w >= 1100.0 {
        SIDEBAR_WIDE
    } else if w >= 720.0 {
        SIDEBAR_MID
    } else {
        0.0
    }
}

fn video_right(w: f32, sidebar: bool) -> f32 {
    w - sidebar_w(w, sidebar)
}

fn track_span(w: f32, sidebar: bool) -> (f32, f32) {
    let vr = video_right(w, sidebar);
    let tx0 = 16.0 + TIME_W + 8.0;
    let tx1 = (vr - 16.0 - TIME_W - 8.0).max(tx0 + 60.0);
    (tx0, tx1)
}

fn track_cy(h: f32) -> f32 {
    h - BAR_H + 24.0
}

fn buttons_cy(h: f32) -> f32 {
    // Clear of the progress track / time read-outs above (60 of 88 from the
    // bar top), hovering ~10 px above the bottom edge.
    h - BAR_H + 60.0
}

/// Map a window x coordinate to a 0..=1 position on the progress track.
pub fn seek_fraction(w: f32, sidebar: bool, x: f32) -> f64 {
    let (tx0, tx1) = track_span(w, sidebar);
    ((x - tx0) / (tx1 - tx0).max(1.0)).clamp(0.0, 1.0) as f64
}

/// Width in pixels of the progress track for a window of width `w`.
pub fn track_width(w: f32, sidebar: bool) -> f32 {
    let (a, b) = track_span(w, sidebar);
    (b - a).max(0.0)
}

/// Number of playlist rows that fit in a window of height `h`.
pub fn sidebar_visible_rows(h: f32) -> usize {
    let area = (h - HEADER_H - 6.0).max(0.0);
    ((area / ROW_H).floor() as usize).max(1)
}

fn sidebar_icon_centers(w: f32) -> [(f32, f32); 4] {
    // left → right: add, refresh, sort, clear
    [
        (w - 110.0, 28.0),
        (w - 82.0, 28.0),
        (w - 54.0, 28.0),
        (w - 26.0, 28.0),
    ]
}

// ---- empty-state brand mark +「打开」button + import menu (shared geometry) --

const OPEN_BTN_W: f32 = 168.0;
const OPEN_BTN_H: f32 = 46.0;
const EMPTY_GAP_LOGO_TITLE: f32 = 38.0;
const EMPTY_GAP_TITLE_BTN: f32 = 34.0;

/// Welcome-screen layout, centered vertically as one group (logo, title,
/// button): `(center_x, mark_center_y, logo_size, title_cy, button_y)`.
fn empty_layout(vr: f32, h: f32) -> (f32, f32, f32, f32, f32) {
    let fixed = EMPTY_GAP_LOGO_TITLE + EMPTY_GAP_TITLE_BTN + OPEN_BTN_H;
    let logo_size = (h - fixed - 48.0).clamp(64.0, 200.0);
    let total = logo_size + fixed;
    let top = ((h - total) / 2.0).max(0.0);
    let cx = vr / 2.0;
    (
        cx,
        top + logo_size / 2.0,
        logo_size,
        top + logo_size + EMPTY_GAP_LOGO_TITLE,
        top + logo_size + EMPTY_GAP_LOGO_TITLE + EMPTY_GAP_TITLE_BTN,
    )
}

/// Empty-state「打开」button rect `(x, y, w, h)`, centered below the title.
pub fn open_button_rect(vr: f32, h: f32) -> (f32, f32, f32, f32) {
    let (cx, _, _, _, y) = empty_layout(vr, h);
    ((cx - OPEN_BTN_W / 2.0).round(), y.round(), OPEN_BTN_W, OPEN_BTN_H)
}

const MENU_W: f32 = 232.0;
const MENU_ITEM_H: f32 = 42.0;
const MENU_PAD: f32 = 6.0;

/// Import menu card rect `(x, y, w, h)`: centered below the「打开」button.
fn import_menu_rect(vr: f32, h: f32) -> (f32, f32, f32, f32) {
    let mh = MENU_ITEM_H * 2.0 + MENU_PAD * 2.0;
    let (bx, by, _, bh) = open_button_rect(vr, h);
    let x = (bx + (OPEN_BTN_W - MENU_W) / 2.0)
        .clamp(12.0, (vr - MENU_W - 12.0).max(12.0))
        .round();
    let y = (by + bh + 10.0)
        .min((h - mh - 12.0).max(12.0))
        .round();
    (x, y, MENU_W, mh)
}

fn import_item_rect(vr: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (mx, my, mw, _) = import_menu_rect(vr, h);
    (
        mx + MENU_PAD,
        my + MENU_PAD + i as f32 * MENU_ITEM_H,
        mw - MENU_PAD * 2.0,
        MENU_ITEM_H,
    )
}

fn mute_button_rect(w: f32, h: f32, sidebar: bool) -> (f32, f32, f32, f32) {
    let vr = video_right(w, sidebar);
    let cy = buttons_cy(h);
    let fx = vr - 12.0 - BTN;
    let sx = fx - 6.0 - 58.0;
    let mx = sx - 4.0 - BTN;
    (mx, cy - BTN / 2.0, BTN, BTN)
}

/// Popover rect of the vertical volume slider, shown above the control bar
/// near the speaker button on hover. It sits fully above the bar (8 px gap) so
/// it never overlaps the progress track or transport buttons.
fn volume_popup_rect(w: f32, h: f32, sidebar: bool) -> (f32, f32, f32, f32) {
    let vr = video_right(w, sidebar);
    let (mx, _, bw, _) = mute_button_rect(w, h, sidebar);
    let px = (mx + bw / 2.0 - VOL_POP_W / 2.0).clamp(8.0, (vr - VOL_POP_W - 8.0).max(8.0));
    let py = (h - BAR_H - 8.0 - VOL_POP_H).max(8.0);
    (px, py, VOL_POP_W, VOL_POP_H)
}

/// Vertical volume track span `(y_top, y_bottom)`; the bottom is 0 % and the
/// top is 200 % — dragging up raises the volume.
fn volume_track_span(w: f32, h: f32, sidebar: bool) -> (f32, f32) {
    let (_, py, _, ph) = volume_popup_rect(w, h, sidebar);
    (py + VOL_PAD, py + ph - VOL_PAD)
}

/// Map a window y coordinate to a 0..=1 position on the vertical volume track.
pub fn volume_fraction(w: f32, h: f32, sidebar: bool, y: f32) -> f64 {
    let (y_top, y_bot) = volume_track_span(w, h, sidebar);
    ((y_bot - y) / (y_bot - y_top).max(1.0)).clamp(0.0, 1.0) as f64
}

fn button_rects(w: f32, h: f32, sidebar: bool) -> Vec<(Hit, (f32, f32, f32, f32))> {
    let vr = video_right(w, sidebar);
    let cy = buttons_cy(h);
    let bx = cy - BTN / 2.0;
    // center group
    let cx = vr / 2.0;
    let play = 46.0;
    // right group (right-aligned)
    let fx = vr - 12.0 - BTN;
    let sx = fx - 6.0 - 58.0;
    vec![
        // left group
        (Hit::Settings, (12.0, bx, BTN, BTN)),
        (Hit::PlaylistToggle, (12.0 + BTN + 6.0, bx, BTN, BTN)),
        (Hit::HistoryToggle, (12.0 + 2.0 * (BTN + 6.0), bx, BTN, BTN)),
        (Hit::Screenshot, (12.0 + 3.0 * (BTN + 6.0), bx, BTN, BTN)),
        (Hit::Prev, (cx - 84.0 - BTN / 2.0, bx, BTN, BTN)),
        (Hit::PlayPause, (cx - play / 2.0, cy - play / 2.0, play, play)),
        (Hit::Next, (cx + 84.0 - BTN / 2.0, bx, BTN, BTN)),
        (Hit::Loop, (cx + 140.0 - BTN / 2.0, bx, BTN, BTN)),
        (Hit::Fullscreen, (fx, bx, BTN, BTN)),
        (Hit::Speed, (sx, bx, 58.0, BTN)),
        (Hit::Mute, mute_button_rect(w, h, sidebar)),
    ]
}

/// Context for mouse hit-testing.
#[derive(Clone, Copy, Debug)]
pub struct HitCtx {
    pub w: f32,
    pub h: f32,
    /// Sidebar is enabled and on screen.
    pub sidebar: bool,
    /// Control bar is on screen.
    pub hud: bool,
    pub rows: usize,
    pub scroll: usize,
    /// No file loaded (empty-state logo is clickable).
    pub empty: bool,
    /// Import menu is open (its two items are clickable; anything else closes it).
    pub import_menu: bool,
    /// Pointer is currently on the speaker / volume slider, so the volume
    /// popover is visible and interactive.
    pub volume_hot: bool,
}

/// Resolve what is under the pointer. `None` = bare video surface.
pub fn hit_test(c: &HitCtx, x: f32, y: f32) -> Option<Hit> {
    let sbw = sidebar_w(c.w, c.sidebar);
    let vr = c.w - sbw;
    if c.import_menu {
        for (i, hit) in [Hit::ImportFile, Hit::ImportFolder].iter().enumerate() {
            let (ix, iy, iw, ih) = import_item_rect(vr, c.h, i);
            if x >= ix && x <= ix + iw && y >= iy && y <= iy + ih {
                return Some(*hit);
            }
        }
        // Anywhere else dismisses the menu (and swallows the click).
        return Some(Hit::MenuBlank);
    }
    if sbw > 0.0 && x >= vr {
        if y <= HEADER_H {
            let hits = [Hit::SidebarAdd, Hit::SidebarRefresh, Hit::SidebarSort, Hit::SidebarClear];
            for (i, (cx, cy)) in sidebar_icon_centers(c.w).iter().enumerate() {
                if (x - cx).abs() <= 15.0 && (y - cy).abs() <= 16.0 {
                    return Some(hits[i]);
                }
            }
            return Some(Hit::SidebarBlank);
        }
        let vis = sidebar_visible_rows(c.h);
        let ry = y - HEADER_H;
        if ry >= 0.0 {
            let vi = (ry / ROW_H).floor() as usize;
            if vi < vis {
                let idx = c.scroll + vi;
                if idx < c.rows {
                    return Some(Hit::Row(idx));
                }
            }
        }
        return Some(Hit::SidebarBlank);
    }
    if c.empty {
        let (bx, by, bw, bh) = open_button_rect(vr, c.h);
        if x >= bx && x <= bx + bw && y >= by && y <= by + bh {
            return Some(Hit::OpenButton);
        }
        return None;
    }
    if !c.hud {
        return None;
    }
    // Volume popover sits above the control bar and is interactive only while
    // the pointer is on the speaker / slider (volume_hot). A narrow column
    // bridges the gap down to the speaker button so moving up keeps it open.
    let bar_top = c.h - BAR_H;
    if c.volume_hot {
        let (vx, vy, vw, vh) = volume_popup_rect(c.w, c.h, c.sidebar);
        if y < bar_top
            && x >= vx - 2.0
            && x <= vx + vw + 2.0
            && y >= vy - 2.0
            && y <= vy + vh + 2.0
        {
            return Some(Hit::VolumeSlider(volume_fraction(c.w, c.h, c.sidebar, y)));
        }
        let (mx, my, mw, mh) = mute_button_rect(c.w, c.h, c.sidebar);
        let mcx = mx + mw / 2.0;
        if (x - mcx).abs() <= mw / 2.0 && y >= vy + vh - 2.0 && y <= my + mh + 2.0 {
            return Some(Hit::Mute);
        }
    }
    if y >= bar_top {
        for (hit, (bx, by, bw, bh)) in button_rects(c.w, c.h, c.sidebar) {
            if x >= bx - 2.0 && x <= bx + bw + 2.0 && y >= by - 2.0 && y <= by + bh + 2.0 {
                return Some(hit);
            }
        }
        let (tx0, tx1) = track_span(c.w, c.sidebar);
        let cy = track_cy(c.h);
        if x >= tx0 - 10.0 && x <= tx1 + 10.0 && (y - cy).abs() <= 18.0 {
            return Some(Hit::Seek(seek_fraction(c.w, c.sidebar, x)));
        }
        return Some(Hit::BarBlank);
    }
    None
}

/// Vertical scale (≤ 1) for the settings panel so all `SETTING_COUNT` rows fit
/// even in a short window (e.g. a 360 px tall preview window with sidebar).
fn settings_scale(h: f32) -> f32 {
    let natural = PANEL_TITLE_H + ROW_SET_H * SETTING_COUNT as f32 + PANEL_PAD_BOTTOM;
    ((h - 20.0) / natural).clamp(0.38, 1.0)
}

fn settings_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let pw = PANEL_W.min((w - 40.0).max(280.0));
    let k = settings_scale(h);
    let ph = (PANEL_TITLE_H + ROW_SET_H * SETTING_COUNT as f32) * k + PANEL_PAD_BOTTOM;
    let px = ((w - pw) / 2.0).round();
    // Center vertically; in a very short window the panel may need the full
    // height, so the top margin gives way before the bottom would overflow.
    let py = ((h - ph) / 2.0).max(0.0).round();
    (px, py, pw, ph)
}

fn settings_row_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let k = settings_scale(h);
    let (px, py, pw, _ph) = settings_rect(w, h);
    (
        px + 8.0,
        py + PANEL_TITLE_H * k + i as f32 * ROW_SET_H * k,
        pw - 16.0,
        ROW_SET_H * k,
    )
}

/// Mouse hit-test against the settings popover rows.
pub fn settings_hit(w: f32, h: f32, x: f32, y: f32) -> Option<usize> {
    for i in 0..SETTING_COUNT {
        let (rx, ry, rw, rh) = settings_row_rect(w, h, i);
        if x >= rx && x <= rx + rw && y >= ry && y <= ry + rh {
            return Some(i);
        }
    }
    None
}

/// Horizontal span `(x0, x1)` of the interactive mini slider on numeric
/// settings rows (2 = seek step, 3 = volume); `None` for other rows.
fn settings_slider_span(rx: f32, rw: f32, idx: usize) -> Option<(f32, f32)> {
    let reserve = match idx {
        2 => 62.0,
        3 => 52.0,
        _ => return None,
    };
    let sx1 = rx + rw - 14.0 - reserve;
    Some((sx1 - 96.0, sx1))
}

/// Map a window x coordinate onto the settings slider 0..=1 for row `idx`.
pub fn settings_slider_fraction(w: f32, h: f32, idx: usize, x: f32) -> Option<f64> {
    let (rx, _, rw, _) = settings_row_rect(w, h, idx);
    let (sx0, sx1) = settings_slider_span(rx, rw, idx)?;
    Some(((x - sx0) / (sx1 - sx0).max(1.0)).clamp(0.0, 1.0) as f64)
}

/// Hit-test the clickable mini sliders of rows 2 (seek step) and 3 (volume).
/// Returns the 0..=1 position when `(x, y)` is on that row's track (with a
/// small horizontal margin); `None` for other rows or outside the track.
pub fn settings_slider_hit(w: f32, h: f32, idx: usize, x: f32, y: f32) -> Option<f64> {
    let (rx, ry, rw, rh) = settings_row_rect(w, h, idx);
    if y < ry || y > ry + rh {
        return None;
    }
    let (sx0, sx1) = settings_slider_span(rx, rw, idx)?;
    if x < sx0 - 12.0 || x > sx1 + 12.0 {
        return None;
    }
    Some(((x - sx0) / (sx1 - sx0).max(1.0)).clamp(0.0, 1.0) as f64)
}

/// `mm:ss` or `h:mm:ss`.
pub fn fmt_time(t: f64) -> String {
    if !t.is_finite() || t < 0.0 {
        return "00:00".to_string();
    }
    let s = t as u64;
    let (hh, mm, ss) = (s / 3600, (s % 3600) / 60, s % 60);
    if hh > 0 {
        format!("{hh}:{mm:02}:{ss:02}")
    } else {
        format!("{mm:02}:{ss:02}")
    }
}

fn is_audio_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "wma" | "ape"
            | "alac" | "aiff" | "aif" | "dsf" | "dff" | "ac3" | "dts" | "mka"
    )
}

/// Keep in sync with `IMAGE_EXTS` in `app.rs`.
fn is_image_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "apng" | "gif" | "webp" | "bmp" | "tif"
            | "tiff" | "tga" | "ico" | "psd" | "qoi" | "avif" | "heic" | "heif" | "jxl" | "pcx"
            | "ppm" | "pgm" | "pbm" | "pnm" | "sgi" | "dds"
            | "cr2" | "cr3" | "crw" | "nef" | "nrw" | "nefx" | "arw" | "sr2" | "srf" | "raf"
            | "orf" | "rw2" | "raw" | "pef" | "srw" | "dng" | "rwl" | "3fr" | "fff" | "iiq"
            | "x3f" | "erf" | "kdc" | "mef" | "mos" | "mrw"
    )
}

// ---------------------------------------------------------------------------
// ASS drawing primitives (colors are &HBBGGRR&, alpha 00=opaque, FF=clear)
// ---------------------------------------------------------------------------

const WHITE: &str = "FFFFFF";
const BLACK: &str = "000000";
/// Selection blue, RGB(10,132,255) (`&HFF840A&` in BGR).
const ACCENT: &str = "FF840A";
/// Brand tile base blue, RGB(28,176,252) — middle of the logo gradient.
const TILE_BLUE: &str = "FCB01C";
/// Brand cyan bloom, RGB(70,232,202) — bottom-right of the logo gradient.
const TILE_CYAN: &str = "CAE846";
const GLASS: &str = "211F1F";
/// Brand green (RGB 43,211,76).
const BRAND: &str = "4CD32B";
/// Sidebar panel fill RGB(30,30,30).
const PANEL: &str = "1E1E1E";
const DIM: &str = "9E9E9E";

/// UI font: YaHei UI on Windows, Noto Sans CJK on Linux (Ubuntu:
/// `fonts-noto-cjk`; fontconfig substitutes another font otherwise).
fn ui_font() -> &'static str {
    if cfg!(target_os = "linux") {
        "Noto Sans CJK SC"
    } else {
        "Microsoft YaHei UI"
    }
}

fn num(v: f32) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 0.05 {
        format!("{}", r.round() as i32)
    } else {
        format!("{r:.1}")
    }
}

fn draw_rect(x: f32, y: f32, w: f32, h: f32, color: &str, alpha: &str) -> String {
    let (x, y, w, h) = (
        x.round() as i32,
        y.round() as i32,
        w.round().max(1.0) as i32,
        h.round().max(1.0) as i32,
    );
    // NB: `ass-events` data lines are the *Text part* of a Dialogue event —
    // mpv wraps each line itself, so no "Dialogue: ..." prefix belongs here.
    format!(
        "{{\\an7\\pos({x},{y})\\p1\\1c&H{color}&\\1a&H{alpha}&\\bord0\\shad0}}m 0 0 l {w} 0 {w} {h} 0 {h}{{\\p0}}"
    )
}

/// Rounded rectangle with cubic-bezier corners (radius auto-clamped).
fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32, color: &str, alpha: &str) -> String {
    rrect_blur(x, y, w, h, r, color, alpha, 0.0)
}

/// Rounded rectangle with an optional Gaussian blur (`\blur`).
#[allow(clippy::too_many_arguments)]
fn rrect_blur(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    color: &str,
    alpha: &str,
    blur: f32,
) -> String {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r < 0.75 {
        return draw_rect(x, y, w, h, color, alpha);
    }
    let (x0, y0) = (x, y);
    let (x1, y1) = (x + w, y + h);
    let k = r * 0.552_284_7;
    let path = format!(
        "m {} {} l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {}",
        num(x0 + r), num(y0),
        num(x1 - r), num(y0),
        num(x1 - r + k), num(y0), num(x1), num(y0 + r - k), num(x1), num(y0 + r),
        num(x1), num(y1 - r),
        num(x1), num(y1 - r + k), num(x1 - r + k), num(y1), num(x1 - r), num(y1),
        num(x0 + r), num(y1),
        num(x0 + r - k), num(y1), num(x0), num(y1 - r + k), num(x0), num(y1 - r),
        num(x0), num(y0 + r),
        num(x0), num(y0 + r - k), num(x0 + r - k), num(y0), num(x0 + r), num(y0),
    );
    let blur_tag = if blur > 0.0 {
        format!("\\blur{}", num(blur))
    } else {
        String::new()
    };
    format!(
        "{{\\an7\\pos(0,0)\\p1\\1c&H{color}&\\1a&H{alpha}&\\bord0\\shad0{blur_tag}}}{path}{{\\p0}}"
    )
}

fn circle(cx: f32, cy: f32, r: f32, color: &str, alpha: &str) -> String {
    circle_blur(cx, cy, r, color, alpha, 0.0)
}

fn circle_blur(cx: f32, cy: f32, r: f32, color: &str, alpha: &str, blur: f32) -> String {
    let n = 28;
    let mut path = String::new();
    for i in 0..n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let x = cx + r * a.cos();
        let y = cy + r * a.sin();
        if i == 0 {
            path.push_str(&format!("m {} {}", num(x), num(y)));
        } else {
            path.push_str(&format!(" l {} {}", num(x), num(y)));
        }
    }
    let blur_tag = if blur > 0.0 {
        format!("\\blur{}", num(blur))
    } else {
        String::new()
    };
    format!(
        "{{\\an7\\pos(0,0)\\p1\\1c&H{color}&\\1a&H{alpha}&\\bord0\\shad0{blur_tag}}}{path}{{\\p0}}"
    )
}

/// Linear blend of two RGB triples (t = 0 → a, t = 1 → b).
fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// RGB triple → ASS `&HBBGGRR&` hex (no `&H` / `&` wrapper).
fn ass_hex(rgb: (u8, u8, u8)) -> String {
    format!("{:02X}{:02X}{:02X}", rgb.2, rgb.1, rgb.0)
}

/// Filled polygon from a point list.
fn poly(pts: &[(f32, f32)], color: &str, alpha: &str) -> String {
    poly_blur(pts, color, alpha, 0.0)
}

fn poly_blur(pts: &[(f32, f32)], color: &str, alpha: &str, blur: f32) -> String {
    if pts.is_empty() {
        return String::new();
    }
    let mut path = format!("m {} {}", num(pts[0].0), num(pts[0].1));
    for p in &pts[1..] {
        path.push_str(&format!(" l {} {}", num(p.0), num(p.1)));
    }
    let blur_tag = if blur > 0.0 {
        format!("\\blur{}", num(blur))
    } else {
        String::new()
    };
    format!(
        "{{\\an7\\pos(0,0)\\p1\\1c&H{color}&\\1a&H{alpha}&\\bord0\\shad0{blur_tag}}}{path}{{\\p0}}"
    )
}

/// Thick circular arc (ring sector) — angles in degrees, 0 = +x, clockwise.
#[allow(clippy::too_many_arguments)]
fn arc(cx: f32, cy: f32, r: f32, thick: f32, a0: f32, a1: f32, color: &str, alpha: &str) -> String {
    let steps = 10;
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity((steps + 1) * 2);
    let ang = |i: usize| (a0 + (a1 - a0) * i as f32 / steps as f32).to_radians();
    for i in 0..=steps {
        let a = ang(i);
        pts.push((cx + (r + thick / 2.0) * a.cos(), cy + (r + thick / 2.0) * a.sin()));
    }
    for i in (0..=steps).rev() {
        let a = ang(i);
        pts.push((cx + (r - thick / 2.0) * a.cos(), cy + (r - thick / 2.0) * a.sin()));
    }
    poly(&pts, color, alpha)
}

#[allow(clippy::too_many_arguments)]
fn text(
    an: i32,
    x: f32,
    y: f32,
    size: f32,
    color: &str,
    alpha: Option<&str>,
    bold: bool,
    body: &str,
) -> String {
    let mut tags = format!(
        "\\fn{}\\an{an}\\pos({},{})\\fs{}\\bord0\\shad0\\1c&H{color}&",
        ui_font(),
        x.round() as i32,
        y.round() as i32,
        num(size)
    );
    if let Some(a) = alpha {
        tags.push_str(&format!("\\1a&H{a}&"));
    }
    if bold {
        tags.push_str("\\b1");
    }
    format!("{{{tags}}}{body}")
}

fn text_width(s: &str, size: f32) -> f32 {
    s.chars()
        .map(|c| {
            if (c as u32) > 0x2E80 {
                size
            } else if c.is_ascii_uppercase() {
                // Bold UI labels run a little wider than the default face.
                size * 0.64
            } else {
                size * 0.58
            }
        })
        .sum()
}

/// Cut `s` with an ellipsis so it fits `max_w` at font size `size`.
fn truncate(s: &str, size: f32, max_w: f32) -> String {
    if text_width(s, size) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0.0f32;
    for c in s.chars() {
        let cw = text_width(&c.to_string(), size);
        if w + cw > max_w - size * 0.9 {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push('…');
    out
}

/// Cut the *front* of `s` with a leading ellipsis (for long paths shown in the
/// settings panel, where the tail — the folder name — is the informative part).
fn truncate_left(s: &str, size: f32, max_w: f32) -> String {
    if text_width(s, size) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut start = 0;
    while start + 1 < chars.len() && text_width(&format!("…{}", chars[start..].iter().collect::<String>()), size) > max_w {
        start += 1;
    }
    format!("…{}", chars[start..].iter().collect::<String>())
}

/// Draw a frosted-glass card: wide blurred shadow → thin outer rim → glass
/// body → top sheen.
#[allow(clippy::too_many_arguments)]
fn glass_card(
    out: &mut Vec<String>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
    body_alpha: &str,
    shadow_alpha: &str,
) {
    let w = x1 - x0;
    let h = y1 - y0;
    out.push(rrect_blur(x0 - 3.0, y0 + 5.0, w + 6.0, h + 10.0, r + 3.0, BLACK, shadow_alpha, 14.0));
    out.push(rrect(x0 - 1.0, y0 - 1.0, w + 2.0, h + 2.0, r + 1.0, WHITE, "9E"));
    out.push(rrect(x0, y0, w, h, r, GLASS, body_alpha));
    let sheen = (h * 0.36).min(22.0);
    out.push(rrect_blur(x0 + r * 0.5, y0 + 1.0, w - r, sheen, sheen * 0.5, WHITE, "E2", 9.0));
    out.push(rrect(x0 + r, y0 + 1.5, w - 2.0 * r, 1.0, 0.5, WHITE, "A8"));
}

// ---- vector icons ----------------------------------------------------------
//
// Glyph metrics were tuned against the bold labels: the control-bar glyphs sit
// around 17–19 px (about 1.25× the 14–15 px labels) with slightly thicker
// strokes so they stay crisp and read as bold rather than oversized.

fn icon_play(out: &mut Vec<String>, cx: f32, cy: f32, s: f32, color: &str, alpha: &str) {
    out.push(poly(
        &[(cx - s * 0.62, cy - s), (cx + s * 0.96, cy), (cx - s * 0.62, cy + s)],
        color,
        alpha,
    ));
}

fn icon_pause(out: &mut Vec<String>, cx: f32, cy: f32, s: f32, color: &str, alpha: &str) {
    let bw = s * 0.54;
    out.push(rrect(cx - s * 0.80, cy - s, bw, 2.0 * s, 2.2, color, alpha));
    out.push(rrect(cx + s * 0.26, cy - s, bw, 2.0 * s, 2.2, color, alpha));
}

fn icon_prev(out: &mut Vec<String>, cx: f32, cy: f32, s: f32, color: &str, alpha: &str) {
    let bw = s * 0.38;
    out.push(rrect(cx - s * 1.18, cy - s, bw, 2.0 * s, bw * 0.4, color, alpha));
    out.push(poly(&[(cx + s * 0.98, cy - s), (cx + s * 0.98, cy + s), (cx - s * 0.72, cy)], color, alpha));
}

fn icon_next(out: &mut Vec<String>, cx: f32, cy: f32, s: f32, color: &str, alpha: &str) {
    let bw = s * 0.38;
    out.push(poly(&[(cx - s * 0.98, cy - s), (cx - s * 0.98, cy + s), (cx + s * 0.72, cy)], color, alpha));
    out.push(rrect(cx + s * 0.80, cy - s, bw, 2.0 * s, bw * 0.4, color, alpha));
}

fn icon_loop(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str, one: bool) {
    let t = 2.4;
    out.push(rrect(cx - 8.6, cy - 7.4, 12.9, t, 1.2, color, alpha));
    out.push(poly(&[(cx + 2.6, cy - 10.0), (cx + 8.3, cy - 6.45), (cx + 2.6, cy - 2.9)], color, alpha));
    out.push(rrect(cx - 4.3, cy + 5.0, 12.9, t, 1.2, color, alpha));
    out.push(poly(&[(cx - 2.6, cy + 2.9), (cx - 8.3, cy + 6.45), (cx - 2.6, cy + 10.0)], color, alpha));
    if one {
        out.push(text(5, cx + 0.9, cy - 0.9, 12.0, color, None, true, "1"));
    }
}

fn icon_history(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(arc(cx, cy, 7.6, 2.6, 0.0, 360.0, color, alpha));
    out.push(rrect(cx - 1.2, cy - 5.4, 2.4, 6.4, 1.2, color, alpha));
    out.push(rrect(cx - 0.3, cy - 1.2, 4.6, 2.4, 1.2, color, alpha));
}

/// Outline camera: viewfinder hump, rounded body frame, lens ring + dot.
fn icon_camera(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    let bcy = cy + 1.2;
    let t = 2.3;
    // viewfinder hump on top of the body
    out.push(rrect(cx - 3.6, bcy - 9.2, 7.2, 3.2, 1.2, color, alpha));
    // body frame: 4 corner arcs (r=2.0, centred at ±6.3 / ±3.55) + 4 bars
    out.push(arc(cx - 6.3, bcy - 3.55, 2.0, t, 180.0, 270.0, color, alpha));
    out.push(arc(cx + 6.3, bcy - 3.55, 2.0, t, 270.0, 360.0, color, alpha));
    out.push(arc(cx + 6.3, bcy + 3.55, 2.0, t, 0.0, 90.0, color, alpha));
    out.push(arc(cx - 6.3, bcy + 3.55, 2.0, t, 90.0, 180.0, color, alpha));
    out.push(rrect(cx - 6.3, bcy - 6.75, 12.6, t, 0.5, color, alpha));
    out.push(rrect(cx - 6.3, bcy + 6.75 - t, 12.6, t, 0.5, color, alpha));
    out.push(rrect(cx - 9.5, bcy - 3.55, t, 7.1, 0.5, color, alpha));
    out.push(rrect(cx + 9.5 - t, bcy - 3.55, t, 7.1, 0.5, color, alpha));
    // lens
    out.push(arc(cx, bcy, 3.3, 2.0, 0.0, 360.0, color, alpha));
    out.push(circle(cx, bcy, 1.05, color, alpha));
}

fn icon_volume(out: &mut Vec<String>, cx: f32, cy: f32, muted: bool, color: &str, alpha: &str) {
    out.push(poly(
        &[
            (cx - 10.0, cy - 3.0),
            (cx - 6.1, cy - 3.0),
            (cx - 1.3, cy - 7.4),
            (cx - 1.3, cy + 7.4),
            (cx - 6.1, cy + 3.0),
            (cx - 10.0, cy + 3.0),
        ],
        color,
        alpha,
    ));
    if muted {
        out.push(poly(&[(cx + 0.8, cy - 1.2), (cx + 2.4, cy - 2.8), (cx + 8.7, cy + 3.5), (cx + 7.1, cy + 5.1)], color, alpha));
        out.push(poly(&[(cx + 7.1, cy - 2.8), (cx + 8.7, cy - 1.2), (cx + 2.4, cy + 5.1), (cx + 0.8, cy + 3.5)], color, alpha));
    } else {
        out.push(arc(cx + 0.4, cy, 5.2, 2.2, -48.0, 48.0, color, alpha));
        out.push(arc(cx + 0.4, cy, 9.1, 2.2, -48.0, 48.0, color, alpha));
    }
}

fn icon_fullscreen(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    let s = 7.8;
    let t = 2.4;
    let l = 6.2;
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let px = cx + sx * s;
        let py = cy + sy * s;
        let hx = if sx < 0.0 { px } else { px - l };
        let hy = if sy < 0.0 { py } else { py - t };
        out.push(rrect(hx, hy, l, t, 1.0, color, alpha));
        let vx = if sx < 0.0 { px } else { px - t };
        let vy = if sy < 0.0 { py } else { py - l };
        out.push(rrect(vx, vy, t, l, 1.0, color, alpha));
    }
}

fn icon_sliders(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    for (dy, kx) in [(-6.2f32, -3.1f32), (0.0, 3.1), (6.2, -1.3)] {
        let y = cy + dy;
        out.push(rrect(cx - 8.4, y - 1.1, 16.8, 2.2, 1.1, color, alpha));
        out.push(circle(cx + kx, y, 2.7, color, alpha));
    }
}

fn icon_list(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    for dy in [-6.2f32, 0.0, 6.2] {
        out.push(circle(cx - 7.2, cy + dy, 1.6, color, alpha));
        out.push(rrect(cx - 3.6, cy + dy - 1.2, 11.6, 2.4, 1.2, color, alpha));
    }
}

fn icon_plus(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(rrect(cx - 7.2, cy - 1.35, 14.4, 2.7, 1.35, color, alpha));
    out.push(rrect(cx - 1.35, cy - 7.2, 2.7, 14.4, 1.35, color, alpha));
}

fn icon_refresh(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(arc(cx, cy, 5.8, 2.5, -55.0, 235.0, color, alpha));
    let a = 235f32.to_radians();
    let (r, t) = (5.8f32, 4.2f32);
    let px = cx + r * a.cos();
    let py = cy + r * a.sin();
    let ta = a + std::f32::consts::FRAC_PI_2;
    let (tx, ty) = (ta.cos(), ta.sin());
    let (nx, ny) = (a.cos(), a.sin());
    out.push(poly(
        &[
            (px + tx * t, py + ty * t),
            (px + nx * 3.1 - tx, py + ny * 3.1 - ty),
            (px - nx * 3.1 - tx, py - ny * 3.1 - ty),
        ],
        color,
        alpha,
    ));
}

fn icon_sort(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(rrect(cx - 4.2, cy - 2.6, 2.1, 9.0, 1.0, color, alpha));
    out.push(poly(&[(cx - 7.4, cy - 1.3), (cx - 3.4, cy - 6.5), (cx + 0.6, cy - 1.3)], color, alpha));
    out.push(rrect(cx + 2.6, cy - 6.4, 2.1, 9.0, 1.0, color, alpha));
    out.push(poly(&[(cx - 0.6, cy + 1.3), (cx + 3.4, cy + 6.5), (cx + 7.4, cy + 1.3)], color, alpha));
}

fn icon_trash(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(rrect(cx - 3.0, cy - 7.8, 6.0, 2.3, 0.9, color, alpha));
    out.push(rrect(cx - 7.3, cy - 5.7, 14.6, 2.5, 1.0, color, alpha));
    out.push(poly(
        &[(cx - 5.7, cy - 2.6), (cx + 5.7, cy - 2.6), (cx + 4.5, cy + 7.4), (cx - 4.5, cy + 7.4)],
        color,
        alpha,
    ));
}

fn icon_film(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    let w = 13.2;
    let h = 10.6;
    let (x, y) = (cx - w / 2.0, cy - h / 2.0);
    let t = 1.9;
    out.push(rrect(x, y, w, t, 0.8, color, alpha));
    out.push(rrect(x, y + h - t, w, t, 0.8, color, alpha));
    out.push(rrect(x, y, t, h, 0.8, color, alpha));
    out.push(rrect(x + w - t, y, t, h, 0.8, color, alpha));
    out.push(poly(&[(cx - 1.9, cy - 2.3), (cx + 2.5, cy), (cx - 1.9, cy + 2.3)], color, alpha));
}

fn icon_note(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(circle(cx - 2.9, cy + 3.8, 2.7, color, alpha));
    out.push(rrect(cx - 0.7, cy - 6.2, 2.2, 9.8, 1.1, color, alpha));
    out.push(poly(
        &[(cx + 1.5, cy - 6.2), (cx + 6.2, cy - 4.5), (cx + 6.2, cy - 1.8), (cx + 1.5, cy - 3.5)],
        color,
        alpha,
    ));
}

fn icon_eq(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    for (dx, hh) in [(-4.8f32, 6.2f32), (-1.6, 10.6), (1.8, 7.4)] {
        out.push(rrect(cx + dx, cy - hh / 2.0, 2.8, hh, 1.2, color, alpha));
    }
}

/// Outline picture glyph: rounded frame, sun and two mountain peaks.
fn icon_image(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    let (w, h) = (15.0, 12.0);
    let (x, y) = (cx - w / 2.0, cy - h / 2.0);
    let t = 1.9;
    let r = 2.4;
    out.push(arc(x + r, y + r, r, t, 180.0, 270.0, color, alpha));
    out.push(arc(x + w - r, y + r, r, t, 270.0, 360.0, color, alpha));
    out.push(arc(x + w - r, y + h - r, r, t, 0.0, 90.0, color, alpha));
    out.push(arc(x + r, y + h - r, r, t, 90.0, 180.0, color, alpha));
    out.push(rrect(x + r, y, w - 2.0 * r, t, 0.5, color, alpha));
    out.push(rrect(x + r, y + h - t, w - 2.0 * r, t, 0.5, color, alpha));
    out.push(rrect(x, y + r, t, h - 2.0 * r, 0.5, color, alpha));
    out.push(rrect(x + w - t, y + r, t, h - 2.0 * r, 0.5, color, alpha));
    out.push(circle(cx - 3.4, cy - 2.2, 1.35, color, alpha));
    out.push(poly(
        &[
            (x + t + 0.6, y + h - t - 0.4),
            (cx - 1.6, cy - 0.2),
            (cx + 0.6, cy + 1.9),
            (cx + 2.6, cy + 0.3),
            (x + w - t - 0.6, y + h - t - 0.4),
        ],
        color,
        alpha,
    ));
}

/// Outline document glyph (import menu: 导入文件…).
fn icon_file(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    let (w, h) = (12.0, 15.0);
    let (x, y) = (cx - w / 2.0, cy - h / 2.0);
    let t = 2.0;
    out.push(rrect(x - t / 2.0 + 1.0, y, w + t - 2.0, t, 1.0, color, alpha));
    out.push(rrect(x - t / 2.0 + 1.0, y + h - t, w + t - 2.0, t, 1.0, color, alpha));
    out.push(rrect(x, y + 1.0, t, h / 2.0 - 1.0, 0.8, color, alpha));
    out.push(rrect(x, y + h / 2.0 - 0.5, t, h / 2.0 + 0.5, 0.8, color, alpha));
    out.push(rrect(x + w - t, y + 3.6, t, h - 3.6 - 1.0, 0.8, color, alpha));
    out.push(rrect(cx - 2.2, cy - 1.6, 4.4, 1.8, 0.8, color, alpha));
    out.push(rrect(cx - 2.2, cy + 2.0, 4.4, 1.8, 0.8, color, alpha));
}

/// Folder glyph (import menu: 导入文件夹…).
fn icon_folder(out: &mut Vec<String>, cx: f32, cy: f32, color: &str, alpha: &str) {
    out.push(rrect(cx - 8.2, cy - 6.4, 7.4, 3.4, 1.4, color, alpha));
    out.push(rrect(cx - 8.2, cy - 4.6, 16.4, 11.4, 2.2, color, alpha));
    out.push(rrect(cx - 6.0, cy - 2.6, 12.0, 1.4, 0.7, WHITE, "C8"));
}

fn speed_label(speed: f32) -> String {
    let hundredths = (speed * 100.0).round() as i32;
    if hundredths % 10 == 0 {
        format!("{:.1}x", speed)
    } else {
        format!("{:.2}x", speed)
    }
}

// ---------------------------------------------------------------------------
// Frame builder
// ---------------------------------------------------------------------------

/// Build the complete `ass-events` payload for the current overlay state.
/// Vector Glintova mark (modern flat squircle): blue→cyan gradient tile with a
/// clean rounded white play triangle and soft drop shadow — mirrors
/// `assets/logo.png` in ASS drawing commands. `size` is the design canvas.
fn draw_brand_mark(out: &mut Vec<String>, cx: f32, cy: f32, size: f32) {
    let s = size / 100.0;
    // Tile occupies 92% of the canvas (matches the 940/1024 px vector tile).
    let tile = 92.0 * s;
    let half = tile / 2.0;
    let r = 21.0 * s;
    let x0 = cx - half;
    let y0 = cy - half;
    // soft drop shadow under the tile
    out.push(rrect_blur(x0, y0 + 4.5 * s, tile, tile, r, BLACK, "A0", 9.0 * s));
    // flat gradient tile: base blue + cyan bloom bottom-right + white sheen
    out.push(rrect(x0, y0, tile, tile, r, TILE_BLUE, "00"));
    out.push(rrect_blur(
        x0 + tile * 0.42,
        y0 + tile * 0.42,
        tile * 0.50,
        tile * 0.50,
        r * 0.82,
        TILE_CYAN,
        "B8",
        8.0 * s,
    ));
    out.push(rrect_blur(
        x0 + tile * 0.06,
        y0 + tile * 0.05,
        tile * 0.66,
        tile * 0.32,
        12.0 * s,
        WHITE,
        "C8",
        9.0 * s,
    ));
    // white rounded play triangle, optically centered (same proportions as
    // the bitmap mark: tile-relative 0.369/0.312, 0.369/0.688, 0.734/0.500)
    let tri = [
        (x0 + tile * 0.369, y0 + tile * 0.312),
        (x0 + tile * 0.369, y0 + tile * 0.688),
        (x0 + tile * 0.734, y0 + tile * 0.500),
    ];
    let pts = rounded_tri_points(&tri, tile * 0.081);
    let shadow: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x + 3.0 * s, y + 5.0 * s)).collect();
    out.push(poly_blur(&shadow, BLACK, "96", 3.0 * s));
    out.push(poly(&pts, WHITE, "00"));
}

/// Rounded triangle outline: cubic-bezier corners with tangent distance `d`.
fn rounded_tri_points(v: &[(f32, f32); 3], d: f32) -> Vec<(f32, f32)> {
    let toward = |a: (f32, f32), b: (f32, f32)| -> (f32, f32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let k = (d / len).min(0.45);
        (a.0 + dx * k, a.1 + dy * k)
    };
    let lerp = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let mut pts = Vec::with_capacity(3 * 7);
    for i in 0..3 {
        let cur = v[i];
        let prev = v[(i + 2) % 3];
        let next = v[(i + 1) % 3];
        let t1 = toward(cur, prev);
        let t2 = toward(cur, next);
        let c1 = lerp(t1, cur, 2.0 / 3.0);
        let c2 = lerp(t2, cur, 2.0 / 3.0);
        let steps = 6;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let mt = 1.0 - t;
            let x = mt * mt * mt * t1.0 + 3.0 * mt * mt * t * c1.0 + 3.0 * mt * t * t * c2.0 + t * t * t * t2.0;
            let y = mt * mt * mt * t1.1 + 3.0 * mt * mt * t * c1.1 + 3.0 * mt * t * t * c2.1 + t * t * t * t2.1;
            pts.push((x, y));
        }
    }
    pts
}

/// Audio-only playback scene: dark blue-green backdrop, soft pulsing brand
/// glow behind a "cover" tile with the Glintova mark, the track title, and an
/// animated mirrored equalizer drawn from `time_pos` (so it freezes on pause
/// and loops with playback without any extra timer state).
fn draw_audio_scene(out: &mut Vec<String>, s: &HudState, w: f32, h: f32, vr: f32) {
    let t = s.time_pos.unwrap_or(0.0).max(0.0) as f32;
    // vertical backdrop gradient: deep navy → dark teal
    let bands = 12;
    for i in 0..bands {
        let f = i as f32 / (bands - 1) as f32;
        let c = ass_hex(lerp_rgb((9, 12, 24), (13, 44, 62), f * f));
        let y0 = h * i as f32 / bands as f32;
        let y1 = h * (i + 1) as f32 / bands as f32;
        out.push(draw_rect(0.0, y0, w, y1 - y0 + 1.0, &c, "00"));
    }

    // cover tile (compact layout in short windows, e.g. 720x270 after a
    // small video: shrink the tile and tighten the text so nothing overlaps)
    let compact = h < 380.0;
    let gx = vr / 2.0;
    let tile = if compact {
        (h * 0.20).clamp(44.0, 72.0)
    } else {
        (h * 0.235).clamp(64.0, 150.0)
    };
    let cy = if compact {
        (h * 0.24).clamp(40.0, h * 0.28)
    } else {
        (h * 0.345).clamp(70.0, h * 0.40)
    };
    let pulse = 0.5 + 0.5 * (t * 1.15).sin();
    out.push(circle_blur(gx, cy, tile * (0.70 + 0.05 * pulse), "FF8C1E", "B8", if compact { 12.0 } else { 22.0 }));
    let pw = tile * if compact { 1.24 } else { 1.34 };
    let plate_r = if compact { 14.0 } else { 26.0 };
    out.push(rrect_blur(gx - pw / 2.0, cy - pw / 2.0 + 6.0, pw, pw, plate_r, BLACK, "98", if compact { 6.0 } else { 10.0 }));
    out.push(rrect(gx - pw / 2.0 - 1.0, cy - pw / 2.0 - 1.0, pw + 2.0, pw + 2.0, plate_r + 1.0, WHITE, "A6"));
    out.push(rrect(gx - pw / 2.0, cy - pw / 2.0, pw, pw, plate_r, "161D2B", "40"));
    out.push(rrect_blur(gx - pw * 0.38, cy - pw / 2.0 + 3.0, pw * 0.76, pw * 0.30, plate_r * 0.55, WHITE, "C8", if compact { 5.0 } else { 8.0 }));
    draw_brand_mark(out, gx, cy - tile * 0.05, tile * if compact { 0.74 } else { 0.80 });

    // title + format
    let title_size = if compact { 15.0 } else { 18.0 };
    let tag_size = if compact { 11.0 } else { 12.5 };
    let tag_off = if compact { 18.0 } else { 25.0 };
    let title_y = cy + pw / 2.0 + if compact { 18.0 } else { 26.0 };
    let title = truncate(s.title, title_size, (vr * 0.72).max(120.0));
    out.push(text(5, gx, title_y, title_size, WHITE, Some("08"), true, &title));
    let ext = s.title.rsplit('.').next().unwrap_or("").to_ascii_uppercase();
    let tag = if ext.len() <= 5 && s.title.contains('.') {
        format!("{ext}  ·  {}", tr(s.lang, "音频", "Audio"))
    } else {
        tr(s.lang, "音频", "Audio").to_string()
    };
    out.push(text(5, gx, title_y + tag_off, tag_size, "B8D8FF", Some("48"), true, &tag));

    // equalizer bars (mirrored envelope, center tallest); while the control
    // bar is on screen the baseline stays above it
    let bar_reserve = if s.hud_visible {
        BAR_H + if compact { 12.0 } else { 24.0 }
    } else if compact {
        18.0
    } else {
        24.0
    };
    let base_y = (h * 0.88).min(h - bar_reserve);
    let bars_top = title_y + tag_off + 4.0;
    let max_h = ((base_y - bars_top) * 0.92).clamp(8.0, if compact { 72.0 } else { 124.0 });
    let total_w = (vr * 0.66).clamp(220.0, 760.0);
    let n: usize = 44;
    let step = total_w / n as f32;
    let bw = (step * 0.56).max(2.0);
    let x0 = gx - total_w / 2.0 + (step - bw) / 2.0;
    out.push(rrect(gx - total_w / 2.0, base_y + 2.0, total_w, 1.6, 0.8, WHITE, "C8"));
    for i in 0..n {
        let u = i as f32 / (n - 1) as f32;
        let m = (u - 0.5).abs() * 2.0;
        let env = 1.0 - m * m * 0.80;
        let ph = i as f32;
        let v = 0.44
            + 0.24 * (t * 2.7 + ph * 0.53).sin()
            + 0.17 * (t * 4.4 - ph * 0.29).sin()
            + 0.12 * (t * 7.3 + ph * 0.97).sin();
        let v = (v * env).clamp(0.07, 1.0);
        let bh = (max_h * v + 3.0).max(3.0);
        let c = ass_hex(lerp_rgb((70, 146, 255), (72, 226, 214), m));
        let bx = x0 + i as f32 * step;
        out.push(rrect(bx, base_y - bh, bw, bh, bw / 2.0, &c, "10"));
        // bright cap
        out.push(rrect(bx, base_y - bh, bw, (bw * 0.9).min(bh), bw / 2.0, WHITE, "8A"));
    }
}

/// Import menu card with two rows (打开文件… / 打开文件夹…), anchored below
/// the empty-state「打开」button.
fn draw_import_menu(out: &mut Vec<String>, s: &HudState, vr: f32, h: f32) {
    let (mx, my, mw, mh) = import_menu_rect(vr, h);
    glass_card(out, mx, my, mx + mw, my + mh, 12.0, "36", "C4");
    let items: [(Hit, IconFn, &str); 2] = [
        (Hit::ImportFile, icon_file, tr(s.lang, "打开文件…", "Open File…")),
        (Hit::ImportFolder, icon_folder, tr(s.lang, "打开文件夹…", "Open Folder…")),
    ];
    for (i, (hit, icon, label)) in items.iter().enumerate() {
        let (ix, iy, iw, ih) = import_item_rect(vr, h, i);
        let hot = s.hover == Some(*hit);
        let cy = iy + ih / 2.0;
        if hot {
            out.push(rrect(ix, iy + 2.0, iw, ih - 4.0, 8.0, ACCENT, "40"));
            out.push(rrect(ix + 1.0, iy + 3.0, iw - 2.0, 1.0, 0.5, WHITE, "9E"));
        }
        icon(out, ix + 22.0, cy, WHITE, if hot { "00" } else { "18" });
        out.push(text(
            4,
            ix + 42.0,
            cy,
            15.0,
            WHITE,
            if hot { None } else { Some("12") },
            true,
            label,
        ));
    }
}

pub fn build_hud(s: &HudState) -> String {
    let w = s.w as f32;
    let h = s.h as f32;
    let sbw = sidebar_w(w, s.sidebar_visible);
    let vr = w - sbw;
    let mut out: Vec<String> = Vec::new();

    // ---- audio-only visualizer scene (behind the chrome) ---------------------
    if s.audio_only && !s.empty && !s.mpv_visualizer {
        draw_audio_scene(&mut out, s, w, h, vr);
    }

    if s.empty {
        // Welcome screen: brand mark + title + a single「打开」button, centered
        // vertically as one group.
        let (cx, mark_cy, logo_size, title_cy, _) = empty_layout(vr, h);
        draw_brand_mark(&mut out, cx, mark_cy, logo_size);
        out.push(text(
            5,
            cx,
            title_cy,
            30.0,
            WHITE,
            Some("0F"),
            true,
            tr(s.lang, "Glintova 万能播放", "Glintova Universal Player"),
        ));
        let (bx, by, bw, bh) = open_button_rect(vr, h);
        let hot = s.hover == Some(Hit::OpenButton) || s.import_menu;
        out.push(rrect_blur(bx, by + 4.0, bw, bh, bh / 2.0, BLACK, "90", 8.0));
        out.push(rrect(bx, by, bw, bh, bh / 2.0, ACCENT, if hot { "00" } else { "10" }));
        if hot {
            out.push(rrect(bx, by, bw, bh, bh / 2.0, WHITE, "D2"));
        }
        out.push(rrect(bx + bh / 2.0, by + 1.0, bw - bh, 1.0, 0.5, WHITE, "B0"));
        out.push(text(
            5,
            bx + bw / 2.0,
            by + bh / 2.0,
            16.0,
            WHITE,
            None,
            true,
            tr(s.lang, "打开", "Open"),
        ));
    }

    // ---- playlist sidebar ---------------------------------------------------
    if sbw > 0.0 {
        draw_sidebar(&mut out, s, w, h, sbw);
    }

    // ---- import menu (opened from the empty-state「打开」button) ---------------
    if s.import_menu {
        draw_import_menu(&mut out, s, vr, h);
    }

    // ---- bottom control bar -------------------------------------------------
    if s.hud_visible && !s.empty {
        draw_control_bar(&mut out, s, w, h, vr, sbw > 0.0);
    }

    // ---- settings popover ---------------------------------------------------
    if s.settings_open {
        draw_settings(&mut out, s, w, h);
    }

    // ---- toast (above the settings panel: it reports settings actions) ------
    if let Some(msg) = s.toast {
        let tw = (text_width(msg, 15.0) + 52.0).clamp(160.0, (vr - 40.0).max(160.0));
        let tx = ((vr - tw) / 2.0).round();
        out.push(rrect_blur(tx, 20.0, tw, 40.0, 10.0, BLACK, "A0", 8.0));
        out.push(rrect(tx - 1.0, 19.0, tw + 2.0, 42.0, 11.0, WHITE, "DB"));
        out.push(rrect(tx, 20.0, tw, 40.0, 10.0, "2A2A2A", "00"));
        out.push(text(5, tx + tw / 2.0, 40.0, 15.0, WHITE, None, true, msg));
    }

    out.join("\n")
}

type IconFn = fn(&mut Vec<String>, f32, f32, &str, &str);

fn draw_sidebar(out: &mut Vec<String>, s: &HudState, w: f32, h: f32, sbw: f32) {
    let x0 = w - sbw;
    let x1 = w;
    out.push(draw_rect(x0, 0.0, sbw, h, PANEL, "00"));
    out.push(draw_rect(x0, 0.0, 1.0, h, WHITE, "E6"));

    // The sidebar shows either the playlist or the optional "最近播放" history.
    let rows: &[PlaylistRow] = if s.history_view { s.history } else { s.playlist };

    // header
    let title = if s.history_view {
        tr(s.lang, "最近播放", "Recent")
    } else {
        tr(s.lang, "播放列表", "Playlist")
    };
    out.push(text(7, x0 + 18.0, 13.0, 19.0, WHITE, None, true, title));
    // The count label only fits when the sidebar is wide enough to keep it
    // clear of the icon group on the right (hidden in the 240 px mid layout).
    let count = if s.history_view {
        match s.lang {
            Lang::Zh => format!("共 {} 条记录", rows.len()),
            Lang::En => format!("{} entries", rows.len()),
        }
    } else {
        match s.lang {
            Lang::Zh => format!("共 {} 项", s.playlist.len()),
            Lang::En => format!("{} items", s.playlist.len()),
        }
    };
    let count_x = x0 + 100.0;
    let icons_left = w - 110.0 - 15.0;
    if count_x + text_width(&count, 12.5) <= icons_left - 2.0 {
        out.push(text(7, count_x, 21.0, 12.5, DIM, None, true, &count));
    }
    let icons: [(IconFn, Hit); 4] = [
        (icon_plus, Hit::SidebarAdd),
        (icon_refresh, Hit::SidebarRefresh),
        (icon_sort, Hit::SidebarSort),
        (icon_trash, Hit::SidebarClear),
    ];
    for (i, (cx, cy)) in sidebar_icon_centers(w).iter().enumerate() {
        let hovered = s.hover == Some(icons[i].1);
        if hovered {
            out.push(rrect(cx - 15.0, cy - 15.0, 30.0, 30.0, 7.0, WHITE, "E3"));
        }
        let (color, alpha) = if hovered { (WHITE, "00") } else { (WHITE, "22") };
        (icons[i].0)(out, *cx, *cy, color, alpha);
    }
    out.push(draw_rect(x0, HEADER_H - 1.0, sbw, 1.0, WHITE, "E6"));

    // rows
    let vis = sidebar_visible_rows(h);
    let max_scroll = rows.len().saturating_sub(vis);
    let scroll = s.scroll.min(max_scroll);
    if s.history_view && rows.is_empty() {
        let (line1, line2) = if s.history_enabled {
            match s.lang {
                Lang::Zh => ("暂无播放记录", "打开过的媒体会显示在这里"),
                Lang::En => ("No history yet", "Opened media will appear here"),
            }
        } else {
            match s.lang {
                Lang::Zh => ("未开启播放历史", "设置 → 播放历史 可开启"),
                Lang::En => ("History is off", "Settings → History to enable"),
            }
        };
        out.push(text(8, x0 + sbw / 2.0, HEADER_H + 56.0, 15.0, WHITE, Some("30"), true, line1));
        out.push(text(8, x0 + sbw / 2.0, HEADER_H + 82.0, 12.5, WHITE, Some("50"), true, line2));
    }
    for vi in 0..vis {
        let idx = scroll + vi;
        let Some(item) = rows.get(idx) else {
            break;
        };
        let ry = HEADER_H + vi as f32 * ROW_H;
        let active = !s.history_view && s.current == Some(idx);
        let hovered = s.hover == Some(Hit::Row(idx));
        if active {
            out.push(rrect(x0 + 8.0, ry + 2.0, sbw - 16.0, ROW_H - 4.0, 6.0, "2E2E2E", "00"));
        } else if hovered {
            out.push(rrect(x0 + 8.0, ry + 2.0, sbw - 16.0, ROW_H - 4.0, 6.0, WHITE, "F2"));
        }
        let icy = ry + ROW_H / 2.0;
        let icx = x0 + 27.0;
        if active {
            icon_eq(out, icx, icy, BRAND, "00");
        } else if is_audio_name(item.name) {
            icon_note(out, icx, icy, WHITE, "30");
        } else if is_image_name(item.name) {
            icon_image(out, icx, icy, WHITE, "30");
        } else {
            icon_film(out, icx, icy, WHITE, "30");
        }
        let (color, alpha) = if active { (BRAND, None) } else { (WHITE, Some("1A")) };
        let name_w = sbw - 46.0 - if s.history_view { 16.0 } else { 62.0 };
        let name = truncate(item.name, 15.0, name_w);
        out.push(text(4, x0 + 46.0, icy, 15.0, color, alpha, true, &name));
        if !s.history_view {
            let dur = match (item.duration, is_image_name(item.name)) {
                (Some(d), _) => fmt_time(d),
                (None, true) => tr(s.lang, "图片", "Image").to_string(),
                (None, false) => "--:--".to_string(),
            };
            out.push(text(
                6,
                x1 - 16.0,
                icy,
                13.0,
                if active { BRAND } else { DIM },
                if active { None } else { Some("12") },
                true,
                &dur,
            ));
        }
    }

    // scrollbar
    if rows.len() > vis {
        let ty = HEADER_H + 4.0;
        let track_h = (h - HEADER_H - 14.0).max(20.0);
        let thumb_h = ((vis as f32 / rows.len() as f32) * track_h).max(28.0);
        let frac = scroll as f32 / max_scroll.max(1) as f32;
        let ty0 = ty + frac * (track_h - thumb_h);
        let sx = x1 - 6.0;
        out.push(rrect(sx, ty, 3.0, track_h, 1.5, WHITE, "EE"));
        out.push(rrect(sx, ty0, 3.0, thumb_h, 1.5, WHITE, "66"));
    }
    let _ = x0;
}

fn draw_control_bar(out: &mut Vec<String>, s: &HudState, w: f32, h: f32, vr: f32, sidebar: bool) {
    // translucent backdrop + top hairline
    out.push(draw_rect(0.0, h - BAR_H, vr, BAR_H, BLACK, "86"));
    out.push(draw_rect(0.0, h - BAR_H, vr, 1.0, WHITE, "E3"));

    // ---- progress -----------------------------------------------------------
    let dur = s.duration.unwrap_or(0.0);
    let pos = s.seek_preview.unwrap_or(s.time_pos.unwrap_or(0.0));
    let frac = if dur > 0.0 {
        (pos / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let (tx0, tx1) = track_span(w, sidebar);
    let cy = track_cy(h);
    let dragging = s.seek_preview.is_some();
    let hover_frac: Option<f64> = match s.hover {
        Some(Hit::Seek(f)) => Some(f),
        _ => None,
    };
    let hot = dragging || hover_frac.is_some();
    let th = if hot { 6.0 } else { 4.0 };
    out.push(rrect(tx0, cy - th / 2.0, tx1 - tx0, th, th / 2.0, WHITE, "B0"));
    let fw = ((tx1 - tx0) * frac).max(0.0);
    if fw > 0.5 {
        out.push(rrect(tx0, cy - th / 2.0, fw.max(th), th, th / 2.0, BRAND, "00"));
    }
    let kx = (tx0 + fw).clamp(tx0, tx1);
    if dur > 0.0 || dragging {
        let kr = if hot { 7.5 } else { 5.5 };
        out.push(circle(kx, cy + 1.2, kr + 1.6, BLACK, "8C"));
        out.push(circle(kx, cy, kr, WHITE, "00"));
    }

    // time read-outs
    out.push(text(4, 16.0, cy, 14.0, WHITE, Some("00"), true, &fmt_time(pos)));
    let tot = if dur > 0.0 { fmt_time(dur) } else { "--:--".to_string() };
    out.push(text(6, vr - 16.0, cy, 14.0, WHITE, Some("1F"), true, &tot));

    // hover bubble above the knob: position + what a click does
    if let Some(f) = hover_frac.filter(|_| dur > 0.0 && !dragging) {
        let bx_raw = tx0 + (tx1 - tx0) * f as f32;
        let msg = format!(
            "{}  {}",
            fmt_time(f * dur),
            if s.paused {
                tr(s.lang, "播放(Space)", "Play (Space)")
            } else {
                tr(s.lang, "暂停(Space)", "Pause (Space)")
            }
        );
        let bw = (text_width(&msg, 13.0) + 32.0).max(104.0);
        let bx = (bx_raw - bw / 2.0).clamp(tx0.min(8.0), (vr - bw - 8.0).max(8.0));
        let by = cy - 46.0;
        out.push(rrect_blur(bx, by + 3.0, bw, 30.0, 7.0, BLACK, "90", 6.0));
        out.push(rrect(bx, by, bw, 30.0, 7.0, "2C2C2C", "00"));
        out.push(rrect(bx, by, bw, 1.0, 0.5, WHITE, "D9"));
        out.push(text(5, bx + bw / 2.0, by + 15.5, 13.0, WHITE, None, true, &msg));
    }

    // ---- buttons ------------------------------------------------------------
    let bcy = buttons_cy(h);
    let hot_btn = |hit: Hit| s.hover == Some(hit);
    for (hit, (bx, by, bw, bh)) in button_rects(w, h, sidebar) {
        if hot_btn(hit) {
            out.push(rrect(bx - 2.0, by - 2.0, bw + 4.0, bh + 4.0, 9.0, WHITE, "E2"));
        }
        let cx = bx + bw / 2.0;
        let base_alpha = if hot_btn(hit) { "00" } else { "14" };
        match hit {
            Hit::Settings => icon_sliders(out, cx, bcy, WHITE, base_alpha),
            Hit::PlaylistToggle => {
                let c = if s.sidebar_visible { BRAND } else { WHITE };
                let a = if s.sidebar_visible || hot_btn(hit) { "00" } else { "14" };
                icon_list(out, cx, bcy, c, a);
            }
            Hit::HistoryToggle => {
                let active = s.history_view && s.sidebar_visible;
                let c = if active { BRAND } else { WHITE };
                let a = if active || hot_btn(hit) { "00" } else { "14" };
                icon_history(out, cx, bcy, c, a);
            }
            Hit::Screenshot => icon_camera(out, cx, bcy, WHITE, base_alpha),
            Hit::Prev => icon_prev(out, cx, bcy, 8.2, WHITE, base_alpha),
            Hit::Next => icon_next(out, cx, bcy, 8.2, WHITE, base_alpha),
            Hit::PlayPause => {
                if s.paused {
                    icon_play(out, cx + 1.4, bcy, 10.0, WHITE, if hot_btn(hit) { "00" } else { "08" });
                } else {
                    icon_pause(out, cx, bcy, 9.9, WHITE, if hot_btn(hit) { "00" } else { "08" });
                }
            }
            Hit::Loop => {
                let c = if s.loop_active { BRAND } else { WHITE };
                let a = if s.loop_active || hot_btn(hit) { "00" } else { "4A" };
                icon_loop(out, cx, bcy, c, a, s.loop_one);
            }
            Hit::Mute => icon_volume(out, cx, bcy, s.muted, if s.muted { BRAND } else { WHITE }, base_alpha),
            Hit::Speed => {
                out.push(text(5, cx, bcy, 15.0, WHITE, Some(base_alpha), true, &speed_label(s.speed)));
            }
            Hit::Fullscreen => icon_fullscreen(out, cx, bcy, WHITE, base_alpha),
            _ => {}
        }
    }

    // ---- volume slider popover (on speaker hover) ----------------------------
    let vol_hot = matches!(s.hover, Some(Hit::Mute) | Some(Hit::VolumeSlider(_)));
    if vol_hot {
        let (px, py, pw, ph) = volume_popup_rect(w, h, sidebar);
        out.push(rrect_blur(px, py + 3.0, pw, ph, 12.0, BLACK, "90", 6.0));
        out.push(rrect(px, py, pw, ph, 12.0, "2C2C2C", "00"));
        out.push(rrect(px + 12.0, py + 1.0, pw - 24.0, 1.0, 0.5, WHITE, "D9"));
        let (y_top, y_bot) = volume_track_span(w, h, sidebar);
        let cxv = px + pw / 2.0;
        let frac = (s.volume / VOLUME_MAX).clamp(0.0, 1.0);
        out.push(rrect(cxv - 2.5, y_top, 5.0, y_bot - y_top, 2.5, WHITE, "B0"));
        let fh = ((y_bot - y_top) * frac).max(0.0);
        if fh > 0.5 {
            let fh = fh.max(5.0);
            out.push(rrect(cxv - 2.5, y_bot - fh, 5.0, fh, 2.5, BRAND, "00"));
        }
        let ky = (y_bot - (y_bot - y_top) * frac).clamp(y_top, y_bot);
        out.push(circle(cxv, ky + 1.0, 7.5, BLACK, "66"));
        out.push(circle(cxv, ky, 6.0, WHITE, "00"));
    }
}

fn draw_settings(out: &mut Vec<String>, s: &HudState, w: f32, h: f32) {
    let (px, py, pw, ph) = settings_rect(w, h);
    let header_h = PANEL_TITLE_H * settings_scale(h);
    glass_card(out, px, py, px + pw, py + ph, PANEL_R, "36", "C4");

    out.push(text(7, px + 20.0, py + header_h * 0.24, 18.0, WHITE, None, true, tr(s.lang, "设置", "Settings")));
    out.push(text(
        3,
        px + pw - 20.0,
        py + header_h - 4.0,
        12.5,
        WHITE,
        Some("30"),
        true,
        tr(
            s.lang,
            "↑↓ 选择  ←→ 调整  Enter 切换  Esc 关闭",
            "↑↓ Select  ←→ Adjust  Enter Toggle  Esc Close",
        ),
    ));

    for (i, label) in setting_labels(s.lang).iter().enumerate().take(SETTING_COUNT) {
        let (rx, ry, rw, rh) = settings_row_rect(w, h, i);
        let selected = i == s.settings_sel;
        let rcy = ry + rh / 2.0;
        if selected {
            out.push(rrect_blur(rx, ry + 3.5, rw, rh - 6.0, 9.0, ACCENT, "5A", 4.0));
            out.push(rrect(rx, ry + 3.0, rw, rh - 6.0, 8.5, ACCENT, "40"));
            out.push(rrect(rx + 1.0, ry + 4.0, rw - 2.0, 1.0, 0.5, WHITE, "9E"));
        }
        out.push(text(
            4,
            rx + 14.0,
            rcy,
            16.0,
            WHITE,
            if selected { None } else { Some("12") },
            true,
            label,
        ));
        let val_alpha: Option<&str> = if selected { None } else { Some("4A") };

        let toggle = match i {
            4 => Some(s.values.mute),
            5 => Some(s.values.fullscreen),
            6 => Some(s.values.on_top),
            ROW_HISTORY => Some(s.values.history),
            #[cfg(windows)]
            ROW_MULTI_WINDOW => Some(s.values.multi_window),
            #[cfg(windows)]
            ROW_SPACE_PREVIEW => Some(s.values.space_preview),
            _ => None,
        };
        if let Some(on) = toggle {
            // boolean rows → glass toggle switch
            let (sww, swh) = (40.0, 24.0);
            let sx = rx + rw - 12.0 - sww;
            let sy = rcy - swh / 2.0;
            if on {
                out.push(rrect_blur(sx - 1.0, sy, sww + 2.0, swh, swh / 2.0, ACCENT, "9A", 5.0));
                out.push(rrect(sx, sy, sww, swh, swh / 2.0, ACCENT, "00"));
            } else {
                out.push(rrect_blur(sx - 1.0, sy, sww + 2.0, swh, swh / 2.0, BLACK, "C8", 4.0));
                out.push(rrect(sx, sy, sww, swh, swh / 2.0, WHITE, "4A"));
            }
            let kx = if on { sx + sww - 12.0 } else { sx + 12.0 };
            out.push(circle(kx, rcy + 1.0, 11.0, BLACK, "66"));
            out.push(circle(kx, rcy, 10.0, WHITE, "00"));
        } else {
            match i {
                // quick-seek step → seconds + mini glass slider (1–30 s)
                2 => {
                    let v = ((s.values.seek_step as f64 - SEEK_STEP_MIN) / (SEEK_STEP_MAX - SEEK_STEP_MIN))
                        .clamp(0.0, 1.0) as f32;
                    out.push(text(6, rx + rw - 14.0, rcy, 15.0, WHITE, val_alpha, true, &s.values.value(2, s.lang)));
                    if let Some((sx0, sx1)) = settings_slider_span(rx, rw, 2) {
                        let sw = sx1 - sx0;
                        out.push(rrect(sx0, rcy - 2.0, sw, 4.0, 2.0, WHITE, "5E"));
                        out.push(rrect(sx0, rcy - 2.0, (sw * v).max(4.0), 4.0, 2.0, ACCENT, "00"));
                        out.push(circle(sx0 + sw * v, rcy, 7.0, WHITE, "00"));
                    }
                }
                // volume → percentage + mini glass slider (0–200%)
                3 => {
                    let vol = (s.values.volume / VOLUME_MAX).clamp(0.0, 1.0);
                    out.push(text(6, rx + rw - 14.0, rcy, 15.0, WHITE, val_alpha, true, &s.values.value(3, s.lang)));
                    if let Some((sx0, sx1)) = settings_slider_span(rx, rw, 3) {
                        let sw = sx1 - sx0;
                        out.push(rrect(sx0, rcy - 2.0, sw, 4.0, 2.0, WHITE, "5E"));
                        out.push(rrect(sx0, rcy - 2.0, (sw * vol).max(4.0), 4.0, 2.0, ACCENT, "00"));
                        out.push(circle(sx0 + sw * vol, rcy, 7.0, WHITE, "00"));
                    }
                }
                // enumerated rows → value text
                _ => {
                    out.push(text(6, rx + rw - 14.0, rcy, 15.0, WHITE, val_alpha, true, &s.values.value(i, s.lang)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(w: f32, h: f32) -> HitCtx {
        HitCtx {
            w,
            h,
            sidebar: true,
            hud: true,
            rows: 10,
            scroll: 2,
            empty: false,
            import_menu: false,
            volume_hot: false,
        }
    }

    #[test]
    fn every_button_hits_its_own_rect() {
        let (w, h) = (1280.0, 720.0);
        let c = ctx(w, h);
        for (hit, (x, y, bw, bh)) in button_rects(w, h, true) {
            assert_eq!(hit_test(&c, x + bw / 2.0, y + bh / 2.0), Some(hit), "{hit:?}");
        }
    }

    #[test]
    fn seek_fraction_spans_the_track() {
        let (w, _h) = (1280.0, 720.0);
        let (x0, x1) = track_span(w, true);
        assert_eq!(seek_fraction(w, true, x0), 0.0);
        assert_eq!(seek_fraction(w, true, x1), 1.0);
        assert_eq!(seek_fraction(w, true, x0 - 50.0), 0.0);
        assert_eq!(seek_fraction(w, true, x1 + 50.0), 1.0);
        assert!((track_width(w, true) - (x1 - x0)).abs() < 1e-4);
        assert!(track_width(w, true) > 200.0);
    }

    #[test]
    fn volume_popup_is_vertical_and_maps_y_to_fraction() {
        let (w, h) = (1280.0, 720.0);
        let mut c = ctx(w, h);
        c.volume_hot = true;
        let (px, py, pw, ph) = volume_popup_rect(w, h, true);
        let (y_top, y_bot) = volume_track_span(w, h, true);
        let cx = px + pw / 2.0;
        assert!(ph > pw, "volume popover is vertical (got {pw}x{ph})");
        // The popover stays above the control bar with an 8 px gap, so it
        // never overlaps the progress track or transport buttons.
        assert!(py + ph <= h - BAR_H - 8.0 + 0.01, "popup overlaps control bar");
        // Top of the track = 100 %, bottom = 0 %.
        match hit_test(&c, cx, y_top) {
            Some(Hit::VolumeSlider(f)) => assert!(f > 0.99, "f={f}"),
            other => panic!("expected VolumeSlider at track top, got {other:?}"),
        }
        match hit_test(&c, cx, y_bot) {
            Some(Hit::VolumeSlider(f)) => assert!(f < 0.01, "f={f}"),
            other => panic!("expected VolumeSlider at track bottom, got {other:?}"),
        }
        assert!((volume_fraction(w, h, true, y_top + (y_bot - y_top) / 2.0) - 0.5).abs() < 1e-6);
        // Popover stays inside the video area and inside the window.
        assert!(px >= 8.0 && px + pw <= w - sidebar_w(w, true) - 8.0 + 0.01);
        assert!(py >= 8.0 && py + ph < h);
        // Just outside the popover (to the left) is bare video again.
        let cy = (y_top + y_bot) / 2.0;
        assert_eq!(hit_test(&c, px - 40.0, cy), None);
        // Hidden popover is not interactive: its area is bare video, and the
        // seek track under the speaker column is still a seek (no volume hijack).
        let idle = ctx(w, h);
        assert_eq!(hit_test(&idle, cx, cy), None);
        let (mx, my, mw, mh) = mute_button_rect(w, h, true);
        let mcx = mx + mw / 2.0;
        assert!(matches!(hit_test(&idle, mcx, track_cy(h)), Some(Hit::Seek(_))));
        // Moving up from the speaker: the bridge column above the button keeps
        // the popover open until the slider itself is reached.
        let gap_y = (py + ph + (h - BAR_H)) / 2.0;
        assert_eq!(hit_test(&c, cx, gap_y), Some(Hit::Mute));
        assert_eq!(hit_test(&c, mcx, my + mh - 2.0), Some(Hit::Mute));
    }

    #[test]
    fn settings_numeric_sliders_are_clickable_both_ways() {
        let (w, h) = (1280.0, 720.0);
        for row in [2usize, 3] {
            let (rx, ry, rw, rh) = settings_row_rect(w, h, row);
            let cy = ry + rh / 2.0;
            let (sx0, sx1) = settings_slider_span(rx, rw, row).expect("slider row");
            let lo = settings_slider_hit(w, h, row, sx0, cy).expect("left hit");
            let hi = settings_slider_hit(w, h, row, sx1, cy).expect("right hit");
            let mid = settings_slider_hit(w, h, row, (sx0 + sx1) / 2.0, cy).expect("mid hit");
            assert!(lo < 0.01, "row {row} left={lo}");
            assert!(hi > 0.99, "row {row} right={hi}");
            assert!((mid - 0.5).abs() < 0.02, "row {row} mid={mid}");
            // Clicking the label area is not a slider hit (it keeps the
            // keyboard-style increment behaviour).
            assert_eq!(settings_slider_hit(w, h, row, rx + 4.0, cy), None);
            assert_eq!(settings_slider_fraction(w, h, row, sx0), Some(0.0));
            assert_eq!(settings_slider_fraction(w, h, row, sx1), Some(1.0));
        }
        let (rx0, ry0, _, rh0) = settings_row_rect(w, h, 0);
        assert_eq!(settings_slider_hit(w, h, 0, rx0 + 200.0, ry0 + rh0 / 2.0), None);
    }

    #[test]
    fn sidebar_rows_and_icons() {
        let (w, h) = (1280.0, 720.0);
        let c = ctx(w, h);
        assert_eq!(hit_test(&c, w - 10.0, HEADER_H + ROW_H * 0.5), Some(Hit::Row(2)));
        let expected = [Hit::SidebarAdd, Hit::SidebarRefresh, Hit::SidebarSort, Hit::SidebarClear];
        for (i, (cx, cy)) in sidebar_icon_centers(w).iter().enumerate() {
            assert_eq!(hit_test(&c, *cx, *cy), Some(expected[i]));
        }
    }

    #[test]
    fn settings_rows_are_hit_testable() {
        let zh = setting_labels(Lang::Zh);
        let en = setting_labels(Lang::En);
        assert!(zh.contains(&"加载字幕"));
        assert_eq!(zh[ROW_AUDIO_TRACK], "音轨");
        assert_eq!(zh[ROW_HISTORY], "播放历史");
        assert_eq!(zh[ROW_SCREENSHOT_DIR], "截图保存位置");
        assert_eq!(zh[ROW_LANGUAGE], "语言");
        assert_eq!(zh.last(), Some(&"语言"));
        assert_eq!(en[ROW_AUDIO_TRACK], "Audio track");
        assert_eq!(en[ROW_HISTORY], "History");
        assert_eq!(en[ROW_SCREENSHOT_DIR], "Screenshot folder");
        assert_eq!(en[ROW_LANGUAGE], "Language");
        assert_eq!(en.last(), Some(&"Language"));
        #[cfg(windows)]
        {
            assert_eq!(zh[ROW_MULTI_WINDOW], "多开窗口");
            assert_eq!(zh[ROW_SPACE_PREVIEW], "空格快速预览");
            assert_eq!(zh[ROW_DEFAULT_PLAYER], "设为默认播放器");
            assert_eq!(en[ROW_MULTI_WINDOW], "Multiple windows");
            assert_eq!(en[ROW_SPACE_PREVIEW], "Space quick preview");
            assert_eq!(en[ROW_DEFAULT_PLAYER], "Default player");
        }
        for (w, h) in [(1280.0, 720.0), (940.0, 360.0), (480.0, 270.0)] {
            for i in 0..SETTING_COUNT {
                let (x, y, rw, rh) = settings_row_rect(w, h, i);
                let hit = settings_hit(w, h, x + rw / 2.0, y + rh / 2.0);
                assert_eq!(hit, Some(i), "row {i} at {w}x{h}");
            }
            let (px, py, pw, ph) = settings_rect(w, h);
            assert!(px >= 0.0 && px + pw <= w, "x bounds at {w}x{h}");
            assert!(py >= 0.0 && py + ph <= h + 0.01, "panel {ph} overflows {h}");
            assert_eq!(settings_hit(w, h, 5.0, 5.0), None);
        }
    }

    #[test]
    fn english_values_translate() {
        let values = SettingsValues {
            hwdec: "Auto".to_string(),
            hud: "Auto-hide",
            seek_step: 5.0,
            volume: 100.0,
            mute: true,
            fullscreen: false,
            on_top: false,
            audio_track: "1/2 · Chinese".to_string(),
            history: false,
            #[cfg(windows)]
            multi_window: false,
            #[cfg(windows)]
            space_preview: false,
            screenshot_dir: "C:\\Pictures\\Glintova".to_string(),
            language: "System".to_string(),
        };
        assert_eq!(values.value(2, Lang::En), "5 s");
        assert_eq!(values.value(4, Lang::En), "On");
        assert_eq!(values.value(5, Lang::En), "Off");
        assert_eq!(values.value(7, Lang::En), "Choose file…");
        #[cfg(windows)]
        assert_eq!(values.value(ROW_MULTI_WINDOW, Lang::En), "Off");
        #[cfg(windows)]
        assert_eq!(values.value(ROW_SPACE_PREVIEW, Lang::En), "Off");
        #[cfg(windows)]
        assert_eq!(values.value(ROW_DEFAULT_PLAYER, Lang::En), "Open Settings");
        assert_eq!(values.value(ROW_LANGUAGE, Lang::En), "System");
        assert_eq!(values.value(2, Lang::Zh), "5 秒");
        assert_eq!(values.value(4, Lang::Zh), "开");
        assert_eq!(values.value(ROW_LANGUAGE, Lang::Zh), "System");
    }

    #[test]
    fn top_left_video_area_has_no_logo_button() {
        let (w, h) = (1280.0, 720.0);
        let c = ctx(w, h);
        // The old in-window brand button is gone: the top-left of the picture
        // is bare video (click toggles play / pause).
        assert_eq!(hit_test(&c, 39.0, 37.0), None);
        assert_eq!(hit_test(&c, 20.0, 20.0), None);
    }

    #[test]
    fn empty_open_button_and_import_menu_are_hit_testable() {
        for (w, h) in [(900.0, 600.0), (480.0, 270.0)] {
            let mut c = ctx(w, h);
            c.sidebar = false;
            c.hud = false;
            c.empty = true;
            let (bx, by, bw, bh) = open_button_rect(w, h);
            assert_eq!(hit_test(&c, bx + bw / 2.0, by + bh / 2.0), Some(Hit::OpenButton));
            assert!(bx >= 0.0 && by >= 0.0 && bx + bw <= w && by + bh <= h);
            assert_eq!(hit_test(&c, w - 10.0, h - 10.0), None);
            // Menu open: items hit, anything else is MenuBlank; card stays on screen.
            c.import_menu = true;
            for (i, expect) in [Hit::ImportFile, Hit::ImportFolder].iter().enumerate() {
                let (ix, iy, iw, ih) = import_item_rect(w, h, i);
                assert_eq!(hit_test(&c, ix + iw / 2.0, iy + ih / 2.0), Some(*expect));
            }
            assert_eq!(hit_test(&c, 5.0, h - 5.0), Some(Hit::MenuBlank));
            let (mx, my, mw, mh) = import_menu_rect(w, h);
            assert!(mx >= 0.0 && mx + mw <= w && my >= 0.0 && my + mh <= h);
            if h >= 400.0 {
                assert!(my > by + bh, "menu sits below the open button");
            }
        }
    }

    #[test]
    fn empty_welcome_group_is_vertically_centered() {
        for (w, h) in [(1280.0, 720.0), (800.0, 450.0), (480.0, 270.0)] {
            let (cx, mark_cy, logo_size, title_cy, btn_y) = empty_layout(w, h);
            assert!((cx - w / 2.0).abs() < 1e-3);
            let top = mark_cy - logo_size / 2.0;
            let bottom = btn_y + OPEN_BTN_H;
            assert!(top >= 0.0 && bottom <= h, "group overflows at {w}x{h}");
            assert!(
                ((top + bottom) / 2.0 - h / 2.0).abs() <= 1.0,
                "group not centered at {w}x{h}: top={top} bottom={bottom}"
            );
            assert!(mark_cy < title_cy && title_cy < btn_y);
            let (bx, by, bw, bh) = open_button_rect(w, h);
            assert_eq!(by, btn_y.round());
            assert!((bx + bw / 2.0 - w / 2.0).abs() <= 1.0);
            assert_eq!(bh, OPEN_BTN_H);
        }
    }

    #[test]
    fn audio_scene_renders_only_for_audio_only() {
        let values = SettingsValues {
            hwdec: "自动".to_string(),
            hud: "自动隐藏",
            seek_step: 5.0,
            volume: 100.0,
            mute: false,
            fullscreen: false,
            on_top: false,
            audio_track: "1/1 · 中文".to_string(),
            history: false,
            #[cfg(windows)]
            multi_window: false,
            #[cfg(windows)]
            space_preview: true,
            screenshot_dir: "C:\\Users\\Someone\\Pictures\\Glintova".to_string(),
            language: "跟随系统".to_string(),
        };
        let base = |audio_only: bool, mpv_visualizer: bool, hud_visible: bool| HudState {
            w: 900,
            h: 560,
            time_pos: Some(12.3),
            duration: Some(180.0),
            paused: false,
            hud_visible,
            settings_open: false,
            settings_sel: 0,
            values: &values,
            sidebar_visible: false,
            playlist: &[],
            history: &[],
            history_view: false,
            history_enabled: false,
            current: Some(0),
            scroll: 0,
            hover: None,
            seek_preview: None,
            speed: 1.0,
            loop_active: true,
            loop_one: false,
            muted: false,
            volume: 100.0,
            toast: None,
            empty: false,
            import_menu: false,
            audio_only,
            mpv_visualizer,
            title: "Demo Track.flac",
            lang: Lang::Zh,
        };
        let with_scene = build_hud(&base(true, false, false));
        assert!(with_scene.contains("Demo Track.flac"));
        assert!(with_scene.contains("FLAC"));
        // No HUD: bar is hidden but the scene is still drawn (not an empty overlay).
        let hidden = build_hud(&base(false, false, false));
        assert!(hidden.is_empty());
        // Animation follows time_pos.
        let mut later = base(true, false, false);
        later.time_pos = Some(12.45);
        assert_ne!(with_scene, build_hud(&later));
        // mpv native visualizer active → overlay scene skipped.
        assert!(build_hud(&base(true, true, false)).is_empty());
        // Long paths truncate from the front in the settings value.
        assert_eq!(truncate_left("C:\\a\\b\\c", 15.0, 500.0), "C:\\a\\b\\c");
        assert!(truncate_left("C:\\Users\\Someone\\Pictures\\Glintova", 15.0, 120.0).starts_with('…'));
    }

    #[test]
    fn fmt_time_formats() {
        assert_eq!(fmt_time(0.0), "00:00");
        assert_eq!(fmt_time(65.4), "01:05");
        assert_eq!(fmt_time(3661.0), "1:01:01");
        assert_eq!(fmt_time(-1.0), "00:00");
        assert_eq!(fmt_time(f64::NAN), "00:00");
    }
}
