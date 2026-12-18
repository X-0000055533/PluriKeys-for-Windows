#![allow(clippy::field_reassign_with_default)]
// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project
// Ported from macOS PluriKeysCoreTests/PluriKeysCoreTests.swift (Tier 1 compatibility suite).

use plurikeys_core::annotation::quote_role;
use plurikeys_core::{
    DeliveredKey, GreekMnemonicStyle, InputDecision, LocalizationCatalog,
    OrthographicSign, OutputUnicode, PanelPresentation, PluriKeysConfig, PluriKeysSession,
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

fn key_text_caps(s: &str, uppercase: bool, caps_lock: bool) -> DeliveredKey {
    DeliveredKey::Text {
        text: s.to_string(),
        uppercase,
        symbol_key: None,
        caps_lock,
    }
}

fn key_symbol(s: &str, symbol_key: &str) -> DeliveredKey {
    DeliveredKey::Text {
        text: s.to_string(),
        uppercase: false,
        symbol_key: Some(symbol_key.to_string()),
        caps_lock: false,
    }
}

fn session_for(profile: &str) -> PluriKeysSession {
    let mut cfg = PluriKeysConfig::default();
    cfg.active_language = profile.to_string();
    cfg.enabled_languages = vec![profile.to_string()];
    PluriKeysSession::new(cfg)
}

fn session_with_overlays(
    profile: &str,
    special: bool,
    math: bool,
    greek: bool,
) -> PluriKeysSession {
    let mut cfg = PluriKeysConfig::default();
    cfg.active_language = profile.to_string();
    cfg.enabled_languages = vec![profile.to_string()];
    cfg.special_enabled = special;
    cfg.math_enabled = math;
    cfg.greek_stem_enabled = greek;
    PluriKeysSession::new(cfg)
}

fn type_str(session: &mut PluriKeysSession, input: &str) -> Vec<InputDecision> {
    input
        .chars()
        .map(|ch| {
            let s = ch.to_string();
            session.handle_key(DeliveredKey::Text {
                text: s,
                uppercase: ch.is_ascii_uppercase(),
                symbol_key: None,
                caps_lock: false,
            })
        })
        .collect()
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
fn exactly_30_profiles_english_first() {
    let catalog = ProfileCatalog::global();
    assert_eq!(catalog.profiles.len(), 30);
    assert_eq!(catalog.profiles[0].id, "en");
}

#[test]
fn all_compiled_profiles_and_symbols_satisfy_output_unicode_safety() {
    let catalog = ProfileCatalog::global();
    for profile in &catalog.profiles {
        for (root, cands) in &profile.families {
            for c in cands {
                assert!(
                    OutputUnicode::is_safe_output(&c.text),
                    "unsafe family output in {}[{}]: {:?}",
                    profile.id,
                    root,
                    c.text
                );
            }
        }
        for (alias, target) in &profile.aliases {
            assert!(
                OutputUnicode::is_safe_output(target),
                "unsafe alias output in {}[{}]: {:?}",
                profile.id,
                alias,
                target
            );
        }
        for list in [
            &profile.double_quotes,
            &profile.single_quotes,
            &profile.dashes,
            &profile.currency,
            &profile.special,
        ] {
            for item in list {
                assert!(
                    OutputUnicode::is_safe_output(item),
                    "unsafe punctuation/currency in {}: {:?}",
                    profile.id,
                    item
                );
            }
        }
    }
    for item in &catalog.symbols.arrows {
        assert!(OutputUnicode::is_safe_output(item));
    }
    for vals in catalog.symbols.special_keys.values() {
        for v in vals {
            assert!(OutputUnicode::is_safe_output(v));
        }
    }
    for vals in catalog.symbols.math_keys.values() {
        for v in vals {
            assert!(OutputUnicode::is_safe_output(v));
        }
    }
    for entry in catalog
        .greek
        .canonical_lower
        .iter()
        .chain(catalog.greek.canonical_upper.iter())
    {
        assert!(OutputUnicode::is_safe_output(&entry.glyph));
    }
}

#[test]
fn all_configured_aliases_remain_resolvable() {
    let catalog = ProfileCatalog::global();
    for profile in &catalog.profiles {
        for (alias, expected) in &profile.aliases {
            let mut session = session_for(&profile.id);
            for ch in alias.chars() {
                let d = session.handle_key(key_text(&ch.to_string()));
                assert!(
                    d.consumed,
                    "profile={} alias={} char={} should be consumed",
                    profile.id, alias, ch
                );
            }
            let view = session.candidate_panel_view().unwrap_or_else(|| {
                panic!("profile={} alias={} produced no panel", profile.id, alias)
            });
            assert!(
                view.rows.iter().any(|r| r.glyph == *expected),
                "profile={} alias={} missing expected output {:?}, got {:?}",
                profile.id,
                alias,
                expected,
                view.rows.iter().map(|r| &r.glyph).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn english_ordinary_letters_pass_through() {
    let mut session = session_for("en");
    for ch in ["a", "e", "o", "u", "n", "s", "z"] {
        let d = session.handle_key(key_text(ch));
        assert!(!d.consumed, "English letter {ch} must pass through");
        assert!(d.effects.is_empty());
        assert!(!session.is_composing());
    }
}

#[test]
fn english_currency_uses_everyday_dollar_disambiguation_and_punctuation() {
    let mut session = session_for("en");
    let d = session.handle_key(key_symbol("$", "currency"));
    assert!(d.consumed);
    assert_eq!(d.effects, vec![TextEffect::Mark("$".into())]);
    let glyphs = panel_glyphs(&session);
    assert_eq!(glyphs.first().map(String::as_str), Some("$"));
    assert!(glyphs.iter().any(|g| g == "£"));
    assert!(glyphs.iter().any(|g| g == "€"));
    let _ = session.handle_key(DeliveredKey::Escape);

    // Quotes & apostrophe use configured English punctuation
    let dq = session.handle_key(key_text("\""));
    assert!(dq.consumed);
    let _ = session.handle_key(DeliveredKey::Escape);
    let sq = session.handle_key(key_text("'"));
    assert!(sq.consumed);
}

#[test]
fn german_u_creates_marked_candidates_navigation_clamps_and_space_commits() {
    let mut session = session_for("de");
    let d = session.handle_key(key_text("u"));
    assert_eq!(d, InputDecision::new(true, vec![TextEffect::Mark("u".into())]));
    assert_eq!(panel_glyphs(&session), vec!["u", "ü"]);

    // Up at top clamps without changing mark
    let up = session.handle_key(DeliveredKey::Up);
    assert_eq!(up, InputDecision::new(true, Vec::new()));
    assert_eq!(session.marked_text().as_deref(), Some("u"));

    // Down selects ü
    let down = session.handle_key(DeliveredKey::Down);
    assert_eq!(down, InputDecision::new(true, vec![TextEffect::Mark("ü".into())]));

    // Down past bottom clamps
    let down2 = session.handle_key(DeliveredKey::Down);
    assert_eq!(down2, InputDecision::new(true, Vec::new()));
    assert_eq!(session.marked_text().as_deref(), Some("ü"));

    // Space commits ü without trailing space
    let sp = session.handle_key(DeliveredKey::Space);
    assert_eq!(sp, InputDecision::new(true, vec![TextEffect::Commit("ü".into())]));
    assert!(!session.is_composing());
}

#[test]
fn escape_cancels_and_clears_active_preedit_across_modes() {
    // Standard Latin
    let mut s1 = session_for("de");
    let _ = s1.handle_key(key_text("u"));
    assert_eq!(
        s1.handle_key(DeliveredKey::Escape),
        InputDecision::new(true, vec![TextEffect::Commit(String::new())])
    );
    assert!(!s1.is_composing());

    // Greek STEM
    let mut s2 = session_with_overlays("en", false, false, true);
    let _ = type_str(&mut s2, "\\alp");
    assert!(s2.is_composing());
    assert_eq!(
        s2.handle_key(DeliveredKey::Escape),
        InputDecision::new(true, vec![TextEffect::Commit(String::new())])
    );
    assert!(!s2.is_composing());

    // Cyrillic
    let mut s3 = session_for("ru-Cyrl");
    let _ = s3.handle_key(key_text("s"));
    assert_eq!(
        s3.handle_key(DeliveredKey::Escape),
        InputDecision::new(true, vec![TextEffect::Commit(String::new())])
    );
    assert!(!s3.is_composing());
}

#[test]
fn german_pair_candidate_selection_and_backspace_do_not_rewrite_literal() {
    let mut session = session_for("de");
    let _ = session.handle_key(key_text("a"));
    let _ = session.handle_key(key_text("e"));
    assert_eq!(session.marked_text().as_deref(), Some("ae"));
    let glyphs = panel_glyphs(&session);
    assert_eq!(glyphs[0], "ae");
    assert_eq!(glyphs[1], "ä");

    // Select ä, then Backspace restores root "a" family
    let _ = session.handle_key(DeliveredKey::Down);
    assert_eq!(session.marked_text().as_deref(), Some("ä"));
    let bs = session.handle_key(DeliveredKey::Backspace);
    assert!(bs.consumed);
    assert_eq!(session.marked_text().as_deref(), Some("a"));
    // Second Backspace cancels pending unit cleanly
    let bs2 = session.handle_key(DeliveredKey::Backspace);
    assert_eq!(bs2, InputDecision::new(true, vec![TextEffect::Commit(String::new())]));
    assert!(!session.is_composing());
}

#[test]
fn currency_dollar_first_for_every_profile_and_no_east_asian_brackets() {
    let catalog = ProfileCatalog::global();
    for profile in &catalog.profiles {
        let mut session = session_for(&profile.id);
        let d = session.handle_key(key_symbol("$", "currency"));
        assert!(d.consumed, "profile {} must handle Shift+4 currency", profile.id);
        assert_eq!(
            session.marked_text().as_deref(),
            Some("$"),
            "profile {} must place $ first",
            profile.id
        );
        for bracket in &catalog.symbols.excluded_brackets {
            assert!(
                !profile.double_quotes.contains(bracket)
                    && !profile.single_quotes.contains(bracket)
                    && !profile.special.contains(bracket),
                "profile {} leaked excluded East Asian bracket {}",
                profile.id,
                bracket
            );
        }
    }
}

#[test]
fn physical_shift4_ignores_delivered_glyph_and_currency_never_under_ordinary_letters() {
    let mut session = session_for("de");
    // Even if host delivered "¤" or "€" on Shift+4, symbol_key="currency" resolves $ family
    let d = session.handle_key(key_symbol("¤", "currency"));
    assert!(d.consumed);
    let glyphs = panel_glyphs(&session);
    assert!(glyphs.contains(&"$".to_string()));
    assert!(glyphs.contains(&"€".to_string()));
    let _ = session.handle_key(DeliveredKey::Escape);

    // Ordinary letters never surface currency signs
    for letter in ["a", "e", "o", "u", "s"] {
        let _ = session.handle_key(key_text(letter));
        for g in panel_glyphs(&session) {
            assert!(!matches!(g.as_str(), "$" | "€" | "£" | "¥" | "₽" | "₴"));
        }
        let _ = session.handle_key(DeliveredKey::Escape);
    }
}

#[test]
fn numeric_keypad_isolation_and_explicit_multiply_divide_math() {
    let mut session = session_with_overlays("de", true, true, false);
    // Keypad '-' must NOT trigger language dashes or math minus
    let kp_minus = session.handle_key(key_symbol("-", "keypad-"));
    assert!(!kp_minus.consumed);
    // Keypad '0' must NOT trigger Special symbols
    let kp_zero = session.handle_key(key_symbol("0", "keypad0"));
    assert!(!kp_zero.consumed);
    // Keypad '*' and '/' explicitly trigger × and ÷ when math is enabled
    let kp_mul = session.handle_key(key_symbol("*", "keypad*"));
    assert!(kp_mul.consumed);
    assert!(panel_glyphs(&session).contains(&"×".to_string()));
    let _ = session.handle_key(DeliveredKey::Escape);

    let kp_div = session.handle_key(key_symbol("/", "keypad/"));
    assert!(kp_div.consumed);
    assert!(panel_glyphs(&session).contains(&"÷".to_string()));
}

#[test]
fn math_x_is_not_multiplication_trigger_and_underscore_not_dash() {
    let catalog = ProfileCatalog::global();
    for profile in &catalog.profiles {
        if profile.is_cyrillic {
            continue;
        }
        let mut session = session_with_overlays(&profile.id, true, true, false);
        let d_x = session.handle_key(key_text("x"));
        if d_x.consumed {
            assert!(
                !panel_glyphs(&session).contains(&"×".to_string()),
                "profile {} should not offer × under letter x",
                profile.id
            );
            let _ = session.handle_key(DeliveredKey::Escape);
        }
        let d_under = session.handle_key(key_text("_"));
        assert!(
            !d_under.consumed,
            "profile {} must not enter dash punctuation on '_'",
            profile.id
        );
    }
}

#[test]
fn special_removes_degree_from_zero_and_tm_case_discipline() {
    let mut session = session_with_overlays("en", true, false, false);
    let d0 = session.handle_key(key_text("0"));
    if d0.consumed {
        assert!(!panel_glyphs(&session).contains(&"°".to_string()));
        let _ = session.handle_key(DeliveredKey::Escape);
    }

    // Lowercase "tm" -> literal first, ™ second
    let _ = session.handle_key(key_text("t"));
    let _ = session.handle_key(key_text("m"));
    let glyphs = panel_glyphs(&session);
    assert_eq!(glyphs.first().map(String::as_str), Some("tm"));
    assert!(glyphs.contains(&"™".to_string()));
    let _ = session.handle_key(DeliveredKey::Escape);

    // Uppercase "TM" -> literal first, ™ second
    let _ = session.handle_key(key_text("T"));
    let _ = session.handle_key(key_text("M"));
    let uglyphs = panel_glyphs(&session);
    assert_eq!(uglyphs.first().map(String::as_str), Some("TM"));
    assert!(uglyphs.contains(&"™".to_string()));
    let _ = session.handle_key(DeliveredKey::Escape);

    // Mixed case "Tm" must NOT trigger ™
    let _ = session.handle_key(key_text("T"));
    let _ = session.handle_key(key_text("m"));
    assert!(!panel_glyphs(&session).contains(&"™".to_string()));
}

#[test]
fn greek_stem_48_letters_no_short_abbreviations_and_disabled_backslash() {
    let catalog = ProfileCatalog::global();
    assert_eq!(catalog.greek.canonical_lower.len(), 24);
    assert_eq!(catalog.greek.canonical_upper.len(), 24);

    // Short abbreviations must not resolve as exact complete names
    for short in ["al", "ph", "th", "om"] {
        if let Some(m) = catalog.resolve_greek_stem(short, GreekMnemonicStyle::English, "en") {
            assert!(!m.has_exact, "short abbreviation {short} must not be exact");
        }
    }

    // Disabled GreekSTEM leaves '\' ordinary
    let mut off = session_with_overlays("en", false, false, false);
    let d = off.handle_key(key_text("\\"));
    assert!(!d.consumed);

    // Enabled GreekSTEM shows non-empty entry notice on bare '\'
    let mut on = session_with_overlays("en", false, false, true);
    let d = on.handle_key(key_text("\\"));
    assert_eq!(d, InputDecision::new(true, vec![TextEffect::Mark("\\".into())]));
    let view = on.candidate_panel_view().expect("bare backslash shows notice");
    assert!(view.notice.as_deref().is_some_and(|n| !n.is_empty()));

    // Progressive filtering & backspace
    let _ = type_str(&mut on, "phi");
    assert_eq!(on.marked_text().as_deref(), Some("φ"));
    let _ = on.handle_key(DeliveredKey::Backspace);
    assert_eq!(on.marked_text().as_deref(), Some("\\ph"));
}

#[test]
fn all_native_greek_commands_and_both_cases_type_through_real_session() {
    let catalog = ProfileCatalog::global();
    let mut total_verified = 0usize;
    for profile in &catalog.profiles {
        let mut cfg = PluriKeysConfig::default();
        cfg.active_language = profile.id.clone();
        cfg.enabled_languages = vec![profile.id.clone()];
        cfg.greek_stem_enabled = true;
        cfg.greek_mnemonic_style = GreekMnemonicStyle::Native;
        let style = cfg.effective_greek_mnemonic_style(&profile.id);

        for uppercase in [false, true] {
            let entries = catalog.greek_entries(&profile.id, style, uppercase);
            assert_eq!(entries.len(), 24);
            for (cmd, expected_glyph) in entries {
                let mut session = PluriKeysSession::new(cfg.clone());
                assert!(session.handle_key(key_text("\\")).consumed);
                for ch in cmd.chars() {
                    let d = session.handle_key(DeliveredKey::Text {
                        text: ch.to_string(),
                        uppercase: ch.is_ascii_uppercase(),
                        symbol_key: None,
                        caps_lock: false,
                    });
                    assert!(
                        d.consumed,
                        "profile={} cmd={} char={} not consumed",
                        profile.id, cmd, ch
                    );
                }
                assert_eq!(
                    session.marked_text().as_deref(),
                    Some(expected_glyph.as_str()),
                    "profile={} cmd={} expected {}",
                    profile.id,
                    cmd,
                    expected_glyph
                );
                let commit = session.handle_key(DeliveredKey::Space);
                assert_eq!(
                    commit,
                    InputDecision::new(true, vec![TextEffect::Commit(expected_glyph)])
                );
                total_verified += 1;
            }
        }
    }
    assert_eq!(total_verified, 30 * 24 * 2);
}

#[test]
fn tilde_whitespace_candidates_cover_all_30_profiles_and_commit_chosen_scalar() {
    let catalog = ProfileCatalog::global();
    for profile in &catalog.profiles {
        let mut session = session_for(&profile.id);
        let d = session.handle_key(key_text("~"));
        assert!(d.consumed, "profile {} must handle ~ spacing", profile.id);
        assert_eq!(session.marked_text().as_deref(), Some("~"));
        let _ = session.handle_key(DeliveredKey::Down);
        let commit = session.handle_key(DeliveredKey::Space);
        assert!(commit.consumed);
        assert_eq!(commit.effects.len(), 1);
        match &commit.effects[0] {
            TextEffect::Commit(s) => assert_eq!(s.chars().count(), 1),
            other => panic!("expected Commit, got {other:?}"),
        }
    }
}

#[test]
fn cyrillic_apostrophe_and_shifted_quote_four_state_case_matrix() {
    // Russian: unshifted ' -> ь (lowercase), CapsLock ' -> Ь (uppercase)
    let mut ru = session_for("ru-Cyrl");
    let _ = ru.handle_key(key_text_caps("'", false, false));
    assert!(panel_glyphs(&ru).contains(&"ь".to_string()));
    let _ = ru.handle_key(DeliveredKey::Escape);

    let _ = ru.handle_key(key_text_caps("'", true, true));
    assert!(panel_glyphs(&ru).contains(&"Ь".to_string()));
    let _ = ru.handle_key(DeliveredKey::Escape);

    // Shifted " without CapsLock -> appends uppercase signs (Ь, Ъ)
    let _ = ru.handle_key(key_text_caps("\"", false, false));
    let glyphs_no_caps = panel_glyphs(&ru);
    assert!(glyphs_no_caps.contains(&"Ь".to_string()));
    assert!(glyphs_no_caps.contains(&"Ъ".to_string()));
    let _ = ru.handle_key(DeliveredKey::Escape);

    // Shifted " with CapsLock -> inverted to lowercase signs (ь, ъ)
    let _ = ru.handle_key(key_text_caps("\"", false, true));
    let glyphs_caps = panel_glyphs(&ru);
    assert!(glyphs_caps.contains(&"ь".to_string()));
    assert!(glyphs_caps.contains(&"ъ".to_string()));
}

#[test]
fn every_latin_letter_consumed_in_every_cyrillic_profile_without_swallowing_digits() {
    let catalog = ProfileCatalog::global();
    for profile in catalog.profiles.iter().filter(|p| p.is_cyrillic) {
        let mut session = session_for(&profile.id);
        for b in b'a'..=b'z' {
            let s = (b as char).to_string();
            let d = session.handle_key(key_text(&s));
            assert!(
                d.consumed,
                "Cyrillic profile {} must consume ASCII letter {}",
                profile.id, s
            );
            let _ = session.handle_key(DeliveredKey::Escape);
        }
        // Digits must pass through
        let digit = session.handle_key(key_text("5"));
        assert!(!digit.consumed, "Cyrillic profile {} swallowed digit 5", profile.id);
    }
}

#[test]
fn russian_bulgarian_ukrainian_and_serbian_cyrillic_flows() {
    // Russian (Central European): 'c' + 'h' -> х; Anglo-American: 'c' + 'h' -> ч
    let mut ru = session_for("ru-Cyrl");
    let _ = ru.handle_key(key_text("c"));
    let _ = ru.handle_key(key_text("h"));
    assert_eq!(panel_glyphs(&ru), vec!["х"]);
    let _ = ru.handle_key(DeliveredKey::Escape);

    let mut ru_anglo = session_for("ru-Cyrl-x-anglo");
    let _ = ru_anglo.handle_key(key_text("c"));
    let _ = ru_anglo.handle_key(key_text("h"));
    assert_eq!(panel_glyphs(&ru_anglo), vec!["ч"]);
    let _ = ru_anglo.handle_key(DeliveredKey::Escape);

    // Bulgarian: 3-key prefix 's' 'h' 't' -> щ
    let mut bg = session_for("bg-Cyrl");
    let _ = type_str(&mut bg, "sht");
    assert!(panel_glyphs(&bg).contains(&"щ".to_string()));
    let _ = bg.handle_key(DeliveredKey::Escape);

    // Ukrainian Official (KMU 55): 'i' root previews reachable aliases, clamped Up does not activate selection
    let mut uk = session_for("uk-Cyrl-x-kmu55");
    let _ = uk.handle_key(key_text("i"));
    assert!(panel_glyphs(&uk).len() >= 2);
    let _ = uk.handle_key(DeliveredKey::Up); // clamped
    let ent = uk.handle_key(DeliveredKey::Enter);
    assert!(!ent.consumed, "clamped Up must not activate explicit Enter capture");

    // Serbian: 'd' 'z' -> џ / ѕ
    let mut sr = session_for("sr-Cyrl");
    let _ = type_str(&mut sr, "dz");
    assert!(panel_glyphs(&sr).iter().any(|g| g == "џ" || g == "ѕ"));
}

#[test]
fn quote_dash_policies_and_cldr_euro_names() {
    // German and French guillemets have opposite roles
    assert_ne!(
        quote_role("»", "de", false),
        quote_role("»", "fr", false)
    );
    // Swedish/Finnish double quotes do not invent opening/closing orientation
    assert_eq!(quote_role("”", "sv", false), quote_role("”", "fi", false));

    // Every profile has a CLDR Euro caption
    let catalog = ProfileCatalog::global();
    let loc = LocalizationCatalog::global();
    for profile in &catalog.profiles {
        let ann = loc
            .typography_annotation("€", profile)
            .unwrap_or_else(|| panic!("missing € annotation for {}", profile.id));
        let cap = loc.build_caption(&ann, profile, "en-US");
        assert!(!cap.is_empty(), "empty € caption for {}", profile.id);
    }

    // Orthographic sign recognition
    assert_eq!(OrthographicSign::for_output("ь", "be-Cyrl"), Some(OrthographicSign::Soft));
    assert_eq!(OrthographicSign::for_output("ъ", "bg-Cyrl"), None);
}

#[test]
fn smart_return_confirms_explicit_selection_and_passes_through_default_prose() {
    // Untouched default letter: commit and pass Enter through
    let mut untouched = session_for("de");
    let _ = untouched.handle_key(key_text("u"));
    assert_eq!(
        untouched.handle_key(DeliveredKey::Enter),
        InputDecision::new(false, vec![TextEffect::Commit("u".into())])
    );

    // Explicitly navigated candidate: commit and absorb Enter
    let mut navigated = session_for("de");
    let _ = navigated.handle_key(key_text("u"));
    let _ = navigated.handle_key(DeliveredKey::Down);
    assert_eq!(
        navigated.handle_key(DeliveredKey::Enter),
        InputDecision::new(true, vec![TextEffect::Commit("ü".into())])
    );

    // Down then back Up to index 0 still counts as active interaction
    let mut round_trip = session_for("de");
    let _ = round_trip.handle_key(key_text("u"));
    let _ = round_trip.handle_key(DeliveredKey::Down);
    let _ = round_trip.handle_key(DeliveredKey::Up);
    assert_eq!(
        round_trip.handle_key(DeliveredKey::Enter),
        InputDecision::new(true, vec![TextEffect::Commit("u".into())])
    );

    // Bare backslash passes Enter through; non-empty Greek command absorbs Enter
    let mut bare = session_with_overlays("en", false, false, true);
    let _ = bare.handle_key(key_text("\\"));
    assert_eq!(
        bare.handle_key(DeliveredKey::Enter),
        InputDecision::new(false, vec![TextEffect::Commit("\\".into())])
    );

    let mut greek = session_with_overlays("en", false, false, true);
    let _ = type_str(&mut greek, "\\alpha");
    assert_eq!(
        greek.handle_key(DeliveredKey::Enter),
        InputDecision::new(true, vec![TextEffect::Commit("α".into())])
    );
}
