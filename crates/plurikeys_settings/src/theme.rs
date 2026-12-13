// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows_registry::CURRENT_USER;

pub fn color_hex(rgb: &str) -> D2D1_COLOR_F {
    let mut val = u32::from_str_radix(rgb, 16).unwrap_or(0);
    let a = if rgb.len() > 6 {
        let a = val & 0xFF;
        val >>= 8;
        a
    } else {
        255
    };
    let r = (val >> 16) & 0xFF;
    let g = (val >> 8) & 0xFF;
    let b = val & 0xFF;
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: (a as f32) / 255.0,
    }
}

/// Returns `(default_w, default_h, min_w, min_h)` in DIPs tailored to the active Windows UI
/// language's text density and horizontal expansion.
pub fn window_dimensions_for_locale(win_ui_locale: &str) -> (i32, i32, i32, i32) {
    let base = win_ui_locale.split('-').next().unwrap_or(win_ui_locale);
    match base {
        "zh" => (890, 590, 780, 520),
        "en" | "da" | "sv" | "nb" | "nl" => (950, 600, 840, 530),
        "de" | "ru" | "uk" | "be" | "bg" | "fi" | "hu" => (1080, 620, 920, 550),
        "sr" if win_ui_locale.contains("Cyrl") => (1080, 620, 920, 550),
        _ => (1010, 610, 880, 540),
    }
}

pub fn query_windows_system_locales() -> Vec<String> {
    let mut prefs = Vec::new();
    if let Ok(desktop) = CURRENT_USER.open(r"Control Panel\Desktop")
        && let Ok(preferred) = desktop.get_string("PreferredUILanguagesPending")
        && !preferred.trim().is_empty()
    {
        prefs.push(preferred.trim().to_string());
    }
    if let Ok(intl) = CURRENT_USER.open(r"Control Panel\International")
        && let Ok(locale_name) = intl.get_string("LocaleName")
        && !locale_name.trim().is_empty()
    {
        prefs.push(locale_name.trim().to_string());
    }
    if prefs.is_empty() {
        prefs.push("en-US".to_string());
    }
    prefs
}

/// High-density Windows 11 Light Fluent palette for a professional desktop utility.
#[derive(Clone, Copy)]
pub struct SettingsPalette {
    pub window_bg: D2D1_COLOR_F,
    pub sidebar_bg: D2D1_COLOR_F,
    pub card_bg: D2D1_COLOR_F,
    pub card_alt_bg: D2D1_COLOR_F,
    pub control_bg: D2D1_COLOR_F,
    pub control_hover_bg: D2D1_COLOR_F,
    pub control_pressed_bg: D2D1_COLOR_F,
    pub nav_hover_bg: D2D1_COLOR_F,
    pub nav_selected_bg: D2D1_COLOR_F,
    pub list_selected_bg: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub border_strong: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_tertiary: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_pressed: D2D1_COLOR_F,
    pub accent_text_on_fill: D2D1_COLOR_F,
    pub info_bar_bg: D2D1_COLOR_F,
    pub info_bar_border: D2D1_COLOR_F,
    pub focus_ring: D2D1_COLOR_F,
    pub status_green: D2D1_COLOR_F,
    pub profile_blue: D2D1_COLOR_F,
    pub profile_green: D2D1_COLOR_F,
}

impl SettingsPalette {
    pub fn current() -> Self {
        Self {
            window_bg: color_hex("F3F3F3FF"),
            sidebar_bg: color_hex("F3F3F3FF"),
            card_bg: color_hex("FFFFFFFF"),
            card_alt_bg: color_hex("F9F9F9FF"),
            control_bg: color_hex("FFFFFFFF"),
            control_hover_bg: color_hex("F5F5F5FF"),
            control_pressed_bg: color_hex("EAEAEAFF"),
            nav_hover_bg: color_hex("00000009"),
            nav_selected_bg: color_hex("0000000F"),
            list_selected_bg: color_hex("EBF3FCFF"),
            border: color_hex("00000018"),
            border_strong: color_hex("00000042"),
            divider: color_hex("E5E5E5FF"),
            text_primary: color_hex("1B1B1BFF"),
            text_secondary: color_hex("5C5C5CFF"),
            text_tertiary: color_hex("8A8A8AFF"),
            accent: color_hex("0067C0FF"),
            accent_hover: color_hex("1975C5FF"),
            accent_pressed: color_hex("005A9EFF"),
            accent_text_on_fill: color_hex("FFFFFFFF"),
            info_bar_bg: color_hex("F0F6FCFF"),
            info_bar_border: color_hex("C7E0F4FF"),
            focus_ring: color_hex("1B1B1BFF"),
            status_green: color_hex("107C10FF"),
            profile_blue: D2D1_COLOR_F {
                r: 0.10,
                g: 0.38,
                b: 0.56,
                a: 1.0,
            },
            profile_green: D2D1_COLOR_F {
                r: 0.11,
                g: 0.42,
                b: 0.25,
                a: 1.0,
            },
        }
    }

    pub fn current_profile_color(&self, profile_id: &str) -> D2D1_COLOR_F {
        match profile_id {
            "ru-Cyrl" | "uk-Cyrl" | "sr-Cyrl" => self.profile_blue,
            "ru-Cyrl-x-anglo" | "uk-Cyrl-x-kmu55" | "sr-Latn" => self.profile_green,
            _ => self.text_primary,
        }
    }
}
