# Third-Party Notices

PluriKeys for Windows is licensed under the MIT License (see [LICENSE](https:///gemini/official/search?q=LICENSE)).  
This file lists third-party assets, standards, and technical references associated with this repository and its distributed installer.

---

## 1. Bundled Fonts (Distributed in `fonts/` and the Windows Installer)

All bundled fonts are loaded privately in-process via DirectWrite without modifying Windows system fonts, and are redistributed under the **SIL Open Font License, Version 1.1 (OFL-1.1)** (see [fonts/OFL.txt](https:///gemini/official/search?q=fonts%2FOFL.txt)):

- **FiraGO** (`FiraGO-Regular.ttf`, `FiraGO-SemiBold.ttf`, `FiraGO-Bold.ttf`)  
  Copyright (c) 2018 bBox Type GmbH  
  License: SIL OFL 1.1  
  Source: https://github.com/bBoxType/FiraGO

- **IBM Plex Sans TC & IBM Plex Sans JP** (`IBMPlexSansTC-*.otf`, `IBMPlexSansJP-*.otf`; CJK subsets)  
  Copyright (c) 2017–2025 IBM Corp.  
  License: SIL OFL 1.1  
  Source: https://github.com/IBM/plex

- **Frex Sans GB** (`FrexSansGB-*.otf`; Simplified-only CJK subset)  
  Copyright (c) 2025 The Frex Sans Project Authors  
  License: SIL OFL 1.1  
  Source: https://github.com/maoken-fonts/frex-sans

- **Google Noto Sans** (`NotoSans-Supplement.ttf`, `NotoSansMath-Regular.ttf`, `NotoSansSymbols-Regular.ttf`, `NotoSansSymbols2-Regular.ttf`)  
  Copyright (c) Google LLC  
  License: SIL OFL 1.1  
  Source: https://github.com/notofonts

---

## 2. Rust Crate Dependencies (Statically Linked at Build Time)

The Windows binaries link against open-source Rust crates declared in `Cargo.toml` and `Cargo.lock` (including `windows`, `windows-core`, `windows-numerics`, `windows-registry`, `serde`, `serde_json`, `toml`, `anyhow`, and `embed-resource`). All direct dependencies are dual-licensed under **MIT / Apache-2.0**.

---

## 3. Linguistic Standards & Data References

- **Unicode Standard & Unicode CLDR** — Character names, script/orthography conventions, and locale naming conventions follow publicly published Unicode / CLDR standards (Unicode License v3, https://www.unicode.org/license.txt).
- **Official National Transliteration Standards** — Cyrillic transliteration schemes (including Russian, Ukrainian KMU-55, Belarusian, Serbian, and Bulgarian) follow publicly available national and international standards.

---

## 4. Technical & Design Acknowledgements (Not Incorporated as Code or Runtime Dependencies)

The following open-source projects were consulted strictly as public design or architectural references during research and development. **None of them are runtime dependencies of PluriKeys, and their source code is not incorporated into this repository:**

- **QuickAccent** by Victor Masson (early interaction-design inspiration)
- **Weasel / Squirrel (Rime)**, **Mozc / Google Japanese Input**, **CorvusSKK**, **KeyTao**, **Fcitx5-macOS**, and **McBopomofo** (Windows TSF / macOS IMK architecture and host-compatibility references)
