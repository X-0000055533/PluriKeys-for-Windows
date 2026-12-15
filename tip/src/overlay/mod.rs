// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Shared non-activating Per-Monitor-DPI-v2 Win32 layered popup window,
//! `ID2D1DCRenderTarget` + 32-bpp premultiplied ARGB `DIBSection` surface
//! (`UpdateLayeredWindow`), and isolated DirectWrite text engine for PluriKeys overlays.
//!
//! Why `ID2D1DCRenderTarget` + `UpdateLayeredWindow` instead of `D3D11` + `IDXGISwapChain1`:
//! - `plurikeys_tip.dll` runs in-process inside every focused Windows application.
//! - Game / screen-capture overlays (Steam Overlay, RivaTuner/RTSS, OBS Game Capture,
//!   Discord Overlay, NVIDIA ShadowPlay) and CAD hooks intercept `IDXGISwapChain::Present`
//!   process-wide, which can stamp FPS counters onto IME popups or deadlock/crash the
//!   host's render thread.
//! - Rendering via `ID2D1DCRenderTarget` into a 32-bpp DIB and presenting atomically with
//!   `UpdateLayeredWindow(ULW_ALPHA)` preserves 100% of Direct2D + DirectWrite vector and
//!   private font quality with zero `d3d11.dll` / `dxgi.dll` / `dcomp.dll` swapchains,
//!   zero GPU device-removal crashes, minimal per-process memory, and full compatibility
//!   with Remote Desktop, VMs, and restricted sandboxes.

pub(crate) mod candidate;
pub(crate) mod fonts;
pub(crate) mod host_style;
pub(crate) mod hud;
pub(crate) mod preedit;
pub(crate) mod preview_symbol;

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_ISOLATED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory1, IDWriteTextFormat, IDWriteTextFormat1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetMonitorInfoW,
    HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow, SelectObject,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOPMOST,
    IsWindow, IsWindowVisible, KillTimer, MA_NOACTIVATE, PostMessageW, RegisterClassW, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow,
    ULW_ALPHA, UnregisterClassW, UpdateLayeredWindow, WM_APP, WM_MOUSEACTIVATE, WM_TIMER,
    WNDCLASSW, WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_core::{HSTRING, Interface, PCWSTR, w};
use windows_numerics::Vector2;

use self::fonts::{BundledFontStack, is_default_ui_family, normalize_noto_weight};
use crate::factory::module_hinstance;
use crate::fp_guard::ffi_guard;

pub(crate) const OVERLAY_CLASS_NAME: PCWSTR = w!("PluriKeysOverlayWindow");
const HUD_TIMER_ID: usize = 0x504B_0001;
pub(crate) const MARQUEE_TIMER_ID: usize = 0x504B_0002;
pub(crate) const CARET_BLINK_TIMER_ID: usize = 0x504B_0003;
pub(crate) const CARET_SETTLE_TIMER_ID: usize = 0x504B_0004;
pub(crate) const WM_APP_REPOSITION: u32 = WM_APP + 1;
pub(crate) const WM_APP_REPOSITION_PREEDIT: u32 = WM_APP + 2;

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
        if wparam.0 == CARET_BLINK_TIMER_ID {
            return ffi_guard(LRESULT(0), || {
                preedit::on_caret_blink_timer(hwnd);
                LRESULT(0)
            });
        }
        if wparam.0 == CARET_SETTLE_TIMER_ID {
            return ffi_guard(LRESULT(0), || {
                let _ = unsafe { KillTimer(Some(hwnd), CARET_SETTLE_TIMER_ID) };
                preedit::on_caret_settle_timer(hwnd);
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
    if msg == WM_APP_REPOSITION_PREEDIT {
        return ffi_guard(LRESULT(0), || {
            preedit::on_reposition_message(hwnd);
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
        dc: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        style: &TextStyle,
        rect: &D2D_RECT_F,
    ) -> Result<()> {
        self.draw_text_in_locale(dc, brush, text, style, rect, None)
    }

    pub(crate) fn draw_text_in_locale(
        &mut self,
        dc: &ID2D1RenderTarget,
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
        dc: &ID2D1RenderTarget,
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

struct DibBuffer {
    mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    width_px: u32,
    height_px: u32,
}

impl DibBuffer {
    fn create(width_px: u32, height_px: u32) -> Result<Self> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        let mem_dc = unsafe { CreateCompatibleDC(None) };
        if mem_dc.is_invalid() {
            anyhow::bail!("CreateCompatibleDC failed");
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                // Negative height creates a top-down 32-bpp premultiplied BGRA DIBSection.
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: w * h * 4,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_void: *mut c_void = std::ptr::null_mut();
        let dib = match unsafe {
            CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_void, None, 0)
        } {
            Ok(bmp) if !bits_void.is_null() => bmp,
            _ => {
                unsafe {
                    let _ = DeleteDC(mem_dc);
                }
                anyhow::bail!("CreateDIBSection failed");
            }
        };
        let old_obj = unsafe { SelectObject(mem_dc, dib.into()) };
        Ok(Self {
            mem_dc,
            dib,
            old_obj,
            bits: bits_void.cast::<u8>(),
            width_px: w,
            height_px: h,
        })
    }

    fn clear_zero(&mut self) {
        let byte_len = (self.width_px as usize)
            .saturating_mul(self.height_px as usize)
            .saturating_mul(4);
        if !self.bits.is_null() && byte_len > 0 {
            unsafe {
                std::ptr::write_bytes(self.bits, 0, byte_len);
            }
        }
    }
}

impl Drop for DibBuffer {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    let _ = SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.dib.is_invalid() {
                    let _ = DeleteObject(self.dib.into());
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

struct LayeredRenderer {
    _d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    dib: Option<DibBuffer>,
}

impl LayeredRenderer {
    fn create() -> Result<Self> {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = unsafe { factory.CreateDCRenderTarget(&props)? };
        unsafe {
            // Grayscale AA avoids ClearType RGB subpixel fringing on per-pixel alpha layered surfaces.
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        Ok(Self {
            _d2d_factory: factory,
            rt,
            dib: None,
        })
    }

    fn ensure_dib(&mut self, width_px: u32, height_px: u32, dpi: f32) -> Result<&mut DibBuffer> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        let needs_alloc = self
            .dib
            .as_ref()
            .is_none_or(|b| b.width_px != w || b.height_px != h);
        if needs_alloc {
            self.dib = Some(DibBuffer::create(w, h)?);
        }
        let buf = self.dib.as_mut().unwrap();
        buf.clear_zero();
        let subrect = RECT {
            left: 0,
            top: 0,
            right: w as i32,
            bottom: h as i32,
        };
        unsafe {
            self.rt.BindDC(buf.mem_dc, &subrect)?;
            self.rt.SetDpi(dpi, dpi);
        }
        Ok(buf)
    }
}

pub(crate) struct PopupSurface {
    hwnd: HWND,
    renderer: Option<LayeredRenderer>,
}

impl PopupSurface {
    pub(crate) fn new() -> Result<Self> {
        ensure_window_class();
        let ex_style = WS_EX_LAYERED
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST
            | WS_EX_TRANSPARENT;
        let style = WS_POPUP | WS_CLIPCHILDREN;

        // Create an unowned Per-Monitor DPI v2 topmost layered popup (hwndParent = None).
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

        let renderer = LayeredRenderer::create().ok();
        Ok(Self { hwnd, renderer })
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
                let _ = KillTimer(Some(self.hwnd), CARET_BLINK_TIMER_ID);
                let _ = KillTimer(Some(self.hwnd), CARET_SETTLE_TIMER_ID);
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

    pub(crate) fn set_caret_blink_timer(&self, interval_ms: u32) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), CARET_BLINK_TIMER_ID);
                let _ = SetTimer(Some(self.hwnd), CARET_BLINK_TIMER_ID, interval_ms, None);
            }
        }
    }

    pub(crate) fn kill_caret_blink_timer(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), CARET_BLINK_TIMER_ID);
            }
        }
    }

    pub(crate) fn arm_caret_settle_timer(&self, delay_ms: u32) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), CARET_SETTLE_TIMER_ID);
                let _ = SetTimer(Some(self.hwnd), CARET_SETTLE_TIMER_ID, delay_ms, None);
            }
        }
    }

    pub(crate) fn kill_caret_settle_timer(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), CARET_SETTLE_TIMER_ID);
            }
        }
    }

    pub(crate) fn post_preedit_reposition(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(
                    Some(self.hwnd),
                    WM_APP_REPOSITION_PREEDIT,
                    WPARAM(0),
                    LPARAM(0),
                );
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
        F: FnMut(&ID2D1RenderTarget, &ID2D1SolidColorBrush) -> Result<()>,
    {
        if self.renderer.is_none() {
            self.renderer = LayeredRenderer::create().ok();
        }
        let eff_dpi = if dpi > 0.0 { dpi } else { 96.0 };
        let scale = eff_dpi / 96.0;
        let width_px = (width_dip * scale).ceil().max(1.0) as u32;
        let height_px = (height_dip * scale).ceil().max(1.0) as u32;

        let need_recreate = match self.renderer.as_mut() {
            Some(r) => r.ensure_dib(width_px, height_px, eff_dpi).is_err(),
            None => return Ok(()),
        };
        if need_recreate {
            self.renderer = LayeredRenderer::create().ok();
            let Some(r2) = self.renderer.as_mut() else {
                return Ok(());
            };
            r2.ensure_dib(width_px, height_px, eff_dpi)?;
        }

        let Some(renderer) = self.renderer.as_mut() else {
            return Ok(());
        };
        let rt: &ID2D1RenderTarget = &renderer.rt;
        let brush = unsafe { rt.CreateSolidColorBrush(&rgba(29, 29, 31, 1.0), None)? };
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&rgba(0, 0, 0, 0.0)));
        }
        let paint_res = paint(rt, &brush);
        let end_res = unsafe { rt.EndDraw(None, None) };
        if end_res.is_err() {
            // D2DERR_RECREATE_TARGET: rebuild DCRenderTarget on next frame.
            self.renderer = None;
            return Ok(());
        }
        paint_res?;

        if let Some(ref dib) = renderer.dib {
            let pt_dst = POINT { x: x_px, y: y_px };
            let size = SIZE {
                cx: width_px as i32,
                cy: height_px as i32,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            unsafe {
                // Atomically commit per-pixel alpha bitmap, position, and size BEFORE
                // ensuring visibility so frame 1 never flashes an uninitialized rect.
                UpdateLayeredWindow(
                    self.hwnd,
                    None,
                    Some(&pt_dst),
                    Some(&size),
                    Some(dib.mem_dc),
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )?;
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
        Ok(())
    }
}

impl Drop for PopupSurface {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            candidate::unregister_marquee_target(self.hwnd);
            preedit::unregister_preedit_target(self.hwnd);
            if self.is_alive() {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), HUD_TIMER_ID);
                    let _ = KillTimer(Some(self.hwnd), MARQUEE_TIMER_ID);
                    let _ = KillTimer(Some(self.hwnd), CARET_BLINK_TIMER_ID);
                let _ = KillTimer(Some(self.hwnd), CARET_SETTLE_TIMER_ID);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockPlacement {
    /// Dock below the anchor, flipping above if bottom space is insufficient.
    Auto,
    /// Explicitly dock below the anchor (coordinated with a companion preedit box).
    Below,
    /// Explicitly dock above the anchor (coordinated with a flipped companion preedit box).
    Above,
}

pub(crate) fn clamp_popup_position_in_work_area_with_placement(
    caret: RECT,
    work: RECT,
    width_px: i32,
    height_px: i32,
    gap_px: i32,
    placement: DockPlacement,
) -> (i32, i32) {
    let margin = 6;
    let gap = gap_px.max(2);
    let mut x = caret.left;

    if x + width_px > work.right - margin {
        x = (work.right - margin - width_px).max(work.left + margin);
    }
    if x < work.left + margin {
        x = work.left + margin;
    }

    let y = match placement {
        DockPlacement::Auto => {
            let below = caret.bottom + gap;
            if below + height_px <= work.bottom - margin {
                below
            } else {
                let above = caret.top - height_px - gap;
                if above >= work.top + margin {
                    above
                } else {
                    (work.bottom - margin - height_px).max(work.top + margin)
                }
            }
        }
        DockPlacement::Below => {
            let below = caret.bottom + gap;
            if below + height_px <= work.bottom - margin {
                below
            } else {
                (work.bottom - margin - height_px).max(work.top + margin)
            }
        }
        DockPlacement::Above => (caret.top - height_px - gap).max(work.top + margin),
    };
    (x, y)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn clamp_popup_position_in_work_area(
    caret: RECT,
    work: RECT,
    width_px: i32,
    height_px: i32,
) -> (i32, i32) {
    clamp_popup_position_in_work_area_with_placement(
        caret,
        work,
        width_px,
        height_px,
        6,
        DockPlacement::Auto,
    )
}

/// Computes a screen-clamped top-left pixel position for a candidate popup near `caret`.
pub(crate) fn clamp_popup_position_with_placement(
    caret: RECT,
    width_px: i32,
    height_px: i32,
    gap_px: i32,
    placement: DockPlacement,
) -> (i32, i32) {
    let work = monitor_work_area(POINT {
        x: caret.left,
        y: caret.bottom,
    });
    clamp_popup_position_in_work_area_with_placement(caret, work, width_px, height_px, gap_px, placement)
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
