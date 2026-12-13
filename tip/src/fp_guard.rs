// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! RAII floating-point environment guard and `extern "system"` FFI panic barriers.
//!
//! Legacy Win32 / Delphi host applications occasionally unmask SSE (`MXCSR`) or
//! x87 FPU exceptions or modify rounding modes on the UI thread. Entering Rust
//! and Direct2D layout code with non-default FP flags can raise floating-point
//! faults inside the host process. `FpGuard` resets the FP control state to
//! IEEE-754 masked defaults on entry and restores the host state on drop.
//!
//! `com_guard` and `ffi_guard` combine `FpGuard` with `std::panic::catch_unwind`
//! so an unexpected panic inside Rust can never unwind across an `extern "system"`
//! COM vtable or Win32 callback boundary and crash the host application.

use std::panic::{AssertUnwindSafe, catch_unwind};

use windows::Win32::Foundation::E_FAIL;

pub(crate) struct FpGuard {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    saved_mxcsr: u32,
    #[cfg(target_arch = "x86")]
    saved_x87_cw: u16,
}

impl FpGuard {
    #[inline]
    pub(crate) fn enter() -> Self {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            let mut saved_mxcsr: u32 = 0;
            let default_mxcsr: u32 = 0x1F80;
            core::arch::asm!(
                "stmxcsr [{}]",
                "ldmxcsr [{}]",
                in(reg) &mut saved_mxcsr,
                in(reg) &default_mxcsr,
                options(nostack, preserves_flags)
            );
            Self { saved_mxcsr }
        }

        #[cfg(target_arch = "x86")]
        unsafe {
            let mut saved_mxcsr: u32 = 0;
            let default_mxcsr: u32 = 0x1F80;
            let mut saved_x87_cw: u16 = 0;
            let default_x87_cw: u16 = 0x027F;
            core::arch::asm!(
                "stmxcsr [{}]",
                "ldmxcsr [{}]",
                "fnstcw [{}]",
                "fldcw [{}]",
                in(reg) &mut saved_mxcsr,
                in(reg) &default_mxcsr,
                in(reg) &mut saved_x87_cw,
                in(reg) &default_x87_cw,
                options(nostack, preserves_flags)
            );
            Self {
                saved_mxcsr,
                saved_x87_cw,
            }
        }

        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            Self {}
        }
    }
}

impl Drop for FpGuard {
    #[inline]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            core::arch::asm!(
                "ldmxcsr [{}]",
                in(reg) &self.saved_mxcsr,
                options(nostack, preserves_flags)
            );
        }

        #[cfg(target_arch = "x86")]
        unsafe {
            core::arch::asm!(
                "ldmxcsr [{}]",
                "fldcw [{}]",
                in(reg) &self.saved_mxcsr,
                in(reg) &self.saved_x87_cw,
                options(nostack, preserves_flags)
            );
        }
    }
}

/// Executes a COM method body inside `FpGuard` + `catch_unwind`, converting any
/// Rust panic into `HRESULT = E_FAIL` while restoring host FPU/SSE flags.
#[inline]
pub(crate) fn com_guard<T, F>(f: F) -> windows_core::Result<T>
where
    F: FnOnce() -> windows_core::Result<T>,
{
    let _fp = FpGuard::enter();
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(_) => Err(E_FAIL.into()),
    }
}

/// Executes a raw `extern "system"` callback inside `FpGuard` + `catch_unwind`,
/// returning `on_panic` if a panic is caught while restoring host FPU/SSE flags.
#[inline]
pub(crate) fn ffi_guard<T, F>(on_panic: T, f: F) -> T
where
    F: FnOnce() -> T,
{
    let _fp = FpGuard::enter();
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(_) => on_panic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_guard_catches_panics_and_returns_e_fail() {
        let ok_res: windows_core::Result<u32> = com_guard(|| Ok(42));
        assert_eq!(ok_res.unwrap(), 42);

        let err_res: windows_core::Result<u32> = com_guard(|| panic!("simulated COM panic"));
        assert_eq!(err_res.unwrap_err().code(), E_FAIL);
    }

    #[test]
    fn ffi_guard_catches_panics_and_returns_fallback() {
        assert_eq!(ffi_guard(-1i32, || 7i32), 7);
        assert_eq!(
            ffi_guard(-1i32, || -> i32 { panic!("simulated FFI panic") }),
            -1
        );
    }
}
