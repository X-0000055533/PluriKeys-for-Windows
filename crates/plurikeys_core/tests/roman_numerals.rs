#![allow(clippy::field_reassign_with_default)]
// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use plurikeys_core::{
    DeliveredKey, ExtendedCharactersCatalog, InputGuideCatalog, LocalizationCatalog,
    PanelPresentation, PluriKeysConfig, PluriKeysSession, TextEffect,
};

fn key_text(s: &str) -> DeliveredKey {
    DeliveredKey::Text {
        text: s.to_string(),
        uppercase: false,
        symbol_key: None,
        caps_lock: false,
    }
}

fn roman_test_session(ui_locale: &str, active_lang: &str) -> PluriKeysSession {
    let mut cfg = PluriKeysConfig::default();
    cfg.active_language = active_lang.to_string();
    cfg.enabled_languages = vec![active_lang.to_string()];
    cfg.ui_locale = ui_locale.to_string();
    cfg.roman_numerals_enabled = true;
    PluriKeysSession::new(cfg)
}

#[test]
fn format_roman_prefers_precomposed_and_standard_forms() {
    assert_eq!(PluriKeysSession::format_roman(1, true, true), "Ⅰ");
    assert_eq!(PluriKeysSession::format_roman(12, true, true), "Ⅻ");
    assert_eq!(PluriKeysSession::format_roman(12, true, false), "ⅻ");
    assert_eq!(PluriKeysSession::format_roman(14, true, true), "ⅩⅣ");
    assert_eq!(PluriKeysSession::format_roman(2026, true, true), "ⅯⅯⅩⅩⅥ");
    assert_eq!(PluriKeysSession::format_roman(2026, true, false), "ⅿⅿⅹⅹⅵ");
    assert_eq!(PluriKeysSession::format_roman(2026, false, true), "MMXXVI");
    assert_eq!(PluriKeysSession::format_roman(2026, false, false), "mmxxvi");
    assert_eq!(PluriKeysSession::format_roman(3999, true, true), "ⅯⅯⅯⅭⅯⅩⅭⅨ");
    assert_eq!(PluriKeysSession::format_roman(0, true, true), "");
    assert_eq!(PluriKeysSession::format_roman(4000, true, true), "");
}

#[test]
fn pipe_enters_passive_roman_mode_and_converts_digits() {
    let mut s = roman_test_session("zh-Hans", "en");
    let d0 = s.handle_key(key_text("|"));
    assert!(d0.consumed);
    assert_eq!(d0.effects, vec![TextEffect::Mark("|".to_string())]);
    match s.panel_presentation() {
        Some(PanelPresentation::Standard(view)) => {
            assert!(view.rows.is_empty());
            assert_eq!(view.notice.as_deref(), Some("已进入罗马数字输入模式"));
        }
        other => panic!("expected notice panel, got {other:?}"),
    }
    for ch in ["2", "0", "2", "6"] {
        assert!(s.handle_key(key_text(ch)).consumed);
    }
    match s.panel_presentation() {
        Some(PanelPresentation::Standard(view)) => {
            assert_eq!(view.rows.len(), 4);
            assert_eq!(view.rows[0].glyph, "ⅯⅯⅩⅩⅥ");
            assert_eq!(view.rows[1].glyph, "ⅿⅿⅹⅹⅵ");
            assert_eq!(view.rows[2].glyph, "MMXXVI");
            assert_eq!(view.rows[3].glyph, "mmxxvi");
            assert_eq!(
                view.rows[0].annotation.as_deref(),
                Some("[Unicode] · Uppercase Roman numeral · 大写罗马字母 2026")
            );
            assert_eq!(
                view.rows[2].annotation.as_deref(),
                Some("[ASCII] · Uppercase Roman numeral · 大写罗马字母 2026")
            );
        }
        other => panic!("expected 4-row Roman panel, got {other:?}"),
    }
    assert!(s.handle_key(DeliveredKey::Backspace).consumed);
    match s.panel_presentation() {
        Some(PanelPresentation::Standard(view)) => assert_eq!(view.rows[0].glyph, "ⅭⅭⅡ"),
        other => panic!("expected updated Roman panel, got {other:?}"),
    }
}

#[test]
fn pipe_passes_through_space_when_empty() {
    let mut s = roman_test_session("en-US", "en");
    let _ = s.handle_key(key_text("|"));
    let sp = s.handle_key(DeliveredKey::Space);
    assert!(!sp.consumed);
    assert_eq!(sp.effects, vec![TextEffect::Commit("|".to_string())]);
}

#[test]
fn extended_catalog_and_guide_include_all_41_roman_numerals() {
    let ext = ExtendedCharactersCatalog::global();
    let roman_hub = ext.characters_in_hub("hub.math.roman");
    assert_eq!(roman_hub.len(), 41);
    assert!(roman_hub.iter().any(|item| item.id == "Roman/2184" && item.display == "ↄ"));
    assert_eq!(
        LocalizationCatalog::global().symbol_set_name("Roman", "zh-Hans"),
        "罗马数字"
    );
    assert!(!InputGuideCatalog::roman_mappings().is_empty());
}
