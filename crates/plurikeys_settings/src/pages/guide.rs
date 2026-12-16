// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use plurikeys_core::{
    ExtendedCharactersCatalog, GreekMnemonicStyle, InputCandidate, InputGuideCatalog,
    LocalizationCatalog, ProfileCatalog, visible_glyph,
};

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, PopupKind, ScrollArea, UiAction, cached_extended_guide};
use crate::theme::SettingsPalette;

use super::guide_extended::paint_extended_guide_body;
use super::widgets::{
    paint_dropdown_button, paint_fluent_button, paint_hscrollbar, paint_pivot_tab,
    paint_scrollbar, pop_clip, push_clip,
};
use super::{FONT_MONO, FONT_UI, paint_page_header};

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

pub(super) fn paint_guide_page(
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
        loc_cat.ui_text(loc, "settings.guide.romanMode", "Roman Numerals").to_string(),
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
            state.guide_mode,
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
    guide_mode: usize,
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
        match guide_mode {
            2 => "settings.stem.detail",
            4 => "settings.guide.romanIntro",
            _ => "settings.special.detail",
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

    let list = match guide_mode {
        2 => InputGuideCatalog::math_mappings(),
        4 => InputGuideCatalog::roman_mappings(),
        _ => InputGuideCatalog::special_mappings(),
    };

    let hdr_key = if guide_mode == 4 {
        loc_cat.ui_text(loc, "settings.guide.romanKeyColumn", "Keys (examples)")
    } else {
        loc_cat.ui_text(loc, "settings.guide.keyColumn", "Keys")
    };
    let hdr_out = loc_cat.ui_text(loc, "settings.guide.outputColumn", "Output");
    let hdr_sym = loc_cat.ui_text(loc, "settings.guide.symbolNameColumn", "Symbol name");

    let mut key_w = 106.0f32.max(
        canvas
            .measure_line(hdr_key, FONT_UI, 11.6, FontWeightKind::SemiBold)?
            .0
            + 8.0,
    );
    let mut out_w = (if guide_mode == 4 { 112.0f32 } else { 66.0f32 }).max(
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
            if guide_mode == 4 {
                {
                    let mut parts = m.source_hint.as_deref().unwrap_or("").split('|');
                    let digits = parts.next().unwrap_or("");
                    let is_ascii = parts.next() == Some("a");
                    let uppercase = parts.next() != Some("l");
                    loc_cat.roman_caption(digits, is_ascii, uppercase, &state.config.active_language, loc)
                }
            } else {
                loc_cat
                    .format_candidate(&InputCandidate::new(m.output.clone(), None), en_prof, loc, GreekMnemonicStyle::English)
                    .annotation
                    .unwrap_or_default()
            }
        })
        .collect();
    for (m, ann) in list.iter().zip(annotations.iter()) {
        let (kw, _) = canvas.measure_line(&m.keys, FONT_MONO, 13.0, FontWeightKind::SemiBold)?;
        key_w = key_w.max(kw.ceil() + 10.0);
        if guide_mode == 4 {
            let (ow, _) = canvas.measure_line(&m.output, FONT_UI, 14.0, FontWeightKind::Regular)?;
            out_w = out_w.max(ow.ceil() + 12.0);
        }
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

    if guide_mode == 3 {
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
