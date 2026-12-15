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
    PluriKeysSession, ShortcutAction, TextEffect,
};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, VK_PACKET};
use windows::Win32::UI::TextServices::{
    GUID_COMPARTMENT_EMPTYCONTEXT, GUID_COMPARTMENT_KEYBOARD_DISABLED,
    GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, GUID_LBI_INPUTMODE, GUID_PROP_ATTRIBUTE,
    IEnumTfDisplayAttributeInfo, ITfCompartment, ITfCompartmentEventSink,
    ITfCompartmentEventSink_Impl, ITfCompartmentMgr, ITfComposition, ITfCompositionSink,
    ITfCompositionSink_Impl, ITfContext, ITfContextView, ITfDisplayAttributeInfo,
    ITfDisplayAttributeProvider, ITfDisplayAttributeProvider_Impl, ITfDocumentMgr, ITfEditRecord,
    ITfEditSession, ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfLangBarItem,
    ITfLangBarItemMgr, ITfSource, ITfTextEditSink, ITfTextEditSink_Impl, ITfTextInputProcessor,
    ITfTextInputProcessor_Impl, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl,
    ITfTextLayoutSink, ITfTextLayoutSink_Impl, ITfThreadFocusSink, ITfThreadFocusSink_Impl,
    ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl, ITfUIElementMgr,
    TF_INVALID_COOKIE, TF_LBI_STYLE_BTN_BUTTON, TF_LBI_STYLE_BTN_MENU, TF_LC_CHANGE,
    TF_SD_READONLY, TfLayoutCode,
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
use crate::factory::{add_dll_ref, install_root_candidates, module_hinstance, release_dll_ref};
use crate::fp_guard::{com_guard, ffi_guard};
use crate::ids::{
    CMD_CYCLE_LANGUAGE, CMD_EXTENDED_CHARS, CMD_LANG_BASE, CMD_OPEN_MENU, CMD_OPEN_SETTINGS,
    CMD_RELOAD_CONFIG, CMD_TOGGLE_GREEK, CMD_TOGGLE_MATH, CMD_TOGGLE_SPECIAL,
    GUID_LANGBAR_LANG_BTN, GUID_LANGBAR_MENU_BTN, IDI_CONFIG, IDI_MAIN_DARK, IDI_MAIN_LIGHT,
};
use crate::key_map::{
    PLURIKEYS_SYNTH_EXTRA_INFO, PostCommitKeyReplay, RawKeyEvent, replay_key_after_commit,
};
use crate::langbar::{LangBarButton, LangBarCallback, MenuEntry};
use crate::overlay::candidate::CandidatePopup;
use crate::overlay::hud::HudToast;
use crate::session_ops::{
    CaretQuerySession, ComposeEditSession, EndCompositionSession, InsertTextSession,
    PasswordScopeQuerySession, PendingComposition, deliver_text_direct_win32,
    query_cursor_or_view_fallback_rect, query_win32_caret_rect, request_read_sync,
    request_sync_or_async, request_write_sync_only, resolve_target_hwnd,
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

struct ProcessorState {
    thread_mgr: Option<ITfThreadMgr>,
    ui_mgr: Option<ITfUIElementMgr>,
    client_id: u32,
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

    session: PluriKeysSession,
    ctrl_shift: CtrlShiftTracker,
    last_config_poll: Instant,
    last_tray_key: Option<(String, String, bool)>,

    composition: Rc<RefCell<Option<ITfComposition>>>,
    pending_comp: Rc<RefCell<Option<PendingComposition>>>,
    pending_insert: Rc<RefCell<String>>,
    caret_rect: Rc<RefCell<Option<RECT>>>,
    caret_callback: Rc<RefCell<Option<Box<dyn Fn(RECT)>>>>,

    candidate_popup: Option<Rc<RefCell<CandidatePopup>>>,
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
            session,
            ctrl_shift: CtrlShiftTracker::new(),
            last_config_poll: Instant::now(),
            last_tray_key: None,
            composition: Rc::new(RefCell::new(None)),
            pending_comp: Rc::new(RefCell::new(None)),
            pending_insert: Rc::new(RefCell::new(String::new())),
            caret_rect: Rc::new(RefCell::new(None)),
            caret_callback: Rc::new(RefCell::new(None)),
            candidate_popup: None,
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

    fn overlay_hwnds(&self) -> [HWND; 2] {
        let h_cand = self
            .candidate_popup
            .as_ref()
            .and_then(|p| p.try_borrow().ok())
            .map(|p| p.hwnd())
            .unwrap_or_default();
        let h_hud = self.hud_toast.as_ref().map(|h| h.hwnd()).unwrap_or_default();
        [h_cand, h_hud]
    }

    fn update_overlay_locales(&mut self) {
        let loc = self.session.effective_display_locale_id();
        if let Some(ref popup) = self.candidate_popup
            && let Ok(mut p) = popup.try_borrow_mut()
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

    fn sync_config_with_commit(
        &mut self,
        focus_ctx: Option<&ITfContext>,
        sink: &ITfCompositionSink,
    ) {
        if !self.session.has_external_config_change() {
            return;
        }
        if self.session.is_composing() {
            if let Some(ctx) = focus_ctx {
                self.commit_boundary_on_context(ctx, sink, true);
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
    }

    fn commit_boundary_on_context(
        &mut self,
        context: &ITfContext,
        sink: &ITfCompositionSink,
        prefer_context_hwnd: bool,
    ) {
        let decision = self.session.handle_key(DeliveredKey::Boundary);
        if !decision.effects.is_empty() {
            self.flush_effects(context, sink, decision.effects, prefer_context_hwnd, None);
        } else if self.composition.borrow().is_some() || self.session.is_composing() {
            self.end_active_composition(context, true, prefer_context_hwnd, false);
        }
        self.hide_candidate_ui();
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
                let weak = Rc::downgrade(&shared);
                *self.caret_callback.borrow_mut() = Some(Box::new(move |rc: RECT| {
                    if let Some(p) = weak.upgrade()
                        && let Ok(mut guard) = p.try_borrow_mut()
                    {
                        guard.schedule_reposition(rc);
                    }
                }));
                self.candidate_popup = Some(shared);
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
        if let Some(ref popup) = self.candidate_popup
            && let Ok(mut p) = popup.try_borrow_mut()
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
            let _ = hud.show_banner(banner, &font_family);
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
            *out = Some(rc);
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
                *out = Some(rc);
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

        if !self.ui_element.should_draw_own_popup() {
            if let Some(ref popup) = self.candidate_popup
                && let Ok(mut p) = popup.try_borrow_mut()
            {
                p.hide();
            }
            return;
        }

        self.ensure_candidate_popup();

        if direct_mode || self.caret_rect.borrow().is_none() {
            self.refresh_caret_rect(context);
        }

        let caret = self.caret_rect.borrow().unwrap_or(RECT {
            left: 120,
            top: 120,
            right: 122,
            bottom: 144,
        });
        let font_family = self.session.config().font_family.clone();
        let font_size = self.session.config().font_size;
        let glyph_locale = match self.session.config().active_language.as_str() {
            "bg-Cyrl" => Some("bg-BG"),
            "sr-Cyrl" => Some("sr-Cyrl-RS"),
            _ => None,
        };
        if let Some(ref popup) = self.candidate_popup
            && let Ok(mut p) = popup.try_borrow_mut()
        {
            p.set_glyph_locale(glyph_locale);
            let _ = p.show(
                panel.as_ref(),
                preedit.as_deref(),
                caret,
                &font_family,
                font_size,
            );
        }
    }

    fn flush_effects(
        &mut self,
        context: &ITfContext,
        sink: &ITfCompositionSink,
        effects: Vec<TextEffect>,
        prefer_context_hwnd: bool,
        post_replay: Option<PostCommitKeyReplay>,
    ) {
        if effects.is_empty() {
            if let Some(replay) = post_replay {
                replay_key_after_commit(replay);
            }
            return;
        }
        let mut commit = String::new();
        let mut mark: Option<String> = None;
        for eff in effects {
            match eff {
                TextEffect::Commit(s) => commit.push_str(&s),
                TextEffect::Mark(s) => mark = Some(s),
            }
        }

        let prefer_wm_char = self.is_dedicated_direct_host() || prefer_context_hwnd;

        // Direct Win32 commit path (Acrobat, Reader, user `direct_commit_hosts`, or
        // any context whose TSF write interface failed structurally).
        if self.uses_direct_commit() {
            if !commit.is_empty() {
                let excluded = self.overlay_hwnds();
                deliver_text_direct_win32(
                    Some(context),
                    &commit,
                    prefer_context_hwnd,
                    prefer_wm_char,
                    &excluded,
                );
            }
            if let Some(replay) = post_replay {
                replay_key_after_commit(replay);
            }
            return;
        }

        let preedit = mark.unwrap_or_else(|| self.session.marked_text().unwrap_or_default());

        let has_active_or_pending =
            self.composition.borrow().is_some() || self.pending_comp.borrow().is_some();
        if !has_active_or_pending && preedit.is_empty() && !commit.is_empty() {
            self.enqueue_tsf_insert(context, &commit, prefer_context_hwnd, post_replay);
            return;
        }

        {
            let mut slot = self.pending_comp.borrow_mut();
            if let Some(existing) = slot.as_mut() {
                existing.commit.push_str(&commit);
                existing.preedit = preedit;
                if post_replay.is_some() {
                    existing.post_replay = post_replay;
                }
            } else {
                *slot = Some(PendingComposition {
                    commit,
                    preedit,
                    post_replay,
                });
            }
        }

        let excluded = self.overlay_hwnds();
        let edit_session: ITfEditSession = ComposeEditSession::new(
            context.clone(),
            self.composition.clone(),
            sink.clone(),
            self.pending_comp.clone(),
            self.preedit_attr_atom.clone(),
            self.in_own_edit_session.clone(),
            self.tsf_write_failed.clone(),
            prefer_wm_char,
            excluded,
            self.caret_rect.clone(),
            self.caret_callback.clone(),
        )
        .into_interface();

        if request_sync_or_async(context, self.client_id, &edit_session).is_err() {
            self.tsf_write_failed.set(true);
            *self.composition.borrow_mut() = None;
            if let Some(pending) = self.pending_comp.borrow_mut().take() {
                if !pending.commit.is_empty() {
                    deliver_text_direct_win32(
                        Some(context),
                        &pending.commit,
                        prefer_context_hwnd,
                        prefer_wm_char,
                        &excluded,
                    );
                }
                if let Some(replay) = pending.post_replay {
                    replay_key_after_commit(replay);
                }
            }
        }
    }

    fn enqueue_tsf_insert(
        &mut self,
        context: &ITfContext,
        text: &str,
        prefer_context_hwnd: bool,
        post_replay: Option<PostCommitKeyReplay>,
    ) {
        if text.is_empty() {
            if let Some(replay) = post_replay {
                replay_key_after_commit(replay);
            }
            return;
        }
        let excluded = self.overlay_hwnds();
        let prefer_wm_char = self.is_dedicated_direct_host() || prefer_context_hwnd;
        self.pending_insert.borrow_mut().push_str(text);
        let insert_session: ITfEditSession = InsertTextSession::new(
            context.clone(),
            self.pending_insert.clone(),
            post_replay,
            self.in_own_edit_session.clone(),
            self.tsf_write_failed.clone(),
            prefer_wm_char,
            excluded,
            self.caret_rect.clone(),
            self.caret_callback.clone(),
        )
        .into_interface();

        if request_sync_or_async(context, self.client_id, &insert_session).is_err() {
            self.tsf_write_failed.set(true);
            let remaining = std::mem::take(&mut *self.pending_insert.borrow_mut());
            if !remaining.is_empty() {
                deliver_text_direct_win32(
                    Some(context),
                    &remaining,
                    prefer_context_hwnd,
                    prefer_wm_char,
                    &excluded,
                );
            }
            if let Some(replay) = post_replay {
                replay_key_after_commit(replay);
            }
        }
    }

    fn end_active_composition(
        &mut self,
        context: &ITfContext,
        commit_marked: bool,
        prefer_context_hwnd: bool,
        sync_only: bool,
    ) {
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
            if let Some(ref text) = final_text
                && !text.is_empty()
            {
                let excluded = self.overlay_hwnds();
                deliver_text_direct_win32(
                    Some(context),
                    text,
                    prefer_context_hwnd,
                    prefer_wm_char,
                    &excluded,
                );
            }
            return;
        }
        if self.composition.borrow().is_some() {
            let edit_session: ITfEditSession = EndCompositionSession::new(
                context.clone(),
                self.composition.clone(),
                final_text,
                self.in_own_edit_session.clone(),
            )
            .into_interface();
            if sync_only {
                let _ = request_write_sync_only(context, self.client_id, &edit_session);
            } else {
                let _ = request_sync_or_async(context, self.client_id, &edit_session);
            }
        }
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
            CMD_RELOAD_CONFIG => {
                self.session.reload_config();
                self.update_overlay_locales();
                self.refresh_tray_icon();
            }
            CMD_OPEN_SETTINGS => {
                launch_settings_app();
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
}

impl PluriKeysProcessor {
    pub(crate) fn create_com() -> ComObject<Self> {
        add_dll_ref();
        Self {
            state: Rc::new(RefCell::new(ProcessorState::new())),
            key_busy: Cell::new(false),
            deferred_comp_terminated: Cell::new(false),
        }
        .into()
    }

    fn drain_deferred(&self) {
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

/// Checks whether a TSF context can accept PluriKeys transformations.
/// Tolerates `VT_EMPTY` compartments (sandboxed / CUAS / Acrobat hosts) while
/// automatically bypassing read-only contexts and password controls (`ES_PASSWORD`
/// and `GUID_PROP_INPUTSCOPE` == `IS_PASSWORD`).
fn is_context_mutable(
    context: &ITfContext,
    client_id: u32,
    excluded_overlays: &[HWND; 2],
) -> bool {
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
    if client_id != 0 {
        let is_pwd = Rc::new(Cell::new(false));
        let probe: ITfEditSession =
            PasswordScopeQuerySession::new(context.clone(), is_pwd.clone()).into_interface();
        if request_read_sync(context, client_id, &probe).is_ok() && is_pwd.get() {
            return false;
        }
    }
    true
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

    fn activate_inner(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        let Some(thread_mgr) = ptim.as_ref().cloned() else {
            return Err(E_FAIL.into());
        };

        let mut st = self
            .state
            .try_borrow_mut()
            .map_err(|_| windows_core::Error::from(E_FAIL))?;
        st.thread_mgr = Some(thread_mgr.clone());
        st.client_id = tid;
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

        if let Ok(comp_mgr) = thread_mgr.cast::<ITfCompartmentMgr>()
            && let Ok(comp) =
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

        let Ok(mut st) = self.state.try_borrow_mut() else {
            return Ok(BOOL::from(false));
        };
        let excluded = st.overlay_hwnds();
        if !is_context_mutable(context, st.client_id, &excluded) {
            return Ok(BOOL::from(false));
        }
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
                        st.end_active_composition(context, true, false, false);
                    }
                    if let Some(banner) = st.session.cycle_language() {
                        st.refresh_tray_icon();
                        st.show_hud(&banner);
                    }
                }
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
                    st.end_active_composition(context, true, false, false);
                }
                if let Some(banner) = st.session.execute_shortcut(action) {
                    st.refresh_tray_icon();
                    st.show_hud(&banner);
                }
                return Ok(BOOL::from(true));
            }
        }

        // 3. Normal text & navigation keys -> PluriKeysSession.
        let Some(delivered) = raw.to_delivered_key() else {
            // Non-text chord (e.g. Ctrl+S, Ctrl+C): try a strictly synchronous commit
            // without queueing an async edit session that could race after the chord.
            if is_test_only && !raw.is_modifier_vk() && st.session.is_composing() {
                st.end_active_composition(context, true, false, true);
            }
            return Ok(BOOL::from(false));
        };

        if is_test_only {
            // Strictly read-only probe in OnTestKeyDown: NEVER mutate document state or
            // launch TSF write sessions here. Returning TRUE whenever `consumed` OR
            // `!effects.is_empty()` routes boundary commits cleanly into OnKeyDown.
            let mut probe = st.session.clone();
            let decision = probe.handle_key(delivered);
            return Ok(BOOL::from(decision.consumed || !decision.effects.is_empty()));
        }

        let was_composing =
            st.session.is_composing() || st.session.panel_presentation().is_some();
        if !was_composing {
            // Clear stale cached caret coordinates before starting a new composition
            // (e.g. after scrolling or pressing Enter multiple times) and allow fresh
            // TSF recovery within single-DocumentMgr hosts like Chrome / VS Code.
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
                // commits the preedit text (works identically for TF_ES_SYNC & TF_ES_ASYNC).
                consumed = true;
                post_replay = Some(PostCommitKeyReplay {
                    vk: raw.vk,
                    scan_code: raw.scan_code,
                    is_extended: raw.is_extended,
                    fallback_hwnd: resolve_target_hwnd(Some(context), false, &excluded),
                });
            }
        }

        if !decision.effects.is_empty() || post_replay.is_some() {
            let comp_sink: ITfCompositionSink =
                (&*self.as_interface::<ITfCompositionSink>()).clone();
            st.flush_effects(context, &comp_sink, decision.effects, false, post_replay);
        }
        st.sync_candidate_ui(context);

        Ok(BOOL::from(consumed))
    }
}

impl ITfTextInputProcessor_Impl for PluriKeysProcessor_Impl {
    fn Activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        com_guard(|| self.activate_inner(ptim, tid))
    }

    fn Deactivate(&self) -> Result<()> {
        com_guard(|| {
            let Ok(mut st) = self.state.try_borrow_mut() else {
                return Ok(());
            };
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
            st.hud_toast = None;
            if let Ok(mut c) = st.composition.try_borrow_mut() {
                *c = None;
            }
            if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                *p = None;
            }
            if let Ok(mut ins) = st.pending_insert.try_borrow_mut() {
                ins.clear();
            }
            st.session.clear();
            Ok(())
        })
    }
}

impl ITfTextInputProcessorEx_Impl for PluriKeysProcessor_Impl {
    fn ActivateEx(&self, ptim: Ref<ITfThreadMgr>, tid: u32, _dwflags: u32) -> Result<()> {
        com_guard(|| self.activate_inner(ptim, tid))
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
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.ctrl_shift.reset();
                if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                    *cr = None;
                }

                let prev_ctx = pdimprevfocus
                    .as_ref()
                    .and_then(|d| unsafe { d.GetTop().ok() });
                let has_comp = st
                    .composition
                    .try_borrow()
                    .map(|c| c.is_some())
                    .unwrap_or(false);
                if st.session.is_composing() || has_comp {
                    if let Some(ref ctx) = prev_ctx {
                        let comp_sink: ITfCompositionSink =
                            (&*self.as_interface::<ITfCompositionSink>()).clone();
                        st.commit_boundary_on_context(ctx, &comp_sink, true);
                    } else {
                        st.session.clear();
                        if let Ok(mut c) = st.composition.try_borrow_mut() {
                            *c = None;
                        }
                        if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                            *p = None;
                        }
                    }
                }

                if pdimfocus.as_ref() != pdimprevfocus.as_ref() {
                    st.tsf_write_failed.set(false);
                }

                st.hide_candidate_ui();
                st.hide_hud();
                st.refresh_system_preferences();

                let focus_ctx = pdimfocus.as_ref().and_then(|d| unsafe { d.GetTop().ok() });
                self.bind_context_sinks(&mut st, focus_ctx.as_ref());
                let comp_sink: ITfCompositionSink =
                    (&*self.as_interface::<ITfCompositionSink>()).clone();
                st.sync_config_with_commit(focus_ctx.as_ref(), &comp_sink);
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
                if let Some(comp) = pcomposition.as_ref()
                    && let Ok(range) = unsafe { comp.GetRange() }
                    && let Some(ref tm) = st.thread_mgr
                    && let Ok(doc_mgr) = unsafe { tm.GetFocus() }
                    && let Ok(ctx) = unsafe { doc_mgr.GetTop() }
                    && let Ok(prop) = unsafe { ctx.GetProperty(&GUID_PROP_ATTRIBUTE) }
                {
                    let _ = unsafe { prop.Clear(ecwrite, &range) };
                }
                if let Ok(mut c) = st.composition.try_borrow_mut() {
                    *c = None;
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
                .and_then(|c| c.clone());
            if let Some(comp) = active_comp {
                if selection_outside_composition(ctx, ecreadonly, &comp) {
                    st.end_active_composition(ctx, true, true, false);
                }
            } else if st.session.is_composing() || st.session.panel_presentation().is_some() {
                // Direct-commit mode or cascade hub without inline ITfComposition:
                // an external selection move cancels the floating preedit/panel cleanly.
                st.session.clear();
                if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                    *p = None;
                }
                st.hide_candidate_ui();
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
            let popup_visible = st
                .candidate_popup
                .as_ref()
                .and_then(|p| p.try_borrow().ok())
                .is_some_and(|p| p.is_visible());
            if !popup_visible {
                return Ok(());
            }
            if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                *cr = None;
            }
            st.refresh_caret_rect(ctx);
            if let Some(rc) = st.caret_rect.try_borrow().ok().and_then(|g| *g)
                && let Some(ref popup) = st.candidate_popup
                && let Ok(mut p) = popup.try_borrow_mut()
            {
                p.schedule_reposition(rc);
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
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.refresh_system_preferences();
                let focus_ctx = st
                    .thread_mgr
                    .as_ref()
                    .and_then(|tm| unsafe { tm.GetFocus().ok() })
                    .and_then(|dm| unsafe { dm.GetTop().ok() });
                self.bind_context_sinks(&mut st, focus_ctx.as_ref());
                let comp_sink: ITfCompositionSink =
                    (&*self.as_interface::<ITfCompositionSink>()).clone();
                st.sync_config_with_commit(focus_ctx.as_ref(), &comp_sink);
            }
            Ok(())
        })
    }

    fn OnKillThreadFocus(&self) -> Result<()> {
        com_guard(|| {
            if let Ok(mut st) = self.state.try_borrow_mut() {
                if st.uses_direct_commit() && st.session.is_composing() {
                    let focus_ctx = st
                        .thread_mgr
                        .as_ref()
                        .and_then(|tm| unsafe { tm.GetFocus().ok() })
                        .and_then(|dm| unsafe { dm.GetTop().ok() });
                    if let Some(ref ctx) = focus_ctx {
                        let comp_sink: ITfCompositionSink =
                            (&*self.as_interface::<ITfCompositionSink>()).clone();
                        st.commit_boundary_on_context(ctx, &comp_sink, true);
                    } else {
                        st.session.clear();
                    }
                }
                st.ctrl_shift.reset();
                st.hide_candidate_ui();
                st.hide_hud();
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
