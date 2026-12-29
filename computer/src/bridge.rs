//! The computer's connection to the bridge: always outgoing, so there are no ports or tunnels to open.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    time::{interval, sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Bytes, Error, Message},
};

use crate::{App, session};

const HEARTBEAT: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(60);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// With a port (local tests) it goes without TLS; otherwise, over https.
pub async fn connect(bridge: &str, path: &str) -> Result<Ws, Error> {
    let scheme = if bridge.contains(':') { "ws" } else { "wss" };
    let address = format!("{scheme}://{bridge}{path}");
    match timeout(Duration::from_secs(15), connect_async(address)).await {
        Ok(r) => r.map(|(ws, _)| ws),
        Err(_) => Err(Error::Io(std::io::ErrorKind::TimedOut.into())),
    }
}

/// Keeps the connection open forever and retries if it drops.
pub async fn run(app: Arc<App>) {
    let path = format!("/m/{}", app.identity.room());
    let mut wait = 1;
    let mut warned = false;
    loop {
        match connect(&app.bridge, &path).await {
            Ok(ws) => {
                if warned {
                    println!("Connection restored.");
                }
                (wait, warned) = (1, false);
                app.panel.bridge.store(true, SeqCst);
                serve(&app, ws).await;
                app.panel.bridge.store(false, SeqCst);
            }
            Err(e) if !warned => {
                eprintln!("No connection to the bridge ({e}). Still trying.");
                warned = true;
            }
            Err(_) => {}
        }
        sleep(Duration::from_secs(wait)).await;
        wait = (wait * 2).min(30);
    }
}

async fn serve(app: &Arc<App>, ws: Ws) {
    let (mut writer, mut reader) = ws.split();
    let (output, mut to_send) = mpsc::channel::<Message>(16);
    let writer_task = tokio::spawn(async move {
        let mut heartbeat = interval(HEARTBEAT);
        loop {
            let message = tokio::select! {
                m = to_send.recv() => match m { Some(m) => m, None => break },
                _ = heartbeat.tick() => Message::Ping(Bytes::new()),
            };
            if writer.send(message).await.is_err() {
                break;
            }
        }
    });
    let mut console: Option<(mpsc::Sender<Bytes>, tokio::task::JoinHandle<()>, Arc<AtomicBool>)> = None;
    while let Ok(Some(Ok(message))) = timeout(SILENCE, reader.next()).await {
        match message {
            Message::Text(t) => {
                if let Some((input, task, current)) = console.take() {
                    current.store(false, SeqCst); // nothing of its own may reach the new console
                    drop(input); // the previous session is cleaned up before starting another
                    let _ = task.await;
                }
                if t.as_str() == "+" {
                    let (tx, rx) = mpsc::channel(64);
                    let (session_tx, mut from_session) = mpsc::channel(1);
                    let current = Arc::new(AtomicBool::new(true));
                    let (app, output, still_current) = (app.clone(), output.clone(), current.clone());
                    tokio::spawn(async move {
                        while let Some(m) = from_session.recv().await {
                            if still_current.load(SeqCst) && output.send(m).await.is_err() {
                                break;
                            }
                        }
                    });
                    let task = tokio::spawn(async move {
                        if let Err(e) = session::serve(app, rx, session_tx.clone()).await {
                            eprintln!("Connection: {e:#}");
                        }
                        let _ = session_tx.send(Message::text("x")).await;
                    });
                    console = Some((tx, task, current));
                }
            }
            Message::Binary(m) => {
                if let Some((input, ..)) = &console {
                    let _ = input.send(m).await; // if the session has ended, it is dropped
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    if let Some((input, task, current)) = console.take() {
        current.store(false, SeqCst);
        drop(input);
        let _ = timeout(Duration::from_secs(5), task).await;
    }
    writer_task.abort();
}
