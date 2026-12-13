// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! RAII floating-point environment guard.
//!
//! Legacy Win32 / Delphi host applications occasionally unmask SSE (`MXCSR`) or
//! x87 FPU exceptions or modify rounding modes on the UI thread. Entering Rust
//! and Direct2D layout code with non-default FP flags can raise floating-point
//! faults inside the host process. `FpGuard` resets the FP control state to
//! IEEE-754 masked defaults on entry and restores the host state on drop.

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
