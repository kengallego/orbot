//! A connected Playdate: receives the voice, asks the AI and returns text and audio.

use std::{
    sync::{Arc, atomic::Ordering::SeqCst},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use tokio::{
    sync::{Mutex, mpsc},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::tungstenite::{Bytes, Message};

use crate::{
    App,
    history::{self, Entry, Speaker, for_screen},
    ai::{Settings, Chat, Event, Engine},
    language::Language,
    protocol::{MIC_RATE, VOICE_RATE, Frame, to_16k, to_mulaw, encode, decode, split_text},
    voice::Sentences, texts,
};

const MAX_AUDIO: usize = MIC_RATE * 90;

const GREETING: Duration = Duration::from_secs(10);
/// Seconds of voice sent ahead. The bridge doesn't throttle, and this way cancelling is immediate.
const LEAD: f64 = 6.0;
/// If the connection returns before this, the same chat continues.
const RESUME: Duration = Duration::from_secs(30 * 60);

type Output = mpsc::Sender<Frame>;
type SharedChat = Arc<Mutex<Chat>>;

pub async fn serve(app: Arc<App>, mut network: mpsc::Receiver<Bytes>, to_bridge: mpsc::Sender<Message>) -> Result<()> {
    let Ok(Some(key)) = timeout(GREETING, network.recv()).await else { return Ok(()) };
    let Ok((public, mut incoming, mut outgoing)) = app.identity.agree(&key) else { return Ok(()) };
    to_bridge.send(Message::binary(public.to_vec())).await?;

    let (output, mut to_send) = mpsc::channel::<Frame>(16);
    let writer_task = tokio::spawn(async move {
        while let Some((kind, data)) = to_send.recv().await {
            let Ok(m) = outgoing.close(&encode(kind, &data)) else { break };
            if to_bridge.send(Message::binary(m)).await.is_err() {
                break;
            }
        }
    });
    let (tx, mut input) = mpsc::channel::<Frame>(64);
    let reader = tokio::spawn(async move {
        while let Some(m) = network.recv().await {
            let Ok(frame) = incoming.open(&m).and_then(|m| decode(&m)) else { break };
            if tx.send(frame).await.is_err() {
                break;
            }
        }
    });
    let result = converse(app, &mut input, output).await;
    reader.abort();
    let _ = timeout(Duration::from_secs(2), writer_task).await; // lets the last bytes out
    result
}

async fn converse(app: Arc<App>, input: &mut mpsc::Receiver<Frame>, output: Output) -> Result<()> {
    let Ok(Some((b'H', key))) = timeout(GREETING, input.recv()).await else { return Ok(()) };
    if !app.consoles.knows(&key) {
        output.send((b'U', vec![])).await?; // forgotten pairing: it should ask for a code
        return Ok(());
    }
    let letters = app.engines.iter().map(|m| m.letter()).collect();
    output.send((b'O', letters)).await?;
    println!("Playdate connected.");
    app.panel.console.store(true, SeqCst);

    let mut language = Language::default();
    let new = |engine, language| Chat::new(engine, app.folder.clone(), Settings { language, ..app.settings.clone() });
    let chat: SharedChat = Arc::new(Mutex::new(new(app.engines[0], language)));
    let mut list: Vec<Entry> = Vec::new();
    let last = app.last.lock().unwrap().take().filter(|(when, ..)| when.elapsed() < RESUME);
    if let Some((_, engine, id)) = last {
        list = chats(&app).await?;
        if let Some(e) = list.iter().find(|e| e.engine == engine && e.id == id) {
            open(&app, &chat, &output, e, language).await?;
        }
    }
    chat.lock().await.prepare()?;
    let mut audio: Option<Vec<u8>> = None;
    let mut turn: Option<JoinHandle<()>> = None;

    while let Some((kind, data)) = input.recv().await {
        match kind {
            b'S' => {
                cancel(&mut turn, &chat, None).await?;
                audio = Some(Vec::new());
            }
            b'A' => {
                if let Some(a) = audio.as_mut().filter(|a| a.len() + data.len() <= MAX_AUDIO) {
                    a.extend(data);
                }
            }
            b'E' => match audio.take() {
                Some(a) if a.len() > MIC_RATE * 3 / 10 => {
                    cancel(&mut turn, &chat, None).await?;
                    turn = Some(tokio::spawn(answer(app.clone(), chat.clone(), output.clone(), a, language)));
                }
                _ => output.send((b'R', language.pick(&texts::HOLD_A).into())).await?,
            },
            b'X' => {
                audio = None;
                cancel(&mut turn, &chat, Some(&output)).await?;
            }
            b'N' => {
                audio = None;
                cancel(&mut turn, &chat, Some(&output)).await?;
                let mut c = chat.lock().await;
                let requested = data.first().and_then(|&l| Engine::from_letter(l)).filter(|m| app.engines.contains(m));
                c.stop().await;
                *c = new(requested.unwrap_or(c.engine), language);
                c.prepare()?;
            }
            b'I' => {
                let Some(new) = Language::from_code(&data) else { continue };
                language = new;
                tokio::spawn({
                    let app = app.clone();
                    async move { app.synth.complete(new).await.inspect_err(|e| eprintln!("Voice: {e:#}")) }
                });
                cancel(&mut turn, &chat, None).await?;
                let mut c = chat.lock().await;
                c.speak_in(language).await;
                c.prepare()?;
            }
            b'L' => {
                list = chats(&app).await?;
                for e in &list {
                    output.send((b'I', e.frame(language))).await?;
                }
                output.send((b'J', vec![])).await?;
            }
            b'V' => {
                audio = None;
                cancel(&mut turn, &chat, Some(&output)).await?;
                let chosen = list.iter().find(|e| {
                    data.split_first().is_some_and(|(&m, id)| m == e.engine.letter() && id == e.id.as_bytes())
                });
                match chosen {
                    Some(e) => open(&app, &chat, &output, e, language).await?,
                    None => output.send((b'R', language.pick(&texts::CHAT_GONE).into())).await?,
                }
            }
            _ => break,
        }
    }
    cancel(&mut turn, &chat, None).await?;
    let mut c = chat.lock().await;
    c.stop().await;
    if let Some(id) = c.id() {
        *app.last.lock().unwrap() = Some((Instant::now(), c.engine, id.to_owned()));
    }
    println!("Playdate disconnected.");
    app.panel.console.store(false, SeqCst);
    Ok(())
}

/// Only those of the AIs in use.
async fn chats(app: &Arc<App>) -> Result<Vec<Entry>> {
    let list = tokio::task::spawn_blocking({
        let app = app.clone();
        move || history::list(&app.home, &app.folder)
    });
    Ok(list.await?.into_iter().filter(|e| app.engines.contains(&e.engine)).collect())
}

/// Switches to a stored chat and sends the console the last things said in it.
async fn open(app: &Arc<App>, chat: &SharedChat, output: &Output, e: &Entry, language: Language) -> Result<()> {
    {
        let mut c = chat.lock().await;
        c.stop().await;
        let own = app.own_chats.contains(&e.id);
        *c = Chat::resume(e.engine, e.folder.clone(), Settings { language, ..app.settings.clone() }, e.id.clone(), own);
        c.prepare()?;
    }
    let said = tokio::task::spawn_blocking({
        let (app, e) = (app.clone(), e.clone());
        move || history::transcript(&app.home, &e)
    })
    .await?;
    output.send((b'B', vec![e.engine.letter()])).await?;
    for (speaker, text) in said {
        let kind = if speaker == Speaker::Person { b'T' } else { b'D' };
        for x in split_text(&text, 1024) {
            output.send((kind, x.into())).await?;
        }
    }
    output.send((b'Y', vec![])).await?;
    Ok(())
}

/// Cuts the turn in progress. Aborting the task also closes `say` and whatever is left to send.
async fn cancel(turn: &mut Option<JoinHandle<()>>, chat: &SharedChat, notify: Option<&Output>) -> Result<()> {
    let running = match turn.take() {
        Some(t) => {
            t.abort();
            t.await.is_err() // if it had finished by itself, the AI is still available
        }
        None => false,
    };
    if let Some(output) = notify {
        output.send((b'C', vec![])).await?; // after this, nothing arrives from the cancelled turn
    }
    if running {
        let mut c = chat.lock().await;
        c.stop().await;
        c.prepare()?;
    }
    Ok(())
}

async fn answer(app: Arc<App>, chat: SharedChat, output: Output, audio: Vec<u8>, language: Language) {
    if let Err(e) = turn(&app, &chat, &output, audio, language).await {
        eprintln!("Turn: {e:#}");
        let t = format!("{e:#}").to_lowercase();
        let notice = if ["limit", "usage"].iter().any(|x| t.contains(x)) {
            language.pick(&texts::USAGE_LIMIT)
        } else if ["log in", "login", "auth"].iter().any(|x| t.contains(x)) {
            language.pick(&texts::SIGN_IN)
        } else {
            language.pick(&texts::FAILED)
        };
        let _ = output.send((b'R', notice.into())).await;
    }
}

/// `language` is the one chosen on the console: for the notices and when it isn't clear which one the person speaks.
async fn turn(app: &Arc<App>, chat: &SharedChat, output: &Output, audio: Vec<u8>, language: Language) -> Result<()> {
    let start = Instant::now();
    let mut chat = chat.lock().await;
    let (text, spoken) = tokio::task::spawn_blocking({
        let app = app.clone();
        move || app.transcriber.transcribe(&to_16k(&audio), language)
    })
    .await??;
    if text.is_empty() {
        output.send((b'R', language.pick(&texts::NOT_HEARD).into())).await?;
        return Ok(());
    }
    let transcribed = start.elapsed();
    chat.answer_in(spoken);
    for t in split_text(&for_screen(&text), 1024) {
        output.send((b'T', t.into())).await?;
    }

    if !app.synth.has(spoken) {
        output.send((b'W', language.pick(&texts::GETTING_VOICE).into())).await?;
        if let Err(e) = app.synth.complete(spoken).await {
            eprintln!("Voice: {e:#}"); // this answer is only read
        }
        output.send((b'W', vec![])).await?;
    }

    // The AI writes, the text is split into sentences and they are read in order, all at once.
    let (events, mut to_split) = mpsc::unbounded_channel();
    let (sentences, mut to_say) = mpsc::unbounded_channel::<String>();
    let split = async move {
        let mut f = Sentences::default();
        let mut first = None;
        while let Some(event) = to_split.recv().await {
            match event {
                Event::Text(t) => {
                    first.get_or_insert_with(|| start.elapsed());
                    for x in split_text(&for_screen(&t), 1024) {
                        output.send((b'D', x.into())).await?;
                    }
                    f.add(&t).into_iter().try_for_each(|x| sentences.send(x))?;
                }
                Event::Status(text) => {
                    f.rest().map_or(Ok(()), |x| sentences.send(x))?;
                    output.send((b'W', language.pick(&text).into())).await?;
                }
            }
        }
        f.rest().map_or(Ok(()), |x| sentences.send(x))?;
        Ok(first)
    };
    let say = async {
        let mut first = None;
        let mut sent = 0;
        while let Some(sentence) = to_say.recv().await {
            let pcm = match app.synth.speak(&sentence, spoken).await {
                Ok(pcm) => pcm,
                Err(e) => {
                    eprintln!("Sentence without voice: {e:#}"); // the text keeps reaching the screen
                    continue;
                }
            };
            if !pcm.is_empty() {
                first.get_or_insert_with(|| start.elapsed());
            }
            for chunk in pcm.chunks(1024) {
                output.send((b'P', chunk.iter().map(|&m| to_mulaw(m)).collect())).await?;
                sent += chunk.len();
                let played = (start.elapsed() - first.unwrap_or_default()).as_secs_f64();
                let ahead = sent as f64 / VOICE_RATE as f64 - played - LEAD;
                if ahead > 0.0 {
                    tokio::time::sleep(Duration::from_secs_f64(ahead)).await;
                }
            }
        }
        anyhow::Ok(first)
    };
    let ((), text_at, voice_at) = tokio::try_join!(chat.ask(&text, events), split, say)?;
    if let Some(id) = chat.id() {
        app.own_chats.record(id)?;
    }
    output.send((b'F', vec![])).await.context("the console left")?;
    let s = |d: Option<std::time::Duration>| d.map_or("—".into(), |d| format!("{:.1} s", d.as_secs_f32()));
    println!("transcribed {} · first text {} · first voice {}", s(Some(transcribed)), s(text_at), s(voice_at));
    Ok(())
}
