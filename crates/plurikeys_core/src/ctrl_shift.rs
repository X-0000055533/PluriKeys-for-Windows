// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::time::{Duration, Instant};

/// Maximum hold duration for a clean `Ctrl + Shift` tap-to-switch gesture.
/// Holding `Ctrl + Shift` longer than this threshold (e.g., while hesitating on a
/// multi-key shortcut or dragging UI elements) suppresses language cycling on release.
pub const CTRL_SHIFT_MAX_TAP_DURATION: Duration = Duration::from_millis(650);

/// Pure state machine for the Windows-idiomatic `Ctrl + Shift` tap-on-release language switcher.
///
/// Rules:
/// - Holding both `Ctrl` and `Shift` arms the switcher and records the arm timestamp.
/// - Pressing ANY non-modifier key (or Alt/AltGr/Win) while armed poisons the chord so normal
///   shortcuts like `Ctrl+Shift+T`, `Ctrl+Shift+C`, or `Ctrl+Shift+Arrow` never trigger a switch.
/// - Holding the armed chord past [`CTRL_SHIFT_MAX_TAP_DURATION`] cancels cycling on release.
/// - Releasing all of `Ctrl` and `Shift` while armed (and not poisoned or expired) fires
///   `CycleLanguage`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CtrlShiftTracker {
    ctrl_down: bool,
    shift_down: bool,
    armed: bool,
    poisoned: bool,
    armed_at: Option<Instant>,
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
        self.on_ctrl_down_at(Instant::now());
    }

    pub fn on_ctrl_down_at(&mut self, now: Instant) {
        self.ctrl_down = true;
        if self.shift_down && !self.poisoned && !self.armed {
            self.armed = true;
            self.armed_at = Some(now);
        }
    }

    pub fn on_shift_down(&mut self) {
        self.on_shift_down_at(Instant::now());
    }

    pub fn on_shift_down_at(&mut self, now: Instant) {
        self.shift_down = true;
        if self.ctrl_down && !self.poisoned && !self.armed {
            self.armed = true;
            self.armed_at = Some(now);
        }
    }

    /// Any non-Ctrl/Shift keydown (including letters, arrows, Alt, AltGr, Win) cancels the chord.
    pub fn on_other_key_down(&mut self) {
        if self.ctrl_down || self.shift_down || self.armed {
            self.poisoned = true;
            self.armed = false;
            self.armed_at = None;
        }
    }

    pub fn on_ctrl_up(&mut self) -> CtrlShiftEvent {
        self.on_ctrl_up_at(Instant::now())
    }

    pub fn on_ctrl_up_at(&mut self, now: Instant) -> CtrlShiftEvent {
        self.ctrl_down = false;
        self.check_release(now)
    }

    pub fn on_shift_up(&mut self) -> CtrlShiftEvent {
        self.on_shift_up_at(Instant::now())
    }

    pub fn on_shift_up_at(&mut self, now: Instant) -> CtrlShiftEvent {
        self.shift_down = false;
        self.check_release(now)
    }

    fn check_release(&mut self, now: Instant) -> CtrlShiftEvent {
        if !self.ctrl_down && !self.shift_down {
            let within_tap_window = self
                .armed_at
                .is_none_or(|t0| now.saturating_duration_since(t0) <= CTRL_SHIFT_MAX_TAP_DURATION);
            let should_cycle = self.armed && !self.poisoned && within_tap_window;
            self.armed = false;
            self.poisoned = false;
            self.armed_at = None;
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

    #[test]
    fn long_hold_past_tap_timeout_does_not_cycle() {
        let mut t = CtrlShiftTracker::new();
        let t0 = Instant::now();
        t.on_ctrl_down_at(t0);
        t.on_shift_down_at(t0 + Duration::from_millis(20));
        // Repeated autorepeat keydowns while held must NOT refresh `armed_at`.
        t.on_ctrl_down_at(t0 + Duration::from_millis(500));
        t.on_shift_down_at(t0 + Duration::from_millis(600));
        let release = t0 + CTRL_SHIFT_MAX_TAP_DURATION + Duration::from_millis(100);
        assert_eq!(t.on_shift_up_at(release), CtrlShiftEvent::None);
        assert_eq!(t.on_ctrl_up_at(release), CtrlShiftEvent::None);
    }
}
