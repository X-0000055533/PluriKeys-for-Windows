// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Adaptive TSF `ITfEditSession` operations, 3-tier read-only caret discovery,
//! post-commit boundary key FIFO replay, and self-healing direct Win32 text commit.
//!
//! Architecture:
//! - All TSF text mutations strictly run inside an active `ITfComposition`
//!   (`StartComposition -> SetText -> SetSelection -> clear local slot -> EndComposition`),
//!   matching Weasel, Mozc, CorvusSKK, and KeyTao; bare `InsertTextAtSelection(0, ...)`
//!   and `ITfComposition::ShiftStart` are avoided for maximum host compatibility
//!   (including Adobe Acrobat and strict CUAS/WPF hosts).
//! - `DoEditSession` is strictly side-effect-free: Win32 `SendInput`, `SendMessageW`,
//!   and overlay UI repositioning are queued into [`PostSessionQueue`] and executed
//!   strictly *after* the host releases its document lock (synchronously right after
//!   `RequestEditSession` returns, or on the next UI message tick via a 1ms thread
//!   timer when the host runs the session asynchronously).
//! - Caret positioning uses a 3-tier read-only chain (`GetTextExt` -> `GetGUIThreadInfo`
//!   -> window-bounded `GetCursorPos` / inset `GetScreenExt`) so popups never teleport
//!   across monitors when the mouse is parked elsewhere.

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::rc::Rc;

use windows::Win32::Foundation::{
    E_ACCESSDENIED, E_NOINTERFACE, E_NOTIMPL, E_UNEXPECTED, HWND, LPARAM, POINT, RECT,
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
    GUID_PROP_ATTRIBUTE, GUID_PROP_INPUTSCOPE, GUID_PROP_LANGID, IS_ALPHANUMERIC_PIN,
    IS_ALPHANUMERIC_PIN_SET, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN, IS_PASSWORD, IS_PRIVATE,
    ITfComposition, ITfCompositionSink, ITfContext, ITfContextComposition,
    ITfContextOwnerCompositionServices, ITfEditSession, ITfEditSession_Impl, ITfInputScope,
    ITfInsertAtSelection, ITfRange, InputScope, TF_AE_NONE, TF_ANCHOR_END, TF_ANCHOR_START,
    TF_DEFAULT_SELECTION, TF_ES_ASYNC, TF_ES_ASYNCDONTCARE, TF_ES_READ, TF_ES_READWRITE,
    TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetGUIThreadInfo, GetWindowRect, IsWindow, IsWindowUnicode,
    KillTimer, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetTimer, UNICODE_NOCHAR, WM_CHAR,
    WM_UNICHAR,
};
use windows_core::{BOOL, ComObject, Interface, Result, implement};

use crate::factory::{add_async_callback_ref, release_async_callback_ref};
use crate::fp_guard::{com_guard, ffi_guard};
use crate::key_map::{PLURIKEYS_SYNTH_EXTRA_INFO, PostCommitKeyReplay, replay_key_after_commit};

pub(crate) type CaretCallback = Rc<RefCell<Option<Box<dyn Fn(CaretAnchor)>>>>;

/// Pairs an active `ITfComposition` with the exact `ITfContext` that owns it so
/// `OnCompositionTerminated` and subsequent edit sessions never pass a range from
/// one context into another context's `ITfProperty`.
#[derive(Clone)]
pub(crate) struct ActiveComposition {
    pub(crate) comp: ITfComposition,
    pub(crate) context: ITfContext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaretQuality {
    /// Precise host text line from Tier 1 (`GetTextExt`) or Tier 2 (`GetGUIThreadInfo`).
    ExactLine,
    /// Synthetic fallback anchor from Tier 3 (`GetCursorPos` / `GetScreenExt`).
    Fallback,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CaretAnchor {
    pub(crate) rect: RECT,
    pub(crate) quality: CaretQuality,
}

impl CaretAnchor {
    pub(crate) const fn exact(rect: RECT) -> Self {
        Self {
            rect,
            quality: CaretQuality::ExactLine,
        }
    }

    pub(crate) const fn fallback(rect: RECT) -> Self {
        Self {
            rect,
            quality: CaretQuality::Fallback,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PendingComposition {
    pub(crate) commit: String,
    pub(crate) preedit: String,
    pub(crate) post_replay: Option<PostCommitKeyReplay>,
    pub(crate) commit_langid: Option<u16>,
}

/// Side-effecting actions deferred out of `ITfEditSession::DoEditSession` so no
/// `SendInput`, `SendMessageW`, or overlay UI call ever runs while the host holds
/// its TSF document lock.
pub(crate) enum PostSessionAction {
    DirectCommit {
        context: ITfContext,
        text: String,
        prefer_context_hwnd: bool,
        prefer_wm_char: bool,
        excluded_overlays: [HWND; 3],
    },
    ReplayKey(PostCommitKeyReplay),
    CaretUpdated {
        anchor: CaretAnchor,
        callback: CaretCallback,
    },
}

pub(crate) type PostSessionQueue = Rc<RefCell<Vec<PostSessionAction>>>;

struct AsyncPostDispatchState {
    timer_id: usize,
    actions: Vec<PostSessionAction>,
}

thread_local! {
    static ASYNC_POST_STATE: RefCell<AsyncPostDispatchState> = const {
        RefCell::new(AsyncPostDispatchState {
            timer_id: 0,
            actions: Vec::new(),
        })
    };
}

unsafe extern "system" fn async_post_timer_proc(
    _hwnd: HWND,
    _msg: u32,
    id_event: usize,
    _time: u32,
) {
    ffi_guard((), || {
        let _ = unsafe { KillTimer(None, id_event) };
        let (actions, had_timer) = ASYNC_POST_STATE.with(|cell| {
            let Ok(mut st) = cell.try_borrow_mut() else {
                return (Vec::new(), false);
            };
            let matched = st.timer_id == id_event;
            if matched {
                st.timer_id = 0;
            }
            (std::mem::take(&mut st.actions), matched)
        });
        if had_timer {
            release_async_callback_ref();
        }
        execute_post_actions(actions);
    });
}

fn schedule_async_post_actions(actions: Vec<PostSessionAction>) {
    if actions.is_empty() {
        return;
    }
    let need_timer = ASYNC_POST_STATE.with(|cell| {
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.actions.extend(actions);
            st.timer_id == 0
        } else {
            false
        }
    });
    if need_timer {
        let tid = unsafe { SetTimer(None, 0, 1, Some(async_post_timer_proc)) };
        if tid != 0 {
            add_async_callback_ref();
            ASYNC_POST_STATE.with(|cell| {
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.timer_id = tid;
                }
            });
        } else {
            // Avoid leaking queued ITfContext COM references if timer creation fails.
            ASYNC_POST_STATE.with(|cell| {
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.actions.clear();
                }
            });
        }
    }
}

pub(crate) fn clear_async_post_actions() {
    let had_timer = ASYNC_POST_STATE.with(|cell| {
        let Ok(mut st) = cell.try_borrow_mut() else {
            return false;
        };
        st.actions.clear();
        let tid = std::mem::replace(&mut st.timer_id, 0);
        if tid != 0 {
            let _ = unsafe { KillTimer(None, tid) };
            true
        } else {
            false
        }
    });
    if had_timer {
        release_async_callback_ref();
    }
}

pub(crate) fn execute_post_actions(actions: Vec<PostSessionAction>) {
    for action in actions {
        match action {
            PostSessionAction::DirectCommit {
                context,
                text,
                prefer_context_hwnd,
                prefer_wm_char,
                excluded_overlays,
            } => {
                deliver_text_direct_win32(
                    Some(&context),
                    &text,
                    prefer_context_hwnd,
                    prefer_wm_char,
                    &excluded_overlays,
                );
            }
            PostSessionAction::ReplayKey(replay) => {
                replay_key_after_commit(replay);
            }
            PostSessionAction::CaretUpdated { anchor, callback } => {
                if let Ok(cb_guard) = callback.try_borrow()
                    && let Some(cb) = cb_guard.as_ref()
                {
                    cb(anchor);
                }
            }
        }
    }
}

pub(crate) fn drain_post_session_queue(queue: &PostSessionQueue) {
    let actions = queue
        .try_borrow_mut()
        .ok()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();
    execute_post_actions(actions);
}

/// RAII scope guard toggling a `Cell<bool>` for the duration of a call.
struct BoolScopeGuard<'a>(&'a Cell<bool>);

impl<'a> BoolScopeGuard<'a> {
    fn enter(flag: &'a Cell<bool>) -> Self {
        flag.set(true);
        Self(flag)
    }
}

impl Drop for BoolScopeGuard<'_> {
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
    // Exclude generic E_FAIL so transient rejections in Microsoft Word / Excel
    // (busy state, comments, formulas) never permanently flip the host into direct-commit.
    hr == E_NOTIMPL || hr == E_NOINTERFACE || hr == E_UNEXPECTED || hr == E_ACCESSDENIED
}

/// Standard TSF write session request (`TF_ES_ASYNCDONTCARE | TF_ES_READWRITE`),
/// matching Weasel and CorvusSKK: runs synchronously when the host permits it and
/// degrades seamlessly to async without double-requesting.
pub(crate) fn request_write_async_dont_care(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
    in_request_call: Option<&Cell<bool>>,
) -> Result<()> {
    let _guard = in_request_call.map(BoolScopeGuard::enter);
    let hr_session = unsafe {
        context.RequestEditSession(client_id, session, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE)?
    };
    hr_session.ok()
}

/// Strictly asynchronous write session (`TF_ES_ASYNC | TF_ES_READWRITE`) for use
/// inside read-lock callbacks such as `ITfTextEditSink::OnEndEdit`, where requesting
/// a synchronous write lock violates TSF locking rules.
pub(crate) fn request_write_async_only(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    let hr_session =
        unsafe { context.RequestEditSession(client_id, session, TF_ES_ASYNC | TF_ES_READWRITE)? };
    hr_session.ok()
}

pub(crate) fn request_write_sync(
    context: &ITfContext,
    client_id: u32,
    session: &ITfEditSession,
) -> Result<()> {
    let hr_session =
        unsafe { context.RequestEditSession(client_id, session, TF_ES_SYNC | TF_ES_READWRITE)? };
    hr_session.ok()
}

/// Requests the host to terminate an active `ITfComposition` outside an edit
/// session (used during `Deactivate`, `OnKillThreadFocus`, or external IME
/// disable when `client_id` is invalid or async edit sessions will not run).
pub(crate) fn terminate_composition_direct(active: &ActiveComposition) {
    if let Ok(services) = active.context.cast::<ITfContextOwnerCompositionServices>() {
        let _ = unsafe { services.TerminateComposition(active.comp.cast::<windows::Win32::UI::TextServices::ITfCompositionView>().ok().as_ref()) };
    }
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
    excluded_overlays: &[HWND],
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

fn start_new_composition(
    context: &ITfContext,
    ec: u32,
    sink: &ITfCompositionSink,
) -> Result<(ITfComposition, ITfRange)> {
    let ins: ITfInsertAtSelection = context.cast()?;
    let query_range =
        unsafe { ins.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, com_utf16_slice(&[])) }?;
    // If the user has an active non-empty selection (e.g. highlighted text in Word or
    // Win11 Notepad), clear and collapse it before starting the composition so Esc or
    // embedded read-only objects inside the selection never corrupt range boundaries.
    let is_empty = unsafe { query_range.IsEmpty(ec) }
        .map(|b| b.as_bool())
        .unwrap_or(true);
    if !is_empty {
        let _ = unsafe { query_range.SetText(ec, 0, com_utf16_slice(&[])) };
        let _ = unsafe { query_range.Collapse(ec, TF_ANCHOR_START) };
    }
    let ctx_comp: ITfContextComposition = context.cast()?;
    let comp = unsafe { ctx_comp.StartComposition(ec, &query_range, sink) }?;
    let comp_range = unsafe { comp.GetRange() }?;
    Ok((comp, comp_range))
}

/// Tags a freshly committed TSF range with `GUID_PROP_LANGID` (`VT_I4` DWORD)
/// so office hosts (MS Office, WPS Office, LibreOffice) apply the active
/// PluriKeys writing profile's language for proofing and font selection instead
/// of the outer CJK registration slot. Errors are silently ignored.
fn apply_commit_langid(context: &ITfContext, ec: u32, range: &ITfRange, langid: Option<u16>) {
    let Some(id) = langid else {
        return;
    };
    if let Ok(prop) = unsafe { context.GetProperty(&GUID_PROP_LANGID) } {
        let var = VARIANT::from(id as i32);
        let _ = unsafe { prop.SetValue(ec, range, &var) };
    }
}

/// Terminates a composition in the exact order used by Weasel / CorvusSKK / KeyTao:
/// 1. Clear display attribute property on the range.
/// 2. Collapse selection to the end of the range *before* `EndComposition` (never
///    touching `range` after `EndComposition` or issuing a zero-width `ShiftStart`).
/// 3. Clear our local `composition_slot` *before* calling `EndComposition` so any
///    synchronous `OnCompositionTerminated` re-entry sees an already-cleared slot.
/// 4. Call `comp.EndComposition(ec)`.
fn end_composition_cleanly(
    context: &ITfContext,
    ec: u32,
    composition_slot: &Rc<RefCell<Option<ActiveComposition>>>,
    comp: &ITfComposition,
    range: Option<&ITfRange>,
    collapse_selection: bool,
) {
    if let Some(r) = range {
        if let Ok(prop) = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
            let _ = unsafe { prop.Clear(ec, r) };
        }
        if collapse_selection {
            set_collapsed_selection(context, ec, r);
        }
    }
    if let Ok(mut slot) = composition_slot.try_borrow_mut() {
        *slot = None;
    }
    let _ = unsafe { comp.EndComposition(ec) };
}

#[inline]
fn is_usable_target_hwnd(hwnd: HWND, excluded: &[HWND]) -> bool {
    !hwnd.is_invalid()
        && !hwnd.0.is_null()
        && !excluded.contains(&hwnd)
        && unsafe { IsWindow(Some(hwnd)).as_bool() }
}

pub(crate) fn resolve_target_hwnd(
    context: Option<&ITfContext>,
    prefer_context_hwnd: bool,
    excluded_overlays: &[HWND],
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

const DIRECT_SEND_TIMEOUT_MS: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendInputOutcome {
    AllSent,
    PartialSent,
    Blocked,
}

fn send_message_with_timeout_ms(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    timeout_ms: u32,
) -> Option<usize> {
    let mut result: usize = 0;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            timeout_ms,
            Some(&mut result),
        )
    };
    (ok.0 != 0).then_some(result)
}

fn send_message_with_timeout(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<usize> {
    send_message_with_timeout_ms(hwnd, msg, wparam, lparam, DIRECT_SEND_TIMEOUT_MS)
}

fn send_unicode_via_send_input(text: &str) -> SendInputOutcome {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return SendInputOutcome::AllSent;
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
                    dwExtraInfo: PLURIKEYS_SYNTH_EXTRA_INFO,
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
                    dwExtraInfo: PLURIKEYS_SYNTH_EXTRA_INFO,
                },
            },
        });
    }
    let mut offset = 0usize;
    for _ in 0..3 {
        let remaining = &inputs[offset..];
        let sent = unsafe { SendInput(remaining, size_of::<INPUT>() as i32) } as usize;
        if sent == 0 {
            return if offset == 0 {
                SendInputOutcome::Blocked
            } else {
                SendInputOutcome::PartialSent
            };
        }
        offset += sent;
        if offset >= inputs.len() {
            return SendInputOutcome::AllSent;
        }
    }
    SendInputOutcome::PartialSent
}

/// Delivers committed Unicode text directly without acquiring a TSF `TF_ES_READWRITE` lock:
/// - When `prefer_wm_char == true` (user `direct_commit_hosts` or focus-loss flushes where
///   `SendInput` would hit the newly focused window): delivers `SendMessageTimeoutW(WM_CHAR)`
///   directly to `hwnd` first so hung cross-thread windows cannot stall the input thread.
/// - When `prefer_wm_char == false` (foreground desktop runtime fallback): prefers
///   `SendInput(KEYEVENTF_UNICODE)` (`VK_PACKET`) first so non-BMP surrogate pairs and
///   windowless/custom event loops receive atomic Unicode packets, falling back to
///   `WM_CHAR` / `WM_UNICHAR` only when `SendInput` is blocked (returns 0).
pub(crate) fn deliver_text_direct_win32(
    context: Option<&ITfContext>,
    text: &str,
    prefer_context_hwnd: bool,
    prefer_wm_char: bool,
    excluded_overlays: &[HWND],
) {
    if text.is_empty() {
        return;
    }
    if !prefer_wm_char
        && !prefer_context_hwnd
        && send_unicode_via_send_input(text) != SendInputOutcome::Blocked
    {
        return;
    }
    if let Some(hwnd) = resolve_target_hwnd(context, prefer_context_hwnd, excluded_overlays) {
        if unsafe { IsWindowUnicode(hwnd).as_bool() } {
            let mut buf = [0u16; 2];
            for ch in text.chars() {
                let encoded = ch.encode_utf16(&mut buf);
                if send_message_with_timeout(hwnd, WM_CHAR, WPARAM(encoded[0] as usize), LPARAM(1))
                    .is_none()
                {
                    break;
                }
                if encoded.len() == 2 {
                    // Retry the trailing low surrogate with a wider timeout so a brief
                    // host stall never leaves an unpaired high surrogate in the document.
                    let low = WPARAM(encoded[1] as usize);
                    if send_message_with_timeout(hwnd, WM_CHAR, low, LPARAM(1)).is_none()
                        && send_message_with_timeout_ms(hwnd, WM_CHAR, low, LPARAM(1), 150)
                            .is_none()
                    {
                        break;
                    }
                }
            }
            return;
        }

        let supports_unichar = send_message_with_timeout(
            hwnd,
            WM_UNICHAR,
            WPARAM(UNICODE_NOCHAR as usize),
            LPARAM(0),
        )
        .unwrap_or(0)
            != 0;
        if supports_unichar {
            for ch in text.chars() {
                if send_message_with_timeout(
                    hwnd,
                    WM_UNICHAR,
                    WPARAM(ch as u32 as usize),
                    LPARAM(1),
                )
                .is_none()
                {
                    break;
                }
            }
            return;
        }

        if send_unicode_via_send_input(text) != SendInputOutcome::Blocked {
            return;
        }
        for unit in text.encode_utf16() {
            if send_message_with_timeout(hwnd, WM_CHAR, WPARAM(unit as usize), LPARAM(1)).is_none()
            {
                break;
            }
        }
        return;
    }

    let _ = send_unicode_via_send_input(text);
}

#[implement(ITfEditSession)]
pub(crate) struct ComposeEditSession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ActiveComposition>>>,
    sink: ITfCompositionSink,
    pending_slot: Rc<RefCell<Option<PendingComposition>>>,
    preedit_attr_atom: Option<VARIANT>,
    in_own_edit: Rc<Cell<bool>>,
    in_request_call: Rc<Cell<bool>>,
    tsf_write_failed: Rc<Cell<bool>>,
    prefer_context_hwnd: bool,
    prefer_wm_char: bool,
    excluded_overlays: [HWND; 3],
    caret_out: Rc<RefCell<Option<CaretAnchor>>>,
    on_caret_updated: CaretCallback,
    post_queue: PostSessionQueue,
}

impl ComposeEditSession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ActiveComposition>>>,
        sink: ITfCompositionSink,
        pending_slot: Rc<RefCell<Option<PendingComposition>>>,
        preedit_attr_atom: Option<VARIANT>,
        in_own_edit: Rc<Cell<bool>>,
        in_request_call: Rc<Cell<bool>>,
        tsf_write_failed: Rc<Cell<bool>>,
        prefer_context_hwnd: bool,
        prefer_wm_char: bool,
        excluded_overlays: [HWND; 3],
        caret_out: Rc<RefCell<Option<CaretAnchor>>>,
        on_caret_updated: CaretCallback,
        post_queue: PostSessionQueue,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            sink,
            pending_slot,
            preedit_attr_atom,
            in_own_edit,
            in_request_call,
            tsf_write_failed,
            prefer_context_hwnd,
            prefer_wm_char,
            excluded_overlays,
            caret_out,
            on_caret_updated,
            post_queue,
        }
        .into()
    }
}

impl ComposeEditSession_Impl {
    fn emit_post_actions(&self, mut actions: Vec<PostSessionAction>) {
        if actions.is_empty() {
            return;
        }
        if self.in_request_call.get() {
            if let Ok(mut q) = self.post_queue.try_borrow_mut() {
                q.append(&mut actions);
            }
        } else {
            schedule_async_post_actions(actions);
        }
    }

    fn record_caret(
        &self,
        ec: u32,
        range: &ITfRange,
        actions: &mut Vec<PostSessionAction>,
    ) {
        if let Some(rc) = query_caret_rect(&self.context, ec, Some(range)) {
            let anchor = CaretAnchor::exact(rc);
            if let Ok(mut out) = self.caret_out.try_borrow_mut() {
                *out = Some(anchor);
            }
            actions.push(PostSessionAction::CaretUpdated {
                anchor,
                callback: self.on_caret_updated.clone(),
            });
        }
    }
}

impl ITfEditSession_Impl for ComposeEditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let _own = BoolScopeGuard::enter(&self.in_own_edit);
            let pending = self
                .pending_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(pending) = pending else {
                return Ok(());
            };

            let mut actions: Vec<PostSessionAction> = Vec::new();
            let push_replay = |actions: &mut Vec<PostSessionAction>| {
                if let Some(replay) = pending.post_replay {
                    actions.push(PostSessionAction::ReplayKey(replay));
                }
            };
            let push_fallback_commit = |actions: &mut Vec<PostSessionAction>, text: &str| {
                if !text.is_empty() {
                    actions.push(PostSessionAction::DirectCommit {
                        context: self.context.clone(),
                        text: text.to_string(),
                        prefer_context_hwnd: self.prefer_context_hwnd,
                        prefer_wm_char: self.prefer_wm_char,
                        excluded_overlays: self.excluded_overlays,
                    });
                }
            };

            // Only reuse an existing composition when it belongs to this exact ITfContext.
            let existing_comp = self
                .composition_slot
                .try_borrow()
                .ok()
                .and_then(|s| s.clone())
                .filter(|active| active.context == self.context);

            let mut comp_and_range =
                existing_comp.and_then(|active| match unsafe { active.comp.GetRange() } {
                    Ok(range) => Some((active.comp, range)),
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
                match start_new_composition(&self.context, ec, &self.sink) {
                    Ok((comp, comp_range)) => {
                        if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                            *slot = Some(ActiveComposition {
                                comp: comp.clone(),
                                context: self.context.clone(),
                            });
                        }
                        comp_and_range = Some((comp, comp_range));
                    }
                    Err(ref err) => {
                        if is_structural_tsf_failure(err) {
                            self.tsf_write_failed.set(true);
                        }
                        push_fallback_commit(&mut actions, &pending.commit);
                        push_replay(&mut actions);
                        self.emit_post_actions(actions);
                        return Ok(());
                    }
                }
            }

            let Some((comp, comp_range)) = comp_and_range else {
                push_replay(&mut actions);
                self.emit_post_actions(actions);
                return Ok(());
            };

            if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                let _ = unsafe { prop.Clear(ec, &comp_range) };
            }

            if !pending.commit.is_empty() {
                let commit_w: Vec<u16> = pending.commit.encode_utf16().collect();
                let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();

                if let Err(ref err) =
                    unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&commit_w)) }
                {
                    if is_structural_tsf_failure(err) {
                        self.tsf_write_failed.set(true);
                    }
                    end_composition_cleanly(
                        &self.context,
                        ec,
                        &self.composition_slot,
                        &comp,
                        None,
                        false,
                    );
                    push_fallback_commit(&mut actions, &pending.commit);
                    push_replay(&mut actions);
                    self.emit_post_actions(actions);
                    return Ok(());
                }

                let committed_range = unsafe { comp.GetRange() }.unwrap_or(comp_range);
                apply_commit_langid(&self.context, ec, &committed_range, pending.commit_langid);
                if preedit_w.is_empty() {
                    self.record_caret(ec, &committed_range, &mut actions);
                    end_composition_cleanly(
                        &self.context,
                        ec,
                        &self.composition_slot,
                        &comp,
                        Some(&committed_range),
                        true,
                    );
                    push_replay(&mut actions);
                    self.emit_post_actions(actions);
                    return Ok(());
                }

                // Commit + new preedit: finish the committed composition cleanly first,
                // then start a fresh composition for the new preedit (avoiding ShiftStart
                // quirks in Acrobat / custom TextStore hosts).
                end_composition_cleanly(
                    &self.context,
                    ec,
                    &self.composition_slot,
                    &comp,
                    Some(&committed_range),
                    true,
                );

                match start_new_composition(&self.context, ec, &self.sink) {
                    Ok((new_comp, new_range)) => {
                        if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                            *slot = Some(ActiveComposition {
                                comp: new_comp.clone(),
                                context: self.context.clone(),
                            });
                        }
                        if unsafe { new_range.SetText(ec, 0, com_utf16_slice(&preedit_w)) }.is_err()
                        {
                            end_composition_cleanly(
                                &self.context,
                                ec,
                                &self.composition_slot,
                                &new_comp,
                                None,
                                false,
                            );
                        } else if let Ok(active_range) = unsafe { new_comp.GetRange() } {
                            if let Some(ref atom_var) = self.preedit_attr_atom
                                && let Ok(prop) =
                                    unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) }
                            {
                                let _ = unsafe { prop.SetValue(ec, &active_range, atom_var) };
                            }
                            set_collapsed_selection(&self.context, ec, &active_range);
                            self.record_caret(ec, &active_range, &mut actions);
                        }
                    }
                    Err(ref err) => {
                        if is_structural_tsf_failure(err) {
                            self.tsf_write_failed.set(true);
                        }
                    }
                }

                push_replay(&mut actions);
                self.emit_post_actions(actions);
                return Ok(());
            }

            // Pure preedit update or clear (pending.commit is empty).
            let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();
            if preedit_w.is_empty() {
                clear_composition_range(ec, &comp, &comp_range);
                let cleared_range = unsafe { comp.GetRange() }.unwrap_or(comp_range);
                end_composition_cleanly(
                    &self.context,
                    ec,
                    &self.composition_slot,
                    &comp,
                    Some(&cleared_range),
                    false,
                );
                push_replay(&mut actions);
                self.emit_post_actions(actions);
                return Ok(());
            }

            if let Err(ref err) = unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&preedit_w)) }
            {
                if is_structural_tsf_failure(err) {
                    self.tsf_write_failed.set(true);
                }
                end_composition_cleanly(
                    &self.context,
                    ec,
                    &self.composition_slot,
                    &comp,
                    None,
                    false,
                );
                push_replay(&mut actions);
                self.emit_post_actions(actions);
                return Ok(());
            }

            if let Ok(active_range) = unsafe { comp.GetRange() } {
                if let Some(ref atom_var) = self.preedit_attr_atom
                    && let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) }
                {
                    let _ = unsafe { prop.SetValue(ec, &active_range, atom_var) };
                }
                set_collapsed_selection(&self.context, ec, &active_range);
                self.record_caret(ec, &active_range, &mut actions);
            }

            push_replay(&mut actions);
            self.emit_post_actions(actions);
            Ok(())
        })
    }
}

#[implement(ITfEditSession)]
pub(crate) struct EndCompositionSession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ActiveComposition>>>,
    final_text: Option<String>,
    commit_langid: Option<u16>,
    in_own_edit: Rc<Cell<bool>>,
}

impl EndCompositionSession {
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ActiveComposition>>>,
        final_text: Option<String>,
        commit_langid: Option<u16>,
        in_own_edit: Rc<Cell<bool>>,
    ) -> ComObject<Self> {
        Self {
            context,
            composition_slot,
            final_text,
            commit_langid,
            in_own_edit,
        }
        .into()
    }
}

impl ITfEditSession_Impl for EndCompositionSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        com_guard(|| {
            let _own = BoolScopeGuard::enter(&self.in_own_edit);
            let active = self
                .composition_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(active) = active else {
                return Ok(());
            };
            if active.context != self.context {
                return Ok(());
            }
            if let Ok(range) = unsafe { active.comp.GetRange() } {
                let is_empty_clear = self.final_text.as_deref() == Some("");
                if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                    let _ = unsafe { prop.Clear(ec, &range) };
                }
                if is_empty_clear {
                    clear_composition_range(ec, &active.comp, &range);
                } else if let Some(ref text) = self.final_text {
                    let utf16: Vec<u16> = text.encode_utf16().collect();
                    let _ = unsafe { range.SetText(ec, 0, com_utf16_slice(&utf16)) };
                }
                let final_range = unsafe { active.comp.GetRange() }.unwrap_or(range);
                if !is_empty_clear {
                    apply_commit_langid(&self.context, ec, &final_range, self.commit_langid);
                }
                end_composition_cleanly(
                    &self.context,
                    ec,
                    &self.composition_slot,
                    &active.comp,
                    Some(&final_range),
                    !is_empty_clear,
                );
            } else {
                let _ = unsafe { active.comp.EndComposition(ec) };
            }
            Ok(())
        })
    }
}

#[implement(ITfEditSession)]
pub(crate) struct CaretQuerySession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ActiveComposition>>>,
    caret_out: Rc<RefCell<Option<CaretAnchor>>>,
}

impl CaretQuerySession {
    pub(crate) fn new(
        context: ITfContext,
        composition_slot: Rc<RefCell<Option<ActiveComposition>>>,
        caret_out: Rc<RefCell<Option<CaretAnchor>>>,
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
                .and_then(|s| s.clone())
                .filter(|a| a.context == self.context);
            let range = if let Some(ref active) = active_comp {
                unsafe { active.comp.GetRange().ok() }
            } else {
                current_selection_range(&self.context, ec).ok().flatten()
            };
            if let Some(rc) = query_caret_rect(&self.context, ec, range.as_ref())
                && let Ok(mut out) = self.caret_out.try_borrow_mut()
            {
                *out = Some(CaretAnchor::exact(rc));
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
                if slice.iter().any(|s| {
                    matches!(
                        *s,
                        IS_PASSWORD
                            | IS_NUMERIC_PASSWORD
                            | IS_NUMERIC_PIN
                            | IS_ALPHANUMERIC_PIN
                            | IS_ALPHANUMERIC_PIN_SET
                            | IS_PRIVATE
                    )
                }) {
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
