// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Win32 virtual-key & Set 1 scan-code translator for `plurikeys_core::DeliveredKey`.
//!
//! Includes Windows host workarounds & layout rules:
//! - Uses physical Windows Set 1 scan codes (`0x02`–`0x35`) for US QWERTY
//!   layout independence across non-US host keyboard layouts, falling back to
//!   `ToUnicode(..., 0x04)` only for out-of-table keys (e.g. numpad, ISO 102nd key).
//! - WPF apps frequently deliver `0` in the scan-code bits of `lparam`; falls
//!   back to `MapVirtualKeyW(vk, MAPVK_VK_TO_VSC)` when `scan_code == 0`.
//! - Preserves Cyrillic `'` uppercase soft/hard sign rule when CapsLock is active.
//! - Maps `Shift+Left` / `Shift+Right` / `Shift+Enter` to `DeliveredKey::Boundary`
//!   so selection extension and soft line breaks are never hijacked.
//! - Inspects mouse button bits in `GetKeyboardState` so `Ctrl+Shift+Click`
//!   never false-triggers language cycling.

use plurikeys_core::DeliveredKey;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardState, MAPVK_VK_TO_VSC, MapVirtualKeyW, ToUnicode,
    VK_ADD, VK_BACK, VK_CAPITAL,
    VK_CONTROL, VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LBUTTON,
    VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_MULTIPLY, VK_NEXT,
    VK_NUMPAD0, VK_NUMPAD1, VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6, VK_NUMPAD7,
    VK_NUMPAD8, VK_NUMPAD9, VK_OEM_NEC_EQUAL, VK_PRIOR, VK_RBUTTON, VK_RCONTROL, VK_RETURN,
    VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

#[derive(Debug, Clone)]
pub(crate) struct RawKeyEvent {
    pub(crate) vk: u16,
    pub(crate) scan_code: u32,
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) win: bool,
    pub(crate) caps_lock: bool,
    pub(crate) any_mouse_down: bool,
    pub(crate) key_state: [u8; 256],
}

impl RawKeyEvent {
    pub(crate) fn from_tsf(wparam: WPARAM, lparam: LPARAM) -> Self {
        let vk = (wparam.0 & 0xFFFF) as u16;
        let mut scan_code = ((lparam.0 as usize & 0x00FF_0000) >> 16) as u32;
        if scan_code == 0 {
            // WPF sends 0 for scan code bits in lParam.
            scan_code = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) };
        }

        let mut key_state = [0u8; 256];
        let _ = unsafe { GetKeyboardState(&mut key_state) };

        // Combine thread keyboard state (`GetKeyboardState`/`GetKeyState`) with live
        // hardware async state (`GetAsyncKeyState`): on Windows 11 TSF hosts (WinUI 3
        // Notepad, Chromium/Electron, UWP), `GetKeyboardState` often lags behind
        // `OnTestKeyDown`/`OnKeyDown` and misses `VK_SHIFT`.
        let down = |k: u16| {
            (key_state[k as usize] & 0x80) != 0
                || (unsafe { GetKeyState(k as i32) } as u16 & 0x8000) != 0
                || (unsafe { GetAsyncKeyState(k as i32) } as u16 & 0x8000) != 0
        };
        let shift = down(VK_SHIFT.0) || down(VK_LSHIFT.0) || down(VK_RSHIFT.0);
        let ctrl = down(VK_CONTROL.0) || down(VK_LCONTROL.0) || down(VK_RCONTROL.0);
        let alt = down(VK_MENU.0) || down(VK_LMENU.0) || down(VK_RMENU.0);
        let win = down(VK_LWIN.0) || down(VK_RWIN.0);
        let caps_lock = (key_state[VK_CAPITAL.0 as usize] & 0x01) != 0
            || (unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 0x0001) != 0;

        // Keep `key_state` synchronized for the `ToUnicode` fallback path.
        if shift {
            key_state[VK_SHIFT.0 as usize] |= 0x80;
        }
        if caps_lock {
            key_state[VK_CAPITAL.0 as usize] |= 0x01;
        }

        let mouse_down = |k: u16| (unsafe { GetAsyncKeyState(k as i32) } as u16 & 0x8000) != 0;
        let any_mouse_down =
            mouse_down(VK_LBUTTON.0) || mouse_down(VK_RBUTTON.0) || mouse_down(VK_MBUTTON.0);

        Self {
            vk,
            scan_code,
            shift,
            ctrl,
            alt,
            win,
            caps_lock,
            any_mouse_down,
            key_state,
        }
    }

    pub(crate) fn is_ctrl_vk(&self) -> bool {
        matches!(self.vk, x if x == VK_CONTROL.0 || x == VK_LCONTROL.0 || x == VK_RCONTROL.0)
    }

    pub(crate) fn is_shift_vk(&self) -> bool {
        matches!(self.vk, x if x == VK_SHIFT.0 || x == VK_LSHIFT.0 || x == VK_RSHIFT.0)
    }

    pub(crate) fn is_modifier_vk(&self) -> bool {
        self.is_ctrl_vk()
            || self.is_shift_vk()
            || matches!(
                self.vk,
                x if x == VK_MENU.0
                    || x == VK_LMENU.0
                    || x == VK_RMENU.0
                    || x == VK_LWIN.0
                    || x == VK_RWIN.0
                    || x == VK_CAPITAL.0
            )
    }

    /// Converts this Win32 key-down event into a `plurikeys_core::DeliveredKey`
    /// if it is a text or navigation key handled by the input session.
    pub(crate) fn to_delivered_key(&self) -> Option<DeliveredKey> {
        if self.ctrl || self.alt || self.win {
            return None;
        }

        if self.vk == VK_UP.0 {
            return Some(DeliveredKey::Up);
        }
        if self.vk == VK_DOWN.0 {
            return Some(DeliveredKey::Down);
        }
        if self.vk == VK_LEFT.0 {
            return Some(if self.shift {
                DeliveredKey::Boundary
            } else {
                DeliveredKey::Left
            });
        }
        if self.vk == VK_RIGHT.0 {
            return Some(if self.shift {
                DeliveredKey::Boundary
            } else {
                DeliveredKey::Right
            });
        }
        if self.vk == VK_SPACE.0 {
            return Some(DeliveredKey::Space);
        }
        if self.vk == VK_RETURN.0 {
            return Some(if self.shift {
                DeliveredKey::Boundary
            } else {
                DeliveredKey::Enter
            });
        }
        if self.vk == VK_BACK.0 {
            return Some(DeliveredKey::Backspace);
        }
        if self.vk == VK_ESCAPE.0 {
            return Some(DeliveredKey::Escape);
        }
        if self.vk == VK_TAB.0
            || self.vk == VK_HOME.0
            || self.vk == VK_END.0
            || self.vk == VK_PRIOR.0
            || self.vk == VK_NEXT.0
            || self.vk == VK_DELETE.0
        {
            return Some(DeliveredKey::Boundary);
        }

        // Prefer physical Windows Set 1 US QWERTY scan code mapping so PluriKeys
        // behaves consistently regardless of the host Windows keyboard layout.
        let text = if let Some(ch) =
            scan_code_to_us_char(self.scan_code, self.shift, self.caps_lock)
        {
            ch.to_string()
        } else {
            // Fallback to ToUnicode (flag 0x04 preserves OS dead-key state) for
            // numpad keys, ISO 102nd key (0x56), and non-standard layouts.
            let mut buf = [0u16; 8];
            let count = unsafe {
                ToUnicode(
                    self.vk as u32,
                    self.scan_code,
                    Some(&self.key_state),
                    &mut buf,
                    0x04,
                )
            };
            if count <= 0 {
                return None;
            }
            let decoded = String::from_utf16_lossy(&buf[..count as usize]);
            if decoded.is_empty() || decoded.chars().all(|c| c.is_control()) {
                return None;
            }
            decoded
        };

        let first_ch = text.chars().next();
        let uppercase = match first_ch {
            Some(ch) => ch.is_uppercase() || (ch == '\'' && self.caps_lock && !self.shift),
            None => false,
        };
        let symbol_key = physical_symbol_key(self.vk, self.scan_code, self.shift).map(str::to_string);

        Some(DeliveredKey::Text {
            text,
            uppercase,
            symbol_key,
            caps_lock: self.caps_lock,
        })
    }
}

/// Maps Windows Set 1 hardware scan codes (`0x02`–`0x35`) to physical US QWERTY
/// characters. Letters respect `shift ^ caps_lock`; punctuation & digits respect
/// `shift` only.
pub(crate) fn scan_code_to_us_char(scan_code: u32, shift: bool, caps_lock: bool) -> Option<char> {
    let letter_upper = shift ^ caps_lock;
    let letter = |lo: char, hi: char| if letter_upper { hi } else { lo };
    let sym = |lo: char, hi: char| if shift { hi } else { lo };

    let ch = match scan_code {
        // Number row
        0x29 => sym('`', '~'),
        0x02 => sym('1', '!'),
        0x03 => sym('2', '@'),
        0x04 => sym('3', '#'),
        0x05 => sym('4', '$'),
        0x06 => sym('5', '%'),
        0x07 => sym('6', '^'),
        0x08 => sym('7', '&'),
        0x09 => sym('8', '*'),
        0x0A => sym('9', '('),
        0x0B => sym('0', ')'),
        0x0C => sym('-', '_'),
        0x0D => sym('=', '+'),

        // Top alpha row
        0x10 => letter('q', 'Q'),
        0x11 => letter('w', 'W'),
        0x12 => letter('e', 'E'),
        0x13 => letter('r', 'R'),
        0x14 => letter('t', 'T'),
        0x15 => letter('y', 'Y'),
        0x16 => letter('u', 'U'),
        0x17 => letter('i', 'I'),
        0x18 => letter('o', 'O'),
        0x19 => letter('p', 'P'),
        0x1A => sym('[', '{'),
        0x1B => sym(']', '}'),
        0x2B => sym('\\', '|'),

        // Home alpha row
        0x1E => letter('a', 'A'),
        0x1F => letter('s', 'S'),
        0x20 => letter('d', 'D'),
        0x21 => letter('f', 'F'),
        0x22 => letter('g', 'G'),
        0x23 => letter('h', 'H'),
        0x24 => letter('j', 'J'),
        0x25 => letter('k', 'K'),
        0x26 => letter('l', 'L'),
        0x27 => sym(';', ':'),
        0x28 => sym('\'', '"'),

        // Bottom alpha row
        0x2C => letter('z', 'Z'),
        0x2D => letter('x', 'X'),
        0x2E => letter('c', 'C'),
        0x2F => letter('v', 'V'),
        0x30 => letter('b', 'B'),
        0x31 => letter('n', 'N'),
        0x32 => letter('m', 'M'),
        0x33 => sym(',', '<'),
        0x34 => sym('.', '>'),
        0x35 => sym('/', '?'),

        _ => return None,
    };
    Some(ch)
}

/// Maps physical Shift+4 (`"currency"`) and numeric-keypad keys (`"keypad*"`).
/// Regular main-keyboard punctuation (`'`, `` ` ``, `\`, `~`, etc.) MUST return `None`
/// so Cyrillic `'` / `` ` `` rules, Extended `` ` `` cascade, `\` Greek STEM, and `~`
/// spacing triggers activate as expected.
pub(crate) fn physical_symbol_key(vk: u16, scan_code: u32, shift: bool) -> Option<&'static str> {
    if (vk == 0x34 || scan_code == 0x05) && shift {
        return Some("currency");
    }
    if vk == VK_NUMPAD0.0 {
        return Some("keypad0");
    }
    if vk == VK_NUMPAD1.0 {
        return Some("keypad1");
    }
    if vk == VK_NUMPAD2.0 {
        return Some("keypad2");
    }
    if vk == VK_NUMPAD3.0 {
        return Some("keypad3");
    }
    if vk == VK_NUMPAD4.0 {
        return Some("keypad4");
    }
    if vk == VK_NUMPAD5.0 {
        return Some("keypad5");
    }
    if vk == VK_NUMPAD6.0 {
        return Some("keypad6");
    }
    if vk == VK_NUMPAD7.0 {
        return Some("keypad7");
    }
    if vk == VK_NUMPAD8.0 {
        return Some("keypad8");
    }
    if vk == VK_NUMPAD9.0 {
        return Some("keypad9");
    }
    if vk == VK_MULTIPLY.0 {
        return Some("keypad*");
    }
    if vk == VK_DIVIDE.0 {
        return Some("keypad/");
    }
    if vk == VK_ADD.0 {
        return Some("keypad+");
    }
    if vk == VK_SUBTRACT.0 {
        return Some("keypad-");
    }
    if vk == VK_DECIMAL.0 {
        return Some("keypad.");
    }
    if vk == VK_OEM_NEC_EQUAL.0 {
        return Some("keypad=");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_raw(vk: u16, scan_code: u32, shift: bool, ctrl: bool, alt: bool, caps_lock: bool) -> RawKeyEvent {
        RawKeyEvent {
            vk,
            scan_code,
            shift,
            ctrl,
            alt,
            win: false,
            caps_lock,
            any_mouse_down: false,
            key_state: [0u8; 256],
        }
    }

    #[test]
    fn scan_code_us_letters_and_caps_lock() {
        assert_eq!(scan_code_to_us_char(0x1E, false, false), Some('a'));
        assert_eq!(scan_code_to_us_char(0x1E, true, false), Some('A'));
        assert_eq!(scan_code_to_us_char(0x1E, false, true), Some('A'));
        assert_eq!(scan_code_to_us_char(0x1E, true, true), Some('a'));
        assert_eq!(scan_code_to_us_char(0x05, true, true), Some('$'));
        assert_eq!(scan_code_to_us_char(0x28, false, true), Some('\''));
    }

    #[test]
    fn cyrillic_apostrophe_caps_lock_uppercase_rule() {
        let caps_only = synthetic_raw(0xDE, 0x28, false, false, false, true);
        assert_eq!(
            caps_only.to_delivered_key(),
            Some(DeliveredKey::Text {
                text: "'".to_string(),
                uppercase: true,
                symbol_key: None,
                caps_lock: true,
            })
        );

        let plain = synthetic_raw(0xDE, 0x28, false, false, false, false);
        assert_eq!(
            plain.to_delivered_key(),
            Some(DeliveredKey::Text {
                text: "'".to_string(),
                uppercase: false,
                symbol_key: None,
                caps_lock: false,
            })
        );

        let shifted = synthetic_raw(0xDE, 0x28, true, false, false, true);
        assert_eq!(
            shifted.to_delivered_key(),
            Some(DeliveredKey::Text {
                text: "\"".to_string(),
                uppercase: false,
                symbol_key: None,
                caps_lock: true,
            })
        );
    }

    #[test]
    fn shift_arrows_and_shift_enter_return_boundary() {
        assert_eq!(
            synthetic_raw(VK_LEFT.0, 0x4B, false, false, false, false).to_delivered_key(),
            Some(DeliveredKey::Left)
        );
        assert_eq!(
            synthetic_raw(VK_LEFT.0, 0x4B, true, false, false, false).to_delivered_key(),
            Some(DeliveredKey::Boundary)
        );
        assert_eq!(
            synthetic_raw(VK_RIGHT.0, 0x4D, false, false, false, false).to_delivered_key(),
            Some(DeliveredKey::Right)
        );
        assert_eq!(
            synthetic_raw(VK_RIGHT.0, 0x4D, true, false, false, false).to_delivered_key(),
            Some(DeliveredKey::Boundary)
        );
        assert_eq!(
            synthetic_raw(VK_RETURN.0, 0x1C, false, false, false, false).to_delivered_key(),
            Some(DeliveredKey::Enter)
        );
        assert_eq!(
            synthetic_raw(VK_RETURN.0, 0x1C, true, false, false, false).to_delivered_key(),
            Some(DeliveredKey::Boundary)
        );
    }

    #[test]
    fn physical_symbol_keys_currency_and_numpad() {
        assert_eq!(physical_symbol_key(0x34, 0x05, true), Some("currency"));
        assert_eq!(physical_symbol_key(0x34, 0x05, false), None);
        assert_eq!(physical_symbol_key(VK_NUMPAD5.0, 0x4C, false), Some("keypad5"));
        assert_eq!(physical_symbol_key(VK_OEM_NEC_EQUAL.0, 0, false), Some("keypad="));
        assert_eq!(physical_symbol_key(0xDE, 0x28, false), None);
        assert_eq!(physical_symbol_key(0xC0, 0x29, false), None);
        assert_eq!(physical_symbol_key(0xDC, 0x2B, false), None);
    }

    #[test]
    fn ctrl_alt_win_chords_return_none() {
        assert_eq!(
            synthetic_raw(0x41, 0x1E, false, true, false, false).to_delivered_key(),
            None
        );
        assert_eq!(
            synthetic_raw(0x41, 0x1E, false, false, true, false).to_delivered_key(),
            None
        );
    }
}
