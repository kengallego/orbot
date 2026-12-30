//! The language being spoken. The console picks the one for its texts, English by default; the voice is recognised in any of them.
//! To add one: here, in texts.rs and, outside the Mac, in downloads.rs; and on the console, in playdate/src/texts.h.

use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Language {
    #[default]
    English,
    Spanish,
    French,
    German,
    Italian,
    Portuguese,
    Dutch,
    Polish,
    Turkish,
    Russian,
    Japanese,
    Chinese,
    Korean,
}

/// A text in every language, in the order of `Language::ALL`.
pub type Text = [&'static str; Language::ALL.len()];

impl Language {
    pub const ALL: [Self; 13] = [
        Self::English,
        Self::Spanish,
        Self::French,
        Self::German,
        Self::Italian,
        Self::Portuguese,
        Self::Dutch,
        Self::Polish,
        Self::Turkish,
        Self::Russian,
        Self::Japanese,
        Self::Chinese,
        Self::Korean,
    ];

    pub fn from_code(code: &[u8]) -> Option<Self> {
        Self::ALL.into_iter().find(|i| i.code().as_bytes() == code)
    }

    /// The one Whisper understands.
    pub fn code(self) -> &'static str {
        self.pick(&["en", "es", "fr", "de", "it", "pt", "nl", "pl", "tr", "ru", "ja", "zh", "ko"])
    }

    pub fn pick(self, text: &Text) -> &'static str {
        text[self as usize]
    }
}

/// The one for the computer window: Spanish if the system is in Spanish; otherwise, English.
static IN_SPANISH: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("ORBOT_LANGUAGE").ok().or_else(sys_locale::get_locale).unwrap_or_default().starts_with("es")
});

pub fn ui_text<'a>(es: &'a str, en: &'a str) -> &'a str {
    if *IN_SPANISH { es } else { en }
}
