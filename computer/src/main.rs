//! Orbot on the computer: lets you talk to Claude or Codex from a Playdate, wherever it is.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // no black window behind

mod cipher;
mod consoles;
mod downloads;
mod pairing;
mod platform;
mod history;
mod ai;
mod language;
#[cfg(not(target_os = "macos"))]
mod japanese;
mod protocol;
mod bridge;
mod service;
mod session;
mod window;
mod texts;
mod voice;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use anyhow::Result;
use language::ui_text;
use service::Service;
use tokio::sync::mpsc;

pub struct App {
    home: PathBuf,
    folder: PathBuf,
    settings: ai::Settings,
    /// The ones available and chosen in the window; the first is used until the console picks another.
    engines: Vec<ai::Engine>,
    own_chats: history::OwnChats,
    /// The last chat, to resume it if the connection drops.
    last: Mutex<Option<(Instant, ai::Engine, String)>>,
    synth: voice::Synth,
    bridge: String,
    consoles: consoles::Consoles,
    identity: cipher::Identity,
    transcriber: Arc<voice::Transcriber>,
    panel: Arc<service::Panel>,
}

fn main() -> Result<()> {
    platform::find_programs();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let service = Service::new()?;
    let lock = std::fs::File::create(service.data.join("open.lock"))?;
    let repeated = lock.try_lock().is_err(); // two at once would steal each other's connection
    let rt = tokio::runtime::Runtime::new()?;
    if !repeated {
        rt.spawn(service.clone().run());
    }
    if std::env::args().any(|a| a == "--terminal") {
        anyhow::ensure!(!repeated, ui_text("Orbot ya está abierto.", "Orbot is already open."));
        rt.block_on(terminal(service));
    } else {
        window::open(service, rt.handle().clone(), repeated)?;
    }
    platform::exit()
}

/// Without a window, for servers and tests: each line typed is a code.
async fn terminal(service: Arc<Service>) {
    println!("{}", ui_text("Escribe aquí el código de la Playdate.", "Type the code from your Playdate here."));
    let (tx, mut lines) = mpsc::unbounded_channel();
    std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
    loop {
        tokio::select! {
            Some(l) = lines.recv() => if !l.trim().is_empty() {
                let (Ok(t) | Err(t)) = service.pair(&l).await;
                println!("{t}");
            },
            _ = tokio::signal::ctrl_c() => return,
        }
    }
}
