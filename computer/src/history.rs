//! The chats Claude Code and Codex already keep on this computer. Read-only, and only those of the allowed folder.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

use anyhow::Result;
use serde_json::Value;

use crate::{
    ai::{Engine, NOTE},
    language::Language,
};

const LISTED: usize = 30;
const SCANNED: usize = 600;
const HEAD: u64 = 1 << 20;
const TAIL: u64 = 4 << 20;
const MAX_MESSAGE: usize = 2000;
const MAX_CHAT: usize = 12_000;

#[derive(Clone, Debug)]
pub struct Entry {
    pub engine: Engine,
    pub id: String,
    pub folder: PathBuf,
    pub title: String,
    file: PathBuf,
    when: SystemTime,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Speaker {
    Person,
    Ai,
}

/// Most recent first.
pub fn list(home: &Path, folder: &Path) -> Vec<Entry> {
    let mut files = Vec::new();
    for project in children(&home.join(".claude/projects")) {
        files.extend(children(&project).into_iter().map(|a| (Engine::Claude, a))); // subagents are nested deeper
    }
    files.extend(codex_files(home).into_iter().map(|a| (Engine::Codex, a)));
    let mut files: Vec<_> = files
        .into_iter()
        .filter(|(_, a)| a.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|(m, a)| Some((fs::metadata(&a).ok()?.modified().ok()?, m, a)))
        .collect();
    files.sort_by_key(|(t, ..)| std::cmp::Reverse(*t));
    let names = codex_names(home);
    files
        .into_iter()
        .take(SCANNED)
        .filter_map(|(when, engine, file)| entry(engine, file, when, folder, &names))
        .take(LISTED)
        .collect()
}

fn children(d: &Path) -> Vec<PathBuf> {
    fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn codex_files(home: &Path) -> Vec<PathBuf> {
    let (mut pending, mut files) = (vec![home.join(".codex/sessions")], Vec::new()); // year/month/day
    while let Some(d) = pending.pop() {
        for h in children(&d) {
            if h.is_dir() { pending.push(h) } else { files.push(h) }
        }
    }
    files
}

fn codex_names(home: &Path) -> HashMap<String, String> {
    let Ok(f) = File::open(home.join(".codex/session_index.jsonl")) else { return HashMap::new() };
    lines(f)
        .filter_map(|e| Some((e["id"].as_str()?.to_owned(), e["thread_name"].as_str()?.to_owned())))
        .collect()
}

fn lines(f: impl Read) -> impl Iterator<Item = Value> {
    BufReader::new(f).split(b'\n').map_while(Result::ok).filter_map(|l| serde_json::from_slice(&l).ok())
}

fn entry(
    engine: Engine,
    file: PathBuf,
    when: SystemTime,
    allowed: &Path,
    names: &HashMap<String, String>,
) -> Option<Entry> {
    let (mut id, mut folder, mut title) = (None, None::<PathBuf>, None);
    if engine == Engine::Claude {
        id = Some(file.file_stem()?.to_str()?.to_owned());
    }
    for e in lines(File::open(&file).ok()?.take(HEAD)) {
        let meta = &e["payload"];
        if engine == Engine::Codex && id.is_none() {
            if e["type"] != "session_meta" || meta["source"].is_object() {
                return None; // subagents are not chats
            }
            id = Some(meta["id"].as_str()?.to_owned());
        }
        if folder.is_none()
            && let Some(c) = e["cwd"].as_str().or(meta["cwd"].as_str())
        {
            let c = dunce::canonicalize(c).ok()?; // if it was deleted, it can't be continued
            if !c.starts_with(allowed) || e["isSidechain"] == true {
                return None;
            }
            folder = Some(c);
        }
        if let Some((Speaker::Person, t)) = message(engine, &e) {
            title = Some(t);
            break;
        }
    }
    let (id, folder, first) = (id?, folder?, title?);
    let given = if engine == Engine::Claude { claude_title(&file) } else { names.get(&id).cloned() };
    let title = for_display(&given.unwrap_or(first)).split_whitespace().collect::<Vec<_>>().join(" ");
    Some(Entry { engine, id, folder, title: shorten(&title, 70), file, when })
}

/// Claude Code repeats the title every so often, so it is near the end.
fn claude_title(file: &Path) -> Option<String> {
    let (mut own, mut automatic) = (None, None);
    for e in lines(tail_of(file, 256 << 10)?) {
        if let Some(t) = e["customTitle"].as_str() {
            own = Some(t.to_owned());
        } else if let Some(t) = e["aiTitle"].as_str() {
            automatic = Some(t.to_owned());
        }
    }
    own.or(automatic).filter(|t| !t.trim().is_empty())
}

fn tail_of(file: &Path, n: u64) -> Option<File> {
    let mut f = File::open(file).ok()?;
    let length = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(length.saturating_sub(n))).ok()?; // the first line is cut and unreadable, so it is skipped
    Some(f)
}

/// What the person or the AI said, without tools, internal notices or reasoning.
fn message(engine: Engine, e: &Value) -> Option<(Speaker, String)> {
    let (speaker, text) = if engine == Engine::Codex {
        // Two formats: the old one has the text in `message`; the new one, in the chunks of an `item`.
        let p = &e["payload"];
        let item = &p["item"];
        let speaker = match (p["type"].as_str()?, item["type"].as_str().unwrap_or_default()) {
            ("user_message", _) | ("item_completed", "UserMessage") => Speaker::Person,
            ("agent_message", _) | ("item_completed", "AgentMessage") => Speaker::Ai,
            _ => return None,
        };
        let chunks: Vec<_> = item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
        let new = chunks.join("\n");
        let t = p["message"].as_str().unwrap_or(&new);
        (speaker, t.rsplit_once("## My request for Codex:").map_or(t, |(_, t)| t).to_owned())
    } else {
        let speaker = match e["type"].as_str()? {
            "user" => Speaker::Person,
            "assistant" => Speaker::Ai,
            _ => return None,
        };
        if ["isMeta", "isSidechain", "isCompactSummary", "isApiErrorMessage"].iter().any(|c| e[c] == true) {
            return None;
        }
        let c = &e["message"]["content"];
        let chunks: Vec<&str> = match c.as_array() {
            Some(a) => a.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect(),
            None => vec![c.as_str()?],
        };
        let useful = chunks.into_iter().filter(|t| !t.starts_with('<') && !t.starts_with("[Request interrupted"));
        (speaker, useful.collect::<Vec<_>>().join("\n"))
    };
    let text = text.split_once(NOTE).map_or(&*text, |(t, _)| t).trim();
    (!text.is_empty() && !(speaker == Speaker::Person && text.starts_with('<'))).then(|| (speaker, text.to_owned()))
}

/// The end of the chat, ready for the screen and with alternating speakers.
pub fn transcript(home: &Path, entry: &Entry) -> Vec<(Speaker, String)> {
    // Codex forks only store what is new and the identifier of the original.
    let mut files = vec![entry.file.clone()];
    if entry.engine == Engine::Codex {
        let all = codex_files(home);
        while files.len() < 6 {
            let Some(meta) = File::open(&files[0]).ok().and_then(|f| lines(f).next()) else { break };
            let Some(id) = meta["payload"]["forked_from_id"].as_str().filter(|id| !id.is_empty()) else { break };
            let original = all.iter().find(|a| a.file_stem().is_some_and(|n| n.to_string_lossy().ends_with(id)));
            let Some(original) = original.filter(|a| !files.contains(a)) else { break };
            files.insert(0, original.clone());
        }
    }
    let mut everything: Vec<(Speaker, String)> = Vec::new();
    for e in files.iter().filter_map(|a| tail_of(a, TAIL)).flat_map(lines) {
        let Some((speaker, text)) = message(entry.engine, &e) else { continue };
        let text = shorten(&for_display(&text), MAX_MESSAGE);
        match everything.last_mut() {
            Some((v, t)) if *v == speaker && t.ends_with(&text) => {} // repeated in both formats
            Some((v, t)) if *v == speaker => *t = format!("{t}\n{text}"),
            _ => everything.push((speaker, text)),
        }
    }
    let mut total = 0;
    let fit = everything.iter().rev().take_while(|(_, t)| {
        total += t.len();
        total <= MAX_CHAT
    });
    let n = fit.count().max(1).min(everything.len());
    let mut latest = everything.split_off(everything.len() - n);
    for (_, t) in &mut latest {
        if t.len() > MAX_CHAT {
            *t = format!("...{}", &t[t.ceil_char_boundary(t.len() - MAX_CHAT + 3)..]); // the end is what matters
        }
    }
    latest
}

impl Entry {
    /// As sent to the console: engine, identifier, when, folder and title.
    pub fn frame(&self, language: Language) -> Vec<u8> {
        let folder = self.folder.file_name().unwrap_or_default().to_string_lossy();
        let folder = shorten(&for_display(&folder), 24);
        let texts = [&self.id, &ago(self.when, language), &folder, &self.title];
        let mut t = vec![self.engine.letter()];
        for x in texts {
            t.extend(x.as_bytes());
            t.push(0);
        }
        t
    }
}

fn ago(t: SystemTime, language: Language) -> String {
    let min = t.elapsed().unwrap_or_default().as_secs() / 60;
    match min {
        0 => language.pick("ahora", "now", "今").into(),
        1..60 => format!("{min}{}", language.pick(" min", " min", "分前")),
        60..1440 => format!("{}{}", min / 60, language.pick(" h", " h", "時間前")),
        1440..2880 => language.pick("ayer", "yesterday", "昨日").into(),
        _ => format!("{}{}", min / 1440, language.pick(" días", " days", "日前")),
    }
}

fn shorten(t: &str, max: usize) -> String {
    if t.len() <= max { t.to_owned() } else { format!("{}...", t[..t.floor_char_boundary(max - 3)].trim_end()) }
}

/// Keeps only what the console font can draw.
pub fn for_screen(t: &str) -> String {
    static GLYPHS: LazyLock<HashSet<char>> = LazyLock::new(|| {
        include_str!("../../playdate/Source/fonts/Orbot.fnt")
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .filter(|(c, _)| c.chars().count() == 1)
            .filter_map(|(c, _)| c.chars().next())
            .chain([' ', '\n'])
            .collect()
    });
    let mut s = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            c if GLYPHS.contains(&c) => s.push(c),
            '\t' | '\u{a0}' | '\u{202f}' => s.push(' '),
            '“' | '”' | '„' => s.push('"'),
            '‘' | '’' => s.push('\''),
            '…' => s.push_str("..."),
            '→' | '⇒' => s.push_str("->"),
            '\u{2010}'..='\u{2015}' | '−' => s.push('-'),
            _ => {}
        }
    }
    s
}

fn for_display(t: &str) -> String {
    let t = t.replace("**", "").replace('`', "");
    let t: Vec<_> = t.lines().map(|l| l.trim_start_matches('#').trim_end()).filter(|l| !l.is_empty()).collect();
    for_screen(&t.join("\n"))
}

/// Which chats Orbot started: those continue as they are; the rest, as a copy.
pub struct OwnChats {
    file: PathBuf,
    ids: Mutex<BTreeSet<String>>,
}

impl OwnChats {
    pub fn open(data: &Path) -> Self {
        let file = data.join("chats.json");
        let ids = fs::read(&file).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        Self { file, ids: Mutex::new(ids) }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.lock().unwrap().contains(id)
    }

    pub fn record(&self, id: &str) -> Result<()> {
        let mut ids = self.ids.lock().unwrap();
        if ids.insert(id.to_owned()) {
            fs::write(&self.file, serde_json::to_vec(&*ids)?)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write_lines(a: &Path, lines: &[Value]) {
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        fs::write(a, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    }

    #[test]
    fn gathers_chats_from_both_and_only_inside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let (inside, outside) = (home.join("code/web"), home.join("secrets"));
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let claude = |cwd: &Path, text: &str| {
            vec![
                json!({"type":"user","isMeta":true,"cwd":cwd,"message":{"role":"user","content":"internal"}}),
                json!({"type":"user","cwd":cwd,"message":{"role":"user","content":"<command-name>/x</command-name>"}}),
                json!({"type":"user","cwd":cwd,"message":{"role":"user","content":text}}),
                json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"mmm"},{"type":"text","text":"**Going** 👋"}]}}),
                json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"file"}]}}),
                json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Done…"}]}}),
            ]
        };
        write_lines(&home.join(".claude/projects/a/one.jsonl"), &claude(&inside, "Fix the menü"));
        write_lines(&home.join(".claude/projects/b/two.jsonl"), &claude(&outside, "Must not show up"));
        let codex = |id: &str, source: Value| {
            vec![
                json!({"type":"session_meta","payload":{"id":id,"cwd":inside,"source":source}}),
                json!({"type":"event_msg","payload":{"type":"user_message","message":"Context\n## My request for Codex:\nHello\n\n<orbot>Speak</orbot>"}}),
                json!({"type":"event_msg","payload":{"type":"agent_message","message":"Hi there"}}),
            ]
        };
        write_lines(&home.join(".codex/sessions/2026/12/16/r1.jsonl"), &codex("three", json!("cli")));
        write_lines(&home.join(".codex/sessions/2026/12/16/r2.jsonl"), &codex("four", json!({"subagent":"review"})));
        write_lines(&home.join(".codex/session_index.jsonl"), &[json!({"id":"three","thread_name":"Greeting"})]);

        let mut l = list(&home, &home.join("code"));
        l.sort_by_key(|e| std::cmp::Reverse(e.id.clone()));
        let v: Vec<_> = l.iter().map(|e| (e.id.as_str(), e.title.as_str())).collect();
        assert_eq!(v, [("three", "Greeting"), ("one", "Fix the menü")]);
        assert_eq!(transcript(&home, &l[0]), [(Speaker::Person, "Hello".into()), (Speaker::Ai, "Hi there".into())]);
        assert_eq!(
            transcript(&home, &l[1]),
            [(Speaker::Person, "Fix the menü".into()), (Speaker::Ai, "Going \nDone…".into())]
        );
    }

    #[test]
    fn codex_forks_include_what_came_before() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let day = home.join(".codex/sessions/2026/12/16");
        let says = |kind: &str, t: &str| json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":kind,"content":[{"text":t}]}}});
        let meta = |id: &str, parent: Value| json!({"type":"session_meta","payload":{"id":id,"cwd":home,"source":"exec","forked_from_id":parent}});
        write_lines(&day.join("rollout-one.jsonl"), &[meta("one", Value::Null), says("UserMessage", "Hello"), says("AgentMessage", "Hi there")]);
        write_lines(&day.join("rollout-two.jsonl"), &[meta("two", json!("one")), says("UserMessage", "Go on"), says("AgentMessage", "Going on")]);
        let l = list(&home, &home);
        let two = l.iter().find(|e| e.id == "two").unwrap();
        let t: Vec<_> = transcript(&home, two).into_iter().map(|(_, t)| t).collect();
        assert_eq!(t, ["Hello", "Hi there", "Go on", "Going on"]);
    }

    /// With the real history: `cargo test --release -- --ignored --nocapture`. Only prints counts.
    #[test]
    #[ignore]
    fn speed_with_the_real_history() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        let t = std::time::Instant::now();
        let l = list(&home, &home.join("Developer").canonicalize().unwrap());
        let codex = l.iter().filter(|e| e.engine == Engine::Codex).count();
        println!("{} chats, {codex} from Codex, in {:?}", l.len(), t.elapsed());
        for e in &l {
            let t = std::time::Instant::now();
            let d = transcript(&home, e);
            assert!(e.frame(Language::English).len() < 200 && !e.title.is_empty());
            println!("{} messages, {} bytes, in {:?}", d.len(), d.iter().map(|(_, t)| t.len()).sum::<usize>(), t.elapsed());
        }
    }

    #[test]
    fn huge_chats_fit_on_the_console() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.jsonl");
        let m: Vec<_> = (0..200)
            .map(|i| json!({"type": if i % 2 == 0 { "user" } else { "assistant" }, "message":{"content": "ñandú ".repeat(800)}}))
            .collect();
        write_lines(&file, &m);
        let e = Entry { engine: Engine::Claude, id: "x".into(), folder: "/".into(), title: "x".into(), file, when: SystemTime::now() };
        let t = transcript(dir.path(), &e);
        assert!(t.len() > 2 && t.iter().map(|(_, t)| t.len()).sum::<usize>() <= MAX_CHAT);
    }
}
