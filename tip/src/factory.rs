// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! COM in-process DLL lifetime tracking and `IClassFactory` implementation.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, HINSTANCE, HMODULE};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_core::{BOOL, ComObject, GUID, IUnknown, Interface, Ref, Result, implement};

use crate::processor::PluriKeysProcessor;

static MODULE_HINSTANCE: AtomicUsize = AtomicUsize::new(0);
static DLL_REF_COUNT: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn set_module_handle(hinst: HINSTANCE) {
    MODULE_HINSTANCE.store(hinst.0 as usize, Ordering::Relaxed);
}

pub(crate) fn module_hinstance() -> HINSTANCE {
    HINSTANCE(MODULE_HINSTANCE.load(Ordering::Relaxed) as *mut c_void)
}

pub(crate) fn module_hmodule() -> HMODULE {
    HMODULE(MODULE_HINSTANCE.load(Ordering::Relaxed) as *mut c_void)
}

pub(crate) fn add_dll_ref() {
    DLL_REF_COUNT.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn release_dll_ref() {
    DLL_REF_COUNT.fetch_sub(1, Ordering::Relaxed);
}

pub(crate) fn can_unload_now() -> bool {
    DLL_REF_COUNT.load(Ordering::Acquire) == 0
}

#[implement(IClassFactory)]
pub(crate) struct TipClassFactory;

impl TipClassFactory {
    pub(crate) fn create_com() -> ComObject<Self> {
        add_dll_ref();
        Self.into()
    }
}

impl Drop for TipClassFactory {
    fn drop(&mut self) {
        release_dll_ref();
    }
}

impl IClassFactory_Impl for TipClassFactory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> Result<()> {
        if ppv.is_null() {
            return Err(E_INVALIDARG.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };

        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() {
            return Err(E_INVALIDARG.into());
        }

        let processor = PluriKeysProcessor::create_com();
        let unk: IUnknown = processor.into_interface();
        unsafe { unk.query(riid, ppv).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            add_dll_ref();
        } else {
            release_dll_ref();
        }
        Ok(())
    }
}
