//! Orbot en el ordenador: deja hablar con Claude o Codex desde una Playdate, esté donde esté.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // sin ventana negra detrás

mod cifra;
mod consolas;
mod descargas;
mod emparejar;
mod equipo;
mod historial;
mod ia;
mod idioma;
#[cfg(not(target_os = "macos"))]
mod japones;
mod protocolo;
mod puente;
mod servicio;
mod sesion;
mod ventana;
mod voz;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use anyhow::Result;
use idioma::aqui;
use servicio::Servicio;
use tokio::sync::mpsc;

pub struct App {
    casa: PathBuf,
    carpeta: PathBuf,
    ajustes: ia::Ajustes,
    /// Los disponibles; el primero es el de las charlas nuevas.
    motores: Vec<ia::Motor>,
    propias: historial::Propias,
    /// La última charla, para retomarla si se corta la conexión.
    ultima: Mutex<Option<(Instant, ia::Motor, String)>>,
    boca: voz::Boca,
    puente: String,
    consolas: consolas::Consolas,
    identidad: cifra::Identidad,
    oido: Arc<voz::Oido>,
    panel: Arc<servicio::Panel>,
}

fn main() -> Result<()> {
    equipo::encontrar_programas();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let servicio = Servicio::nuevo()?;
    let cerrojo = std::fs::File::create(servicio.datos.join("abierto.lock"))?;
    let repetido = cerrojo.try_lock().is_err(); // dos a la vez se quitarían la conexión
    let rt = tokio::runtime::Runtime::new()?;
    if !repetido {
        rt.spawn(servicio.clone().mantener());
    }
    if std::env::args().any(|a| a == "--terminal") {
        anyhow::ensure!(!repetido, aqui("Orbot ya está abierto.", "Orbot is already open."));
        rt.block_on(terminal(servicio));
    } else {
        ventana::abrir(servicio, rt.handle().clone(), repetido)?;
    }
    equipo::salir()
}

/// Sin ventana, para servidores y pruebas: cada línea que se escribe es un código.
async fn terminal(servicio: Arc<Servicio>) {
    println!("{}", aqui("Escribe aquí el código de la Playdate.", "Type the code from your Playdate here."));
    let (tx, mut lineas) = mpsc::unbounded_channel();
    std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
    loop {
        tokio::select! {
            Some(l) = lineas.recv() => if !l.trim().is_empty() {
                let (Ok(t) | Err(t)) = servicio.emparejar(&l).await;
                println!("{t}");
            },
            _ = tokio::signal::ctrl_c() => return,
        }
    }
}
