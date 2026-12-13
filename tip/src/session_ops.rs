// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! TSF `ITfEditSession` operations and 3-tier caret rectangle discovery.
//!
//! Safeguards implemented here:
//! - Pass-through / commit transitions request `TF_ES_SYNC | TF_ES_READWRITE`
//!   first and fall back to `TF_ES_ASYNC | TF_ES_READWRITE` only if denied.
//! - Direct text commits with no active/pending composition use `InsertTextSession`
//!   (`ITfInsertAtSelection::InsertTextAtSelection`) without starting/ending an
//!   unnecessary composition.
//! - `will_end_composition` clears `GUID_PROP_ATTRIBUTE` and shifts composition
//!   start to end before `EndComposition` so Word/RichEdit never retain stray
//!   dotted underlines.
//! - Rapid async composition updates coalesce through a shared slot so out-of-order
//!   sessions never corrupt text.
//! - `TF_SELECTION.range` (`ManuallyDrop<Option<ITfRange>>`) is always unwrapped
//!   with `ManuallyDrop::into_inner` to prevent COM reference leaks.
//! - Never calls `range.ShiftStart(0)` on empty commits (CUAS/Acrobat quirk).
//! - `GUID_PROP_ATTRIBUTE` and post-commit `SetSelection` are non-fatal.
//! - 3-tier caret lookup: `GetTextExt` -> `GetGUIThreadInfo` + `ClientToScreen`
//!   -> `GetScreenExt`, rejecting all-zero `RECT`.
//! - Every `DoEditSession` callback runs inside `com_guard` (`FpGuard` + `catch_unwind`).

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::rc::Rc;

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::TextServices::{
    GUID_PROP_ATTRIBUTE, INSERT_TEXT_AT_SELECTION_FLAGS, ITfComposition, ITfCompositionSink,
    ITfContext, ITfContextComposition, ITfEditSession, ITfEditSession_Impl, ITfInsertAtSelection,
    ITfRange, TF_AE_NONE, TF_ANCHOR_END, TF_DEFAULT_SELECTION, TF_ES_ASYNC, TF_ES_READ,
    TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo};
use windows_core::{BOOL, ComObject, Interface, Result, implement};

use crate::fp_guard::com_guard;

#[derive(Debug, Clone, Default)]
pub(crate) struct PendingComposition {
    pub(crate) commit: String,
    pub(crate) preedit: String,
}

pub(crate) fn is_valid_rect(r: &RECT) -> bool {
    !(r.left == 0 && r.top == 0 && r.right == 0 && r.bottom == 0)
        && r.right >= r.left
        && r.bottom >= r.top
}

pub(crate) fn request_sync_or_async(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    let hr = unsafe {
        context.RequestEditSession(client_id, session, TF_ES_SYNC | TF_ES_READWRITE)
    };
    if hr.is_ok() {
        return Ok(());
    }
    let _ = unsafe {
        context.RequestEditSession(client_id, session, TF_ES_ASYNC | TF_ES_READWRITE)?
    };
    Ok(())
}

pub(crate) fn request_read_sync(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    let _ = unsafe { context.RequestEditSession(client_id, session, TF_ES_SYNC | TF_ES_READ)? };
    Ok(())
}

/// Resolves a usable caret screen rectangle using a 3-tier fallback chain.
pub(crate) fn query_caret_rect(
    context: &ITfContext,
    ec: u32,
    range: Option<&ITfRange>,
) -> Option<RECT> {
    // Tier 1: TSF active view `GetTextExt` on composition/selection range.
    if let Ok(view) = unsafe { context.GetActiveView() } {
        if let Some(r) = range {
            let mut rc = RECT::default();
            let mut clipped = BOOL::default();
            if unsafe { view.GetTextExt(ec, r, &mut rc, &mut clipped) }.is_ok()
                && is_valid_rect(&rc)
            {
                return Some(rc);
            }
        }

        // Tier 2: Win32 `GetGUIThreadInfo` caret + `ClientToScreen`.
        let mut gti = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetGUIThreadInfo(0, &mut gti) }.is_ok()
            && !gti.hwndCaret.is_invalid()
            && is_valid_rect(&gti.rcCaret)
        {
            let mut tl = POINT {
                x: gti.rcCaret.left,
                y: gti.rcCaret.top,
            };
            let mut br = POINT {
                x: gti.rcCaret.right,
                y: gti.rcCaret.bottom,
            };
            let ok1 = unsafe { ClientToScreen(gti.hwndCaret, &mut tl) }.as_bool();
            let ok2 = unsafe { ClientToScreen(gti.hwndCaret, &mut br) }.as_bool();
            if ok1 && ok2 {
                let screen_rc = RECT {
                    left: tl.x,
                    top: tl.y,
                    right: br.x,
                    bottom: br.y,
                };
                if is_valid_rect(&screen_rc) {
                    return Some(screen_rc);
                }
            }
        }

        // Tier 3: Active view screen bounding rectangle.
        if let Ok(ext) = unsafe { view.GetScreenExt() } && is_valid_rect(&ext) {
            return Some(ext);
        }
    }
    None
}

fn current_selection_range(context: &ITfContext, ec: u32) -> Result<Option<ITfRange>> {
    let mut sel = [TF_SELECTION::default()];
    let mut fetched = 0u32;
    unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched)? };
    let [first] = sel;
    let owned = ManuallyDrop::into_inner(first.range);
    if fetched == 0 {
        return Ok(None);
    }
    Ok(owned)
}

fn set_collapsed_selection(context: &ITfContext, ec: u32, range: &ITfRange) {
    if let Ok(cloned) = unsafe { range.Clone() } {
        let _ = unsafe { cloned.Collapse(ec, TF_ANCHOR_END) };
        let sel = [TF_SELECTION {
            range: ManuallyDrop::new(Some(cloned)),
            style: TF_SELECTIONSTYLE {
                ase: TF_AE_NONE,
                fInterimChar: false.into(),
            },
        }];
        let _ = unsafe { context.SetSelection(ec, &sel) };
        let [first] = sel;
        let _ = ManuallyDrop::into_inner(first.range);
    }
}

/// Clears preedit display attributes and collapses the composition range to its
/// end anchor right before `ITfComposition::EndComposition`, preventing stray
/// dotted underlines in Word / RichEdit hosts.
fn will_end_composition(context: &ITfContext, ec: u32, comp: &ITfComposition, range: &ITfRange) {
    if let Ok(prop) = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
        let _ = unsafe { prop.Clear(ec, range) };
    }
    if let Ok(end_range) = unsafe { range.Clone() } {
        let _ = unsafe { end_range.Collapse(ec, TF_ANCHOR_END) };
        let _ = unsafe { comp.ShiftStart(ec, &end_range) };
    }
    set_collapsed_selection(context, ec, range);
}

/// Direct text insertion session used when committing text with NO active or
/// pending composition (avoids redundant `StartComposition` + `EndComposition`).
#[implement(ITfEditSession)]
pub(crate) struct InsertTextSession {
    context: ITfContext,
    text: String,
    caret_out: Rc<RefCell<Option<RECT>>>,
}

impl InsertTextSession {
    pub(crate) fn new(
        context: ITfContext,
        text: String,
        caret_out: Rc<RefCell<Option<RECT>>>,
    ) -> ComObject<Self> {
        Self {
            context,
            text,
            caret_out,
        }
        .into()
    }
}

impl ITfEditSession_Impl for InsertTextSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            if self.text.is_empty() {
                return Ok(());
            }
            let utf16: Vec<u16> = self.text.encode_utf16().collect();
            let insert_at_sel: ITfInsertAtSelection = self.context.cast()?;
            let range = unsafe {
                insert_at_sel.InsertTextAtSelection(
                    ec,
                    INSERT_TEXT_AT_SELECTION_FLAGS(0),
                    &utf16,
                )?
            };
            set_collapsed_selection(&self.context, ec, &range);
            if let Some(rc) = query_caret_rect(&self.context, ec, Some(&range))
                && let Ok(mut out) = self.caret_out.try_borrow_mut()
            {
                *out = Some(rc);
            }
            Ok(())
        })
    }
}

#[implement(ITfEditSession)]
pub(crate) struct ComposeEditSession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ITfComposition>>>,
    sink: ITfCompositionSink,
    pending_slot: Rc<RefCell<Option<PendingComposition>>>,
    preedit_attr_atom: Option<VARIANT>,
    caret_out: Rc<RefCell<Option<RECT>>>,
    on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
}

impl ComposeEditSession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ITfComposition>>>,
        sink: ITfCompositionSink,
        pending_slot: Rc<RefCell<Option<PendingComposition>>>,
        preedit_attr_atom: Option<VARIANT>,
        caret_out: Rc<RefCell<Option<RECT>>>,
        on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            sink,
            pending_slot,
            preedit_attr_atom,
            caret_out,
            on_caret_updated,
        }
        .into()
    }
}

impl ITfEditSession_Impl for ComposeEditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let pending = self
                .pending_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(pending) = pending else {
                return Ok(());
            };

            let mut comp_opt = self
                .composition_slot
                .try_borrow()
                .ok()
                .and_then(|s| s.clone());

            // Start a new composition if we don't have one yet and have text to insert.
            if comp_opt.is_none() && (!pending.commit.is_empty() || !pending.preedit.is_empty()) {
                let insert_at_sel: ITfInsertAtSelection = self.context.cast()?;
                let range =
                    unsafe { insert_at_sel.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &[])? };
                let ctx_comp: ITfContextComposition = self.context.cast()?;
                let comp = unsafe { ctx_comp.StartComposition(ec, &range, &self.sink)? };
                if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                    *slot = Some(comp.clone());
                }
                comp_opt = Some(comp);
            }

            let Some(comp) = comp_opt else {
                return Ok(());
            };

            let comp_range = unsafe { comp.GetRange()? };

            // 1. Handle committed text (if any) at the start of the composition.
            if !pending.commit.is_empty() {
                let commit_w: Vec<u16> = pending.commit.encode_utf16().collect();
                let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();

                if preedit_w.is_empty() {
                    unsafe { comp_range.SetText(ec, 0, &commit_w)? };
                    will_end_composition(&self.context, ec, &comp, &comp_range);
                    let _ = unsafe { comp.EndComposition(ec) };
                    if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                        *slot = None;
                    }
                    return Ok(());
                } else {
                    let mut combined = commit_w.clone();
                    combined.extend_from_slice(&preedit_w);
                    unsafe { comp_range.SetText(ec, 0, &combined)? };

                    // Clear preedit display attribute on the whole range before advancing past commit.
                    if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                        let _ = unsafe { prop.Clear(ec, &comp_range) };
                    }

                    // Advance composition start past committed prefix (never shift by 0).
                    let shift_range = unsafe { comp_range.Clone()? };
                    let mut shifted = 0i32;
                    let _ = unsafe {
                        shift_range.ShiftStart(
                            ec,
                            commit_w.len() as i32,
                            &mut shifted,
                            std::ptr::null(),
                        )
                    };
                    let _ = unsafe { comp.ShiftStart(ec, &shift_range) };
                }
            } else {
                // 2. Pure preedit update (or clearing preedit).
                let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();
                unsafe { comp_range.SetText(ec, 0, &preedit_w)? };

                if preedit_w.is_empty() {
                    will_end_composition(&self.context, ec, &comp, &comp_range);
                    let _ = unsafe { comp.EndComposition(ec) };
                    if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                        *slot = None;
                    }
                    return Ok(());
                }
            }

            // Apply dotted preedit underline (non-fatal for bare/sandboxed hosts).
            if let Some(ref atom_var) = self.preedit_attr_atom
                && let Ok(active_range) = unsafe { comp.GetRange() }
                && let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) }
            {
                let _ = unsafe { prop.SetValue(ec, &active_range, atom_var) };
            }

            // Move caret to end of preedit and refresh caret coordinates immediately.
            if let Ok(active_range) = unsafe { comp.GetRange() } {
                set_collapsed_selection(&self.context, ec, &active_range);
                if let Some(rc) = query_caret_rect(&self.context, ec, Some(&active_range)) {
                    if let Ok(mut out) = self.caret_out.try_borrow_mut() {
                        *out = Some(rc);
                    }
                    if let Ok(cb_guard) = self.on_caret_updated.try_borrow()
                        && let Some(cb) = cb_guard.as_ref()
                    {
                        cb(rc);
                    }
                }
            }

            Ok(())
        })
    }
}

#[implement(ITfEditSession)]
pub(crate) struct EndCompositionSession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ITfComposition>>>,
    final_text: Option<String>,
}

impl EndCompositionSession {
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ITfComposition>>>,
        final_text: Option<String>,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            final_text,
        }
        .into()
    }
}

impl ITfEditSession_Impl for EndCompositionSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let comp = self
                .composition_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(comp) = comp else {
                return Ok(());
            };
            if let Ok(range) = unsafe { comp.GetRange() } {
                if let Some(ref text) = self.final_text {
                    let utf16: Vec<u16> = text.encode_utf16().collect();
                    let _ = unsafe { range.SetText(ec, 0, &utf16) };
                }
                will_end_composition(&self.context, ec, &comp, &range);
            }
            let _ = unsafe { comp.EndComposition(ec) };
            Ok(())
        })
    }
}

#[implement(ITfEditSession)]
pub(crate) struct CaretQuerySession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ITfComposition>>>,
    caret_out: Rc<RefCell<Option<RECT>>>,
}

impl CaretQuerySession {
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ITfComposition>>>,
        caret_out: Rc<RefCell<Option<RECT>>>,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            caret_out,
        }
        .into()
    }
}

impl ITfEditSession_Impl for CaretQuerySession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let active_comp = self
                .composition_slot
                .try_borrow()
                .ok()
                .and_then(|s| s.clone());
            let range = if let Some(ref comp) = active_comp {
                unsafe { comp.GetRange().ok() }
            } else {
                current_selection_range(&self.context, ec).ok().flatten()
            };
            if let Some(rc) = query_caret_rect(&self.context, ec, range.as_ref())
                && let Ok(mut out) = self.caret_out.try_borrow_mut()
            {
                *out = Some(rc);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_valid_rect_rejects_zero_and_inverted_rects() {
        assert!(!is_valid_rect(&RECT::default()));
        assert!(!is_valid_rect(&RECT {
            left: 100,
            top: 50,
            right: 90,
            bottom: 70,
        }));
        assert!(!is_valid_rect(&RECT {
            left: 100,
            top: 80,
            right: 120,
            bottom: 70,
        }));
        assert!(is_valid_rect(&RECT {
            left: 100,
            top: 50,
            right: 100,
            bottom: 70,
        }));
        assert!(is_valid_rect(&RECT {
            left: -500,
            top: 20,
            right: -498,
            bottom: 44,
        }));
    }
}
