// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

fn main() {
    embedinator::ResourceBuilder::from_env()
        .add_string("ProductName", "PluriKeys TSF Input Method")
        .add_string(
            "FileDescription",
            "TSF registration helper for PluriKeys",
        )
        .add_string("CompanyName", "PluriKeys Project")
        .add_string("LegalCopyright", "Copyright (c) 2026 PluriKeys Project (MIT)")
        .add_string("OriginalFilename", "tsfreg.exe")
        .finish();
}
