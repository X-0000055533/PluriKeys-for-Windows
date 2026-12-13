// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! TSF UILess candidate list element (`ITfUIElement` + `ITfCandidateListUIElement`)
//! for fullscreen games and accessibility / screen-reader consumers.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::UI::TextServices::{
    ITfCandidateListUIElement, ITfCandidateListUIElement_Impl, ITfDocumentMgr, ITfUIElement,
    ITfUIElement_Impl, ITfUIElementMgr, TF_CLUIE_COUNT, TF_CLUIE_CURRENTPAGE, TF_CLUIE_PAGEINDEX,
    TF_CLUIE_SELECTION, TF_CLUIE_STRING,
};
use windows_core::{BOOL, BSTR, ComObject, GUID, Result, implement};

use crate::fp_guard::com_guard;
use crate::ids::GUID_UIELEMENT_CANDIDATE_LIST;

#[derive(Default)]
struct UiElementState {
    items: Vec<String>,
    selection: usize,
    doc_mgr: Option<ITfDocumentMgr>,
}

#[implement(ITfUIElement, ITfCandidateListUIElement)]
pub(crate) struct CandidateUiElement {
    shown: Cell<bool>,
    element_id: Cell<Option<u32>>,
    host_renders_ui: Cell<bool>,
    state: RefCell<UiElementState>,
}

impl CandidateUiElement {
    pub(crate) fn new() -> ComObject<Self> {
        Self {
            shown: Cell::new(false),
            element_id: Cell::new(None),
            host_renders_ui: Cell::new(false),
            state: RefCell::new(UiElementState::default()),
        }
        .into()
    }

    /// Returns `true` if our own popup window should be drawn (i.e. host is not
    /// rendering candidates in UILess mode).
    pub(crate) fn should_draw_own_popup(&self) -> bool {
        !self.host_renders_ui.get()
    }

    pub(crate) fn begin_or_update(
        this: &ComObject<Self>,
        ui_mgr: Option<&ITfUIElementMgr>,
        doc_mgr: Option<ITfDocumentMgr>,
        items: Vec<String>,
        selection: usize,
    ) {
        if let Ok(mut st) = this.state.try_borrow_mut() {
            st.items = items;
            st.selection = selection;
            st.doc_mgr = doc_mgr;
        }
        this.shown.set(true);

        let Some(mgr) = ui_mgr else {
            this.host_renders_ui.set(false);
            return;
        };

        if let Some(id) = this.element_id.get() {
            let _ = unsafe { mgr.UpdateUIElement(id) };
        } else {
            let mut should_show = BOOL::from(true);
            let ui_elem: ITfUIElement = this.to_interface();
            let mut id = 0u32;
            if unsafe { mgr.BeginUIElement(&ui_elem, &mut should_show, &mut id) }.is_ok() {
                this.element_id.set(Some(id));
                this.host_renders_ui.set(!should_show.as_bool());
                let _ = unsafe { mgr.UpdateUIElement(id) };
            } else {
                this.host_renders_ui.set(false);
            }
        }
    }

    pub(crate) fn end(this: &ComObject<Self>, ui_mgr: Option<&ITfUIElementMgr>) {
        this.shown.set(false);
        this.host_renders_ui.set(false);
        if let Some(id) = this.element_id.take()
            && let Some(mgr) = ui_mgr
        {
            let _ = unsafe { mgr.EndUIElement(id) };
        }
        if let Ok(mut st) = this.state.try_borrow_mut() {
            st.items.clear();
            st.selection = 0;
            st.doc_mgr = None;
        }
    }
}

impl ITfUIElement_Impl for CandidateUiElement_Impl {
    fn GetDescription(&self) -> Result<BSTR> {
        com_guard(|| Ok(BSTR::from("PluriKeys Candidate List")))
    }

    fn GetGUID(&self) -> Result<GUID> {
        com_guard(|| Ok(GUID_UIELEMENT_CANDIDATE_LIST))
    }

    fn Show(&self, bshow: BOOL) -> Result<()> {
        com_guard(|| {
            self.shown.set(bshow.as_bool());
            Ok(())
        })
    }

    fn IsShown(&self) -> Result<BOOL> {
        com_guard(|| Ok(BOOL::from(self.shown.get())))
    }
}

impl ITfCandidateListUIElement_Impl for CandidateUiElement_Impl {
    fn GetUpdatedFlags(&self) -> Result<u32> {
        com_guard(|| {
            Ok(TF_CLUIE_STRING
                | TF_CLUIE_COUNT
                | TF_CLUIE_SELECTION
                | TF_CLUIE_PAGEINDEX
                | TF_CLUIE_CURRENTPAGE)
        })
    }

    fn GetDocumentMgr(&self) -> Result<ITfDocumentMgr> {
        com_guard(|| {
            let st = self
                .state
                .try_borrow()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            st.doc_mgr.clone().ok_or_else(|| E_FAIL.into())
        })
    }

    fn GetCount(&self) -> Result<u32> {
        com_guard(|| {
            let st = self
                .state
                .try_borrow()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            Ok(st.items.len() as u32)
        })
    }

    fn GetSelection(&self) -> Result<u32> {
        com_guard(|| {
            let st = self
                .state
                .try_borrow()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            Ok(st.selection as u32)
        })
    }

    fn GetString(&self, uindex: u32) -> Result<BSTR> {
        com_guard(|| {
            let st = self
                .state
                .try_borrow()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            let item = st
                .items
                .get(uindex as usize)
                .ok_or_else(|| windows_core::Error::from(E_INVALIDARG))?;
            Ok(BSTR::from(item.as_str()))
        })
    }

    fn GetPageIndex(
        &self,
        pindex: *mut u32,
        usize_cap: u32,
        pupagecnt: *mut u32,
    ) -> Result<()> {
        com_guard(|| {
            if pupagecnt.is_null() {
                return Err(E_INVALIDARG.into());
            }
            unsafe { pupagecnt.write(1) };
            if !pindex.is_null() && usize_cap >= 1 {
                unsafe { pindex.write(0) };
            }
            Ok(())
        })
    }

    fn SetPageIndex(&self, _pindex: *const u32, _upagecnt: u32) -> Result<()> {
        com_guard(|| Ok(()))
    }

    fn GetCurrentPage(&self) -> Result<u32> {
        com_guard(|| Ok(0))
    }
}
