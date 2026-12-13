// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, PopupKind, ScrollbarGeometry, ScrollbarTarget, UiAction};
use crate::theme::SettingsPalette;

use super::{FONT_MONO, FONT_UI};

pub(super) fn push_clip(canvas: &D2dCanvas, rect: RectF) {
    unsafe {
        canvas
            .dc
            .PushAxisAlignedClip(&rect.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
}

pub(super) fn pop_clip(canvas: &D2dCanvas) {
    unsafe {
        canvas.dc.PopAxisAlignedClip();
    }
}

pub(super) fn color_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..c }
}

/// Paints a Windows 11 thin Fluent scrollbar and records its draggable hit geometry.
pub(super) fn paint_scrollbar(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    viewport: RectF,
    content_h: f32,
    scroll_y: f32,
    is_secondary: bool,
) -> Result<()> {
    let view_h = viewport.height();
    if content_h <= view_h + 1.0 || view_h <= 16.0 {
        return Ok(());
    }
    let active = if is_secondary {
        state.hover_secondary_scrollbar
            || state
                .scrollbar_drag
                .is_some_and(|d| d.target == ScrollbarTarget::SecondaryVertical)
    } else {
        state.hover_primary_scrollbar
            || state
                .scrollbar_drag
                .is_some_and(|d| d.target == ScrollbarTarget::PrimaryVertical)
    };
    let bar_w = if active { 6.0 } else { 4.0 };
    let rail_x = viewport.right - bar_w - 2.0;
    let track_top = viewport.top + 3.0;
    let track_h = (view_h - 6.0).max(12.0);
    let thumb_h = ((view_h / content_h) * track_h).clamp(24.0, track_h);
    let max_scroll = (content_h - view_h).max(1.0);
    let thumb_y = track_top + (scroll_y / max_scroll).clamp(0.0, 1.0) * (track_h - thumb_h);

    let track_rc = RectF::xywh(rail_x, track_top, bar_w, track_h);
    let thumb_rc = RectF::xywh(rail_x, thumb_y, bar_w, thumb_h);
    let geom = ScrollbarGeometry {
        track: track_rc,
        thumb: thumb_rc,
        max_scroll,
    };
    if is_secondary {
        state.secondary_scrollbar = Some(geom);
    } else {
        state.primary_scrollbar = Some(geom);
    }

    if active {
        canvas.fill_rect(track_rc, color_alpha(pal.text_tertiary, 0.14), bar_w * 0.5)?;
    }
    let thumb_alpha = if active { 0.72 } else { 0.42 };
    canvas.fill_rect(
        thumb_rc,
        color_alpha(pal.text_secondary, thumb_alpha),
        bar_w * 0.5,
    )
}

/// Paints a Windows 11 thin Fluent horizontal scrollbar and records its draggable hit geometry.
pub(super) fn paint_hscrollbar(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    viewport: RectF,
    content_w: f32,
    scroll_x: f32,
    has_vscroll: bool,
) -> Result<()> {
    let view_w = viewport.width();
    if content_w <= view_w + 1.0 || view_w <= 16.0 {
        return Ok(());
    }
    let active = state.hover_primary_hscrollbar
        || state
            .scrollbar_drag
            .is_some_and(|d| d.target == ScrollbarTarget::PrimaryHorizontal);
    let bar_h = if active { 6.0 } else { 4.0 };
    let rail_y = viewport.bottom - bar_h - 2.0;
    let track_left = viewport.left + 3.0;
    let right_margin = if has_vscroll { 11.0 } else { 3.0 };
    let track_w = (view_w - 3.0 - right_margin).max(12.0);
    let thumb_w = ((view_w / content_w) * track_w).clamp(28.0, track_w);
    let max_scroll = (content_w - view_w).max(1.0);
    let thumb_x = track_left + (scroll_x / max_scroll).clamp(0.0, 1.0) * (track_w - thumb_w);

    let track_rc = RectF::xywh(track_left, rail_y, track_w, bar_h);
    let thumb_rc = RectF::xywh(thumb_x, rail_y, thumb_w, bar_h);
    state.primary_hscrollbar = Some(ScrollbarGeometry {
        track: track_rc,
        thumb: thumb_rc,
        max_scroll,
    });

    if active {
        canvas.fill_rect(track_rc, color_alpha(pal.text_tertiary, 0.14), bar_h * 0.5)?;
    }
    let thumb_alpha = if active { 0.72 } else { 0.42 };
    canvas.fill_rect(
        thumb_rc,
        color_alpha(pal.text_secondary, thumb_alpha),
        bar_h * 0.5,
    )
}

/// Native Windows 11 underline Pivot tab (replaces macOS segmented pills).
pub(super) fn paint_pivot_tab(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    rc: RectF,
    label: &str,
    selected: bool,
    action: UiAction,
) -> Result<()> {
    let (hovered, pressed, focused) = state.register_hit(rc, action, false);
    if pressed {
        canvas.fill_rect(rc, pal.control_pressed_bg, 3.0)?;
    } else if hovered && !selected {
        canvas.fill_rect(rc, pal.nav_hover_bg, 3.0)?;
    }
    if focused {
        canvas.stroke_rect(rc, pal.focus_ring, 3.0, 1.5)?;
    }
    let fg = if selected {
        pal.text_primary
    } else if hovered {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    canvas.draw_centered_text(
        label,
        RectF::new(rc.left + 4.0, rc.top, rc.right - 4.0, rc.bottom - 2.0),
        FONT_UI,
        12.0,
        if selected {
            FontWeightKind::SemiBold
        } else {
            FontWeightKind::Regular
        },
        fg,
    )?;
    if selected {
        canvas.fill_rect(
            RectF::xywh(rc.left + 4.0, rc.bottom - 2.5, (rc.width() - 8.0).max(8.0), 2.5),
            pal.accent,
            1.25,
        )?;
    }
    Ok(())
}

/// Standard Windows 11 Fluent command button (4px radius, press-then-release feedback).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_fluent_button(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    rc: RectF,
    label: &str,
    accent: bool,
    enabled: bool,
    action: UiAction,
) -> Result<()> {
    let (hovered, pressed, focused) = if enabled {
        state.register_hit(rc, action, false)
    } else {
        (false, false, false)
    };
    let fill = if !enabled {
        pal.card_alt_bg
    } else if accent {
        if pressed {
            pal.accent_pressed
        } else if hovered {
            pal.accent_hover
        } else {
            pal.accent
        }
    } else if pressed {
        pal.control_pressed_bg
    } else if hovered {
        pal.control_hover_bg
    } else {
        pal.control_bg
    };
    canvas.fill_rect(rc, fill, 4.0)?;
    if !accent || !enabled {
        canvas.stroke_rect(rc, pal.border, 4.0, 1.0)?;
    }
    if focused {
        canvas.stroke_rect(rc, pal.focus_ring, 4.0, 1.5)?;
    }
    let fg = if !enabled {
        pal.text_tertiary
    } else if accent {
        pal.accent_text_on_fill
    } else {
        pal.text_primary
    };
    canvas.draw_centered_text(
        label,
        rc,
        FONT_UI,
        11.8,
        if accent {
            FontWeightKind::SemiBold
        } else {
            FontWeightKind::Regular
        },
        fg,
    )
}

/// Compact Windows 11 ToggleSwitch (36 × 18px).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_toggle_switch(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    x: f32,
    y: f32,
    is_on: bool,
    enabled: bool,
    action: UiAction,
) -> Result<()> {
    let rc = RectF::xywh(x, y, 36.0, 18.0);
    let (hovered, pressed, focused) = if enabled {
        state.register_hit(rc, action, false)
    } else {
        (false, false, false)
    };
    let track_fill = if !enabled {
        pal.card_alt_bg
    } else if is_on {
        if pressed {
            pal.accent_pressed
        } else if hovered {
            pal.accent_hover
        } else {
            pal.accent
        }
    } else if pressed {
        pal.control_pressed_bg
    } else if hovered {
        pal.control_hover_bg
    } else {
        pal.control_bg
    };
    canvas.fill_rect(rc, track_fill, 9.0)?;
    if !is_on || !enabled {
        canvas.stroke_rect(
            rc,
            if enabled {
                pal.border_strong
            } else {
                pal.border
            },
            9.0,
            1.0,
        )?;
    }
    if focused {
        canvas.stroke_rect(
            RectF::new(rc.left - 2.0, rc.top - 2.0, rc.right + 2.0, rc.bottom + 2.0),
            pal.focus_ring,
            11.0,
            1.5,
        )?;
    }
    let knob_x = if is_on { rc.right - 15.0 } else { rc.left + 3.0 };
    let knob_color = if !enabled {
        pal.text_tertiary
    } else if is_on {
        pal.accent_text_on_fill
    } else {
        pal.text_secondary
    };
    canvas.fill_rect(RectF::xywh(knob_x, rc.top + 3.0, 12.0, 12.0), knob_color, 6.0)
}

/// Native Windows circular RadioButton + inline label.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_radio_button(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    rc: RectF,
    label: &str,
    selected: bool,
    enabled: bool,
    action: UiAction,
) -> Result<()> {
    let (hovered, pressed, focused) = if enabled {
        state.register_hit(rc, action, false)
    } else {
        (false, false, false)
    };
    if focused {
        canvas.stroke_rect(rc, pal.focus_ring, 4.0, 1.5)?;
    }
    let cy = rc.top + (rc.height() - 16.0) * 0.5;
    let outer = RectF::xywh(rc.left + 2.0, cy, 16.0, 16.0);
    if selected {
        let fill = if !enabled {
            color_alpha(pal.accent, 0.45)
        } else if pressed {
            pal.accent_pressed
        } else if hovered {
            pal.accent_hover
        } else {
            pal.accent
        };
        canvas.fill_rect(outer, fill, 8.0)?;
        canvas.fill_rect(
            RectF::xywh(outer.left + 4.5, outer.top + 4.5, 7.0, 7.0),
            pal.accent_text_on_fill,
            3.5,
        )?;
    } else {
        let fill = if pressed {
            pal.control_pressed_bg
        } else if hovered {
            pal.control_hover_bg
        } else {
            pal.control_bg
        };
        canvas.fill_rect(outer, fill, 8.0)?;
        canvas.stroke_rect(outer, pal.border_strong, 8.0, 1.0)?;
    }
    canvas.draw_line_text(
        label,
        RectF::new(outer.right + 7.0, rc.top, rc.right - 2.0, rc.bottom),
        FONT_UI,
        12.0,
        FontWeightKind::Regular,
        if enabled {
            pal.text_primary
        } else {
            pal.text_tertiary
        },
        true,
        true,
    )
}

/// Native Windows ComboBox dropdown button opening a Win32 TrackPopupMenu.
pub(super) fn paint_dropdown_button(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    rc: RectF,
    label: &str,
    kind: PopupKind,
) -> Result<()> {
    let pop_x = rc.left.round() as i32;
    let pop_y = rc.bottom.round() as i32;
    let (hovered, pressed, focused) =
        state.register_hit(rc, UiAction::OpenPopup(kind, pop_x, pop_y), false);
    let fill = if pressed {
        pal.control_pressed_bg
    } else if hovered {
        pal.control_hover_bg
    } else {
        pal.control_bg
    };
    canvas.card(rc, fill, pal.border, 4.0)?;
    if focused {
        canvas.stroke_rect(rc, pal.focus_ring, 4.0, 1.5)?;
    }
    canvas.draw_line_text(
        label,
        RectF::new(rc.left + 9.0, rc.top, rc.right - 24.0, rc.bottom),
        FONT_UI,
        12.0,
        FontWeightKind::Regular,
        pal.text_primary,
        true,
        true,
    )?;
    canvas.draw_centered_text(
        "▾",
        RectF::new(rc.right - 22.0, rc.top, rc.right - 4.0, rc.bottom),
        FONT_UI,
        11.0,
        FontWeightKind::Regular,
        pal.text_secondary,
    )
}

// ============================================================================
// PAGE 1: LANGUAGES (Two-Column Master-Detail: ListView + Multi-Column Grid)
// ============================================================================


#[allow(clippy::too_many_arguments)]
pub(super) fn paint_compact_toggle_row(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    left: f32,
    y: f32,
    width: f32,
    title: &str,
    preview: &str,
    detail: &str,
    is_on: bool,
    enabled: bool,
    action: UiAction,
) -> Result<f32> {
    let text_w = (width - 52.0).max(160.0);
    let (tw, _) = canvas.measure_line(title, FONT_UI, 13.0, FontWeightKind::SemiBold)?;
    canvas.draw_line_text(
        title,
        RectF::xywh(left, y + 6.0, tw + 4.0, 20.0),
        FONT_UI,
        13.0,
        FontWeightKind::SemiBold,
        if enabled {
            pal.text_primary
        } else {
            pal.text_tertiary
        },
        false,
        true,
    )?;

    // Inline monospace symbol preview right beside the title
    let prev_x = left + tw + 14.0;
    let prev_w = (left + text_w - prev_x).max(0.0);
    if prev_w > 40.0 {
        canvas.draw_line_text(
            preview,
            RectF::xywh(prev_x, y + 6.0, prev_w, 20.0),
            FONT_MONO,
            11.8,
            FontWeightKind::Regular,
            pal.text_secondary,
            true,
            true,
        )?;
    }

    let detail_h = if detail.is_empty() {
        0.0
    } else {
        canvas.draw_wrapped_text(
            detail,
            left,
            y + 27.0,
            text_w,
            FONT_UI,
            11.5,
            FontWeightKind::Regular,
            pal.text_secondary,
        )?
    };

    let row_h = (32.0 + detail_h + 6.0).max(46.0);
    paint_toggle_switch(
        canvas,
        state,
        pal,
        left + width - 38.0,
        y + (row_h - 18.0) * 0.5,
        is_on,
        enabled,
        action,
    )?;

    Ok(y + row_h)
}
