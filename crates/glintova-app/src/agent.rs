// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows resident quick-preview agent (`--agent`).
//!
//! One hidden, warm Glintova process (libmpv + D3D11 render context already
//! initialised) that:
//!
//! * listens on a per-user named pipe (ACL restricted to the current user,
//!   no network port) for `OPEN <path>` / `PEEK <path>` / `SHOW` /
//!   `QUIT` / `QUIT_DISABLE` from other Glintova launches and tray actions,
//! * installs a low-level keyboard hook: pressing Space in an Explorer window
//!   with a media file selected opens the borderless preview of that file,
//! * shows a tray icon (double-click = open Glintova, right-click = quit and
//!   disable Space preview, or open).
//!
//! Space preview is on by default (fresh installs start the agent and register
//! the HKCU `Run` value `GlintovaQuickPreview`), but it is a normal visible
//! switch in Settings and the tray menu can quit and disable it, removing the
//! Run entry. When disabled, launches no longer start the agent.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
    HLOCAL, HINSTANCE, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NAMED_PIPE_MODE, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, SetProcessWorkingSetSize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, IFolderView2, IShellBrowser, IShellItemArray, IShellWindows, ShellWindows,
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    SID_STopLevelBrowser, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DispatchMessageW, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetGUIThreadInfo, GetMessageW, GetWindowThreadProcessId, GUITHREADINFO, KBDLLHOOKSTRUCT,
    LoadIconW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    SetWindowsHookExW, TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx, HHOOK, HICON,
    IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WH_KEYBOARD_LL, WNDCLASSEXW,
    WNDCLASS_STYLES,
};

use crate::app::{is_media_path, UserEvent};
use crate::log;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "GlintovaQuickPreview";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

// Window messages handled by the hidden agent window.
const WM_DESTROY: u32 = 0x0002;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_APP: u32 = 0x8000;
const WM_TRAY: u32 = WM_APP + 1;
const WM_PEEK_KEY: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;
const CMD_OPEN: u32 = 1;
const CMD_QUIT: u32 = 2;

static PROXY: OnceLock<winit::event_loop::EventLoopProxy<UserEvent>> = OnceLock::new();
static AGENT_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK: AtomicIsize = AtomicIsize::new(0);
static SPACE_DOWN: AtomicBool = AtomicBool::new(false);
/// Message timestamp (`KBDLLHOOKSTRUCT::time`) of the last accepted key-down;
/// a stuck DOWN latch older than 1.5 s is treated as a fresh press.
static SPACE_TICK: AtomicU32 = AtomicU32::new(0);

// ---- Explorer selection cache + Quick Look style follow -------------------
//
// All Shell COM work happens on the dedicated monitor thread, never inside
// the low-level keyboard hook (slow hook callbacks make Windows drop keys and
// eventually remove the hook). The hook only reads these atomics.
static SELECTION_HWND: AtomicIsize = AtomicIsize::new(0);
static SELECTION_MEDIA: AtomicBool = AtomicBool::new(false);
static SELECTION_EDITABLE: AtomicBool = AtomicBool::new(false);
static SELECTION_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static LAST_EXPLORER: AtomicIsize = AtomicIsize::new(0);
static LAST_NOTIFIED: Mutex<Option<PathBuf>> = Mutex::new(None);
static MONITOR_STARTED: AtomicBool = AtomicBool::new(false);

/// Per-user pipe name: session id + sanitized user name. The pipe's DACL is
/// restricted to the current user (see `ipc_thread`), so other accounts cannot
/// connect and there is no listening TCP port.
fn pipe_name() -> String {
    let mut session: u32 = 0;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
    }
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .collect();
    format!(r"\\.\pipe\glintova-agent-{session}-{user}")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Deliver one command line to the resident agent. Returns true when an agent
/// answered `OK` (used for single-instance hand-off and tray actions).
pub fn try_forward(line: &str) -> bool {
    let wname = wide(&pipe_name());
    unsafe {
        let Ok(h) = CreateFileW(
            PCWSTR(wname.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            return false;
        };
        let data = format!("{line}\n");
        let mut written = 0u32;
        if WriteFile(h, Some(data.as_bytes()), Some(&mut written), None).is_err() {
            let _ = CloseHandle(h);
            return false;
        }
        let mut buf = [0u8; 2];
        let mut got = 0u32;
        let ok = ReadFile(h, Some(&mut buf), Some(&mut got), None).is_ok();
        let _ = CloseHandle(h);
        ok && got == 2 && &buf == b"OK"
    }
}

/// Ask the running resident agent to exit (without changing the setting).
pub fn stop_agent() {
    let _ = try_forward("QUIT");
}

/// Space preview is on by default, but respects the user's setting: when
/// disabled in Settings (or via the tray "quit and disable" action), launches
/// neither write the autostart entry nor respawn the agent. When enabled, a
/// normal launch registers the Run entry and spawns the agent if none is
/// running (the agent itself must not spawn helper processes at startup: doing
/// so keeps Space-opened preview windows from taking the foreground).
pub fn ensure_always_on(self_agent: bool) {
    if !crate::store::load_prefs().space_preview_enabled {
        log!("space preview: disabled in settings");
        return;
    }
    if self_agent {
        log!("space preview: resident agent");
        return;
    }
    set_autostart(true);
    if try_forward("PING") {
        log!("space preview: resident agent running");
        return;
    }
    spawn_agent();
}

/// Ask the running resident agent to exit (uninstaller / maintenance) and
/// wait briefly for it to release the installed files.
pub fn quit_agent() {
    let _ = try_forward("QUIT");
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(80));
        if !try_forward("PING") {
            break;
        }
    }
}

/// Hand the process working set back to the OS. The resident agent keeps its
/// warm libmpv/D3D11 state (threads, handles), but idle pages are trimmed so
/// an unused preview agent stops holding ~200 MB of resident memory.
pub fn trim_working_set() -> bool {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX).is_ok()
    }
}

/// Trim shortly after the last playback stopped, so decoder/render buffers
/// released by the async `stop` command are included.
pub fn trim_working_set_later(tag: &'static str) {
    let _ = std::thread::Builder::new()
        .name("glintova-trim".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let ok = trim_working_set();
            log!(
                "{tag}: working set trimmed ({})",
                if ok { "ok" } else { "failed" }
            );
        });
}

/// Start another hidden `--agent` process (toggling 空格快速预览 on).
pub fn spawn_agent() {
    let Ok(exe) = std::env::current_exe() else { return };
    match std::process::Command::new(exe)
        .arg("--agent")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
    {
        Ok(_) => log!("agent: spawned"),
        Err(e) => log!("agent: spawn failed: {e}"),
    }
}

/// Write or remove the HKCU `Run` autostart entry for the agent.
pub fn set_autostart(on: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new("reg.exe");
    if on {
        let data = format!("\"{}\" --agent", exe.display());
        cmd.args(["add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &data, "/f"]);
    } else {
        cmd.args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]);
    }
    let _ = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    log!("agent: autostart {}", if on { "on" } else { "off" });
}

/// Called once from the winit event loop (hidden window already created):
/// starts the IPC listener thread and the Explorer hook + tray thread.
pub fn start(proxy: winit::event_loop::EventLoopProxy<UserEvent>) {
    let _ = PROXY.set(proxy.clone());
    ensure_selection_monitor(proxy);
    let _ = std::thread::Builder::new()
        .name("glintova-agent-ipc".to_string())
        .spawn(ipc_thread);
    let _ = std::thread::Builder::new()
        .name("glintova-agent-hook".to_string())
        .spawn(hook_thread);
}

/// Start the Explorer selection monitor once (a dedicated COM STA thread).
/// It feeds the Space-hook cache (preview agent) and powers Quick Look style
/// "switch preview when another file is clicked" (also for standalone
/// `--peek`).
pub fn ensure_selection_monitor(proxy: winit::event_loop::EventLoopProxy<UserEvent>) {
    if MONITOR_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = PROXY.set(proxy);
    let _ = std::thread::Builder::new()
        .name("glintova-selection".to_string())
        .spawn(selection_monitor_thread);
}

/// Give the foreground back to the last Explorer window the monitor saw
/// (after closing a preview, so pressing Space again works immediately).
pub fn refocus_last_explorer() {
    let h = LAST_EXPLORER.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let _ = SetForegroundWindow(HWND(h as *mut core::ffi::c_void));
    }
}

fn selection_monitor_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut last_desc: Option<String> = None;
    loop {
        match foreground_explorer() {
            Some(h) => {
                let hwnd = h.0 as isize;
                LAST_EXPLORER.store(hwnd, Ordering::SeqCst);
                let editable = focus_is_editable(h);
                let sel = unsafe { explorer_selection(h) };
                let path = match &sel {
                    Ok(p) if p.is_file() => Some(p.clone()),
                    _ => None,
                };
                let media = path.as_ref().map(|p| is_media_path(p)).unwrap_or(false);
                let desc = match &sel {
                    Ok(p) => format!("{} (media={media}, edit={editable})", p.display()),
                    Err(e) => format!("err: {e}"),
                };
                if last_desc.as_deref() != Some(desc.as_str()) {
                    log!("agent: selection: {desc}");
                    last_desc = Some(desc);
                }
                {
                    let mut cache = SELECTION_PATH.lock().unwrap_or_else(|e| e.into_inner());
                    *cache = if media { path.clone() } else { None };
                }
                SELECTION_HWND.store(hwnd, Ordering::SeqCst);
                SELECTION_EDITABLE.store(editable, Ordering::SeqCst);
                SELECTION_MEDIA.store(media && !editable, Ordering::SeqCst);
                if media {
                    if let Some(p) = path {
                        let notify = {
                            let mut last = LAST_NOTIFIED.lock().unwrap_or_else(|e| e.into_inner());
                            let changed = last.as_ref().map(|lp| lp != &p).unwrap_or(true);
                            if changed {
                                *last = Some(p.clone());
                            }
                            changed
                        };
                        if notify {
                            if let Some(proxy) = PROXY.get() {
                                let _ = proxy.send_event(UserEvent::ExplorerSelection(p));
                            }
                        }
                    }
                } else {
                    let mut last = LAST_NOTIFIED.lock().unwrap_or_else(|e| e.into_inner());
                    *last = None;
                }
                std::thread::sleep(Duration::from_millis(130));
            }
            None => {
                SELECTION_HWND.store(0, Ordering::SeqCst);
                SELECTION_MEDIA.store(false, Ordering::SeqCst);
                SELECTION_EDITABLE.store(false, Ordering::SeqCst);
                {
                    let mut cache = SELECTION_PATH.lock().unwrap_or_else(|e| e.into_inner());
                    *cache = None;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// True when keyboard focus in the Explorer window sits in a text input
/// (address bar, rename box, search box) so Space must not be intercepted.
fn focus_is_editable(explorer: HWND) -> bool {
    unsafe {
        let tid = GetWindowThreadProcessId(explorer, None);
        if tid == 0 {
            return false;
        }
        let mut gti: GUITHREADINFO = std::mem::zeroed();
        gti.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti).is_err() || gti.hwndFocus.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(gti.hwndFocus, &mut buf);
        if n <= 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&buf[..n as usize]);
        matches!(cls.as_str(), "Edit" | "ComboBox" | "RichEdit" | "RichEdit20W")
            || cls.starts_with("RichEdit")
    }
}

fn forward_agent_line(line: &str) {
    if let Some(p) = PROXY.get() {
        let _ = p.send_event(UserEvent::AgentLine(line.to_string()));
    }
}

fn ipc_thread() {
    let name = pipe_name();
    let wname = wide(&name);
    log!("agent: ipc named pipe {name}");
    loop {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let sd_ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;OW)"),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .is_ok()
        };
        if !sd_ok {
            log!("agent: pipe security descriptor failed");
            return;
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            ..Default::default()
        };
        let h = unsafe {
            let h = CreateNamedPipeW(
                PCWSTR(wname.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_DUPLEX.0 | FILE_FLAG_FIRST_PIPE_INSTANCE.0),
                NAMED_PIPE_MODE(
                    PIPE_TYPE_BYTE.0
                        | PIPE_READMODE_BYTE.0
                        | PIPE_WAIT.0
                        | PIPE_REJECT_REMOTE_CLIENTS.0,
                ),
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                Some(&sa),
            );
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            h
        };
        if h == INVALID_HANDLE_VALUE {
            let err = unsafe { GetLastError() };
            log!(
                "agent: pipe {name} busy ({err:?}), another agent is running; exiting"
            );
            forward_agent_line("QUIT");
            return;
        }
        unsafe {
            let connected = match ConnectNamedPipe(h, None) {
                Ok(()) => true,
                Err(_) => GetLastError() == ERROR_PIPE_CONNECTED,
            };
            if connected {
                let mut data: Vec<u8> = Vec::new();
                let mut buf = [0u8; 512];
                loop {
                    let mut n = 0u32;
                    if ReadFile(h, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..n as usize]);
                    if data.contains(&b'\n') || data.len() >= 4096 {
                        break;
                    }
                }
                let line = String::from_utf8_lossy(&data).trim().to_string();
                if !line.is_empty() {
                    let ok = b"OK\n";
                    let mut w = 0u32;
                    let _ = WriteFile(h, Some(ok), Some(&mut w), None);
                    let _ = FlushFileBuffers(h);
                    forward_agent_line(&line);
                }
            }
            let _ = DisconnectNamedPipe(h);
            let _ = CloseHandle(h);
        }
    }
}

// ---------------------------------------------------------------------------
// Explorer Space hook + tray (dedicated thread with a hidden window)
// ---------------------------------------------------------------------------

fn hook_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let hmod = GetModuleHandleW(None).map(|m| m.0).unwrap_or(std::ptr::null_mut());
        let hinstance = HINSTANCE(hmod);
        let class = w!("GlintovaAgentWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("GlintovaAgent"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        ) else {
            log!("agent: could not create hidden message window");
            CoUninitialize();
            return;
        };
        AGENT_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        add_tray(hwnd, hinstance);
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), Some(hinstance), 0) {
            Ok(h) => {
                HOOK.store(h.0 as isize, Ordering::SeqCst);
                log!("agent: explorer space hook installed");
            }
            Err(e) => log!("agent: keyboard hook failed: {e}"),
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        CoUninitialize();
    }
}

fn foreground_explorer() -> Option<HWND> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf);
        if n <= 0 {
            return None;
        }
        let cls = String::from_utf16_lossy(&buf[..n as usize]);
        if cls == "CabinetWClass" || cls == "ExploreWClass" {
            Some(hwnd)
        } else {
            None
        }
    }
}

/// Path of the first selected item in the given Explorer window, via Shell COM
/// (`IShellWindows` → `IShellBrowser` → `IFolderView2`).
unsafe fn explorer_selection(hwnd: HWND) -> Result<PathBuf, String> {
    use windows::Win32::System::Ole::IOleWindow;
    use windows::Win32::System::Variant::VT_I4;
    use windows::Win32::UI::Shell::IWebBrowser2;
    let shell: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)
        .map_err(|e| format!("cocreate: {e}"))?;
    let count = shell.Count().map_err(|e| format!("shell count: {e}"))?;
    let target = hwnd.0 as isize;
    let target_root = GetAncestor(hwnd, GA_ROOT);
    let mut seen: Vec<String> = Vec::new();
    for i in 0..count {
        let mut index = VARIANT::default();
        let v = &mut *index.Anonymous.Anonymous;
        v.vt = VT_I4;
        v.Anonymous.lVal = i;
        let Ok(disp) = shell.Item(&index) else { continue };
        let wb_hwnd = disp
            .cast::<IWebBrowser2>()
            .ok()
            .and_then(|wb| wb.HWND().ok())
            .map(|h| h.0);
        let ole_hwnd = disp
            .cast::<IShellBrowser>()
            .ok()
            .and_then(|b| b.cast::<IOleWindow>().ok())
            .and_then(|o| o.GetWindow().ok())
            .map(|w| w.0 as isize);
        seen.push(format!("wb={wb_hwnd:?} ole={ole_hwnd:?}"));
        let matches_target = |cand: Option<isize>| -> bool {
            let Some(c) = cand else { return false };
            if c == target {
                return true;
            }
            let ch = HWND(c as *mut core::ffi::c_void);
            let root = GetAncestor(ch, GA_ROOT);
            !root.0.is_null() && !target_root.0.is_null() && root.0 == target_root.0
        };
        // Exact hwnd match, or same top-level window (Win11 tabbed Explorer
        // reports child/other handles from IWebBrowser2/IOleWindow).
        let wb_match = matches_target(wb_hwnd);
        let ole_match = matches_target(ole_hwnd);
        if !wb_match && !ole_match {
            continue;
        }
        let sp: IServiceProvider = disp
            .cast()
            .map_err(|e| format!("cast-service-provider: {e}"))?;
        let browser: IShellBrowser = sp
            .QueryService(&SID_STopLevelBrowser)
            .map_err(|e| format!("query-service: {e}"))?;
        let view = browser
            .QueryActiveShellView()
            .map_err(|e| format!("query-view: {e}"))?;
        let folder: IFolderView2 = view.cast().map_err(|e| format!("cast-folder: {e}"))?;
        let items: IShellItemArray = folder
            .GetSelection(false)
            .map_err(|e| format!("get-selection: {e}"))?;
        let n = items.GetCount().map_err(|e| format!("items count: {e}"))?;
        if n == 0 {
            return Err("empty selection".to_string());
        }
        let item = items.GetItemAt(0).map_err(|e| format!("item: {e}"))?;
        let pw = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("display-name: {e}"))?;
        let s = pw.to_string().map_err(|e| format!("utf16: {e}"))?;
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
        return Ok(PathBuf::from(s));
    }
    Err(format!("no shell window for hwnd {hwnd:?}; seen {seen:?}"))
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0 as u32;
        if kb.vkCode == 0x20 {
            // VK_SPACE. Only fast atomics + foreground class check here: the
            // Shell COM selection lookup lives on the monitor thread.
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if let Some(fg) = foreground_explorer() {
                    let cache_ok = fg.0 as isize == SELECTION_HWND.load(Ordering::SeqCst)
                        && SELECTION_MEDIA.load(Ordering::SeqCst)
                        && !SELECTION_EDITABLE.load(Ordering::SeqCst);
                    if cache_ok {
                        let now = kb.time;
                        let last = SPACE_TICK.load(Ordering::SeqCst);
                        let first = !SPACE_DOWN.load(Ordering::SeqCst)
                            || now.wrapping_sub(last) > 1500;
                        SPACE_DOWN.store(true, Ordering::SeqCst);
                        if first {
                            SPACE_TICK.store(now, Ordering::SeqCst);
                            let h = AGENT_HWND.load(Ordering::SeqCst);
                            if h != 0 {
                                let _ = PostMessageW(
                                    Some(HWND(h as *mut core::ffi::c_void)),
                                    WM_PEEK_KEY,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        // Swallow the first press and its auto-repeats so
                        // Explorer does not react while Space is held.
                        return LRESULT(1);
                    }
                }
            } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                SPACE_DOWN.store(false, Ordering::SeqCst);
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Icon resource `1` embedded by build.rs (`Ok`), falling back to the stock icon.
unsafe fn tray_icon(hinstance: HINSTANCE) -> (HICON, bool) {
    // Resource ids are integer atoms passed in the pointer slot (MAKEINTRESOURCE).
    let res = PCWSTR::from_raw(std::ptr::without_provenance::<u16>(1));
    match LoadImageW(Some(hinstance), res, IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR) {
        Ok(h) => (HICON(h.0), true),
        Err(_) => (
            LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            false,
        ),
    }
}

fn tray_tip_text() -> String {
    let lang = crate::i18n::resolve(&crate::store::load_prefs().language);
    crate::i18n::tr(lang, "Glintova 空格快速预览", "Glintova Space Quick Preview").to_string()
}

/// Refresh the tray tooltip after the UI language changed.
pub fn refresh_tray_language() {
    let h = AGENT_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(h as *mut core::ffi::c_void),
            uID: TRAY_ID,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        for (i, c) in tray_tip_text().encode_utf16().take(127).enumerate() {
            nid.szTip[i] = c;
        }
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

unsafe fn add_tray(hwnd: HWND, hinstance: HINSTANCE) {
    let (hicon, embedded) = tray_icon(hinstance);
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: hicon,
        ..Default::default()
    };
    for (i, c) in tray_tip_text().encode_utf16().take(127).enumerate() {
        nid.szTip[i] = c;
    }
    let ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
    log!(
        "agent: tray icon {} ({})",
        if ok { "added" } else { "failed" },
        if embedded { "embedded icon" } else { "stock icon" }
    );
}

unsafe fn remove_tray(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let lang = crate::i18n::resolve(&crate::store::load_prefs().language);
    let open_label = match lang {
        crate::i18n::Lang::Zh => w!("打开 Glintova"),
        crate::i18n::Lang::En => w!("Open Glintova"),
    };
    let quit_label = match lang {
        crate::i18n::Lang::Zh => w!("退出并禁用空格预览"),
        crate::i18n::Lang::En => w!("Quit and disable Space preview"),
    };
    let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN as usize, open_label);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT as usize, quit_label);
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        None,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    match cmd.0 as u32 {
        CMD_OPEN => forward_agent_line("SHOW"),
        CMD_QUIT => forward_agent_line("QUIT_DISABLE"),
        _ => {}
    }
    let _ = PostMessageW(Some(hwnd), 0, WPARAM(0), LPARAM(0));
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PEEK_KEY => {
            // No COM here: use the monitor's cached selection.
            if let Some(h) = foreground_explorer() {
                let cache_ok = h.0 as isize == SELECTION_HWND.load(Ordering::SeqCst)
                    && SELECTION_MEDIA.load(Ordering::SeqCst)
                    && !SELECTION_EDITABLE.load(Ordering::SeqCst);
                if cache_ok {
                    let path = {
                        let cache = SELECTION_PATH.lock().unwrap_or_else(|e| e.into_inner());
                        cache.clone()
                    };
                    if let Some(path) = path {
                        if is_media_path(&path) {
                            log!("agent: explorer space -> {}", path.display());
                            forward_agent_line(&format!("PEEK {}", path.display()));
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_TRAY => {
            let ev = lparam.0 as u32;
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_menu(hwnd);
            } else if ev == WM_LBUTTONDBLCLK {
                forward_agent_line("SHOW");
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray(hwnd);
            let h = HOOK.swap(0, Ordering::SeqCst);
            if h != 0 {
                let _ = UnhookWindowsHookEx(HHOOK(h as *mut core::ffi::c_void));
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
