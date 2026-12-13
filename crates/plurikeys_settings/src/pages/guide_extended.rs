// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use plurikeys_core::{ExtendedCharactersCatalog, LocalizationCatalog};

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, cached_extended_guide};
use crate::theme::SettingsPalette;
use super::{FONT_MONO, FONT_UI};

pub(super) fn paint_extended_guide_body(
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
