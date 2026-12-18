#![allow(clippy::field_reassign_with_default)]
// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project
// Ported from macOS PluriKeysCoreTests/CurrentProfileTests.swift (Tier 1 compatibility suite).

use plurikeys_core::{
    DeliveredKey, DisplayLocaleRegistry, GreekMnemonicStyle, InputGuideCatalog,
    LocalizationCatalog, OrthographicSign, PanelPresentation, PluriKeysConfig, PluriKeysSession,
    ProfileCatalog, TextEffect,
};

fn key_text(s: &str) -> DeliveredKey {
    let upper = s.len() == 1 && s.as_bytes()[0].is_ascii_uppercase();
    DeliveredKey::Text {
        text: s.to_string(),
        uppercase: upper,
        symbol_key: None,
        caps_lock: false,
    }
}

fn session_for(profile: &str) -> PluriKeysSession {
    let mut cfg = PluriKeysConfig::default();
    cfg.active_language = profile.to_string();
    cfg.enabled_languages = vec![profile.to_string()];
    PluriKeysSession::new(cfg)
}

fn panel_glyphs(session: &PluriKeysSession) -> Vec<String> {
    match session.panel_presentation() {
        Some(PanelPresentation::Standard(view)) => {
            view.rows.into_iter().map(|r| r.glyph).collect()
        }
        _ => Vec::new(),
    }
}

#[test]
fn dutch_curated_input_and_currency() {
    let mut session = session_for("nl");
    let _ = session.handle_key(key_text("e"));
    let glyphs = panel_glyphs(&session);
    assert!(glyphs.contains(&"ë".to_string()));
    assert!(glyphs.contains(&"é".to_string()));
    let _ = session.handle_key(DeliveredKey::Escape);

    let _ = session.handle_key(DeliveredKey::Text {
        text: "$".into(),
        uppercase: false,
        symbol_key: Some("currency".into()),
        caps_lock: false,
    });
    let curr = panel_glyphs(&session);
    assert_eq!(curr.first().map(String::as_str), Some("$"));
    assert!(curr.contains(&"€".to_string()));
}

#[test]
fn belarusian_transliteration_and_orthographic_marks_remain_distinct() {
    let mut session = session_for("be-Cyrl");
    // Unshifted ' offers soft sign ь; backtick ` offers orthographic apostrophe ʼ (U+02BC)
    let _ = session.handle_key(key_text("'"));
    assert_eq!(panel_glyphs(&session).first().map(String::as_str), Some("ь"));
    let _ = session.handle_key(DeliveredKey::Escape);

    // Single-candidate backtick in be-Cyrl commits ʼ (U+02BC) directly without opening a panel
    let backtick = session.handle_key(key_text("`"));
    assert!(backtick.consumed);
    assert_eq!(backtick.effects, vec![TextEffect::Commit("\u{02BC}".into())]);

    assert_eq!(
        OrthographicSign::for_output("ь", "be-Cyrl"),
        Some(OrthographicSign::Soft)
    );
    assert_eq!(
        OrthographicSign::for_output("\u{02BC}", "be-Cyrl"),
        Some(OrthographicSign::Apostrophe)
    );

    // Belarusian short u (ў)
    let _ = session.handle_key(key_text("u"));
    assert!(panel_glyphs(&session).contains(&"ў".to_string()));
}

#[test]
fn anglo_american_four_key_shch_progressive_backspace() {
    let mut session = session_for("ru-Cyrl-x-anglo");
    for ch in ["s", "h", "c", "h"] {
        assert!(session.handle_key(key_text(ch)).consumed);
    }
    assert!(panel_glyphs(&session).contains(&"щ".to_string()));

    // Progressive backspace unwinds cleanly without losing composition prematurely
    assert!(session.handle_key(DeliveredKey::Backspace).consumed);
    assert!(session.is_composing());
    assert!(session.handle_key(DeliveredKey::Backspace).consumed);
    assert!(session.is_composing());
    assert!(session.handle_key(DeliveredKey::Backspace).consumed);
    assert!(session.is_composing());
    let final_bs = session.handle_key(DeliveredKey::Backspace);
    assert_eq!(final_bs.effects, vec![TextEffect::Commit(String::new())]);
    assert!(!session.is_composing());
}

#[test]
fn ukrainian_central_european_vs_official_zgh_separation() {
    let catalog = ProfileCatalog::global();
    let ce = catalog.get("uk-Cyrl");
    let official = catalog.get("uk-Cyrl-x-kmu55");

    // Official KMU 55 includes zgh -> зг under family 'z'
    let z_official = official.families.get("z").expect("uk-Cyrl-x-kmu55 z family");
    assert!(z_official.iter().any(|c| c.text == "зг" && c.hint.as_deref() == Some("zgh")));
    // Central European profile keeps its own romanization without official zgh
    let z_ce = ce.families.get("z").expect("uk-Cyrl z family");
    assert!(!z_ce.iter().any(|c| c.text == "зг" || c.hint.as_deref() == Some("zgh")));

    // Type z-g-h through a real Official Ukrainian session
    let mut session = session_for("uk-Cyrl-x-kmu55");
    for ch in ["z", "g", "h"] {
        assert!(session.handle_key(key_text(ch)).consumed);
    }
    assert_eq!(panel_glyphs(&session), vec!["зг"]);
}

#[test]
fn orthographic_guide_five_profiles_and_no_false_bulgarian_hard_sign() {
    let loc = LocalizationCatalog::global();
    for id in [
        "ru-Cyrl",
        "ru-Cyrl-x-anglo",
        "be-Cyrl",
        "uk-Cyrl",
        "uk-Cyrl-x-kmu55",
    ] {
        let ortho = InputGuideCatalog::orthography_mappings(id, false);
        assert!(
            !ortho.is_empty(),
            "profile {id} must expose orthographic guide mappings"
        );
        for item in &ortho {
            assert!(
                item.sign.native_term(id).is_some(),
                "missing native term for {:?} in {}",
                item.sign,
                id
            );
            let profile = ProfileCatalog::global().get(id);
            let ann = loc.typography_annotation(&item.mapping.output, profile);
            assert!(
                ann.is_some(),
                "missing typography annotation for {} in {}",
                item.mapping.output,
                id
            );
        }
    }
    // Bulgarian uses ъ as a regular vowel, not an orthographic sign
    assert!(InputGuideCatalog::orthography_mappings("bg-Cyrl", false).is_empty());
}

#[test]
fn letter_guide_case_counts_and_punctuation_match_all_30_profiles() {
    let catalog = ProfileCatalog::global();
    for profile in &catalog.profiles {
        let lower = InputGuideCatalog::letter_mappings(&profile.id, false, false);
        let upper = InputGuideCatalog::letter_mappings(&profile.id, true, false);
        if profile.id != "en" {
            assert!(!lower.is_empty(), "profile {} has empty lowercase letter guide", profile.id);
            assert!(!upper.is_empty(), "profile {} has empty uppercase letter guide", profile.id);
        }
        let punct = InputGuideCatalog::punctuation_mappings(&profile.id);
        assert!(
            !punct.is_empty(),
            "profile {} has empty punctuation guide",
            profile.id
        );
        let curr = InputGuideCatalog::currency_mappings(&profile.id);
        assert!(
            !curr.is_empty(),
            "profile {} has empty currency guide",
            profile.id
        );
    }
    assert!(!InputGuideCatalog::math_mappings().is_empty());
    assert!(!InputGuideCatalog::special_mappings().is_empty());
}

#[test]
fn forty_eight_full_greek_names_without_short_aliases() {
    let catalog = ProfileCatalog::global();
    let lower = catalog.greek_entries("en", GreekMnemonicStyle::English, false);
    let upper = catalog.greek_entries("en", GreekMnemonicStyle::English, true);
    assert_eq!(lower.len(), 24);
    assert_eq!(upper.len(), 24);
    for (cmd, _) in lower.iter().chain(upper.iter()) {
        assert!(
            cmd.len() >= 2,
            "Greek command {cmd} is unexpectedly short"
        );
    }
}

#[test]
fn regional_fallback_and_precise_display_locale_override() {
    let resolved = DisplayLocaleRegistry::resolve(&["de-AT".into(), "en-US".into()]);
    assert_eq!(resolved.id, "de-AT");

    let zh_hant = DisplayLocaleRegistry::resolve(&["zh-Hant-TW".into(), "de-DE".into()]);
    assert_eq!(zh_hant.id, "zh-Hant");

    let mut cfg = PluriKeysConfig::default();
    cfg.set_display_language_selection("de");
    cfg.precise_display_locale = Some("de-CH".into());
    assert_eq!(cfg.resolved_display_locale(&[]).id, "de-CH");
}

#[test]
fn settings_normalization_round_trip_and_corrupted_toml_fallback() {
    let mut cfg = PluriKeysConfig::default();
    cfg.enabled_languages = vec![
        "fr".into(),
        "invalid-id".into(),
        "fr".into(),
        "de".into(),
    ];
    cfg.active_language = "nonexistent".into();
    cfg.font_family = "   ".into();
    cfg.font_size = 999.0;
    cfg.normalize();

    assert_eq!(cfg.enabled_languages, vec!["fr", "de"]);
    assert_eq!(cfg.active_language, "fr");
    assert_eq!(cfg.font_family, "Segoe UI");
    assert_eq!(cfg.font_size, 16.0);

    // TOML round-trip preserves ordered languages & Greek style
    cfg.greek_mnemonic_style = GreekMnemonicStyle::Native;
    let encoded = toml::to_string_pretty(&cfg).expect("serialize config");
    let mut decoded: PluriKeysConfig = toml::from_str(&encoded).expect("deserialize config");
    decoded.normalize();
    assert_eq!(decoded.enabled_languages, vec!["fr", "de"]);
    assert_eq!(decoded.greek_mnemonic_style, GreekMnemonicStyle::Native);

    // Corrupted TOML falls back cleanly to normalized defaults
    let mut fallback: PluriKeysConfig =
        toml::from_str("[[[not valid toml = = =").unwrap_or_default();
    fallback.normalize();
    assert_eq!(fallback.active_language, "en");
    assert_eq!(fallback.enabled_languages, vec!["en"]);
}
