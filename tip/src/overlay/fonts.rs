// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! Private in-process DirectWrite font loader for bundled OFL fonts:
//! - `FiraGO` (Regular/Bold): primary Latin, Cyrillic (with Bulgarian `BGR` and
//!   Serbian `SRB` OpenType `locl` forms), Greek, digits, traditional curved 6/9
//!   quotes, and Thai Baht `฿`.
//! - `IBM Plex Sans TC` (Regular/Bold, CJK subset): contemporary printing glyphs
//!   for Traditional & shared CJK characters, CJK punctuation, and full Bopomofo.
//! - `Frex Sans GB` (Regular/Bold, Simplified-only subset): Simplified-only Hanzi
//!   matching the IBM Plex inktrap printing aesthetic.
//! - `IBM Plex Sans JP` (Regular/Bold, JP-only subset): full Japanese Kana and
//!   JP-only Shinjitai Kanji.
//! - `Noto Sans Supplement`, `Noto Sans Math`, `Noto Sans Symbols`,
//!   `Noto Sans Symbols 2`: full extended superscripts/subscripts, currencies,
//!   arrows, and mathematical/technical symbols.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use windows::Win32::{
    Graphics::DirectWrite::{
        DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_UNICODE_RANGE, IDWriteFactory1, IDWriteFactory2, IDWriteFactory3, IDWriteFactory5,
        IDWriteFontCollection, IDWriteFontCollection1, IDWriteFontFallback,
        IDWriteFontFallbackBuilder, IDWriteFontSetBuilder1,
    },
    System::LibraryLoader::GetModuleFileNameW,
};
use windows_core::{HSTRING, Interface, PCWSTR};

use crate::factory::module_hmodule;

const BUNDLED_FONT_FILES: &[&str] = &[
    "FiraGO-Regular.ttf",
    "FiraGO-SemiBold.ttf",
    "FiraGO-Bold.ttf",
    "IBMPlexSansTC-Regular.otf",
    "IBMPlexSansTC-SemiBold.otf",
    "IBMPlexSansTC-Bold.otf",
    "FrexSansGB-Regular.otf",
    "FrexSansGB-SemiBold.otf",
    "FrexSansGB-Bold.otf",
    "IBMPlexSansJP-Regular.otf",
    "IBMPlexSansJP-SemiBold.otf",
    "IBMPlexSansJP-Bold.otf",
    "NotoSans-Supplement.ttf",
    "NotoSansMath-Regular.ttf",
    "NotoSansSymbols-Regular.ttf",
    "NotoSansSymbols2-Regular.ttf",
];

pub(crate) struct BundledFontStack {
    pub(crate) collection: IDWriteFontCollection,
    pub(crate) fallback: IDWriteFontFallback,
    pub(crate) primary_family: &'static str,
}

impl BundledFontStack {
    pub(crate) fn load(factory: &IDWriteFactory1, locale: &str) -> Option<Self> {
        let fonts_dir = find_fonts_dir()?;
        Self::build(factory, &fonts_dir, locale).ok()
    }

    fn build(factory: &IDWriteFactory1, fonts_dir: &Path, locale: &str) -> Result<Self> {
        let factory5: IDWriteFactory5 = factory.cast()?;
        let factory3: IDWriteFactory3 = factory.cast()?;
        let factory2: IDWriteFactory2 = factory.cast()?;

        let builder: IDWriteFontSetBuilder1 = unsafe { factory5.CreateFontSetBuilder()? };
        let mut added = 0usize;
        for name in BUNDLED_FONT_FILES {
            let path = fonts_dir.join(name);
            if !path.is_file() {
                continue;
            }
            let hpath = HSTRING::from(path.as_os_str());
            if let Ok(font_file) = unsafe { factory.CreateFontFileReference(&hpath, None) }
                && unsafe { builder.AddFontFile(&font_file) }.is_ok()
            {
                added += 1;
            }
        }
        if added == 0 {
            anyhow::bail!("No bundled font files found in {}", fonts_dir.display());
        }

        let font_set = unsafe { builder.CreateFontSet()? };
        let collection1: IDWriteFontCollection1 =
            unsafe { factory3.CreateFontCollectionFromFontSet(&font_set)? };
        let collection: IDWriteFontCollection = collection1.cast()?;

        let is_ja = locale
            .replace('_', "-")
            .to_ascii_lowercase()
            .starts_with("ja");
        let family_names: Vec<HSTRING> = if is_ja {
            vec![
                HSTRING::from("FiraGO"),
                HSTRING::from("IBM Plex Sans JP"),
                HSTRING::from("IBM Plex Sans TC"),
                HSTRING::from("Frex Sans GB"),
                HSTRING::from("Noto Sans Supplement"),
                HSTRING::from("Noto Sans Math"),
                HSTRING::from("Noto Sans Symbols"),
                HSTRING::from("Noto Sans Symbols 2"),
            ]
        } else {
            vec![
                HSTRING::from("FiraGO"),
                HSTRING::from("IBM Plex Sans TC"),
                HSTRING::from("Frex Sans GB"),
                HSTRING::from("IBM Plex Sans JP"),
                HSTRING::from("Noto Sans Supplement"),
                HSTRING::from("Noto Sans Math"),
                HSTRING::from("Noto Sans Symbols"),
                HSTRING::from("Noto Sans Symbols 2"),
            ]
        };
        let family_ptrs: Vec<*const u16> = family_names.iter().map(|s| s.as_ptr()).collect();
        let ranges = [DWRITE_UNICODE_RANGE {
            first: 0x0000,
            last: 0x10_FFFF,
        }];

        let fb_builder: IDWriteFontFallbackBuilder =
            unsafe { factory2.CreateFontFallbackBuilder()? };
        unsafe {
            fb_builder.AddMapping(
                &ranges,
                &family_ptrs,
                &collection,
                PCWSTR::null(),
                PCWSTR::null(),
                1.0,
            )?;
            if let Ok(sys_fb) = factory2.GetSystemFontFallback() {
                let _ = fb_builder.AddMappings(&sys_fb);
            }
        }
        let fallback = unsafe { fb_builder.CreateFontFallback()? };

        Ok(Self {
            collection,
            fallback,
            primary_family: "FiraGO",
        })
    }
}

pub(crate) fn is_default_ui_family(family: &str) -> bool {
    let f = family.trim();
    f.is_empty()
        || f.eq_ignore_ascii_case("Segoe UI")
        || f.eq_ignore_ascii_case("Noto Sans")
        || f.eq_ignore_ascii_case("FiraGO")
        || f.eq_ignore_ascii_case("Fira Sans")
        || f.eq_ignore_ascii_case("PluriKeys Sans")
}

pub(crate) fn normalize_noto_weight(weight: DWRITE_FONT_WEIGHT) -> DWRITE_FONT_WEIGHT {
    if weight.0 >= 650 {
        DWRITE_FONT_WEIGHT_BOLD
    } else if weight.0 >= 550 {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    }
}

fn find_fonts_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let hmod = module_hmodule();
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(Some(hmod), &mut buf) } as usize;
    if len > 0 && len < buf.len() {
        let dll_path = PathBuf::from(OsString::from_wide(&buf[..len]));
        if let Some(dir) = dll_path.parent() {
            candidates.push(dir.join("fonts"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("fonts"));
            }
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("PluriKeys").join("fonts"));
    }
    candidates
        .into_iter()
        .find(|p| p.join("FiraGO-Regular.ttf").is_file() || p.join("IBMPlexSansTC-Regular.otf").is_file())
}
