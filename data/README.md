# PluriKeys Windows Decoupled Data Bundle (v1)

Extracted directly from `PluriKeys-2.0-R1` (frozen macOS source) with all macOS-specific bindings, IMK workarounds, and Apple platform strings removed. Ready to drop into the standalone Windows (`PluriKeys native Rust TSF engine` / Rust) repository.

## Contents

- `profiles/language_profiles.json` — 30 language profiles (Latin diacritics, 7 Cyrillic transliteration profiles, aliases, quotes, dashes, currency, special symbols, inverted punctuation flags).
- `profiles/symbols.json` — SymbolCatalog (`Special`, `Math`, `GreekSTEM`, arrows, tilde spacing policy, orthographic signs).
- `profiles/greek_mnemonics.json` — Canonical α–ω / Α–Ω commands plus 30 native-language Greek mnemonic tables (24 letters each).
- `typography/universal_terms.json` — Universal symbol semantic labels across 28 base writing profiles (editorial overrides merged).
- `typography/native_typography_terms.json` — Reviewed native punctuation, quote, currency, dash, and spacing term tables.
- `typography/symbol_keys.json` — 45 glyph-to-semantic-key mappings.
- `extended_characters/` — Complete Extended Characters catalog (846 items) + 36 locale shards (`locales/StructuredFields-*.json`).
- `localization/windows_ui/` — All 36 Windows UI locale tables (including `zh-Hans` and `zh-Hant`), stripped of macOS terminology and updated for `Ctrl + Shift` language cycling and Windows system tray.
- `localization/annotations/` — All 36 locale annotation tables (`candidate.*`, `profile.*`, `greek.*`, `symbol.*`) for platform-neutral candidate descriptions.

## Windows UX Baseline (Locked)

- **Base architecture**: `PluriKeys/PluriKeys native Rust TSF engine` (in-process Rust TSF DLL + `.msi` installer).
- **Language cycling**: `Ctrl + Shift` (tap-on-release only, ignored if any other key/click occurs).
- **Feature toggles**: Unbound by default; accessible via system tray menu and customizable in Settings.
- **HUD**: Bottom-right corner above taskbar tray, Fluent Design (8px radius, Acrylic/Mica, system light/dark + accent).
- **UI Languages**: `zh-Hans`, `zh-Hant`, `en`, `fr`, `de`, `ru`, `cs` + all 36 display locale shards (`zh-Hans` and `zh-Hant` are region-agnostic).
