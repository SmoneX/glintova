// SPDX-License-Identifier: GPL-3.0-or-later
//! D3D11 render-API backend for Windows.
//!
//! The app owns an `ID3D11Device`, its immediate context and a DXGI flip-model
//! swap chain bound to the winit HWND. mpv renders the gpu-next (libplacebo)
//! frame straight into the swap chain back buffer (`MPV_RENDER_PARAM_D3D11_FBO`),
//! which enables zero-copy `d3d11va` hardware decoding.
//!
//! The swap chain prefers a 10-bit `R10G10B10A2_UNORM` back buffer (falling
//! back to 8-bit `B8G8R8A8_UNORM` when the device rejects it). mpv sees the
//! FBO as 10-bit, so libplacebo dithers its float pipeline down to 10 bits
//! instead of 8 — smoother gradients and no banding on dark scenes. Note this
//! is 10-bit SDR; the libmpv render API always targets an SDR output space
//! (mpv hardcodes `pl_color_space_monitor` for client-provided FBOs), so HDR
//! passthrough is not possible through it.

use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::Arc;

use glintova_core::ffi::*;
use glintova_core::Player;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDeviceAndSwapChain, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_MODE_DESC, DXGI_MODE_SCALING_UNSPECIFIED, DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED,
    DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGISwapChain, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use winit::window::Window;

use super::Painter;

struct D3d11Swap {
    swap_chain: IDXGISwapChain,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    level: D3D_FEATURE_LEVEL,
}

fn format_label(format: DXGI_FORMAT) -> &'static str {
    if format == DXGI_FORMAT_R10G10B10A2_UNORM {
        "R10G10B10A2_UNORM 10-bit"
    } else if format == DXGI_FORMAT_B8G8R8A8_UNORM {
        "B8G8R8A8_UNORM 8-bit"
    } else {
        "unknown format"
    }
}

fn create_device_and_swapchain(
    hwnd: HWND,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
) -> Result<D3d11Swap, String> {
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: width,
            Height: height,
            RefreshRate: DXGI_RATIONAL {
                Numerator: 0,
                Denominator: 0,
            },
            Format: format,
            ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED,
            Scaling: DXGI_MODE_SCALING_UNSPECIFIED,
        },
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        OutputWindow: hwnd,
        Windowed: true.into(),
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        Flags: 0,
    };

    let mut swap_chain: Option<IDXGISwapChain> = None;
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut level = D3D_FEATURE_LEVEL(0);
    let feature_levels = [
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    unsafe {
        D3D11CreateDeviceAndSwapChain(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap_chain),
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )
    }
    .map_err(|e| format!("D3D11CreateDeviceAndSwapChain({}) failed: {e}", format_label(format)))?;
    Ok(D3d11Swap {
        swap_chain: swap_chain.ok_or("D3D11 returned no swap chain")?,
        device: device.ok_or("D3D11 returned no device")?,
        context: context.ok_or("D3D11 returned no immediate context")?,
        level,
    })
}

pub struct D3d11Painter {
    api: Arc<MpvApi>,
    rc: *mut MpvRenderContext,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain,
    backbuffer: Option<ID3D11Texture2D>,
}

impl D3d11Painter {
    pub fn create(
        api: Arc<MpvApi>,
        player: &Player,
        window: Arc<Window>,
        update_cb: MpvRenderUpdateFn,
        update_ctx: *mut c_void,
        prefer_10bit: bool,
    ) -> Result<Self, String> {
        let handle = window
            .window_handle()
            .map_err(|e| format!("window handle unavailable: {e}"))?;
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return Err("not a Win32 window".to_string());
        };
        let hwnd = HWND(win32.hwnd.get() as *mut c_void);
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        // Prefer a 10-bit back buffer; fall back to 8-bit if the device/driver
        // cannot present a 10-bit flip-model swap chain.
        let mut format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let mut candidates: Vec<DXGI_FORMAT> = Vec::with_capacity(2);
        if prefer_10bit {
            candidates.push(DXGI_FORMAT_R10G10B10A2_UNORM);
        }
        candidates.push(DXGI_FORMAT_B8G8R8A8_UNORM);
        let mut swap: Option<D3d11Swap> = None;
        let mut first_err: Option<String> = None;
        for cand in candidates {
            match create_device_and_swapchain(hwnd, width, height, cand) {
                Ok(s) => {
                    if prefer_10bit && cand != DXGI_FORMAT_R10G10B10A2_UNORM {
                        if let Some(err) = &first_err {
                            crate::log!("D3D11: 10-bit swap chain unavailable ({err}); using 8-bit");
                        }
                    }
                    format = cand;
                    swap = Some(s);
                    break;
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        let D3d11Swap {
            swap_chain,
            device,
            context,
            level,
        } = swap.ok_or_else(|| {
            first_err.unwrap_or_else(|| "D3D11 returned no swap chain".to_string())
        })?;
        let backbuffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }
            .map_err(|e| format!("swap chain GetBuffer failed: {e}"))?;

        // mpv renders with gpu-next on top of the D3D11 API, using our device.
        let _ = player.set_property("gpu-api", "d3d11");

        let mut init = MpvD3d11InitParams {
            device: device.as_raw(),
        };
        let mut advanced: c_int = 1;
        let mut rc: *mut MpvRenderContext = ptr::null_mut();
        let mut params = [
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_API_TYPE,
                data: MPV_RENDER_API_TYPE_D3D11.as_ptr() as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_D3D11_INIT_PARAMS,
                data: &mut init as *mut _ as *mut c_void,
            },
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_RENDERER,
                data: MPV_RENDER_RENDERER_GPU_NEXT.as_ptr() as *mut c_void,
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
            return Err(format!(
                "mpv_render_context_create(d3d11) failed: {}",
                api.error_string(err)
            ));
        }
        unsafe {
            (api.mpv_render_context_set_update_callback)(rc, Some(update_cb), update_ctx);
        }

        crate::log!(
            "D3D11 renderer initialised ({width}x{height}, {}, feature level {:?})",
            format_label(format),
            level
        );
        Ok(Self {
            api,
            rc,
            device,
            context,
            swap_chain,
            backbuffer: Some(backbuffer),
        })
    }
}

impl Painter for D3d11Painter {
    unsafe fn render(&self, _width: u32, _height: u32) {
        if self.rc.is_null() {
            return;
        }
        let Some(backbuffer) = &self.backbuffer else {
            return;
        };
        // Advanced-control protocol: mpv_render_context_update() must be called
        // after every update callback, on the render thread. Besides reporting
        // whether a new frame is ready, it does the core-side housekeeping the
        // renderer asked for (e.g. allocating textures for the software decoder).
        // Skipping it deadlocks the core as soon as a frame has to be uploaded
        // from system memory.
        let _flags = (self.api.mpv_render_context_update)(self.rc);
        let mut fbo = MpvD3d11Fbo {
            tex: backbuffer.as_raw(),
        };
        let mut params = [
            MpvRenderParam {
                param_type: MPV_RENDER_PARAM_D3D11_FBO,
                data: &mut fbo as *mut _ as *mut c_void,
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
        // Sync interval 1: block on vblank, which also paces our frame loop.
        let _ = self.swap_chain.Present(1, DXGI_PRESENT(0)).ok();
    }

    unsafe fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        // Release our reference to the old back buffer before resizing.
        self.backbuffer = None;
        self.context.Flush();
        self.context.ClearState();
        match self.swap_chain.ResizeBuffers(
            0,
            width,
            height,
            DXGI_FORMAT_UNKNOWN,
            DXGI_SWAP_CHAIN_FLAG(0),
        ) {
            Ok(()) => match self.swap_chain.GetBuffer::<ID3D11Texture2D>(0) {
                Ok(tex) => self.backbuffer = Some(tex),
                Err(e) => crate::log!("D3D11 GetBuffer after resize failed: {e}"),
            },
            Err(e) => crate::log!("D3D11 ResizeBuffers({width}x{height}) failed: {e}"),
        }
    }

    unsafe fn release(&mut self) {
        if !self.rc.is_null() {
            (self.api.mpv_render_context_free)(self.rc);
            self.rc = ptr::null_mut();
        }
    }

}

impl Drop for D3d11Painter {
    fn drop(&mut self) {
        unsafe {
            self.release();
        }
        let _ = &self.device;
    }
}