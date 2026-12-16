// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Clean-room PluriKeys TSF Text Input Processor (`PluriKeysProcessor`).
//!
//! Hybrid Adaptive Architecture:
//! - Standard Windows hosts (Notepad, Word, browsers, VS Code, Terminal) keep native
//!   inline dotted-underline TSF preedit (`ITfComposition`) and layered candidate popups.
//! - Pure read-only `OnTestKeyDown` with `PostCommitKeyReplay` inside `OnKeyDown` /
//!   `DoEditSession` guarantees strict FIFO key ordering even on `TF_ES_ASYNC` hosts
//!   (Discord, Slack, Chromium/Electron, Firefox, WPF).
//! - Context-scoped `ITfTextEditSink` and `ITfTextLayoutSink` handle intra-editor mouse
//!   clicks, single-`ITfDocumentMgr` multi-control recovery, and async renderer layout
//!   updates without tearing active preedits.
//! - Password fields (`IS_PASSWORD` InputScope and Win32 `ES_PASSWORD`) automatically
//!   bypass transliteration and smart quotes.

use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

use plurikeys_core::{
    CtrlShiftEvent, CtrlShiftTracker, CycleChoice, DeliveredKey, EXTENDED_CHARACTERS_ID,
    ExtendedCharactersCatalog, LocalizationCatalog, PanelPresentation, PluriKeysConfig,
    PluriKeysSession, ShortcutAction, TextEffect, windows_langid_for_profile,
};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, VK_PACKET};
use windows::Win32::UI::TextServices::{
    GUID_COMPARTMENT_EMPTYCONTEXT, GUID_COMPARTMENT_KEYBOARD_DISABLED,
    GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
    GUID_LBI_INPUTMODE, GUID_PROP_ATTRIBUTE, IEnumTfDisplayAttributeInfo, ITfCompartment,
    ITfCompartmentEventSink, ITfCompartmentEventSink_Impl, ITfCompartmentMgr, ITfComposition,
    ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextView,
    ITfDisplayAttributeInfo, ITfDisplayAttributeProvider, ITfDisplayAttributeProvider_Impl,
    ITfDocumentMgr, ITfEditRecord, ITfEditSession, ITfKeyEventSink, ITfKeyEventSink_Impl,
    ITfKeystrokeMgr, ITfLangBarItem, ITfLangBarItemMgr, ITfSource, ITfTextEditSink,
    ITfTextEditSink_Impl, ITfTextInputProcessor, ITfTextInputProcessor_Impl,
    ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfTextLayoutSink,
    ITfTextLayoutSink_Impl, ITfThreadFocusSink, ITfThreadFocusSink_Impl, ITfThreadMgr,
    ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl, ITfUIElementMgr, TF_CONVERSIONMODE_NATIVE,
    TF_INVALID_COOKIE, TF_LBI_STYLE_BTN_BUTTON, TF_LBI_STYLE_BTN_MENU, TF_LC_CHANGE,
    TF_SD_READONLY, TF_TMAE_SECUREMODE, TF_TMAE_UIELEMENTENABLEDONLY, TfLayoutCode,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, ES_PASSWORD, GWL_STYLE, GetClassNameW,
    GetCursorPos, GetMessageExtraInfo, GetWindowLongW, HICON, IMAGE_ICON, LR_DEFAULTSIZE,
    LR_SHARED, LoadImageW, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_LEFTBUTTON, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu,
};
use windows_core::{
    BOOL, ComObject, GUID, HSTRING, IUnknownImpl, Interface, PCWSTR, Ref, Result, implement,
};
use windows_registry::CURRENT_USER;

use crate::attributes::{
    DisplayAttributeEnumerator, PreeditAttributeInfo, lookup_display_attribute,
    register_preedit_atom,
};
use crate::factory::{add_dll_ref, install_root_candidates, module_hinstance, pin_dll_module, release_dll_ref};
use crate::fp_guard::{com_guard, ffi_guard};
use crate::ids::{
    CMD_CYCLE_LANGUAGE, CMD_EXTENDED_CHARS, CMD_LANG_BASE, CMD_OPEN_MENU, CMD_OPEN_SETTINGS,
    CMD_RELOAD_CONFIG, CMD_TOGGLE_GREEK, CMD_TOGGLE_MATH, CMD_TOGGLE_ROMAN, CMD_TOGGLE_SPECIAL,
    GUID_LANGBAR_LANG_BTN, GUID_LANGBAR_MENU_BTN, IDI_CONFIG, IDI_MAIN_DARK, IDI_MAIN_LIGHT,
};
use crate::key_map::{
    PLURIKEYS_SYNTH_EXTRA_INFO, PostCommitKeyReplay, RawKeyEvent, replay_key_after_commit,
};
use crate::langbar::{LangBarButton, LangBarCallback, MenuEntry};
use crate::overlay::DockPlacement;
use crate::overlay::candidate::CandidatePopup;
use crate::overlay::host_style::{HostPreeditStyle, OverlayTheme, probe_host_preedit_style};
use crate::overlay::hud::HudToast;
use crate::overlay::preedit::PreeditPopup;
use crate::session_ops::{
    ActiveComposition, CaretAnchor, CaretCallback, CaretQuality, CaretQuerySession,
    ComposeEditSession, EndCompositionSession, PasswordScopeQuerySession, PendingComposition,
    PostSessionQueue, deliver_text_direct_win32, drain_post_session_queue,
    query_cursor_or_view_fallback_rect, query_win32_caret_rect, request_read_sync,
    request_write_async_dont_care, request_write_async_only, resolve_target_hwnd,
    selection_outside_composition,
};
use crate::tray_badge::render_tray_badge;
use crate::ui_element::CandidateUiElement;

const CONFIG_POLL_INTERVAL: Duration = Duration::from_millis(350);

fn detect_system_ui_languages() -> Vec<String> {
    let mut prefs = Vec::new();
    if let Ok(desktop) = CURRENT_USER.open(r"Control Panel\Desktop") {
        if let Ok(list) = desktop.get_multi_string("PreferredUILanguages") {
            for item in list {
                let s = item.trim();
                if !s.is_empty() {
                    prefs.push(s.to_string());
                }
            }
        }
        if let Ok(pending) = desktop.get_string("PreferredUILanguagesPending") {
            let s = pending.trim();
            if !s.is_empty() {
                prefs.push(s.to_string());
            }
        }
    }
    if let Ok(intl) = CURRENT_USER.open(r"Control Panel\International")
        && let Ok(locale) = intl.get_string("LocaleName")
    {
        let s = locale.trim();
        if !s.is_empty() {
            prefs.push(s.to_string());
        }
    }
    if prefs.is_empty() {
        prefs.push("en-US".to_string());
    }
    prefs
}

fn system_uses_light_theme() -> bool {
    let Ok(key) =
        CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
    else {
        return true;
    };
    if let Ok(v) = key.get_u32("SystemUsesLightTheme") {
        return v != 0;
    }
    if let Ok(v) = key.get_u32("AppsUseLightTheme") {
        return v != 0;
    }
    true
}

fn detect_host_exe_name() -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetModuleFileNameW(None, &mut buf) } as usize;
    if len == 0 || len >= buf.len() {
        return String::new();
    }
    let path = String::from_utf16_lossy(&buf[..len]);
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn passthrough_printable_text(key: &DeliveredKey) -> Option<&str> {
    match key {
        DeliveredKey::Text { text, .. }
            if !text.is_empty() && !text.chars().any(|c| c.is_control()) =>
        {
            Some(text.as_str())
        }
        DeliveredKey::Space => Some(" "),
        _ => None,
    }
}

/// Edit session or direct Win32 delivery prepared while holding `ProcessorState`,
/// then executed strictly *after* dropping the `RefCell<ProcessorState>` borrow so
/// synchronous host callbacks (`OnCompositionTerminated`, `OnEndEdit`, `OnLayoutChange`)
/// can never collide with an active mutable borrow.
enum PreparedEditRequest {
    Compose {
        context: ITfContext,
        client_id: u32,
        session: ITfEditSession,
        in_request_call: Rc<Cell<bool>>,
        post_queue: PostSessionQueue,
        tsf_write_failed: Rc<Cell<bool>>,
        composition: Rc<RefCell<Option<ActiveComposition>>>,
        pending_comp: Rc<RefCell<Option<PendingComposition>>>,
        prefer_context_hwnd: bool,
        prefer_wm_char: bool,
        excluded_overlays: [HWND; 3],
    },
    EndComposition {
        context: ITfContext,
        client_id: u32,
        session: ITfEditSession,
        async_only: bool,
    },
    DirectOnly {
        context: ITfContext,
        commit: String,
        prefer_context_hwnd: bool,
        prefer_wm_char: bool,
        excluded_overlays: [HWND; 3],
        post_replay: Option<PostCommitKeyReplay>,
    },
}

fn execute_prepared_edit(req: PreparedEditRequest) {
    match req {
        PreparedEditRequest::Compose {
            context,
            client_id,
            session,
            in_request_call,
            post_queue,
            tsf_write_failed,
            composition,
            pending_comp,
            prefer_context_hwnd,
            prefer_wm_char,
            excluded_overlays,
        } => {
            if request_write_async_dont_care(&context, client_id, &session, Some(&in_request_call))
                .is_ok()
            {
                drain_post_session_queue(&post_queue);
            } else {
                tsf_write_failed.set(true);
                if let Ok(mut c) = composition.try_borrow_mut() {
                    *c = None;
                }
                if let Some(pending) = pending_comp
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut s| s.take())
                {
                    if !pending.commit.is_empty() {
                        deliver_text_direct_win32(
                            Some(&context),
                            &pending.commit,
                            prefer_context_hwnd,
                            prefer_wm_char,
                            &excluded_overlays,
                        );
                    }
                    if let Some(replay) = pending.post_replay {
                        replay_key_after_commit(replay);
                    }
                }
            }
        }
        PreparedEditRequest::EndComposition {
            context,
            client_id,
            session,
            async_only,
        } => {
            if async_only {
                let _ = request_write_async_only(&context, client_id, &session);
            } else {
                let _ = request_write_async_dont_care(&context, client_id, &session, None);
            }
        }
        PreparedEditRequest::DirectOnly {
            context,
            commit,
            prefer_context_hwnd,
            prefer_wm_char,
            excluded_overlays,
            post_replay,
        } => {
            if !commit.is_empty() {
                deliver_text_direct_win32(
                    Some(&context),
                    &commit,
                    prefer_context_hwnd,
                    prefer_wm_char,
                    &excluded_overlays,
                );
            }
            if let Some(replay) = post_replay {
                replay_key_after_commit(replay);
            }
        }
    }
}

struct ProcessorState {
    thread_mgr: Option<ITfThreadMgr>,
    ui_mgr: Option<ITfUIElementMgr>,
    client_id: u32,
    secure_mode: bool,
    ui_element_only: bool,
    thread_mgr_cookie: u32,
    focus_sink_cookie: u32,
    openclose_compartment: Option<ITfCompartment>,
    openclose_sink_cookie: u32,
    watched_context: Option<ITfContext>,
    text_edit_cookie: u32,
    text_layout_cookie: u32,
    preedit_attr_atom: Option<VARIANT>,
    host_exe_name: String,
    in_own_edit_session: Rc<Cell<bool>>,
    tsf_write_failed: Rc<Cell<bool>>,
    cached_pwd_scope: Option<(ITfContext, bool)>,
    eaten_down_vks: [bool; 256],

    session: PluriKeysSession,
    ctrl_shift: CtrlShiftTracker,
    last_config_poll: Instant,
    last_tray_key: Option<(String, String, bool)>,

    composition: Rc<RefCell<Option<ActiveComposition>>>,
    pending_comp: Rc<RefCell<Option<PendingComposition>>>,
    caret_rect: Rc<RefCell<Option<CaretAnchor>>>,
    caret_callback: CaretCallback,
    cached_host_style: Option<HostPreeditStyle>,
    preedit_caret_jumped: Rc<Cell<bool>>,
    pending_direct_advance: Option<(RECT, String)>,
    accumulated_advance_px: i32,

    candidate_popup: Option<Rc<RefCell<CandidatePopup>>>,
    preedit_popup: Option<Rc<RefCell<PreeditPopup>>>,
    hud_toast: Option<HudToast>,
    ui_element: ComObject<CandidateUiElement>,

    mode_btn: Option<ComObject<LangBarButton>>,
    langbar_items: Vec<ComObject<LangBarButton>>,
    menu_lang_ids: Vec<String>,
}

impl ProcessorState {
    fn new() -> Self {
        let cfg = PluriKeysConfig::load();
        let prefs = detect_system_ui_languages();
        let session = PluriKeysSession::new(cfg).with_system_preferences(prefs);
        Self {
            thread_mgr: None,
            ui_mgr: None,
            client_id: 0,
            secure_mode: false,
            ui_element_only: false,
            thread_mgr_cookie: TF_INVALID_COOKIE,
            focus_sink_cookie: TF_INVALID_COOKIE,
            openclose_compartment: None,
            openclose_sink_cookie: TF_INVALID_COOKIE,
            watched_context: None,
            text_edit_cookie: TF_INVALID_COOKIE,
            text_layout_cookie: TF_INVALID_COOKIE,
            preedit_attr_atom: None,
            host_exe_name: detect_host_exe_name(),
            in_own_edit_session: Rc::new(Cell::new(false)),
            tsf_write_failed: Rc::new(Cell::new(false)),
            cached_pwd_scope: None,
            eaten_down_vks: [false; 256],
            session,
            ctrl_shift: CtrlShiftTracker::new(),
            last_config_poll: Instant::now(),
            last_tray_key: None,
            composition: Rc::new(RefCell::new(None)),
            pending_comp: Rc::new(RefCell::new(None)),
            caret_rect: Rc::new(RefCell::new(None)),
            caret_callback: Rc::new(RefCell::new(None)),
            cached_host_style: None,
            preedit_caret_jumped: Rc::new(Cell::new(false)),
            pending_direct_advance: None,
            accumulated_advance_px: 0,
            candidate_popup: None,
            preedit_popup: None,
            hud_toast: None,
            ui_element: CandidateUiElement::new(),
            mode_btn: None,
            langbar_items: Vec::new(),
            menu_lang_ids: Vec::new(),
        }
    }

    /// True when the host is explicitly configured for direct Win32 `WM_CHAR` injection
    /// (e.g. `acrobat.exe`, `acrord32.exe`, or user `direct_commit_hosts`).
    fn is_dedicated_direct_host(&self) -> bool {
        self.session
            .config()
            .prefers_direct_commit(&self.host_exe_name)
    }

    /// Returns `true` when the current context bypasses TSF write sessions.
    fn uses_direct_commit(&self) -> bool {
        self.tsf_write_failed.get() || self.is_dedicated_direct_host()
    }

    /// Returns `true` when the current host opts into `GUID_PROP_LANGID` text
    /// language tagging and lightweight controlled Latin commit (MS Office,
    /// WPS Office, LibreOffice, or user `langid_tag_hosts`).
    fn uses_langid_tagging(&self) -> bool {
        !self.uses_direct_commit()
            && self
                .session
                .config()
                .prefers_langid_tagging(&self.host_exe_name)
    }

    fn active_commit_langid(&self) -> Option<u16> {
        self.uses_langid_tagging()
            .then(|| windows_langid_for_profile(&self.session.config().active_language))
    }

    fn unadvise_watched_context(&mut self) {
        if let Some(old_ctx) = self.watched_context.take()
            && let Ok(source) = old_ctx.cast::<ITfSource>()
        {
            if self.text_edit_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(self.text_edit_cookie) };
                self.text_edit_cookie = TF_INVALID_COOKIE;
            }
            if self.text_layout_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(self.text_layout_cookie) };
                self.text_layout_cookie = TF_INVALID_COOKIE;
            }
        }
        self.text_edit_cookie = TF_INVALID_COOKIE;
        self.text_layout_cookie = TF_INVALID_COOKIE;
    }

    fn overlay_hwnds(&self) -> [HWND; 3] {
        let h_cand = self
            .candidate_popup
            .as_ref()
            .and_then(|p| p.try_borrow().ok())
            .map(|p| p.hwnd())
            .unwrap_or_default();
        let h_preedit = self
            .preedit_popup
            .as_ref()
            .and_then(|p| p.try_borrow().ok())
            .map(|p| p.hwnd())
            .unwrap_or_default();
        let h_hud = self.hud_toast.as_ref().map(|h| h.hwnd()).unwrap_or_default();
        [h_cand, h_preedit, h_hud]
    }

    fn update_overlay_locales(&mut self) {
        let loc = self.session.effective_display_locale_id();
        if let Some(ref popup) = self.candidate_popup
            && let Ok(mut p) = popup.try_borrow_mut()
        {
            p.set_locale(loc);
        }
        if let Some(ref preedit) = self.preedit_popup
            && let Ok(mut p) = preedit.try_borrow_mut()
        {
            p.set_locale(loc);
        }
        if let Some(ref mut hud) = self.hud_toast {
            hud.set_locale(loc);
        }
    }

    fn refresh_system_preferences(&mut self) {
        self.session
            .set_system_preferences(detect_system_ui_languages());
        self.update_overlay_locales();
        self.refresh_tray_icon();
    }

    fn build_tray_icon_and_tooltip(&self, light_taskbar: bool) -> (HICON, bool, String) {
        let lang_id = self.session.config().active_language.as_str();
        let display_locale = self.session.effective_display_locale_id();
        let tooltip = format!("PluriKeys — {}", self.session.hud_banner());
        if let Some(badge) = render_tray_badge(lang_id, display_locale, light_taskbar) {
            (badge, true, tooltip)
        } else {
            let fallback_id = if light_taskbar {
                IDI_MAIN_LIGHT
            } else {
                IDI_MAIN_DARK
            };
            (load_resource_icon(fallback_id), false, tooltip)
        }
    }

    fn refresh_tray_icon(&mut self) {
        let light = system_uses_light_theme();
        let key = (
            self.session.config().active_language.clone(),
            self.session.effective_display_locale_id().to_string(),
            light,
        );
        if self.last_tray_key.as_ref() == Some(&key) {
            return;
        }
        self.last_tray_key = Some(key);
        if let Some(ref btn) = self.mode_btn {
            let (icon, owned, tooltip) = self.build_tray_icon_and_tooltip(light);
            btn.set_icon(icon, owned);
            btn.set_tooltip(&tooltip);
        }
    }

    fn poll_config(&mut self) {
        if self.session.is_composing() {
            return;
        }
        if self.last_config_poll.elapsed() < CONFIG_POLL_INTERVAL {
            return;
        }
        self.last_config_poll = Instant::now();
        if self.session.sync_config_if_changed() {
            self.update_overlay_locales();
            self.refresh_tray_icon();
        }
    }

    fn prepare_sync_config_with_commit(
        &mut self,
        focus_ctx: Option<&ITfContext>,
        sink: &ITfCompositionSink,
    ) -> Option<PreparedEditRequest> {
        if !self.session.has_external_config_change() {
            return None;
        }
        let mut req = None;
        if self.session.is_composing() {
            if let Some(ctx) = focus_ctx {
                req = self.prepare_commit_boundary_on_context(ctx, sink, true);
            } else {
                self.session.clear();
                *self.composition.borrow_mut() = None;
                *self.pending_comp.borrow_mut() = None;
                self.hide_candidate_ui();
            }
        }
        self.last_config_poll = Instant::now();
        if self.session.sync_config_if_changed() {
            self.update_overlay_locales();
            self.refresh_tray_icon();
        }
        req
    }

    fn prepare_commit_boundary_on_context(
        &mut self,
        context: &ITfContext,
        sink: &ITfCompositionSink,
        prefer_context_hwnd: bool,
    ) -> Option<PreparedEditRequest> {
        let decision = self.session.handle_key(DeliveredKey::Boundary);
        let req = if !decision.effects.is_empty() {
            self.prepare_flush_effects(context, sink, decision.effects, prefer_context_hwnd, None)
        } else if self.composition.borrow().is_some() || self.session.is_composing() {
            self.prepare_end_active_composition(context, true, prefer_context_hwnd, false)
        } else {
            None
        };
        self.hide_candidate_ui();
        req
    }

    fn sync_preedit_callbacks(&mut self) {
        let weak_cand_re = self.candidate_popup.as_ref().map(Rc::downgrade);
        let weak_cand_hide = self.candidate_popup.as_ref().map(Rc::downgrade);
        if let Some(ref preedit) = self.preedit_popup
            && let Ok(mut p) = preedit.try_borrow_mut()
        {
            p.set_callbacks(
                Box::new(move |preedit_rect: RECT, placed_above: bool| {
                    if let Some(ref wc) = weak_cand_re
                        && let Some(c) = wc.upgrade()
                        && let Ok(mut guard) = c.try_borrow_mut()
                    {
                        let placement = if placed_above {
                            DockPlacement::Above
                        } else {
                            DockPlacement::Below
                        };
                        guard.schedule_reposition(preedit_rect, placement);
                    }
                }),
                Box::new(move || {
                    if let Some(ref wc) = weak_cand_hide
                        && let Some(c) = wc.upgrade()
                        && let Ok(mut guard) = c.try_borrow_mut()
                    {
                        guard.hide();
                    }
                }),
            );
        }
    }

    fn refresh_caret_callback(&mut self) {
        let weak_cand = self.candidate_popup.as_ref().map(Rc::downgrade);
        let weak_preedit = self.preedit_popup.as_ref().map(Rc::downgrade);
        *self.caret_callback.borrow_mut() = Some(Box::new(move |anchor: CaretAnchor| {
            let mut preedit_handled = false;
            if let Some(ref wp) = weak_preedit
                && let Some(p) = wp.upgrade()
                && let Ok(mut guard) = p.try_borrow_mut()
                && guard.is_visible()
            {
                guard.schedule_reposition(anchor);
                preedit_handled = true;
            }
            if !preedit_handled
                && let Some(ref wc) = weak_cand
                && let Some(c) = wc.upgrade()
                && let Ok(mut guard) = c.try_borrow_mut()
            {
                guard.schedule_reposition(anchor.rect, DockPlacement::Auto);
            }
        }));
    }

    fn ensure_candidate_popup(&mut self) {
        let dead = self
            .candidate_popup
            .as_ref()
            .and_then(|p| p.try_borrow().ok())
            .is_some_and(|p| !p.is_hwnd_alive());
        if dead {
            self.candidate_popup = None;
        }
        if self.candidate_popup.is_none() {
            let loc = self.session.effective_display_locale_id();
            if let Ok(popup) = CandidatePopup::new(loc) {
                let shared = Rc::new(RefCell::new(popup));
                CandidatePopup::register_marquee_target(&shared);
                self.candidate_popup = Some(shared);
                self.refresh_caret_callback();
                self.sync_preedit_callbacks();
            }
        }
    }

    fn ensure_preedit_popup(&mut self) {
        let dead = self
            .preedit_popup
            .as_ref()
            .and_then(|p| p.try_borrow().ok())
            .is_some_and(|p| !p.is_hwnd_alive());
        if dead {
            self.preedit_popup = None;
        }
        if self.preedit_popup.is_none() {
            let loc = self.session.effective_display_locale_id();
            if let Ok(popup) = PreeditPopup::new(loc, self.preedit_caret_jumped.clone()) {
                let shared = Rc::new(RefCell::new(popup));
                PreeditPopup::register_target(&shared);
                self.preedit_popup = Some(shared);
                self.refresh_caret_callback();
                self.sync_preedit_callbacks();
            }
        }
    }

    fn ensure_hud_toast(&mut self) {
        if self.hud_toast.as_ref().is_some_and(|h| !h.is_hwnd_alive()) {
            self.hud_toast = None;
        }
        if self.hud_toast.is_none() {
            let loc = self.session.effective_display_locale_id();
            self.hud_toast = HudToast::new(loc).ok();
        }
    }

    fn hide_candidate_ui(&mut self) {
        CandidateUiElement::end(&self.ui_element, self.ui_mgr.as_ref());
        self.cached_host_style = None;
        self.pending_direct_advance = None;
        self.accumulated_advance_px = 0;
        if let Some(ref popup) = self.candidate_popup
            && let Ok(mut p) = popup.try_borrow_mut()
        {
            p.hide();
        }
        if let Some(ref preedit) = self.preedit_popup
            && let Ok(mut p) = preedit.try_borrow_mut()
        {
            p.hide();
        }
    }

    fn hide_hud(&self) {
        if let Some(ref hud) = self.hud_toast {
            hud.hide();
        }
    }

    fn show_hud(&mut self, banner: &str) {
        if !self.session.config().show_hud {
            return;
        }
        let font_family = self.session.config().font_family.clone();
        self.ensure_hud_toast();
        if let Some(ref mut hud) = self.hud_toast {
            let _ = hud.show_banner(banner, &font_family, OverlayTheme::system());
        }
    }

    /// 3-tier read-only caret discovery (`GetTextExt` -> `GetGUIThreadInfo` ->
    /// window-bounded `GetCursorPos` / inset `GetScreenExt`).
    fn refresh_caret_rect(&mut self, context: &ITfContext) {
        let session: ITfEditSession = CaretQuerySession::new(
            context.clone(),
            self.composition.clone(),
            self.caret_rect.clone(),
        )
        .into_interface();
        if request_read_sync(context, self.client_id, &session).is_err()
            && let Some(rc) = query_win32_caret_rect()
            && let Ok(mut out) = self.caret_rect.try_borrow_mut()
        {
            *out = Some(CaretAnchor::exact(rc));
        }
        let missing = self
            .caret_rect
            .try_borrow()
            .map(|g| g.is_none())
            .unwrap_or(false);
        if missing {
            let excluded = self.overlay_hwnds();
            if let Some(rc) = query_cursor_or_view_fallback_rect(context, &excluded)
                && let Ok(mut out) = self.caret_rect.try_borrow_mut()
            {
                *out = Some(CaretAnchor::fallback(rc));
            }
        }
    }

    fn sync_candidate_ui(&mut self, context: &ITfContext) {
        let direct_mode = self.uses_direct_commit();
        let panel = self.session.panel_presentation();
        let preedit = if direct_mode {
            self.session.marked_text().filter(|s| !s.is_empty())
        } else {
            None
        };

        if panel.is_none() && preedit.is_none() {
            self.hide_candidate_ui();
            return;
        }

        let (uiless_items, uiless_sel) = match &panel {
            Some(PanelPresentation::Standard(view)) => (
                view.rows.iter().map(|r| r.glyph.clone()).collect(),
                view.selected_index,
            ),
            Some(PanelPresentation::Extended(view)) => (
                view.rows.iter().map(|r| r.glyph.clone()).collect(),
                view.selected_index,
            ),
            None => (preedit.iter().cloned().collect(), 0),
        };
        let doc_mgr = unsafe { context.GetDocumentMgr().ok() };
        CandidateUiElement::begin_or_update(
            &self.ui_element,
            self.ui_mgr.as_ref(),
            doc_mgr,
            uiless_items,
            uiless_sel,
        );

        if self.ui_element_only || !self.ui_element.should_draw_own_popup() {
            if let Some(ref popup) = self.candidate_popup
                && let Ok(mut p) = popup.try_borrow_mut()
            {
                p.hide();
            }
            if let Some(ref preedit_p) = self.preedit_popup
                && let Ok(mut p) = preedit_p.try_borrow_mut()
            {
                p.hide();
            }
            return;
        }

        if direct_mode || self.caret_rect.borrow().is_none() {
            self.refresh_caret_rect(context);
        }

        let mut anchor = self.caret_rect.borrow().unwrap_or(CaretAnchor::fallback(RECT {
            left: 120,
            top: 120,
            right: 122,
            bottom: 144,
        }));
        let font_family = self.session.config().font_family.clone();
        let font_size = self.session.config().font_size;
        let glyph_locale = match self.session.config().active_language.as_str() {
            "bg-Cyrl" => Some("bg-BG"),
            "sr-Cyrl" => Some("sr-Cyrl-RS"),
            _ => None,
        };

        // If a direct-commit host (e.g. Acrobat) has not yet advanced rcCaret after our
        // WM_CHAR / SendInput commit on this same frame, compensate immediately by the
        // committed text's rendered width (accumulating safely across rapid back-to-back
        // commits while rcCaret is still lagging) and arm a bounded settle snap.
        let mut settle_from_rect: Option<RECT> = None;
        if preedit.is_some()
            && let Some((pre_rc, committed)) = self.pending_direct_advance.take()
            && anchor.quality == CaretQuality::ExactLine
            && anchor.rect.left == pre_rc.left
            && anchor.rect.top == pre_rc.top
        {
            self.ensure_preedit_popup();
            let same_lag_origin = self
                .preedit_popup
                .as_ref()
                .and_then(|pp| pp.try_borrow().ok())
                .and_then(|p| p.active_settle_origin())
                .is_some_and(|orig| orig.left == pre_rc.left && orig.top == pre_rc.top);
            if !same_lag_origin {
                self.accumulated_advance_px = 0;
            }
            let advance_px = self
                .preedit_popup
                .as_ref()
                .and_then(|pp| pp.try_borrow_mut().ok())
                .map(|mut p| {
                    p.set_glyph_locale(glyph_locale);
                    p.measure_text_width_px(
                        &committed,
                        anchor,
                        self.cached_host_style.as_ref(),
                        &font_family,
                        font_size,
                    )
                })
                .unwrap_or(0);
            if advance_px > 0 {
                let max_acc = ((160.0 * (anchor.rect.bottom - anchor.rect.top).max(16) as f32)
                    / 18.0)
                    .round()
                    .clamp(160.0, 480.0) as i32;
                self.accumulated_advance_px = self
                    .accumulated_advance_px
                    .saturating_add(advance_px)
                    .min(max_acc);
                anchor.rect.left = anchor.rect.left.saturating_add(self.accumulated_advance_px);
                anchor.rect.right = anchor.rect.right.saturating_add(self.accumulated_advance_px);
                settle_from_rect = Some(pre_rc);
            }
        } else {
            self.pending_direct_advance = None;
            self.accumulated_advance_px = 0;
        }

        // 1. Probe host font & color ONCE on idle -> active preedit transition while
        //    the preedit popup is still hidden so pixel sampling never reads itself.
        let host_target_hwnd = if preedit.is_some() {
            let excluded = self.overlay_hwnds();
            let target_hwnd = resolve_target_hwnd(Some(context), false, &excluded);
            if self.cached_host_style.is_none() {
                let style = probe_host_preedit_style(
                    Some(context),
                    self.client_id,
                    anchor.rect,
                    anchor.quality == CaretQuality::ExactLine,
                    target_hwnd,
                );
                self.cached_host_style = Some(style);
            }
            target_hwnd
        } else {
            self.cached_host_style = None;
            None
        };

        let candidate_theme = if direct_mode {
            self.cached_host_style
                .as_ref()
                .map(HostPreeditStyle::candidate_theme)
                .unwrap_or_else(OverlayTheme::system)
        } else {
            OverlayTheme::system()
        };

        // Measure companion candidate height up front so PreeditPopup + CandidatePopup
        // make a single unified above/below flip decision and never straddle the text line.
        let extra_below_px = if preedit.is_some()
            && let Some(ref panel_view) = panel
        {
            self.ensure_candidate_popup();
            self.candidate_popup
                .as_ref()
                .and_then(|popup| popup.try_borrow_mut().ok())
                .and_then(|mut p| {
                    p.set_glyph_locale(glyph_locale);
                    p.measure_panel_height_px(
                        panel_view,
                        anchor.rect,
                        &font_family,
                        font_size,
                        candidate_theme,
                    )
                    .ok()
                })
                .map(|h| h + 6)
                .unwrap_or(0)
        } else {
            0
        };

        // 2. Independent compatibility-mode preedit box (docked strictly outside the text line).
        let mut candidate_anchor_rect = anchor.rect;
        let mut candidate_placement = DockPlacement::Auto;
        if let Some(ref preedit_text) = preedit {
            self.ensure_preedit_popup();
            if let Some(ref preedit_p) = self.preedit_popup
                && let Ok(mut p) = preedit_p.try_borrow_mut()
                && let Some(ref host_style) = self.cached_host_style
            {
                p.set_glyph_locale(glyph_locale);
                if let Ok(Some((preedit_rect, placed_above))) = p.show(
                    preedit_text,
                    anchor,
                    host_style,
                    &font_family,
                    font_size,
                    extra_below_px,
                    host_target_hwnd,
                ) {
                    candidate_anchor_rect = preedit_rect;
                    candidate_placement = if placed_above {
                        DockPlacement::Above
                    } else {
                        DockPlacement::Below
                    };
                    if let Some(pre_rc) = settle_from_rect {
                        p.arm_settle_after_commit(pre_rc);
                    }
                }
            }
        } else if let Some(ref preedit_p) = self.preedit_popup
            && let Ok(mut p) = preedit_p.try_borrow_mut()
        {
            p.hide();
        }

        // 3. Candidate popup (docks in coordinated order with preedit, or Auto in native TSF mode).
        if let Some(ref panel_view) = panel {
            self.ensure_candidate_popup();
            if let Some(ref popup) = self.candidate_popup
                && let Ok(mut p) = popup.try_borrow_mut()
            {
                p.set_glyph_locale(glyph_locale);
                let _ = p.show(
                    panel_view,
                    candidate_anchor_rect,
                    &font_family,
                    font_size,
                    candidate_theme,
                    candidate_placement,
                );
            }
        } else if let Some(ref popup) = self.candidate_popup
            && let Ok(mut p) = popup.try_borrow_mut()
        {
            p.hide();
        }
    }

    fn prepare_flush_effects(
        &mut self,
        context: &ITfContext,
        sink: &ITfCompositionSink,
        effects: Vec<TextEffect>,
        prefer_context_hwnd: bool,
        post_replay: Option<PostCommitKeyReplay>,
    ) -> Option<PreparedEditRequest> {
        let excluded = self.overlay_hwnds();
        let prefer_wm_char = self.is_dedicated_direct_host() || prefer_context_hwnd;
        if effects.is_empty() {
            return post_replay.map(|replay| PreparedEditRequest::DirectOnly {
                context: context.clone(),
                commit: String::new(),
                prefer_context_hwnd,
                prefer_wm_char,
                excluded_overlays: excluded,
                post_replay: Some(replay),
            });
        }

        let mut commit = String::new();
        let mut mark: Option<String> = None;
        for eff in effects {
            match eff {
                TextEffect::Commit(s) => commit.push_str(&s),
                TextEffect::Mark(s) => mark = Some(s),
            }
        }

        // Direct Win32 commit path (user `direct_commit_hosts` or any context whose
        // TSF write interface failed structurally).
        if self.uses_direct_commit() {
            if !commit.is_empty() {
                let pre_commit_rect = self.caret_rect.borrow().map(|a| a.rect);
                self.cached_host_style = None;
                if let Some(rc) = pre_commit_rect {
                    self.pending_direct_advance = Some((rc, commit.clone()));
                }
            }
            return Some(PreparedEditRequest::DirectOnly {
                context: context.clone(),
                commit,
                prefer_context_hwnd,
                prefer_wm_char,
                excluded_overlays: excluded,
                post_replay,
            });
        }

        let preedit = mark.unwrap_or_else(|| self.session.marked_text().unwrap_or_default());
        let commit_langid = self.active_commit_langid();

        {
            let mut slot = self.pending_comp.borrow_mut();
            if let Some(existing) = slot.as_mut() {
                existing.commit.push_str(&commit);
                existing.preedit = preedit;
                if post_replay.is_some() {
                    existing.post_replay = post_replay;
                }
                if commit_langid.is_some() {
                    existing.commit_langid = commit_langid;
                }
            } else {
                *slot = Some(PendingComposition {
                    commit,
                    preedit,
                    post_replay,
                    commit_langid,
                });
            }
        }

        let in_request_call = Rc::new(Cell::new(false));
        let post_queue: PostSessionQueue = Rc::new(RefCell::new(Vec::new()));
        let edit_session: ITfEditSession = ComposeEditSession::new(
            context.clone(),
            self.composition.clone(),
            sink.clone(),
            self.pending_comp.clone(),
            self.preedit_attr_atom.clone(),
            self.in_own_edit_session.clone(),
            in_request_call.clone(),
            self.tsf_write_failed.clone(),
            prefer_context_hwnd,
            prefer_wm_char,
            excluded,
            self.caret_rect.clone(),
            self.caret_callback.clone(),
            post_queue.clone(),
        )
        .into_interface();

        Some(PreparedEditRequest::Compose {
            context: context.clone(),
            client_id: self.client_id,
            session: edit_session,
            in_request_call,
            post_queue,
            tsf_write_failed: self.tsf_write_failed.clone(),
            composition: self.composition.clone(),
            pending_comp: self.pending_comp.clone(),
            prefer_context_hwnd,
            prefer_wm_char,
            excluded_overlays: excluded,
        })
    }

    fn prepare_end_active_composition(
        &mut self,
        context: &ITfContext,
        commit_marked: bool,
        prefer_context_hwnd: bool,
        async_only: bool,
    ) -> Option<PreparedEditRequest> {
        let final_text = if commit_marked {
            self.session.marked_text()
        } else {
            Some(String::new())
        };
        self.session.clear();
        *self.pending_comp.borrow_mut() = None;
        self.hide_candidate_ui();
        let prefer_wm_char = self.is_dedicated_direct_host() || prefer_context_hwnd;
        if self.uses_direct_commit() {
            if let Some(text) = final_text
                && !text.is_empty()
            {
                let excluded = self.overlay_hwnds();
                return Some(PreparedEditRequest::DirectOnly {
                    context: context.clone(),
                    commit: text,
                    prefer_context_hwnd,
                    prefer_wm_char,
                    excluded_overlays: excluded,
                    post_replay: None,
                });
            }
            return None;
        }
        let has_matching_comp = self
            .composition
            .borrow()
            .as_ref()
            .is_some_and(|active| active.context == *context);
        if has_matching_comp {
            let edit_session: ITfEditSession = EndCompositionSession::new(
                context.clone(),
                self.composition.clone(),
                final_text,
                self.active_commit_langid(),
                self.in_own_edit_session.clone(),
            )
            .into_interface();
            return Some(PreparedEditRequest::EndComposition {
                context: context.clone(),
                client_id: self.client_id,
                session: edit_session,
                async_only,
            });
        }
        None
    }

    fn handle_command(&mut self, cmd_id: u32) {
        self.poll_config();
        match cmd_id {
            CMD_CYCLE_LANGUAGE => {
                if self.session.cycle_language().is_some() {
                    self.refresh_tray_icon();
                }
            }
            CMD_EXTENDED_CHARS => {
                let _ = self.session.set_language(EXTENDED_CHARACTERS_ID);
                self.refresh_tray_icon();
            }
            CMD_TOGGLE_SPECIAL => {
                if !self.session.is_extended_mode() {
                    let _ = self.session.toggle_special();
                }
            }
            CMD_TOGGLE_MATH => {
                if !self.session.is_extended_mode() {
                    let _ = self.session.toggle_math();
                }
            }
            CMD_TOGGLE_GREEK => {
                if !self.session.is_extended_mode() {
                    let _ = self.session.toggle_greek_stem();
                }
            }
            CMD_TOGGLE_ROMAN => {
                if !self.session.is_extended_mode() {
                    let _ = self.session.toggle_roman_numerals();
                }
            }
            CMD_RELOAD_CONFIG => {
                self.session.reload_config();
                self.update_overlay_locales();
                self.refresh_tray_icon();
            }
            CMD_OPEN_SETTINGS => {
                if !self.secure_mode {
                    launch_settings_app();
                }
            }
            id if id >= CMD_LANG_BASE && id < CMD_EXTENDED_CHARS => {
                let idx = (id - CMD_LANG_BASE) as usize;
                if let Some(lang_id) = self.menu_lang_ids.get(idx).cloned() {
                    let _ = self.session.set_language(&lang_id);
                    self.refresh_tray_icon();
                }
            }
            _ => {}
        }
    }

    fn show_tray_popup_menu(&mut self) {
        let entries = self.build_menu();
        let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        for entry in entries {
            match entry {
                MenuEntry::Separator => {
                    let _ = unsafe { AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null()) };
                }
                MenuEntry::Item {
                    id,
                    label,
                    checked,
                    disabled,
                } => {
                    let mut flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                    if disabled {
                        flags |= MF_GRAYED;
                    }
                    let text = HSTRING::from(label);
                    let _ =
                        unsafe { AppendMenuW(hmenu, flags, id as usize, PCWSTR(text.as_ptr())) };
                }
            }
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let owner = unsafe { GetFocus() };
        let chosen = unsafe {
            TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_LEFTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                Some(0),
                owner,
                None,
            )
        };
        let _ = unsafe { DestroyMenu(hmenu) };
        if chosen.0 > 0 {
            self.handle_command(chosen.0 as u32);
        }
    }

    fn build_menu(&mut self) -> Vec<MenuEntry> {
        self.refresh_system_preferences();
        self.poll_config();
        let loc = self.session.effective_display_locale_id();
        let catalog = LocalizationCatalog::global();
        let cfg = self.session.config();
        let is_ext = self.session.is_extended_mode();

        let mut entries = Vec::new();
        let mut menu_lang_ids = Vec::new();

        for choice in cfg.ordered_cycle_choices() {
            match choice {
                CycleChoice::Language(lang_id) => {
                    let idx = menu_lang_ids.len();
                    let label = catalog.profile_display_name(&lang_id, loc);
                    let checked = cfg.active_language == lang_id;
                    menu_lang_ids.push(lang_id);
                    entries.push(MenuEntry::Item {
                        id: CMD_LANG_BASE + idx as u32,
                        label,
                        checked,
                        disabled: false,
                    });
                }
                CycleChoice::Extended => {
                    let ext_label = ExtendedCharactersCatalog::global().display_name(loc);
                    entries.push(MenuEntry::Item {
                        id: CMD_EXTENDED_CHARS,
                        label: ext_label,
                        checked: cfg.active_language == EXTENDED_CHARACTERS_ID,
                        disabled: false,
                    });
                }
            }
        }

        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Item {
            id: CMD_TOGGLE_SPECIAL,
            label: catalog.symbol_set_name("Special", loc),
            checked: cfg.special_enabled,
            disabled: is_ext,
        });
        entries.push(MenuEntry::Item {
            id: CMD_TOGGLE_MATH,
            label: catalog.symbol_set_name("Math", loc),
            checked: cfg.math_enabled,
            disabled: is_ext,
        });
        entries.push(MenuEntry::Item {
            id: CMD_TOGGLE_GREEK,
            label: catalog.symbol_set_name("GreekSTEM", loc),
            checked: cfg.greek_stem_enabled,
            disabled: is_ext,
        });
        entries.push(MenuEntry::Item {
            id: CMD_TOGGLE_ROMAN,
            label: catalog.symbol_set_name("Roman", loc),
            checked: cfg.roman_numerals_enabled,
            disabled: is_ext,
        });
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Item {
            id: CMD_OPEN_SETTINGS,
            label: catalog
                .ui_text(loc, "menu.settings", "PluriKeys Settings...")
                .to_string(),
            checked: false,
            disabled: false,
        });
        entries.push(MenuEntry::Item {
            id: CMD_RELOAD_CONFIG,
            label: catalog
                .ui_text(loc, "menu.reloadConfig", "Reload Configuration")
                .to_string(),
            checked: false,
            disabled: false,
        });

        self.menu_lang_ids = menu_lang_ids;
        entries
    }
}

struct SharedLangBarBridge {
    state: Rc<RefCell<ProcessorState>>,
}

impl LangBarCallback for SharedLangBarBridge {
    fn on_click(&self, command_id: u32, right_click: bool) {
        ffi_guard((), || {
            if let Ok(mut st) = self.state.try_borrow_mut() {
                if right_click || command_id == CMD_OPEN_MENU {
                    st.show_tray_popup_menu();
                } else {
                    st.handle_command(command_id);
                }
            }
        });
    }

    fn on_menu_select(&self, command_id: u32) {
        ffi_guard((), || {
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.handle_command(command_id);
            }
        });
    }

    fn build_menu_entries(&self) -> Vec<MenuEntry> {
        ffi_guard(Vec::new(), || {
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.build_menu()
            } else {
                Vec::new()
            }
        })
    }
}

#[implement(
    ITfTextInputProcessor,
    ITfTextInputProcessorEx,
    ITfThreadMgrEventSink,
    ITfKeyEventSink,
    ITfCompositionSink,
    ITfDisplayAttributeProvider,
    ITfThreadFocusSink,
    ITfCompartmentEventSink,
    ITfTextEditSink,
    ITfTextLayoutSink
)]
pub(crate) struct PluriKeysProcessor {
    state: Rc<RefCell<ProcessorState>>,
    key_busy: Cell<bool>,
    deferred_comp_terminated: Cell<bool>,
    deferred_deactivate: Cell<bool>,
}

impl PluriKeysProcessor {
    pub(crate) fn create_com() -> ComObject<Self> {
        add_dll_ref();
        Self {
            state: Rc::new(RefCell::new(ProcessorState::new())),
            key_busy: Cell::new(false),
            deferred_comp_terminated: Cell::new(false),
            deferred_deactivate: Cell::new(false),
        }
        .into()
    }

    fn drain_deferred(&self) {
        if self.deferred_deactivate.replace(false)
            && let Ok(mut st) = self.state.try_borrow_mut()
        {
            perform_deactivate(&mut st);
            return;
        }
        if self.deferred_comp_terminated.replace(false)
            && let Ok(mut st) = self.state.try_borrow_mut()
        {
            *st.composition.borrow_mut() = None;
            *st.pending_comp.borrow_mut() = None;
            st.session.clear();
            st.hide_candidate_ui();
        }
    }
}

fn perform_deactivate(st: &mut ProcessorState) {
    st.hide_candidate_ui();
    st.hide_hud();
    st.unadvise_watched_context();

    if let Some(comp) = st.openclose_compartment.take()
        && st.openclose_sink_cookie != TF_INVALID_COOKIE
    {
        if let Ok(source) = comp.cast::<ITfSource>() {
            let _ = unsafe { source.UnadviseSink(st.openclose_sink_cookie) };
        }
        st.openclose_sink_cookie = TF_INVALID_COOKIE;
    }

    st.mode_btn = None;
    if let Some(thread_mgr) = st.thread_mgr.take() {
        if let Ok(key_mgr) = thread_mgr.cast::<ITfKeystrokeMgr>() {
            let _ = unsafe { key_mgr.UnadviseKeyEventSink(st.client_id) };
        }
        if let Ok(source) = thread_mgr.cast::<ITfSource>() {
            if st.thread_mgr_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(st.thread_mgr_cookie) };
                st.thread_mgr_cookie = TF_INVALID_COOKIE;
            }
            if st.focus_sink_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(st.focus_sink_cookie) };
                st.focus_sink_cookie = TF_INVALID_COOKIE;
            }
        }
        if let Ok(lb_mgr) = thread_mgr.cast::<ITfLangBarItemMgr>() {
            for btn in st.langbar_items.drain(..) {
                let item: ITfLangBarItem = btn.to_interface();
                let _ = unsafe { lb_mgr.RemoveItem(&item) };
            }
        }
    }
    st.ui_mgr = None;
    st.candidate_popup = None;
    st.preedit_popup = None;
    st.cached_host_style = None;
    st.cached_pwd_scope = None;
    st.eaten_down_vks = [false; 256];
    st.pending_direct_advance = None;
    st.hud_toast = None;
    st.secure_mode = false;
    st.ui_element_only = false;
    if let Ok(mut c) = st.composition.try_borrow_mut() {
        *c = None;
    }
    if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
        *p = None;
    }
    st.session.clear();
}

impl Drop for PluriKeysProcessor {
    fn drop(&mut self) {
        release_dll_ref();
    }
}

fn load_resource_icon(res_id: u16) -> HICON {
    let hinst = module_hinstance();
    let handle = unsafe {
        LoadImageW(
            Some(hinst),
            PCWSTR(res_id as usize as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
    };
    handle.map(|h| HICON(h.0)).unwrap_or_default()
}

/// Checks whether a Win32 `Edit` control carries the `ES_PASSWORD` style bit.
fn is_hwnd_win32_password_edit(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    if (style & (ES_PASSWORD as u32)) == 0 {
        return false;
    }
    let mut cls_buf = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut cls_buf) } as usize;
    if len == 0 {
        return false;
    }
    let cls_name = String::from_utf16_lossy(&cls_buf[..len]);
    cls_name.eq_ignore_ascii_case("Edit") || cls_name.to_ascii_lowercase().contains("edit")
}

/// Fast, zero-EditSession check for read-only contexts, disabled/empty compartments,
/// and Win32 `ES_PASSWORD` controls.
fn is_context_mutable_fast(context: &ITfContext, excluded_overlays: &[HWND]) -> bool {
    if let Ok(status) = unsafe { context.GetStatus() }
        && (status.dwDynamicFlags & TF_SD_READONLY) != 0
    {
        return false;
    }
    if let Ok(comp_mgr) = context.cast::<ITfCompartmentMgr>() {
        for guid in [
            GUID_COMPARTMENT_KEYBOARD_DISABLED,
            GUID_COMPARTMENT_EMPTYCONTEXT,
        ] {
            if let Ok(comp) = unsafe { comp_mgr.GetCompartment(&guid) }
                && let Ok(var) = unsafe { comp.GetValue() }
                && i32::try_from(&var).ok() == Some(1)
            {
                return false;
            }
        }
    }
    if let Some(hwnd) = resolve_target_hwnd(Some(context), false, excluded_overlays)
        && is_hwnd_win32_password_edit(hwnd)
    {
        return false;
    }
    true
}

/// Probes `GUID_PROP_INPUTSCOPE` once per `ITfContext` (outside any `RefCell` borrow).
fn probe_password_input_scope(context: &ITfContext, client_id: u32) -> bool {
    if client_id == 0 {
        return false;
    }
    let is_pwd = Rc::new(Cell::new(false));
    let probe: ITfEditSession =
        PasswordScopeQuerySession::new(context.clone(), is_pwd.clone()).into_interface();
    request_read_sync(context, client_id, &probe).is_ok() && is_pwd.get()
}

fn launch_settings_app() {
    for root in install_root_candidates() {
        for candidate in [
            root.join("plurikeys_settings.exe"),
            root.join("x64").join("plurikeys_settings.exe"),
        ] {
            if candidate.is_file() {
                let _ = Command::new(candidate).spawn();
                return;
            }
        }
    }
    if let Some(cfg_path) = PluriKeysConfig::config_path() {
        let _ = Command::new("notepad.exe").arg(cfg_path).spawn();
    }
}

impl PluriKeysProcessor_Impl {
    fn bind_context_sinks(&self, st: &mut ProcessorState, new_ctx: Option<&ITfContext>) {
        if st.watched_context.as_ref() == new_ctx {
            return;
        }
        st.unadvise_watched_context();
        let Some(ctx) = new_ctx else {
            return;
        };
        if let Ok(source) = ctx.cast::<ITfSource>() {
            let edit_sink: ITfTextEditSink =
                (&*self.as_interface::<ITfTextEditSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfTextEditSink::IID, &edit_sink) } {
                st.text_edit_cookie = cookie;
            }
            let layout_sink: ITfTextLayoutSink =
                (&*self.as_interface::<ITfTextLayoutSink>()).clone();
            if let Ok(cookie) =
                unsafe { source.AdviseSink(&ITfTextLayoutSink::IID, &layout_sink) }
            {
                st.text_layout_cookie = cookie;
            }
            st.watched_context = Some(ctx.clone());
        }
    }

    fn activate_inner(&self, ptim: Ref<ITfThreadMgr>, tid: u32, dwflags: u32) -> Result<()> {
        let Some(thread_mgr) = ptim.as_ref().cloned() else {
            return Err(E_FAIL.into());
        };

        pin_dll_module();

        let mut st = self
            .state
            .try_borrow_mut()
            .map_err(|_| windows_core::Error::from(E_FAIL))?;
        st.thread_mgr = Some(thread_mgr.clone());
        st.client_id = tid;
        st.secure_mode = (dwflags & TF_TMAE_SECUREMODE) != 0;
        st.ui_element_only = (dwflags & TF_TMAE_UIELEMENTENABLEDONLY) != 0;
        st.ui_mgr = thread_mgr.cast::<ITfUIElementMgr>().ok();
        st.preedit_attr_atom = register_preedit_atom().ok();

        if let Ok(source) = thread_mgr.cast::<ITfSource>() {
            let tm_sink: ITfThreadMgrEventSink =
                (&*self.as_interface::<ITfThreadMgrEventSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &tm_sink) }
            {
                st.thread_mgr_cookie = cookie;
            }
            let focus_sink: ITfThreadFocusSink =
                (&*self.as_interface::<ITfThreadFocusSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfThreadFocusSink::IID, &focus_sink) }
            {
                st.focus_sink_cookie = cookie;
            }
        }

        if let Ok(comp_mgr) = thread_mgr.cast::<ITfCompartmentMgr>() {
            if let Ok(comp) =
                unsafe { comp_mgr.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) }
            {
                let _ = unsafe { comp.SetValue(tid, &VARIANT::from(1i32)) };
                if let Ok(comp_source) = comp.cast::<ITfSource>() {
                    let comp_sink: ITfCompartmentEventSink =
                        (&*self.as_interface::<ITfCompartmentEventSink>()).clone();
                    if let Ok(cookie) =
                        unsafe { comp_source.AdviseSink(&ITfCompartmentEventSink::IID, &comp_sink) }
                    {
                        st.openclose_sink_cookie = cookie;
                        st.openclose_compartment = Some(comp);
                    }
                }
            }
            if let Ok(conv_comp) =
                unsafe { comp_mgr.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION) }
            {
                let _ = unsafe {
                    conv_comp.SetValue(tid, &VARIANT::from(TF_CONVERSIONMODE_NATIVE as i32))
                };
            }
        }

        if let Ok(lb_mgr) = thread_mgr.cast::<ITfLangBarItemMgr>() {
            let bridge: Rc<dyn LangBarCallback> = Rc::new(SharedLangBarBridge {
                state: self.state.clone(),
            });

            let light_theme = system_uses_light_theme();
            let (mode_icon, mode_owned, mode_tooltip) = st.build_tray_icon_and_tooltip(light_theme);
            st.last_tray_key = Some((
                st.session.config().active_language.clone(),
                st.session.effective_display_locale_id().to_string(),
                light_theme,
            ));
            let lang_icon_id = if light_theme {
                IDI_MAIN_LIGHT
            } else {
                IDI_MAIN_DARK
            };

            let mode_btn = LangBarButton::new(
                GUID_LBI_INPUTMODE,
                TF_LBI_STYLE_BTN_BUTTON,
                "PluriKeys",
                &mode_tooltip,
                mode_icon,
                mode_owned,
                CMD_CYCLE_LANGUAGE,
                false,
                bridge.clone(),
            );
            let lang_btn = LangBarButton::new(
                GUID_LANGBAR_LANG_BTN,
                TF_LBI_STYLE_BTN_BUTTON,
                "PluriKeys",
                "Switch Language (Ctrl+Shift)",
                load_resource_icon(lang_icon_id),
                false,
                CMD_CYCLE_LANGUAGE,
                false,
                bridge.clone(),
            );
            let menu_btn = LangBarButton::new(
                GUID_LANGBAR_MENU_BTN,
                TF_LBI_STYLE_BTN_MENU,
                "PluriKeys Menu",
                "PluriKeys Settings & Modes",
                load_resource_icon(IDI_CONFIG),
                false,
                CMD_OPEN_MENU,
                true,
                bridge,
            );

            let mode_item: ITfLangBarItem = mode_btn.to_interface();
            if unsafe { lb_mgr.AddItem(&mode_item) }.is_ok() {
                st.mode_btn = Some(mode_btn.clone());
                st.langbar_items.push(mode_btn);
            }
            for btn in [lang_btn, menu_btn] {
                let item: ITfLangBarItem = btn.to_interface();
                if unsafe { lb_mgr.AddItem(&item) }.is_ok() {
                    st.langbar_items.push(btn);
                }
            }
        }

        if let Ok(focus_dm) = unsafe { thread_mgr.GetFocus() }
            && let Ok(top_ctx) = unsafe { focus_dm.GetTop() }
        {
            self.bind_context_sinks(&mut st, Some(&top_ctx));
        }

        let key_mgr: ITfKeystrokeMgr = thread_mgr.cast()?;
        let key_sink: ITfKeyEventSink = (&*self.as_interface::<ITfKeyEventSink>()).clone();
        unsafe { key_mgr.AdviseKeyEventSink(tid, &key_sink, true)? };

        Ok(())
    }

    fn process_key_event(
        &self,
        pic: Ref<ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
        is_key_down: bool,
        is_test_only: bool,
    ) -> Result<BOOL> {
        // Always let synthesized Unicode packets (`VK_PACKET`) and our own post-commit
        // replayed boundary keys (`PLURIKEYS_SYNTH_EXTRA_INFO`) pass straight through.
        if (wparam.0 & 0xFFFF) as u16 == VK_PACKET.0
            || (unsafe { GetMessageExtraInfo() }.0 as usize) == PLURIKEYS_SYNTH_EXTRA_INFO
        {
            return Ok(BOOL::from(false));
        }

        let Some(context) = pic.as_ref() else {
            return Ok(BOOL::from(false));
        };

        let raw = RawKeyEvent::from_tsf(wparam, lparam);

        struct KeyBusyGuard<'a>(&'a PluriKeysProcessor);
        impl Drop for KeyBusyGuard<'_> {
            fn drop(&mut self) {
                self.0.key_busy.set(false);
                self.0.drain_deferred();
            }
        }
        self.key_busy.set(true);
        let _busy_guard = KeyBusyGuard(self);

        // Fast-path paired KeyUp consumption so keys eaten on KeyDown never leak
        // orphan WM_KEYUP events into Acrobat or custom host shortcut handlers.
        if !is_key_down {
            let vk_idx = raw.vk as usize;
            if vk_idx < 256
                && let Ok(mut st) = self.state.try_borrow_mut()
                && st.eaten_down_vks[vk_idx]
            {
                if !is_test_only {
                    st.eaten_down_vks[vk_idx] = false;
                }
                return Ok(BOOL::from(true));
            }
        }

        // Check per-context cached PasswordScope; only probe once per ITfContext and
        // strictly outside any RefCell<ProcessorState> borrow.
        let need_pwd_probe = {
            let Ok(st) = self.state.try_borrow() else {
                return Ok(BOOL::from(false));
            };
            let excluded = st.overlay_hwnds();
            if !is_context_mutable_fast(context, &excluded) {
                return Ok(BOOL::from(false));
            }
            match st.cached_pwd_scope.as_ref() {
                Some((cached_ctx, true)) if cached_ctx == context => {
                    return Ok(BOOL::from(false));
                }
                Some((cached_ctx, false)) if cached_ctx == context => None,
                _ if is_key_down => Some(st.client_id),
                _ => None,
            }
        };

        if let Some(client_id) = need_pwd_probe {
            let is_pwd = probe_password_input_scope(context, client_id);
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.cached_pwd_scope = Some((context.clone(), is_pwd));
            }
            if is_pwd {
                return Ok(BOOL::from(false));
            }
        }

        let mut pending_edit: Option<PreparedEditRequest> = None;
        let consumed_result: bool;

        {
            let Ok(mut st) = self.state.try_borrow_mut() else {
                return Ok(BOOL::from(false));
            };
            if st.preedit_caret_jumped.replace(false) {
                st.session.clear();
                if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                    *p = None;
                }
                st.cached_host_style = None;
                st.pending_direct_advance = None;
                st.hide_candidate_ui();
            }
            let excluded = st.overlay_hwnds();
            if !is_test_only {
                self.bind_context_sinks(&mut st, Some(context));
            }
            st.poll_config();

            // 1. Ctrl+Shift tap cycling (poisoned by mouse buttons, European AltGr, or >650ms hold).
            if !st.session.config().ctrl_shift_enabled || raw.any_mouse_down {
                st.ctrl_shift.reset();
            } else if raw.is_altgr() {
                st.ctrl_shift.on_other_key_down();
                if !is_key_down {
                    return Ok(BOOL::from(false));
                }
            } else if is_key_down {
                if raw.is_ctrl_vk() {
                    if is_test_only {
                        st.ctrl_shift.on_ctrl_down();
                    }
                    return Ok(BOOL::from(false));
                }
                if raw.is_shift_vk() {
                    if is_test_only {
                        st.ctrl_shift.on_shift_down();
                    }
                    return Ok(BOOL::from(false));
                }
                if is_test_only {
                    st.ctrl_shift.on_other_key_down();
                }
            } else {
                if is_test_only && (raw.is_ctrl_vk() || raw.is_shift_vk()) {
                    let ev = if raw.is_ctrl_vk() {
                        st.ctrl_shift.on_ctrl_up()
                    } else {
                        st.ctrl_shift.on_shift_up()
                    };
                    if ev == CtrlShiftEvent::CycleLanguage && st.session.can_cycle_language() {
                        if st.session.is_composing() {
                            pending_edit =
                                st.prepare_end_active_composition(context, true, false, false);
                        }
                        if let Some(banner) = st.session.cycle_language() {
                            st.refresh_tray_icon();
                            st.show_hud(&banner);
                        }
                    }
                }
                drop(st);
                if let Some(req) = pending_edit {
                    execute_prepared_edit(req);
                }
                return Ok(BOOL::from(false));
            }

            if !is_key_down {
                return Ok(BOOL::from(false));
            }

            // 2. Custom user shortcuts (Ctrl/Alt/Win chords).
            if !raw.is_modifier_vk()
                && let Some(action) = st.session.config().shortcuts.match_event(
                    raw.vk,
                    raw.shift,
                    raw.ctrl,
                    raw.alt,
                    raw.win,
                )
            {
                let blocked_in_extended = st.session.is_extended_mode()
                    && matches!(
                        action,
                        ShortcutAction::ToggleSpecial
                            | ShortcutAction::ToggleMath
                            | ShortcutAction::ToggleGreekStem
                    );
                if !blocked_in_extended {
                    if is_test_only {
                        return Ok(BOOL::from(true));
                    }
                    if st.session.is_composing() {
                        pending_edit =
                            st.prepare_end_active_composition(context, true, false, false);
                    }
                    if let Some(banner) = st.session.execute_shortcut(action) {
                        st.refresh_tray_icon();
                        st.show_hud(&banner);
                    }
                    if (raw.vk as usize) < 256 {
                        st.eaten_down_vks[raw.vk as usize] = true;
                    }
                    drop(st);
                    if let Some(req) = pending_edit {
                        execute_prepared_edit(req);
                    }
                    return Ok(BOOL::from(true));
                }
            }

            // 3. Normal text & navigation keys -> PluriKeysSession.
            let Some(delivered) = raw.to_delivered_key() else {
                // Non-text chord (e.g. Ctrl+S, Ctrl+C): stay strictly read-only in
                // OnTestKeyDown and let the host handle the chord natively.
                return Ok(BOOL::from(false));
            };

            if is_test_only {
                // Strictly read-only probe in OnTestKeyDown: NEVER mutate document state or
                // launch TSF write sessions here. Returning TRUE whenever `consumed`,
                // `!effects.is_empty()`, or a controlled Latin commit in an office host
                // routes the keystroke cleanly into OnKeyDown.
                let mut probe = st.session.clone();
                let decision = probe.handle_key(delivered.clone());
                let controlled_latin = !decision.consumed
                    && decision.effects.is_empty()
                    && st.uses_langid_tagging()
                    && passthrough_printable_text(&delivered).is_some();
                return Ok(BOOL::from(
                    decision.consumed || !decision.effects.is_empty() || controlled_latin,
                ));
            }

            let was_composing =
                st.session.is_composing() || st.session.panel_presentation().is_some();
            if !was_composing {
                if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                    *cr = None;
                }
                if !st.is_dedicated_direct_host() {
                    st.tsf_write_failed.set(false);
                }
            }

            let mut decision = st.session.handle_key(delivered.clone());
            let mut consumed = decision.consumed;
            let mut post_replay = None;

            if !consumed && !decision.effects.is_empty() {
                if let Some(text) = passthrough_printable_text(&delivered) {
                    decision.effects.push(TextEffect::Commit(text.to_string()));
                    consumed = true;
                } else {
                    // Non-printable boundary/navigation key (Enter, Tab, Arrows, Home/End,
                    // Delete, Shift+Enter, Shift+Arrow): consume the VK_PROCESSKEY-converted
                    // keystroke here and replay the original key strictly after DoEditSession
                    // commits the preedit text.
                    consumed = true;
                    post_replay = Some(PostCommitKeyReplay {
                        vk: raw.vk,
                        scan_code: raw.scan_code,
                        is_extended: raw.is_extended,
                        fallback_hwnd: resolve_target_hwnd(Some(context), false, &excluded),
                    });
                }
            } else if !consumed
                && decision.effects.is_empty()
                && st.uses_langid_tagging()
                && let Some(text) = passthrough_printable_text(&delivered)
            {
                // Office hosts (MS Office, WPS Office, LibreOffice): route ordinary
                // printable Latin keys through a lightweight TSF commit so every
                // word receives the active profile's `GUID_PROP_LANGID` consistently.
                decision.effects.push(TextEffect::Commit(text.to_string()));
                consumed = true;
            }

            if consumed && (raw.vk as usize) < 256 {
                st.eaten_down_vks[raw.vk as usize] = true;
            }

            if !decision.effects.is_empty() || post_replay.is_some() {
                let comp_sink: ITfCompositionSink =
                    (&*self.as_interface::<ITfCompositionSink>()).clone();
                pending_edit = st.prepare_flush_effects(
                    context,
                    &comp_sink,
                    decision.effects,
                    false,
                    post_replay,
                );
            }
            consumed_result = consumed;
        }

        // Execute the prepared TSF EditSession strictly AFTER dropping self.state borrow.
        if let Some(req) = pending_edit {
            execute_prepared_edit(req);
        }
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.sync_candidate_ui(context);
        }

        Ok(BOOL::from(consumed_result))
    }
}

impl ITfTextInputProcessor_Impl for PluriKeysProcessor_Impl {
    fn Activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        com_guard(|| self.activate_inner(ptim, tid, 0))
    }

    fn Deactivate(&self) -> Result<()> {
        com_guard(|| {
            if let Ok(mut st) = self.state.try_borrow_mut() {
                perform_deactivate(&mut st);
            } else {
                self.deferred_deactivate.set(true);
            }
            Ok(())
        })
    }
}

impl ITfTextInputProcessorEx_Impl for PluriKeysProcessor_Impl {
    fn ActivateEx(&self, ptim: Ref<ITfThreadMgr>, tid: u32, dwflags: u32) -> Result<()> {
        com_guard(|| self.activate_inner(ptim, tid, dwflags))
    }
}

impl ITfThreadMgrEventSink_Impl for PluriKeysProcessor_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        com_guard(|| Ok(()))
    }

    fn OnUninitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        com_guard(|| Ok(()))
    }

    fn OnSetFocus(
        &self,
        pdimfocus: Ref<ITfDocumentMgr>,
        pdimprevfocus: Ref<ITfDocumentMgr>,
    ) -> Result<()> {
        com_guard(|| {
            if self.key_busy.get() {
                return Ok(());
            }
            let pending_edit = if let Ok(mut st) = self.state.try_borrow_mut() {
                st.ctrl_shift.reset();
                st.eaten_down_vks = [false; 256];
                st.cached_pwd_scope = None;
                if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                    *cr = None;
                }

                // Never request a write EditSession on `pdimprevfocus` during focus
                // transition: hosts such as Acrobat may already be tearing down the
                // outgoing text store. Clear local state cleanly and let the host's
                // native OnCompositionTerminated handle outgoing compositions.
                if pdimfocus.as_ref() != pdimprevfocus.as_ref() {
                    st.tsf_write_failed.set(false);
                    st.session.clear();
                    if let Ok(mut c) = st.composition.try_borrow_mut() {
                        *c = None;
                    }
                    if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                        *p = None;
                    }
                }

                st.hide_candidate_ui();
                st.hide_hud();
                st.refresh_system_preferences();

                let focus_ctx = pdimfocus.as_ref().and_then(|d| unsafe { d.GetTop().ok() });
                self.bind_context_sinks(&mut st, focus_ctx.as_ref());
                let comp_sink: ITfCompositionSink =
                    (&*self.as_interface::<ITfCompositionSink>()).clone();
                st.prepare_sync_config_with_commit(focus_ctx.as_ref(), &comp_sink)
            } else {
                None
            };
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            Ok(())
        })
    }

    fn OnPushContext(&self, pic: Ref<ITfContext>) -> Result<()> {
        com_guard(|| {
            if !self.key_busy.get()
                && let Ok(mut st) = self.state.try_borrow_mut()
            {
                self.bind_context_sinks(&mut st, pic.as_ref());
            }
            Ok(())
        })
    }

    fn OnPopContext(&self, picprev: Ref<ITfContext>) -> Result<()> {
        com_guard(|| {
            if let Ok(mut st) = self.state.try_borrow_mut()
                && picprev.is_some()
                && st.watched_context.as_ref() == picprev.as_ref()
            {
                st.unadvise_watched_context();
                st.cached_pwd_scope = None;
                if let Ok(mut c) = st.composition.try_borrow_mut() {
                    *c = None;
                }
                if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                    *p = None;
                }
                st.session.clear();
                st.hide_candidate_ui();
            }
            Ok(())
        })
    }
}

impl ITfKeyEventSink_Impl for PluriKeysProcessor_Impl {
    fn OnSetFocus(&self, fforeground: BOOL) -> Result<()> {
        com_guard(|| {
            if self.key_busy.get() {
                return Ok(());
            }
            if !fforeground.as_bool()
                && let Ok(mut st) = self.state.try_borrow_mut()
            {
                st.ctrl_shift.reset();
                st.hide_candidate_ui();
                st.hide_hud();
            }
            Ok(())
        })
    }

    fn OnTestKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        com_guard(|| self.process_key_event(pic, wparam, lparam, true, true))
    }

    fn OnTestKeyUp(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        com_guard(|| self.process_key_event(pic, wparam, lparam, false, true))
    }

    fn OnKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        com_guard(|| self.process_key_event(pic, wparam, lparam, true, false))
    }

    fn OnKeyUp(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        com_guard(|| self.process_key_event(pic, wparam, lparam, false, false))
    }

    fn OnPreservedKey(&self, _pic: Ref<ITfContext>, _rguid: *const GUID) -> Result<BOOL> {
        com_guard(|| Ok(BOOL::from(false)))
    }
}

impl ITfCompositionSink_Impl for PluriKeysProcessor_Impl {
    fn OnCompositionTerminated(
        &self,
        ecwrite: u32,
        pcomposition: Ref<ITfComposition>,
    ) -> Result<()> {
        com_guard(|| {
            if self.key_busy.get() {
                self.deferred_comp_terminated.set(true);
                return Ok(());
            }
            if let Ok(mut st) = self.state.try_borrow_mut() {
                let owning_ctx = st
                    .composition
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut c| c.take())
                    .map(|active| active.context);
                if let Some(comp) = pcomposition.as_ref()
                    && let Some(ref ctx) = owning_ctx
                    && let Ok(range) = unsafe { comp.GetRange() }
                    && let Ok(prop) = unsafe { ctx.GetProperty(&GUID_PROP_ATTRIBUTE) }
                {
                    let _ = unsafe { prop.Clear(ecwrite, &range) };
                }
                if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                    *p = None;
                }
                st.session.clear();
                st.hide_candidate_ui();
            } else {
                self.deferred_comp_terminated.set(true);
            }
            Ok(())
        })
    }
}

impl ITfTextEditSink_Impl for PluriKeysProcessor_Impl {
    fn OnEndEdit(
        &self,
        pic: Ref<ITfContext>,
        ecreadonly: u32,
        peditrecord: Ref<ITfEditRecord>,
    ) -> Result<()> {
        com_guard(|| {
            if self.key_busy.get() {
                return Ok(());
            }
            let Ok(mut st) = self.state.try_borrow_mut() else {
                return Ok(());
            };
            if st.in_own_edit_session.get() {
                return Ok(());
            }

            let sel_changed = peditrecord
                .as_ref()
                .and_then(|rec| unsafe { rec.GetSelectionStatus().ok() })
                .is_some_and(|b| b.as_bool());
            if !sel_changed {
                return Ok(());
            }

            // External selection change (e.g., user clicked into a different HTML/Electron
            // input inside the same single-DocumentMgr tab, or clicked another paragraph):
            // reset transient write-failure state and clear any orphaned preedit.
            if !st.is_dedicated_direct_host() {
                st.tsf_write_failed.set(false);
            }
            st.cached_pwd_scope = None;
            if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                *cr = None;
            }

            let Some(ctx) = pic.as_ref() else {
                return Ok(());
            };

            let active_comp = st
                .composition
                .try_borrow()
                .ok()
                .and_then(|c| c.clone())
                .filter(|a| a.context == *ctx);
            let pending_edit = if let Some(active) = active_comp {
                if selection_outside_composition(ctx, ecreadonly, &active.comp) {
                    // Inside OnEndEdit a read lock is already held: always use TF_ES_ASYNC.
                    st.prepare_end_active_composition(ctx, true, true, true)
                } else {
                    None
                }
            } else if st.session.is_composing() || st.session.panel_presentation().is_some() {
                // Direct-commit mode or cascade hub without inline ITfComposition:
                // an external selection move cancels the floating preedit/panel cleanly.
                st.session.clear();
                if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                    *p = None;
                }
                st.hide_candidate_ui();
                None
            } else {
                None
            };
            drop(st);
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            Ok(())
        })
    }
}

impl ITfTextLayoutSink_Impl for PluriKeysProcessor_Impl {
    fn OnLayoutChange(
        &self,
        pic: Ref<ITfContext>,
        lcode: TfLayoutCode,
        _pview: Ref<ITfContextView>,
    ) -> Result<()> {
        com_guard(|| {
            if lcode != TF_LC_CHANGE || self.key_busy.get() {
                return Ok(());
            }
            let Some(ctx) = pic.as_ref() else {
                return Ok(());
            };
            let Ok(mut st) = self.state.try_borrow_mut() else {
                return Ok(());
            };
            let cand_visible = st
                .candidate_popup
                .as_ref()
                .and_then(|p| p.try_borrow().ok())
                .is_some_and(|p| p.is_visible());
            let preedit_visible = st
                .preedit_popup
                .as_ref()
                .and_then(|p| p.try_borrow().ok())
                .is_some_and(|p| p.is_visible());
            if !cand_visible && !preedit_visible {
                return Ok(());
            }
            if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                *cr = None;
            }
            st.refresh_caret_rect(ctx);
            if let Some(anchor) = st.caret_rect.try_borrow().ok().and_then(|g| *g) {
                if preedit_visible {
                    if let Some(ref preedit) = st.preedit_popup
                        && let Ok(mut p) = preedit.try_borrow_mut()
                    {
                        p.schedule_reposition(anchor);
                    }
                } else if cand_visible
                    && let Some(ref popup) = st.candidate_popup
                    && let Ok(mut p) = popup.try_borrow_mut()
                {
                    p.schedule_reposition(anchor.rect, DockPlacement::Auto);
                }
            }
            Ok(())
        })
    }
}

impl ITfDisplayAttributeProvider_Impl for PluriKeysProcessor_Impl {
    fn EnumDisplayAttributeInfo(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        com_guard(|| {
            let item: ITfDisplayAttributeInfo = PreeditAttributeInfo::new().into_interface();
            Ok(DisplayAttributeEnumerator::new(vec![item]).into_interface())
        })
    }

    fn GetDisplayAttributeInfo(&self, guid: *const GUID) -> Result<ITfDisplayAttributeInfo> {
        com_guard(|| lookup_display_attribute(guid))
    }
}

impl ITfThreadFocusSink_Impl for PluriKeysProcessor_Impl {
    fn OnSetThreadFocus(&self) -> Result<()> {
        com_guard(|| {
            let pending_edit = if let Ok(mut st) = self.state.try_borrow_mut() {
                st.refresh_system_preferences();
                let focus_ctx = st
                    .thread_mgr
                    .as_ref()
                    .and_then(|tm| unsafe { tm.GetFocus().ok() })
                    .and_then(|dm| unsafe { dm.GetTop().ok() });
                self.bind_context_sinks(&mut st, focus_ctx.as_ref());
                let comp_sink: ITfCompositionSink =
                    (&*self.as_interface::<ITfCompositionSink>()).clone();
                st.prepare_sync_config_with_commit(focus_ctx.as_ref(), &comp_sink)
            } else {
                None
            };
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            Ok(())
        })
    }

    fn OnKillThreadFocus(&self) -> Result<()> {
        com_guard(|| {
            let pending_edit = if let Ok(mut st) = self.state.try_borrow_mut() {
                let req = if st.uses_direct_commit() && st.session.is_composing() {
                    let focus_ctx = st
                        .thread_mgr
                        .as_ref()
                        .and_then(|tm| unsafe { tm.GetFocus().ok() })
                        .and_then(|dm| unsafe { dm.GetTop().ok() });
                    if let Some(ref ctx) = focus_ctx {
                        let comp_sink: ITfCompositionSink =
                            (&*self.as_interface::<ITfCompositionSink>()).clone();
                        st.prepare_commit_boundary_on_context(ctx, &comp_sink, true)
                    } else {
                        st.session.clear();
                        None
                    }
                } else {
                    None
                };
                st.ctrl_shift.reset();
                st.eaten_down_vks = [false; 256];
                st.cached_pwd_scope = None;
                st.hide_candidate_ui();
                st.hide_hud();
                req
            } else {
                None
            };
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            Ok(())
        })
    }
}

impl ITfCompartmentEventSink_Impl for PluriKeysProcessor_Impl {
    fn OnChange(&self, _rguid: *const GUID) -> Result<()> {
        com_guard(|| Ok(()))
    }
}
