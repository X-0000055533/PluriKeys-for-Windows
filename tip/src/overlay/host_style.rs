// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Adaptive theme palettes (`Light` / `Dark`) and 3-tier host style probing for
//! compatibility-mode (non-TSF) pseudo-inline preedit rendering.
//!
//! Probing chain (invoked once on idle -> active preedit transition, before the
//! preedit overlay is shown so it never samples itself):
//! 1. Host typography & text color via read-only APIs (`TSATTRID_Font_FaceName`,
//!    `TSATTRID_Font_SizePts`, `TSATTRID_Font_Style_Color`, RichEdit
//!    `EM_GETCHARFORMAT`, Win32 `WM_GETFONT` -> `LOGFONTW`).
//! 2. Caret-right strip pixel sampling via a single `BitBlt`: extracts BOTH the
//!    median background color AND whether existing ink/text strokes occupy the
//!    region immediately to the right of the caret (`right_has_text`) so the
//!    preedit box can smart-route between seamless inline vs. outside-line mode.
//! 3. System `AppsUseLightTheme` fallback.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, GetMonitorInfoW, GetObjectW, HFONT,
    LOGFONTW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::System::Variant::{VT_BSTR, VT_I4, VT_R4, VT_UI4};
use windows::Win32::UI::TextServices::{
    ITfContext, ITfEditSession, ITfEditSession_Impl, TSATTRID_Font_FaceName,
    TSATTRID_Font_SizePts, TSATTRID_Font_Style_Color,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetSystemMetrics, GetWindowThreadProcessId, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETFONT,
};
use windows_core::{ComObject, Result, implement};
use windows_registry::CURRENT_USER;

use super::{caret_anchor_point, dpi_for_point, rgba, run_in_dpi_v2};
use crate::fp_guard::com_guard;
use crate::session_ops::{current_selection_range, request_read_sync};

const EM_GETCHARFORMAT: u32 = 0x043A;
const SCF_SELECTION: usize = 1;
const CFM_SIZE: u32 = 0x8000_0000;
const CFM_COLOR: u32 = 0x4000_0000;
const CFE_AUTOCOLOR: u32 = 0x4000_0000;

/// Minimal Win32 `CHARFORMATW` layout matching `<richedit.h>` for read-only
/// `EM_GETCHARFORMAT` probing without requiring extra `Win32_UI_Controls_RichEdit` features.
#[repr(C)]
struct CharFormatW {
    cb_size: u32,
    dw_mask: u32,
    dw_effects: u32,
    y_height: i32,
    y_offset: i32,
    cr_text_color: u32,
    b_char_set: u8,
    b_pitch_and_family: u8,
    sz_face_name: [u16; 32],
}

impl Default for CharFormatW {
    fn default() -> Self {
        Self {
            cb_size: size_of::<Self>() as u32,
            dw_mask: 0,
            dw_effects: 0,
            y_height: 0,
            y_offset: 0,
            cr_text_color: 0,
            b_char_set: 0,
            b_pitch_and_family: 0,
            sz_face_name: [0; 32],
        }
    }
}

mod hc_ffi {
    use core::ffi::c_void;

    pub const SPI_GETHIGHCONTRAST: u32 = 0x0042;
    pub const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;
    pub const COLOR_WINDOW: i32 = 5;
    pub const COLOR_WINDOWTEXT: i32 = 8;
    pub const COLOR_HIGHLIGHT: i32 = 13;
    pub const COLOR_GRAYTEXT: i32 = 17;

    #[repr(C)]
    pub struct HighContrastW {
        pub cb_size: u32,
        pub dw_flags: u32,
        pub lpsz_default_scheme: *mut u16,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *mut c_void,
            f_win_ini: u32,
        ) -> i32;
        pub fn GetSysColor(n_index: i32) -> u32;
    }
}

pub(crate) fn is_high_contrast_enabled() -> bool {
    let mut hc = hc_ffi::HighContrastW {
        cb_size: size_of::<hc_ffi::HighContrastW>() as u32,
        dw_flags: 0,
        lpsz_default_scheme: std::ptr::null_mut(),
    };
    let ok = unsafe {
        hc_ffi::SystemParametersInfoW(
            hc_ffi::SPI_GETHIGHCONTRAST,
            hc.cb_size,
            (&mut hc as *mut hc_ffi::HighContrastW).cast::<c_void>(),
            0,
        )
    };
    ok != 0 && (hc.dw_flags & hc_ffi::HCF_HIGHCONTRASTON) != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayTheme {
    Light,
    Dark,
    HighContrast,
}

impl OverlayTheme {
    pub(crate) fn system() -> Self {
        if is_high_contrast_enabled() {
            Self::HighContrast
        } else if apps_use_light_theme() {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub(crate) const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OverlayPalette {
    pub(crate) fg: D2D1_COLOR_F,
    pub(crate) muted: D2D1_COLOR_F,
    pub(crate) bg: D2D1_COLOR_F,
    pub(crate) header_bg: D2D1_COLOR_F,
    pub(crate) border: D2D1_COLOR_F,
    pub(crate) divider: D2D1_COLOR_F,
    pub(crate) sel_active: D2D1_COLOR_F,
    pub(crate) sel_inactive: D2D1_COLOR_F,
    pub(crate) table_sel_active: D2D1_COLOR_F,
    pub(crate) table_sel_inactive: D2D1_COLOR_F,
    pub(crate) scroll_track: D2D1_COLOR_F,
    pub(crate) scroll_thumb: D2D1_COLOR_F,
    pub(crate) hud_bg: D2D1_COLOR_F,
    pub(crate) hud_border: D2D1_COLOR_F,
}

impl OverlayPalette {
    pub(crate) const LIGHT: Self = Self {
        fg: rgba(29, 29, 31, 1.0),
        muted: rgba(110, 110, 115, 1.0),
        bg: rgba(244, 244, 246, 1.0),
        header_bg: rgba(255, 255, 255, 1.0),
        border: rgba(0, 0, 0, 0.125),
        divider: rgba(0, 0, 0, 0.08),
        sel_active: rgba(0, 122, 255, 0.22),
        sel_inactive: rgba(0, 122, 255, 0.10),
        table_sel_active: rgba(0, 122, 255, 0.16),
        table_sel_inactive: rgba(0, 122, 255, 0.07),
        scroll_track: rgba(0, 0, 0, 0.05),
        scroll_thumb: rgba(0, 0, 0, 0.24),
        hud_bg: rgba(244, 244, 246, 0.98),
        hud_border: rgba(0, 0, 0, 0.14),
    };

    pub(crate) const DARK: Self = Self {
        fg: rgba(242, 242, 247, 1.0),
        muted: rgba(156, 156, 164, 1.0),
        bg: rgba(34, 34, 38, 0.98),
        header_bg: rgba(44, 44, 49, 1.0),
        border: rgba(255, 255, 255, 0.14),
        divider: rgba(255, 255, 255, 0.10),
        sel_active: rgba(10, 132, 255, 0.34),
        sel_inactive: rgba(10, 132, 255, 0.18),
        table_sel_active: rgba(10, 132, 255, 0.28),
        table_sel_inactive: rgba(10, 132, 255, 0.14),
        scroll_track: rgba(255, 255, 255, 0.06),
        scroll_thumb: rgba(255, 255, 255, 0.28),
        hud_bg: rgba(34, 34, 38, 0.96),
        hud_border: rgba(255, 255, 255, 0.16),
    };

    pub(crate) fn high_contrast() -> Self {
        let bg_rgb = colorref_to_rgb(unsafe { hc_ffi::GetSysColor(hc_ffi::COLOR_WINDOW) });
        let fg_rgb = colorref_to_rgb(unsafe { hc_ffi::GetSysColor(hc_ffi::COLOR_WINDOWTEXT) });
        let hi_rgb = colorref_to_rgb(unsafe { hc_ffi::GetSysColor(hc_ffi::COLOR_HIGHLIGHT) });
        let muted_rgb = colorref_to_rgb(unsafe { hc_ffi::GetSysColor(hc_ffi::COLOR_GRAYTEXT) });
        let bg = rgba(bg_rgb.0, bg_rgb.1, bg_rgb.2, 1.0);
        let fg = rgba(fg_rgb.0, fg_rgb.1, fg_rgb.2, 1.0);
        let muted = rgba(muted_rgb.0, muted_rgb.1, muted_rgb.2, 1.0);
        Self {
            fg,
            muted,
            bg,
            header_bg: bg,
            border: fg,
            divider: fg,
            sel_active: rgba(hi_rgb.0, hi_rgb.1, hi_rgb.2, 0.55),
            sel_inactive: rgba(hi_rgb.0, hi_rgb.1, hi_rgb.2, 0.28),
            table_sel_active: rgba(hi_rgb.0, hi_rgb.1, hi_rgb.2, 0.55),
            table_sel_inactive: rgba(hi_rgb.0, hi_rgb.1, hi_rgb.2, 0.28),
            scroll_track: bg,
            scroll_thumb: fg,
            hud_bg: bg,
            hud_border: fg,
        }
    }

    pub(crate) fn for_theme(theme: OverlayTheme) -> Self {
        match theme {
            OverlayTheme::Light => Self::LIGHT,
            OverlayTheme::Dark => Self::DARK,
            OverlayTheme::HighContrast => Self::high_contrast(),
        }
    }
}

/// Reads Windows `AppsUseLightTheme` (falling back to `SystemUsesLightTheme`, then light).
pub(crate) fn apps_use_light_theme() -> bool {
    let Ok(key) =
        CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
    else {
        return true;
    };
    if let Ok(v) = key.get_u32("AppsUseLightTheme") {
        return v != 0;
    }
    if let Ok(v) = key.get_u32("SystemUsesLightTheme") {
        return v != 0;
    }
    true
}

#[derive(Clone, Debug)]
pub(crate) struct HostPreeditStyle {
    pub(crate) font_family: Option<String>,
    pub(crate) font_size_dip: Option<f32>,
    pub(crate) fg: D2D1_COLOR_F,
    pub(crate) underline: D2D1_COLOR_F,
    pub(crate) bg: D2D1_COLOR_F,
    pub(crate) border: D2D1_COLOR_F,
    pub(crate) is_dark: bool,
    pub(crate) from_host_probe: bool,
    pub(crate) bg_sampled: bool,
    /// Fail-closed gate: true ONLY when screen sampling succeeded inside virtual-screen
    /// bounds, background is reasonably uniform, and the immediate right glyph zone is
    /// verified blank.
    pub(crate) inline_safe: bool,
}

impl HostPreeditStyle {
    pub(crate) fn from_theme(
        theme: OverlayTheme,
        font_family: Option<String>,
        font_size_dip: Option<f32>,
    ) -> Self {
        if matches!(theme, OverlayTheme::HighContrast) {
            let pal = OverlayPalette::high_contrast();
            let bg_rgb = colorref_to_rgb(unsafe { hc_ffi::GetSysColor(hc_ffi::COLOR_WINDOW) });
            return Self {
                font_family,
                font_size_dip,
                fg: pal.fg,
                underline: pal.fg,
                bg: pal.bg,
                border: pal.border,
                is_dark: relative_luminance(bg_rgb) < 0.42,
                from_host_probe: false,
                bg_sampled: false,
                inline_safe: false,
            };
        }
        if theme.is_dark() {
            Self {
                font_family,
                font_size_dip,
                fg: rgba(242, 242, 247, 1.0),
                underline: rgba(242, 242, 247, 0.72),
                bg: rgba(34, 34, 38, 0.97),
                border: rgba(255, 255, 255, 0.16),
                is_dark: true,
                from_host_probe: false,
                bg_sampled: false,
                inline_safe: false,
            }
        } else {
            Self {
                font_family,
                font_size_dip,
                fg: rgba(29, 29, 31, 1.0),
                underline: rgba(29, 29, 31, 0.68),
                bg: rgba(255, 255, 255, 0.97),
                border: rgba(0, 0, 0, 0.14),
                is_dark: false,
                from_host_probe: false,
                bg_sampled: false,
                inline_safe: false,
            }
        }
    }

    pub(crate) fn candidate_theme(&self) -> OverlayTheme {
        if is_high_contrast_enabled() {
            OverlayTheme::HighContrast
        } else if self.from_host_probe {
            if self.is_dark {
                OverlayTheme::Dark
            } else {
                OverlayTheme::Light
            }
        } else {
            OverlayTheme::system()
        }
    }
}

#[inline]
fn srgb_channel_to_linear(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
pub(crate) fn relative_luminance(rgb: (u8, u8, u8)) -> f32 {
    0.2126 * srgb_channel_to_linear(rgb.0)
        + 0.7152 * srgb_channel_to_linear(rgb.1)
        + 0.0722 * srgb_channel_to_linear(rgb.2)
}

/// WCAG 2.1 contrast ratio in `[1.0, 21.0]`.
pub(crate) fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[inline]
fn colorref_to_rgb(cr: u32) -> (u8, u8, u8) {
    let r = (cr & 0xFF) as u8;
    let g = ((cr >> 8) & 0xFF) as u8;
    let b = ((cr >> 16) & 0xFF) as u8;
    (r, g, b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RightStripSample {
    pub(crate) bg_rgb: (u8, u8, u8),
    pub(crate) right_has_text: bool,
    pub(crate) bg_uniform: bool,
}

pub(crate) fn build_style_from_probe(
    font_family: Option<String>,
    font_size_dip: Option<f32>,
    api_fg: Option<(u8, u8, u8)>,
    strip: Option<RightStripSample>,
    fallback_theme: OverlayTheme,
) -> HostPreeditStyle {
    let sampled_bg = strip.map(|s| s.bg_rgb);
    let right_verified_blank = strip.is_some_and(|s| !s.right_has_text && s.bg_uniform);

    // Tier 1: Host explicitly reported its text color.
    if let Some(fg_rgb) = api_fg {
        let fg_lum = relative_luminance(fg_rgb);
        let is_dark = fg_lum >= 0.42;
        let (bg_rgb, bg_sampled) = match sampled_bg {
            Some(bg) if contrast_ratio(fg_rgb, bg) >= 3.0 => (bg, true),
            _ => (
                if is_dark {
                    (32, 32, 36)
                } else {
                    (255, 255, 255)
                },
                false,
            ),
        };
        let bg_is_dark = relative_luminance(bg_rgb) < 0.42;
        let border = if bg_is_dark {
            rgba(255, 255, 255, 0.16)
        } else {
            rgba(0, 0, 0, 0.14)
        };
        return HostPreeditStyle {
            font_family,
            font_size_dip,
            fg: rgba(fg_rgb.0, fg_rgb.1, fg_rgb.2, 1.0),
            underline: rgba(fg_rgb.0, fg_rgb.1, fg_rgb.2, 0.74),
            bg: rgba(bg_rgb.0, bg_rgb.1, bg_rgb.2, 1.0),
            border,
            is_dark: bg_is_dark,
            from_host_probe: true,
            bg_sampled,
            inline_safe: bg_sampled && right_verified_blank,
        };
    }

    // Tier 2: Host did not report text color, but background pixel sampling succeeded.
    if let Some(bg_rgb) = sampled_bg {
        let is_dark = relative_luminance(bg_rgb) < 0.42;
        let (fg_rgb, border) = if is_dark {
            ((242, 242, 247), rgba(255, 255, 255, 0.16))
        } else {
            ((29, 29, 31), rgba(0, 0, 0, 0.14))
        };
        return HostPreeditStyle {
            font_family,
            font_size_dip,
            fg: rgba(fg_rgb.0, fg_rgb.1, fg_rgb.2, 1.0),
            underline: rgba(fg_rgb.0, fg_rgb.1, fg_rgb.2, 0.72),
            bg: rgba(bg_rgb.0, bg_rgb.1, bg_rgb.2, 1.0),
            border,
            is_dark,
            from_host_probe: true,
            bg_sampled: true,
            inline_safe: right_verified_blank,
        };
    }

    // Tier 3: System light/dark fallback (e.g., restricted sandbox disallowing screen read).
    HostPreeditStyle::from_theme(fallback_theme, font_family, font_size_dip)
}

#[derive(Default)]
struct TsfStyleResult {
    font_family: Option<String>,
    font_size_dip: Option<f32>,
    text_color: Option<(u8, u8, u8)>,
}

#[implement(ITfEditSession)]
struct HostStyleQuerySession {
    context: ITfContext,
    out: std::rc::Rc<std::cell::RefCell<TsfStyleResult>>,
}

impl HostStyleQuerySession {
    fn new(
        context: ITfContext,
        out: std::rc::Rc<std::cell::RefCell<TsfStyleResult>>,
    ) -> ComObject<Self> {
        Self { context, out }.into()
    }
}

impl ITfEditSession_Impl for HostStyleQuerySession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let Some(range) = current_selection_range(&self.context, ec).ok().flatten() else {
                return Ok(());
            };
            let mut result = TsfStyleResult::default();

            if let Ok(prop) = unsafe { self.context.GetProperty(&TSATTRID_Font_FaceName) }
                && let Ok(var) = unsafe { prop.GetValue(ec, &range) }
            {
                let vt = unsafe { var.Anonymous.Anonymous.vt };
                if vt == VT_BSTR {
                    let bstr = unsafe { &*var.Anonymous.Anonymous.Anonymous.bstrVal };
                    let name = bstr.to_string();
                    let trimmed = name.trim();
                    if !trimmed.is_empty() {
                        result.font_family = Some(trimmed.to_string());
                    }
                }
            }

            if let Ok(prop) = unsafe { self.context.GetProperty(&TSATTRID_Font_SizePts) }
                && let Ok(var) = unsafe { prop.GetValue(ec, &range) }
            {
                let vt = unsafe { var.Anonymous.Anonymous.vt };
                let pts = if vt == VT_I4 {
                    unsafe { var.Anonymous.Anonymous.Anonymous.lVal as f32 }
                } else if vt == VT_R4 {
                    unsafe { var.Anonymous.Anonymous.Anonymous.fltVal }
                } else {
                    0.0
                };
                if (6.0..=72.0).contains(&pts) {
                    result.font_size_dip = Some(pts * (96.0 / 72.0));
                }
            }

            if let Ok(prop) = unsafe { self.context.GetProperty(&TSATTRID_Font_Style_Color) }
                && let Ok(var) = unsafe { prop.GetValue(ec, &range) }
            {
                let vt = unsafe { var.Anonymous.Anonymous.vt };
                if vt == VT_I4 {
                    let raw = unsafe { var.Anonymous.Anonymous.Anonymous.lVal } as u32;
                    if raw != 0xFFFF_FFFF && (raw & 0xFF00_0000) == 0 {
                        result.text_color = Some(colorref_to_rgb(raw));
                    }
                } else if vt == VT_UI4 {
                    let raw = unsafe { var.Anonymous.Anonymous.Anonymous.ulVal };
                    if raw != 0xFFFF_FFFF && (raw & 0xFF00_0000) == 0 {
                        result.text_color = Some(colorref_to_rgb(raw));
                    }
                }
            }

            if let Ok(mut guard) = self.out.try_borrow_mut() {
                *guard = result;
            }
            Ok(())
        })
    }
}

const PROBE_SEND_TIMEOUT_MS: u32 = 50;

fn send_probe_message_timeout(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<usize> {
    let mut result: usize = 0;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            PROBE_SEND_TIMEOUT_MS,
            Some(&mut result),
        )
    };
    (ok.0 != 0).then_some(result)
}

fn is_same_process_hwnd(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid != 0 && pid == std::process::id()
}

fn is_richedit_window_class(hwnd: HWND) -> bool {
    let mut cls_buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut cls_buf) } as usize;
    if len == 0 {
        return false;
    }
    let cls = String::from_utf16_lossy(&cls_buf[..len]).to_ascii_lowercase();
    cls.starts_with("richedit")
}

type Win32FontColorProbe = (Option<String>, Option<f32>, Option<(u8, u8, u8)>);

fn probe_win32_font_and_color(hwnd: HWND, dpi_scale: f32) -> Win32FontColorProbe {
    if hwnd.is_invalid() || hwnd.0.is_null() {
        return (None, None, None);
    }

    let mut font_family: Option<String> = None;
    let mut font_size_dip: Option<f32> = None;
    let mut text_color: Option<(u8, u8, u8)> = None;

    // 1. RichEdit EM_GETCHARFORMAT (`WM_USER + 58`): ONLY send to verified same-process
    //    RichEdit window classes so arbitrary controls using `WM_USER + 58` privately
    //    never dereference our stack `CharFormatW` pointer.
    let mut cf = CharFormatW::default();
    let mask = if is_same_process_hwnd(hwnd) && is_richedit_window_class(hwnd) {
        send_probe_message_timeout(
            hwnd,
            EM_GETCHARFORMAT,
            WPARAM(SCF_SELECTION),
            LPARAM(&mut cf as *mut CharFormatW as isize),
        )
        .unwrap_or(0) as u32
    } else {
        0
    };
    if mask != 0 {
        if (cf.dw_mask & CFM_SIZE) != 0 && cf.y_height > 0 {
            let pts = cf.y_height as f32 / 20.0;
            if (6.0..=72.0).contains(&pts) {
                font_size_dip = Some(pts * (96.0 / 72.0));
            }
        }
        if (cf.dw_mask & CFM_COLOR) != 0 && (cf.dw_effects & CFE_AUTOCOLOR) == 0 {
            let cr = COLORREF(cf.cr_text_color);
            if cr.0 != 0xFFFF_FFFF && (cr.0 & 0xFF00_0000) == 0 {
                text_color = Some(colorref_to_rgb(cr.0));
            }
        }
        let nul = cf
            .sz_face_name
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(cf.sz_face_name.len());
        let name = String::from_utf16_lossy(&cf.sz_face_name[..nul]);
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            font_family = Some(trimmed.to_string());
        }
    }

    // 2. Standard Win32 WM_GETFONT -> LOGFONTW (timeout-guarded against hung threads).
    if font_family.is_none() || font_size_dip.is_none() {
        let hfont_raw = send_probe_message_timeout(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).unwrap_or(0);
        if hfont_raw != 0 {
            let hfont = HFONT(hfont_raw as *mut c_void);
            let mut lf = LOGFONTW::default();
            let got = unsafe {
                GetObjectW(
                    hfont.into(),
                    size_of::<LOGFONTW>() as i32,
                    Some(&mut lf as *mut LOGFONTW as *mut c_void),
                )
            };
            if got > 0 {
                if font_family.is_none() {
                    let nul = lf
                        .lfFaceName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(lf.lfFaceName.len());
                    let name = String::from_utf16_lossy(&lf.lfFaceName[..nul]);
                    let trimmed = name.trim();
                    if !trimmed.is_empty() {
                        font_family = Some(trimmed.to_string());
                    }
                }
                if font_size_dip.is_none() && lf.lfHeight != 0 {
                    // Negative lfHeight is exact character em-height in device pixels;
                    // positive lfHeight includes internal leading (~15%).
                    let em_px = if lf.lfHeight < 0 {
                        lf.lfHeight.unsigned_abs() as f32
                    } else {
                        lf.lfHeight as f32 * 0.85
                    };
                    let eff_scale = if dpi_scale > 0.0 { dpi_scale } else { 1.0 };
                    let dip = em_px / eff_scale;
                    if (8.0..=72.0).contains(&dip) {
                        font_size_dip = Some(dip);
                    }
                }
            }
        }
    }

    (font_family, font_size_dip, text_color)
}

/// Samples a tight horizontal strip immediately to the right of `caret` (`14px` wide,
/// inner 50% x-height band) via one `BitBlt`.
/// Keeping the probe tight to the immediate glyph zone avoids false positives from
/// empty text-box borders, focus rings, and resize handles while reliably detecting
/// adjacent characters during mid-sentence insertion.
fn sample_caret_right_strip(caret: RECT, dpi_scale: f32) -> Option<RightStripSample> {
    let scale = if dpi_scale > 0.0 { dpi_scale } else { 1.0 };
    let strip_w = (14.0 * scale).round().clamp(12.0, 28.0) as i32;
    let offset_x = (2.0 * scale).round().clamp(2.0, 5.0) as i32;
    let caret_h = (caret.bottom - caret.top).max(6);
    let strip_h = (caret_h / 2).clamp((6.0 * scale).round() as i32, (18.0 * scale).round() as i32);
    let src_x = caret.right.saturating_add(offset_x);
    let mid_y = caret.top + caret_h / 2;
    let src_y = mid_y - strip_h / 2;

    // Execute physical virtual-screen bounds check, monitor containment check, and
    // BitBlt under PMv2 so DPI-unaware hosts never sample scaled/offset coordinates
    // and L-shaped multi-monitor dead zones never return synthetic black (0,0,0) pixels.
    run_in_dpi_v2(|| {
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    if vw <= 0
        || vh <= 0
        || src_x < vx
        || src_y < vy
        || src_x.saturating_add(strip_w) > vx.saturating_add(vw)
        || src_y.saturating_add(strip_h) > vy.saturating_add(vh)
    {
        return None;
    }

    let hmon = unsafe {
        MonitorFromPoint(
            POINT { x: src_x, y: src_y },
            MONITOR_DEFAULTTONULL,
        )
    };
    if hmon.is_invalid() {
        return None;
    }
    let mut mon_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(hmon, &mut mon_info) }.as_bool() {
        return None;
    }
    let mr = mon_info.rcMonitor;
    if src_x < mr.left
        || src_y < mr.top
        || src_x.saturating_add(strip_w) > mr.right
        || src_y.saturating_add(strip_h) > mr.bottom
    {
        return None;
    }

    let screen_dc = unsafe { GetDC(None) };
    if screen_dc.is_invalid() {
        return None;
    }

    let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
    if mem_dc.is_invalid() {
        unsafe {
            let _ = ReleaseDC(None, screen_dc);
        }
        return None;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: strip_w,
            biHeight: -strip_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (strip_w * strip_h * 4) as u32,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_void: *mut c_void = std::ptr::null_mut();
    let dib = match unsafe {
        CreateDIBSection(
            Some(mem_dc),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_void,
            None,
            0,
        )
    } {
        Ok(b) if !bits_void.is_null() => b,
        _ => {
            unsafe {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
            }
            return None;
        }
    };

    let old = unsafe { SelectObject(mem_dc, dib.into()) };
    let copied = unsafe {
        BitBlt(
            mem_dc,
            0,
            0,
            strip_w,
            strip_h,
            Some(screen_dc),
            src_x,
            src_y,
            SRCCOPY,
        )
    }
    .is_ok();

    let result = if copied {
        unsafe {
            let _ = GdiFlush();
        }
        let slice = unsafe {
            std::slice::from_raw_parts(bits_void.cast::<u8>(), (strip_w * strip_h * 4) as usize)
        };
        analyze_right_strip_bgra(slice, strip_w as usize, strip_h as usize, scale)
    } else {
        None
    };

    unsafe {
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }
    result
    })
}

pub(crate) fn analyze_right_strip_bgra(
    bgra: &[u8],
    width: usize,
    height: usize,
    dpi_scale: f32,
) -> Option<RightStripSample> {
    let count = width.saturating_mul(height);
    if count == 0 || bgra.len() < count * 4 {
        return None;
    }
    let eff_scale = if dpi_scale > 0.0 { dpi_scale } else { 1.0 };
    let mut rs = Vec::with_capacity(count);
    let mut gs = Vec::with_capacity(count);
    let mut bs = Vec::with_capacity(count);
    for px in bgra[..count * 4].as_chunks::<4>().0 {
        bs.push(px[0]);
        gs.push(px[1]);
        rs.push(px[2]);
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = count / 2;
    let bg_rgb = (rs[mid], gs[mid], bs[mid]);

    // Detect contrasting glyph/ink strokes across horizontal columns AND verify
    // background uniformity (rejecting noisy photos, gradients, or complex artwork
    // so inline mode only activates on clean solid-ish page surfaces).
    let mut ink_pixels = 0usize;
    let mut non_bg_pixels = 0usize;
    let mut col_has_ink = vec![false; width];
    for (idx, px) in bgra[..count * 4].as_chunks::<4>().0.iter().enumerate() {
        let dr = (px[2] as i32 - bg_rgb.0 as i32).abs();
        let dg = (px[1] as i32 - bg_rgb.1 as i32).abs();
        let db = (px[0] as i32 - bg_rgb.2 as i32).abs();
        let max_d = dr.max(dg).max(db);
        let sum_d = dr + dg + db;
        if max_d >= 24 {
            non_bg_pixels += 1;
        }
        if max_d >= 36 || sum_d >= 64 {
            ink_pixels += 1;
            col_has_ink[idx % width] = true;
        }
    }
    let ink_cols = col_has_ink.into_iter().filter(|&v| v).count();
    let min_ink_cols = (3.0 * eff_scale).round().clamp(3.0, 6.0) as usize;
    let ink_ratio = ink_pixels as f32 / count as f32;
    let non_bg_ratio = non_bg_pixels as f32 / count as f32;
    let right_has_text = ink_cols >= min_ink_cols && ink_pixels >= 5 && ink_ratio >= 0.04;
    let bg_uniform = non_bg_ratio <= 0.30;

    Some(RightStripSample {
        bg_rgb,
        right_has_text,
        bg_uniform,
    })
}

/// Probes host font family, exact font size, 3-tier color style, and right-side text
/// occupancy for the compatibility-mode preedit box. Must be called while the preedit
/// popup is still hidden so pixel sampling never reads our own overlay surface.
pub(crate) fn probe_host_preedit_style(
    context: Option<&ITfContext>,
    client_id: u32,
    caret: RECT,
    is_exact_line: bool,
    target_hwnd: Option<HWND>,
) -> HostPreeditStyle {
    let mut font_family: Option<String> = None;
    let mut font_size_dip: Option<f32> = None;
    let mut api_fg: Option<(u8, u8, u8)> = None;

    if let Some(ctx) = context {
        let out = std::rc::Rc::new(std::cell::RefCell::new(TsfStyleResult::default()));
        let session: ITfEditSession =
            HostStyleQuerySession::new(ctx.clone(), out.clone()).into_interface();
        if request_read_sync(ctx, client_id, &session).is_ok()
            && let Ok(guard) = out.try_borrow()
        {
            font_family = guard.font_family.clone();
            font_size_dip = guard.font_size_dip;
            api_fg = guard.text_color;
        }
    }

    if (font_family.is_none() || font_size_dip.is_none() || api_fg.is_none())
        && let Some(hwnd) = target_hwnd
    {
        let dpi_scale = dpi_for_point(caret_anchor_point(caret)) / 96.0;
        let (w_font, w_size, w_color) = probe_win32_font_and_color(hwnd, dpi_scale);
        if font_family.is_none() {
            font_family = w_font;
        }
        if font_size_dip.is_none() {
            font_size_dip = w_size;
        }
        if api_fg.is_none() {
            api_fg = w_color;
        }
    }

    let strip = if is_exact_line {
        let dpi_scale = dpi_for_point(caret_anchor_point(caret)) / 96.0;
        sample_caret_right_strip(caret, dpi_scale)
    } else {
        None
    };

    build_style_from_probe(
        font_family,
        font_size_dip,
        api_fg,
        strip,
        OverlayTheme::system(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_right_strip_reports_no_text_and_clean_median_bg() {
        let mut buf = Vec::with_capacity(14 * 8 * 4);
        for _ in 0..(14 * 8) {
            buf.extend_from_slice(&[255, 255, 255, 255]);
        }
        let sample = analyze_right_strip_bgra(&buf, 14, 8, 1.0).expect("sample");
        assert_eq!(sample.bg_rgb, (255, 255, 255));
        assert!(!sample.right_has_text);
        assert!(sample.bg_uniform);
    }

    #[test]
    fn thin_vertical_box_border_is_ignored_as_empty_space() {
        let mut buf = Vec::with_capacity(14 * 10 * 4);
        for _y in 0..10 {
            for x in 0..14 {
                if x >= 12 {
                    buf.extend_from_slice(&[230, 115, 20, 255]);
                } else {
                    buf.extend_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
        let sample = analyze_right_strip_bgra(&buf, 14, 10, 1.0).expect("sample");
        assert_eq!(sample.bg_rgb, (255, 255, 255));
        assert!(!sample.right_has_text);
        assert!(sample.bg_uniform);
    }

    #[test]
    fn noisy_textured_background_fails_closed_for_inline() {
        let mut buf = Vec::with_capacity(14 * 8 * 4);
        for i in 0..(14 * 8) {
            let v = ((i * 53) % 240) as u8;
            buf.extend_from_slice(&[v, v.wrapping_add(40), v.wrapping_add(80), 255]);
        }
        let sample = analyze_right_strip_bgra(&buf, 14, 8, 1.0).expect("sample");
        assert!(!sample.bg_uniform);
        let style = build_style_from_probe(None, None, None, Some(sample), OverlayTheme::Light);
        assert!(!style.inline_safe);
    }

    #[test]
    fn occupied_right_strip_detects_existing_text_strokes() {
        let mut buf = Vec::with_capacity(14 * 8 * 4);
        for y in 0..8 {
            for x in 0..14 {
                if (2..=6).contains(&x) && (1..=6).contains(&y) {
                    buf.extend_from_slice(&[20, 20, 22, 255]);
                } else {
                    buf.extend_from_slice(&[250, 252, 255, 255]);
                }
            }
        }
        let sample = analyze_right_strip_bgra(&buf, 14, 8, 1.0).expect("sample");
        assert_eq!(sample.bg_rgb, (255, 252, 250));
        assert!(sample.right_has_text);
    }

    #[test]
    fn dark_sampled_background_produces_light_text_and_dark_candidate_theme() {
        let strip = RightStripSample {
            bg_rgb: (30, 30, 30),
            right_has_text: false,
            bg_uniform: true,
        };
        let style =
            build_style_from_probe(None, None, None, Some(strip), OverlayTheme::Light);
        assert!(style.is_dark);
        assert!(style.from_host_probe);
        assert!(style.bg_sampled);
        assert!(style.inline_safe);
        assert_eq!(style.candidate_theme(), OverlayTheme::Dark);
        assert!(style.fg.r > 0.9);
    }

    #[test]
    fn api_dark_text_on_light_page_preserves_exact_fg_and_font_size() {
        let strip = RightStripSample {
            bg_rgb: (255, 255, 255),
            right_has_text: true,
            bg_uniform: true,
        };
        let style = build_style_from_probe(
            Some("Calibri".to_string()),
            Some(14.5),
            Some((20, 40, 80)),
            Some(strip),
            OverlayTheme::Dark,
        );
        assert!(!style.is_dark);
        assert!(style.from_host_probe);
        assert!(!style.inline_safe);
        assert_eq!(style.candidate_theme(), OverlayTheme::Light);
        assert_eq!(style.font_family.as_deref(), Some("Calibri"));
        assert_eq!(style.font_size_dip, Some(14.5));
    }

    #[test]
    fn fallback_without_probe_fails_closed_for_inline() {
        let style = build_style_from_probe(None, None, None, None, OverlayTheme::Dark);
        assert!(style.is_dark);
        assert!(!style.from_host_probe);
        assert!(!style.inline_safe);
    }
}
