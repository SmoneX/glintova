// SPDX-License-Identifier: GPL-3.0-or-later
//! OpenGL render-API backend (glutin).
//!
//! Used on Linux (X11 GLX/EGL or Wayland EGL) and as a fallback on Windows.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::num::NonZeroU32;
use std::ptr;
use std::sync::Arc;

use glintova_core::ffi::*;
use glintova_core::Player;
use glutin::config::ConfigTemplateBuilder;
use glutin::context::{
    ContextApi, ContextAttributesBuilder, GlProfile, PossiblyCurrentContext, Version,
};
use glutin::display::{Display, GetGlDisplay};
use glutin::prelude::*;
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

use super::Painter;

pub struct GlPainter {
    api: Arc<MpvApi>,
    rc: *mut MpvRenderContext,
    /// Heap-allocated so `get_proc_address_ctx` stays valid for the lifetime of `rc`.
    display: *mut Display,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
}

unsafe extern "C" fn gl_get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return ptr::null_mut();
    }
    let display = &*(ctx as *const Display);
    display.get_proc_address(CStr::from_ptr(name)) as *mut c_void
}

impl GlPainter {
    pub fn create(
        event_loop: &ActiveEventLoop,
        attrs: WindowAttributes,
        api: Arc<MpvApi>,
        player: &Player,
        update_cb: MpvRenderUpdateFn,
        update_ctx: *mut c_void,
    ) -> Result<(Arc<Window>, Self), String> {
        let template = ConfigTemplateBuilder::new()
            .with_depth_size(0)
            .with_stencil_size(0)
            .with_transparency(false);

        let (window, gl_config) = DisplayBuilder::new()
            .with_window_attributes(Some(attrs))
            .build(event_loop, template, |configs| {
                configs
                    .max_by_key(|c| c.num_samples())
                    .expect("at least one OpenGL config")
            })
            .map_err(|e| format!("could not create OpenGL window/config: {e}"))?;
        let window = Arc::new(
            window.ok_or_else(|| "glutin-winit did not return a window".to_string())?,
        );

        // Keep the Display alive for as long as the mpv render context exists.
        let display_raw = Box::into_raw(Box::new(gl_config.display()));
        let display: &Display = unsafe { &*display_raw };

        let raw_window_handle = window
            .window_handle()
            .map_err(|e| format!("window handle unavailable: {e}"))?
            .as_raw();

        // Ask for a modern core profile first (libplacebo / gpu-next needs GL >= 3.3),
        // then relax: 4.1 core -> 3.3 core -> whatever is available.
        let context_result = unsafe {
            let try_ctx = |api: ContextApi| {
                display.create_context(
                    &gl_config,
                    &ContextAttributesBuilder::new()
                        .with_context_api(api)
                        .with_profile(GlProfile::Core)
                        .build(Some(raw_window_handle)),
                )
            };
            try_ctx(ContextApi::OpenGl(Some(Version::new(4, 1))))
                .or_else(|_| try_ctx(ContextApi::OpenGl(Some(Version::new(3, 3)))))
                .or_else(|_| {
                    display.create_context(
                        &gl_config,
                        &ContextAttributesBuilder::new().build(Some(raw_window_handle)),
                    )
                })
        };
        let not_current = match context_result {
            Ok(c) => c,
            Err(e) => {
                unsafe { drop(Box::from_raw(display_raw)) };
                return Err(format!("could not create OpenGL context: {e}"));
            }
        };

        let surface_attrs = match window.build_surface_attributes(Default::default()) {
            Ok(a) => a,
            Err(e) => {
                unsafe { drop(Box::from_raw(display_raw)) };
                return Err(format!("could not build GL surface attributes: {e}"));
            }
        };
        let surface = match unsafe { display.create_window_surface(&gl_config, &surface_attrs) } {
            Ok(s) => s,
            Err(e) => {
                unsafe { drop(Box::from_raw(display_raw)) };
                return Err(format!("could not create GL window surface: {e}"));
            }
        };
        let context = match not_current.make_current(&surface) {
            Ok(c) => c,
            Err(e) => {
                unsafe { drop(Box::from_raw(display_raw)) };
                return Err(format!("could not make GL context current: {e}"));
            }
        };
        if let Some(interval) = NonZeroU32::new(1) {
            let _ = surface.set_swap_interval(&context, SwapInterval::Wait(interval));
        }

        // Load GL entry points for the tiny amount of GL we call directly.
        gl::load_with(|symbol| match CString::new(symbol) {
            Ok(c) => display.get_proc_address(c.as_c_str()),
            Err(_) => ptr::null(),
        });

        // mpv chooses the renderer itself when MPV_RENDER_PARAM_RENDERER is omitted:
        // gpu-next if it initializes on OpenGL, otherwise the legacy gpu renderer.
        let _ = player.set_property("gpu-api", "opengl");

        let mut init_params = MpvOpenglInitParams {
            get_proc_address: Some(gl_get_proc_address),
            get_proc_address_ctx: display_raw as *mut c_void,
        };
        let mut advanced: c_int = 1;
        let mut rc: *mut MpvRenderContext = ptr::null_mut();
        let mut params = [
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_API_TYPE,
                data: MPV_RENDER_API_TYPE_OPENGL.as_ptr() as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: &mut init_params as *mut _ as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_ADVANCED_CONTROL,
                data: &mut advanced as *mut _ as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        let err = unsafe {
            (api.mpv_render_context_create)(&mut rc, player.raw_handle(), params.as_mut_ptr())
        };
        if err < 0 {
            unsafe { drop(Box::from_raw(display_raw)) };
            return Err(format!(
                "mpv_render_context_create(opengl) failed: {}",
                api.error_string(err)
            ));
        }
        unsafe {
            (api.mpv_render_context_set_update_callback)(rc, Some(update_cb), update_ctx);
        }

        crate::log!("OpenGL renderer initialised (window {:?})", window.inner_size());
        Ok((
            window,
            Self {
                api,
                rc,
                display: display_raw,
                surface,
                context,
            },
        ))
    }
}

impl Painter for GlPainter {
    unsafe fn render(&self, width: u32, height: u32) {
        if self.rc.is_null() || width == 0 || height == 0 {
            return;
        }
        // Advanced-control protocol: update() must run on the render thread after
        // every update callback (see the comment in painter/d3d11.rs).
        let _flags = (self.api.mpv_render_context_update)(self.rc);
        gl::Viewport(0, 0, width as i32, height as i32);
        gl::ClearColor(0.0, 0.0, 0.0, 1.0);
        gl::Clear(gl::COLOR_BUFFER_BIT);

        let mut fbo = MpvOpenglFbo {
            fbo: 0,
            w: width as c_int,
            h: height as c_int,
            internal_format: 0,
        };
        // The default framebuffer is flipped relative to mpv's convention.
        let mut flip_y: c_int = 1;
        let mut params = [
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_OPENGL_FBO,
                data: &mut fbo as *mut _ as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_FLIP_Y,
                data: &mut flip_y as *mut _ as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        let rc = (self.api.mpv_render_context_render)(self.rc, params.as_mut_ptr());
        if rc >= 0 {
            (self.api.mpv_render_context_report_swap)(self.rc);
        }
        let _ = self.surface.swap_buffers(&self.context);
    }

    unsafe fn resize(&mut self, width: u32, height: u32) {
        if let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            self.surface.resize(&self.context, w, h);
        }
    }

    unsafe fn release(&mut self) {
        if !self.rc.is_null() {
            (self.api.mpv_render_context_free)(self.rc);
            self.rc = ptr::null_mut();
        }
    }

}

impl Drop for GlPainter {
    fn drop(&mut self) {
        unsafe {
            self.release();
            if !self.display.is_null() {
                drop(Box::from_raw(self.display));
                self.display = ptr::null_mut();
            }
        }
    }
}