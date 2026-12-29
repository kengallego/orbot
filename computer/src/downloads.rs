//! What Orbot needs and doesn't fit in the program: speech recognition and, outside the Mac, the voice that speaks.
//! It is downloaded once and its hash is checked.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use crate::language::ui_text;
use crate::consoles::hex;

pub struct Asset {
    name: &'static str,
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
}

macro_rules! whisper {
    ($name:literal, $bytes:literal, $sha:literal) => {
        Asset {
            name: $name,
            url: concat!(
                "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
                $name
            ),
            bytes: $bytes,
            sha256: $sha,
        }
    };
}

#[cfg(not(target_os = "macos"))]
macro_rules! voice {
    ($name:literal, $folder:literal, $bytes:literal, $sha:literal) => {
        Asset {
            name: $name,
            url: concat!(
                "https://huggingface.co/rhasspy/piper-voices/resolve/375a0fe641dea077c2a47b4e9a056d6da521eed3/",
                $folder,
                $name
            ),
            bytes: $bytes,
            sha256: $sha,
        }
    };
}

/// On Apple Silicon Macs the GPU can handle the large model; elsewhere, the small one is what runs smoothly.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const TRANSCRIBER: Asset = whisper!(
    "ggml-large-v3-turbo-q5_0.bin",
    574041195,
    "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"
);
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
const TRANSCRIBER: Asset =
    whisper!("ggml-small-q5_1.bin", 190085487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb");

/// Piper (MIT) with freely usable voices: davefx is CC0 and LJ Speech is public domain.
/// Later revisions of the voices changed format and this Piper can't read them.
#[cfg(not(target_os = "macos"))]
const VOICES: [Asset; 5] = [
    voice!("es_ES-davefx-medium.onnx", "es/es_ES/davefx/medium/", 63201294, "6658b03b1a6c316ee4c265a9896abc1393353c2d9e1bca7d66c2c442e222a917"),
    voice!("es_ES-davefx-medium.onnx.json", "es/es_ES/davefx/medium/", 4817, "0e0dda87c732f6f38771ff274a6380d9252f327dca77aa2963d5fbdf9ec54842"),
    voice!("en_US-ljspeech-medium.onnx", "en/en_US/ljspeech/medium/", 63531379, "6f52a751e2349abe7a76735eb09dc1875298c77ea2342ffd2fef79ff81b87f22"),
    voice!("en_US-ljspeech-medium.onnx.json", "en/en_US/ljspeech/medium/", 4972, "141d612cc0a95ed7efc1ca936b845c2364967f2e9217c5dbfcf69fc4d6c65860"),
    // Japanese, for japanese.rs: HTS voice tohoku-f01, © 2015 Ito-Nose Laboratory, Tohoku University (CC BY 4.0)
    Asset {
        name: "tohoku-f01-neutral.htsvoice",
        url: "https://raw.githubusercontent.com/icn-lab/htsvoice-tohoku-f01/8e3306021db135c265f5eda5f062dc489707ddf8/tohoku-f01-neutral.htsvoice",
        bytes: 2154716,
        sha256: "ded6acb4243b93cc50896199d67b00a7c487662bfcdcd3f9f30a4fb0444b0b46",
    },
];
/// Tied to the jpreprocess version: when one changes, the other must change too.
#[cfg(not(target_os = "macos"))]
const DICTIONARY: Asset = Asset {
    name: "naist-jdic.tar.gz",
    url: "https://github.com/jpreprocess/jpreprocess/releases/download/v0.17.0/naist-jdic-jpreprocess.tar.gz",
    bytes: 16484063,
    sha256: "d4eeca55d17830325c8d837f12dd003c60d9ccc2ed89dabbbe6fb02c1e275a74",
};
#[cfg(target_os = "windows")]
const PIPER: Asset = Asset {
    name: "piper.zip",
    url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip",
    bytes: 22477236,
    sha256: "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea",
};
#[cfg(target_os = "linux")]
const PIPER: Asset = Asset {
    name: "piper.tar.gz",
    url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_x86_64.tar.gz",
    bytes: 26460462,
    sha256: "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
};

/// What gets unpacked, and the folder it ends up in.
#[cfg(not(target_os = "macos"))]
const PACKAGES: [(&str, &Asset); 2] = [("piper", &PIPER), ("naist-jdic", &DICTIONARY)];

pub fn transcriber(data: &Path) -> PathBuf {
    data.join(TRANSCRIBER.name)
}

/// Downloads whatever is missing. Reports progress and the total, in bytes.
pub fn complete(data: &Path, with_transcriber: bool, progress: &dyn Fn(u64, u64)) -> Result<()> {
    let mut missing: Vec<&Asset> = Vec::new();
    if with_transcriber {
        missing.push(&TRANSCRIBER);
    }
    #[cfg(not(target_os = "macos"))]
    {
        missing.extend(&VOICES);
        for (folder, package) in PACKAGES {
            if !data.join(folder).exists() {
                missing.push(package);
            }
        }
    }
    missing.retain(|a| !data.join(a.name).exists());
    let total = missing.iter().map(|a| a.bytes).sum();
    let mut before = 0;
    for a in missing {
        download(a, data, &|n| progress(before + n, total)).with_context(|| format!("{} {}", ui_text("No se pudo descargar", "Could not download"), a.name))?;
        before += a.bytes;
    }
    #[cfg(not(target_os = "macos"))]
    for (folder, package) in PACKAGES {
        install(package, folder, data)?;
    }
    Ok(())
}

fn download(a: &Asset, data: &Path, progress: &dyn Fn(u64)) -> Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut body = agent.get(a.url).call()?.into_body().into_reader();
    let partial = data.join(format!("{}.partial", a.name));
    let mut f = fs::File::create(&partial)?;
    let (mut hash, mut done, mut chunk) = (Sha256::new(), 0, vec![0; 1 << 18]);
    loop {
        let n = body.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        f.write_all(&chunk[..n])?;
        hash.update(&chunk[..n]);
        done += n as u64;
        progress(done.min(a.bytes));
    }
    f.sync_all()?;
    drop(f);
    ensure!(hex(&hash.finalize()) == a.sha256, "{}", ui_text("La descarga ha llegado dañada", "The download arrived damaged"));
    Ok(fs::rename(partial, data.join(a.name))?)
}

/// `tar` ships with Linux and with Windows 10 onwards, where it also opens zip files.
#[cfg(not(target_os = "macos"))]
fn install(a: &Asset, folder: &str, data: &Path) -> Result<()> {
    let package = data.join(a.name);
    if !package.exists() {
        return Ok(());
    }
    let dir = tempfile::Builder::new().prefix("unpacking-").tempdir_in(data)?;
    let mut tar = std::process::Command::new("tar");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut tar, 0x0800_0000); // CREATE_NO_WINDOW
    let ok = tar.arg("-xf").arg(&package).arg("-C").arg(dir.path()).status().context(ui_text("Falta tar", "tar is missing"))?.success();
    ensure!(ok, "{} {}", ui_text("No se pudo abrir", "Could not open"), a.name);
    fs::rename(dir.path().join(folder), data.join(folder))?;
    Ok(fs::remove_file(package)?)
}
