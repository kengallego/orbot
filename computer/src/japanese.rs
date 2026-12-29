//! Japanese voice outside the Mac: Piper has none. jpreprocess and jbonsai are OpenJTalk in Rust (BSD), with the tohoku-f01 voice.

use std::path::Path;

use anyhow::{Context, Result};
use jbonsai::Engine;
use jpreprocess::{DefaultTokenizer, JPreprocess, SystemDictionaryConfig};

use crate::language::ui_text;

pub struct JapaneseVoice {
    reader: JPreprocess<DefaultTokenizer>,
    voice: Engine,
}

impl JapaneseVoice {
    pub fn load(dictionary: &Path, voice: &Path) -> Result<Self> {
        let dictionary = SystemDictionaryConfig::File(dictionary.to_owned()).load().context(ui_text("Diccionario japonés", "Japanese dictionary"))?;
        Ok(Self {
            reader: JPreprocess::with_dictionaries(dictionary, None),
            voice: Engine::load([voice]).context(ui_text("Voz japonesa", "Japanese voice"))?,
        })
    }

    /// PCM at the requested rate. Takes a small fraction of its duration.
    pub fn say(&self, text: &str, rate: usize) -> Result<Vec<i16>> {
        let sound = self.voice.synthesize(self.reader.extract_fullcontext(text)?)?;
        let step = self.voice.condition.get_sampling_frequency() as f64 / rate as f64;
        let total = (sound.len() as f64 / step) as usize;
        Ok((0..total)
            .map(|i| {
                let (a, b) = ((i as f64 * step) as usize, ((i + 1) as f64 * step) as usize);
                let chunk = &sound[a..b.clamp(a + 1, sound.len())]; // averaging removes the high frequencies that no longer fit
                (chunk.iter().sum::<f64>() / chunk.len() as f64).clamp(-32_768.0, 32_767.0) as i16
            })
            .collect())
    }
}
