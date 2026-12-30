//! Hearing (Whisper) and speech (`say` on macOS, Piper on Windows and Linux), always on this computer.

use std::{path::Path, process::Stdio, sync::LazyLock, sync::Mutex, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use crate::language::{Language, ui_text};
#[cfg(target_os = "macos")]
use crate::protocol::VOICE_RATE;

macro_rules! pattern {
    ($name:ident, $text:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

/// The one in Apple Silicon Macs. The rest transcribe on the CPU.
const GPU: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

pub struct Transcriber(Mutex<WhisperState>);

impl Transcriber {
    pub fn load(model: &Path) -> Result<Self> {
        #[cfg(target_arch = "x86_64")]
        ensure!(
            is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c"),
            "{}",
            ui_text(
                "El procesador es demasiado antiguo: Orbot necesita uno de 2013 o posterior",
                "This processor is too old: Orbot needs one from 2013 or later"
            )
        );
        ensure!(model.exists(), "{} {}", ui_text("Falta el modelo de voz en", "The speech model is missing in"), model.display());
        whisper_rs::install_logging_hooks(); // with no log receiver, Whisper stays quiet
        let mut settings = WhisperContextParameters::default();
        settings.use_gpu(GPU);
        settings.flash_attn(true); // faster on the GPU, with the same result
        let context = WhisperContext::new_with_params(model, settings)
            .context(ui_text("No se pudo cargar el modelo de voz", "Could not load the speech model"))?;
        let transcriber = Self(Mutex::new(context.create_state()?));
        transcriber.transcribe(&[0.0; 16_000], Language::default())?; // the first run is slow: don't let the first question pay for it
        Ok(transcriber)
    }

    /// What was said and in which language. When in doubt, `chosen` wins. Blocks the thread for about a second.
    pub fn transcribe(&self, audio: &[f32], chosen: Language) -> Result<(String, Language)> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.pcm_to_mel(audio, threads)?;
        let (_, odds) = state.lang_detect(0, threads)?;
        let language = spoken(chosen, |l| whisper_rs::get_lang_id(l.code()).map_or(0.0, |i| odds[i as usize]));
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some(language.code()));
        p.set_n_threads(threads as i32);
        // Whisper always analyses 30 s. With just enough it takes a third and, above 512 (10 s), it is equally accurate, except
        // for a lone "yes": the GPU can afford the whole for those. Detecting the language uses the length of the last question.
        if !GPU || audio.len() > 16_000 {
            p.set_audio_ctx((audio.len() / 320 + 128).clamp(512, 1500) as i32);
        }
        p.set_no_context(true);
        p.set_no_timestamps(true);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        state.full(p, audio)?;
        let mut text = String::new();
        for chunk in state.as_iter() {
            text += &chunk.to_str_lossy()?;
        }
        Ok((clean_transcript(&text), language))
    }
}

/// Whisper knows a hundred languages and mistakes some for their neighbours: only ours are compared, and changing takes a clear lead.
fn spoken(chosen: Language, odds: impl Fn(Language) -> f32) -> Language {
    let total: f32 = Language::ALL.iter().map(|&l| odds(l)).sum();
    Language::ALL.into_iter().find(|&l| odds(l) > 0.8 * total).unwrap_or(chosen)
}

pattern!(TAGS, r"\[[^\]]*\]|\([^)]*\)|（[^）]*）|【[^】]*】");
pattern!(SPACES, r"\s+");
pattern!(LETTERS, r"[\p{L}\p{N}]");
pattern!(MADE_UP, r"(?i)^subt[ií]tulos (realizados|por)\b|amara\.org|^thank(s| you)( so much)? for watching\W*$|^(ご視聴|ご清聴)\S*ありがとうございま\S*$|^チャンネル登録\S*$");

/// On silence, Whisper makes up tags or subtitle sign-offs.
fn clean_transcript(text: &str) -> String {
    let t = TAGS.replace_all(text, " ");
    let t = SPACES.replace_all(&t, " ").trim().to_owned();
    if LETTERS.is_match(&t) && !MADE_UP.is_match(&t) { t } else { String::new() }
}

pattern!(BLOCK, r"(?s)```.*?(```|$)");
pattern!(LINK, r"\[([^\]]+)\]\([^)]*\)");
pattern!(ADDRESS, r"https?://\S+");
pattern!(LIST_MARK, r"(?m)^\s*([-*•]|#+|\d+\.)\s+");
pattern!(ORNAMENTS, r"[*_`#|]|\p{Extended_Pictographic}");

fn for_speech(text: &str, language: Language) -> String {
    let t = BLOCK.replace_all(text, " ");
    let t = LINK.replace_all(&t, "$1");
    let t = ADDRESS.replace_all(&t, language.pick("un enlace", "a link", "リンク"));
    let t = LIST_MARK.replace_all(&t, "");
    // Digits are not "Extended_Pictographic", so numbers are kept.
    let t = ORNAMENTS.replace_all(&t, "");
    SPACES.replace_all(&t, " ").trim().to_owned()
}

/// One voice per language: the names `say` uses, or the folder with Piper and its files.
pub struct Synth {
    es: String,
    en: String,
    ja: String,
    #[cfg(not(target_os = "macos"))]
    data: std::path::PathBuf,
    #[cfg(not(target_os = "macos"))]
    japanese: std::sync::Arc<std::sync::OnceLock<crate::japanese::JapaneseVoice>>,
}

impl Synth {
    #[cfg(target_os = "macos")]
    pub fn new(_data: &Path, [es, en, ja]: [Option<String>; 3]) -> Self {
        let o = |v: Option<String>, d: &str| v.unwrap_or_else(|| d.into());
        Self { es: o(es, "Mónica"), en: o(en, "Samantha"), ja: o(ja, "Kyoko") }
    }

    /// Others can be placed in the data folder: Piper ones, at 22,050 Hz, or "htsvoice" for Japanese.
    #[cfg(not(target_os = "macos"))]
    pub fn new(data: &Path, [es, en, ja]: [Option<String>; 3]) -> Self {
        let o = |v: Option<String>, d: &str| v.unwrap_or_else(|| d.into());
        Self {
            es: o(es, "es_ES-davefx-medium"),
            en: o(en, "en_US-ljspeech-medium"),
            ja: o(ja, "tohoku-f01-neutral"),
            data: data.to_owned(),
            japanese: Default::default(),
        }
    }

    /// Before saying everything is ready. Some Windows systems lack a Microsoft component Piper needs.
    pub async fn check(&self) -> Result<()> {
        let proof = self.synthesize("Hello.", Language::English);
        let ok = matches!(timeout(Duration::from_secs(30), proof).await, Ok(Ok(v)) if !v.is_empty());
        if cfg!(windows) {
            ensure!(ok, "{}: https://aka.ms/vs/17/release/vc_redist.x64.exe",
                ui_text("Falta un componente de Microsoft. Instálalo", "A Microsoft component is missing. Install it"));
        }
        ensure!(ok, "{}", ui_text("La voz no funciona en este ordenador", "The voice doesn't work on this computer"));
        Ok(())
    }

    /// Text → PCM. `say` hangs now and then: there is a time limit and one retry.
    pub async fn speak(&self, text: &str, language: Language) -> Result<Vec<i16>> {
        let clean = for_speech(text, language);
        if !LETTERS.is_match(&clean) {
            return Ok(Vec::new());
        }
        let limit = Duration::from_millis(if cfg!(target_os = "macos") { 3000 } else { 10_000 } + clean.len() as u64 * 20);
        for _ in 0..2 {
            if let Ok(Ok(pcm)) = timeout(limit, self.synthesize(&clean, language)).await {
                return Ok(pcm);
            }
        }
        bail!("could not read a sentence with the voice \"{}\"", language.pick(&self.es, &self.en, &self.ja))
    }

    #[cfg(target_os = "macos")]
    async fn synthesize(&self, text: &str, language: Language) -> Result<Vec<i16>> {
        let file = tempfile::Builder::new().prefix("orbot-").suffix(".wav").tempfile()?;
        let mut say = Command::new("say")
            .args(["-v", language.pick(&self.es, &self.en, &self.ja), "--file-format=WAVE"])
            .args([&format!("--data-format=LEI16@{VOICE_RATE}"), "-f", "-", "-o"])
            .arg(file.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true) // when interrupted or out of time
            .spawn()?;
        say.stdin.take().context("say has no input")?.write_all(text.as_bytes()).await?;
        ensure!(say.wait().await?.success(), "say failed");
        samples(&std::fs::read(file.path())?).context("say returned no audio")
    }

    /// With relative paths, so it doesn't matter which letters the user name has.
    #[cfg(not(target_os = "macos"))]
    async fn synthesize(&self, text: &str, language: Language) -> Result<Vec<i16>> {
        if language == Language::Japanese {
            let (cached, text) = (self.japanese.clone(), text.to_owned());
            let (dic, voice) = (self.data.join("naist-jdic"), self.data.join(format!("{}.htsvoice", self.ja)));
            return tokio::task::spawn_blocking(move || {
                let voice = match cached.get() {
                    Some(v) => v,
                    None => {
                        let new = crate::japanese::JapaneseVoice::load(&dic, &voice)?;
                        cached.get_or_init(|| new)
                    }
                };
                voice.say(&text, crate::protocol::VOICE_RATE)
            })
            .await?;
        }
        let dir = self.data.join("piper");
        let mut piper = Command::new(dir.join(if cfg!(windows) { "piper.exe" } else { "piper" }));
        #[cfg(windows)]
        piper.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut piper = piper
            .current_dir(&dir)
            .args(["--quiet", "--espeak_data", "espeak-ng-data", "--output-raw", "--model"])
            .arg(format!("../{}.onnx", language.pick(&self.es, &self.en, &self.ja)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        piper.stdin.take().context("Piper has no input")?.write_all(format!("{text}\n").as_bytes()).await?;
        let output = piper.wait_with_output().await?;
        ensure!(output.status.success(), "Piper failed");
        Ok(output.stdout.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect())
    }
}

#[cfg(target_os = "macos")]
fn samples(wav: &[u8]) -> Option<Vec<i16>> {
    let mut i = 12;
    loop {
        let header = wav.get(i..i + 8)?;
        let n = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        if &header[..4] == b"data" {
            let data = wav.get(i + 8..)?;
            return Some(data[..n.min(data.len())].as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect());
        }
        i += 8 + n + (n & 1);
    }
}

pattern!(SENTENCE_END, r#"[.!?…:]["»”)]?\s+|[。！？][」』）]?|\n+"#);
pattern!(ABBREVIATION, r"\b(Sr|Sra|Dr|Dra|Mr|Mrs|Ms|St|vs|e\.g|i\.e|p\. ej|etc|\d)\.\s$");

/// Releases complete sentences as the text arrives, to start speaking earlier.
#[derive(Default)]
pub struct Sentences(String);

impl Sentences {
    pub fn add(&mut self, text: &str) -> Vec<String> {
        self.0 += text;
        let mut ready = Vec::new();
        while let Some(cut) = SENTENCE_END
            .find_iter(&self.0)
            .map(|m| m.end())
            .find(|&end| end >= 12 && !ABBREVIATION.is_match(&self.0[..end]))
        {
            ready.push(self.0.drain(..cut).collect());
        }
        ready
    }

    pub fn rest(&mut self) -> Option<String> {
        Some(std::mem::take(&mut self.0)).filter(|t| !t.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_come_out_as_soon_as_they_are_complete() {
        let mut f = Sentences::default();
        assert!(f.add("Hi, Ken. I have 3.5 things").is_empty());
        assert_eq!(f.add(" to tell you today. And one"), ["Hi, Ken. I have 3.5 things to tell you today. "]);
        assert_eq!(f.rest().as_deref(), Some("And one"));
        assert_eq!(f.add("はい、分かりました。次に"), ["はい、分かりました。"]);
        assert_eq!(f.rest().as_deref(), Some("次に"));
        assert_eq!(f.rest(), None);
        assert!(f.add("Ask Dr. López").is_empty());
    }

    #[test]
    fn the_language_only_changes_with_a_clear_lead() {
        let odds = |en, es, ja| move |l| match l {
            Language::English => en,
            Language::Spanish => es,
            Language::Japanese => ja,
        };
        assert_eq!(spoken(Language::English, odds(0.02, 0.9, 0.0)), Language::Spanish);
        assert_eq!(spoken(Language::English, odds(0.01, 0.2, 0.0)), Language::Spanish);
        assert_eq!(spoken(Language::English, odds(0.4, 0.5, 0.0)), Language::English);
        assert_eq!(spoken(Language::Japanese, odds(0.0, 0.0, 0.0)), Language::Japanese);
    }

    /// With the real model: `ORBOT_WHISPER=… cargo test --release -- --ignored --nocapture recognises`.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore]
    async fn recognises_the_language() {
        let transcriber = Transcriber::load(Path::new(&std::env::var("ORBOT_WHISPER").unwrap())).unwrap();
        let synth = Synth::new(Path::new(""), [None, None, None]);
        let all = [
            (Language::Spanish, ["¿Qué tiene mi web y qué le falta?", "Sí.", "Vale, hazlo.", "Abre el archivo README del proyecto Orbot."]),
            (Language::English, ["What does my website have?", "Yes.", "Okay, do it.", "Open the README file of the Orbot project."]),
            (Language::Japanese, ["私のサイトには何がありますか。", "はい。", "それをお願いします。", "プロジェクトのREADMEを開いてください。"]),
        ];
        let mut wrong = Vec::new();
        for (language, texts) in all {
            for text in texts {
                let pcm = synth.speak(text, language).await.unwrap();
                let n = pcm.len() * 16_000 / VOICE_RATE;
                let audio: Vec<f32> = (0..n).map(|i| pcm[i * VOICE_RATE / 16_000] as f32 / 32_768.0).collect();
                for chosen in Language::ALL {
                    let t = std::time::Instant::now();
                    let (heard, found) = transcriber.transcribe(&audio, chosen).unwrap();
                    println!("{language:?}, chosen {chosen:?}: {found:?} «{heard}» in {:?}", t.elapsed());
                    if found != language {
                        wrong.push((text, chosen));
                    }
                }
            }
        }
        // A single short word may stay in the chosen language.
        assert!(wrong.iter().all(|(t, _)| t.chars().count() < 5), "{wrong:?}");
    }

    #[test]
    fn text_cleanup() {
        assert_eq!(clean_transcript(" [Música] "), "");
        assert_eq!(clean_transcript("Subtítulos por la comunidad de Amara.org"), "");
        assert_eq!(clean_transcript("ご視聴ありがとうございました"), "");
        assert_eq!(clean_transcript("（拍手）"), "");
        assert_eq!(clean_transcript("今日はありがとうございました。"), "今日はありがとうございました。");
        assert_eq!(clean_transcript(" ¿Qué  hora es? "), "¿Qué hora es?");
        assert_eq!(for_speech("**Hello** [web](https://a.b) `x` 2024 👋", Language::Spanish), "Hello web x 2024");
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn say_returns_audio() {
        let synth = Synth::new(Path::new(""), [None, None, None]);
        assert!(synth.speak("Hello", Language::Spanish).await.unwrap().len() > VOICE_RATE / 5);
        assert!(synth.speak("こんにちは。", Language::Japanese).await.unwrap().len() > VOICE_RATE / 5);
        assert!(synth.speak("…", Language::English).await.unwrap().is_empty());
    }
}
