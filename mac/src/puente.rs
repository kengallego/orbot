//! Conexión del ordenador con el puente: sale siempre de aquí, así que no hay que abrir puertos ni túneles.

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

use crate::{App, sesion};

const LATIDO: Duration = Duration::from_secs(20);
const SILENCIO: Duration = Duration::from_secs(60);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Con puerto (pruebas en local) va sin TLS; si no, por https.
pub async fn conectar(puente: &str, ruta: &str) -> Result<Ws, Error> {
    let esquema = if puente.contains(':') { "ws" } else { "wss" };
    let direccion = format!("{esquema}://{puente}{ruta}");
    match timeout(Duration::from_secs(15), connect_async(direccion)).await {
        Ok(r) => r.map(|(ws, _)| ws),
        Err(_) => Err(Error::Io(std::io::ErrorKind::TimedOut.into())),
    }
}

/// Mantiene la conexión abierta para siempre y reintenta si se cae.
pub async fn mantener(app: Arc<App>) {
    let ruta = format!("/m/{}", app.identidad.sala());
    let mut espera = 1;
    let mut avisado = false;
    loop {
        match conectar(&app.puente, &ruta).await {
            Ok(ws) => {
                if avisado {
                    println!("Conexión recuperada.");
                }
                (espera, avisado) = (1, false);
                app.panel.puente.store(true, SeqCst);
                servir(&app, ws).await;
                app.panel.puente.store(false, SeqCst);
            }
            Err(e) if !avisado => {
                eprintln!("Sin conexión con el puente ({e}). Sigo intentándolo.");
                avisado = true;
            }
            Err(_) => {}
        }
        sleep(Duration::from_secs(espera)).await;
        espera = (espera * 2).min(30);
    }
}

async fn servir(app: &Arc<App>, ws: Ws) {
    let (mut escritura, mut lectura) = ws.split();
    let (salida, mut por_enviar) = mpsc::channel::<Message>(16);
    let escritor = tokio::spawn(async move {
        let mut latido = interval(LATIDO);
        loop {
            let mensaje = tokio::select! {
                m = por_enviar.recv() => match m { Some(m) => m, None => break },
                _ = latido.tick() => Message::Ping(Bytes::new()),
            };
            if escritura.send(mensaje).await.is_err() {
                break;
            }
        }
    });
    let mut consola: Option<(mpsc::Sender<Bytes>, tokio::task::JoinHandle<()>, Arc<AtomicBool>)> = None;
    while let Ok(Some(Ok(mensaje))) = timeout(SILENCIO, lectura.next()).await {
        match mensaje {
            Message::Text(t) => {
                if let Some((entrada, tarea, vigente)) = consola.take() {
                    vigente.store(false, SeqCst); // nada suyo debe llegar a la consola nueva
                    drop(entrada); // la sesión anterior se recoge antes de empezar otra
                    let _ = tarea.await;
                }
                if t.as_str() == "+" {
                    let (tx, rx) = mpsc::channel(64);
                    let (tx_sesion, mut de_sesion) = mpsc::channel(1);
                    let vigente = Arc::new(AtomicBool::new(true));
                    let (app, salida, sigue) = (app.clone(), salida.clone(), vigente.clone());
                    tokio::spawn(async move {
                        while let Some(m) = de_sesion.recv().await {
                            if sigue.load(SeqCst) && salida.send(m).await.is_err() {
                                break;
                            }
                        }
                    });
                    let tarea = tokio::spawn(async move {
                        if let Err(e) = sesion::atender(app, rx, tx_sesion.clone()).await {
                            eprintln!("Conexión: {e:#}");
                        }
                        let _ = tx_sesion.send(Message::text("x")).await;
                    });
                    consola = Some((tx, tarea, vigente));
                }
            }
            Message::Binary(m) => {
                if let Some((entrada, ..)) = &consola {
                    let _ = entrada.send(m).await; // si la sesión ha terminado, se descarta
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    if let Some((entrada, tarea, vigente)) = consola.take() {
        vigente.store(false, SeqCst);
        drop(entrada);
        let _ = timeout(Duration::from_secs(5), tarea).await;
    }
    escritor.abort();
}
