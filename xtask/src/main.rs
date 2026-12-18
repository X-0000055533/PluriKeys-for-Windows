// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const BUNDLED_FONTS: &[&str] = &[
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
    "OFL.txt",
];

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("xtask error: {msg}");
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
        "build-installer" => {
            let mut release = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--release" => release = true,
                    "-t" | "--target" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --target".to_string())?;
                        if !val.eq_ignore_ascii_case("msvc") {
                            return Err(format!(
                                "unsupported target '{val}' (only 'msvc' x64 + x86 is supported)"
                            ));
                        }
                        i += 1;
                    }
                    "-h" | "--help" => {
                        print_usage();
                        return Ok(());
                    }
                    other => return Err(format!("unknown option '{other}'")),
                }
                i += 1;
            }
            build_installer(release)
        }
        "package-installer" => package_installer(),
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
    eprintln!("PluriKeys-Windows build helper (x64 + x86 MSVC)");
    eprintln!("Usage:");
    eprintln!("  cargo xtask build-installer [--release] [--target msvc]");
    eprintln!("  cargo xtask package-installer");
}

fn cargo_build(pkg: &str, target: &str, release: bool) -> Result<(), String> {
    let mut cmd = Command::new("cargo");
    cmd.args(["build", "-p", pkg, "--target", target]);
    if release {
        cmd.arg("--release");
    }
    cmd.env(
        "RUSTFLAGS",
        "-Ctarget-feature=+crt-static -Ccontrol-flow-guard -Clink-arg=/CETCOMPAT",
    );
    let status = cmd
        .status()
        .map_err(|e| format!("failed to launch cargo for {pkg} ({target}): {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed for {pkg} ({target}): {status}"));
    }
    Ok(())
}

fn copy_file(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<(), String> {
    let src = src.as_ref();
    let dst = dst.as_ref();
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
    }
    fs::copy(src, dst).map_err(|e| {
        format!(
            "failed to copy {} -> {}: {e}",
            src.display(),
            dst.display()
        )
    })?;
    Ok(())
}

fn build_installer(release: bool) -> Result<(), String> {
    let profile = if release { "release" } else { "debug" };

    cargo_build("plurikeys_tip", "x86_64-pc-windows-msvc", release)?;
    cargo_build("plurikeys_tip", "i686-pc-windows-msvc", release)?;
    cargo_build("tsfreg", "x86_64-pc-windows-msvc", release)?;
    cargo_build("plurikeys_settings", "x86_64-pc-windows-msvc", release)?;

    let x64_dir = Path::new("target/x86_64-pc-windows-msvc").join(profile);
    let x86_dir = Path::new("target/i686-pc-windows-msvc").join(profile);

    copy_file(x64_dir.join("plurikeys_tip.dll"), "build/x64/plurikeys_tip.dll")?;
    copy_file(x86_dir.join("plurikeys_tip.dll"), "build/x86/plurikeys_tip.dll")?;
    copy_file(x64_dir.join("tsfreg.exe"), "build/tsfreg.exe")?;
    copy_file(
        x64_dir.join("plurikeys_settings.exe"),
        "build/plurikeys_settings.exe",
    )?;
    copy_file(
        x64_dir.join("plurikeys_settings.exe"),
        "build/x64/plurikeys_settings.exe",
    )?;

    fs::create_dir_all("build/fonts")
        .map_err(|e| format!("failed to create build/fonts: {e}"))?;
    for font in BUNDLED_FONTS {
        let src = Path::new("fonts").join(font);
        if src.is_file() {
            copy_file(&src, Path::new("build/fonts").join(font))?;
        }
    }
    Ok(())
}

fn find_iscc() -> Option<PathBuf> {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join("ISCC.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files (x86)\Inno Setup 6\ISCC.exe"),
        PathBuf::from(r"C:\Program Files\Inno Setup 6\ISCC.exe"),
        PathBuf::from(r"C:\Program Files\Inno Setup 7\ISCC.exe"),
        PathBuf::from(r"C:\Program Files (x86)\Inno Setup 7\ISCC.exe"),
    ];
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local_app).join("Programs");
        candidates.push(base.join("Inno Setup 6").join("ISCC.exe"));
        candidates.push(base.join("Inno Setup 7").join("ISCC.exe"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn package_installer() -> Result<(), String> {
    let mode = env::var("PLURIKEYS_INSTALLER")
        .unwrap_or_else(|_| "inno".to_string())
        .to_ascii_lowercase();

    if mode == "msi" {
        let status = Command::new("wix")
            .args([
                "build",
                "-acceptEula",
                "wix7",
                "-ext",
                "WixToolset.UI.wixext",
                "-arch",
                "x64",
                "-out",
                "build/PluriKeys-Windows.msi",
                "installer/plurikeys-tsf.wxs",
            ])
            .status()
            .map_err(|e| format!("failed to run wix: {e}"))?;
        if !status.success() {
            return Err(format!("wix build failed: {status}"));
        }
        return Ok(());
    }

    let iscc = find_iscc().ok_or_else(|| {
        "ISCC.exe not found. Install Inno Setup via: winget install JRSoftware.InnoSetup"
            .to_string()
    })?;
    let status = Command::new(&iscc)
        .arg("installer/plurikeys-setup.iss")
        .status()
        .map_err(|e| format!("failed to run {}: {e}", iscc.display()))?;
    if !status.success() {
        return Err(format!("ISCC.exe failed: {status}"));
    }
    Ok(())
}
