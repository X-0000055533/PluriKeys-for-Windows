// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! PluriKeys Windows TSF registration utility.
//!
//! Registers/unregisters the PluriKeys COM InprocServer32 entries (x64 + optional
//! x86 WOW6432Node), TSF language profile (mounts under the host's local CJK
//! LANGID on Chinese/Japanese/Korean systems and falls back to `0x0804` on
//! non-CJK systems as a preventive IME compatibility slot, or pinned via
//! `--langid`), TSF
//! capabilities (including `SECUREMODE` for sandboxed hosts such as Adobe Acrobat
//! Protected Mode and `DISPLAYATTRIBUTEPROVIDER` for preedit underlines),
//! AppContainer / Restricted read-execute ACLs on both x64 and x86 DLLs and
//! `fonts/`, and active TIP profile enablement via `input.dll`.

use std::env;
use std::fs;
use std::mem;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, HKL,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIPCAP_COMLESS, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT, GUID_TFCAT_TIPCAP_SECUREMODE,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, GUID_TFCAT_TIPCAP_UIELEMENTENABLED, ITfCategoryMgr,
    ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, s, w};
use windows_registry::LOCAL_MACHINE;

windows::core::link!("kernel32.dll" "system" fn GetUserDefaultUILanguage() -> u16);
windows::core::link!("kernel32.dll" "system" fn GetSystemDefaultUILanguage() -> u16);

const CLSID_PLURIKEYS_TIP: GUID = GUID::from_u128(0x6D3A8F12_4E7B_4C91_9A2D_1F8B5C3E7A01);
const PROFILE_GUID_PLURIKEYS: GUID = GUID::from_u128(0x7E4B9A23_5F8C_4DA2_AB3E_209C6D4F8B02);
const DISPLAY_NAME: &str = "PluriKeys";
const CLSID_STR: &str = "{6D3A8F12-4E7B-4C91-9A2D-1F8B5C3E7A01}";
const PROFILE_STR: &str = "{7E4B9A23-5F8C-4DA2-AB3E-209C6D4F8B02}";

const FALLBACK_LANG_EN_US: u16 = 0x0409;
/// Preventive compatibility fallback for non-CJK Windows environments:
/// East Asian (CJK) LANGIDs reliably activate full TSF composition pipelines.
const FALLBACK_COMPAT_LANG_ZH_CN: u16 = 0x0804;

const TIP_CATEGORIES: &[GUID] = &[
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_COMLESS,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
    GUID_TFCAT_TIPCAP_SECUREMODE,
];

const ILOT_UNINSTALL: u32 = 0x0000_0001;

type FnInstallLayoutOrTip = unsafe extern "system" fn(PCWSTR, u32) -> BOOL;
type FnInstallLayoutOrTipUserReg =
    unsafe extern "system" fn(PCWSTR, PCWSTR, PCWSTR, PCWSTR, u32) -> BOOL;

struct ComApartment;

impl ComApartment {
    fn init() -> Result<Self, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|e| format!("CoInitializeEx failed: {e}"))?;
        }
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tsfreg error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return Err("missing subcommand".to_string());
    };

    match cmd {
        "register" => {
            let mut profile_only = false;
            let mut dll_path: Option<PathBuf> = None;
            let mut x86_dll_path: Option<PathBuf> = None;
            let mut explicit_lang: Option<u16> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--profile-only" => profile_only = true,
                    "--dll-path" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --dll-path".to_string())?;
                        dll_path = Some(PathBuf::from(val));
                        i += 1;
                    }
                    "--x86-dll-path" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --x86-dll-path".to_string())?;
                        x86_dll_path = Some(PathBuf::from(val));
                        i += 1;
                    }
                    "--langid" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --langid".to_string())?;
                        explicit_lang = Some(parse_lang_id(val)?);
                        i += 1;
                    }
                    other => return Err(format!("unknown option '{other}'")),
                }
                i += 1;
            }
            let x64_dll = resolve_x64_dll(dll_path)?;
            let x86_dll = resolve_x86_dll(x86_dll_path, &x64_dll);
            let lang_id = explicit_lang.unwrap_or_else(detect_host_lang_id);
            cmd_register(&x64_dll, x86_dll.as_deref(), profile_only, lang_id)
        }
        "unregister" => {
            let mut remove_com = false;
            let mut explicit_lang: Option<u16> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--remove-com" => remove_com = true,
                    "--langid" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --langid".to_string())?;
                        explicit_lang = Some(parse_lang_id(val)?);
                        i += 1;
                    }
                    other => return Err(format!("unknown option '{other}'")),
                }
                i += 1;
            }
            cmd_unregister(remove_com, explicit_lang)
        }
        "enable" | "disable" => {
            let enable = cmd == "enable";
            let mut explicit_lang: Option<u16> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--langid" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --langid".to_string())?;
                        explicit_lang = Some(parse_lang_id(val)?);
                        i += 1;
                    }
                    other => return Err(format!("unknown option '{other}'")),
                }
                i += 1;
            }
            let lang_id = explicit_lang
                .or_else(read_stored_lang_id)
                .unwrap_or_else(detect_host_lang_id);
            cmd_toggle_tip(enable, lang_id)
        }
        "status" => cmd_status(),
        "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        other => {
            print_usage();
            Err(format!("unknown subcommand '{other}'"))
        }
    }
}

fn print_usage() {
    eprintln!("PluriKeys TSF registration helper");
    eprintln!("Usage:");
    eprintln!(
        "  tsfreg register [--profile-only] [--dll-path <PATH>] [--x86-dll-path <PATH>] [--langid <HEX|BCP47>]"
    );
    eprintln!("  tsfreg unregister [--remove-com] [--langid <HEX|BCP47>]");
    eprintln!("  tsfreg enable [--langid <HEX|BCP47>]");
    eprintln!("  tsfreg disable [--langid <HEX|BCP47>]");
    eprintln!("  tsfreg status");
}

fn is_usable_lang_id(lang: u16) -> bool {
    // Reject 0, transient/custom unspecified locales (0x0C00, 0x1000), and neutral sublangs (primary == 0).
    lang != 0 && lang != 0x0C00 && lang != 0x1000 && (lang & 0x03FF) != 0
}

fn is_cjk_lang_id(lang: u16) -> bool {
    // Primary LANGID: 0x04 = Chinese, 0x11 = Japanese, 0x12 = Korean.
    is_usable_lang_id(lang) && matches!(lang & 0x03FF, 0x0004 | 0x0011 | 0x0012)
}

/// Parses a Windows `LANGID` from hex (`0x0409`), decimal (`1033`), or common BCP-47 tags.
fn parse_lang_id(raw: &str) -> Result<u16, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("empty --langid value".to_string());
    }
    let normalized = s.replace('_', "-").to_ascii_lowercase();
    let named = match normalized.as_str() {
        "en" | "en-us" => Some(0x0409),
        "en-gb" => Some(0x0809),
        "zh" | "zh-cn" | "zh-hans" => Some(0x0804),
        "zh-tw" | "zh-hant" => Some(0x0404),
        "zh-hk" => Some(0x0C04),
        "de" | "de-de" => Some(0x0407),
        "de-at" => Some(0x0C07),
        "de-ch" => Some(0x0807),
        "fr" | "fr-fr" => Some(0x040C),
        "fr-ca" => Some(0x0C0C),
        "es" | "es-es" => Some(0x0C0A),
        "es-mx" | "es-419" => Some(0x080A),
        "it" | "it-it" => Some(0x0410),
        "nl" | "nl-nl" => Some(0x0413),
        "pt-br" => Some(0x0416),
        "pt" | "pt-pt" => Some(0x0816),
        "pl" | "pl-pl" => Some(0x0415),
        "cs" | "cs-cz" => Some(0x0405),
        "sk" | "sk-sk" => Some(0x041B),
        "hu" | "hu-hu" => Some(0x040E),
        "ro" | "ro-ro" => Some(0x0418),
        "hr" | "hr-hr" => Some(0x041A),
        "sl" | "sl-si" => Some(0x0424),
        "sr-latn" | "sr-latn-rs" => Some(0x241A),
        "sr-cyrl" | "sr-cyrl-rs" => Some(0x281A),
        "bg" | "bg-bg" => Some(0x0402),
        "ru" | "ru-ru" => Some(0x0419),
        "uk" | "uk-ua" => Some(0x0422),
        "be" | "be-by" => Some(0x0423),
        "da" | "da-dk" => Some(0x0406),
        "nb" | "no" | "nb-no" => Some(0x0414),
        "sv" | "sv-se" => Some(0x041D),
        "fi" | "fi-fi" => Some(0x040B),
        "is" | "is-is" => Some(0x040F),
        "et" | "et-ee" => Some(0x0425),
        "lv" | "lv-lv" => Some(0x0426),
        "lt" | "lt-lt" => Some(0x0427),
        "ja" | "ja-jp" => Some(0x0411),
        "ko" | "ko-kr" => Some(0x0412),
        _ => None,
    };
    if let Some(id) = named {
        return Ok(id);
    }

    let parsed = if let Some(hex) = normalized.strip_prefix("0x") {
        u16::from_str_radix(hex, 16)
            .map_err(|e| format!("invalid hex --langid '{raw}': {e}"))?
    } else if normalized.starts_with('0')
        || normalized.chars().any(|c| matches!(c, 'a'..='f'))
    {
        // Zero-padded Windows LANGID/KLID strings (e.g. "0804", "0409") and hex digits a..f are hex.
        u16::from_str_radix(&normalized, 16).map_err(|_| {
            format!("unrecognized --langid '{raw}' (use hex like 0x0409 or tag like en-US)")
        })?
    } else if normalized.chars().all(|c| c.is_ascii_digit()) {
        normalized
            .parse::<u16>()
            .map_err(|e| format!("invalid decimal --langid '{raw}': {e}"))?
    } else {
        return Err(format!(
            "unrecognized --langid '{raw}' (use hex like 0x0409 or tag like en-US)"
        ));
    };

    if !is_usable_lang_id(parsed) {
        return Err(format!("--langid 0x{parsed:04x} is not a usable Windows LANGID"));
    }
    Ok(parsed)
}

/// Conditional CJK-first selection rule for the host TSF `LANGID`:
/// 1. If the host environment is CJK (user UI language, active keyboard layout,
///    installed keyboard layouts, or system UI language is Chinese/Japanese/Korean),
///    mount directly under that local CJK `LANGID` (avoiding stray `zh-CN` entries on
///    `zh-TW`, `zh-HK`, `ja-JP`, or `ko-KR` systems while keeping full CJK IME support).
/// 2. Otherwise (non-CJK environment such as `en-US` or European locales), fall back
///    to `0x0804` (`zh-CN`) as a preventive TSF IME compatibility slot.
fn choose_preferred_lang_id(
    user_ui_lang: u16,
    system_ui_lang: u16,
    active_hkl_lang: u16,
    hkl_langs: &[u16],
) -> u16 {
    if is_cjk_lang_id(user_ui_lang) {
        return user_ui_lang;
    }
    if is_cjk_lang_id(active_hkl_lang) {
        return active_hkl_lang;
    }
    if let Some(&cjk) = hkl_langs.iter().find(|&&id| is_cjk_lang_id(id)) {
        return cjk;
    }
    if is_cjk_lang_id(system_ui_lang) {
        return system_ui_lang;
    }
    FALLBACK_COMPAT_LANG_ZH_CN
}

fn detect_host_lang_id() -> u16 {
    let user_ui = unsafe { GetUserDefaultUILanguage() };
    let sys_ui = unsafe { GetSystemDefaultUILanguage() };
    let active_hkl = unsafe { GetKeyboardLayout(0) };
    let active_lang = (active_hkl.0 as usize & 0xFFFF) as u16;

    let mut hkl_langs = Vec::new();
    let count = unsafe { GetKeyboardLayoutList(None) };
    if count > 0 {
        let mut hkls = vec![HKL::default(); count as usize];
        let got = unsafe { GetKeyboardLayoutList(Some(&mut hkls)) };
        for h in hkls.into_iter().take(got.max(0) as usize) {
            let lid = (h.0 as usize & 0xFFFF) as u16;
            if is_usable_lang_id(lid) && !hkl_langs.contains(&lid) {
                hkl_langs.push(lid);
            }
        }
    }

    choose_preferred_lang_id(user_ui, sys_ui, active_lang, &hkl_langs)
}

fn read_stored_lang_id() -> Option<u16> {
    let key = LOCAL_MACHINE.open(r"Software\PluriKeys").ok()?;
    if let Ok(val) = key.get_u32("RegisteredLangId") {
        let id = (val & 0xFFFF) as u16;
        if is_usable_lang_id(id) {
            return Some(id);
        }
    }
    None
}

fn store_install_metadata(x64_dll: &Path, lang_id: u16) {
    let install_dir = x64_dll
        .parent()
        .map(|p| {
            if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("x64")) {
                p.parent().unwrap_or(p)
            } else {
                p
            }
        })
        .map(|p| p.to_string_lossy().into_owned());

    for subkey in [r"Software\PluriKeys", r"Software\WOW6432Node\PluriKeys"] {
        if let Ok(key) = LOCAL_MACHINE.create(subkey) {
            let _ = key.set_u32("RegisteredLangId", lang_id as u32);
            if let Some(ref dir) = install_dir {
                let _ = key.set_string("InstallDir", dir);
            }
        }
    }
}

/// Strips the Win32 extended-length `\\?\` prefix returned by `fs::canonicalize`,
/// which breaks COM InprocServer32 loading in some legacy Win32/TSF hosts.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn canonicalize_clean(path: &Path) -> Result<PathBuf, String> {
    let canon = fs::canonicalize(path)
        .map_err(|e| format!("DLL not found at {}: {e}", path.display()))?;
    Ok(strip_verbatim_prefix(&canon))
}

fn resolve_x64_dll(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        return canonicalize_clean(&p);
    }
    let exe = env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let exe_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let mut candidates = vec![
        exe_dir.join("x64").join("plurikeys_tip.dll"),
        exe_dir.join("plurikeys_tip.dll"),
        PathBuf::from("x64").join("plurikeys_tip.dll"),
        PathBuf::from("plurikeys_tip.dll"),
    ];
    if let Some(pw64) = env::var_os("ProgramW6432") {
        candidates.push(PathBuf::from(pw64).join("PluriKeys").join("plurikeys_tip.dll"));
    }
    if let Some(pf) = env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("PluriKeys").join("plurikeys_tip.dll"));
    }
    for c in candidates {
        if c.is_file() {
            return canonicalize_clean(&c);
        }
    }
    Err("could not locate x64 plurikeys_tip.dll; pass --dll-path explicitly".to_string())
}

fn resolve_x86_dll(explicit: Option<PathBuf>, x64_dll: &Path) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return p.is_file().then(|| canonicalize_clean(&p).ok()).flatten();
    }
    let mut candidates = Vec::new();
    if let Some(parent) = x64_dll.parent() {
        // e.g. .../x64/plurikeys_tip.dll -> .../x86/plurikeys_tip.dll
        if parent
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("x64"))
            && let Some(grand) = parent.parent()
        {
            candidates.push(grand.join("x86").join("plurikeys_tip.dll"));
        }
        candidates.push(parent.join("x86").join("plurikeys_tip.dll"));
    }
    if let Ok(exe) = env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("x86").join("plurikeys_tip.dll"));
    }
    let wow_reg = format!(r"Software\WOW6432Node\Classes\CLSID\{CLSID_STR}\InprocServer32");
    if let Ok(k) = LOCAL_MACHINE.open(&wow_reg)
        && let Ok(reg_dll) = k.get_string("")
    {
        let trimmed = reg_dll.trim();
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed));
        }
    }
    if let Some(pfx86) = env::var_os("ProgramFiles(x86)") {
        candidates.push(
            PathBuf::from(pfx86)
                .join("PluriKeys")
                .join("plurikeys_tip.dll"),
        );
    }
    for c in candidates {
        if c.is_file()
            && let Ok(clean) = canonicalize_clean(&c)
        {
            return Some(clean);
        }
    }
    None
}

fn write_clsid_entry(subkey: &str, dll_path: &Path) -> Result<(), String> {
    let dll_str = dll_path.to_string_lossy();
    let clsid_key = LOCAL_MACHINE
        .create(subkey)
        .map_err(|e| format!("failed to create {subkey}: {e}"))?;
    clsid_key
        .set_string("", DISPLAY_NAME)
        .map_err(|e| format!("failed to set CLSID description: {e}"))?;

    let inproc = clsid_key
        .create("InprocServer32")
        .map_err(|e| format!("failed to create InprocServer32 key: {e}"))?;
    inproc
        .set_string("", dll_str.as_ref())
        .map_err(|e| format!("failed to set InprocServer32 path: {e}"))?;
    inproc
        .set_string("ThreadingModel", "Apartment")
        .map_err(|e| format!("failed to set ThreadingModel: {e}"))?;
    Ok(())
}

fn write_com_registration(x64_dll: &Path, x86_dll: Option<&Path>) -> Result<(), String> {
    write_clsid_entry(&format!(r"Software\Classes\CLSID\{CLSID_STR}"), x64_dll)?;
    if let Some(x86) = x86_dll {
        write_clsid_entry(
            &format!(r"Software\WOW6432Node\Classes\CLSID\{CLSID_STR}"),
            x86,
        )?;
        println!(
            "Registered x86 COM DLL (WOW6432Node): {}",
            x86.display()
        );
    }
    Ok(())
}

fn remove_com_registration() {
    let _ = LOCAL_MACHINE.remove_tree(format!(r"Software\Classes\CLSID\{CLSID_STR}"));
    let _ = LOCAL_MACHINE.remove_tree(format!(r"Software\WOW6432Node\Classes\CLSID\{CLSID_STR}"));
    let _ = LOCAL_MACHINE.remove_tree(r"Software\PluriKeys");
    let _ = LOCAL_MACHINE.remove_tree(r"Software\WOW6432Node\PluriKeys");
}

/// Grants read-execute ACLs to AppContainer (`*S-1-15-2-1`, `*S-1-15-2-2`) and
/// Restricted (`*S-1-5-12`, used by Adobe Acrobat Protected Mode) tokens on the
/// DLL file itself, its dedicated `PluriKeys` folder, and any adjacent `fonts/` directory.
fn run_icacls(target: &Path, args: &[&str]) {
    match Command::new("icacls").arg(target).args(args).output() {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            eprintln!(
                "Warning: icacls failed for {} (exit {:?}): {}",
                target.display(),
                out.status.code(),
                stderr.trim()
            );
        }
        Err(err) => {
            eprintln!(
                "Warning: failed to run icacls for {}: {}",
                target.display(),
                err
            );
        }
    }
}

fn grant_sandbox_acls(dll_path: &Path) {
    const RX_ARGS: &[&str] = &[
        "/grant",
        "*S-1-5-12:(RX)",
        "*S-1-15-2-1:(RX)",
        "*S-1-15-2-2:(RX)",
        "/Q",
    ];
    const FONTS_RX_ARGS: &[&str] = &[
        "/grant",
        "*S-1-5-12:(OI)(CI)(RX)",
        "*S-1-15-2-1:(OI)(CI)(RX)",
        "*S-1-15-2-2:(OI)(CI)(RX)",
        "/T",
        "/Q",
    ];

    run_icacls(dll_path, RX_ARGS);

    if let Some(dir) = dll_path.parent() {
        if dir.file_name().is_some_and(|n| {
            n.eq_ignore_ascii_case("PluriKeys")
                || n.eq_ignore_ascii_case("x64")
                || n.eq_ignore_ascii_case("x86")
        }) {
            run_icacls(dir, RX_ARGS);
        }

        for fonts_dir in [
            Some(dir.join("fonts")),
            dir.parent().map(|p| p.join("fonts")),
        ]
        .into_iter()
        .flatten()
        {
            if fonts_dir.is_dir() {
                run_icacls(&fonts_dir, FONTS_RX_ARGS);
            }
        }
    }
}

fn tip_descriptor_for(lang_id: u16) -> String {
    format!("0x{lang_id:04x}:{CLSID_STR}{PROFILE_STR}")
}

fn cmd_register(
    x64_dll: &Path,
    x86_dll: Option<&Path>,
    profile_only: bool,
    lang_id: u16,
) -> Result<(), String> {
    let _com = ComApartment::init()?;

    let previous_lang = read_stored_lang_id();

    grant_sandbox_acls(x64_dll);
    if let Some(x86) = x86_dll {
        grant_sandbox_acls(x86);
    }
    if !profile_only {
        write_com_registration(x64_dll, x86_dll)?;
    }

    let profiles: ITfInputProcessorProfiles = unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(ITfInputProcessorProfiles) failed: {e}"))?
    };
    let profile_mgr: ITfInputProcessorProfileMgr = profiles
        .cast()
        .map_err(|e| format!("QueryInterface(ITfInputProcessorProfileMgr) failed: {e}"))?;

    // Clean up any superseded profile LANGID from earlier versions.
    let mut stale_langs = Vec::new();
    for candidate in [
        previous_lang,
        Some(FALLBACK_COMPAT_LANG_ZH_CN),
        Some(FALLBACK_LANG_EN_US),
    ]
    .into_iter()
    .flatten()
    {
        if candidate != lang_id && !stale_langs.contains(&candidate) {
            stale_langs.push(candidate);
        }
    }
    for stale in stale_langs {
        let _ = cmd_toggle_tip(false, stale);
        let _ = unsafe {
            profile_mgr.UnregisterProfile(
                &CLSID_PLURIKEYS_TIP,
                stale,
                &PROFILE_GUID_PLURIKEYS,
                0,
            )
        };
    }

    let desc_w: Vec<u16> = DISPLAY_NAME.encode_utf16().collect();
    let icon_w: Vec<u16> = x64_dll.to_string_lossy().encode_utf16().collect();

    unsafe {
        profiles
            .Register(&CLSID_PLURIKEYS_TIP)
            .map_err(|e| format!("ITfInputProcessorProfiles::Register failed: {e}"))?;
        profile_mgr
            .RegisterProfile(
                &CLSID_PLURIKEYS_TIP,
                lang_id,
                &PROFILE_GUID_PLURIKEYS,
                &desc_w,
                &icon_w,
                0,
                HKL::default(),
                0,
                true,
                0,
            )
            .map_err(|e| format!("RegisterProfile(0x{lang_id:04x}) failed: {e}"))?;
    }

    let cat_mgr: ITfCategoryMgr = unsafe {
        CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(ITfCategoryMgr) failed: {e}"))?
    };
    for cat in TIP_CATEGORIES {
        unsafe {
            cat_mgr
                .RegisterCategory(&CLSID_PLURIKEYS_TIP, cat, &CLSID_PLURIKEYS_TIP)
                .map_err(|e| format!("RegisterCategory({cat:?}) failed: {e}"))?;
        }
    }

    store_install_metadata(x64_dll, lang_id);
    if let Err(err) = cmd_toggle_tip(true, lang_id) {
        eprintln!("Warning: profile registered but auto-enable failed: {err}");
    }
    println!(
        "Registered PluriKeys TSF profile (LANGID=0x{lang_id:04x}, x64={}, x86={})",
        x64_dll.display(),
        x86_dll
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<none>".to_string())
    );
    Ok(())
}

fn cmd_unregister(remove_com: bool, explicit_lang: Option<u16>) -> Result<(), String> {
    let _com = ComApartment::init()?;

    let mut langs_to_clean = Vec::new();
    for candidate in [
        explicit_lang,
        read_stored_lang_id(),
        Some(detect_host_lang_id()),
        Some(FALLBACK_COMPAT_LANG_ZH_CN),
        Some(FALLBACK_LANG_EN_US),
    ]
    .into_iter()
    .flatten()
    {
        if !langs_to_clean.contains(&candidate) {
            langs_to_clean.push(candidate);
        }
    }

    for &lid in &langs_to_clean {
        let _ = cmd_toggle_tip(false, lid);
    }

    if let Ok(cat_mgr) = unsafe {
        CoCreateInstance::<_, ITfCategoryMgr>(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
    } {
        for cat in TIP_CATEGORIES {
            let _ = unsafe {
                cat_mgr.UnregisterCategory(&CLSID_PLURIKEYS_TIP, cat, &CLSID_PLURIKEYS_TIP)
            };
        }
    }

    if let Ok(profiles) = unsafe {
        CoCreateInstance::<_, ITfInputProcessorProfiles>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
    } {
        if let Ok(profile_mgr) = profiles.cast::<ITfInputProcessorProfileMgr>() {
            for &lid in &langs_to_clean {
                let _ = unsafe {
                    profile_mgr.UnregisterProfile(
                        &CLSID_PLURIKEYS_TIP,
                        lid,
                        &PROFILE_GUID_PLURIKEYS,
                        0,
                    )
                };
            }
        }
        let _ = unsafe { profiles.Unregister(&CLSID_PLURIKEYS_TIP) };
    }

    if remove_com {
        remove_com_registration();
        println!("Removed HKLM COM registrations (x64 + WOW6432Node).");
    }
    println!("Unregistered PluriKeys TSF profile.");
    Ok(())
}

fn cmd_toggle_tip(enable: bool, lang_id: u16) -> Result<(), String> {
    let hmod = unsafe {
        LoadLibraryExW(w!("input.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .map_err(|e| format!("failed to load input.dll from System32: {e}"))?
    };

    let descriptor = tip_descriptor_for(lang_id);
    let result = (|| -> Result<(), String> {
        let desc = HSTRING::from(&descriptor);
        let flags = if enable { 0 } else { ILOT_UNINSTALL };

        let proc_ptr = unsafe { GetProcAddress(hmod, s!("InstallLayoutOrTip")) }
            .ok_or_else(|| "InstallLayoutOrTip export not found in input.dll".to_string())?;
        let install_fn: FnInstallLayoutOrTip = unsafe { mem::transmute(proc_ptr) };

        let ok = unsafe { install_fn(PCWSTR(desc.as_ptr()), flags) }.as_bool();

        if let Some(user_reg_ptr) = unsafe { GetProcAddress(hmod, s!("InstallLayoutOrTipUserReg")) }
        {
            let user_reg_fn: FnInstallLayoutOrTipUserReg =
                unsafe { mem::transmute(user_reg_ptr) };
            let _ = unsafe {
                user_reg_fn(
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR(desc.as_ptr()),
                    flags,
                )
            };
        }

        if !ok {
            return Err(format!(
                "InstallLayoutOrTip({}, {}) returned FALSE",
                if enable { "enable" } else { "disable" },
                descriptor
            ));
        }
        Ok(())
    })();

    let _ = unsafe { FreeLibrary(hmod) };
    result?;

    println!(
        "{} PluriKeys TIP ({}).",
        if enable { "Enabled" } else { "Disabled" },
        descriptor
    );
    Ok(())
}

fn cmd_status() -> Result<(), String> {
    let lang_id = read_stored_lang_id().unwrap_or_else(detect_host_lang_id);
    let key_path = format!(r"Software\Classes\CLSID\{CLSID_STR}\InprocServer32");
    match LOCAL_MACHINE.open(&key_path) {
        Ok(k) => {
            let dll = k.get_string("").unwrap_or_else(|_| "<missing>".to_string());
            println!("CLSID registered: {CLSID_STR}");
            println!("InprocServer32:   {dll}");
            println!("Active LANGID:    0x{lang_id:04x}");
            println!("TIP descriptor:   {}", tip_descriptor_for(lang_id));
        }
        Err(_) => {
            println!("PluriKeys CLSID is not registered.");
        }
    }
    let wow_path = format!(r"Software\WOW6432Node\Classes\CLSID\{CLSID_STR}\InprocServer32");
    if let Ok(k) = LOCAL_MACHINE.open(&wow_path) {
        let dll = k.get_string("").unwrap_or_else(|_| "<missing>".to_string());
        println!("WOW6432Node:      {dll}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lang_id_accepts_hex_decimal_and_bcp47() {
        assert_eq!(parse_lang_id("0x0409").unwrap(), 0x0409);
        assert_eq!(parse_lang_id("0804").unwrap(), 0x0804);
        assert_eq!(parse_lang_id("040c").unwrap(), 0x040C);
        assert_eq!(parse_lang_id("1033").unwrap(), 0x0409);
        assert_eq!(parse_lang_id("2052").unwrap(), 0x0804);
        assert_eq!(parse_lang_id("en-US").unwrap(), 0x0409);
        assert_eq!(parse_lang_id("zh-CN").unwrap(), 0x0804);
        assert_eq!(parse_lang_id("zh-TW").unwrap(), 0x0404);
        assert_eq!(parse_lang_id("de-DE").unwrap(), 0x0407);
        assert!(parse_lang_id("0x0000").is_err());
    }

    #[test]
    fn choose_preferred_lang_id_uses_local_cjk_or_preventive_zh_cn_fallback() {
        // Simplified Chinese Windows -> 0x0804.
        assert_eq!(
            choose_preferred_lang_id(0x0804, 0x0804, 0x0804, &[0x0804]),
            0x0804
        );
        // Traditional Chinese Windows (zh-TW) even while active HKL is en-US -> stays 0x0404.
        assert_eq!(
            choose_preferred_lang_id(0x0404, 0x0404, 0x0409, &[0x0409, 0x0404]),
            0x0404
        );
        // Japanese Windows (ja-JP) -> mounts under 0x0411.
        assert_eq!(
            choose_preferred_lang_id(0x0411, 0x0411, 0x0411, &[0x0411]),
            0x0411
        );
        // English UI Windows with Korean keyboard installed -> mounts under 0x0412.
        assert_eq!(
            choose_preferred_lang_id(0x0409, 0x0409, 0x0409, &[0x0409, 0x0412]),
            0x0412
        );
        // Pure non-CJK Windows (en-US / de-DE) -> preventive 0x0804 compatibility fallback.
        assert_eq!(
            choose_preferred_lang_id(0x0409, 0x0409, 0x0409, &[0x0409]),
            0x0804
        );
        assert_eq!(
            choose_preferred_lang_id(0x0407, 0x0407, 0x040C, &[0x040C, 0x0409]),
            0x0804
        );
    }

    #[test]
    fn strip_verbatim_prefix_removes_extended_path_marker() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Program Files\PluriKeys\plurikeys_tip.dll")),
            PathBuf::from(r"C:\Program Files\PluriKeys\plurikeys_tip.dll")
        );
    }
}
