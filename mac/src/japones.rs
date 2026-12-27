//! Voz japonesa fuera del Mac: Piper no tiene. jpreprocess y jbonsai son OpenJTalk en Rust (BSD), con la voz tohoku-f01.

use std::path::Path;

use anyhow::{Context, Result};
use jbonsai::Engine;
use jpreprocess::{DefaultTokenizer, JPreprocess, SystemDictionaryConfig};

pub struct Japonesa {
    lector: JPreprocess<DefaultTokenizer>,
    voz: Engine,
}

impl Japonesa {
    pub fn cargar(diccionario: &Path, voz: &Path) -> Result<Self> {
        let diccionario = SystemDictionaryConfig::File(diccionario.to_owned()).load().context("diccionario japonés")?;
        Ok(Self {
            lector: JPreprocess::with_dictionaries(diccionario, None),
            voz: Engine::load([voz]).context("voz japonesa")?,
        })
    }

    /// PCM al ritmo pedido. Tarda una pequeña parte de lo que dura.
    pub fn decir(&self, texto: &str, ritmo: usize) -> Result<Vec<i16>> {
        let sonido = self.voz.synthesize(self.lector.extract_fullcontext(texto)?)?;
        let paso = self.voz.condition.get_sampling_frequency() as f64 / ritmo as f64;
        let total = (sonido.len() as f64 / paso) as usize;
        Ok((0..total)
            .map(|i| {
                let (a, b) = ((i as f64 * paso) as usize, ((i + 1) as f64 * paso) as usize);
                let trozo = &sonido[a..b.clamp(a + 1, sonido.len())]; // la media quita los agudos que ya no caben
                (trozo.iter().sum::<f64>() / trozo.len() as f64).clamp(-32_768.0, 32_767.0) as i16
            })
            .collect())
    }
}
