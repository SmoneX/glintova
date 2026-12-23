// SPDX-License-Identifier: GPL-3.0-or-later
//! Video output back-ends.
//!
//! Glintova draws video itself through mpv's render API instead of giving mpv a
//! native window (`--wid`):
//!
//! * Windows → D3D11 render API (`MPV_RENDER_API_TYPE_D3D11`): mpv's gpu-next
//!   (libplacebo) renders straight into our DXGI flip-model swap chain. This is
//!   the only path on Windows that allows zero-copy D3D11VA hardware decoding
//!   in combination with the OpenGL-free render API (no ANGLE needed).
//! * Linux (Ubuntu) and `--gl` on Windows → OpenGL render API with glutin. On
//!   Linux the context comes from X11 (GLX/EGL) or Wayland (EGL), picked
//!   automatically by winit; mpv decodes with VAAPI/NVDEC through its own
//!   `hwdec=auto-safe` probing and renders through the client GL context
//!   (8-bit RGBA8).

pub mod gl;

#[cfg(windows)]
pub mod d3d11;

use std::ffi::c_void;
use std::sync::Arc;

use glintova_core::ffi::{MpvApi, MpvRenderUpdateFn};
use glintova_core::Player;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

pub trait Painter {
    /// Draw the current mpv frame and present it. Must be called on the thread
    /// owning the GPU context (the winit event loop thread).
    ///
    /// # Safety
    /// The window must be alive and `width`/`height` must be non-zero.
    unsafe fn render(&self, width: u32, height: u32);

    /// Resize the underlying surface / swap chain.
    ///
    /// # Safety
    /// Same thread requirements as [`Painter::render`].
    unsafe fn resize(&mut self, width: u32, height: u32);

    /// Free the mpv render context. MUST be called before the mpv core is
    /// destroyed. Idempotent.
    ///
    /// # Safety
    /// Same thread requirements as [`Painter::render`].
    unsafe fn release(&mut self);

}

/// Desktop window attributes shared by every back-end.
///
/// Native Windows frame: caption bar with the system minimize / maximize /
/// close buttons, system border resize, Aero Snap and Alt+F4 all come from
/// Windows itself. The client area below the caption is fully ours for video
/// and the player overlay.
/// Glintova mark embedded in the binary, used as the window / taskbar icon.
/// Wayland compositors ignore client-side icons; Windows and X11 show it.
fn app_icon() -> Option<winit::window::Icon> {
    let bytes = include_bytes!("../../../../assets/icon-128.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes[..]));
    decoder.set_transformations(png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 0xff])
            .collect(),
        _ => return None,
    };
    winit::window::Icon::from_rgba(rgba, info.width, info.height).ok()
}

pub fn window_attributes(visible: bool) -> WindowAttributes {
    use winit::dpi::LogicalSize;
    let attrs = WindowAttributes::default()
        .with_title("Glintova")
        .with_inner_size(LogicalSize::new(1280.0, 720.0))
        .with_min_inner_size(LogicalSize::new(480.0, 270.0))
        .with_visible(visible);
    match app_icon() {
        Some(icon) => attrs.with_window_icon(Some(icon)),
        None => attrs,
    }
}

/// Dark caption bar on Windows 10/11 (DWM immersive dark mode); the rounded
/// corners are the normal Windows 11 window corners.
#[cfg(windows)]
fn apply_windows_chrome(window: &Window) {
    use std::ffi::c_void;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut c_void,
            attribute: u32,
            value: *const c_void,
            size: u32,
        ) -> i32;
    }

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

    let Ok(handle) = window.window_handle() else {
        return;
    };
    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
        let hwnd = win32.hwnd.get() as *mut c_void;
        let dark: u32 = 1;
        let rc_dark = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const u32 as *const c_void,
                4,
            )
        };
        crate::log!("windows chrome: native frame, dark caption={}", rc_dark == 0);
    }
}

/// Create the window plus the best available painter.
///
/// On Windows this first tries D3D11 (fast path, zero-copy hwdec); if that fails
/// (e.g. remote desktop without D3D11) it transparently falls back to OpenGL.
/// `force_gl` skips D3D11 entirely. `ten_bit` requests the 10-bit D3D11 swap
/// chain (`R10G10B10A2_UNORM`); it is ignored by the OpenGL backend.
#[allow(clippy::too_many_arguments)]
pub fn create_surface(
    event_loop: &ActiveEventLoop,
    api: Arc<MpvApi>,
    player: &Player,
    force_gl: bool,
    ten_bit: bool,
    visible: bool,
    update_cb: MpvRenderUpdateFn,
    update_ctx: *mut c_void,
) -> Result<(Arc<Window>, Box<dyn Painter>), String> {
    #[cfg(not(windows))]
    let _ = (force_gl, ten_bit); // Windows-only switches; Linux is always OpenGL 8-bit
    #[cfg(windows)]
    if !force_gl {
        match event_loop.create_window(window_attributes(visible)) {
            Ok(window) => {
                let window = Arc::new(window);
                #[cfg(windows)]
                apply_windows_chrome(&window);
                match d3d11::D3d11Painter::create(
                    Arc::clone(&api),
                    player,
                    Arc::clone(&window),
                    update_cb,
                    update_ctx,
                    ten_bit,
                ) {
                    Ok(painter) => return Ok((window, Box::new(painter))),
                    Err(e) => {
                        crate::log!(
                            "D3D11 renderer unavailable ({e}); falling back to OpenGL"
                        );
                        // Drop the D3D11 window; the GL path creates its own.
                        drop(window);
                    }
                }
            }
            Err(e) => return Err(format!("could not create window: {e}")),
        }
    }

    let (window, painter) =
        gl::GlPainter::create(event_loop, window_attributes(visible), api, player, update_cb, update_ctx)?;
    #[cfg(windows)]
    apply_windows_chrome(&window);
    Ok((window, Box::new(painter)))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_app_icon_decodes() {
        assert!(app_icon().is_some(), "assets/icon-128.png must decode to a winit icon");
    }
}
