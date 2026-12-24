// SPDX-License-Identifier: GPL-3.0-or-later
//! Glintova — an instant, offline, spacebar-driven media preview player.
//!
//! Usage: `glintova [OPTIONS] [FILE]`

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
#[cfg(windows)]
mod agent;
#[cfg(windows)]
mod assoc;
mod i18n;
mod logging;
mod overlay;
mod painter;
mod raw;
mod store;
#[cfg(windows)]
mod titlebar;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use app::{App, UserEvent};
use glintova_core::MpvApi;
use winit::event_loop::EventLoop;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/SmoneX/glintova";

#[derive(Debug, Clone)]
pub struct CliOptions {
    pub path: Option<PathBuf>,
    /// Force the OpenGL renderer on Windows (Linux is always OpenGL).
    pub force_gl: bool,
    /// mpv `--hwdec` mode.
    pub hwdec: String,
    /// Append engine log (mpv info level + lifecycle) to this file.
    pub log_file: Option<PathBuf>,
    /// Close the window automatically after N milliseconds (smoke tests).
    pub auto_close_ms: Option<u64>,
    pub volume: Option<f64>,
    pub start: Option<f64>,
    pub mute: bool,
    /// Prefer the 10-bit `R10G10B10A2_UNORM` D3D11 swap chain (`--8bit` disables).
    pub ten_bit: bool,
    /// Windows: run as the resident quick-preview agent (tray + Explorer Space).
    pub agent: bool,
    /// Windows: ask a running resident agent to exit, then quit (uninstaller).
    pub quit_agent: bool,
    /// Open the file in the borderless Quick Look style preview window.
    pub peek: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            path: None,
            force_gl: false,
            hwdec: "auto-safe".to_string(),
            log_file: None,
            auto_close_ms: None,
            volume: None,
            start: None,
            mute: false,
            ten_bit: true,
            agent: false,
            quit_agent: false,
            peek: false,
        }
    }
}

enum Parsed {
    Run(CliOptions),
    Help,
    Version,
    Error(String),
}

fn parse_cli(args: Vec<OsString>) -> Parsed {
    let mut cli = CliOptions::default();
    let mut it = args.into_iter().peekable();
    while let Some(arg) = it.next() {
        let Some(s) = arg.to_str().map(|s| s.to_string()) else {
            // Non-UTF-8 argument: treat as file path.
            if cli.path.is_none() {
                cli.path = Some(PathBuf::from(arg));
                continue;
            }
            return Parsed::Error("unexpected argument".to_string());
        };
        match s.as_str() {
            "-h" | "--help" => return Parsed::Help,
            "-V" | "--version" => return Parsed::Version,
            "--gl" => cli.force_gl = true,
            "--gl-backend" => cli.force_gl = true,
            "--8bit" => cli.ten_bit = false,
            "--agent" => cli.agent = true,
            "--quit-agent" => cli.quit_agent = true,
            "--peek" => cli.peek = true,
            "--no-hwdec" => cli.hwdec = "no".to_string(),
            "--hwdec" => match it.next().and_then(|v| v.into_string().ok()) {
                Some(v) => cli.hwdec = v,
                None => return Parsed::Error("--hwdec needs a value".to_string()),
            },
            "--log" => match it.next() {
                Some(v) => cli.log_file = Some(PathBuf::from(v)),
                None => return Parsed::Error("--log needs a file path".to_string()),
            },
            "--auto-close-ms" => match it.next().and_then(|v| v.into_string().ok()).and_then(|v| v.parse().ok()) {
                Some(v) => cli.auto_close_ms = Some(v),
                None => return Parsed::Error("--auto-close-ms needs a number".to_string()),
            },
            "--volume" => match it.next().and_then(|v| v.into_string().ok()).and_then(|v| v.parse().ok()) {
                Some(v) => cli.volume = Some(v),
                None => return Parsed::Error("--volume needs a number".to_string()),
            },
            "--start" => match it.next().and_then(|v| v.into_string().ok()).and_then(|v| v.parse().ok()) {
                Some(v) => cli.start = Some(v),
                None => return Parsed::Error("--start needs a number of seconds".to_string()),
            },
            "--mute" => cli.mute = true,
            "--" => {
                if let Some(p) = it.next() {
                    cli.path = Some(PathBuf::from(p));
                }
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Parsed::Error(format!("unknown option `{other}`"));
            }
            _ => {
                if cli.path.is_none() {
                    cli.path = Some(PathBuf::from(arg));
                } else {
                    return Parsed::Error("only one file can be opened at a time".to_string());
                }
            }
        }
    }
    Parsed::Run(cli)
}

fn help_text(lang: i18n::Lang) -> String {
    match lang {
        i18n::Lang::Zh => format!(
            "Glintova {VERSION} — 秒开、离线、空格键驱动的全能播放器\n\
             {REPO_URL}\n\
             \n\
             用法: glintova [选项] [文件 | 文件夹]\n\
             \n\
             不带文件启动时显示欢迎窗口（不会弹出文件选择框）；点击「打开」按钮、标题栏图标/标题文字、\n\
             按 Ctrl+O 或把文件拖进窗口即可打开。\n\
             打开文件时会自动把同文件夹的媒体（视频、音频、图片、相机 RAW 预览）加入右侧播放列表。\n\
             图片预览：JPG / PNG / WebP / BMP / TIFF / TGA / ICO / QOI / AVIF / PSD（合成图）等静态图，\n\
             动态 GIF，以及主流相机 RAW 的内嵌 JPEG 预览；截图默认保存到「图片\\Glintova」（可在设置中更改）。\n\
             窗口固定默认大小（1280×720，空格预览 800×450），不随媒体尺寸缩放。\n\
             \n\
             操作:\n\
             \x20 空格 / P        播放 / 暂停（暂停时按空格即快速预览播放；也可单击画面）\n\
             \x20 ← / →           快退 / 快进（步长可在设置里调，默认 5 秒）\n\
             \x20 ↑ / ↓           音量 +5 / -5\n\
             \x20 M               静音开关\n\
             \x20 A               切换音轨（配音/语言）\n\
             \x20 Home            回到开头\n\
             \x20 PageUp/PageDown 上一个 / 下一个（也支持鼠标滚轮）\n\
             \x20 F / F11         切换全屏（全屏时隐藏播放列表，Esc 退出全屏）\n\
             \x20 L               显示 / 隐藏右侧播放列表\n\
             \x20 Tab / H         控制条显示模式：自动隐藏 → 常显 → 隐藏\n\
             \x20 S               打开 / 关闭设置面板（也可点左下角滑杆按钮）\n\
             \x20   设置面板内：↑↓ 选择  ←→ 调整  Enter 切换  Esc 关闭\n\
             \x20   含 音轨 / 截图保存位置 / 语言（跟随系统·中文·English）；Windows 上还有「设为默认播放器」\n\
             \x20 标题栏图标或标题文字（Windows）  打开文件… / 打开文件夹…（追加到播放列表并在右侧显示）\n\
             \x20 Ctrl+O          打开（导入）媒体文件到播放列表\n\
             \x20 V               切换字幕轨道（关 / 已加载的各条字幕）\n\
             \x20   外挂字幕：同名字幕（如 movie.srt、movie.zh.ass）自动加载；也可把字幕文件拖进窗口，\n\
             \x20   或在设置面板选「加载字幕」手动选择\n\
             \x20 R               右侧栏在「播放列表」与「最近播放」（需在设置里开启历史）之间切换\n\
             \x20 Alt+F4          关闭窗口并立即释放文件（Windows 原生关闭）\n\
             预览模式（--peek，或 Windows 资源管理器里按空格键快速预览）:\n\
             \x20 空格 / Esc      关闭预览（同时释放文件句柄，文件可立即删除）\n\
             \x20 Enter           打开为正式播放器窗口\n\
             \x20 ← / →           同文件夹上一个 / 下一个媒体\n\
             \x20 拖动画面        移动预览窗口；单击画面 播放/暂停\n\
             \x20 资源管理器点选其他文件  预览立即跟随切换并自动播放\n\
             选项:\n\
             \x20 -h, --help              显示本帮助\n\
             \x20 -V, --version           显示版本\n\
             \x20 --gl                    强制使用 OpenGL 渲染后端（Windows 调试/回退；Linux 固定 OpenGL）\n\
             \x20 --8bit                  使用 8-bit 交换链（仅 Windows D3D11 有效；默认 10-bit R10G10B10A2）\n\
             \x20 --hwdec <mode>          mpv 硬解模式：auto-safe（默认）、auto、no（Windows 下 auto-safe/auto 均按 D3D11VA→DXVA2→软解 回退）\n\
             \x20 --no-hwdec              等同 --hwdec no\n\
             \x20 --peek                  以 Quick Look 式无边框预览窗打开文件\n\
             \x20 --agent                 Windows：以常驻快速预览代理启动（托盘 + 资源管理器空格预览；\n\
             \x20                          强制常驻，安装/启动时自动确保运行并写入开机自启，一般无需手动运行）\n\
             \x20 --quit-agent            Windows：通知正在运行的常驻代理退出（卸载时使用）\n\
             \x20 --volume <0-200>        初始音量\n\
             \x20 --mute                  静音启动\n\
             \x20 --start <秒>            从指定位置开始播放\n\
             \x20 --log <文件>            把播放引擎日志追加写入文件（排查硬解/格式问题）\n\
             \x20 --auto-close-ms <毫秒>  启动后自动关闭（冒烟测试用）\n\
             \n\
             环境变量:\n\
             \x20 GLINTOVA_MPV_LOG=all=v   传给 mpv 的 msg-level，调试用\n"
        ),
        i18n::Lang::En => format!(
            "Glintova {VERSION} — instant, offline, spacebar-driven media player\n\
             {REPO_URL}\n\
             \n\
             Usage: glintova [options] [file | folder]\n\
             \n\
             With no file argument the welcome window opens (no file dialog); use the Open button,\n\
             the title bar icon/title (Windows), Ctrl+O, or drag & drop.\n\
             Opening a file also adds the other media (video, audio, images, RAW previews) in its\n\
             folder to the playlist. Images: JPG/PNG/WebP/BMP/TIFF/TGA/ICO/QOI/AVIF/PSD (composite),\n\
             animated GIF, and embedded JPEG previews of mainstream camera RAW files.\n\
             Screenshots go to Pictures\\Glintova by default (configurable in Settings).\n\
             The window keeps its default size (1280x720; preview 800x450) and never resizes to fit media.\n\
             \n\
             Keys:\n\
             \x20 Space / P        Play / pause (also click the picture)\n\
             \x20 Left / Right     Seek backward / forward (step adjustable, default 5 s)\n\
             \x20 Up / Down        Volume +5 / -5\n\
             \x20 M                Mute toggle\n\
             \x20 A                Cycle audio track (dub / language)\n\
             \x20 Home             Jump to start\n\
             \x20 PageUp/PageDown  Previous / next item (mouse wheel too)\n\
             \x20 F / F11          Toggle fullscreen (hides the playlist; Esc exits)\n\
             \x20 L                Show / hide the playlist sidebar\n\
             \x20 Tab / H          Control bar mode: auto-hide -> always -> hidden\n\
             \x20 S                Open / close Settings (or click the sliders button)\n\
             \x20   In Settings: Up/Down select, Left/Right adjust, Enter toggle, Esc close\n\
             \x20   Includes audio track, screenshot folder, language (System / 中文 / English);\n\
             \x20   on Windows also Default player\n\
             \x20 Title bar icon or title text (Windows)  Open File... / Open Folder...\n\
             \x20 Ctrl+O           Open (import) media files into the playlist\n\
             \x20 V                Cycle subtitle tracks (off / each loaded subtitle)\n\
             \x20   Sidecar subtitles (movie.srt, movie.zh.ass, ...) load automatically; drop a\n\
             \x20   subtitle file on the window or use Settings -> Load subtitle\n\
             \x20 R                Toggle sidebar between Playlist and Recent (history must be on)\n\
             \x20 Alt+F4           Close the window and release the file immediately\n\
             Preview mode (--peek, or Space in Windows Explorer):\n\
             \x20 Space / Esc      Close the preview (releases the file handle)\n\
             \x20 Enter            Promote to a normal player window\n\
             \x20 Left / Right     Previous / next media in the same folder\n\
             \x20 Drag picture     Move the preview window; click picture = play / pause\n\
             \x20 Click another file in Explorer  Preview follows immediately and auto-plays\n\
             Options:\n\
             \x20 -h, --help              Show this help\n\
             \x20 -V, --version           Show version\n\
             \x20 --gl                    Force OpenGL backend (Windows debug/fallback; Linux always GL)\n\
             \x20 --8bit                  8-bit swap chain (Windows D3D11 only; default 10-bit)\n\
             \x20 --hwdec <mode>          mpv hwdec: auto-safe (default), auto, no\n\
             \x20 --no-hwdec              Same as --hwdec no\n\
             \x20 --peek                  Open the file in the borderless Quick Look preview\n\
             \x20 --agent                 Windows: run the resident quick-preview agent\n\
             \x20                         (forced on; ensured at every launch and registered to auto-start)\n\
             \x20 --quit-agent            Windows: ask the running resident agent to exit\n\
             \x20 --volume <0-200>        Initial volume\n\
             \x20 --mute                  Start muted\n\
             \x20 --start <seconds>       Start position\n\
             \x20 --log <file>            Append engine log to a file\n\
             \x20 --auto-close-ms <ms>    Auto close after N ms (smoke tests)\n\
             \n\
             Environment:\n\
             \x20 GLINTOVA_MPV_LOG=all=v   mpv msg-level for debugging\n"
        ),
    }
}

fn real_main() -> i32 {
    let cli = match parse_cli(std::env::args_os().skip(1).collect()) {
        Parsed::Help => {
            print!("{}", help_text(i18n::resolve(&store::load_prefs().language)));
            return 0;
        }
        Parsed::Version => {
            println!("glintova {VERSION}");
            return 0;
        }
        Parsed::Error(e) => {
            eprintln!("glintova: {e}\nTry `glintova --help`.");
            return 2;
        }
        Parsed::Run(cli) => cli,
    };

    if let Some(log_path) = &cli.log_file {
        if let Err(e) = logging::init_file(log_path) {
            eprintln!("glintova: cannot open log file {}: {e}", log_path.display());
        }
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    logging::write_line(format_args!("glintova {VERSION} starting (pid {})", std::process::id()));

    #[cfg(not(windows))]
    if cli.agent || cli.quit_agent {
        eprintln!("glintova: --agent / --quit-agent are only available on Windows");
        return 2;
    }

    #[cfg(windows)]
    if cli.quit_agent {
        agent::quit_agent();
        logging::write_line(format_args!("quit-agent: done"));
        return 0;
    }

    // Respect the visible Space-preview switch: if it is disabled in settings
    // (or via the tray), an --agent launch (e.g. left-over autostart) exits
    // quietly and cleans up the Run entry.
    #[cfg(windows)]
    if cli.agent && !store::load_prefs().space_preview_enabled {
        agent::set_autostart(false);
        logging::write_line(format_args!("agent: space preview disabled in settings; exiting"));
        return 0;
    }

    // Single-instance hand-off: if the resident quick-preview agent is
    // already warm, a plain launch (file or file picker) is forwarded to it
    // so the window appears instantly without re-initialising libmpv/D3D11.
    // When "Multiple windows" is enabled every launch opens its own window.
    #[cfg(windows)]
    {
        let plain = cli.log_file.is_none()
            && cli.auto_close_ms.is_none()
            && cli.volume.is_none()
            && cli.start.is_none()
            && !cli.mute
            && !cli.force_gl
            && cli.ten_bit
            && cli.hwdec == "auto-safe"
            && !cli.agent
            && !cli.peek
            && !store::load_prefs().multi_window;
        if plain {
            let line = match &cli.path {
                Some(p) => {
                    let abs = std::path::absolute(p).unwrap_or_else(|_| p.clone());
                    format!("OPEN {}", abs.display())
                }
                None => "SHOW".to_string(),
            };
            if agent::try_forward(&line) {
                logging::write_line(format_args!("forwarded to resident agent: {line}"));
                return 0;
            }
        }
    }

    let api = match MpvApi::load(&exe_dir) {
        Ok(api) => Arc::new(api),
        Err(e) => {
            logging::write_line(format_args!("fatal: {e}"));
            let _ = rfd::MessageDialog::new()
                .set_title("Glintova")
                .set_description(format!("无法加载播放引擎 libmpv。\n\n{e}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
            return 1;
        }
    };

    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => {
            logging::write_line(format_args!("fatal: cannot create event loop: {e}"));
            return 1;
        }
    };
    let wake_proxy = event_loop.create_proxy();
    let pump_proxy = event_loop.create_proxy();
    let mut app = App::new(api, cli, wake_proxy, pump_proxy);
    match event_loop.run_app(&mut app) {
        Ok(()) => 0,
        Err(e) => {
            logging::write_line(format_args!("event loop error: {e}"));
            1
        }
    }
}

fn main() {
    let code = real_main();
    std::process::exit(code);
}