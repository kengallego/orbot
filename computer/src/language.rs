//! The language being spoken. The console picks it; English by default.

use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Language {
    #[default]
    English,
    Spanish,
    Japanese,
}

impl Language {
    pub fn from_code(code: &[u8]) -> Option<Self> {
        [Language::English, Language::Spanish, Language::Japanese].into_iter().find(|i| i.code().as_bytes() == code)
    }

    /// The one Whisper understands.
    pub fn code(self) -> &'static str {
        self.pick("es", "en", "ja")
    }

    pub fn pick<'a>(self, es: &'a str, en: &'a str, ja: &'a str) -> &'a str {
        match self {
            Language::Spanish => es,
            Language::English => en,
            Language::Japanese => ja,
        }
    }
}

/// The one for the computer window: Spanish if the system is in Spanish; otherwise, English.
static SYSTEM: LazyLock<Language> = LazyLock::new(|| {
    let code = std::env::var("ORBOT_LANGUAGE").ok().or_else(sys_locale::get_locale).unwrap_or_default();
    if code.starts_with("es") { Language::Spanish } else { Language::English }
});

pub fn ui_text<'a>(es: &'a str, en: &'a str) -> &'a str {
    SYSTEM.pick(es, en, en)
}
