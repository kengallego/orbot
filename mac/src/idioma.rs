//! En qué idioma se habla. Lo elige la consola; por defecto, inglés.

use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Idioma {
    #[default]
    Ingles,
    Espanol,
    Japones,
}

impl Idioma {
    pub fn de_codigo(codigo: &[u8]) -> Option<Self> {
        [Idioma::Ingles, Idioma::Espanol, Idioma::Japones].into_iter().find(|i| i.codigo().as_bytes() == codigo)
    }

    /// El que entiende Whisper.
    pub fn codigo(self) -> &'static str {
        self.di("es", "en", "ja")
    }

    pub fn di<'a>(self, es: &'a str, en: &'a str, ja: &'a str) -> &'a str {
        match self {
            Idioma::Espanol => es,
            Idioma::Ingles => en,
            Idioma::Japones => ja,
        }
    }
}

/// El de la ventana del ordenador: español si lo está el sistema; si no, inglés.
static SISTEMA: LazyLock<Idioma> = LazyLock::new(|| {
    let codigo = std::env::var("ORBOT_IDIOMA").ok().or_else(sys_locale::get_locale).unwrap_or_default();
    if codigo.starts_with("es") { Idioma::Espanol } else { Idioma::Ingles }
});

pub fn aqui<'a>(es: &'a str, en: &'a str) -> &'a str {
    SISTEMA.di(es, en, en)
}
