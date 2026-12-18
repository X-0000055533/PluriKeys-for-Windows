#![allow(clippy::field_reassign_with_default)]
// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project
// Ported from macOS StateMachineStressTests.swift & ControllerIntegrationTests.swift (Extended core subset).

use plurikeys_core::{
    CycleChoice, DeliveredKey, EXTENDED_CHARACTERS_ID, ExtendedCharactersCatalog,
    ExtendedCharactersSession, ExtendedGuideDocument, InputDecision, PanelPresentation,
    PluriKeysConfig, PluriKeysSession, ProfileCatalog, TextEffect,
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

#[test]
fn deterministic_mixed_input_maintains_candidate_consistency_for_all_30_profiles() {
    let keys: [DeliveredKey; 21] = [
        key_text("a"),
        key_text("e"),
        key_text("i"),
        key_text("o"),
        key_text("u"),
        key_text("s"),
        key_text("c"),
        key_text("h"),
        key_text("t"),
        key_text("m"),
        key_text("\\"),
        key_text("'"),
        key_text("~"),
        DeliveredKey::Text {
            text: "$".into(),
            uppercase: false,
            symbol_key: Some("currency".into()),
            caps_lock: false,
        },
        DeliveredKey::Up,
        DeliveredKey::Down,
        DeliveredKey::Space,
        DeliveredKey::Enter,
        DeliveredKey::Backspace,
        DeliveredKey::Escape,
        DeliveredKey::Boundary,
    ];

    let catalog = ProfileCatalog::global();
    for (profile_index, profile) in catalog.profiles.iter().enumerate() {
        let mut cfg = PluriKeysConfig::default();
        cfg.active_language = profile.id.clone();
        cfg.enabled_languages = vec![profile.id.clone()];
        cfg.special_enabled = true;
        cfg.math_enabled = true;
        cfg.greek_stem_enabled = true;
        let mut session = PluriKeysSession::new(cfg);

        let mut seed = ((profile_index as u32) + 1).wrapping_mul(2_654_435_761);
        for step in 0..400 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let key = keys[(seed as usize) % keys.len()].clone();
            let _ = session.handle_key(key);

            assert_eq!(
                session.is_composing(),
                session.marked_text().is_some(),
                "profile={} step={} is_composing/marked_text mismatch",
                profile.id,
                step
            );
            if let Some(PanelPresentation::Standard(view)) = session.panel_presentation() {
                assert!(
                    session.is_composing(),
                    "profile={} step={} panel visible without composition",
                    profile.id,
                    step
                );
                if view.notice.is_some() {
                    assert!(
                        view.rows.is_empty(),
                        "profile={} step={} notice banner should have empty candidate rows",
                        profile.id,
                        step
                    );
                    assert_eq!(
                        session.marked_text().as_deref(),
                        Some("\\"),
                        "profile={} step={} Greek notice banner must correspond to bare backslash",
                        profile.id,
                        step
                    );
                } else {
                    assert!(
                        !view.rows.is_empty(),
                        "profile={} step={} panel has empty rows without notice",
                        profile.id,
                        step
                    );
                    assert!(
                        view.selected_index < view.rows.len(),
                        "profile={} step={} selected_index out of bounds",
                        profile.id,
                        step
                    );
                }
            }
        }
    }
}

#[test]
fn extended_hub_categories_never_insert_titles_and_retain_preedit() {
    let catalog = ExtendedCharactersCatalog::global();
    assert!(catalog.has_valid_cascade());
    let roots = catalog.hub_categories();
    assert!(roots.len() > 8);

    let mut session = ExtendedCharactersSession::new();
    let opening = session.handle_key(key_text("`"));
    assert!(opening.consumed);
    assert_eq!(session.marked_text().as_deref(), Some("`"));

    for _ in 1..roots.len() {
        let down = session.handle_key(DeliveredKey::Down);
        assert!(down.consumed);
        assert!(
            session.marked_text().is_some(),
            "Hub navigation must always retain live preedit"
        );
        // Never emit a Commit effect during vertical navigation across 8-row window
        assert!(
            !down
                .effects
                .iter()
                .any(|e| matches!(e, TextEffect::Commit(_))),
            "Hub Down must never commit"
        );
    }
}

#[test]
fn extended_cascade_all_categories_use_real_preedit_and_clear_on_esc() {
    let catalog = ExtendedCharactersCatalog::global();
    let roots = catalog.hub_categories();
    assert!(roots.len() > 1);

    for (idx, root) in roots.iter().enumerate() {
        let contents = if root.is_category() {
            catalog.characters_in_hub(&root.id)
        } else {
            vec![root.clone()]
        };
        let first = contents
            .first()
            .and_then(|c| c.output.as_deref())
            .expect("hub category must have at least one output character");
        assert!(!first.is_empty());

        let mut session = ExtendedCharactersSession::new();
        assert!(session.handle_key(key_text("`")).consumed);
        for _ in 0..idx {
            assert!(session.handle_key(DeliveredKey::Down).consumed);
        }
        assert_eq!(session.marked_text().as_deref(), Some(first));

        let view = session.panel_view("en-US").expect("cascade panel");
        assert!(!view.cascade.as_ref().expect("cascade").focus_on_characters);

        // Right enters character list
        let right = session.handle_key(DeliveredKey::Right);
        assert!(right.consumed);
        let view2 = session.panel_view("en-US").expect("cascade panel");
        assert!(view2.cascade.as_ref().expect("cascade").focus_on_characters);

        if contents.len() > 1 {
            let expected = contents[1].output.as_deref().unwrap_or(first);
            let down = session.handle_key(DeliveredKey::Down);
            assert_eq!(
                down,
                InputDecision::new(true, vec![TextEffect::Mark(expected.into())])
            );
            assert_eq!(session.marked_text().as_deref(), Some(expected));
        }

        // Escape clears live preedit cleanly
        assert_eq!(
            session.handle_key(DeliveredKey::Escape),
            InputDecision::new(true, vec![TextEffect::Commit(String::new())])
        );
        assert!(!session.is_composing());
    }
}

#[test]
fn extended_cascade_horizontal_focus_and_backspace_return_to_root() {
    let mut session = ExtendedCharactersSession::new();
    let _ = session.handle_key(key_text("`"));
    let _ = session.handle_key(DeliveredKey::Down); // first real category
    let _ = session.handle_key(DeliveredKey::Right);
    assert!(
        session
            .panel_view("en-US")
            .unwrap()
            .cascade
            .unwrap()
            .focus_on_characters
    );

    // Backspace returns to HubRoot rather than terminating composition
    let bs = session.handle_key(DeliveredKey::Backspace);
    assert!(bs.consumed);
    assert!(session.is_composing());
    assert!(
        !session
            .panel_view("en-US")
            .unwrap()
            .cascade
            .unwrap()
            .focus_on_characters
    );
}

#[test]
fn extended_compound_routes_keep_original_text_and_commit_selection() {
    let pairs = [
        ("ae", "æ"),
        ("ae", "ä"),
        ("oe", "œ"),
        ("oe", "ö"),
        ("oe", "ø"),
        ("ue", "ü"),
        ("ss", "ß"),
        ("aa", "å"),
        ("th", "þ"),
        ("dh", "ð"),
        ("AE", "Æ"),
        ("AE", "Ä"),
        ("OE", "Œ"),
        ("SS", "ẞ"),
    ];
    for (typed, expected) in pairs {
        let mut session = ExtendedCharactersSession::new();
        for ch in typed.chars() {
            assert!(session.handle_key(key_text(&ch.to_string())).consumed);
        }
        let cands = session.candidates().expect("compound candidates");
        assert_eq!(
            cands[0].output.as_deref(),
            Some(typed),
            "compound route {typed} must keep literal first"
        );
        assert!(
            cands.iter().any(|c| c.output.as_deref() == Some(expected)),
            "compound route {typed} missing {expected}"
        );
    }
}

#[test]
fn extended_only_visible_configuration_keeps_safe_hidden_fallback() {
    let mut cfg = PluriKeysConfig::default();
    assert!(cfg.apply_ordered_choices(vec![CycleChoice::Extended]));
    assert!(cfg.extended_characters_enabled);
    assert_eq!(cfg.active_language, EXTENDED_CHARACTERS_ID);
    assert!(cfg.visible_languages().is_empty());
    assert!(!cfg.enabled_languages.is_empty());
    assert!(cfg.extended_characters_hidden_fallback.is_some());
    assert_eq!(cfg.cycle_list(), vec![EXTENDED_CHARACTERS_ID]);
}

#[test]
fn extended_guide_document_chapters_and_rows_integrity() {
    let doc = ExtendedGuideDocument::build();
    assert!(!doc.chapters.is_empty());
    assert!(doc.total_rows() > 100);
    for ch in &doc.chapters {
        assert!(!ch.id.is_empty());
        assert!(!ch.rows.is_empty());
    }
}

#[test]
fn extended_hub_boundary_discards_preview_windows_policy() {
    let mut cfg = PluriKeysConfig::default();
    cfg.enabled_languages = vec!["en".into(), "de".into()];
    cfg.extended_characters_enabled = true;
    cfg.active_language = EXTENDED_CHARACTERS_ID.into();
    let mut session = PluriKeysSession::new(cfg);

    let _ = session.handle_key(key_text("`"));
    let _ = session.handle_key(DeliveredKey::Down);
    assert!(session.is_composing());

    // Windows policy: Boundary in Extended Hub discards preview instead of committing it
    let d = session.handle_key(DeliveredKey::Boundary);
    assert_eq!(d, InputDecision::new(false, vec![TextEffect::Commit(String::new())]));
    assert!(!session.is_composing());
}
