// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use serde::Deserialize;

use crate::annotation::{LocalizationCatalog, QuotePreviewStyle, visible_glyph};
use crate::profile::ProfileCatalog;
use crate::session::{DeliveredKey, InputDecision, TextEffect};

const CATALOG_JSON: &str = include_str!("../../../data/extended_characters/Catalog.json");
const NAMES_JSON: &str =
    include_str!("../../../data/extended_characters/ExtendedCharactersNames.json");
const HUB_TITLES_JSON: &str = include_str!("../../../data/extended_characters/HubTitles.json");
const GUIDE_LABELS_JSON: &str = include_str!("../../../data/extended_characters/GuideLabels.json");
const RANGE_LABELS_JSON: &str =
    include_str!("../../../data/extended_characters/CandidateRangeLabels.json");

const STRUCTURED_FIELDS_SHARDS: [(&str, &str); 36] = [
    (
        "be-BY",
        include_str!("../../../data/extended_characters/locales/StructuredFields-be-BY.json"),
    ),
    (
        "bg-BG",
        include_str!("../../../data/extended_characters/locales/StructuredFields-bg-BG.json"),
    ),
    (
        "cs-CZ",
        include_str!("../../../data/extended_characters/locales/StructuredFields-cs-CZ.json"),
    ),
    (
        "da-DK",
        include_str!("../../../data/extended_characters/locales/StructuredFields-da-DK.json"),
    ),
    (
        "de-AT",
        include_str!("../../../data/extended_characters/locales/StructuredFields-de-AT.json"),
    ),
    (
        "de-CH",
        include_str!("../../../data/extended_characters/locales/StructuredFields-de-CH.json"),
    ),
    (
        "de-DE",
        include_str!("../../../data/extended_characters/locales/StructuredFields-de-DE.json"),
    ),
    (
        "en-GB",
        include_str!("../../../data/extended_characters/locales/StructuredFields-en-GB.json"),
    ),
    (
        "en-US",
        include_str!("../../../data/extended_characters/locales/StructuredFields-en-US.json"),
    ),
    (
        "es-419",
        include_str!("../../../data/extended_characters/locales/StructuredFields-es-419.json"),
    ),
    (
        "es-ES",
        include_str!("../../../data/extended_characters/locales/StructuredFields-es-ES.json"),
    ),
    (
        "et-EE",
        include_str!("../../../data/extended_characters/locales/StructuredFields-et-EE.json"),
    ),
    (
        "fi-FI",
        include_str!("../../../data/extended_characters/locales/StructuredFields-fi-FI.json"),
    ),
    (
        "fr-CA",
        include_str!("../../../data/extended_characters/locales/StructuredFields-fr-CA.json"),
    ),
    (
        "fr-FR",
        include_str!("../../../data/extended_characters/locales/StructuredFields-fr-FR.json"),
    ),
    (
        "hr-HR",
        include_str!("../../../data/extended_characters/locales/StructuredFields-hr-HR.json"),
    ),
    (
        "hu-HU",
        include_str!("../../../data/extended_characters/locales/StructuredFields-hu-HU.json"),
    ),
    (
        "is-IS",
        include_str!("../../../data/extended_characters/locales/StructuredFields-is-IS.json"),
    ),
    (
        "it-IT",
        include_str!("../../../data/extended_characters/locales/StructuredFields-it-IT.json"),
    ),
    (
        "lt-LT",
        include_str!("../../../data/extended_characters/locales/StructuredFields-lt-LT.json"),
    ),
    (
        "lv-LV",
        include_str!("../../../data/extended_characters/locales/StructuredFields-lv-LV.json"),
    ),
    (
        "nb-NO",
        include_str!("../../../data/extended_characters/locales/StructuredFields-nb-NO.json"),
    ),
    (
        "nl-NL",
        include_str!("../../../data/extended_characters/locales/StructuredFields-nl-NL.json"),
    ),
    (
        "pl-PL",
        include_str!("../../../data/extended_characters/locales/StructuredFields-pl-PL.json"),
    ),
    (
        "pt-BR",
        include_str!("../../../data/extended_characters/locales/StructuredFields-pt-BR.json"),
    ),
    (
        "pt-PT",
        include_str!("../../../data/extended_characters/locales/StructuredFields-pt-PT.json"),
    ),
    (
        "ro-RO",
        include_str!("../../../data/extended_characters/locales/StructuredFields-ro-RO.json"),
    ),
    (
        "ru-RU",
        include_str!("../../../data/extended_characters/locales/StructuredFields-ru-RU.json"),
    ),
    (
        "sk-SK",
        include_str!("../../../data/extended_characters/locales/StructuredFields-sk-SK.json"),
    ),
    (
        "sl-SI",
        include_str!("../../../data/extended_characters/locales/StructuredFields-sl-SI.json"),
    ),
    (
        "sr-Cyrl-RS",
        include_str!("../../../data/extended_characters/locales/StructuredFields-sr-Cyrl-RS.json"),
    ),
    (
        "sr-Latn-RS",
        include_str!("../../../data/extended_characters/locales/StructuredFields-sr-Latn-RS.json"),
    ),
    (
        "sv-SE",
        include_str!("../../../data/extended_characters/locales/StructuredFields-sv-SE.json"),
    ),
    (
        "uk-UA",
        include_str!("../../../data/extended_characters/locales/StructuredFields-uk-UA.json"),
    ),
    (
        "zh-Hans",
        include_str!("../../../data/extended_characters/locales/StructuredFields-zh-Hans.json"),
    ),
    (
        "zh-Hant",
        include_str!("../../../data/extended_characters/locales/StructuredFields-zh-Hant.json"),
    ),
];

pub const EXTENDED_MAX_VISIBLE_ROWS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExtendedCharacter {
    pub id: String,
    pub text: String,
    pub route: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub hub: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedSupplementalCharacter {
    pub id: String,
    pub text: String,
    pub key: String,
    pub localized_term_key: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrderedCandidateIds {
    pub key: HashMap<String, Vec<String>>,
    pub hub: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtendedCatalogResource {
    schema: u32,
    configuration_id: String,
    items: Vec<ExtendedCharacter>,
    sorted_candidate_ids: OrderedCandidateIds,
    hub_menu: Vec<String>,
    compound_keys: HashMap<String, Vec<String>>,
    pk_supplemental_candidates: Vec<ExtendedSupplementalCharacter>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedStructuredDescription {
    pub name: String,
    #[serde(default)]
    pub common_languages: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub example: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtendedLocaleFieldsResource {
    schema: u32,
    configuration_id: String,
    locale: String,
    #[allow(dead_code)]
    reviewed: bool,
    candidates: HashMap<String, ExtendedStructuredDescription>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedGuideLocaleLabels {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub notice: String,
    #[serde(default)]
    pub latin: String,
    #[serde(default)]
    pub punctuation: String,
    #[serde(default)]
    pub math: String,
    #[serde(default)]
    pub arrows: String,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub other: String,
    #[serde(default)]
    pub hub: String,
    #[serde(default)]
    pub uppercase: String,
    #[serde(default)]
    pub lowercase: String,
    #[serde(default)]
    pub character_column: String,
    #[serde(default)]
    pub name_column: String,
    #[serde(default)]
    pub languages_column: String,
    #[serde(default)]
    pub note_column: String,
    #[serde(default)]
    pub example_column: String,
    #[serde(default)]
    pub cascade_select: String,
    #[serde(default)]
    pub cascade_enter: String,
    #[serde(default)]
    pub cascade_back: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedCandidate {
    pub id: String,
    pub output: Option<String>,
    pub display: String,
}

impl ExtendedCandidate {
    pub fn literal(key: &str) -> Self {
        Self {
            id: format!("literal/{key}"),
            output: Some(key.to_string()),
            display: key.to_string(),
        }
    }

    pub fn character(id: impl Into<String>, text: impl Into<String>) -> Self {
        let t = text.into();
        Self {
            id: id.into(),
            output: Some(t.clone()),
            display: t,
        }
    }

    pub fn category(id: impl Into<String>) -> Self {
        let s = id.into();
        Self {
            id: s.clone(),
            output: None,
            display: s,
        }
    }

    pub fn is_category(&self) -> bool {
        self.output.is_none()
    }
}

/// Five-column row representation matching macOS `ExtendedCharactersCandidatePanel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedRowView {
    pub id: String,
    pub glyph: String,
    pub name: String,
    pub common_languages: String,
    pub note: String,
    pub example: String,
    pub is_category: bool,
    pub preview_style: QuotePreviewStyle,
}

/// Left-pane category item in the `` ` `` two-pane Cascade View.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedCategoryRowView {
    pub id: String,
    pub label: String,
    pub is_category: bool,
}

/// Two-pane `` ` `` Cascade View metadata (`188 + 6 + 604` DIP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedCascadeView {
    pub categories: Vec<ExtendedCategoryRowView>,
    pub category_selection: usize,
    pub category_first_visible: usize,
    pub category_navigation_hint: String,
    pub category_range_footer: Option<String>,
    pub focus_on_characters: bool,
}

/// Complete 5-column Extended Characters panel snapshot ready for Direct2D layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedPanelView {
    pub column_headers: [String; 5],
    pub rows: Vec<ExtendedRowView>,
    pub selected_index: usize,
    pub first_visible: usize,
    pub selection_active: bool,
    pub navigation_hint: Option<String>,
    pub range_footer: Option<String>,
    pub cascade: Option<ExtendedCascadeView>,
}

/// Checks Unicode General Category `Lt` (`Titlecase_Letter`), such as Croatian/Serbian
/// digraphs `ǅ` (`U+01C5`), `ǈ` (`U+01C8`), `ǋ` (`U+01CB`), `ǲ` (`U+01F2`).
pub fn is_titlecase_letter(ch: char) -> bool {
    matches!(
        ch as u32,
        0x01C5
            | 0x01C8
            | 0x01CB
            | 0x01F2
            | 0x1F88..=0x1F8F
            | 0x1F98..=0x1F9F
            | 0x1FA8..=0x1FAF
            | 0x1FBC
            | 0x1FCC
            | 0x1FFC
    )
}

pub struct ExtendedCharactersCatalog {
    resource: ExtendedCatalogResource,
    by_id: HashMap<String, usize>,
    mnemonics_by_key_and_text: HashMap<String, usize>,
    profile_names: HashMap<String, String>,
    hub_titles: HashMap<String, HashMap<String, String>>,
    guide_labels: HashMap<String, ExtendedGuideLocaleLabels>,
    range_labels: HashMap<String, String>,
    structured_cache: RwLock<HashMap<String, Arc<ExtendedLocaleFieldsResource>>>,
}

impl ExtendedCharactersCatalog {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<ExtendedCharactersCatalog> = OnceLock::new();
        INSTANCE.get_or_init(Self::load)
    }

    fn mnemonic_lookup_key(key: &str, text: &str) -> String {
        format!("{key}\u{001F}{text}")
    }

    fn load() -> Self {
        let resource: ExtendedCatalogResource =
            serde_json::from_str(CATALOG_JSON).expect("valid ExtendedCharacters Catalog.json");
        assert_eq!(resource.schema, 1);
        assert_eq!(resource.configuration_id, "extendedCharacters");

        let mut by_id = HashMap::with_capacity(resource.items.len());
        let mut mnemonics_by_key_and_text = HashMap::new();
        for (idx, item) in resource.items.iter().enumerate() {
            by_id.entry(item.id.clone()).or_insert(idx);
            if item.route == "pkMnemonic"
                && let Some(ref key) = item.key
            {
                let lookup = Self::mnemonic_lookup_key(key, &item.text);
                mnemonics_by_key_and_text.entry(lookup).or_insert(idx);
            }
        }

        let profile_names: HashMap<String, String> =
            serde_json::from_str(NAMES_JSON).expect("valid ExtendedCharactersNames.json");
        let hub_titles: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(HUB_TITLES_JSON).expect("valid HubTitles.json");
        let guide_labels: HashMap<String, ExtendedGuideLocaleLabels> =
            serde_json::from_str(GUIDE_LABELS_JSON).expect("valid GuideLabels.json");
        let range_labels: HashMap<String, String> =
            serde_json::from_str(RANGE_LABELS_JSON).expect("valid CandidateRangeLabels.json");

        Self {
            resource,
            by_id,
            mnemonics_by_key_and_text,
            profile_names,
            hub_titles,
            guide_labels,
            range_labels,
            structured_cache: RwLock::new(HashMap::new()),
        }
    }

    pub fn has_valid_cascade(&self) -> bool {
        self.resource.hub_menu.len() > 1
            && self
                .resource
                .hub_menu
                .first()
                .is_some_and(|s| s == "literal.grave")
    }

    pub fn hub_menu(&self) -> &[String] {
        &self.resource.hub_menu
    }

    pub fn compound_prefixes(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.resource.compound_keys.keys().cloned().collect();
        keys.sort();
        keys
    }

    pub fn guide_all_characters(&self) -> &[ExtendedCharacter] {
        &self.resource.items
    }

    pub fn guide_supplemental_characters(&self) -> &[ExtendedSupplementalCharacter] {
        &self.resource.pk_supplemental_candidates
    }

    pub fn guide_physical_keys(&self) -> Vec<String> {
        let mut set: std::collections::BTreeSet<String> =
            ('a'..='z').map(|c| c.to_string()).collect();
        for k in self.resource.sorted_candidate_ids.key.keys() {
            set.insert(k.clone());
        }
        for s in &self.resource.pk_supplemental_candidates {
            set.insert(s.key.clone());
        }
        set.into_iter().collect()
    }

    pub fn guide_special_mnemonic_inputs(&self) -> Vec<String> {
        let mut keys: Vec<&String> = ProfileCatalog::global()
            .symbols
            .special_mnemonics
            .keys()
            .collect();
        keys.sort();
        let mut out = Vec::new();
        for k in keys {
            for form in [k.clone(), k.to_uppercase()] {
                if !self.special_mnemonic_candidates(&form).is_empty() {
                    out.push(form);
                }
            }
        }
        out
    }

    fn matches_latin_key_case(item: &ExtendedCharacter, uppercase: bool) -> bool {
        if !item.id.starts_with("Latin/") {
            return true;
        }
        let Some(ch) = item.text.chars().next() else {
            return false;
        };
        if ch.is_uppercase() || is_titlecase_letter(ch) {
            uppercase
        } else if ch.is_lowercase() {
            !uppercase
        } else {
            false
        }
    }

    /// Exact port of macOS `ExtendedCharactersCatalog.keyCandidates(for:symbolKey:)`.
    pub fn key_candidates(&self, key: &str, symbol_key: Option<&str>) -> Vec<ExtendedCandidate> {
        if let Some(sk) = symbol_key
            && sk.starts_with("keypad")
        {
            let literal = ExtendedCandidate::literal(key);
            return match sk {
                "keypad*" if key == "*" => self.key_candidates(key, None),
                "keypad/" if key == "/" => self.key_candidates(key, None),
                _ => vec![literal],
            };
        }

        let physical = key.to_lowercase();
        let is_uppercase_key = key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase();

        let originals: Vec<ExtendedCandidate> = self
            .resource
            .sorted_candidate_ids
            .key
            .get(&physical)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| {
                        let &idx = self.by_id.get(id)?;
                        let item = &self.resource.items[idx];
                        if Self::matches_latin_key_case(item, is_uppercase_key) {
                            Some(ExtendedCandidate::character(&item.id, &item.text))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        // `Currency/0024` already outputs `$` with full localized metadata; omit redundant `literal/$`.
        let duplicate_dollar_literal = key == "$"
            && originals
                .first()
                .is_some_and(|c| c.id == "Currency/0024" && c.output.as_deref() == Some("$"));

        let mut result: Vec<ExtendedCandidate> = if duplicate_dollar_literal {
            Vec::new()
        } else {
            vec![ExtendedCandidate::literal(key)]
        };

        let supplements: Vec<ExtendedCandidate> = self
            .resource
            .pk_supplemental_candidates
            .iter()
            .filter(|s| s.key == physical)
            .map(|s| ExtendedCandidate::character(&s.id, &s.text))
            .collect();

        let mnemonic_preview = if physical == "t" {
            self.special_mnemonic_candidates(if is_uppercase_key { "TM" } else { "tm" })
        } else {
            Vec::new()
        };

        match physical.as_str() {
            "\"" | "-" => {
                result.extend(supplements);
                result.extend(originals);
            }
            "^" => {
                result.extend(originals);
                for item in supplements {
                    if item.output.as_deref() == Some("∛")
                        && let Some(root_pos) = result
                            .iter()
                            .position(|r| r.output.as_deref() == Some("√"))
                    {
                        result.insert(root_pos + 1, item);
                    } else {
                        result.push(item);
                    }
                }
            }
            _ => {
                result.extend(originals);
                result.extend(supplements);
                result.extend(mnemonic_preview);
            }
        }

        result
    }

    pub fn special_mnemonic_candidates(&self, input: &str) -> Vec<ExtendedCandidate> {
        if input.chars().count() != 2 {
            return Vec::new();
        }
        let lower = input.to_lowercase();
        if input != lower && input != input.to_uppercase() {
            return Vec::new();
        }
        let Some(outputs) = ProfileCatalog::global()
            .symbols
            .special_mnemonics
            .get(&lower)
        else {
            return Vec::new();
        };
        outputs
            .iter()
            .filter_map(|output| {
                let lookup = Self::mnemonic_lookup_key(&lower, output);
                let &idx = self.mnemonics_by_key_and_text.get(&lookup)?;
                let item = &self.resource.items[idx];
                Some(ExtendedCandidate::character(&item.id, &item.text))
            })
            .collect()
    }

    pub fn hub_categories(&self) -> Vec<ExtendedCandidate> {
        self.resource
            .hub_menu
            .iter()
            .map(|key| {
                if key == "literal.grave" {
                    ExtendedCandidate {
                        id: key.clone(),
                        output: Some("`".to_string()),
                        display: "`".to_string(),
                    }
                } else {
                    ExtendedCandidate::category(key.clone())
                }
            })
            .collect()
    }

    pub fn characters_in_hub(&self, hub_id: &str) -> Vec<ExtendedCandidate> {
        self.resource
            .sorted_candidate_ids
            .hub
            .get(hub_id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| {
                        let &idx = self.by_id.get(id)?;
                        let item = &self.resource.items[idx];
                        Some(ExtendedCandidate::character(&item.id, &item.text))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn compound_candidates(&self, prefix: &str) -> Vec<ExtendedCandidate> {
        self.resource
            .compound_keys
            .get(&prefix.to_lowercase())
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| {
                        let &idx = self.by_id.get(id)?;
                        let item = &self.resource.items[idx];
                        Some(ExtendedCandidate::character(&item.id, &item.text))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    // --- 36-Locale Localization & Structured 5-Column Metadata ---

    pub fn has_structured_shard(&self, locale: &str) -> bool {
        self.structured_resource(locale).is_some()
    }

    fn structured_resource(&self, locale: &str) -> Option<Arc<ExtendedLocaleFieldsResource>> {
        if let Ok(cache) = self.structured_cache.read()
            && let Some(found) = cache.get(locale)
        {
            return Some(Arc::clone(found));
        }

        let raw = STRUCTURED_FIELDS_SHARDS
            .iter()
            .find(|(id, _)| *id == locale)
            .map(|(_, json)| *json)?;
        let decoded: ExtendedLocaleFieldsResource = serde_json::from_str(raw).ok()?;
        if decoded.schema != 1
            || decoded.configuration_id != "extendedCharacters"
            || decoded.locale != locale
            || decoded.candidates.is_empty()
        {
            return None;
        }
        let arc = Arc::new(decoded);
        if let Ok(mut cache) = self.structured_cache.write() {
            cache.insert(locale.to_string(), Arc::clone(&arc));
        }
        Some(arc)
    }

    pub fn display_name(&self, ui_locale: &str) -> String {
        let loc = LocalizationCatalog::annotation_locale(ui_locale);
        self.profile_names
            .get(loc)
            .or_else(|| self.profile_names.get("en-US"))
            .cloned()
            .unwrap_or_else(|| "Extended Characters".to_string())
    }

    pub fn compact_display_name(&self, ui_locale: &str) -> String {
        let full = self.display_name(ui_locale);
        full.split(" · ")
            .next()
            .unwrap_or(&full)
            .trim()
            .to_string()
    }

    pub fn hub_title(&self, hub_id: &str, ui_locale: &str) -> String {
        let loc = LocalizationCatalog::annotation_locale(ui_locale);
        self.hub_titles
            .get(loc)
            .and_then(|m| m.get(hub_id))
            .or_else(|| self.hub_titles.get("en-US").and_then(|m| m.get(hub_id)))
            .cloned()
            .unwrap_or_else(|| hub_id.to_string())
    }

    pub fn guide_locale_labels(&self, ui_locale: &str) -> ExtendedGuideLocaleLabels {
        let loc = LocalizationCatalog::annotation_locale(ui_locale);
        self.guide_labels
            .get(loc)
            .or_else(|| self.guide_labels.get("en-US"))
            .cloned()
            .unwrap_or_default()
    }

    pub fn column_headers(&self, ui_locale: &str) -> [String; 5] {
        let labels = self.guide_locale_labels(ui_locale);
        let fallback = self.guide_locale_labels("en-US");
        let pick = |a: String, b: String, def: &str| {
            if !a.is_empty() {
                a
            } else if !b.is_empty() {
                b
            } else {
                def.to_string()
            }
        };
        [
            pick(labels.character_column, fallback.character_column, "Character"),
            pick(labels.name_column, fallback.name_column, "Name"),
            pick(
                labels.languages_column,
                fallback.languages_column,
                "Common languages",
            ),
            pick(labels.note_column, fallback.note_column, "Notes"),
            pick(labels.example_column, fallback.example_column, "Examples"),
        ]
    }

    pub fn cascade_navigation_hints(&self, ui_locale: &str) -> (String, String, String) {
        let labels = self.guide_locale_labels(ui_locale);
        let fallback = self.guide_locale_labels("en-US");
        let select = if !labels.cascade_select.is_empty() {
            labels.cascade_select
        } else if !fallback.cascade_select.is_empty() {
            fallback.cascade_select
        } else {
            "Select".to_string()
        };
        let enter = if !labels.cascade_enter.is_empty() {
            labels.cascade_enter
        } else if !fallback.cascade_enter.is_empty() {
            fallback.cascade_enter
        } else {
            "Enter".to_string()
        };
        let back = if !labels.cascade_back.is_empty() {
            labels.cascade_back
        } else if !fallback.cascade_back.is_empty() {
            fallback.cascade_back
        } else {
            "Back".to_string()
        };
        (select, enter, back)
    }

    pub fn format_range_label(
        &self,
        ui_locale: &str,
        total: usize,
        start: usize,
        end: usize,
    ) -> String {
        let loc = LocalizationCatalog::annotation_locale(ui_locale);
        let pattern = self
            .range_labels
            .get(loc)
            .or_else(|| self.range_labels.get("en-US"))
            .map(String::as_str)
            .unwrap_or("{total} items · showing {start}–{end}");
        pattern
            .replace("{total}", &total.to_string())
            .replace("{start}", &start.to_string())
            .replace("{end}", &end.to_string())
    }

    fn quote_style(output: &str) -> QuotePreviewStyle {
        match output {
            "‘" => QuotePreviewStyle::GermanClosingSingle, // U+2018
            "’" => QuotePreviewStyle::DutchClosingSingle,  // U+2019
            _ => QuotePreviewStyle::Native,
        }
    }

    pub fn row_view(&self, candidate: &ExtendedCandidate, ui_locale: &str) -> ExtendedRowView {
        let loc = LocalizationCatalog::annotation_locale(ui_locale);
        let Some(ref output) = candidate.output else {
            return ExtendedRowView {
                id: candidate.id.clone(),
                glyph: String::new(),
                name: self.hub_title(&candidate.id, loc),
                common_languages: String::new(),
                note: String::new(),
                example: String::new(),
                is_category: true,
                preview_style: QuotePreviewStyle::Native,
            };
        };

        let resource = self
            .structured_resource(loc)
            .or_else(|| self.structured_resource("en-US"));
        let desc = resource
            .as_ref()
            .and_then(|res| res.candidates.get(&candidate.id));

        ExtendedRowView {
            id: candidate.id.clone(),
            glyph: visible_glyph(output),
            name: desc.map(|d| d.name.clone()).unwrap_or_default(),
            common_languages: desc
                .and_then(|d| d.common_languages.clone())
                .unwrap_or_default(),
            note: desc.and_then(|d| d.note.clone()).unwrap_or_default(),
            example: desc.and_then(|d| d.example.clone()).unwrap_or_default(),
            is_category: false,
            preview_style: Self::quote_style(output),
        }
    }

    pub fn category_row_view(
        &self,
        candidate: &ExtendedCandidate,
        ui_locale: &str,
    ) -> ExtendedCategoryRowView {
        let loc = LocalizationCatalog::annotation_locale(ui_locale);
        let label = if candidate.is_category() {
            self.hub_title(&candidate.id, loc)
        } else {
            let row = self.row_view(candidate, loc);
            if row.name.is_empty() {
                candidate.display.clone()
            } else {
                format!("{}  {}", candidate.display, row.name)
            }
        };
        ExtendedCategoryRowView {
            id: candidate.id.clone(),
            label,
            is_category: candidate.is_category(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExtendedPhase {
    Ordinary { root: String, may_continue: bool },
    Compound { root: String, typed: String },
    HubRoot,
    HubCharacters { category: String, root_selection: usize },
}

#[derive(Debug, Clone)]
struct ExtendedPending {
    candidates: Vec<ExtendedCandidate>,
    index: usize,
    phase: ExtendedPhase,
    explicitly_navigated: bool,
    table_first_visible: usize,
    category_first_visible: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ExtendedCharactersSession {
    pending: Option<ExtendedPending>,
}

impl ExtendedCharactersSession {
    pub fn new() -> Self {
        Self { pending: None }
    }

    pub fn is_composing(&self) -> bool {
        self.pending.is_some()
    }

    pub fn marked_text(&self) -> Option<String> {
        self.pending.as_ref().and_then(Self::selected_output)
    }

    pub fn candidates(&self) -> Option<&[ExtendedCandidate]> {
        self.pending.as_ref().map(|p| p.candidates.as_slice())
    }

    pub fn clear(&mut self) {
        self.pending = None;
    }

    fn right_candidates(category: &ExtendedCandidate) -> Vec<ExtendedCandidate> {
        if category.is_category() {
            ExtendedCharactersCatalog::global().characters_in_hub(&category.id)
        } else {
            vec![category.clone()]
        }
    }

    fn selected_output(pending: &ExtendedPending) -> Option<String> {
        let selected = pending.candidates.get(pending.index)?;
        match pending.phase {
            ExtendedPhase::HubRoot => Self::right_candidates(selected)
                .first()
                .and_then(|c| c.output.clone()),
            ExtendedPhase::HubCharacters { .. }
            | ExtendedPhase::Ordinary { .. }
            | ExtendedPhase::Compound { .. } => selected.output.clone(),
        }
    }

    fn adjust_first_visible(selection: usize, total: usize, current_first: usize) -> usize {
        let mut first = current_first;
        if selection < first {
            first = selection;
        }
        if selection >= first + EXTENDED_MAX_VISIBLE_ROWS {
            first = selection + 1 - EXTENDED_MAX_VISIBLE_ROWS;
        }
        first.min(total.saturating_sub(EXTENDED_MAX_VISIBLE_ROWS))
    }

    pub fn panel_view(&self, ui_locale: &str) -> Option<ExtendedPanelView> {
        let pending = self.pending.as_ref()?;
        let catalog = ExtendedCharactersCatalog::global();
        let headers = catalog.column_headers(ui_locale);
        let (hint_select, hint_enter, hint_back) = catalog.cascade_navigation_hints(ui_locale);

        match &pending.phase {
            ExtendedPhase::HubRoot => {
                let selected_cat = pending.candidates.get(pending.index)?;
                let right = Self::right_candidates(selected_cat);
                let rows: Vec<ExtendedRowView> = right
                    .iter()
                    .map(|c| catalog.row_view(c, ui_locale))
                    .collect();
                let categories: Vec<ExtendedCategoryRowView> = pending
                    .candidates
                    .iter()
                    .map(|c| catalog.category_row_view(c, ui_locale))
                    .collect();

                let cat_first = Self::adjust_first_visible(
                    pending.index,
                    categories.len(),
                    pending.category_first_visible,
                );
                let cat_footer = if categories.len() > EXTENDED_MAX_VISIBLE_ROWS {
                    let start = cat_first + 1;
                    let end = (cat_first + EXTENDED_MAX_VISIBLE_ROWS).min(categories.len());
                    Some(format!("{start}–{end} / {}", categories.len()))
                } else {
                    None
                };

                let range_footer = if rows.len() > EXTENDED_MAX_VISIBLE_ROWS {
                    let end = EXTENDED_MAX_VISIBLE_ROWS.min(rows.len());
                    Some(catalog.format_range_label(ui_locale, rows.len(), 1, end))
                } else {
                    None
                };

                Some(ExtendedPanelView {
                    column_headers: headers,
                    rows,
                    selected_index: 0,
                    first_visible: 0,
                    selection_active: false,
                    navigation_hint: Some(format!("↑ / ↓ {hint_select}  ← {hint_back}")),
                    range_footer,
                    cascade: Some(ExtendedCascadeView {
                        categories,
                        category_selection: pending.index,
                        category_first_visible: cat_first,
                        category_navigation_hint: format!(
                            "↑ / ↓ {hint_select}  → {hint_enter}"
                        ),
                        category_range_footer: cat_footer,
                        focus_on_characters: false,
                    }),
                })
            }
            ExtendedPhase::HubCharacters { root_selection, .. } => {
                let rows: Vec<ExtendedRowView> = pending
                    .candidates
                    .iter()
                    .map(|c| catalog.row_view(c, ui_locale))
                    .collect();
                let categories: Vec<ExtendedCategoryRowView> = catalog
                    .hub_categories()
                    .iter()
                    .map(|c| catalog.category_row_view(c, ui_locale))
                    .collect();

                let cat_sel = (*root_selection).min(categories.len().saturating_sub(1));
                let cat_first = Self::adjust_first_visible(
                    cat_sel,
                    categories.len(),
                    pending.category_first_visible,
                );
                let cat_footer = if categories.len() > EXTENDED_MAX_VISIBLE_ROWS {
                    let start = cat_first + 1;
                    let end = (cat_first + EXTENDED_MAX_VISIBLE_ROWS).min(categories.len());
                    Some(format!("{start}–{end} / {}", categories.len()))
                } else {
                    None
                };

                let first_vis = Self::adjust_first_visible(
                    pending.index,
                    rows.len(),
                    pending.table_first_visible,
                );
                let range_footer = if rows.len() > EXTENDED_MAX_VISIBLE_ROWS {
                    let start = first_vis + 1;
                    let end = (first_vis + EXTENDED_MAX_VISIBLE_ROWS).min(rows.len());
                    Some(catalog.format_range_label(ui_locale, rows.len(), start, end))
                } else {
                    None
                };

                Some(ExtendedPanelView {
                    column_headers: headers,
                    rows,
                    selected_index: pending.index,
                    first_visible: first_vis,
                    selection_active: true,
                    navigation_hint: Some(format!("↑ / ↓ {hint_select}  ← {hint_back}")),
                    range_footer,
                    cascade: Some(ExtendedCascadeView {
                        categories,
                        category_selection: cat_sel,
                        category_first_visible: cat_first,
                        category_navigation_hint: format!(
                            "↑ / ↓ {hint_select}  → {hint_enter}"
                        ),
                        category_range_footer: cat_footer,
                        focus_on_characters: true,
                    }),
                })
            }
            ExtendedPhase::Ordinary { .. } | ExtendedPhase::Compound { .. } => {
                let rows: Vec<ExtendedRowView> = pending
                    .candidates
                    .iter()
                    .map(|c| catalog.row_view(c, ui_locale))
                    .collect();
                let first_vis = Self::adjust_first_visible(
                    pending.index,
                    rows.len(),
                    pending.table_first_visible,
                );
                let range_footer = if rows.len() > EXTENDED_MAX_VISIBLE_ROWS {
                    let start = first_vis + 1;
                    let end = (first_vis + EXTENDED_MAX_VISIBLE_ROWS).min(rows.len());
                    Some(catalog.format_range_label(ui_locale, rows.len(), start, end))
                } else {
                    None
                };

                Some(ExtendedPanelView {
                    column_headers: headers,
                    rows,
                    selected_index: pending.index,
                    first_visible: first_vis,
                    selection_active: true,
                    navigation_hint: None,
                    range_footer,
                    cascade: None,
                })
            }
        }
    }

    pub fn commit(&mut self) -> Vec<TextEffect> {
        let Some(old) = self.pending.take() else {
            return Vec::new();
        };
        let out = Self::selected_output(&old).unwrap_or_default();
        vec![TextEffect::Commit(out)]
    }

    fn discard(&mut self) -> Vec<TextEffect> {
        if self.pending.take().is_some() {
            vec![TextEffect::Commit(String::new())]
        } else {
            Vec::new()
        }
    }

    fn transition(&mut self, next: ExtendedPending) -> Vec<TextEffect> {
        let prev_text = self.pending.as_ref().and_then(Self::selected_output);
        let Some(next_text) = Self::selected_output(&next).filter(|s| !s.is_empty()) else {
            return self.discard();
        };
        self.pending = Some(next);
        if prev_text.as_deref() == Some(next_text.as_str()) {
            Vec::new()
        } else {
            vec![TextEffect::Mark(next_text)]
        }
    }

    fn begin(
        &mut self,
        options: Vec<ExtendedCandidate>,
        phase: ExtendedPhase,
        mut effects: Vec<TextEffect>,
    ) -> InputDecision {
        if options.is_empty() {
            return InputDecision::new(false, effects);
        }
        let next = ExtendedPending {
            candidates: options,
            index: 0,
            phase,
            explicitly_navigated: false,
            table_first_visible: 0,
            category_first_visible: 0,
        };
        let Some(output) = Self::selected_output(&next).filter(|s| !s.is_empty()) else {
            return InputDecision::new(false, effects);
        };
        self.pending = Some(next);
        effects.push(TextEffect::Mark(output));
        InputDecision::new(true, effects)
    }

    fn begin_key(
        &mut self,
        text: &str,
        symbol_key: Option<&str>,
        effects: Vec<TextEffect>,
    ) -> InputDecision {
        let options = ExtendedCharactersCatalog::global().key_candidates(text, symbol_key);
        if options.len() <= 1 {
            return InputDecision::new(false, effects);
        }
        self.begin(
            options,
            ExtendedPhase::Ordinary {
                root: text.to_string(),
                may_continue: true,
            },
            effects,
        )
    }

    fn begin_hub(&mut self, effects: Vec<TextEffect>) -> InputDecision {
        let catalog = ExtendedCharactersCatalog::global();
        let roots = catalog.hub_categories();
        if !catalog.has_valid_cascade()
            || roots.len() <= 1
            || roots.first().and_then(|c| c.output.as_deref()) != Some("`")
        {
            return InputDecision::new(false, effects);
        }
        self.begin(roots, ExtendedPhase::HubRoot, effects)
    }

    /// Exact port of macOS `ExtendedCharactersSession.compoundChoices(_:)`.
    fn compound_choices(input: &str) -> Vec<ExtendedCandidate> {
        let catalog = ExtendedCharactersCatalog::global();
        let symbols = catalog.special_mnemonic_candidates(input);
        if !symbols.is_empty() {
            let mut res = vec![ExtendedCandidate::literal(input)];
            res.extend(symbols);
            return res;
        }
        if input.chars().count() != 2 {
            return Vec::new();
        }
        let lower = input.to_lowercase();
        let upper = input.to_uppercase();
        let mut chars = input.chars();
        let first = chars.next().unwrap();
        let second = chars.next().unwrap();
        let initial_upper = format!("{}{}", first.to_uppercase(), second.to_lowercase());

        let is_all_lower = input == lower;
        let is_all_upper = input == upper;
        let is_initial_upper = input == initial_upper;
        if !(is_all_lower || is_all_upper || is_initial_upper) {
            return Vec::new();
        }

        let found = catalog.compound_candidates(input);
        if found.is_empty() {
            return Vec::new();
        }

        let preferred: u8 = if is_all_upper {
            0
        } else if is_initial_upper {
            1
        } else {
            2
        };

        let case_class = |text: &str| -> u8 {
            if text.chars().any(is_titlecase_letter) {
                1
            } else if text.chars().any(|c| c.is_uppercase()) {
                0
            } else {
                2
            }
        };

        let exact: Vec<ExtendedCandidate> = found
            .iter()
            .filter(|c| case_class(c.output.as_deref().unwrap_or("")) == preferred)
            .cloned()
            .collect();

        let selected = if !exact.is_empty() {
            exact
        } else if preferred == 1 {
            found
                .into_iter()
                .filter(|c| case_class(c.output.as_deref().unwrap_or("")) == 0)
                .collect()
        } else {
            Vec::new()
        };

        let mut res = vec![ExtendedCandidate::literal(input)];
        res.extend(selected);
        res
    }

    pub fn handle_key(&mut self, key: DeliveredKey) -> InputDecision {
        let catalog = ExtendedCharactersCatalog::global();
        match key {
            DeliveredKey::Text {
                text, symbol_key, ..
            } => {
                if text == "`" && symbol_key.is_none() {
                    let effects = match self.pending.as_ref().map(|p| &p.phase) {
                        Some(ExtendedPhase::HubRoot | ExtendedPhase::HubCharacters { .. }) => {
                            Vec::new()
                        }
                        _ => self.commit(),
                    };
                    return self.begin_hub(effects);
                }

                if let Some(old) = self.pending.clone() {
                    match &old.phase {
                        ExtendedPhase::Ordinary { root, may_continue } => {
                            if *may_continue
                                && old.index == 0
                                && text.len() == 1
                                && text.as_bytes()[0].is_ascii_alphabetic()
                            {
                                let typed = format!("{root}{text}");
                                let options = Self::compound_choices(&typed);
                                if !options.is_empty() {
                                    let next = ExtendedPending {
                                        candidates: options,
                                        index: 0,
                                        phase: ExtendedPhase::Compound {
                                            root: root.clone(),
                                            typed,
                                        },
                                        explicitly_navigated: false,
                                        table_first_visible: 0,
                                        category_first_visible: 0,
                                    };
                                    return InputDecision::new(true, self.transition(next));
                                }
                            }
                        }
                        ExtendedPhase::HubRoot | ExtendedPhase::HubCharacters { .. } => {
                            return InputDecision::new(true, Vec::new());
                        }
                        ExtendedPhase::Compound { .. } => {}
                    }
                }

                let effects = self.commit();
                self.begin_key(&text, symbol_key.as_deref(), effects)
            }

            DeliveredKey::Left | DeliveredKey::Right => {
                let Some(old) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };
                match old.phase {
                    ExtendedPhase::HubRoot => {
                        if key != DeliveredKey::Right {
                            return InputDecision::new(true, Vec::new());
                        }
                        let selected = &old.candidates[old.index];
                        let options = Self::right_candidates(selected);
                        if options.is_empty() {
                            return InputDecision::new(true, Vec::new());
                        }
                        let next = ExtendedPending {
                            candidates: options,
                            index: 0,
                            phase: ExtendedPhase::HubCharacters {
                                category: selected.id.clone(),
                                root_selection: old.index,
                            },
                            explicitly_navigated: false,
                            table_first_visible: 0,
                            category_first_visible: old.category_first_visible,
                        };
                        InputDecision::new(true, self.transition(next))
                    }
                    ExtendedPhase::HubCharacters { root_selection, .. } => {
                        if key != DeliveredKey::Left {
                            return InputDecision::new(true, Vec::new());
                        }
                        let roots = catalog.hub_categories();
                        if root_selection >= roots.len() {
                            return InputDecision::new(true, self.discard());
                        }
                        let next = ExtendedPending {
                            candidates: roots,
                            index: root_selection,
                            phase: ExtendedPhase::HubRoot,
                            explicitly_navigated: false,
                            table_first_visible: 0,
                            category_first_visible: old.category_first_visible,
                        };
                        InputDecision::new(true, self.transition(next))
                    }
                    ExtendedPhase::Ordinary { .. } | ExtendedPhase::Compound { .. } => {
                        InputDecision::new(false, self.commit())
                    }
                }
            }

            DeliveredKey::Up | DeliveredKey::Down => {
                let Some(mut current) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };
                let max_idx = current.candidates.len().saturating_sub(1);
                let next_index = if key == DeliveredKey::Up {
                    current.index.saturating_sub(1)
                } else {
                    (current.index + 1).min(max_idx)
                };
                if next_index == current.index {
                    return InputDecision::new(true, Vec::new());
                }
                current.index = next_index;
                current.explicitly_navigated = true;
                match current.phase {
                    ExtendedPhase::HubRoot => {
                        current.category_first_visible = Self::adjust_first_visible(
                            next_index,
                            current.candidates.len(),
                            current.category_first_visible,
                        );
                    }
                    ExtendedPhase::HubCharacters { .. } | ExtendedPhase::Compound { .. } => {
                        current.table_first_visible = Self::adjust_first_visible(
                            next_index,
                            current.candidates.len(),
                            current.table_first_visible,
                        );
                    }
                    ExtendedPhase::Ordinary { ref root, .. } => {
                        let root_copy = root.clone();
                        current.phase = ExtendedPhase::Ordinary {
                            root: root_copy,
                            may_continue: false,
                        };
                        current.table_first_visible = Self::adjust_first_visible(
                            next_index,
                            current.candidates.len(),
                            current.table_first_visible,
                        );
                    }
                }
                InputDecision::new(true, self.transition(current))
            }

            DeliveredKey::Space => {
                let Some(old) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };
                if matches!(old.phase, ExtendedPhase::HubRoot)
                    && old.candidates[old.index].is_category()
                {
                    let category = old.candidates[old.index].id.clone();
                    let contents = catalog.characters_in_hub(&category);
                    if contents.is_empty() {
                        return InputDecision::new(true, Vec::new());
                    }
                    let next = ExtendedPending {
                        candidates: contents,
                        index: 0,
                        phase: ExtendedPhase::HubCharacters {
                            category,
                            root_selection: old.index,
                        },
                        explicitly_navigated: false,
                        table_first_visible: 0,
                        category_first_visible: old.category_first_visible,
                    };
                    return InputDecision::new(true, self.transition(next));
                }
                InputDecision::new(true, self.commit())
            }

            DeliveredKey::Enter => {
                let Some(old) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };
                match old.phase {
                    ExtendedPhase::HubRoot => {
                        if old.candidates[old.index].is_category() {
                            let category = old.candidates[old.index].id.clone();
                            let contents = catalog.characters_in_hub(&category);
                            if contents.is_empty() {
                                return InputDecision::new(true, Vec::new());
                            }
                            let next = ExtendedPending {
                                candidates: contents,
                                index: 0,
                                phase: ExtendedPhase::HubCharacters {
                                    category,
                                    root_selection: old.index,
                                },
                                explicitly_navigated: false,
                                table_first_visible: 0,
                                category_first_visible: old.category_first_visible,
                            };
                            InputDecision::new(true, self.transition(next))
                        } else {
                            InputDecision::new(true, self.commit())
                        }
                    }
                    ExtendedPhase::HubCharacters { .. } => InputDecision::new(true, self.commit()),
                    ExtendedPhase::Ordinary { .. } | ExtendedPhase::Compound { .. } => {
                        InputDecision::new(old.explicitly_navigated, self.commit())
                    }
                }
            }

            DeliveredKey::Escape => {
                if self.pending.is_none() {
                    return InputDecision::new(false, Vec::new());
                }
                InputDecision::new(true, self.discard())
            }

            DeliveredKey::Backspace => {
                let Some(old) = self.pending.clone() else {
                    return InputDecision::new(false, Vec::new());
                };
                match old.phase {
                    ExtendedPhase::HubCharacters { root_selection, .. } => {
                        let roots = catalog.hub_categories();
                        if root_selection >= roots.len() {
                            return InputDecision::new(true, self.discard());
                        }
                        let next = ExtendedPending {
                            candidates: roots,
                            index: root_selection,
                            phase: ExtendedPhase::HubRoot,
                            explicitly_navigated: false,
                            table_first_visible: 0,
                            category_first_visible: old.category_first_visible,
                        };
                        InputDecision::new(true, self.transition(next))
                    }
                    ExtendedPhase::HubRoot | ExtendedPhase::Ordinary { .. } => {
                        InputDecision::new(true, self.discard())
                    }
                    ExtendedPhase::Compound { root, .. } => {
                        let originals = catalog.key_candidates(&root, None);
                        if originals.is_empty() {
                            return InputDecision::new(true, self.discard());
                        }
                        let next = ExtendedPending {
                            candidates: originals,
                            index: 0,
                            phase: ExtendedPhase::Ordinary {
                                root,
                                may_continue: true,
                            },
                            explicitly_navigated: false,
                            table_first_visible: 0,
                            category_first_visible: 0,
                        };
                        InputDecision::new(true, self.transition(next))
                    }
                }
            }

            DeliveredKey::Boundary => {
                if let Some(old) = &self.pending {
                    match old.phase {
                        ExtendedPhase::HubRoot | ExtendedPhase::HubCharacters { .. } => {
                            InputDecision::new(false, self.discard())
                        }
                        ExtendedPhase::Ordinary { .. } | ExtendedPhase::Compound { .. } => {
                            InputDecision::new(false, self.commit())
                        }
                    }
                } else {
                    InputDecision::new(false, Vec::new())
                }
            }
        }
    }
}
