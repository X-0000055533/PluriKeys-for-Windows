// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Visual-only glyph rendering for the Belarusian ruble currency emblem (`Br (...)`),
//! keeping committed Unicode pure (`"Br"`). Single curly quotation marks render natively
//! via bundled `FiraGO` DirectWrite glyphs without offscreen bitmap cropping.

use anyhow::Result;
use plurikeys_core::QuotePreviewStyle;
use windows::Win32::Graphics::{
    Direct2D::{
        Common::D2D_RECT_F,
        D2D1_DRAW_TEXT_OPTIONS_NONE, ID2D1RenderTarget, ID2D1SolidColorBrush,
    },
    DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
};
use windows_core::HSTRING;

use super::{TextEngine, TextStyle};

const RUBLE_ASPECT: f32 = 0.92;
const RUBLE_CAP_RATIO: f32 = 0.72;

#[derive(Clone, Copy)]
struct Pt {
    x: f32,
    y: f32,
}

type RublePolygonData = (Vec<(Pt, Pt)>, (f32, f32, f32, f32));

fn build_belarusian_ruble_polygons() -> RublePolygonData {
    let pt = |x: f32, y_cg: f32| Pt { x, y: 10.0 - y_cg };

    let add_cubic = |edges: &mut Vec<(Pt, Pt)>, p0: Pt, c1: Pt, c2: Pt, p3: Pt| {
        const STEPS: usize = 20;
        let mut prev = p0;
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let mt = 1.0 - t;
            let x = mt * mt * mt * p0.x
                + 3.0 * mt * mt * t * c1.x
                + 3.0 * mt * t * t * c2.x
                + t * t * t * p3.x;
            let y = mt * mt * mt * p0.y
                + 3.0 * mt * mt * t * c1.y
                + 3.0 * mt * t * t * c2.y
                + t * t * t * p3.y;
            let cur = Pt { x, y };
            edges.push((prev, cur));
            prev = cur;
        }
    };

    let mut edges: Vec<(Pt, Pt)> = Vec::with_capacity(96);

    let o0 = pt(2.3, 1.0);
    let o1 = pt(2.3, 9.0);
    let o2 = pt(8.2, 9.0);
    let o3 = pt(8.2, 8.2);
    let o4 = pt(3.45, 8.2);
    let o5 = pt(3.45, 5.7);
    let o6 = pt(5.7, 5.7);
    let o7 = pt(8.8, 3.37);
    let o8 = pt(5.7, 1.0);
    edges.push((o0, o1));
    edges.push((o1, o2));
    edges.push((o2, o3));
    edges.push((o3, o4));
    edges.push((o4, o5));
    edges.push((o5, o6));
    add_cubic(&mut edges, o6, pt(7.85, 5.7), pt(8.8, 4.85), o7);
    add_cubic(&mut edges, o7, pt(8.8, 1.91), pt(7.72, 1.0), o8);
    edges.push((o8, o0));

    let i0 = pt(3.45, 4.88);
    let i1 = pt(5.65, 4.88);
    let i2 = pt(7.65, 3.37);
    let i3 = pt(5.65, 1.84);
    let i4 = pt(3.45, 1.84);
    edges.push((i0, i1));
    add_cubic(&mut edges, i1, pt(6.9, 4.88), pt(7.65, 4.35), i2);
    add_cubic(&mut edges, i2, pt(7.65, 2.38), pt(6.9, 1.84), i3);
    edges.push((i3, i4));
    edges.push((i4, i0));

    let bar = (1.35, 10.0 - 3.97, 1.35 + 5.05, 10.0 - 3.17);
    (edges, bar)
}

pub(crate) fn draw_belarusian_ruble_emblem(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    dest: D2D_RECT_F,
) {
    let w = (dest.right - dest.left).max(1.0);
    let h = (dest.bottom - dest.top).max(1.0);
    let (edges, (bar_l, bar_t, bar_r, bar_b)) = build_belarusian_ruble_polygons();

    let rows = ((h * 4.0).ceil() as usize).clamp(24, 160);
    let row_h = h / rows as f32;
    let half_stroke_x = 0.14 * (w / 10.0);
    let mut xs: Vec<f32> = Vec::with_capacity(8);

    for r in 0..rows {
        let y_norm = ((r as f32 + 0.5) / rows as f32) * 10.0;
        xs.clear();
        for &(a, b) in &edges {
            if (a.y <= y_norm && b.y > y_norm) || (b.y <= y_norm && a.y > y_norm) {
                let t = (y_norm - a.y) / (b.y - a.y);
                xs.push(a.x + t * (b.x - a.x));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let top = dest.top + (r as f32) * row_h;
        let bottom = (top + row_h + 0.35).min(dest.bottom);

        let mut idx = 0;
        while idx + 1 < xs.len() {
            let x0 = dest.left + (xs[idx] / 10.0) * w - half_stroke_x;
            let x1 = dest.left + (xs[idx + 1] / 10.0) * w + half_stroke_x;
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

        if y_norm >= bar_t - 0.14 && y_norm <= bar_b + 0.14 {
            let bx0 = dest.left + (bar_l / 10.0) * w - half_stroke_x;
            let bx1 = dest.left + (bar_r / 10.0) * w + half_stroke_x;
            unsafe {
                dc.FillRectangle(
                    &D2D_RECT_F {
                        left: bx0.max(dest.left),
                        top,
                        right: bx1.min(dest.right),
                        bottom,
                    },
                    brush,
                );
            }
        }
    }
}

pub(crate) fn measure_preview_glyph(
    engine: &mut TextEngine,
    glyph: &str,
    preview_style: QuotePreviewStyle,
    style: &TextStyle,
    glyph_locale: Option<&str>,
) -> Result<(f32, f32)> {
    match preview_style {
        QuotePreviewStyle::BelarusianRuble if glyph == "Br" => {
            let (w_pre, h_pre) = engine.measure_text("Br (", style)?;
            let (w_post, _) = engine.measure_text(")", style)?;
            let cap_h = (style.font_size * RUBLE_CAP_RATIO).round().max(8.0);
            let mark_w = (cap_h * RUBLE_ASPECT).ceil();
            Ok(((w_pre + mark_w + w_post + 1.0).ceil(), h_pre))
        }
        _ => engine.measure_text_in_locale(glyph, style, glyph_locale),
    }
}

pub(crate) fn draw_preview_glyph(
    dc: &ID2D1RenderTarget,
    engine: &mut TextEngine,
    brush: &ID2D1SolidColorBrush,
    glyph: &str,
    preview_style: QuotePreviewStyle,
    style: &TextStyle,
    content: &D2D_RECT_F,
) -> Result<bool> {
    match preview_style {
        QuotePreviewStyle::BelarusianRuble if glyph == "Br" => {
            let format = engine.format(style)?;
            let (w_pre, h_text) = engine.measure_text("Br (", style)?;
            let cap_h = (style.font_size * RUBLE_CAP_RATIO).round().max(8.0);
            let mark_w = (cap_h * RUBLE_ASPECT).ceil();

            let h_pre = HSTRING::from("Br (");
            let h_post = HSTRING::from(")");
            unsafe {
                brush.SetColor(&style.color);
                dc.DrawText(
                    &h_pre,
                    &format,
                    content,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let cell_h = (content.bottom - content.top).max(h_text);
            let mark_top = content.top + ((cell_h - cap_h) * 0.5).max(1.0);
            let mark_left = content.left + w_pre + 0.5;
            draw_belarusian_ruble_emblem(
                dc,
                brush,
                D2D_RECT_F {
                    left: mark_left,
                    top: mark_top,
                    right: mark_left + mark_w,
                    bottom: mark_top + cap_h,
                },
            );

            let post_rect = D2D_RECT_F {
                left: mark_left + mark_w + 0.5,
                top: content.top,
                right: content.right,
                bottom: content.bottom,
            };
            unsafe {
                dc.DrawText(
                    &h_post,
                    &format,
                    &post_rect,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}
