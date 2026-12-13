// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use plurikeys_core::{CycleChoice, EXTENDED_CHARACTERS_ID};

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, ScrollArea, UiAction};
use crate::theme::SettingsPalette;

use super::widgets::{
    color_alpha, paint_fluent_button, paint_scrollbar, pop_clip, push_clip,
};
use super::FONT_UI;
use super::paint_page_header;

pub(super) fn paint_languages_page(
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
