// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal hand-written FFI bindings for libmpv (client.h / render.h / render_gl.h /
//! render_d3d11.h / stream_cb.h) plus a dynamic loader.
//!
//! We load `libmpv` at runtime with `libloading` instead of link-time imports so that
//! the same binary stays independent from the toolchain used to build mpv (MSVC import
//! libraries vs. MinGW `.dll.a` on Windows, system packages on Linux), and so that a
//! missing library produces a readable error instead of a loader failure.

#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::{Path, PathBuf};

use libloading::Library;

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

// ---------------------------------------------------------------------------
// Enums / constants (values copied from mpv's public headers)
// ---------------------------------------------------------------------------

pub const MPV_ERROR_INVALID_PARAMETER: c_int = -4;
pub const MPV_ERROR_OPTION_NOT_FOUND: c_int = -5;
pub const MPV_ERROR_LOADING_FAILED: c_int = -13;
pub const MPV_ERROR_GENERIC: c_int = -20;

pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;
pub const MPV_FORMAT_NODE: c_int = 6;
pub const MPV_FORMAT_NODE_ARRAY: c_int = 7;
pub const MPV_FORMAT_NODE_MAP: c_int = 8;

pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

// mpv_render_param_type
pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_ADVANCED_CONTROL: c_int = 10;
pub const MPV_RENDER_PARAM_D3D11_INIT_PARAMS: c_int = 21;
pub const MPV_RENDER_PARAM_D3D11_FBO: c_int = 22;
pub const MPV_RENDER_PARAM_RENDERER: c_int = 23;

pub const MPV_RENDER_API_TYPE_OPENGL: &[u8] = b"opengl\0";
pub const MPV_RENDER_API_TYPE_D3D11: &[u8] = b"d3d11\0";
pub const MPV_RENDER_RENDERER_GPU_NEXT: &[u8] = b"gpu-next\0";

// ---------------------------------------------------------------------------
// Structs
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct MpvRenderParam {
    pub param_type: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglInitParams {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

#[repr(C)]
pub struct MpvD3d11InitParams {
    pub device: *mut c_void,
}

#[repr(C)]
pub struct MpvD3d11Fbo {
    pub tex: *mut c_void,
}

// mpv_node / mpv_node_list (client.h). Used by `mpv_command_node`, e.g. for
// the `osd-overlay` command that draws our HUD (progress bar / settings panel).
#[repr(C)]
pub union MpvNodeData {
    pub string: *mut c_char,
    pub flag: c_int,
    pub int64: i64,
    pub double_: f64,
    pub list: *mut MpvNodeList,
    pub byte_array: *mut c_void,
}

#[repr(C)]
pub struct MpvNode {
    pub u: MpvNodeData,
    pub format: c_int,
}

#[repr(C)]
pub struct MpvNodeList {
    pub num: c_int,
    pub values: *mut MpvNode,
    pub keys: *mut *mut c_char,
}

// stream_cb.h
pub type MpvStreamCbReadFn =
    unsafe extern "C" fn(cookie: *mut c_void, buf: *mut c_char, nbytes: u64) -> i64;
pub type MpvStreamCbSeekFn = unsafe extern "C" fn(cookie: *mut c_void, offset: i64) -> i64;
pub type MpvStreamCbSizeFn = unsafe extern "C" fn(cookie: *mut c_void) -> i64;
pub type MpvStreamCbCloseFn = unsafe extern "C" fn(cookie: *mut c_void);
pub type MpvStreamCbCancelFn = unsafe extern "C" fn(cookie: *mut c_void);

#[repr(C)]
pub struct MpvStreamCbInfo {
    pub cookie: *mut c_void,
    pub read_fn: Option<MpvStreamCbReadFn>,
    pub seek_fn: Option<MpvStreamCbSeekFn>,
    pub size_fn: Option<MpvStreamCbSizeFn>,
    pub close_fn: Option<MpvStreamCbCloseFn>,
    pub cancel_fn: Option<MpvStreamCbCancelFn>,
}

pub type MpvStreamCbOpenRoFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    uri: *mut c_char,
    info: *mut MpvStreamCbInfo,
) -> c_int;

pub type MpvRenderUpdateFn = unsafe extern "C" fn(cb_ctx: *mut c_void);

// ---------------------------------------------------------------------------
// Dynamically loaded API table
// ---------------------------------------------------------------------------

pub struct MpvApi {
    _lib: Library,
    pub mpv_client_api_version: unsafe extern "C" fn() -> u64,
    pub mpv_error_string: unsafe extern "C" fn(error: c_int) -> *const c_char,
    pub mpv_create: unsafe extern "C" fn() -> *mut MpvHandle,
    pub mpv_initialize: unsafe extern "C" fn(ctx: *mut MpvHandle) -> c_int,
    pub mpv_set_option_string: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int,
    pub mpv_get_property_string:
        unsafe extern "C" fn(ctx: *mut MpvHandle, name: *const c_char) -> *mut c_char,
    pub mpv_get_property: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub mpv_free: unsafe extern "C" fn(data: *mut c_void),
    pub mpv_free_node_contents: unsafe extern "C" fn(node: *mut MpvNode),
    pub mpv_command_async: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        args: *const *const c_char,
    ) -> c_int,
    pub mpv_command_node_async: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        args: *mut MpvNode,
    ) -> c_int,
    pub mpv_observe_property: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int,
    pub mpv_request_log_messages:
        unsafe extern "C" fn(ctx: *mut MpvHandle, min_level: *const c_char) -> c_int,
    pub mpv_wait_event:
        unsafe extern "C" fn(ctx: *mut MpvHandle, timeout: f64) -> *mut MpvEvent,
    pub mpv_terminate_destroy: unsafe extern "C" fn(ctx: *mut MpvHandle),
    pub mpv_stream_cb_add_ro: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        protocol: *const c_char,
        user_data: *mut c_void,
        open_fn: MpvStreamCbOpenRoFn,
    ) -> c_int,
    pub mpv_render_context_create: unsafe extern "C" fn(
        res: *mut *mut MpvRenderContext,
        mpv: *mut MpvHandle,
        params: *mut MpvRenderParam,
    ) -> c_int,
    pub mpv_render_context_set_update_callback: unsafe extern "C" fn(
        ctx: *mut MpvRenderContext,
        callback: Option<MpvRenderUpdateFn>,
        callback_ctx: *mut c_void,
    ),
    pub mpv_render_context_update: unsafe extern "C" fn(ctx: *mut MpvRenderContext) -> u64,
    pub mpv_render_context_render: unsafe extern "C" fn(
        ctx: *mut MpvRenderContext,
        params: *mut MpvRenderParam,
    ) -> c_int,
    pub mpv_render_context_report_swap: unsafe extern "C" fn(ctx: *mut MpvRenderContext),
    pub mpv_render_context_free: unsafe extern "C" fn(ctx: *mut MpvRenderContext),
}

unsafe fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, String> {
    lib.get::<T>(name).map(|s| *s).map_err(|e| {
        format!(
            "libmpv is missing symbol `{}`: {e}",
            String::from_utf8_lossy(&name[..name.len().saturating_sub(1)])
        )
    })
}

impl MpvApi {
    /// Locate and load libmpv relative to the executable directory.
    pub fn load(exe_dir: &Path) -> Result<MpvApi, String> {
        let candidates = library_candidates(exe_dir);
        let mut errors = Vec::new();
        for c in &candidates {
            match unsafe { Library::new(c) } {
                Ok(lib) => match unsafe { Self::from_library(lib) } {
                    Ok(api) => return Ok(api),
                    Err(e) => errors.push(format!("{}: {e}", c.display())),
                },
                Err(e) => errors.push(format!("{}: {e}", c.display())),
            }
        }
        Err(format!(
            "could not load libmpv. Tried:\n  {}\n\
             On Windows place `libmpv-2.dll` next to glintova.exe; \
             on Linux install libmpv (Ubuntu 24.04+: `sudo apt install libmpv2`, needs client API >= 2.2) \
             or put `libmpv.so.2` next to the executable.",
            errors.join("\n  ")
        ))
    }

    unsafe fn from_library(lib: Library) -> Result<MpvApi, String> {
        let api = MpvApi {
            mpv_client_api_version: sym(&lib, b"mpv_client_api_version\0")?,
            mpv_error_string: sym(&lib, b"mpv_error_string\0")?,
            mpv_create: sym(&lib, b"mpv_create\0")?,
            mpv_initialize: sym(&lib, b"mpv_initialize\0")?,
            mpv_set_option_string: sym(&lib, b"mpv_set_option_string\0")?,
            mpv_get_property_string: sym(&lib, b"mpv_get_property_string\0")?,
            mpv_get_property: sym(&lib, b"mpv_get_property\0")?,
            mpv_free: sym(&lib, b"mpv_free\0")?,
            mpv_free_node_contents: sym(&lib, b"mpv_free_node_contents\0")?,
            mpv_command_async: sym(&lib, b"mpv_command_async\0")?,
            mpv_command_node_async: sym(&lib, b"mpv_command_node_async\0")?,
            mpv_observe_property: sym(&lib, b"mpv_observe_property\0")?,
            mpv_request_log_messages: sym(&lib, b"mpv_request_log_messages\0")?,
            mpv_wait_event: sym(&lib, b"mpv_wait_event\0")?,
            mpv_terminate_destroy: sym(&lib, b"mpv_terminate_destroy\0")?,
            mpv_stream_cb_add_ro: sym(&lib, b"mpv_stream_cb_add_ro\0")?,
            mpv_render_context_create: sym(&lib, b"mpv_render_context_create\0")?,
            mpv_render_context_set_update_callback: sym(
                &lib,
                b"mpv_render_context_set_update_callback\0",
            )?,
            mpv_render_context_update: sym(&lib, b"mpv_render_context_update\0")?,
            mpv_render_context_render: sym(&lib, b"mpv_render_context_render\0")?,
            mpv_render_context_report_swap: sym(&lib, b"mpv_render_context_report_swap\0")?,
            mpv_render_context_free: sym(&lib, b"mpv_render_context_free\0")?,
            _lib: lib,
        };
        let version = (api.mpv_client_api_version)();
        let major = version >> 16;
        let minor = version & 0xffff;
        if major != 2 || minor < 2 {
            return Err(format!(
                "unsupported libmpv client API version {major}.{minor} (need >= 2.2)"
            ));
        }
        Ok(api)
    }

    pub fn error_string(&self, code: c_int) -> String {
        unsafe {
            let p = (self.mpv_error_string)(code);
            if p.is_null() {
                format!("mpv error {code}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

fn library_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        v.push(exe_dir.join("libmpv-2.dll"));
        v.push(exe_dir.join("libmpv.dll"));
        v.push(PathBuf::from("libmpv-2.dll"));
    }
    #[cfg(target_os = "linux")]
    {
        // Prefer a copy shipped next to the binary, then whatever the dynamic
        // linker can find. Older sonames are tried too so that systems with an
        // outdated libmpv (e.g. Ubuntu 22.04's libmpv.so.1, client API 2.1) get
        // the readable "client API version" error instead of "not found".
        v.push(exe_dir.join("libmpv.so.2"));
        v.push(exe_dir.join("libmpv.so.1"));
        v.push(PathBuf::from("libmpv.so.2"));
        v.push(PathBuf::from("libmpv.so.1"));
        v.push(PathBuf::from("libmpv.so"));
    }
    v
}