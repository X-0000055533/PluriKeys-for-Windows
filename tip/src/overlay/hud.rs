// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Floating Light/Dark adaptive language/mode switch HUD toast with auto-hide timer.
//!
//! Matches 1:1 HUD geometry (`24 DIP` Medium text, `22×14 DIP` padding,
//! `180×60 DIP` minimum size), respects configured `font_family`, and anchors
//! to the bottom-right of the active focused window's monitor at that monitor's
//! effective DPI.

use anyhow::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_MEDIUM;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};

use super::host_style::{OverlayPalette, OverlayTheme};
use super::{
    PopupSurface, TextEngine, TextStyle, dpi_for_point, monitor_work_area,
    monitor_work_area_for_window,
};

const HUD_AUTO_HIDE_MS: u32 = 950;
const HUD_FONT_SIZE: f32 = 24.0;
const HUD_PAD_X: f32 = 22.0;
const HUD_PAD_Y: f32 = 14.0;
const HUD_MIN_WIDTH: f32 = 180.0;
const HUD_MIN_HEIGHT: f32 = 60.0;

pub(crate) struct HudToast {
    surface: PopupSurface,
    text: TextEngine,
}

impl HudToast {
    pub(crate) fn new(locale: &str) -> Result<Self> {
        Ok(Self {
            surface: PopupSurface::new()?,
            text: TextEngine::new(locale)?,
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.surface.hwnd()
    }

    pub(crate) fn is_hwnd_alive(&self) -> bool {
        self.surface.is_alive()
    }

    pub(crate) fn set_locale(&mut self, locale: &str) {
        self.text.set_locale(locale);
    }

    pub(crate) fn hide(&self) {
        self.surface.hide();
    }

    pub(crate) fn show_banner(&mut self, banner: &str, font_family: &str, theme: OverlayTheme) -> Result<()> {
        if banner.trim().is_empty() {
            return Ok(());
        }
        let family = if font_family.trim().is_empty() {
            "Segoe UI"
        } else {
            font_family
        };
        let palette = OverlayPalette::for_theme(theme);
        let style = TextStyle {
            font_family: family.to_string(),
            font_size: HUD_FONT_SIZE,
            weight: DWRITE_FONT_WEIGHT_MEDIUM,
            color: palette.fg,
        };
        let (tw, th) = self.text.measure_text(banner, &style)?;
        let width_dip = (tw + HUD_PAD_X * 2.0).max(HUD_MIN_WIDTH);
        let height_dip = (th + HUD_PAD_Y * 2.0).max(HUD_MIN_HEIGHT);

        // Anchor to the active focused/foreground window's monitor (fallback: cursor monitor).
        let anchor_hwnd = {
            let fg = unsafe { GetForegroundWindow() };
            if !fg.is_invalid() {
                fg
            } else {
                unsafe { GetFocus() }
            }
        };
        let work = monitor_work_area_for_window(anchor_hwnd).unwrap_or_else(|| {
            let mut cursor = POINT::default();
            let _ = unsafe { GetCursorPos(&mut cursor) };
            monitor_work_area(cursor)
        });

        let target_dpi = dpi_for_point(POINT {
            x: (work.left + work.right) / 2,
            y: (work.top + work.bottom) / 2,
        });
        let scale = target_dpi / 96.0;
        let width_px = (width_dip * scale).ceil() as i32;
        let height_px = (height_dip * scale).ceil() as i32;
        let margin = (24.0 * scale).round() as i32;
        let x_px = (work.right - width_px - margin).max(work.left + margin);
        let y_px = (work.bottom - height_px - margin).max(work.top + margin);

        let text = &mut self.text;
        self.surface.draw_and_show_with_dpi(
            x_px,
            y_px,
            width_dip,
            height_dip,
            target_dpi,
            |dc, brush| {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: width_dip - 0.5,
                        bottom: height_dip - 0.5,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                unsafe {
                    brush.SetColor(&palette.hud_bg);
                    dc.FillRoundedRectangle(&rr, brush);
                    brush.SetColor(&palette.hud_border);
                    dc.DrawRoundedRectangle(&rr, brush, 1.0, None);
                }
                let text_x = ((width_dip - tw) * 0.5).max(HUD_PAD_X);
                let text_y = ((height_dip - th) * 0.5).max(HUD_PAD_Y * 0.5);
                text.draw_text(
                    dc,
                    brush,
                    banner,
                    &style,
                    &D2D_RECT_F {
                        left: text_x,
                        top: text_y,
                        right: width_dip - HUD_PAD_X * 0.5,
                        bottom: height_dip - HUD_PAD_Y * 0.5,
                    },
                )
            },
        )?;

        self.surface.arm_auto_hide(HUD_AUTO_HIDE_MS);
        Ok(())
    }
}
