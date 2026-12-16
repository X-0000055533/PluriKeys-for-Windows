// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! COM CLSIDs, TSF profile/attribute/UIElement GUIDs, and resource/command IDs.

use windows_core::GUID;

/// Primary COM CLSID for the PluriKeys TSF Text Input Processor.
pub(crate) const CLSID_PLURIKEYS_TIP: GUID =
    GUID::from_u128(0x6D3A8F12_4E7B_4C91_9A2D_1F8B5C3E7A01);

/// Display attribute GUID for active composition preedit underline.
pub(crate) const GUID_DISPLAY_ATTR_PREEDIT: GUID =
    GUID::from_u128(0xA7C34E10_5B21_48F4_9D3C_8E1A2B4F5C11);

/// UIElement GUID for the UILess candidate list exposed to games & screen readers.
pub(crate) const GUID_UIELEMENT_CANDIDATE_LIST: GUID =
    GUID::from_u128(0xB8D45F21_6C32_49E5_8E4D_9F2B3C506D22);

/// Language bar button GUIDs.
pub(crate) const GUID_LANGBAR_LANG_BTN: GUID =
    GUID::from_u128(0xD4A1F089_B5E2_4308_8194_86FC23A5EB08);
pub(crate) const GUID_LANGBAR_MENU_BTN: GUID =
    GUID::from_u128(0xE5B2019A_C6F3_4419_92A5_970D34B6FC09);

// Embedded resource IDs (must match tip/rc/resource.h)
#[allow(dead_code)]
pub(crate) const IDI_MAIN: u16 = 101;
pub(crate) const IDI_MAIN_LIGHT: u16 = 102;
pub(crate) const IDI_MAIN_DARK: u16 = 103;
pub(crate) const IDI_CONFIG: u16 = 104;

// Dynamic menu command IDs
pub(crate) const CMD_LANG_BASE: u32 = 41_000;
pub(crate) const CMD_EXTENDED_CHARS: u32 = 42_000;
pub(crate) const CMD_TOGGLE_SPECIAL: u32 = 42_001;
pub(crate) const CMD_TOGGLE_MATH: u32 = 42_002;
pub(crate) const CMD_TOGGLE_GREEK: u32 = 42_003;
pub(crate) const CMD_TOGGLE_ROMAN: u32 = 42_007;
pub(crate) const CMD_RELOAD_CONFIG: u32 = 42_004;
pub(crate) const CMD_OPEN_SETTINGS: u32 = 42_005;
pub(crate) const CMD_CYCLE_LANGUAGE: u32 = 42_006;
pub(crate) const CMD_OPEN_MENU: u32 = 42_010;
