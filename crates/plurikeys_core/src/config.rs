// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::profile::ProfileCatalog;
use crate::shortcut::ShortcutPreferences;

pub const EXTENDED_CHARACTERS_ID: &str = "extended-characters";

/// Built-in executable basenames that bypass native TSF write sessions by default.
/// Kept empty now that PluriKeys adheres strictly to composition-scoped TSF edit
/// sessions (users can still opt specific hosts into direct Win32 delivery via
/// `direct_commit_hosts` in `config.toml`).
pub const BUILTIN_DIRECT_COMMIT_HOSTS: [&str; 0] = [];

/// Built-in office executable basenames where PluriKeys tags committed TSF
/// text (including ordinary printable Latin characters via lightweight
/// controlled TSF commit) with `GUID_PROP_LANGID` matching the active writing
/// profile. This prevents CJK-slot East Asian font fallback and enables
/// per-language proofing in Microsoft Office, WPS Office, and LibreOffice
/// without altering native passthrough in browsers, terminals, games, or
/// Adobe Acrobat.
pub const BUILTIN_LANGID_TAG_HOSTS: [&str; 9] = [
    "winword.exe",
    "outlook.exe",
    "powerpnt.exe",
    "onenote.exe",
    "excel.exe",
    "wps.exe",
    "wpp.exe",
    "et.exe",
    "soffice.bin",
];

/// Maps each of the 30 PluriKeys writing profile IDs to its canonical Windows
/// `LANGID` (MS-LCID) for TSF `GUID_PROP_LANGID` text tagging.
pub fn windows_langid_for_profile(profile_id: &str) -> u16 {
    match profile_id {
        "en" => 0x0409,                            // English (United States)
        "de" => 0x0407,                            // German (Germany)
        "fr" => 0x040C,                            // French (France)
        "nl" => 0x0413,                            // Dutch (Netherlands)
        "it" => 0x0410,                            // Italian (Italy)
        "es" => 0x0C0A,                            // Spanish (Spain, Modern Sort)
        "pt" => 0x0816,                            // Portuguese (Portugal)
        "pl" => 0x0415,                            // Polish (Poland)
        "cs" => 0x0405,                            // Czech (Czech Republic)
        "sk" => 0x041B,                            // Slovak (Slovakia)
        "hu" => 0x040E,                            // Hungarian (Hungary)
        "ro" => 0x0418,                            // Romanian (Romania)
        "ru-Cyrl" | "ru-Cyrl-x-anglo" => 0x0419,   // Russian (Russia)
        "be-Cyrl" => 0x0423,                       // Belarusian (Belarus)
        "uk-Cyrl" | "uk-Cyrl-x-kmu55" => 0x0422,   // Ukrainian (Ukraine)
        "hr" => 0x041A,                            // Croatian (Croatia)
        "sr-Latn" => 0x241A,                       // Serbian (Latin, Serbia)
        "sr-Cyrl" => 0x281A,                       // Serbian (Cyrillic, Serbia)
        "bg-Cyrl" => 0x0402,                       // Bulgarian (Bulgaria)
        "et" => 0x0425,                            // Estonian (Estonia)
        "lv" => 0x0426,                            // Latvian (Latvia)
        "lt" => 0x0427,                            // Lithuanian (Lithuania)
        "da" => 0x0406,                            // Danish (Denmark)
        "no" => 0x0414,                            // Norwegian Bokmål (Norway)
        "sv" => 0x041D,                            // Swedish (Sweden)
        "fi" => 0x040B,                            // Finnish (Finland)
        "is" => 0x040F,                            // Icelandic (Iceland)
        "sl" => 0x0424,                            // Slovenian (Slovenia)
        _ => 0x0409,                               // Extended Characters / fallback -> en-US
    }
}

fn normalize_host_list(hosts: &mut Vec<String>) {
    let mut host_seen = HashSet::new();
    let mut cleaned = Vec::with_capacity(hosts.len());
    for raw in hosts.drain(..) {
        let base = raw
            .trim()
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !base.is_empty() && host_seen.insert(base.clone()) {
            cleaned.push(base);
        }
    }
    *hosts = cleaned;
}

fn matches_host_list(exe_name_or_path: &str, builtins: &[&str], custom: &[String]) -> bool {
    let base = exe_name_or_path
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if base.is_empty() {
        return false;
    }
    let stem = base.strip_suffix(".exe").unwrap_or(&base);
    let matches_entry = |entry: &str| {
        let e = entry
            .trim()
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let e_stem = e.strip_suffix(".exe").unwrap_or(&e);
        !e_stem.is_empty() && (e == base || e_stem == stem)
    };
    builtins.iter().any(|h| matches_entry(h)) || custom.iter().any(|h| matches_entry(h))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum GreekMnemonicStyle {
    #[default]
    English,
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InterfaceLanguage {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "zh-Hans")]
    SimplifiedChinese,
    #[serde(rename = "zh-Hant")]
    TraditionalChinese,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "cs")]
    Czech,
}

impl InterfaceLanguage {
    pub const ALL: [InterfaceLanguage; 8] = [
        Self::System,
        Self::SimplifiedChinese,
        Self::TraditionalChinese,
        Self::English,
        Self::French,
        Self::German,
        Self::Russian,
        Self::Czech,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::SimplifiedChinese => "zh-Hans",
            Self::TraditionalChinese => "zh-Hant",
            Self::English => "en",
            Self::French => "fr",
            Self::German => "de",
            Self::Russian => "ru",
            Self::Czech => "cs",
        }
    }

    pub fn default_locale_id(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            Self::SimplifiedChinese => Some("zh-Hans"),
            Self::TraditionalChinese => Some("zh-Hant"),
            Self::English => Some("en-US"),
            Self::French => Some("fr-FR"),
            Self::German => Some("de-DE"),
            Self::Russian => Some("ru-RU"),
            Self::Czech => Some("cs-CZ"),
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag.trim() {
            "" | "system" | "System" => Self::System,
            "zh" | "zh-Hans" | "zh-CN" | "zh-SG" => Self::SimplifiedChinese,
            "zh-Hant" | "zh-TW" | "zh-HK" | "zh-MO" => Self::TraditionalChinese,
            "en" | "en-US" | "en-GB" => Self::English,
            "fr" | "fr-FR" | "fr-CA" => Self::French,
            "de" | "de-DE" | "de-AT" | "de-CH" => Self::German,
            "ru" | "ru-RU" => Self::Russian,
            "cs" | "cs-CZ" => Self::Czech,
            _ => Self::System,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayLocale {
    pub id: &'static str,
    pub native_name: &'static str,
    pub base_language: &'static str,
}

pub struct DisplayLocaleRegistry;

impl DisplayLocaleRegistry {
    /// All 36 display/annotation locales (35 from macOS `DisplayLocale.swift` + `zh-Hant`).
    pub const ALL: [DisplayLocale; 36] = [
        DisplayLocale { id: "zh-Hans", native_name: "简体中文", base_language: "zh" },
        DisplayLocale { id: "zh-Hant", native_name: "繁體中文", base_language: "zh" },
        DisplayLocale { id: "en-US", native_name: "English (United States)", base_language: "en" },
        DisplayLocale { id: "en-GB", native_name: "English (United Kingdom)", base_language: "en" },
        DisplayLocale { id: "fr-FR", native_name: "Français (France)", base_language: "fr" },
        DisplayLocale { id: "fr-CA", native_name: "Français (Canada)", base_language: "fr" },
        DisplayLocale { id: "de-DE", native_name: "Deutsch (Deutschland)", base_language: "de" },
        DisplayLocale { id: "de-AT", native_name: "Deutsch (Österreich)", base_language: "de" },
        DisplayLocale { id: "de-CH", native_name: "Deutsch (Schweiz)", base_language: "de" },
        DisplayLocale { id: "nl-NL", native_name: "Nederlands (Nederland)", base_language: "nl" },
        DisplayLocale { id: "cs-CZ", native_name: "Čeština", base_language: "cs" },
        DisplayLocale { id: "ru-RU", native_name: "Русский", base_language: "ru" },
        DisplayLocale { id: "be-BY", native_name: "Беларуская (Беларусь)", base_language: "be" },
        DisplayLocale { id: "es-ES", native_name: "Español (España)", base_language: "es" },
        DisplayLocale { id: "es-419", native_name: "Español (Latinoamérica)", base_language: "es" },
        DisplayLocale { id: "pt-PT", native_name: "Português (Portugal)", base_language: "pt" },
        DisplayLocale { id: "pt-BR", native_name: "Português (Brasil)", base_language: "pt" },
        DisplayLocale { id: "it-IT", native_name: "Italiano", base_language: "it" },
        DisplayLocale { id: "pl-PL", native_name: "Polski", base_language: "pl" },
        DisplayLocale { id: "sk-SK", native_name: "Slovenčina", base_language: "sk" },
        DisplayLocale { id: "hu-HU", native_name: "Magyar", base_language: "hu" },
        DisplayLocale { id: "ro-RO", native_name: "Română", base_language: "ro" },
        DisplayLocale { id: "sl-SI", native_name: "Slovenščina", base_language: "sl" },
        DisplayLocale { id: "hr-HR", native_name: "Hrvatski", base_language: "hr" },
        DisplayLocale { id: "sr-Cyrl-RS", native_name: "Српски (ћирилица)", base_language: "sr" },
        DisplayLocale { id: "sr-Latn-RS", native_name: "Srpski (latinica)", base_language: "sr" },
        DisplayLocale { id: "bg-BG", native_name: "Български", base_language: "bg" },
        DisplayLocale { id: "uk-UA", native_name: "Українська", base_language: "uk" },
        DisplayLocale { id: "fi-FI", native_name: "Suomi", base_language: "fi" },
        DisplayLocale { id: "sv-SE", native_name: "Svenska", base_language: "sv" },
        DisplayLocale { id: "da-DK", native_name: "Dansk", base_language: "da" },
        DisplayLocale { id: "nb-NO", native_name: "Norsk bokmål", base_language: "nb" },
        DisplayLocale { id: "is-IS", native_name: "Íslenska", base_language: "is" },
        DisplayLocale { id: "et-EE", native_name: "Eesti", base_language: "et" },
        DisplayLocale { id: "lv-LV", native_name: "Latviešu", base_language: "lv" },
        DisplayLocale { id: "lt-LT", native_name: "Lietuvių", base_language: "lt" },
    ];

    pub fn find(id: &str) -> Option<DisplayLocale> {
        Self::ALL
            .into_iter()
            .find(|loc| loc.id.eq_ignore_ascii_case(id))
    }

    /// Matches a BCP-47 preference tag to one of the 36 supported display locales,
    /// mapping `zh-Hant`/`zh-TW`/`zh-HK`/`zh-MO` to region-agnostic `zh-Hant` and
    /// `zh-Hans`/`zh-CN`/`zh-SG` to region-agnostic `zh-Hans`.
    pub fn matching(preference: &str) -> Option<DisplayLocale> {
        let cleaned = preference.replace('_', "-").to_ascii_lowercase();
        let parts: Vec<&str> = cleaned.split('-').filter(|s| !s.is_empty()).collect();
        let &base = parts.first()?;

        for loc in Self::ALL {
            let low = loc.id.to_ascii_lowercase();
            if cleaned == low || cleaned.starts_with(&format!("{low}-")) {
                return Some(loc);
            }
        }

        let has = |sub: &str| parts.contains(&sub);
        match base {
            "zh" => {
                if has("hant") || has("tw") || has("hk") || has("mo") {
                    Self::find("zh-Hant")
                } else {
                    Self::find("zh-Hans")
                }
            }
            "sr" => Self::find(if has("latn") { "sr-Latn-RS" } else { "sr-Cyrl-RS" }),
            "no" | "nb" => Self::find("nb-NO"),
            "es" => Self::find(if parts[1..].contains(&"es") { "es-ES" } else { "es-419" }),
            "pt" => Self::find(if has("br") { "pt-BR" } else { "pt-PT" }),
            "en" => Self::find(if has("gb") { "en-GB" } else { "en-US" }),
            "de" => Self::find(if has("at") {
                "de-AT"
            } else if has("ch") {
                "de-CH"
            } else {
                "de-DE"
            }),
            "fr" => Self::find(if has("ca") { "fr-CA" } else { "fr-FR" }),
            _ => Self::ALL.into_iter().find(|loc| loc.base_language == base),
        }
    }

    pub fn resolve(preferences: &[String]) -> DisplayLocale {
        for pref in preferences {
            if let Some(hit) = Self::matching(pref) {
                return hit;
            }
        }
        Self::find("en-US").unwrap()
    }

    pub fn selected(
        precise_id: Option<&str>,
        ui_locale_setting: &str,
        system_preferences: &[String],
    ) -> DisplayLocale {
        if let Some(pid) = precise_id
            && let Some(loc) = Self::find(pid)
        {
            return loc;
        }
        if !ui_locale_setting.is_empty() && !ui_locale_setting.eq_ignore_ascii_case("system") {
            if let Some(loc) = Self::find(ui_locale_setting) {
                return loc;
            }
            let lang = InterfaceLanguage::from_tag(ui_locale_setting);
            if let Some(def_id) = lang.default_locale_id()
                && let Some(loc) = Self::find(def_id)
            {
                return loc;
            }
            if let Some(loc) = Self::matching(ui_locale_setting) {
                return loc;
            }
        }
        Self::resolve(system_preferences)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CycleChoice {
    Language(String),
    Extended,
}

impl CycleChoice {
    pub fn id(&self) -> &str {
        match self {
            Self::Language(id) => id.as_str(),
            Self::Extended => EXTENDED_CHARACTERS_ID,
        }
    }

    /// Returns all 31 selectable configurations in canonical order (30 languages + Extended Characters).
    pub fn all_choices() -> Vec<CycleChoice> {
        let mut out: Vec<CycleChoice> = ProfileCatalog::global()
            .profiles
            .iter()
            .map(|p| CycleChoice::Language(p.id.clone()))
            .collect();
        out.push(CycleChoice::Extended);
        out
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluriKeysConfig {
    /// Active language profile ID (e.g. "en", "fr", "de", "ru-Cyrl", or "extended-characters").
    pub active_language: String,
    /// Ordered list of enabled language profile IDs cycled by Ctrl+Shift.
    pub enabled_languages: Vec<String>,
    /// Independent overlay toggles (matching macOS `InputSettings` opt-in defaults).
    pub special_enabled: bool,
    pub math_enabled: bool,
    pub greek_stem_enabled: bool,
    #[serde(default = "default_true")]
    pub roman_numerals_enabled: bool,
    /// Extended Characters configuration & position in the cycle list.
    pub extended_characters_enabled: bool,
    pub extended_characters_position: usize,
    pub extended_characters_hidden_fallback: Option<String>,
    /// Mnemonic naming style for GreekSTEM (`\alpha` vs localized native names).
    pub greek_mnemonic_style: GreekMnemonicStyle,
    /// UI locale ("system", "zh-Hans", "zh-Hant", "en", "fr", "de", "ru", "cs", or any 36 precise locale ID).
    pub ui_locale: String,
    /// Optional precise 36-locale shard ID (e.g. "de-CH", "fr-CA", "en-GB", "es-419", "pt-BR").
    pub precise_display_locale: Option<String>,
    /// Enable Windows-idiomatic `Ctrl + Shift` tap-on-release language cycling.
    pub ctrl_shift_enabled: bool,
    /// Optional user-defined custom shortcuts for language switching and module toggles.
    pub shortcuts: ShortcutPreferences,
    /// Show bottom-right Fluent HUD when switching languages or toggling overlays.
    pub show_hud: bool,
    /// Font family used in the Fluent candidate list and HUD.
    pub font_family: String,
    /// Base glyph font size in DIPs for the candidate list.
    pub font_size: f32,
    /// Optional user-configured host executable names (e.g. `["legacyapp.exe"]`)
    /// that bypass TSF `TF_ES_READWRITE` sessions and receive committed text
    /// directly via Win32 Unicode character injection (`WM_CHAR` / `SendInput`),
    /// in addition to `BUILTIN_DIRECT_COMMIT_HOSTS` (`acrobat.exe`, `acrord32.exe`).
    #[serde(default, alias = "no_tsf_write_hosts", skip_serializing_if = "Vec::is_empty")]
    pub direct_commit_hosts: Vec<String>,
    /// Optional additional host executable names (e.g. `["wordpad.exe"]`) that
    /// opt into `GUID_PROP_LANGID` text-language tagging and controlled Latin
    /// commit, in addition to `BUILTIN_LANGID_TAG_HOSTS` (Microsoft Office,
    /// WPS Office, and LibreOffice).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub langid_tag_hosts: Vec<String>,
}

impl Default for PluriKeysConfig {
    fn default() -> Self {
        Self {
            active_language: "en".to_string(),
            enabled_languages: vec!["en".to_string()],
            special_enabled: false,
            math_enabled: false,
            greek_stem_enabled: false,
            roman_numerals_enabled: true,
            extended_characters_enabled: false,
            extended_characters_position: 0,
            extended_characters_hidden_fallback: None,
            greek_mnemonic_style: GreekMnemonicStyle::English,
            ui_locale: "system".to_string(),
            precise_display_locale: None,
            ctrl_shift_enabled: true,
            shortcuts: ShortcutPreferences::default(),
            show_hud: true,
            font_family: "Segoe UI".to_string(),
            font_size: 16.0,
            direct_commit_hosts: Vec::new(),
            langid_tag_hosts: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfigSource {
    Primary,
    Registry,
    LowIntegrity,
}

impl PluriKeysConfig {
    /// Exact port of macOS `InputSettings.normalize()` + `ExtendedCharactersSelection`.
    pub fn normalize(&mut self) {
        let catalog = ProfileCatalog::global();
        let mut seen = HashSet::new();
        self.enabled_languages.retain(|id| {
            id != EXTENDED_CHARACTERS_ID && catalog.contains(id) && seen.insert(id.clone())
        });
        if self.enabled_languages.is_empty() {
            self.enabled_languages.push("en".to_string());
        }
        self.extended_characters_position = self
            .extended_characters_position
            .min(self.enabled_languages.len());

        if !self.extended_characters_enabled {
            self.extended_characters_hidden_fallback = None;
            if self.active_language == EXTENDED_CHARACTERS_ID {
                self.active_language = self.enabled_languages[0].clone();
            }
        }

        if let Some(ref hidden) = self.extended_characters_hidden_fallback
            && !self.enabled_languages.contains(hidden)
        {
            self.extended_characters_hidden_fallback = None;
        }

        if self.active_language != EXTENDED_CHARACTERS_ID {
            let visible = self.visible_languages();
            if !visible.iter().any(|id| id == &self.active_language) {
                if let Some(first_vis) = visible.first() {
                    self.active_language = (*first_vis).to_string();
                } else if self.extended_characters_enabled {
                    self.active_language = EXTENDED_CHARACTERS_ID.to_string();
                } else {
                    self.active_language = self.enabled_languages[0].clone();
                }
            }
        }

        if self.font_family.trim().is_empty() {
            self.font_family = "Segoe UI".to_string();
        }
        if !(10.0..=48.0).contains(&self.font_size) {
            self.font_size = 16.0;
        }

        normalize_host_list(&mut self.direct_commit_hosts);
        normalize_host_list(&mut self.langid_tag_hosts);
    }

    /// Returns `true` if `exe_name_or_path` matches either `BUILTIN_DIRECT_COMMIT_HOSTS`
    /// or any user-configured entry in `direct_commit_hosts`
    /// (case-insensitive, matching both `"foo.exe"` and stem `"foo"`).
    pub fn prefers_direct_commit(&self, exe_name_or_path: &str) -> bool {
        matches_host_list(
            exe_name_or_path,
            &BUILTIN_DIRECT_COMMIT_HOSTS,
            &self.direct_commit_hosts,
        )
    }

    /// Returns `true` if `exe_name_or_path` matches either `BUILTIN_LANGID_TAG_HOSTS`
    /// (Microsoft Office, WPS Office, LibreOffice) or any user-configured entry in
    /// `langid_tag_hosts`.
    pub fn prefers_langid_tagging(&self, exe_name_or_path: &str) -> bool {
        matches_host_list(
            exe_name_or_path,
            &BUILTIN_LANGID_TAG_HOSTS,
            &self.langid_tag_hosts,
        )
    }

    pub fn effective_greek_mnemonic_style(&self, profile_id: &str) -> GreekMnemonicStyle {
        if profile_id == "en" {
            GreekMnemonicStyle::English
        } else {
            self.greek_mnemonic_style
        }
    }

    pub fn visible_languages(&self) -> Vec<&str> {
        self.enabled_languages
            .iter()
            .map(String::as_str)
            .filter(|&id| self.extended_characters_hidden_fallback.as_deref() != Some(id))
            .collect()
    }

    /// Exact port of macOS `ExtendedCharactersSelection.orderedVisible(_:)`.
    pub fn ordered_cycle_choices(&self) -> Vec<CycleChoice> {
        let mut result: Vec<CycleChoice> = self
            .visible_languages()
            .into_iter()
            .map(|s| CycleChoice::Language(s.to_string()))
            .collect();
        if self.extended_characters_enabled {
            let pos = self.extended_characters_position.min(result.len());
            result.insert(pos, CycleChoice::Extended);
        }
        if result.is_empty() {
            result.push(CycleChoice::Language("en".to_string()));
        }
        result
    }

    /// Applies a reordered or toggled visible choice list (1..=31 items) back onto `PluriKeysConfig`,
    /// preserving `extended_characters_position` and `extended_characters_hidden_fallback` 1:1
    /// with macOS `LanguageConfigurationController.swift`.
    pub fn apply_ordered_choices(&mut self, choices: Vec<CycleChoice>) -> bool {
        let catalog = ProfileCatalog::global();
        let mut deduped: Vec<CycleChoice> = Vec::with_capacity(choices.len());
        for c in choices {
            match &c {
                CycleChoice::Language(id) if !catalog.contains(id) => continue,
                _ => {}
            }
            if !deduped.contains(&c) {
                deduped.push(c);
            }
        }
        if deduped.is_empty() {
            return false;
        }

        let ext_pos = deduped.iter().position(|c| *c == CycleChoice::Extended);
        let langs: Vec<String> = deduped
            .into_iter()
            .filter_map(|c| match c {
                CycleChoice::Language(id) => Some(id),
                CycleChoice::Extended => None,
            })
            .collect();

        if !langs.is_empty() {
            self.enabled_languages = langs;
            self.extended_characters_hidden_fallback = None;
            if let Some(pos) = ext_pos {
                self.extended_characters_enabled = true;
                self.extended_characters_position = pos;
            } else {
                self.extended_characters_enabled = false;
                self.extended_characters_position = 0;
            }
        } else if ext_pos.is_some() {
            // Only Extended Characters remains enabled: hide fallback language just like macOS!
            let fallback = self
                .enabled_languages
                .first()
                .cloned()
                .unwrap_or_else(|| "en".to_string());
            self.enabled_languages = vec![fallback.clone()];
            self.extended_characters_hidden_fallback = Some(fallback);
            self.extended_characters_enabled = true;
            self.extended_characters_position = 0;
            self.active_language = EXTENDED_CHARACTERS_ID.to_string();
        } else {
            return false;
        }

        self.normalize();
        true
    }

    /// Toggles enablement of a single `CycleChoice` (returns `false` when attempting to remove the last enabled item).
    pub fn toggle_choice(&mut self, choice: CycleChoice) -> bool {
        let mut current = self.ordered_cycle_choices();
        if let Some(pos) = current.iter().position(|c| *c == choice) {
            if current.len() <= 1 {
                return false;
            }
            current.remove(pos);
        } else {
            current.push(choice);
        }
        self.apply_ordered_choices(current)
    }

    /// Moves an enabled item from `from_idx` to `to_idx` in the ordered cycle list.
    pub fn move_choice(&mut self, from_idx: usize, to_idx: usize) -> bool {
        let mut current = self.ordered_cycle_choices();
        if from_idx >= current.len() || to_idx >= current.len() || from_idx == to_idx {
            return false;
        }
        let item = current.remove(from_idx);
        current.insert(to_idx, item);
        self.apply_ordered_choices(current)
    }

    /// Sets the Display Language selection (`"system"` or any of the 36 `DisplayLocaleRegistry` IDs),
    /// matching macOS `SettingsWindowController.changeDisplayLanguage`.
    pub fn set_display_language_selection(&mut self, selection_id: &str) {
        if selection_id.eq_ignore_ascii_case("system") || selection_id.trim().is_empty() {
            self.ui_locale = "system".to_string();
            self.precise_display_locale = None;
        } else if let Some(loc) = DisplayLocaleRegistry::find(selection_id) {
            let iface = InterfaceLanguage::from_tag(loc.id);
            self.ui_locale = if iface == InterfaceLanguage::System {
                loc.id.to_string()
            } else {
                iface.code().to_string()
            };
            self.precise_display_locale = Some(loc.id.to_string());
        }
    }

    /// Returns the active ordered cycle IDs (enabled visible languages + Extended Characters at its configured position).
    pub fn cycle_list(&self) -> Vec<String> {
        self.ordered_cycle_choices()
            .into_iter()
            .map(|c| c.id().to_string())
            .collect()
    }

    pub fn resolved_display_locale(&self, system_preferences: &[String]) -> DisplayLocale {
        DisplayLocaleRegistry::selected(
            self.precise_display_locale.as_deref(),
            &self.ui_locale,
            system_preferences,
        )
    }

    /// Secondary low-integrity mirror path (`%USERPROFILE%\AppData\LocalLow\PluriKeys\config.toml`)
    /// readable by sandboxed / Protected Mode hosts (such as Adobe Acrobat) that block `AppData\Roaming`.
    pub fn low_integrity_config_path() -> Option<PathBuf> {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return Some(
                PathBuf::from(profile)
                    .join("AppData")
                    .join("LocalLow")
                    .join("PluriKeys")
                    .join("config.toml"),
            );
        }
        let appdata = std::env::var_os("APPDATA")?;
        let appdata_root = PathBuf::from(appdata).parent()?.to_path_buf();
        Some(appdata_root.join("LocalLow").join("PluriKeys").join("config.toml"))
    }

    #[cfg(windows)]
    fn read_registry_mirror() -> Option<String> {
        let key = windows_registry::CURRENT_USER.open(r"Software\PluriKeys").ok()?;
        let text = key.get_string("ConfigToml").ok()?;
        (!text.trim().is_empty()).then_some(text)
    }

    #[cfg(not(windows))]
    fn read_registry_mirror() -> Option<String> {
        None
    }

    #[cfg(windows)]
    fn read_registry_rev_time() -> Option<std::time::SystemTime> {
        let key = windows_registry::CURRENT_USER.open(r"Software\PluriKeys").ok()?;
        let rev_str = key.get_string("ConfigRevMs").ok()?;
        let ms = rev_str.trim().parse::<u64>().ok()?;
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms))
    }

    #[cfg(not(windows))]
    fn read_registry_rev_time() -> Option<std::time::SystemTime> {
        None
    }

    #[cfg(windows)]
    fn write_registry_mirror(text: &str) {
        if let Ok(key) = windows_registry::CURRENT_USER.create(r"Software\PluriKeys") {
            let _ = key.set_string("ConfigToml", text);
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(1);
            let _ = key.set_string("ConfigRevMs", ms.to_string());
        }
    }

    #[cfg(not(windows))]
    fn write_registry_mirror(_text: &str) {}

    fn write_atomic_file(path: &PathBuf, text: &str) -> std::io::Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = path.with_extension(format!("{}.{}.toml.tmp", std::process::id(), seq));
        if fs::write(&tmp_path, text).is_ok() {
            let mut renamed = false;
            for attempt in 0..3 {
                if fs::rename(&tmp_path, path).is_ok() {
                    renamed = true;
                    break;
                }
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
            if !renamed {
                let _ = fs::remove_file(&tmp_path);
                fs::write(path, text)?;
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            fs::write(path, text)?;
        }
        Ok(())
    }

    fn sync_sandbox_mirrors(text: &str) {
        Self::write_registry_mirror(text);
        if let Some(low_path) = Self::low_integrity_config_path() {
            let _ = Self::write_atomic_file(&low_path, text);
        }
    }

    /// Compares the stored sandbox mirror against canonical `clean_toml` (never
    /// raw `config.toml` text) so hand-edited comments, whitespace, or key
    /// ordering do not cause endless mirror rewrites across processes.
    fn should_sync_sandbox_mirror(mirror_text: Option<&str>, clean_toml: &str) -> bool {
        mirror_text != Some(clean_toml)
    }

    /// Returns the revision timestamp of the HKCU registry mirror without
    /// touching the filesystem (safe for AppContainer / SearchHost / SecureMode).
    pub fn registry_mtime() -> Option<std::time::SystemTime> {
        Self::read_registry_rev_time()
    }

    /// Loads configuration strictly from the HKCU registry mirror without any
    /// filesystem read or write (safe for AppContainer / SearchHost / SecureMode).
    pub fn load_registry_only() -> Option<Self> {
        let text = Self::read_registry_mirror()?;
        let mut parsed = toml::from_str::<Self>(&text).ok()?;
        parsed.normalize();
        Some(parsed)
    }

    pub fn config_mtime() -> Option<std::time::SystemTime> {
        let file_mtime = Self::config_path()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        let reg_mtime = Self::read_registry_rev_time();
        let low_mtime = Self::low_integrity_config_path()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());

        // Take the newest timestamp across primary file and sandbox mirrors so
        // language switches inside sandboxed hosts propagate back to desktop hosts.
        [file_mtime, reg_mtime, low_mtime]
            .into_iter()
            .flatten()
            .max()
    }

    pub fn config_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join("PluriKeys").join("config.toml"))
    }

    fn pick_newest_source(
        candidates: &[(ConfigSource, Option<std::time::SystemTime>)],
    ) -> Option<ConfigSource> {
        let mut best: Option<(ConfigSource, Option<std::time::SystemTime>)> = None;
        for &(src, mtime) in candidates {
            let replace = match best {
                None => true,
                Some((_, best_t)) => match (mtime, best_t) {
                    (Some(t), Some(bt)) => t > bt,
                    (Some(_), None) => true,
                    _ => false,
                },
            };
            if replace {
                best = Some((src, mtime));
            }
        }
        best.map(|(src, _)| src)
    }

    #[inline(never)]
    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };

        let mut primary_not_found = false;
        let mut primary_malformed = false;
        let primary_candidate: Option<(Option<std::time::SystemTime>, Self)> =
            match fs::read_to_string(&path) {
                Ok(text) => match toml::from_str::<Self>(&text) {
                    Ok(mut parsed) => {
                        parsed.normalize();
                        let mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
                        Some((mtime, parsed))
                    }
                    Err(_) => {
                        // Preserve any hand-edited malformed config.toml in a sibling
                        // backup before falling back so subsequent Ctrl+Shift saves never
                        // silently destroy user edits.
                        if !text.trim().is_empty() {
                            let bak_path = path.with_extension("toml.corrupt.bak");
                            let _ = fs::write(&bak_path, &text);
                        }
                        primary_malformed = true;
                        None
                    }
                },
                Err(err) => {
                    primary_not_found = err.kind() == std::io::ErrorKind::NotFound;
                    None
                }
            };

        let reg_text = Self::read_registry_mirror();
        let reg_candidate: Option<(Option<std::time::SystemTime>, Self)> = reg_text
            .as_deref()
            .and_then(|text| toml::from_str::<Self>(text).ok())
            .map(|mut cfg| {
                cfg.normalize();
                (Self::read_registry_rev_time(), cfg)
            });

        let low_path = Self::low_integrity_config_path();
        let low_text = low_path
            .as_ref()
            .and_then(|lp| fs::read_to_string(lp).ok());
        let low_candidate: Option<(Option<std::time::SystemTime>, Self)> = low_text
            .as_deref()
            .and_then(|text| toml::from_str::<Self>(text).ok())
            .map(|mut cfg| {
                cfg.normalize();
                let mtime = low_path
                    .as_ref()
                    .and_then(|lp| fs::metadata(lp).ok())
                    .and_then(|m| m.modified().ok());
                (mtime, cfg)
            });

        let mut sources = Vec::with_capacity(3);
        if let Some((mtime, _)) = &primary_candidate {
            sources.push((ConfigSource::Primary, *mtime));
        }
        if let Some((mtime, _)) = &reg_candidate {
            sources.push((ConfigSource::Registry, *mtime));
        }
        if let Some((mtime, _)) = &low_candidate {
            sources.push((ConfigSource::LowIntegrity, *mtime));
        }

        match Self::pick_newest_source(&sources) {
            Some(ConfigSource::Primary) => {
                let (_, cfg) = primary_candidate.unwrap();
                // Keep sandbox-readable mirrors in sync when primary is newest.
                // Compare against `clean_toml` (not raw `text`) so hand-edited comments,
                // whitespace, or key ordering in `config.toml` do not re-trigger mirror writes.
                if let Ok(clean_toml) = toml::to_string_pretty(&cfg)
                    && Self::should_sync_sandbox_mirror(reg_text.as_deref(), &clean_toml)
                {
                    Self::sync_sandbox_mirrors(&clean_toml);
                }
                cfg
            }
            Some(ConfigSource::Registry) => {
                let (_, cfg) = reg_candidate.unwrap();
                if let Ok(clean_toml) = toml::to_string_pretty(&cfg) {
                    if primary_candidate.as_ref().is_some_and(|(_, p)| p != &cfg) {
                        let _ = Self::write_atomic_file(&path, &clean_toml);
                    }
                    if let Some(lp) = &low_path
                        && Self::should_sync_sandbox_mirror(low_text.as_deref(), &clean_toml)
                    {
                        let _ = Self::write_atomic_file(lp, &clean_toml);
                    }
                }
                cfg
            }
            Some(ConfigSource::LowIntegrity) => {
                let (_, cfg) = low_candidate.unwrap();
                if let Ok(clean_toml) = toml::to_string_pretty(&cfg) {
                    if primary_candidate.as_ref().is_some_and(|(_, p)| p != &cfg) {
                        let _ = Self::write_atomic_file(&path, &clean_toml);
                    }
                    if Self::should_sync_sandbox_mirror(reg_text.as_deref(), &clean_toml) {
                        Self::write_registry_mirror(&clean_toml);
                    }
                }
                cfg
            }
            None => {
                let mut cfg = Self::default();
                cfg.normalize();
                // Only initialize config.toml on genuine first-run NotFound; never write inside sandboxes.
                if primary_not_found && !primary_malformed {
                    let _ = cfg.save();
                }
                cfg
            }
        }
    }

    /// Atomically persists `config.toml` via sibling `.tmp` rename (with direct-write fallback)
    /// and always mirrors it to `HKCU\Software\PluriKeys` and `AppData\LocalLow\PluriKeys\config.toml`
    /// even when `AppData\Roaming` is blocked inside a sandboxed host.
    pub fn save(&self) -> std::io::Result<()> {
        let mut normalized = self.clone();
        normalized.normalize();
        let Ok(text) = toml::to_string_pretty(&normalized) else {
            return Ok(());
        };
        // Always update sandbox mirrors regardless of whether AppData\Roaming is writable.
        Self::sync_sandbox_mirrors(&text);
        if let Some(path) = Self::config_path() {
            Self::write_atomic_file(&path, &text)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_direct_commit_matches_builtins_and_custom_hosts() {
        let mut cfg = PluriKeysConfig::default();
        assert!(!cfg.prefers_direct_commit("Acrobat.exe"));
        assert!(!cfg.prefers_direct_commit(r"C:\Program Files\Adobe\Acrobat DC\Acrobat\Acrobat.exe"));
        assert!(!cfg.prefers_direct_commit("acrord32.exe"));
        assert!(!cfg.prefers_direct_commit("notepad.exe"));

        let parsed: PluriKeysConfig = toml::from_str(
            r#"
            active_language = "de"
            ctrl_shift_enabled = false
            show_hud = false
            no_tsf_write_hosts = ["C:\\Games\\MyCustomHost.EXE", "legacyeditor"]
            "#,
        )
        .expect("parse custom direct commit hosts");
        cfg = parsed;
        cfg.normalize();
        assert!(!cfg.ctrl_shift_enabled);
        assert!(!cfg.show_hud);
        assert_eq!(cfg.direct_commit_hosts, vec!["mycustomhost.exe", "legacyeditor"]);
        assert!(cfg.prefers_direct_commit("MyCustomHost.exe"));
        assert!(cfg.prefers_direct_commit("legacyeditor.exe"));
        assert!(!cfg.prefers_direct_commit("Acrobat.exe"));
    }

    #[test]
    fn prefers_langid_tagging_matches_office_builtins_and_custom_hosts() {
        let mut cfg = PluriKeysConfig::default();
        assert!(cfg.prefers_langid_tagging("WINWORD.EXE"));
        assert!(cfg.prefers_langid_tagging(r"C:\Program Files\Microsoft Office\root\Office16\OUTLOOK.EXE"));
        assert!(cfg.prefers_langid_tagging("wps.exe"));
        assert!(cfg.prefers_langid_tagging(r"C:\Program Files\LibreOffice\program\soffice.bin"));
        assert!(!cfg.prefers_langid_tagging("Acrobat.exe"));
        assert!(!cfg.prefers_langid_tagging("chrome.exe"));
        assert!(!cfg.prefers_langid_tagging("notepad.exe"));

        let parsed: PluriKeysConfig = toml::from_str(
            r#"
            langid_tag_hosts = ["C:\\Program Files\\Windows NT\\Accessories\\wordpad.exe", "CustomWriter"]
            "#,
        )
        .expect("parse custom langid tag hosts");
        cfg = parsed;
        cfg.normalize();
        assert_eq!(cfg.langid_tag_hosts, vec!["wordpad.exe", "customwriter"]);
        assert!(cfg.prefers_langid_tagging("wordpad.exe"));
        assert!(cfg.prefers_langid_tagging("CustomWriter.exe"));
        assert!(cfg.prefers_langid_tagging("winword.exe"));
        assert!(!cfg.prefers_langid_tagging("Acrobat.exe"));
    }

    #[test]
    fn windows_langid_covers_all_thirty_profiles() {
        let catalog = ProfileCatalog::global();
        assert_eq!(catalog.profiles.len(), 30);
        for profile in &catalog.profiles {
            let langid = windows_langid_for_profile(&profile.id);
            assert_ne!(langid, 0, "profile {} must map to a valid LANGID", profile.id);
        }
        assert_eq!(windows_langid_for_profile("en"), 0x0409);
        assert_eq!(windows_langid_for_profile("de"), 0x0407);
        assert_eq!(windows_langid_for_profile("fr"), 0x040C);
        assert_eq!(windows_langid_for_profile("ru-Cyrl"), 0x0419);
        assert_eq!(windows_langid_for_profile("ru-Cyrl-x-anglo"), 0x0419);
        assert_eq!(windows_langid_for_profile("uk-Cyrl"), 0x0422);
        assert_eq!(windows_langid_for_profile("uk-Cyrl-x-kmu55"), 0x0422);
        assert_eq!(windows_langid_for_profile("sr-Latn"), 0x241A);
        assert_eq!(windows_langid_for_profile("sr-Cyrl"), 0x281A);
        assert_eq!(windows_langid_for_profile(EXTENDED_CHARACTERS_ID), 0x0409);
    }

    #[test]
    fn sandbox_mirror_sync_skips_when_canonical_toml_matches() {
        let hand_edited_toml = r#"
# user comment
active_language = "de"
ctrl_shift_enabled = false
"#;
        let mut cfg: PluriKeysConfig = toml::from_str(hand_edited_toml).expect("parse hand-edited toml");
        cfg.normalize();
        let clean_toml = toml::to_string_pretty(&cfg).expect("serialize clean toml");

        // First load (no mirror yet) or stale mirror should trigger sync.
        assert!(PluriKeysConfig::should_sync_sandbox_mirror(None, &clean_toml));
        assert!(PluriKeysConfig::should_sync_sandbox_mirror(
            Some("active_language = \"en\"\n"),
            &clean_toml
        ));
        // Subsequent loads with the synced canonical mirror must NOT re-trigger writes,
        // even though `hand_edited_toml != clean_toml`.
        assert_ne!(hand_edited_toml, clean_toml);
        assert!(!PluriKeysConfig::should_sync_sandbox_mirror(Some(&clean_toml), &clean_toml));
    }

    #[test]
    fn newest_source_arbitration_prefers_newer_sandbox_mirror_over_stale_primary() {
        let t1 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(100);
        let t2 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(200);

        // Sandbox mirror updated more recently than primary -> mirror wins.
        assert_eq!(
            PluriKeysConfig::pick_newest_source(&[
                (ConfigSource::Primary, Some(t1)),
                (ConfigSource::Registry, Some(t2)),
                (ConfigSource::LowIntegrity, Some(t1)),
            ]),
            Some(ConfigSource::Registry)
        );
        assert_eq!(
            PluriKeysConfig::pick_newest_source(&[
                (ConfigSource::Primary, Some(t1)),
                (ConfigSource::LowIntegrity, Some(t2)),
            ]),
            Some(ConfigSource::LowIntegrity)
        );
        // Equal timestamps keep Primary precedence.
        assert_eq!(
            PluriKeysConfig::pick_newest_source(&[
                (ConfigSource::Primary, Some(t2)),
                (ConfigSource::Registry, Some(t2)),
            ]),
            Some(ConfigSource::Primary)
        );
    }
}
