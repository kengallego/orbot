//! Lo que Orbot necesita y no cabe en el programa: el reconocimiento de voz y, fuera del Mac, la voz que habla.
//! Se baja una vez y se comprueba su huella.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use crate::consolas::hex;

pub struct Archivo {
    nombre: &'static str,
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
}

macro_rules! whisper {
    ($nombre:literal, $bytes:literal, $sha:literal) => {
        Archivo {
            nombre: $nombre,
            url: concat!(
                "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
                $nombre
            ),
            bytes: $bytes,
            sha256: $sha,
        }
    };
}

#[cfg(not(target_os = "macos"))]
macro_rules! voz {
    ($nombre:literal, $carpeta:literal, $bytes:literal, $sha:literal) => {
        Archivo {
            nombre: $nombre,
            url: concat!(
                "https://huggingface.co/rhasspy/piper-voices/resolve/375a0fe641dea077c2a47b4e9a056d6da521eed3/",
                $carpeta,
                $nombre
            ),
            bytes: $bytes,
            sha256: $sha,
        }
    };
}

/// En los Mac con Apple Silicon la GPU puede con el modelo grande; en el resto, el pequeño es el que va fluido.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const OIDO: Archivo = whisper!(
    "ggml-large-v3-turbo-q5_0.bin",
    574041195,
    "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"
);
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
const OIDO: Archivo =
    whisper!("ggml-small-q5_1.bin", 190085487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb");

/// Piper (MIT) con voces de uso libre: davefx es CC0 y LJ Speech, de dominio público.
/// Las revisiones posteriores de las voces cambiaron de formato y este Piper no las entiende.
#[cfg(not(target_os = "macos"))]
const VOCES: [Archivo; 5] = [
    voz!("es_ES-davefx-medium.onnx", "es/es_ES/davefx/medium/", 63201294, "6658b03b1a6c316ee4c265a9896abc1393353c2d9e1bca7d66c2c442e222a917"),
    voz!("es_ES-davefx-medium.onnx.json", "es/es_ES/davefx/medium/", 4817, "0e0dda87c732f6f38771ff274a6380d9252f327dca77aa2963d5fbdf9ec54842"),
    voz!("en_US-ljspeech-medium.onnx", "en/en_US/ljspeech/medium/", 63531379, "6f52a751e2349abe7a76735eb09dc1875298c77ea2342ffd2fef79ff81b87f22"),
    voz!("en_US-ljspeech-medium.onnx.json", "en/en_US/ljspeech/medium/", 4972, "141d612cc0a95ed7efc1ca936b845c2364967f2e9217c5dbfcf69fc4d6c65860"),
    // Japonés, para japones.rs: HTS voice tohoku-f01, © 2015 Ito-Nose Laboratory, Tohoku University (CC BY 4.0)
    Archivo {
        nombre: "tohoku-f01-neutral.htsvoice",
        url: "https://raw.githubusercontent.com/icn-lab/htsvoice-tohoku-f01/8e3306021db135c265f5eda5f062dc489707ddf8/tohoku-f01-neutral.htsvoice",
        bytes: 2154716,
        sha256: "ded6acb4243b93cc50896199d67b00a7c487662bfcdcd3f9f30a4fb0444b0b46",
    },
];
/// Va con la versión de jpreprocess: al cambiar una hay que cambiar el otro.
#[cfg(not(target_os = "macos"))]
const DICCIONARIO: Archivo = Archivo {
    nombre: "naist-jdic.tar.gz",
    url: "https://github.com/jpreprocess/jpreprocess/releases/download/v0.17.0/naist-jdic-jpreprocess.tar.gz",
    bytes: 16484063,
    sha256: "d4eeca55d17830325c8d837f12dd003c60d9ccc2ed89dabbbe6fb02c1e275a74",
};
#[cfg(target_os = "windows")]
const PIPER: Archivo = Archivo {
    nombre: "piper.zip",
    url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip",
    bytes: 22477236,
    sha256: "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea",
};
#[cfg(target_os = "linux")]
const PIPER: Archivo = Archivo {
    nombre: "piper.tar.gz",
    url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_x86_64.tar.gz",
    bytes: 26460462,
    sha256: "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
};

/// Lo que se descomprime, y en qué carpeta queda.
#[cfg(not(target_os = "macos"))]
const PAQUETES: [(&str, &Archivo); 2] = [("piper", &PIPER), ("naist-jdic", &DICCIONARIO)];

pub fn oido(datos: &Path) -> PathBuf {
    datos.join(OIDO.nombre)
}

/// Baja lo que falte. Avisa de cuánto lleva y del total, en bytes.
pub fn completar(datos: &Path, con_oido: bool, avance: &dyn Fn(u64, u64)) -> Result<()> {
    let mut faltan: Vec<&Archivo> = Vec::new();
    if con_oido {
        faltan.push(&OIDO);
    }
    #[cfg(not(target_os = "macos"))]
    {
        faltan.extend(&VOCES);
        for (carpeta, paquete) in PAQUETES {
            if !datos.join(carpeta).exists() {
                faltan.push(paquete);
            }
        }
    }
    faltan.retain(|a| !datos.join(a.nombre).exists());
    let total = faltan.iter().map(|a| a.bytes).sum();
    let mut antes = 0;
    for a in faltan {
        bajar(a, datos, &|n| avance(antes + n, total)).with_context(|| format!("no se pudo descargar {}", a.nombre))?;
        antes += a.bytes;
    }
    #[cfg(not(target_os = "macos"))]
    for (carpeta, paquete) in PAQUETES {
        instalar(paquete, carpeta, datos)?;
    }
    Ok(())
}

fn bajar(a: &Archivo, datos: &Path, avance: &dyn Fn(u64)) -> Result<()> {
    let agente: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut cuerpo = agente.get(a.url).call()?.into_body().into_reader();
    let parcial = datos.join(format!("{}.parcial", a.nombre));
    let mut f = fs::File::create(&parcial)?;
    let (mut huella, mut van, mut trozo) = (Sha256::new(), 0, vec![0; 1 << 18]);
    loop {
        let n = cuerpo.read(&mut trozo)?;
        if n == 0 {
            break;
        }
        f.write_all(&trozo[..n])?;
        huella.update(&trozo[..n]);
        van += n as u64;
        avance(van.min(a.bytes));
    }
    f.sync_all()?;
    drop(f);
    ensure!(hex(&huella.finalize()) == a.sha256, "la descarga ha llegado dañada");
    Ok(fs::rename(parcial, datos.join(a.nombre))?)
}

/// `tar` viene con Linux y con Windows 10 en adelante, donde también abre los zip.
#[cfg(not(target_os = "macos"))]
fn instalar(a: &Archivo, carpeta: &str, datos: &Path) -> Result<()> {
    let paquete = datos.join(a.nombre);
    if !paquete.exists() {
        return Ok(());
    }
    let dir = tempfile::Builder::new().prefix("abriendo-").tempdir_in(datos)?;
    let mut tar = std::process::Command::new("tar");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut tar, 0x0800_0000); // CREATE_NO_WINDOW
    let bien = tar.arg("-xf").arg(&paquete).arg("-C").arg(dir.path()).status().context("falta tar")?.success();
    ensure!(bien, "no se pudo abrir {}", a.nombre);
    fs::rename(dir.path().join(carpeta), datos.join(carpeta))?;
    Ok(fs::remove_file(paquete)?)
}
