// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Win32 virtual-key & Set 1 scan-code translator for `plurikeys_core::DeliveredKey`.
//!
//! Includes Windows host workarounds & layout rules:
//! - Uses physical Windows Set 1 non-extended scan codes (`0x02`–`0x35`, plus JIS
//!   `0x73` / `0x7D` backslash keys) for US QWERTY layout independence across non-US
//!   host keyboard layouts, falling back to `ToUnicode(..., 0x04)` only for out-of-table
//!   or extended keys (e.g. numpad `E0 35` `/`, ISO 102nd key).
//! - WPF / Touch Keyboard / OSK deliver `0` in the scan-code bits of `lparam`; falls
//!   back to `MapVirtualKeyW(vk, MAPVK_VK_TO_VSC)` and then a static US `VK -> VSC`
//!   table (without calling `LoadKeyboardLayoutW`, which would pollute the taskbar).
//! - Restricts `GetAsyncKeyState` strictly to `VK_SHIFT` (for WinUI 3 / CoreInput) while
//!   keeping `Ctrl` / `Alt` / `Win` strictly message-queue-synchronized (`GetKeyboardState`
//!   + `GetKeyState`), preventing fast-typing modifier bleed on lagging UI threads.
//! - Detects synthesized European `AltGr` (`VK_LCONTROL` + `VK_RMENU`) so `AltGr` chords
//!   never false-trigger `Ctrl + Shift` language cycling.
//! - Tags post-commit replayed boundary keys (`Enter`, `Tab`, navigation keys) with
//!   [`PLURIKEYS_SYNTH_EXTRA_INFO`] so `ITfKeyEventSink` passes them straight through.

use plurikeys_core::DeliveredKey;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardState, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    MapVirtualKeyW, SendInput, ToUnicode, VIRTUAL_KEY, VK_ADD, VK_BACK, VK_CAPITAL, VK_CONTROL,
    VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LBUTTON,
    VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_MULTIPLY,
    VK_NEXT, VK_NUMPAD0, VK_NUMPAD1, VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6,
    VK_NUMPAD7, VK_NUMPAD8, VK_NUMPAD9, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5,
    VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_NEC_EQUAL, VK_OEM_PERIOD,
    VK_OEM_PLUS, VK_PRIOR, VK_RBUTTON, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};

/// Magic `dwExtraInfo` tag (`"PKSY"`) attached to boundary keys replayed after an
/// inline/async TSF commit so `PluriKeysProcessor` never intercepts its own replay.
pub(crate) const PLURIKEYS_SYNTH_EXTRA_INFO: usize = 0x504B_5359;

/// Describes an unconsumed boundary/navigation key (`Enter`, `Tab`, arrows, `Home`,
/// `End`, `Delete`, etc.) that must be delivered to the host strictly *after* an
/// active TSF composition edit session (`TF_ES_SYNC` or `TF_ES_ASYNC`) commits.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PostCommitKeyReplay {
    pub(crate) vk: u16,
    pub(crate) scan_code: u32,
    pub(crate) is_extended: bool,
    pub(crate) fallback_hwnd: Option<HWND>,
}

/// Replays a single boundary keystroke into the input stream after preedit text has
/// been committed, preserving any currently held hardware modifiers (such as `Shift`
/// for `Shift+Enter` or `Shift+Arrow`). Falls back to `PostMessageW` if UIPI blocks
/// `SendInput` inside a sandboxed host.
pub(crate) fn replay_key_after_commit(replay: PostCommitKeyReplay) {
    let ext_flag = if replay.is_extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(replay.vk),
                    wScan: replay.scan_code as u16,
                    dwFlags: ext_flag,
                    time: 0,
                    dwExtraInfo: PLURIKEYS_SYNTH_EXTRA_INFO,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(replay.vk),
                    wScan: replay.scan_code as u16,
                    dwFlags: ext_flag | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: PLURIKEYS_SYNTH_EXTRA_INFO,
                },
            },
        },
    ];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent == 0
        && let Some(hwnd) = replay.fallback_hwnd
        && !hwnd.is_invalid()
    {
        let ext_bit = if replay.is_extended { 1usize << 24 } else { 0 };
        let sc_bits = ((replay.scan_code as usize) & 0xFF) << 16;
        let lparam_down = (1usize | sc_bits | ext_bit) as isize;
        let lparam_up = (1usize | sc_bits | ext_bit | (3usize << 30)) as isize;
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_KEYDOWN,
                WPARAM(replay.vk as usize),
                LPARAM(lparam_down),
            );
            let _ = PostMessageW(
                Some(hwnd),
                WM_KEYUP,
                WPARAM(replay.vk as usize),
                LPARAM(lparam_up),
            );
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RawKeyEvent {
    pub(crate) vk: u16,
    pub(crate) scan_code: u32,
    pub(crate) is_extended: bool,
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) altgr: bool,
    pub(crate) win: bool,
    pub(crate) caps_lock: bool,
    pub(crate) any_mouse_down: bool,
    pub(crate) key_state: [u8; 256],
}

impl RawKeyEvent {
    pub(crate) fn from_tsf(wparam: WPARAM, lparam: LPARAM) -> Self {
        let vk = (wparam.0 & 0xFFFF) as u16;
        let is_extended = (lparam.0 as usize & 0x0100_0000) != 0;
        let mut scan_code = ((lparam.0 as usize & 0x00FF_0000) >> 16) as u32;
        if scan_code == 0 {
            // WPF, Touch Keyboard (TabTip), OSK, and AutoHotkey/PowerToys synthetic
            // keystrokes deliver 0 in lParam scan-code bits. Map logical VK directly
            // to US VSC first so QWERTZ/AZERTY HKLs never scramble Y/Z or Q/A when
            // fed into `scan_code_to_us_char`, falling back to `MapVirtualKeyW`.
            scan_code = us_vk_to_scan_code(vk)
                .unwrap_or_else(|| unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) });
        }

        let mut key_state = [0u8; 256];
        let _ = unsafe { GetKeyboardState(&mut key_state) };

        // Message-queue-synchronized key check for Ctrl / Alt / Win.
        // Never use `GetAsyncKeyState` for Ctrl/Alt/Win: if a heavy host UI thread
        // (Electron, Word, Visual Studio) lags by 30-50ms and the user types a trailing
        // letter immediately followed by `Ctrl+S` or `Ctrl+C`, async hardware state
        // would falsely poison the queued letter into a Ctrl chord and drop input.
        let sync_down = |k: u16| {
            (key_state[k as usize] & 0x80) != 0
                || (unsafe { GetKeyState(k as i32) } as u16 & 0x8000) != 0
        };
        let async_down = |k: u16| (unsafe { GetAsyncKeyState(k as i32) } as u16 & 0x8000) != 0;

        let lctrl = sync_down(VK_LCONTROL.0);
        let ralt = sync_down(VK_RMENU.0);
        let ctrl = sync_down(VK_CONTROL.0) || lctrl || sync_down(VK_RCONTROL.0);
        let alt = sync_down(VK_MENU.0) || sync_down(VK_LMENU.0) || ralt;
        let altgr = (lctrl && ralt)
            || (vk == VK_RMENU.0 && lctrl)
            || (vk == VK_MENU.0 && is_extended && lctrl);
        let win = sync_down(VK_LWIN.0) || sync_down(VK_RWIN.0);

        // On Windows 11 CoreInput / WinUI 3 hosts (Notepad, Terminal, UWP), thread
        // `GetKeyboardState` occasionally lags on `VK_SHIFT`; allow async fallback
        // exclusively for Shift when no command modifier is active.
        let sync_shift =
            sync_down(VK_SHIFT.0) || sync_down(VK_LSHIFT.0) || sync_down(VK_RSHIFT.0);
        let shift = sync_shift
            || (!ctrl
                && !alt
                && !win
                && (async_down(VK_SHIFT.0)
                    || async_down(VK_LSHIFT.0)
                    || async_down(VK_RSHIFT.0)));

        let caps_lock = (key_state[VK_CAPITAL.0 as usize] & 0x01) != 0
            || (unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 0x0001) != 0;

        // Keep `key_state` synchronized for the `ToUnicode` fallback path.
        if shift {
            key_state[VK_SHIFT.0 as usize] |= 0x80;
        }
        if caps_lock {
            key_state[VK_CAPITAL.0 as usize] |= 0x01;
        }

        let any_mouse_down =
            async_down(VK_LBUTTON.0) || async_down(VK_RBUTTON.0) || async_down(VK_MBUTTON.0);

        Self {
            vk,
            scan_code,
            is_extended,
            shift,
            ctrl,
            alt,
            altgr,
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

    /// Returns `true` when European `AltGr` (`VK_LCONTROL` + `VK_RMENU`) is active.
    pub(crate) fn is_altgr(&self) -> bool {
        self.altgr || (self.ctrl && (self.vk == VK_RMENU.0 || (self.vk == VK_MENU.0 && self.is_extended)))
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

        // Prefer physical Windows Set 1 US QWERTY scan code mapping for non-extended
        // main-keyboard keys so PluriKeys behaves consistently across host layouts
        // without misclassifying extended keypad keys (e.g. `E0 35` Numpad `/`).
        let text = if !self.is_extended
            && let Some(ch) = scan_code_to_us_char(self.scan_code, self.shift, self.caps_lock)
        {
            ch.to_string()
        } else {
            // Fallback to ToUnicode (flag 0x04 preserves OS dead-key state) for
            // numpad keys, extended keys, ISO 102nd key (0x56), and non-standard keys.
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
        let symbol_key =
            physical_symbol_key(self.vk, self.scan_code, self.is_extended, self.shift)
                .map(str::to_string);

        Some(DeliveredKey::Text {
            text,
            uppercase,
            symbol_key,
            caps_lock: self.caps_lock,
        })
    }
}

/// Pure static US QWERTY `VK -> Set 1 scan code` fallback used only when a host
/// (e.g. Touch Keyboard / synthetic automation) sends `scan_code == 0` AND
/// `MapVirtualKeyW` returns `0`.
pub(crate) fn us_vk_to_scan_code(vk: u16) -> Option<u32> {
    let sc = match vk {
        0x31 => 0x02,
        0x32 => 0x03,
        0x33 => 0x04,
        0x34 => 0x05,
        0x35 => 0x06,
        0x36 => 0x07,
        0x37 => 0x08,
        0x38 => 0x09,
        0x39 => 0x0A,
        0x30 => 0x0B,
        0x51 => 0x10,
        0x57 => 0x11,
        0x45 => 0x12,
        0x52 => 0x13,
        0x54 => 0x14,
        0x59 => 0x15,
        0x55 => 0x16,
        0x49 => 0x17,
        0x4F => 0x18,
        0x50 => 0x19,
        0x41 => 0x1E,
        0x53 => 0x1F,
        0x44 => 0x20,
        0x46 => 0x21,
        0x47 => 0x22,
        0x48 => 0x23,
        0x4A => 0x24,
        0x4B => 0x25,
        0x4C => 0x26,
        0x5A => 0x2C,
        0x58 => 0x2D,
        0x43 => 0x2E,
        0x56 => 0x2F,
        0x42 => 0x30,
        0x4E => 0x31,
        0x4D => 0x32,
        x if x == VK_OEM_3.0 => 0x29,
        x if x == VK_OEM_MINUS.0 => 0x0C,
        x if x == VK_OEM_PLUS.0 => 0x0D,
        x if x == VK_OEM_4.0 => 0x1A,
        x if x == VK_OEM_6.0 => 0x1B,
        x if x == VK_OEM_5.0 => 0x2B,
        x if x == VK_OEM_1.0 => 0x27,
        x if x == VK_OEM_7.0 => 0x28,
        x if x == VK_OEM_COMMA.0 => 0x33,
        x if x == VK_OEM_PERIOD.0 => 0x34,
        x if x == VK_OEM_2.0 => 0x35,
        _ => return None,
    };
    Some(sc)
}

/// Maps non-extended Windows Set 1 hardware scan codes (`0x02`–`0x35`, plus Japanese
/// JIS `0x73` Ro and `0x7D` Yen backslash keys) to physical US QWERTY characters.
/// Letters respect `shift ^ caps_lock`; punctuation & digits respect `shift` only.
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

        // Dedicated Japanese JIS 106/109 physical backslash / Yen keys so `\alpha`
        // Greek STEM mnemonics work naturally on JIS laptops.
        0x73 => sym('\\', '_'),
        0x7D => sym('\\', '|'),

        _ => return None,
    };
    Some(ch)
}

/// Maps physical Shift+4 (`"currency"`) and numeric-keypad keys (`"keypad*"`).
/// Regular main-keyboard punctuation (`'`, `` ` ``, `\`, `~`, etc.) MUST return `None`
/// so Cyrillic `'` / `` ` `` rules, Extended `` ` `` cascade, `\` Greek STEM, and `~`
/// spacing triggers activate as expected.
pub(crate) fn physical_symbol_key(
    vk: u16,
    scan_code: u32,
    is_extended: bool,
    shift: bool,
) -> Option<&'static str> {
    if !is_extended && (vk == 0x34 || scan_code == 0x05) && shift {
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

    fn synthetic_raw(
        vk: u16,
        scan_code: u32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        caps_lock: bool,
    ) -> RawKeyEvent {
        RawKeyEvent {
            vk,
            scan_code,
            is_extended: false,
            shift,
            ctrl,
            alt,
            altgr: false,
            win: false,
            caps_lock,
            any_mouse_down: false,
            key_state: [0u8; 256],
        }
    }

    #[test]
    fn scan_code_us_letters_caps_lock_and_jis_backslash() {
        assert_eq!(scan_code_to_us_char(0x1E, false, false), Some('a'));
        assert_eq!(scan_code_to_us_char(0x1E, true, false), Some('A'));
        assert_eq!(scan_code_to_us_char(0x1E, false, true), Some('A'));
        assert_eq!(scan_code_to_us_char(0x1E, true, true), Some('a'));
        assert_eq!(scan_code_to_us_char(0x05, true, true), Some('$'));
        assert_eq!(scan_code_to_us_char(0x28, false, true), Some('\''));
        assert_eq!(scan_code_to_us_char(0x73, false, false), Some('\\'));
        assert_eq!(scan_code_to_us_char(0x7D, false, false), Some('\\'));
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
    fn physical_symbol_keys_currency_numpad_and_extended_isolation() {
        assert_eq!(physical_symbol_key(0x34, 0x05, false, true), Some("currency"));
        assert_eq!(physical_symbol_key(0x34, 0x05, true, true), None);
        assert_eq!(physical_symbol_key(0x34, 0x05, false, false), None);
        assert_eq!(
            physical_symbol_key(VK_NUMPAD5.0, 0x4C, false, false),
            Some("keypad5")
        );
        assert_eq!(
            physical_symbol_key(VK_DIVIDE.0, 0x35, true, true),
            Some("keypad/")
        );
        assert_eq!(
            physical_symbol_key(VK_OEM_NEC_EQUAL.0, 0, false, false),
            Some("keypad=")
        );
        assert_eq!(physical_symbol_key(0xDE, 0x28, false, false), None);
        assert_eq!(physical_symbol_key(0xC0, 0x29, false, false), None);
        assert_eq!(physical_symbol_key(0xDC, 0x2B, false, false), None);
    }

    #[test]
    fn altgr_and_us_vk_fallback_detection() {
        let mut r = synthetic_raw(VK_RMENU.0, 0x38, false, true, true, false);
        r.is_extended = true;
        assert!(r.is_altgr());
        assert_eq!(us_vk_to_scan_code(b'A' as u16), Some(0x1E));
        assert_eq!(us_vk_to_scan_code(VK_OEM_5.0), Some(0x2B));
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
