// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

mod about;
mod guide;
mod guide_extended;
mod languages;
mod symbols;
pub(super) mod widgets;

use anyhow::Result;
use plurikeys_core::{ExtendedCharactersCatalog, LocalizationCatalog};

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, SettingsPage, UiAction};
use crate::theme::SettingsPalette;

use self::about::paint_display_about_page;
use self::guide::paint_guide_page;
use self::languages::paint_languages_page;
use self::symbols::paint_symbols_stem_page;

pub use self::guide::extended_chapter_label;

pub(super) const FONT_UI: &str = "Segoe UI";
pub(super) const FONT_MONO: &str = "Consolas";
pub(super) const FONT_ICON: &str = "Segoe MDL2 Assets";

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
    let box_h = 134.0;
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
        (
            state.ui_text("symbol.Roman", "Roman Numerals"),
            !ext && state.config.roman_numerals_enabled,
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

pub(super) fn paint_page_header(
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
