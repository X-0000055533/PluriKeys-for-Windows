// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use plurikeys_core::{ExtendedCharactersCatalog, GreekMnemonicStyle, ProfileCatalog};

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, UiAction};
use crate::theme::SettingsPalette;

use super::widgets::{paint_compact_toggle_row, paint_radio_button};
use super::{FONT_UI, paint_page_header};

pub(super) fn paint_symbols_stem_page(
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

    let roman_title = state.ui_text("symbol.Roman", "Roman Numerals").to_string();
    let roman_detail = state.ui_text("settings.roman.cardDetail", "").to_string();
    y = paint_compact_toggle_row(
        canvas, state, pal, area.left, y, area.width(),
        &roman_title, "|4 → Ⅳ   |12 → Ⅻ   |2026 → ⅯⅯⅩⅩⅥ", &roman_detail,
        state.config.roman_numerals_enabled, !ext, UiAction::ToggleRomanNumerals,
    )?;

    canvas.fill_rect(RectF::xywh(area.left, y + 4.0, area.width(), 1.0), pal.divider, 0.0)?;
    Ok(())
}

// ============================================================================
// PAGE 3: INTERACTIVE INPUT GUIDE (Underline Pivot Tabs + High-Density Table)
// ============================================================================
