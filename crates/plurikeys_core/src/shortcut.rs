// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use serde::{Deserialize, Serialize};

/// Five user-configurable shortcut actions matching macOS `ShortcutAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShortcutAction {
    NextLanguage,
    PreviousLanguage,
    ToggleSpecial,
    ToggleMath,
    ToggleGreekStem,
}

impl ShortcutAction {
    pub const ALL: [ShortcutAction; 5] = [
        Self::NextLanguage,
        Self::PreviousLanguage,
        Self::ToggleSpecial,
        Self::ToggleMath,
        Self::ToggleGreekStem,
    ];

    pub fn localization_key(self) -> &'static str {
        match self {
            Self::NextLanguage => "shortcut.nextLanguage",
            Self::PreviousLanguage => "shortcut.previousLanguage",
            Self::ToggleSpecial => "shortcut.toggleSpecial",
            Self::ToggleMath => "shortcut.toggleMath",
            Self::ToggleGreekStem => "shortcut.toggleGreekSTEM",
        }
    }
}

/// Windows Virtual-Key + modifier mask shortcut binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub vk: u16,
    pub modifiers: u8,
}

impl ShortcutBinding {
    pub const SHIFT: u8 = 1 << 0;
    pub const CTRL: u8 = 1 << 1;
    pub const ALT: u8 = 1 << 2;
    pub const WIN: u8 = 1 << 3;

    pub const fn new(vk: u16, modifiers: u8) -> Self {
        Self { vk, modifiers }
    }

    pub fn modifier_mask(shift: bool, ctrl: bool, alt: bool, win: bool) -> u8 {
        let mut mask = 0u8;
        if shift {
            mask |= Self::SHIFT;
        }
        if ctrl {
            mask |= Self::CTRL;
        }
        if alt {
            mask |= Self::ALT;
        }
        if win {
            mask |= Self::WIN;
        }
        mask
    }

    pub fn matches(self, vk: u16, shift: bool, ctrl: bool, alt: bool, win: bool) -> bool {
        self.vk == vk && self.modifiers == Self::modifier_mask(shift, ctrl, alt, win)
    }

    pub fn display_string(self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers & Self::WIN != 0 {
            parts.push("Win".to_string());
        }
        if self.modifiers & Self::CTRL != 0 {
            parts.push("Ctrl".to_string());
        }
        if self.modifiers & Self::ALT != 0 {
            parts.push("Alt".to_string());
        }
        if self.modifiers & Self::SHIFT != 0 {
            parts.push("Shift".to_string());
        }
        parts.push(Self::vk_display_name(self.vk));
        parts.join("+")
    }

    pub fn vk_display_name(vk: u16) -> String {
        match vk {
            0x26 => "↑".to_string(),
            0x28 => "↓".to_string(),
            0x25 => "←".to_string(),
            0x27 => "→".to_string(),
            0x0D => "Enter".to_string(),
            0x20 => "Space".to_string(),
            0x09 => "Tab".to_string(),
            0x1B => "Esc".to_string(),
            0x08 => "Backspace".to_string(),
            0x2E => "Del".to_string(),
            0x21 => "PgUp".to_string(),
            0x22 => "PgDn".to_string(),
            0x24 => "Home".to_string(),
            0x23 => "End".to_string(),
            0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
            0x70..=0x87 => format!("F{}", vk - 0x6F),
            0xBA => ";".to_string(),
            0xBB => "=".to_string(),
            0xBC => ",".to_string(),
            0xBD => "-".to_string(),
            0xBE => ".".to_string(),
            0xBF => "/".to_string(),
            0xC0 => "`".to_string(),
            0xDB => "[".to_string(),
            0xDC => "\\".to_string(),
            0xDD => "]".to_string(),
            0xDE => "'".to_string(),
            other => format!("VK_{other:02X}"),
        }
    }
}

/// Optional custom global/TSF shortcuts. On Windows, only `Ctrl+Shift` tap-on-release is active
/// by default so module toggles never hijack IDE or browser shortcuts unless opted into.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutPreferences {
    pub next_language: Option<ShortcutBinding>,
    pub previous_language: Option<ShortcutBinding>,
    pub toggle_special: Option<ShortcutBinding>,
    pub toggle_math: Option<ShortcutBinding>,
    pub toggle_greek_stem: Option<ShortcutBinding>,
}

impl ShortcutPreferences {
    pub fn binding(&self, action: ShortcutAction) -> Option<ShortcutBinding> {
        match action {
            ShortcutAction::NextLanguage => self.next_language,
            ShortcutAction::PreviousLanguage => self.previous_language,
            ShortcutAction::ToggleSpecial => self.toggle_special,
            ShortcutAction::ToggleMath => self.toggle_math,
            ShortcutAction::ToggleGreekStem => self.toggle_greek_stem,
        }
    }

    pub fn set(&mut self, action: ShortcutAction, binding: Option<ShortcutBinding>) {
        match action {
            ShortcutAction::NextLanguage => self.next_language = binding,
            ShortcutAction::PreviousLanguage => self.previous_language = binding,
            ShortcutAction::ToggleSpecial => self.toggle_special = binding,
            ShortcutAction::ToggleMath => self.toggle_math = binding,
            ShortcutAction::ToggleGreekStem => self.toggle_greek_stem = binding,
        }
    }

    pub fn match_event(
        &self,
        vk: u16,
        shift: bool,
        ctrl: bool,
        alt: bool,
        win: bool,
    ) -> Option<ShortcutAction> {
        ShortcutAction::ALL
            .into_iter()
            .find(|&action| self.binding(action).is_some_and(|b| b.matches(vk, shift, ctrl, alt, win)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutValidationError {
    MissingModifier,
    ModifierOnlyKey,
    ReservedByWindows,
    AltGrConflict,
    DuplicateAction(ShortcutAction),
}

impl ShortcutValidationError {
    pub fn localization_key(&self) -> &'static str {
        match self {
            Self::MissingModifier | Self::ModifierOnlyKey => "shortcut.error.modifier",
            Self::ReservedByWindows | Self::AltGrConflict => "shortcut.error.system",
            Self::DuplicateAction(_) => "shortcut.error.conflict",
        }
    }
}

pub struct ShortcutValidator;

impl ShortcutValidator {
    pub fn is_modifier_vk(vk: u16) -> bool {
        matches!(
            vk,
            0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 // Shift, Ctrl, Alt, LWin, RWin
        )
    }

    pub fn validate(
        candidate: ShortcutBinding,
        target_action: ShortcutAction,
        prefs: &ShortcutPreferences,
    ) -> Result<(), ShortcutValidationError> {
        if Self::is_modifier_vk(candidate.vk) {
            return Err(ShortcutValidationError::ModifierOnlyKey);
        }
        if candidate.modifiers == 0 {
            return Err(ShortcutValidationError::MissingModifier);
        }

        let shift = candidate.modifiers & ShortcutBinding::SHIFT != 0;
        let ctrl = candidate.modifiers & ShortcutBinding::CTRL != 0;
        let alt = candidate.modifiers & ShortcutBinding::ALT != 0;
        let win = candidate.modifiers & ShortcutBinding::WIN != 0;

        // Reject bare Shift + printable key (normal typing!)
        if candidate.modifiers == ShortcutBinding::SHIFT
            && matches!(candidate.vk, 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xDF)
        {
            return Err(ShortcutValidationError::MissingModifier);
        }

        // Ctrl + Alt without Win equals AltGr on European layouts
        if ctrl && alt && !shift && !win && matches!(candidate.vk, 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xDF) {
            return Err(ShortcutValidationError::AltGrConflict);
        }

        // Windows system-reserved chords: Win+Space, Win+L, Alt+Tab, Alt+F4, Ctrl+Esc, Ctrl+Shift+Esc, Ctrl+Alt+Del
        if (win && candidate.vk == 0x20)
            || (win && !ctrl && !alt && !shift && candidate.vk == 0x4C)
            || (alt && !ctrl && !win && (candidate.vk == 0x09 || candidate.vk == 0x73))
            || (ctrl && !alt && !win && candidate.vk == 0x1B)
            || (ctrl && alt && candidate.vk == 0x2E)
        {
            return Err(ShortcutValidationError::ReservedByWindows);
        }

        for other in ShortcutAction::ALL {
            if other != target_action && prefs.binding(other) == Some(candidate) {
                return Err(ShortcutValidationError::DuplicateAction(other));
            }
        }

        Ok(())
    }
}
