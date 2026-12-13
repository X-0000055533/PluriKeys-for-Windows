// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

//! PluriKeys Windows TSF registration utility.
//!
//! Registers/unregisters the PluriKeys COM InprocServer32 entries (x64 + optional
//! x86 WOW6432Node), TSF language profile (`LANGID = 0x0804`), TSF capabilities
//! (including `SECUREMODE` for sandboxed hosts such as Adobe Acrobat Protected
//! Mode and `DISPLAYATTRIBUTEPROVIDER` for preedit underlines), AppContainer /
//! Restricted read-execute ACLs on the DLLs and `fonts/` directory, and active
//! TIP profile enablement via `input.dll`.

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
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIPCAP_COMLESS, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT, GUID_TFCAT_TIPCAP_SECUREMODE,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, GUID_TFCAT_TIPCAP_UIELEMENTENABLED, ITfCategoryMgr,
    ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, s, w};
use windows_registry::LOCAL_MACHINE;

const CLSID_PLURIKEYS_TIP: GUID = GUID::from_u128(0x6D3A8F12_4E7B_4C91_9A2D_1F8B5C3E7A01);
const PROFILE_GUID_PLURIKEYS: GUID = GUID::from_u128(0x7E4B9A23_5F8C_4DA2_AB3E_209C6D4F8B02);
const DISPLAY_NAME: &str = "PluriKeys";
const CLSID_STR: &str = "{6D3A8F12-4E7B-4C91-9A2D-1F8B5C3E7A01}";
const PROFILE_STR: &str = "{7E4B9A23-5F8C-4DA2-AB3E-209C6D4F8B02}";
const LANG_ID: u16 = 0x0804; // zh-CN (LANG_CHINESE | SUBLANG_CHINESE_SIMPLIFIED)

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
                    other => return Err(format!("unknown option '{other}'")),
                }
                i += 1;
            }
            let x64_dll = resolve_x64_dll(dll_path)?;
            let x86_dll = resolve_x86_dll(x86_dll_path, &x64_dll);
            cmd_register(&x64_dll, x86_dll.as_deref(), profile_only)
        }
        "unregister" => {
            let mut remove_com = false;
            for arg in args.iter().skip(1) {
                match arg.as_str() {
                    "--remove-com" => remove_com = true,
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            cmd_unregister(remove_com)
        }
        "enable" => cmd_toggle_tip(true),
        "disable" => cmd_toggle_tip(false),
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
    eprintln!("  tsfreg register [--profile-only] [--dll-path <PATH>] [--x86-dll-path <PATH>]");
    eprintln!("  tsfreg unregister [--remove-com]");
    eprintln!("  tsfreg enable");
    eprintln!("  tsfreg disable");
    eprintln!("  tsfreg status");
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
    let candidates = [
        exe_dir.join("x64").join("plurikeys_tip.dll"),
        exe_dir.join("plurikeys_tip.dll"),
        PathBuf::from("x64").join("plurikeys_tip.dll"),
        PathBuf::from("plurikeys_tip.dll"),
    ];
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
}

/// Grants read-execute ACLs to AppContainer (`*S-1-15-2-1`, `*S-1-15-2-2`) and
/// Restricted (`*S-1-5-12`, used by Adobe Acrobat Protected Mode) tokens on the
/// DLL file itself and any adjacent `fonts/` directory.
fn grant_sandbox_acls(dll_path: &Path) {
    let _ = Command::new("icacls")
        .arg(dll_path)
        .args([
            "/grant",
            "*S-1-5-12:(RX)",
            "*S-1-15-2-1:(RX)",
            "*S-1-15-2-2:(RX)",
            "/Q",
        ])
        .output();

    if let Some(dir) = dll_path.parent() {
        for fonts_dir in [
            Some(dir.join("fonts")),
            dir.parent().map(|p| p.join("fonts")),
        ]
        .into_iter()
        .flatten()
        {
            if fonts_dir.is_dir() {
                let _ = Command::new("icacls")
                    .arg(&fonts_dir)
                    .args([
                        "/grant",
                        "*S-1-5-12:(OI)(CI)(RX)",
                        "*S-1-15-2-1:(OI)(CI)(RX)",
                        "*S-1-15-2-2:(OI)(CI)(RX)",
                        "/T",
                        "/Q",
                    ])
                    .output();
            }
        }
    }
}

fn tip_descriptor() -> String {
    format!("0x{LANG_ID:04x}:{CLSID_STR}{PROFILE_STR}")
}

fn cmd_register(
    x64_dll: &Path,
    x86_dll: Option<&Path>,
    profile_only: bool,
) -> Result<(), String> {
    let _com = ComApartment::init()?;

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

    let desc_w: Vec<u16> = DISPLAY_NAME.encode_utf16().collect();
    let icon_w: Vec<u16> = x64_dll.to_string_lossy().encode_utf16().collect();

    unsafe {
        profiles
            .Register(&CLSID_PLURIKEYS_TIP)
            .map_err(|e| format!("ITfInputProcessorProfiles::Register failed: {e}"))?;
        profile_mgr
            .RegisterProfile(
                &CLSID_PLURIKEYS_TIP,
                LANG_ID,
                &PROFILE_GUID_PLURIKEYS,
                &desc_w,
                &icon_w,
                0,
                HKL::default(),
                0,
                true,
                0,
            )
            .map_err(|e| format!("RegisterProfile failed: {e}"))?;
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

    let _ = cmd_toggle_tip(true);
    println!("Registered PluriKeys TSF profile ({})", x64_dll.display());
    Ok(())
}

fn cmd_unregister(remove_com: bool) -> Result<(), String> {
    let _com = ComApartment::init()?;
    let _ = cmd_toggle_tip(false);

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
            let _ = unsafe {
                profile_mgr.UnregisterProfile(
                    &CLSID_PLURIKEYS_TIP,
                    LANG_ID,
                    &PROFILE_GUID_PLURIKEYS,
                    0,
                )
            };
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

fn cmd_toggle_tip(enable: bool) -> Result<(), String> {
    let hmod = unsafe {
        LoadLibraryExW(w!("input.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .map_err(|e| format!("failed to load input.dll from System32: {e}"))?
    };

    let result = (|| -> Result<(), String> {
        let desc = HSTRING::from(tip_descriptor());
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
                "InstallLayoutOrTip({}) returned FALSE",
                if enable { "enable" } else { "disable" }
            ));
        }
        Ok(())
    })();

    let _ = unsafe { FreeLibrary(hmod) };
    result?;

    println!(
        "{} PluriKeys TIP ({}).",
        if enable { "Enabled" } else { "Disabled" },
        tip_descriptor()
    );
    Ok(())
}

fn cmd_status() -> Result<(), String> {
    let key_path = format!(r"Software\Classes\CLSID\{CLSID_STR}\InprocServer32");
    match LOCAL_MACHINE.open(&key_path) {
        Ok(k) => {
            let dll = k.get_string("").unwrap_or_else(|_| "<missing>".to_string());
            println!("CLSID registered: {CLSID_STR}");
            println!("InprocServer32:   {dll}");
            println!("TIP descriptor:   {}", tip_descriptor());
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
