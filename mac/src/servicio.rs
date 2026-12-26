//! Pone Orbot en marcha y cuenta cómo va, para la ventana y para la terminal.

use std::{
    env,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::{sync::Notify, time::sleep};

use crate::{
    App, cifra, consolas, descargas, emparejar, equipo, historial,
    ia::{self, Motor},
    idioma::aqui,
    puente, voz,
};

/// Dirección del puente; la misma que se graba en la consola.
const PUENTE: &str = include_str!("../../puente.txt");

/// Lo que se elige en la ventana. Las variables ORBOT_… mandan sobre ello.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ajustes {
    pub carpeta: Option<PathBuf>,
    pub cambios: bool,
    pub codex: bool,
}

#[derive(Clone, PartialEq)]
pub enum Paso {
    Preparando,
    FaltaCarpeta,
    FaltaIa,
    Descargando(u64, u64),
    Cargando,
    Listo,
    Fallo(String),
}

/// Lo que se ve desde fuera.
pub struct Panel {
    pub paso: Mutex<Paso>,
    pub puente: AtomicBool,
    pub consola: AtomicBool,
}

pub struct Servicio {
    pub datos: PathBuf,
    pub panel: Arc<Panel>,
    ajustes: Mutex<Ajustes>,
    app: Mutex<Option<Arc<App>>>,
    cambio: Notify,
}

fn variable(nombre: &str) -> Option<String> {
    env::var(nombre).ok().filter(|v| !v.is_empty())
}

impl Servicio {
    pub fn nuevo() -> Result<Arc<Self>> {
        let datos = variable("ORBOT_DATOS").map_or_else(equipo::datos, |d| Ok(d.into()))?;
        equipo::carpeta_privada(&datos)?;
        let guardados = std::fs::read(datos.join("ajustes.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let panel = Panel { paso: Mutex::new(Paso::Preparando), puente: false.into(), consola: false.into() };
        Ok(Arc::new(Self {
            datos,
            panel: Arc::new(panel),
            ajustes: Mutex::new(guardados.unwrap_or_default()),
            app: Mutex::default(),
            cambio: Notify::new(),
        }))
    }

    pub fn ajustes(&self) -> Ajustes {
        let mut a = self.ajustes.lock().unwrap().clone();
        a.carpeta = variable("ORBOT_CARPETA").map(PathBuf::from).or(a.carpeta).filter(|c| c.is_dir());
        a.cambios = variable("ORBOT_CAMBIOS").map_or(a.cambios, |v| v == "si");
        a.codex = variable("ORBOT_IA").map_or(a.codex, |v| v == "codex");
        a
    }

    /// Guarda y aplica: la consola se vuelve a conectar sola.
    pub fn ajustar(&self, nuevos: Ajustes) -> Result<()> {
        std::fs::write(self.datos.join("ajustes.json"), serde_json::to_vec_pretty(&nuevos)?)?;
        *self.ajustes.lock().unwrap() = nuevos;
        self.reintentar();
        Ok(())
    }

    pub fn reintentar(&self) {
        self.cambio.notify_one();
    }

    pub fn app(&self) -> Option<Arc<App>> {
        self.app.lock().unwrap().clone()
    }

    fn poner(&self, paso: Paso) {
        let mut actual = self.panel.paso.lock().unwrap();
        if std::mem::discriminant(&*actual) != std::mem::discriminant(&paso) {
            println!("{}", paso.texto());
        }
        *actual = paso;
    }

    pub async fn mantener(self: Arc<Self>) {
        let mut oido = None;
        loop {
            match self.preparar(&mut oido).await {
                Ok(Some(app)) => {
                    let conexion = tokio::spawn(puente::mantener(app.clone()));
                    *self.app.lock().unwrap() = Some(app);
                    self.poner(Paso::Listo);
                    self.cambio.notified().await;
                    conexion.abort(); // la charla en marcha termina al quedarse sin conexión
                    self.app.lock().unwrap().take();
                    self.panel.puente.store(false, SeqCst);
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("{e:#}");
                    self.poner(Paso::Fallo(format!("{e:#}")));
                }
            }
            tokio::select! {
                () = self.cambio.notified() => {}
                () = sleep(Duration::from_secs(10)) => {}
            }
        }
    }

    /// Nada si falta algo que tiene que hacer la persona; ya está dicho en el panel.
    async fn preparar(&self, oido: &mut Option<Arc<voz::Oido>>) -> Result<Option<Arc<App>>> {
        let elegidos = self.ajustes();
        let Some(carpeta) = elegidos.carpeta else {
            self.poner(Paso::FaltaCarpeta);
            return Ok(None);
        };
        let mut motores = Vec::new();
        for m in [Motor::Claude, Motor::Codex] {
            if m.disponible().await {
                motores.push(m);
            }
        }
        if motores.is_empty() {
            self.poner(Paso::FaltaIa);
            return Ok(None);
        }
        if elegidos.codex {
            motores.reverse();
        }

        let boca = voz::Boca::nueva(&self.datos, ["ORBOT_VOZ", "ORBOT_VOZ_INGLES", "ORBOT_VOZ_JAPONES"].map(variable));
        let oido = match oido {
            Some(o) => o.clone(),
            None => {
                let propio = variable("ORBOT_WHISPER").map(PathBuf::from);
                let (datos, panel) = (self.datos.clone(), self.panel.clone());
                let con_oido = propio.is_none();
                tokio::task::spawn_blocking(move || {
                    descargas::completar(&datos, con_oido, &|van, total| {
                        *panel.paso.lock().unwrap() = Paso::Descargando(van, total);
                    })
                })
                .await??;
                self.poner(Paso::Cargando);
                let modelo = propio.unwrap_or_else(|| descargas::oido(&self.datos));
                let nuevo = Arc::new(tokio::task::spawn_blocking(move || voz::Oido::cargar(&modelo)).await??);
                boca.probar().await?;
                oido.insert(nuevo).clone()
            }
        };

        Ok(Some(Arc::new(App {
            casa: equipo::casa()?,
            carpeta: dunce::canonicalize(carpeta).context("No existe la carpeta elegida")?,
            ajustes: ia::Ajustes {
                modelo_claude: variable("ORBOT_MODELO").unwrap_or_else(|| "haiku".into()),
                modelo_codex: variable("ORBOT_MODELO_CODEX"),
                idioma: Default::default(),
                cambios: elegidos.cambios,
            },
            motores,
            propias: historial::Propias::abrir(&self.datos),
            ultima: Default::default(),
            boca,
            puente: variable("ORBOT_PUENTE").unwrap_or_else(|| PUENTE.trim().to_owned()),
            consolas: consolas::Consolas::abrir(&self.datos)?,
            identidad: cifra::Identidad::abrir(&self.datos)?,
            oido,
            panel: self.panel.clone(),
        })))
    }

    /// Conecta la Playdate que muestra ese código y devuelve qué decir.
    pub async fn emparejar(&self, escrito: &str) -> Result<String, String> {
        let codigo: String = escrito.chars().filter(char::is_ascii_digit).collect();
        if codigo.len() != 9 {
            return Err(aqui("El código tiene 9 cifras.", "The code has 9 digits.").into());
        }
        let Some(app) = self.app() else {
            return Err(aqui("Orbot aún se está preparando.", "Orbot is still getting ready.").into());
        };
        match emparejar::emparejar(&app, &codigo).await {
            Ok(()) => Ok(aqui("Playdate conectada. No hace falta repetirlo.", "Playdate paired. You won't need to do this again.").into()),
            Err(e) => {
                eprintln!("{e:#}");
                Err(e.to_string())
            }
        }
    }
}

impl Paso {
    pub fn texto(&self) -> String {
        match self {
            Paso::Preparando => aqui("Abriendo Orbot…", "Opening Orbot…").into(),
            Paso::FaltaCarpeta => aqui("Elige una carpeta para empezar", "Choose a folder to start").into(),
            Paso::FaltaIa => aqui("Instala Claude Code o Codex", "Install Claude Code or Codex").into(),
            Paso::Descargando(van, total) => {
                let mb = |b: &u64| b / 1_000_000;
                format!("{} {} / {} MB", aqui("Descargando las voces:", "Downloading voices:"), mb(van), mb(total))
            }
            Paso::Cargando => aqui("Preparando las voces…", "Getting the voices ready…").into(),
            Paso::Listo => aqui("Listo", "Ready").into(),
            Paso::Fallo(e) => e.clone(),
        }
    }
}
