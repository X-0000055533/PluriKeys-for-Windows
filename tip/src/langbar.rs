// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! TSF Language Bar button (`ITfLangBarItem`, `ITfLangBarItemButton`, `ITfSource`).
//!
//! Safeguards implemented here:
//! - `GetIcon` always returns `CopyIcon(self.icon)` because TSF destroys the
//!   returned `HICON` handle after use.
//! - Menu items are built directly via `ITfMenu::AddMenuItem` without round-tripping
//!   through Win32 `HMENU` resources.
//! - Every COM entry point runs inside `com_guard` with `try_borrow` / `try_borrow_mut`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, POINT, RECT};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::UI::TextServices::{
    ITfLangBarItem, ITfLangBarItem_Impl, ITfLangBarItemButton, ITfLangBarItemButton_Impl,
    ITfLangBarItemSink, ITfMenu, ITfSource, ITfSource_Impl, TF_LANGBARITEMINFO, TF_LBI_CLK_RIGHT,
    TF_LBI_ICON, TF_LBI_STATUS, TF_LBI_STATUS_HIDDEN, TF_LBI_TEXT, TF_LBMENUF_CHECKED,
    TF_LBMENUF_GRAYED, TF_LBMENUF_SEPARATOR, TfLBIClick,
};
use windows::Win32::UI::WindowsAndMessaging::{CopyIcon, DestroyIcon, HICON};
use windows_core::{BOOL, BSTR, ComObject, GUID, IUnknown, Interface, Ref, Result, implement};

use crate::fp_guard::com_guard;
use crate::ids::CLSID_PLURIKEYS_TIP;
use crate::session_ops::com_utf16_slice;

#[derive(Debug, Clone)]
pub(crate) enum MenuEntry {
    Separator,
    Item {
        id: u32,
        label: String,
        checked: bool,
        disabled: bool,
    },
}

pub(crate) trait LangBarCallback {
    fn on_click(&self, command_id: u32, right_click: bool);
    fn on_menu_select(&self, command_id: u32);
    fn build_menu_entries(&self) -> Vec<MenuEntry>;
}

#[implement(ITfLangBarItem, ITfLangBarItemButton, ITfSource)]
pub(crate) struct LangBarButton {
    info: TF_LANGBARITEMINFO,
    status: Cell<u32>,
    tooltip: RefCell<BSTR>,
    icon: Cell<HICON>,
    icon_owned: Cell<bool>,
    command_id: u32,
    has_menu: bool,
    callback: Rc<dyn LangBarCallback>,
    sinks: RefCell<BTreeMap<u32, ITfLangBarItemSink>>,
    next_cookie: Cell<u32>,
}

impl LangBarButton {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        item_guid: GUID,
        style: u32,
        description: &str,
        tooltip: &str,
        icon: HICON,
        icon_owned: bool,
        command_id: u32,
        has_menu: bool,
        callback: Rc<dyn LangBarCallback>,
    ) -> ComObject<Self> {
        let mut sz = [0u16; 32];
        for (dst, src) in sz.iter_mut().zip(description.encode_utf16().take(31)) {
            *dst = src;
        }
        let info = TF_LANGBARITEMINFO {
            clsidService: CLSID_PLURIKEYS_TIP,
            guidItem: item_guid,
            dwStyle: style,
            ulSort: 0,
            szDescription: sz,
        };
        Self {
            info,
            status: Cell::new(0),
            tooltip: RefCell::new(BSTR::from(tooltip)),
            icon: Cell::new(icon),
            icon_owned: Cell::new(icon_owned),
            command_id,
            has_menu,
            callback,
            sinks: RefCell::new(BTreeMap::new()),
            next_cookie: Cell::new(1),
        }
        .into()
    }

    /// Replaces the stored icon handle and notifies the taskbar via `TF_LBI_ICON`.
    /// Destroys the previous handle only when it was dynamically created (`owned == true`),
    /// never destroying `LR_SHARED` resource icons.
    pub(crate) fn set_icon(&self, new_icon: HICON, owned: bool) {
        let prev = self.icon.replace(new_icon);
        let prev_owned = self.icon_owned.replace(owned);
        if prev_owned && !prev.is_invalid() && prev != new_icon {
            let _ = unsafe { DestroyIcon(prev) };
        }
        self.notify_sinks(TF_LBI_ICON);
    }

    /// Updates the hover tooltip text and notifies TSF via `TF_LBI_TEXT | TF_LBI_TOOLTIP`.
    pub(crate) fn set_tooltip(&self, text: &str) {
        if let Ok(mut tt) = self.tooltip.try_borrow_mut() {
            *tt = BSTR::from(text);
        }
        const TF_LBI_TOOLTIP_FLAG: u32 = 0x0000_0008;
        self.notify_sinks(TF_LBI_TEXT | TF_LBI_TOOLTIP_FLAG);
    }

    fn notify_sinks(&self, flags: u32) {
        let snapshot: Vec<ITfLangBarItemSink> = self
            .sinks
            .try_borrow()
            .map(|sinks| sinks.values().cloned().collect())
            .unwrap_or_default();
        for sink in snapshot {
            let _ = unsafe { sink.OnUpdate(flags) };
        }
    }
}

impl Drop for LangBarButton {
    fn drop(&mut self) {
        if self.icon_owned.get() {
            let h = self.icon.get();
            if !h.is_invalid() {
                let _ = unsafe { DestroyIcon(h) };
            }
        }
    }
}

impl ITfLangBarItem_Impl for LangBarButton_Impl {
    fn GetInfo(&self, pinfo: *mut TF_LANGBARITEMINFO) -> Result<()> {
        com_guard(|| {
            if pinfo.is_null() {
                return Err(E_INVALIDARG.into());
            }
            unsafe { pinfo.write(self.info) };
            Ok(())
        })
    }

    fn GetStatus(&self) -> Result<u32> {
        com_guard(|| Ok(self.status.get()))
    }

    fn Show(&self, fshow: BOOL) -> Result<()> {
        com_guard(|| {
            let cur = self.status.get();
            let next = if fshow.as_bool() {
                cur & !TF_LBI_STATUS_HIDDEN
            } else {
                cur | TF_LBI_STATUS_HIDDEN
            };
            self.status.set(next);
            self.notify_sinks(TF_LBI_STATUS);
            Ok(())
        })
    }

    fn GetTooltipString(&self) -> Result<BSTR> {
        com_guard(|| {
            let tt = self
                .tooltip
                .try_borrow()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            Ok(tt.clone())
        })
    }
}

impl ITfLangBarItemButton_Impl for LangBarButton_Impl {
    fn OnClick(&self, click: TfLBIClick, _pt: &POINT, _prcarea: *const RECT) -> Result<()> {
        com_guard(|| {
            self.callback
                .on_click(self.command_id, click == TF_LBI_CLK_RIGHT);
            Ok(())
        })
    }

    fn InitMenu(&self, pmenu: Ref<ITfMenu>) -> Result<()> {
        com_guard(|| {
            if !self.has_menu {
                return Ok(());
            }
            let Some(menu) = pmenu.as_ref() else {
                return Err(E_INVALIDARG.into());
            };
            for entry in self.callback.build_menu_entries() {
                match entry {
                    MenuEntry::Separator => {
                        let _ = unsafe {
                            menu.AddMenuItem(
                                0,
                                TF_LBMENUF_SEPARATOR,
                                HBITMAP::default(),
                                HBITMAP::default(),
                                com_utf16_slice(&[]),
                                std::ptr::null_mut(),
                            )
                        };
                    }
                    MenuEntry::Item {
                        id,
                        label,
                        checked,
                        disabled,
                    } => {
                        let mut flags = 0u32;
                        if checked {
                            flags |= TF_LBMENUF_CHECKED;
                        }
                        if disabled {
                            flags |= TF_LBMENUF_GRAYED;
                        }
                        let text_w: Vec<u16> = label.encode_utf16().collect();
                        let _ = unsafe {
                            menu.AddMenuItem(
                                id,
                                flags,
                                HBITMAP::default(),
                                HBITMAP::default(),
                                com_utf16_slice(&text_w),
                                std::ptr::null_mut(),
                            )
                        };
                    }
                }
            }
            Ok(())
        })
    }

    fn OnMenuSelect(&self, wid: u32) -> Result<()> {
        com_guard(|| {
            self.callback.on_menu_select(wid);
            Ok(())
        })
    }

    fn GetIcon(&self) -> Result<HICON> {
        com_guard(|| {
            // Must return a copy: TSF owns and destroys the returned HICON.
            unsafe { CopyIcon(self.icon.get()) }
        })
    }

    fn GetText(&self) -> Result<BSTR> {
        com_guard(|| {
            let len = self
                .info
                .szDescription
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(self.info.szDescription.len());
            Ok(BSTR::from_wide(&self.info.szDescription[..len]))
        })
    }
}

impl ITfSource_Impl for LangBarButton_Impl {
    fn AdviseSink(&self, riid: *const GUID, punk: Ref<IUnknown>) -> Result<u32> {
        com_guard(|| {
            if riid.is_null() {
                return Err(E_INVALIDARG.into());
            }
            let Some(unk) = punk.as_ref() else {
                return Err(E_INVALIDARG.into());
            };
            if unsafe { *riid } != ITfLangBarItemSink::IID {
                return Err(E_FAIL.into());
            }
            let sink: ITfLangBarItemSink = unk.cast()?;
            let cookie = self.next_cookie.get();
            self.next_cookie.set(cookie.wrapping_add(1).max(1));
            if let Ok(mut sinks) = self.sinks.try_borrow_mut() {
                sinks.insert(cookie, sink);
                return Ok(cookie);
            }
            Err(E_FAIL.into())
        })
    }

    fn UnadviseSink(&self, dwcookie: u32) -> Result<()> {
        com_guard(|| {
            if let Ok(mut sinks) = self.sinks.try_borrow_mut() {
                sinks.remove(&dwcookie);
                return Ok(());
            }
            Err(E_FAIL.into())
        })
    }
}
