// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use anyhow::Result;
use plurikeys_core::LocalizationCatalog;

use crate::d2d::{D2dCanvas, FontWeightKind, RectF};
use crate::state::{AppState, PopupKind, ScrollArea, UiAction};
use crate::theme::SettingsPalette;

use super::widgets::{
    paint_dropdown_button, paint_pivot_tab, paint_scrollbar, pop_clip, push_clip,
};
use super::{FONT_UI, paint_page_header};

pub(super) fn paint_display_about_page(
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
    let version_title = concat!("PluriKeys ", env!("CARGO_PKG_VERSION"));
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
        "{} {} · Windows TSF (x64 + x86 Static MSVC CRT)",
        state.ui_text("about.build", "Build"),
        env!("CARGO_PKG_VERSION")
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
    let has_ref_translation = !is_english && (win_ui_loc == "zh-Hans" || win_ui_loc == "zh-Hant");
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
Copyright (c) 2026 PluriKeys Project。本软件及其 Windows TSF 输入法引擎与设置中心均遵循 MIT 许可证开源发布。在保留版权声明与许可声明的前提下，您可以自由使用、复制、修改、合并、发布、分发和再授权本软件；本软件按「原样」提供，不附带任何明示或暗示担保。\n\n\
PluriKeys Core / Microsoft PowerToys Quick Accent — MIT 许可证\n\
语言配置数据、排版审校规则及精选 Quick Accent 字符映射在保留版权声明的前提下遵循 MIT 许可证授权使用。\n\n\
Unicode CLDR — Unicode License v3\n\
多语种货币名称与字符多语注释衍生自 Unicode CLDR 数据集（Copyright © 1991-2026 Unicode, Inc.）。\n\n\
FiraGO · IBM Plex Sans TC/JP · Frex Sans GB · Noto Sans Math/Symbols — SIL Open Font License 1.1\n\
内置无衬线黑体与扩展符号字库遵循 SIL 开源字体许可证 1.1 版分发，仅在输入法与设置中心进程内私有加载，不修改系统字体目录。"
    } else if show_ref && win_ui_loc == "zh-Hant" {
        "PluriKeys for Windows (TSF) — MIT 授權條款\n\
Copyright (c) 2026 PluriKeys Project。本軟體及其 Windows TSF 輸入法引擎與設定中心均遵循 MIT 授權條款開源發布。在保留版權聲明與授權聲明的前提下，您可以自由使用、複製、修改、合併、發布、分發與再授權本軟體；本軟體依「現狀」提供，不附帶任何明示或默示擔保。\n\n\
PluriKeys Core / Microsoft PowerToys Quick Accent — MIT 授權條款\n\
語言設定資料、排版審校規則及精選 Quick Accent 字元對應在保留版權聲明的前提下遵循 MIT 授權條款授權使用。\n\n\
Unicode CLDR — Unicode License v3\n\
多語種貨幣名稱與字元多語註釋衍生自 Unicode CLDR 資料集（Copyright © 1991-2026 Unicode, Inc.）。\n\n\
FiraGO · IBM Plex Sans TC/JP · Frex Sans GB · Noto Sans Math/Symbols — SIL Open Font License 1.1\n\
內建無襯線黑體與擴充符號字型遵循 SIL 開放字型授權條款 1.1 版分發，僅在輸入法與設定中心進程內私有載入，不修改系統字型目錄。"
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
