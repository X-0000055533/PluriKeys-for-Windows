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
use std::process::{Command, Stdio};
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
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
    TF_SD_READONLY, TF_TMAE_SECUREMODE, TfLayoutCode,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, ES_PASSWORD, GWL_STYLE, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetMessageExtraInfo, GetWindowLongW, HICON, IMAGE_ICON,
    LR_DEFAULTSIZE, LR_SHARED, LoadImageW, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, PostMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_LEFTBUTTON, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, WM_NULL,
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
use crate::overlay::{DockPlacement, TextEngine};
use crate::overlay::candidate::CandidatePopup;
use crate::overlay::host_style::{HostPreeditStyle, OverlayTheme, probe_host_preedit_style};
use crate::overlay::hud::HudToast;
use crate::overlay::preedit::PreeditPopup;
use crate::session_ops::{
    ActiveComposition, CaretAnchor, CaretCallback, CaretQuality, CaretQuerySession,
    ComposeEditSession, EndCompositionSession, PasswordScopeQuerySession, PendingComposition,
    PostSessionQueue, clear_async_post_actions, deliver_text_direct_win32,
    drain_post_session_queue, query_cursor_or_view_fallback_rect, query_win32_caret_rect,
    request_read_sync, request_write_async_dont_care, request_write_async_only, request_write_sync,
    resolve_target_hwnd, selection_outside_composition, terminate_composition_direct,
};
use crate::tray_badge::render_tray_badge;
use crate::ui_element::CandidateUiElement;

const CONFIG_POLL_INTERVAL: Duration = Duration::from_millis(1500);

mod token_ffi {
    use core::ffi::c_void;

    pub const TOKEN_QUERY: u32 = 0x0008;
    pub const TOKEN_ELEVATION: u32 = 20;
    pub const TOKEN_IS_APP_CONTAINER: u32 = 29;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn CloseHandle(hobject: *mut c_void) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        pub fn OpenProcessToken(
            process_handle: *mut c_void,
            desired_access: u32,
            token_handle: *mut *mut c_void,
        ) -> i32;
        pub fn GetTokenInformation(
            token_handle: *mut c_void,
            token_information_class: u32,
            token_information: *mut c_void,
            token_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }
}

fn query_process_token_u32(info_class: u32) -> Option<u32> {
    let mut token: *mut core::ffi::c_void = core::ptr::null_mut();
    let ok = unsafe {
        token_ffi::OpenProcessToken(
            token_ffi::GetCurrentProcess(),
            token_ffi::TOKEN_QUERY,
            &mut token,
        )
    };
    if ok == 0 || token.is_null() {
        return None;
    }
    let mut value: u32 = 0;
    let mut ret_len: u32 = 0;
    let queried = unsafe {
        token_ffi::GetTokenInformation(
            token,
            info_class,
            (&mut value as *mut u32).cast::<core::ffi::c_void>(),
            core::mem::size_of::<u32>() as u32,
            &mut ret_len,
        )
    };
    unsafe {
        let _ = token_ffi::CloseHandle(token);
    }
    (queried != 0).then_some(value)
}

/// Returns `true` when hosted inside a UWP / AppContainer sandbox (e.g. `SearchHost.exe`)
/// where touching `%APPDATA%` can trigger virtualized file-system stalls.
fn is_appcontainer_process() -> bool {
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        query_process_token_u32(token_ffi::TOKEN_IS_APP_CONTAINER).is_some_and(|v| v != 0)
    })
}

/// Returns `true` when hosted inside an elevated (UAC Administrator) process.
fn is_elevated_process() -> bool {
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        query_process_token_u32(token_ffi::TOKEN_ELEVATION).is_some_and(|v| v != 0)
    })
}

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
    let mut buf = vec![0u16; 512];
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
        sync_or_terminate: Option<Rc<RefCell<Option<ActiveComposition>>>>,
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
            sync_or_terminate,
        } => {
            if let Some(comp_slot) = sync_or_terminate {
                let ok = request_write_sync(&context, client_id, &session).is_ok();
                if !ok
                    && let Some(active) = comp_slot
                        .try_borrow_mut()
                        .ok()
                        .and_then(|mut s| s.take())
                {
                    terminate_composition_direct(&active);
                }
            } else if async_only {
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
    ime_open: bool,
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
    eaten_down_vks: Box<[bool; 256]>,

    session: PluriKeysSession,
    ctrl_shift: CtrlShiftTracker,
    last_ctrl_shift_test_key: Option<(u16, isize, bool)>,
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

    shared_text_engine: Option<Rc<RefCell<TextEngine>>>,
    candidate_popup: Option<Rc<RefCell<CandidatePopup>>>,
    preedit_popup: Option<Rc<RefCell<PreeditPopup>>>,
    hud_toast: Option<HudToast>,
    ui_element: ComObject<CandidateUiElement>,

    mode_btn: Option<ComObject<LangBarButton>>,
    langbar_items: Vec<ComObject<LangBarButton>>,
    menu_lang_ids: Vec<String>,
}

impl ProcessorState {
    #[inline(never)]
    fn new() -> Self {
        let prefs = detect_system_ui_languages();
        let session = if is_appcontainer_process() {
            let cfg = PluriKeysConfig::load_registry_only().unwrap_or_default();
            PluriKeysSession::new_sandboxed(cfg).with_system_preferences(prefs)
        } else {
            let cfg = PluriKeysConfig::load();
            PluriKeysSession::new(cfg).with_system_preferences(prefs)
        };
        Self {
            thread_mgr: None,
            ui_mgr: None,
            client_id: 0,
            secure_mode: false,
            ime_open: true,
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
            eaten_down_vks: Box::new([false; 256]),
            session,
            ctrl_shift: CtrlShiftTracker::new(),
            last_ctrl_shift_test_key: None,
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
            shared_text_engine: None,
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

    fn ensure_text_engine(&mut self) -> Option<Rc<RefCell<TextEngine>>> {
        if self.shared_text_engine.is_none() {
            let loc = self.session.effective_display_locale_id();
            if let Ok(engine) = TextEngine::new(loc) {
                self.shared_text_engine = Some(Rc::new(RefCell::new(engine)));
            }
        }
        self.shared_text_engine.clone()
    }

    fn update_overlay_locales(&mut self) {
        let loc = self.session.effective_display_locale_id();
        if let Some(ref engine) = self.shared_text_engine
            && let Ok(mut te) = engine.try_borrow_mut()
        {
            te.set_locale(loc);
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
                if let Ok(mut c) = self.composition.try_borrow_mut() {
                    *c = None;
                }
                if let Ok(mut p) = self.pending_comp.try_borrow_mut() {
                    *p = None;
                }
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
        } else if self.composition.try_borrow().is_ok_and(|c| c.is_some())
            || self.session.is_composing()
        {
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
        if let Ok(mut cb) = self.caret_callback.try_borrow_mut() {
            *cb = Some(Box::new(move |anchor: CaretAnchor| {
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
        if self.candidate_popup.is_none()
            && let Some(text_engine) = self.ensure_text_engine()
            && let Ok(popup) = CandidatePopup::new(text_engine)
        {
            let shared = Rc::new(RefCell::new(popup));
            CandidatePopup::register_marquee_target(&shared);
            self.candidate_popup = Some(shared);
            self.refresh_caret_callback();
            self.sync_preedit_callbacks();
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
        if self.preedit_popup.is_none()
            && let Some(text_engine) = self.ensure_text_engine()
            && let Ok(popup) = PreeditPopup::new(text_engine, self.preedit_caret_jumped.clone())
        {
            let shared = Rc::new(RefCell::new(popup));
            PreeditPopup::register_target(&shared);
            self.preedit_popup = Some(shared);
            self.refresh_caret_callback();
            self.sync_preedit_callbacks();
        }
    }

    fn ensure_hud_toast(&mut self) {
        if self.hud_toast.as_ref().is_some_and(|h| !h.is_hwnd_alive()) {
            self.hud_toast = None;
        }
        if self.hud_toast.is_none()
            && let Some(text_engine) = self.ensure_text_engine()
        {
            self.hud_toast = HudToast::new(text_engine).ok();
        }
    }

    fn hide_candidate_ui_local(&mut self) {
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

    fn hide_candidate_ui(&mut self) {
        CandidateUiElement::end(&self.ui_element, self.ui_mgr.as_ref());
        self.hide_candidate_ui_local();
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

    fn sync_candidate_ui(&mut self, context: &ITfContext, skip_caret_refresh: bool) {
        let direct_mode = self.uses_direct_commit();
        let panel = self.session.panel_presentation();
        let preedit = if direct_mode {
            self.session.marked_text().filter(|s| !s.is_empty())
        } else {
            None
        };

        if panel.is_none() && preedit.is_none() {
            self.hide_candidate_ui_local();
            return;
        }

        if !self.ui_element.should_draw_own_popup() {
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

        if !skip_caret_refresh && (direct_mode || self.caret_rect.borrow().is_none()) {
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

        if let Ok(mut slot) = self.pending_comp.try_borrow_mut() {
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

    fn boundary_commit_text(&mut self) -> Option<String> {
        let decision = self.session.handle_key(DeliveredKey::Boundary);
        let mut committed: Option<String> = None;
        for effect in decision.effects {
            if let TextEffect::Commit(text) = effect {
                match committed.as_mut() {
                    Some(buf) => buf.push_str(&text),
                    None => committed = Some(text),
                }
            }
        }
        self.session.clear();
        committed
    }

    fn prepare_end_active_composition(
        &mut self,
        context: &ITfContext,
        commit_marked: bool,
        prefer_context_hwnd: bool,
        async_only: bool,
    ) -> Option<PreparedEditRequest> {
        let final_text = if commit_marked {
            self.boundary_commit_text()
        } else {
            self.session.clear();
            Some(String::new())
        };
        if let Ok(mut p) = self.pending_comp.try_borrow_mut() {
            *p = None;
        }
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
                sync_or_terminate: None,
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
                if self.can_launch_settings() {
                    launch_settings_app();
                }
            }
            id if (CMD_LANG_BASE..CMD_EXTENDED_CHARS).contains(&id) => {
                let idx = (id - CMD_LANG_BASE) as usize;
                if let Some(lang_id) = self.menu_lang_ids.get(idx).cloned() {
                    let _ = self.session.set_language(&lang_id);
                    self.refresh_tray_icon();
                }
            }
            _ => {}
        }
    }

    fn can_launch_settings(&self) -> bool {
        !self.secure_mode && !is_appcontainer_process() && !is_elevated_process()
    }

    fn pick_tray_menu_owner_hwnd(&self) -> HWND {
        if let Some(hwnd) = self.overlay_hwnds().into_iter().next()
            && !hwnd.is_invalid()
        {
            return hwnd;
        }
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() {
            return fg;
        }
        unsafe { GetFocus() }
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
            disabled: !self.can_launch_settings(),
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

fn show_tray_popup_menu_modal(entries: Vec<MenuEntry>, owner: HWND) -> Option<u32> {
    let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
        return None;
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
                let _ = unsafe { AppendMenuW(hmenu, flags, id as usize, PCWSTR(text.as_ptr())) };
            }
        }
    }
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    if !owner.is_invalid() {
        let _ = unsafe { SetForegroundWindow(owner) };
    }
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
    if !owner.is_invalid() {
        let _ = unsafe { PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
    let _ = unsafe { DestroyMenu(hmenu) };
    (chosen.0 > 0).then_some(chosen.0 as u32)
}

struct SharedLangBarBridge {
    state: Weak<RefCell<ProcessorState>>,
    deferred_deactivate: Rc<Cell<bool>>,
}

impl LangBarCallback for SharedLangBarBridge {
    fn on_click(&self, command_id: u32, right_click: bool) {
        ffi_guard((), || {
            let Some(state) = self.state.upgrade() else {
                return;
            };
            if right_click || command_id == CMD_OPEN_MENU {
                let menu_req = state
                    .try_borrow_mut()
                    .ok()
                    .map(|mut st| (st.build_menu(), st.pick_tray_menu_owner_hwnd()));
                let Some((entries, owner)) = menu_req else {
                    return;
                };
                // Run the modal TrackPopupMenu loop strictly outside any RefCell borrow
                // so TSF re-entrant callbacks (Deactivate, OnSetFocus, etc.) never stall.
                let chosen = show_tray_popup_menu_modal(entries, owner);
                if self.deferred_deactivate.replace(false) {
                    if !deactivate_state_unlocked(&state) {
                        self.deferred_deactivate.set(true);
                    }
                    return;
                }
                if let Some(cmd) = chosen
                    && let Ok(mut st) = state.try_borrow_mut()
                {
                    st.handle_command(cmd);
                }
            } else if let Ok(mut st) = state.try_borrow_mut() {
                st.handle_command(command_id);
            }
        });
    }

    fn on_menu_select(&self, command_id: u32) {
        ffi_guard((), || {
            if let Some(state) = self.state.upgrade()
                && let Ok(mut st) = state.try_borrow_mut()
            {
                st.handle_command(command_id);
            }
        });
    }

    fn build_menu_entries(&self) -> Vec<MenuEntry> {
        ffi_guard(Vec::new(), || {
            if let Some(state) = self.state.upgrade()
                && let Ok(mut st) = state.try_borrow_mut()
            {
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
    deferred_comp_terminated: RefCell<Option<Option<ITfComposition>>>,
    deferred_deactivate: Rc<Cell<bool>>,
    deferred_focus_context: RefCell<Option<ITfContext>>,
    deferred_focus_changed: Cell<bool>,
}

impl PluriKeysProcessor {
    pub(crate) fn create_com() -> ComObject<Self> {
        add_dll_ref();
        Self {
            state: Rc::new(RefCell::new(ProcessorState::new())),
            key_busy: Cell::new(false),
            deferred_comp_terminated: RefCell::new(None),
            deferred_deactivate: Rc::new(Cell::new(false)),
            deferred_focus_context: RefCell::new(None),
            deferred_focus_changed: Cell::new(false),
        }
        .into()
    }
}

/// Drains COM handles out of `ProcessorState` under a short `RefCell` borrow and
/// executes all COM teardown (`TerminateComposition`, `EndUIElement`, `UnadviseSink`,
/// `UnadviseKeyEventSink`, `RemoveItem`) strictly *outside* any `RefCell` borrow so
/// synchronous host callbacks during deactivation can never collide.
fn deactivate_state_unlocked(state: &Rc<RefCell<ProcessorState>>) -> bool {
    let teardown = {
        let Ok(mut st) = state.try_borrow_mut() else {
            return false;
        };
        st.hide_candidate_ui_local();
        st.hide_hud();

        let ui_mgr = st.ui_mgr.take();
        let ui_elem_end_id = CandidateUiElement::stage_end(&st.ui_element);
        let watched_ctx = st.watched_context.take();
        let text_edit_cookie = std::mem::replace(&mut st.text_edit_cookie, TF_INVALID_COOKIE);
        let text_layout_cookie = std::mem::replace(&mut st.text_layout_cookie, TF_INVALID_COOKIE);
        let openclose_comp = st.openclose_compartment.take();
        let openclose_cookie =
            std::mem::replace(&mut st.openclose_sink_cookie, TF_INVALID_COOKIE);
        let thread_mgr = st.thread_mgr.take();
        let client_id = st.client_id;
        let thread_mgr_cookie = std::mem::replace(&mut st.thread_mgr_cookie, TF_INVALID_COOKIE);
        let focus_sink_cookie = std::mem::replace(&mut st.focus_sink_cookie, TF_INVALID_COOKIE);
        st.mode_btn = None;
        let langbar_items: Vec<ComObject<LangBarButton>> = std::mem::take(&mut st.langbar_items);

        let active_comp = st
            .composition
            .try_borrow_mut()
            .ok()
            .and_then(|mut c| c.take());
        if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
            *p = None;
        }
        st.candidate_popup = None;
        st.preedit_popup = None;
        st.shared_text_engine = None;
        st.cached_host_style = None;
        st.cached_pwd_scope = None;
        st.eaten_down_vks.fill(false);
        st.last_ctrl_shift_test_key = None;
        st.ctrl_shift.reset();
        st.pending_direct_advance = None;
        st.hud_toast = None;
        st.secure_mode = false;
        st.ime_open = true;
        let sandboxed = is_appcontainer_process();
        st.session.set_read_only_config(sandboxed);
        st.session.set_registry_only_config(sandboxed);
        st.session.clear();

        (
            ui_mgr,
            ui_elem_end_id,
            watched_ctx,
            text_edit_cookie,
            text_layout_cookie,
            openclose_comp,
            openclose_cookie,
            thread_mgr,
            client_id,
            thread_mgr_cookie,
            focus_sink_cookie,
            langbar_items,
            active_comp,
        )
    };

    let (
        ui_mgr,
        ui_elem_end_id,
        watched_ctx,
        text_edit_cookie,
        text_layout_cookie,
        openclose_comp,
        openclose_cookie,
        thread_mgr,
        client_id,
        thread_mgr_cookie,
        focus_sink_cookie,
        langbar_items,
        active_comp,
    ) = teardown;

    clear_async_post_actions();
    CandidateUiElement::notify_end_unlocked(ui_mgr.as_ref(), ui_elem_end_id);
    if let Some(active) = active_comp {
        terminate_composition_direct(&active);
    }
    if let Some(old_ctx) = watched_ctx
        && let Ok(source) = old_ctx.cast::<ITfSource>()
    {
        if text_edit_cookie != TF_INVALID_COOKIE {
            let _ = unsafe { source.UnadviseSink(text_edit_cookie) };
        }
        if text_layout_cookie != TF_INVALID_COOKIE {
            let _ = unsafe { source.UnadviseSink(text_layout_cookie) };
        }
    }
    if let Some(comp) = openclose_comp
        && openclose_cookie != TF_INVALID_COOKIE
        && let Ok(source) = comp.cast::<ITfSource>()
    {
        let _ = unsafe { source.UnadviseSink(openclose_cookie) };
    }
    if let Some(thread_mgr) = thread_mgr {
        if let Ok(key_mgr) = thread_mgr.cast::<ITfKeystrokeMgr>() {
            let _ = unsafe { key_mgr.UnadviseKeyEventSink(client_id) };
        }
        if let Ok(source) = thread_mgr.cast::<ITfSource>() {
            if thread_mgr_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(thread_mgr_cookie) };
            }
            if focus_sink_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(focus_sink_cookie) };
            }
        }
        if let Ok(lb_mgr) = thread_mgr.cast::<ITfLangBarItemMgr>() {
            for btn in langbar_items {
                let item: ITfLangBarItem = btn.to_interface();
                let _ = unsafe { lb_mgr.RemoveItem(&item) };
            }
        }
    }
    true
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
/// Returns `None` if the read session could not run synchronously so transient lock
/// contention is never permanently cached as a non-password field.
fn probe_password_input_scope(context: &ITfContext, client_id: u32) -> Option<bool> {
    if client_id == 0 {
        return None;
    }
    let is_pwd = Rc::new(Cell::new(false));
    let probe: ITfEditSession =
        PasswordScopeQuerySession::new(context.clone(), is_pwd.clone()).into_interface();
    request_read_sync(context, client_id, &probe)
        .ok()
        .map(|()| is_pwd.get())
}

fn launch_settings_app() {
    for root in install_root_candidates() {
        for candidate in [
            root.join("plurikeys_settings.exe"),
            root.join("x64").join("plurikeys_settings.exe"),
        ] {
            if candidate.is_file() {
                let _ = Command::new(candidate)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                return;
            }
        }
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
                (*self.as_interface::<ITfTextEditSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfTextEditSink::IID, &edit_sink) } {
                st.text_edit_cookie = cookie;
            }
            let layout_sink: ITfTextLayoutSink =
                (*self.as_interface::<ITfTextLayoutSink>()).clone();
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

        // Phase 1: initialize local state and prepare Language Bar buttons under a short
        // RefCell borrow, then release the borrow BEFORE calling TSF COM registration
        // APIs so synchronous callbacks (OnSetFocus, GetIcon, OnChange) never collide.
        let (mode_btn, lang_btn, menu_btn) = {
            let mut st = self
                .state
                .try_borrow_mut()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            st.thread_mgr = Some(thread_mgr.clone());
            st.client_id = tid;
            st.secure_mode = (dwflags & TF_TMAE_SECUREMODE) != 0;
            st.ime_open = true;
            st.last_ctrl_shift_test_key = None;
            if st.secure_mode || is_appcontainer_process() {
                st.session.set_read_only_config(true);
                st.session.set_registry_only_config(true);
            }
            st.ui_mgr = thread_mgr.cast::<ITfUIElementMgr>().ok();
            st.preedit_attr_atom = register_preedit_atom().ok();

            let bridge: Rc<dyn LangBarCallback> = Rc::new(SharedLangBarBridge {
                state: Rc::downgrade(&self.state),
                deferred_deactivate: self.deferred_deactivate.clone(),
            });
            let light_theme = system_uses_light_theme();
            let (mode_icon, mode_owned, mode_tooltip) =
                st.build_tray_icon_and_tooltip(light_theme);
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
            (mode_btn, lang_btn, menu_btn)
        };

        // Phase 2: perform all TSF COM AdviseSink / AddItem / AdviseKeyEventSink calls
        // with zero active RefCell borrows.
        let mut thread_mgr_cookie = TF_INVALID_COOKIE;
        let mut focus_sink_cookie = TF_INVALID_COOKIE;
        if let Ok(source) = thread_mgr.cast::<ITfSource>() {
            let tm_sink: ITfThreadMgrEventSink =
                (*self.as_interface::<ITfThreadMgrEventSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &tm_sink) }
            {
                thread_mgr_cookie = cookie;
            }
            let focus_sink: ITfThreadFocusSink =
                (*self.as_interface::<ITfThreadFocusSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfThreadFocusSink::IID, &focus_sink) }
            {
                focus_sink_cookie = cookie;
            }
        }

        let mut openclose_compartment: Option<ITfCompartment> = None;
        let mut openclose_sink_cookie = TF_INVALID_COOKIE;
        if let Ok(comp_mgr) = thread_mgr.cast::<ITfCompartmentMgr>() {
            if let Ok(comp) =
                unsafe { comp_mgr.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) }
            {
                let _ = unsafe { comp.SetValue(tid, &VARIANT::from(1i32)) };
                if let Ok(comp_source) = comp.cast::<ITfSource>() {
                    let comp_sink: ITfCompartmentEventSink =
                        (*self.as_interface::<ITfCompartmentEventSink>()).clone();
                    if let Ok(cookie) =
                        unsafe { comp_source.AdviseSink(&ITfCompartmentEventSink::IID, &comp_sink) }
                    {
                        openclose_sink_cookie = cookie;
                        openclose_compartment = Some(comp);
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

        let mut added_mode_btn: Option<ComObject<LangBarButton>> = None;
        let mut added_langbar_items: Vec<ComObject<LangBarButton>> = Vec::new();
        if let Ok(lb_mgr) = thread_mgr.cast::<ITfLangBarItemMgr>() {
            let mode_item: ITfLangBarItem = mode_btn.to_interface();
            if unsafe { lb_mgr.AddItem(&mode_item) }.is_ok() {
                added_mode_btn = Some(mode_btn.clone());
                added_langbar_items.push(mode_btn);
            }
            for btn in [lang_btn, menu_btn] {
                let item: ITfLangBarItem = btn.to_interface();
                if unsafe { lb_mgr.AddItem(&item) }.is_ok() {
                    added_langbar_items.push(btn);
                }
            }
        }

        let mut watched_context: Option<ITfContext> = None;
        let mut text_edit_cookie = TF_INVALID_COOKIE;
        let mut text_layout_cookie = TF_INVALID_COOKIE;
        if let Ok(focus_dm) = unsafe { thread_mgr.GetFocus() }
            && let Ok(top_ctx) = unsafe { focus_dm.GetTop() }
            && let Ok(source) = top_ctx.cast::<ITfSource>()
        {
            let edit_sink: ITfTextEditSink = (*self.as_interface::<ITfTextEditSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfTextEditSink::IID, &edit_sink) } {
                text_edit_cookie = cookie;
            }
            let layout_sink: ITfTextLayoutSink =
                (*self.as_interface::<ITfTextLayoutSink>()).clone();
            if let Ok(cookie) = unsafe { source.AdviseSink(&ITfTextLayoutSink::IID, &layout_sink) }
            {
                text_layout_cookie = cookie;
            }
            watched_context = Some(top_ctx);
        }

        // Phase 3: commit acquired cookies & handles before advising the key sink so
        // rollback via `deactivate_state_unlocked` can cleanly tear down everything.
        let mut redundant_ctx_sinks = None;
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.thread_mgr_cookie = thread_mgr_cookie;
            st.focus_sink_cookie = focus_sink_cookie;
            st.openclose_compartment = openclose_compartment;
            st.openclose_sink_cookie = openclose_sink_cookie;
            st.mode_btn = added_mode_btn;
            st.langbar_items = added_langbar_items;
            if st.watched_context.is_none() {
                st.watched_context = watched_context;
                st.text_edit_cookie = text_edit_cookie;
                st.text_layout_cookie = text_layout_cookie;
            } else {
                redundant_ctx_sinks = Some((watched_context, text_edit_cookie, text_layout_cookie));
            }
        }
        if let Some((Some(old_ctx), edit_cookie, layout_cookie)) = redundant_ctx_sinks
            && let Ok(source) = old_ctx.cast::<ITfSource>()
        {
            if edit_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(edit_cookie) };
            }
            if layout_cookie != TF_INVALID_COOKIE {
                let _ = unsafe { source.UnadviseSink(layout_cookie) };
            }
        }

        let key_mgr: ITfKeystrokeMgr = match thread_mgr.cast() {
            Ok(mgr) => mgr,
            Err(err) => {
                let _ = deactivate_state_unlocked(&self.state);
                return Err(err);
            }
        };
        let key_sink: ITfKeyEventSink = (*self.as_interface::<ITfKeyEventSink>()).clone();
        if let Err(err) = unsafe { key_mgr.AdviseKeyEventSink(tid, &key_sink, true) } {
            let _ = deactivate_state_unlocked(&self.state);
            return Err(err);
        }

        Ok(())
    }

    fn drain_deferred(&self) {
        if self.deferred_deactivate.replace(false) {
            self.deferred_focus_changed.set(false);
            if let Ok(mut slot) = self.deferred_focus_context.try_borrow_mut() {
                *slot = None;
            }
            if let Ok(mut slot) = self.deferred_comp_terminated.try_borrow_mut() {
                *slot = None;
            }
            if !deactivate_state_unlocked(&self.state) {
                self.deferred_deactivate.set(true);
            }
            return;
        }
        if self.deferred_focus_changed.replace(false) {
            let focus_ctx = self
                .deferred_focus_context
                .try_borrow_mut()
                .ok()
                .and_then(|mut slot| slot.take());
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.cached_pwd_scope = None;
                st.tsf_write_failed.set(false);
                if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                    *cr = None;
                }
                self.bind_context_sinks(&mut st, focus_ctx.as_ref());
            } else {
                if let Ok(mut slot) = self.deferred_focus_context.try_borrow_mut() {
                    *slot = focus_ctx;
                }
                self.deferred_focus_changed.set(true);
                return;
            }
        }
        let terminated = self
            .deferred_comp_terminated
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(terminated_comp) = terminated
            && let Ok(mut st) = self.state.try_borrow_mut()
        {
            let matches_current = match terminated_comp {
                Some(ref comp) => st
                    .composition
                    .try_borrow()
                    .ok()
                    .and_then(|c| c.as_ref().map(|a| a.comp == *comp))
                    .unwrap_or(false),
                None => true,
            };
            if matches_current {
                if let Ok(mut c) = st.composition.try_borrow_mut() {
                    *c = None;
                }
                if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                    *p = None;
                }
                st.session.clear();
                st.hide_candidate_ui();
            }
        }
    }

    /// Probes external configuration changes (file/registry I/O) strictly *outside*
    /// any `RefCell<ProcessorState>` borrow so slow sandbox or antivirus I/O cannot
    /// collide with re-entrant TSF callbacks.
    fn poll_config_unlocked(&self) {
        let probe_args = {
            let Ok(mut st) = self.state.try_borrow_mut() else {
                return;
            };
            if st.session.is_composing() || st.last_config_poll.elapsed() < CONFIG_POLL_INTERVAL {
                return;
            }
            st.last_config_poll = Instant::now();
            (
                st.session.is_registry_only_config(),
                st.session.last_config_mtime(),
            )
        };
        if let Some((loaded, mtime)) =
            PluriKeysSession::probe_external_config(probe_args.0, probe_args.1)
            && let Ok(mut st) = self.state.try_borrow_mut()
            && st.session.apply_external_config(loaded, mtime)
        {
            st.update_overlay_locales();
            st.refresh_tray_icon();
        }
    }

    /// Probes UIless host status, caret geometry, and host preedit style strictly
    /// *outside* any `RefCell<ProcessorState>` borrow before rendering UI.
    fn sync_candidate_ui_unlocked(&self, context: &ITfContext) {
        enum UiElementOp {
            End {
                ui_mgr: Option<ITfUIElementMgr>,
                element_id: Option<u32>,
            },
            Notify {
                ui_element: ComObject<CandidateUiElement>,
                ui_mgr: Option<ITfUIElementMgr>,
            },
        }

        let uiless_op = {
            let Ok(st) = self.state.try_borrow() else {
                return;
            };
            let direct_mode = st.uses_direct_commit();
            let panel = st.session.panel_presentation();
            let preedit = if direct_mode {
                st.session.marked_text().filter(|s| !s.is_empty())
            } else {
                None
            };
            if panel.is_none() && preedit.is_none() {
                UiElementOp::End {
                    ui_mgr: st.ui_mgr.clone(),
                    element_id: CandidateUiElement::stage_end(&st.ui_element),
                }
            } else {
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
                CandidateUiElement::stage_update(
                    &st.ui_element,
                    doc_mgr,
                    uiless_items,
                    uiless_sel,
                );
                UiElementOp::Notify {
                    ui_element: st.ui_element.clone(),
                    ui_mgr: st.ui_mgr.clone(),
                }
            }
        };

        match uiless_op {
            UiElementOp::End { ui_mgr, element_id } => {
                CandidateUiElement::notify_end_unlocked(ui_mgr.as_ref(), element_id);
                if let Ok(mut st) = self.state.try_borrow_mut() {
                    st.hide_candidate_ui_local();
                }
                return;
            }
            UiElementOp::Notify { ui_element, ui_mgr } => {
                CandidateUiElement::notify_host_unlocked(&ui_element, ui_mgr.as_ref());
            }
        }

        let probe_plan = {
            let Ok(st) = self.state.try_borrow() else {
                return;
            };
            let direct_mode = st.uses_direct_commit();
            let has_panel = st.session.panel_presentation().is_some();
            let has_preedit =
                direct_mode && st.session.marked_text().is_some_and(|s| !s.is_empty());
            let draws_own_popup = st.ui_element.should_draw_own_popup();
            if (!has_panel && !has_preedit) || !draws_own_popup {
                None
            } else {
                let current_caret = st.caret_rect.try_borrow().ok().and_then(|g| *g);
                let need_caret = direct_mode || current_caret.is_none();
                let need_host_style = has_preedit && st.cached_host_style.is_none();
                if need_caret || need_host_style {
                    Some((
                        st.client_id,
                        st.composition.clone(),
                        st.overlay_hwnds(),
                        current_caret,
                        need_caret,
                        need_host_style,
                    ))
                } else {
                    None
                }
            }
        };

        let mut probed_caret: Option<CaretAnchor> = None;
        let mut probed_style: Option<HostPreeditStyle> = None;

        if let Some((
            client_id,
            composition,
            excluded,
            current_caret,
            need_caret,
            need_host_style,
        )) = probe_plan
        {
            if need_caret {
                let probe_out = Rc::new(RefCell::new(None));
                let session: ITfEditSession =
                    CaretQuerySession::new(context.clone(), composition, probe_out.clone())
                        .into_interface();
                if request_read_sync(context, client_id, &session).is_err()
                    && let Some(rc) = query_win32_caret_rect()
                    && let Ok(mut out) = probe_out.try_borrow_mut()
                {
                    *out = Some(CaretAnchor::exact(rc));
                }
                probed_caret = probe_out.try_borrow().ok().and_then(|g| *g);
                if probed_caret.is_none()
                    && let Some(rc) = query_cursor_or_view_fallback_rect(context, &excluded)
                {
                    probed_caret = Some(CaretAnchor::fallback(rc));
                }
            }

            if need_host_style {
                let anchor = probed_caret.or(current_caret).unwrap_or(CaretAnchor::fallback(
                    RECT {
                        left: 120,
                        top: 120,
                        right: 122,
                        bottom: 144,
                    },
                ));
                let target_hwnd = resolve_target_hwnd(Some(context), false, &excluded);
                probed_style = Some(probe_host_preedit_style(
                    Some(context),
                    client_id,
                    anchor.rect,
                    anchor.quality == CaretQuality::ExactLine,
                    target_hwnd,
                ));
            }
        }

        if let Ok(mut st) = self.state.try_borrow_mut() {
            if let Some(anchor) = probed_caret
                && let Ok(mut cr) = st.caret_rect.try_borrow_mut()
            {
                *cr = Some(anchor);
            }
            if let Some(style) = probed_style {
                st.cached_host_style = Some(style);
            }
            st.sync_candidate_ui(context, true);
        }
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

        struct KeyBusyGuard<'a>(&'a PluriKeysProcessor_Impl);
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

        // Check IME open/close state, dynamic read-only/disabled/empty context, and
        // per-context cached PasswordScope strictly outside any RefCell borrow for probes.
        let need_pwd_probe = {
            let Ok(mut st) = self.state.try_borrow_mut() else {
                return Ok(BOOL::from(false));
            };
            let excluded = st.overlay_hwnds();
            if !st.ime_open || !is_context_mutable_fast(context, &excluded) {
                let mut stale_comp_to_terminate: Option<ActiveComposition> = None;
                if st.session.is_composing()
                    || st.session.panel_presentation().is_some()
                    || st.composition.try_borrow().is_ok_and(|c| c.is_some())
                {
                    st.session.clear();
                    if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                        *p = None;
                    }
                    stale_comp_to_terminate = st
                        .composition
                        .try_borrow_mut()
                        .ok()
                        .and_then(|mut c| c.take());
                    st.hide_candidate_ui();
                }
                drop(st);
                if let Some(active) = stale_comp_to_terminate {
                    terminate_composition_direct(&active);
                }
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

        if let Some(client_id) = need_pwd_probe
            && let Some(is_pwd) = probe_password_input_scope(context, client_id)
        {
            if let Ok(mut st) = self.state.try_borrow_mut() {
                st.cached_pwd_scope = Some((context.clone(), is_pwd));
            }
            if is_pwd {
                return Ok(BOOL::from(false));
            }
        }

        self.poll_config_unlocked();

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

            // 1. Ctrl+Shift tap cycling (poisoned by mouse buttons, European AltGr, or >650ms hold).
            // Deduplicate `(vk, lparam, is_key_down)` across OnTestKey* / OnKey* so hosts that
            // skip OnTestKeyDown/OnTestKeyUp still drive Ctrl+Shift cleanly without double-stepping.
            let key_sig = (raw.vk, lparam.0, is_key_down);
            let advance_ctrl_shift = if is_test_only {
                st.last_ctrl_shift_test_key = Some(key_sig);
                true
            } else if st.last_ctrl_shift_test_key == Some(key_sig) {
                st.last_ctrl_shift_test_key = None;
                false
            } else {
                st.last_ctrl_shift_test_key = None;
                true
            };

            if !st.session.config().ctrl_shift_enabled || raw.any_mouse_down {
                st.ctrl_shift.reset();
            } else if raw.is_altgr() {
                st.ctrl_shift.on_other_key_down();
                if !is_key_down {
                    return Ok(BOOL::from(false));
                }
            } else if is_key_down {
                if raw.is_ctrl_vk() {
                    if advance_ctrl_shift {
                        st.ctrl_shift.on_ctrl_down();
                    }
                    return Ok(BOOL::from(false));
                }
                if raw.is_shift_vk() {
                    if advance_ctrl_shift {
                        st.ctrl_shift.on_shift_down();
                    }
                    return Ok(BOOL::from(false));
                }
                if advance_ctrl_shift {
                    st.ctrl_shift.on_other_key_down();
                }
            } else {
                if advance_ctrl_shift && (raw.is_ctrl_vk() || raw.is_shift_vk()) {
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
                // Non-text chord (e.g. Ctrl+S, Ctrl+C, Ctrl+Z): if a composition or
                // candidate panel is active, flush it asynchronously (cancel on Ctrl+Z,
                // commit otherwise) and let the host handle the chord natively.
                if !raw.is_modifier_vk()
                    && (st.session.is_composing() || st.session.panel_presentation().is_some())
                {
                    let is_ctrl_z = raw.ctrl && !raw.alt && !raw.win && raw.vk == b'Z' as u16;
                    pending_edit =
                        st.prepare_end_active_composition(context, !is_ctrl_z, false, true);
                    drop(st);
                    if let Some(req) = pending_edit {
                        execute_prepared_edit(req);
                    }
                }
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
                    (*self.as_interface::<ITfCompositionSink>()).clone();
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
        self.sync_candidate_ui_unlocked(context);

        Ok(BOOL::from(consumed_result))
    }
}

impl ITfTextInputProcessor_Impl for PluriKeysProcessor_Impl {
    fn Activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        com_guard(|| self.activate_inner(ptim, tid, 0))
    }

    fn Deactivate(&self) -> Result<()> {
        com_guard(|| {
            if !deactivate_state_unlocked(&self.state) {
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
                let focus_ctx = pdimfocus.as_ref().and_then(|d| unsafe { d.GetTop().ok() });
                if let Ok(mut slot) = self.deferred_focus_context.try_borrow_mut() {
                    *slot = focus_ctx;
                }
                self.deferred_focus_changed.set(true);
                return Ok(());
            }
            self.deferred_focus_changed.set(false);
            if let Ok(mut slot) = self.deferred_focus_context.try_borrow_mut() {
                *slot = None;
            }
            let pending_edit = if let Ok(mut st) = self.state.try_borrow_mut() {
                st.ctrl_shift.reset();
                st.last_ctrl_shift_test_key = None;
                st.eaten_down_vks.fill(false);
                st.cached_pwd_scope = None;
                if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                    *cr = None;
                }

                // Never request a write EditSession on `pdimprevfocus` during focus
                // transition: hosts such as Acrobat may already be tearing down the
                // outgoing text store. Clear local state cleanly and let the host's
                // native OnCompositionTerminated handle outgoing compositions.
                if pdimfocus.as_ref() != pdimprevfocus.as_ref() {
                    clear_async_post_actions();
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
                    (*self.as_interface::<ITfCompositionSink>()).clone();
                st.prepare_sync_config_with_commit(focus_ctx.as_ref(), &comp_sink)
            } else {
                None
            };
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            self.drain_deferred();
            Ok(())
        })
    }

    fn OnPushContext(&self, pic: Ref<ITfContext>) -> Result<()> {
        com_guard(|| {
            if self.key_busy.get() {
                if let Ok(mut slot) = self.deferred_focus_context.try_borrow_mut() {
                    *slot = pic.as_ref().cloned();
                }
                self.deferred_focus_changed.set(true);
                return Ok(());
            }
            self.deferred_focus_changed.set(false);
            if let Ok(mut slot) = self.deferred_focus_context.try_borrow_mut() {
                *slot = None;
            }
            if let Ok(mut st) = self.state.try_borrow_mut() {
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
                st.last_ctrl_shift_test_key = None;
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
                if let Ok(mut slot) = self.deferred_comp_terminated.try_borrow_mut() {
                    *slot = Some(pcomposition.as_ref().cloned());
                }
                return Ok(());
            }
            if let Ok(mut st) = self.state.try_borrow_mut() {
                let matches_current = match pcomposition.as_ref() {
                    Some(comp) => st
                        .composition
                        .try_borrow()
                        .ok()
                        .and_then(|c| c.as_ref().map(|a| a.comp == *comp))
                        .unwrap_or(false),
                    None => true,
                };
                if !matches_current {
                    return Ok(());
                }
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
            } else if let Ok(mut slot) = self.deferred_comp_terminated.try_borrow_mut() {
                *slot = Some(pcomposition.as_ref().cloned());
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
            self.drain_deferred();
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
            let probe_ctx = {
                let Ok(st) = self.state.try_borrow() else {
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
                (st.client_id, st.composition.clone())
            };

            // Probe outside any RefCell<ProcessorState> borrow into a temporary slot so
            // TSF re-entrancy never stalls and hosts like Firefox that temporarily return
            // clipped/empty GetTextExt during wrap/scroll never wipe a valid ExactLine anchor.
            let (client_id, composition) = probe_ctx;
            let probe_out = Rc::new(RefCell::new(None));
            let session: ITfEditSession =
                CaretQuerySession::new(ctx.clone(), composition, probe_out.clone())
                    .into_interface();
            if request_read_sync(ctx, client_id, &session).is_err()
                && let Some(rc) = query_win32_caret_rect()
                && let Ok(mut out) = probe_out.try_borrow_mut()
            {
                *out = Some(CaretAnchor::exact(rc));
            }
            let fresh_anchor = probe_out.try_borrow().ok().and_then(|g| *g);
            if let Some(anchor) = fresh_anchor
                && let Ok(st) = self.state.try_borrow()
            {
                if let Ok(mut cr) = st.caret_rect.try_borrow_mut() {
                    *cr = Some(anchor);
                }
                let preedit_visible = st
                    .preedit_popup
                    .as_ref()
                    .and_then(|p| p.try_borrow().ok())
                    .is_some_and(|p| p.is_visible());
                let cand_visible = st
                    .candidate_popup
                    .as_ref()
                    .and_then(|p| p.try_borrow().ok())
                    .is_some_and(|p| p.is_visible());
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
            self.drain_deferred();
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
                st.ctrl_shift.reset();
                st.last_ctrl_shift_test_key = None;
                st.eaten_down_vks.fill(false);
                st.refresh_system_preferences();
                let focus_ctx = st
                    .thread_mgr
                    .as_ref()
                    .and_then(|tm| unsafe { tm.GetFocus().ok() })
                    .and_then(|dm| unsafe { dm.GetTop().ok() });
                self.bind_context_sinks(&mut st, focus_ctx.as_ref());
                let comp_sink: ITfCompositionSink =
                    (*self.as_interface::<ITfCompositionSink>()).clone();
                st.prepare_sync_config_with_commit(focus_ctx.as_ref(), &comp_sink)
            } else {
                None
            };
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            self.drain_deferred();
            Ok(())
        })
    }

    fn OnKillThreadFocus(&self) -> Result<()> {
        com_guard(|| {
            let (pending_edit, orphan_comp) = if let Ok(mut st) = self.state.try_borrow_mut() {
                let mut orphan: Option<ActiveComposition> = None;
                let req = if st.uses_direct_commit() && st.session.is_composing() {
                    let focus_ctx = st
                        .thread_mgr
                        .as_ref()
                        .and_then(|tm| unsafe { tm.GetFocus().ok() })
                        .and_then(|dm| unsafe { dm.GetTop().ok() });
                    if let Some(ref ctx) = focus_ctx {
                        let comp_sink: ITfCompositionSink =
                            (*self.as_interface::<ITfCompositionSink>()).clone();
                        st.prepare_commit_boundary_on_context(ctx, &comp_sink, true)
                    } else {
                        st.session.clear();
                        None
                    }
                } else if st.session.is_composing()
                    || st.composition.try_borrow().is_ok_and(|c| c.is_some())
                {
                    let active_ctx = st
                        .composition
                        .try_borrow()
                        .ok()
                        .and_then(|c| c.as_ref().map(|a| a.context.clone()));
                    if let Some(ctx) = active_ctx {
                        let final_text = st.boundary_commit_text();
                        if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                            *p = None;
                        }
                        let edit_session: ITfEditSession = EndCompositionSession::new(
                            ctx.clone(),
                            st.composition.clone(),
                            final_text,
                            st.active_commit_langid(),
                            st.in_own_edit_session.clone(),
                        )
                        .into_interface();
                        Some(PreparedEditRequest::EndComposition {
                            context: ctx,
                            client_id: st.client_id,
                            session: edit_session,
                            async_only: false,
                            sync_or_terminate: Some(st.composition.clone()),
                        })
                    } else {
                        st.session.clear();
                        if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                            *p = None;
                        }
                        orphan = st
                            .composition
                            .try_borrow_mut()
                            .ok()
                            .and_then(|mut c| c.take());
                        None
                    }
                } else {
                    None
                };
                st.ctrl_shift.reset();
                st.last_ctrl_shift_test_key = None;
                st.eaten_down_vks.fill(false);
                st.cached_pwd_scope = None;
                st.hide_candidate_ui();
                st.hide_hud();
                (req, orphan)
            } else {
                (None, None)
            };
            if let Some(req) = pending_edit {
                execute_prepared_edit(req);
            }
            if let Some(active) = orphan_comp {
                terminate_composition_direct(&active);
            }
            self.drain_deferred();
            Ok(())
        })
    }
}

impl ITfCompartmentEventSink_Impl for PluriKeysProcessor_Impl {
    fn OnChange(&self, rguid: *const GUID) -> Result<()> {
        com_guard(|| {
            if rguid.is_null() || unsafe { *rguid } != GUID_COMPARTMENT_KEYBOARD_OPENCLOSE {
                return Ok(());
            }
            let comp = self
                .state
                .try_borrow()
                .ok()
                .and_then(|st| st.openclose_compartment.clone());
            let Some(comp) = comp else {
                return Ok(());
            };
            let is_open = unsafe { comp.GetValue().ok() }
                .and_then(|var| i32::try_from(&var).ok())
                .is_none_or(|v| v != 0);

            let active_comp = if let Ok(mut st) = self.state.try_borrow_mut() {
                st.ime_open = is_open;
                if !is_open {
                    st.ctrl_shift.reset();
                    st.last_ctrl_shift_test_key = None;
                    st.eaten_down_vks.fill(false);
                    st.session.clear();
                    if let Ok(mut p) = st.pending_comp.try_borrow_mut() {
                        *p = None;
                    }
                    st.hide_candidate_ui();
                    st.hide_hud();
                    st.composition
                        .try_borrow_mut()
                        .ok()
                        .and_then(|mut c| c.take())
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(active) = active_comp {
                terminate_composition_direct(&active);
            }
            Ok(())
        })
    }
}
