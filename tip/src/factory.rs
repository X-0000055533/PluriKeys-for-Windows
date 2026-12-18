// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! COM in-process DLL lifetime tracking, `IClassFactory` implementation, and
//! WOW64-aware installation directory discovery.

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, HINSTANCE, HMODULE};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleFileNameW,
    GetModuleHandleExW,
};
use windows_core::{BOOL, ComObject, GUID, IUnknown, Interface, PCWSTR, Ref, Result, implement, w};
use windows_registry::LOCAL_MACHINE;

use crate::fp_guard::com_guard;
use crate::processor::PluriKeysProcessor;

static MODULE_HINSTANCE: AtomicUsize = AtomicUsize::new(0);
static DLL_REF_COUNT: AtomicUsize = AtomicUsize::new(0);
static ASYNC_CALLBACK_COUNT: AtomicUsize = AtomicUsize::new(0);
static DLL_PINNED: AtomicBool = AtomicBool::new(false);

const HKEY_LOCAL_MACHINE_RAW: isize = -2147483646i32 as isize; // 0x80000002
const RRF_RT_REG_SZ: u32 = 0x0000_0002;
const RRF_SUBKEY_WOW6464KEY: u32 = 0x0001_0000;

windows_core::link!("advapi32.dll" "system" fn RegGetValueW(
    hkey: isize,
    lpsubkey: *const u16,
    lpvalue: *const u16,
    dwflags: u32,
    pdwtype: *mut u32,
    pvdata: *mut c_void,
    pcbdata: *mut u32
) -> i32);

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
    let _ = DLL_REF_COUNT.try_update(Ordering::Release, Ordering::Relaxed, |v| v.checked_sub(1));
}

pub(crate) fn add_async_callback_ref() {
    ASYNC_CALLBACK_COUNT.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn release_async_callback_ref() {
    ASYNC_CALLBACK_COUNT.fetch_sub(1, Ordering::Release);
}

/// Pins the TIP DLL in the host process once activated so aggressive COM
/// unloading (`CoFreeUnusedLibraries` in multi-document hosts such as Acrobat)
/// can never unmap code while async TSF edit sessions, Win32 timers, or overlay
/// window procedures are still in flight. Must NOT be called from `DllMain`.
pub(crate) fn pin_dll_module() {
    if DLL_PINNED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let mut pinned = HMODULE::default();
    let addr = pin_dll_module as *const () as *const u16;
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            PCWSTR(addr),
            &mut pinned,
        )
    }
    .is_ok();
    if !ok {
        DLL_PINNED.store(false, Ordering::Release);
    }
}

pub(crate) fn can_unload_now() -> bool {
    !DLL_PINNED.load(Ordering::Acquire)
        && DLL_REF_COUNT.load(Ordering::Acquire) == 0
        && ASYNC_CALLBACK_COUNT.load(Ordering::Acquire) == 0
}

fn push_unique_path(out: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !candidate.as_os_str().is_empty()
        && !out.iter().any(|existing| {
            existing
                .to_string_lossy()
                .eq_ignore_ascii_case(&candidate.to_string_lossy())
        })
    {
        out.push(candidate);
    }
}

/// Orders `ProgramFiles` root directories so 32-bit WOW64 processes always check
/// the native 64-bit `ProgramW6432\PluriKeys` directory (where `fonts/` and
/// `plurikeys_settings.exe` live) before `%ProgramFiles%` (which WOW64 redirects
/// to `Program Files (x86)`).
pub(crate) fn collect_program_files_roots(
    program_w6432: Option<&OsStr>,
    program_files: Option<&OsStr>,
    program_files_x86: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for val in [program_w6432, program_files, program_files_x86]
        .into_iter()
        .flatten()
    {
        if !val.is_empty() {
            push_unique_path(&mut out, PathBuf::from(val).join("PluriKeys"));
        }
    }
    out
}

fn read_hklm_64_sz(subkey: windows_core::PCWSTR, value: windows_core::PCWSTR) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut byte_len = (buf.len() * size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE_RAW,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast::<c_void>(),
            &mut byte_len,
        )
    };
    if status != 0 || byte_len < 2 {
        return None;
    }
    let u16_len = (byte_len as usize / 2).min(buf.len());
    let nul_pos = buf[..u16_len]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(u16_len);
    let text = OsString::from_wide(&buf[..nul_pos])
        .to_string_lossy()
        .trim()
        .to_string();
    (!text.is_empty()).then_some(text)
}

/// Returns ordered candidate PluriKeys installation root directories across both
/// 64-bit and 32-bit WOW64 processes, supporting default (`C:\Program Files\PluriKeys`),
/// custom user install directories (via `HKLM\Software\PluriKeys\InstallDir` and
/// 64-bit `CLSID\InprocServer32`), and local `build\x64` / `build\x86` layouts.
pub(crate) fn install_root_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();

    // 1. Loaded DLL directory and its parent (`build\x64` / `build\x86` -> `build`).
    let hmod = module_hmodule();
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(Some(hmod), &mut buf) } as usize;
    if len > 0 && len < buf.len() {
        let dll_path = PathBuf::from(OsString::from_wide(&buf[..len]));
        if let Some(dir) = dll_path.parent() {
            push_unique_path(&mut out, dir.to_path_buf());
            if let Some(parent) = dir.parent() {
                push_unique_path(&mut out, parent.to_path_buf());
            }
        }
    }

    // 2. Native registry view + explicit 64-bit HKLM view (handles custom install paths under WOW64).
    if let Ok(key) = LOCAL_MACHINE.open(r"Software\PluriKeys")
        && let Ok(dir) = key.get_string("InstallDir")
    {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            push_unique_path(&mut out, PathBuf::from(trimmed));
        }
    }
    if let Some(dir64) = read_hklm_64_sz(w!(r"Software\PluriKeys"), w!("InstallDir")) {
        push_unique_path(&mut out, PathBuf::from(dir64));
    }
    if let Some(dll64) = read_hklm_64_sz(
        w!(r"Software\Classes\CLSID\{6D3A8F12-4E7B-4C91-9A2D-1F8B5C3E7A01}\InprocServer32"),
        windows_core::PCWSTR::null(),
    ) && let Some(parent) = Path::new(&dll64).parent()
    {
        push_unique_path(&mut out, parent.to_path_buf());
    }

    // 3. WOW64-safe ProgramFiles environment fallbacks (`ProgramW6432` before `ProgramFiles`).
    let pw64 = std::env::var_os("ProgramW6432");
    let pf = std::env::var_os("ProgramFiles");
    let pfx86 = std::env::var_os("ProgramFiles(x86)");
    for root in collect_program_files_roots(pw64.as_deref(), pf.as_deref(), pfx86.as_deref()) {
        push_unique_path(&mut out, root);
    }

    out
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
        com_guard(|| {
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
        })
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        com_guard(|| {
            if lock.as_bool() {
                add_dll_ref();
            } else {
                release_dll_ref();
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_files_roots_prioritizes_program_w6432_and_deduplicates() {
        let roots = collect_program_files_roots(
            Some(OsStr::new(r"C:\Program Files")),
            Some(OsStr::new(r"C:\Program Files (x86)")),
            Some(OsStr::new(r"c:\program files (x86)")),
        );
        assert_eq!(
            roots,
            vec![
                PathBuf::from(r"C:\Program Files").join("PluriKeys"),
                PathBuf::from(r"C:\Program Files (x86)").join("PluriKeys"),
            ]
        );
    }
}
