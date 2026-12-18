// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use plurikeys_core::QuotePreviewStyle;
use windows::Win32::{
    Foundation::{HMODULE, HWND},
    Graphics::{
        Direct2D::{
            Common::{
                D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
            },
            D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
            D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
            D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
            D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
            D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
            D2D1CreateFactory, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
        },
        Direct3D::D3D_DRIVER_TYPE_WARP,
        Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
        },
        DirectComposition::{
            DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
            IDCompositionVisual,
        },
        DirectWrite::{
            DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS,
            DWRITE_UNICODE_RANGE,
            DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory1, IDWriteFactory2,
            IDWriteFactory3, IDWriteFactory5, IDWriteFontCollection, IDWriteFontCollection1,
            IDWriteFontFallback, IDWriteFontFallbackBuilder, IDWriteFontSetBuilder1,
            IDWriteTextFormat, IDWriteTextFormat1,
        },
        Dxgi::{
            Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
            DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
            DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice,
            IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
        },
    },
};
use windows_core::{HSTRING, Interface, PCWSTR};
use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    pub fn width(&self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeightKind {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

impl FontWeightKind {
    pub fn to_dwrite(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Self::Regular => DWRITE_FONT_WEIGHT_NORMAL,
            Self::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Self::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Self::Bold => DWRITE_FONT_WEIGHT_BOLD,
        }
    }
}

const BUNDLED_FONT_FILES: &[&str] = &[
    "FiraGO-Regular.ttf",
    "FiraGO-SemiBold.ttf",
    "FiraGO-Bold.ttf",
    "IBMPlexSansTC-Regular.otf",
    "IBMPlexSansTC-SemiBold.otf",
    "IBMPlexSansTC-Bold.otf",
    "FrexSansGB-Regular.otf",
    "FrexSansGB-SemiBold.otf",
    "FrexSansGB-Bold.otf",
    "IBMPlexSansJP-Regular.otf",
    "IBMPlexSansJP-SemiBold.otf",
    "IBMPlexSansJP-Bold.otf",
    "NotoSans-Supplement.ttf",
    "NotoSansMath-Regular.ttf",
    "NotoSansSymbols-Regular.ttf",
    "NotoSansSymbols2-Regular.ttf",
];

struct BundledNotoFonts {
    collection: IDWriteFontCollection,
    fallback: IDWriteFontFallback,
    cjk_family: &'static str,
}

fn preferred_cjk_family(locale: &str) -> &'static str {
    let low = locale.replace('_', "-").to_ascii_lowercase();
    if low.starts_with("ja") {
        "IBM Plex Sans JP"
    } else {
        "IBM Plex Sans TC"
    }
}

fn is_default_ui_family(family: &str) -> bool {
    let f = family.trim();
    f.is_empty()
        || f.eq_ignore_ascii_case("Segoe UI")
        || f.eq_ignore_ascii_case("Noto Sans")
        || f.eq_ignore_ascii_case("FiraGO")
        || f.eq_ignore_ascii_case("Fira Sans")
        || f.eq_ignore_ascii_case("PluriKeys Sans")
}

fn normalize_bundled_weight(weight: FontWeightKind) -> DWRITE_FONT_WEIGHT {
    match weight {
        FontWeightKind::Bold => DWRITE_FONT_WEIGHT_BOLD,
        FontWeightKind::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        FontWeightKind::Regular | FontWeightKind::Medium => DWRITE_FONT_WEIGHT_NORMAL,
    }
}

fn find_fonts_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("fonts"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("fonts"));
        }
    }
    if let Ok(key) = windows_registry::LOCAL_MACHINE.open(r"Software\PluriKeys")
        && let Ok(dir) = key.get_string("InstallDir")
    {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed).join("fonts"));
        }
    }
    if let Some(pw64) = std::env::var_os("ProgramW6432") {
        candidates.push(PathBuf::from(pw64).join("PluriKeys").join("fonts"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("PluriKeys").join("fonts"));
    }
    candidates
        .into_iter()
        .find(|p| p.join("FiraGO-Regular.ttf").is_file() || p.join("IBMPlexSansTC-Regular.otf").is_file())
}

fn build_noto_fallback(
    dwrite: &IDWriteFactory1,
    collection: &IDWriteFontCollection,
    cjk_family: &'static str,
) -> Result<IDWriteFontFallback> {
    let factory2: IDWriteFactory2 = dwrite.cast()?;
    let family_names = if cjk_family == "IBM Plex Sans JP" {
        [
            HSTRING::from("FiraGO"),
            HSTRING::from("IBM Plex Sans JP"),
            HSTRING::from("IBM Plex Sans TC"),
            HSTRING::from("Frex Sans GB"),
            HSTRING::from("Noto Sans Supplement"),
            HSTRING::from("Noto Sans Math"),
            HSTRING::from("Noto Sans Symbols"),
            HSTRING::from("Noto Sans Symbols 2"),
        ]
    } else {
        [
            HSTRING::from("FiraGO"),
            HSTRING::from("IBM Plex Sans TC"),
            HSTRING::from("Frex Sans GB"),
            HSTRING::from("IBM Plex Sans JP"),
            HSTRING::from("Noto Sans Supplement"),
            HSTRING::from("Noto Sans Math"),
            HSTRING::from("Noto Sans Symbols"),
            HSTRING::from("Noto Sans Symbols 2"),
        ]
    };
    let family_ptrs: Vec<*const u16> = family_names.iter().map(|s| s.as_ptr()).collect();
    let ranges = [DWRITE_UNICODE_RANGE {
        first: 0x0000,
        last: 0x10_FFFF,
    }];
    let fb_builder: IDWriteFontFallbackBuilder = unsafe { factory2.CreateFontFallbackBuilder()? };
    unsafe {
        fb_builder.AddMapping(
            &ranges,
            &family_ptrs,
            collection,
            PCWSTR::null(),
            PCWSTR::null(),
            1.0,
        )?;
        if let Ok(sys_fb) = factory2.GetSystemFontFallback() {
            let _ = fb_builder.AddMappings(&sys_fb);
        }
        Ok(fb_builder.CreateFontFallback()?)
    }
}

fn load_bundled_noto_fonts(dwrite: &IDWriteFactory1, locale: &str) -> Option<BundledNotoFonts> {
    let fonts_dir: PathBuf = find_fonts_dir()?;
    let build = |dir: &Path| -> Result<BundledNotoFonts> {
        let factory5: IDWriteFactory5 = dwrite.cast()?;
        let factory3: IDWriteFactory3 = dwrite.cast()?;
        let builder: IDWriteFontSetBuilder1 = unsafe { factory5.CreateFontSetBuilder()? };
        let mut added = 0usize;
        for name in BUNDLED_FONT_FILES {
            let path = dir.join(name);
            if !path.is_file() {
                continue;
            }
            let hpath = HSTRING::from(path.as_os_str());
            if let Ok(font_file) = unsafe { dwrite.CreateFontFileReference(&hpath, None) }
                && unsafe { builder.AddFontFile(&font_file) }.is_ok()
            {
                added += 1;
            }
        }
        if added == 0 {
            anyhow::bail!("No bundled Noto font files found");
        }
        let font_set = unsafe { builder.CreateFontSet()? };
        let collection1: IDWriteFontCollection1 =
            unsafe { factory3.CreateFontCollectionFromFontSet(&font_set)? };
        let collection: IDWriteFontCollection = collection1.cast()?;
        let cjk_family = preferred_cjk_family(locale);
        let fallback = build_noto_fallback(dwrite, &collection, cjk_family)?;
        Ok(BundledNotoFonts {
            collection,
            fallback,
            cjk_family,
        })
    };
    build(&fonts_dir).ok()
}

pub struct D2dCanvas {
    _d2d_factory: ID2D1Factory1,
    _d3d_device: ID3D11Device,
    _dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    pub dwrite: IDWriteFactory1,
    pub dc: ID2D1DeviceContext,
    pub swapchain: IDXGISwapChain1,
    bundled_fonts: Option<BundledNotoFonts>,
    formats: HashMap<(String, u32, FontWeightKind, bool), IDWriteTextFormat>,
    brushes: HashMap<[u32; 4], ID2D1SolidColorBrush>,
    locale: HSTRING,
    cur_px_w: u32,
    cur_px_h: u32,
    cur_dpi: f32,
}

impl D2dCanvas {
    pub fn new(hwnd: HWND, dpi: f32) -> Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory1 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let mut device_opt: Option<ID3D11Device> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device_opt),
                None,
                None,
            )?;
            let d3d_device = device_opt.context("D3D11CreateDevice returned None")?;

            let dxgi_device: IDXGIDevice = d3d_device.cast()?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let dxgi_factory: IDXGIFactory2 = dxgi_device.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: 64,
                Height: 64,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swapchain =
                dxgi_factory.CreateSwapChainForComposition(&d3d_device, &desc, None)?;
            dc.SetDpi(dpi, dpi);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            Self::bind_swapchain_surface(&swapchain, &dc, dpi)?;

            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dcomp_target: IDCompositionTarget =
                dcomp_device.CreateTargetForHwnd(hwnd, true)?;
            let visual: IDCompositionVisual = dcomp_device.CreateVisual()?;
            visual.SetContent(&swapchain)?;
            dcomp_target.SetRoot(&visual)?;
            dcomp_device.Commit()?;

            let bundled_fonts = load_bundled_noto_fonts(&dwrite, "en-US");
            Ok(Self {
                _d2d_factory: d2d_factory,
                _d3d_device: d3d_device,
                _dcomp_device: dcomp_device,
                _dcomp_target: dcomp_target,
                dwrite,
                dc,
                swapchain,
                bundled_fonts,
                formats: HashMap::new(),
                brushes: HashMap::new(),
                locale: HSTRING::from("en-US"),
                cur_px_w: 64,
                cur_px_h: 64,
                cur_dpi: dpi.max(96.0),
            })
        }
    }

    fn bind_swapchain_surface(
        swapchain: &IDXGISwapChain1,
        dc: &ID2D1DeviceContext,
        dpi: f32,
    ) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: dpi,
                dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            dc.SetTarget(&bitmap);
        }
        Ok(())
    }

    #[inline]
    fn snap_px(&self, dip: f32) -> f32 {
        let scale = (self.cur_dpi / 96.0).max(1.0);
        (dip * scale).round() / scale
    }

    pub fn set_locale(&mut self, locale: &str) {
        let loc = if locale.trim().is_empty() {
            "en-US"
        } else {
            locale.trim()
        };
        let next = HSTRING::from(loc);
        if next != self.locale {
            self.locale = next;
            let next_cjk = preferred_cjk_family(loc);
            if let Some(ref mut bundled) = self.bundled_fonts
                && bundled.cjk_family != next_cjk
                && let Ok(fb) = build_noto_fallback(&self.dwrite, &bundled.collection, next_cjk)
            {
                bundled.cjk_family = next_cjk;
                bundled.fallback = fb;
            }
            self.formats.clear();
        }
    }

    pub fn begin_frame(&mut self, px_w: u32, px_h: u32, dpi: f32, clear: D2D1_COLOR_F) -> Result<()> {
        let w = px_w.max(16);
        let h = px_h.max(16);
        unsafe {
            if w != self.cur_px_w || h != self.cur_px_h {
                self.brushes.clear();
                self.dc.SetTarget(None);
                self.swapchain.ResizeBuffers(
                    0,
                    w,
                    h,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                self.cur_px_w = w;
                self.cur_px_h = h;
                Self::bind_swapchain_surface(&self.swapchain, &self.dc, dpi)?;
            }
            self.cur_dpi = dpi.max(96.0);
            self.dc.SetDpi(dpi, dpi);
            self.dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&clear));
        }
        Ok(())
    }

    pub fn end_frame(&mut self) -> Result<()> {
        unsafe {
            self.dc.EndDraw(None, None)?;
            self.swapchain
                .Present(1, DXGI_PRESENT(0))
                .ok()
                .context("Present failed")?;
        }
        Ok(())
    }

    pub fn brush(&mut self, color: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
        let key = [
            color.r.to_bits(),
            color.g.to_bits(),
            color.b.to_bits(),
            color.a.to_bits(),
        ];
        if let Some(b) = self.brushes.get(&key) {
            return Ok(b.clone());
        }
        let b = unsafe { self.dc.CreateSolidColorBrush(&color, None)? };
        self.brushes.insert(key, b.clone());
        Ok(b)
    }

    pub fn format(
        &mut self,
        family: &str,
        size: f32,
        weight: FontWeightKind,
        wrap: bool,
    ) -> Result<IDWriteTextFormat> {
        let key = (family.to_string(), size.to_bits(), weight, wrap);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let loc_ptr = PCWSTR(self.locale.as_ptr());
        let fmt = unsafe {
            let f = if let Some(ref bundled) = self.bundled_fonts {
                let use_bundled_primary = is_default_ui_family(family);
                let hfam = HSTRING::from(if use_bundled_primary { "FiraGO" } else { family });
                let f = self.dwrite.CreateTextFormat(
                    &hfam,
                    if use_bundled_primary {
                        Some(&bundled.collection)
                    } else {
                        None
                    },
                    if use_bundled_primary {
                        normalize_bundled_weight(weight)
                    } else {
                        weight.to_dwrite()
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    loc_ptr,
                )?;
                if let Ok(f1) = f.cast::<IDWriteTextFormat1>() {
                    let _ = f1.SetFontFallback(&bundled.fallback);
                }
                f
            } else {
                let hfam = HSTRING::from(family);
                self.dwrite.CreateTextFormat(
                    &hfam,
                    None,
                    weight.to_dwrite(),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    loc_ptr,
                )?
            };
            if !wrap {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            f
        };
        self.formats.insert(key, fmt.clone());
        Ok(fmt)
    }

    pub fn measure_line(
        &mut self,
        text: &str,
        family: &str,
        size: f32,
        weight: FontWeightKind,
    ) -> Result<(f32, f32)> {
        if text.is_empty() {
            return Ok((0.0, size * 1.3));
        }
        let fmt = self.format(family, size, weight, false)?;
        let htext = HSTRING::from(text);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            self.dwrite
                .CreateTextLayout(&htext, &fmt, f32::MAX, f32::MAX)?
                .GetMetrics(&mut m)?;
        }
        Ok((m.widthIncludingTrailingWhitespace.ceil(), m.height.ceil()))
    }

    pub fn measure_wrapped(
        &mut self,
        text: &str,
        family: &str,
        size: f32,
        weight: FontWeightKind,
        max_width: f32,
    ) -> Result<f32> {
        if text.is_empty() {
            return Ok(0.0);
        }
        let fmt = self.format(family, size, weight, true)?;
        let htext = HSTRING::from(text);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            self.dwrite
                .CreateTextLayout(&htext, &fmt, max_width.max(20.0), f32::MAX)?
                .GetMetrics(&mut m)?;
        }
        Ok(m.height.ceil())
    }

    pub fn fit_ellipsis(
        &mut self,
        text: &str,
        family: &str,
        size: f32,
        weight: FontWeightKind,
        max_width: f32,
    ) -> Result<String> {
        if text.is_empty() || max_width <= 6.0 {
            return Ok(String::new());
        }
        let (w, _) = self.measure_line(text, family, size, weight)?;
        if w <= max_width {
            return Ok(text.to_string());
        }
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        let mut best = String::from("…");
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let cand: String = chars[..mid].iter().collect::<String>() + "…";
            let (cw, _) = self.measure_line(&cand, family, size, weight)?;
            if cw <= max_width {
                best = cand;
                lo = mid + 1;
            } else {
                if mid == 0 {
                    break;
                }
                hi = mid - 1;
            }
        }
        Ok(best)
    }

    pub fn fill_rect(&mut self, rect: RectF, color: D2D1_COLOR_F, radius: f32) -> Result<()> {
        let brush = self.brush(color)?;
        let r = rect.to_d2d();
        unsafe {
            if radius > 0.0 {
                self.dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &brush,
                );
            } else {
                self.dc.FillRectangle(&r, &brush);
            }
        }
        Ok(())
    }

    pub fn stroke_rect(
        &mut self,
        rect: RectF,
        color: D2D1_COLOR_F,
        radius: f32,
        stroke_width: f32,
    ) -> Result<()> {
        let brush = self.brush(color)?;
        let r = rect.to_d2d();
        unsafe {
            if radius > 0.0 {
                self.dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &brush,
                    stroke_width,
                    None,
                );
            } else {
                self.dc.DrawRectangle(&r, &brush, stroke_width, None);
            }
        }
        Ok(())
    }

    pub fn card(
        &mut self,
        rect: RectF,
        fill: D2D1_COLOR_F,
        border: D2D1_COLOR_F,
        radius: f32,
    ) -> Result<()> {
        self.fill_rect(rect, fill, radius)?;
        self.stroke_rect(rect, border, radius, 1.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_line_text(
        &mut self,
        text: &str,
        rect: RectF,
        family: &str,
        size: f32,
        weight: FontWeightKind,
        color: D2D1_COLOR_F,
        ellipsis: bool,
        center_v: bool,
    ) -> Result<()> {
        if text.is_empty() || rect.width() <= 2.0 {
            return Ok(());
        }
        let s = if ellipsis {
            self.fit_ellipsis(text, family, size, weight, rect.width())?
        } else {
            text.to_string()
        };
        if s.is_empty() {
            return Ok(());
        }
        let (_, th) = self.measure_line(&s, family, size, weight)?;
        let top = if center_v {
            rect.top + ((rect.height() - th) * 0.5).max(0.0)
        } else {
            rect.top
        };
        let fmt = self.format(family, size, weight, false)?;
        let brush = self.brush(color)?;
        let hs = HSTRING::from(s.as_str());
        let left_snapped = self.snap_px(rect.left);
        let top_snapped = self.snap_px(top);
        let d2d_rc = D2D_RECT_F {
            left: left_snapped,
            top: top_snapped,
            right: rect.right.max(left_snapped + 2.0),
            bottom: rect.bottom.max(top_snapped + th),
        };
        unsafe {
            self.dc.DrawText(
                &hs,
                &fmt,
                &d2d_rc,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    pub fn draw_centered_text(
        &mut self,
        text: &str,
        rect: RectF,
        family: &str,
        size: f32,
        weight: FontWeightKind,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let fitted = self.fit_ellipsis(text, family, size, weight, rect.width())?;
        let (tw, th) = self.measure_line(&fitted, family, size, weight)?;
        let left = self.snap_px(rect.left + ((rect.width() - tw) * 0.5).max(0.0));
        let top = self.snap_px(rect.top + ((rect.height() - th) * 0.5).max(0.0));
        self.draw_line_text(
            &fitted,
            RectF::xywh(left, top, tw + 4.0, th + 4.0),
            family,
            size,
            weight,
            color,
            false,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_wrapped_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        max_width: f32,
        family: &str,
        size: f32,
        weight: FontWeightKind,
        color: D2D1_COLOR_F,
    ) -> Result<f32> {
        if text.is_empty() {
            return Ok(0.0);
        }
        let h = self.measure_wrapped(text, family, size, weight, max_width)?;
        let fmt = self.format(family, size, weight, true)?;
        let brush = self.brush(color)?;
        let hs = HSTRING::from(text);
        let sx = self.snap_px(x);
        let sy = self.snap_px(y);
        let rc = D2D_RECT_F {
            left: sx,
            top: sy,
            right: sx + max_width.max(20.0),
            bottom: sy + h + 4.0,
        };
        unsafe {
            self.dc.DrawText(
                &hs,
                &fmt,
                &rc,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(h)
    }

    /// Draws a wrapped paragraph with explicit editorial line spacing (`line_height_mult * size`)
    /// using `IDWriteTextLayout::SetLineSpacing` so long-form reading text is never cramped.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_spaced_wrapped_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        max_width: f32,
        family: &str,
        size: f32,
        line_height_mult: f32,
        weight: FontWeightKind,
        color: D2D1_COLOR_F,
    ) -> Result<f32> {
        if text.is_empty() {
            return Ok(0.0);
        }
        let fmt = self.format(family, size, weight, true)?;
        let brush = self.brush(color)?;
        let hs = HSTRING::from(text);
        let line_h = (size * line_height_mult).round().max(size + 2.0);
        let baseline = (line_h * 0.78).round();
        let sx = self.snap_px(x);
        let sy = self.snap_px(y);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&hs, &fmt, max_width.max(20.0), f32::MAX)?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line_h, baseline)?;
            layout.GetMetrics(&mut m)?;
            self.dc.DrawTextLayout(
                Vector2 { X: sx, Y: sy },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(m.height.ceil())
    }

    /// Renders the Belarusian ruble silhouette (`Br (...)`) inside the Input Guide.
    /// Single curly quotation marks render natively via bundled `FiraGO`.
    pub fn draw_guide_preview_glyph(
        &mut self,
        glyph: &str,
        preview_style: QuotePreviewStyle,
        rect: RectF,
        size: f32,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        match preview_style {
            QuotePreviewStyle::BelarusianRuble if glyph == "Br" => {
                let (w_pre, _) =
                    self.measure_line("Br (", "Segoe UI", size, FontWeightKind::SemiBold)?;
                self.draw_line_text(
                    "Br (",
                    rect,
                    "Segoe UI",
                    size,
                    FontWeightKind::SemiBold,
                    color,
                    false,
                    true,
                )?;
                let cap_h = (size * 0.72).round().max(8.0);
                let mark_w = (cap_h * 0.92).ceil();
                let mark_left = rect.left + w_pre + 0.5;
                let mark_top = rect.top + ((rect.height() - cap_h) * 0.5).max(1.0);
                let brush = self.brush(color)?;
                Self::draw_ruble_scanlines(
                    &self.dc,
                    &brush,
                    D2D_RECT_F {
                        left: mark_left,
                        top: mark_top,
                        right: mark_left + mark_w,
                        bottom: mark_top + cap_h,
                    },
                );
                self.draw_line_text(
                    ")",
                    RectF::new(mark_left + mark_w + 0.5, rect.top, rect.right, rect.bottom),
                    "Segoe UI",
                    size,
                    FontWeightKind::SemiBold,
                    color,
                    false,
                    true,
                )
            }
            _ => self.draw_line_text(
                glyph,
                rect,
                "Segoe UI",
                size,
                FontWeightKind::SemiBold,
                color,
                true,
                true,
            ),
        }
    }

    fn draw_ruble_scanlines(
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        dest: D2D_RECT_F,
    ) {
        let pt = |x: f32, y_cg: f32| (x, 10.0 - y_cg);
        type EdgeSeg = ((f32, f32), (f32, f32));
        let add_cubic = |edges: &mut Vec<EdgeSeg>,
                         p0: (f32, f32),
                         c1: (f32, f32),
                         c2: (f32, f32),
                         p3: (f32, f32)| {
            let mut prev = p0;
            for step in 1..=20 {
                let t = step as f32 / 20.0;
                let mt = 1.0 - t;
                let x = mt * mt * mt * p0.0
                    + 3.0 * mt * mt * t * c1.0
                    + 3.0 * mt * t * t * c2.0
                    + t * t * t * p3.0;
                let y = mt * mt * mt * p0.1
                    + 3.0 * mt * mt * t * c1.1
                    + 3.0 * mt * t * t * c2.1
                    + t * t * t * p3.1;
                edges.push((prev, (x, y)));
                prev = (x, y);
            }
        };

        let mut edges = Vec::with_capacity(96);
        let (o0, o1, o2, o3, o4, o5, o6, o7, o8) = (
            pt(2.3, 1.0),
            pt(2.3, 9.0),
            pt(8.2, 9.0),
            pt(8.2, 8.2),
            pt(3.45, 8.2),
            pt(3.45, 5.7),
            pt(5.7, 5.7),
            pt(8.8, 3.37),
            pt(5.7, 1.0),
        );
        edges.extend([(o0, o1), (o1, o2), (o2, o3), (o3, o4), (o4, o5), (o5, o6)]);
        add_cubic(&mut edges, o6, pt(7.85, 5.7), pt(8.8, 4.85), o7);
        add_cubic(&mut edges, o7, pt(8.8, 1.91), pt(7.72, 1.0), o8);
        edges.push((o8, o0));

        let (i0, i1, i2, i3, i4) = (
            pt(3.45, 4.88),
            pt(5.65, 4.88),
            pt(7.65, 3.37),
            pt(5.65, 1.84),
            pt(3.45, 1.84),
        );
        edges.push((i0, i1));
        add_cubic(&mut edges, i1, pt(6.9, 4.88), pt(7.65, 4.35), i2);
        add_cubic(&mut edges, i2, pt(7.65, 2.38), pt(6.9, 1.84), i3);
        edges.extend([(i3, i4), (i4, i0)]);

        let w = (dest.right - dest.left).max(1.0);
        let h = (dest.bottom - dest.top).max(1.0);
        let rows = ((h * 4.0).ceil() as usize).clamp(24, 128);
        let row_h = h / rows as f32;
        let half_stroke = 0.14 * (w / 10.0);
        let mut xs = Vec::with_capacity(8);

        for r in 0..rows {
            let yn = ((r as f32 + 0.5) / rows as f32) * 10.0;
            xs.clear();
            for &(a, b) in &edges {
                if (a.1 <= yn && b.1 > yn) || (b.1 <= yn && a.1 > yn) {
                    let t = (yn - a.1) / (b.1 - a.1);
                    xs.push(a.0 + t * (b.0 - a.0));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let top = dest.top + (r as f32) * row_h;
            let bottom = (top + row_h + 0.35).min(dest.bottom);
            let mut idx = 0;
            while idx + 1 < xs.len() {
                let x0 = dest.left + (xs[idx] / 10.0) * w - half_stroke;
                let x1 = dest.left + (xs[idx + 1] / 10.0) * w + half_stroke;
                if x1 > x0 {
                    unsafe {
                        dc.FillRectangle(
                            &D2D_RECT_F {
                                left: x0.max(dest.left),
                                top,
                                right: x1.min(dest.right),
                                bottom,
                            },
                            brush,
                        );
                    }
                }
                idx += 2;
            }
            if (6.03 - 0.14..=6.83 + 0.14).contains(&yn) {
                unsafe {
                    dc.FillRectangle(
                        &D2D_RECT_F {
                            left: (dest.left + (1.35 / 10.0) * w - half_stroke).max(dest.left),
                            top,
                            right: (dest.left + (6.40 / 10.0) * w + half_stroke).min(dest.right),
                            bottom,
                        },
                        brush,
                    );
                }
            }
        }
    }
}
