#![allow(clippy::field_reassign_with_default)]
// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project
// Adapted from macOS CandidatePanelTests.swift (Tier 2) + Windows-specific plurikeys_core tests.

use plurikeys_core::{
    CtrlShiftEvent, CtrlShiftTracker, DeliveredKey, DisplayLocaleRegistry,
    ExtendedCharactersCatalog, GreekMnemonicStyle, InputCandidate, InterfaceLanguage,
    LocalizationCatalog, PluriKeysConfig, PluriKeysSession, ProfileCatalog, QuotePreviewStyle,
    ShortcutAction, ShortcutBinding, ShortcutPreferences, ShortcutValidationError,
    ShortcutValidator, visible_glyph,
};

// === Tier 2: Adapted CandidatePanelTests (data/formatting layer) ===

#[test]
fn dutch_and_german_high_single_quote_preview_styles() {
    let catalog = ProfileCatalog::global();
    let nl = catalog.get("nl");
    let de = catalog.get("de");

    assert_eq!(
        LocalizationCatalog::preview_style_for("‘", nl),
        QuotePreviewStyle::GermanClosingSingle
    );
    assert_eq!(
        LocalizationCatalog::preview_style_for("’", nl),
        QuotePreviewStyle::DutchClosingSingle
    );
    assert_eq!(
        LocalizationCatalog::preview_style_for("’", de),
        QuotePreviewStyle::Native
    );
    assert_eq!(
        LocalizationCatalog::preview_style_for("‘", de),
        QuotePreviewStyle::GermanClosingSingle
    );
}

#[test]
fn belarusian_ruble_preview_style_keeps_actual_br_output() {
    let catalog = ProfileCatalog::global();
    let be = catalog.get("be-Cyrl");
    let nl = catalog.get("nl");

    assert_eq!(
        LocalizationCatalog::preview_style_for("Br", be),
        QuotePreviewStyle::BelarusianRuble
    );
    assert_eq!(
        LocalizationCatalog::preview_style_for("Br", nl),
        QuotePreviewStyle::Native
    );
}

#[test]
fn belarusian_soft_sign_suppresses_orthographic_hint_and_shows_native_term() {
    let loc = LocalizationCatalog::global();
    let be = ProfileCatalog::global().get("be-Cyrl");
    let row = loc.format_candidate(
        &InputCandidate::new("ь", Some("ʹ".into())),
        be,
        "en-US",
        GreekMnemonicStyle::English,
    );
    assert_eq!(row.glyph, "ь");
    assert_eq!(row.hint, None, "orthographic sign must suppress [ʹ] hint");
    assert!(
        row.annotation
            .as_deref()
            .is_some_and(|a| a.to_lowercase().contains("мяккі знак")),
        "expected Belarusian native soft-sign annotation, got {:?}",
        row.annotation
    );
}

#[test]
fn cyrillic_candidate_shows_frozen_latin_hint() {
    let loc = LocalizationCatalog::global();
    let ru = ProfileCatalog::global().get("ru-Cyrl");
    let row = loc.format_candidate(
        &InputCandidate::new("с", Some("s".into())),
        ru,
        "en-US",
        GreekMnemonicStyle::English,
    );
    assert_eq!(row.glyph, "с");
    assert_eq!(row.hint.as_deref(), Some("s"));
}

#[test]
fn trademark_mnemonic_shows_secondary_hint_matching_trigger_case_only() {
    let loc = LocalizationCatalog::global();
    let en = ProfileCatalog::global().get("en");

    for valid in ["tm", "TM"] {
        let row = loc.format_candidate(
            &InputCandidate::new("™", Some(valid.into())),
            en,
            "en-US",
            GreekMnemonicStyle::English,
        );
        assert_eq!(row.glyph, "™");
        assert_eq!(row.hint.as_deref(), Some(valid));
        assert!(row.annotation.is_some());
    }

    let mixed = loc.format_candidate(
        &InputCandidate::new("™", Some("Tm".into())),
        en,
        "en-US",
        GreekMnemonicStyle::English,
    );
    assert_eq!(mixed.hint, None, "mixed-case Tm hint must be suppressed");
}

#[test]
fn greek_stem_full_name_shows_hint_and_suppresses_obsolete_ph() {
    let catalog = ProfileCatalog::global();
    let loc = LocalizationCatalog::global();
    let en = catalog.get("en");

    let m = catalog
        .resolve_greek_stem("phi", GreekMnemonicStyle::English, "en")
        .expect("phi must resolve");
    assert!(m.has_exact);
    let phi = m.candidates.iter().find(|c| c.text == "φ").expect("φ");
    let row = loc.format_candidate(phi, en, "en-US", GreekMnemonicStyle::English);
    assert_eq!(row.glyph, "φ");
    assert_eq!(row.hint.as_deref(), Some("phi"));
    assert!(row.annotation.as_deref().is_some_and(|a| !a.is_empty()));

    let obsolete = loc.format_candidate(
        &InputCandidate::new("φ", Some("ph".into())),
        en,
        "en-US",
        GreekMnemonicStyle::English,
    );
    assert_eq!(obsolete.hint, None, "obsolete short hint 'ph' must not show");
}

#[test]
fn latin_and_cyrillic_render_unified_cased_hints_and_suppress_orthographic_hints() {
    let catalog = ProfileCatalog::global();
    let loc = LocalizationCatalog::global();

    let cases = [
        ("de", "ü", "ue", Some("ue")),
        ("de", "Ö", "Oe", Some("Oe")),
        ("de", "ẞ", "Ss", Some("Ss")),
        ("is", "þ", "th", Some("th")),
        ("ru-Cyrl", "Щ", "Šč", Some("Šč")),
        ("uk-Cyrl-x-kmu55", "Зг", "Zgh", Some("Zgh")),
        ("de", "u", "ph", None),
        ("ru-Cyrl", "Ь", "ʹ", None),
    ];
    for (pid, text, raw_hint, expected_hint) in cases {
        let profile = catalog.get(pid);
        let row = loc.format_candidate(
            &InputCandidate::new(text, Some(raw_hint.into())),
            profile,
            "en-US",
            GreekMnemonicStyle::English,
        );
        assert_eq!(
            row.hint.as_deref(),
            expected_hint,
            "profile={pid} text={text} hint={raw_hint}"
        );
    }
}

#[test]
fn invisible_spacing_candidates_have_visible_glyphs_and_codepoints() {
    let loc = LocalizationCatalog::global();
    let fr = ProfileCatalog::global().get("fr");

    assert_eq!(visible_glyph(" "), "␣");
    assert_eq!(visible_glyph("\u{00A0}"), "⍽");
    assert_eq!(visible_glyph("\u{202F}"), "⍽");

    let nbsp = loc.format_candidate(
        &InputCandidate::new("\u{00A0}", None),
        fr,
        "en-US",
        GreekMnemonicStyle::English,
    );
    assert_eq!(nbsp.glyph, "⍽");
    assert!(nbsp.annotation.as_deref().is_some_and(|a| a.contains("U+00A0")));
}

// === Windows-Specific Core Tests ===

#[test]
fn windows_six_ui_languages_and_35_display_locales_resolve_cleanly() {
    let loc = LocalizationCatalog::global();
    let ext = ExtendedCharactersCatalog::global();

    // All 7 native Windows UI languages + System
    assert_eq!(InterfaceLanguage::ALL.len(), 8);
    for lang in InterfaceLanguage::ALL {
        let code = lang.code();
        assert_eq!(InterfaceLanguage::from_tag(code), lang);
        if let Some(locale_id) = lang.default_locale_id() {
            assert!(!loc.greek_stem_notice(locale_id).is_empty());
            assert!(!ext.display_name(locale_id).is_empty());
        }
    }

    // All 36 precise candidate annotation locales resolve cleanly (including non-fallback zh-Hant)
    assert_eq!(DisplayLocaleRegistry::ALL.len(), 36);
    for locale in DisplayLocaleRegistry::ALL {
        assert_eq!(DisplayLocaleRegistry::find(locale.id), Some(locale));
        assert!(!loc.greek_stem_notice(locale.id).is_empty());
        assert!(!ext.display_name(locale.id).is_empty());
        for key in [
            "settings.displayLanguage.detail",
            "settings.shortcuts.detail",
            "shortcut.error.system",
        ] {
            let val = loc.ui_string(locale.id, key);
            assert!(
                !val.contains("macOS"),
                "locale {} key {} still contains macOS: {}",
                locale.id,
                key,
                val
            );
        }
        assert!(
            ext.has_structured_shard(locale.id),
            "structured shard failed schema check for locale {}",
            locale.id
        );
    }

    // Verify zh-Hant uses Taiwan terminology + Orthodox Inherited character forms (脣, 腭, 啓)
    let arrow = plurikeys_core::ExtendedCandidate::character("Arrows/2190", "←");
    let vowel = plurikeys_core::ExtendedCandidate::character("IPA/00E6", "æ");
    let palatal = plurikeys_core::ExtendedCandidate::character("IPA/00E7", "ç");
    assert_eq!(ext.column_headers("zh-Hant")[0], "字元");
    assert_eq!(ext.column_headers("zh-Hant")[2], "常用語言");
    assert_eq!(ext.hub_title("hub.cyrillic", "zh-Hant"), "西里爾字母");
    assert_eq!(ext.row_view(&arrow, "zh-Hant").name, "左箭頭");
    assert!(ext.row_view(&vowel, "zh-Hant").name.contains("脣"));
    assert!(ext.row_view(&palatal, "zh-Hant").name.contains("腭"));
    assert_eq!(loc.ui_string("zh-Hant", "state.enabled"), "已開啓");
    assert!(ext.format_range_label("zh-Hant", 10, 1, 8).contains("顯示"));
    assert!(ext.display_name("zh-Hant").contains("字元"));
}

#[test]
fn windows_ctrl_shift_tap_edge_cases_and_poisoning_matrix() {
    let mut tracker = CtrlShiftTracker::new();

    // Repeated Ctrl down before Shift down still cycles on clean release
    tracker.on_ctrl_down();
    tracker.on_ctrl_down();
    tracker.on_shift_down();
    assert_eq!(tracker.on_ctrl_up(), CtrlShiftEvent::None);
    assert_eq!(tracker.on_shift_up(), CtrlShiftEvent::CycleLanguage);

    // Second release after cycle does not double-fire
    assert_eq!(tracker.on_ctrl_up(), CtrlShiftEvent::None);
    assert_eq!(tracker.on_shift_up(), CtrlShiftEvent::None);

    // Mouse click / other key poisons even if pressed after one modifier released
    tracker.on_ctrl_down();
    tracker.on_shift_down();
    assert_eq!(tracker.on_ctrl_up(), CtrlShiftEvent::None);
    tracker.on_other_key_down();
    assert_eq!(tracker.on_shift_up(), CtrlShiftEvent::None);

    // Reset clears mid-chord state
    tracker.on_ctrl_down();
    tracker.on_shift_down();
    tracker.reset();
    assert_eq!(tracker.on_ctrl_up(), CtrlShiftEvent::None);
    assert_eq!(tracker.on_shift_up(), CtrlShiftEvent::None);
}

#[test]
fn windows_shortcut_validation_and_conflicts() {
    let prefs = ShortcutPreferences {
        next_language: Some(ShortcutBinding::new(0x4C, ShortcutBinding::CTRL | ShortcutBinding::SHIFT)),
        ..Default::default()
    };

    // Missing modifier rejected
    let no_mod = ShortcutBinding::new(0x41, 0);
    assert_eq!(
        ShortcutValidator::validate(no_mod, ShortcutAction::ToggleMath, &prefs),
        Err(ShortcutValidationError::MissingModifier)
    );

    // Modifier-only key (VK_CONTROL = 0x11) rejected
    let mod_only = ShortcutBinding::new(0x11, ShortcutBinding::CTRL);
    assert_eq!(
        ShortcutValidator::validate(mod_only, ShortcutAction::ToggleMath, &prefs),
        Err(ShortcutValidationError::ModifierOnlyKey)
    );

    // Ctrl+Alt+letter conflicts with AltGr on European Windows layouts
    let altgr = ShortcutBinding::new(0x4C, ShortcutBinding::CTRL | ShortcutBinding::ALT);
    assert_eq!(
        ShortcutValidator::validate(altgr, ShortcutAction::ToggleMath, &prefs),
        Err(ShortcutValidationError::AltGrConflict)
    );

    // Duplicate binding across different actions rejected
    let dup = ShortcutBinding::new(0x4C, ShortcutBinding::CTRL | ShortcutBinding::SHIFT);
    assert_eq!(
        ShortcutValidator::validate(dup, ShortcutAction::ToggleMath, &prefs),
        Err(ShortcutValidationError::DuplicateAction(
            ShortcutAction::NextLanguage
        ))
    );

    // Valid non-conflicting Ctrl+Shift+M accepted
    let ok = ShortcutBinding::new(
        0x4D,
        ShortcutBinding::CTRL | ShortcutBinding::SHIFT,
    );
    assert!(ShortcutValidator::validate(ok, ShortcutAction::ToggleMath, &prefs).is_ok());
}

#[test]
fn windows_single_language_cycle_preserves_composition_and_returns_none() {
    let mut cfg = PluriKeysConfig::default();
    cfg.active_language = "de".into();
    cfg.enabled_languages = vec!["de".into()];
    let mut session = PluriKeysSession::new(cfg);

    assert!(!session.can_cycle_language());
    let _ = session.handle_key(DeliveredKey::Text {
        text: "u".into(),
        uppercase: false,
        symbol_key: None,
        caps_lock: false,
    });
    assert_eq!(session.marked_text().as_deref(), Some("u"));
    assert_eq!(session.cycle_language(), None);
    assert_eq!(session.cycle_language_previous(), None);
    assert_eq!(
        session.marked_text().as_deref(),
        Some("u"),
        "single-language cycle no-op must preserve active composition"
    );
}
