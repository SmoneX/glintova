// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows native title bar integration.
//!
//! Clicking the caption icon or the title text (which ends in "Glintova")
//! opens a small import menu ("打开文件…" / "打开文件夹…") instead of the
//! system menu, so files and folders can be opened straight from the window
//! frame. The rest of the caption remains draggable / double-clickable.

use std::sync::OnceLock;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetWindowRect, GetWindowTextW,
    PostMessageW, SetForegroundWindow, SetWindowPos, TrackPopupMenu, HTCAPTION, HTSYSMENU,
    HWND_NOTOPMOST, HWND_TOPMOST, MF_STRING, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NCLBUTTONDOWN, WM_NULL,
};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::app::UserEvent;

const SUBCLASS_ID: usize = 0x474C_4E54; // 'GLNT'
static PROXY: OnceLock<EventLoopProxy<UserEvent>> = OnceLock::new();

/// Install the title-bar subclass on the main window (called once after the
/// winit window exists).
pub fn install(window: &Window, proxy: EventLoopProxy<UserEvent>) {
    let _ = PROXY.set(proxy);
    let Ok(handle) = window.window_handle() else {
        return;
    };
    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
        let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
        }
    }
}

/// Bring the window above others without activating it (Quick Look style
/// follow: the preview updates while Explorer keeps focus).
pub fn raise_no_activate(window: &Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
        let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        }
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NCLBUTTONDOWN {
        let hit = wparam.0 as u32;
        if hit == HTSYSMENU || (hit == HTCAPTION && caption_click_is_title(hwnd)) {
            show_import_menu(hwnd);
            return LRESULT(0);
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Whether the cursor is over the caption icon or the title text.
unsafe fn caption_click_is_title(hwnd: HWND) -> bool {
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return false;
    }
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_err() {
        return false;
    }
    let x = (pt.x - rc.left) as f32;
    let hdc = GetDC(Some(hwnd));
    let dpi = if hdc.0.is_null() {
        96
    } else {
        let d = GetDeviceCaps(Some(hdc), LOGPIXELSX);
        ReleaseDC(Some(hwnd), hdc);
        if d <= 0 {
            96
        } else {
            d
        }
    };
    let scale = dpi as f32 / 96.0;
    let mut buf = [0u16; 512];
    let n = GetWindowTextW(hwnd, &mut buf);
    let title = if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        String::new()
    };
    let mut text_w = 0.0f32;
    for c in title.chars() {
        // Caption text is ~12 px logical; CJK glyphs are ~2x ASCII width.
        text_w += if (c as u32) > 0x2E80 { 12.6 } else { 7.4 } * scale;
    }
    let icon_zone = 36.0 * scale;
    x >= 0.0 && x <= icon_zone + text_w + 14.0 * scale
}

unsafe fn show_import_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let lang = crate::i18n::resolve(&crate::store::load_prefs().language);
    let open_label = match lang {
        crate::i18n::Lang::Zh => w!("打开文件…"),
        crate::i18n::Lang::En => w!("Open File…"),
    };
    let folder_label = match lang {
        crate::i18n::Lang::Zh => w!("打开文件夹…"),
        crate::i18n::Lang::En => w!("Open Folder…"),
    };
    let _ = AppendMenuW(menu, MF_STRING, 1, open_label);
    let _ = AppendMenuW(menu, MF_STRING, 2, folder_label);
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
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    if let Some(proxy) = PROXY.get() {
        match cmd.0 as u32 {
            1 => {
                let _ = proxy.send_event(UserEvent::TitlebarImport { folder: false });
            }
            2 => {
                let _ = proxy.send_event(UserEvent::TitlebarImport { folder: true });
            }
            _ => {}
        }
    }
}
