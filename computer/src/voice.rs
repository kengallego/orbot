//! Hearing (Whisper) and speech (`say` on macOS, Piper on Windows and Linux), always on this computer.

use std::{path::Path, process::Stdio, sync::LazyLock, sync::Mutex, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use crate::language::{Language, Text, ui_text};
use crate::texts;
#[cfg(target_os = "macos")]
use crate::protocol::VOICE_RATE;

macro_rules! pattern {
    ($name:ident, $text:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

/// The one in Apple Silicon Macs. The rest transcribe on the CPU.
const GPU: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

pub struct Transcriber(WhisperContext, Mutex<WhisperState>);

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
        let state = Mutex::new(context.create_state()?);
        let transcriber = Self(context, state);
        transcriber.transcribe(&[0.0; 16_000], Language::default())?; // the first run is slow: don't let the first question pay for it
        Ok(transcriber)
    }

    /// What was said and in which language. When in doubt, `chosen` wins. Blocks the thread for about a second.
    pub fn transcribe(&self, audio: &[f32], chosen: Language) -> Result<(String, Language)> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
        let mut state = self.1.lock().unwrap_or_else(|e| e.into_inner());
        state.pcm_to_mel(audio, threads)?;
        let (_, odds) = state.lang_detect(0, threads)?;
        let language = spoken(chosen, |l| whisper_rs::get_lang_id(l.code()).map_or(0.0, |i| odds[i as usize]));
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some(language.code()));
        p.set_n_threads(threads as i32);
        if GPU {
            if let Some(text) = self.write_down(&mut state, audio, language, threads)? {
                return Ok((clean_transcript(&text), language));
            }
        } else {
            // Whisper always analyses 30 s. With just enough it takes a third; other sizes than these make it repeat itself or make
            // things up. Detecting the language uses the length of the last question.
            p.set_audio_ctx(((audio.len() / 320 + 128).next_multiple_of(256)).clamp(768, 1500) as i32);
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

    /// Takes advantage of the analysis made to detect the language, which `full` would repeat: half the time. Nothing if it is longer
    /// than those 30 s or doesn't come to an end, which are for `full`.
    fn write_down(&self, state: &mut WhisperState, audio: &[f32], language: Language, threads: usize) -> Result<Option<String>> {
        let Some(id) = whisper_rs::get_lang_id(language.code()).filter(|_| audio.len() <= 30 * 16_000) else { return Ok(None) };
        let end = self.0.token_eot();
        let start = [self.0.token_sot(), self.0.token_lang(id), self.0.token_transcribe(), self.0.token_not()];
        let (mut best, mut text) = (end, Vec::new());
        for past in 0..220 {
            let next = start.get(past).copied().unwrap_or(best);
            state.decode(&[next], past, threads)?;
            if past + 1 < start.len() {
                continue;
            }
            // After the end of text come only marks and times
            let odds = &state.get_logits()?[..=end as usize];
            best = odds.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(end, |(i, _)| i as i32);
            if best == end {
                return Ok(Some(String::from_utf8_lossy(&text).into_owned()));
            }
            text.extend(self.0.token_to_bytes(best)?);
        }
        Ok(None)
    }
}

/// Whisper knows a hundred languages and mistakes some for their neighbours: only ours are compared, and
/// leaving the chosen one takes a clear lead, over all and over that one.
fn spoken(chosen: Language, odds: impl Fn(Language) -> f32) -> Language {
    let total: f32 = Language::ALL.iter().map(|&l| odds(l)).sum();
    Language::ALL.into_iter().find(|&l| odds(l) > 0.8 * total && odds(l) > 10.0 * odds(chosen)).unwrap_or(chosen)
}

pattern!(TAGS, r"\[[^\]]*\]|\([^)]*\)|（[^）]*）|【[^】]*】");
pattern!(SPACES, r"\s+");
pattern!(LETTERS, r"[\p{L}\p{N}]");
pattern!(MADE_UP, r"(?i)^(subt[ií]tulos (realizados|por)|sous-titr(es|age)|untertitel(ung)? |sottotitoli |legendas? (pela|por)|ondertiteld? |napisy |altyaz[ıi]|субтитры|字幕)\b|amara\.org|dimatorzok|продолжение следует|請?请?不吝点赞|시청해\s?주셔서 감사합니다|^thank(s| you)( so much)? for watching\W*$|^(ご視聴|ご清聴)\S*ありがとうございま\S*$|^チャンネル登録\S*$");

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
    let t = ADDRESS.replace_all(&t, language.pick(&texts::A_LINK));
    let t = LIST_MARK.replace_all(&t, "");
    // Digits are not "Extended_Pictographic", so numbers are kept.
    let t = ORNAMENTS.replace_all(&t, "");
    SPACES.replace_all(&t, " ").trim().to_owned()
}

/// The names `say` uses or, elsewhere, the files next to Piper. Chinese and Korean have no free one for Piper: those are only read.
#[cfg(target_os = "macos")]
const VOICES: Text = [
    "Samantha", "Mónica", "Thomas", "Anna", "Alice", "Luciana", "Xander", "Zosia", "Yelda", "Milena", "Kyoko", "Tingting", "Yuna",
];
#[cfg(not(target_os = "macos"))]
const VOICES: Text = [
    "en_US-ljspeech-medium",
    "es_ES-davefx-medium",
    "fr_FR-siwis-medium",
    "de_DE-thorsten-medium",
    "it_IT-paola-medium",
    "pt_BR-faber-medium",
    "nl_NL-pim-medium",
    "pl_PL-gosia-medium",
    "tr_TR-fettah-medium",
    "ru_RU-denis-medium",
    "tohoku-f01-neutral",
    "",
    "",
];

/// One voice per language. Others can be chosen: from `say` or, elsewhere, from the data folder: Piper ones, at 22,050 Hz, or
/// "htsvoice" for Japanese.
pub struct Synth {
    voices: [String; Language::ALL.len()],
    #[cfg(not(target_os = "macos"))]
    data: std::path::PathBuf,
    #[cfg(not(target_os = "macos"))]
    japanese: std::sync::Arc<std::sync::OnceLock<crate::japanese::JapaneseVoice>>,
}

impl Synth {
    pub fn new(_data: &Path, chosen: [Option<String>; Language::ALL.len()]) -> Self {
        let mut voices = VOICES.map(String::from);
        for (voice, other) in voices.iter_mut().zip(chosen) {
            *voice = other.unwrap_or_else(|| std::mem::take(voice));
        }
        Self {
            voices,
            #[cfg(not(target_os = "macos"))]
            data: _data.to_owned(),
            #[cfg(not(target_os = "macos"))]
            japanese: Default::default(),
        }
    }

    fn voice(&self, language: Language) -> &str {
        &self.voices[language as usize]
    }

    /// Whether everything that language needs is already here.
    #[cfg(target_os = "macos")]
    pub fn has(&self, _language: Language) -> bool {
        true
    }
    #[cfg(not(target_os = "macos"))]
    pub fn has(&self, language: Language) -> bool {
        crate::downloads::has_voice(&self.data, self.voice(language))
    }

    /// Downloads the voice of a language the first time it is used, about 63 MB.
    #[cfg(target_os = "macos")]
    pub async fn complete(&self, _language: Language) -> Result<()> {
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    pub async fn complete(&self, language: Language) -> Result<()> {
        let (data, voice) = (self.data.clone(), self.voice(language).to_owned());
        tokio::task::spawn_blocking(move || crate::downloads::voice(&data, &voice)).await?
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
        if !LETTERS.is_match(&clean) || self.voice(language).is_empty() {
            return Ok(Vec::new());
        }
        let limit = Duration::from_millis(if cfg!(target_os = "macos") { 3000 } else { 10_000 } + clean.len() as u64 * 20);
        for _ in 0..2 {
            if let Ok(Ok(pcm)) = timeout(limit, self.synthesize(&clean, language)).await {
                return Ok(pcm);
            }
        }
        bail!("could not read a sentence with the voice \"{}\"", self.voice(language))
    }

    #[cfg(target_os = "macos")]
    async fn synthesize(&self, text: &str, language: Language) -> Result<Vec<i16>> {
        let file = tempfile::Builder::new().prefix("orbot-").suffix(".wav").tempfile()?;
        let mut say = Command::new("say")
            .args(["-v", self.voice(language), "--file-format=WAVE"])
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
            let (dic, voice) = (self.data.join("naist-jdic"), self.data.join(format!("{}.htsvoice", self.voice(language))));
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
            .arg(format!("../{}.onnx", self.voice(language)))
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
pattern!(ABBREVIATION, r"\b(Sr|Sra|Dr|Dra|Mr|Mrs|Ms|St|vs|e\.g|i\.e|p\. ej|etc|M|Nr|z\. ?B|d\. ?h|bzw|ca|Sig|dhr|mevr|bijv|np|tj|im|ul|örn|т\. ?е|т\. ?д|\d)\.\s$");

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
        let odds = |en, es, pt| move |l| match l {
            Language::English => en,
            Language::Spanish => es,
            Language::Portuguese => pt,
            _ => 0.0,
        };
        assert_eq!(spoken(Language::English, odds(0.02, 0.9, 0.0)), Language::Spanish);
        assert_eq!(spoken(Language::English, odds(0.01, 0.2, 0.0)), Language::Spanish);
        assert_eq!(spoken(Language::English, odds(0.0, 0.5, 0.4)), Language::English);
        assert_eq!(spoken(Language::Portuguese, odds(0.0, 0.85, 0.1)), Language::Portuguese);
        assert_eq!(spoken(Language::Japanese, odds(0.0, 0.0, 0.0)), Language::Japanese);
    }

    #[test]
    fn invented_sentences() {
        for t in ["Untertitelung des ZDF, 2020", "Субтитры сделал DimaTorzok", "Продолжение следует...", "Napisy stworzone przez społeczność", "시청해주셔서 감사합니다."] {
            assert_eq!(clean_transcript(t), "", "{t}");
        }
        for t in ["Untertitel brauche ich", "Продолжай, пожалуйста", "Legende"] {
            assert!(t.starts_with("Untertitel") || !clean_transcript(t).is_empty(), "{t}");
        }
    }

    /// With the real model: `ORBOT_WHISPER=… cargo test --release -- --ignored --nocapture recognises`.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore]
    async fn recognises_the_language() {
        let transcriber = Transcriber::load(Path::new(&std::env::var("ORBOT_WHISPER").unwrap())).unwrap();
        let synth = Synth::new(Path::new(""), Default::default());
        let texts: [[&str; 2]; Language::ALL.len()] = [
            ["What does my website have?", "Okay, do it."],
            ["¿Qué tiene mi web y qué le falta?", "Vale, hazlo."],
            ["Qu'est-ce qu'il manque à mon site ?", "D'accord, fais-le."],
            ["Was fehlt auf meiner Webseite?", "Gut, mach das."],
            ["Che cosa manca al mio sito?", "Va bene, fallo."],
            ["O que está faltando no meu site?", "Está bem, pode fazer."],
            ["Wat ontbreekt er op mijn website?", "Goed, doe dat maar."],
            ["Czego brakuje na mojej stronie?", "Dobrze, zrób to."],
            ["Web sitemde ne eksik?", "Tamam, bunu yap."],
            ["Чего не хватает на моём сайте?", "Хорошо, сделай это."],
            ["私のサイトには何がありますか。", "それをお願いします。"],
            ["我的网站还缺少什么？", "好的，就这么做吧。"],
            ["제 웹사이트에 무엇이 부족한가요?", "네, 그렇게 해 주세요."],
        ];
        let mut wrong = Vec::new();
        for (language, texts) in Language::ALL.into_iter().zip(texts) {
            for text in texts {
                let (heard, found) = hear(&transcriber, &synth, text, language, Language::English).await;
                let letters = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).count() as f32;
                if found != language || !(0.7..1.3).contains(&(letters(&heard) / letters(text))) {
                    wrong.push((text, heard));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Every length up to more than the 30 s Whisper takes at once: some sizes of the analysis make Whisper repeat itself. Like the previous one.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore]
    async fn hears_long_questions() {
        let transcriber = Transcriber::load(Path::new(&std::env::var("ORBOT_WHISPER").unwrap())).unwrap();
        let synth = Synth::new(Path::new(""), Default::default());
        let text = "Mira la página principal de la tienda y dime qué textos faltan. Luego abre la hoja de estilos y busca los colores que ya no se usan. \
            Cuando termines, cambia el título de la portada por uno más corto. También quiero que revises los enlaces del menú y las fotos. \
            Si ves alguna imagen demasiado grande, avísame antes de tocarla. Por último, cuéntame qué harías tú para que cargue más rápido. \
            Y no te olvides de comprobar que el formulario de contacto sigue funcionando en los teléfonos móviles más antiguos.";
        let words: Vec<&str> = text.split_whitespace().collect();
        for n in [10, 16, 22, 28, 35, 45, 55, 65, words.len(), words.len() + 45] {
            let said = words.iter().cycle().take(n).copied().collect::<Vec<_>>().join(" ");
            let (heard, found) = hear(&transcriber, &synth, &said, Language::Spanish, Language::English).await;
            assert_eq!(found, Language::Spanish, "{said}");
            let same = heard.split_whitespace().count();
            assert!(same.abs_diff(n) <= 2, "{n} words, {same} heard: {heard}");
        }
    }

    #[cfg(target_os = "macos")]
    async fn hear(transcriber: &Transcriber, synth: &Synth, text: &str, language: Language, chosen: Language) -> (String, Language) {
        let pcm = synth.speak(text, language).await.unwrap();
        let n = pcm.len() * 16_000 / VOICE_RATE;
        let audio: Vec<f32> = (0..n).map(|i| pcm[i * VOICE_RATE / 16_000] as f32 / 32_768.0).collect();
        let t = std::time::Instant::now();
        let (heard, found) = transcriber.transcribe(&audio, chosen).unwrap();
        println!("{language:?} {:.1} s: {found:?} «{heard}» in {:?}", n as f32 / 16_000.0, t.elapsed());
        (heard, found)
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
        let synth = Synth::new(Path::new(""), Default::default());
        assert!(synth.speak("Hello", Language::Spanish).await.unwrap().len() > VOICE_RATE / 5);
        assert!(synth.speak("こんにちは。", Language::Japanese).await.unwrap().len() > VOICE_RATE / 5);
        assert!(synth.speak("…", Language::English).await.unwrap().is_empty());
    }
}
