// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::config::{DisplayLocale, DisplayLocaleRegistry, GreekMnemonicStyle};
use crate::profile::{
    InputCandidate, LanguageProfile, OrthographicSign, ProfileCatalog, capitalizing_initial,
    lowercasing_initial,
};

const SYMBOL_KEYS_JSON: &str = include_str!("../../../data/typography/symbol_keys.json");
const NATIVE_TERMS_JSON: &str =
    include_str!("../../../data/typography/native_typography_terms.json");
const UNIVERSAL_TERMS_JSON: &str = include_str!("../../../data/typography/universal_terms.json");

// All 36 Windows UI locales
const UI_BE_BY: &str = include_str!("../../../data/localization/windows_ui/be-BY.json");
const UI_BG_BG: &str = include_str!("../../../data/localization/windows_ui/bg-BG.json");
const UI_CS_CZ: &str = include_str!("../../../data/localization/windows_ui/cs-CZ.json");
const UI_DA_DK: &str = include_str!("../../../data/localization/windows_ui/da-DK.json");
const UI_DE_AT: &str = include_str!("../../../data/localization/windows_ui/de-AT.json");
const UI_DE_CH: &str = include_str!("../../../data/localization/windows_ui/de-CH.json");
const UI_DE_DE: &str = include_str!("../../../data/localization/windows_ui/de-DE.json");
const UI_EN_GB: &str = include_str!("../../../data/localization/windows_ui/en-GB.json");
const UI_EN_US: &str = include_str!("../../../data/localization/windows_ui/en-US.json");
const UI_ES_419: &str = include_str!("../../../data/localization/windows_ui/es-419.json");
const UI_ES_ES: &str = include_str!("../../../data/localization/windows_ui/es-ES.json");
const UI_ET_EE: &str = include_str!("../../../data/localization/windows_ui/et-EE.json");
const UI_FI_FI: &str = include_str!("../../../data/localization/windows_ui/fi-FI.json");
const UI_FR_CA: &str = include_str!("../../../data/localization/windows_ui/fr-CA.json");
const UI_FR_FR: &str = include_str!("../../../data/localization/windows_ui/fr-FR.json");
const UI_HR_HR: &str = include_str!("../../../data/localization/windows_ui/hr-HR.json");
const UI_HU_HU: &str = include_str!("../../../data/localization/windows_ui/hu-HU.json");
const UI_IS_IS: &str = include_str!("../../../data/localization/windows_ui/is-IS.json");
const UI_IT_IT: &str = include_str!("../../../data/localization/windows_ui/it-IT.json");
const UI_LT_LT: &str = include_str!("../../../data/localization/windows_ui/lt-LT.json");
const UI_LV_LV: &str = include_str!("../../../data/localization/windows_ui/lv-LV.json");
const UI_NB_NO: &str = include_str!("../../../data/localization/windows_ui/nb-NO.json");
const UI_NL_NL: &str = include_str!("../../../data/localization/windows_ui/nl-NL.json");
const UI_PL_PL: &str = include_str!("../../../data/localization/windows_ui/pl-PL.json");
const UI_PT_BR: &str = include_str!("../../../data/localization/windows_ui/pt-BR.json");
const UI_PT_PT: &str = include_str!("../../../data/localization/windows_ui/pt-PT.json");
const UI_RO_RO: &str = include_str!("../../../data/localization/windows_ui/ro-RO.json");
const UI_RU_RU: &str = include_str!("../../../data/localization/windows_ui/ru-RU.json");
const UI_SK_SK: &str = include_str!("../../../data/localization/windows_ui/sk-SK.json");
const UI_SL_SI: &str = include_str!("../../../data/localization/windows_ui/sl-SI.json");
const UI_SR_CYRL_RS: &str = include_str!("../../../data/localization/windows_ui/sr-Cyrl-RS.json");
const UI_SR_LATN_RS: &str = include_str!("../../../data/localization/windows_ui/sr-Latn-RS.json");
const UI_SV_SE: &str = include_str!("../../../data/localization/windows_ui/sv-SE.json");
const UI_UK_UA: &str = include_str!("../../../data/localization/windows_ui/uk-UA.json");
const UI_ZH_HANS: &str = include_str!("../../../data/localization/windows_ui/zh-Hans.json");
const UI_ZH_HANT: &str = include_str!("../../../data/localization/windows_ui/zh-Hant.json");

// All 36 candidate annotation locales
const ANN_BE_BY: &str = include_str!("../../../data/localization/annotations/be-BY.json");
const ANN_BG_BG: &str = include_str!("../../../data/localization/annotations/bg-BG.json");
const ANN_CS_CZ: &str = include_str!("../../../data/localization/annotations/cs-CZ.json");
const ANN_DA_DK: &str = include_str!("../../../data/localization/annotations/da-DK.json");
const ANN_DE_AT: &str = include_str!("../../../data/localization/annotations/de-AT.json");
const ANN_DE_CH: &str = include_str!("../../../data/localization/annotations/de-CH.json");
const ANN_DE_DE: &str = include_str!("../../../data/localization/annotations/de-DE.json");
const ANN_EN_GB: &str = include_str!("../../../data/localization/annotations/en-GB.json");
const ANN_EN_US: &str = include_str!("../../../data/localization/annotations/en-US.json");
const ANN_ES_419: &str = include_str!("../../../data/localization/annotations/es-419.json");
const ANN_ES_ES: &str = include_str!("../../../data/localization/annotations/es-ES.json");
const ANN_ET_EE: &str = include_str!("../../../data/localization/annotations/et-EE.json");
const ANN_FI_FI: &str = include_str!("../../../data/localization/annotations/fi-FI.json");
const ANN_FR_CA: &str = include_str!("../../../data/localization/annotations/fr-CA.json");
const ANN_FR_FR: &str = include_str!("../../../data/localization/annotations/fr-FR.json");
const ANN_HR_HR: &str = include_str!("../../../data/localization/annotations/hr-HR.json");
const ANN_HU_HU: &str = include_str!("../../../data/localization/annotations/hu-HU.json");
const ANN_IS_IS: &str = include_str!("../../../data/localization/annotations/is-IS.json");
const ANN_IT_IT: &str = include_str!("../../../data/localization/annotations/it-IT.json");
const ANN_LT_LT: &str = include_str!("../../../data/localization/annotations/lt-LT.json");
const ANN_LV_LV: &str = include_str!("../../../data/localization/annotations/lv-LV.json");
const ANN_NB_NO: &str = include_str!("../../../data/localization/annotations/nb-NO.json");
const ANN_NL_NL: &str = include_str!("../../../data/localization/annotations/nl-NL.json");
const ANN_PL_PL: &str = include_str!("../../../data/localization/annotations/pl-PL.json");
const ANN_PT_BR: &str = include_str!("../../../data/localization/annotations/pt-BR.json");
const ANN_PT_PT: &str = include_str!("../../../data/localization/annotations/pt-PT.json");
const ANN_RO_RO: &str = include_str!("../../../data/localization/annotations/ro-RO.json");
const ANN_RU_RU: &str = include_str!("../../../data/localization/annotations/ru-RU.json");
const ANN_SK_SK: &str = include_str!("../../../data/localization/annotations/sk-SK.json");
const ANN_SL_SI: &str = include_str!("../../../data/localization/annotations/sl-SI.json");
const ANN_SR_CYRL_RS: &str = include_str!("../../../data/localization/annotations/sr-Cyrl-RS.json");
const ANN_SR_LATN_RS: &str = include_str!("../../../data/localization/annotations/sr-Latn-RS.json");
const ANN_SV_SE: &str = include_str!("../../../data/localization/annotations/sv-SE.json");
const ANN_UK_UA: &str = include_str!("../../../data/localization/annotations/uk-UA.json");
const ANN_ZH_HANS: &str = include_str!("../../../data/localization/annotations/zh-Hans.json");
const ANN_ZH_HANT: &str = include_str!("../../../data/localization/annotations/zh-Hant.json");

/// Five-tier editorial review status matching macOS `TypographyReview`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypographyReview {
    Supported,
    CommonUsage,
    ProductLabel,
    Draft,
    Pending,
}

impl TypographyReview {
    pub fn allows_native_term(self) -> bool {
        matches!(
            self,
            Self::Supported | Self::CommonUsage | Self::ProductLabel
        )
    }
}

/// Visual-only preview substitution tag matching macOS `PreviewSymbolRenderer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuotePreviewStyle {
    #[default]
    Native,
    GermanClosingSingle,
    DutchClosingSingle,
    BelarusianRuble,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypographyAnnotation {
    pub semantic_key: String,
    pub native_term: Option<String>,
    pub review: TypographyReview,
    pub code_points: String,
    pub visible_glyph: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateRowDisplay {
    pub glyph: String,
    pub annotation: Option<String>,
    pub hint: Option<String>,
    pub preview_style: QuotePreviewStyle,
}

#[derive(Debug, Deserialize)]
struct DashNames {
    en: String,
    em: String,
}

#[derive(Debug, Deserialize)]
struct SpacingNames {
    tilde: String,
    standard: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeTypographyTerms {
    reviewed_punctuation_names: HashMap<String, HashMap<String, String>>,
    new_profile_quote_product_names: HashMap<String, HashMap<String, String>>,
    locally_named_quote_glyphs: HashMap<String, HashMap<String, String>>,
    localized_currency_names: HashMap<String, HashMap<String, String>>,
    localized_dash_names: HashMap<String, DashNames>,
    product_spacing_names: HashMap<String, SpacingNames>,
}

#[derive(Clone, Copy)]
struct NativeLanguageSeed {
    nbsp: &'static str,
    quote_class: &'static str,
    dash_class: &'static str,
    review: TypographyReview,
}

fn native_language_seed(base: &str) -> Option<NativeLanguageSeed> {
    use TypographyReview::{Draft, Supported};
    let s = match base {
        "nl" => NativeLanguageSeed { nbsp: "vaste spatie", quote_class: "aanhalingstekens", dash_class: "gedachtestreep", review: Draft },
        "be-Cyrl" => NativeLanguageSeed { nbsp: "неразрыўны прабел", quote_class: "двукоссе", dash_class: "працяжнік", review: Draft },
        "en" => NativeLanguageSeed { nbsp: "no-break space", quote_class: "quotation marks", dash_class: "dash", review: Draft },
        "de" => NativeLanguageSeed { nbsp: "geschütztes Leerzeichen", quote_class: "Anführungszeichen", dash_class: "Gedankenstrich", review: Supported },
        "fr" => NativeLanguageSeed { nbsp: "espace insécable", quote_class: "guillemets", dash_class: "tiret", review: Supported },
        "it" => NativeLanguageSeed { nbsp: "spazio unificatore", quote_class: "virgolette", dash_class: "trattino lungo", review: Draft },
        "es" => NativeLanguageSeed { nbsp: "espacio de no separación", quote_class: "comillas", dash_class: "raya", review: Supported },
        "pt" => NativeLanguageSeed { nbsp: "espaço inquebrável", quote_class: "aspas", dash_class: "travessão", review: Draft },
        "pl" => NativeLanguageSeed { nbsp: "twarda spacja", quote_class: "cudzysłów", dash_class: "pauza", review: Supported },
        "cs" => NativeLanguageSeed { nbsp: "pevná mezera", quote_class: "uvozovky", dash_class: "pomlčka", review: Supported },
        "sk" => NativeLanguageSeed { nbsp: "pevná medzera", quote_class: "úvodzovky", dash_class: "pomlčka", review: Draft },
        "hu" => NativeLanguageSeed { nbsp: "nem törhető szóköz", quote_class: "idézőjel", dash_class: "gondolatjel", review: Draft },
        "ro" => NativeLanguageSeed { nbsp: "spațiu neseparator", quote_class: "ghilimele", dash_class: "linie de pauză", review: Draft },
        "ru-Cyrl" => NativeLanguageSeed { nbsp: "неразрывный пробел", quote_class: "кавычки", dash_class: "тире", review: Supported },
        "uk-Cyrl" => NativeLanguageSeed { nbsp: "нерозривний пробіл", quote_class: "лапки", dash_class: "тире", review: Draft },
        "hr" => NativeLanguageSeed { nbsp: "neprelomljivi razmak", quote_class: "navodnici", dash_class: "crtica", review: Draft },
        "sr-Latn" => NativeLanguageSeed { nbsp: "razmak bez preloma reda", quote_class: "navodnici", dash_class: "crta", review: Draft },
        "sr-Cyrl" => NativeLanguageSeed { nbsp: "размак без прелома реда", quote_class: "наводници", dash_class: "црта", review: Draft },
        "bg-Cyrl" => NativeLanguageSeed { nbsp: "твърд интервал", quote_class: "кавички", dash_class: "тире", review: Draft },
        "et" => NativeLanguageSeed { nbsp: "poolitamatu tühik", quote_class: "jutumärgid", dash_class: "mõttekriips", review: Draft },
        "lv" => NativeLanguageSeed { nbsp: "nedalāmā atstarpe", quote_class: "pēdiņas", dash_class: "domuzīme", review: Supported },
        "lt" => NativeLanguageSeed { nbsp: "nepertraukiamas tarpas", quote_class: "kabutės", dash_class: "brūkšnys", review: Draft },
        "da" => NativeLanguageSeed { nbsp: "hårdt mellemrum", quote_class: "anførselstegn", dash_class: "tankestreg", review: Draft },
        "no" => NativeLanguageSeed { nbsp: "hardt mellomrom", quote_class: "anførselstegn", dash_class: "tankestrek", review: Supported },
        "sv" => NativeLanguageSeed { nbsp: "fast mellanslag", quote_class: "citattecken", dash_class: "tankstreck", review: Supported },
        "fi" => NativeLanguageSeed { nbsp: "sitova välilyönti", quote_class: "lainausmerkit", dash_class: "ajatusviiva", review: Supported },
        "is" => NativeLanguageSeed { nbsp: "bundið stafbil", quote_class: "gæsalappir", dash_class: "þankastrik", review: Draft },
        "sl" => NativeLanguageSeed { nbsp: "nedeljivi presledek", quote_class: "narekovaji", dash_class: "pomišljaj", review: Draft },
        _ => return None,
    };
    Some(s)
}

fn has_reviewed_nbsp_source(base: &str) -> bool {
    matches!(
        base,
        "en" | "de" | "fr" | "es" | "pl" | "cs" | "ru-Cyrl" | "et" | "lv" | "no" | "sv" | "fi"
    )
}

fn has_common_nbsp_source(base: &str) -> bool {
    matches!(
        base,
        "it" | "pt"
            | "sk"
            | "hu"
            | "ro"
            | "uk-Cyrl"
            | "hr"
            | "bg-Cyrl"
            | "sl"
            | "sr-Latn"
            | "sr-Cyrl"
            | "lt"
            | "da"
            | "is"
    )
}

fn has_quote_class_attestation(base: &str) -> bool {
    !matches!(base, "nl" | "be-Cyrl" | "sr-Cyrl")
}

fn belarusian_double_quote_shape(value: &str) -> Option<&'static str> {
    match value {
        "«" => Some("елачкі (адкрывальныя)"),
        "»" => Some("елачкі (закрывальныя)"),
        "„" => Some("ніжнія лапкі (адкрывальныя)"),
        "“" => Some("верхнія лапкі (адкрывальныя або закрывальныя)"),
        "”" => Some("верхнія лапкі (закрывальныя)"),
        _ => None,
    }
}

const ANN_SHARDS: [(&str, &str); 36] = [
    ("be-BY", ANN_BE_BY),
    ("bg-BG", ANN_BG_BG),
    ("cs-CZ", ANN_CS_CZ),
    ("da-DK", ANN_DA_DK),
    ("de-AT", ANN_DE_AT),
    ("de-CH", ANN_DE_CH),
    ("de-DE", ANN_DE_DE),
    ("en-GB", ANN_EN_GB),
    ("en-US", ANN_EN_US),
    ("es-419", ANN_ES_419),
    ("es-ES", ANN_ES_ES),
    ("et-EE", ANN_ET_EE),
    ("fi-FI", ANN_FI_FI),
    ("fr-CA", ANN_FR_CA),
    ("fr-FR", ANN_FR_FR),
    ("hr-HR", ANN_HR_HR),
    ("hu-HU", ANN_HU_HU),
    ("is-IS", ANN_IS_IS),
    ("it-IT", ANN_IT_IT),
    ("lt-LT", ANN_LT_LT),
    ("lv-LV", ANN_LV_LV),
    ("nb-NO", ANN_NB_NO),
    ("nl-NL", ANN_NL_NL),
    ("pl-PL", ANN_PL_PL),
    ("pt-BR", ANN_PT_BR),
    ("pt-PT", ANN_PT_PT),
    ("ro-RO", ANN_RO_RO),
    ("ru-RU", ANN_RU_RU),
    ("sk-SK", ANN_SK_SK),
    ("sl-SI", ANN_SL_SI),
    ("sr-Cyrl-RS", ANN_SR_CYRL_RS),
    ("sr-Latn-RS", ANN_SR_LATN_RS),
    ("sv-SE", ANN_SV_SE),
    ("uk-UA", ANN_UK_UA),
    ("zh-Hans", ANN_ZH_HANS),
    ("zh-Hant", ANN_ZH_HANT),
];

const UI_SHARDS: [(&str, &str); 36] = [
    ("be-BY", UI_BE_BY),
    ("bg-BG", UI_BG_BG),
    ("cs-CZ", UI_CS_CZ),
    ("da-DK", UI_DA_DK),
    ("de-AT", UI_DE_AT),
    ("de-CH", UI_DE_CH),
    ("de-DE", UI_DE_DE),
    ("en-GB", UI_EN_GB),
    ("en-US", UI_EN_US),
    ("es-419", UI_ES_419),
    ("es-ES", UI_ES_ES),
    ("et-EE", UI_ET_EE),
    ("fi-FI", UI_FI_FI),
    ("fr-CA", UI_FR_CA),
    ("fr-FR", UI_FR_FR),
    ("hr-HR", UI_HR_HR),
    ("hu-HU", UI_HU_HU),
    ("is-IS", UI_IS_IS),
    ("it-IT", UI_IT_IT),
    ("lt-LT", UI_LT_LT),
    ("lv-LV", UI_LV_LV),
    ("nb-NO", UI_NB_NO),
    ("nl-NL", UI_NL_NL),
    ("pl-PL", UI_PL_PL),
    ("pt-BR", UI_PT_BR),
    ("pt-PT", UI_PT_PT),
    ("ro-RO", UI_RO_RO),
    ("ru-RU", UI_RU_RU),
    ("sk-SK", UI_SK_SK),
    ("sl-SI", UI_SL_SI),
    ("sr-Cyrl-RS", UI_SR_CYRL_RS),
    ("sr-Latn-RS", UI_SR_LATN_RS),
    ("sv-SE", UI_SV_SE),
    ("uk-UA", UI_UK_UA),
    ("zh-Hans", UI_ZH_HANS),
    ("zh-Hant", UI_ZH_HANT),
];

fn shard_index(shards: &[(&str, &str); 36], locale_id: &str) -> Option<usize> {
    shards
        .binary_search_by(|&(id, _)| id.cmp(locale_id))
        .ok()
        .or_else(|| shards.iter().position(|&(id, _)| id.eq_ignore_ascii_case(locale_id)))
}

pub struct LocalizationCatalog {
    symbol_keys: HashMap<String, String>,
    native_terms: NativeTypographyTerms,
    universal_terms: HashMap<String, HashMap<String, String>>,
    annotations: [OnceLock<HashMap<String, String>>; 36],
    ui_strings: [OnceLock<HashMap<String, String>>; 36],
}

impl LocalizationCatalog {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<LocalizationCatalog> = OnceLock::new();
        INSTANCE.get_or_init(Self::load)
    }

    fn load() -> Self {
        let symbol_keys: HashMap<String, String> =
            serde_json::from_str(SYMBOL_KEYS_JSON).expect("valid symbol_keys.json");
        let native_terms: NativeTypographyTerms =
            serde_json::from_str(NATIVE_TERMS_JSON).expect("valid native_typography_terms.json");
        let universal_terms: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(UNIVERSAL_TERMS_JSON).expect("valid universal_terms.json");

        Self {
            symbol_keys,
            native_terms,
            universal_terms,
            annotations: std::array::from_fn(|_| OnceLock::new()),
            ui_strings: std::array::from_fn(|_| OnceLock::new()),
        }
    }

    fn annotation_map(&self, locale_id: &str) -> Option<&HashMap<String, String>> {
        let idx = shard_index(&ANN_SHARDS, locale_id)?;
        Some(self.annotations[idx].get_or_init(|| {
            serde_json::from_str::<HashMap<String, String>>(ANN_SHARDS[idx].1).unwrap_or_default()
        }))
    }

    fn ui_map(&self, locale_id: &str) -> Option<&HashMap<String, String>> {
        let idx = shard_index(&UI_SHARDS, locale_id)?;
        Some(self.ui_strings[idx].get_or_init(|| {
            serde_json::from_str::<HashMap<String, String>>(UI_SHARDS[idx].1).unwrap_or_default()
        }))
    }

    pub fn resolve_display_locale(ui_locale: &str) -> DisplayLocale {
        DisplayLocaleRegistry::selected(None, ui_locale, &[])
    }

    /// Maps a UI locale tag (e.g. "en", "zh-Hans", "zh-Hant", "de-CH", "fr-CA") to one of the 36 annotation shards.
    pub fn annotation_locale(ui_locale: &str) -> &'static str {
        Self::resolve_display_locale(ui_locale).id
    }

    /// Maps any locale tag to one of the 36 supported Windows UI locales.
    pub fn windows_ui_locale(ui_locale: &str) -> &'static str {
        Self::resolve_display_locale(ui_locale).id
    }

    pub fn ui_string<'a>(&'a self, ui_locale: &str, key: &'a str) -> &'a str {
        let norm = Self::windows_ui_locale(ui_locale);
        self.ui_map(norm)
            .and_then(|m| m.get(key))
            .map(String::as_str)
            .or_else(|| self.annotation_string(ui_locale, key))
            .or_else(|| self.ui_map("en-US").and_then(|m| m.get(key)).map(String::as_str))
            .unwrap_or(key)
    }

    pub fn ui_text<'a>(&'a self, ui_locale: &str, key: &str, fallback: &'a str) -> &'a str {
        let norm = Self::windows_ui_locale(ui_locale);
        self.ui_map(norm)
            .and_then(|m| m.get(key))
            .map(String::as_str)
            .or_else(|| self.annotation_string(ui_locale, key))
            .or_else(|| self.ui_map("en-US").and_then(|m| m.get(key)).map(String::as_str))
            .unwrap_or(fallback)
    }

    pub fn annotation_string(&self, ui_locale: &str, key: &str) -> Option<&str> {
        let loc = Self::annotation_locale(ui_locale);
        self.annotation_map(loc)
            .and_then(|m| m.get(key))
            .or_else(|| self.annotation_map("en-US").and_then(|m| m.get(key)))
            .map(String::as_str)
    }

    pub fn profile_display_name(&self, profile_id: &str, ui_locale: &str) -> String {
        let key = format!("profile.{profile_id}");
        if let Some(s) = self.annotation_string(ui_locale, &key) {
            return s.to_string();
        }
        ProfileCatalog::global().get(profile_id).display_name.clone()
    }

    pub fn compact_profile_name(&self, profile_id: &str, ui_locale: &str) -> String {
        let profile = ProfileCatalog::global().get(profile_id);
        if profile.requires_qualified_display_name {
            let key = format!("profile.compact.{profile_id}");
            if let Some(s) = self.annotation_string(ui_locale, &key) {
                return s.to_string();
            }
            return profile.display_name.clone();
        }
        let full = self.profile_display_name(profile_id, ui_locale);
        let cut = [full.find('('), full.find('（')]
            .into_iter()
            .flatten()
            .min();
        match cut {
            Some(idx) => full[..idx].trim().to_string(),
            None => full,
        }
    }

    pub fn symbol_set_name(&self, symbol_set: &str, ui_locale: &str) -> String {
        let (key, fallback) = match symbol_set {
            "Special" => ("symbol.Special", "Special Symbols"),
            "Math" => ("symbol.Math", "Math Symbols"),
            "GreekSTEM" => ("symbol.GreekSTEM", "Greek Letters"),
            "Roman" => ("symbol.Roman", "Roman Numerals"),
            _ => ("symbol.Special", symbol_set),
        };
        self.ui_text(ui_locale, key, fallback).to_string()
    }

    pub fn enabled_state_label(&self, enabled: bool, ui_locale: &str) -> String {
        let (key, fallback) = if enabled {
            ("state.enabled", "On")
        } else {
            ("state.disabled", "Off")
        };
        self.ui_text(ui_locale, key, fallback).to_string()
    }

    pub fn hud_feature_banner(&self, symbol_set: &str, enabled: bool, ui_locale: &str) -> String {
        format!(
            "{} · {}",
            self.symbol_set_name(symbol_set, ui_locale),
            self.enabled_state_label(enabled, ui_locale)
        )
    }

    pub fn greek_stem_notice(&self, ui_locale: &str) -> String {
        self.annotation_string(ui_locale, "candidate.greekSTEMInputMode")
            .unwrap_or("Greek letter input mode")
            .to_string()
    }

    pub fn roman_notice(&self, ui_locale: &str) -> String {
        self.annotation_string(ui_locale, "candidate.romanInputMode")
            .unwrap_or("Roman numeral input mode")
            .to_string()
    }

    pub fn roman_caption(
        &self,
        digits: &str,
        is_ascii: bool,
        uppercase: bool,
        profile_id: &str,
        ui_locale: &str,
    ) -> String {
        let resolved_locale = Self::resolve_display_locale(ui_locale);
        let prefix = if is_ascii { "[ASCII]" } else { "[Unicode]" };
        let key = if uppercase { "candidate.roman.uppercase" } else { "candidate.roman.lowercase" };
        let fallback = if uppercase { "Uppercase Roman numeral" } else { "Lowercase Roman numeral" };
        let display_meaning = self.annotation_string(resolved_locale.id, key).unwrap_or(fallback);

        if resolved_locale.base_language == "zh" {
            let shard = match profile_id {
                "en" => Some("en-US"), "de" => Some("de-DE"), "fr" => Some("fr-FR"),
                "nl" => Some("nl-NL"), "it" => Some("it-IT"), "es" => Some("es-ES"),
                "pt" => Some("pt-PT"), "pl" => Some("pl-PL"), "cs" => Some("cs-CZ"),
                "sk" => Some("sk-SK"), "hu" => Some("hu-HU"), "ro" => Some("ro-RO"),
                "ru-Cyrl" | "ru-Cyrl-x-anglo" => Some("ru-RU"),
                "be-Cyrl" => Some("be-BY"),
                "uk-Cyrl" | "uk-Cyrl-x-kmu55" => Some("uk-UA"),
                "hr" => Some("hr-HR"), "sr-Latn" => Some("sr-Latn-RS"),
                "sr-Cyrl" => Some("sr-Cyrl-RS"), "bg-Cyrl" => Some("bg-BG"),
                "et" => Some("et-EE"), "lv" => Some("lv-LV"), "lt" => Some("lt-LT"),
                "da" => Some("da-DK"), "no" => Some("nb-NO"), "sv" => Some("sv-SE"),
                "fi" => Some("fi-FI"), "is" => Some("is-IS"), "sl" => Some("sl-SI"),
                _ => None,
            };
            if let Some(src) = shard
                .and_then(|s| self.annotation_map(s))
                .and_then(|m| m.get(key))
                .map(String::as_str)
                .filter(|s| !s.is_empty() && *s != display_meaning)
            {
                return format!("{prefix} · {src} · {display_meaning} {digits}");
            }
        }
        format!("{prefix} · {display_meaning} {digits}")
    }

    /// Exact port of macOS `PreviewSymbolRenderer` preview eligibility rules.
    pub fn preview_style_for(value: &str, profile: &LanguageProfile) -> QuotePreviewStyle {
        if profile.id == "be-Cyrl" && value == "Br" {
            return QuotePreviewStyle::BelarusianRuble;
        }
        if value == "\u{2018}"
            && profile.single_quotes.iter().any(|s| s == "\u{201A}")
            && profile.single_quotes.iter().any(|s| s == "\u{2018}")
        {
            return QuotePreviewStyle::GermanClosingSingle;
        }
        if profile.id == "nl"
            && value == "\u{2019}"
            && profile.single_quotes.iter().any(|s| s == "\u{2018}")
            && profile.single_quotes.iter().any(|s| s == "\u{2019}")
        {
            return QuotePreviewStyle::DutchClosingSingle;
        }
        QuotePreviewStyle::Native
    }

    /// Exact port of macOS `PluriKeysTypography.prefersRegionalDisplayTerm(profile:localeID:)`.
    pub fn prefers_regional_display_term(profile_base: &str, locale_id: &str) -> bool {
        matches!(
            (profile_base, locale_id),
            ("en", "en-GB")
                | ("fr", "fr-CA")
                | ("de", "de-AT")
                | ("de", "de-CH")
                | ("es", "es-419")
                | ("pt", "pt-BR")
        )
    }

    /// Exact port of macOS `PluriKeysTypography.annotation(for:profile:)`.
    pub fn typography_annotation(
        &self,
        value: &str,
        profile: &LanguageProfile,
    ) -> Option<TypographyAnnotation> {
        let base = profile.typography_base.as_str();
        let seed = native_language_seed(base);
        let key: String;
        let mut native_term: Option<String> = None;
        let mut review = TypographyReview::Pending;
        let glyph = visible_glyph(value);

        if let Some(sign) = OrthographicSign::for_output(value, &profile.id) {
            key = sign.semantic_key().to_string();
            native_term = sign.native_term(&profile.id).map(str::to_string);
            review = TypographyReview::ProductLabel;
        } else {
            match value {
                "~" => {
                    key = "spacing.tilde".to_string();
                    native_term = self
                        .native_terms
                        .product_spacing_names
                        .get(base)
                        .map(|s| s.tilde.clone());
                    review = TypographyReview::ProductLabel;
                }
                "\u{00A0}" => {
                    key = "spacing.nbsp".to_string();
                    native_term = seed.map(|s| s.nbsp.to_string());
                    review = seed.map_or(TypographyReview::Pending, |s| s.review);
                    if has_reviewed_nbsp_source(base) {
                        review = TypographyReview::Supported;
                    } else if review == TypographyReview::Supported {
                        review = TypographyReview::Draft;
                    } else if has_common_nbsp_source(base) {
                        review = TypographyReview::CommonUsage;
                    }
                }
                "\u{202F}" => {
                    key = "spacing.nnbsp".to_string();
                    match profile.id.as_str() {
                        "fr" => {
                            native_term = Some("espace fine insécable".to_string());
                            review = TypographyReview::Supported;
                        }
                        "de" => {
                            native_term = Some("schmales geschütztes Leerzeichen".to_string());
                            review = TypographyReview::CommonUsage;
                        }
                        "es" => {
                            native_term = Some("espacio fino de no separación".to_string());
                            review = TypographyReview::CommonUsage;
                        }
                        _ => {}
                    }
                }
                " " => {
                    key = "spacing.standard".to_string();
                    native_term = self
                        .native_terms
                        .product_spacing_names
                        .get(base)
                        .map(|s| s.standard.clone());
                    review = TypographyReview::ProductLabel;
                }
                "–" | "—" => {
                    key = if value == "–" {
                        "dash.en".to_string()
                    } else {
                        "dash.em".to_string()
                    };
                    if let Some(terms) = self.native_terms.localized_dash_names.get(base) {
                        native_term = Some(if value == "–" {
                            terms.en.clone()
                        } else {
                            terms.em.clone()
                        });
                        if base == "nl" || base == "be-Cyrl" {
                            review = TypographyReview::ProductLabel;
                        } else if value == "–" && (base == "es" || base == "it") {
                            native_term = Some(if base == "es" {
                                "Semirraya".to_string()
                            } else {
                                "Lineetta".to_string()
                            });
                            review = TypographyReview::ProductLabel;
                        } else {
                            review = TypographyReview::CommonUsage;
                        }
                    } else {
                        native_term = seed.map(|s| s.dash_class.to_string());
                        review = TypographyReview::Draft;
                    }
                }
                _ => {
                    if profile.double_quotes.iter().any(|q| q == value) {
                        key = quote_role(value, &profile.id, false);
                        let specific = self
                            .native_terms
                            .reviewed_punctuation_names
                            .get(base)
                            .and_then(|m| m.get(value));
                        native_term = specific
                            .cloned()
                            .or_else(|| seed.map(|s| s.quote_class.to_string()));
                        review = if specific.is_some() {
                            TypographyReview::Supported
                        } else {
                            TypographyReview::Draft
                        };
                        if review != TypographyReview::Supported {
                            if let Some(local_glyph) = self
                                .native_terms
                                .locally_named_quote_glyphs
                                .get(base)
                                .and_then(|m| m.get(value))
                            {
                                native_term = Some(local_glyph.clone());
                                review = TypographyReview::CommonUsage;
                            } else if seed.is_some() && has_quote_class_attestation(base) {
                                review = TypographyReview::CommonUsage;
                            }
                        }
                        if base == "be-Cyrl"
                            && let Some(shape) = belarusian_double_quote_shape(value)
                        {
                            native_term = Some(shape.to_string());
                            review = TypographyReview::ProductLabel;
                        }
                        if let Some(prod) = self
                            .native_terms
                            .new_profile_quote_product_names
                            .get(base)
                            .and_then(|m| m.get(value))
                        {
                            native_term = Some(prod.clone());
                            review = TypographyReview::ProductLabel;
                        }
                    } else if profile.single_quotes.iter().any(|q| q == value) {
                        key = quote_role(value, &profile.id, true);
                        let specific = self
                            .native_terms
                            .reviewed_punctuation_names
                            .get(base)
                            .and_then(|m| m.get(value));
                        native_term = specific
                            .cloned()
                            .or_else(|| seed.map(|s| s.quote_class.to_string()));
                        review = if specific.is_some() {
                            TypographyReview::Supported
                        } else {
                            TypographyReview::Draft
                        };
                        if review != TypographyReview::Supported {
                            if let Some(local_glyph) = self
                                .native_terms
                                .locally_named_quote_glyphs
                                .get(base)
                                .and_then(|m| m.get(value))
                            {
                                native_term = Some(local_glyph.clone());
                                review = TypographyReview::CommonUsage;
                            } else if seed.is_some() && has_quote_class_attestation(base) {
                                review = TypographyReview::CommonUsage;
                            }
                        }
                        if let Some(prod) = self
                            .native_terms
                            .new_profile_quote_product_names
                            .get(base)
                            .and_then(|m| m.get(value))
                        {
                            native_term = Some(prod.clone());
                            review = TypographyReview::ProductLabel;
                        }
                    } else if profile.currency.iter().any(|c| c == value) || value == "$" {
                        key = if profile.id == "be-Cyrl" && value == "Br" {
                            "currency.byn".to_string()
                        } else {
                            currency_kind(value, base).unwrap_or("currency.generic").to_string()
                        };
                        if key == "currency.byn" {
                            native_term = Some("беларускі рубель".to_string());
                            review = TypographyReview::ProductLabel;
                        }
                        if let Some(local_name) = self
                            .native_terms
                            .localized_currency_names
                            .get(base)
                            .and_then(|m| m.get(&key))
                        {
                            native_term = Some(local_name.clone());
                            review = TypographyReview::CommonUsage;
                        }
                    } else if let Some(known) = self.symbol_keys.get(value) {
                        key = known.clone();
                    } else if value.chars().count() > 1
                        || value.chars().all(|c| c.is_alphabetic())
                    {
                        return None;
                    } else {
                        key = "symbol.generic".to_string();
                    }
                }
            }
        }

        if matches!(review, TypographyReview::Pending | TypographyReview::Draft)
            && let Some(label) = self
                .universal_terms
                .get(base)
                .and_then(|m| m.get(&key))
                .filter(|s| !s.is_empty())
        {
            native_term = Some(label.clone());
            if key.starts_with("currency.")
                && key != "currency.dollarSign"
                && key != "currency.generic"
            {
                review = TypographyReview::CommonUsage;
            } else {
                review = TypographyReview::ProductLabel;
            }
        }

        if key.starts_with("quote.")
            && matches!(review, TypographyReview::Pending | TypographyReview::Draft)
            && let Some(s) = seed
            && !s.quote_class.is_empty()
        {
            native_term = Some(s.quote_class.to_string());
            review = TypographyReview::ProductLabel;
        }

        if key == "spacing.nbsp"
            && matches!(review, TypographyReview::Pending | TypographyReview::Draft)
            && let Some(s) = seed
            && !s.nbsp.is_empty()
        {
            native_term = Some(s.nbsp.to_string());
            review = TypographyReview::ProductLabel;
        }

        let code_points = value
            .chars()
            .map(|c| format!("U+{:04X}", c as u32))
            .collect::<Vec<_>>()
            .join(" ");

        Some(TypographyAnnotation {
            semantic_key: key,
            native_term: native_term.map(|s| sentence_case(&s)),
            review,
            code_points,
            visible_glyph: glyph,
        })
    }

    /// Exact port of macOS `TypographyCaptionBuilder.caption(...)` + `UILocalization.candidateAnnotation`.
    pub fn build_caption(
        &self,
        symbol: &TypographyAnnotation,
        profile: &LanguageProfile,
        ui_locale: &str,
    ) -> String {
        let resolved_locale = Self::resolve_display_locale(ui_locale);
        let lookup_key = format!("candidate.term.{}", symbol.semantic_key);
        let spacing_fallback_key = if symbol.semantic_key.starts_with("spacing.") {
            Some(format!("candidate.{}", symbol.semantic_key))
        } else {
            None
        };
        let display_meaning = self
            .annotation_string(resolved_locale.id, &lookup_key)
            .or_else(|| {
                spacing_fallback_key
                    .as_deref()
                    .and_then(|k| self.annotation_string(resolved_locale.id, k))
            })
            .unwrap_or("Special symbol");

        let prefer_regional =
            Self::prefers_regional_display_term(&profile.typography_base, resolved_locale.id);
        if prefer_regional {
            return display_meaning.to_string();
        }

        let writing_lang = match profile.id.as_str() {
            "en" => Some(("en", "en-US")),
            "de" => Some(("de", "de-DE")),
            "fr" => Some(("fr", "fr-FR")),
            "nl" => Some(("nl", "nl-NL")),
            "be-Cyrl" => Some(("be", "be-BY")),
            "cs" => Some(("cs", "cs-CZ")),
            "ru-Cyrl" | "ru-Cyrl-x-anglo" => Some(("ru", "ru-RU")),
            "uk-Cyrl" | "uk-Cyrl-x-kmu55" => Some(("uk", "uk-UA")),
            _ => None,
        };

        let source_meaning = writing_lang.and_then(|(_, shard)| {
            self.annotation_map(shard)
                .and_then(|m| m.get(&lookup_key))
                .map(String::as_str)
        });
        let same_language = writing_lang
            .is_some_and(|(w_base, _)| w_base.eq_ignore_ascii_case(resolved_locale.base_language));

        let context_sensitive = symbol.semantic_key.starts_with("quote.")
            || symbol.semantic_key.starts_with("dash.")
            || symbol.semantic_key.starts_with("spacing.");
        let native_term = if symbol.review.allows_native_term() {
            symbol.native_term.as_deref()
        } else {
            None
        };
        let source = native_term.or(if context_sensitive {
            None
        } else {
            source_meaning
        });

        let Some(src) = source.filter(|s| !s.is_empty()) else {
            return display_meaning.to_string();
        };
        if same_language {
            return src.to_string();
        }
        if src.to_lowercase() == display_meaning.to_lowercase() {
            return display_meaning.to_string();
        }
        format!("{src} · {display_meaning}")
    }

    /// Exact port of macOS `UILocalization.greekCaption` + `GreekCaptionFormatter`.
    pub fn greek_caption(&self, glyph: &str, profile_id: &str, ui_locale: &str) -> Option<String> {
        let catalog = ProfileCatalog::global();
        let native = catalog.greek_native_name(glyph, profile_id)?;
        let (_, uppercase) = catalog.greek_glyph_position(glyph)?;
        let english = catalog.greek_english_key(glyph)?;
        let resolved_locale = Self::resolve_display_locale(ui_locale);
        let chinese = resolved_locale.base_language == "zh";
        let key = format!("greek.name.{english}");
        let display = self
            .annotation_string(resolved_locale.id, &key)
            .unwrap_or(english);

        let source = if uppercase {
            capitalizing_initial(&native)
        } else {
            lowercasing_initial(&native)
        };
        let translated = if chinese {
            display.to_string()
        } else if uppercase {
            capitalizing_initial(display)
        } else {
            lowercasing_initial(display)
        };

        let mut fields = vec![source.clone()];
        if translated != source {
            fields.push(translated);
        }
        if chinese {
            fields.push(if uppercase { "大写" } else { "小写" }.to_string());
        }
        Some(fields.join(" · "))
    }

    /// Formats a candidate row matching macOS `CandidatePanelController.attributedCandidate` 1:1.
    pub fn format_candidate(
        &self,
        candidate: &InputCandidate,
        profile: &LanguageProfile,
        ui_locale: &str,
        greek_style: GreekMnemonicStyle,
    ) -> CandidateRowDisplay {
        let catalog = ProfileCatalog::global();
        let value = candidate.text.as_str();
        let preview_style = Self::preview_style_for(value, profile);

        let is_greek_candidate = catalog.is_active_greek_hint(candidate, &profile.id, greek_style);
        let (glyph, annotation) = if is_greek_candidate {
            (
                value.to_string(),
                self.greek_caption(value, &profile.id, ui_locale),
            )
        } else if let Some(sym) = self.typography_annotation(value, profile) {
            let caption = self.build_caption(&sym, profile, ui_locale);
            let is_spacing = matches!(value, "~" | " " | "\u{00A0}" | "\u{202F}");
            let label = if is_spacing {
                format!("{caption} · {}", sym.code_points)
            } else {
                caption
            };
            (sym.visible_glyph, Some(label))
        } else {
            (visible_glyph(value), None)
        };

        let shows_progressive_hint = profile.is_cyrillic
            || catalog.is_visible_latin_alias_hint(candidate, &profile.id)
            || catalog.is_visible_special_mnemonic_hint(candidate)
            || is_greek_candidate;

        let hint = if shows_progressive_hint
            && OrthographicSign::for_output(value, &profile.id).is_none()
        {
            candidate.hint.clone().filter(|h| !h.is_empty())
        } else {
            None
        };

        CandidateRowDisplay {
            glyph,
            annotation,
            hint,
            preview_style,
        }
    }
}

pub fn visible_glyph(value: &str) -> String {
    match value {
        " " => "␣".to_string(),
        "\u{00A0}" | "\u{202F}" => "⍽".to_string(),
        other => other.to_string(),
    }
}

fn sentence_case(value: &str) -> String {
    if value.is_empty() || matches!(value, "pH" | "kr" | "UTF-16") {
        return value.to_string();
    }
    capitalizing_initial(value)
}

/// Exact port of macOS `PluriKeysTypography.role(_:in:enteredFromSecondaryQuoteKey:)`.
pub fn quote_role(text: &str, profile_id: &str, entered_from_secondary_quote_key: bool) -> String {
    let is_double_glyph = matches!(text, "“" | "”" | "„" | "«" | "»");
    if is_double_glyph
        && ((profile_id == "fi" && (text == "”" || text == "»"))
            || (profile_id == "sv" && text == "”"))
    {
        return "quote.double.shared".to_string();
    }
    if profile_id == "nl" && (text == "“" || text == "‘") {
        return if text == "“" {
            "quote.double.shared".to_string()
        } else {
            "quote.single.shared".to_string()
        };
    }
    if profile_id == "be-Cyrl" && text == "“" {
        return "quote.double.shared".to_string();
    }
    if !is_double_glyph && text == "’" && (profile_id == "fi" || profile_id == "sv") {
        return "quote.single.shared".to_string();
    }
    if !is_double_glyph && text == "’" && matches!(profile_id, "fr" | "de" | "it") {
        return "quote.apostrophe".to_string();
    }

    type QuotePairSlice<'a> = &'a [(&'a str, &'a str)];
    let (primary_pairs, secondary_pairs): (QuotePairSlice<'_>, QuotePairSlice<'_>) = match profile_id {
        "nl" => (&[("“", "”"), ("„", "“")], &[("‘", "’"), ("‚", "‘")]),
        "be-Cyrl" => (&[("«", "»"), ("„", "“"), ("“", "”")], &[("‘", "’")]),
        "de" => (&[("„", "“"), ("»", "«")], &[("‚", "‘"), ("›", "‹")]),
        "cs" | "sk" => (&[("„", "“"), ("»", "«")], &[("‚", "‘")]),
        "fr" => (&[("«", "»")], &[("‹", "›")]),
        "it" | "es" | "pt" => (&[("«", "»"), ("“", "”")], &[("‘", "’")]),
        "ru-Cyrl" | "ru-Cyrl-x-anglo" => (&[("«", "»")], &[("„", "“")]),
        "uk-Cyrl" | "uk-Cyrl-x-kmu55" => (&[("«", "»")], &[]),
        "pl" | "ro" => (&[("„", "”")], &[("«", "»")]),
        "hu" => (&[("„", "”")], &[("»", "«")]),
        "hr" => (&[("„", "”")], &[]),
        "sr-Latn" | "sr-Cyrl" => (&[("„", "”")], &[]),
        "en" | "lv" | "da" => (&[("“", "”")], &[("‘", "’")]),
        "no" => (&[("«", "»")], &[("‘", "’")]),
        "is" | "sl" => (&[("„", "“")], &[("‚", "‘")]),
        "bg-Cyrl" | "lt" => (&[("„", "“"), ("„", "”")], &[("‚", "‘"), ("‘", "’")]),
        "et" => (&[("„", "“"), ("„", "”")], &[]),
        _ => (&[], &[]),
    };

    let pairs = if entered_from_secondary_quote_key {
        secondary_pairs
    } else {
        primary_pairs
    };
    let family = if is_double_glyph {
        if entered_from_secondary_quote_key {
            "quote.double.secondary"
        } else {
            "quote.double"
        }
    } else {
        "quote.single"
    };

    if pairs.iter().any(|(open, _)| *open == text) {
        format!("{family}.open")
    } else if pairs.iter().any(|(_, close)| *close == text) {
        format!("{family}.close")
    } else {
        format!("{family}.generic")
    }
}

/// Exact port of macOS `PluriKeysTypography.currencyKind(_:profile:)`.
pub fn currency_kind(value: &str, base: &str) -> Option<&'static str> {
    match value {
        "$" => Some("currency.dollarSign"),
        "£" => Some("currency.pound"),
        "€" => Some("currency.euro"),
        "Can$" | "$\u{00A0}CA" | "$ CA" | "C$" | "CA$" => Some("currency.cad"),
        "A$" | "AU$" => Some("currency.aud"),
        "CHF" => Some("currency.chf"),
        "Kč" => Some("currency.czk"),
        "zł" => Some("currency.pln"),
        "Ft" => Some("currency.huf"),
        "R$" => Some("currency.brl"),
        "lei" | "RON" => Some("currency.ron"),
        "₽" => Some("currency.rub"),
        "₴" => Some("currency.uah"),
        "₸" => Some("currency.kzt"),
        "KM" => Some("currency.bam"),
        "din." | "дин." | "RSD" => Some("currency.rsd"),
        "Rootsi kr" | "Rkr" | "skr" | "skr." => Some("currency.sek"),
        "Norra kr" | "Nkr" | "nkr" | "nkr." => Some("currency.nok"),
        "dkr" | "dkr." => Some("currency.dkk"),
        "Br" if base == "be-Cyrl" => Some("currency.byn"),
        "kr" => Some(match base {
            "sv" => "currency.sek",
            "no" | "nb" => "currency.nok",
            _ => "currency.generic",
        }),
        "kr." => Some(match base {
            "da" => "currency.dkk",
            "is" => "currency.isk",
            _ => "currency.generic",
        }),
        _ => None,
    }
}
