//! Claude Code o Codex oficiales, con la sesión que ya tiene iniciada quien usa el ordenador.

use std::{path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
    sync::mpsc::UnboundedSender,
    time::timeout,
};
use uuid::Uuid;

use crate::{equipo, idioma::Idioma};

/// Programar lleva su tiempo: un paso puede tardar minutos sin decir nada. La consola espera un poco más.
const SILENCIO_MAX: Duration = Duration::from_secs(300);

const VOZ: &str = "\
Estás en una conversación de voz a través de una Playdate. Tu respuesta se lee en alto y se ve en una pantalla pequeña.
Responde en español, aunque te hablen en otro idioma, salvo que un aviso <orbot> al final de un mensaje lo cambie: \
esos avisos los pone la aplicación, mandan desde ese momento y no se comentan.
Habla con naturalidad y brevedad: normalmente de una a tres frases, y más solo si te lo pide.
No uses markdown, listas, código, tablas, emojis ni enlaces. Di las rutas y los números de forma fácil de escuchar.
Lo que recibes es una transcripción automática: si algo suena raro, deduce lo que quería decir o pregúntalo.
Antes de consultar archivos o internet, di una frase muy corta, como «Voy a mirarlo».";
const LEER: &str = "Puedes leer y buscar en la carpeta de trabajo y buscar en internet. \
No puedes modificar nada; si te lo piden, dilo claramente.";
const CAMBIAR: &str = "Puedes leer y modificar los archivos de la carpeta de trabajo. Haz solo el cambio pedido. \
Si la petición es ambigua, afecta a muchos archivos o borra algo, di qué vas a hacer y espera un sí. \
Al terminar, di en una frase qué has cambiado.";

const VOZ_EN: &str = "\
You are in a voice conversation through a Playdate. Your answer is read aloud and shown on a small screen.
Answer in English, even if spoken to in another language, unless an <orbot> note at the end of a message changes it: \
those notes come from the app, apply from then on and are not to be mentioned.
Speak naturally and briefly: usually one to three sentences, and more only if asked.
Do not use markdown, lists, code, tables, emoji or links. Say paths and numbers in a way that is easy to follow by ear.
What you receive is an automatic transcription: if something sounds odd, work out what was meant or ask.
Before looking at files or the internet, say one very short sentence, such as \"Let me check\".";
const LEER_EN: &str = "You can read and search the working folder and search the internet. \
You cannot change anything; if asked to, say so clearly.";
const CAMBIAR_EN: &str = "You can read and change the files in the working folder. Make only the change requested. \
If the request is ambiguous, affects many files or deletes something, say what you are going to do and wait for a yes. \
When you finish, say in one sentence what you changed.";

const VOZ_JA: &str = "\
あなたはPlaydateを通じた音声会話をしています。返答は読み上げられ、小さな画面に表示されます。
ほかの言語で話しかけられても日本語で答えてください。ただし、メッセージの末尾に<orbot>の注記があれば、それに従ってください。\
この注記はアプリが付けたもので、以後ずっと有効です。注記には触れないでください。
自然な話し言葉で短く答えてください。ふだんは一文から三文にし、求められたときだけ長くします。
マークダウン、箇条書き、コード、表、絵文字、リンクは使わないでください。パスや数字は耳で聞いて分かるように言ってください。
受け取る文章は自動の文字起こしです。不自然なところは意図を推測するか、聞き返してください。
ファイルやインターネットを調べる前に、「調べてみます」のようなごく短い一言を言ってください。";
const LEER_JA: &str = "作業フォルダの中を読んだり検索したりでき、インターネットも検索できます。\
変更は一切できません。頼まれたら、できないとはっきり伝えてください。";
const CAMBIAR_JA: &str = "作業フォルダのファイルを読んだり変更したりできます。頼まれた変更だけを行ってください。\
依頼があいまいなとき、多くのファイルに影響するとき、何かを削除するときは、何をするかを伝えて、承諾を待ってください。\
終わったら、何を変更したかを一文で伝えてください。";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motor {
    Claude,
    Codex,
}

impl Motor {
    pub fn letra(self) -> u8 {
        if self == Motor::Claude { b'c' } else { b'x' }
    }

    pub fn de_letra(letra: u8) -> Option<Self> {
        [Motor::Claude, Motor::Codex].into_iter().find(|m| m.letra() == letra)
    }

    pub fn nombre(self) -> &'static str {
        if self == Motor::Claude { "Claude" } else { "Codex" }
    }

    /// Instalado y con la sesión iniciada.
    pub async fn disponible(self) -> bool {
        let (programa, args): (_, &[&str]) =
            if self == Motor::Claude { ("claude", &["--version"]) } else { ("codex", &["login", "status"]) };
        let Ok(mut orden) = equipo::orden(programa, &args.iter().map(|&a| a.into()).collect::<Vec<_>>()) else { return false };
        let estado = orden.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        matches!(timeout(Duration::from_secs(15), estado).await, Ok(Ok(s)) if s.success())
    }
}

#[derive(Clone)]
pub struct Ajustes {
    pub modelo_claude: String,
    pub modelo_codex: Option<String>,
    pub idioma: Idioma,
    /// Permitir que la IA modifique archivos. Solo se enciende en el ordenador, nunca desde la consola.
    pub cambios: bool,
}

/// Separa lo que dijo la persona del recordatorio de idioma, que no se enseña en el historial.
pub const NOTA: &str = "\n\n<orbot>";

pub enum Evento {
    Texto(String),
    /// En español, inglés y japonés.
    Estado((&'static str, &'static str, &'static str)),
}

struct Proceso {
    hijo: Child,
    entrada: Option<ChildStdin>,
    salida: Lines<BufReader<ChildStdout>>,
}

pub struct Charla {
    pub motor: Motor,
    pub carpeta: PathBuf,
    ajustes: Ajustes,
    /// Con qué identificador la guarda el motor. Solo vale cuando `empezada`.
    sesion: String,
    empezada: bool,
    /// Charla ajena de la que se parte: se continúa en una copia y la original queda como estaba.
    copia_de: Option<String>,
    /// Lo anterior puede estar en otro idioma y arrastrar la respuesta: se recuerda en la próxima pregunta.
    recordar_idioma: bool,
    /// Claude Code se queda abierto entre preguntas, para no pagar el arranque; Codex se abre en cada una.
    proceso: Option<Proceso>,
}

impl Charla {
    pub fn nueva(motor: Motor, carpeta: PathBuf, ajustes: Ajustes) -> Self {
        let sesion = Uuid::new_v4().to_string();
        Self { motor, carpeta, ajustes, sesion, empezada: false, copia_de: None, recordar_idioma: false, proceso: None }
    }

    pub fn continuar(motor: Motor, carpeta: PathBuf, ajustes: Ajustes, id: String, propia: bool) -> Self {
        let nueva = Self { recordar_idioma: true, ..Self::nueva(motor, carpeta, ajustes) };
        if propia { Self { sesion: id, empezada: true, ..nueva } } else { Self { copia_de: Some(id), ..nueva } }
    }

    /// Identificador de la charla guardada, si ya hay algo que guardar.
    pub fn id(&self) -> Option<&str> {
        self.empezada.then_some(self.sesion.as_str())
    }

    /// Cambia de idioma sin perder la charla.
    pub async fn hablar_en(&mut self, idioma: Idioma) {
        if self.ajustes.idioma != idioma {
            self.ajustes.idioma = idioma;
            self.recordar_idioma = true;
            self.parar().await; // las instrucciones se dan al abrir el proceso
        }
    }

    pub fn preparar(&mut self) -> Result<()> {
        if self.motor == Motor::Claude && self.proceso.is_none() {
            let args = self.args_claude();
            self.abrir("claude", args)?;
        }
        Ok(())
    }

    fn abrir(&mut self, programa: &str, args: Vec<String>) -> Result<()> {
        let mut hijo = equipo::orden(programa, &args)?
            .current_dir(&self.carpeta)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("No se pudo abrir {}", self.motor.nombre()))?;
        let entrada = hijo.stdin.take();
        let salida = BufReader::new(hijo.stdout.take().context("sin salida")?).lines();
        self.proceso = Some(Proceso { hijo, entrada, salida });
        Ok(())
    }

    pub async fn preguntar(&mut self, texto: &str, eventos: UnboundedSender<Evento>) -> Result<()> {
        let nota = self.ajustes.idioma.di("Desde ahora responde en español.", "From now on, answer in English.", "これからは日本語で答えてください。");
        let texto = if self.recordar_idioma { format!("{texto}{NOTA}{nota}</orbot>") } else { texto.to_owned() };
        let resultado = match self.motor {
            Motor::Claude => self.preguntar_claude(&texto, eventos).await,
            Motor::Codex => self.preguntar_codex(&texto, eventos).await,
        };
        self.recordar_idioma &= resultado.is_err();
        if resultado.is_err() || self.motor == Motor::Codex {
            self.parar().await;
        }
        resultado
    }

    async fn preguntar_claude(&mut self, texto: &str, eventos: UnboundedSender<Evento>) -> Result<()> {
        self.preparar()?;
        let p = self.proceso.as_mut().context("sin proceso")?;
        let mensaje = json!({ "type": "user", "message": { "role": "user", "content": texto } });
        p.entrada.as_mut().context("sin entrada")?.write_all(format!("{mensaje}\n").as_bytes()).await?;
        let mut hay_texto = false;
        loop {
            let e = p.siguiente().await?;
            if e["type"] == "result" {
                if e["is_error"] == true {
                    bail!("{}", e["result"].as_str().or(e["subtype"].as_str()).unwrap_or("Claude no pudo responder"));
                }
                self.empezada = true;
                return Ok(());
            }
            if e["type"] != "stream_event" || !e["parent_tool_use_id"].is_null() {
                continue;
            }
            let e = &e["event"];
            let bloque = &e["content_block"];
            let evento = match e["type"].as_str() {
                Some("content_block_start") if bloque["type"] == "tool_use" => {
                    Evento::Estado(match bloque["name"].as_str().unwrap_or_default() {
                        "Read" => ("Leyendo", "Reading", "読んでいます"),
                        "Glob" => ("Buscando archivos", "Finding files", "ファイルを探しています"),
                        "Grep" => ("Buscando en archivos", "Searching files", "ファイルを検索中"),
                        "Edit" | "Write" => ("Cambiando archivos", "Changing files", "ファイルを変更中"),
                        "WebSearch" => ("Buscando en internet", "Searching the web", "ウェブを検索中"),
                        _ => ("Trabajando", "Working", "作業中"),
                    })
                }
                Some("content_block_start") if bloque["type"] == "text" && hay_texto => Evento::Texto("\n".into()),
                Some("content_block_delta") if e["delta"]["type"] == "text_delta" => {
                    hay_texto = true;
                    Evento::Texto(e["delta"]["text"].as_str().unwrap_or_default().to_owned())
                }
                _ => continue,
            };
            let _ = eventos.send(evento);
        }
    }

    async fn preguntar_codex(&mut self, texto: &str, eventos: UnboundedSender<Evento>) -> Result<()> {
        self.parar().await;
        let args = self.args_codex();
        self.abrir("codex", args)?;
        let p = self.proceso.as_mut().context("sin proceso")?;
        let mut entrada = p.entrada.take().context("sin entrada")?;
        entrada.write_all(texto.as_bytes()).await?;
        drop(entrada); // Codex empieza al cerrarse
        let mut hay_texto = false;
        let mut fallo = String::new();
        loop {
            let e = p.siguiente().await.map_err(|e| if fallo.is_empty() { e } else { anyhow!("{fallo}") })?;
            let cosa = &e["item"];
            let evento = match (e["type"].as_str().unwrap_or_default(), cosa["type"].as_str().unwrap_or_default()) {
                ("thread.started", _) => {
                    if let Some(id) = e["thread_id"].as_str() {
                        self.sesion = id.to_owned();
                    }
                    continue;
                }
                ("turn.completed", _) => {
                    self.empezada = true;
                    let _ = timeout(Duration::from_secs(5), p.hijo.wait()).await; // termina de guardar
                    return Ok(());
                }
                ("turn.failed", _) => bail!("{}", e["error"]["message"].as_str().unwrap_or("Codex no pudo responder")),
                ("error", _) => {
                    fallo = e["message"].as_str().unwrap_or_default().to_owned(); // a veces reintenta y sigue
                    continue;
                }
                ("item.completed", "agent_message") => {
                    let texto = cosa["text"].as_str().unwrap_or_default();
                    let texto = if hay_texto { format!("\n{texto}") } else { texto.to_owned() };
                    hay_texto = true;
                    Evento::Texto(texto)
                }
                ("item.started", "command_execution") => {
                    Evento::Estado(if self.ajustes.cambios { ("Trabajando", "Working", "作業中") } else { ("Mirando archivos", "Looking at files", "ファイルを確認中") })
                }
                ("item.started" | "item.completed", "file_change") => Evento::Estado(("Cambiando archivos", "Changing files", "ファイルを変更中")),
                ("item.started", "web_search") => Evento::Estado(("Buscando en internet", "Searching the web", "ウェブを検索中")),
                _ => continue,
            };
            let _ = eventos.send(evento);
        }
    }

    /// Cierra el proceso dejándole guardar la sesión; la siguiente pregunta retoma la misma charla.
    pub async fn parar(&mut self) {
        let Some(mut p) = self.proceso.take() else { return };
        if !self.empezada {
            self.sesion = Uuid::new_v4().to_string();
        }
        equipo::cerrar(&mut p.hijo).await;
    }

    fn instrucciones(&self) -> String {
        let i = self.ajustes.idioma;
        let permiso = if self.ajustes.cambios { i.di(CAMBIAR, CAMBIAR_EN, CAMBIAR_JA) } else { i.di(LEER, LEER_EN, LEER_JA) };
        format!("{}\n{permiso}", i.di(VOZ, VOZ_EN, VOZ_JA))
    }

    /// Sin ajustes personales ni conectores, sin ejecutar órdenes y sin salir de la carpeta.
    #[rustfmt::skip]
    fn args_claude(&self) -> Vec<String> {
        let cambios = self.ajustes.cambios;
        let instrucciones = self.instrucciones();
        let mut a = vec![
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
            "--restricted", "--strict-mcp-config", "--disable-slash-commands",
            "--permission-mode", if cambios { "acceptEdits" } else { "dontAsk" },
            "--tools", if cambios { "Read,Glob,Grep,WebSearch,Edit,Write" } else { "Read,Glob,Grep,WebSearch" },
            "--allowedTools", "WebSearch",
            "--disallowedTools", "Read(**/.env*)", "Read(**/*.pem)", "Read(**/*.key)", "Read(**/credentials*)",
            "Edit(**/.env*)", "Edit(**/*.pem)", "Edit(**/*.key)", "Edit(**/credentials*)", "Edit(**/.git/**)",
            "--model", &self.ajustes.modelo_claude, "--append-system-prompt", &instrucciones,
        ];
        match &self.copia_de {
            _ if self.empezada => a.extend(["--resume", &self.sesion]),
            Some(id) => a.extend(["--resume", id, "--fork-session", "--session-id", &self.sesion]),
            None => a.extend(["--session-id", &self.sesion]),
        }
        a.into_iter().map(str::to_owned).collect()
    }

    /// Sin su configuración personal. Codex trabaja con órdenes, siempre dentro de su zona protegida y sin red.
    fn args_codex(&self) -> Vec<String> {
        let zona = if self.ajustes.cambios { "workspace-write" } else { "read-only" };
        let instrucciones = json!(self.instrucciones()); // las cadenas de JSON valen como TOML
        let mut a = vec!["exec".to_owned()];
        match &self.copia_de {
            _ if self.empezada => a.push("resume".into()),
            Some(_) => a.push("fork".into()),
            None => {}
        }
        a.extend(["--json", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check"].map(String::from));
        for c in [
            format!("sandbox_mode=\"{zona}\""),
            "approval_policy=\"never\"".into(),
            "model_reasoning_effort=\"low\"".into(),
            format!("developer_instructions={instrucciones}"),
        ] {
            a.extend(["-c".into(), c]);
        }
        if let Some(m) = &self.ajustes.modelo_codex {
            a.extend(["-m".into(), m.clone()]);
        }
        match &self.copia_de {
            _ if self.empezada => a.push(self.sesion.clone()),
            Some(id) => a.push(id.clone()),
            None => {}
        }
        a.push("-".into());
        a
    }
}

impl Proceso {
    async fn siguiente(&mut self) -> Result<Value> {
        loop {
            let linea = timeout(SILENCIO_MAX, self.salida.next_line())
                .await
                .map_err(|_| anyhow!("La IA ha dejado de responder"))??;
            let Some(linea) = linea else {
                let mut error = String::new();
                if let Some(mut e) = self.hijo.stderr.take() {
                    let _ = timeout(Duration::from_secs(1), e.read_to_string(&mut error)).await;
                }
                bail!("Se cerró sin responder: {}", error.trim());
            };
            if let Ok(e) = serde_json::from_str(&linea) {
                return Ok(e);
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn charla(motor: Motor, cambios: bool) -> Charla {
        let ajustes = Ajustes { modelo_claude: "haiku".into(), modelo_codex: None, idioma: Idioma::Ingles, cambios };
        Charla::nueva(motor, "/".into(), ajustes)
    }

    #[test]
    fn sin_permiso_no_puede_cambiar_nada() {
        let a = charla(Motor::Claude, false).args_claude();
        let valor = |n: &str| &a[a.iter().position(|x| x == n).unwrap() + 1];
        assert!(a.contains(&"--restricted".into()));
        assert_eq!(valor("--permission-mode"), "dontAsk");
        assert_eq!(valor("--tools"), "Read,Glob,Grep,WebSearch");
        assert!(charla(Motor::Codex, false).args_codex().contains(&"sandbox_mode=\"read-only\"".into()));
    }

    #[test]
    fn con_permiso_sigue_sin_salir_de_la_carpeta() {
        for a in [charla(Motor::Claude, true).args_claude(), charla(Motor::Codex, true).args_codex()] {
            let todo = a.join(" ");
            for prohibido in ["Bash", "danger", "bypass", "add-dir"] {
                assert!(!todo.contains(prohibido), "{prohibido}");
            }
        }
    }

    #[test]
    fn las_charlas_ajenas_se_continuan_en_una_copia() {
        let c = |motor, propia| {
            let c = charla(motor, false);
            Charla::continuar(motor, c.carpeta, c.ajustes, "id".into(), propia)
        };
        assert!(c(Motor::Claude, false).args_claude().contains(&"--fork-session".into()));
        assert!(!c(Motor::Claude, true).args_claude().contains(&"--fork-session".into()));
        assert_eq!(c(Motor::Codex, false).args_codex()[1], "fork");
        assert_eq!(c(Motor::Codex, true).args_codex()[1], "resume");
        assert_eq!(c(Motor::Codex, true).id(), Some("id"));
        assert_eq!(c(Motor::Codex, false).id(), None);
    }
}
