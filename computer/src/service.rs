//! Starts Orbot and reports how it is going, for the window and the terminal.

use std::{
    env,
    path::{Path, PathBuf},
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
    App, cipher, consoles, downloads, pairing, platform, history,
    ai::{self, Engine},
    language::{Language, ui_text},
    bridge, voice,
};

/// Address of the bridge; the same one that is baked into the console.
const BRIDGE: &str = include_str!("../../bridge.txt");

/// What is chosen in the window. The ORBOT_… variables override it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(alias = "carpeta")]
    pub folder: Option<PathBuf>,
    #[serde(alias = "cambios")]
    pub changes: bool,
    /// The AIs the console can use. It only offers these; nothing else can be turned on from there.
    pub use_claude: bool,
    pub use_codex: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { folder: None, changes: false, use_claude: true, use_codex: true }
    }
}

impl Settings {
    fn uses(&self, engine: Engine) -> bool {
        if engine == Engine::Claude { self.use_claude } else { self.use_codex }
    }
}

#[derive(Clone, PartialEq)]
pub enum Stage {
    Preparing,
    NeedsFolder,
    NeedsAi,
    NoneChosen,
    Downloading(u64, u64),
    Loading,
    Ready,
    Failed(String),
}

/// What is visible from outside.
pub struct Panel {
    pub stage: Mutex<Stage>,
    pub bridge: AtomicBool,
    pub console: AtomicBool,
    /// Installed and signed in, whether chosen or not.
    pub installed: Mutex<Vec<Engine>>,
}

pub struct Service {
    pub data: PathBuf,
    pub panel: Arc<Panel>,
    settings: Mutex<Settings>,
    app: Mutex<Option<Arc<App>>>,
    changed: Notify,
}

/// Up to 0.9 these files had Spanish names. The lock keeps working if an older Orbot still has it open.
fn rename_old_files(data: &Path) {
    let names = [
        ("abierto.lock", "open.lock"),
        ("ajustes.json", "settings.json"),
        ("charlas.json", "chats.json"),
        ("consolas.json", "consoles.json"),
        ("identidad.key", "identity.key"),
    ];
    for (old, new) in names.map(|(old, new)| (data.join(old), data.join(new))) {
        if old.exists() && !new.exists() {
            let _ = std::fs::rename(old, new);
        }
    }
}

fn variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.is_empty())
}

impl Service {
    pub fn new() -> Result<Arc<Self>> {
        let data = variable("ORBOT_DATA").map_or_else(platform::data, |d| Ok(d.into()))?;
        platform::private_dir(&data)?;
        rename_old_files(&data);
        let saved = std::fs::read(data.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let panel = Panel { stage: Mutex::new(Stage::Preparing), bridge: false.into(), console: false.into(), installed: Mutex::default() };
        Ok(Arc::new(Self {
            data,
            panel: Arc::new(panel),
            settings: Mutex::new(saved.unwrap_or_default()),
            app: Mutex::default(),
            changed: Notify::new(),
        }))
    }

    pub fn settings(&self) -> Settings {
        let mut a = self.settings.lock().unwrap().clone();
        a.folder = variable("ORBOT_FOLDER").map(PathBuf::from).or(a.folder).filter(|c| c.is_dir());
        a.changes = variable("ORBOT_CHANGES").map_or(a.changes, |v| v == "yes");
        if let Some(v) = variable("ORBOT_AI") {
            (a.use_claude, a.use_codex) = (v != "codex", v != "claude");
        }
        a
    }

    /// Saves and applies: the console reconnects by itself.
    pub fn apply(&self, updated: Settings) -> Result<()> {
        std::fs::write(self.data.join("settings.json"), serde_json::to_vec_pretty(&updated)?)?;
        *self.settings.lock().unwrap() = updated;
        self.retry();
        Ok(())
    }

    pub fn retry(&self) {
        self.changed.notify_one();
    }

    pub fn app(&self) -> Option<Arc<App>> {
        self.app.lock().unwrap().clone()
    }

    fn set_stage(&self, stage: Stage) {
        let mut current = self.panel.stage.lock().unwrap();
        if std::mem::discriminant(&*current) != std::mem::discriminant(&stage) {
            println!("{}", stage.text());
        }
        *current = stage;
    }

    pub async fn run(self: Arc<Self>) {
        let mut transcriber = None;
        loop {
            match self.prepare(&mut transcriber).await {
                Ok(Some(app)) => {
                    let connection = tokio::spawn(bridge::run(app.clone()));
                    *self.app.lock().unwrap() = Some(app);
                    self.set_stage(Stage::Ready);
                    self.changed.notified().await;
                    connection.abort(); // the chat in progress ends when it loses the connection
                    self.app.lock().unwrap().take();
                    self.panel.bridge.store(false, SeqCst);
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("{e:#}");
                    self.set_stage(Stage::Failed(format!("{e:#}")));
                }
            }
            tokio::select! {
                () = self.changed.notified() => {}
                () = sleep(Duration::from_secs(10)) => {}
            }
        }
    }

    /// Nothing if something is missing that the person has to do; the panel already says so.
    async fn prepare(&self, transcriber: &mut Option<Arc<voice::Transcriber>>) -> Result<Option<Arc<App>>> {
        let chosen = self.settings();
        let Some(folder) = chosen.folder.clone() else {
            self.set_stage(Stage::NeedsFolder);
            return Ok(None);
        };
        let mut engines = Vec::new();
        for m in [Engine::Claude, Engine::Codex] {
            if m.available().await {
                engines.push(m);
            }
        }
        *self.panel.installed.lock().unwrap() = engines.clone();
        if engines.is_empty() {
            self.set_stage(Stage::NeedsAi);
            return Ok(None);
        }
        engines.retain(|&m| chosen.uses(m));
        if engines.is_empty() {
            self.set_stage(Stage::NoneChosen);
            return Ok(None);
        }

        let synth = voice::Synth::new(&self.data, Language::ALL.map(|l| variable(&format!("ORBOT_VOICE_{}", l.code().to_uppercase()))));
        let transcriber = match transcriber {
            Some(o) => o.clone(),
            None => {
                let own = variable("ORBOT_WHISPER").map(PathBuf::from);
                let (data, panel) = (self.data.clone(), self.panel.clone());
                let with_transcriber = own.is_none();
                tokio::task::spawn_blocking(move || {
                    downloads::complete(&data, with_transcriber, &|done, total| {
                        *panel.stage.lock().unwrap() = Stage::Downloading(done, total);
                    })
                })
                .await??;
                self.set_stage(Stage::Loading);
                let model = own.unwrap_or_else(|| downloads::transcriber(&self.data));
                let new = Arc::new(tokio::task::spawn_blocking(move || voice::Transcriber::load(&model)).await??);
                synth.check().await?;
                transcriber.insert(new).clone()
            }
        };

        Ok(Some(Arc::new(App {
            home: platform::home()?,
            folder: dunce::canonicalize(folder).context(ui_text("No existe la carpeta elegida", "The chosen folder doesn't exist"))?,
            settings: ai::Settings {
                claude_model: variable("ORBOT_MODEL").unwrap_or_else(|| "haiku".into()),
                codex_model: variable("ORBOT_CODEX_MODEL"),
                language: Default::default(),
                changes: chosen.changes,
            },
            engines,
            own_chats: history::OwnChats::open(&self.data),
            last: Default::default(),
            synth,
            bridge: variable("ORBOT_BRIDGE").unwrap_or_else(|| BRIDGE.trim().to_owned()),
            consoles: consoles::Consoles::open(&self.data)?,
            identity: cipher::Identity::open(&self.data)?,
            transcriber,
            panel: self.panel.clone(),
        })))
    }

    /// Pairs the Playdate showing that code and returns what to say.
    pub async fn pair(&self, typed: &str) -> Result<String, String> {
        let code: String = typed.chars().filter(char::is_ascii_digit).collect();
        if code.len() != 9 {
            return Err(ui_text("El código tiene 9 cifras.", "The code has 9 digits.").into());
        }
        let Some(app) = self.app() else {
            return Err(ui_text("Orbot aún se está preparando.", "Orbot is still getting ready.").into());
        };
        match pairing::pair(&app, &code).await {
            Ok(()) => Ok(ui_text("Playdate conectada. No hace falta repetirlo.", "Playdate paired. You won't need to do this again.").into()),
            Err(e) => {
                eprintln!("{e:#}");
                Err(e.to_string())
            }
        }
    }
}

impl Stage {
    pub fn text(&self) -> String {
        match self {
            Stage::Preparing => ui_text("Abriendo Orbot…", "Opening Orbot…").into(),
            Stage::NeedsFolder => ui_text("Elige una carpeta para empezar", "Choose a folder to start").into(),
            Stage::NeedsAi => ui_text("Instala Claude Code o Codex", "Install Claude Code or Codex").into(),
            Stage::NoneChosen => ui_text("Marca Claude, Codex o los dos", "Tick Claude, Codex or both").into(),
            Stage::Downloading(done, total) => {
                let mb = |b: &u64| b / 1_000_000;
                format!("{} {} / {} MB", ui_text("Descargando las voces:", "Downloading voices:"), mb(done), mb(total))
            }
            Stage::Loading => ui_text("Preparando las voces…", "Getting the voices ready…").into(),
            Stage::Ready => ui_text("Listo", "Ready").into(),
            Stage::Failed(e) => e.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_0_9_keep_the_folder_and_use_both_ais() {
        let s: Settings = serde_json::from_str(r#"{"carpeta":"/a","cambios":true,"codex":false}"#).unwrap();
        assert_eq!((s.folder, s.changes), (Some("/a".into()), true));
        assert!(s.use_claude && s.use_codex);
    }

    #[test]
    fn only_the_chosen_ais_are_used() {
        let s = Settings { use_claude: false, ..Default::default() };
        assert!(!s.uses(Engine::Claude) && s.uses(Engine::Codex));
    }
}
