// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::process::Command;
use std::sync::OnceLock;

use plurikeys_core::{
    CycleChoice, DisplayLocale, DisplayLocaleRegistry, EXTENDED_CHARACTERS_ID,
    ExtendedCharactersCatalog, ExtendedGuideDocument, GreekMnemonicStyle, InterfaceLanguage,
    LocalizationCatalog, PluriKeysConfig, ProfileCatalog,
};

use crate::d2d::RectF;
use crate::theme::query_windows_system_locales;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsPage {
    Languages,
    SymbolsStem,
    Guide,
    DisplayAbout,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 4] = [
        Self::Languages,
        Self::SymbolsStem,
        Self::Guide,
        Self::DisplayAbout,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            Self::Languages => "settings.page.languages",
            Self::SymbolsStem => "settings.page.symbolsStem",
            Self::Guide => "settings.page.guide",
            Self::DisplayAbout => "settings.page.displayAndAbout",
        }
    }

    /// Segoe Fluent Icons / Segoe MDL2 Assets glyphs (shared PUA codepoints across Win10/Win11).
    pub fn icon_glyph(self) -> &'static str {
        match self {
            Self::Languages => "\u{E775}",    // Globe
            Self::SymbolsStem => "\u{E948}",  // Special/Math symbol glyph
            Self::Guide => "\u{E82D}",        // Dictionary / Book
            Self::DisplayAbout => "\u{E946}", // Info
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupKind {
    GuideProfile,
    GreekGuideProfile,
    ExtendedChapter,
    ExtendedPage,
    DisplayLanguage,
    EnabledLanguageContext(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    SelectPage(SettingsPage),
    // Languages (Windows ListView model)
    SelectEnabledChoice(usize),
    ActivateChoice(CycleChoice),
    MoveChoiceUp(usize),
    MoveChoiceDown(usize),
    MoveChoiceTop(usize),
    MoveChoiceBottom(usize),
    MoveChoiceTo(usize, usize),
    RemoveChoice(usize),
    ToggleChoice(CycleChoice),
    // Symbols & STEM
    ToggleSpecial,
    ToggleMath,
    ToggleGreekStem,
    ToggleRomanNumerals,
    SetGreekStyle(GreekMnemonicStyle),
    // Input Guide
    SetGuideMode(usize),
    OpenPopup(PopupKind, i32, i32),
    SetGuideShowsHistory(bool),
    SetGuideLanguageUppercase(bool),
    SetGuideShowAllMappings(bool),
    FocusGuideSearch,
    ClearGuideSearch,
    OpenUrl(&'static str),
    SetGreekGuideStyle(GreekMnemonicStyle),
    SetGreekGuideUppercase(bool),
    StepExtendedPage(isize),
    // Display & About
    SetAboutShowReference(bool),
}

#[derive(Clone)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: UiAction,
    pub is_text_input: bool,
}

#[derive(Clone, Copy, Default)]
pub struct ScrollArea {
    pub viewport: RectF,
    pub content_height: f32,
    pub content_width: f32,
}

#[derive(Clone, Copy)]
pub struct ScrollbarGeometry {
    pub track: RectF,
    pub thumb: RectF,
    pub max_scroll: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScrollbarTarget {
    PrimaryVertical,
    SecondaryVertical,
    PrimaryHorizontal,
}

#[derive(Clone, Copy)]
pub struct ScrollbarDrag {
    pub target: ScrollbarTarget,
    pub grab_offset: f32,
}

pub fn cached_extended_guide() -> &'static ExtendedGuideDocument {
    static DOC: OnceLock<ExtendedGuideDocument> = OnceLock::new();
    DOC.get_or_init(ExtendedGuideDocument::build)
}

pub struct AppState {
    pub config: PluriKeysConfig,
    pub last_config_mtime: Option<std::time::SystemTime>,
    pub system_locales: Vec<String>,
    pub selected_page: SettingsPage,

    // Scroll offsets & draggable scrollbar geometry
    pub primary_scroll: f32,
    pub primary_scroll_x: f32,
    pub secondary_scroll: f32,
    pub primary_scroll_area: Option<ScrollArea>,
    pub secondary_scroll_area: Option<ScrollArea>,
    pub primary_scrollbar: Option<ScrollbarGeometry>,
    pub primary_hscrollbar: Option<ScrollbarGeometry>,
    pub secondary_scrollbar: Option<ScrollbarGeometry>,
    pub scrollbar_drag: Option<ScrollbarDrag>,
    pub hover_primary_scrollbar: bool,
    pub hover_primary_hscrollbar: bool,
    pub hover_secondary_scrollbar: bool,

    // Hit regions & Windows PC interaction states
    pub hit_regions: Vec<HitRegion>,
    pub hover_index: Option<usize>,
    pub pressed_action: Option<UiAction>,
    pub focused_index: Option<usize>,

    // Languages ListView selection & drag-and-drop reordering
    pub selected_enabled_idx: Option<usize>,
    pub enabled_row_rects: Vec<(usize, RectF)>,
    pub drag_source_idx: Option<usize>,
    pub drag_start_y: f32,
    pub drag_active: bool,
    pub drag_insert_idx: Option<usize>,

    // Read-only Input Guide state
    pub guide_mode: usize, // 0 = Language/Extended, 1 = Greek, 2 = Math, 3 = Special
    pub guide_selection_tag: usize, // 0..30 = LanguageProfile, 30 = Extended Characters
    pub guide_shows_history: bool,
    pub guide_language_uppercase: bool,
    pub guide_show_all_mappings: bool,
    pub guide_search_text: String,
    pub guide_search_focused: bool,
    pub guide_greek_profile_tag: usize,
    pub guide_greek_style_override: Option<GreekMnemonicStyle>,
    pub guide_greek_uppercase: bool,
    pub extended_guide_chapter_index: usize,
    pub extended_guide_page_index: usize,

    // Display & About state
    pub about_shows_reference: bool,
    pub about_did_init_locale: Option<String>,
}

impl AppState {
    pub fn new() -> Self {
        let system_locales = query_windows_system_locales();
        let config = PluriKeysConfig::load();
        let last_config_mtime = PluriKeysConfig::config_mtime();
        let mut s = Self {
            config,
            last_config_mtime,
            system_locales,
            selected_page: SettingsPage::Languages,
            primary_scroll: 0.0,
            primary_scroll_x: 0.0,
            secondary_scroll: 0.0,
            primary_scroll_area: None,
            secondary_scroll_area: None,
            primary_scrollbar: None,
            primary_hscrollbar: None,
            secondary_scrollbar: None,
            scrollbar_drag: None,
            hover_primary_scrollbar: false,
            hover_primary_hscrollbar: false,
            hover_secondary_scrollbar: false,
            hit_regions: Vec::with_capacity(96),
            hover_index: None,
            pressed_action: None,
            focused_index: None,
            selected_enabled_idx: Some(0),
            enabled_row_rects: Vec::new(),
            drag_source_idx: None,
            drag_start_y: 0.0,
            drag_active: false,
            drag_insert_idx: None,
            guide_mode: 0,
            guide_selection_tag: 0,
            guide_shows_history: false,
            guide_language_uppercase: false,
            guide_show_all_mappings: false,
            guide_search_text: String::new(),
            guide_search_focused: false,
            guide_greek_profile_tag: 0,
            guide_greek_style_override: None,
            guide_greek_uppercase: false,
            extended_guide_chapter_index: 0,
            extended_guide_page_index: 0,
            about_shows_reference: false,
            about_did_init_locale: None,
        };
        s.init_guide_defaults();
        s.sync_selected_enabled_to_active();
        s
    }

    pub fn display_locale(&self) -> DisplayLocale {
        self.config.resolved_display_locale(&self.system_locales)
    }

    pub fn locale_id(&self) -> &'static str {
        self.display_locale().id
    }

    pub fn windows_ui_locale(&self) -> &'static str {
        LocalizationCatalog::windows_ui_locale(self.locale_id())
    }

    pub fn is_extended_active(&self) -> bool {
        self.config.active_language == EXTENDED_CHARACTERS_ID
            && self.config.extended_characters_enabled
    }

    pub fn ui_text<'a>(&self, key: &str, fallback: &'a str) -> &'a str {
        LocalizationCatalog::global().ui_text(self.locale_id(), key, fallback)
    }

    pub fn window_title(&self) -> String {
        self.ui_text("settings.title", "PluriKeys Settings")
            .to_string()
    }

    pub fn choice_full_name(&self, choice: &CycleChoice) -> String {
        let loc = self.locale_id();
        match choice {
            CycleChoice::Language(id) => {
                LocalizationCatalog::global().profile_display_name(id, loc)
            }
            CycleChoice::Extended => ExtendedCharactersCatalog::global().display_name(loc),
        }
    }

    pub fn choice_compact_name(&self, choice: &CycleChoice) -> String {
        let loc = self.locale_id();
        match choice {
            CycleChoice::Language(id) => {
                LocalizationCatalog::global().compact_profile_name(id, loc)
            }
            CycleChoice::Extended => ExtendedCharactersCatalog::global().compact_display_name(loc),
        }
    }

    pub fn sync_selected_enabled_to_active(&mut self) {
        let choices = self.config.ordered_cycle_choices();
        if choices.is_empty() {
            self.selected_enabled_idx = None;
            return;
        }
        if let Some(idx) = self.selected_enabled_idx
            && idx < choices.len()
        {
            return;
        }
        let active_idx = choices
            .iter()
            .position(|c| c.id() == self.config.active_language)
            .unwrap_or(0);
        self.selected_enabled_idx = Some(active_idx);
    }

    pub fn init_guide_defaults(&mut self) {
        let profiles = &ProfileCatalog::global().profiles;
        if self.is_extended_active() {
            self.guide_selection_tag = profiles.len();
        } else if let Some(idx) = profiles
            .iter()
            .position(|p| p.id == self.config.active_language)
        {
            self.guide_selection_tag = idx;
            self.guide_greek_profile_tag = idx;
        }
    }

    pub fn save_config(&mut self) {
        self.config.normalize();
        let _ = self.config.save();
        self.last_config_mtime = PluriKeysConfig::config_mtime();
        self.sync_selected_enabled_to_active();
    }

    pub fn poll_config_if_changed(&mut self) {
        let current = PluriKeysConfig::config_mtime();
        if current.is_some() && current != self.last_config_mtime {
            let disk = PluriKeysConfig::load();
            self.last_config_mtime = PluriKeysConfig::config_mtime();
            if disk != self.config {
                self.config = disk;
                self.sync_selected_enabled_to_active();
            }
        }
    }

    pub fn reload_if_changed_on_disk(&mut self) {
        self.system_locales = query_windows_system_locales();
        self.poll_config_if_changed();
    }

    pub fn register_hit(
        &mut self,
        rect: RectF,
        action: UiAction,
        is_text_input: bool,
    ) -> (bool, bool, bool) {
        let idx = self.hit_regions.len();
        let pressed = self.pressed_action.as_ref() == Some(&action);
        let focused = self.focused_index == Some(idx);
        self.hit_regions.push(HitRegion {
            rect,
            action,
            is_text_input,
        });
        let hovered = self.hover_index == Some(idx);
        (hovered, pressed, focused)
    }

    pub fn cancel_drag(&mut self) {
        self.drag_source_idx = None;
        self.drag_active = false;
        self.drag_insert_idx = None;
    }

    pub fn clamp_scrolls(&mut self) {
        if let Some(area) = self.primary_scroll_area {
            let max_s = (area.content_height - area.viewport.height()).max(0.0);
            self.primary_scroll = self.primary_scroll.clamp(0.0, max_s);
            let max_x = (area.content_width - area.viewport.width()).max(0.0);
            self.primary_scroll_x = self.primary_scroll_x.clamp(0.0, max_x);
        } else {
            self.primary_scroll = 0.0;
            self.primary_scroll_x = 0.0;
        }
        if let Some(area) = self.secondary_scroll_area {
            let max_s = (area.content_height - area.viewport.height()).max(0.0);
            self.secondary_scroll = self.secondary_scroll.clamp(0.0, max_s);
        } else {
            self.secondary_scroll = 0.0;
        }
    }

    pub fn scroll_active_by(&mut self, delta: f32) -> bool {
        if let Some(pri) = self.primary_scroll_area {
            let max_s = (pri.content_height - pri.viewport.height()).max(0.0);
            let next = (self.primary_scroll + delta).clamp(0.0, max_s);
            if (next - self.primary_scroll).abs() > 0.1 {
                self.primary_scroll = next;
                return true;
            }
        }
        false
    }

    pub fn scroll_active_x_by(&mut self, delta: f32) -> bool {
        if let Some(pri) = self.primary_scroll_area {
            let max_x = (pri.content_width - pri.viewport.width()).max(0.0);
            let next = (self.primary_scroll_x + delta).clamp(0.0, max_x);
            if (next - self.primary_scroll_x).abs() > 0.1 {
                self.primary_scroll_x = next;
                return true;
            }
        }
        false
    }

    pub fn on_hwheel(&mut self, dip_x: f32, dip_y: f32, wheel_delta: i16) -> bool {
        let step = (wheel_delta as f32 / 120.0) * 64.0;
        if let Some(pri) = self.primary_scroll_area
            && (pri.viewport.contains(dip_x, dip_y) || self.secondary_scroll_area.is_none())
        {
            let max_x = (pri.content_width - pri.viewport.width()).max(0.0);
            let next = (self.primary_scroll_x + step).clamp(0.0, max_x);
            if (next - self.primary_scroll_x).abs() > 0.1 {
                self.primary_scroll_x = next;
                return true;
            }
        }
        false
    }

    pub fn scroll_active_to(&mut self, target: f32) -> bool {
        if let Some(pri) = self.primary_scroll_area {
            let max_s = (pri.content_height - pri.viewport.height()).max(0.0);
            let next = target.clamp(0.0, max_s);
            if (next - self.primary_scroll).abs() > 0.1 {
                self.primary_scroll = next;
                return true;
            }
        }
        false
    }

    pub fn on_wheel(&mut self, dip_x: f32, dip_y: f32, wheel_delta: i16) -> bool {
        let step = -(wheel_delta as f32 / 120.0) * 48.0;
        if let Some(sec) = self.secondary_scroll_area
            && sec.viewport.contains(dip_x, dip_y)
        {
            let max_s = (sec.content_height - sec.viewport.height()).max(0.0);
            let next = (self.secondary_scroll + step).clamp(0.0, max_s);
            if (next - self.secondary_scroll).abs() > 0.1 {
                self.secondary_scroll = next;
                return true;
            }
            return false;
        }
        if let Some(pri) = self.primary_scroll_area
            && (pri.viewport.contains(dip_x, dip_y) || self.secondary_scroll_area.is_none())
        {
            let max_s = (pri.content_height - pri.viewport.height()).max(0.0);
            let next = (self.primary_scroll + step).clamp(0.0, max_s);
            if (next - self.primary_scroll).abs() > 0.1 {
                self.primary_scroll = next;
                return true;
            }
        }
        false
    }

    pub fn dispatch(&mut self, action: UiAction) -> Option<(PopupKind, i32, i32)> {
        match action {
            UiAction::SelectPage(page) => {
                if page != self.selected_page {
                    self.selected_page = page;
                    self.primary_scroll = 0.0;
                    self.primary_scroll_x = 0.0;
                    self.secondary_scroll = 0.0;
                    self.guide_search_focused = false;
                    self.focused_index = None;
                    self.cancel_drag();
                    if page == SettingsPage::Guide {
                        self.init_guide_defaults();
                        self.guide_greek_style_override = None;
                    }
                }
            }
            UiAction::SelectEnabledChoice(idx) => {
                let count = self.config.ordered_cycle_choices().len();
                if idx < count {
                    self.selected_enabled_idx = Some(idx);
                }
            }
            UiAction::ActivateChoice(choice) => {
                match choice {
                    CycleChoice::Language(ref id) => {
                        self.config.active_language = id.clone();
                    }
                    CycleChoice::Extended => {
                        self.config.extended_characters_enabled = true;
                        self.config.active_language = EXTENDED_CHARACTERS_ID.to_string();
                    }
                }
                self.save_config();
                let choices = self.config.ordered_cycle_choices();
                if let Some(idx) = choices.iter().position(|c| c == &choice) {
                    self.selected_enabled_idx = Some(idx);
                }
            }
            UiAction::MoveChoiceUp(idx) => {
                if idx > 0 && self.config.move_choice(idx, idx - 1) {
                    self.selected_enabled_idx = Some(idx - 1);
                    self.save_config();
                }
            }
            UiAction::MoveChoiceDown(idx) => {
                let count = self.config.ordered_cycle_choices().len();
                if idx + 1 < count && self.config.move_choice(idx, idx + 1) {
                    self.selected_enabled_idx = Some(idx + 1);
                    self.save_config();
                }
            }
            UiAction::MoveChoiceTop(idx) => {
                if idx > 0 && self.config.move_choice(idx, 0) {
                    self.selected_enabled_idx = Some(0);
                    self.save_config();
                }
            }
            UiAction::MoveChoiceBottom(idx) => {
                let count = self.config.ordered_cycle_choices().len();
                if idx + 1 < count && self.config.move_choice(idx, count - 1) {
                    self.selected_enabled_idx = Some(count - 1);
                    self.save_config();
                }
            }
            UiAction::MoveChoiceTo(from, to) => {
                let count = self.config.ordered_cycle_choices().len();
                if from < count && to < count && from != to && self.config.move_choice(from, to) {
                    self.selected_enabled_idx = Some(to);
                    self.save_config();
                }
            }
            UiAction::RemoveChoice(idx) => {
                let choices = self.config.ordered_cycle_choices();
                if choices.len() > 1
                    && let Some(c) = choices.get(idx).cloned()
                    && self.config.toggle_choice(c)
                {
                    let next_len = self.config.ordered_cycle_choices().len();
                    self.selected_enabled_idx = if next_len == 0 {
                        None
                    } else {
                        Some(idx.min(next_len - 1))
                    };
                    self.save_config();
                }
            }
            UiAction::ToggleChoice(choice) => {
                let was_enabled = self.config.ordered_cycle_choices().contains(&choice);
                if self.config.toggle_choice(choice.clone()) {
                    self.save_config();
                    if !was_enabled {
                        let choices = self.config.ordered_cycle_choices();
                        if let Some(pos) = choices.iter().position(|c| c == &choice) {
                            self.selected_enabled_idx = Some(pos);
                        }
                    }
                }
            }
            UiAction::ToggleSpecial => {
                if !self.is_extended_active() {
                    self.config.special_enabled = !self.config.special_enabled;
                    self.save_config();
                }
            }
            UiAction::ToggleMath => {
                if !self.is_extended_active() {
                    self.config.math_enabled = !self.config.math_enabled;
                    self.save_config();
                }
            }
            UiAction::ToggleGreekStem => {
                if !self.is_extended_active() {
                    self.config.greek_stem_enabled = !self.config.greek_stem_enabled;
                    self.save_config();
                }
            }
            UiAction::ToggleRomanNumerals => {
                if !self.is_extended_active() {
                    self.config.roman_numerals_enabled = !self.config.roman_numerals_enabled;
                    self.save_config();
                }
            }
            UiAction::SetGreekStyle(style) => {
                if !self.is_extended_active() && self.config.active_language != "en" {
                    self.config.greek_mnemonic_style = style;
                    self.save_config();
                }
            }
            UiAction::SetGuideMode(mode) => {
                let m = mode.min(4);
                if m != self.guide_mode {
                    if m == 1 {
                        let profiles = &ProfileCatalog::global().profiles;
                        if let Some(idx) = profiles
                            .iter()
                            .position(|p| p.id == self.config.active_language)
                        {
                            self.guide_greek_profile_tag = idx;
                        }
                        self.guide_greek_style_override = None;
                    }
                    self.guide_mode = m;
                    self.guide_search_focused = false;
                    self.primary_scroll = 0.0;
                    self.primary_scroll_x = 0.0;
                }
            }
            UiAction::OpenPopup(kind, x, y) => {
                self.guide_search_focused = false;
                return Some((kind, x, y));
            }
            UiAction::SetGuideShowsHistory(hist) => {
                self.guide_shows_history = hist;
                self.guide_search_focused = false;
                self.primary_scroll = 0.0;
                self.primary_scroll_x = 0.0;
            }
            UiAction::SetGuideLanguageUppercase(upper) => {
                self.guide_language_uppercase = upper;
                self.primary_scroll = 0.0;
                self.primary_scroll_x = 0.0;
            }
            UiAction::SetGuideShowAllMappings(all) => {
                self.guide_show_all_mappings = all;
                self.primary_scroll = 0.0;
                self.primary_scroll_x = 0.0;
            }
            UiAction::FocusGuideSearch => {
                self.guide_search_focused = true;
            }
            UiAction::ClearGuideSearch => {
                self.guide_search_text.clear();
                self.guide_search_focused = true;
                self.primary_scroll = 0.0;
                self.primary_scroll_x = 0.0;
            }
            UiAction::OpenUrl(url) => {
                let _ = Command::new("explorer.exe").arg(url).spawn();
            }
            UiAction::SetGreekGuideStyle(style) => {
                self.guide_greek_style_override = Some(style);
            }
            UiAction::SetGreekGuideUppercase(upper) => {
                self.guide_greek_uppercase = upper;
                self.primary_scroll = 0.0;
                self.primary_scroll_x = 0.0;
            }
            UiAction::StepExtendedPage(delta) => {
                let page_cnt = self.extended_chapter_page_count();
                let cur = self.extended_guide_page_index as isize;
                let next = (cur + delta).clamp(0, (page_cnt.saturating_sub(1)) as isize) as usize;
                if next != self.extended_guide_page_index {
                    self.extended_guide_page_index = next;
                    self.primary_scroll = 0.0;
                    self.primary_scroll_x = 0.0;
                }
            }
            UiAction::SetAboutShowReference(show_ref) => {
                self.about_shows_reference = show_ref;
                self.primary_scroll = 0.0;
                self.primary_scroll_x = 0.0;
            }
        }
        None
    }

    pub fn extended_chapter_page_count(&self) -> usize {
        let doc = cached_extended_guide();
        let Some(chap) = doc.chapters.get(self.extended_guide_chapter_index) else {
            return 1;
        };
        chap.rows.len().div_ceil(40).max(1)
    }

    pub fn display_language_menu_items(&self) -> Vec<(String, String, bool)> {
        let mut out = Vec::with_capacity(36);
        let sys_label = self
            .ui_text("uiLanguage.system", "Follow System")
            .to_string();
        out.push(("system".to_string(), sys_label, false));

        let mut prev_base: Option<&str> = None;
        for loc in DisplayLocaleRegistry::ALL {
            let sep = prev_base.is_some_and(|b| b != loc.base_language);
            out.push((loc.id.to_string(), loc.native_name.to_string(), sep));
            prev_base = Some(loc.base_language);
        }
        out
    }

    pub fn current_display_language_selection_id(&self) -> String {
        if let Some(ref pid) = self.config.precise_display_locale
            && DisplayLocaleRegistry::find(pid).is_some()
        {
            return pid.clone();
        }
        if self.config.ui_locale.eq_ignore_ascii_case("system") || self.config.ui_locale.is_empty()
        {
            return "system".to_string();
        }
        if let Some(loc) = DisplayLocaleRegistry::find(&self.config.ui_locale) {
            return loc.id.to_string();
        }
        InterfaceLanguage::from_tag(&self.config.ui_locale)
            .default_locale_id()
            .unwrap_or("system")
            .to_string()
    }
}
