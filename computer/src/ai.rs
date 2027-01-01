//! The official Claude Code or Codex, with the session the computer's user is already signed in to.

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

use crate::{
    language::{Language, Text},
    platform, texts,
};

/// Coding takes time: a step can spend minutes without saying anything. The console waits a little longer.
const MAX_SILENCE: Duration = Duration::from_secs(300);

const VOICE_ES: &str = "\
Estás en una conversación de voz a través de una Playdate. Tu respuesta se lee en alto y se ve en una pantalla pequeña.
Responde en español, aunque te hablen en otro idioma, salvo que un aviso <orbot> al final de un mensaje lo cambie: \
esos avisos los pone la aplicación, mandan desde ese momento y no se comentan.
Habla con naturalidad y brevedad: normalmente de una a tres frases, y más solo si te lo pide.
No uses markdown, listas, código, tablas, emojis ni enlaces. Di las rutas y los números de forma fácil de escuchar.
Lo que recibes es una transcripción automática: si algo suena raro, deduce lo que quería decir o pregúntalo.
Antes de consultar archivos o internet, di una frase muy corta, como «Voy a mirarlo».";
const READ_ES: &str = "Puedes leer y buscar en la carpeta de trabajo y buscar en internet. \
No puedes modificar nada; si te lo piden, dilo claramente.";
const CHANGE_ES: &str = "Puedes leer y modificar los archivos de la carpeta de trabajo. Haz solo el cambio pedido. \
Si la petición es ambigua, afecta a muchos archivos o borra algo, di qué vas a hacer y espera un sí. \
Al terminar, di en una frase qué has cambiado.";

const VOICE_EN: &str = "\
You are in a voice conversation through a Playdate. Your answer is read aloud and shown on a small screen.
Answer in English, even if spoken to in another language, unless an <orbot> note at the end of a message changes it: \
those notes come from the app, apply from then on and are not to be mentioned.
Speak naturally and briefly: usually one to three sentences, and more only if asked.
Do not use markdown, lists, code, tables, emoji or links. Say paths and numbers in a way that is easy to follow by ear.
What you receive is an automatic transcription: if something sounds odd, work out what was meant or ask.
Before looking at files or the internet, say one very short sentence, such as \"Let me check\".";
const READ_EN: &str = "You can read and search the working folder and search the internet. \
You cannot change anything; if asked to, say so clearly.";
const CHANGE_EN: &str = "You can read and change the files in the working folder. Make only the change requested. \
If the request is ambiguous, affects many files or deletes something, say what you are going to do and wait for a yes. \
When you finish, say in one sentence what you changed.";

const VOICE_JA: &str = "\
あなたはPlaydateを通じた音声会話をしています。返答は読み上げられ、小さな画面に表示されます。
ほかの言語で話しかけられても日本語で答えてください。ただし、メッセージの末尾に<orbot>の注記があれば、それに従ってください。\
この注記はアプリが付けたもので、以後ずっと有効です。注記には触れないでください。
自然な話し言葉で短く答えてください。ふだんは一文から三文にし、求められたときだけ長くします。
マークダウン、箇条書き、コード、表、絵文字、リンクは使わないでください。パスや数字は耳で聞いて分かるように言ってください。
受け取る文章は自動の文字起こしです。不自然なところは意図を推測するか、聞き返してください。
ファイルやインターネットを調べる前に、「調べてみます」のようなごく短い一言を言ってください。";
const READ_JA: &str = "作業フォルダの中を読んだり検索したりでき、インターネットも検索できます。\
変更は一切できません。頼まれたら、できないとはっきり伝えてください。";
const CHANGE_JA: &str = "作業フォルダのファイルを読んだり変更したりできます。頼まれた変更だけを行ってください。\
依頼があいまいなとき、多くのファイルに影響するとき、何かを削除するときは、何をするかを伝えて、承諾を待ってください。\
終わったら、何を変更したかを一文で伝えてください。";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Engine {
    Claude,
    Codex,
}

impl Engine {
    pub fn letter(self) -> u8 {
        if self == Engine::Claude { b'c' } else { b'x' }
    }

    pub fn from_letter(letter: u8) -> Option<Self> {
        [Engine::Claude, Engine::Codex].into_iter().find(|m| m.letter() == letter)
    }

    pub fn name(self) -> &'static str {
        if self == Engine::Claude { "Claude" } else { "Codex" }
    }

    /// Installed and signed in.
    pub async fn available(self) -> bool {
        let (program, args): (_, &[&str]) =
            if self == Engine::Claude { ("claude", &["--version"]) } else { ("codex", &["login", "status"]) };
        let Ok(mut command) = platform::command(program, &args.iter().map(|&a| a.into()).collect::<Vec<_>>()) else { return false };
        let status = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        matches!(timeout(Duration::from_secs(15), status).await, Ok(Ok(s)) if s.success())
    }
}

#[derive(Clone)]
pub struct Settings {
    pub claude_model: String,
    pub codex_model: Option<String>,
    pub language: Language,
    /// Lets the AI modify files. It can only be turned on at the computer, never from the console.
    pub changes: bool,
}

/// Separates what the person said from the language reminder, which the history doesn't show.
pub const NOTE: &str = "\n\n<orbot>";

pub enum Event {
    Text(String),
    /// In Spanish, English and Japanese.
    Status(Text),
}

struct Process {
    child: Child,
    input: Option<ChildStdin>,
    output: Lines<BufReader<ChildStdout>>,
}

pub struct Chat {
    pub engine: Engine,
    pub folder: PathBuf,
    settings: Settings,
    /// The identifier the engine stores it under. Only valid once `started`.
    session: String,
    started: bool,
    /// Someone else's chat it starts from: it continues as a copy and the original stays as it was.
    copy_of: Option<String>,
    /// What came before may be in another language and drag the answer along: the next question carries a reminder.
    remind_language: bool,
    /// Claude Code stays open between questions, to avoid paying for startup; Codex is opened for each one.
    process: Option<Process>,
}

impl Chat {
    pub fn new(engine: Engine, folder: PathBuf, settings: Settings) -> Self {
        let session = Uuid::new_v4().to_string();
        Self { engine, folder, settings, session, started: false, copy_of: None, remind_language: false, process: None }
    }

    pub fn resume(engine: Engine, folder: PathBuf, settings: Settings, id: String, own: bool) -> Self {
        let new = Self { remind_language: true, ..Self::new(engine, folder, settings) };
        if own { Self { session: id, started: true, ..new } } else { Self { copy_of: Some(id), ..new } }
    }

    /// Identifier of the stored chat, if there is anything to store yet.
    pub fn id(&self) -> Option<&str> {
        self.started.then_some(self.session.as_str())
    }

    /// Changes language without losing the chat.
    pub async fn speak_in(&mut self, language: Language) {
        if self.settings.language != language {
            self.settings.language = language;
            self.remind_language = true;
            self.stop().await; // instructions are given when the process opens
        }
    }

    /// The person switched language while talking: a reminder is enough, without reopening the process.
    pub fn answer_in(&mut self, language: Language) {
        self.remind_language |= self.settings.language != language;
        self.settings.language = language;
    }

    pub fn prepare(&mut self) -> Result<()> {
        if self.engine == Engine::Claude && self.process.is_none() {
            let args = self.claude_args();
            self.open("claude", args)?;
        }
        Ok(())
    }

    fn open(&mut self, program: &str, args: Vec<String>) -> Result<()> {
        let mut child = platform::command(program, &args)?
            .current_dir(&self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Could not open {}", self.engine.name()))?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().context("no output")?).lines();
        self.process = Some(Process { child, input, output });
        Ok(())
    }

    pub async fn ask(&mut self, text: &str, events: UnboundedSender<Event>) -> Result<()> {
        let note = self.settings.language.pick(&texts::ANSWER_IN);
        let text = if self.remind_language { format!("{text}{NOTE}{note}</orbot>") } else { text.to_owned() };
        let result = match self.engine {
            Engine::Claude => self.ask_claude(&text, events).await,
            Engine::Codex => self.ask_codex(&text, events).await,
        };
        self.remind_language &= result.is_err();
        if result.is_err() || self.engine == Engine::Codex {
            self.stop().await;
        }
        result
    }

    async fn ask_claude(&mut self, text: &str, events: UnboundedSender<Event>) -> Result<()> {
        self.prepare()?;
        let p = self.process.as_mut().context("no process")?;
        let message = json!({ "type": "user", "message": { "role": "user", "content": text } });
        p.input.as_mut().context("no input")?.write_all(format!("{message}\n").as_bytes()).await?;
        let mut has_text = false;
        loop {
            let e = p.advance().await?;
            if e["type"] == "result" {
                if e["is_error"] == true {
                    bail!("{}", e["result"].as_str().or(e["subtype"].as_str()).unwrap_or("Claude could not answer"));
                }
                self.started = true;
                return Ok(());
            }
            if e["type"] != "stream_event" || !e["parent_tool_use_id"].is_null() {
                continue;
            }
            let e = &e["event"];
            let block = &e["content_block"];
            let event = match e["type"].as_str() {
                Some("content_block_start") if block["type"] == "tool_use" => {
                    Event::Status(match block["name"].as_str().unwrap_or_default() {
                        "Read" => texts::READING,
                        "Glob" => texts::FINDING_FILES,
                        "Grep" => texts::SEARCHING_FILES,
                        "Edit" | "Write" => texts::CHANGING_FILES,
                        "WebSearch" => texts::SEARCHING_WEB,
                        _ => texts::WORKING,
                    })
                }
                Some("content_block_start") if block["type"] == "text" && has_text => Event::Text("\n".into()),
                Some("content_block_delta") if e["delta"]["type"] == "text_delta" => {
                    has_text = true;
                    Event::Text(e["delta"]["text"].as_str().unwrap_or_default().to_owned())
                }
                _ => continue,
            };
            let _ = events.send(event);
        }
    }

    async fn ask_codex(&mut self, text: &str, events: UnboundedSender<Event>) -> Result<()> {
        self.stop().await;
        let args = self.codex_args();
        self.open("codex", args)?;
        let p = self.process.as_mut().context("no process")?;
        let mut input = p.input.take().context("no input")?;
        input.write_all(text.as_bytes()).await?;
        drop(input); // Codex starts once this is closed
        let mut has_text = false;
        let mut failure = String::new();
        loop {
            let e = p.advance().await.map_err(|e| if failure.is_empty() { e } else { anyhow!("{failure}") })?;
            let item = &e["item"];
            let event = match (e["type"].as_str().unwrap_or_default(), item["type"].as_str().unwrap_or_default()) {
                ("thread.started", _) => {
                    if let Some(id) = e["thread_id"].as_str() {
                        self.session = id.to_owned();
                    }
                    continue;
                }
                ("turn.completed", _) => {
                    self.started = true;
                    let _ = timeout(Duration::from_secs(5), p.child.wait()).await; // finishes saving
                    return Ok(());
                }
                ("turn.failed", _) => bail!("{}", e["error"]["message"].as_str().unwrap_or("Codex could not answer")),
                ("error", _) => {
                    failure = e["message"].as_str().unwrap_or_default().to_owned(); // sometimes it retries and carries on
                    continue;
                }
                ("item.completed", "agent_message") => {
                    let text = item["text"].as_str().unwrap_or_default();
                    let text = if has_text { format!("\n{text}") } else { text.to_owned() };
                    has_text = true;
                    Event::Text(text)
                }
                ("item.started", "command_execution") => {
                    Event::Status(if self.settings.changes { texts::WORKING } else { texts::LOOKING_AT_FILES })
                }
                ("item.started" | "item.completed", "file_change") => Event::Status(texts::CHANGING_FILES),
                ("item.started", "web_search") => Event::Status(texts::SEARCHING_WEB),
                _ => continue,
            };
            let _ = events.send(event);
        }
    }

    /// Closes the process, letting it save the session; the next question resumes the same chat.
    pub async fn stop(&mut self) {
        let Some(mut p) = self.process.take() else { return };
        if !self.started {
            self.session = Uuid::new_v4().to_string();
        }
        platform::close(&mut p.child).await;
    }

    fn instructions(&self) -> String {
        let language = self.settings.language;
        let (voice, read, change) = match language {
            Language::Spanish => (VOICE_ES, READ_ES, CHANGE_ES),
            Language::Japanese => (VOICE_JA, READ_JA, CHANGE_JA),
            _ => (VOICE_EN, READ_EN, CHANGE_EN),
        };
        // The rest are named in English and, so that the first sentence isn't in English either, reminded in their own.
        let mut text = format!("{voice}\n{}", if self.settings.changes { change } else { read }).replace("Answer in English", &format!("Answer in {language:?}"));
        if !matches!(language, Language::English | Language::Spanish | Language::Japanese) {
            text = format!("{}\n{}", text.replace(", such as \"Let me check\"", ""), language.pick(&texts::ANSWER_IN));
        }
        text
    }

    /// Without personal settings or connectors, without running commands and without leaving the folder.
    #[rustfmt::skip]
    fn claude_args(&self) -> Vec<String> {
        let changes = self.settings.changes;
        let instructions = self.instructions();
        let mut a = vec![
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
            "--restricted", "--strict-mcp-config", "--disable-slash-commands",
            "--permission-mode", if changes { "acceptEdits" } else { "dontAsk" },
            "--tools", if changes { "Read,Glob,Grep,WebSearch,Edit,Write" } else { "Read,Glob,Grep,WebSearch" },
            "--allowedTools", "WebSearch",
            "--disallowedTools", "Read(**/.env*)", "Read(**/*.pem)", "Read(**/*.key)", "Read(**/credentials*)",
            "Edit(**/.env*)", "Edit(**/*.pem)", "Edit(**/*.key)", "Edit(**/credentials*)", "Edit(**/.git/**)",
            "--model", &self.settings.claude_model, "--append-system-prompt", &instructions,
        ];
        match &self.copy_of {
            _ if self.started => a.extend(["--resume", &self.session]),
            Some(id) => a.extend(["--resume", id, "--fork-session", "--session-id", &self.session]),
            None => a.extend(["--session-id", &self.session]),
        }
        a.into_iter().map(str::to_owned).collect()
    }

    /// Without its personal configuration. Codex works with commands, always inside its sandbox and with no network.
    fn codex_args(&self) -> Vec<String> {
        let sandbox = if self.settings.changes { "workspace-write" } else { "read-only" };
        let instructions = json!(self.instructions()); // JSON strings are valid TOML
        let mut a = vec!["exec".to_owned()];
        match &self.copy_of {
            _ if self.started => a.push("resume".into()),
            Some(_) => a.push("fork".into()),
            None => {}
        }
        a.extend(["--json", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check"].map(String::from));
        for c in [
            format!("sandbox_mode=\"{sandbox}\""),
            "approval_policy=\"never\"".into(),
            "model_reasoning_effort=\"low\"".into(),
            format!("developer_instructions={instructions}"),
        ] {
            a.extend(["-c".into(), c]);
        }
        if cfg!(windows) {
            // Without its personal configuration it has no sandbox there, and it refuses every command, even reading.
            a.extend(["-c", "windows.sandbox=\"unelevated\""].map(String::from));
        }
        if let Some(m) = &self.settings.codex_model {
            a.extend(["-m".into(), m.clone()]);
        }
        match &self.copy_of {
            _ if self.started => a.push(self.session.clone()),
            Some(id) => a.push(id.clone()),
            None => {}
        }
        a.push("-".into());
        a
    }
}

impl Process {
    async fn advance(&mut self) -> Result<Value> {
        loop {
            let line = timeout(MAX_SILENCE, self.output.next_line())
                .await
                .map_err(|_| anyhow!("The AI stopped responding"))??;
            let Some(line) = line else {
                let mut error = String::new();
                if let Some(mut e) = self.child.stderr.take() {
                    let _ = timeout(Duration::from_secs(1), e.read_to_string(&mut error)).await;
                }
                bail!("It closed without answering: {}", error.trim());
            };
            if let Ok(e) = serde_json::from_str(&line) {
                return Ok(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(engine: Engine, changes: bool) -> Chat {
        let settings = Settings { claude_model: "haiku".into(), codex_model: None, language: Language::English, changes };
        Chat::new(engine, "/".into(), settings)
    }

    #[test]
    fn without_permission_it_cannot_change_anything() {
        let a = chat(Engine::Claude, false).claude_args();
        let value = |n: &str| &a[a.iter().position(|x| x == n).unwrap() + 1];
        assert!(a.contains(&"--restricted".into()));
        assert_eq!(value("--permission-mode"), "dontAsk");
        assert_eq!(value("--tools"), "Read,Glob,Grep,WebSearch");
        assert!(chat(Engine::Codex, false).codex_args().contains(&"sandbox_mode=\"read-only\"".into()));
    }

    #[test]
    fn with_permission_it_still_stays_in_the_folder() {
        for a in [chat(Engine::Claude, true).claude_args(), chat(Engine::Codex, true).codex_args()] {
            let everything = a.join(" ");
            for forbidden in ["Bash", "danger", "bypass", "add-dir"] {
                assert!(!everything.contains(forbidden), "{forbidden}");
            }
        }
    }

    #[test]
    fn other_chats_continue_as_a_copy() {
        let c = |engine, own| {
            let c = chat(engine, false);
            Chat::resume(engine, c.folder, c.settings, "id".into(), own)
        };
        assert!(c(Engine::Claude, false).claude_args().contains(&"--fork-session".into()));
        assert!(!c(Engine::Claude, true).claude_args().contains(&"--fork-session".into()));
        assert_eq!(c(Engine::Codex, false).codex_args()[1], "fork");
        assert_eq!(c(Engine::Codex, true).codex_args()[1], "resume");
        assert_eq!(c(Engine::Codex, true).id(), Some("id"));
        assert_eq!(c(Engine::Codex, false).id(), None);
    }
}
