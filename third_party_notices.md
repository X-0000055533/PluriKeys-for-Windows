# Third-Party Notices

PluriKeys for Windows is licensed under the MIT License (see [LICENSE](LICENSE)).  
This file lists third-party assets, dependencies, translations, standards, and technical references associated with this repository and its distributed installer.

---

## 1. Bundled Fonts (Distributed in `fonts/` and the Windows Installer)

All bundled fonts are loaded privately in-process via DirectWrite without modifying Windows system fonts, and are redistributed under the **SIL Open Font License, Version 1.1 (OFL-1.1)** (see full license text in [fonts/OFL.txt](fonts/OFL.txt)):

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
  Copyright (c) Google LLC / The Noto Project Authors  
  License: SIL OFL 1.1  
  Source: https://github.com/notofonts

---

## 2. Rust Crate Dependencies (Statically Linked at Build Time)

The Windows binaries link against open-source Rust crates declared in `Cargo.toml` and `Cargo.lock` (including `windows`, `windows-core`, `windows-numerics`, `windows-registry`, `serde`, `serde_json`, `toml`, `anyhow`, `embed-resource`, and `embedinator`). All direct and transitive crate dependencies are permissively licensed under **MIT**, **Apache-2.0**, **Unlicense**, and/or **Unicode-3.0** (`unicode-ident`).

---

## 3. Installer Localization Files (`installer/languages/base/*.isl`)

The 13 base Inno Setup message translation files in `installer/languages/base/` (`Belarusian.isl`, `ChineseSimplified.isl`, `ChineseTraditional.isl`, `Croatian.isl`, `EnglishBritish.isl`, `Estonian.isl`, `Icelandic.isl`, `Latvian.isl`, `Lithuanian.isl`, `Romanian.isl`, `SerbianCyrillic.isl`, `SerbianLatin.isl`, and `Swedish.isl`) are community-contributed Inno Setup translations sourced from https://jrsoftware.org/files/istrans/. Original translator credits and headers are preserved verbatim in each `.isl` file.

---

## 4. Linguistic Standards, Data & Character Mapping Attributions

- **Unicode Standard & Unicode CLDR** — Character names, localized currency names, script/orthography conventions, and locale annotations are derived from publicly published Unicode / CLDR datasets (Copyright © 1991–2026 Unicode, Inc.; Unicode License v3, https://www.unicode.org/license.txt).
- **Microsoft PowerToys / Quick Accent** — Selected character mapping tables and early interaction-design inspiration originate from Microsoft PowerToys Quick Accent (Copyright (c) Microsoft Corporation; originally inspired by QuickAccent by Victor Masson), used with attribution under the **MIT License** (https://github.com/microsoft/PowerToys).
- **Official National Transliteration Standards** — Cyrillic transliteration schemes (including Russian, Ukrainian KMU-55, Belarusian, Serbian, and Bulgarian) follow publicly available national and international standards.

---

## 5. Technical & Design Acknowledgements (Not Incorporated as Code or Runtime Dependencies)

The following open-source projects were consulted strictly as public design or architectural references during research and development. **None of them are runtime dependencies of PluriKeys, and their source code is not incorporated into this repository:**

- **Weasel / Squirrel (Rime)**, **Mozc / Google Japanese Input**, **CorvusSKK**, **KeyTao**, **Fcitx5-macOS**, **McBopomofo**, and **Chewing (`windows-chewing-tsf`)** (Windows TSF / macOS IMK architecture and host-compatibility references)
