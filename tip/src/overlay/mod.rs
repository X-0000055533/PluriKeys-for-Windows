// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Shared non-activating Per-Monitor-DPI-v2 Win32 popup window, Direct2D1 /
//! DirectComposition surface, and DirectWrite text engine for PluriKeys overlays.

pub(crate) mod candidate;
pub(crate) mod fonts;
pub(crate) mod hud;
pub(crate) mod preview_symbol;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CREATION_PROPERTIES, D2D1_DEBUG_LEVEL_NONE, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_THREADING_MODE_SINGLE_THREADED,
    D2D1CreateDevice, ID2D1Device, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_ISOLATED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory1, IDWriteTextFormat, IDWriteTextFormat1,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindow,
    IsWindowVisible, KillTimer, MA_NOACTIVATE, PostMessageW, RegisterClassW, SW_HIDE,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow, UnregisterClassW, WM_APP,
    WM_MOUSEACTIVATE, WM_TIMER, WNDCLASSW, WS_CLIPCHILDREN, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_core::{HSTRING, Interface, PCWSTR, w};
use windows_numerics::Vector2;

use self::fonts::{BundledFontStack, is_default_ui_family, normalize_noto_weight};
use crate::factory::module_hinstance;
use crate::fp_guard::ffi_guard;

pub(crate) const OVERLAY_CLASS_NAME: PCWSTR = w!("PluriKeysOverlayWindow");
const HUD_TIMER_ID: usize = 0x504B_0001;
pub(crate) const MARQUEE_TIMER_ID: usize = 0x504B_0002;
pub(crate) const WM_APP_REPOSITION: u32 = WM_APP + 1;

static WINDOW_CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_TIMER {
        if wparam.0 == HUD_TIMER_ID {
            return ffi_guard(LRESULT(0), || {
                unsafe {
                    let _ = KillTimer(Some(hwnd), HUD_TIMER_ID);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                LRESULT(0)
            });
        }
        if wparam.0 == MARQUEE_TIMER_ID {
            return ffi_guard(LRESULT(0), || {
                candidate::on_marquee_timer(hwnd);
                LRESULT(0)
            });
        }
    }
    if msg == WM_APP_REPOSITION {
        return ffi_guard(LRESULT(0), || {
            candidate::on_reposition_message(hwnd);
            LRESULT(0)
        });
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn ensure_window_class() {
    if WINDOW_CLASS_REGISTERED.load(Ordering::Acquire) {
        return;
    }
    let hinst = module_hinstance();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(overlay_wnd_proc),
        hInstance: hinst,
        lpszClassName: OVERLAY_CLASS_NAME,
        ..Default::default()
    };
    unsafe {
        if RegisterClassW(&wc) == 0 {
            // Clear any stale class left behind in this process and re-bind to
            // the currently loaded module's `overlay_wnd_proc`.
            let _ = UnregisterClassW(OVERLAY_CLASS_NAME, Some(hinst));
            let _ = RegisterClassW(&wc);
        }
    }
    WINDOW_CLASS_REGISTERED.store(true, Ordering::Release);
}

pub(crate) fn unregister_window_class(hinst: HINSTANCE) {
    WINDOW_CLASS_REGISTERED.store(false, Ordering::Release);
    unsafe {
        let _ = UnregisterClassW(OVERLAY_CLASS_NAME, Some(hinst));
    }
}

#[inline]
pub(crate) const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TextStyle {
    pub(crate) font_family: String,
    pub(crate) font_size: f32,
    pub(crate) weight: DWRITE_FONT_WEIGHT,
    pub(crate) color: D2D1_COLOR_F,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct FormatKey {
    family: String,
    size_tenths: u32,
    weight: i32,
    locale: String,
}

pub(crate) struct TextEngine {
    factory: IDWriteFactory1,
    bundled: Option<BundledFontStack>,
    locale: String,
    cache: HashMap<FormatKey, IDWriteTextFormat>,
}

impl TextEngine {
    pub(crate) fn new(locale: &str) -> Result<Self> {
        // Use an isolated DirectWrite factory so sandboxed hosts (e.g., Acrobat
        // Protected Mode) never block on cross-process FontCache ALPC IPC when
        // loading private bundled font files.
        let factory: IDWriteFactory1 =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)? };
        let bundled = BundledFontStack::load(&factory, locale);
        Ok(Self {
            factory,
            bundled,
            locale: locale.to_string(),
            cache: HashMap::new(),
        })
    }

    pub(crate) fn set_locale(&mut self, locale: &str) {
        if self.locale != locale {
            self.locale = locale.to_string();
            self.bundled = BundledFontStack::load(&self.factory, locale);
            self.cache.clear();
        }
    }

    pub(crate) fn format(&mut self, style: &TextStyle) -> Result<IDWriteTextFormat> {
        self.format_for_locale(style, None)
    }

    pub(crate) fn format_for_locale(
        &mut self,
        style: &TextStyle,
        locale_override: Option<&str>,
    ) -> Result<IDWriteTextFormat> {
        let use_bundled = self.bundled.is_some() && is_default_ui_family(&style.font_family);
        let family = if use_bundled {
            self.bundled
                .as_ref()
                .map(|b| b.primary_family)
                .unwrap_or("Segoe UI")
                .to_string()
        } else {
            style.font_family.clone()
        };
        let weight = if use_bundled {
            normalize_noto_weight(style.weight)
        } else {
            style.weight
        };
        let eff_locale = locale_override.unwrap_or(&self.locale);
        let key = FormatKey {
            family: family.clone(),
            size_tenths: (style.font_size * 10.0).round() as u32,
            weight: weight.0,
            locale: eff_locale.to_string(),
        };
        if let Some(fmt) = self.cache.get(&key) {
            return Ok(fmt.clone());
        }

        let hfam = HSTRING::from(&family);
        let hloc = HSTRING::from(eff_locale);
        let fmt: IDWriteTextFormat = unsafe {
            self.factory.CreateTextFormat(
                &hfam,
                if use_bundled {
                    self.bundled.as_ref().map(|b| &b.collection)
                } else {
                    None
                },
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.font_size,
                &hloc,
            )?
        };
        unsafe {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if use_bundled
                && let Some(ref b) = self.bundled
                && let Ok(fmt1) = fmt.cast::<IDWriteTextFormat1>()
            {
                let _ = fmt1.SetFontFallback(&b.fallback);
            }
        }
        self.cache.insert(key, fmt.clone());
        Ok(fmt)
    }

    pub(crate) fn measure_text(&mut self, text: &str, style: &TextStyle) -> Result<(f32, f32)> {
        self.measure_text_in_locale(text, style, None)
    }

    pub(crate) fn measure_text_in_locale(
        &mut self,
        text: &str,
        style: &TextStyle,
        locale_override: Option<&str>,
    ) -> Result<(f32, f32)> {
        let fmt = self.format_for_locale(style, locale_override)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&utf16, &fmt, 4096.0, 4096.0)?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok((
            metrics.widthIncludingTrailingWhitespace.ceil(),
            metrics.height.ceil(),
        ))
    }

    pub(crate) fn draw_text(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        style: &TextStyle,
        rect: &D2D_RECT_F,
    ) -> Result<()> {
        self.draw_text_in_locale(dc, brush, text, style, rect, None)
    }

    pub(crate) fn draw_text_in_locale(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        style: &TextStyle,
        rect: &D2D_RECT_F,
        locale_override: Option<&str>,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let fmt = self.format_for_locale(style, locale_override)?;
        let htext = HSTRING::from(text);
        unsafe {
            brush.SetColor(&style.color);
            dc.DrawText(
                &htext,
                &fmt,
                rect,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    /// Draws single-line text truncated horizontally with an ellipsis (`…`) when
    /// wider than `rect`, while ensuring the DirectWrite layout box height is at
    /// least the natural single-line glyph height (`>= font_size * 1.9`) so
    /// `D2D1_DRAW_TEXT_OPTIONS_CLIP` never slices off CJK / arrow descenders.
    pub(crate) fn draw_text_ellipsis(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        style: &TextStyle,
        rect: &D2D_RECT_F,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let max_w = (rect.right - rect.left).max(1.0);
        let max_h = (rect.bottom - rect.top).max(style.font_size * 1.9).max(1.0);
        let fmt = self.format(style)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe { self.factory.CreateTextLayout(&utf16, &fmt, max_w, max_h)? };
        if let Ok(sign) = unsafe { self.factory.CreateEllipsisTrimmingSign(&fmt) } {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = unsafe { layout.SetTrimming(&trimming, Some(&sign)) };
        }
        unsafe {
            brush.SetColor(&style.color);
            dc.DrawTextLayout(
                Vector2 {
                    X: rect.left,
                    Y: rect.top,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }
}

struct GpuResources {
    dxgi_device: IDXGIDevice,
    _d2d_device: ID2D1Device,
    dc: ID2D1DeviceContext,
    dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    dcomp_visual: IDCompositionVisual,
    swap_chain: Option<IDXGISwapChain1>,
    width_px: u32,
    height_px: u32,
}

impl GpuResources {
    fn create(hwnd: HWND) -> Result<Self> {
        let mut d3d_device = None;
        let hw_ok = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            )
            .is_ok()
        };
        if !hw_ok {
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    windows::Win32::Foundation::HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )?;
            }
        }
        let d3d_device =
            d3d_device.ok_or_else(|| anyhow::anyhow!("D3D11CreateDevice returned None"))?;
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;

        let creation = D2D1_CREATION_PROPERTIES {
            threadingMode: D2D1_THREADING_MODE_SINGLE_THREADED,
            debugLevel: D2D1_DEBUG_LEVEL_NONE,
            options: D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
        };
        let d2d_device = unsafe { D2D1CreateDevice(&dxgi_device, Some(&creation))? };
        let dc = unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };

        let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
        let dcomp_target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true)? };
        let dcomp_visual = unsafe { dcomp_device.CreateVisual()? };
        unsafe {
            dcomp_target.SetRoot(&dcomp_visual)?;
        }

        Ok(Self {
            dxgi_device,
            _d2d_device: d2d_device,
            dc,
            dcomp_device,
            _dcomp_target: dcomp_target,
            dcomp_visual,
            swap_chain: None,
            width_px: 0,
            height_px: 0,
        })
    }

    fn ensure_swap_chain(&mut self, width_px: u32, height_px: u32, dpi: f32) -> Result<()> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        if self.swap_chain.is_some() && self.width_px == w && self.height_px == h {
            unsafe { self.dc.SetDpi(dpi, dpi) };
            return Ok(());
        }

        unsafe { self.dc.SetTarget(None) };

        let sc = if let Some(existing) = self.swap_chain.as_ref() {
            unsafe {
                existing.ResizeBuffers(2, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default())?;
            }
            existing.clone()
        } else {
            let adapter = unsafe { self.dxgi_device.GetAdapter()? };
            let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let created = unsafe {
                factory.CreateSwapChainForComposition(&self.dxgi_device, &desc, None)?
            };
            unsafe {
                self.dcomp_visual.SetContent(&created)?;
            }
            self.swap_chain = Some(created.clone());
            created
        };

        let surface: IDXGISurface = unsafe { sc.GetBuffer(0)? };
        let bmp_props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let target_bmp =
            unsafe { self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&bmp_props))? };
        unsafe {
            self.dc.SetTarget(&target_bmp);
            self.dc.SetDpi(dpi, dpi);
        }

        self.width_px = w;
        self.height_px = h;
        Ok(())
    }

    fn present(&self) -> Result<()> {
        if let Some(ref sc) = self.swap_chain {
            unsafe {
                sc.Present(0, Default::default()).ok()?;
                self.dcomp_device.Commit()?;
            }
        }
        Ok(())
    }
}

pub(crate) struct PopupSurface {
    hwnd: HWND,
    gpu: Option<GpuResources>,
}

impl PopupSurface {
    pub(crate) fn new() -> Result<Self> {
        ensure_window_class();
        let ex_style = WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST
            | WS_EX_TRANSPARENT
            | WS_EX_NOREDIRECTIONBITMAP;
        let style = WS_POPUP | WS_CLIPCHILDREN;

        // Create an unowned Per-Monitor DPI v2 topmost popup (hwndParent = None).
        // Attaching a host HWND as owner couples window/input queues across
        // processes and DPI contexts, which deadlocks Acrobat Protected Mode.
        let hwnd = unsafe {
            let prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let created = CreateWindowExW(
                ex_style,
                OVERLAY_CLASS_NAME,
                None,
                style,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(module_hinstance().into()),
                None,
            );
            SetThreadDpiAwarenessContext(prev);
            created?
        };

        let gpu = GpuResources::create(hwnd).ok();
        Ok(Self { hwnd, gpu })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    #[allow(dead_code)]
    pub(crate) fn dpi(&self) -> f32 {
        let d = unsafe { GetDpiForWindow(self.hwnd) };
        if d == 0 { 96.0 } else { d as f32 }
    }

    pub(crate) fn hide(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), HUD_TIMER_ID);
                let _ = KillTimer(Some(self.hwnd), MARQUEE_TIMER_ID);
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub(crate) fn is_alive(&self) -> bool {
        !self.hwnd.is_invalid() && unsafe { IsWindow(Some(self.hwnd)).as_bool() }
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.is_alive() && unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub(crate) fn arm_auto_hide(&self, duration_ms: u32) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), HUD_TIMER_ID);
                let _ = SetTimer(Some(self.hwnd), HUD_TIMER_ID, duration_ms, None);
            }
        }
    }

    pub(crate) fn set_marquee_timer(&self, interval_ms: u32) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), MARQUEE_TIMER_ID, interval_ms, None);
            }
        }
    }

    pub(crate) fn kill_marquee_timer(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), MARQUEE_TIMER_ID);
            }
        }
    }

    pub(crate) fn post_reposition(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_APP_REPOSITION, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub(crate) fn draw_and_show_with_dpi<F>(
        &mut self,
        x_px: i32,
        y_px: i32,
        width_dip: f32,
        height_dip: f32,
        dpi: f32,
        mut paint: F,
    ) -> Result<()>
    where
        F: FnMut(&ID2D1DeviceContext, &ID2D1SolidColorBrush) -> Result<()>,
    {
        if self.gpu.is_none() {
            self.gpu = GpuResources::create(self.hwnd).ok();
        }
        let eff_dpi = if dpi > 0.0 { dpi } else { 96.0 };
        let scale = eff_dpi / 96.0;
        let width_px = (width_dip * scale).ceil().max(1.0) as u32;
        let height_px = (height_dip * scale).ceil().max(1.0) as u32;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
                x_px,
                y_px,
                width_px as i32,
                height_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        let need_recreate = match self.gpu.as_mut() {
            Some(gpu) => gpu.ensure_swap_chain(width_px, height_px, eff_dpi).is_err(),
            None => return Ok(()),
        };
        if need_recreate {
            self.gpu = GpuResources::create(self.hwnd).ok();
            let Some(gpu2) = self.gpu.as_mut() else {
                return Ok(());
            };
            gpu2.ensure_swap_chain(width_px, height_px, eff_dpi)?;
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return Ok(());
        };
        let brush = unsafe { gpu.dc.CreateSolidColorBrush(&rgba(29, 29, 31, 1.0), None)? };
        unsafe {
            gpu.dc.BeginDraw();
            gpu.dc.Clear(Some(&rgba(0, 0, 0, 0.0)));
        }
        let paint_res = paint(&gpu.dc, &brush);
        let end_res = unsafe { gpu.dc.EndDraw(None, None) };
        if end_res.is_err() {
            // Device lost (e.g., D2DERR_RECREATE_TARGET): rebuild on next frame.
            self.gpu = None;
            return Ok(());
        }
        paint_res?;
        if let Err(err) = gpu.present() {
            // DXGI_ERROR_DEVICE_REMOVED / RESET on sleep-wake, driver update, or
            // RDP switch: drop broken GPU resources so the next frame rebuilds.
            self.gpu = None;
            return Err(err);
        }
        Ok(())
    }
}

impl Drop for PopupSurface {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            candidate::unregister_marquee_target(self.hwnd);
            if self.is_alive() {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), HUD_TIMER_ID);
                    let _ = KillTimer(Some(self.hwnd), MARQUEE_TIMER_ID);
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }
}

/// Queries the effective DPI of the monitor containing `pt` so cross-monitor
/// heterogeneous DPI renders crisply on frame 1 before the popup is moved.
pub(crate) fn dpi_for_point(pt: POINT) -> f32 {
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 0u32;
    let mut dpi_y = 0u32;
    if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.is_ok()
        && dpi_x > 0
    {
        dpi_x as f32
    } else {
        96.0
    }
}

pub(crate) fn monitor_work_area(pt: POINT) -> RECT {
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    monitor_work_area_from_hmon(hmon)
}

pub(crate) fn monitor_work_area_for_window(hwnd: HWND) -> Option<RECT> {
    if hwnd.is_invalid() {
        return None;
    }
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    Some(monitor_work_area_from_hmon(hmon))
}

fn monitor_work_area_from_hmon(hmon: windows::Win32::Graphics::Gdi::HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    }
}

pub(crate) fn clamp_popup_position_in_work_area(
    caret: RECT,
    work: RECT,
    width_px: i32,
    height_px: i32,
) -> (i32, i32) {
    let margin = 6;
    let mut x = caret.left;
    let mut y = caret.bottom + margin;

    if x + width_px > work.right - margin {
        x = (work.right - margin - width_px).max(work.left + margin);
    }
    if x < work.left + margin {
        x = work.left + margin;
    }

    if y + height_px > work.bottom - margin {
        let above = caret.top - height_px - margin;
        y = if above >= work.top + margin {
            above
        } else {
            (work.bottom - margin - height_px).max(work.top + margin)
        };
    }
    (x, y)
}

/// Computes a screen-clamped top-left pixel position for a candidate popup near `caret`.
pub(crate) fn clamp_popup_position(caret: RECT, width_px: i32, height_px: i32) -> (i32, i32) {
    let work = monitor_work_area(POINT {
        x: caret.left,
        y: caret.bottom,
    });
    clamp_popup_position_in_work_area(caret, work, width_px, height_px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_popup_position_places_below_caret_when_room_available() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let caret = RECT {
            left: 300,
            top: 200,
            right: 302,
            bottom: 224,
        };
        assert_eq!(
            clamp_popup_position_in_work_area(caret, work, 240, 180),
            (300, 230)
        );
    }

    #[test]
    fn clamp_popup_position_flips_above_and_clamps_right_edge() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let caret = RECT {
            left: 1800,
            top: 960,
            right: 1802,
            bottom: 984,
        };
        assert_eq!(
            clamp_popup_position_in_work_area(caret, work, 240, 180),
            (1674, 774)
        );
    }
}
