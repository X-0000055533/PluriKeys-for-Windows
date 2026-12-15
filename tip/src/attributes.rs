// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! TSF Display Attribute provider, enumerator, and preedit underline descriptor.
//!
//! Carefully handles two `windows-rs` / TSF COM quirks:
//! 1. `IEnumTfDisplayAttributeInfo::Next` and `Skip` return `Err(S_FALSE.into())`
//!    when fewer than `ulcount` elements remain (`Ok(())` maps to `S_OK` and causes
//!    some hosts to loop indefinitely).
//! 2. `ITfCategoryMgr::RegisterGUID` returns a `u32` `TfGuidAtom` which must be
//!    wrapped into a `VT_I4` (`i32`) `VARIANT` when attached to `GUID_PROP_ATTRIBUTE`.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, S_FALSE};
use std::ffi::c_void;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, IEnumTfDisplayAttributeInfo, IEnumTfDisplayAttributeInfo_Impl,
    ITfCategoryMgr, ITfDisplayAttributeInfo, ITfDisplayAttributeInfo_Impl, TF_ATTR_INPUT,
    TF_CT_NONE, TF_DA_COLOR, TF_DA_COLOR_0, TF_DISPLAYATTRIBUTE, TF_LS_DOT,
};
use windows_core::{BSTR, ComObject, GUID, HRESULT, Interface, Result, implement, s, w};

use crate::fp_guard::com_guard;
use crate::ids::GUID_DISPLAY_ATTR_PREEDIT;

pub(crate) fn preedit_display_attribute() -> TF_DISPLAYATTRIBUTE {
    let none_color = TF_DA_COLOR {
        r#type: TF_CT_NONE,
        Anonymous: TF_DA_COLOR_0 { nIndex: 0 },
    };
    TF_DISPLAYATTRIBUTE {
        crText: none_color,
        crBk: none_color,
        lsStyle: TF_LS_DOT,
        fBoldLine: false.into(),
        crLine: none_color,
        bAttr: TF_ATTR_INPUT,
    }
}

fn create_category_mgr_comless() -> Option<ITfCategoryMgr> {
    type FnCreateCategoryMgr = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
    let hmod = unsafe { GetModuleHandleW(w!("msctf.dll")) }.ok()?;
    let proc = unsafe { GetProcAddress(hmod, s!("TF_CreateCategoryMgr")) }?;
    let create_fn: FnCreateCategoryMgr = unsafe { std::mem::transmute(proc) };
    let mut raw: *mut c_void = std::ptr::null_mut();
    if unsafe { create_fn(&mut raw) }.is_ok() && !raw.is_null() {
        Some(unsafe { ITfCategoryMgr::from_raw(raw) })
    } else {
        None
    }
}

/// Registers `GUID_DISPLAY_ATTR_PREEDIT` with `ITfCategoryMgr` and returns the
/// `VT_I4` (`i32`) `VARIANT` expected by `ITfProperty::SetValue`.
/// Prefers `TF_CreateCategoryMgr` (COM-less / AppContainer / Protected Mode safe)
/// and falls back to `CoCreateInstance` on legacy hosts.
pub(crate) fn register_preedit_atom() -> Result<VARIANT> {
    let cat_mgr: ITfCategoryMgr = match create_category_mgr_comless() {
        Some(mgr) => mgr,
        None => unsafe { CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)? },
    };
    let atom: u32 = unsafe { cat_mgr.RegisterGUID(&GUID_DISPLAY_ATTR_PREEDIT)? };
    Ok(VARIANT::from(atom as i32))
}

#[implement(ITfDisplayAttributeInfo)]
pub(crate) struct PreeditAttributeInfo {
    guid: GUID,
    desc: BSTR,
    default_attr: TF_DISPLAYATTRIBUTE,
    current_attr: RefCell<TF_DISPLAYATTRIBUTE>,
}

impl PreeditAttributeInfo {
    pub(crate) fn new() -> ComObject<Self> {
        let attr = preedit_display_attribute();
        Self {
            guid: GUID_DISPLAY_ATTR_PREEDIT,
            desc: BSTR::from("PluriKeys Composition"),
            default_attr: attr,
            current_attr: RefCell::new(attr),
        }
        .into()
    }
}

impl ITfDisplayAttributeInfo_Impl for PreeditAttributeInfo_Impl {
    fn GetGUID(&self) -> Result<GUID> {
        com_guard(|| Ok(self.guid))
    }

    fn GetDescription(&self) -> Result<BSTR> {
        com_guard(|| Ok(self.desc.clone()))
    }

    fn GetAttributeInfo(&self, pda: *mut TF_DISPLAYATTRIBUTE) -> Result<()> {
        com_guard(|| {
            if pda.is_null() {
                return Err(E_INVALIDARG.into());
            }
            let cur = self
                .current_attr
                .try_borrow()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            unsafe {
                pda.write(*cur);
            }
            Ok(())
        })
    }

    fn SetAttributeInfo(&self, pda: *const TF_DISPLAYATTRIBUTE) -> Result<()> {
        com_guard(|| {
            if pda.is_null() {
                return Err(E_INVALIDARG.into());
            }
            let mut cur = self
                .current_attr
                .try_borrow_mut()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            *cur = unsafe { *pda };
            Ok(())
        })
    }

    fn Reset(&self) -> Result<()> {
        com_guard(|| {
            let mut cur = self
                .current_attr
                .try_borrow_mut()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            *cur = self.default_attr;
            Ok(())
        })
    }
}

#[implement(IEnumTfDisplayAttributeInfo)]
pub(crate) struct DisplayAttributeEnumerator {
    items: Vec<ITfDisplayAttributeInfo>,
    index: Cell<usize>,
}

impl DisplayAttributeEnumerator {
    pub(crate) fn new(items: Vec<ITfDisplayAttributeInfo>) -> ComObject<Self> {
        Self {
            items,
            index: Cell::new(0),
        }
        .into()
    }
}

impl IEnumTfDisplayAttributeInfo_Impl for DisplayAttributeEnumerator_Impl {
    fn Clone(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        com_guard(|| {
            let copy = DisplayAttributeEnumerator {
                items: self.items.clone(),
                index: Cell::new(self.index.get()),
            };
            Ok(ComObject::new(copy).into_interface())
        })
    }

    fn Next(
        &self,
        ulcount: u32,
        rginfo: *mut Option<ITfDisplayAttributeInfo>,
        pcfetched: *mut u32,
    ) -> Result<()> {
        com_guard(|| {
            if ulcount > 0 && rginfo.is_null() {
                return Err(E_INVALIDARG.into());
            }
            let mut fetched = 0u32;
            let mut idx = self.index.get();
            while fetched < ulcount && idx < self.items.len() {
                unsafe {
                    rginfo
                        .add(fetched as usize)
                        .write(Some(self.items[idx].clone()));
                }
                fetched += 1;
                idx += 1;
            }
            self.index.set(idx);
            if !pcfetched.is_null() {
                unsafe { pcfetched.write(fetched) };
            }
            if fetched < ulcount {
                Err(S_FALSE.into())
            } else {
                Ok(())
            }
        })
    }

    fn Reset(&self) -> Result<()> {
        com_guard(|| {
            self.index.set(0);
            Ok(())
        })
    }

    fn Skip(&self, ulcount: u32) -> Result<()> {
        com_guard(|| {
            let cur = self.index.get();
            let next = cur.saturating_add(ulcount as usize);
            if next > self.items.len() {
                self.index.set(self.items.len());
                Err(S_FALSE.into())
            } else {
                self.index.set(next);
                Ok(())
            }
        })
    }
}

pub(crate) fn lookup_display_attribute(guid: *const GUID) -> Result<ITfDisplayAttributeInfo> {
    if guid.is_null() {
        return Err(E_INVALIDARG.into());
    }
    if unsafe { *guid } == GUID_DISPLAY_ATTR_PREEDIT {
        Ok(PreeditAttributeInfo::new().into_interface())
    } else {
        Err(E_INVALIDARG.into())
    }
}
