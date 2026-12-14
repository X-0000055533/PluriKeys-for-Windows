// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Dynamic DPI-aware taskbar language badge renderer (`HICON`).
//!
//! Renders a crisp transparent-background 32-bit premultiplied-alpha BGRA icon
//! for the Windows TSF taskbar input-mode button (`GUID_LBI_INPUTMODE`):
//! - Chinese UI locales (`zh-Hans` and `zh-Hant`) display a single bold CJK
//!   character (`英`, `法`, `德`, `俄`, `乌`/`烏`, `综`/`綜`, ...), using
//!   Simplified/Traditional forms and matching Windows' native CJK UI font.
//! - All other 34 display locales display a bold 2-letter ISO code
//!   (`EN`, `FR`, `DE`, `RU`, `UK`, `SR`, `EX`, ...).
//! - Multi-variant languages are color-coded with light/dark taskbar-tuned
//!   contrast:
//!   - Central European Cyrillic (`ru-Cyrl`, `uk-Cyrl`, `sr-Cyrl`): Blue
//!   - Anglo-American Russian (`ru-Cyrl-x-anglo`): Red
//!   - Ukrainian 2010 Official / KMU 55 (`uk-Cyrl-x-kmu55`): Amber/Gold
//!   - Extended Characters (`extended-characters`): Purple
//!   - All single-variant languages & Serbian Latin: system-adaptive monochrome
//!     (white on dark taskbar, dark charcoal on light taskbar).

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

use plurikeys_core::EXTENDED_CHARACTERS_ID;
use windows::Win32::UI::WindowsAndMessaging::HICON;

const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;
const TRANSPARENT_BK: i32 = 1;
const FW_BOLD: i32 = 700;
const DEFAULT_CHARSET: u32 = 1;
const ANTIALIASED_QUALITY: u32 = 4;
const DT_CENTER: u32 = 0x0000_0001;
const DT_VCENTER: u32 = 0x0000_0004;
const DT_SINGLELINE: u32 = 0x0000_0020;
const DT_NOPREFIX: u32 = 0x0000_0800;

#[repr(C)]
struct RawRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct RawBitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct RawBitmapInfo {
    header: RawBitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct RawIconInfo {
    f_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    hbm_mask: *mut c_void,
    hbm_color: *mut c_void,
}

windows_core::link!("gdi32.dll" "system" fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void);
windows_core::link!("gdi32.dll" "system" fn DeleteDC(hdc: *mut c_void) -> i32);
windows_core::link!("gdi32.dll" "system" fn CreateDIBSection(
    hdc: *mut c_void,
    pbmi: *const RawBitmapInfo,
    usage: u32,
    ppv_bits: *mut *mut c_void,
    hsection: *mut c_void,
    offset: u32,
) -> *mut c_void);
windows_core::link!("gdi32.dll" "system" fn CreateBitmap(
    n_width: i32,
    n_height: i32,
    n_planes: u32,
    n_bit_count: u32,
    lp_bits: *const c_void,
) -> *mut c_void);
windows_core::link!("gdi32.dll" "system" fn CreateFontW(
    c_height: i32,
    c_width: i32,
    c_escapement: i32,
    c_orientation: i32,
    c_weight: i32,
    b_italic: u32,
    b_underline: u32,
    b_strike_out: u32,
    i_char_set: u32,
    i_out_precision: u32,
    i_clip_precision: u32,
    i_quality: u32,
    i_pitch_and_family: u32,
    psz_face_name: *const u16,
) -> *mut c_void);
windows_core::link!("gdi32.dll" "system" fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void);
windows_core::link!("gdi32.dll" "system" fn DeleteObject(ho: *mut c_void) -> i32);
windows_core::link!("gdi32.dll" "system" fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32);
windows_core::link!("gdi32.dll" "system" fn SetTextColor(hdc: *mut c_void, color: u32) -> u32);
windows_core::link!("gdi32.dll" "system" fn GdiFlush() -> i32);
windows_core::link!("user32.dll" "system" fn DrawTextW(
    hdc: *mut c_void,
    lpch_text: *const u16,
    cch_text: i32,
    lprc: *mut RawRect,
    format: u32,
) -> i32);
windows_core::link!("user32.dll" "system" fn CreateIconIndirect(piconinfo: *const RawIconInfo) -> *mut c_void);
windows_core::link!("user32.dll" "system" fn GetDpiForSystem() -> u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeTone {
    /// Adaptive monochrome: dark charcoal on light taskbar, pure white on dark taskbar.
    Neutral,
    /// Central European Cyrillic schemes (`ru-Cyrl`, `uk-Cyrl`, `sr-Cyrl`).
    Blue,
    /// Anglo-American Russian scheme (`ru-Cyrl-x-anglo`).
    Red,
    /// Ukrainian 2010 Official / KMU 55 scheme (`uk-Cyrl-x-kmu55`).
    Amber,
    /// Extended Characters catalog (`extended-characters`).
    Purple,
}

impl BadgeTone {
    /// Returns `(r, g, b)` tuned for crisp readability on light vs dark Windows taskbars.
    pub(crate) const fn rgb(self, light_taskbar: bool) -> (u8, u8, u8) {
        match (self, light_taskbar) {
            (Self::Neutral, true) => (24, 24, 27),
            (Self::Neutral, false) => (255, 255, 255),
            (Self::Blue, true) => (0, 102, 204),
            (Self::Blue, false) => (90, 200, 250),
            (Self::Red, true) => (215, 0, 21),
            (Self::Red, false) => (255, 105, 97),
            (Self::Amber, true) => (178, 106, 0),
            (Self::Amber, false) => (255, 214, 10),
            (Self::Purple, true) => (107, 33, 168),
            (Self::Purple, false) => (192, 132, 252),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeScript {
    Latin,
    SimplifiedChinese,
    TraditionalChinese,
}

impl BadgeScript {
    pub(crate) const fn is_cjk(self) -> bool {
        !matches!(self, Self::Latin)
    }

    pub(crate) const fn gdi_face_nul(self) -> &'static str {
        match self {
            Self::Latin => "Segoe UI\0",
            Self::SimplifiedChinese => "Microsoft YaHei UI\0",
            Self::TraditionalChinese => "Microsoft JhengHei UI\0",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BadgeSpec {
    pub(crate) label: &'static str,
    pub(crate) tone: BadgeTone,
    pub(crate) script: BadgeScript,
}

/// Resolves the taskbar badge text and color tone for the active profile and display locale.
pub(crate) fn badge_spec(profile_id: &str, display_locale: &str) -> BadgeSpec {
    let norm = display_locale.replace('_', "-").to_ascii_lowercase();
    let script = if norm.starts_with("zh") {
        let parts: Vec<&str> = norm.split('-').collect();
        if parts.iter().any(|&p| matches!(p, "hant" | "tw" | "hk" | "mo")) {
            BadgeScript::TraditionalChinese
        } else {
            BadgeScript::SimplifiedChinese
        }
    } else {
        BadgeScript::Latin
    };

    let (zh_hans, zh_hant, latin, tone) = match profile_id {
        "en" => ("英", "英", "EN", BadgeTone::Neutral),
        "de" => ("德", "德", "DE", BadgeTone::Neutral),
        "fr" => ("法", "法", "FR", BadgeTone::Neutral),
        "nl" => ("荷", "荷", "NL", BadgeTone::Neutral),
        "it" => ("意", "意", "IT", BadgeTone::Neutral),
        "es" => ("西", "西", "ES", BadgeTone::Neutral),
        "pt" => ("葡", "葡", "PT", BadgeTone::Neutral),
        "pl" => ("波", "波", "PL", BadgeTone::Neutral),
        "cs" => ("捷", "捷", "CS", BadgeTone::Neutral),
        "sk" => ("斯", "斯", "SK", BadgeTone::Neutral),
        "sl" => ("文", "文", "SL", BadgeTone::Neutral),
        "hu" => ("匈", "匈", "HU", BadgeTone::Neutral),
        "ro" => ("罗", "羅", "RO", BadgeTone::Neutral),
        "hr" => ("克", "克", "HR", BadgeTone::Neutral),
        "et" => ("爱", "愛", "ET", BadgeTone::Neutral),
        "lv" => ("拉", "拉", "LV", BadgeTone::Neutral),
        "lt" => ("立", "立", "LT", BadgeTone::Neutral),
        "da" => ("丹", "丹", "DA", BadgeTone::Neutral),
        "no" => ("挪", "挪", "NO", BadgeTone::Neutral),
        "sv" => ("瑞", "瑞", "SV", BadgeTone::Neutral),
        "fi" => ("芬", "芬", "FI", BadgeTone::Neutral),
        "is" => ("冰", "冰", "IS", BadgeTone::Neutral),
        "be-Cyrl" => ("白", "白", "BE", BadgeTone::Neutral),
        "bg-Cyrl" => ("保", "保", "BG", BadgeTone::Neutral),
        "ru-Cyrl" => ("俄", "俄", "RU", BadgeTone::Blue),
        "ru-Cyrl-x-anglo" => ("俄", "俄", "RU", BadgeTone::Red),
        "uk-Cyrl" => ("乌", "烏", "UK", BadgeTone::Blue),
        "uk-Cyrl-x-kmu55" => ("乌", "烏", "UK", BadgeTone::Amber),
        "sr-Latn" => ("塞", "塞", "SR", BadgeTone::Neutral),
        "sr-Cyrl" => ("塞", "塞", "SR", BadgeTone::Blue),
        id if id == EXTENDED_CHARACTERS_ID => ("综", "綜", "EX", BadgeTone::Purple),
        _ => ("多", "多", "PK", BadgeTone::Neutral),
    };

    let label = match script {
        BadgeScript::SimplifiedChinese => zh_hans,
        BadgeScript::TraditionalChinese => zh_hant,
        BadgeScript::Latin => latin,
    };

    BadgeSpec {
        label,
        tone,
        script,
    }
}

/// Renders an owned 32-bit premultiplied-alpha BGRA taskbar `HICON` for the active
/// profile and taskbar theme.
///
/// The caller owns the returned `HICON` and must destroy it with `DestroyIcon` when replaced
/// or dropped. Returns `None` if GDI icon creation fails so the caller can fall back to a
/// bundled `.ico` resource.
pub(crate) fn render_tray_badge(
    profile_id: &str,
    display_locale: &str,
    light_taskbar: bool,
) -> Option<HICON> {
    let spec = badge_spec(profile_id, display_locale);
    let (tr, tg, tb) = spec.tone.rgb(light_taskbar);

    let dpi = unsafe { GetDpiForSystem() }.max(96);
    let size = ((16 * dpi + 48) / 96).clamp(16, 64) as i32;

    let hdc = unsafe { CreateCompatibleDC(null_mut()) };
    if hdc.is_null() {
        return None;
    }

    let bmi = RawBitmapInfo {
        header: RawBitmapInfoHeader {
            bi_size: size_of::<RawBitmapInfoHeader>() as u32,
            bi_width: size,
            bi_height: -size, // top-down DIB
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: BI_RGB,
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        },
        colors: [0],
    };

    let mut bits_ptr: *mut c_void = null_mut();
    let hbm_color = unsafe {
        CreateDIBSection(
            hdc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            null_mut(),
            0,
        )
    };
    if hbm_color.is_null() || bits_ptr.is_null() {
        unsafe { DeleteDC(hdc) };
        return None;
    }

    let pixel_count = (size as usize) * (size as usize);
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u32, pixel_count) };
    // Initialize to opaque pure white so black antialiased text coverage equals (255 - lum).
    pixels.fill(0x00FF_FFFF);

    let old_bmp = unsafe { SelectObject(hdc, hbm_color) };

    let font_height = if spec.script.is_cjk() {
        -((size as f32 * 0.88).round() as i32)
    } else {
        -((size as f32 * 0.72).round() as i32)
    };
    let face: Vec<u16> = spec.script.gdi_face_nul().encode_utf16().collect();

    let hfont = unsafe {
        CreateFontW(
            font_height,
            0,
            0,
            0,
            FW_BOLD,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            0,
            0,
            ANTIALIASED_QUALITY,
            0,
            face.as_ptr(),
        )
    };
    let old_font = if !hfont.is_null() {
        unsafe { SelectObject(hdc, hfont) }
    } else {
        null_mut()
    };

    let label_w: Vec<u16> = spec.label.encode_utf16().collect();
    let mut rc = RawRect {
        left: 0,
        top: 0,
        right: size,
        bottom: size,
    };
    unsafe {
        SetBkMode(hdc, TRANSPARENT_BK);
        SetTextColor(hdc, 0x0000_0000); // pure black on white
        DrawTextW(
            hdc,
            label_w.as_ptr(),
            label_w.len() as i32,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        // Flush GDI command batch before reading DIB memory directly.
        GdiFlush();
    }

    // Restore GDI objects before touching DIB pixel buffer & creating the icon.
    if !old_font.is_null() {
        unsafe { SelectObject(hdc, old_font) };
    }
    if !hfont.is_null() {
        unsafe { DeleteObject(hfont) };
    }
    unsafe { SelectObject(hdc, old_bmp) };

    // Convert grayscale coverage into premultiplied BGRA so Windows DWM AlphaBlend
    // composites antialiased edges cleanly without bright halos.
    for px in pixels.iter_mut() {
        let v = *px;
        let b = (v & 0xFF) as u32;
        let g = ((v >> 8) & 0xFF) as u32;
        let r = ((v >> 16) & 0xFF) as u32;
        let lum = (r + g + b) / 3;
        let alpha = 255u32.saturating_sub(lum);
        if alpha == 0 {
            *px = 0;
        } else {
            let pr = (tr as u32 * alpha + 127) / 255;
            let pg = (tg as u32 * alpha + 127) / 255;
            let pb = (tb as u32 * alpha + 127) / 255;
            *px = (alpha << 24) | (pr << 16) | (pg << 8) | pb;
        }
    }

    // Explicitly zero-initialize the 1-bpp WORD-aligned AND mask so CreateBitmap
    // never leaves uninitialized mask bits.
    let mask_stride = ((size as usize + 15) / 16) * 2;
    let mask_bits = vec![0u8; mask_stride * (size as usize)];
    let hbm_mask = unsafe {
        CreateBitmap(
            size,
            size,
            1,
            1,
            mask_bits.as_ptr() as *const c_void,
        )
    };
    let icon_ptr = if !hbm_mask.is_null() {
        let ii = RawIconInfo {
            f_icon: 1,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask,
            hbm_color,
        };
        unsafe { CreateIconIndirect(&ii) }
    } else {
        null_mut()
    };

    if !hbm_mask.is_null() {
        unsafe { DeleteObject(hbm_mask) };
    }
    unsafe {
        DeleteObject(hbm_color);
        DeleteDC(hdc);
    }

    if icon_ptr.is_null() {
        None
    } else {
        Some(HICON(icon_ptr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_variant_profiles_have_distinct_colors() {
        let ru_ce = badge_spec("ru-Cyrl", "zh-Hans");
        let ru_anglo = badge_spec("ru-Cyrl-x-anglo", "zh-Hans");
        assert_eq!(ru_ce.label, "俄");
        assert_eq!(ru_anglo.label, "俄");
        assert_eq!(ru_ce.tone, BadgeTone::Blue);
        assert_eq!(ru_anglo.tone, BadgeTone::Red);

        let ru_ce_en = badge_spec("ru-Cyrl", "en-US");
        let ru_anglo_en = badge_spec("ru-Cyrl-x-anglo", "fr-FR");
        assert_eq!(ru_ce_en.label, "RU");
        assert_eq!(ru_anglo_en.label, "RU");
        assert!(!ru_ce_en.script.is_cjk());

        let uk_ce = badge_spec("uk-Cyrl", "zh-Hans");
        let uk_kmu = badge_spec("uk-Cyrl-x-kmu55", "zh-Hans");
        assert_eq!(uk_ce.label, "乌");
        assert_eq!(uk_kmu.label, "乌");
        assert_eq!(uk_ce.tone, BadgeTone::Blue);
        assert_eq!(uk_kmu.tone, BadgeTone::Amber);

        let sr_latn = badge_spec("sr-Latn", "en-GB");
        let sr_cyrl = badge_spec("sr-Cyrl", "en-GB");
        assert_eq!(sr_latn.label, "SR");
        assert_eq!(sr_cyrl.label, "SR");
        assert_eq!(sr_latn.tone, BadgeTone::Neutral);
        assert_eq!(sr_cyrl.tone, BadgeTone::Blue);

        let ext_zh = badge_spec(EXTENDED_CHARACTERS_ID, "zh-Hans");
        let ext_en = badge_spec(EXTENDED_CHARACTERS_ID, "de-DE");
        assert_eq!(ext_zh.label, "综");
        assert_eq!(badge_spec("sk", "zh-Hans").label, "斯");
        assert_eq!(badge_spec("sl", "zh-Hans").label, "文");
        assert_eq!(ext_en.label, "EX");
        assert_eq!(ext_zh.tone, BadgeTone::Purple);

        // Traditional Chinese uses Taiwan terminology + Microsoft JhengHei UI
        let uk_tw = badge_spec("uk-Cyrl", "zh-Hant");
        let it_tw = badge_spec("it", "zh-TW");
        let ro_hk = badge_spec("ro", "zh-HK");
        let et_hant = badge_spec("et", "zh-Hant");
        let ext_hant = badge_spec(EXTENDED_CHARACTERS_ID, "zh-Hant");
        assert_eq!(uk_tw.label, "烏");
        assert_eq!(it_tw.label, "意");
        assert_eq!(ro_hk.label, "羅");
        assert_eq!(et_hant.label, "愛");
        assert_eq!(ext_hant.label, "綜");
        assert_eq!(uk_tw.script, BadgeScript::TraditionalChinese);
        assert_eq!(uk_tw.script.gdi_face_nul(), "Microsoft JhengHei UI\0");
    }
}
