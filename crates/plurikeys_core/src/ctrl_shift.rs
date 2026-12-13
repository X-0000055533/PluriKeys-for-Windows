// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

/// Pure state machine for the Windows-idiomatic `Ctrl + Shift` tap-on-release language switcher.
///
/// Rules:
/// - Holding both `Ctrl` and `Shift` arms the switcher.
/// - Pressing ANY non-modifier key (or Alt/Win) while armed poisons the chord so normal shortcuts
///   like `Ctrl+Shift+T`, `Ctrl+Shift+C`, or `Ctrl+Shift+Arrow` never trigger a language switch.
/// - Releasing all of `Ctrl` and `Shift` while armed (and not poisoned) fires `CycleLanguage`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CtrlShiftTracker {
    ctrl_down: bool,
    shift_down: bool,
    armed: bool,
    poisoned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtrlShiftEvent {
    None,
    CycleLanguage,
}

impl CtrlShiftTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn on_ctrl_down(&mut self) {
        self.ctrl_down = true;
        if self.shift_down && !self.poisoned {
            self.armed = true;
        }
    }

    pub fn on_shift_down(&mut self) {
        self.shift_down = true;
        if self.ctrl_down && !self.poisoned {
            self.armed = true;
        }
    }

    /// Any non-Ctrl/Shift keydown (including letters, arrows, Alt, Win) cancels the chord.
    pub fn on_other_key_down(&mut self) {
        if self.ctrl_down || self.shift_down || self.armed {
            self.poisoned = true;
            self.armed = false;
        }
    }

    pub fn on_ctrl_up(&mut self) -> CtrlShiftEvent {
        self.ctrl_down = false;
        self.check_release()
    }

    pub fn on_shift_up(&mut self) -> CtrlShiftEvent {
        self.shift_down = false;
        self.check_release()
    }

    fn check_release(&mut self) -> CtrlShiftEvent {
        if !self.ctrl_down && !self.shift_down {
            let should_cycle = self.armed && !self.poisoned;
            self.armed = false;
            self.poisoned = false;
            if should_cycle {
                return CtrlShiftEvent::CycleLanguage;
            }
        }
        CtrlShiftEvent::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_ctrl_shift_tap_cycles() {
        let mut t = CtrlShiftTracker::new();
        t.on_ctrl_down();
        t.on_shift_down();
        assert_eq!(t.on_shift_up(), CtrlShiftEvent::None);
        assert_eq!(t.on_ctrl_up(), CtrlShiftEvent::CycleLanguage);
    }

    #[test]
    fn shift_then_ctrl_tap_cycles() {
        let mut t = CtrlShiftTracker::new();
        t.on_shift_down();
        t.on_ctrl_down();
        assert_eq!(t.on_ctrl_up(), CtrlShiftEvent::None);
        assert_eq!(t.on_shift_up(), CtrlShiftEvent::CycleLanguage);
    }

    #[test]
    fn ctrl_shift_t_is_poisoned() {
        let mut t = CtrlShiftTracker::new();
        t.on_ctrl_down();
        t.on_shift_down();
        t.on_other_key_down();
        assert_eq!(t.on_shift_up(), CtrlShiftEvent::None);
        assert_eq!(t.on_ctrl_up(), CtrlShiftEvent::None);
    }

    #[test]
    fn solo_shift_or_ctrl_does_not_cycle() {
        let mut t = CtrlShiftTracker::new();
        t.on_shift_down();
        assert_eq!(t.on_shift_up(), CtrlShiftEvent::None);
        t.on_ctrl_down();
        assert_eq!(t.on_ctrl_up(), CtrlShiftEvent::None);
    }
}
