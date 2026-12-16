# PluriKeys for Windows

**English** | [简体中文](README.md)

**PluriKeys for Windows** is a native Windows Text Services Framework (TSF) input method written in pure Rust for multilingual typing, editorial typography, and STEM symbol entry, ported with full functional parity from macOS `PluriKeys`.

Instead of juggling dozens of physical keyboard layouts, you can use a single standard US QWERTY keyboard with one consistent input model to type across **30 European and Cyrillic writing profiles**, **editorial quotation marks, dashes, and non-breaking spaces**, **Greek and mathematical symbols**, **Roman numeral conversion**, and **846 extended Unicode characters**. PluriKeys runs with **zero WebView2, zero network access, and zero telemetry**, and bundles a curated printing-style open-source font stack loaded privately in-process.

## Screenshots

| Candidate Panel & Alias Hint | Two-Pane Extended Characters Cascade |
| --- | --- |
| ![Candidate Panel](docs/screenshots/candidate-panel.png) | ![Extended Cascade](docs/screenshots/extended-cascade.png) |

| Native Direct2D Settings Center | Interactive Input Guide |
| --- | --- |
| ![Settings Center](docs/screenshots/settings-languages.png) | ![Input Guide](docs/screenshots/settings-guide.png) |

---

## Detailed Features

### 1. 30 Writing Profiles (23 Latin-Script Languages + 5 Cyrillic-Script Languages)

Every profile works directly on a standard US QWERTY keyboard:

- **23 Latin-Script Profiles**: English (`en`), German (`de`), French (`fr`), Dutch (`nl`), Italian (`it`), Spanish (`es`), Portuguese (`pt`), Polish (`pl`), Czech (`cs`), Slovak (`sk`), Hungarian (`hu`), Romanian (`ro`), Croatian (`hr`), Serbian Latin (`sr-Latn`), Estonian (`et`), Latvian (`lv`), Lithuanian (`lt`), Danish (`da`), Norwegian (`no`), Swedish (`sv`), Finnish (`fi`), Icelandic (`is`), and Slovenian (`sl`).
  - Supports diacritic families and 2-key aliases with strict **literal-first ordering** to minimize accidental commits.
- **5 Cyrillic-Script Languages** (7 Latin-transliteration schemes in total; Russian and Ukrainian each offer two schemes):
  - **Russian**: Central European (`ru-Cyrl`) and Anglo-American (`ru-Cyrl-x-anglo`)
  - **Belarusian**: 2007 National Romanization Scheme (`be-Cyrl`)
  - **Ukrainian**: Central European (`uk-Cyrl`) and 2010 KMU-55 Official Romanization (`uk-Cyrl-x-kmu55`)
  - **Serbian Cyrillic** (`sr-Cyrl`) and **Bulgarian Cyrillic** (`bg-Cyrl`)
  - Full support for orthographic signs (`ь`, `ъ`, `ʼ`) and shifted-`"` trailing sign inversion.

### 2. Editorial Typography & Special Symbols

PluriKeys provides editorial punctuation and currency menus out of the box (without requiring the optional Special Symbols toggle), adapting automatically to the active writing language and regional locale:

- **Quotation Marks (`'` / `"`)**: Language- and region-aware quotation styles (e.g., English `“…”`, German/Czech `„…“`, Swiss German `«…»`, French and Canadian French guillemet rules, plus Belarusian 5 double-quote shape names).
- **Dashes (`--` / `---`)**: Quick entry for en-dash (`–`), em-dash (`—`), and language-specific editorial dash conventions.
- **Non-Breaking Space Menu (`~`)**: 28-language native typography seeds for NBSP, narrow NBSP (NNBSP), and fine spacing characters.
- **Physical `Shift+4` Currency Menu**: Rapid access to regional and global currency signs (including Thai Baht `฿`, Kazakhstani Tenge `₸`, Bitcoin `₿`, and Belarusian Ruble `Br` with a vector emblem preview).
- **Regional Display Overrides**: Dedicated regional distinctions for `de-CH`, `fr-CA`, `en-GB`, `es-419`, and `pt-BR`.
- **Optional Special Symbols Toggle**: When enabled in Settings Center, adds quick entry for the section sign (`§`), numero sign (`№`), copyright and registered/trademark symbols (`©` / `®` / `™`), and five directional arrows.

### 3. STEM Input (Greek Alphabet, Math Symbols & Roman Numerals)

Type standard Unicode scientific symbols in any Windows application (Word, browsers, Notepad, Terminal) without switching tools:

- **Greek Mnemonics**: Supports both **English mnemonics** (`\alpha` → `α`, `\pi` → `π`, `\Omega` → `Ω`) and all **672 native localized mnemonics** across Cyrillic and European languages (`\hama` → `γ`, `\ljambda` → `λ`, `\ameha` → `ω`, `\my` → `μ`), with strict case discipline and automatic commit on non-matching input.
- **Math Operator Shortcuts**: Quick sequences such as `!=` (≠), `<=` (≤), `>=` (≥), `->` (→), `+-` (±), `/0` (∅), and `inf` (∞).
- **Roman Numeral Conversion (`|`)**: Type `|` in any standard writing profile followed by `1–3999` to convert Arabic numerals into Roman numerals in real time. Prefers precomposed Unicode forms for `1–12` (e.g., `|12` → `Ⅻ`, `|2026` → `ⅯⅯⅩⅩⅥ`) and lists all four candidates (Unicode upper/lower and ASCII upper/lower) with `[Unicode]` / `[ASCII]` localized captions; pressing Space or Enter right after a bare `|` passes through normally.

### 4. 846 Extended Characters & Two-Pane Cascade View

Switch to **Extended Characters** whenever you need rare Latin letters, historical forms, superscripts/subscripts, arrows, or technical symbols:

- **5-Column Metadata Table**: Displays `Character · Name · Common languages · Notes · Examples`, localized across all 36 display locales.
- **Titlecase Digraph Classification**: Accurately separates titlecase digraphs from uppercase forms (`Dz` → `ǅ/ǲ` vs `DZ` → `Ǆ/Ǳ`).
- **Two-Pane `` ` `` Cascade Browser**: Press backtick (`` ` ``) to open a category-and-item two-pane cascade view browsing all 846 characters by chapter (including **Japanese Romanization (Rōmaji)**, **Korean Romanization**, and **Math Symbols · Roman Numerals** covering all 41 Unicode Roman numerals `U+2160–U+2188`).
- **30fps Overflow Marquee**: Long annotations or examples on the selected row smoothly scroll within their clipped cell bounds.

### 5. Native Direct2D Settings Center & Live Hot-Reload

The standalone Light-mode `plurikeys_settings.exe` (Direct2D / DirectWrite / DirectComposition, Per-Monitor DPI v2, single-instance activation) is organized into **4 core sections**:

1. **Languages**: Enable/disable writing profiles, reorder the `Ctrl + Shift` cycle list, and click or double-click to activate immediately.
2. **Symbols & STEM**: Manage the optional Special Symbols toggle (`§`, `№`, copyright/trademark signs, and five directional arrows), Math, Greek, and Roman Numerals toggles, English/Native mnemonic style, plus `Ctrl + Shift` quick-tap, on-screen HUD, and custom shortcut recorders with `Win+Space` and European `AltGr` conflict guards.
3. **Input Guide**: 5-segment interactive reference (`Languages`, `Greek`, `Math`, `Special`, `Roman Numerals`) with live search, `Common`/`All` and case filters, 7 Cyrillic transliteration history essays with official legislation references, and paginated 846-item Extended Characters browsing.
4. **Display & About**: `Follow System` plus all **36 display locales** (`zh-Hans`, `zh-Hant`, and 34 European/American regional locales, updating both UI strings and candidate annotations immediately), along with bilingual acknowledgements, open-source/font licenses, and a built-in Diagnostics sheet.

- **Live Config Hot-Reload**: Changes saved in Settings Center take effect on the very next keystroke without restarting apps or signing out.
- **Dynamic HiDPI Taskbar Language Badge**: Crisp per-monitor DPI badge showing the active language code, plus a quick Reload Config menu entry.
- **Adaptive Light/Dark Candidate & HUD Overlays**: The candidate popup and language/mode HUD toast automatically follow Windows Light/Dark mode and dark editing surfaces without manual theme switching.

### 6. Curated Bundled Open-Source Font Stack (Private In-Process Loading)

PluriKeys bundles a trimmed, metric-normalized SIL OFL 1.1 font stack loaded privately via DirectWrite **without touching Windows system fonts**:

- **Primary Western — `FiraGO` (Regular / SemiBold / Bold)**: Native round-ball 6/9 quotation marks, Thai Baht (`฿`), and automatic OpenType `locl` localized Cyrillic glyphs for **Bulgarian (`bg-BG`)** and **Serbian (`sr-Cyrl-RS`)** on the candidate glyph column while keeping annotations in the display locale.
- **Zero-Overlap Printing-Style CJK Subsets (Regular / SemiBold / Bold, unified `935/-265/0` vertical metrics)**:
  - `IBM Plex Sans TC`: shared & Traditional Hanzi, CJK punctuation, and full Bopomofo;
  - `Frex Sans GB`: Simplified-only Hanzi (zero overlap with TC, matching inktrap printing aesthetics);
  - `IBM Plex Sans JP`: full Japanese Kana and JP-only Shinjitai Kanji (zero overlap with TC/GB).
- **High-Contrast Candidate Hierarchy**: Candidate glyphs render in native **`SemiBold (600)`** against `Regular (400)` annotations and shortcut hints for effortless scanning without thickening diacritics.
- **Extended Symbol Coverage**: `Noto Sans Supplement` (including `U+2184` `ↄ`), `Noto Sans Math`, `Noto Sans Symbols`, and `Noto Sans Symbols 2`.

---

## Installation

### Download Installer (Recommended)

1. Open the **[Releases](../../releases)** page and download the latest `PluriKeys-Windows-Setup.exe` (optionally verify it against the attached `SHA256SUMS.txt`).
2. Run the 36-language installer wizard (registers both x64 and x86 COM servers and configures AppContainer permissions for modern Windows 11 apps).
3. Switch to **PluriKeys** from the Windows language bar / taskbar, or launch **PluriKeys Settings** from the Start Menu.

> **Note on Windows SmartScreen**  
> Because PluriKeys is an independently maintained, free open-source project without a commercial code-signing certificate yet, Windows SmartScreen may show an *"Unknown publisher"* warning on first run. If you downloaded the installer directly from this repository's official Releases page (verifiable via public GitHub Actions logs and `SHA256SUMS.txt`), click **More info → Run anyway** to proceed. Free open-source code signing is planned once the project builds public release history.

> **Why PluriKeys Uses Conditional CJK / `0x0804` IME Registration**  
> **PluriKeys is dedicated to European multilingual typing, Cyrillic transliteration, and STEM symbol entry — it does not provide Chinese (Pinyin/Wubi), Japanese, or Korean input.**  
> The installer uses a conditional registration strategy: on **CJK Windows environments** (Chinese, Japanese, or Korean), PluriKeys registers directly under your local CJK language slot (e.g., `zh-TW`, `ja-JP`, `ko-KR`) without adding a stray language group; on **non-CJK environments** (such as `en-US` or European locales), it falls back to the Chinese (Simplified, `0x0804`) IME slot as an intentional preventive compatibility measure so desktop apps and legacy hosts reliably activate the full TSF composition and candidate-window pipeline. Advanced users can override this from an elevated prompt via `tsfreg.exe register --langid en-US`.

### Privacy & Architecture Guarantees

- **100% Offline**: Zero network requests, zero cloud dictionaries, zero telemetry, and no background updater.
- **Zero External Runtimes**: No WebView2, Electron, or .NET dependency; statically linked MSVC CRT with dual x64 + x86 TSF DLLs for full compatibility across 64-bit, 32-bit, and Win11 UWP apps (Notepad, Windows Terminal, Edge, etc.).
- **Hardened Native TSF & Optional Direct-Commit Fallback**: Standard desktop and modern apps—including Adobe Acrobat and Reader—use native TSF inline preedit by default (with no built-in host exclusions). For controls that reject TSF write sessions at runtime, PluriKeys automatically falls back to zero-TSF-write mode with a standalone preedit overlay and direct Win32 Unicode delivery. Power users encountering compatibility issues in legacy or non-standard hosts can still add `direct_commit_hosts = ["example.exe"]` to `%APPDATA%\PluriKeys\config.toml`.

---

## Building from Source

### Prerequisites (Windows 10 / 11 x64)

1. **Visual Studio 2022 Build Tools** with **Desktop development with C++** and Windows 10/11 SDK.
2. **Rust** with both x64 and x86 MSVC targets:
   ```powershell
   rustup default stable-x86_64-pc-windows-msvc
   rustup target add i686-pc-windows-msvc
   ```
3. **Inno Setup 6**:
   ```powershell
   winget install JRSoftware.InnoSetup
   ```

### One-Command Build, Test & Package

Run in PowerShell from the repository root:

```powershell
.\scripts\build-release.ps1
```

This runs workspace unit tests (`cargo test --workspace`), compiles x64 + x86 Release binaries with static MSVC CRT, builds `build\PluriKeys-Windows-Setup.exe`, and generates `build\SHA256SUMS.txt`.

Optional flags:
- `-SkipTests`: skip `cargo test --workspace`
- `-Install`: launch the installer wizard immediately after packaging
- `-SelfSign`: developer-only local self-signing switch (disabled by default)

### Automated GitHub Actions Releases

`.github/workflows/release.yml` automatically runs full tests and builds on pushes/PRs to `main`, and publishes `PluriKeys-Windows-Setup.exe` + `SHA256SUMS.txt` to GitHub Releases whenever a `v*` tag (e.g. `v1.0.0`) is pushed.

---

## Development & Authorship Disclosure

This project is a **strictly constrained, engineering-driven Vibe Coding** open-source release:

- **Human-led work**: System architecture and stack selection (pure-Rust TSF + Direct2D/DirectWrite, zero external runtimes), multilingual orthography and editorial typography calibration, font curation and glyph review, UX design, and end-to-end real-machine Windows testing were performed by the author.
- **AI-generated implementation**: The Rust core engine, Windows TSF/COM bindings, Direct2D Settings Center, packaging scripts, and CI workflow code were generated with AI assistance under strict specifications, automated test suites, and iterative human review.

All source code in this repository is clean-room and independent, containing zero underlying code from any third-party IME engine.

---

## Licenses & Acknowledgements

- **PluriKeys Source Code**: Licensed under the **[MIT License](LICENSE)** (`Copyright (c) 2026 PluriKeys Project`).
- **Bundled Open-Source Fonts**: `FiraGO`, `IBM Plex Sans TC`, `IBM Plex Sans JP`, `Frex Sans GB`, and `Google Noto Sans` fonts are redistributed under the **SIL Open Font License 1.1** — see [`fonts/OFL.txt`](fonts/OFL.txt).
- **Multilingual Metadata**: Localized currency names and character annotations are derived from **Unicode CLDR** under the **Unicode License v3**.
