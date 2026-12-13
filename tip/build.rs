// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    embed_resource::compile_for_everything("rc/PluriKeysTextService.rc", embed_resource::NONE)
        .manifest_optional()?;
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86") {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:DllGetClassObject=_DllGetClassObject@12");
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:DllCanUnloadNow=_DllCanUnloadNow@0");
    }
    Ok(())
}
