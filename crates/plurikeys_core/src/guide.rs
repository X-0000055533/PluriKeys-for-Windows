// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::collections::{HashMap, HashSet};

use crate::extended::{
    ExtendedCandidate, ExtendedCharactersCatalog, ExtendedCharactersSession, is_titlecase_letter,
};
use crate::profile::{
    InputCandidate, OrthographicSign, ProfileCatalog, capitalizing_initial, normalize_cyrillic_hint,
};
use crate::session::DeliveredKey;

/// Read-only Input Guide key-to-output mapping matching macOS `InputGuideMapping`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputGuideMapping {
    pub keys: String,
    pub output: String,
    pub source_hint: Option<String>,
}

/// Non-vocalic orthographic sign row for the Input Guide (`ь`, `ъ`, `ʼ`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrthographyGuideMapping {
    pub mapping: InputGuideMapping,
    pub sign: OrthographicSign,
}

/// Exact port of macOS `InputGuideCatalog` (`PluriKeysCore.swift:180-339`).
pub struct InputGuideCatalog;

impl InputGuideCatalog {
    pub fn mappings(profile_id: &str, uppercase: bool) -> Vec<InputGuideMapping> {
        let catalog = ProfileCatalog::global();
        let data = catalog.get(profile_id);
        let mut rows: Vec<InputGuideMapping> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        let mut family_keys: Vec<&String> = data.families.keys().collect();
        family_keys.sort();
        for root in family_keys {
            if let Some(candidates) = data.families.get(root) {
                for candidate in candidates {
                    let keys = if root == "'" {
                        root.clone()
                    } else {
                        candidate
                            .hint
                            .as_deref()
                            .and_then(normalize_cyrillic_hint)
                            .unwrap_or_else(|| root.clone())
                    };
                    let identity = format!("{keys}\u{0000}{}", candidate.text);
                    if seen.insert(identity) {
                        rows.push(InputGuideMapping {
                            keys,
                            output: candidate.text.clone(),
                            source_hint: candidate.hint.clone(),
                        });
                    }
                }
            }
        }

        let mut alias_keys: Vec<&String> = data.aliases.keys().collect();
        alias_keys.sort();
        for alias in alias_keys {
            if let Some(target) = data.aliases.get(alias) {
                let identity = format!("{alias}\u{0000}{target}");
                if seen.insert(identity) {
                    rows.push(InputGuideMapping {
                        keys: alias.clone(),
                        output: target.clone(),
                        source_hint: None,
                    });
                }
            }
        }

        rows.sort_by(|a, b| {
            let a_len = a.keys.chars().count();
            let b_len = b.keys.chars().count();
            if a_len != b_len && a.keys.chars().next() == b.keys.chars().next() {
                return a_len.cmp(&b_len);
            }
            if a.keys == b.keys {
                a.output.cmp(&b.output)
            } else {
                a.keys.cmp(&b.keys)
            }
        });

        if !uppercase {
            return rows;
        }

        // Multi-key sequences capitalize via Shift on the initial letter (e.g. Shch -> Щ);
        // apostrophe/backtick triggers are punctuation keys and have no uppercase form.
        let mut seen_upper: HashSet<String> = HashSet::new();
        rows.into_iter()
            .filter_map(|mapping| {
                let first = mapping.keys.chars().next()?;
                if !first.is_alphabetic() {
                    return None;
                }
                let keys = capitalizing_initial(&mapping.keys);
                let output = InputCandidate::new(mapping.output, None)
                    .cased(true, false)
                    .text;
                let identity = format!("{keys}\u{0000}{output}");
                if !seen_upper.insert(identity) {
                    return None;
                }
                let source_hint = mapping.source_hint.map(|h| capitalizing_initial(&h));
                Some(InputGuideMapping {
                    keys,
                    output,
                    source_hint,
                })
            })
            .collect()
    }

    pub fn priority_mappings(profile_id: &str, uppercase: bool) -> Vec<InputGuideMapping> {
        let all = Self::mappings(profile_id, uppercase);
        let mut counts: HashMap<String, usize> = HashMap::new();
        for m in &all {
            *counts.entry(m.keys.clone()).or_insert(0) += 1;
        }
        all.into_iter()
            .filter(|m| {
                m.keys.chars().count() > 1
                    || m.keys == "'"
                    || counts.get(&m.keys).copied().unwrap_or(0) > 1
                    || m.source_hint
                        .as_ref()
                        .is_some_and(|h| h.to_lowercase() != m.keys.to_lowercase())
            })
            .collect()
    }

    pub fn letter_mappings(
        profile_id: &str,
        uppercase: bool,
        priority_only: bool,
    ) -> Vec<InputGuideMapping> {
        let source = if priority_only {
            Self::priority_mappings(profile_id, uppercase)
        } else {
            Self::mappings(profile_id, uppercase)
        };
        source
            .into_iter()
            .filter(|m| OrthographicSign::for_output(&m.output, profile_id).is_none())
            .collect()
    }

    pub fn orthography_mappings(
        profile_id: &str,
        uppercase: bool,
    ) -> Vec<OrthographyGuideMapping> {
        let signs: &[OrthographicSign] = match profile_id {
            "ru-Cyrl" | "ru-Cyrl-x-anglo" => &[OrthographicSign::Soft, OrthographicSign::Hard],
            "uk-Cyrl" | "uk-Cyrl-x-kmu55" | "be-Cyrl" => {
                &[OrthographicSign::Soft, OrthographicSign::Apostrophe]
            }
            _ => return Vec::new(),
        };
        let listed = Self::mappings(profile_id, false);
        let mut out = Vec::new();
        for &sign in signs {
            for mapping in &listed {
                if OrthographicSign::for_output(&mapping.output, profile_id) != Some(sign) {
                    continue;
                }
                if !uppercase || sign == OrthographicSign::Apostrophe {
                    out.push(OrthographyGuideMapping {
                        mapping: mapping.clone(),
                        sign,
                    });
                } else {
                    let cased =
                        InputCandidate::new(mapping.output.clone(), mapping.source_hint.clone())
                            .cased(true, false);
                    out.push(OrthographyGuideMapping {
                        mapping: InputGuideMapping {
                            keys: "Shift+'".to_string(),
                            output: cased.text,
                            source_hint: cased.hint,
                        },
                        sign,
                    });
                }
            }
        }
        out
    }

    pub fn original_transliteration_hint(mapping: &InputGuideMapping, profile_id: &str) -> String {
        if let Some(sign) = OrthographicSign::for_output(&mapping.output, profile_id)
            && (sign == OrthographicSign::Apostrophe
                || (sign == OrthographicSign::Soft && profile_id == "be-Cyrl"))
        {
            return "—".to_string();
        }
        let Some(ref hint) = mapping.source_hint else {
            return "—".to_string();
        };
        if hint == &mapping.keys
            || matches!(hint.to_lowercase().as_str(), "soft" | "hard" | "apostrophe")
        {
            return "—".to_string();
        }
        hint.clone()
    }

    pub fn punctuation_mappings(profile_id: &str) -> Vec<InputGuideMapping> {
        let catalog = ProfileCatalog::global();
        let profile = catalog.get(profile_id);
        let mut result = Vec::new();

        for key in ["\"", "'", "-", ".", "!", "?"] {
            let available: Vec<String> = match key {
                "\"" => profile.double_quotes.clone(),
                "'" => profile.single_quotes.clone(),
                "-" => profile.dashes.clone(),
                "." => vec!["…".to_string()],
                "!" if profile.inverted_punctuation => vec!["¡".to_string()],
                "?" if profile.inverted_punctuation => vec!["¿".to_string()],
                _ => Vec::new(),
            }
            .into_iter()
            .filter(|s| !catalog.symbols.excluded_brackets.contains(s))
            .collect();

            if available.is_empty() {
                continue;
            }
            let avail_set: HashSet<&str> = available.iter().map(String::as_str).collect();
            let resolved = catalog.resolve_family(profile, key, false, None, false, false, false);
            for item in resolved.candidates {
                if avail_set.contains(item.text.as_str()) || item.text == key {
                    result.push(InputGuideMapping {
                        keys: key.to_string(),
                        output: item.text,
                        source_hint: None,
                    });
                }
            }
        }

        for item in ProfileCatalog::spacing_candidates(profile_id) {
            result.push(InputGuideMapping {
                keys: "~".to_string(),
                output: item.text,
                source_hint: None,
            });
        }

        result
    }

    pub fn currency_mappings(profile_id: &str) -> Vec<InputGuideMapping> {
        let catalog = ProfileCatalog::global();
        let profile = catalog.get(profile_id);
        catalog
            .resolve_family(profile, "$", false, Some("currency"), false, false, false)
            .candidates
            .into_iter()
            .map(|c| InputGuideMapping {
                keys: "Shift+4".to_string(),
                output: c.text,
                source_hint: None,
            })
            .collect()
    }

    pub fn math_mappings() -> Vec<InputGuideMapping> {
        let catalog = ProfileCatalog::global();
        let preferred = ["+", "-", "*", "/", "=", "keypad*", "keypad/"];
        let mut ordered_keys: Vec<String> = preferred
            .iter()
            .filter(|&&k| catalog.symbols.math_keys.contains_key(k))
            .map(|&k| k.to_string())
            .collect();
        let mut extra_keys: Vec<String> = catalog
            .symbols
            .math_keys
            .keys()
            .filter(|k| !preferred.contains(&k.as_str()))
            .cloned()
            .collect();
        extra_keys.sort();
        ordered_keys.extend(extra_keys);

        let mut out = Vec::new();
        for key in ordered_keys {
            if let Some(vals) = catalog.symbols.math_keys.get(&key) {
                for v in vals {
                    out.push(InputGuideMapping {
                        keys: key.clone(),
                        output: v.clone(),
                        source_hint: None,
                    });
                }
            }
        }
        out
    }

    pub fn roman_mappings() -> Vec<InputGuideMapping> {
        let samples = ["1", "4", "12", "14", "2026", "3999"];
        let forms = [
            (true, true, "u|U"),
            (true, false, "u|l"),
            (false, true, "a|U"),
            (false, false, "a|l"),
        ];
        let mut out = Vec::with_capacity(samples.len() * forms.len());
        for n in samples {
            let val: u16 = n.parse().unwrap();
            for (unicode, uppercase, tag) in forms {
                out.push(InputGuideMapping {
                    keys: format!("|{n}"),
                    output: crate::session::PluriKeysSession::format_roman(val, unicode, uppercase),
                    source_hint: Some(format!("{n}|{tag}")),
                });
            }
        }
        out
    }

    pub fn special_mappings() -> Vec<InputGuideMapping> {
        let catalog = ProfileCatalog::global();
        let mut out = Vec::new();

        let mut special_keys: Vec<&String> = catalog.symbols.special_keys.keys().collect();
        special_keys.sort();
        for key in special_keys {
            if let Some(vals) = catalog.symbols.special_keys.get(key) {
                for v in vals {
                    out.push(InputGuideMapping {
                        keys: key.clone(),
                        output: v.clone(),
                        source_hint: None,
                    });
                }
            }
        }

        let mut mnemonic_keys: Vec<&String> = catalog.symbols.special_mnemonics.keys().collect();
        mnemonic_keys.sort();
        for key in mnemonic_keys {
            if let Some(vals) = catalog.symbols.special_mnemonics.get(key) {
                for v in vals {
                    out.push(InputGuideMapping {
                        keys: key.clone(),
                        output: v.clone(),
                        source_hint: None,
                    });
                    out.push(InputGuideMapping {
                        keys: key.to_uppercase(),
                        output: v.clone(),
                        source_hint: None,
                    });
                }
            }
        }

        for arrow in &catalog.symbols.arrows {
            out.push(InputGuideMapping {
                keys: "-".to_string(),
                output: arrow.clone(),
                source_hint: None,
            });
        }

        out
    }

    pub fn cyrillic_article_url(profile_id: &str) -> Option<&'static str> {
        match profile_id {
            "ru-Cyrl" => Some("https://lib.cas.cz/space.40/CYRILLIC/RUS.HTM"),
            "ru-Cyrl-x-anglo" => {
                Some("https://www.gov.uk/government/publications/romanization-systems")
            }
            "uk-Cyrl" => Some("https://lib.cas.cz/space.40/CYRILLIC/UKR.HTM"),
            "uk-Cyrl-x-kmu55" => Some("https://zakon.rada.gov.ua/laws/show/55-2010-%D0%BF"),
            "sr-Cyrl" => Some("https://www.paragraf.rs/propisi/ustav_republike_srbije.html"),
            "bg-Cyrl" => Some("https://dv.parliament.bg/DVWeb/showMaterialDV.jsp?idMat=16943"),
            "be-Cyrl" => Some(
                "https://unstats.un.org/unsd/ungegn/working_groups/wg5/documents/wgrr4belarusian.pdf",
            ),
            _ => None,
        }
    }
}

/// Extended Characters 7-chapter + hub Input Guide document matching macOS `ExtendedCharactersGuideData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedGuideRow {
    pub input: String,
    pub candidate: ExtendedCandidate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedGuideChapter {
    pub id: String,
    pub rows: Vec<ExtendedGuideRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedGuideDocument {
    pub chapters: Vec<ExtendedGuideChapter>,
}

impl ExtendedGuideDocument {
    pub fn build() -> Self {
        let catalog = ExtendedCharactersCatalog::global();
        let mut buckets: HashMap<String, Vec<ExtendedGuideRow>> = HashMap::new();
        let mut encountered: HashSet<String> = HashSet::new();

        let mut append = |chapter: &str, path: &str, candidate: ExtendedCandidate| {
            let identity = format!("{path}\u{001F}{}", candidate.id);
            if encountered.insert(identity) {
                buckets
                    .entry(chapter.to_string())
                    .or_default()
                    .push(ExtendedGuideRow {
                        input: path.to_string(),
                        candidate,
                    });
            }
        };

        let section = |candidate: &ExtendedCandidate, key: &str| -> &'static str {
            if candidate.id.starts_with("literal/")
                && key.len() == 1
                && key.as_bytes()[0].is_ascii_alphabetic()
            {
                return if candidate
                    .output
                    .as_deref()
                    .and_then(|s| s.chars().next())
                    .is_some_and(|c| c.is_uppercase())
                {
                    "latin.uppercase"
                } else {
                    "latin.lowercase"
                };
            }
            if candidate.id.starts_with("Latin/") {
                let first = candidate.output.as_deref().and_then(|s| s.chars().next());
                return if first.is_some_and(|c| c.is_uppercase() || is_titlecase_letter(c)) {
                    "latin.uppercase"
                } else {
                    "latin.lowercase"
                };
            }
            let lower = candidate.id.to_lowercase();
            if lower.contains("currency") || key == "$" {
                return "currency";
            }
            if lower.contains("arrow") {
                return "arrows";
            }
            if lower.contains("math")
                || lower.contains("supsub")
                || lower.contains("fraction")
                || matches!(key, "^" | "_" | "=" | "+" | "*" | "/" | "<" | ">")
            {
                return "math";
            }
            if lower.contains("punct")
                || matches!(key, "\"" | "'" | "." | "," | "!" | "?" | "-" | ";" | ":")
            {
                return "punctuation";
            }
            "other"
        };

        for key in catalog.guide_physical_keys() {
            let looks_letter = key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic();
            let forms: Vec<String> = if looks_letter {
                vec![key.to_lowercase(), key.to_uppercase()]
            } else {
                vec![key.clone()]
            };
            for input in forms {
                for item in catalog.key_candidates(&input, None) {
                    if item.is_category() {
                        continue;
                    }
                    if item.id == "Special/2122" && input.eq_ignore_ascii_case("t") {
                        continue;
                    }
                    let chap = section(&item, &key);
                    append(chap, &input, item);
                }
            }
        }

        for stem in catalog.compound_prefixes() {
            if stem.chars().count() != 2 {
                continue;
            }
            let lower = stem.to_lowercase();
            let upper = stem.to_uppercase();
            let title = capitalizing_initial(&lower);
            for variant in [lower, upper, title] {
                let mut chars = variant.chars();
                let first = chars.next().unwrap().to_string();
                let second = chars.next().unwrap().to_string();
                let mut session = ExtendedCharactersSession::new();
                let _ = session.handle_key(DeliveredKey::Text {
                    uppercase: first != first.to_lowercase(),
                    text: first,
                    symbol_key: None,
                    caps_lock: false,
                });
                let _ = session.handle_key(DeliveredKey::Text {
                    uppercase: second != second.to_lowercase(),
                    text: second,
                    symbol_key: None,
                    caps_lock: false,
                });
                if let Some(cands) = session.candidates() {
                    let chap = if variant.chars().next().is_some_and(|c| c.is_uppercase()) {
                        "latin.uppercase"
                    } else {
                        "latin.lowercase"
                    };
                    for c in cands {
                        append(chap, &variant, c.clone());
                    }
                }
            }
        }

        for input in catalog.guide_special_mnemonic_inputs() {
            for item in catalog.special_mnemonic_candidates(&input) {
                let chap = section(&item, &input);
                append(chap, &input, item);
            }
        }

        for category in catalog.hub_menu() {
            if category == "literal.grave" {
                append(
                    "hub.literal.grave",
                    "`",
                    ExtendedCandidate {
                        id: "literal.grave".to_string(),
                        output: Some("`".to_string()),
                        display: "`".to_string(),
                    },
                );
                continue;
            }
            let chap = format!("hub.{category}");
            let path = format!("` → {category}");
            for item in catalog.characters_in_hub(category) {
                append(&chap, &path, item);
            }
        }

        let mut ordered: Vec<String> = [
            "latin.uppercase",
            "latin.lowercase",
            "punctuation",
            "math",
            "arrows",
            "currency",
            "other",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        for cat in catalog.hub_menu() {
            ordered.push(format!("hub.{cat}"));
        }

        let chapters = ordered
            .into_iter()
            .filter_map(|id| {
                let rows = buckets.remove(&id)?;
                if rows.is_empty() {
                    None
                } else {
                    Some(ExtendedGuideChapter { id, rows })
                }
            })
            .collect();

        Self { chapters }
    }

    pub fn total_rows(&self) -> usize {
        self.chapters.iter().map(|c| c.rows.len()).sum()
    }
}
