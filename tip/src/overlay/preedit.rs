// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Independent compatibility-mode (non-TSF) preedit overlay (`PreeditPopup`).
//!
//! Smart-routed dual-mode geometry (global across all compatibility-mode hosts):
//! - **Inline mode** (`ExactLine` + blank space to the right of the caret, i.e.
//!   end-of-line typing): renders a zero-chrome, baseline-centered inline strip
//!   starting right at `caret.left` using the host's probed font size and sampled
//!   background color—visually indistinguishable from native inline composition.
//! - **Outside-line mode** (`right_has_text == true` for mid-sentence insertion, or
//!   `CaretQuality::Fallback`): automatically routes strictly outside the host text
//!   line (`caret.bottom + 2 DIP` or unified flip to `caret.top - height - 2 DIP`
//!   together with `CandidatePopup`) so existing characters are never obscured.
//! - **Post-commit caret-lag settle**: after a direct-commit keystroke where the
//!   host has not yet advanced `rcCaret`, applies instant advance-width compensation
//!   on frame 1 and snaps to the real settled caret 35ms later via a one-shot timer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use anyhow::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCaretBlinkTime, GetForegroundWindow, IsWindow,
};

use super::host_style::HostPreeditStyle;
use super::{PopupSurface, TextEngine, TextStyle, caret_anchor_point, dpi_for_point, monitor_work_area};
use crate::session_ops::{CaretAnchor, CaretQuality, query_win32_caret_rect};

const MIN_PREEDIT_WIDTH_DIP: f32 = 18.0;
const MIN_USABLE_WIDTH_DIP: f32 = 132.0;
const EDGE_MARGIN_DIP: f32 = 10.0;
const LINE_GAP_DIP: f32 = 2.0;
const VIRTUAL_CARET_WIDTH_DIP: f32 = 1.5;
const VIRTUAL_CARET_GAP_DIP: f32 = 1.0;

const CARET_SETTLE_STAGE1_MS: u32 = 35;
const CARET_SETTLE_STAGE2_MS: u32 = 80;
const WATCHDOG_INTERVAL_MS: u32 = 450;
const CARET_JUMP_THRESHOLD_X_DIP: f32 = 16.0;
const CARET_JUMP_THRESHOLD_Y_DIP: f32 = 12.0;

thread_local! {
    static PREEDIT_TARGETS: RefCell<HashMap<isize, Weak<RefCell<PreeditPopup>>>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn on_caret_blink_timer(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let target = PREEDIT_TARGETS.with(|map| map.borrow().get(&key).and_then(Weak::upgrade));
    if let Some(popup) = target {
        if let Ok(mut guard) = popup.try_borrow_mut() {
            guard.tick_blink();
        }
    } else {
        PREEDIT_TARGETS.with(|map| {
            map.borrow_mut().remove(&key);
        });
    }
}

pub(crate) fn on_caret_settle_timer(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let target = PREEDIT_TARGETS.with(|map| map.borrow().get(&key).and_then(Weak::upgrade));
    if let Some(popup) = target {
        if let Ok(mut guard) = popup.try_borrow_mut() {
            guard.tick_settle();
        }
    } else {
        PREEDIT_TARGETS.with(|map| {
            map.borrow_mut().remove(&key);
        });
    }
}

pub(crate) fn on_reposition_message(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let target = PREEDIT_TARGETS.with(|map| map.borrow().get(&key).and_then(Weak::upgrade));
    if let Some(popup) = target {
        if let Ok(mut guard) = popup.try_borrow_mut() {
            guard.flush_pending_reposition();
        }
    } else {
        PREEDIT_TARGETS.with(|map| {
            map.borrow_mut().remove(&key);
        });
    }
}

pub(crate) fn unregister_preedit_target(hwnd: HWND) {
    let key = hwnd.0 as isize;
    PREEDIT_TARGETS.with(|map| {
        map.borrow_mut().remove(&key);
    });
}

fn system_caret_blink_interval_ms() -> Option<u32> {
    let ms = unsafe { GetCaretBlinkTime() };
    // Windows returns INFINITE (u32::MAX) when caret blinking is disabled in Accessibility.
    if ms == 0 || ms == u32::MAX {
        None
    } else {
        Some(ms.clamp(200, 2000))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreeditMode {
    /// Seamless baseline-aligned inline strip right at `caret.left` (blank space to the right).
    Inline,
    /// Zero-occlusion outside-line bar (mid-sentence insertion or fallback anchor).
    OutsideLine,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PreeditLayout {
    pub(crate) mode: PreeditMode,
    pub(crate) x_px: i32,
    pub(crate) y_px: i32,
    pub(crate) width_dip: f32,
    pub(crate) height_dip: f32,
    pub(crate) pad_left: f32,
    pub(crate) pad_right: f32,
    pub(crate) radius: f32,
    pub(crate) scroll_x: f32,
    pub(crate) visible_text_w: f32,
    /// True when the companion candidate popup (and outside-line preedit) should flip above.
    pub(crate) placed_above: bool,
    pub(crate) screen_rect: RECT,
}

/// Computes smart-routed layout:
/// - `PreeditMode::Inline`: aligns directly onto the host text line's vertical midpoint
///   starting at `caret.left` with minimal chrome, while still deciding whether the
///   companion `CandidatePopup` should dock below or flip above.
/// - `PreeditMode::OutsideLine`: docks strictly outside `caret.top..caret.bottom` and
///   flips jointly with `CandidatePopup` when bottom space is insufficient.
pub(crate) fn compute_preedit_layout(
    anchor: CaretAnchor,
    work: RECT,
    scale: f32,
    text_w: f32,
    text_h: f32,
    extra_below_px: i32,
    inline_safe: bool,
) -> PreeditLayout {
    let eff_scale = if scale > 0.0 { scale } else { 1.0 };
    let margin_px = (EDGE_MARGIN_DIP * eff_scale).round() as i32;
    let line_gap_px = (LINE_GAP_DIP * eff_scale).round().max(2.0) as i32;
    let work_w_dip = ((work.right - work.left - margin_px * 2).max(48) as f32) / eff_scale;

    let clamped_left_px = anchor.rect.left.clamp(
        work.left + margin_px,
        (work.right - margin_px).max(work.left + margin_px),
    );
    let avail_right_dip = ((work.right - margin_px - clamped_left_px).max(0) as f32) / eff_scale;
    let min_usable = MIN_USABLE_WIDTH_DIP.min(work_w_dip);

    // Defensive fail-closed gate for Inline mode:
    // 1. ExactLine caret anchor with normal I-beam geometry (not degenerate or block selection)
    // 2. Host background & immediate right glyph zone verified blank + uniform (`inline_safe`)
    // 3. Not jammed against the right monitor edge (sliding left in Inline would cover prior text)
    let caret_h_dip = (anchor.rect.bottom - anchor.rect.top) as f32 / eff_scale;
    let caret_w_dip = (anchor.rect.right - anchor.rect.left) as f32 / eff_scale;
    let normal_caret_geom =
        (10.0..=48.0).contains(&caret_h_dip) && (0.0..=10.0).contains(&caret_w_dip);
    let mode = if anchor.quality == CaretQuality::ExactLine
        && inline_safe
        && normal_caret_geom
        && avail_right_dip >= min_usable
    {
        PreeditMode::Inline
    } else {
        PreeditMode::OutsideLine
    };

    let (pad_left, pad_right, radius, height_dip) = match mode {
        PreeditMode::Inline => {
            // Hug the glyphs tightly so the strip sits cleanly inside the host's line height.
            let h = (text_h + 3.0).clamp(16.0, 42.0);
            (1.0, 3.0, 1.5, h)
        }
        PreeditMode::OutsideLine => match anchor.quality {
            CaretQuality::ExactLine => {
                let h = (text_h + 7.0).clamp(22.0, 44.0);
                (5.0, 6.0, 4.0, h)
            }
            CaretQuality::Fallback => {
                let h = (text_h + 10.0).clamp(26.0, 44.0);
                (10.0, 10.0, 7.0, h)
            }
        },
    };

    let caret_extra = VIRTUAL_CARET_GAP_DIP + VIRTUAL_CARET_WIDTH_DIP + 1.0;
    let natural_w = (text_w + pad_left + pad_right + caret_extra).max(MIN_PREEDIT_WIDTH_DIP);

    let (width_dip, x_px) = if avail_right_dip >= min_usable {
        let max_w = avail_right_dip.min(work_w_dip);
        let w = natural_w.min(max_w).max(MIN_PREEDIT_WIDTH_DIP.min(max_w));
        (w, clamped_left_px)
    } else {
        // Caret is already jammed near the right monitor edge: keep a usable box width
        // and slide left cleanly to stay within the work area.
        let max_w = min_usable;
        let w = natural_w.min(max_w).max(MIN_PREEDIT_WIDTH_DIP.min(max_w));
        let w_px = (w * eff_scale).ceil() as i32;
        let x = (work.right - margin_px - w_px).max(work.left + margin_px);
        (w, x)
    };

    let inner_text_w = (width_dip - pad_left - pad_right - caret_extra).max(4.0);
    let scroll_x = (text_w - inner_text_w).max(0.0);
    let visible_text_w = text_w.min(inner_text_w);

    let width_px = (width_dip * eff_scale).ceil() as i32;
    let height_px = (height_dip * eff_scale).ceil() as i32;
    let min_y = work.top + 2;
    let max_y = (work.bottom - height_px - 2).max(min_y);

    let (y_px, placed_above) = match mode {
        PreeditMode::Inline => {
            // Center the tight glyph box onto the host caret's vertical midpoint so the
            // text baseline aligns cleanly even when rcCaret includes line leading.
            let caret_mid_y = (anchor.rect.top + anchor.rect.bottom) as f32 * 0.5;
            let inline_y = (caret_mid_y - height_px as f32 * 0.5).round() as i32;
            let clamped_y = inline_y.clamp(min_y, max_y);
            let inline_bottom = clamped_y + height_px;
            let space_below_px = work.bottom - margin_px - inline_bottom;
            let space_above_px = clamped_y - (work.top + margin_px);
            let flip_cand_above = extra_below_px > 0
                && space_below_px < extra_below_px
                && space_above_px > space_below_px;
            (clamped_y, flip_cand_above)
        }
        PreeditMode::OutsideLine => {
            let total_needed_px = line_gap_px + height_px + extra_below_px.max(0);
            let space_below_px = work.bottom - margin_px - anchor.rect.bottom;
            let space_above_px = anchor.rect.top - (work.top + margin_px);
            let flip_above = space_below_px < total_needed_px && space_above_px > space_below_px;
            let y = if flip_above {
                (anchor.rect.top - height_px - line_gap_px).clamp(min_y, max_y)
            } else {
                (anchor.rect.bottom + line_gap_px).clamp(min_y, max_y)
            };
            (y, flip_above)
        }
    };

    let screen_rect = RECT {
        left: x_px,
        top: y_px,
        right: x_px + width_px,
        bottom: y_px + height_px,
    };

    PreeditLayout {
        mode,
        x_px,
        y_px,
        width_dip,
        height_dip,
        pad_left,
        pad_right,
        radius,
        scroll_x,
        visible_text_w,
        placed_above,
        screen_rect,
    }
}

pub(crate) fn compute_preedit_font_size(
    anchor: CaretAnchor,
    scale: f32,
    host_font_size_dip: Option<f32>,
    configured_font_size: f32,
) -> f32 {
    let eff_scale = if scale > 0.0 { scale } else { 1.0 };
    match anchor.quality {
        CaretQuality::ExactLine => {
            if let Some(host_dip) = host_font_size_dip {
                return host_dip.clamp(10.0, 32.0);
            }
            let caret_h_dip = ((anchor.rect.bottom - anchor.rect.top) as f32 / eff_scale).max(12.0);
            (caret_h_dip * 0.84).clamp(10.0, 28.0)
        }
        CaretQuality::Fallback => configured_font_size.clamp(12.0, 22.0),
    }
}

pub(crate) fn has_caret_jumped(orig: RECT, current: RECT, scale: f32) -> bool {
    let eff_scale = if scale > 0.0 { scale } else { 1.0 };
    let dx_thresh = (CARET_JUMP_THRESHOLD_X_DIP * eff_scale).round().max(12.0) as i32;
    let dy_thresh = (CARET_JUMP_THRESHOLD_Y_DIP * eff_scale).round().max(10.0) as i32;
    (current.left - orig.left).abs() >= dx_thresh
        || (current.top - orig.top).abs() >= dy_thresh
}

pub(crate) struct PreeditPopup {
    surface: PopupSurface,
    text: Rc<RefCell<TextEngine>>,
    glyph_locale: Option<&'static str>,
    last_preedit: Option<String>,
    last_anchor: Option<CaretAnchor>,
    last_style: Option<HostPreeditStyle>,
    last_fallback_font: String,
    last_fallback_size: f32,
    last_extra_below_px: i32,
    last_screen_rect: Option<RECT>,
    last_placed_above: bool,
    pending_reposition: Option<CaretAnchor>,
    settle_pre_commit_rect: Option<RECT>,
    settle_retries_left: u8,
    initial_win32_caret: Option<RECT>,
    host_root_hwnd: Option<HWND>,
    caret_jumped_flag: Rc<Cell<bool>>,
    on_repositioned: Option<Box<dyn Fn(RECT, bool)>>,
    on_caret_jump_hide: Option<Box<dyn Fn()>>,
    caret_visible: bool,
    blink_visual: bool,
    blink_active: bool,
}

impl PreeditPopup {
    pub(crate) fn new(
        text: Rc<RefCell<TextEngine>>,
        caret_jumped_flag: Rc<Cell<bool>>,
    ) -> Result<Self> {
        Ok(Self {
            surface: PopupSurface::new()?,
            text,
            glyph_locale: None,
            last_preedit: None,
            last_anchor: None,
            last_style: None,
            last_fallback_font: "Segoe UI".to_string(),
            last_fallback_size: 16.0,
            last_extra_below_px: 0,
            last_screen_rect: None,
            last_placed_above: false,
            pending_reposition: None,
            settle_pre_commit_rect: None,
            settle_retries_left: 0,
            initial_win32_caret: None,
            host_root_hwnd: None,
            caret_jumped_flag,
            on_repositioned: None,
            on_caret_jump_hide: None,
            caret_visible: true,
            blink_visual: true,
            blink_active: false,
        })
    }

    pub(crate) fn set_callbacks(
        &mut self,
        on_repositioned: Box<dyn Fn(RECT, bool)>,
        on_caret_jump_hide: Box<dyn Fn()>,
    ) {
        self.on_repositioned = Some(on_repositioned);
        self.on_caret_jump_hide = Some(on_caret_jump_hide);
    }

    pub(crate) fn register_target(shared: &Rc<RefCell<Self>>) {
        if let Ok(guard) = shared.try_borrow() {
            let key = guard.surface.hwnd().0 as isize;
            let weak = Rc::downgrade(shared);
            PREEDIT_TARGETS.with(|map| {
                map.borrow_mut().insert(key, weak);
            });
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.surface.hwnd()
    }

    pub(crate) fn is_hwnd_alive(&self) -> bool {
        self.surface.is_alive()
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.surface.is_visible()
    }

    #[allow(dead_code)]
    pub(crate) fn set_locale(&mut self, locale: &str) {
        if let Ok(mut t) = self.text.try_borrow_mut() {
            t.set_locale(locale);
        }
    }

    pub(crate) fn set_glyph_locale(&mut self, locale: Option<&'static str>) {
        self.glyph_locale = locale;
    }

    /// Measures the rendered pixel width of `sample_text` in the active host font/size
    /// so we can compensate immediately if a direct-commit host has not yet advanced
    /// `rcCaret` on the same frame as `WM_CHAR` / `SendInput`.
    pub(crate) fn measure_text_width_px(
        &mut self,
        sample_text: &str,
        anchor: CaretAnchor,
        host_style: Option<&HostPreeditStyle>,
        fallback_font_family: &str,
        fallback_font_size: f32,
    ) -> i32 {
        if sample_text.is_empty() {
            return 0;
        }
        let target_dpi = dpi_for_point(caret_anchor_point(anchor.rect));
        let scale = target_dpi / 96.0;
        let font_family = host_style
            .and_then(|s| s.font_family.as_deref())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if fallback_font_family.trim().is_empty() {
                    "Segoe UI"
                } else {
                    fallback_font_family
                }
            })
            .to_string();
        let font_size = compute_preedit_font_size(
            anchor,
            scale,
            host_style.and_then(|s| s.font_size_dip),
            fallback_font_size,
        );
        let style = TextStyle {
            font_family,
            font_size,
            weight: DWRITE_FONT_WEIGHT_NORMAL,
            color: super::rgba(0, 0, 0, 1.0),
        };
        let (tw, _) = self
            .text
            .try_borrow_mut()
            .ok()
            .and_then(|mut t| t.measure_text_in_locale(sample_text, &style, self.glyph_locale).ok())
            .unwrap_or((font_size * 0.6 * sample_text.chars().count() as f32, font_size));
        (tw * scale).round().max(1.0) as i32
    }

    /// Arms a two-stage settle timer (35ms -> 80ms max 1 retry) after a width-compensated
    /// direct commit so once the host finishes advancing `rcCaret`, the overlay snaps cleanly.
    pub(crate) fn arm_settle_after_commit(&mut self, pre_commit_rect: RECT) {
        self.settle_pre_commit_rect = Some(pre_commit_rect);
        self.settle_retries_left = 1;
        self.surface.arm_caret_settle_timer(CARET_SETTLE_STAGE1_MS);
    }

    /// Returns the pre-commit rect if a settle window is still active for the same caret.
    pub(crate) fn active_settle_origin(&self) -> Option<RECT> {
        self.settle_pre_commit_rect
    }

    fn stop_blink(&mut self) {
        if self.blink_active {
            self.surface.kill_caret_blink_timer();
            self.blink_active = false;
        }
    }

    fn restart_blink(&mut self) {
        self.caret_visible = true;
        if let Some(interval) = system_caret_blink_interval_ms() {
            self.blink_visual = true;
            self.surface.set_caret_blink_timer(interval);
            self.blink_active = true;
        } else {
            // Caret blink disabled in Windows Accessibility: keep virtual caret static
            // always-lit while still running a low-frequency watchdog for caret jumps
            // and foreground window changes.
            self.blink_visual = false;
            self.surface.set_caret_blink_timer(WATCHDOG_INTERVAL_MS);
            self.blink_active = true;
        }
    }

    pub(crate) fn hide(&mut self) {
        self.last_preedit = None;
        self.last_anchor = None;
        self.last_style = None;
        self.last_extra_below_px = 0;
        self.last_screen_rect = None;
        self.last_placed_above = false;
        self.pending_reposition = None;
        self.settle_pre_commit_rect = None;
        self.settle_retries_left = 0;
        self.initial_win32_caret = None;
        self.host_root_hwnd = None;
        self.caret_visible = true;
        self.stop_blink();
        self.surface.kill_caret_settle_timer();
        self.surface.hide();
    }

    pub(crate) fn schedule_reposition(&mut self, anchor: CaretAnchor) {
        if self.surface.is_visible() && self.last_preedit.is_some() {
            let already_queued = self.pending_reposition.is_some();
            self.pending_reposition = Some(anchor);
            if !already_queued {
                self.surface.post_preedit_reposition();
            }
        }
    }

    fn flush_pending_reposition(&mut self) {
        let Some(anchor) = self.pending_reposition.take() else {
            return;
        };
        if self.surface.is_visible()
            && let (Some(preedit), Some(style)) =
                (self.last_preedit.clone(), self.last_style.clone())
        {
            self.last_anchor = Some(anchor);
            if anchor.quality == CaretQuality::ExactLine {
                self.initial_win32_caret = query_win32_caret_rect();
            }
            if self
                .render(&preedit, anchor, &style, self.last_extra_below_px)
                .is_ok()
                && let Some(rect) = self.last_screen_rect
                && let Some(ref cb) = self.on_repositioned
            {
                cb(rect, self.last_placed_above);
            }
        }
    }

    fn tick_settle(&mut self) {
        let Some(pre_commit) = self.settle_pre_commit_rect else {
            return;
        };
        if !self.surface.is_visible() {
            self.settle_pre_commit_rect = None;
            self.settle_retries_left = 0;
            return;
        }
        let Some(cur) = query_win32_caret_rect() else {
            self.settle_pre_commit_rect = None;
            self.settle_retries_left = 0;
            return;
        };

        if cur.left == pre_commit.left && cur.top == pre_commit.top {
            // Host has not finished reflowing yet: allow at most 1 delayed retry (80ms)
            // before stopping cleanly (never poll indefinitely).
            if self.settle_retries_left > 0 {
                self.settle_retries_left -= 1;
                self.surface.arm_caret_settle_timer(CARET_SETTLE_STAGE2_MS);
            } else {
                self.settle_pre_commit_rect = None;
                self.initial_win32_caret = Some(cur);
            }
            return;
        }

        self.settle_pre_commit_rect = None;
        self.settle_retries_left = 0;
        // Update baseline Win32 caret so watchdog jump detection never mistakes
        // the host's own post-commit advance for an external mouse click.
        self.initial_win32_caret = Some(cur);
        if let (Some(preedit), Some(mut style)) =
            (self.last_preedit.clone(), self.last_style.clone())
        {
            // If the host wrapped onto a new line, fail closed to OutsideLine for the
            // active preedit until the next fresh probe so we never occlude wrapped text.
            if cur.top != pre_commit.top {
                style.inline_safe = false;
                self.last_style = Some(style.clone());
            }
            let settled = CaretAnchor::exact(cur);
            self.last_anchor = Some(settled);
            if self
                .render(&preedit, settled, &style, self.last_extra_below_px)
                .is_ok()
                && let Some(rect) = self.last_screen_rect
                && let Some(ref cb) = self.on_repositioned
            {
                cb(rect, self.last_placed_above);
            }
        }
    }

    fn dismiss_on_external_change(&mut self) {
        self.caret_jumped_flag.set(true);
        self.hide();
        if let Some(ref cb) = self.on_caret_jump_hide {
            cb();
        }
    }

    fn tick_blink(&mut self) {
        if !self.surface.is_visible() {
            self.stop_blink();
            return;
        }

        // Guard 1: Foreground root window changed or host window closed (catches
        // Alt+Tab / outside clicks when a sandboxed host delays or drops OnKillFocus).
        if let Some(host_root) = self.host_root_hwnd {
            let alive = unsafe { IsWindow(Some(host_root)).as_bool() };
            let fg = unsafe { GetForegroundWindow() };
            if !alive || (!fg.is_invalid() && fg != host_root) {
                self.dismiss_on_external_change();
                return;
            }
        }

        // Guard 2: Global zero-hook caret-jump detection (mouse click, wheel scroll,
        // or window drag inside a single-HWND host that did not fire TSF OnEndEdit).
        // Skip while a post-commit settle timer is pending.
        if self.settle_pre_commit_rect.is_none()
            && let Some(orig) = self.initial_win32_caret
            && let Some(cur) = query_win32_caret_rect()
        {
            let scale = dpi_for_point(caret_anchor_point(cur)) / 96.0;
            if has_caret_jumped(orig, cur, scale) {
                self.dismiss_on_external_change();
                return;
            }
        }

        if !self.blink_visual {
            return;
        }

        if let (Some(preedit), Some(anchor), Some(style)) = (
            self.last_preedit.clone(),
            self.last_anchor,
            self.last_style.clone(),
        ) {
            self.caret_visible = !self.caret_visible;
            let _ = self.render(&preedit, anchor, &style, self.last_extra_below_px);
        } else {
            self.stop_blink();
        }
    }

    /// Renders and shows the independent preedit box, returning `(screen_rect, placed_above)`
    /// so `CandidatePopup` docks in unified order without covering the host text line.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show(
        &mut self,
        preedit: &str,
        anchor: CaretAnchor,
        host_style: &HostPreeditStyle,
        fallback_font_family: &str,
        fallback_font_size: f32,
        extra_below_px: i32,
        host_hwnd: Option<HWND>,
    ) -> Result<Option<(RECT, bool)>> {
        if preedit.is_empty() {
            self.hide();
            return Ok(None);
        }
        if !self.surface.is_visible() {
            self.initial_win32_caret = query_win32_caret_rect();
            self.host_root_hwnd = host_hwnd
                .map(|h| unsafe { GetAncestor(h, GA_ROOT) })
                .filter(|h| !h.is_invalid());
        }
        self.last_preedit = Some(preedit.to_string());
        self.last_anchor = Some(anchor);
        self.last_style = Some(host_style.clone());
        self.last_fallback_font = if fallback_font_family.trim().is_empty() {
            "Segoe UI".to_string()
        } else {
            fallback_font_family.to_string()
        };
        self.last_fallback_size = if fallback_font_size > 0.0 {
            fallback_font_size
        } else {
            16.0
        };
        self.last_extra_below_px = extra_below_px.max(0);
        self.pending_reposition = None;

        // Keep caret solidly lit while actively typing; blinking resumes after pause.
        self.restart_blink();
        self.render(preedit, anchor, host_style, self.last_extra_below_px)?;
        Ok(self.last_screen_rect.map(|r| (r, self.last_placed_above)))
    }

    fn render(
        &mut self,
        preedit: &str,
        anchor: CaretAnchor,
        host_style: &HostPreeditStyle,
        extra_below_px: i32,
    ) -> Result<()> {
        let anchor_pt = caret_anchor_point(anchor.rect);
        let target_dpi = dpi_for_point(anchor_pt);
        let scale = target_dpi / 96.0;
        let work = monitor_work_area(anchor_pt);

        let font_family = host_style
            .font_family
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.last_fallback_font)
            .to_string();
        let font_size = compute_preedit_font_size(
            anchor,
            scale,
            host_style.font_size_dip,
            self.last_fallback_size,
        );
        let weight = match anchor.quality {
            CaretQuality::ExactLine => DWRITE_FONT_WEIGHT_NORMAL,
            CaretQuality::Fallback => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        };
        let style = TextStyle {
            font_family,
            font_size,
            weight,
            color: host_style.fg,
        };

        let (tw, th) = {
            let Ok(mut t) = self.text.try_borrow_mut() else {
                return Ok(());
            };
            t.measure_text_in_locale(preedit, &style, self.glyph_locale)?
        };
        let layout = compute_preedit_layout(
            anchor,
            work,
            scale,
            tw,
            th,
            extra_below_px,
            host_style.inline_safe,
        );

        let glyph_locale = self.glyph_locale;
        let caret_visible = self.caret_visible;
        let bg = host_style.bg;
        let border = host_style.border;
        let draw_border = match layout.mode {
            // In seamless inline mode with sampled host background, omit the outer
            // border so the preedit blends directly into the document surface.
            PreeditMode::Inline => !host_style.bg_sampled,
            PreeditMode::OutsideLine => true,
        };
        let underline = host_style.underline;
        let fg = host_style.fg;
        let Ok(mut text) = self.text.try_borrow_mut() else {
            return Ok(());
        };

        self.surface.draw_and_show_with_dpi(
            layout.x_px,
            layout.y_px,
            layout.width_dip,
            layout.height_dip,
            target_dpi,
            |dc, brush| {
                let card_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: layout.width_dip - 0.5,
                        bottom: layout.height_dip - 0.5,
                    },
                    radiusX: layout.radius,
                    radiusY: layout.radius,
                };
                unsafe {
                    brush.SetColor(&bg);
                    dc.FillRoundedRectangle(&card_rr, brush);
                    if draw_border {
                        brush.SetColor(&border);
                        dc.DrawRoundedRectangle(&card_rr, brush, 1.0, None);
                    }
                }

                let text_top = ((layout.height_dip - th) * 0.45).max(0.5);
                let clip_right = (layout.width_dip
                    - layout.pad_right
                    - VIRTUAL_CARET_GAP_DIP
                    - VIRTUAL_CARET_WIDTH_DIP)
                    .max(layout.pad_left + 2.0);
                let clip_rect = D2D_RECT_F {
                    left: layout.pad_left,
                    top: 0.0,
                    right: clip_right,
                    bottom: layout.height_dip,
                };
                let draw_rect = D2D_RECT_F {
                    left: layout.pad_left - layout.scroll_x,
                    top: text_top,
                    right: layout.pad_left - layout.scroll_x + tw + 8.0,
                    bottom: layout.height_dip,
                };

                unsafe {
                    dc.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let text_res =
                    text.draw_text_in_locale(dc, brush, preedit, &style, &draw_rect, glyph_locale);
                unsafe {
                    dc.PopAxisAlignedClip();
                }
                text_res?;

                // Dashed underline mimicking native TSF inline composition cue.
                let underline_w = layout.visible_text_w.max(6.0);
                let underline_y = (text_top + th + 0.25).min(layout.height_dip - 1.75);
                let mut dot_x = layout.pad_left;
                let end_x = (layout.pad_left + underline_w).min(clip_right);
                unsafe {
                    brush.SetColor(&underline);
                    while dot_x < end_x {
                        let dot_r = (dot_x + 2.0).min(end_x);
                        dc.FillRectangle(
                            &D2D_RECT_F {
                                left: dot_x,
                                top: underline_y,
                                right: dot_r,
                                bottom: underline_y + 1.25,
                            },
                            brush,
                        );
                        dot_x += 4.0;
                    }
                }

                // Trailing virtual caret (blinks at system GetCaretBlinkTime rate).
                if caret_visible {
                    let caret_x = (layout.pad_left + layout.visible_text_w + VIRTUAL_CARET_GAP_DIP)
                        .min(layout.width_dip - layout.pad_right - VIRTUAL_CARET_WIDTH_DIP)
                        .max(layout.pad_left);
                    let caret_top = text_top.max(1.0);
                    let caret_bottom =
                        (text_top + th).min(layout.height_dip - 2.0).max(caret_top + 6.0);
                    unsafe {
                        brush.SetColor(&fg);
                        dc.FillRectangle(
                            &D2D_RECT_F {
                                left: caret_x,
                                top: caret_top,
                                right: caret_x + VIRTUAL_CARET_WIDTH_DIP,
                                bottom: caret_bottom,
                            },
                            brush,
                        );
                    }
                }
                Ok(())
            },
        )?;

        self.last_screen_rect = Some(layout.screen_rect);
        self.last_placed_above = layout.placed_above;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_hd_work() -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }

    #[test]
    fn exact_line_prefers_probed_host_font_size_and_clamps_zoomed_carets() {
        let normal = CaretAnchor::exact(RECT {
            left: 200,
            top: 300,
            right: 202,
            bottom: 324,
        });
        assert_eq!(compute_preedit_font_size(normal, 1.0, Some(15.0), 16.0), 15.0);
        assert!((compute_preedit_font_size(normal, 1.0, None, 16.0) - 20.16).abs() < 0.05);

        let zoomed = CaretAnchor::exact(RECT {
            left: 200,
            top: 300,
            right: 202,
            bottom: 420,
        });
        assert_eq!(compute_preedit_font_size(zoomed, 1.0, None, 16.0), 28.0);
    }

    #[test]
    fn blank_right_side_uses_seamless_inline_centered_on_host_line() {
        let anchor = CaretAnchor::exact(RECT {
            left: 300,
            top: 200,
            right: 302,
            bottom: 224,
        });
        let layout = compute_preedit_layout(anchor, full_hd_work(), 1.0, 80.0, 18.0, 160, true);
        assert_eq!(layout.mode, PreeditMode::Inline);
        assert!(!layout.placed_above);
        assert_eq!(layout.x_px, 300);
        assert!((layout.y_px - 201).abs() <= 1);
    }

    #[test]
    fn unsafe_or_occupied_right_side_fails_closed_to_outside_line() {
        let anchor = CaretAnchor::exact(RECT {
            left: 300,
            top: 200,
            right: 302,
            bottom: 224,
        });
        let layout = compute_preedit_layout(anchor, full_hd_work(), 1.0, 80.0, 18.0, 160, false);
        assert_eq!(layout.mode, PreeditMode::OutsideLine);
        assert!(!layout.placed_above);
        assert!(layout.screen_rect.top >= anchor.rect.bottom + 2);
    }

    #[test]
    fn abnormal_caret_geometry_fails_closed_to_outside_line() {
        // Wide block selection rect (width 40px) must never trigger inline mode.
        let block_sel = CaretAnchor::exact(RECT {
            left: 300,
            top: 200,
            right: 340,
            bottom: 224,
        });
        let layout = compute_preedit_layout(block_sel, full_hd_work(), 1.0, 80.0, 18.0, 160, true);
        assert_eq!(layout.mode, PreeditMode::OutsideLine);
    }

    #[test]
    fn combined_stack_height_flips_outside_preedit_above_caret_near_bottom() {
        let anchor = CaretAnchor::exact(RECT {
            left: 300,
            top: 920,
            right: 302,
            bottom: 944,
        });
        let layout = compute_preedit_layout(anchor, full_hd_work(), 1.0, 80.0, 18.0, 200, false);
        assert_eq!(layout.mode, PreeditMode::OutsideLine);
        assert!(layout.placed_above);
        assert!(layout.screen_rect.bottom <= anchor.rect.top - 2);
    }

    #[test]
    fn dynamic_cap_triggers_left_scroll_when_exceeding_right_space() {
        let anchor = CaretAnchor::exact(RECT {
            left: 1600,
            top: 300,
            right: 1602,
            bottom: 324,
        });
        let layout = compute_preedit_layout(anchor, full_hd_work(), 1.0, 500.0, 18.0, 0, true);
        assert_eq!(layout.mode, PreeditMode::Inline);
        assert_eq!(layout.x_px, 1600);
        assert!((layout.width_dip - 310.0).abs() < 0.5);
        assert!(layout.scroll_x > 180.0);
        assert!(layout.screen_rect.right <= 1910);
    }

    #[test]
    fn jammed_right_edge_demotes_to_outside_line_before_sliding_left() {
        let anchor = CaretAnchor::exact(RECT {
            left: 1890,
            top: 300,
            right: 1892,
            bottom: 324,
        });
        let layout = compute_preedit_layout(anchor, full_hd_work(), 1.0, 200.0, 18.0, 0, true);
        // Demoted to OutsideLine so sliding left never covers committed text on the line!
        assert_eq!(layout.mode, PreeditMode::OutsideLine);
        assert!((layout.width_dip - MIN_USABLE_WIDTH_DIP).abs() < 0.5);
        assert!(layout.x_px < 1890);
        assert!(layout.screen_rect.right <= 1910);
        assert!(layout.scroll_x > 0.0);
    }

    #[test]
    fn caret_jump_detector_scales_with_dpi() {
        let orig = RECT {
            left: 400,
            top: 300,
            right: 402,
            bottom: 324,
        };
        let jitter = RECT {
            left: 404,
            top: 302,
            right: 406,
            bottom: 326,
        };
        let jumped = RECT {
            left: 400,
            top: 360,
            right: 402,
            bottom: 384,
        };
        assert!(!has_caret_jumped(orig, jitter, 1.0));
        assert!(has_caret_jumped(orig, jumped, 1.0));
        assert!(has_caret_jumped(orig, jumped, 2.0));
    }
}
