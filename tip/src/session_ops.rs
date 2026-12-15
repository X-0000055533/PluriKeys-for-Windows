// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Adaptive TSF `ITfEditSession` operations, 3-tier read-only caret discovery,
//! post-commit boundary key FIFO replay, and self-healing direct Win32 text commit.
//!
//! Architecture:
//! - Standard hosts (Notepad, Word, browsers, VS Code, Terminal) use native inline
//!   `ITfComposition` with dotted preedit underline (`ComposeEditSession`) and fast-path
//!   `InsertTextSession` for composition-free commits.
//! - Unconsumed boundary keys (`Enter`, `Tab`, navigation keys) that terminate an active
//!   composition are attached to the edit session via [`PostCommitKeyReplay`] and replayed
//!   strictly *after* `DoEditSession` commits text—preventing `TF_ES_ASYNC` hosts
//!   (Discord, Slack, Chromium, Firefox, WPF) from firing `Enter` or `Tab` before commit.
//! - Sandboxed UIPI hosts (`acrobat.exe`, `acrord32.exe`, or `direct_commit_hosts`) use
//!   synchronous `SendMessageW(WM_CHAR)` first; runtime fallback on desktop hosts prefers
//!   `SendInput(KEYEVENTF_UNICODE)` first for atomic non-BMP surrogate-pair delivery.
//! - Caret positioning uses a 3-tier read-only chain (`GetTextExt` -> `GetGUIThreadInfo`
//!   -> window-bounded `GetCursorPos` / inset `GetScreenExt`) so popups never teleport
//!   across monitors when the mouse is parked elsewhere.

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::rc::Rc;

use windows::Win32::Foundation::{
    E_ACCESSDENIED, E_FAIL, E_NOINTERFACE, E_NOTIMPL, E_UNEXPECTED, HWND, LPARAM, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::{VARIANT, VT_UNKNOWN};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::TextServices::{
    GUID_PROP_ATTRIBUTE, GUID_PROP_INPUTSCOPE, INSERT_TEXT_AT_SELECTION_FLAGS, IS_PASSWORD,
    ITfComposition, ITfCompositionSink, ITfContext, ITfContextComposition, ITfEditSession,
    ITfEditSession_Impl, ITfInputScope, ITfInsertAtSelection, ITfRange, InputScope, TF_AE_NONE,
    TF_ANCHOR_END, TF_ANCHOR_START, TF_DEFAULT_SELECTION, TF_ES_ASYNC, TF_ES_READ,
    TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetGUIThreadInfo, GetWindowRect, IsWindow, IsWindowUnicode,
    SendMessageW, UNICODE_NOCHAR, WM_CHAR, WM_UNICHAR,
};
use windows_core::{BOOL, ComObject, Interface, Result, implement};

use crate::fp_guard::com_guard;
use crate::key_map::{PostCommitKeyReplay, replay_key_after_commit};

#[derive(Debug, Clone, Default)]
pub(crate) struct PendingComposition {
    pub(crate) commit: String,
    pub(crate) preedit: String,
    pub(crate) post_replay: Option<PostCommitKeyReplay>,
}

/// RAII scope guard marking edits initiated by PluriKeys itself so
/// `ITfTextEditSink::OnEndEdit` only reacts to external host/mouse selection edits.
struct OwnEditSessionGuard<'a>(&'a Cell<bool>);

impl<'a> OwnEditSessionGuard<'a> {
    fn enter(flag: &'a Cell<bool>) -> Self {
        flag.set(true);
        Self(flag)
    }
}

impl Drop for OwnEditSessionGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// NUL-terminated static buffer for 0-length UTF-16 slices passed across COM.
static EMPTY_UTF16_NUL: [u16; 1] = [0];

#[inline]
pub(crate) fn com_utf16_slice(buf: &[u16]) -> &[u16] {
    if buf.is_empty() {
        &EMPTY_UTF16_NUL[..0]
    } else {
        buf
    }
}

/// Validates a non-degenerate screen rectangle (rejects `(0,0,0,0)` AND zero-size
/// `(x, y, x, y)` uninitialized client-origin points returned on frame 1 by Chromium).
pub(crate) fn is_valid_rect(r: &RECT) -> bool {
    !(r.left == 0 && r.top == 0 && r.right == 0 && r.bottom == 0)
        && r.right >= r.left
        && r.bottom >= r.top
        && (r.right > r.left || r.bottom > r.top)
}

#[inline]
fn point_in_rect(pt: POINT, rc: &RECT) -> bool {
    pt.x >= rc.left && pt.x <= rc.right && pt.y >= rc.top && pt.y <= rc.bottom
}

/// Classifies whether a TSF write failure indicates a structurally incompatible host
/// (vs. a transient single-control rejection such as `maxlength` or busy state).
pub(crate) fn is_structural_tsf_failure(err: &windows_core::Error) -> bool {
    let hr = err.code();
    hr == E_NOTIMPL
        || hr == E_NOINTERFACE
        || hr == E_UNEXPECTED
        || hr == E_ACCESSDENIED
        || hr == E_FAIL
}

/// Requests a `TF_ES_SYNC | TF_ES_READWRITE` session first, checking BOTH the outer
/// COM `Result` and the inner `*phrSession` `HRESULT` (so `S_OK` + `TF_E_SYNCHRONOUS`
/// properly falls back to `TF_ES_ASYNC | TF_ES_READWRITE`).
pub(crate) fn request_sync_or_async(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    if let Ok(hr_session) =
        unsafe { context.RequestEditSession(client_id, session, TF_ES_SYNC | TF_ES_READWRITE) }
        && hr_session.is_ok()
    {
        return Ok(());
    }
    let hr_async =
        unsafe { context.RequestEditSession(client_id, session, TF_ES_ASYNC | TF_ES_READWRITE)? };
    hr_async.ok()
}

/// Attempts a strictly synchronous write session (`TF_ES_SYNC | TF_ES_READWRITE`) without
/// queueing an asynchronous fallback.
pub(crate) fn request_write_sync_only(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    let hr_session =
        unsafe { context.RequestEditSession(client_id, session, TF_ES_SYNC | TF_ES_READWRITE)? };
    hr_session.ok()
}

pub(crate) fn request_read_sync(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    let hr_session =
        unsafe { context.RequestEditSession(client_id, session, TF_ES_SYNC | TF_ES_READ)? };
    hr_session.ok()
}

/// Tier 2 caret lookup: Win32 `GetGUIThreadInfo` caret + `ClientToScreen`.
pub(crate) fn query_win32_caret_rect() -> Option<RECT> {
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
    None
}

/// Tier 3 fallback caret rectangle for custom/self-drawn/async windows without an
/// immediate `GetTextExt` or Win32 caret: bounds-checks `GetCursorPos` against the
/// active view/window so a mouse parked on a second monitor never teleports the popup
/// away from the focused window.
pub(crate) fn query_cursor_or_view_fallback_rect(
    context: &ITfContext,
    excluded_overlays: &[HWND; 2],
) -> Option<RECT> {
    let view_ext = unsafe { context.GetActiveView() }
        .ok()
        .and_then(|v| unsafe { v.GetScreenExt() }.ok())
        .filter(is_valid_rect)
        .or_else(|| {
            let hwnd = resolve_target_hwnd(Some(context), true, excluded_overlays)?;
            let mut wrc = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut wrc) }
                .ok()
                .filter(|_| is_valid_rect(&wrc))
                .map(|_| wrc)
        });

    let mut pt = POINT::default();
    let has_cursor = unsafe { GetCursorPos(&mut pt) }.is_ok();

    if let Some(ext) = view_ext {
        if has_cursor && point_in_rect(pt, &ext) {
            return Some(RECT {
                left: pt.x,
                top: pt.y,
                right: pt.x + 2,
                bottom: pt.y + 22,
            });
        }
        // Mouse is outside the focused window (e.g. parked on another monitor):
        // anchor cleanly inside the active view's top-left editing area.
        let x = (ext.left + 28).min(ext.right.saturating_sub(4));
        let y = (ext.top + 42).min(ext.bottom.saturating_sub(24));
        return Some(RECT {
            left: x,
            top: y,
            right: x + 2,
            bottom: y + 22,
        });
    }

    if has_cursor {
        let rc = RECT {
            left: pt.x,
            top: pt.y,
            right: pt.x + 2,
            bottom: pt.y + 22,
        };
        if is_valid_rect(&rc) {
            return Some(rc);
        }
    }
    None
}

/// Resolves a caret screen rectangle inside an edit session (Tier 1 -> Tier 2).
pub(crate) fn query_caret_rect(
    context: &ITfContext,
    ec: u32,
    range: Option<&ITfRange>,
) -> Option<RECT> {
    if let Some(r) = range
        && let Ok(view) = unsafe { context.GetActiveView() }
    {
        let mut rc = RECT::default();
        let mut clipped = BOOL::default();
        if unsafe { view.GetTextExt(ec, r, &mut rc, &mut clipped) }.is_ok() && is_valid_rect(&rc) {
            return Some(rc);
        }
    }
    query_win32_caret_rect()
}

pub(crate) fn current_selection_range(context: &ITfContext, ec: u32) -> Result<Option<ITfRange>> {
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

/// Returns `true` when the host's current selection lies strictly outside `comp`'s range
/// (for example, after the user clicked another line in the same editor).
pub(crate) fn selection_outside_composition(
    context: &ITfContext,
    ec_readonly: u32,
    comp: &ITfComposition,
) -> bool {
    let Ok(comp_range) = (unsafe { comp.GetRange() }) else {
        return true;
    };
    let Ok(Some(sel_range)) = current_selection_range(context, ec_readonly) else {
        return false;
    };
    let before_start = unsafe { sel_range.CompareStart(ec_readonly, &comp_range, TF_ANCHOR_START) }
        .map(|cmp| cmp < 0)
        .unwrap_or(false);
    let after_end = unsafe { sel_range.CompareEnd(ec_readonly, &comp_range, TF_ANCHOR_END) }
        .map(|cmp| cmp > 0)
        .unwrap_or(false);
    before_start || after_end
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

fn clear_composition_range(ec: u32, comp: &ITfComposition, comp_range: &ITfRange) {
    let mut probe = [0u16; 2];
    let mut fetched = 0u32;
    let is_multi_unit = unsafe { comp_range.GetText(ec, 0, &mut probe, &mut fetched) }.is_ok()
        && fetched > 1;
    if is_multi_unit {
        const ASCII_PLACEHOLDER: [u16; 1] = [b'a' as u16];
        let _ = unsafe { comp_range.SetText(ec, 0, &ASCII_PLACEHOLDER) };
        let shrunk_range = unsafe { comp.GetRange() }.unwrap_or_else(|_| comp_range.clone());
        let _ = unsafe { shrunk_range.SetText(ec, 0, com_utf16_slice(&[])) };
    } else {
        let _ = unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&[])) };
    }
}

fn finish_composition(
    context: &ITfContext,
    ec: u32,
    comp: &ITfComposition,
    range: &ITfRange,
    has_committed_text: bool,
) {
    if has_committed_text {
        if let Ok(prop) = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
            let _ = unsafe { prop.Clear(ec, range) };
        }
        if let Ok(end_range) = unsafe { range.Clone() } {
            let _ = unsafe { end_range.Collapse(ec, TF_ANCHOR_END) };
            let _ = unsafe { comp.ShiftStart(ec, &end_range) };
        }
    }
    let _ = unsafe { comp.EndComposition(ec) };
    if has_committed_text {
        set_collapsed_selection(context, ec, range);
    }
}

#[inline]
fn is_usable_target_hwnd(hwnd: HWND, excluded: &[HWND; 2]) -> bool {
    !hwnd.is_invalid()
        && !hwnd.0.is_null()
        && hwnd != excluded[0]
        && hwnd != excluded[1]
        && unsafe { IsWindow(Some(hwnd)).as_bool() }
}

pub(crate) fn resolve_target_hwnd(
    context: Option<&ITfContext>,
    prefer_context_hwnd: bool,
    excluded_overlays: &[HWND; 2],
) -> Option<HWND> {
    let ctx_hwnd = || {
        context
            .and_then(|c| unsafe { c.GetActiveView().ok() })
            .and_then(|v| unsafe { v.GetWnd().ok() })
            .filter(|&h| is_usable_target_hwnd(h, excluded_overlays))
    };
    let focus_hwnd = || {
        let h = unsafe { GetFocus() };
        is_usable_target_hwnd(h, excluded_overlays).then_some(h)
    };
    let gti_hwnd = || {
        let mut gti = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetGUIThreadInfo(0, &mut gti) }.is_ok()
            && is_usable_target_hwnd(gti.hwndFocus, excluded_overlays)
        {
            Some(gti.hwndFocus)
        } else {
            None
        }
    };

    if prefer_context_hwnd {
        ctx_hwnd().or_else(focus_hwnd).or_else(gti_hwnd)
    } else {
        focus_hwnd().or_else(gti_hwnd).or_else(ctx_hwnd)
    }
}

fn send_unicode_via_send_input(text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return true;
    }
    let mut inputs = Vec::with_capacity(units.len() * 2);
    for unit in units {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent == inputs.len() as u32
}

/// Delivers committed Unicode text directly without acquiring a TSF `TF_ES_READWRITE` lock:
/// - When `prefer_wm_char == true` (sandboxed UIPI hosts such as Adobe Acrobat Protected
///   Mode, or focus-loss flushes where `SendInput` would hit the newly focused window):
///   delivers synchronous `SendMessageW(WM_CHAR)` directly to `hwnd` first.
/// - When `prefer_wm_char == false` (foreground desktop runtime fallback): prefers
///   `SendInput(KEYEVENTF_UNICODE)` (`VK_PACKET`) first so non-BMP surrogate pairs and
///   windowless/custom event loops receive atomic Unicode packets, falling back to
///   `WM_CHAR` / `WM_UNICHAR` if `SendInput` is blocked.
pub(crate) fn deliver_text_direct_win32(
    context: Option<&ITfContext>,
    text: &str,
    prefer_context_hwnd: bool,
    prefer_wm_char: bool,
    excluded_overlays: &[HWND; 2],
) {
    if text.is_empty() {
        return;
    }
    if !prefer_wm_char && !prefer_context_hwnd && send_unicode_via_send_input(text) {
        return;
    }
    if let Some(hwnd) = resolve_target_hwnd(context, prefer_context_hwnd, excluded_overlays) {
        if unsafe { IsWindowUnicode(hwnd).as_bool() } {
            for unit in text.encode_utf16() {
                unsafe {
                    let _ =
                        SendMessageW(hwnd, WM_CHAR, Some(WPARAM(unit as usize)), Some(LPARAM(1)));
                }
            }
            return;
        }

        let supports_unichar = unsafe {
            SendMessageW(
                hwnd,
                WM_UNICHAR,
                Some(WPARAM(UNICODE_NOCHAR as usize)),
                Some(LPARAM(0)),
            )
        }
        .0 != 0;
        if supports_unichar {
            for ch in text.chars() {
                unsafe {
                    let _ = SendMessageW(
                        hwnd,
                        WM_UNICHAR,
                        Some(WPARAM(ch as u32 as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
            return;
        }

        if send_unicode_via_send_input(text) {
            return;
        }
        for unit in text.encode_utf16() {
            unsafe {
                let _ = SendMessageW(hwnd, WM_CHAR, Some(WPARAM(unit as usize)), Some(LPARAM(1)));
            }
        }
        return;
    }

    let _ = send_unicode_via_send_input(text);
}

#[implement(ITfEditSession)]
pub(crate) struct InsertTextSession {
    context: ITfContext,
    pending_text: Rc<RefCell<String>>,
    post_replay: Option<PostCommitKeyReplay>,
    in_own_edit: Rc<Cell<bool>>,
    tsf_write_failed: Rc<Cell<bool>>,
    prefer_wm_char: bool,
    excluded_overlays: [HWND; 2],
    caret_out: Rc<RefCell<Option<RECT>>>,
    on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
}

impl InsertTextSession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        context: ITfContext,
        pending_text: Rc<RefCell<String>>,
        post_replay: Option<PostCommitKeyReplay>,
        in_own_edit: Rc<Cell<bool>>,
        tsf_write_failed: Rc<Cell<bool>>,
        prefer_wm_char: bool,
        excluded_overlays: [HWND; 2],
        caret_out: Rc<RefCell<Option<RECT>>>,
        on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
    ) -> ComObject<Self> {
        Self {
            context,
            pending_text,
            post_replay,
            in_own_edit,
            tsf_write_failed,
            prefer_wm_char,
            excluded_overlays,
            caret_out,
            on_caret_updated,
        }
        .into()
    }
}

impl ITfEditSession_Impl for InsertTextSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let _own = OwnEditSessionGuard::enter(&self.in_own_edit);
            let text = self
                .pending_text
                .try_borrow_mut()
                .ok()
                .map(|mut s| std::mem::take(&mut *s))
                .unwrap_or_default();
            if !text.is_empty() {
                let utf16: Vec<u16> = text.encode_utf16().collect();
                let inserted = self
                    .context
                    .cast::<ITfInsertAtSelection>()
                    .and_then(|ins| unsafe {
                        ins.InsertTextAtSelection(
                            ec,
                            INSERT_TEXT_AT_SELECTION_FLAGS(0),
                            com_utf16_slice(&utf16),
                        )
                    });
                match inserted {
                    Ok(range) => {
                        set_collapsed_selection(&self.context, ec, &range);
                        if let Some(rc) = query_caret_rect(&self.context, ec, Some(&range)) {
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
                    Err(ref err) => {
                        if is_structural_tsf_failure(err) {
                            self.tsf_write_failed.set(true);
                        }
                        deliver_text_direct_win32(
                            Some(&self.context),
                            &text,
                            false,
                            self.prefer_wm_char,
                            &self.excluded_overlays,
                        );
                    }
                }
            }
            if let Some(replay) = self.post_replay {
                replay_key_after_commit(replay);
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
    in_own_edit: Rc<Cell<bool>>,
    tsf_write_failed: Rc<Cell<bool>>,
    prefer_wm_char: bool,
    excluded_overlays: [HWND; 2],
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
        in_own_edit: Rc<Cell<bool>>,
        tsf_write_failed: Rc<Cell<bool>>,
        prefer_wm_char: bool,
        excluded_overlays: [HWND; 2],
        caret_out: Rc<RefCell<Option<RECT>>>,
        on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            sink,
            pending_slot,
            preedit_attr_atom,
            in_own_edit,
            tsf_write_failed,
            prefer_wm_char,
            excluded_overlays,
            caret_out,
            on_caret_updated,
        }
        .into()
    }
}

impl ITfEditSession_Impl for ComposeEditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let _own = OwnEditSessionGuard::enter(&self.in_own_edit);
            let pending = self
                .pending_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(pending) = pending else {
                return Ok(());
            };
            let post_replay = pending.post_replay;
            let fire_replay = || {
                if let Some(replay) = post_replay {
                    replay_key_after_commit(replay);
                }
            };

            let existing_comp = self
                .composition_slot
                .try_borrow()
                .ok()
                .and_then(|s| s.clone());

            let mut comp_and_range =
                existing_comp.and_then(|comp| match unsafe { comp.GetRange() } {
                    Ok(range) => Some((comp, range)),
                    Err(_) => {
                        if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                            *slot = None;
                        }
                        None
                    }
                });

            if comp_and_range.is_none()
                && (!pending.commit.is_empty() || !pending.preedit.is_empty())
            {
                let insert_at_sel = self.context.cast::<ITfInsertAtSelection>().ok();
                let query_range = insert_at_sel.as_ref().and_then(|ins| {
                    unsafe {
                        ins.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, com_utf16_slice(&[]))
                    }
                    .ok()
                });
                let started = if let Some(ref range) = query_range
                    && let Ok(ctx_comp) = self.context.cast::<ITfContextComposition>()
                    && let Ok(comp) = unsafe { ctx_comp.StartComposition(ec, range, &self.sink) }
                    && let Ok(comp_range) = unsafe { comp.GetRange() }
                {
                    if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                        *slot = Some(comp.clone());
                    }
                    Some((comp, comp_range))
                } else {
                    None
                };

                if started.is_none() {
                    if !pending.commit.is_empty() {
                        let commit_w: Vec<u16> = pending.commit.encode_utf16().collect();
                        let tsf_inserted = insert_at_sel.as_ref().map(|ins| unsafe {
                            ins.InsertTextAtSelection(
                                ec,
                                INSERT_TEXT_AT_SELECTION_FLAGS(0),
                                com_utf16_slice(&commit_w),
                            )
                        });
                        match tsf_inserted {
                            Some(Ok(inserted)) => {
                                set_collapsed_selection(&self.context, ec, &inserted);
                                if let Some(rc) =
                                    query_caret_rect(&self.context, ec, Some(&inserted))
                                    && let Ok(mut out) = self.caret_out.try_borrow_mut()
                                {
                                    *out = Some(rc);
                                }
                            }
                            Some(Err(ref err)) => {
                                if is_structural_tsf_failure(err) {
                                    self.tsf_write_failed.set(true);
                                }
                                deliver_text_direct_win32(
                                    Some(&self.context),
                                    &pending.commit,
                                    false,
                                    self.prefer_wm_char,
                                    &self.excluded_overlays,
                                );
                            }
                            None => {
                                self.tsf_write_failed.set(true);
                                deliver_text_direct_win32(
                                    Some(&self.context),
                                    &pending.commit,
                                    false,
                                    self.prefer_wm_char,
                                    &self.excluded_overlays,
                                );
                            }
                        }
                    } else if insert_at_sel.is_none() {
                        self.tsf_write_failed.set(true);
                    }
                    fire_replay();
                    return Ok(());
                }
                comp_and_range = started;
            }

            let Some((comp, comp_range)) = comp_and_range else {
                fire_replay();
                return Ok(());
            };

            if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                let _ = unsafe { prop.Clear(ec, &comp_range) };
            }

            let abort_zombie_composition = |comp: &ITfComposition| {
                let _ = unsafe { comp.EndComposition(ec) };
                if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                    *slot = None;
                }
            };

            if !pending.commit.is_empty() {
                let commit_w: Vec<u16> = pending.commit.encode_utf16().collect();
                let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();

                if preedit_w.is_empty() {
                    if unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&commit_w)) }.is_err() {
                        abort_zombie_composition(&comp);
                        deliver_text_direct_win32(
                            Some(&self.context),
                            &pending.commit,
                            false,
                            self.prefer_wm_char,
                            &self.excluded_overlays,
                        );
                        fire_replay();
                        return Ok(());
                    }
                    finish_composition(&self.context, ec, &comp, &comp_range, true);
                    if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                        *slot = None;
                    }
                    fire_replay();
                    return Ok(());
                } else {
                    let mut combined = commit_w.clone();
                    combined.extend_from_slice(&preedit_w);
                    if unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&combined)) }.is_err() {
                        abort_zombie_composition(&comp);
                        deliver_text_direct_win32(
                            Some(&self.context),
                            &pending.commit,
                            false,
                            self.prefer_wm_char,
                            &self.excluded_overlays,
                        );
                        fire_replay();
                        return Ok(());
                    }

                    if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                        let _ = unsafe { prop.Clear(ec, &comp_range) };
                    }

                    if let Ok(shift_range) = unsafe { comp_range.Clone() } {
                        let mut shifted = 0i32;
                        let _ = unsafe {
                            shift_range.ShiftStart(
                                ec,
                                commit_w.len() as i32,
                                &mut shifted,
                                std::ptr::null(),
                            )
                        };
                        if shifted > 0 {
                            let _ = unsafe { comp.ShiftStart(ec, &shift_range) };
                        }
                    }
                }
            } else {
                let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();
                if preedit_w.is_empty() {
                    clear_composition_range(ec, &comp, &comp_range);
                    finish_composition(&self.context, ec, &comp, &comp_range, false);
                    if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                        *slot = None;
                    }
                    fire_replay();
                    return Ok(());
                }
                if unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&preedit_w)) }.is_err() {
                    abort_zombie_composition(&comp);
                    fire_replay();
                    return Ok(());
                }
            }

            if let Some(ref atom_var) = self.preedit_attr_atom
                && let Ok(active_range) = unsafe { comp.GetRange() }
                && let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) }
            {
                let _ = unsafe { prop.SetValue(ec, &active_range, atom_var) };
            }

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

            fire_replay();
            Ok(())
        })
    }
}

#[implement(ITfEditSession)]
pub(crate) struct EndCompositionSession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ITfComposition>>>,
    final_text: Option<String>,
    in_own_edit: Rc<Cell<bool>>,
}

impl EndCompositionSession {
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ITfComposition>>>,
        final_text: Option<String>,
        in_own_edit: Rc<Cell<bool>>,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            final_text,
            in_own_edit,
        }
        .into()
    }
}

impl ITfEditSession_Impl for EndCompositionSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let _own = OwnEditSessionGuard::enter(&self.in_own_edit);
            let comp = self
                .composition_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(comp) = comp else {
                return Ok(());
            };
            if let Ok(range) = unsafe { comp.GetRange() } {
                let is_empty_clear = self.final_text.as_deref() == Some("");
                if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                    let _ = unsafe { prop.Clear(ec, &range) };
                }
                if is_empty_clear {
                    clear_composition_range(ec, &comp, &range);
                } else if let Some(ref text) = self.final_text {
                    let utf16: Vec<u16> = text.encode_utf16().collect();
                    let _ = unsafe { range.SetText(ec, 0, com_utf16_slice(&utf16)) };
                }
                finish_composition(&self.context, ec, &comp, &range, !is_empty_clear);
            } else {
                let _ = unsafe { comp.EndComposition(ec) };
            }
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

/// Read-only edit session probing `GUID_PROP_INPUTSCOPE` at the current selection
/// to detect `IS_PASSWORD` controls in Qt, WPF, or custom TSF hosts that forget to
/// set `GUID_COMPARTMENT_KEYBOARD_DISABLED`.
#[implement(ITfEditSession)]
pub(crate) struct PasswordScopeQuerySession {
    context: ITfContext,
    is_password_out: Rc<Cell<bool>>,
}

impl PasswordScopeQuerySession {
    pub(crate) fn new(context: ITfContext, is_password_out: Rc<Cell<bool>>) -> ComObject<Self> {
        Self {
            context,
            is_password_out,
        }
        .into()
    }
}

impl ITfEditSession_Impl for PasswordScopeQuerySession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let Some(range) = current_selection_range(&self.context, ec).ok().flatten() else {
                return Ok(());
            };
            let Ok(prop) = (unsafe { self.context.GetProperty(&GUID_PROP_INPUTSCOPE) }) else {
                return Ok(());
            };
            let Ok(var) = (unsafe { prop.GetValue(ec, &range) }) else {
                return Ok(());
            };
            let unk_opt = unsafe {
                if var.Anonymous.Anonymous.vt == VT_UNKNOWN {
                    (*var.Anonymous.Anonymous.Anonymous.punkVal).clone()
                } else {
                    None
                }
            };
            let Some(unk) = unk_opt else {
                return Ok(());
            };
            let Ok(scope_obj) = unk.cast::<ITfInputScope>() else {
                return Ok(());
            };
            let mut scopes_ptr: *mut InputScope = std::ptr::null_mut();
            let mut count = 0u32;
            if unsafe { scope_obj.GetInputScopes(&mut scopes_ptr, &mut count) }.is_ok()
                && !scopes_ptr.is_null()
            {
                let slice = unsafe { std::slice::from_raw_parts(scopes_ptr, count as usize) };
                if slice.contains(&IS_PASSWORD) {
                    self.is_password_out.set(true);
                }
                unsafe {
                    CoTaskMemFree(Some(scopes_ptr.cast()));
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_com_utf16_slice_is_non_dangling_and_zero_len() {
        let s = com_utf16_slice(&[]);
        assert_eq!(s.len(), 0);
        assert_eq!(s.as_ptr(), EMPTY_UTF16_NUL.as_ptr());
    }

    #[test]
    fn is_valid_rect_rejects_zero_and_degenerate_point_rects() {
        assert!(!is_valid_rect(&RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0
        }));
        assert!(!is_valid_rect(&RECT {
            left: 100,
            top: 200,
            right: 100,
            bottom: 200
        }));
        assert!(is_valid_rect(&RECT {
            left: 100,
            top: 200,
            right: 100,
            bottom: 220
        }));
    }
}
