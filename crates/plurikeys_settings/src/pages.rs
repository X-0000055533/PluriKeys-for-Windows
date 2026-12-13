// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use plurikeys_core::{
    CycleChoice, EXTENDED_CHARACTERS_ID, ExtendedCharactersCatalog, GreekMnemonicStyle,
    InputCandidate, InputGuideCatalog, LocalizationCatalog, ProfileCatalog, visible_glyph,
};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{
    AppState, PopupKind, ScrollArea, ScrollbarGeometry, ScrollbarTarget, SettingsPage, UiAction,
    cached_extended_guide,
};
use crate::theme::SettingsPalette;

const FONT_UI: &str = "Segoe UI";
const FONT_MONO: &str = "Consolas";
const FONT_ICON: &str = "Segoe MDL2 Assets";

pub fn paint_window(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    win_w: f32,
    win_h: f32,
) -> Result<()> {
    state.hit_regions.clear();
    state.primary_scroll_area = None;
    state.secondary_scroll_area = None;
    state.primary_scrollbar = None;
    state.primary_hscrollbar = None;
    state.secondary_scrollbar = None;
    state.enabled_row_rects.clear();

    let loc = state.locale_id();
    canvas.set_locale(loc);

    // 1. Dynamic flush Windows 11 NavigationView sidebar width
    let mut max_nav_w = 0.0f32;
    for page in SettingsPage::ALL {
        let title = state.ui_text(page.title_key(), page.title_key());
        let (tw, _) = canvas.measure_line(title, FONT_UI, 12.5, FontWeightKind::Medium)?;
        if tw > max_nav_w {
            max_nav_w = tw;
        }
    }
    let sidebar_w = (max_nav_w + 56.0).clamp(168.0, 228.0);

    // Flush #F3F3F3 sidebar + 1px divider + crisp #FFFFFF main workspace
    let sb_rect = RectF::new(0.0, 0.0, sidebar_w, win_h);
    canvas.fill_rect(sb_rect, pal.sidebar_bg, 0.0)?;
    canvas.fill_rect(RectF::xywh(sidebar_w, 0.0, 1.0, win_h), pal.divider, 0.0)?;
    let ws_rect = RectF::new(sidebar_w + 1.0, 0.0, win_w, win_h);
    canvas.fill_rect(ws_rect, pal.card_bg, 0.0)?;

    // Navigation items
    let mut nav_y = 10.0;
    for page in SettingsPage::ALL {
        let row_rc = RectF::xywh(8.0, nav_y, sidebar_w - 16.0, 34.0);
        let selected = state.selected_page == page;
        let (hovered, pressed, focused) =
            state.register_hit(row_rc, UiAction::SelectPage(page), false);

        if pressed {
            canvas.fill_rect(row_rc, pal.control_pressed_bg, 4.0)?;
        } else if selected {
            canvas.fill_rect(row_rc, pal.nav_selected_bg, 4.0)?;
        } else if hovered {
            canvas.fill_rect(row_rc, pal.nav_hover_bg, 4.0)?;
        }

        if selected {
            // Windows 11 Fluent vertical 3x16px accent pill indicator
            canvas.fill_rect(
                RectF::xywh(row_rc.left + 1.0, row_rc.top + 9.0, 3.0, 16.0),
                pal.accent,
                1.5,
            )?;
        }
        if focused {
            canvas.stroke_rect(row_rc, pal.focus_ring, 4.0, 1.5)?;
        }

        let icon_color = if selected {
            pal.accent
        } else {
            pal.text_secondary
        };
        let title_color = pal.text_primary;

        canvas.draw_line_text(
            page.icon_glyph(),
            RectF::xywh(row_rc.left + 11.0, row_rc.top, 20.0, 34.0),
            FONT_ICON,
            13.0,
            FontWeightKind::Regular,
            icon_color,
            false,
            true,
        )?;
        let title = state.ui_text(page.title_key(), page.title_key());
        canvas.draw_line_text(
            title,
            RectF::new(
                row_rc.left + 35.0,
                row_rc.top,
                row_rc.right - 6.0,
                row_rc.bottom,
            ),
            FONT_UI,
            12.5,
            if selected {
                FontWeightKind::SemiBold
            } else {
                FontWeightKind::Regular
            },
            title_color,
            true,
            true,
        )?;

        nav_y += 37.0;
    }

    // Compact sidebar bottom status block
    paint_sidebar_status(canvas, state, pal, sb_rect)?;

    // 2. Main page content region (high-density margins)
    let content_rc = RectF::new(
        ws_rect.left + 20.0,
        14.0,
        (win_w - 20.0).max(ws_rect.left + 120.0),
        (win_h - 14.0).max(120.0),
    );
    match state.selected_page {
        SettingsPage::Languages => paint_languages_page(canvas, state, pal, content_rc)?,
        SettingsPage::SymbolsStem => paint_symbols_stem_page(canvas, state, pal, content_rc)?,
        SettingsPage::Guide => paint_guide_page(canvas, state, pal, content_rc)?,
        SettingsPage::DisplayAbout => paint_display_about_page(canvas, state, pal, content_rc)?,
    }

    state.clamp_scrolls();
    Ok(())
}

fn paint_sidebar_status(
    canvas: &mut D2dCanvas,
    state: &AppState,
    pal: &SettingsPalette,
    sb_rect: RectF,
) -> Result<()> {
    let box_h = 114.0;
    let status_rc = RectF::new(
        sb_rect.left + 12.0,
        (sb_rect.bottom - box_h - 10.0).max(180.0),
        sb_rect.right - 12.0,
        sb_rect.bottom - 10.0,
    );
    canvas.fill_rect(
        RectF::xywh(status_rc.left, status_rc.top, status_rc.width(), 1.0),
        pal.divider,
        0.0,
    )?;

    let heading = state.ui_text("settings.sidebar.currentStatus", "Current Status");
    canvas.draw_line_text(
        heading,
        RectF::xywh(status_rc.left, status_rc.top + 8.0, status_rc.width(), 16.0),
        FONT_UI,
        10.5,
        FontWeightKind::SemiBold,
        pal.text_secondary,
        true,
        true,
    )?;

    let loc = state.locale_id();
    let (active_label, profile_color) = if state.is_extended_active() {
        (
            ExtendedCharactersCatalog::global().compact_display_name(loc),
            pal.text_primary,
        )
    } else {
        (
            LocalizationCatalog::global().compact_profile_name(&state.config.active_language, loc),
            pal.current_profile_color(&state.config.active_language),
        )
    };

    canvas.draw_line_text(
        &active_label,
        RectF::xywh(status_rc.left, status_rc.top + 25.0, status_rc.width(), 20.0),
        FONT_UI,
        12.5,
        FontWeightKind::SemiBold,
        profile_color,
        true,
        true,
    )?;

    let ext = state.is_extended_active();
    let items = [
        (
            state.ui_text("settings.page.special", "Special Symbols"),
            !ext && state.config.special_enabled,
        ),
        (
            state.ui_text("settings.math.card", "Math Symbols"),
            !ext && state.config.math_enabled,
        ),
        (
            state.ui_text("settings.sidebar.greekShort", "Greek Letters"),
            !ext && state.config.greek_stem_enabled,
        ),
    ];

    let mut ry = status_rc.top + 50.0;
    for (label, on) in items {
        let dot_color = if on {
            pal.status_green
        } else {
            pal.text_tertiary
        };
        canvas.fill_rect(
            RectF::xywh(status_rc.left + 1.0, ry + 6.0, 6.5, 6.5),
            dot_color,
            3.25,
        )?;
        canvas.draw_line_text(
            label,
            RectF::xywh(status_rc.left + 14.0, ry, status_rc.width() - 16.0, 18.0),
            FONT_UI,
            11.0,
            FontWeightKind::Regular,
            pal.text_secondary,
            true,
            true,
        )?;
        ry += 20.0;
    }
    Ok(())
}

fn paint_page_header(
    canvas: &mut D2dCanvas,
    state: &AppState,
    pal: &SettingsPalette,
    area: RectF,
    title_key: &str,
    subtitle_key: &str,
) -> Result<f32> {
    let title = state.ui_text(title_key, title_key);
    canvas.draw_line_text(
        title,
        RectF::xywh(area.left, area.top, area.width(), 24.0),
        FONT_UI,
        18.0,
        FontWeightKind::SemiBold,
        pal.text_primary,
        true,
        true,
    )?;
    let subtitle = state.ui_text(subtitle_key, "");
    if subtitle.is_empty() {
        return Ok(area.top + 30.0);
    }
    let sub_h = canvas.draw_wrapped_text(
        subtitle,
        area.left,
        area.top + 26.0,
        area.width(),
        FONT_UI,
        11.5,
        FontWeightKind::Regular,
        pal.text_secondary,
    )?;
    Ok(area.top + 26.0 + sub_h + 10.0)
}

fn push_clip(canvas: &D2dCanvas, rect: RectF) {
    unsafe {
        canvas
            .dc
            .PushAxisAlignedClip(&rect.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
}

fn pop_clip(canvas: &D2dCanvas) {
    unsafe {
        canvas.dc.PopAxisAlignedClip();
    }
}

fn color_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..c }
}

/// Paints a Windows 11 thin Fluent scrollbar and records its draggable hit geometry.
fn paint_scrollbar(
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
fn paint_hscrollbar(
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
fn paint_pivot_tab(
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
fn paint_fluent_button(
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
fn paint_toggle_switch(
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
fn paint_radio_button(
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
fn paint_dropdown_button(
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

fn paint_languages_page(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    area: RectF,
) -> Result<()> {
    let y = paint_page_header(
        canvas,
        state,
        pal,
        area,
        "settings.languages.title",
        "settings.languages.detail",
    )?;

    let enabled_choices = state.config.ordered_cycle_choices();
    let all_choices = CycleChoice::all_choices();
    state.sync_selected_enabled_to_active();

    let gap = 14.0;
    let left_w = (area.width() * 0.38).clamp(228.0, 324.0);
    let left_rc = RectF::new(area.left, y, area.left + left_w, area.bottom);
    let right_rc = RectF::new(left_rc.right + gap, y, area.right, area.bottom);

    // ------------------------------------------------------------------------
    // LEFT COLUMN: Common Languages ListView + Inline Toolbar + Ctrl+Shift Hint
    // ------------------------------------------------------------------------
    let en_title = state.ui_text("settings.languages.enabledTitle", "Common Languages");
    let count_fmt = state.ui_text("settings.languages.enabledCountFormat", "Enabled %d / %d");
    let count_str = replace_two_counts(count_fmt, enabled_choices.len(), all_choices.len());
    let (cnt_w, _) = canvas.measure_line(&count_str, FONT_UI, 11.0, FontWeightKind::Regular)?;

    canvas.draw_line_text(
        en_title,
        RectF::new(left_rc.left, left_rc.top, left_rc.right - cnt_w - 8.0, left_rc.top + 18.0),
        FONT_UI,
        12.5,
        FontWeightKind::SemiBold,
        pal.text_primary,
        true,
        true,
    )?;
    canvas.draw_line_text(
        &count_str,
        RectF::xywh(left_rc.right - cnt_w - 2.0, left_rc.top, cnt_w + 4.0, 18.0),
        FONT_UI,
        11.0,
        FontWeightKind::Regular,
        pal.text_secondary,
        false,
        true,
    )?;

    // Compact Windows command toolbar: [↑] [↓] [Set active] [Remove]
    let tb_y = left_rc.top + 22.0;
    let tb_h = 26.0;
    let sel_idx = state.selected_enabled_idx;
    let active_id = if state.is_extended_active() {
        EXTENDED_CHARACTERS_ID.to_string()
    } else {
        state.config.active_language.clone()
    };
    let sel_choice = sel_idx.and_then(|i| enabled_choices.get(i).cloned());
    let sel_is_active = sel_choice.as_ref().is_some_and(|c| c.id() == active_id);
    let can_up = sel_idx.is_some_and(|i| i > 0);
    let can_down = sel_idx.is_some_and(|i| i + 1 < enabled_choices.len());
    let can_remove = sel_idx.is_some() && enabled_choices.len() > 1;
    let can_activate = sel_choice.is_some() && !sel_is_active;

    let mut bx = left_rc.left;
    paint_fluent_button(
        canvas,
        state,
        pal,
        RectF::xywh(bx, tb_y, 28.0, tb_h),
        "↑",
        false,
        can_up,
        UiAction::MoveChoiceUp(sel_idx.unwrap_or(0)),
    )?;
    bx += 32.0;
    paint_fluent_button(
        canvas,
        state,
        pal,
        RectF::xywh(bx, tb_y, 28.0, tb_h),
        "↓",
        false,
        can_down,
        UiAction::MoveChoiceDown(sel_idx.unwrap_or(0)),
    )?;
    bx += 34.0;

    let act_lbl = state
        .ui_text("settings.languages.action.setActive", "Set active")
        .to_string();
    let rm_lbl = state
        .ui_text("settings.languages.remove", "Remove")
        .to_string();
    let rem_w = (left_rc.right - bx - 4.0).max(80.0);
    let act_w = (rem_w * 0.56).floor();
    let rm_w = (rem_w - act_w).max(36.0);

    paint_fluent_button(
        canvas,
        state,
        pal,
        RectF::xywh(bx, tb_y, act_w, tb_h),
        &act_lbl,
        can_activate,
        can_activate,
        UiAction::ActivateChoice(
            sel_choice.unwrap_or_else(|| CycleChoice::Language(active_id.clone())),
        ),
    )?;
    paint_fluent_button(
        canvas,
        state,
        pal,
        RectF::xywh(bx + act_w + 4.0, tb_y, rm_w, tb_h),
        &rm_lbl,
        false,
        can_remove,
        UiAction::RemoveChoice(sel_idx.unwrap_or(0)),
    )?;

    // Bottom Ctrl+Shift hint strip
    let hint_text = state
        .ui_text(
            "settings.languages.ctrlShiftHint",
            "Ctrl + Shift cycles enabled languages in order; HUD stays on",
        )
        .to_string();
    let hint_text_h = canvas.measure_wrapped(
        &hint_text,
        FONT_UI,
        11.0,
        FontWeightKind::Regular,
        left_rc.width() - 16.0,
    )?;
    let hint_box_h = (hint_text_h + 10.0).max(26.0);
    let hint_box = RectF::new(
        left_rc.left,
        left_rc.bottom - hint_box_h,
        left_rc.right,
        left_rc.bottom,
    );
    canvas.card(hint_box, pal.card_alt_bg, pal.border, 4.0)?;
    canvas.draw_wrapped_text(
        &hint_text,
        hint_box.left + 8.0,
        hint_box.top + 5.0,
        hint_box.width() - 16.0,
        FONT_UI,
        11.0,
        FontWeightKind::Regular,
        pal.text_secondary,
    )?;

    // Enabled ListView container
    let list_box = RectF::new(
        left_rc.left,
        tb_y + tb_h + 6.0,
        left_rc.right,
        (hint_box.top - 8.0).max(tb_y + tb_h + 70.0),
    );
    canvas.card(list_box, pal.card_bg, pal.border, 4.0)?;

    let en_viewport = RectF::new(
        list_box.left + 1.0,
        list_box.top + 1.0,
        list_box.right - 1.0,
        list_box.bottom - 1.0,
    );

    let row_h = 28.0;
    let en_content_h = (enabled_choices.len() as f32) * row_h + 2.0;
    state.secondary_scroll_area = Some(ScrollArea {
        viewport: en_viewport,
        content_height: en_content_h,
        content_width: 0.0,
    });
    let sec_scroll = state
        .secondary_scroll
        .clamp(0.0, (en_content_h - en_viewport.height()).max(0.0));

    push_clip(canvas, en_viewport);
    for (idx, choice) in enabled_choices.iter().enumerate() {
        let ry = en_viewport.top + 1.0 + (idx as f32) * row_h - sec_scroll;
        if ry + row_h < en_viewport.top || ry > en_viewport.bottom {
            continue;
        }
        let row_rc = RectF::xywh(en_viewport.left + 2.0, ry, en_viewport.width() - 10.0, row_h);
        state.enabled_row_rects.push((idx, row_rc));

        let is_selected = state.selected_enabled_idx == Some(idx);
        let is_active = choice.id() == active_id;
        let is_drag_src = state.drag_active && state.drag_source_idx == Some(idx);
        let (hovered, _, focused) =
            state.register_hit(row_rc, UiAction::SelectEnabledChoice(idx), false);

        if is_drag_src {
            canvas.fill_rect(row_rc, color_alpha(pal.accent, 0.14), 3.0)?;
        } else if is_selected {
            canvas.fill_rect(row_rc, pal.list_selected_bg, 3.0)?;
            canvas.fill_rect(
                RectF::xywh(row_rc.left + 1.0, row_rc.top + 5.0, 2.5, row_h - 10.0),
                pal.accent,
                1.25,
            )?;
        } else if hovered {
            canvas.fill_rect(row_rc, pal.nav_hover_bg, 3.0)?;
        }
        if focused {
            canvas.stroke_rect(row_rc, pal.focus_ring, 3.0, 1.5)?;
        }

        // Index number
        canvas.draw_line_text(
            &format!("{}.", idx + 1),
            RectF::xywh(row_rc.left + 8.0, ry, 22.0, row_h),
            FONT_UI,
            11.0,
            FontWeightKind::Regular,
            pal.text_tertiary,
            false,
            true,
        )?;

        // Active status dot
        let name_left = if is_active {
            canvas.fill_rect(
                RectF::xywh(row_rc.left + 29.0, ry + (row_h - 6.0) * 0.5, 6.0, 6.0),
                pal.accent,
                3.0,
            )?;
            row_rc.left + 40.0
        } else {
            row_rc.left + 30.0
        };

        let text_avail = (row_rc.right - name_left - 6.0).max(40.0);
        let full = state.choice_full_name(choice);
        let (fw, _) = canvas.measure_line(&full, FONT_UI, 12.0, FontWeightKind::Regular)?;
        let label = if fw <= text_avail {
            full
        } else {
            state.choice_compact_name(choice)
        };
        canvas.draw_line_text(
            &label,
            RectF::new(name_left, ry, row_rc.right - 6.0, ry + row_h),
            FONT_UI,
            12.0,
            if is_active {
                FontWeightKind::SemiBold
            } else {
                FontWeightKind::Regular
            },
            if is_active {
                pal.accent
            } else {
                pal.text_primary
            },
            true,
            true,
        )?;
    }

    // Draw crisp 2px blue drag-and-drop insertion indicator line
    if state.drag_active
        && let Some(ins_idx) = state.drag_insert_idx
    {
        let line_y = (en_viewport.top + 1.0 + (ins_idx as f32) * row_h - sec_scroll)
            .clamp(en_viewport.top + 1.0, en_viewport.bottom - 2.0);
        canvas.fill_rect(
            RectF::xywh(en_viewport.left + 4.0, line_y - 1.0, en_viewport.width() - 14.0, 2.0),
            pal.accent,
            1.0,
        )?;
        canvas.fill_rect(
            RectF::xywh(en_viewport.left + 2.0, line_y - 3.0, 6.0, 6.0),
            pal.accent,
            3.0,
        )?;
    }
    pop_clip(canvas);
    paint_scrollbar(canvas, state, pal, en_viewport, en_content_h, sec_scroll, true)?;

    // ------------------------------------------------------------------------
    // RIGHT COLUMN: All Languages Multi-Column Checkbox Grid (2 or 3 columns)
    // ------------------------------------------------------------------------
    let all_title = state.ui_text("settings.languages.availableTitle", "All Languages");
    canvas.draw_line_text(
        all_title,
        RectF::xywh(right_rc.left, right_rc.top, right_rc.width(), 18.0),
        FONT_UI,
        12.5,
        FontWeightKind::SemiBold,
        pal.text_primary,
        true,
        true,
    )?;

    let all_box = RectF::new(
        right_rc.left,
        right_rc.top + 22.0,
        right_rc.right,
        right_rc.bottom,
    );
    canvas.card(all_box, pal.card_bg, pal.border, 4.0)?;

    let all_viewport = RectF::new(
        all_box.left + 1.0,
        all_box.top + 1.0,
        all_box.right - 1.0,
        all_box.bottom - 1.0,
    );
    let cols: usize = if all_viewport.width() >= 430.0 { 3 } else { 2 };
    let grid_rows = all_choices.len().div_ceil(cols);
    let grid_row_h = 27.0;
    let all_content_h = (grid_rows as f32) * grid_row_h + 6.0;
    state.primary_scroll_area = Some(ScrollArea {
        viewport: all_viewport,
        content_height: all_content_h,
        content_width: 0.0,
    });
    let pri_scroll = state
        .primary_scroll
        .clamp(0.0, (all_content_h - all_viewport.height()).max(0.0));

    push_clip(canvas, all_viewport);
    let inner_w = (all_viewport.width() - 14.0).max(160.0);
    let col_gap = 4.0;
    let col_w = ((inner_w - col_gap * ((cols - 1) as f32)) / (cols as f32)).floor();

    for r in 0..grid_rows {
        let ry = all_viewport.top + 3.0 + (r as f32) * grid_row_h - pri_scroll;
        if ry + grid_row_h < all_viewport.top || ry > all_viewport.bottom {
            continue;
        }
        for col in 0..cols {
            let idx = r * cols + col;
            let Some(choice) = all_choices.get(idx) else {
                continue;
            };
            let cx = all_viewport.left + 5.0 + (col as f32) * (col_w + col_gap);
            let cell_rc = RectF::xywh(cx, ry + 1.0, col_w, grid_row_h - 2.0);
            let checked = enabled_choices.contains(choice);
            let locked_last = checked && enabled_choices.len() <= 1;
            let (hovered, pressed, focused) = if !locked_last {
                state.register_hit(cell_rc, UiAction::ToggleChoice(choice.clone()), false)
            } else {
                (false, false, false)
            };

            if pressed {
                canvas.fill_rect(cell_rc, pal.control_pressed_bg, 3.0)?;
            } else if hovered {
                canvas.fill_rect(cell_rc, pal.nav_hover_bg, 3.0)?;
            }
            if focused {
                canvas.stroke_rect(cell_rc, pal.focus_ring, 3.0, 1.5)?;
            }

            // Native 16x16 square Fluent checkbox
            let box_rc = RectF::xywh(
                cell_rc.left + 4.0,
                cell_rc.top + (cell_rc.height() - 16.0) * 0.5,
                16.0,
                16.0,
            );
            if checked {
                let fill = if locked_last {
                    color_alpha(pal.accent, 0.5)
                } else if pressed {
                    pal.accent_pressed
                } else if hovered {
                    pal.accent_hover
                } else {
                    pal.accent
                };
                canvas.fill_rect(box_rc, fill, 3.0)?;
                canvas.draw_centered_text(
                    "✓",
                    box_rc,
                    FONT_UI,
                    11.0,
                    FontWeightKind::Bold,
                    pal.accent_text_on_fill,
                )?;
            } else {
                canvas.card(box_rc, pal.control_bg, pal.border_strong, 3.0)?;
            }

            let text_avail = (cell_rc.width() - 28.0).max(36.0);
            let full = state.choice_full_name(choice);
            let (fw, _) = canvas.measure_line(&full, FONT_UI, 11.8, FontWeightKind::Regular)?;
            let display_label = if fw <= text_avail {
                full
            } else {
                state.choice_compact_name(choice)
            };
            canvas.draw_line_text(
                &display_label,
                RectF::new(
                    box_rc.right + 7.0,
                    cell_rc.top,
                    cell_rc.right - 3.0,
                    cell_rc.bottom,
                ),
                FONT_UI,
                11.8,
                FontWeightKind::Regular,
                pal.text_primary,
                true,
                true,
            )?;
        }
    }
    pop_clip(canvas);
    paint_scrollbar(canvas, state, pal, all_viewport, all_content_h, pri_scroll, false)
}

fn replace_two_counts(fmt: &str, a: usize, b: usize) -> String {
    if let Some(first) = fmt.find("%d") {
        let mut s = String::with_capacity(fmt.len() + 8);
        s.push_str(&fmt[..first]);
        s.push_str(&a.to_string());
        let rest = &fmt[first + 2..];
        if let Some(second) = rest.find("%d") {
            s.push_str(&rest[..second]);
            s.push_str(&b.to_string());
            s.push_str(&rest[second + 2..]);
            return s;
        }
    }
    format!("{a} / {b}")
}

// ============================================================================
// PAGE 2: SYMBOLS & STEM (Merged Special + Math + Greek Flat Divider Form)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn paint_compact_toggle_row(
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

fn paint_symbols_stem_page(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    area: RectF,
) -> Result<()> {
    let mut y = paint_page_header(
        canvas,
        state,
        pal,
        area,
        "settings.symbolsStem.title",
        "settings.symbolsStem.detail",
    )?;
    let ext = state.is_extended_active();

    // Compact 28px Windows InfoBar when Extended Characters mode overrides symbol toggles
    if ext {
        let notice = ExtendedCharactersCatalog::global()
            .guide_locale_labels(state.locale_id())
            .notice;
        if !notice.is_empty() {
            let nh = canvas.measure_wrapped(
                &notice,
                FONT_UI,
                11.5,
                FontWeightKind::Regular,
                area.width() - 24.0,
            )?;
            let bar_h = (nh + 12.0).max(28.0);
            let bar_rc = RectF::xywh(area.left, y, area.width(), bar_h);
            canvas.card(bar_rc, pal.info_bar_bg, pal.info_bar_border, 4.0)?;
            canvas.draw_wrapped_text(
                &notice,
                bar_rc.left + 12.0,
                bar_rc.top + 6.0,
                bar_rc.width() - 24.0,
                FONT_UI,
                11.5,
                FontWeightKind::Regular,
                pal.text_primary,
            )?;
            y += bar_h + 10.0;
        }
    }

    // Top rule
    canvas.fill_rect(RectF::xywh(area.left, y, area.width(), 1.0), pal.divider, 0.0)?;
    y += 4.0;

    // 1. Special Symbols & Arrows
    let sp_title = state
        .ui_text("settings.special.card", "Special Symbols & Arrows")
        .to_string();
    let sp_detail = state
        .ui_text("settings.special.cardDetail", "")
        .to_string();
    y = paint_compact_toggle_row(
        canvas,
        state,
        pal,
        area.left,
        y,
        area.width(),
        &sp_title,
        "§  ©  ®  ™  №    ←  ↑  →  ↓  ↔",
        &sp_detail,
        state.config.special_enabled,
        !ext,
        UiAction::ToggleSpecial,
    )?;

    canvas.fill_rect(RectF::xywh(area.left, y + 2.0, area.width(), 1.0), pal.divider, 0.0)?;
    y += 7.0;

    // 2. Math Symbols
    let math_title = state.ui_text("settings.math.card", "Math Symbols").to_string();
    let math_detail = state.ui_text("settings.math.cardDetail", "").to_string();
    y = paint_compact_toggle_row(
        canvas,
        state,
        pal,
        area.left,
        y,
        area.width(),
        &math_title,
        "±  ×  ÷  −  ≠  ≈  ≤  ≥  ²  ³  √  ∞  °",
        &math_detail,
        state.config.math_enabled,
        !ext,
        UiAction::ToggleMath,
    )?;

    canvas.fill_rect(RectF::xywh(area.left, y + 2.0, area.width(), 1.0), pal.divider, 0.0)?;
    y += 7.0;

    // 3. Greek Letters with live dynamic mnemonic preview
    let catalog = ProfileCatalog::global();
    let prof_id = if ext {
        "en"
    } else {
        state.config.active_language.as_str()
    };
    let eff_style = state.config.effective_greek_mnemonic_style(prof_id);
    let lower_entries = catalog.greek_entries(prof_id, eff_style, false);
    let upper_entries = catalog.greek_entries(prof_id, eff_style, true);
    let greek_preview = format!(
        "\\{} → {}   \\{} → {}   \\{} → {}",
        lower_entries[0].0,
        lower_entries[0].1,
        lower_entries[20].0,
        lower_entries[20].1,
        upper_entries[23].0,
        upper_entries[23].1
    );

    let greek_title = state
        .ui_text("symbol.GreekSTEM", "Greek Letters")
        .to_string();
    let greek_detail = state.ui_text("settings.greek.cardDetail", "").to_string();
    y = paint_compact_toggle_row(
        canvas,
        state,
        pal,
        area.left,
        y,
        area.width(),
        &greek_title,
        &greek_preview,
        &greek_detail,
        state.config.greek_stem_enabled,
        !ext,
        UiAction::ToggleGreekStem,
    )?;

    // Indented Greek mnemonic style RadioButtons (when Greek is on & non-English profile)
    if state.config.greek_stem_enabled && !ext && state.config.active_language != "en" {
        let sub_y = y + 4.0;
        let indent = 16.0;
        let style_lbl = state.ui_text("greek.mode.label", "Mnemonic style");
        let (slw, _) = canvas.measure_line(style_lbl, FONT_UI, 12.0, FontWeightKind::Medium)?;
        canvas.draw_line_text(
            style_lbl,
            RectF::xywh(area.left + indent, sub_y, slw + 6.0, 26.0),
            FONT_UI,
            12.0,
            FontWeightKind::Medium,
            pal.text_secondary,
            false,
            true,
        )?;

        let en_lbl = state
            .ui_text("greek.mode.english", "English-style")
            .to_string();
        let nat_lbl = state
            .ui_text("greek.mode.native", "Native-language")
            .to_string();
        let (en_w, _) = canvas.measure_line(&en_lbl, FONT_UI, 12.0, FontWeightKind::Regular)?;
        let (nat_w, _) = canvas.measure_line(&nat_lbl, FONT_UI, 12.0, FontWeightKind::Regular)?;
        let is_nat = state.config.greek_mnemonic_style == GreekMnemonicStyle::Native;

        let rx1 = area.left + indent + slw + 20.0;
        let r1_w = (en_w + 32.0).min(170.0);
        paint_radio_button(
            canvas,
            state,
            pal,
            RectF::xywh(rx1, sub_y, r1_w, 26.0),
            &en_lbl,
            !is_nat,
            true,
            UiAction::SetGreekStyle(GreekMnemonicStyle::English),
        )?;
        let rx2 = rx1 + r1_w + 14.0;
        let r2_w = (nat_w + 32.0).min((area.right - rx2).max(90.0));
        paint_radio_button(
            canvas,
            state,
            pal,
            RectF::xywh(rx2, sub_y, r2_w, 26.0),
            &nat_lbl,
            is_nat,
            true,
            UiAction::SetGreekStyle(GreekMnemonicStyle::Native),
        )?;
        y = sub_y + 32.0;
    }

    canvas.fill_rect(RectF::xywh(area.left, y + 4.0, area.width(), 1.0), pal.divider, 0.0)?;
    Ok(())
}

// ============================================================================
// PAGE 3: INTERACTIVE INPUT GUIDE (Underline Pivot Tabs + High-Density Table)
// ============================================================================

fn cyrillic_article_key(profile_id: &str) -> Option<&'static str> {
    match profile_id {
        "ru-Cyrl" => Some("ruCentral"),
        "ru-Cyrl-x-anglo" => Some("ruAnglo"),
        "uk-Cyrl" => Some("ukCentral"),
        "uk-Cyrl-x-kmu55" => Some("ukOfficial"),
        "sr-Cyrl" => Some("srCyrillic"),
        "bg-Cyrl" => Some("bulgarian"),
        "be-Cyrl" => Some("belarusian"),
        _ => None,
    }
}

pub fn extended_chapter_label(chapter_id: &str, loc: &str) -> String {
    let ext_cat = ExtendedCharactersCatalog::global();
    let labels = ext_cat.guide_locale_labels(loc);
    let loc_cat = LocalizationCatalog::global();
    if let Some(hub_key) = chapter_id.strip_prefix("hub.") {
        return ext_cat.hub_title(hub_key, loc);
    }
    let strip_count = |raw: &str| -> String {
        let cut = [raw.find('('), raw.find('（')].into_iter().flatten().min();
        match cut {
            Some(i) => raw[..i].trim().to_string(),
            None => raw.trim().to_string(),
        }
    };
    match chapter_id {
        "latin.uppercase" => {
            let up = strip_count(loc_cat.ui_text(loc, "settings.guide.uppercase", "Uppercase"));
            let lat = if labels.latin.is_empty() {
                "Latin"
            } else {
                labels.latin.as_str()
            };
            format!("{lat} · {up}")
        }
        "latin.lowercase" => {
            let low = strip_count(loc_cat.ui_text(loc, "settings.guide.lowercase", "Lowercase"));
            let lat = if labels.latin.is_empty() {
                "Latin"
            } else {
                labels.latin.as_str()
            };
            format!("{lat} · {low}")
        }
        "punctuation" => {
            if !labels.punctuation.is_empty() {
                labels.punctuation
            } else {
                loc_cat
                    .ui_text(loc, "settings.guide.punctuationGroup", "Punctuation")
                    .to_string()
            }
        }
        "math" => {
            if !labels.math.is_empty() {
                labels.math
            } else {
                "Math".to_string()
            }
        }
        "arrows" => {
            if !labels.arrows.is_empty() {
                labels.arrows
            } else {
                "Arrows".to_string()
            }
        }
        "currency" => {
            if !labels.currency.is_empty() {
                labels.currency
            } else {
                "Currency".to_string()
            }
        }
        "other" => {
            if !labels.other.is_empty() {
                labels.other
            } else {
                "Special Symbols".to_string()
            }
        }
        _ => chapter_id.to_string(),
    }
}

fn paint_guide_page(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    area: RectF,
) -> Result<()> {
    let mut y = paint_page_header(
        canvas,
        state,
        pal,
        area,
        "settings.guide.title",
        "settings.guide.detail",
    )?;

    let profiles = &ProfileCatalog::global().profiles;
    let loc = state.locale_id();
    let loc_cat = LocalizationCatalog::global();

    // Top 4-mode Windows Underline Pivot Tabs on 1px baseline
    let mode_labels = [
        loc_cat
            .ui_text(loc, "settings.guide.languageMode", "Language input")
            .to_string(),
        loc_cat
            .ui_text(loc, "settings.guide.greekMode", "Greek Letters")
            .to_string(),
        loc_cat.symbol_set_name("Math", loc),
        loc_cat.symbol_set_name("Special", loc),
    ];
    let tab_h = 30.0;
    canvas.fill_rect(
        RectF::xywh(area.left, y + tab_h - 1.0, area.width(), 1.0),
        pal.divider,
        0.0,
    )?;
    let mut tx = area.left;
    for (i, lbl) in mode_labels.iter().enumerate() {
        let (lw, _) = canvas.measure_line(lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
        let tw = (lw + 20.0).clamp(72.0, (area.width() * 0.28).max(96.0));
        paint_pivot_tab(
            canvas,
            state,
            pal,
            RectF::xywh(tx, y, tw, tab_h),
            lbl,
            state.guide_mode == i,
            UiAction::SetGuideMode(i),
        )?;
        tx += tw + 4.0;
    }
    y += tab_h + 8.0;

    // Mode-specific compact toolbar
    let extended_selected = state.guide_mode == 0 && state.guide_selection_tag >= profiles.len();

    if state.guide_mode == 0 {
        let cur_name = if extended_selected {
            ExtendedCharactersCatalog::global().display_name(loc)
        } else {
            loc_cat.profile_display_name(&profiles[state.guide_selection_tag].id, loc)
        };

        if extended_selected {
            let drop_w = (area.width() * 0.44).clamp(180.0, 300.0);
            paint_dropdown_button(
                canvas,
                state,
                pal,
                RectF::xywh(area.left, y, drop_w, 29.0),
                &cur_name,
                PopupKind::GuideProfile,
            )?;

            let doc = cached_extended_guide();
            let chap_idx = state
                .extended_guide_chapter_index
                .min(doc.chapters.len().saturating_sub(1));
            let chap_title = doc
                .chapters
                .get(chap_idx)
                .map(|c| extended_chapter_label(&c.id, loc))
                .unwrap_or_default();

            let page_cnt = state.extended_chapter_page_count();
            let pager_w = if page_cnt > 1 { 164.0 } else { 0.0 };
            let chap_x = area.left + drop_w + 8.0;
            let chap_w = (area.right - chap_x - pager_w).max(120.0);
            paint_dropdown_button(
                canvas,
                state,
                pal,
                RectF::xywh(chap_x, y, chap_w, 29.0),
                &chap_title,
                PopupKind::ExtendedChapter,
            )?;

            if page_cnt > 1 {
                let total_rows = doc.chapters.get(chap_idx).map_or(0, |c| c.rows.len());
                let p = state.extended_guide_page_index.min(page_cnt - 1);
                let p_start = p * 40 + 1;
                let p_end = ((p + 1) * 40).min(total_rows);
                let px = chap_x + chap_w + 6.0;
                paint_dropdown_button(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(px, y, 94.0, 29.0),
                    &format!("{p_start}–{p_end}"),
                    PopupKind::ExtendedPage,
                )?;
                paint_fluent_button(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(px + 98.0, y, 29.0, 29.0),
                    "‹",
                    false,
                    p > 0,
                    UiAction::StepExtendedPage(-1),
                )?;
                paint_fluent_button(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(px + 131.0, y, 29.0, 29.0),
                    "›",
                    false,
                    p + 1 < page_cnt,
                    UiAction::StepExtendedPage(1),
                )?;
            }
            y += 36.0;
        } else {
            let prof_id = profiles[state.guide_selection_tag].id.clone();
            let drop_w = (area.width() * 0.48).clamp(210.0, 320.0);
            paint_dropdown_button(
                canvas,
                state,
                pal,
                RectF::xywh(area.left, y, drop_w, 29.0),
                &cur_name,
                PopupKind::GuideProfile,
            )?;

            // Search box inline on the same row as the profile selector (high density!)
            if !state.guide_shows_history {
                let search_x = area.left + drop_w + 8.0;
                let search_w = (area.right - search_x).max(140.0);
                let search_rc = RectF::xywh(search_x, y, search_w, 29.0);
                let _ = state.register_hit(search_rc, UiAction::FocusGuideSearch, true);
                let s_border = if state.guide_search_focused {
                    pal.accent
                } else {
                    pal.border
                };
                canvas.card(search_rc, pal.card_bg, s_border, 4.0)?;
                if state.guide_search_focused {
                    canvas.fill_rect(
                        RectF::xywh(search_rc.left + 1.0, search_rc.bottom - 2.0, search_rc.width() - 2.0, 2.0),
                        pal.accent,
                        0.0,
                    )?;
                }
                let placeholder =
                    loc_cat.ui_text(loc, "settings.guide.search", "Find a key or letter");
                let shown_search = if state.guide_search_text.is_empty() {
                    if state.guide_search_focused {
                        "|".to_string()
                    } else {
                        format!("⌕  {placeholder}")
                    }
                } else if state.guide_search_focused {
                    format!("{}|", state.guide_search_text)
                } else {
                    state.guide_search_text.clone()
                };
                canvas.draw_line_text(
                    &shown_search,
                    RectF::new(
                        search_rc.left + 8.0,
                        search_rc.top,
                        search_rc.right - 24.0,
                        search_rc.bottom,
                    ),
                    FONT_UI,
                    12.5,
                    FontWeightKind::Regular,
                    if state.guide_search_text.is_empty() && !state.guide_search_focused {
                        pal.text_tertiary
                    } else {
                        pal.text_primary
                    },
                    true,
                    true,
                )?;
                if !state.guide_search_text.is_empty() {
                    paint_fluent_button(
                        canvas,
                        state,
                        pal,
                        RectF::xywh(search_rc.right - 24.0, search_rc.top + 4.0, 20.0, 21.0),
                        "×",
                        false,
                        true,
                        UiAction::ClearGuideSearch,
                    )?;
                }
            }
            y += 35.0;

            // Secondary filter / Cyrillic article strip (underline Pivot tabs)
            let mut sx = area.left;
            if let Some(art_key) = cyrillic_article_key(&prof_id) {
                let lookup_lbl = loc_cat
                    .ui_text(loc, "settings.guide.lookup", "Key lookup")
                    .to_string();
                let hist_lbl = loc_cat
                    .ui_text(
                        loc,
                        &format!("guide.article.{art_key}.title"),
                        "History and development",
                    )
                    .to_string();
                let (w1, _) = canvas.measure_line(&lookup_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
                let (w2, _) = canvas.measure_line(&hist_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
                let tw1 = (w1 + 16.0).min(210.0);
                let tw2 = (w2 + 16.0).min(260.0);
                paint_pivot_tab(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(sx, y, tw1, 25.0),
                    &lookup_lbl,
                    !state.guide_shows_history,
                    UiAction::SetGuideShowsHistory(false),
                )?;
                sx += tw1 + 4.0;
                paint_pivot_tab(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(sx, y, tw2, 25.0),
                    &hist_lbl,
                    state.guide_shows_history,
                    UiAction::SetGuideShowsHistory(true),
                )?;
                sx += tw2 + 16.0;
            }

            if !state.guide_shows_history {
                let low_cnt = InputGuideCatalog::letter_mappings(&prof_id, false, false).len();
                let up_cnt = InputGuideCatalog::letter_mappings(&prof_id, true, false).len();
                let low_lbl = loc_cat
                    .ui_text(loc, "settings.guide.lowercase", "Lowercase (24)")
                    .replace("24", &low_cnt.to_string());
                let up_lbl = loc_cat
                    .ui_text(loc, "settings.guide.uppercase", "Uppercase (24)")
                    .replace("24", &up_cnt.to_string());
                let imp_lbl = loc_cat
                    .ui_text(loc, "settings.guide.important", "Key rules")
                    .to_string();
                let all_lbl = loc_cat
                    .ui_text(loc, "settings.guide.allMappings", "All mappings")
                    .to_string();

                let (lw, _) = canvas.measure_line(&low_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
                let (uw, _) = canvas.measure_line(&up_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
                let (iw, _) = canvas.measure_line(&imp_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
                let (aw, _) = canvas.measure_line(&all_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;

                let w_low = (lw + 16.0).clamp(80.0, 190.0);
                let w_up = (uw + 16.0).clamp(80.0, 190.0);
                let w_imp = (iw + 16.0).clamp(70.0, 190.0);
                let w_all = (aw + 16.0).clamp(70.0, 220.0);

                // Wrap to next line whenever Cyrillic tabs + filter strip exceed available width
                let filter_total_w = w_low + 2.0 + w_up + 14.0 + w_imp + 2.0 + w_all;
                if sx > area.left + 20.0 && sx + filter_total_w > area.right {
                    y += 28.0;
                    sx = area.left;
                }

                paint_pivot_tab(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(sx, y, w_low, 25.0),
                    &low_lbl,
                    !state.guide_language_uppercase,
                    UiAction::SetGuideLanguageUppercase(false),
                )?;
                sx += w_low + 2.0;
                paint_pivot_tab(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(sx, y, w_up, 25.0),
                    &up_lbl,
                    state.guide_language_uppercase,
                    UiAction::SetGuideLanguageUppercase(true),
                )?;
                sx += w_up + 14.0;
                if sx + w_imp + 2.0 + w_all > area.right && sx > area.left + 20.0 {
                    y += 28.0;
                    sx = area.left;
                }
                paint_pivot_tab(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(sx, y, w_imp, 25.0),
                    &imp_lbl,
                    !state.guide_show_all_mappings,
                    UiAction::SetGuideShowAllMappings(false),
                )?;
                sx += w_imp + 2.0;
                paint_pivot_tab(
                    canvas,
                    state,
                    pal,
                    RectF::xywh(sx, y, w_all, 25.0),
                    &all_lbl,
                    state.guide_show_all_mappings,
                    UiAction::SetGuideShowAllMappings(true),
                )?;
            }
            y += 30.0;
        }
    } else if state.guide_mode == 1 {
        let g_idx = state
            .guide_greek_profile_tag
            .min(profiles.len().saturating_sub(1));
        let g_prof = &profiles[g_idx];
        let g_name = loc_cat.profile_display_name(&g_prof.id, loc);
        let drop_w = (area.width() * 0.40).clamp(190.0, 260.0);
        paint_dropdown_button(
            canvas,
            state,
            pal,
            RectF::xywh(area.left, y, drop_w, 29.0),
            &g_name,
            PopupKind::GreekGuideProfile,
        )?;

        let mut gx = area.left + drop_w + 10.0;
        let chosen_style = ProfileCatalog::effective_greek_style(
            state
                .guide_greek_style_override
                .unwrap_or(state.config.greek_mnemonic_style),
            &g_prof.id,
        );
        if g_prof.id != "en" {
            let en_lbl = loc_cat
                .ui_text(loc, "greek.mode.english", "English-style")
                .to_string();
            let nat_lbl = loc_cat
                .ui_text(loc, "greek.mode.native", "Native-language")
                .to_string();
            let (ew, _) = canvas.measure_line(&en_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
            let (nw, _) = canvas.measure_line(&nat_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
            let w1 = (ew + 16.0).min(130.0);
            let w2 = (nw + 16.0).min(140.0);
            paint_pivot_tab(
                canvas,
                state,
                pal,
                RectF::xywh(gx, y + 1.0, w1, 25.0),
                &en_lbl,
                chosen_style == GreekMnemonicStyle::English,
                UiAction::SetGreekGuideStyle(GreekMnemonicStyle::English),
            )?;
            gx += w1 + 2.0;
            paint_pivot_tab(
                canvas,
                state,
                pal,
                RectF::xywh(gx, y + 1.0, w2, 25.0),
                &nat_lbl,
                chosen_style == GreekMnemonicStyle::Native,
                UiAction::SetGreekGuideStyle(GreekMnemonicStyle::Native),
            )?;
            gx += w2 + 12.0;
        }
        let low_lbl = loc_cat
            .ui_text(loc, "settings.guide.lowercase", "Lowercase (24)")
            .to_string();
        let up_lbl = loc_cat
            .ui_text(loc, "settings.guide.uppercase", "Uppercase (24)")
            .to_string();
        let (lw, _) = canvas.measure_line(&low_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
        let (uw, _) = canvas.measure_line(&up_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
        let wl = (lw + 16.0).clamp(80.0, 190.0);
        let wu = (uw + 16.0).clamp(80.0, 190.0);
        if gx + wl + wu > area.right {
            y += 35.0;
            gx = area.left;
        }
        paint_pivot_tab(
            canvas,
            state,
            pal,
            RectF::xywh(gx, y + 1.0, wl, 25.0),
            &low_lbl,
            !state.guide_greek_uppercase,
            UiAction::SetGreekGuideUppercase(false),
        )?;
        paint_pivot_tab(
            canvas,
            state,
            pal,
            RectF::xywh(gx + wl + 2.0, y + 1.0, wu, 25.0),
            &up_lbl,
            state.guide_greek_uppercase,
            UiAction::SetGreekGuideUppercase(true),
        )?;
        y += 35.0;
    }

    // Main scrollable Guide document container (crisp 1px border, 4px radius)
    let doc_box = RectF::new(area.left, y, area.right, area.bottom);
    canvas.card(doc_box, pal.card_bg, pal.border, 4.0)?;
    let viewport = RectF::new(
        doc_box.left + 1.0,
        doc_box.top + 1.0,
        doc_box.right - 1.0,
        doc_box.bottom - 1.0,
    );

    push_clip(canvas, viewport);
    let scroll_y = state.primary_scroll;
    let scroll_x = state.primary_scroll_x;
    let (mut content_h, content_w) = if state.guide_mode == 0 && extended_selected {
        paint_extended_guide_body(canvas, state, pal, viewport, scroll_y, scroll_x)?
    } else if state.guide_mode == 0 {
        paint_language_guide_body(canvas, state, pal, viewport, scroll_y, scroll_x)?
    } else if state.guide_mode == 1 {
        paint_greek_guide_body(canvas, state, pal, viewport, scroll_y, scroll_x)?
    } else {
        paint_global_symbol_guide_body(
            canvas,
            state,
            pal,
            viewport,
            scroll_y,
            scroll_x,
            state.guide_mode == 2,
        )?
    };
    pop_clip(canvas);

    let has_hscroll = content_w > viewport.width() + 1.0;
    if has_hscroll {
        content_h += 10.0;
    }

    state.primary_scroll_area = Some(ScrollArea {
        viewport,
        content_height: content_h,
        content_width: content_w,
    });
    let clamped_scroll_y = state
        .primary_scroll
        .clamp(0.0, (content_h - viewport.height()).max(0.0));
    let clamped_scroll_x = state
        .primary_scroll_x
        .clamp(0.0, (content_w - viewport.width()).max(0.0));
    state.primary_scroll = clamped_scroll_y;
    state.primary_scroll_x = clamped_scroll_x;
    let has_vscroll = content_h > viewport.height() + 1.0;
    paint_scrollbar(canvas, state, pal, viewport, content_h, clamped_scroll_y, false)?;
    paint_hscrollbar(
        canvas,
        state,
        pal,
        viewport,
        content_w,
        clamped_scroll_x,
        has_vscroll,
    )
}

fn paint_language_guide_body(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    vp: RectF,
    scroll_y: f32,
    scroll_x: f32,
) -> Result<(f32, f32)> {
    let profiles = &ProfileCatalog::global().profiles;
    let prof = &profiles[state.guide_selection_tag.min(profiles.len() - 1)];
    let prof_id = prof.id.as_str();
    let loc = state.locale_id();
    let loc_cat = LocalizationCatalog::global();
    let left = vp.left + 12.0;
    let base_w = (vp.width() - 26.0).max(160.0);
    let t_left = left - scroll_x;
    let mut max_table_w = base_w;
    let mut cy = vp.top + 10.0 - scroll_y;

    // Historical background essay tab for Cyrillic profiles (editorial reading layout)
    if state.guide_shows_history
        && let Some(art_key) = cyrillic_article_key(prof_id)
    {
        let art_left = vp.left + 26.0;
        let art_w = (vp.width() - 56.0).clamp(200.0, 680.0);
        let mut ay = vp.top + 18.0 - scroll_y;

        let title = loc_cat.ui_text(loc, &format!("guide.article.{art_key}.title"), "Background");
        ay += canvas.draw_spaced_wrapped_text(
            title,
            art_left,
            ay,
            art_w,
            FONT_UI,
            17.5,
            1.35,
            FontWeightKind::SemiBold,
            pal.text_primary,
        )? + 10.0;

        canvas.fill_rect(RectF::xywh(art_left, ay, art_w, 1.0), pal.divider, 0.0)?;
        ay += 15.0;

        let body = loc_cat.ui_text(loc, &format!("guide.article.{art_key}.body"), "");
        for para in body.split("\n\n").filter(|p| !p.trim().is_empty()) {
            let trimmed = para.trim();
            ay += canvas.draw_spaced_wrapped_text(
                trimmed,
                art_left,
                ay,
                art_w,
                FONT_UI,
                13.5,
                1.65,
                FontWeightKind::Regular,
                pal.text_primary,
            )? + 15.0;
        }

        if let Some(url) = InputGuideCatalog::cyrillic_article_url(prof_id) {
            ay += 4.0;
            canvas.fill_rect(RectF::xywh(art_left, ay, art_w, 1.0), pal.divider, 0.0)?;
            ay += 14.0;
            let src_lbl = loc_cat
                .ui_text(loc, "settings.guide.source", "Primary reference ↗")
                .to_string();
            let (lw, _) = canvas.measure_line(&src_lbl, FONT_UI, 12.2, FontWeightKind::Medium)?;
            let link_rc = RectF::xywh(art_left, ay, lw + 22.0, 28.0);
            if link_rc.bottom >= vp.top && link_rc.top <= vp.bottom {
                paint_fluent_button(
                    canvas,
                    state,
                    pal,
                    link_rc,
                    &src_lbl,
                    false,
                    true,
                    UiAction::OpenUrl(url),
                )?;
            }
            ay += 38.0;
        }

        return Ok(((ay - (vp.top - scroll_y)) + 16.0, vp.width()));
    }

    // Operations & read-only notes (consistent editorial line spacing across all 35 locales)
    let ops = loc_cat.ui_text(loc, "settings.guide.operations", "");
    cy += canvas.draw_spaced_wrapped_text(
        ops,
        left,
        cy,
        base_w,
        FONT_UI,
        12.2,
        1.45,
        FontWeightKind::Regular,
        pal.text_secondary,
    )? + 5.0;
    let ro = loc_cat.ui_text(loc, "settings.guide.readOnly", "");
    cy += canvas.draw_spaced_wrapped_text(
        ro,
        left,
        cy,
        base_w,
        FONT_UI,
        11.8,
        1.45,
        FontWeightKind::Regular,
        pal.text_tertiary,
    )? + 10.0;

    let query = state.guide_search_text.trim().to_lowercase();
    let matches_q = |keys: &str, out: &str, extra: &str| -> bool {
        if query.is_empty() {
            return true;
        }
        keys.to_lowercase().contains(&query)
            || out.to_lowercase().contains(&query)
            || extra.to_lowercase().contains(&query)
    };

    let letters: Vec<_> = InputGuideCatalog::letter_mappings(
        prof_id,
        state.guide_language_uppercase,
        !state.guide_show_all_mappings,
    )
    .into_iter()
    .filter(|m| {
        let hint = InputGuideCatalog::original_transliteration_hint(m, prof_id);
        matches_q(&m.keys, &m.output, &hint)
    })
    .collect();

    let orth: Vec<_> =
        InputGuideCatalog::orthography_mappings(prof_id, state.guide_language_uppercase)
            .into_iter()
            .filter(|o| matches_q(&o.mapping.keys, &o.mapping.output, o.sign.english_name()))
            .collect();

    let punct: Vec<_> = InputGuideCatalog::punctuation_mappings(prof_id)
        .into_iter()
        .filter(|m| matches_q(&m.keys, &m.output, ""))
        .collect();

    let curr: Vec<_> = InputGuideCatalog::currency_mappings(prof_id)
        .into_iter()
        .filter(|m| matches_q(&m.keys, &m.output, ""))
        .collect();

    if letters.is_empty() && orth.is_empty() && punct.is_empty() && curr.is_empty() {
        let empty_msg = loc_cat.ui_text(loc, "settings.guide.empty", "No matching mappings.");
        cy += canvas.draw_wrapped_text(
            empty_msg,
            left,
            cy + 8.0,
            base_w,
            FONT_UI,
            12.0,
            FontWeightKind::Regular,
            pal.text_secondary,
        )? + 18.0;
        return Ok(((cy - (vp.top - scroll_y)) + 10.0, vp.width()));
    }

    let row_h = 30.0;
    if !letters.is_empty() {
        let sec = loc_cat.ui_text(loc, "settings.guide.letterKeyTable", "Letter Key Table");
        canvas.draw_line_text(
            sec,
            RectF::xywh(left, cy, base_w, 23.0),
            FONT_UI,
            13.8,
            FontWeightKind::SemiBold,
            pal.text_primary,
            true,
            true,
        )?;
        cy += 25.0;

        let hdr_key = loc_cat.ui_text(loc, "settings.guide.keyColumn", "Keys");
        let hdr_out = loc_cat.ui_text(loc, "settings.guide.outputColumn", "Output");
        let hdr_hint = loc_cat.ui_text(loc, "settings.guide.hintColumn", "Original hint");

        let mut key_w = 118.0f32.max(
            canvas
                .measure_line(hdr_key, FONT_UI, 11.6, FontWeightKind::SemiBold)?
                .0
                + 8.0,
        );
        let mut out_w = 96.0f32.max(
            canvas
                .measure_line(hdr_out, FONT_UI, 11.6, FontWeightKind::SemiBold)?
                .0
                + 8.0,
        );
        let mut hint_w = canvas
            .measure_line(hdr_hint, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0;
        let hints: Vec<String> = letters
            .iter()
            .map(|m| InputGuideCatalog::original_transliteration_hint(m, prof_id))
            .collect();
        for (m, hint) in letters.iter().zip(hints.iter()) {
            let (kw, _) =
                canvas.measure_line(&m.keys, FONT_MONO, 13.2, FontWeightKind::SemiBold)?;
            key_w = key_w.max(kw.ceil() + 10.0);
            let (ow, _) =
                canvas.measure_line(&m.output, FONT_UI, 16.5, FontWeightKind::SemiBold)?;
            out_w = out_w.max(ow.ceil() + 10.0);
            if !hint.is_empty() {
                let (hw, _) =
                    canvas.measure_line(hint, FONT_UI, 12.6, FontWeightKind::Regular)?;
                hint_w = hint_w.max(hw.ceil() + 12.0);
            }
        }
        let col_out_x = 8.0 + key_w + 6.0;
        let col_hint_x = col_out_x + out_w + 6.0;
        let sec_w = (col_hint_x + hint_w + 8.0).max(base_w);
        let final_hint_w = (sec_w - col_hint_x - 8.0).max(hint_w);
        max_table_w = max_table_w.max(sec_w);

        let hdr_rc = RectF::xywh(t_left, cy, sec_w, 27.0);
        if hdr_rc.bottom >= vp.top && hdr_rc.top <= vp.bottom {
            canvas.fill_rect(hdr_rc, pal.card_alt_bg, 0.0)?;
            canvas.fill_rect(
                RectF::xywh(t_left, cy + 26.0, sec_w, 1.0),
                pal.divider,
                0.0,
            )?;
            canvas.draw_line_text(
                hdr_key,
                RectF::xywh(t_left + 8.0, cy, key_w, 27.0),
                FONT_UI,
                11.6,
                FontWeightKind::SemiBold,
                pal.text_secondary,
                true,
                true,
            )?;
            canvas.draw_line_text(
                hdr_out,
                RectF::xywh(t_left + col_out_x, cy, out_w, 27.0),
                FONT_UI,
                11.6,
                FontWeightKind::SemiBold,
                pal.text_secondary,
                true,
                true,
            )?;
            canvas.draw_line_text(
                hdr_hint,
                RectF::xywh(t_left + col_hint_x, cy, final_hint_w, 27.0),
                FONT_UI,
                11.6,
                FontWeightKind::SemiBold,
                pal.text_secondary,
                true,
                true,
            )?;
        }
        cy += 27.0;

        for (i, (m, hint)) in letters.iter().zip(hints.iter()).enumerate() {
            if cy + row_h >= vp.top && cy <= vp.bottom {
                if i % 2 == 1 {
                    canvas.fill_rect(RectF::xywh(t_left, cy, sec_w, row_h), pal.card_alt_bg, 0.0)?;
                }
                canvas.draw_line_text(
                    &m.keys,
                    RectF::xywh(t_left + 8.0, cy, key_w, row_h),
                    FONT_MONO,
                    13.2,
                    FontWeightKind::SemiBold,
                    pal.text_primary,
                    true,
                    true,
                )?;
                canvas.draw_line_text(
                    &m.output,
                    RectF::xywh(t_left + col_out_x, cy, out_w, row_h),
                    FONT_UI,
                    16.5,
                    FontWeightKind::SemiBold,
                    pal.text_primary,
                    true,
                    true,
                )?;
                canvas.draw_line_text(
                    hint,
                    RectF::xywh(t_left + col_hint_x, cy, final_hint_w, row_h),
                    FONT_UI,
                    12.6,
                    FontWeightKind::Regular,
                    pal.text_secondary,
                    true,
                    true,
                )?;
            }
            cy += row_h;
        }
        cy += 10.0;
    }

    if !orth.is_empty() {
        let sec = loc_cat.ui_text(loc, "settings.guide.orthographyGroup", "Orthographic signs");
        canvas.draw_line_text(
            sec,
            RectF::xywh(left, cy, base_w, 23.0),
            FONT_UI,
            13.8,
            FontWeightKind::SemiBold,
            pal.text_primary,
            true,
            true,
        )?;
        cy += 25.0;

        let descs: Vec<String> = orth
            .iter()
            .map(|item| {
                let sign_name = loc_cat
                    .annotation_string(loc, item.sign.term_key())
                    .unwrap_or_else(|| item.sign.english_name());
                let usage = loc_cat.ui_text(loc, item.sign.usage_key(), "");
                format!("{sign_name} — {usage}")
            })
            .collect();
        let mut desc_w = (base_w - 168.0).max(120.0);
        for d in &descs {
            let (dw, _) = canvas.measure_line(d, FONT_UI, 12.4, FontWeightKind::Regular)?;
            desc_w = desc_w.max(dw.ceil() + 12.0);
        }
        let sec_w = (160.0 + desc_w + 8.0).max(base_w);
        max_table_w = max_table_w.max(sec_w);

        for (i, (item, desc)) in orth.iter().zip(descs.iter()).enumerate() {
            if cy + row_h >= vp.top && cy <= vp.bottom {
                if i % 2 == 1 {
                    canvas.fill_rect(RectF::xywh(t_left, cy, sec_w, row_h), pal.card_alt_bg, 0.0)?;
                }
                canvas.draw_line_text(
                    &item.mapping.keys,
                    RectF::xywh(t_left + 8.0, cy, 88.0, row_h),
                    FONT_MONO,
                    13.2,
                    FontWeightKind::SemiBold,
                    pal.text_primary,
                    true,
                    true,
                )?;
                canvas.draw_line_text(
                    &item.mapping.output,
                    RectF::xywh(t_left + 102.0, cy, 52.0, row_h),
                    FONT_UI,
                    16.5,
                    FontWeightKind::SemiBold,
                    pal.text_primary,
                    true,
                    true,
                )?;
                canvas.draw_line_text(
                    desc,
                    RectF::xywh(t_left + 160.0, cy, sec_w - 168.0, row_h),
                    FONT_UI,
                    12.4,
                    FontWeightKind::Regular,
                    pal.text_secondary,
                    true,
                    true,
                )?;
            }
            cy += row_h;
        }
        cy += 10.0;
    }

    for (sec_key, fallback, list) in [
        ("settings.guide.punctuationGroup", "Punctuation", &punct),
        ("settings.guide.currencyGroup", "Currency", &curr),
    ] {
        if list.is_empty() {
            continue;
        }
        let sec = loc_cat.ui_text(loc, sec_key, fallback);
        canvas.draw_line_text(
            sec,
            RectF::xywh(left, cy, base_w, 23.0),
            FONT_UI,
            13.8,
            FontWeightKind::SemiBold,
            pal.text_primary,
            true,
            true,
        )?;
        cy += 25.0;

        let formatted_list: Vec<_> = list
            .iter()
            .map(|m| {
                loc_cat.format_candidate(
                    &InputCandidate::new(m.output.clone(), None),
                    prof,
                    loc,
                    GreekMnemonicStyle::English,
                )
            })
            .collect();
        let mut sym_w = (base_w - 200.0).max(120.0);
        for f in &formatted_list {
            if let Some(ann) = &f.annotation {
                let (aw, _) = canvas.measure_line(ann, FONT_UI, 12.6, FontWeightKind::Regular)?;
                sym_w = sym_w.max(aw.ceil() + 12.0);
            }
        }
        let sec_w = (192.0 + sym_w + 8.0).max(base_w);
        max_table_w = max_table_w.max(sec_w);

        for (i, (m, formatted)) in list.iter().zip(formatted_list.iter()).enumerate() {
            if cy + row_h >= vp.top && cy <= vp.bottom {
                if i % 2 == 1 {
                    canvas.fill_rect(RectF::xywh(t_left, cy, sec_w, row_h), pal.card_alt_bg, 0.0)?;
                }
                canvas.draw_line_text(
                    &m.keys,
                    RectF::xywh(t_left + 8.0, cy, 92.0, row_h),
                    FONT_MONO,
                    13.0,
                    FontWeightKind::SemiBold,
                    pal.text_primary,
                    true,
                    true,
                )?;
                canvas.draw_guide_preview_glyph(
                    &formatted.glyph,
                    formatted.preview_style,
                    RectF::xywh(t_left + 106.0, cy, 80.0, row_h),
                    16.5,
                    pal.text_primary,
                )?;
                let sym_name = formatted.annotation.as_deref().unwrap_or("");
                canvas.draw_line_text(
                    sym_name,
                    RectF::xywh(t_left + 192.0, cy, sec_w - 200.0, row_h),
                    FONT_UI,
                    12.6,
                    FontWeightKind::Regular,
                    pal.text_secondary,
                    true,
                    true,
                )?;
            }
            cy += row_h;
        }
        cy += 10.0;
    }

    let content_w = if max_table_w > base_w + 0.5 {
        max_table_w + 26.0
    } else {
        vp.width()
    };
    Ok(((cy - (vp.top - scroll_y)) + 10.0, content_w))
}

fn paint_greek_guide_body(
    canvas: &mut D2dCanvas,
    state: &AppState,
    pal: &SettingsPalette,
    vp: RectF,
    scroll_y: f32,
    scroll_x: f32,
) -> Result<(f32, f32)> {
    let profiles = &ProfileCatalog::global().profiles;
    let prof = &profiles[state.guide_greek_profile_tag.min(profiles.len() - 1)];
    let loc = state.locale_id();
    let loc_cat = LocalizationCatalog::global();
    let left = vp.left + 12.0;
    let base_w = (vp.width() - 26.0).max(160.0);
    let t_left = left - scroll_x;
    let mut cy = vp.top + 10.0 - scroll_y;

    let intro = loc_cat.ui_text(loc, "settings.guide.greekIntro", "");
    cy += canvas.draw_spaced_wrapped_text(
        intro,
        left,
        cy,
        base_w,
        FONT_UI,
        12.4,
        1.45,
        FontWeightKind::Regular,
        pal.text_secondary,
    )? + 10.0;

    let style = ProfileCatalog::effective_greek_style(
        state
            .guide_greek_style_override
            .unwrap_or(state.config.greek_mnemonic_style),
        &prof.id,
    );
    let entries =
        ProfileCatalog::global().greek_entries(&prof.id, style, state.guide_greek_uppercase);

    let hdr_cmd = loc_cat.ui_text(loc, "settings.guide.mnemonicColumn", "Input command");
    let hdr_out = loc_cat.ui_text(loc, "settings.guide.outputColumn", "Output");
    let hdr_name = loc_cat.ui_text(loc, "greek.guide.name", "Letter name");
    let hdr_uni = loc_cat.ui_text(loc, "settings.guide.unicodeColumn", "Unicode");

    let mut cmd_w = 114.0f32.max(
        canvas
            .measure_line(hdr_cmd, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0,
    );
    let out_w = 56.0f32.max(
        canvas
            .measure_line(hdr_out, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0,
    );
    let uni_w = 78.0f32.max(
        canvas
            .measure_line(hdr_uni, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0,
    );
    let mut name_w = canvas
        .measure_line(hdr_name, FONT_UI, 11.6, FontWeightKind::SemiBold)?
        .0
        + 8.0;

    let names: Vec<String> = entries
        .iter()
        .map(|(cmd, glyph)| {
            loc_cat
                .format_candidate(
                    &InputCandidate::new(glyph.clone(), Some(cmd.clone())),
                    prof,
                    loc,
                    style,
                )
                .annotation
                .unwrap_or_default()
        })
        .collect();
    for ((cmd, _), name) in entries.iter().zip(names.iter()) {
        let (cw, _) =
            canvas.measure_line(&format!("\\{cmd}"), FONT_MONO, 13.2, FontWeightKind::SemiBold)?;
        cmd_w = cmd_w.max(cw.ceil() + 10.0);
        if !name.is_empty() {
            let (nw, _) = canvas.measure_line(name, FONT_UI, 12.6, FontWeightKind::Regular)?;
            name_w = name_w.max(nw.ceil() + 12.0);
        }
    }

    let col_out_x = 8.0 + cmd_w + 6.0;
    let col_name_x = col_out_x + out_w + 6.0;
    let table_w = (col_name_x + name_w + 6.0 + uni_w + 8.0).max(base_w);
    let final_name_w = (table_w - col_name_x - uni_w - 14.0).max(name_w);
    let col_uni_x = table_w - uni_w - 8.0;

    let hdr_rc = RectF::xywh(t_left, cy, table_w, 27.0);
    if hdr_rc.bottom >= vp.top && hdr_rc.top <= vp.bottom {
        canvas.fill_rect(hdr_rc, pal.card_alt_bg, 0.0)?;
        canvas.fill_rect(
            RectF::xywh(t_left, cy + 26.0, table_w, 1.0),
            pal.divider,
            0.0,
        )?;
        canvas.draw_line_text(
            hdr_cmd,
            RectF::xywh(t_left + 8.0, cy, cmd_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
        canvas.draw_line_text(
            hdr_out,
            RectF::xywh(t_left + col_out_x, cy, out_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
        canvas.draw_line_text(
            hdr_name,
            RectF::xywh(t_left + col_name_x, cy, final_name_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
        canvas.draw_line_text(
            hdr_uni,
            RectF::xywh(t_left + col_uni_x, cy, uni_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
    }
    cy += 27.0;

    let row_h = 30.0;
    for (i, ((cmd, glyph), name)) in entries.iter().zip(names.iter()).enumerate() {
        if cy + row_h >= vp.top && cy <= vp.bottom {
            if i % 2 == 1 {
                canvas.fill_rect(RectF::xywh(t_left, cy, table_w, row_h), pal.card_alt_bg, 0.0)?;
            }
            canvas.draw_line_text(
                &format!("\\{cmd}"),
                RectF::xywh(t_left + 8.0, cy, cmd_w, row_h),
                FONT_MONO,
                13.2,
                FontWeightKind::SemiBold,
                pal.text_primary,
                true,
                true,
            )?;
            canvas.draw_line_text(
                glyph,
                RectF::xywh(t_left + col_out_x, cy, out_w, row_h),
                FONT_UI,
                17.0,
                FontWeightKind::SemiBold,
                pal.text_primary,
                true,
                true,
            )?;
            canvas.draw_line_text(
                name,
                RectF::xywh(t_left + col_name_x, cy, final_name_w, row_h),
                FONT_UI,
                12.6,
                FontWeightKind::Regular,
                pal.text_secondary,
                true,
                true,
            )?;
            let cp = glyph
                .chars()
                .next()
                .map(|c| format!("U+{:04X}", c as u32))
                .unwrap_or_default();
            canvas.draw_line_text(
                &cp,
                RectF::xywh(t_left + col_uni_x, cy, uni_w, row_h),
                FONT_MONO,
                13.2,
                FontWeightKind::Regular,
                pal.text_tertiary,
                true,
                true,
            )?;
        }
        cy += row_h;
    }

    let content_w = if table_w > base_w + 0.5 {
        table_w + 26.0
    } else {
        vp.width()
    };
    Ok(((cy - (vp.top - scroll_y)) + 10.0, content_w))
}

fn paint_global_symbol_guide_body(
    canvas: &mut D2dCanvas,
    state: &AppState,
    pal: &SettingsPalette,
    vp: RectF,
    scroll_y: f32,
    scroll_x: f32,
    is_math: bool,
) -> Result<(f32, f32)> {
    let loc = state.locale_id();
    let loc_cat = LocalizationCatalog::global();
    let en_prof = ProfileCatalog::global().get("en");
    let left = vp.left + 12.0;
    let base_w = (vp.width() - 26.0).max(160.0);
    let t_left = left - scroll_x;
    let mut cy = vp.top + 10.0 - scroll_y;

    let intro = loc_cat.ui_text(
        loc,
        if is_math {
            "settings.stem.detail"
        } else {
            "settings.special.detail"
        },
        "",
    );
    cy += canvas.draw_spaced_wrapped_text(
        intro,
        left,
        cy,
        base_w,
        FONT_UI,
        12.4,
        1.45,
        FontWeightKind::Regular,
        pal.text_secondary,
    )? + 10.0;

    let list = if is_math {
        InputGuideCatalog::math_mappings()
    } else {
        InputGuideCatalog::special_mappings()
    };

    let hdr_key = loc_cat.ui_text(loc, "settings.guide.keyColumn", "Keys");
    let hdr_out = loc_cat.ui_text(loc, "settings.guide.outputColumn", "Output");
    let hdr_sym = loc_cat.ui_text(loc, "settings.guide.symbolNameColumn", "Symbol name");

    let mut key_w = 106.0f32.max(
        canvas
            .measure_line(hdr_key, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0,
    );
    let out_w = 66.0f32.max(
        canvas
            .measure_line(hdr_out, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0,
    );
    let mut sym_w = canvas
        .measure_line(hdr_sym, FONT_UI, 11.6, FontWeightKind::SemiBold)?
        .0
        + 8.0;

    let annotations: Vec<String> = list
        .iter()
        .map(|m| {
            loc_cat
                .format_candidate(
                    &InputCandidate::new(m.output.clone(), None),
                    en_prof,
                    loc,
                    GreekMnemonicStyle::English,
                )
                .annotation
                .unwrap_or_default()
        })
        .collect();
    for (m, ann) in list.iter().zip(annotations.iter()) {
        let (kw, _) = canvas.measure_line(&m.keys, FONT_MONO, 13.0, FontWeightKind::SemiBold)?;
        key_w = key_w.max(kw.ceil() + 10.0);
        if !ann.is_empty() {
            let (aw, _) = canvas.measure_line(ann, FONT_UI, 12.6, FontWeightKind::Regular)?;
            sym_w = sym_w.max(aw.ceil() + 12.0);
        }
    }

    let col_out_x = 8.0 + key_w + 6.0;
    let col_sym_x = col_out_x + out_w + 6.0;
    let table_w = (col_sym_x + sym_w + 8.0).max(base_w);
    let final_sym_w = (table_w - col_sym_x - 8.0).max(sym_w);

    let hdr_rc = RectF::xywh(t_left, cy, table_w, 27.0);
    if hdr_rc.bottom >= vp.top && hdr_rc.top <= vp.bottom {
        canvas.fill_rect(hdr_rc, pal.card_alt_bg, 0.0)?;
        canvas.fill_rect(
            RectF::xywh(t_left, cy + 26.0, table_w, 1.0),
            pal.divider,
            0.0,
        )?;
        canvas.draw_line_text(
            hdr_key,
            RectF::xywh(t_left + 8.0, cy, key_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
        canvas.draw_line_text(
            hdr_out,
            RectF::xywh(t_left + col_out_x, cy, out_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
        canvas.draw_line_text(
            hdr_sym,
            RectF::xywh(t_left + col_sym_x, cy, final_sym_w, 27.0),
            FONT_UI,
            11.6,
            FontWeightKind::SemiBold,
            pal.text_secondary,
            true,
            true,
        )?;
    }
    cy += 27.0;

    let row_h = 30.0;
    for (i, (m, ann)) in list.iter().zip(annotations.iter()).enumerate() {
        if cy + row_h >= vp.top && cy <= vp.bottom {
            if i % 2 == 1 {
                canvas.fill_rect(RectF::xywh(t_left, cy, table_w, row_h), pal.card_alt_bg, 0.0)?;
            }
            canvas.draw_line_text(
                &m.keys,
                RectF::xywh(t_left + 8.0, cy, key_w, row_h),
                FONT_MONO,
                13.0,
                FontWeightKind::SemiBold,
                pal.text_primary,
                true,
                true,
            )?;
            canvas.draw_line_text(
                &visible_glyph(&m.output),
                RectF::xywh(t_left + col_out_x, cy, out_w, row_h),
                FONT_UI,
                16.5,
                FontWeightKind::SemiBold,
                pal.text_primary,
                true,
                true,
            )?;
            canvas.draw_line_text(
                ann,
                RectF::xywh(t_left + col_sym_x, cy, final_sym_w, row_h),
                FONT_UI,
                12.6,
                FontWeightKind::Regular,
                pal.text_secondary,
                true,
                true,
            )?;
        }
        cy += row_h;
    }

    if !is_math {
        let note = loc_cat.ui_text(loc, "settings.guide.numeroNote", "");
        cy += 8.0
            + canvas.draw_spaced_wrapped_text(
                note,
                left,
                cy + 8.0,
                base_w,
                FONT_UI,
                12.0,
                1.45,
                FontWeightKind::Regular,
                pal.text_tertiary,
            )?;
    }

    let content_w = if table_w > base_w + 0.5 {
        table_w + 26.0
    } else {
        vp.width()
    };
    Ok(((cy - (vp.top - scroll_y)) + 10.0, content_w))
}

fn paint_extended_guide_body(
    canvas: &mut D2dCanvas,
    state: &AppState,
    pal: &SettingsPalette,
    vp: RectF,
    scroll_y: f32,
    scroll_x: f32,
) -> Result<(f32, f32)> {
    let ext_cat = ExtendedCharactersCatalog::global();
    let loc = state.locale_id();
    let loc_cat = LocalizationCatalog::global();
    let labels = ext_cat.guide_locale_labels(loc);
    let doc = cached_extended_guide();

    let left = vp.left + 10.0;
    let base_w = (vp.width() - 22.0).max(200.0);
    let t_left = left - scroll_x;
    let mut cy = vp.top + 8.0 - scroll_y;

    if !labels.notice.is_empty() {
        cy += canvas.draw_spaced_wrapped_text(
            &labels.notice,
            left,
            cy,
            base_w,
            FONT_UI,
            12.0,
            1.45,
            FontWeightKind::Regular,
            pal.text_secondary,
        )? + 10.0;
    }

    let Some(chapter) = doc.chapters.get(
        state
            .extended_guide_chapter_index
            .min(doc.chapters.len().saturating_sub(1)),
    ) else {
        return Ok((40.0, vp.width()));
    };

    let all_fields: Vec<_> = chapter
        .rows
        .iter()
        .map(|r| ext_cat.row_view(&r.candidate, loc))
        .collect();
    let show_langs = all_fields.iter().any(|f| !f.common_languages.is_empty());
    let show_notes = all_fields.iter().any(|f| !f.note.is_empty());
    let show_ex = all_fields.iter().any(|f| !f.example.is_empty());
    let is_hub = chapter.id.starts_with("hub.");

    let mut cols: Vec<(&str, f32)> = vec![
        (
            loc_cat.ui_text(loc, "settings.guide.keyColumn", "Keys"),
            if is_hub { 1.45 } else { 1.05 },
        ),
        (
            if labels.character_column.is_empty() {
                "Char"
            } else {
                labels.character_column.as_str()
            },
            0.65,
        ),
        (
            if labels.name_column.is_empty() {
                "Name"
            } else {
                labels.name_column.as_str()
            },
            2.15,
        ),
    ];
    if show_langs {
        cols.push((
            if labels.languages_column.is_empty() {
                "Languages"
            } else {
                labels.languages_column.as_str()
            },
            1.85,
        ));
    }
    if show_notes {
        cols.push((
            if labels.note_column.is_empty() {
                "Notes"
            } else {
                labels.note_column.as_str()
            },
            2.35,
        ));
    }
    if show_ex {
        cols.push((
            if labels.example_column.is_empty() {
                "Examples"
            } else {
                labels.example_column.as_str()
            },
            1.75,
        ));
    }

    let start = state.extended_guide_page_index * 40;
    let end = (start + 40).min(chapter.rows.len());

    let gap = 7.0;
    let total_weight: f32 = cols.iter().map(|c| c.1).sum();
    let usable = (base_w - 14.0 - gap * ((cols.len() - 1) as f32)).max(100.0);
    let mut col_widths: Vec<f32> = Vec::with_capacity(cols.len());
    for &(title, w) in &cols {
        let base_cw = (usable * (w / total_weight)).floor();
        let (hw, _) = canvas.measure_line(title, FONT_UI, 11.5, FontWeightKind::SemiBold)?;
        col_widths.push(base_cw.max(hw.ceil() + 10.0));
    }

    // Measure natural widths of every cell on the current page so long examples/notes
    // expand horizontally and become reachable via the horizontal scrollbar.
    let page_inputs: Vec<String> = (start..end)
        .map(|idx| {
            let row = &chapter.rows[idx];
            if let Some((_, hub_id)) = row.input.split_once(" → ") {
                format!("` → {}", ext_cat.hub_title(hub_id, loc))
            } else {
                row.input.clone()
            }
        })
        .collect();
    for (local_i, idx) in (start..end).enumerate() {
        let fields = &all_fields[idx];
        let mut c_idx = 0;
        let (iw, _) =
            canvas.measure_line(&page_inputs[local_i], FONT_MONO, 12.2, FontWeightKind::Medium)?;
        col_widths[c_idx] = col_widths[c_idx].max(iw.ceil() + 10.0);
        c_idx += 1;

        let (gw, _) =
            canvas.measure_line(&fields.glyph, FONT_UI, 16.5, FontWeightKind::SemiBold)?;
        col_widths[c_idx] = col_widths[c_idx].max(gw.ceil() + 14.0);
        c_idx += 1;

        let (nw, _) =
            canvas.measure_line(&fields.name, FONT_UI, 12.3, FontWeightKind::Regular)?;
        col_widths[c_idx] = col_widths[c_idx].max(nw.ceil() + 12.0);
        c_idx += 1;

        if show_langs {
            let (lw, _) = canvas.measure_line(
                &fields.common_languages,
                FONT_UI,
                12.0,
                FontWeightKind::Regular,
            )?;
            col_widths[c_idx] = col_widths[c_idx].max(lw.ceil() + 12.0);
            c_idx += 1;
        }
        if show_notes {
            let (mw, _) =
                canvas.measure_line(&fields.note, FONT_UI, 12.0, FontWeightKind::Regular)?;
            col_widths[c_idx] = col_widths[c_idx].max(mw.ceil() + 12.0);
            c_idx += 1;
        }
        if show_ex {
            let (ew, _) =
                canvas.measure_line(&fields.example, FONT_UI, 12.0, FontWeightKind::Regular)?;
            col_widths[c_idx] = col_widths[c_idx].max(ew.ceil() + 12.0);
        }
    }

    let mut col_xs = Vec::with_capacity(cols.len());
    let mut acc_x = t_left + 7.0;
    for (&(title, _), &cw) in cols.iter().zip(col_widths.iter()) {
        col_xs.push((title, acc_x, cw));
        acc_x += cw + gap;
    }
    let table_w = (acc_x - gap - t_left + 7.0).max(base_w);

    let hdr_rc = RectF::xywh(t_left, cy, table_w, 27.0);
    if hdr_rc.bottom >= vp.top && hdr_rc.top <= vp.bottom {
        canvas.fill_rect(hdr_rc, pal.card_alt_bg, 0.0)?;
        canvas.fill_rect(
            RectF::xywh(t_left, cy + 26.0, table_w, 1.0),
            pal.divider,
            0.0,
        )?;
        for &(title, cx, cw) in &col_xs {
            canvas.draw_line_text(
                title,
                RectF::xywh(cx, cy, cw, 27.0),
                FONT_UI,
                11.5,
                FontWeightKind::SemiBold,
                pal.text_secondary,
                true,
                true,
            )?;
        }
    }
    cy += 27.0;

    let row_h = 30.0;
    for (local_i, idx) in (start..end).enumerate() {
        let fields = &all_fields[idx];
        if cy + row_h >= vp.top && cy <= vp.bottom {
            if idx % 2 == 1 {
                canvas.fill_rect(RectF::xywh(t_left, cy, table_w, row_h), pal.card_alt_bg, 0.0)?;
            }

            let mut c_idx = 0;
            canvas.draw_line_text(
                &page_inputs[local_i],
                RectF::xywh(col_xs[c_idx].1, cy, col_xs[c_idx].2, row_h),
                FONT_MONO,
                12.2,
                FontWeightKind::Medium,
                pal.text_primary,
                true,
                true,
            )?;
            c_idx += 1;

            canvas.draw_guide_preview_glyph(
                &fields.glyph,
                fields.preview_style,
                RectF::xywh(col_xs[c_idx].1, cy, col_xs[c_idx].2, row_h),
                16.5,
                pal.text_primary,
            )?;
            c_idx += 1;

            canvas.draw_line_text(
                &fields.name,
                RectF::xywh(col_xs[c_idx].1, cy, col_xs[c_idx].2, row_h),
                FONT_UI,
                12.3,
                FontWeightKind::Regular,
                pal.text_secondary,
                true,
                true,
            )?;
            c_idx += 1;

            if show_langs {
                canvas.draw_line_text(
                    &fields.common_languages,
                    RectF::xywh(col_xs[c_idx].1, cy, col_xs[c_idx].2, row_h),
                    FONT_UI,
                    12.0,
                    FontWeightKind::Regular,
                    pal.text_secondary,
                    true,
                    true,
                )?;
                c_idx += 1;
            }
            if show_notes {
                canvas.draw_line_text(
                    &fields.note,
                    RectF::xywh(col_xs[c_idx].1, cy, col_xs[c_idx].2, row_h),
                    FONT_UI,
                    12.0,
                    FontWeightKind::Regular,
                    pal.text_secondary,
                    true,
                    true,
                )?;
                c_idx += 1;
            }
            if show_ex {
                canvas.draw_line_text(
                    &fields.example,
                    RectF::xywh(col_xs[c_idx].1, cy, col_xs[c_idx].2, row_h),
                    FONT_UI,
                    12.0,
                    FontWeightKind::Regular,
                    pal.text_secondary,
                    true,
                    true,
                )?;
            }
        }
        cy += row_h;
    }

    let content_w = if table_w > base_w + 0.5 {
        table_w + 22.0
    } else {
        vp.width()
    };
    Ok(((cy - (vp.top - scroll_y)) + 10.0, content_w))
}

// ============================================================================
// PAGE 4: DISPLAY & ABOUT (Merged Display Language + About/License, No Diagnostics)
// ============================================================================

fn paint_display_about_page(
    canvas: &mut D2dCanvas,
    state: &mut AppState,
    pal: &SettingsPalette,
    area: RectF,
) -> Result<()> {
    let mut y = paint_page_header(
        canvas,
        state,
        pal,
        area,
        "settings.page.displayAndAbout",
        "settings.displayLanguage.detail",
    )?;

    let loc = state.locale_id().to_string();
    let is_english = loc.starts_with("en");
    if state.about_did_init_locale.as_deref() != Some(loc.as_str()) {
        state.about_did_init_locale = Some(loc.clone());
        state.about_shows_reference = !is_english;
    }

    // Section 1: Display Language compact flat row
    canvas.fill_rect(RectF::xywh(area.left, y, area.width(), 1.0), pal.divider, 0.0)?;
    y += 10.0;

    let cur_sel = state.current_display_language_selection_id();
    let cur_label = if cur_sel == "system" {
        state
            .ui_text("uiLanguage.system", "Follow System")
            .to_string()
    } else {
        plurikeys_core::DisplayLocaleRegistry::find(&cur_sel)
            .map(|l| l.native_name.to_string())
            .unwrap_or(cur_sel)
    };
    let resolved = state.display_locale();

    let drop_w = (area.width() * 0.44).clamp(210.0, 290.0);
    let label_w = (area.width() - drop_w - 14.0).max(120.0);
    canvas.draw_line_text(
        state.ui_text("settings.displayLanguage.interfaceSection", "Interface Language"),
        RectF::xywh(area.left, y, label_w, 18.0),
        FONT_UI,
        13.0,
        FontWeightKind::SemiBold,
        pal.text_primary,
        true,
        true,
    )?;
    let imm_line = format!(
        "{} · {} ({})",
        state.ui_text("settings.displayLanguage.immediate", "Changes apply immediately"),
        resolved.native_name,
        resolved.id
    );
    canvas.draw_line_text(
        &imm_line,
        RectF::xywh(area.left, y + 19.0, label_w, 16.0),
        FONT_UI,
        11.2,
        FontWeightKind::Regular,
        pal.text_secondary,
        true,
        true,
    )?;
    paint_dropdown_button(
        canvas,
        state,
        pal,
        RectF::xywh(area.right - drop_w, y + 4.0, drop_w, 28.0),
        &cur_label,
        PopupKind::DisplayLanguage,
    )?;
    y += 46.0;

    canvas.fill_rect(RectF::xywh(area.left, y, area.width(), 1.0), pal.divider, 0.0)?;
    y += 12.0;

    // Section 2: Compact About & Acknowledgements (zero Diagnostics button)
    let version_title = "PluriKeys 1.0.0";
    let (vw, _) = canvas.measure_line(version_title, FONT_UI, 15.0, FontWeightKind::SemiBold)?;
    canvas.draw_line_text(
        version_title,
        RectF::xywh(area.left, y, vw + 6.0, 22.0),
        FONT_UI,
        15.0,
        FontWeightKind::SemiBold,
        pal.text_primary,
        false,
        true,
    )?;
    let build_lbl = format!(
        "{} 1.0.0 · Windows TSF (x64 + x86 Static MSVC CRT)",
        state.ui_text("about.build", "Build")
    );
    canvas.draw_line_text(
        &build_lbl,
        RectF::new(area.left + vw + 14.0, y + 1.0, area.right, y + 22.0),
        FONT_UI,
        11.5,
        FontWeightKind::Regular,
        pal.text_secondary,
        true,
        true,
    )?;
    y += 26.0;

    let ack_body = state.ui_text("about.acknowledgements.text", "");
    let ack_h = canvas.draw_spaced_wrapped_text(
        ack_body,
        area.left,
        y,
        area.width(),
        FONT_UI,
        11.8,
        1.45,
        FontWeightKind::Regular,
        pal.text_secondary,
    )?;
    y += ack_h + 12.0;

    // Section 3: Software License with Underline Pivot Tabs + Scrollable Text
    let lic_title = state.ui_text("about.license", "Software License");
    canvas.draw_line_text(
        lic_title,
        RectF::xywh(area.left, y + 2.0, 220.0, 24.0),
        FONT_UI,
        12.5,
        FontWeightKind::SemiBold,
        pal.text_primary,
        true,
        true,
    )?;

    let win_ui_loc = LocalizationCatalog::windows_ui_locale(&loc);
    let has_ref_translation = !is_english && win_ui_loc == "zh-Hans";
    if has_ref_translation {
        let ref_lbl = state
            .ui_text("about.license.reference", "Reference translation")
            .to_string();
        let orig_lbl = "English Original";
        let (rw, _) = canvas.measure_line(&ref_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
        let (ow, _) = canvas.measure_line(orig_lbl, FONT_UI, 12.0, FontWeightKind::SemiBold)?;
        let w_ref = (rw + 16.0).min(220.0);
        let w_orig = (ow + 16.0).min(150.0);
        let tx = area.right - w_ref - w_orig - 6.0;
        paint_pivot_tab(
            canvas,
            state,
            pal,
            RectF::xywh(tx, y, w_ref, 26.0),
            &ref_lbl,
            state.about_shows_reference,
            UiAction::SetAboutShowReference(true),
        )?;
        paint_pivot_tab(
            canvas,
            state,
            pal,
            RectF::xywh(tx + w_ref + 6.0, y, w_orig, 26.0),
            orig_lbl,
            !state.about_shows_reference,
            UiAction::SetAboutShowReference(false),
        )?;
    }
    y += 28.0;

    let disclaimer_h = if has_ref_translation && state.about_shows_reference {
        20.0
    } else {
        0.0
    };
    let lic_box = RectF::new(
        area.left,
        y,
        area.right,
        (area.bottom - disclaimer_h).max(y + 60.0),
    );
    canvas.card(lic_box, pal.card_alt_bg, pal.border, 4.0)?;

    let vp = RectF::new(
        lic_box.left + 1.0,
        lic_box.top + 1.0,
        lic_box.right - 1.0,
        lic_box.bottom - 1.0,
    );
    let lic_text = build_license_text(
        win_ui_loc,
        has_ref_translation && state.about_shows_reference,
    );

    push_clip(canvas, vp);
    let lic_left = vp.left + 18.0;
    let lic_w = (vp.width() - 40.0).max(160.0);
    let mut ly = vp.top + 14.0 - state.primary_scroll;
    for block in lic_text.split("\n\n").filter(|b| !b.trim().is_empty()) {
        if let Some((heading, rest)) = block.split_once('\n') {
            ly += canvas.draw_spaced_wrapped_text(
                heading.trim(),
                lic_left,
                ly,
                lic_w,
                FONT_UI,
                12.2,
                1.4,
                FontWeightKind::SemiBold,
                pal.text_primary,
            )? + 4.0;
            ly += canvas.draw_spaced_wrapped_text(
                rest.trim(),
                lic_left,
                ly,
                lic_w,
                FONT_UI,
                11.8,
                1.55,
                FontWeightKind::Regular,
                pal.text_secondary,
            )? + 12.0;
        } else {
            ly += canvas.draw_spaced_wrapped_text(
                block.trim(),
                lic_left,
                ly,
                lic_w,
                FONT_UI,
                11.8,
                1.55,
                FontWeightKind::Regular,
                pal.text_primary,
            )? + 12.0;
        }
    }
    pop_clip(canvas);

    let content_h = (ly - (vp.top - state.primary_scroll)) + 10.0;
    state.primary_scroll_area = Some(ScrollArea {
        viewport: vp,
        content_height: content_h,
        content_width: 0.0,
    });
    let clamped = state
        .primary_scroll
        .clamp(0.0, (content_h - vp.height()).max(0.0));
    paint_scrollbar(canvas, state, pal, vp, content_h, clamped, false)?;

    if disclaimer_h > 0.0 {
        let disc = state.ui_text(
            "about.license.disclaimer",
            "Unofficial reference translation. In case of discrepancy, the English original controls.",
        );
        canvas.draw_line_text(
            disc,
            RectF::xywh(area.left, lic_box.bottom + 2.0, area.width(), 18.0),
            FONT_UI,
            10.5,
            FontWeightKind::Regular,
            pal.text_tertiary,
            true,
            true,
        )?;
    }
    Ok(())
}

fn build_license_text(win_ui_loc: &str, show_ref: bool) -> &'static str {
    if show_ref && win_ui_loc == "zh-Hans" {
        "PluriKeys for Windows (TSF) — MIT 许可证\n\
Copyright (c) 2026 PluriKeys Project。本软件及其 Windows TSF 输入法引擎与设置中心均遵循 MIT 许可证开源发布。在保留版权声明与许可声明的前提下，您可以自由使用、复制、修改、合并、发布、分发和再授权本软件；本软件按“原样”提供，不附带任何明示或暗示担保。\n\n\
PluriKeys Core / Microsoft PowerToys Quick Accent — MIT 许可证\n\
语言配置数据、排版审校规则及精选 Quick Accent 字符映射在保留版权声明的前提下遵循 MIT 许可证授权使用。\n\n\
Unicode CLDR — Unicode License v3\n\
多语种货币名称与字符本地化注释衍生自 Unicode CLDR 数据集（Copyright © 1991-2026 Unicode, Inc.）。\n\n\
FiraGO · IBM Plex Sans TC/JP · Frex Sans GB · Noto Sans Math/Symbols — SIL Open Font License 1.1\n\
内置无衬线黑体与扩展符号字库遵循 SIL 开源字体许可证 1.1 版分发，仅在输入法与设置中心进程内私有加载，不修改系统字体目录。"
    } else {
        "PluriKeys for Windows (TSF) — MIT License\n\
Copyright (c) 2026 PluriKeys Project. Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, subject to the MIT License conditions. THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND.\n\n\
PluriKeys Reference Engine & Microsoft PowerToys / Quick Accent — MIT License\n\
Selected Quick Accent mapping data and PluriKeys 2.0-R1 core linguistic tables are included with attribution under the MIT License.\n\n\
Unicode CLDR — Unicode License v3\n\
Localized currency names and character annotations are derived from Unicode CLDR (Copyright © 1991-2026 Unicode, Inc.).\n\n\
FiraGO · IBM Plex Sans TC/JP · Frex Sans GB · Noto Sans Math/Symbols — SIL Open Font License 1.1\n\
Bundled sans-serif CJK and multilingual symbol fonts are redistributed under the SIL OFL 1.1 and loaded privately in-process via DirectWrite without modifying Windows system fonts."
    }
}
