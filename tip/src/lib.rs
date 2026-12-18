// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! PluriKeys Windows TSF Text Input Processor (`plurikeys_tip.dll`).

mod attributes;
mod factory;
mod fp_guard;
mod ids;
mod key_map;
mod langbar;
mod overlay;
mod processor;
mod session_ops;
mod tray_badge;
mod ui_element;

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, E_FAIL, E_INVALIDARG, HINSTANCE, S_FALSE, S_OK,
};
use windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface};

use crate::factory::{TipClassFactory, can_unload_now, pin_dll_module, set_module_handle};
use crate::fp_guard::ffi_guard;
use crate::ids::CLSID_PLURIKEYS_TIP;

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(
    hinst: HINSTANCE,
    reason: u32,
    _reserved: *const c_void,
) -> BOOL {
    catch_unwind(AssertUnwindSafe(|| {
        if reason == DLL_PROCESS_ATTACH {
            set_module_handle(hinst);
            let _ = unsafe { DisableThreadLibraryCalls(hinst.into()) };
        }
        // Never call user32 (UnregisterClassW) or acquire Rust Mutexes in
        // DLL_PROCESS_DETACH under the Windows Loader Lock; pin_dll_module()
        // prevents premature CoFreeUnusedLibraries unmapping safely.
        BOOL::from(true)
    }))
    .unwrap_or_else(|_| BOOL::from(false))
}

/// # Safety
/// `rclsid`, `riid`, and `ppv` must be null or valid pointers per the COM `DllGetClassObject` contract.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    ffi_guard(E_FAIL, || {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_INVALIDARG;
        }
        unsafe { *ppv = std::ptr::null_mut() };

        if unsafe { *rclsid } != CLSID_PLURIKEYS_TIP {
            return CLASS_E_CLASSNOTAVAILABLE;
        }

        pin_dll_module();
        let factory = TipClassFactory::create_com();
        let unk: IUnknown = factory.into_interface();
        unsafe { unk.query(riid, ppv) }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    ffi_guard(S_FALSE, || if can_unload_now() { S_OK } else { S_FALSE })
}
