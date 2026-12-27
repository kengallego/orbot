//! Oído (Whisper) y habla (`say` en macOS, Piper en Windows y Linux), siempre en este ordenador.

use std::{path::Path, process::Stdio, sync::LazyLock, sync::Mutex, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use crate::idioma::Idioma;
#[cfg(target_os = "macos")]
use crate::protocolo::RITMO_VOZ;

macro_rules! patron {
    ($nombre:ident, $texto:literal) => {
        static $nombre: LazyLock<Regex> = LazyLock::new(|| Regex::new($texto).unwrap());
    };
}

/// La de los Mac con Apple Silicon. Los demás transcriben con el procesador.
const GPU: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

pub struct Oido(Mutex<WhisperState>);

impl Oido {
    pub fn cargar(modelo: &Path) -> Result<Self> {
        #[cfg(target_arch = "x86_64")]
        ensure!(
            is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c"),
            "{}",
            crate::idioma::aqui(
                "El procesador es demasiado antiguo: Orbot necesita uno de 2013 o posterior",
                "This processor is too old: Orbot needs one from 2013 or later"
            )
        );
        ensure!(modelo.exists(), "Falta el modelo de voz en {}", modelo.display());
        whisper_rs::install_logging_hooks(); // sin receptor de registros, Whisper queda en silencio
        let mut ajustes = WhisperContextParameters::default();
        ajustes.use_gpu(GPU);
        ajustes.flash_attn(true); // más rápido en la GPU, con el mismo resultado
        let contexto = WhisperContext::new_with_params(modelo, ajustes)
            .context("No se pudo cargar el modelo de voz")?;
        let oido = Self(Mutex::new(contexto.create_state()?));
        oido.transcribir(&[0.0; 16_000], Idioma::default())?; // la primera vez es lenta: que no le toque a la primera pregunta
        Ok(oido)
    }

    /// Bloquea el hilo durante alrededor de un segundo.
    pub fn transcribir(&self, audio: &[f32], idioma: Idioma) -> Result<String> {
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some(idioma.codigo()));
        p.set_n_threads(std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8)) as i32);
        if !GPU {
            // Whisper analiza siempre 30 s. Con lo justo tarda un tercio y, por encima de 512 (10 s), acierta lo mismo.
            p.set_audio_ctx((audio.len() / 320 + 128).clamp(512, 1500) as i32);
        }
        p.set_no_context(true);
        p.set_no_timestamps(true);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        let mut estado = self.0.lock().unwrap_or_else(|e| e.into_inner());
        estado.full(p, audio)?;
        let mut texto = String::new();
        for trozo in estado.as_iter() {
            texto += &trozo.to_str_lossy()?;
        }
        Ok(limpiar_transcripcion(&texto))
    }
}

patron!(ETIQUETAS, r"\[[^\]]*\]|\([^)]*\)|（[^）]*）|【[^】]*】");
patron!(ESPACIOS, r"\s+");
patron!(LETRAS, r"[\p{L}\p{N}]");
patron!(INVENTOS, r"(?i)^subt[ií]tulos (realizados|por)\b|amara\.org|^thank(s| you)( so much)? for watching\W*$|^(ご視聴|ご清聴)\S*ありがとうございま\S*$|^チャンネル登録\S*$");

/// Con silencio, Whisper inventa etiquetas o despedidas de subtítulos.
fn limpiar_transcripcion(texto: &str) -> String {
    let t = ETIQUETAS.replace_all(texto, " ");
    let t = ESPACIOS.replace_all(&t, " ").trim().to_owned();
    if LETRAS.is_match(&t) && !INVENTOS.is_match(&t) { t } else { String::new() }
}

patron!(BLOQUE, r"(?s)```.*?(```|$)");
patron!(ENLACE, r"\[([^\]]+)\]\([^)]*\)");
patron!(DIRECCION, r"https?://\S+");
patron!(LISTA, r"(?m)^\s*([-*•]|#+|\d+\.)\s+");
patron!(ADORNOS, r"[*_`#|]|\p{Extended_Pictographic}");

fn para_decir(texto: &str, idioma: Idioma) -> String {
    let t = BLOQUE.replace_all(texto, " ");
    let t = ENLACE.replace_all(&t, "$1");
    let t = DIRECCION.replace_all(&t, idioma.di("un enlace", "a link", "リンク"));
    let t = LISTA.replace_all(&t, "");
    // Los dígitos no son «Extended_Pictographic», así que los números se conservan.
    let t = ADORNOS.replace_all(&t, "");
    ESPACIOS.replace_all(&t, " ").trim().to_owned()
}

/// Una voz por idioma: los nombres que usa `say` o la carpeta con Piper y sus archivos.
pub struct Boca {
    es: String,
    en: String,
    ja: String,
    #[cfg(not(target_os = "macos"))]
    datos: std::path::PathBuf,
    #[cfg(not(target_os = "macos"))]
    japonesa: std::sync::Arc<std::sync::OnceLock<crate::japones::Japonesa>>,
}

impl Boca {
    #[cfg(target_os = "macos")]
    pub fn nueva(_datos: &Path, [es, en, ja]: [Option<String>; 3]) -> Self {
        let o = |v: Option<String>, d: &str| v.unwrap_or_else(|| d.into());
        Self { es: o(es, "Mónica"), en: o(en, "Samantha"), ja: o(ja, "Kyoko") }
    }

    /// Se pueden poner otras en la carpeta de datos: de Piper, a 22.050 Hz, o «htsvoice» para el japonés.
    #[cfg(not(target_os = "macos"))]
    pub fn nueva(datos: &Path, [es, en, ja]: [Option<String>; 3]) -> Self {
        let o = |v: Option<String>, d: &str| v.unwrap_or_else(|| d.into());
        Self {
            es: o(es, "es_ES-davefx-medium"),
            en: o(en, "en_US-ljspeech-medium"),
            ja: o(ja, "tohoku-f01-neutral"),
            datos: datos.to_owned(),
            japonesa: Default::default(),
        }
    }

    /// Antes de decir que todo está listo. A algunos Windows les falta una pieza de Microsoft que Piper necesita.
    pub async fn probar(&self) -> Result<()> {
        let prueba = self.sintetizar("Hello.", Idioma::Ingles);
        let bien = matches!(timeout(Duration::from_secs(30), prueba).await, Ok(Ok(v)) if !v.is_empty());
        if cfg!(windows) {
            ensure!(bien, "{}: https://aka.ms/vs/17/release/vc_redist.x64.exe",
                crate::idioma::aqui("Falta un componente de Microsoft. Instálalo", "A Microsoft component is missing. Install it"));
        }
        ensure!(bien, "{}", crate::idioma::aqui("La voz no funciona en este ordenador", "The voice doesn't work on this computer"));
        Ok(())
    }

    /// Texto → PCM. `say` se cuelga de vez en cuando: hay un límite de tiempo y un reintento.
    pub async fn hablar(&self, texto: &str, idioma: Idioma) -> Result<Vec<i16>> {
        let limpio = para_decir(texto, idioma);
        if !LETRAS.is_match(&limpio) {
            return Ok(Vec::new());
        }
        let limite = Duration::from_millis(if cfg!(target_os = "macos") { 3000 } else { 10_000 } + limpio.len() as u64 * 20);
        for _ in 0..2 {
            if let Ok(Ok(pcm)) = timeout(limite, self.sintetizar(&limpio, idioma)).await {
                return Ok(pcm);
            }
        }
        bail!("no se pudo leer una frase con la voz «{}»", idioma.di(&self.es, &self.en, &self.ja))
    }

    #[cfg(target_os = "macos")]
    async fn sintetizar(&self, texto: &str, idioma: Idioma) -> Result<Vec<i16>> {
        let archivo = tempfile::Builder::new().prefix("orbot-").suffix(".wav").tempfile()?;
        let mut say = Command::new("say")
            .args(["-v", idioma.di(&self.es, &self.en, &self.ja), "--file-format=WAVE"])
            .args([&format!("--data-format=LEI16@{RITMO_VOZ}"), "-f", "-", "-o"])
            .arg(archivo.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true) // al interrumpir o agotar el tiempo
            .spawn()?;
        say.stdin.take().context("say sin entrada")?.write_all(texto.as_bytes()).await?;
        ensure!(say.wait().await?.success(), "say falló");
        muestras(&std::fs::read(archivo.path())?).context("say no devolvió audio")
    }

    /// Con rutas relativas, para que dé igual qué letras tenga el nombre de usuario.
    #[cfg(not(target_os = "macos"))]
    async fn sintetizar(&self, texto: &str, idioma: Idioma) -> Result<Vec<i16>> {
        if idioma == Idioma::Japones {
            let (guardada, texto) = (self.japonesa.clone(), texto.to_owned());
            let (dic, voz) = (self.datos.join("naist-jdic"), self.datos.join(format!("{}.htsvoice", self.ja)));
            return tokio::task::spawn_blocking(move || {
                let voz = match guardada.get() {
                    Some(v) => v,
                    None => {
                        let nueva = crate::japones::Japonesa::cargar(&dic, &voz)?;
                        guardada.get_or_init(|| nueva)
                    }
                };
                voz.decir(&texto, crate::protocolo::RITMO_VOZ)
            })
            .await?;
        }
        let dir = self.datos.join("piper");
        let mut piper = Command::new(dir.join(if cfg!(windows) { "piper.exe" } else { "piper" }));
        #[cfg(windows)]
        piper.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut piper = piper
            .current_dir(&dir)
            .args(["--quiet", "--espeak_data", "espeak-ng-data", "--output-raw", "--model"])
            .arg(format!("../{}.onnx", idioma.di(&self.es, &self.en, &self.ja)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        piper.stdin.take().context("Piper sin entrada")?.write_all(format!("{texto}\n").as_bytes()).await?;
        let salida = piper.wait_with_output().await?;
        ensure!(salida.status.success(), "Piper falló");
        Ok(salida.stdout.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect())
    }
}

#[cfg(target_os = "macos")]
fn muestras(wav: &[u8]) -> Option<Vec<i16>> {
    let mut i = 12;
    loop {
        let cabecera = wav.get(i..i + 8)?;
        let n = u32::from_le_bytes(cabecera[4..].try_into().ok()?) as usize;
        if &cabecera[..4] == b"data" {
            let datos = wav.get(i + 8..)?;
            return Some(datos[..n.min(datos.len())].as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect());
        }
        i += 8 + n + (n & 1);
    }
}

patron!(FIN_DE_FRASE, r#"[.!?…:]["»”)]?\s+|[。！？][」』）]?|\n+"#);
patron!(ABREVIATURA, r"\b(Sr|Sra|Dr|Dra|Mr|Mrs|Ms|St|vs|e\.g|i\.e|p\. ej|etc|\d)\.\s$");

/// Suelta frases completas a medida que llega el texto, para empezar a hablar antes.
#[derive(Default)]
pub struct Frases(String);

impl Frases {
    pub fn mas(&mut self, texto: &str) -> Vec<String> {
        self.0 += texto;
        let mut listas = Vec::new();
        while let Some(corte) = FIN_DE_FRASE
            .find_iter(&self.0)
            .map(|m| m.end())
            .find(|&fin| fin >= 12 && !ABREVIATURA.is_match(&self.0[..fin]))
        {
            listas.push(self.0.drain(..corte).collect());
        }
        listas
    }

    pub fn resto(&mut self) -> Option<String> {
        Some(std::mem::take(&mut self.0)).filter(|t| !t.trim().is_empty())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_frases_salen_en_cuanto_estan_completas() {
        let mut f = Frases::default();
        assert!(f.mas("Hola, Ken. Tengo 3.5 cosas").is_empty());
        assert_eq!(f.mas(" que contarte hoy. Y otra"), ["Hola, Ken. Tengo 3.5 cosas que contarte hoy. "]);
        assert_eq!(f.resto().as_deref(), Some("Y otra"));
        assert_eq!(f.mas("はい、分かりました。次に"), ["はい、分かりました。"]);
        assert_eq!(f.resto().as_deref(), Some("次に"));
        assert_eq!(f.resto(), None);
        assert!(f.mas("Pregunta al Dr. López").is_empty());
    }

    #[test]
    fn limpieza_de_textos() {
        assert_eq!(limpiar_transcripcion(" [Música] "), "");
        assert_eq!(limpiar_transcripcion("Subtítulos por la comunidad de Amara.org"), "");
        assert_eq!(limpiar_transcripcion("ご視聴ありがとうございました"), "");
        assert_eq!(limpiar_transcripcion("（拍手）"), "");
        assert_eq!(limpiar_transcripcion("今日はありがとうございました。"), "今日はありがとうございました。");
        assert_eq!(limpiar_transcripcion(" ¿Qué  hora es? "), "¿Qué hora es?");
        assert_eq!(para_decir("**Hola** [web](https://a.b) `x` 2024 👋", Idioma::Espanol), "Hola web x 2024");
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn say_devuelve_audio() {
        let boca = Boca::nueva(Path::new(""), [None, None, None]);
        assert!(boca.hablar("Hola", Idioma::Espanol).await.unwrap().len() > RITMO_VOZ / 5);
        assert!(boca.hablar("こんにちは。", Idioma::Japones).await.unwrap().len() > RITMO_VOZ / 5);
        assert!(boca.hablar("…", Idioma::Ingles).await.unwrap().is_empty());
    }
}
