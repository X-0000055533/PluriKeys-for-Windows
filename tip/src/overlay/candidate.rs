// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Geometric Direct2D candidate popup renderer (zero CSS/flexbox dependencies).
//!
//! Renders both `PanelPresentation::Standard(CandidatePanelView)` and
//! `PanelPresentation::Extended(ExtendedPanelView)` (1-pane 5-column table and
//! 2-pane `188 + 6 + 604` DIP cascade view) in PluriKeys' fixed Light Classic
//! Blue palette (`#007AFF` selection highlights), with 1:1 geometry, scrollbar,
//! user-configured `font_family` / `font_size`, and 30fps horizontal marquee
//! scrolling for overflowing selected table cells.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Instant;

use anyhow::Result;
use plurikeys_core::{CandidatePanelView, ExtendedPanelView, PanelPresentation};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ROUNDED_RECT, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD,
};

use super::preview_symbol::{draw_preview_glyph, measure_preview_glyph};
use super::{PopupSurface, TextEngine, TextStyle, clamp_popup_position, dpi_for_point, rgba};

const FG: D2D1_COLOR_F = rgba(29, 29, 31, 1.0);
const MUTED: D2D1_COLOR_F = rgba(110, 110, 115, 1.0);
const BG: D2D1_COLOR_F = rgba(244, 244, 246, 1.0);
const HEADER_BG: D2D1_COLOR_F = rgba(255, 255, 255, 1.0);
const BORDER: D2D1_COLOR_F = rgba(0, 0, 0, 0.125);
const DIVIDER: D2D1_COLOR_F = rgba(0, 0, 0, 0.08);
const SEL_ACTIVE: D2D1_COLOR_F = rgba(0, 122, 255, 0.22);
const SEL_INACTIVE: D2D1_COLOR_F = rgba(0, 122, 255, 0.10);
const TABLE_SEL_ACTIVE: D2D1_COLOR_F = rgba(0, 122, 255, 0.16);
const TABLE_SEL_INACTIVE: D2D1_COLOR_F = rgba(0, 122, 255, 0.07);
const SCROLL_TRACK: D2D1_COLOR_F = rgba(0, 0, 0, 0.05);
const SCROLL_THUMB: D2D1_COLOR_F = rgba(0, 0, 0, 0.24);
const PREEDIT_UNDERLINE: D2D1_COLOR_F = rgba(0, 122, 255, 0.72);
const PREEDIT_MIN_WIDTH: f32 = 44.0;
const PREEDIT_EXT_GAP: f32 = 4.0;

// Standard candidate panel 1:1 geometry
const MIN_PANEL_WIDTH: f32 = 170.0;
const MAX_PANEL_WIDTH: f32 = 640.0;
const MAX_STANDARD_ROWS: usize = 10;

// Extended table & cascade 1:1 geometry (matches plurikeys_core's 8-row viewport)
const EXT_MAX_ROWS: usize = 8;
const EXT_HEADER_HEIGHT: f32 = 28.0;
const EXT_ROW_HEIGHT: f32 = 30.0;
const EXT_FOOTER_HEIGHT: f32 = 28.0;
const EXT_SCROLLBAR_WIDTH: f32 = 12.0;
const EXTENDED_TABLE_WIDTH: f32 = 604.0;
const CASCADE_LEFT_WIDTH: f32 = 188.0;
const CASCADE_GAP: f32 = 6.0;
const EXT_COL_WEIGHTS: [f32; 5] = [0.095, 0.290, 0.190, 0.265, 0.160];

// 30fps horizontal marquee scrolling constants
const MARQUEE_INTERVAL_MS: u32 = 33;
const MARQUEE_DELAY_SECS: f32 = 0.8;
const MARQUEE_SPEED: f32 = 30.0; // DIPs per second
const MARQUEE_END_PAUSE: f32 = 0.6;

thread_local! {
    static MARQUEE_TARGETS: RefCell<HashMap<isize, Weak<RefCell<CandidatePopup>>>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn on_marquee_timer(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let target = MARQUEE_TARGETS.with(|map| map.borrow().get(&key).and_then(Weak::upgrade));
    if let Some(popup) = target {
        if let Ok(mut guard) = popup.try_borrow_mut() {
            guard.tick_marquee();
        }
    } else {
        MARQUEE_TARGETS.with(|map| {
            map.borrow_mut().remove(&key);
        });
    }
}

pub(crate) fn on_reposition_message(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let target = MARQUEE_TARGETS.with(|map| map.borrow().get(&key).and_then(Weak::upgrade));
    if let Some(popup) = target {
        if let Ok(mut guard) = popup.try_borrow_mut() {
            guard.flush_pending_reposition();
        }
    } else {
        MARQUEE_TARGETS.with(|map| {
            map.borrow_mut().remove(&key);
        });
    }
}

pub(crate) fn unregister_marquee_target(hwnd: HWND) {
    let key = hwnd.0 as isize;
    MARQUEE_TARGETS.with(|map| {
        map.borrow_mut().remove(&key);
    });
}

pub(crate) struct CandidatePopup {
    surface: PopupSurface,
    text: TextEngine,
    font_family: String,
    font_size: f32,
    glyph_locale: Option<&'static str>,
    last_panel: Option<PanelPresentation>,
    last_preedit: Option<String>,
    last_caret: Option<RECT>,
    pending_reposition: Option<RECT>,
    marquee_key: Option<(usize, String)>,
    marquee_start: Instant,
    marquee_active: bool,
}

impl CandidatePopup {
    pub(crate) fn new(locale: &str) -> Result<Self> {
        Ok(Self {
            surface: PopupSurface::new()?,
            text: TextEngine::new(locale)?,
            font_family: "Segoe UI".to_string(),
            font_size: 16.0,
            glyph_locale: None,
            last_panel: None,
            last_preedit: None,
            last_caret: None,
            pending_reposition: None,
            marquee_key: None,
            marquee_start: Instant::now(),
            marquee_active: false,
        })
    }

    pub(crate) fn register_marquee_target(shared: &Rc<RefCell<Self>>) {
        if let Ok(guard) = shared.try_borrow() {
            let key = guard.surface.hwnd().0 as isize;
            let weak = Rc::downgrade(shared);
            MARQUEE_TARGETS.with(|map| {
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

    pub(crate) fn set_locale(&mut self, locale: &str) {
        self.text.set_locale(locale);
    }

    pub(crate) fn set_glyph_locale(&mut self, locale: Option<&'static str>) {
        self.glyph_locale = locale;
    }

    pub(crate) fn set_typography(&mut self, font_family: &str, font_size: f32) {
        self.font_family = if font_family.trim().is_empty() {
            "Segoe UI".to_string()
        } else {
            font_family.to_string()
        };
        self.font_size = if font_size > 0.0 {
            font_size.clamp(11.0, 32.0)
        } else {
            16.0
        };
    }

    pub(crate) fn hide(&mut self) {
        self.last_panel = None;
        self.last_preedit = None;
        self.last_caret = None;
        self.pending_reposition = None;
        self.marquee_key = None;
        self.stop_marquee();
        self.surface.hide();
    }

    /// Schedules an asynchronous reposition via `PostMessageW` so TSF
    /// `DoEditSession` callbacks never invoke `SetWindowPos` or GPU `Present`
    /// synchronously while holding the host document lock.
    pub(crate) fn schedule_reposition(&mut self, caret: RECT) {
        if self.surface.is_visible() && (self.last_panel.is_some() || self.last_preedit.is_some()) {
            let already_queued = self.pending_reposition.is_some();
            self.pending_reposition = Some(caret);
            if !already_queued {
                self.surface.post_reposition();
            }
        }
    }

    fn flush_pending_reposition(&mut self) {
        let Some(caret) = self.pending_reposition.take() else {
            return;
        };
        if self.surface.is_visible() && (self.last_panel.is_some() || self.last_preedit.is_some()) {
            let panel = self.last_panel.clone();
            let preedit = self.last_preedit.clone();
            let family = self.font_family.clone();
            let size = self.font_size;
            let _ = self.show(panel.as_ref(), preedit.as_deref(), caret, &family, size);
        }
    }

    fn stop_marquee(&mut self) {
        if self.marquee_active {
            self.surface.kill_marquee_timer();
            self.marquee_active = false;
        }
    }

    fn tick_marquee(&mut self) {
        if !self.surface.is_visible() {
            self.stop_marquee();
            return;
        }
        if let Some(caret) = self.last_caret
            && (self.last_panel.is_some() || self.last_preedit.is_some())
        {
            let panel = self.last_panel.clone();
            let preedit = self.last_preedit.clone();
            let _ = self.render(panel.as_ref(), preedit.as_deref(), caret);
        } else {
            self.stop_marquee();
        }
    }

    pub(crate) fn show(
        &mut self,
        panel: Option<&PanelPresentation>,
        preedit: Option<&str>,
        caret: RECT,
        font_family: &str,
        font_size: f32,
    ) -> Result<()> {
        let clean_preedit = preedit.filter(|s| !s.is_empty());
        if panel.is_none() && clean_preedit.is_none() {
            self.hide();
            return Ok(());
        }
        self.set_typography(font_family, font_size);
        let next_key = match panel {
            Some(PanelPresentation::Extended(view)) => view
                .rows
                .get(view.selected_index)
                .map(|r| (view.selected_index, r.glyph.clone())),
            _ => None,
        };
        if next_key != self.marquee_key {
            self.marquee_key = next_key;
            self.marquee_start = Instant::now();
        }
        self.last_panel = panel.cloned();
        self.last_preedit = clean_preedit.map(str::to_string);
        self.last_caret = Some(caret);
        self.pending_reposition = None;
        self.render(panel, clean_preedit, caret)
    }

    fn preedit_band_height(&self) -> f32 {
        (self.font_size + 12.0).max(28.0)
    }

    fn measure_preedit_pill(&mut self, preedit: &str) -> Result<(f32, f32)> {
        let style = TextStyle {
            font_family: self.font_family.clone(),
            font_size: self.font_size,
            weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
            color: FG,
        };
        let (tw, _) = self.text.measure_text(preedit, &style)?;
        let width = (tw + 28.0).clamp(PREEDIT_MIN_WIDTH, MAX_PANEL_WIDTH);
        Ok((width, self.preedit_band_height()))
    }

    fn render(
        &mut self,
        panel: Option<&PanelPresentation>,
        preedit: Option<&str>,
        caret: RECT,
    ) -> Result<()> {
        let preedit_pill = match preedit {
            Some(p) if !p.is_empty() => Some((p, self.measure_preedit_pill(p)?)),
            _ => None,
        };

        let (width_dip, height_dip, ext_y_offset) = match panel {
            Some(PanelPresentation::Standard(view)) => {
                let (w, h) = self.measure_standard(view, preedit_pill.map(|(_, (pw, ph))| (pw, ph)))?;
                (w, h, 0.0)
            }
            Some(PanelPresentation::Extended(view)) => {
                let (ew, eh) = measure_extended_dimensions(view);
                if let Some((_, (_, ph))) = preedit_pill {
                    let offset = ph + PREEDIT_EXT_GAP;
                    (ew, eh + offset, offset)
                } else {
                    (ew, eh, 0.0)
                }
            }
            None => {
                let Some((_, (pw, ph))) = preedit_pill else {
                    return Ok(());
                };
                (pw, ph, 0.0)
            }
        };

        let target_dpi = dpi_for_point(POINT {
            x: caret.left,
            y: caret.bottom,
        });
        let scale = target_dpi / 96.0;
        let width_px = (width_dip * scale).ceil() as i32;
        let height_px = (height_dip * scale).ceil() as i32;
        let (x_px, y_px) = clamp_popup_position(caret, width_px, height_px);

        let elapsed = self.marquee_start.elapsed().as_secs_f32();
        let mut needs_marquee = false;
        let font_family = self.font_family.clone();
        let font_size = self.font_size;
        let glyph_locale = self.glyph_locale;
        let text = &mut self.text;
        self.surface.draw_and_show_with_dpi(
            x_px,
            y_px,
            width_dip,
            height_dip,
            target_dpi,
            |dc, brush| match panel {
                Some(PanelPresentation::Standard(view)) => draw_standard(
                    dc,
                    brush,
                    text,
                    view,
                    preedit_pill.map(|(p, (_, ph))| (p, ph)),
                    width_dip,
                    height_dip,
                    &font_family,
                    font_size,
                    glyph_locale,
                ),
                Some(PanelPresentation::Extended(view)) => {
                    if let Some((p_text, (pw, ph))) = preedit_pill {
                        draw_preedit_pill_card(
                            dc,
                            brush,
                            text,
                            p_text,
                            pw,
                            ph,
                            &font_family,
                            font_size,
                            glyph_locale,
                        )?;
                    }
                    let mut saved_xf = windows_numerics::Matrix3x2::identity();
                    if ext_y_offset > 0.0 {
                        unsafe {
                            dc.GetTransform(&mut saved_xf);
                            let mut shifted = saved_xf;
                            shifted.M32 += ext_y_offset;
                            dc.SetTransform(&shifted);
                        }
                    }
                    let res = draw_extended(
                        dc,
                        brush,
                        text,
                        view,
                        width_dip,
                        height_dip - ext_y_offset,
                        &font_family,
                        font_size,
                        elapsed,
                    );
                    if ext_y_offset > 0.0 {
                        unsafe {
                            dc.SetTransform(&saved_xf);
                        }
                    }
                    let overflow = res?;
                    needs_marquee = overflow;
                    Ok(())
                }
                None => {
                    if let Some((p_text, (pw, ph))) = preedit_pill {
                        draw_preedit_pill_card(
                            dc,
                            brush,
                            text,
                            p_text,
                            pw,
                            ph,
                            &font_family,
                            font_size,
                            glyph_locale,
                        )?;
                    }
                    Ok(())
                }
            },
        )?;

        if needs_marquee {
            if !self.marquee_active {
                self.surface.set_marquee_timer(MARQUEE_INTERVAL_MS);
                self.marquee_active = true;
            }
        } else {
            self.stop_marquee();
        }
        Ok(())
    }

    fn measure_standard(
        &mut self,
        view: &CandidatePanelView,
        preedit_dim: Option<(f32, f32)>,
    ) -> Result<(f32, f32)> {
        let glyph_size = self.font_size;
        let row_h = (glyph_size + 14.0).max(30.0);
        let glyph_style = TextStyle {
            font_family: self.font_family.clone(),
            font_size: glyph_size,
            weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
            color: FG,
        };
        let ann_style = TextStyle {
            font_family: self.font_family.clone(),
            font_size: 11.5,
            weight: DWRITE_FONT_WEIGHT_NORMAL,
            color: MUTED,
        };
        let hint_style = TextStyle {
            font_family: self.font_family.clone(),
            font_size: 12.0,
            weight: DWRITE_FONT_WEIGHT_NORMAL,
            color: MUTED,
        };
        let notice_style = TextStyle {
            font_family: self.font_family.clone(),
            font_size: 13.0,
            weight: DWRITE_FONT_WEIGHT_MEDIUM,
            color: FG,
        };

        let (preedit_w, preedit_extra_h) = match preedit_dim {
            Some((pw, ph)) => (pw, ph + 1.0),
            None => (0.0, 0.0),
        };
        let mut max_w = MIN_PANEL_WIDTH.max(preedit_w);
        if let Some(ref notice) = view.notice
            && view.rows.is_empty()
        {
            let (nw, _) = self.text.measure_text(notice, &notice_style)?;
            max_w = max_w.max(nw.min(MAX_PANEL_WIDTH - 32.0) + 32.0);
            let width = max_w.clamp(MIN_PANEL_WIDTH, MAX_PANEL_WIDTH);
            return Ok((width, preedit_extra_h + 12.0 + row_h));
        }

        let (start, end) = standard_visible_window(view.rows.len(), view.selected_index);
        for row in &view.rows[start..end] {
            let (gw, _) = measure_preview_glyph(
                &mut self.text,
                &row.glyph,
                row.preview_style,
                &glyph_style,
                self.glyph_locale,
            )?;
            let mut row_w = 16.0 + gw.max(22.0) + 12.0;
            if let Some(ref ann) = row.annotation
                && !ann.is_empty()
            {
                let (aw, _) = self.text.measure_text(ann, &ann_style)?;
                row_w += 8.0 + aw.min(460.0);
            }
            if let Some(ref hint) = row.hint
                && !hint.is_empty()
            {
                let bracketed = format!("[{hint}]");
                let (hw, _) = self.text.measure_text(&bracketed, &hint_style)?;
                row_w += 8.0 + hw;
            }
            max_w = max_w.max(row_w + 14.0);
        }

        let width = max_w.clamp(MIN_PANEL_WIDTH, MAX_PANEL_WIDTH);
        let visible_rows = end.saturating_sub(start);
        let rows_h = (visible_rows as f32) * row_h;
        let height = preedit_extra_h + 12.0 + rows_h;
        Ok((width, height))
    }
}

pub(crate) fn measure_extended_dimensions(view: &ExtendedPanelView) -> (f32, f32) {
    let visible_rows = view.rows.len().min(EXT_MAX_ROWS).max(1);
    let right_h = EXT_HEADER_HEIGHT
        + 4.0
        + (visible_rows as f32) * EXT_ROW_HEIGHT
        + 6.0
        + EXT_FOOTER_HEIGHT;

    if let Some(ref cascade) = view.cascade {
        let left_rows = cascade.categories.len().min(EXT_MAX_ROWS).max(1);
        let left_h = 8.0 + (left_rows as f32) * EXT_ROW_HEIGHT + 6.0 + EXT_FOOTER_HEIGHT;
        (
            CASCADE_LEFT_WIDTH + CASCADE_GAP + EXTENDED_TABLE_WIDTH,
            right_h.max(left_h),
        )
    } else {
        (EXTENDED_TABLE_WIDTH, right_h)
    }
}

fn footer_text_top(panel_height: f32, measured_text_h: f32) -> f32 {
    let band_top = panel_height - EXT_FOOTER_HEIGHT;
    let usable_h = (EXT_FOOTER_HEIGHT - 2.0).max(1.0);
    band_top + ((usable_h - measured_text_h) * 0.5).max(3.0)
}

fn standard_visible_window(total: usize, selected: usize) -> (usize, usize) {
    if total <= MAX_STANDARD_ROWS {
        return (0, total);
    }
    let half = MAX_STANDARD_ROWS / 2;
    let start = selected
        .saturating_sub(half)
        .min(total - MAX_STANDARD_ROWS);
    (start, start + MAX_STANDARD_ROWS)
}

fn marquee_offset(elapsed: f32, max_shift: f32) -> f32 {
    if max_shift <= 0.5 || elapsed <= MARQUEE_DELAY_SECS {
        return 0.0;
    }
    let travel = max_shift / MARQUEE_SPEED;
    let cycle = MARQUEE_DELAY_SECS + travel + MARQUEE_END_PAUSE;
    let phase = elapsed % cycle;
    if phase <= MARQUEE_DELAY_SECS {
        0.0
    } else if phase >= MARQUEE_DELAY_SECS + travel {
        max_shift
    } else {
        (phase - MARQUEE_DELAY_SECS) * MARQUEE_SPEED
    }
}

fn fill_card(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    radius: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        brush.SetColor(&BG);
        dc.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&BORDER);
        dc.DrawRoundedRectangle(&rr, brush, 1.0, None);
    }
}

fn draw_scrollbar(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    track: D2D_RECT_F,
    total_items: usize,
    visible_items: usize,
    first_visible: usize,
) {
    if total_items <= visible_items || visible_items == 0 {
        return;
    }
    let track_h = (track.bottom - track.top).max(16.0);
    let thumb_h = ((visible_items as f32 / total_items as f32) * track_h).clamp(18.0, track_h);
    let max_scroll = total_items.saturating_sub(visible_items).max(1) as f32;
    let ratio = (first_visible as f32 / max_scroll).clamp(0.0, 1.0);
    let thumb_top = track.top + ratio * (track_h - thumb_h);

    let track_rr = D2D1_ROUNDED_RECT {
        rect: track,
        radiusX: 3.0,
        radiusY: 3.0,
    };
    let thumb_rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: track.left,
            top: thumb_top,
            right: track.right,
            bottom: thumb_top + thumb_h,
        },
        radiusX: 3.0,
        radiusY: 3.0,
    };
    unsafe {
        brush.SetColor(&SCROLL_TRACK);
        dc.FillRoundedRectangle(&track_rr, brush);
        brush.SetColor(&SCROLL_THUMB);
        dc.FillRoundedRectangle(&thumb_rr, brush);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_preedit_text_with_underline(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    text: &mut TextEngine,
    preedit: &str,
    left: f32,
    top: f32,
    right: f32,
    band_h: f32,
    font_family: &str,
    font_size: f32,
    glyph_locale: Option<&str>,
) -> Result<()> {
    let style = TextStyle {
        font_family: font_family.to_string(),
        font_size,
        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        color: FG,
    };
    let (tw, th) = text.measure_text(preedit, &style)?;
    let avail_w = (right - left).max(12.0);
    let text_top = top + ((band_h - th) * 0.44).max(2.0);
    let rect = D2D_RECT_F {
        left,
        top: text_top,
        right,
        bottom: top + band_h - 2.0,
    };
    text.draw_text_in_locale(dc, brush, preedit, &style, &rect, glyph_locale)?;

    // Subtle dotted underline mimicking Windows' native TSF inline preedit cue.
    let underline_w = tw.min(avail_w).max(8.0);
    let underline_y = (text_top + th + 1.0).min(top + band_h - 3.5);
    let mut dot_x = left;
    let end_x = left + underline_w;
    unsafe {
        brush.SetColor(&PREEDIT_UNDERLINE);
        while dot_x < end_x {
            let dot_r = (dot_x + 2.0).min(end_x);
            dc.FillRectangle(
                &D2D_RECT_F {
                    left: dot_x,
                    top: underline_y,
                    right: dot_r,
                    bottom: underline_y + 1.5,
                },
                brush,
            );
            dot_x += 4.0;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_preedit_pill_card(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    text: &mut TextEngine,
    preedit: &str,
    width: f32,
    height: f32,
    font_family: &str,
    font_size: f32,
    glyph_locale: Option<&str>,
) -> Result<()> {
    fill_card(
        dc,
        brush,
        D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: width - 0.5,
            bottom: height - 0.5,
        },
        8.0,
    );
    draw_preedit_text_with_underline(
        dc,
        brush,
        text,
        preedit,
        14.0,
        0.0,
        width - 14.0,
        height,
        font_family,
        font_size,
        glyph_locale,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_standard(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    text: &mut TextEngine,
    view: &CandidatePanelView,
    preedit: Option<(&str, f32)>,
    width: f32,
    height: f32,
    font_family: &str,
    font_size: f32,
    glyph_locale: Option<&str>,
) -> Result<()> {
    fill_card(
        dc,
        brush,
        D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: width - 0.5,
            bottom: height - 0.5,
        },
        9.0,
    );

    let row_h = (font_size + 14.0).max(30.0);
    let glyph_style = TextStyle {
        font_family: font_family.to_string(),
        font_size,
        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        color: FG,
    };
    let ann_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: 11.5,
        weight: DWRITE_FONT_WEIGHT_NORMAL,
        color: MUTED,
    };
    let hint_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: 12.0,
        weight: DWRITE_FONT_WEIGHT_NORMAL,
        color: MUTED,
    };
    let notice_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: 13.0,
        weight: DWRITE_FONT_WEIGHT_MEDIUM,
        color: FG,
    };

    let mut y = 6.0f32;
    if let Some((preedit_text, band_h)) = preedit {
        draw_preedit_text_with_underline(
            dc,
            brush,
            text,
            preedit_text,
            14.0,
            0.5,
            width - 14.0,
            band_h,
            font_family,
            font_size,
            glyph_locale,
        )?;
        unsafe {
            brush.SetColor(&DIVIDER);
            dc.FillRectangle(
                &D2D_RECT_F {
                    left: 8.0,
                    top: band_h,
                    right: width - 8.0,
                    bottom: band_h + 1.0,
                },
                brush,
            );
        }
        y = band_h + 7.0;
    }
    if let Some(ref notice) = view.notice
        && view.rows.is_empty()
    {
        let notice_top = y + ((row_h - 13.0) * 0.42).max(4.0);
        text.draw_text_ellipsis(
            dc,
            brush,
            notice,
            &notice_style,
            &D2D_RECT_F {
                left: 14.0,
                top: notice_top,
                right: width - 14.0,
                bottom: y + row_h - 2.0,
            },
        )?;
        return Ok(());
    }

    let (start, end) = standard_visible_window(view.rows.len(), view.selected_index);
    for (offset, row) in view.rows[start..end].iter().enumerate() {
        let idx = start + offset;
        let row_rect = D2D_RECT_F {
            left: 6.0,
            top: y,
            right: width - 6.0,
            bottom: y + row_h - 2.0,
        };
        if idx == view.selected_index {
            let rr = D2D1_ROUNDED_RECT {
                rect: row_rect,
                radiusX: 6.0,
                radiusY: 6.0,
            };
            unsafe {
                brush.SetColor(&SEL_ACTIVE);
                dc.FillRoundedRectangle(&rr, brush);
            }
        }

        let (gw, _) =
            measure_preview_glyph(text, &row.glyph, row.preview_style, &glyph_style, glyph_locale)?;
        let glyph_rect = D2D_RECT_F {
            left: 14.0,
            top: y + 3.0,
            right: 14.0 + gw.max(24.0) + 4.0,
            bottom: y + row_h - 2.0,
        };
        let drawn = draw_preview_glyph(
            dc,
            text,
            brush,
            &row.glyph,
            row.preview_style,
            &glyph_style,
            &glyph_rect,
        )?;
        if !drawn {
            text.draw_text_in_locale(
                dc,
                brush,
                &row.glyph,
                &glyph_style,
                &glyph_rect,
                glyph_locale,
            )?;
        }

        let mut x = glyph_rect.right + 8.0;
        let ann_top = y + ((row_h - 11.5) * 0.42).max(4.0);
        let hint_top = y + ((row_h - 12.0) * 0.42).max(4.0);
        let hint_text = row
            .hint
            .as_deref()
            .filter(|h| !h.is_empty())
            .map(|h| format!("[{h}]"));
        let hint_reserve = if let Some(ref ht) = hint_text {
            let (hw, _) = text.measure_text(ht, &hint_style)?;
            hw + 12.0
        } else {
            0.0
        };
        if let Some(ref ann) = row.annotation
            && !ann.is_empty()
        {
            let (aw, _) = text.measure_text(ann, &ann_style)?;
            let avail_ann = ((width - 12.0 - hint_reserve) - x).clamp(24.0, 460.0);
            let drawn_w = aw.min(avail_ann);
            text.draw_text_ellipsis(
                dc,
                brush,
                ann,
                &ann_style,
                &D2D_RECT_F {
                    left: x,
                    top: ann_top,
                    right: (x + drawn_w + 1.0).min(width - 12.0),
                    bottom: y + row_h - 2.0,
                },
            )?;
            x += drawn_w + 8.0;
        }
        if let Some(ref ht) = hint_text
            && x < width - 12.0
        {
            text.draw_text_ellipsis(
                dc,
                brush,
                ht,
                &hint_style,
                &D2D_RECT_F {
                    left: x,
                    top: hint_top,
                    right: (width - 12.0).max(x + 1.0),
                    bottom: y + row_h - 2.0,
                },
            )?;
        }

        y += row_h;
    }

    Ok(())
}

/// Draws the Extended table (and optional left cascade pane). Returns `true` if
/// any cell on the selected row overflows its bounds and needs marquee animation.
#[allow(clippy::too_many_arguments)]
fn draw_extended(
    dc: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    text: &mut TextEngine,
    view: &ExtendedPanelView,
    width: f32,
    height: f32,
    font_family: &str,
    font_size: f32,
    elapsed: f32,
) -> Result<bool> {
    let header_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: 11.5,
        weight: DWRITE_FONT_WEIGHT_BOLD,
        color: MUTED,
    };
    let glyph_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: font_size.clamp(13.0, 20.0),
        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        color: FG,
    };
    let cell_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: 12.0,
        weight: DWRITE_FONT_WEIGHT_NORMAL,
        color: FG,
    };
    let muted_style = TextStyle {
        font_family: font_family.to_string(),
        font_size: 11.5,
        weight: DWRITE_FONT_WEIGHT_NORMAL,
        color: MUTED,
    };

    let (_, muted_line_h) = text.measure_text("1–8 / 14", &muted_style).unwrap_or((48.0, 17.0));
    let footer_divider_y = height - EXT_FOOTER_HEIGHT;

    let right_left = if let Some(ref cascade) = view.cascade {
        let left_rect = D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: CASCADE_LEFT_WIDTH - 0.5,
            bottom: height - 0.5,
        };
        fill_card(dc, brush, left_rect, 9.0);

        let has_left_scroll = cascade.categories.len() > EXT_MAX_ROWS;
        let left_content_right = if has_left_scroll {
            CASCADE_LEFT_WIDTH - EXT_SCROLLBAR_WIDTH - 4.0
        } else {
            CASCADE_LEFT_WIDTH - 6.0
        };

        let start = cascade.category_first_visible;
        let end = (start + EXT_MAX_ROWS).min(cascade.categories.len());
        let mut y = 8.0f32;
        for (offset, cat) in cascade.categories[start..end].iter().enumerate() {
            let abs_idx = start + offset;
            if abs_idx == cascade.category_selection {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 6.0,
                        top: y,
                        right: left_content_right,
                        bottom: y + EXT_ROW_HEIGHT - 2.0,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                unsafe {
                    brush.SetColor(if !cascade.focus_on_characters {
                        &SEL_ACTIVE
                    } else {
                        &SEL_INACTIVE
                    });
                    dc.FillRoundedRectangle(&rr, brush);
                }
            }
            text.draw_text_ellipsis(
                dc,
                brush,
                &cat.label,
                &cell_style,
                &D2D_RECT_F {
                    left: 12.0,
                    top: y + 5.0,
                    right: left_content_right - 4.0,
                    bottom: y + EXT_ROW_HEIGHT - 2.0,
                },
            )?;
            y += EXT_ROW_HEIGHT;
        }

        if has_left_scroll {
            draw_scrollbar(
                dc,
                brush,
                D2D_RECT_F {
                    left: CASCADE_LEFT_WIDTH - EXT_SCROLLBAR_WIDTH + 2.0,
                    top: 10.0,
                    right: CASCADE_LEFT_WIDTH - 4.0,
                    bottom: footer_divider_y - 4.0,
                },
                cascade.categories.len(),
                EXT_MAX_ROWS,
                cascade.category_first_visible,
            );
        }

        let footer_text = cascade
            .category_range_footer
            .as_deref()
            .unwrap_or(&cascade.category_navigation_hint);
        if !footer_text.is_empty() {
            unsafe {
                brush.SetColor(&DIVIDER);
                dc.FillRectangle(
                    &D2D_RECT_F {
                        left: 1.5,
                        top: footer_divider_y,
                        right: CASCADE_LEFT_WIDTH - 1.5,
                        bottom: footer_divider_y + 1.0,
                    },
                    brush,
                );
            }
            let left_footer_top = footer_text_top(height, muted_line_h);
            text.draw_text_ellipsis(
                dc,
                brush,
                footer_text,
                &muted_style,
                &D2D_RECT_F {
                    left: 10.0,
                    top: left_footer_top,
                    right: CASCADE_LEFT_WIDTH - 10.0,
                    bottom: height - 2.0,
                },
            )?;
        }

        CASCADE_LEFT_WIDTH + CASCADE_GAP
    } else {
        0.0
    };

    // Right 5-column table pane
    let table_rect = D2D_RECT_F {
        left: right_left + 0.5,
        top: 0.5,
        right: width - 0.5,
        bottom: height - 0.5,
    };
    fill_card(dc, brush, table_rect, 9.0);

    // Header strip (`EXT_HEADER_HEIGHT = 28.0`)
    unsafe {
        brush.SetColor(&HEADER_BG);
        dc.FillRectangle(
            &D2D_RECT_F {
                left: right_left + 1.5,
                top: 1.5,
                right: width - 1.5,
                bottom: EXT_HEADER_HEIGHT,
            },
            brush,
        );
        brush.SetColor(&DIVIDER);
        dc.FillRectangle(
            &D2D_RECT_F {
                left: right_left + 1.5,
                top: EXT_HEADER_HEIGHT,
                right: width - 1.5,
                bottom: EXT_HEADER_HEIGHT + 1.0,
            },
            brush,
        );
    }

    let has_scroll = view.rows.len() > EXT_MAX_ROWS;
    let right_pad = if has_scroll {
        EXT_SCROLLBAR_WIDTH + 6.0
    } else {
        10.0
    };
    let usable_w = (width - right_left - 10.0 - right_pad).max(100.0);
    let col_widths = [
        usable_w * EXT_COL_WEIGHTS[0],
        usable_w * EXT_COL_WEIGHTS[1],
        usable_w * EXT_COL_WEIGHTS[2],
        usable_w * EXT_COL_WEIGHTS[3],
        usable_w * EXT_COL_WEIGHTS[4],
    ];

    let header_top = ((EXT_HEADER_HEIGHT - muted_line_h) * 0.5).max(4.0);
    let mut cx = right_left + 10.0;
    for (col_idx, col_w) in col_widths.iter().enumerate() {
        text.draw_text_ellipsis(
            dc,
            brush,
            &view.column_headers[col_idx],
            &header_style,
            &D2D_RECT_F {
                left: cx,
                top: header_top,
                right: cx + *col_w - 6.0,
                bottom: EXT_HEADER_HEIGHT - 1.0,
            },
        )?;
        cx += *col_w;
    }

    // Visible rows (`EXT_MAX_ROWS = 8`, `EXT_ROW_HEIGHT = 30.0`)
    let start = view.first_visible;
    let end = (start + EXT_MAX_ROWS).min(view.rows.len());
    let mut y = EXT_HEADER_HEIGHT + 4.0;
    let mut needs_marquee = false;
    let row_right = width - right_pad + 4.0;

    for (offset, row) in view.rows[start..end].iter().enumerate() {
        let abs_idx = start + offset;
        let is_selected = abs_idx == view.selected_index;
        if is_selected {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: right_left + 6.0,
                    top: y,
                    right: row_right,
                    bottom: y + EXT_ROW_HEIGHT - 2.0,
                },
                radiusX: 5.0,
                radiusY: 5.0,
            };
            unsafe {
                brush.SetColor(if view.selection_active {
                    &TABLE_SEL_ACTIVE
                } else {
                    &TABLE_SEL_INACTIVE
                });
                dc.FillRoundedRectangle(&rr, brush);
            }
        }

        let mut x = right_left + 10.0;
        let glyph_rect = D2D_RECT_F {
            left: x,
            top: y + 3.0,
            right: x + col_widths[0] - 4.0,
            bottom: y + EXT_ROW_HEIGHT - 2.0,
        };
        let drawn = draw_preview_glyph(
            dc,
            text,
            brush,
            &row.glyph,
            row.preview_style,
            &glyph_style,
            &glyph_rect,
        )?;
        if !drawn {
            text.draw_text(dc, brush, &row.glyph, &glyph_style, &glyph_rect)?;
        }
        x += col_widths[0];

        let cols = [
            row.name.as_str(),
            row.common_languages.as_str(),
            row.note.as_str(),
            row.example.as_str(),
        ];
        for (i, val) in cols.iter().enumerate() {
            let w = col_widths[i + 1];
            let style = if i == 0 { &cell_style } else { &muted_style };
            let cell_rect = D2D_RECT_F {
                left: x,
                top: y + 5.0,
                right: (x + w - 6.0).max(x + 1.0),
                bottom: y + EXT_ROW_HEIGHT - 2.0,
            };
            let cell_w = cell_rect.right - cell_rect.left;
            if is_selected && !val.is_empty() {
                let (tw, _) = text.measure_text(val, style)?;
                if tw > cell_w + 1.0 {
                    needs_marquee = true;
                    let shift = marquee_offset(elapsed, tw - cell_w + 6.0);
                    let shifted_rect = D2D_RECT_F {
                        left: cell_rect.left - shift,
                        top: cell_rect.top,
                        right: cell_rect.left - shift + tw + 16.0,
                        bottom: cell_rect.bottom,
                    };
                    unsafe {
                        dc.PushAxisAlignedClip(&cell_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    }
                    let res = text.draw_text(dc, brush, val, style, &shifted_rect);
                    unsafe {
                        dc.PopAxisAlignedClip();
                    }
                    res?;
                } else {
                    text.draw_text(dc, brush, val, style, &cell_rect)?;
                }
            } else {
                text.draw_text_ellipsis(dc, brush, val, style, &cell_rect)?;
            }
            x += w;
        }

        y += EXT_ROW_HEIGHT;
    }

    if has_scroll {
        draw_scrollbar(
            dc,
            brush,
            D2D_RECT_F {
                left: width - EXT_SCROLLBAR_WIDTH + 2.0,
                top: EXT_HEADER_HEIGHT + 6.0,
                right: width - 4.0,
                bottom: footer_divider_y - 4.0,
            },
            view.rows.len(),
            EXT_MAX_ROWS,
            view.first_visible,
        );
    }

    // Bottom footer bar (navigation hint left, range footer right)
    if view.navigation_hint.is_some() || view.range_footer.is_some() {
        unsafe {
            brush.SetColor(&DIVIDER);
            dc.FillRectangle(
                &D2D_RECT_F {
                    left: right_left + 1.5,
                    top: footer_divider_y,
                    right: width - 1.5,
                    bottom: footer_divider_y + 1.0,
                },
                brush,
            );
        }
    }
    let footer_top = footer_text_top(height, muted_line_h);
    if let Some(ref hint) = view.navigation_hint {
        text.draw_text_ellipsis(
            dc,
            brush,
            hint,
            &muted_style,
            &D2D_RECT_F {
                left: right_left + 12.0,
                top: footer_top,
                right: (width - 110.0).max(right_left + 20.0),
                bottom: height - 2.0,
            },
        )?;
    }
    if let Some(ref range) = view.range_footer {
        let (rw, _) = text.measure_text(range, &muted_style)?;
        text.draw_text(
            dc,
            brush,
            range,
            &muted_style,
            &D2D_RECT_F {
                left: (width - 12.0 - rw).max(right_left + 12.0),
                top: footer_top,
                right: width - 12.0,
                bottom: height - 2.0,
            },
        )?;
    }

    Ok(needs_marquee)
}

#[cfg(test)]
mod tests {
    use super::*;
    use plurikeys_core::{DeliveredKey, ExtendedCharactersSession};

    #[test]
    fn extended_cascade_footer_has_full_line_height_and_row_clearance() {
        let mut ext = ExtendedCharactersSession::new();
        let _ = ext.handle_key(DeliveredKey::Text {
            text: "`".to_string(),
            uppercase: false,
            symbol_key: None,
            caps_lock: false,
        });
        let view = ext.panel_view("zh-Hans").expect("cascade panel view");
        let (w, h) = measure_extended_dimensions(&view);
        assert_eq!(w, CASCADE_LEFT_WIDTH + CASCADE_GAP + EXTENDED_TABLE_WIDTH);

        let left_rows_bottom = 8.0 + (EXT_MAX_ROWS as f32) * EXT_ROW_HEIGHT - 2.0;
        let footer_band_top = h - EXT_FOOTER_HEIGHT;
        assert!(
            footer_band_top - left_rows_bottom >= 6.0,
            "expected >= 6 DIP clearance between 8th row and footer divider, got {}",
            footer_band_top - left_rows_bottom
        );

        let cjk_line_h = 20.0;
        let top = footer_text_top(h, cjk_line_h);
        assert!(
            top + cjk_line_h <= h - 2.0,
            "20 DIP CJK footer text must fit cleanly inside panel bottom without clipping"
        );
    }
}
