// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod d2d;
mod pages;
mod state;
mod theme;

use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

static CTX_FREED_IN_DESTROY: AtomicBool = AtomicBool::new(false);

use anyhow::Result;
use plurikeys_core::{
    EXTENDED_CHARACTERS_ID, ExtendedCharactersCatalog, LocalizationCatalog, ProfileCatalog,
};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT},
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::{GWLP_USERDATA, GetWindowLongPtrW, SetWindowLongPtrW},
    },
};
use windows_core::w;

use crate::d2d::D2dCanvas;
use crate::state::{
    AppState, PopupKind, ScrollbarDrag, ScrollbarGeometry, ScrollbarTarget, SettingsPage, UiAction,
    cached_extended_guide,
};
use crate::theme::{SettingsPalette, window_dimensions_for_locale};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawPoint {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawMonitorInfo {
    cb_size: u32,
    rc_monitor: RawRect,
    rc_work: RawRect,
    dw_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawMinMaxInfo {
    pt_reserved: RawPoint,
    pt_max_size: RawPoint,
    pt_max_position: RawPoint,
    pt_min_track_size: RawPoint,
    pt_max_track_size: RawPoint,
}

#[repr(C)]
struct RawMsg {
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: RawPoint,
}

#[repr(C)]
struct RawTrackMouseEvent {
    cb_size: u32,
    dw_flags: u32,
    hwnd_track: *mut c_void,
    dw_hover_time: u32,
}

#[repr(C)]
struct RawCreateStructW {
    lp_create_params: *mut c_void,
    h_instance: *mut c_void,
    h_menu: *mut c_void,
    hwnd_parent: *mut c_void,
    cy: i32,
    cx: i32,
    y: i32,
    x: i32,
    style: i32,
    lpsz_name: *const u16,
    lpsz_class: *const u16,
    dw_ex_style: u32,
}

#[repr(C)]
struct RawWndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

// Raw Win32 ABI bindings for deterministic compilation across windows crate versions
windows::core::link!("kernel32.dll" "system" fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void);
windows::core::link!("dwmapi.dll" "system" fn DwmSetWindowAttribute(hwnd: *mut c_void, dw_attribute: u32, pv_attribute: *const c_void, cb_attribute: u32) -> i32);
windows::core::link!("gdi32.dll" "system" fn GetStockObject(i: i32) -> *mut c_void);

windows::core::link!("user32.dll" "system" fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32);
windows::core::link!("user32.dll" "system" fn IsIconic(hwnd: *mut c_void) -> i32);
windows::core::link!("user32.dll" "system" fn SetForegroundWindow(hwnd: *mut c_void) -> i32);
windows::core::link!("user32.dll" "system" fn RegisterClassExW(lpwcx: *const RawWndClassExW) -> u16);
windows::core::link!("user32.dll" "system" fn CreateWindowExW(
    dw_ex_style: u32,
    lp_class_name: *const u16,
    lp_window_name: *const u16,
    dw_style: u32,
    x: i32,
    y: i32,
    n_width: i32,
    n_height: i32,
    h_wnd_parent: *mut c_void,
    h_menu: *mut c_void,
    h_instance: *mut c_void,
    lp_param: *const c_void
) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn SetWindowTextW(hwnd: *mut c_void, lp_string: *const u16) -> i32);
windows::core::link!("user32.dll" "system" fn GetClientRect(hwnd: *mut c_void, lp_rect: *mut RawRect) -> i32);
windows::core::link!("user32.dll" "system" fn GetWindowRect(hwnd: *mut c_void, lp_rect: *mut RawRect) -> i32);
windows::core::link!("user32.dll" "system" fn MonitorFromWindow(hwnd: *mut c_void, dw_flags: u32) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn GetMonitorInfoW(h_monitor: *mut c_void, lpmi: *mut RawMonitorInfo) -> i32);
windows::core::link!("user32.dll" "system" fn AdjustWindowRectExForDpi(lp_rect: *mut RawRect, dw_style: u32, b_menu: i32, dw_ex_style: u32, dpi: u32) -> i32);
windows::core::link!("user32.dll" "system" fn ClientToScreen(hwnd: *mut c_void, lp_point: *mut RawPoint) -> i32);
windows::core::link!("user32.dll" "system" fn ScreenToClient(hwnd: *mut c_void, lp_point: *mut RawPoint) -> i32);
windows::core::link!("user32.dll" "system" fn GetDpiForSystem() -> u32);
windows::core::link!("user32.dll" "system" fn GetDpiForWindow(hwnd: *mut c_void) -> u32);
windows::core::link!("user32.dll" "system" fn GetSystemMetrics(n_index: i32) -> i32);
windows::core::link!("user32.dll" "system" fn SetWindowPos(hwnd: *mut c_void, h_wnd_insert_after: *mut c_void, x: i32, y: i32, cx: i32, cy: i32, u_flags: u32) -> i32);
windows::core::link!("user32.dll" "system" fn InvalidateRect(hwnd: *mut c_void, lp_rect: *const RawRect, b_erase: i32) -> i32);
windows::core::link!("user32.dll" "system" fn LoadIconW(h_instance: *mut c_void, lp_icon_name: *const u16) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn LoadCursorW(h_instance: *mut c_void, lp_cursor_name: *const u16) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn SetCursor(h_cursor: *mut c_void) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn SetCapture(hwnd: *mut c_void) -> *mut c_void);
windows::core::link!("user32.dll" "system" fn ReleaseCapture() -> i32);
windows::core::link!("user32.dll" "system" fn TrackMouseEvent(lp_event_track: *mut RawTrackMouseEvent) -> i32);
windows::core::link!("user32.dll" "system" fn GetKeyState(n_virt_key: i32) -> i16);
windows::core::link!("user32.dll" "system" fn SetTimer(hwnd: *mut c_void, n_id_event: usize, u_elapse: u32, lp_timer_func: *const c_void) -> usize);
windows::core::link!("user32.dll" "system" fn KillTimer(hwnd: *mut c_void, u_id_event: usize) -> i32);
windows::core::link!("user32.dll" "system" fn CreatePopupMenu() -> *mut c_void);
windows::core::link!("user32.dll" "system" fn AppendMenuW(h_menu: *mut c_void, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> i32);
windows::core::link!("user32.dll" "system" fn TrackPopupMenu(h_menu: *mut c_void, u_flags: u32, x: i32, y: i32, n_reserved: i32, h_wnd: *mut c_void, prc_rect: *const RawRect) -> i32);
windows::core::link!("user32.dll" "system" fn DestroyMenu(h_menu: *mut c_void) -> i32);
windows::core::link!("user32.dll" "system" fn GetMessageW(lp_msg: *mut RawMsg, h_wnd: *mut c_void, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32);
windows::core::link!("user32.dll" "system" fn TranslateMessage(lp_msg: *const RawMsg) -> i32);
windows::core::link!("user32.dll" "system" fn DispatchMessageW(lp_msg: *const RawMsg) -> isize);
windows::core::link!("user32.dll" "system" fn PostQuitMessage(n_exit_code: i32));
windows::core::link!("user32.dll" "system" fn DefWindowProcW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize);

const CS_VREDRAW: u32 = 0x0001;
const CS_HREDRAW: u32 = 0x0002;
const CS_DBLCLKS: u32 = 0x0008;
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;

const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;
const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;
const MONITOR_DEFAULTTONEAREST: u32 = 2;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const NULL_BRUSH: i32 = 5;

const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_SETFOCUS: u32 = 0x0007;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_SETCURSOR: u32 = 0x0020;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DPICHANGED: u32 = 0x02E0;

const HTCLIENT: usize = 1;
const TME_LEAVE: u32 = 0x0002;

const MF_STRING: u32 = 0x0000;
const MF_GRAYED: u32 = 0x0001;
const MF_CHECKED: u32 = 0x0008;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_LEFTALIGN: u32 = 0x0000;
const TPM_TOPALIGN: u32 = 0x0000;
const TPM_RETURNCMD: u32 = 0x0100;

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_CAPTION_COLOR: u32 = 35;
const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
const DWMWCP_ROUND: u32 = 2;
const DWMSBT_MAINWINDOW: u32 = 2;
/// COLORREF (0x00BBGGRR) matching the #F3F3F3 sidebar/window frame.
const CAPTION_LIGHT_F3: u32 = 0x00F3_F3F3;

const IDC_ARROW_ID: usize = 32512;
const IDC_IBEAM_ID: usize = 32513;
const IDC_HAND_ID: usize = 32649;
const IDC_SIZENS_ID: usize = 32645;
const IDI_MAINICON_ID: usize = 101;

const ID_CONFIG_SYNC_TIMER: usize = 1;
const CONFIG_SYNC_INTERVAL_MS: u32 = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CursorKind {
    Arrow,
    Hand,
    IBeam,
    SizeNS,
}

struct WindowContext {
    state: AppState,
    palette: SettingsPalette,
    canvas: Option<D2dCanvas>,
    dpi: f32,
    tracking_mouse: bool,
    cursor_kind: CursorKind,
    last_title: String,
    last_win_ui_locale: &'static str,
    pending_high_surrogate: Option<u16>,
    cursor_arrow: *mut c_void,
    cursor_hand: *mut c_void,
    cursor_ibeam: *mut c_void,
    cursor_sizens: *mut c_void,
}

impl WindowContext {
    fn new(dpi: f32) -> Self {
        let state = AppState::new();
        let palette = SettingsPalette::current();
        let last_title = state.window_title();
        let last_win_ui_locale = state.windows_ui_locale();
        let (cursor_arrow, cursor_hand, cursor_ibeam, cursor_sizens) = unsafe {
            (
                LoadCursorW(null_mut(), IDC_ARROW_ID as *const u16),
                LoadCursorW(null_mut(), IDC_HAND_ID as *const u16),
                LoadCursorW(null_mut(), IDC_IBEAM_ID as *const u16),
                LoadCursorW(null_mut(), IDC_SIZENS_ID as *const u16),
            )
        };
        Self {
            state,
            palette,
            canvas: None,
            dpi: dpi.max(96.0),
            tracking_mouse: false,
            cursor_kind: CursorKind::Arrow,
            last_title,
            last_win_ui_locale,
            pending_high_surrogate: None,
            cursor_arrow,
            cursor_hand,
            cursor_ibeam,
            cursor_sizens,
        }
    }

    fn apply_cursor(&self) {
        let hcur = match self.cursor_kind {
            CursorKind::Arrow => self.cursor_arrow,
            CursorKind::Hand => self.cursor_hand,
            CursorKind::IBeam => self.cursor_ibeam,
            CursorKind::SizeNS => self.cursor_sizens,
        };
        if !hcur.is_null() {
            unsafe {
                SetCursor(hcur);
            }
        }
    }

    fn sync_window_title(&mut self, raw_hwnd: *mut c_void) {
        let next_title = self.state.window_title();
        if next_title != self.last_title {
            let wide = to_wide(&next_title);
            unsafe {
                SetWindowTextW(raw_hwnd, wide.as_ptr());
            }
            self.last_title = next_title;
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn escape_menu_label(s: &str) -> String {
    s.replace('&', "&&")
}

fn sync_dwm_attributes(raw_hwnd: *mut c_void) {
    let use_dark: i32 = 0;
    let corner_pref: u32 = DWMWCP_ROUND;
    let caption_color: u32 = CAPTION_LIGHT_F3;
    let backdrop_type: u32 = DWMSBT_MAINWINDOW;
    unsafe {
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const use_dark).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner_pref).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption_color).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            raw_hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const backdrop_type).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn outer_size_for_client_dips(client_w_dip: i32, client_h_dip: i32, dpi: u32) -> (i32, i32) {
    let scale = (dpi.max(96) as f32) / 96.0;
    let mut rc = RawRect {
        left: 0,
        top: 0,
        right: (client_w_dip as f32 * scale).round() as i32,
        bottom: (client_h_dip as f32 * scale).round() as i32,
    };
    let ok =
        unsafe { AdjustWindowRectExForDpi(&mut rc, WS_OVERLAPPEDWINDOW, 0, 0, dpi.max(96)) };
    if ok != 0 {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        ((rc.right - rc.left) + 16, (rc.bottom - rc.top) + 39)
    }
}

/// Resizes the window to match the active Display Language's optimal dimensions & aspect ratio,
/// clamped to 90% width × 88% height of the current monitor's work area (`rcWork`).
fn resize_for_display_locale(raw_hwnd: *mut c_void, ctx: &mut WindowContext) {
    let win_loc = ctx.state.windows_ui_locale();
    ctx.last_win_ui_locale = win_loc;
    let dpi = unsafe { GetDpiForWindow(raw_hwnd) }.max(96);
    let (def_w, def_h, _, _) = window_dimensions_for_locale(win_loc);
    let (mut target_w, mut target_h) = outer_size_for_client_dips(def_w, def_h, dpi);

    let mut wr = RawRect::default();
    if unsafe { GetWindowRect(raw_hwnd, &mut wr) } == 0 {
        return;
    }

    let mut work = RawRect {
        left: 0,
        top: 0,
        right: unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800),
        bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600),
    };
    let hmon = unsafe { MonitorFromWindow(raw_hwnd, MONITOR_DEFAULTTONEAREST) };
    if !hmon.is_null() {
        let mut mi = RawMonitorInfo {
            cb_size: std::mem::size_of::<RawMonitorInfo>() as u32,
            rc_monitor: RawRect::default(),
            rc_work: RawRect::default(),
            dw_flags: 0,
        };
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            work = mi.rc_work;
        }
    }

    let work_w = (work.right - work.left).max(400);
    let work_h = (work.bottom - work.top).max(320);
    let max_w = ((work_w as f32) * 0.90).round() as i32;
    let max_h = ((work_h as f32) * 0.88).round() as i32;
    target_w = target_w.min(max_w);
    target_h = target_h.min(max_h);

    let mut nx = wr.left;
    let mut ny = wr.top;
    if nx + target_w > work.right {
        nx = (work.right - target_w).max(work.left);
    }
    if ny + target_h > work.bottom {
        ny = (work.bottom - target_h).max(work.top);
    }
    nx = nx.max(work.left);
    ny = ny.max(work.top);

    unsafe {
        SetWindowPos(
            raw_hwnd,
            null_mut(),
            nx,
            ny,
            target_w,
            target_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(raw_hwnd, null(), 0);
    }
}

fn paint_client_area(raw_hwnd: *mut c_void, ctx: &mut WindowContext) {
    let hwnd = HWND(raw_hwnd);
    if ctx.canvas.is_none() {
        if let Ok(c) = D2dCanvas::new(hwnd, ctx.dpi) {
            ctx.canvas = Some(c);
        } else {
            return;
        }
    }

    let mut rc = RawRect::default();
    if unsafe { GetClientRect(raw_hwnd, &mut rc) } == 0 {
        return;
    }
    let px_w = (rc.right - rc.left).max(1) as u32;
    let px_h = (rc.bottom - rc.top).max(1) as u32;
    if px_w < 8 || px_h < 8 {
        return;
    }

    let dip_w = (px_w as f32) * 96.0 / ctx.dpi;
    let dip_h = (px_h as f32) * 96.0 / ctx.dpi;
    let pal = ctx.palette;

    let mut reset_canvas = false;
    if let Some(ref mut canvas) = ctx.canvas {
        if canvas.begin_frame(px_w, px_h, ctx.dpi, pal.window_bg).is_ok() {
            let _ = pages::paint_window(canvas, &mut ctx.state, &pal, dip_w, dip_h);
            if canvas.end_frame().is_err() {
                reset_canvas = true;
            }
        } else {
            reset_canvas = true;
        }
    }
    if reset_canvas {
        // Recreate swapchain/device on next WM_PAINT if DXGI device was reset
        ctx.canvas = None;
    }
}

fn open_native_popup(
    raw_hwnd: *mut c_void,
    ctx: &mut WindowContext,
    kind: PopupKind,
    dip_x: i32,
    dip_y: i32,
) {
    let hmenu = unsafe { CreatePopupMenu() };
    if hmenu.is_null() {
        return;
    }

    let loc = ctx.state.locale_id();
    let loc_cat = LocalizationCatalog::global();
    let profiles = &ProfileCatalog::global().profiles;

    let display_items = if kind == PopupKind::DisplayLanguage {
        ctx.state.display_language_menu_items()
    } else {
        Vec::new()
    };

    unsafe {
        match kind {
            PopupKind::GuideProfile => {
                for (idx, p) in profiles.iter().enumerate() {
                    let label = escape_menu_label(&loc_cat.profile_display_name(&p.id, loc));
                    let wide = to_wide(&label);
                    let mut flags = MF_STRING;
                    if ctx.state.guide_selection_tag == idx {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(hmenu, flags, idx + 1, wide.as_ptr());
                }
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
                let ext_label =
                    escape_menu_label(&ExtendedCharactersCatalog::global().display_name(loc));
                let wide = to_wide(&ext_label);
                let mut flags = MF_STRING;
                if ctx.state.guide_selection_tag >= profiles.len() {
                    flags |= MF_CHECKED;
                }
                AppendMenuW(hmenu, flags, profiles.len() + 1, wide.as_ptr());
            }
            PopupKind::GreekGuideProfile => {
                for (idx, p) in profiles.iter().enumerate() {
                    let label = escape_menu_label(&loc_cat.profile_display_name(&p.id, loc));
                    let wide = to_wide(&label);
                    let mut flags = MF_STRING;
                    if ctx.state.guide_greek_profile_tag == idx {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(hmenu, flags, idx + 1, wide.as_ptr());
                }
            }
            PopupKind::ExtendedChapter => {
                let doc = cached_extended_guide();
                for (idx, chap) in doc.chapters.iter().enumerate() {
                    if idx == 7 {
                        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
                    }
                    let label = escape_menu_label(&pages::extended_chapter_label(&chap.id, loc));
                    let wide = to_wide(&label);
                    let mut flags = MF_STRING;
                    if ctx.state.extended_guide_chapter_index == idx {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(hmenu, flags, idx + 1, wide.as_ptr());
                }
            }
            PopupKind::ExtendedPage => {
                let doc = cached_extended_guide();
                let page_cnt = ctx.state.extended_chapter_page_count();
                let total_rows = doc
                    .chapters
                    .get(ctx.state.extended_guide_chapter_index)
                    .map_or(0, |c| c.rows.len());
                for p in 0..page_cnt {
                    let p_start = p * 40 + 1;
                    let p_end = ((p + 1) * 40).min(total_rows);
                    let label = format!("{p_start}–{p_end}");
                    let wide = to_wide(&label);
                    let mut flags = MF_STRING;
                    if ctx.state.extended_guide_page_index == p {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(hmenu, flags, p + 1, wide.as_ptr());
                }
            }
            PopupKind::DisplayLanguage => {
                let cur_id = ctx.state.current_display_language_selection_id();
                for (idx, (id, label, sep_before)) in display_items.iter().enumerate() {
                    if idx == 1 || *sep_before {
                        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
                    }
                    let escaped = escape_menu_label(label);
                    let wide = to_wide(&escaped);
                    let mut flags = MF_STRING;
                    if *id == cur_id {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(hmenu, flags, idx + 1, wide.as_ptr());
                }
            }
            PopupKind::EnabledLanguageContext(idx) => {
                let choices = ctx.state.config.ordered_cycle_choices();
                let count = choices.len();
                let active_id = if ctx.state.is_extended_active() {
                    EXTENDED_CHARACTERS_ID
                } else {
                    ctx.state.config.active_language.as_str()
                };
                let is_active = choices.get(idx).is_some_and(|c| c.id() == active_id);

                let set_act =
                    escape_menu_label(ctx.state.ui_text("settings.languages.action.setActive", "Set active"));
                let move_up =
                    escape_menu_label(ctx.state.ui_text("settings.languages.action.moveUp", "Move up"));
                let move_dn = escape_menu_label(
                    ctx.state.ui_text("settings.languages.action.moveDown", "Move down"),
                );
                let move_top = escape_menu_label(
                    ctx.state.ui_text("settings.languages.action.moveTop", "Move to top"),
                );
                let move_bot = escape_menu_label(
                    ctx.state.ui_text("settings.languages.action.moveBottom", "Move to bottom"),
                );
                let remove_lbl =
                    escape_menu_label(ctx.state.ui_text("settings.languages.remove", "Remove"));

                let f_act = if is_active { MF_STRING | MF_GRAYED } else { MF_STRING };
                let f_up = if idx == 0 { MF_STRING | MF_GRAYED } else { MF_STRING };
                let f_dn = if idx + 1 >= count { MF_STRING | MF_GRAYED } else { MF_STRING };
                let f_rm = if count <= 1 { MF_STRING | MF_GRAYED } else { MF_STRING };

                AppendMenuW(hmenu, f_act, 1, to_wide(&set_act).as_ptr());
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
                AppendMenuW(hmenu, f_up, 2, to_wide(&move_up).as_ptr());
                AppendMenuW(hmenu, f_dn, 3, to_wide(&move_dn).as_ptr());
                AppendMenuW(hmenu, f_up, 4, to_wide(&move_top).as_ptr());
                AppendMenuW(hmenu, f_dn, 5, to_wide(&move_bot).as_ptr());
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
                AppendMenuW(hmenu, f_rm, 6, to_wide(&remove_lbl).as_ptr());
            }
        }
    }

    let mut pt = RawPoint {
        x: ((dip_x as f32) * ctx.dpi / 96.0).round() as i32,
        y: ((dip_y as f32) * ctx.dpi / 96.0).round() as i32,
    };
    let cmd = unsafe {
        ClientToScreen(raw_hwnd, &mut pt);
        let chosen = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            raw_hwnd,
            null(),
        );
        DestroyMenu(hmenu);
        chosen
    };

    ctx.state.hover_index = None;
    if cmd > 0 {
        let sel = (cmd as usize) - 1;
        match kind {
            PopupKind::GuideProfile => {
                if sel != ctx.state.guide_selection_tag {
                    ctx.state.guide_selection_tag = sel;
                    ctx.state.guide_shows_history = false;
                    ctx.state.primary_scroll = 0.0;
                    ctx.state.primary_scroll_x = 0.0;
                }
            }
            PopupKind::GreekGuideProfile => {
                if sel < profiles.len() && sel != ctx.state.guide_greek_profile_tag {
                    ctx.state.guide_greek_profile_tag = sel;
                    ctx.state.guide_greek_style_override = None;
                    ctx.state.primary_scroll = 0.0;
                    ctx.state.primary_scroll_x = 0.0;
                }
            }
            PopupKind::ExtendedChapter => {
                let doc = cached_extended_guide();
                if sel < doc.chapters.len() && sel != ctx.state.extended_guide_chapter_index {
                    ctx.state.extended_guide_chapter_index = sel;
                    ctx.state.extended_guide_page_index = 0;
                    ctx.state.primary_scroll = 0.0;
                    ctx.state.primary_scroll_x = 0.0;
                }
            }
            PopupKind::ExtendedPage => {
                let page_cnt = ctx.state.extended_chapter_page_count();
                if sel < page_cnt && sel != ctx.state.extended_guide_page_index {
                    ctx.state.extended_guide_page_index = sel;
                    ctx.state.primary_scroll = 0.0;
                    ctx.state.primary_scroll_x = 0.0;
                }
            }
            PopupKind::DisplayLanguage => {
                if let Some((id, _, _)) = display_items.get(sel) {
                    ctx.state.config.set_display_language_selection(id);
                    ctx.state.save_config();
                    ctx.sync_window_title(raw_hwnd);
                    if ctx.state.windows_ui_locale() != ctx.last_win_ui_locale {
                        resize_for_display_locale(raw_hwnd, ctx);
                    }
                }
            }
            PopupKind::EnabledLanguageContext(idx) => {
                let choices = ctx.state.config.ordered_cycle_choices();
                match cmd {
                    1 => {
                        if let Some(choice) = choices.get(idx).cloned() {
                            ctx.state.dispatch(UiAction::ActivateChoice(choice));
                        }
                    }
                    2 => {
                        ctx.state.dispatch(UiAction::MoveChoiceUp(idx));
                    }
                    3 => {
                        ctx.state.dispatch(UiAction::MoveChoiceDown(idx));
                    }
                    4 => {
                        ctx.state.dispatch(UiAction::MoveChoiceTop(idx));
                    }
                    5 => {
                        ctx.state.dispatch(UiAction::MoveChoiceBottom(idx));
                    }
                    6 => {
                        ctx.state.dispatch(UiAction::RemoveChoice(idx));
                    }
                    _ => {}
                }
            }
        }
    }

    unsafe {
        InvalidateRect(raw_hwnd, null(), 0);
    }
}

fn try_begin_scrollbar_interaction(
    sb: ScrollbarGeometry,
    target: ScrollbarTarget,
    dip_x: f32,
    dip_y: f32,
    state: &mut AppState,
) -> Option<bool> {
    let is_horiz = target == ScrollbarTarget::PrimaryHorizontal;
    // Generous 12 DIP perpendicular hit target for thin Fluent scrollbars
    let hit_track = if is_horiz {
        crate::d2d::RectF::new(
            sb.track.left,
            sb.track.top - 5.0,
            sb.track.right,
            sb.track.bottom + 4.0,
        )
    } else {
        crate::d2d::RectF::new(
            sb.track.left - 5.0,
            sb.track.top,
            sb.track.right + 4.0,
            sb.track.bottom,
        )
    };
    if !hit_track.contains(dip_x, dip_y) {
        return None;
    }
    let hit_thumb = if is_horiz {
        crate::d2d::RectF::new(
            sb.thumb.left,
            sb.thumb.top - 5.0,
            sb.thumb.right,
            sb.thumb.bottom + 4.0,
        )
    } else {
        crate::d2d::RectF::new(
            sb.thumb.left - 5.0,
            sb.thumb.top,
            sb.thumb.right + 4.0,
            sb.thumb.bottom,
        )
    };
    if hit_thumb.contains(dip_x, dip_y) {
        state.scrollbar_drag = Some(ScrollbarDrag {
            target,
            grab_offset: if is_horiz {
                dip_x - sb.thumb.left
            } else {
                dip_y - sb.thumb.top
            },
        });
        return Some(true); // started drag (capture mouse)
    }
    // Track click: jump proportionally to click position
    let next_scroll = if is_horiz {
        let travel = (sb.track.width() - sb.thumb.width()).max(1.0);
        let desired_left = (dip_x - sb.thumb.width() * 0.5 - sb.track.left).clamp(0.0, travel);
        ((desired_left / travel) * sb.max_scroll).clamp(0.0, sb.max_scroll)
    } else {
        let travel = (sb.track.height() - sb.thumb.height()).max(1.0);
        let desired_top = (dip_y - sb.thumb.height() * 0.5 - sb.track.top).clamp(0.0, travel);
        ((desired_top / travel) * sb.max_scroll).clamp(0.0, sb.max_scroll)
    };
    match target {
        ScrollbarTarget::SecondaryVertical => state.secondary_scroll = next_scroll,
        ScrollbarTarget::PrimaryVertical => state.primary_scroll = next_scroll,
        ScrollbarTarget::PrimaryHorizontal => state.primary_scroll_x = next_scroll,
    }
    Some(false) // handled track jump, no capture needed
}

fn update_scrollbar_drag(
    drag: ScrollbarDrag,
    dip_x: f32,
    dip_y: f32,
    state: &mut AppState,
) -> bool {
    let sb_opt = match drag.target {
        ScrollbarTarget::SecondaryVertical => state.secondary_scrollbar,
        ScrollbarTarget::PrimaryVertical => state.primary_scrollbar,
        ScrollbarTarget::PrimaryHorizontal => state.primary_hscrollbar,
    };
    let Some(sb) = sb_opt else {
        return false;
    };
    let next_scroll = if drag.target == ScrollbarTarget::PrimaryHorizontal {
        let travel = (sb.track.width() - sb.thumb.width()).max(1.0);
        let next_left = (dip_x - drag.grab_offset - sb.track.left).clamp(0.0, travel);
        ((next_left / travel) * sb.max_scroll).clamp(0.0, sb.max_scroll)
    } else {
        let travel = (sb.track.height() - sb.thumb.height()).max(1.0);
        let next_top = (dip_y - drag.grab_offset - sb.track.top).clamp(0.0, travel);
        ((next_top / travel) * sb.max_scroll).clamp(0.0, sb.max_scroll)
    };
    let cur = match drag.target {
        ScrollbarTarget::SecondaryVertical => &mut state.secondary_scroll,
        ScrollbarTarget::PrimaryVertical => &mut state.primary_scroll,
        ScrollbarTarget::PrimaryHorizontal => &mut state.primary_scroll_x,
    };
    if (*cur - next_scroll).abs() > 0.1 {
        *cur = next_scroll;
        true
    } else {
        false
    }
}

fn compute_drag_insert_index(state: &AppState, dip_y: f32) -> usize {
    let count = state.config.ordered_cycle_choices().len();
    for &(idx, rc) in &state.enabled_row_rects {
        let mid = rc.top + rc.height() * 0.5;
        if dip_y < mid {
            return idx;
        }
    }
    count
}

unsafe extern "system" fn settings_wnd_proc(
    raw_hwnd: *mut c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        settings_wnd_proc_inner(raw_hwnd, msg, wparam, lparam)
    }))
    .unwrap_or_else(|_| unsafe { DefWindowProcW(raw_hwnd, msg, wparam, lparam) })
}

unsafe fn settings_wnd_proc_inner(
    raw_hwnd: *mut c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let hwnd = HWND(raw_hwnd);

    if msg == WM_CREATE {
        let cs = unsafe { (lparam as *const RawCreateStructW).as_ref() };
        if let Some(cs) = cs
            && !cs.lp_create_params.is_null()
        {
            unsafe {
                #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lp_create_params as isize);
                #[cfg(target_arch = "x86")]
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lp_create_params as i32);
                SetTimer(raw_hwnd, ID_CONFIG_SYNC_TIMER, CONFIG_SYNC_INTERVAL_MS, null());
            }
        }
        return 0;
    }

    let ctx_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowContext;
    let Some(ctx) = (unsafe { ctx_ptr.as_mut() }) else {
        return unsafe { DefWindowProcW(raw_hwnd, msg, wparam, lparam) };
    };

    match msg {
        WM_GETMINMAXINFO => {
            if let Some(mmi) = unsafe { (lparam as *mut RawMinMaxInfo).as_mut() } {
                let dpi = unsafe { GetDpiForWindow(raw_hwnd) }.max(96);
                let (_, _, min_w_dip, min_h_dip) =
                    window_dimensions_for_locale(ctx.state.windows_ui_locale());
                let (min_w, min_h) = outer_size_for_client_dips(min_w_dip, min_h_dip, dpi);
                mmi.pt_min_track_size.x = min_w;
                mmi.pt_min_track_size.y = min_h;
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
            }
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                paint_client_area(raw_hwnd, ctx);
            }));
            let _ = unsafe { EndPaint(hwnd, &ps) };
            0
        }
        WM_SIZE => {
            if wparam != 1 {
                let win_dpi = unsafe { GetDpiForWindow(raw_hwnd) };
                if win_dpi >= 96 {
                    ctx.dpi = win_dpi as f32;
                }
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            if new_dpi >= 96 {
                ctx.dpi = new_dpi as f32;
            }
            if let Some(suggested) = unsafe { (lparam as *const RawRect).as_ref() } {
                unsafe {
                    SetWindowPos(
                        raw_hwnd,
                        null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_SETFOCUS => {
            let prev_cfg = ctx.state.config.clone();
            let prev_loc = ctx.state.locale_id();
            ctx.state.reload_if_changed_on_disk();
            if ctx.state.config != prev_cfg || ctx.state.locale_id() != prev_loc {
                ctx.sync_window_title(raw_hwnd);
                if ctx.state.windows_ui_locale() != ctx.last_win_ui_locale {
                    resize_for_display_locale(raw_hwnd, ctx);
                } else {
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                }
            }
            0
        }
        WM_SETTINGCHANGE => {
            ctx.state.reload_if_changed_on_disk();
            ctx.sync_window_title(raw_hwnd);
            if ctx.state.windows_ui_locale() != ctx.last_win_ui_locale {
                resize_for_display_locale(raw_hwnd, ctx);
            } else {
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_TIMER => {
            if wparam == ID_CONFIG_SYNC_TIMER
                && ctx.state.scrollbar_drag.is_none()
                && !ctx.state.drag_active
            {
                let prev_cfg = ctx.state.config.clone();
                let prev_loc = ctx.state.locale_id();
                ctx.state.poll_config_if_changed();
                if ctx.state.config != prev_cfg || ctx.state.locale_id() != prev_loc {
                    ctx.sync_window_title(raw_hwnd);
                    if ctx.state.windows_ui_locale() != ctx.last_win_ui_locale {
                        resize_for_display_locale(raw_hwnd, ctx);
                    } else {
                        unsafe {
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                    }
                }
            }
            0
        }
        WM_SETCURSOR => {
            if (lparam as usize & 0xFFFF) == HTCLIENT {
                ctx.apply_cursor();
                1
            } else {
                unsafe { DefWindowProcW(raw_hwnd, msg, wparam, lparam) }
            }
        }
        WM_MOUSEMOVE => {
            if !ctx.tracking_mouse {
                let mut tme = RawTrackMouseEvent {
                    cb_size: std::mem::size_of::<RawTrackMouseEvent>() as u32,
                    dw_flags: TME_LEAVE,
                    hwnd_track: raw_hwnd,
                    dw_hover_time: 0,
                };
                if unsafe { TrackMouseEvent(&mut tme) } != 0 {
                    ctx.tracking_mouse = true;
                }
            }

            let px_x = ((lparam & 0xFFFF) as i16) as f32;
            let px_y = (((lparam >> 16) & 0xFFFF) as i16) as f32;
            let dip_x = px_x * 96.0 / ctx.dpi;
            let dip_y = px_y * 96.0 / ctx.dpi;

            // 1. Active scrollbar thumb drag
            if let Some(drag) = ctx.state.scrollbar_drag {
                if update_scrollbar_drag(drag, dip_x, dip_y, &mut ctx.state) {
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                }
                return 0;
            }

            // 2. Active enabled-language ListView drag-and-drop reorder
            if ctx.state.drag_source_idx.is_some() {
                if !ctx.state.drag_active && (dip_y - ctx.state.drag_start_y).abs() >= 5.0 {
                    ctx.state.drag_active = true;
                }
                if ctx.state.drag_active {
                    ctx.state.drag_insert_idx = Some(compute_drag_insert_index(&ctx.state, dip_y));
                    if ctx.cursor_kind != CursorKind::SizeNS {
                        ctx.cursor_kind = CursorKind::SizeNS;
                        ctx.apply_cursor();
                    }
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                }
                return 0;
            }

            // 3. Scrollbar hover feedback
            let mut sb_hover_changed = false;
            let next_pri_sb = ctx.state.primary_scrollbar.is_some_and(|sb| {
                dip_x >= sb.track.left - 5.0
                    && dip_x <= sb.track.right + 4.0
                    && dip_y >= sb.track.top
                    && dip_y <= sb.track.bottom
            });
            let next_pri_hsb = ctx.state.primary_hscrollbar.is_some_and(|sb| {
                dip_x >= sb.track.left
                    && dip_x <= sb.track.right
                    && dip_y >= sb.track.top - 5.0
                    && dip_y <= sb.track.bottom + 4.0
            });
            let next_sec_sb = ctx.state.secondary_scrollbar.is_some_and(|sb| {
                dip_x >= sb.track.left - 5.0
                    && dip_x <= sb.track.right + 4.0
                    && dip_y >= sb.track.top
                    && dip_y <= sb.track.bottom
            });
            if next_pri_sb != ctx.state.hover_primary_scrollbar {
                ctx.state.hover_primary_scrollbar = next_pri_sb;
                sb_hover_changed = true;
            }
            if next_pri_hsb != ctx.state.hover_primary_hscrollbar {
                ctx.state.hover_primary_hscrollbar = next_pri_hsb;
                sb_hover_changed = true;
            }
            if next_sec_sb != ctx.state.hover_secondary_scrollbar {
                ctx.state.hover_secondary_scrollbar = next_sec_sb;
                sb_hover_changed = true;
            }

            let hit = ctx
                .state
                .hit_regions
                .iter()
                .enumerate()
                .rev()
                .find(|(_, r)| r.rect.contains(dip_x, dip_y));

            let (next_hover, next_cursor) = if next_pri_sb || next_pri_hsb || next_sec_sb {
                (None, CursorKind::Arrow)
            } else {
                match hit {
                    Some((idx, region)) => (
                        Some(idx),
                        if region.is_text_input {
                            CursorKind::IBeam
                        } else {
                            CursorKind::Hand
                        },
                    ),
                    None => (None, CursorKind::Arrow),
                }
            };

            if next_cursor != ctx.cursor_kind {
                ctx.cursor_kind = next_cursor;
                ctx.apply_cursor();
            }
            if next_hover != ctx.state.hover_index || sb_hover_changed {
                ctx.state.hover_index = next_hover;
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            ctx.tracking_mouse = false;
            ctx.cursor_kind = CursorKind::Arrow;
            let mut changed = false;
            if ctx.state.hover_index.take().is_some() {
                changed = true;
            }
            if ctx.state.hover_primary_scrollbar {
                ctx.state.hover_primary_scrollbar = false;
                changed = true;
            }
            if ctx.state.hover_primary_hscrollbar {
                ctx.state.hover_primary_hscrollbar = false;
                changed = true;
            }
            if ctx.state.hover_secondary_scrollbar {
                ctx.state.hover_secondary_scrollbar = false;
                changed = true;
            }
            if changed {
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let px_x = ((lparam & 0xFFFF) as i16) as f32;
            let px_y = (((lparam >> 16) & 0xFFFF) as i16) as f32;
            let dip_x = px_x * 96.0 / ctx.dpi;
            let dip_y = px_y * 96.0 / ctx.dpi;

            ctx.state.focused_index = None;

            // 1. Check scrollbars first
            if let Some(sb) = ctx.state.secondary_scrollbar
                && let Some(capture) = try_begin_scrollbar_interaction(
                    sb,
                    ScrollbarTarget::SecondaryVertical,
                    dip_x,
                    dip_y,
                    &mut ctx.state,
                )
            {
                if capture {
                    unsafe {
                        SetCapture(raw_hwnd);
                    }
                }
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }
            if let Some(sb) = ctx.state.primary_hscrollbar
                && let Some(capture) = try_begin_scrollbar_interaction(
                    sb,
                    ScrollbarTarget::PrimaryHorizontal,
                    dip_x,
                    dip_y,
                    &mut ctx.state,
                )
            {
                if capture {
                    unsafe {
                        SetCapture(raw_hwnd);
                    }
                }
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }
            if let Some(sb) = ctx.state.primary_scrollbar
                && let Some(capture) = try_begin_scrollbar_interaction(
                    sb,
                    ScrollbarTarget::PrimaryVertical,
                    dip_x,
                    dip_y,
                    &mut ctx.state,
                )
            {
                if capture {
                    unsafe {
                        SetCapture(raw_hwnd);
                    }
                }
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }

            let hit = ctx
                .state
                .hit_regions
                .iter()
                .rev()
                .find(|r| r.rect.contains(dip_x, dip_y))
                .map(|r| (r.action.clone(), r.is_text_input));

            if let Some((action, is_text_input)) = hit {
                match action {
                    UiAction::SelectEnabledChoice(idx) => {
                        ctx.state.selected_enabled_idx = Some(idx);
                        ctx.state.drag_source_idx = Some(idx);
                        ctx.state.drag_start_y = dip_y;
                        ctx.state.drag_active = false;
                        ctx.state.drag_insert_idx = None;
                        unsafe {
                            SetCapture(raw_hwnd);
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                    }
                    UiAction::OpenPopup(..) => {
                        let popup_req = ctx.state.dispatch(action);
                        unsafe {
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                        if let Some((kind, pop_x, pop_y)) = popup_req {
                            open_native_popup(raw_hwnd, ctx, kind, pop_x, pop_y);
                        }
                    }
                    _ if is_text_input => {
                        ctx.state.dispatch(action);
                        unsafe {
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                    }
                    _ => {
                        // Standard Windows press-then-release semantics
                        ctx.state.pressed_action = Some(action);
                        unsafe {
                            SetCapture(raw_hwnd);
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                    }
                }
            } else if ctx.state.guide_search_focused {
                ctx.state.guide_search_focused = false;
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let px_x = ((lparam & 0xFFFF) as i16) as f32;
            let px_y = (((lparam >> 16) & 0xFFFF) as i16) as f32;
            let dip_x = px_x * 96.0 / ctx.dpi;
            let dip_y = px_y * 96.0 / ctx.dpi;

            if ctx.state.scrollbar_drag.take().is_some() {
                unsafe {
                    ReleaseCapture();
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }

            if let Some(src_idx) = ctx.state.drag_source_idx {
                let was_dragging = ctx.state.drag_active;
                let insert_idx = ctx.state.drag_insert_idx;
                ctx.state.cancel_drag();
                ctx.cursor_kind = CursorKind::Arrow;
                unsafe {
                    ReleaseCapture();
                }
                if was_dragging && let Some(ins) = insert_idx {
                    let target = if ins > src_idx { ins - 1 } else { ins };
                    if target != src_idx {
                        ctx.state.dispatch(UiAction::MoveChoiceTo(src_idx, target));
                    }
                }
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }

            if let Some(pressed) = ctx.state.pressed_action.take() {
                unsafe {
                    ReleaseCapture();
                }
                let released_inside = ctx
                    .state
                    .hit_regions
                    .iter()
                    .rev()
                    .find(|r| r.rect.contains(dip_x, dip_y))
                    .is_some_and(|r| r.action == pressed);
                if released_inside {
                    let popup_req = ctx.state.dispatch(pressed);
                    ctx.sync_window_title(raw_hwnd);
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    if let Some((kind, pop_x, pop_y)) = popup_req {
                        open_native_popup(raw_hwnd, ctx, kind, pop_x, pop_y);
                    }
                } else {
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let px_x = ((lparam & 0xFFFF) as i16) as f32;
            let px_y = (((lparam >> 16) & 0xFFFF) as i16) as f32;
            let dip_x = px_x * 96.0 / ctx.dpi;
            let dip_y = px_y * 96.0 / ctx.dpi;

            if ctx.state.selected_page == SettingsPage::Languages
                && let Some(&(idx, _)) = ctx
                    .state
                    .enabled_row_rects
                    .iter()
                    .find(|(_, rc)| rc.contains(dip_x, dip_y))
            {
                let choices = ctx.state.config.ordered_cycle_choices();
                if let Some(choice) = choices.get(idx).cloned() {
                    ctx.state.dispatch(UiAction::ActivateChoice(choice));
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                }
            }
            0
        }
        WM_RBUTTONUP => {
            let px_x = ((lparam & 0xFFFF) as i16) as f32;
            let px_y = (((lparam >> 16) & 0xFFFF) as i16) as f32;
            let dip_x = px_x * 96.0 / ctx.dpi;
            let dip_y = px_y * 96.0 / ctx.dpi;

            if ctx.state.selected_page == SettingsPage::Languages
                && let Some(&(idx, _)) = ctx
                    .state
                    .enabled_row_rects
                    .iter()
                    .find(|(_, rc)| rc.contains(dip_x, dip_y))
            {
                ctx.state.selected_enabled_idx = Some(idx);
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                open_native_popup(
                    raw_hwnd,
                    ctx,
                    PopupKind::EnabledLanguageContext(idx),
                    dip_x.round() as i32,
                    dip_y.round() as i32,
                );
                return 0;
            }
            0
        }
        WM_CAPTURECHANGED => {
            let mut changed = false;
            if ctx.state.scrollbar_drag.take().is_some() {
                changed = true;
            }
            if ctx.state.pressed_action.take().is_some() {
                changed = true;
            }
            if ctx.state.drag_source_idx.is_some() {
                ctx.state.cancel_drag();
                changed = true;
            }
            if changed {
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSEWHEEL => {
            let wheel_delta = ((wparam >> 16) & 0xFFFF) as i16;
            let shift_down = (wparam & 0x0004) != 0; // MK_SHIFT
            let mut pt = RawPoint {
                x: ((lparam & 0xFFFF) as i16) as i32,
                y: (((lparam >> 16) & 0xFFFF) as i16) as i32,
            };
            unsafe {
                ScreenToClient(raw_hwnd, &mut pt);
            }
            let dip_x = (pt.x as f32) * 96.0 / ctx.dpi;
            let dip_y = (pt.y as f32) * 96.0 / ctx.dpi;

            let scrolled = if shift_down && ctx.state.primary_hscrollbar.is_some() {
                ctx.state.on_hwheel(dip_x, dip_y, wheel_delta.saturating_neg())
            } else {
                ctx.state.on_wheel(dip_x, dip_y, wheel_delta)
            };
            if scrolled {
                ctx.state.hover_index = None;
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSEHWHEEL => {
            let wheel_delta = ((wparam >> 16) & 0xFFFF) as i16;
            let mut pt = RawPoint {
                x: ((lparam & 0xFFFF) as i16) as i32,
                y: (((lparam >> 16) & 0xFFFF) as i16) as i32,
            };
            unsafe {
                ScreenToClient(raw_hwnd, &mut pt);
            }
            let dip_x = (pt.x as f32) * 96.0 / ctx.dpi;
            let dip_y = (pt.y as f32) * 96.0 / ctx.dpi;

            if ctx.state.on_hwheel(dip_x, dip_y, wheel_delta) {
                ctx.state.hover_index = None;
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
            }
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = (wparam & 0xFFFF) as u16;
            let shift = (unsafe { GetKeyState(0x10) } as u16 & 0x8000) != 0;
            let ctrl = (unsafe { GetKeyState(0x11) } as u16 & 0x8000) != 0;
            let alt = (unsafe { GetKeyState(0x12) } as u16 & 0x8000) != 0;

            // Alt+1..4: Direct Windows page switching
            if alt && !ctrl && (0x31..=0x34).contains(&vk) {
                let idx = (vk - 0x31) as usize;
                if let Some(&page) = SettingsPage::ALL.get(idx) {
                    ctx.state.dispatch(UiAction::SelectPage(page));
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    return 0;
                }
            }

            // Ctrl+Tab / Ctrl+Shift+Tab: Cycle pages
            if ctrl && !alt && vk == 0x09 {
                let cur = SettingsPage::ALL
                    .iter()
                    .position(|&p| p == ctx.state.selected_page)
                    .unwrap_or(0);
                let len = SettingsPage::ALL.len();
                let next = if shift {
                    (cur + len - 1) % len
                } else {
                    (cur + 1) % len
                };
                ctx.state.dispatch(UiAction::SelectPage(SettingsPage::ALL[next]));
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }

            // Ctrl+F: Focus Guide search box
            if ctrl && !alt && vk == 0x46 && ctx.state.selected_page == SettingsPage::Guide {
                let profiles = &ProfileCatalog::global().profiles;
                let ext_sel = ctx.state.guide_selection_tag >= profiles.len();
                if ctx.state.guide_mode == 0 && !ext_sel && !ctx.state.guide_shows_history {
                    ctx.state.guide_search_focused = true;
                    ctx.state.focused_index = None;
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    return 0;
                }
            }

            // Escape: cancel drag -> clear/unfocus search -> clear keyboard focus ring
            if vk == 0x1B {
                if ctx.state.drag_source_idx.is_some() {
                    ctx.state.cancel_drag();
                    unsafe {
                        ReleaseCapture();
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    return 0;
                }
                if ctx.state.guide_search_focused {
                    if !ctx.state.guide_search_text.is_empty() {
                        ctx.state.guide_search_text.clear();
                        ctx.state.primary_scroll = 0.0;
                        ctx.state.primary_scroll_x = 0.0;
                    } else {
                        ctx.state.guide_search_focused = false;
                    }
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    return 0;
                }
                if ctx.state.focused_index.take().is_some() {
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    return 0;
                }
            }

            // Search box Backspace
            if ctx.state.guide_search_focused && msg == WM_KEYDOWN && vk == 0x08 {
                if ctrl {
                    ctx.state.guide_search_text.clear();
                } else {
                    ctx.state.guide_search_text.pop();
                }
                ctx.state.primary_scroll = 0.0;
                ctx.state.primary_scroll_x = 0.0;
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }

            // Languages page ListView keyboard controls (Up/Down, Alt+Up/Down, Enter, Delete)
            if ctx.state.selected_page == SettingsPage::Languages && !ctx.state.guide_search_focused
            {
                let choices = ctx.state.config.ordered_cycle_choices();
                let count = choices.len();
                if let Some(sel_idx) = ctx.state.selected_enabled_idx
                    && sel_idx < count
                {
                    if alt && !ctrl && vk == 0x26 {
                        ctx.state.dispatch(UiAction::MoveChoiceUp(sel_idx));
                        unsafe {
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                        return 0;
                    }
                    if alt && !ctrl && vk == 0x28 {
                        ctx.state.dispatch(UiAction::MoveChoiceDown(sel_idx));
                        unsafe {
                            InvalidateRect(raw_hwnd, null(), 0);
                        }
                        return 0;
                    }
                    if !alt && !ctrl && msg == WM_KEYDOWN {
                        if vk == 0x26 && sel_idx > 0 {
                            ctx.state.selected_enabled_idx = Some(sel_idx - 1);
                            unsafe {
                                InvalidateRect(raw_hwnd, null(), 0);
                            }
                            return 0;
                        }
                        if vk == 0x28 && sel_idx + 1 < count {
                            ctx.state.selected_enabled_idx = Some(sel_idx + 1);
                            unsafe {
                                InvalidateRect(raw_hwnd, null(), 0);
                            }
                            return 0;
                        }
                        if vk == 0x2E && count > 1 {
                            ctx.state.dispatch(UiAction::RemoveChoice(sel_idx));
                            unsafe {
                                InvalidateRect(raw_hwnd, null(), 0);
                            }
                            return 0;
                        }
                        if vk == 0x0D
                            && ctx.state.focused_index.is_none()
                            && let Some(c) = choices.get(sel_idx).cloned()
                        {
                            ctx.state.dispatch(UiAction::ActivateChoice(c));
                            unsafe {
                                InvalidateRect(raw_hwnd, null(), 0);
                            }
                            return 0;
                        }
                    }
                }
            }

            // Tab / Shift+Tab focus ring traversal
            if !ctrl && !alt && msg == WM_KEYDOWN && vk == 0x09 && !ctx.state.hit_regions.is_empty()
            {
                let len = ctx.state.hit_regions.len();
                let next = match ctx.state.focused_index {
                    Some(i) if shift => (i + len - 1) % len,
                    Some(i) => (i + 1) % len,
                    None if shift => len - 1,
                    None => 0,
                };
                ctx.state.focused_index = Some(next);
                ctx.state.guide_search_focused = false;
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                return 0;
            }

            // Space / Enter activates focused control
            if !ctrl
                && !alt
                && msg == WM_KEYDOWN
                && !ctx.state.guide_search_focused
                && (vk == 0x20 || vk == 0x0D)
                && let Some(idx) = ctx.state.focused_index
                && let Some(region) = ctx.state.hit_regions.get(idx)
            {
                let action = region.action.clone();
                let popup_req = ctx.state.dispatch(action);
                ctx.sync_window_title(raw_hwnd);
                unsafe {
                    InvalidateRect(raw_hwnd, null(), 0);
                }
                if let Some((kind, pop_x, pop_y)) = popup_req {
                    open_native_popup(raw_hwnd, ctx, kind, pop_x, pop_y);
                }
                return 0;
            }

            // PageUp / PageDown / Home / End / Left / Right scrolling
            if !ctrl && !alt && msg == WM_KEYDOWN && !ctx.state.guide_search_focused {
                let scrolled = match vk {
                    0x21 => ctx.state.scroll_active_by(-240.0),
                    0x22 => ctx.state.scroll_active_by(240.0),
                    0x24 => ctx.state.scroll_active_to(0.0),
                    0x23 => ctx.state.scroll_active_to(f32::MAX),
                    0x25 if ctx.state.selected_page == SettingsPage::Guide => {
                        ctx.state.scroll_active_x_by(-64.0)
                    }
                    0x27 if ctx.state.selected_page == SettingsPage::Guide => {
                        ctx.state.scroll_active_x_by(64.0)
                    }
                    _ => false,
                };
                if scrolled {
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                    return 0;
                }
            }

            unsafe { DefWindowProcW(raw_hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => {
            if ctx.state.guide_search_focused {
                let unit = (wparam & 0xFFFF) as u16;
                let decoded_char = if (0xD800..=0xDBFF).contains(&unit) {
                    ctx.pending_high_surrogate = Some(unit);
                    None
                } else if (0xDC00..=0xDFFF).contains(&unit) {
                    if let Some(hi) = ctx.pending_high_surrogate.take() {
                        char::decode_utf16([hi, unit]).next().and_then(|r| r.ok())
                    } else {
                        None
                    }
                } else {
                    ctx.pending_high_surrogate = None;
                    char::from_u32(unit as u32)
                };

                if let Some(ch) = decoded_char
                    && !ch.is_control()
                    && ctx.state.guide_search_text.chars().count() < 64
                {
                    ctx.state.guide_search_text.push(ch);
                    ctx.state.primary_scroll = 0.0;
                    ctx.state.primary_scroll_x = 0.0;
                    unsafe {
                        InvalidateRect(raw_hwnd, null(), 0);
                    }
                }
                return 0;
            }
            0
        }
        WM_DESTROY => {
            unsafe {
                KillTimer(raw_hwnd, ID_CONFIG_SYNC_TIMER);
                #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                #[cfg(target_arch = "x86")]
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ctx_ptr));
                CTX_FREED_IN_DESTROY.store(true, Ordering::Release);
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(raw_hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<()> {
    let class_name = w!("PluriKeysSettingsWindow");

    // 1. Single-instance guard: bring existing PluriKeys Settings window to foreground
    let existing = unsafe { FindWindowW(class_name.as_ptr(), null()) };
    if !existing.is_null() {
        unsafe {
            if IsIconic(existing) != 0 {
                ShowWindow(existing, SW_RESTORE);
            } else {
                ShowWindow(existing, SW_SHOW);
            }
            SetForegroundWindow(existing);
        }
        return Ok(());
    }

    // 2. Per-Monitor DPI v2 & STA COM initialization
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }

    let hinst = unsafe { GetModuleHandleW(null()) };
    let hicon = unsafe { LoadIconW(hinst, IDI_MAINICON_ID as *const u16) };
    let hcursor = unsafe { LoadCursorW(null_mut(), IDC_ARROW_ID as *const u16) };
    let hbrush = unsafe { GetStockObject(NULL_BRUSH) };

    let wc = RawWndClassExW {
        cb_size: std::mem::size_of::<RawWndClassExW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfn_wnd_proc: settings_wnd_proc,
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: hinst,
        h_icon: hicon,
        h_cursor: hcursor,
        hbr_background: hbrush,
        lpsz_menu_name: null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: hicon,
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let sys_dpi = unsafe { GetDpiForSystem() }.max(96);
    let ctx_box = Box::new(WindowContext::new(sys_dpi as f32));
    let (def_w_dip, def_h_dip, _, _) =
        window_dimensions_for_locale(ctx_box.state.windows_ui_locale());
    let (mut win_w, mut win_h) = outer_size_for_client_dips(def_w_dip, def_h_dip, sys_dpi);
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
    win_w = win_w.min(((screen_w as f32) * 0.90).round() as i32);
    win_h = win_h.min(((screen_h as f32) * 0.88).round() as i32);
    let pos_x = ((screen_w - win_w) / 2).max(24);
    let pos_y = ((screen_h - win_h) / 2).max(24);

    let title_wide = to_wide(&ctx_box.last_title);
    let ctx_raw = Box::into_raw(ctx_box);
    CTX_FREED_IN_DESTROY.store(false, Ordering::Release);

    let raw_hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title_wide.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            pos_x,
            pos_y,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            hinst,
            ctx_raw.cast::<c_void>(),
        )
    };

    if raw_hwnd.is_null() {
        unsafe {
            if !CTX_FREED_IN_DESTROY.load(Ordering::Acquire) {
                drop(Box::from_raw(ctx_raw));
            }
            CoUninitialize();
        }
        anyhow::bail!("Failed to create PluriKeys Settings window");
    }

    sync_dwm_attributes(raw_hwnd);
    unsafe {
        ShowWindow(raw_hwnd, SW_SHOW);
        InvalidateRect(raw_hwnd, null(), 0);
    }

    // 3. Standard Win32 message pump
    unsafe {
        let mut msg: RawMsg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        CoUninitialize();
    }

    Ok(())
}
