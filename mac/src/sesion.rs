//! Una Playdate conectada: recibe la voz, pregunta a la IA y devuelve texto y audio.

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
    historial::{self, Entrada, Voz, para_pantalla},
    ia::{Ajustes, Charla, Evento, Motor},
    idioma::Idioma,
    protocolo::{RITMO_MICRO, RITMO_VOZ, Trama, a_16k, a_mulaw, codificar, descodificar, trocear},
    voz::Frases,
};

const MAX_AUDIO: usize = RITMO_MICRO * 90;

const SALUDO: Duration = Duration::from_secs(10);
/// Segundos de voz que se mandan por delante. El puente no frena, y así cancelar es inmediato.
const ADELANTO: f64 = 6.0;
/// Si la conexión vuelve antes, sigue la misma charla.
const RETOMAR: Duration = Duration::from_secs(30 * 60);

type Salida = mpsc::Sender<Trama>;
type CharlaCompartida = Arc<Mutex<Charla>>;

pub async fn atender(app: Arc<App>, mut red: mpsc::Receiver<Bytes>, al_puente: mpsc::Sender<Message>) -> Result<()> {
    let Ok(Some(clave)) = timeout(SALUDO, red.recv()).await else { return Ok(()) };
    let Ok((publica, mut entra, mut sale)) = app.identidad.acordar(&clave) else { return Ok(()) };
    al_puente.send(Message::binary(publica.to_vec())).await?;

    let (salida, mut por_enviar) = mpsc::channel::<Trama>(16);
    let escritor = tokio::spawn(async move {
        while let Some((tipo, datos)) = por_enviar.recv().await {
            let Ok(m) = sale.cerrar(&codificar(tipo, &datos)) else { break };
            if al_puente.send(Message::binary(m)).await.is_err() {
                break;
            }
        }
    });
    let (tx, mut entrada) = mpsc::channel::<Trama>(64);
    let lector = tokio::spawn(async move {
        while let Some(m) = red.recv().await {
            let Ok(trama) = entra.abrir(&m).and_then(|m| descodificar(&m)) else { break };
            if tx.send(trama).await.is_err() {
                break;
            }
        }
    });
    let resultado = conversar(app, &mut entrada, salida).await;
    lector.abort();
    let _ = timeout(Duration::from_secs(2), escritor).await; // deja salir lo último
    resultado
}

async fn conversar(app: Arc<App>, entrada: &mut mpsc::Receiver<Trama>, salida: Salida) -> Result<()> {
    let Ok(Some((b'H', clave))) = timeout(SALUDO, entrada.recv()).await else { return Ok(()) };
    if !app.consolas.conoce(&clave) {
        salida.send((b'U', vec![])).await?; // emparejamiento olvidado: que pida un código
        return Ok(());
    }
    let letras = app.motores.iter().map(|m| m.letra()).collect();
    salida.send((b'O', letras)).await?;
    println!("Playdate conectada.");
    app.panel.consola.store(true, SeqCst);

    let mut idioma = Idioma::default();
    let nueva = |motor, idioma| Charla::nueva(motor, app.carpeta.clone(), Ajustes { idioma, ..app.ajustes.clone() });
    let charla: CharlaCompartida = Arc::new(Mutex::new(nueva(app.motores[0], idioma)));
    let mut lista: Vec<Entrada> = Vec::new();
    let ultima = app.ultima.lock().unwrap().take().filter(|(cuando, ..)| cuando.elapsed() < RETOMAR);
    if let Some((_, motor, id)) = ultima {
        lista = charlas(&app).await?;
        if let Some(e) = lista.iter().find(|e| e.motor == motor && e.id == id) {
            abrir(&app, &charla, &salida, e, idioma).await?;
        }
    }
    charla.lock().await.preparar()?;
    let mut audio: Option<Vec<u8>> = None;
    let mut turno: Option<JoinHandle<()>> = None;

    while let Some((tipo, datos)) = entrada.recv().await {
        match tipo {
            b'S' => {
                cancelar(&mut turno, &charla, None).await?;
                audio = Some(Vec::new());
            }
            b'A' => {
                if let Some(a) = audio.as_mut().filter(|a| a.len() + datos.len() <= MAX_AUDIO) {
                    a.extend(datos);
                }
            }
            b'E' => match audio.take() {
                Some(a) if a.len() > RITMO_MICRO * 3 / 10 => {
                    cancelar(&mut turno, &charla, None).await?;
                    turno = Some(tokio::spawn(responder(app.clone(), charla.clone(), salida.clone(), a, idioma)));
                }
                _ => salida.send((b'R', idioma.di("Mantén A mientras hablas", "Hold A while you talk", "Aを押しながら話してください").into())).await?,
            },
            b'X' => {
                audio = None;
                cancelar(&mut turno, &charla, Some(&salida)).await?;
            }
            b'N' => {
                audio = None;
                cancelar(&mut turno, &charla, Some(&salida)).await?;
                let mut c = charla.lock().await;
                let pedido = datos.first().and_then(|&l| Motor::de_letra(l)).filter(|m| app.motores.contains(m));
                c.parar().await;
                *c = nueva(pedido.unwrap_or(c.motor), idioma);
                c.preparar()?;
            }
            b'I' => {
                let Some(nuevo) = Idioma::de_codigo(&datos) else { continue };
                idioma = nuevo;
                cancelar(&mut turno, &charla, None).await?;
                let mut c = charla.lock().await;
                c.hablar_en(idioma).await;
                c.preparar()?;
            }
            b'L' => {
                lista = charlas(&app).await?;
                for e in lista.iter().filter(|e| app.motores.contains(&e.motor)) {
                    salida.send((b'I', e.trama(idioma))).await?;
                }
                salida.send((b'J', vec![])).await?;
            }
            b'V' => {
                audio = None;
                cancelar(&mut turno, &charla, Some(&salida)).await?;
                let elegida = lista.iter().find(|e| {
                    datos.split_first().is_some_and(|(&m, id)| m == e.motor.letra() && id == e.id.as_bytes())
                });
                match elegida {
                    Some(e) => abrir(&app, &charla, &salida, e, idioma).await?,
                    None => salida.send((b'R', idioma.di("Esa charla ya no está", "That chat is gone", "その会話はもうありません").into())).await?,
                }
            }
            _ => break,
        }
    }
    cancelar(&mut turno, &charla, None).await?;
    let mut c = charla.lock().await;
    c.parar().await;
    if let Some(id) = c.id() {
        *app.ultima.lock().unwrap() = Some((Instant::now(), c.motor, id.to_owned()));
    }
    println!("Playdate desconectada.");
    app.panel.consola.store(false, SeqCst);
    Ok(())
}

async fn charlas(app: &Arc<App>) -> Result<Vec<Entrada>> {
    let app = app.clone();
    Ok(tokio::task::spawn_blocking(move || historial::listar(&app.casa, &app.carpeta)).await?)
}

/// Cambia a una charla guardada y manda a la consola lo último que se dijo en ella.
async fn abrir(app: &Arc<App>, charla: &CharlaCompartida, salida: &Salida, e: &Entrada, idioma: Idioma) -> Result<()> {
    {
        let mut c = charla.lock().await;
        c.parar().await;
        let propia = app.propias.es(&e.id);
        *c = Charla::continuar(e.motor, e.carpeta.clone(), Ajustes { idioma, ..app.ajustes.clone() }, e.id.clone(), propia);
        c.preparar()?;
    }
    let dicho = tokio::task::spawn_blocking({
        let (app, e) = (app.clone(), e.clone());
        move || historial::transcripcion(&app.casa, &e)
    })
    .await?;
    salida.send((b'B', vec![e.motor.letra()])).await?;
    for (voz, texto) in dicho {
        let tipo = if voz == Voz::Persona { b'T' } else { b'D' };
        for x in trocear(&texto, 1024) {
            salida.send((tipo, x.into())).await?;
        }
    }
    salida.send((b'Y', vec![])).await?;
    Ok(())
}

/// Corta el turno en marcha. Al abortar la tarea se cierran también `say` y lo pendiente de enviar.
async fn cancelar(turno: &mut Option<JoinHandle<()>>, charla: &CharlaCompartida, avisar: Option<&Salida>) -> Result<()> {
    let en_marcha = match turno.take() {
        Some(t) => {
            t.abort();
            t.await.is_err() // si había terminado por su cuenta, la IA sigue disponible
        }
        None => false,
    };
    if let Some(salida) = avisar {
        salida.send((b'C', vec![])).await?; // después de esto no llega nada del turno cancelado
    }
    if en_marcha {
        let mut c = charla.lock().await;
        c.parar().await;
        c.preparar()?;
    }
    Ok(())
}

async fn responder(app: Arc<App>, charla: CharlaCompartida, salida: Salida, audio: Vec<u8>, idioma: Idioma) {
    if let Err(e) = turno(&app, &charla, &salida, audio, idioma).await {
        eprintln!("Turno: {e:#}");
        let t = format!("{e:#}").to_lowercase();
        let aviso = if ["limit", "usage"].iter().any(|x| t.contains(x)) {
            idioma.di("Has llegado al límite de uso", "You've hit your usage limit", "使用量の上限に達しました")
        } else if ["log in", "login", "auth"].iter().any(|x| t.contains(x)) {
            idioma.di("Inicia sesión en tu ordenador", "Sign in on your computer", "PCでログインしてください")
        } else {
            idioma.di("Algo ha fallado en el ordenador", "Something failed on the computer", "PCで問題が発生しました")
        };
        let _ = salida.send((b'R', aviso.into())).await;
    }
}

async fn turno(app: &Arc<App>, charla: &CharlaCompartida, salida: &Salida, audio: Vec<u8>, idioma: Idioma) -> Result<()> {
    let inicio = Instant::now();
    let texto = tokio::task::spawn_blocking({
        let app = app.clone();
        move || app.oido.transcribir(&a_16k(&audio), idioma)
    })
    .await??;
    if texto.is_empty() {
        salida.send((b'R', idioma.di("No te he oído bien", "I didn't catch that", "よく聞き取れませんでした").into())).await?;
        return Ok(());
    }
    let transcrito = inicio.elapsed();
    for t in trocear(&para_pantalla(&texto), 1024) {
        salida.send((b'T', t.into())).await?;
    }

    // La IA escribe, se reparte el texto en frases y se van leyendo en orden, todo a la vez.
    let (eventos, mut por_repartir) = mpsc::unbounded_channel();
    let (frases, mut por_decir) = mpsc::unbounded_channel::<String>();
    let mut charla = charla.lock().await;
    let repartir = async move {
        let mut f = Frases::default();
        let mut primero = None;
        while let Some(evento) = por_repartir.recv().await {
            match evento {
                Evento::Texto(t) => {
                    primero.get_or_insert_with(|| inicio.elapsed());
                    for x in trocear(&para_pantalla(&t), 1024) {
                        salida.send((b'D', x.into())).await?;
                    }
                    f.mas(&t).into_iter().try_for_each(|x| frases.send(x))?;
                }
                Evento::Estado((es, en, ja)) => {
                    f.resto().map_or(Ok(()), |x| frases.send(x))?;
                    salida.send((b'W', idioma.di(es, en, ja).into())).await?;
                }
            }
        }
        f.resto().map_or(Ok(()), |x| frases.send(x))?;
        Ok(primero)
    };
    let decir = async {
        let mut primera = None;
        let mut enviado = 0;
        while let Some(frase) = por_decir.recv().await {
            let pcm = match app.boca.hablar(&frase, idioma).await {
                Ok(pcm) => pcm,
                Err(e) => {
                    eprintln!("Frase sin voz: {e:#}"); // el texto sigue llegando a la pantalla
                    continue;
                }
            };
            if !pcm.is_empty() {
                primera.get_or_insert_with(|| inicio.elapsed());
            }
            for trozo in pcm.chunks(1024) {
                salida.send((b'P', trozo.iter().map(|&m| a_mulaw(m)).collect())).await?;
                enviado += trozo.len();
                let sonado = (inicio.elapsed() - primera.unwrap_or_default()).as_secs_f64();
                let sobra = enviado as f64 / RITMO_VOZ as f64 - sonado - ADELANTO;
                if sobra > 0.0 {
                    tokio::time::sleep(Duration::from_secs_f64(sobra)).await;
                }
            }
        }
        anyhow::Ok(primera)
    };
    let ((), texto_en, voz_en) = tokio::try_join!(charla.preguntar(&texto, eventos), repartir, decir)?;
    if let Some(id) = charla.id() {
        app.propias.apuntar(id)?;
    }
    salida.send((b'F', vec![])).await.context("la consola se fue")?;
    let s = |d: Option<std::time::Duration>| d.map_or("—".into(), |d| format!("{:.1} s", d.as_secs_f32()));
    println!("transcrito {} · primer texto {} · primera voz {}", s(Some(transcrito)), s(texto_en), s(voz_en));
    Ok(())
}
