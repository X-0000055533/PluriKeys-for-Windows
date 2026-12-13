// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::config::GreekMnemonicStyle;

const PROFILES_JSON: &str = include_str!("../../../data/profiles/language_profiles.json");
const SYMBOLS_JSON: &str = include_str!("../../../data/profiles/symbols.json");
const GREEK_JSON: &str = include_str!("../../../data/profiles/greek_mnemonics.json");

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct InputCandidate {
    pub text: String,
    #[serde(default)]
    pub hint: Option<String>,
}

impl InputCandidate {
    pub fn new(text: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            text: text.into(),
            hint,
        }
    }

    pub fn titlecased_hint(hint: &str) -> String {
        let mut chars = hint.chars();
        match chars.next() {
            Some(first) if first.is_alphabetic() => {
                let mut out = String::with_capacity(hint.len());
                for c in first.to_uppercase() {
                    out.push(c);
                }
                for c in chars {
                    for lc in c.to_lowercase() {
                        out.push(lc);
                    }
                }
                out
            }
            _ => hint.to_string(),
        }
    }

    /// Exact port of macOS `InputCandidate.cased(_ uppercase:, allCaps:)`.
    pub fn cased(&self, uppercase: bool, all_caps: bool) -> Self {
        if !uppercase {
            return self.clone();
        }
        let cased_text = if self.text == "ß" {
            // Use capital sharp S (ẞ) rather than Unicode's default two-letter "SS" expansion.
            "ẞ".to_string()
        } else if self.text.chars().count() > 1 && !all_caps {
            let mut chars = self.text.chars();
            match chars.next() {
                Some(first) if first.is_alphabetic() => {
                    let mut out = String::with_capacity(self.text.len());
                    for c in first.to_uppercase() {
                        out.push(c);
                    }
                    out.push_str(chars.as_str());
                    out
                }
                _ => self.text.to_uppercase(),
            }
        } else {
            self.text.to_uppercase()
        };
        Self {
            text: cased_text,
            hint: self.hint.as_deref().map(Self::titlecased_hint),
        }
    }
}

/// Output safety validation matching macOS `OutputUnicode`.
pub struct OutputUnicode;

impl OutputUnicode {
    fn is_combining_mark(ch: char) -> bool {
        let u = ch as u32;
        matches!(
            u,
            0x0300..=0x036F
                | 0x0483..=0x0489
                | 0x1AB0..=0x1AFF
                | 0x1DC0..=0x1DFF
                | 0x20D0..=0x20FF
                | 0xFE20..=0xFE2F
        )
    }

    fn is_forbidden_scalar(ch: char) -> bool {
        let u = ch as u32;
        ch.is_control()
            || matches!(
                u,
                0x200B..=0x200F
                    | 0x2028..=0x202E
                    | 0x2060..=0x206F
                    | 0xFEFF
                    | 0xFFF9..=0xFFFB
                    | 0xE000..=0xF8FF
                    | 0xF0000..=0xFFFFD
                    | 0x100000..=0x10FFFD
            )
    }

    pub fn is_safe_output(text: &str) -> bool {
        if text.len() == 1 {
            let b = text.as_bytes()[0];
            if (0x20..=0x7E).contains(&b) {
                return true;
            }
        }
        if text.is_empty() || text.chars().count() > 16 || text.encode_utf16().count() > 64 {
            return false;
        }
        let mut chars = text.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if Self::is_combining_mark(first) || Self::is_forbidden_scalar(first) {
            return false;
        }
        chars.all(|c| !Self::is_forbidden_scalar(c))
    }

    pub fn unique(values: Vec<InputCandidate>) -> Vec<InputCandidate> {
        let mut seen = HashSet::with_capacity(values.len());
        let mut out = Vec::with_capacity(values.len());
        for cand in values {
            if !cand.text.is_empty() && seen.insert(cand.text.clone()) {
                out.push(cand);
            }
        }
        out
    }
}

/// Non-vocalic orthographic signs (Russian ь/ъ, Ukrainian/Belarusian ь/ʼ).
/// Bulgarian ъ is a vowel and excluded here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrthographicSign {
    Soft,
    Hard,
    Apostrophe,
}

impl OrthographicSign {
    pub fn term_key(self) -> &'static str {
        match self {
            Self::Soft => "candidate.term.letter.softSign",
            Self::Hard => "candidate.term.letter.hardSign",
            Self::Apostrophe => "candidate.term.punct.ukrainianApostrophe",
        }
    }

    pub fn semantic_key(self) -> &'static str {
        match self {
            Self::Soft => "letter.softSign",
            Self::Hard => "letter.hardSign",
            Self::Apostrophe => "punct.ukrainianApostrophe",
        }
    }

    pub fn usage_key(self) -> &'static str {
        match self {
            Self::Soft => "settings.guide.orthography.softSignUsage",
            Self::Hard => "settings.guide.orthography.hardSignUsage",
            Self::Apostrophe => "settings.guide.orthography.apostropheUsage",
        }
    }

    pub fn english_name(self) -> &'static str {
        match self {
            Self::Soft => "Soft sign",
            Self::Hard => "Hard sign",
            Self::Apostrophe => "Separating apostrophe",
        }
    }

    pub fn native_term(self, profile_id: &str) -> Option<&'static str> {
        match profile_id {
            "ru-Cyrl" | "ru-Cyrl-x-anglo" => match self {
                Self::Soft => Some("Мягкий знак"),
                Self::Hard => Some("Твёрдый знак"),
                Self::Apostrophe => None,
            },
            "uk-Cyrl" | "uk-Cyrl-x-kmu55" => match self {
                Self::Soft => Some("М’який знак"),
                Self::Apostrophe => Some("Апостроф"),
                Self::Hard => None,
            },
            "be-Cyrl" => match self {
                Self::Soft => Some("Мяккі знак"),
                Self::Apostrophe => Some("Раздзяляльны апостраф"),
                Self::Hard => None,
            },
            _ => None,
        }
    }

    pub fn for_output(text: &str, profile_id: &str) -> Option<Self> {
        match profile_id {
            "ru-Cyrl" | "ru-Cyrl-x-anglo" => match text {
                "ь" | "Ь" => Some(Self::Soft),
                "ъ" | "Ъ" => Some(Self::Hard),
                _ => None,
            },
            "uk-Cyrl" | "uk-Cyrl-x-kmu55" | "be-Cyrl" => match text {
                "ь" | "Ь" => Some(Self::Soft),
                "ʼ" => Some(Self::Apostrophe),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageProfile {
    pub id: String,
    pub display_name: String,
    pub is_cyrillic: bool,
    pub typography_base: String,
    #[serde(default)]
    pub requires_qualified_display_name: bool,
    #[serde(default)]
    pub families: HashMap<String, Vec<InputCandidate>>,
    #[serde(default)]
    pub aliases: HashMap<String, String>,
    #[serde(default)]
    pub double_quotes: Vec<String>,
    #[serde(default)]
    pub single_quotes: Vec<String>,
    #[serde(default)]
    pub dashes: Vec<String>,
    #[serde(default)]
    pub currency: Vec<String>,
    #[serde(default)]
    pub special: Vec<String>,
    #[serde(default)]
    pub inverted_punctuation: bool,
}

#[derive(Debug, Deserialize)]
struct ProfilesEnvelope {
    profiles: Vec<LanguageProfile>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolsData {
    #[serde(default)]
    pub arrows: Vec<String>,
    #[serde(default)]
    pub excluded_brackets: HashSet<String>,
    #[serde(default)]
    pub special_keys: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub special_mnemonics: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub math_keys: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GreekEntry {
    pub command: String,
    pub glyph: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeGreekEntry {
    pub local_name: String,
    pub command: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GreekMnemonicsData {
    pub canonical_lower: Vec<GreekEntry>,
    pub canonical_upper: Vec<GreekEntry>,
    #[serde(default)]
    pub native_by_profile: HashMap<String, Vec<NativeGreekEntry>>,
}

#[derive(Debug, Clone)]
pub struct ResolvedCandidates {
    pub candidates: Vec<InputCandidate>,
    pub alias_prefix: Option<String>,
    pub symbol_mnemonic_prefix: Option<String>,
    pub has_alias_preview: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GreekMatch {
    pub prefix: String,
    pub candidates: Vec<InputCandidate>,
    pub can_continue: bool,
    pub has_exact: bool,
}

pub struct ProfileCatalog {
    pub profiles: Vec<LanguageProfile>,
    by_id: HashMap<String, usize>,
    pub symbols: SymbolsData,
    pub greek: GreekMnemonicsData,
}

impl ProfileCatalog {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<ProfileCatalog> = OnceLock::new();
        INSTANCE.get_or_init(Self::load)
    }

    fn load() -> Self {
        let env: ProfilesEnvelope =
            serde_json::from_str(PROFILES_JSON).expect("embedded language_profiles.json is valid");
        let symbols: SymbolsData =
            serde_json::from_str(SYMBOLS_JSON).expect("embedded symbols.json is valid");
        let greek: GreekMnemonicsData =
            serde_json::from_str(GREEK_JSON).expect("embedded greek_mnemonics.json is valid");

        let mut by_id = HashMap::with_capacity(env.profiles.len());
        for (idx, p) in env.profiles.iter().enumerate() {
            by_id.insert(p.id.clone(), idx);
        }

        Self {
            profiles: env.profiles,
            by_id,
            symbols,
            greek,
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.by_id.contains_key(id)
    }

    pub fn get(&self, id: &str) -> &LanguageProfile {
        let idx = self.by_id.get(id).copied().unwrap_or(0);
        &self.profiles[idx]
    }

    /// Exact port of macOS `LanguageSpacingPolicy.tildeCandidates(for:)`.
    pub fn spacing_candidates(profile_id: &str) -> Vec<InputCandidate> {
        let mut out = vec![
            InputCandidate::new("~", None),
            InputCandidate::new("\u{00A0}", None),
        ];
        if matches!(profile_id, "fr" | "de" | "es") {
            out.push(InputCandidate::new("\u{202F}", None));
        }
        out.push(InputCandidate::new(" ", None));
        out
    }

    pub fn is_visible_latin_alias_hint(&self, candidate: &InputCandidate, profile_id: &str) -> bool {
        let profile = self.get(profile_id);
        if profile.is_cyrillic {
            return false;
        }
        let Some(hint) = candidate.hint.as_deref().filter(|h| !h.is_empty()) else {
            return false;
        };
        let key = hint.to_lowercase();
        let Some(target) = profile.aliases.get(&key) else {
            return false;
        };
        if candidate.text == *target {
            return hint == key;
        }
        let upper_target = InputCandidate::new(target.clone(), None).cased(true, false).text;
        if candidate.text == upper_target {
            return hint == InputCandidate::titlecased_hint(&key);
        }
        false
    }

    pub fn is_visible_special_mnemonic_hint(&self, candidate: &InputCandidate) -> bool {
        let Some(raw_hint) = candidate.hint.as_deref() else {
            return false;
        };
        if !is_uniform_ascii_letter_case(raw_hint) {
            return false;
        }
        self.symbols
            .special_mnemonics
            .get(&raw_hint.to_lowercase())
            .is_some_and(|vals| vals.iter().any(|v| v == &candidate.text))
    }

    pub fn has_special_mnemonic_prefix(&self, prefix: &str, special_enabled: bool) -> bool {
        if !special_enabled || !is_uniform_ascii_letter_case(prefix) {
            return false;
        }
        let lower = prefix.to_lowercase();
        self.symbols
            .special_mnemonics
            .keys()
            .any(|k| k.starts_with(&lower) && k.len() > lower.len())
    }

    pub fn special_mnemonic_previews(
        &self,
        prefix: &str,
        profile: &LanguageProfile,
        special_enabled: bool,
    ) -> Vec<InputCandidate> {
        if !special_enabled || !is_uniform_ascii_letter_case(prefix) {
            return Vec::new();
        }
        let lower = prefix.to_lowercase();
        let is_upper = prefix == prefix.to_uppercase() && prefix != lower;
        let mut keys: Vec<&String> = self
            .symbols
            .special_mnemonics
            .keys()
            .filter(|k| k.starts_with(&lower) && k.len() > lower.len())
            .collect();
        keys.sort();
        let mut out = Vec::new();
        for key in keys {
            let hint = if is_upper {
                key.to_uppercase()
            } else {
                key.clone()
            };
            if let Some(values) = self.symbols.special_mnemonics.get(key) {
                for val in values {
                    if profile.special.contains(val) && !self.symbols.excluded_brackets.contains(val)
                    {
                        out.push(InputCandidate::new(val.clone(), Some(hint.clone())));
                    }
                }
            }
        }
        OutputUnicode::unique(out)
    }

    fn punctuation(&self, text: &str, profile: &LanguageProfile) -> Vec<String> {
        let ordered: Vec<String> = match text {
            "\"" => profile.double_quotes.clone(),
            "'" => profile.single_quotes.clone(),
            "-" => profile.dashes.clone(),
            "." => vec!["…".to_string()],
            "!" if profile.inverted_punctuation => vec!["¡".to_string()],
            "?" if profile.inverted_punctuation => vec!["¿".to_string()],
            _ => Vec::new(),
        };
        ordered
            .into_iter()
            .filter(|s| !self.symbols.excluded_brackets.contains(s))
            .collect()
    }

    fn other_symbols(
        &self,
        text: &str,
        symbol_key: Option<&str>,
        profile: &LanguageProfile,
        special_enabled: bool,
        math_enabled: bool,
    ) -> Vec<String> {
        let mut values: Vec<String> = Vec::new();
        let is_currency = text == "$" || symbol_key == Some("currency");
        if is_currency {
            values.push("$".to_string());
            for c in &profile.currency {
                if c != "$" {
                    values.push(c.clone());
                }
            }
        }
        let lower = text.to_lowercase();
        let key = symbol_key.unwrap_or(&lower);
        if special_enabled {
            if let Some(glyphs) = self.symbols.special_keys.get(key) {
                for g in glyphs {
                    if profile.special.contains(g) {
                        values.push(g.clone());
                    }
                }
            }
            if key == "-" {
                values.extend(self.symbols.arrows.iter().cloned());
            }
        }
        if math_enabled
            && let Some(glyphs) = self.symbols.math_keys.get(key)
        {
            values.extend(glyphs.iter().cloned());
        }
        values
            .into_iter()
            .filter(|s| !self.symbols.excluded_brackets.contains(s))
            .collect()
    }

    /// Exact port of macOS `PluriKeysCandidateResolver.family(for:uppercase:symbolKey:capsLock:)`.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_family(
        &self,
        profile: &LanguageProfile,
        text: &str,
        uppercase: bool,
        symbol_key: Option<&str>,
        caps_lock: bool,
        special_enabled: bool,
        math_enabled: bool,
    ) -> ResolvedCandidates {
        let lower = text.to_lowercase();
        let quote = text == "'" || text == "\"";
        let language_key = if text == "'" { "'" } else { lower.as_str() };
        let all_caps = uppercase && caps_lock;

        let mut language: Vec<InputCandidate> = profile
            .families
            .get(language_key)
            .map(|fam| fam.iter().map(|c| c.cased(uppercase, all_caps)).collect())
            .unwrap_or_default();

        if language.is_empty() && text.chars().next().is_some_and(|c| c.is_alphabetic()) {
            language.push(InputCandidate::new(text.to_string(), None));
        }

        // Latin 2-key alias previews on first key
        let mut has_alias_preview = false;
        if !profile.is_cyrillic && text.chars().count() == 1 {
            let mut alias_keys: Vec<&String> = profile
                .aliases
                .keys()
                .filter(|k| k.starts_with(&lower) && k.chars().count() > 1)
                .collect();
            alias_keys.sort();
            for key in alias_keys {
                if let Some(target) = profile.aliases.get(key) {
                    let cand = InputCandidate::new(target.clone(), Some(key.clone()))
                        .cased(uppercase, false);
                    if !language.iter().any(|existing| existing.text == cand.text) {
                        language.push(cand);
                        has_alias_preview = true;
                    }
                }
            }
        }

        if text.chars().count() == 1 {
            language.extend(self.special_mnemonic_previews(text, profile, special_enabled));
        }

        let is_numeric_keypad = symbol_key.is_some_and(|k| k.starts_with("keypad"));
        let localized = if is_numeric_keypad {
            Vec::new()
        } else {
            self.punctuation(text, profile)
        };
        let others = self.other_symbols(text, symbol_key, profile, special_enabled, math_enabled);

        let mut values = language.clone();
        if quote {
            values.extend(localized.iter().cloned().map(|s| InputCandidate::new(s, None)));
        }
        if text == "$" || symbol_key == Some("currency") {
            values.extend(others.into_iter().map(|s| InputCandidate::new(s, None)));
            values.push(InputCandidate::new("$", None));
        } else {
            if language.is_empty() || quote {
                values.push(InputCandidate::new(text.to_string(), None));
            }
            if !quote {
                values.extend(localized.into_iter().map(|s| InputCandidate::new(s, None)));
            }
            values.extend(others.into_iter().map(|s| InputCandidate::new(s, None)));
        }

        // Shifted double quote `"` appends non-apostrophe OrthographicSigns from `'` family at the END,
        // with case inverted by CapsLock (`!caps_lock`), matching macOS `PluriKeysCore.swift:1317-1324`.
        if text == "\""
            && !is_numeric_keypad
            && let Some(apostrophe_signs) = profile.families.get("'")
        {
            let sign_uppercase = !caps_lock;
            for item in apostrophe_signs {
                if let Some(sign) = OrthographicSign::for_output(&item.text, &profile.id)
                    && sign != OrthographicSign::Apostrophe
                {
                    values.push(item.cased(sign_uppercase, false));
                }
            }
        }

        let unique = OutputUnicode::unique(values);
        let alias_prefix = if !profile.is_cyrillic
            && text.chars().count() == 1
            && profile.aliases.keys().any(|k| k.starts_with(&lower))
        {
            Some(text.to_string())
        } else {
            None
        };
        let symbol_mnemonic_prefix = if text.chars().count() == 1
            && self.has_special_mnemonic_prefix(text, special_enabled)
        {
            Some(text.to_string())
        } else {
            None
        };

        ResolvedCandidates {
            candidates: if unique.is_empty() {
                vec![InputCandidate::new(text.to_string(), None)]
            } else {
                unique
            },
            alias_prefix,
            symbol_mnemonic_prefix,
            has_alias_preview,
        }
    }

    /// Exact port of macOS `PluriKeysCandidateResolver.alias(prefix:next:)`.
    /// Returns `[literal, converted]` — literal FIRST, converted SECOND!
    pub fn resolve_latin_alias(
        &self,
        profile: &LanguageProfile,
        prefix: &str,
        next: &str,
    ) -> Option<Vec<InputCandidate>> {
        if profile.is_cyrillic
            || profile.id == "en"
            || prefix.len() != 1
            || next.len() != 1
            || !prefix.as_bytes()[0].is_ascii_alphabetic()
            || !next.as_bytes()[0].is_ascii_alphabetic()
        {
            return None;
        }
        let upper = prefix != prefix.to_lowercase();
        if !upper && next != next.to_lowercase() {
            return None;
        }
        let raw = format!("{prefix}{next}");
        let lower_key = raw.to_lowercase();
        let target_text = profile.aliases.get(&lower_key)?;
        let converted =
            InputCandidate::new(target_text.clone(), Some(lower_key)).cased(upper, false);
        Some(OutputUnicode::unique(vec![
            InputCandidate::new(raw, None),
            converted,
        ]))
    }

    /// Exact port of macOS `PluriKeysCandidateResolver.specialMnemonic(prefix:next:)`.
    /// Rejects mixed case (`tM` / `Tm`), transliterates literal in Cyrillic (`тм` / `ТМ`),
    /// and filters against `profile.special`.
    pub fn resolve_symbol_mnemonic(
        &self,
        profile: &LanguageProfile,
        prefix: &str,
        next: &str,
        special_enabled: bool,
    ) -> Option<Vec<InputCandidate>> {
        if !special_enabled || prefix.chars().count() != 1 || next.chars().count() != 1 {
            return None;
        }
        let raw = format!("{prefix}{next}");
        if !is_uniform_ascii_letter_case(&raw) {
            return None;
        }
        let glyphs = self.symbols.special_mnemonics.get(&raw.to_lowercase())?;
        let allowed: Vec<&String> = glyphs
            .iter()
            .filter(|g| profile.special.contains(*g) && !self.symbols.excluded_brackets.contains(*g))
            .collect();
        if allowed.is_empty() {
            return None;
        }

        let first_upper = prefix != prefix.to_lowercase();
        let second_upper = next != next.to_lowercase();
        let literal = if profile.is_cyrillic
            && let Some(first) = profile.families.get(&prefix.to_lowercase()).and_then(|f| f.first())
            && let Some(second) = profile.families.get(&next.to_lowercase()).and_then(|f| f.first())
        {
            format!(
                "{}{}",
                first.cased(first_upper, false).text,
                second.cased(second_upper, false).text
            )
        } else {
            raw.clone()
        };

        let mut out = vec![InputCandidate::new(literal, None)];
        for g in allowed {
            out.push(InputCandidate::new(g.clone(), Some(raw.clone())));
        }
        Some(OutputUnicode::unique(out))
    }

    /// Exact port of macOS `PluriKeysCandidateResolver.cyrillicTransliteration(prefix:uppercase:allCaps:)`.
    pub fn resolve_cyrillic_transliteration(
        &self,
        profile: &LanguageProfile,
        prefix: &str,
        uppercase: bool,
        all_caps: bool,
    ) -> Option<(Vec<InputCandidate>, bool)> {
        if !profile.is_cyrillic || !is_valid_cyrillic_case_pattern(prefix) {
            return None;
        }
        let normalized_prefix = typed_cyrillic_prefix(prefix)?;
        let root = normalized_prefix.chars().next()?.to_string();
        let family = profile.families.get(&root)?;

        let effective_all_caps = uppercase
            && (all_caps || (prefix.chars().count() > 1 && prefix == prefix.to_uppercase()));
        let mut matches = Vec::new();
        let mut can_continue = false;

        for candidate in family {
            let Some(raw_hint) = candidate.hint.as_deref() else {
                continue;
            };
            let Some(normalized_hint) = normalize_cyrillic_hint(raw_hint) else {
                continue;
            };
            if normalized_hint.starts_with(&normalized_prefix) {
                matches.push(candidate.cased(uppercase, effective_all_caps));
                if normalized_hint.len() > normalized_prefix.len() {
                    can_continue = true;
                }
            }
        }

        let unique = OutputUnicode::unique(matches);
        if unique.is_empty() {
            return None;
        }
        Some((unique, can_continue))
    }

    // MARK: - Greek STEM Mnemonics (1:1 port of GreekMnemonicCatalog + SymbolCatalog.greekMnemonic)

    pub fn effective_greek_style(style: GreekMnemonicStyle, profile_id: &str) -> GreekMnemonicStyle {
        if profile_id == "en" {
            GreekMnemonicStyle::English
        } else {
            style
        }
    }

    /// Returns the 24 `(typed_command, glyph)` entries for `profile_id` and `style` in `α..ω` order.
    pub fn greek_entries(
        &self,
        profile_id: &str,
        style: GreekMnemonicStyle,
        uppercase: bool,
    ) -> Vec<(String, String)> {
        let glyphs = if uppercase {
            &self.greek.canonical_upper
        } else {
            &self.greek.canonical_lower
        };
        if Self::effective_greek_style(style, profile_id) == GreekMnemonicStyle::English {
            return glyphs
                .iter()
                .map(|e| (e.command.clone(), e.glyph.clone()))
                .collect();
        }
        let base = self.get(profile_id).typography_base.as_str();
        let Some(names) = self
            .greek
            .native_by_profile
            .get(profile_id)
            .or_else(|| self.greek.native_by_profile.get(base))
            .filter(|list| list.len() == 24)
        else {
            return glyphs
                .iter()
                .map(|e| (e.command.clone(), e.glyph.clone()))
                .collect();
        };

        names
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let cmd = if uppercase {
                    capitalizing_initial(&entry.command)
                } else {
                    entry.command.clone()
                };
                (cmd, glyphs[i].glyph.clone())
            })
            .collect()
    }

    pub fn greek_glyph_position(&self, glyph: &str) -> Option<(usize, bool)> {
        if let Some(i) = self
            .greek
            .canonical_lower
            .iter()
            .position(|e| e.glyph == glyph)
        {
            return Some((i, false));
        }
        if let Some(i) = self
            .greek
            .canonical_upper
            .iter()
            .position(|e| e.glyph == glyph)
        {
            return Some((i, true));
        }
        None
    }

    pub fn greek_native_name(&self, glyph: &str, profile_id: &str) -> Option<String> {
        let (idx, uppercase) = self.greek_glyph_position(glyph)?;
        let base = self.get(profile_id).typography_base.as_str();
        let entries = self
            .greek
            .native_by_profile
            .get(profile_id)
            .or_else(|| self.greek.native_by_profile.get(base))?;
        let native = &entries.get(idx)?.local_name;
        Some(if uppercase {
            capitalizing_initial(native)
        } else {
            lowercasing_initial(native)
        })
    }

    pub fn greek_english_key(&self, glyph: &str) -> Option<&str> {
        let (idx, _) = self.greek_glyph_position(glyph)?;
        self.greek.canonical_lower.get(idx).map(|e| e.command.as_str())
    }

    pub fn is_active_greek_hint(
        &self,
        candidate: &InputCandidate,
        profile_id: &str,
        style: GreekMnemonicStyle,
    ) -> bool {
        let Some(hint) = candidate.hint.as_deref() else {
            return false;
        };
        let Some((idx, uppercase)) = self.greek_glyph_position(&candidate.text) else {
            return false;
        };
        self.greek_entries(profile_id, style, uppercase)
            .get(idx)
            .is_some_and(|(cmd, _)| cmd == hint)
    }

    /// Exact port of macOS `SymbolCatalog.greekMnemonic(prefix:enabled:profile:style:)`.
    /// Returns `None` when `prefix` has invalid case or matches zero Greek commands.
    pub fn resolve_greek_stem(
        &self,
        prefix: &str,
        style: GreekMnemonicStyle,
        profile_id: &str,
    ) -> Option<GreekMatch> {
        if prefix.is_empty()
            || !prefix.bytes().any(|b| b.is_ascii_alphabetic())
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || b == b'\'')
        {
            return None;
        }

        let lower = prefix.to_lowercase();
        let initial_cap = capitalizing_initial(&lower);
        let (canonical, lookup_prefix) = if prefix == lower {
            (self.greek_entries(profile_id, style, false), lower)
        } else if prefix == initial_cap || prefix == prefix.to_uppercase() {
            (self.greek_entries(profile_id, style, true), initial_cap)
        } else {
            return None;
        };

        let exact = canonical.iter().find(|(cmd, _)| cmd == &lookup_prefix);
        let future: Vec<&(String, String)> = canonical
            .iter()
            .filter(|(cmd, _)| cmd.starts_with(&lookup_prefix) && cmd.len() > lookup_prefix.len())
            .collect();

        if exact.is_none() && future.is_empty() {
            return None;
        }

        let mut candidates = Vec::new();
        if let Some((cmd, glyph)) = exact {
            candidates.push(InputCandidate::new(glyph.clone(), Some(cmd.clone())));
        } else {
            candidates.push(InputCandidate::new(format!("\\{prefix}"), None));
        }
        for (cmd, glyph) in &future {
            candidates.push(InputCandidate::new(glyph.clone(), Some(cmd.clone())));
        }

        Some(GreekMatch {
            prefix: prefix.to_string(),
            candidates: OutputUnicode::unique(candidates),
            can_continue: !future.is_empty(),
            has_exact: exact.is_some(),
        })
    }
}

pub fn capitalizing_initial(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(s.len());
            for c in first.to_uppercase() {
                out.push(c);
            }
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

pub fn lowercasing_initial(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(s.len());
            for c in first.to_lowercase() {
                out.push(c);
            }
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

pub fn is_uniform_ascii_letter_case(text: &str) -> bool {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    text == text.to_ascii_lowercase() || text == text.to_ascii_uppercase()
}

pub fn typed_cyrillic_prefix(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if lower.bytes().all(|b| b.is_ascii_lowercase()) {
        Some(lower)
    } else {
        None
    }
}

/// Exact port of macOS `CyrillicTransliterationNormalizer.hint(_:)`.
pub fn normalize_cyrillic_hint(value: &str) -> Option<String> {
    let mut out = String::with_capacity(value.len());
    for ch in value.to_lowercase().chars() {
        match ch {
            'a'..='z' => out.push(ch),
            'š' => out.push('s'),
            'č' | 'ć' => out.push('c'),
            'ž' => out.push('z'),
            'ŭ' => out.push('u'),
            'đ' => out.push('d'),
            'ë' | 'è' => out.push('e'),
            _ => return None,
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Validates Cyrillic case pattern: all-lower, all-UPPER, or Initial-capitalized (`Sh`, `Shch`).
pub fn is_valid_cyrillic_case_pattern(value: &str) -> bool {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    if value == value.to_ascii_lowercase() || value == value.to_ascii_uppercase() {
        return true;
    }
    let initial = capitalizing_initial(&value.to_ascii_lowercase());
    value == initial
}
