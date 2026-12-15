// SPDX-License-Identifier: MIT
// Copyright (c) 2026 PluriKeys Project

pub mod annotation;
pub mod config;
pub mod ctrl_shift;
pub mod extended;
pub mod guide;
pub mod profile;
pub mod session;
pub mod shortcut;

pub use annotation::{
    CandidateRowDisplay, LocalizationCatalog, QuotePreviewStyle, TypographyAnnotation,
    TypographyReview, visible_glyph,
};
pub use config::{
    BUILTIN_DIRECT_COMMIT_HOSTS, BUILTIN_LANGID_TAG_HOSTS, CycleChoice, DisplayLocale,
    DisplayLocaleRegistry, EXTENDED_CHARACTERS_ID, GreekMnemonicStyle, InterfaceLanguage,
    PluriKeysConfig, windows_langid_for_profile,
};
pub use ctrl_shift::{CtrlShiftEvent, CtrlShiftTracker};
pub use extended::{
    ExtendedCandidate, ExtendedCascadeView, ExtendedCategoryRowView, ExtendedCharactersCatalog,
    ExtendedCharactersSession, ExtendedPanelView, ExtendedRowView,
};
pub use guide::{
    ExtendedGuideChapter, ExtendedGuideDocument, ExtendedGuideRow, InputGuideCatalog,
    InputGuideMapping, OrthographyGuideMapping,
};
pub use profile::{
    GreekMatch, InputCandidate, LanguageProfile, OrthographicSign, OutputUnicode, ProfileCatalog,
};
pub use session::{
    CandidateNotice, CandidatePanelView, DeliveredKey, InputDecision, PanelPresentation,
    PluriKeysSession, TextEffect,
};
pub use shortcut::{
    ShortcutAction, ShortcutBinding, ShortcutPreferences, ShortcutValidationError,
    ShortcutValidator,
};
