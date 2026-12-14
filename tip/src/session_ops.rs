// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Adaptive TSF `ITfEditSession` operations, 3-tier read-only caret discovery,
//! and self-healing direct Win32 text commit fallback.
//!
//! Architecture:
//! - Standard hosts (Notepad, Word, browsers, VS Code, Terminal) use native inline
//!   `ITfComposition` with dotted preedit underline (`ComposeEditSession`) and fast-path
//!   `InsertTextSession` for composition-free commits.
//! - Silent-crashing hosts (`acrobat.exe`, `acrord32.exe`, or user `direct_commit_hosts`
//!   in `config.toml`) and any host whose TSF write session fails at runtime automatically
//!   run with zero `TF_ES_READWRITE` sessions, delivering committed Unicode directly via
//!   `SendMessageW(WM_CHAR)` -> `WM_UNICHAR` -> `SendInput(KEYEVENTF_UNICODE)`.
//! - Caret positioning uses a 3-tier read-only chain: `ITfContextView::GetTextExt`
//!   (`TF_ES_SYNC | TF_ES_READ`) -> `GetGUIThreadInfo` + `ClientToScreen` ->
//!   `GetCursorPos` / `GetScreenExt`.

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::TextServices::{
    GUID_PROP_ATTRIBUTE, INSERT_TEXT_AT_SELECTION_FLAGS, ITfComposition, ITfCompositionSink,
    ITfContext, ITfContextComposition, ITfEditSession, ITfEditSession_Impl, ITfInsertAtSelection,
    ITfRange, TF_AE_NONE, TF_ANCHOR_END, TF_DEFAULT_SELECTION, TF_ES_ASYNC, TF_ES_READ,
    TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetGUIThreadInfo, IsWindow, IsWindowUnicode, SendMessageW,
    UNICODE_NOCHAR, WM_CHAR, WM_UNICHAR,
};
use windows_core::{BOOL, ComObject, Interface, Result, implement};

use crate::fp_guard::com_guard;

#[derive(Debug, Clone, Default)]
pub(crate) struct PendingComposition {
    pub(crate) commit: String,
    pub(crate) preedit: String,
}

/// NUL-terminated static buffer for 0-length UTF-16 slices passed across COM.
///
/// Rust's `&[]` / `Vec::new()` uses `NonNull::<u16>::dangling()` (`0x2`) as its
/// data pointer — non-null yet unmapped. `&EMPTY_UTF16_NUL[..0]` provides a valid
/// readable pointer to `L'\0'` with `len == 0`, matching C++ `L""`.
static EMPTY_UTF16_NUL: [u16; 1] = [0];

#[inline]
pub(crate) fn com_utf16_slice(buf: &[u16]) -> &[u16] {
    if buf.is_empty() {
        &EMPTY_UTF16_NUL[..0]
    } else {
        buf
    }
}

pub(crate) fn is_valid_rect(r: &RECT) -> bool {
    !(r.left == 0 && r.top == 0 && r.right == 0 && r.bottom == 0)
        && r.right >= r.left
        && r.bottom >= r.top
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
/// Callable both inside and outside a TSF `ITfEditSession`.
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

/// Tier 3 fallback caret rectangle for custom/self-drawn/game windows without
/// TSF `GetTextExt` or a Win32 caret: uses the live mouse cursor position first
/// (closest to where the user clicked to focus), falling back to `GetScreenExt`.
pub(crate) fn query_cursor_or_view_fallback_rect(context: &ITfContext) -> Option<RECT> {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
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
    if let Ok(view) = unsafe { context.GetActiveView() }
        && let Ok(ext) = unsafe { view.GetScreenExt() }
        && is_valid_rect(&ext)
    {
        return Some(ext);
    }
    None
}

/// Resolves a caret screen rectangle inside an edit session (Tier 1 -> Tier 2).
pub(crate) fn query_caret_rect(
    context: &ITfContext,
    ec: u32,
    range: Option<&ITfRange>,
) -> Option<RECT> {
    // Tier 1: TSF active view `GetTextExt` on composition/selection range.
    if let Some(r) = range
        && let Ok(view) = unsafe { context.GetActiveView() }
    {
        let mut rc = RECT::default();
        let mut clipped = BOOL::default();
        if unsafe { view.GetTextExt(ec, r, &mut rc, &mut clipped) }.is_ok() && is_valid_rect(&rc) {
            return Some(rc);
        }
    }

    // Tier 2: Win32 `GetGUIThreadInfo` caret + `ClientToScreen`.
    query_win32_caret_rect()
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

/// Deletes preedit text from an active composition range (`GUID_PROP_ATTRIBUTE`
/// must already be cleared on `comp_range`).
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

/// Clears preedit display attributes and finishes an active composition.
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

fn resolve_target_hwnd(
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

/// Delivers committed Unicode text directly to the focused host window without
/// acquiring any TSF `TF_ES_READWRITE` lock:
/// 1. Unicode Win32 windows (`IsWindowUnicode == TRUE`, including Adobe Acrobat DC):
///    synchronous `SendMessageW(hwnd, WM_CHAR, utf16_unit, 1)` (immune to Protected
///    Mode / UIPI sandboxes, preserves strict key ordering before passthrough keys).
/// 2. Legacy ANSI Win32 windows: probes `WM_UNICHAR`, then `SendInput(KEYEVENTF_UNICODE)`,
///    then `SendMessageW(WM_CHAR)`.
/// 3. Windowless / cross-thread hosts: `SendInput(KEYEVENTF_UNICODE)`.
pub(crate) fn deliver_text_direct_win32(
    context: Option<&ITfContext>,
    text: &str,
    prefer_context_hwnd: bool,
    excluded_overlays: &[HWND; 2],
) {
    if text.is_empty() {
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

/// Fast-path single-shot TSF text insertion session (`ITfInsertAtSelection`)
/// used when committing with no active/pending inline composition.
/// Self-heals onto `deliver_text_direct_win32` and sets `tsf_write_failed`
/// if the host rejects `ITfInsertAtSelection`.
#[implement(ITfEditSession)]
pub(crate) struct InsertTextSession {
    context: ITfContext,
    pending_text: Rc<RefCell<String>>,
    tsf_write_failed: Rc<Cell<bool>>,
    excluded_overlays: [HWND; 2],
    caret_out: Rc<RefCell<Option<RECT>>>,
    on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
}

impl InsertTextSession {
    pub(crate) fn new(
        context: ITfContext,
        pending_text: Rc<RefCell<String>>,
        tsf_write_failed: Rc<Cell<bool>>,
        excluded_overlays: [HWND; 2],
        caret_out: Rc<RefCell<Option<RECT>>>,
        on_caret_updated: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,
    ) -> ComObject<Self> {
        Self {
            context,
            pending_text,
            tsf_write_failed,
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
            let text = self
                .pending_text
                .try_borrow_mut()
                .ok()
                .map(|mut s| std::mem::take(&mut *s))
                .unwrap_or_default();
            if text.is_empty() {
                return Ok(());
            }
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
                Err(_) => {
                    self.tsf_write_failed.set(true);
                    deliver_text_direct_win32(
                        Some(&self.context),
                        &text,
                        false,
                        &self.excluded_overlays,
                    );
                }
            }
            Ok(())
        })
    }
}

/// Native inline TSF composition session for standard Windows hosts.
/// Automatically self-heals onto direct Win32 delivery if the host rejects
/// inline composition and `ITfInsertAtSelection`.
#[implement(ITfEditSession)]
pub(crate) struct ComposeEditSession {
    context: ITfContext,
    composition_slot: Rc<RefCell<Option<ITfComposition>>>,
    sink: ITfCompositionSink,
    pending_slot: Rc<RefCell<Option<PendingComposition>>>,
    preedit_attr_atom: Option<VARIANT>,
    tsf_write_failed: Rc<Cell<bool>>,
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
        tsf_write_failed: Rc<Cell<bool>>,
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
            tsf_write_failed,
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
            let pending = self
                .pending_slot
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            let Some(pending) = pending else {
                return Ok(());
            };

            let existing_comp = self
                .composition_slot
                .try_borrow()
                .ok()
                .and_then(|s| s.clone());

            let mut comp_and_range = existing_comp.and_then(|comp| match unsafe { comp.GetRange() } {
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
                    // Host rejected inline composition: try direct TSF insert first,
                    // then permanently self-heal onto Win32 WM_CHAR if that also fails.
                    if !pending.commit.is_empty() {
                        let commit_w: Vec<u16> = pending.commit.encode_utf16().collect();
                        let tsf_inserted = insert_at_sel.as_ref().and_then(|ins| {
                            unsafe {
                                ins.InsertTextAtSelection(
                                    ec,
                                    INSERT_TEXT_AT_SELECTION_FLAGS(0),
                                    com_utf16_slice(&commit_w),
                                )
                            }
                            .ok()
                        });
                        if let Some(inserted) = tsf_inserted {
                            set_collapsed_selection(&self.context, ec, &inserted);
                            if let Some(rc) = query_caret_rect(&self.context, ec, Some(&inserted))
                                && let Ok(mut out) = self.caret_out.try_borrow_mut()
                            {
                                *out = Some(rc);
                            }
                        } else {
                            self.tsf_write_failed.set(true);
                            deliver_text_direct_win32(
                                Some(&self.context),
                                &pending.commit,
                                false,
                                &self.excluded_overlays,
                            );
                        }
                    } else if insert_at_sel.is_none() || query_range.is_none() {
                        self.tsf_write_failed.set(true);
                    }
                    return Ok(());
                }
                comp_and_range = started;
            }

            let Some((comp, comp_range)) = comp_and_range else {
                return Ok(());
            };

            if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                let _ = unsafe { prop.Clear(ec, &comp_range) };
            }

            if !pending.commit.is_empty() {
                let commit_w: Vec<u16> = pending.commit.encode_utf16().collect();
                let preedit_w: Vec<u16> = pending.preedit.encode_utf16().collect();

                if preedit_w.is_empty() {
                    unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&commit_w))? };
                    finish_composition(&self.context, ec, &comp, &comp_range, true);
                    if let Ok(mut slot) = self.composition_slot.try_borrow_mut() {
                        *slot = None;
                    }
                    return Ok(());
                } else {
                    let mut combined = commit_w.clone();
                    combined.extend_from_slice(&preedit_w);
                    unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&combined))? };

                    if let Ok(prop) = unsafe { self.context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
                        let _ = unsafe { prop.Clear(ec, &comp_range) };
                    }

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
                    if shifted > 0 {
                        let _ = unsafe { comp.ShiftStart(ec, &shift_range) };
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
                    return Ok(());
                }
                unsafe { comp_range.SetText(ec, 0, com_utf16_slice(&preedit_w))? };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_utf16_slice_never_returns_dangling_pointer_for_empty_input() {
        let empty = com_utf16_slice(&[]);
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.as_ptr(), EMPTY_UTF16_NUL.as_ptr());
        assert_eq!(unsafe { *empty.as_ptr() }, 0u16);
    }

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
