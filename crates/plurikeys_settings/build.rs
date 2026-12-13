// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    embed_resource::compile_for_everything("rc/settings.rc", embed_resource::NONE)
        .manifest_optional()?;
    Ok(())
}
