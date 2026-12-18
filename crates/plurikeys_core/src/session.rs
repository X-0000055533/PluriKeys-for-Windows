// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use crate::annotation::{CandidateRowDisplay, LocalizationCatalog, QuotePreviewStyle};
use std::sync::Arc;

use crate::config::{EXTENDED_CHARACTERS_ID, PluriKeysConfig};
use crate::extended::{ExtendedCharactersCatalog, ExtendedCharactersSession, ExtendedPanelView};
use crate::profile::{InputCandidate, OutputUnicode, ProfileCatalog};
use crate::shortcut::ShortcutAction;

/// Normalized keystroke delivered to `PluriKeysSession::handle_key`, matching macOS `DeliveredKey`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveredKey {
    Text {
        text: String,
        uppercase: bool,
        symbol_key: Option<String>,
        caps_lock: bool,
    },
    Up,
    Down,
    Left,
    Right,
    Space,
    Enter,
    Backspace,
    Escape,
    Boundary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEffect {
    Mark(String),
    Commit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDecision {
    pub consumed: bool,
    pub effects: Vec<TextEffect>,
}

impl InputDecision {
    pub fn new(consumed: bool, effects: Vec<TextEffect>) -> Self {
        Self { consumed, effects }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateNotice {
    GreekStemInputMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidatePanelView {
    pub rows: Vec<CandidateRowDisplay>,
    pub selected_index: usize,
    pub notice: Option<String>,
}

/// Polymorphic candidate panel snapshot: 1-column Standard profile list or 5-column Extended table/cascade.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum PanelPresentation {
    Standard(CandidatePanelView),
    Extended(ExtendedPanelView),
}

#[derive(Debug, Clone, Default)]
struct Continuations {
    alias: Option<String>,
    symbol_mnemonic: Option<String>,
    greek: Option<String>,
    transliteration: Option<String>,
}

#[derive(Debug, Clone)]
enum Backtrack {
    None,
    Greek(String),
    Roman(String),
    SymbolMnemonic(String),
    Sequence(String),
}

#[derive(Debug, Clone)]
struct Pending {
    candidates: Vec<InputCandidate>,
    index: usize,
    continuations: Continuations,
    backtrack: Backtrack,
    transliteration_uppercase: bool,
    root_caps_lock: bool,
    keep_panel_when_single: bool,
    panel_is_passive: bool,
    explicitly_navigated: bool,
}

impl Pending {
    fn text(&self) -> &str {
        &self.candidates[self.index].text
    }

    fn shows_panel(&self) -> bool {
        self.candidates.len() > 1 || self.keep_panel_when_single
    }

    fn captures_panel_keys(&self) -> bool {
        self.shows_panel() && !self.panel_is_passive
    }

    fn captures_enter_key(&self) -> bool {
        self.shows_panel() && (self.explicitly_navigated || self.continuations.greek.is_some() || matches!(self.backtrack, Backtrack::Roman(ref d) if !d.is_empty()))
    }
}

#[derive(Debug, Clone)]
pub struct PluriKeysSession {
    config: Arc<PluriKeysConfig>,
    system_preferences: Arc<[String]>,
    last_mtime: Option<std::time::SystemTime>,
    read_only_config: bool,
    registry_only_config: bool,
    pending: Option<Pending>,
    extended: ExtendedCharactersSession,
}

impl PluriKeysSession {
    pub fn new(mut config: PluriKeysConfig) -> Self {
        config.normalize();
        Self {
            config: Arc::new(config),
            system_preferences: Arc::from(Vec::<String>::new()),
            last_mtime: PluriKeysConfig::config_mtime(),
            read_only_config: false,
            registry_only_config: false,
            pending: None,
            extended: ExtendedCharactersSession::new(),
        }
    }

    pub fn new_sandboxed(mut config: PluriKeysConfig) -> Self {
        config.normalize();
        Self {
            config: Arc::new(config),
            system_preferences: Arc::from(Vec::<String>::new()),
            last_mtime: PluriKeysConfig::registry_mtime(),
            read_only_config: true,
            registry_only_config: true,
            pending: None,
            extended: ExtendedCharactersSession::new(),
        }
    }

    pub fn set_read_only_config(&mut self, read_only: bool) {
        self.read_only_config = read_only;
    }

    pub fn set_registry_only_config(&mut self, registry_only: bool) {
        self.registry_only_config = registry_only;
    }

    pub fn is_registry_only_config(&self) -> bool {
        self.registry_only_config
    }

    pub fn last_config_mtime(&self) -> Option<std::time::SystemTime> {
        self.last_mtime
    }

    fn current_source_mtime(&self) -> Option<std::time::SystemTime> {
        if self.registry_only_config {
            PluriKeysConfig::registry_mtime()
        } else {
            PluriKeysConfig::config_mtime()
        }
    }

    /// Pure external config probe suitable for running outside any UI/state lock.
    pub fn probe_external_config(
        registry_only: bool,
        last_mtime: Option<std::time::SystemTime>,
    ) -> Option<(PluriKeysConfig, Option<std::time::SystemTime>)> {
        let current = if registry_only {
            PluriKeysConfig::registry_mtime()
        } else {
            PluriKeysConfig::config_mtime()
        };
        if current.is_some() && current != last_mtime {
            let loaded = if registry_only {
                PluriKeysConfig::load_registry_only()?
            } else {
                PluriKeysConfig::load()
            };
            return Some((loaded, current));
        }
        None
    }

    pub fn apply_external_config(
        &mut self,
        loaded: PluriKeysConfig,
        mtime: Option<std::time::SystemTime>,
    ) -> bool {
        if mtime.is_some() {
            self.last_mtime = mtime;
        }
        if loaded != *self.config {
            self.clear();
            self.config = Arc::new(loaded);
            return true;
        }
        false
    }

    pub fn with_system_preferences(mut self, prefs: Vec<String>) -> Self {
        self.system_preferences = Arc::from(prefs);
        self
    }

    pub fn set_system_preferences(&mut self, prefs: Vec<String>) {
        self.system_preferences = Arc::from(prefs);
    }

    pub fn config(&self) -> &PluriKeysConfig {
        &self.config
    }

    pub fn effective_display_locale_id(&self) -> &'static str {
        self.config
            .resolved_display_locale(&self.system_preferences)
            .id
    }

    pub fn is_extended_mode(&self) -> bool {
        self.config.active_language == EXTENDED_CHARACTERS_ID
            && self.config.extended_characters_enabled
    }

    pub fn is_composing(&self) -> bool {
        if self.is_extended_mode() {
            self.extended.is_composing()
        } else {
            self.pending.is_some()
        }
    }

    pub fn marked_text(&self) -> Option<String> {
        if self.is_extended_mode() {
            self.extended.marked_text()
        } else {
            self.pending.as_ref().map(|p| p.text().to_string())
        }
    }

    pub fn clear(&mut self) {
        self.pending = None;
        self.extended.clear();
    }

    pub fn reload_config(&mut self) {
        self.clear();
        if self.registry_only_config {
            if let Some(loaded) = PluriKeysConfig::load_registry_only() {
                self.config = Arc::new(loaded);
            }
            self.last_mtime = PluriKeysConfig::registry_mtime();
        } else {
            self.config = Arc::new(PluriKeysConfig::load());
            self.last_mtime = PluriKeysConfig::config_mtime();
        }
    }

    pub fn has_external_config_change(&self) -> bool {
        let current = self.current_source_mtime();
        current.is_some() && current != self.last_mtime
    }

    pub fn sync_config_if_changed(&mut self) -> bool {
        let current = self.current_source_mtime();
        if current.is_some() && current != self.last_mtime {
            self.last_mtime = current;
            let loaded = if self.registry_only_config {
                match PluriKeysConfig::load_registry_only() {
                    Some(c) => c,
                    None => return false,
                }
            } else {
                PluriKeysConfig::load()
            };
            if loaded != *self.config {
                self.clear();
                self.config = Arc::new(loaded);
                return true;
            }
        }
        false
    }

    pub fn hud_banner(&self) -> String {
        let loc = self.effective_display_locale_id();
        if self.is_extended_mode() {
            ExtendedCharactersCatalog::global().display_name(loc)
        } else {
            LocalizationCatalog::global().profile_display_name(&self.config.active_language, loc)
        }
    }

    pub fn can_cycle_language(&self) -> bool {
        self.config.cycle_list().len() > 1
    }

    pub fn cycle_language(&mut self) -> Option<String> {
        self.cycle_language_step(1)
    }

    pub fn cycle_language_previous(&mut self) -> Option<String> {
        self.cycle_language_step(-1)
    }

    pub fn cycle_language_step(&mut self, step: isize) -> Option<String> {
        let cycle = self.config.cycle_list();
        if cycle.len() <= 1 {
            return None;
        }
        self.clear();
        let len = cycle.len() as isize;
        let cur = cycle
            .iter()
            .position(|id| id == &self.config.active_language)
            .map(|i| i as isize)
            .unwrap_or(0);
        let next_idx = (cur + step).rem_euclid(len) as usize;
        let read_only = self.read_only_config;
        let cfg = Arc::make_mut(&mut self.config);
        cfg.active_language = cycle[next_idx].clone();
        if !read_only {
            let _ = cfg.save();
            self.last_mtime = self.current_source_mtime();
        }
        Some(self.hud_banner())
    }

    pub fn set_language(&mut self, id: &str) -> String {
        self.clear();
        let read_only = self.read_only_config;
        let cfg = Arc::make_mut(&mut self.config);
        if id == EXTENDED_CHARACTERS_ID {
            cfg.extended_characters_enabled = true;
            cfg.active_language = EXTENDED_CHARACTERS_ID.to_string();
        } else if ProfileCatalog::global().contains(id) {
            if !cfg.enabled_languages.iter().any(|e| e == id) {
                cfg.enabled_languages.push(id.to_string());
            }
            if cfg.extended_characters_hidden_fallback.as_deref() == Some(id) {
                cfg.extended_characters_hidden_fallback = None;
            }
            cfg.active_language = id.to_string();
        }
        cfg.normalize();
        if !read_only {
            let _ = cfg.save();
            self.last_mtime = self.current_source_mtime();
        }
        self.hud_banner()
    }

    pub fn toggle_special(&mut self) -> String {
        self.clear();
        let read_only = self.read_only_config;
        let cfg = Arc::make_mut(&mut self.config);
        cfg.special_enabled = !cfg.special_enabled;
        let enabled = cfg.special_enabled;
        if !read_only {
            let _ = cfg.save();
            self.last_mtime = self.current_source_mtime();
        }
        let loc = self.effective_display_locale_id();
        LocalizationCatalog::global().hud_feature_banner("Special", enabled, loc)
    }

    pub fn toggle_math(&mut self) -> String {
        self.clear();
        let read_only = self.read_only_config;
        let cfg = Arc::make_mut(&mut self.config);
        cfg.math_enabled = !cfg.math_enabled;
        let enabled = cfg.math_enabled;
        if !read_only {
            let _ = cfg.save();
            self.last_mtime = self.current_source_mtime();
        }
        let loc = self.effective_display_locale_id();
        LocalizationCatalog::global().hud_feature_banner("Math", enabled, loc)
    }

    pub fn toggle_greek_stem(&mut self) -> String {
        self.clear();
        let read_only = self.read_only_config;
        let cfg = Arc::make_mut(&mut self.config);
        cfg.greek_stem_enabled = !cfg.greek_stem_enabled;
        let enabled = cfg.greek_stem_enabled;
        if !read_only {
            let _ = cfg.save();
            self.last_mtime = self.current_source_mtime();
        }
        let loc = self.effective_display_locale_id();
        LocalizationCatalog::global().hud_feature_banner("GreekSTEM", enabled, loc)
    }

    pub fn toggle_roman_numerals(&mut self) -> String {
        self.clear();
        let read_only = self.read_only_config;
        let cfg = Arc::make_mut(&mut self.config);
        cfg.roman_numerals_enabled = !cfg.roman_numerals_enabled;
        let enabled = cfg.roman_numerals_enabled;
        if !read_only {
            let _ = cfg.save();
            self.last_mtime = self.current_source_mtime();
        }
        let loc = self.effective_display_locale_id();
        LocalizationCatalog::global().hud_feature_banner("Roman", enabled, loc)
    }

    pub fn roman_candidates(val: u16) -> Vec<InputCandidate> {
        vec![
            InputCandidate::new(Self::format_roman(val, true, true), None),
            InputCandidate::new(Self::format_roman(val, true, false), None),
            InputCandidate::new(Self::format_roman(val, false, true), None),
            InputCandidate::new(Self::format_roman(val, false, false), None),
        ]
    }

    pub fn format_roman(val: u16, unicode: bool, uppercase: bool) -> String {
        if val == 0 || val > 3999 {
            return String::new();
        }
        if unicode {
            const PRE_U: [&str; 12] = ["Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ", "Ⅷ", "Ⅸ", "Ⅹ", "Ⅺ", "Ⅻ"];
            const PRE_L: [&str; 12] = ["ⅰ", "ⅱ", "ⅲ", "ⅳ", "ⅴ", "ⅵ", "ⅶ", "ⅷ", "ⅸ", "ⅹ", "ⅺ", "ⅻ"];
            if val <= 12 {
                return (if uppercase { PRE_U } else { PRE_L })[(val - 1) as usize].to_string();
            }
            const TU: [(u16, &str); 18] = [
                (1000, "Ⅿ"), (900, "ⅭⅯ"), (500, "Ⅾ"), (400, "ⅭⅮ"), (100, "Ⅽ"), (90, "ⅩⅭ"),
                (50, "Ⅼ"), (40, "ⅩⅬ"), (10, "Ⅹ"), (9, "Ⅸ"), (8, "Ⅷ"), (7, "Ⅶ"),
                (6, "Ⅵ"), (5, "Ⅴ"), (4, "Ⅳ"), (3, "Ⅲ"), (2, "Ⅱ"), (1, "Ⅰ"),
            ];
            const TL: [(u16, &str); 18] = [
                (1000, "ⅿ"), (900, "ⅽⅿ"), (500, "ⅾ"), (400, "ⅽⅾ"), (100, "ⅽ"), (90, "ⅹⅽ"),
                (50, "ⅼ"), (40, "ⅹⅼ"), (10, "ⅹ"), (9, "ⅸ"), (8, "ⅷ"), (7, "ⅶ"),
                (6, "ⅵ"), (5, "ⅴ"), (4, "ⅳ"), (3, "ⅲ"), (2, "ⅱ"), (1, "ⅰ"),
            ];
            let (mut rem, mut out) = (val, String::new());
            for &(v, sym) in if uppercase { &TU } else { &TL } {
                while rem >= v { out.push_str(sym); rem -= v; }
            }
            out
        } else {
            const TU: [(u16, &str); 13] = [
                (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
                (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
            ];
            const TL: [(u16, &str); 13] = [
                (1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"),
                (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i"),
            ];
            let (mut rem, mut out) = (val, String::new());
            for &(v, sym) in if uppercase { &TU } else { &TL } {
                while rem >= v { out.push_str(sym); rem -= v; }
            }
            out
        }
    }

    /// Executes a matched custom `ShortcutAction`, returning `(handled, Some(hud_banner))`.
    /// Matching macOS `InputController.swift:333-348`, overlay toggles are disabled while in
    /// Extended Characters mode so global shortcuts never mutate background language flags silently.
    pub fn execute_shortcut(&mut self, action: ShortcutAction) -> Option<String> {
        match action {
            ShortcutAction::NextLanguage => self.cycle_language_step(1),
            ShortcutAction::PreviousLanguage => self.cycle_language_step(-1),
            ShortcutAction::ToggleSpecial => {
                (!self.is_extended_mode()).then(|| self.toggle_special())
            }
            ShortcutAction::ToggleMath => (!self.is_extended_mode()).then(|| self.toggle_math()),
            ShortcutAction::ToggleGreekStem => {
                (!self.is_extended_mode()).then(|| self.toggle_greek_stem())
            }
        }
    }

    /// Polymorphic candidate panel snapshot (1-column Standard or 5-column Extended/Cascade).
    pub fn panel_presentation(&self) -> Option<PanelPresentation> {
        let loc = self.effective_display_locale_id();
        if self.is_extended_mode() {
            return self
                .extended
                .panel_view(loc)
                .map(PanelPresentation::Extended);
        }

        let pending = self.pending.as_ref()?;
        if !pending.shows_panel() {
            return None;
        }

        let loc_cat = LocalizationCatalog::global();
        if pending.continuations.greek.as_deref() == Some("") {
            return Some(PanelPresentation::Standard(CandidatePanelView {
                rows: Vec::new(),
                selected_index: 0,
                notice: Some(loc_cat.greek_stem_notice(loc)),
            }));
        }
        if let Backtrack::Roman(ref digits) = pending.backtrack {
            if digits.is_empty() {
                return Some(PanelPresentation::Standard(CandidatePanelView {
                    rows: Vec::new(),
                    selected_index: 0,
                    notice: Some(loc_cat.roman_notice(loc)),
                }));
            }
            let profile = ProfileCatalog::global().get(&self.config.active_language);
            let rows = pending
                .candidates
                .iter()
                .enumerate()
                .map(|(idx, cand)| CandidateRowDisplay {
                    glyph: cand.text.clone(),
                    annotation: Some(loc_cat.roman_caption(digits, idx >= 2, idx % 2 == 0, &profile.id, loc)),
                    hint: None,
                    preview_style: QuotePreviewStyle::Native,
                })
                .collect();
            return Some(PanelPresentation::Standard(CandidatePanelView {
                rows,
                selected_index: pending.index,
                notice: None,
            }));
        }

        let profile = ProfileCatalog::global().get(&self.config.active_language);
        let greek_style = self.config.effective_greek_mnemonic_style(&profile.id);
        let rows = pending
            .candidates
            .iter()
            .map(|cand| loc_cat.format_candidate(cand, profile, loc, greek_style))
            .collect();

        Some(PanelPresentation::Standard(CandidatePanelView {
            rows,
            selected_index: pending.index,
            notice: None,
        }))
    }

    /// Backwards-compatible 1-column snapshot helper for tests inspecting Standard mode.
    pub fn candidate_panel_view(&self) -> Option<CandidatePanelView> {
        match self.panel_presentation()? {
            PanelPresentation::Standard(v) => Some(v),
            PanelPresentation::Extended(ext) => Some(CandidatePanelView {
                rows: ext
                    .rows
                    .into_iter()
                    .map(|r| CandidateRowDisplay {
                        glyph: r.glyph,
                        annotation: (!r.name.is_empty()).then_some(r.name),
                        hint: None,
                        preview_style: r.preview_style,
                    })
                    .collect(),
                selected_index: ext.selected_index,
                notice: None,
            }),
        }
    }

    fn commit(&mut self) -> Vec<TextEffect> {
        match self.pending.take() {
            Some(old) => vec![TextEffect::Commit(old.text().to_string())],
            None => Vec::new(),
        }
    }

    fn cancel(&mut self) -> Vec<TextEffect> {
        if self.pending.take().is_some() {
            vec![TextEffect::Commit(String::new())]
        } else {
            Vec::new()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        candidates: Vec<InputCandidate>,
        continuations: Continuations,
        backtrack: Backtrack,
        transliteration_uppercase: bool,
        root_caps_lock: bool,
        keep_panel_when_single: bool,
        panel_is_passive: bool,
    ) {
        self.pending = Some(Pending {
            candidates,
            index: 0,
            continuations,
            backtrack,
            transliteration_uppercase,
            root_caps_lock,
            keep_panel_when_single,
            panel_is_passive,
            explicitly_navigated: false,
        });
    }

    fn is_ascii_letter(text: &str) -> bool {
        text.len() == 1 && text.as_bytes()[0].is_ascii_alphabetic()
    }

    fn normalized_letter(text: &str, uppercase: bool) -> String {
        if Self::is_ascii_letter(text) {
            if uppercase {
                text.to_ascii_uppercase()
            } else {
                text.to_ascii_lowercase()
            }
        } else {
            text.to_string()
        }
    }

    fn replace_transliteration_candidates(
        &mut self,
        candidates: Vec<InputCandidate>,
        typed_prefix: String,
        uppercase: bool,
        keep_panel_when_single: bool,
    ) -> Vec<TextEffect> {
        let Some(mut value) = self.pending.clone() else {
            return Vec::new();
        };
        if candidates.is_empty() {
            return Vec::new();
        }
        let old = value.text().to_string();
        value.candidates = candidates;
        value.index = 0;
        value.continuations = Continuations {
            transliteration: Some(typed_prefix.clone()),
            ..Default::default()
        };
        value.backtrack = Backtrack::Sequence(typed_prefix);
        value.transliteration_uppercase = uppercase;
        value.keep_panel_when_single = keep_panel_when_single;
        value.panel_is_passive = false;
        value.explicitly_navigated = false;
        let next_text = value.text().to_string();
        self.pending = Some(value);
        if old == next_text {
            Vec::new()
        } else {
            vec![TextEffect::Mark(next_text)]
        }
    }

    fn start_text(
        &mut self,
        text: &str,
        uppercase: bool,
        symbol_key: Option<&str>,
        caps_lock: bool,
        mut effects: Vec<TextEffect>,
    ) -> InputDecision {
        let catalog = ProfileCatalog::global();
        let profile = catalog.get(&self.config.active_language);

        // 0. Roman numeral `|` mode entry
        if text == "|" && self.config.roman_numerals_enabled && symbol_key.is_none() {
            self.begin(
                vec![InputCandidate::new("|", None)],
                Continuations::default(),
                Backtrack::Roman(String::new()),
                false, false, true, true,
            );
            effects.push(TextEffect::Mark("|".to_string()));
            return InputDecision::new(true, effects);
        }

        // 1. Greek STEM `\` mode entry
        if text == "\\" && self.config.greek_stem_enabled && symbol_key.is_none() {
            self.begin(
                vec![InputCandidate::new("\\", None)],
                Continuations {
                    greek: Some(String::new()),
                    ..Default::default()
                },
                Backtrack::Greek(String::new()),
                false,
                false,
                true,
                true,
            );
            effects.push(TextEffect::Mark("\\".to_string()));
            return InputDecision::new(true, effects);
        }

        // 2. Tilde (`~`) spacing menu
        if text == "~" && symbol_key.is_none() {
            let choices = ProfileCatalog::spacing_candidates(&profile.id);
            self.begin(
                choices,
                Continuations::default(),
                Backtrack::None,
                false,
                false,
                false,
                false,
            );
            effects.push(TextEffect::Mark("~".to_string()));
            return InputDecision::new(true, effects);
        }

        let input_text = Self::normalized_letter(text, uppercase);

        // 3. Cyrillic transliteration root (unmapped ASCII letters like `w` in Russian are absorbed!)
        if profile.is_cyrillic && Self::is_ascii_letter(&input_text) {
            let Some((_cands, can_continue)) = catalog.resolve_cyrillic_transliteration(
                profile,
                &input_text,
                uppercase,
                caps_lock,
            ) else {
                return InputDecision::new(true, effects);
            };

            let family = catalog.resolve_family(
                profile,
                &input_text,
                uppercase,
                symbol_key,
                caps_lock,
                self.config.special_enabled,
                self.config.math_enabled,
            );
            let Some(first) = family.candidates.first().cloned() else {
                return InputDecision::new(true, effects);
            };

            let has_symbol_continuation =
                catalog.has_special_mnemonic_prefix(&input_text, self.config.special_enabled);
            let has_continuation = can_continue || has_symbol_continuation;
            let show_continuable_single_root = family.candidates.len() == 1 && can_continue;

            if family.candidates.len() > 1 || has_continuation {
                self.begin(
                    family.candidates,
                    Continuations {
                        symbol_mnemonic: family.symbol_mnemonic_prefix,
                        transliteration: Some(input_text.clone()),
                        ..Default::default()
                    },
                    Backtrack::Sequence(input_text),
                    uppercase,
                    caps_lock,
                    show_continuable_single_root,
                    show_continuable_single_root,
                );
                effects.push(TextEffect::Mark(first.text));
            } else {
                effects.push(TextEffect::Commit(first.text));
            }
            return InputDecision::new(true, effects);
        }

        // 4. Latin letters, punctuation, currency, and symbols
        let family = catalog.resolve_family(
            profile,
            &input_text,
            uppercase,
            symbol_key,
            caps_lock,
            self.config.special_enabled,
            self.config.math_enabled,
        );
        let Some(first) = family.candidates.first().cloned() else {
            return InputDecision::new(false, effects);
        };

        if family.candidates.len() > 1
            || family.alias_prefix.is_some()
            || family.symbol_mnemonic_prefix.is_some()
        {
            let backtrack = family
                .symbol_mnemonic_prefix
                .clone()
                .map_or(Backtrack::None, Backtrack::SymbolMnemonic);
            self.begin(
                family.candidates,
                Continuations {
                    alias: family.alias_prefix,
                    symbol_mnemonic: family.symbol_mnemonic_prefix,
                    ..Default::default()
                },
                backtrack,
                uppercase,
                caps_lock,
                false,
                false,
            );
            effects.push(TextEffect::Mark(first.text));
            InputDecision::new(true, effects)
        } else if first.text == input_text {
            InputDecision::new(false, effects)
        } else {
            effects.push(TextEffect::Commit(first.text));
            InputDecision::new(true, effects)
        }
    }

    /// Main keystroke state machine matching macOS `PluriKeysSession.handle(_:)` 1:1.
    pub fn handle_key(&mut self, event: DeliveredKey) -> InputDecision {
        if self.is_extended_mode() {
            return self.extended.handle_key(event);
        }

        let catalog = ProfileCatalog::global();
        let profile = catalog.get(&self.config.active_language);
        let greek_style = self.config.effective_greek_mnemonic_style(&profile.id);

        match event {
            DeliveredKey::Text {
                text,
                uppercase,
                symbol_key,
                caps_lock,
            } => {
                if !OutputUnicode::is_safe_output(&text) {
                    return InputDecision::new(false, self.commit());
                }
                let input_text = Self::normalized_letter(&text, uppercase);

                // 0. Active Roman numeral `|...` continuation
                if let Some(current) = self.pending.clone()
                    && !current.explicitly_navigated
                    && let Backtrack::Roman(ref digits) = current.backtrack
                {
                    let ch = input_text.chars().next();
                    let is_digit = input_text.len() == 1 && ch.is_some_and(|c| c.is_ascii_digit());
                    if is_digit && !(digits.is_empty() && input_text == "0") {
                        let next_digits = format!("{digits}{input_text}");
                        if let Ok(val) = next_digits.parse::<u16>()
                            && (1..=3999).contains(&val)
                        {
                            let old = current.text().to_string();
                            let mut value = current;
                            value.candidates = Self::roman_candidates(val);
                            value.index = 0;
                            value.backtrack = Backtrack::Roman(next_digits);
                            value.keep_panel_when_single = true;
                            value.panel_is_passive = false;
                            value.explicitly_navigated = false;
                            let new = value.text().to_string();
                            self.pending = Some(value);
                            let effects = if old == new { Vec::new() } else { vec![TextEffect::Mark(new)] };
                            return InputDecision::new(true, effects);
                        }
                    }
                    let effects = self.commit();
                    return self.start_text(&text, uppercase, symbol_key.as_deref(), caps_lock, effects);
                }

                // A. Active Greek STEM `\...` continuation
                if let Some(current) = self.pending.clone()
                    && let Some(ref prefix) = current.continuations.greek
                {
                    if Self::is_ascii_letter(&input_text) || input_text == "'" {
                        let combined = format!("{prefix}{input_text}");
                        if let Some(m) =
                            catalog.resolve_greek_stem(&combined, greek_style, &profile.id)
                        {
                            let mut value = current;
                            let old = value.text().to_string();
                            let keep_single = m.has_exact && m.candidates.len() == 1;
                            value.candidates = m.candidates;
                            value.index = 0;
                            value.continuations = Continuations {
                                greek: Some(m.prefix.clone()),
                                ..Default::default()
                            };
                            value.backtrack = Backtrack::Greek(m.prefix);
                            value.transliteration_uppercase = false;
                            value.keep_panel_when_single = keep_single;
                            value.panel_is_passive = false;
                            value.explicitly_navigated = false;
                            let next_text = value.text().to_string();
                            self.pending = Some(value);
                            return InputDecision::new(
                                true,
                                if old == next_text {
                                    Vec::new()
                                } else {
                                    vec![TextEffect::Mark(next_text)]
                                },
                            );
                        }
                    }

                    // Non-matching letter/punctuation commits current Greek selection and starts fresh!
                    let effects = self.commit();
                    return self.start_text(
                        &text,
                        uppercase,
                        symbol_key.as_deref(),
                        caps_lock,
                        effects,
                    );
                }

                // B. Special 2-letter mnemonic (`tm` / `TM` -> `[literal, ™]`) checked BEFORE Cyrillic!
                if let Some(current) = self.pending.clone()
                    && let Some(ref prefix) = current.continuations.symbol_mnemonic
                    && prefix.chars().count() == 1
                    && let Some(choices) = catalog.resolve_symbol_mnemonic(
                        profile,
                        prefix,
                        &input_text,
                        self.config.special_enabled,
                    )
                    && !choices.is_empty()
                {
                    let old = current.text().to_string();
                    let full_mnemonic = format!("{prefix}{input_text}");
                    let first_text = choices[0].text.clone();
                    self.begin(
                        choices,
                        Continuations {
                            symbol_mnemonic: Some(full_mnemonic.clone()),
                            ..Default::default()
                        },
                        Backtrack::SymbolMnemonic(full_mnemonic),
                        current.transliteration_uppercase,
                        current.root_caps_lock,
                        false,
                        false,
                    );
                    return InputDecision::new(
                        true,
                        if old == first_text {
                            Vec::new()
                        } else {
                            vec![TextEffect::Mark(first_text)]
                        },
                    );
                }

                // C. Cyrillic multi-letter transliteration continuation (`sh`, `shch`, `lj`, `nj`, `dz`)
                if let Some(current) = self.pending.clone()
                    && let Some(ref prefix) = current.continuations.transliteration
                    && Self::is_ascii_letter(&input_text)
                {
                    let combined = format!("{prefix}{input_text}");
                    if let Some((cands, _can_continue)) = catalog.resolve_cyrillic_transliteration(
                        profile,
                        &combined,
                        current.transliteration_uppercase,
                        false,
                    ) {
                        let keep_single = cands.len() == 1;
                        let effects = self.replace_transliteration_candidates(
                            cands,
                            combined,
                            current.transliteration_uppercase,
                            keep_single,
                        );
                        return InputDecision::new(true, effects);
                    }

                    let effects = self.commit();
                    return self.start_text(
                        &text,
                        uppercase,
                        symbol_key.as_deref(),
                        caps_lock,
                        effects,
                    );
                }

                // D. Latin 2-key alias (`ae`, `oe`, `ss`, `aa`, `ue`, `ij`, `th`, `dh`) when index == 0
                if let Some(current) = self.pending.clone()
                    && let Some(ref prefix) = current.continuations.alias
                    && current.index == 0
                    && let Some(choices) = catalog.resolve_latin_alias(profile, prefix, &input_text)
                    && !choices.is_empty()
                {
                    let first_text = choices[0].text.clone();
                    let full_seq = format!("{prefix}{input_text}");
                    let is_upper = prefix != &prefix.to_lowercase();
                    self.begin(
                        choices,
                        Continuations::default(),
                        Backtrack::Sequence(full_seq),
                        is_upper,
                        current.root_caps_lock,
                        false,
                        false,
                    );
                    return InputDecision::new(true, vec![TextEffect::Mark(first_text)]);
                }

                // Otherwise commit active composition and start new root
                let effects = self.commit();
                self.start_text(&text, uppercase, symbol_key.as_deref(), caps_lock, effects)
            }

            DeliveredKey::Up | DeliveredKey::Down => {
                let Some(mut value) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };
                if !value.shows_panel() {
                    return InputDecision::new(false, self.commit());
                }
                if value.candidates.len() <= 1 {
                    return if value.captures_panel_keys() {
                        InputDecision::new(true, Vec::new())
                    } else {
                        InputDecision::new(false, self.commit())
                    };
                }

                let old = value.text().to_string();
                let old_index = value.index;
                let max_index = value.candidates.len() - 1;
                let new_index = if event == DeliveredKey::Up {
                    old_index.saturating_sub(1)
                } else {
                    (old_index + 1).min(max_index)
                };

                // Clamped at boundary (e.g. pressing Up on row 0): absorb key WITHOUT setting
                // `explicitly_navigated` or clearing forward continuations (`PluriKeysSession.swift:431`)!
                if new_index == old_index {
                    return InputDecision::new(true, Vec::new());
                }

                value.index = new_index;
                value.continuations = Continuations::default();
                value.keep_panel_when_single = false;
                value.panel_is_passive = false;
                value.explicitly_navigated = true;
                let next_text = value.text().to_string();
                self.pending = Some(value);
                InputDecision::new(
                    true,
                    if old == next_text {
                        Vec::new()
                    } else {
                        vec![TextEffect::Mark(next_text)]
                    },
                )
            }

            DeliveredKey::Space => {
                let captured = self.pending.as_ref().is_some_and(|p| {
                    p.shows_panel()
                        && p.continuations.greek.as_deref() != Some("")
                        && !matches!(p.backtrack, Backtrack::Roman(ref d) if d.is_empty())
                });
                InputDecision::new(captured, self.commit())
            }

            DeliveredKey::Enter => {
                // Absorb Return only when confirming an explicit Up/Down choice or non-empty Greek command;
                // pass Return through on untouched defaults (`PluriKeysSession.swift:448`).
                let captured = self.pending.as_ref().is_some_and(|p| {
                    p.captures_enter_key() && p.continuations.greek.as_deref() != Some("")
                });
                InputDecision::new(captured, self.commit())
            }

            DeliveredKey::Escape => {
                if self.pending.is_none() {
                    return InputDecision::new(false, Vec::new());
                }
                InputDecision::new(true, self.cancel())
            }

            DeliveredKey::Backspace => {
                let Some(mut value) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };

                match value.backtrack.clone() {
                    Backtrack::Roman(digits) => {
                        if digits.is_empty() {
                            return InputDecision::new(true, self.cancel());
                        }
                        let mut chars = digits.chars();
                        chars.next_back();
                        let shortened = chars.as_str().to_string();
                        let old = value.text().to_string();
                        if shortened.is_empty() {
                            value.candidates = vec![InputCandidate::new("|", None)];
                            value.index = 0;
                            value.backtrack = Backtrack::Roman(String::new());
                            value.keep_panel_when_single = true;
                            value.panel_is_passive = true;
                            value.explicitly_navigated = false;
                        } else if let Ok(val) = shortened.parse::<u16>() && (1..=3999).contains(&val) {
                            value.candidates = Self::roman_candidates(val);
                            value.index = 0;
                            value.backtrack = Backtrack::Roman(shortened);
                            value.keep_panel_when_single = true;
                            value.panel_is_passive = false;
                            value.explicitly_navigated = false;
                        } else {
                            return InputDecision::new(true, self.cancel());
                        }
                        let next_text = value.text().to_string();
                        self.pending = Some(value);
                        InputDecision::new(
                            true,
                            if old == next_text { Vec::new() } else { vec![TextEffect::Mark(next_text)] },
                        )
                    }
                    Backtrack::Greek(greek) => {
                        if greek.is_empty() {
                            return InputDecision::new(true, self.cancel());
                        }
                        let mut chars = greek.chars();
                        chars.next_back();
                        let shortened = chars.as_str().to_string();
                        let old = value.text().to_string();
                        if shortened.is_empty() {
                            value.candidates = vec![InputCandidate::new("\\", None)];
                            value.index = 0;
                            value.continuations = Continuations {
                                greek: Some(String::new()),
                                ..Default::default()
                            };
                            value.backtrack = Backtrack::Greek(String::new());
                            value.transliteration_uppercase = false;
                            value.keep_panel_when_single = true;
                            value.panel_is_passive = true;
                            value.explicitly_navigated = false;
                        } else if let Some(m) =
                            catalog.resolve_greek_stem(&shortened, greek_style, &profile.id)
                        {
                            let keep_single = m.has_exact && m.candidates.len() == 1;
                            value.candidates = m.candidates;
                            value.index = 0;
                            value.continuations = Continuations {
                                greek: Some(m.prefix.clone()),
                                ..Default::default()
                            };
                            value.backtrack = Backtrack::Greek(m.prefix);
                            value.transliteration_uppercase = false;
                            value.keep_panel_when_single = keep_single;
                            value.panel_is_passive = false;
                            value.explicitly_navigated = false;
                        } else {
                            return InputDecision::new(true, self.cancel());
                        }
                        let next_text = value.text().to_string();
                        self.pending = Some(value);
                        InputDecision::new(
                            true,
                            if old == next_text {
                                Vec::new()
                            } else {
                                vec![TextEffect::Mark(next_text)]
                            },
                        )
                    }

                    Backtrack::SymbolMnemonic(mnemonic) if mnemonic.chars().count() > 1 => {
                        let mut chars = mnemonic.chars();
                        chars.next_back();
                        let shortened = chars.as_str().to_string();
                        let upper = shortened != shortened.to_lowercase();
                        let family = catalog.resolve_family(
                            profile,
                            &shortened,
                            upper,
                            None,
                            value.root_caps_lock,
                            self.config.special_enabled,
                            self.config.math_enabled,
                        );
                        if family.candidates.is_empty() {
                            return InputDecision::new(true, self.cancel());
                        }
                        let old = value.text().to_string();
                        value.candidates = family.candidates;
                        value.index = 0;
                        value.explicitly_navigated = false;
                        if profile.is_cyrillic
                            && let Some((_cands, can_continue)) = catalog
                                .resolve_cyrillic_transliteration(
                                    profile,
                                    &shortened,
                                    upper,
                                    value.root_caps_lock,
                                )
                        {
                            let show_single = value.candidates.len() == 1 && can_continue;
                            value.continuations = Continuations {
                                symbol_mnemonic: family.symbol_mnemonic_prefix,
                                transliteration: Some(shortened.clone()),
                                ..Default::default()
                            };
                            value.backtrack = Backtrack::Sequence(shortened);
                            value.transliteration_uppercase = upper;
                            value.keep_panel_when_single = show_single;
                            value.panel_is_passive = show_single;
                        } else {
                            value.continuations = Continuations {
                                alias: family.alias_prefix,
                                symbol_mnemonic: family.symbol_mnemonic_prefix.clone(),
                                ..Default::default()
                            };
                            value.backtrack = family
                                .symbol_mnemonic_prefix
                                .map_or(Backtrack::None, Backtrack::SymbolMnemonic);
                            value.transliteration_uppercase = upper;
                            value.keep_panel_when_single = false;
                            value.panel_is_passive = false;
                        }
                        let next_text = value.text().to_string();
                        self.pending = Some(value);
                        InputDecision::new(
                            true,
                            if old == next_text {
                                Vec::new()
                            } else {
                                vec![TextEffect::Mark(next_text)]
                            },
                        )
                    }

                    Backtrack::Sequence(prefix) if prefix.chars().count() > 1 => {
                        let mut chars = prefix.chars();
                        chars.next_back();
                        let shortened = chars.as_str().to_string();
                        let candidates: Vec<InputCandidate>;
                        let mut alias_prefix: Option<String> = None;
                        let mut symbol_mnemonic_prefix: Option<String> = None;
                        let keep_panel_when_single: bool;
                        let panel_is_passive: bool;

                        if shortened.chars().count() == 1 {
                            let family = catalog.resolve_family(
                                profile,
                                &shortened,
                                value.transliteration_uppercase,
                                None,
                                value.root_caps_lock,
                                self.config.special_enabled,
                                self.config.math_enabled,
                            );
                            candidates = family.candidates;
                            alias_prefix = family.alias_prefix;
                            symbol_mnemonic_prefix = family.symbol_mnemonic_prefix;
                            let can_continue = catalog
                                .resolve_cyrillic_transliteration(
                                    profile,
                                    &shortened,
                                    value.transliteration_uppercase,
                                    value.root_caps_lock,
                                )
                                .is_some_and(|(_, cont)| cont);
                            let show_single = candidates.len() == 1 && can_continue;
                            keep_panel_when_single = show_single;
                            panel_is_passive = show_single;
                        } else if let Some((cands, _)) = catalog.resolve_cyrillic_transliteration(
                            profile,
                            &shortened,
                            value.transliteration_uppercase,
                            false,
                        ) {
                            keep_panel_when_single = cands.len() == 1;
                            panel_is_passive = false;
                            candidates = cands;
                        } else {
                            return InputDecision::new(true, self.cancel());
                        }

                        if candidates.is_empty() {
                            return InputDecision::new(true, self.cancel());
                        }
                        let old = value.text().to_string();
                        value.candidates = candidates;
                        value.index = 0;
                        value.continuations = Continuations {
                            alias: alias_prefix,
                            symbol_mnemonic: symbol_mnemonic_prefix.clone(),
                            transliteration: profile.is_cyrillic.then(|| shortened.clone()),
                            greek: None,
                        };
                        value.backtrack = if profile.is_cyrillic {
                            Backtrack::Sequence(shortened)
                        } else {
                            symbol_mnemonic_prefix
                                .map_or(Backtrack::None, Backtrack::SymbolMnemonic)
                        };
                        value.keep_panel_when_single = keep_panel_when_single;
                        value.panel_is_passive = panel_is_passive;
                        value.explicitly_navigated = false;
                        let next_text = value.text().to_string();
                        self.pending = Some(value);
                        InputDecision::new(
                            true,
                            if old == next_text {
                                Vec::new()
                            } else {
                                vec![TextEffect::Mark(next_text)]
                            },
                        )
                    }

                    _ => InputDecision::new(true, self.cancel()),
                }
            }

            DeliveredKey::Left | DeliveredKey::Right | DeliveredKey::Boundary => {
                InputDecision::new(false, self.commit())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{QuotePreviewStyle, quote_role};
    use crate::config::{CycleChoice, DisplayLocaleRegistry, EXTENDED_CHARACTERS_ID, GreekMnemonicStyle};
    use crate::guide::{ExtendedGuideDocument, InputGuideCatalog};
    use crate::shortcut::{ShortcutBinding, ShortcutPreferences, ShortcutValidator};

    fn key_text(s: &str) -> DeliveredKey {
        let upper = s.len() == 1 && s.as_bytes()[0].is_ascii_uppercase();
        DeliveredKey::Text {
            text: s.to_string(),
            uppercase: upper,
            symbol_key: None,
            caps_lock: false,
        }
    }

    fn test_config(lang: &str) -> PluriKeysConfig {
        PluriKeysConfig {
            active_language: lang.to_string(),
            enabled_languages: vec![lang.to_string()],
            special_enabled: true,
            math_enabled: true,
            greek_stem_enabled: true,
            extended_characters_enabled: false,
            ui_locale: "en-US".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn default_config_matches_macos_opt_in_defaults() {
        let cfg = PluriKeysConfig::default();
        assert_eq!(cfg.active_language, "en");
        assert_eq!(cfg.enabled_languages, vec!["en"]);
        assert!(!cfg.special_enabled);
        assert!(!cfg.math_enabled);
        assert!(!cfg.greek_stem_enabled);
        assert!(!cfg.extended_characters_enabled);
        assert_eq!(cfg.ui_locale, "system");
    }

    #[test]
    fn latin_alias_order_puts_literal_first_and_converted_second() {
        let mut session = PluriKeysSession::new(test_config("de"));
        let _ = session.handle_key(key_text("a"));
        let d = session.handle_key(key_text("e"));
        assert!(d.consumed);
        assert_eq!(session.marked_text().as_deref(), Some("ae"));
        let view = session.candidate_panel_view().unwrap();
        assert_eq!(view.rows[0].glyph, "ae");
        assert_eq!(view.rows[1].glyph, "ä");

        // Pressing Space immediately commits literal "ae", Down + Space commits "ä"
        let _ = session.handle_key(DeliveredKey::Down);
        assert_eq!(session.marked_text().as_deref(), Some("ä"));
    }

    #[test]
    fn english_profile_suppresses_latin_aliases() {
        let mut session = PluriKeysSession::new(test_config("en"));
        let d = session.handle_key(key_text("a"));
        assert!(!d.consumed);
    }

    #[test]
    fn greek_native_mnemonics_use_index_paired_glyphs_across_all_profiles() {
        // Ukrainian `\hama` -> `γ`, Russian `\ljambda` -> `λ`, Belarusian `\ameha` -> `ω`,
        // German `\my` -> `μ`, Spanish `\dseta` -> `ζ`
        for (lang, cmd, expected) in [
            ("uk-Cyrl", "hama", "γ"),
            ("ru-Cyrl", "ljambda", "λ"),
            ("be-Cyrl", "ameha", "ω"),
            ("de", "my", "μ"),
            ("es", "dseta", "ζ"),
            ("fi", "theeta", "θ"),
        ] {
            let mut cfg = test_config(lang);
            cfg.greek_mnemonic_style = GreekMnemonicStyle::Native;
            let mut session = PluriKeysSession::new(cfg);
            let _ = session.handle_key(key_text("\\"));
            for ch in cmd.chars() {
                let _ = session.handle_key(key_text(&ch.to_string()));
            }
            assert_eq!(
                session.marked_text().as_deref(),
                Some(expected),
                "failed native Greek mnemonic \\{cmd} in {lang}"
            );
        }
    }

    #[test]
    fn greek_case_discipline_and_non_matching_auto_commit() {
        let mut session = PluriKeysSession::new(test_config("en"));
        // `\ALPHA` -> `Α` (all-caps allowed)
        let _ = session.handle_key(key_text("\\"));
        for ch in "ALPHA".chars() {
            let _ = session.handle_key(key_text(&ch.to_string()));
        }
        assert_eq!(session.marked_text().as_deref(), Some("Α"));
        let view = session.candidate_panel_view().unwrap();
        // Exact match has 1 candidate (no redundant `\ALPHA` row) and hint without leading backslash
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].hint.as_deref(), Some("Alpha"));

        // Mixed-case `\aL` fails Greek lookup, commits `\a`, and starts `L`
        session.clear();
        let _ = session.handle_key(key_text("\\"));
        let _ = session.handle_key(key_text("a"));
        let d = session.handle_key(key_text("L"));
        assert!(d.effects.contains(&TextEffect::Commit("\\a".to_string())));
    }

    #[test]
    fn cyrillic_unmapped_ascii_is_absorbed_and_special_tm_works() {
        let mut session = PluriKeysSession::new(test_config("ru-Cyrl"));
        // `w` has no mapping in Russian -> absorbed (`consumed = true`, no Latin leak!)
        let w = session.handle_key(key_text("w"));
        assert!(w.consumed);
        assert!(w.effects.is_empty());

        // `t` + `m` in Russian with Special enabled -> `["тм", "™"]`!
        let _ = session.handle_key(key_text("t"));
        assert_eq!(session.marked_text().as_deref(), Some("т"));
        let tm = session.handle_key(key_text("m"));
        assert!(tm.consumed);
        let view = session.candidate_panel_view().unwrap();
        assert_eq!(view.rows[0].glyph, "тм");
        assert_eq!(view.rows[1].glyph, "™");

        // Backspace from `тм` restores Russian `т` root with `transliteration: "t"` intact!
        let _ = session.handle_key(DeliveredKey::Backspace);
        assert_eq!(session.marked_text().as_deref(), Some("т"));
    }

    #[test]
    fn cyrillic_narrowed_single_candidate_keeps_active_panel_for_space_commit() {
        let mut session = PluriKeysSession::new(test_config("ru-Cyrl-x-anglo"));
        for ch in "shch".chars() {
            let _ = session.handle_key(key_text(&ch.to_string()));
        }
        assert_eq!(session.marked_text().as_deref(), Some("щ"));
        assert!(session.panel_presentation().is_some());
        // Space commits `щ` AND is absorbed (`consumed = true`) so no stray space is typed
        let sp = session.handle_key(DeliveredKey::Space);
        assert!(sp.consumed);
        assert_eq!(sp.effects, vec![TextEffect::Commit("щ".to_string())]);
    }

    #[test]
    fn clamped_up_at_top_preserves_continuations_and_enter_passthrough() {
        let mut session = PluriKeysSession::new(test_config("de"));
        let _ = session.handle_key(key_text("a"));
        // Pressing Up while already at index 0 is clamped -> must NOT clear `ae` alias continuation
        // and must NOT set `explicitly_navigated`!
        let up = session.handle_key(DeliveredKey::Up);
        assert!(up.consumed);
        let ae = session.handle_key(key_text("e"));
        assert!(ae.consumed);
        assert_eq!(session.marked_text().as_deref(), Some("ae"));

        // Enter on untouched default commits "ae" and passes Enter through (`consumed = false`)
        let ent = session.handle_key(DeliveredKey::Enter);
        assert!(!ent.consumed);
        assert_eq!(ent.effects, vec![TextEffect::Commit("ae".to_string())]);
    }

    #[test]
    fn shifted_double_quote_appends_russian_uppercase_signs_inverted_by_capslock() {
        let mut session = PluriKeysSession::new(test_config("ru-Cyrl"));
        let _ = session.handle_key(DeliveredKey::Text {
            text: "\"".to_string(),
            uppercase: false,
            symbol_key: None,
            caps_lock: false,
        });
        let view = session.candidate_panel_view().unwrap();
        let glyphs: Vec<&str> = view.rows.iter().map(|r| r.glyph.as_str()).collect();
        assert!(glyphs.contains(&"Ь"));
        assert!(glyphs.contains(&"Ъ"));

        // With CapsLock ON, trailing signs invert to lowercase `ь` / `ъ`
        session.clear();
        let _ = session.handle_key(DeliveredKey::Text {
            text: "\"".to_string(),
            uppercase: false,
            symbol_key: None,
            caps_lock: true,
        });
        let view_caps = session.candidate_panel_view().unwrap();
        let glyphs_caps: Vec<&str> = view_caps.rows.iter().map(|r| r.glyph.as_str()).collect();
        assert!(glyphs_caps.contains(&"ь"));
        assert!(glyphs_caps.contains(&"ъ"));
    }

    #[test]
    fn typography_quote_roles_and_regional_annotations_match_macos() {
        assert_eq!(quote_role("”", "fi", false), "quote.double.shared");
        assert_eq!(quote_role("”", "sv", false), "quote.double.shared");
        assert_eq!(quote_role("“", "nl", false), "quote.double.shared");
        assert_eq!(quote_role("“", "be-Cyrl", false), "quote.double.shared");
        assert_eq!(quote_role("’", "fr", true), "quote.apostrophe");
        assert_eq!(quote_role("„", "ru-Cyrl", true), "quote.double.secondary.open");

        // Belarusian ruble `Br` triggers BelarusianRuble preview style in `be-Cyrl`
        let be = ProfileCatalog::global().get("be-Cyrl");
        let row = LocalizationCatalog::global().format_candidate(
            &InputCandidate::new("Br", None),
            be,
            "zh-Hans",
            GreekMnemonicStyle::English,
        );
        assert_eq!(row.preview_style, QuotePreviewStyle::BelarusianRuble);
        assert!(row.annotation.as_deref().unwrap_or("").contains("Беларускі рубель"));
    }

    #[test]
    fn display_locale_registry_resolves_traditional_chinese_region_agnostically() {
        assert_eq!(DisplayLocaleRegistry::matching("zh-Hant").map(|l| l.id), Some("zh-Hant"));
        assert_eq!(DisplayLocaleRegistry::matching("zh-HK").map(|l| l.id), Some("zh-Hant"));
        assert_eq!(DisplayLocaleRegistry::matching("zh-TW").map(|l| l.id), Some("zh-Hant"));
        let resolved =
            DisplayLocaleRegistry::resolve(&["zh-HK".to_string(), "fr-CA".to_string()]);
        assert_eq!(resolved.id, "zh-Hant");
    }

    #[test]
    fn extended_characters_five_column_and_cascade_match_macos() {
        let mut cfg = test_config("en");
        cfg.extended_characters_enabled = true;
        cfg.active_language = EXTENDED_CHARACTERS_ID.to_string();
        cfg.ui_locale = "zh-Hans".to_string();
        let mut session = PluriKeysSession::new(cfg);

        // 1. Titlecase digraph `Dz` -> `["Dz", "ǅ", "ǲ"]`, `DZ` -> `["DZ", "Ǆ", "Ǳ"]`
        let _ = session.handle_key(key_text("D"));
        let _ = session.handle_key(key_text("z"));
        let Some(PanelPresentation::Extended(ext)) = session.panel_presentation() else {
            panic!("expected Extended presentation");
        };
        let glyphs: Vec<&str> = ext.rows.iter().map(|r| r.glyph.as_str()).collect();
        assert_eq!(glyphs, vec!["Dz", "ǅ", "ǲ"]);
        assert_eq!(ext.column_headers[0], "字符");
        assert_eq!(ext.column_headers[2], "常用语言");
        assert!(!ext.rows[1].name.is_empty());

        // 2. Backtick `` ` `` Cascade View live first-character preview & Right/Left navigation
        session.clear();
        let _ = session.handle_key(key_text("`"));
        assert_eq!(session.marked_text().as_deref(), Some("`"));
        let _ = session.handle_key(DeliveredKey::Down); // first hub category (e.g. Cyrillic / Greek / Latin)
        let preview = session.marked_text().unwrap();
        assert_ne!(preview, "`");
        let Some(PanelPresentation::Extended(hub_ext)) = session.panel_presentation() else {
            panic!("expected cascade view");
        };
        assert!(hub_ext.cascade.is_some());
        assert!(!hub_ext.selection_active); // focus is on left category pane!

        let _ = session.handle_key(DeliveredKey::Right);
        let Some(PanelPresentation::Extended(char_ext)) = session.panel_presentation() else {
            panic!("expected cascade character focus");
        };
        assert!(char_ext.selection_active);
        assert!(char_ext.cascade.unwrap().focus_on_characters);
    }

    #[test]
    fn input_guide_and_shortcut_validator_work() {
        let ru_orth = InputGuideCatalog::orthography_mappings("ru-Cyrl", true);
        assert_eq!(ru_orth.len(), 2);
        assert_eq!(ru_orth[0].mapping.keys, "Shift+'");

        let doc = ExtendedGuideDocument::build();
        assert!(doc.chapters.len() >= 15);
        assert!(doc.total_rows() > 700);

        let prefs = ShortcutPreferences::default();
        // Win+Space is reserved by Windows
        assert!(ShortcutValidator::validate(
            ShortcutBinding::new(0x20, ShortcutBinding::WIN),
            ShortcutAction::NextLanguage,
            &prefs
        )
        .is_err());
        // Ctrl+Alt+S conflicts with European AltGr
        assert!(ShortcutValidator::validate(
            ShortcutBinding::new(0x53, ShortcutBinding::CTRL | ShortcutBinding::ALT),
            ShortcutAction::ToggleSpecial,
            &prefs
        )
        .is_err());
        // Ctrl+Shift+Alt+S is valid
        assert!(ShortcutValidator::validate(
            ShortcutBinding::new(
                0x53,
                ShortcutBinding::CTRL | ShortcutBinding::ALT | ShortcutBinding::SHIFT
            ),
            ShortcutAction::ToggleSpecial,
            &prefs
        )
        .is_ok());
    }

    #[test]
    fn settings_cycle_ordering_and_35_locale_selection_work() {
        assert_eq!(CycleChoice::all_choices().len(), 31);

        let mut cfg = PluriKeysConfig::default();
        assert_eq!(
            cfg.ordered_cycle_choices(),
            vec![CycleChoice::Language("en".to_string())]
        );

        // Cannot disable the sole remaining choice
        assert!(!cfg.toggle_choice(CycleChoice::Language("en".to_string())));

        // Enable Extended Characters + French, reorder Extended Characters between them
        assert!(cfg.toggle_choice(CycleChoice::Extended));
        assert!(cfg.toggle_choice(CycleChoice::Language("fr".to_string())));
        assert_eq!(cfg.ordered_cycle_choices().len(), 3);
        assert!(cfg.move_choice(1, 2));
        assert_eq!(
            cfg.ordered_cycle_choices(),
            vec![
                CycleChoice::Language("en".to_string()),
                CycleChoice::Language("fr".to_string()),
                CycleChoice::Extended,
            ]
        );

        // Disabling both standard profiles leaves Extended Characters as sole active mode with hidden fallback
        assert!(cfg.toggle_choice(CycleChoice::Language("en".to_string())));
        assert!(cfg.toggle_choice(CycleChoice::Language("fr".to_string())));
        assert_eq!(cfg.ordered_cycle_choices(), vec![CycleChoice::Extended]);
        assert_eq!(cfg.active_language, EXTENDED_CHARACTERS_ID);
        assert!(cfg.extended_characters_hidden_fallback.is_some());
        assert!(!cfg.toggle_choice(CycleChoice::Extended));

        // 35-locale display language override + Follow System round-trip
        cfg.set_display_language_selection("de-CH");
        assert_eq!(cfg.resolved_display_locale(&["en-US".to_string()]).id, "de-CH");
        cfg.set_display_language_selection("fr-CA");
        assert_eq!(cfg.resolved_display_locale(&["en-US".to_string()]).id, "fr-CA");
        cfg.set_display_language_selection("system");
        assert_eq!(cfg.ui_locale, "system");
        assert!(cfg.precise_display_locale.is_none());
    }

    #[test]
    fn german_selected_umlaut_followed_by_unmapped_letter_commits_and_passes_through() {
        let mut session = PluriKeysSession::new(test_config("de"));
        let d_o = session.handle_key(key_text("o"));
        assert!(d_o.consumed);
        assert_eq!(session.marked_text().as_deref(), Some("o"));

        let d_down = session.handle_key(DeliveredKey::Down);
        assert!(d_down.consumed);
        assert_eq!(session.marked_text().as_deref(), Some("ö"));

        let d_e = session.handle_key(key_text("e"));
        assert!(!d_e.consumed);
        assert_eq!(d_e.effects, vec![TextEffect::Commit("ö".to_string())]);
        assert!(!session.is_composing());
    }

    #[test]
    fn single_language_cycle_is_noop_and_preserves_composition() {
        let mut session = PluriKeysSession::new(test_config("de"));
        assert!(!session.can_cycle_language());
        let _ = session.handle_key(key_text("o"));
        assert_eq!(session.marked_text().as_deref(), Some("o"));

        assert_eq!(session.cycle_language(), None);
        assert_eq!(session.execute_shortcut(ShortcutAction::NextLanguage), None);
        assert_eq!(session.marked_text().as_deref(), Some("o"));
    }

    #[test]
    fn extended_hub_boundary_discards_preview() {
        let mut cfg = test_config("en");
        cfg.extended_characters_enabled = true;
        cfg.active_language = EXTENDED_CHARACTERS_ID.to_string();
        let mut session = PluriKeysSession::new(cfg);

        let _ = session.handle_key(key_text("`"));
        let _ = session.handle_key(DeliveredKey::Down);
        assert!(session.is_composing());

        let boundary = session.handle_key(DeliveredKey::Boundary);
        assert!(!boundary.consumed);
        assert_eq!(boundary.effects, vec![TextEffect::Commit(String::new())]);
        assert!(!session.is_composing());
    }

    #[test]
    fn roman_selected_candidate_commits_before_next_digit() {
        let mut session = PluriKeysSession::new(test_config("en"));
        session.set_read_only_config(true);

        // Bare `|` + Space passes Space through
        let _ = session.handle_key(key_text("|"));
        let d_space = session.handle_key(DeliveredKey::Space);
        assert!(!d_space.consumed);
        assert_eq!(d_space.effects, vec![TextEffect::Commit("|".to_string())]);

        // Bare `\` + Space passes Space through
        let _ = session.handle_key(key_text("\\"));
        let d_gspace = session.handle_key(DeliveredKey::Space);
        assert!(!d_gspace.consumed);
        assert_eq!(d_gspace.effects, vec![TextEffect::Commit("\\".to_string())]);

        // `|4` -> Down (`ⅳ`) -> `2` commits `ⅳ` and starts `2` instead of turning into `ⅩⅬⅡ`
        let _ = session.handle_key(key_text("|"));
        let _ = session.handle_key(key_text("4"));
        let _ = session.handle_key(DeliveredKey::Down);
        assert_eq!(session.marked_text().as_deref(), Some("ⅳ"));

        let d_two = session.handle_key(key_text("2"));
        assert!(
            d_two.effects.contains(&TextEffect::Commit("ⅳ".to_string())),
            "expected selected lowercase Roman numeral to commit before digit: {:?}",
            d_two.effects
        );
    }

    #[test]
    fn session_randomized_state_machine_invariants() {
        let mut cfg = test_config("de");
        cfg.enabled_languages = vec![
            "en".to_string(),
            "de".to_string(),
            "fr".to_string(),
            "ru-Cyrl".to_string(),
            "uk-Cyrl".to_string(),
            "sr-Cyrl".to_string(),
        ];
        cfg.extended_characters_enabled = true;
        cfg.special_enabled = true;
        cfg.math_enabled = true;
        cfg.greek_stem_enabled = true;
        cfg.roman_numerals_enabled = true;

        let mut session = PluriKeysSession::new(cfg);
        session.set_read_only_config(true);

        let keys: [&str; 27] = [
            "a", "e", "o", "s", "z", "c", "h", "A", "S", "0", "1", "4", "9", "|", "\\", "~",
            "\"", "'", "-", ".", "$", "`", "!", "?", "\u{0007}", "\u{200B}", "\u{0301}",
        ];

        let mut seed: u64 = 0x5EED_CAFE_1234_5678;
        let mut next_u32 = || -> u32 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 32) as u32
        };

        for step in 0..5000usize {
            let r = next_u32() % 100;
            let decision = match r {
                0..=59 => {
                    let text = keys[(next_u32() as usize) % keys.len()];
                    let uppercase = (next_u32() & 1) != 0;
                    let caps_lock = (next_u32() & 7) == 0;
                    session.handle_key(DeliveredKey::Text {
                        text: text.to_string(),
                        uppercase,
                        symbol_key: None,
                        caps_lock,
                    })
                }
                60..=67 => session.handle_key(DeliveredKey::Down),
                68..=73 => session.handle_key(DeliveredKey::Up),
                74..=79 => session.handle_key(DeliveredKey::Space),
                80..=84 => session.handle_key(DeliveredKey::Enter),
                85..=89 => session.handle_key(DeliveredKey::Backspace),
                90..=92 => {
                    let d = session.handle_key(DeliveredKey::Escape);
                    assert!(!session.is_composing(), "step {step}: Escape left composing state");
                    d
                }
                93..=95 => {
                    let d = session.handle_key(DeliveredKey::Boundary);
                    assert!(!session.is_composing(), "step {step}: Boundary left composing state");
                    d
                }
                96 => {
                    let _ = session.cycle_language();
                    InputDecision::new(false, Vec::new())
                }
                97 => {
                    let _ = session.toggle_greek_stem();
                    InputDecision::new(false, Vec::new())
                }
                98 => {
                    let _ = session.toggle_roman_numerals();
                    InputDecision::new(false, Vec::new())
                }
                _ => {
                    let _ = session.toggle_special();
                    let _ = session.toggle_math();
                    InputDecision::new(false, Vec::new())
                }
            };

            for effect in &decision.effects {
                match effect {
                    TextEffect::Commit(s) | TextEffect::Mark(s) if !s.is_empty() => {
                        assert!(
                            OutputUnicode::is_safe_output(s),
                            "step {step}: unsafe output emitted: {s:?}"
                        );
                    }
                    _ => {}
                }
            }

            if !session.is_composing() {
                assert!(
                    session.panel_presentation().is_none(),
                    "step {step}: panel visible while not composing"
                );
                assert!(
                    session.marked_text().is_none(),
                    "step {step}: marked_text present while not composing"
                );
            }

            if let Some(panel) = session.panel_presentation() {
                match panel {
                    PanelPresentation::Standard(view) => {
                        if !view.rows.is_empty() {
                            assert!(
                                view.selected_index < view.rows.len(),
                                "step {step}: standard selected_index out of bounds"
                            );
                        }
                    }
                    PanelPresentation::Extended(view) => {
                        if !view.rows.is_empty() {
                            assert!(
                                view.selected_index < view.rows.len(),
                                "step {step}: extended selected_index out of bounds"
                            );
                        }
                        assert!(
                            view.first_visible <= view.rows.len(),
                            "step {step}: extended first_visible out of bounds"
                        );
                    }
                }
            }

            // Periodically verify repeated Backspace always drains composition cleanly
            if step % 250 == 249 {
                for _ in 0..32 {
                    if !session.is_composing() {
                        break;
                    }
                    let _ = session.handle_key(DeliveredKey::Backspace);
                }
                assert!(
                    !session.is_composing(),
                    "step {step}: 32 Backspaces failed to drain composition"
                );
            }
        }
    }
}
