//! Emparejar una consola con el código de 9 cifras que muestra en pantalla.
//!
//! Las 4 primeras cifras dicen en qué sala del puente espera. Las 5 últimas nunca se envían: son la contraseña de
//! un intercambio CPace (X25519 con Elligator 2), así que el puente no puede hacerse pasar por nadie y quien quiera
//! adivinarlas solo tiene un intento antes de que la consola cambie de código.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use blake2::{Blake2b512, Digest};
use futures_util::{SinkExt, StreamExt};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Error, Message};

use crate::{App, cifra::Canal, idioma::aqui, protocolo::{codificar, descodificar}, puente};

const ESPERA: Duration = Duration::from_secs(15);

unsafe extern "C" {
    fn crypto_elligator_map(curva: *mut u8, oculto: *const u8);
}

/// Punto de partida común a quienes conocen el código.
pub fn base(codigo: &str) -> [u8; 32] {
    let h = Blake2b512::new().chain_update(b"orbot-codigo").chain_update(codigo).finalize();
    let mut punto = [0; 32];
    // Las dos memorias miden los 32 bytes que la función lee y escribe.
    unsafe { crypto_elligator_map(punto.as_mut_ptr(), h.as_ptr()) };
    punto
}

/// (canal de entrada, canal de salida) vistos desde el ordenador.
pub fn canales(mia: [u8; 32], publica: &[u8; 32], suya: &[u8]) -> Result<(Canal, Canal)> {
    let punto: [u8; 32] = suya.try_into().context("clave no válida")?;
    let comun = x25519_dalek::x25519(mia, punto);
    ensure!(comun != [0; 32], "clave no válida");
    let h = Blake2b512::new()
        .chain_update(b"orbot-pareja")
        .chain_update(comun)
        .chain_update(publica)
        .chain_update(suya)
        .finalize();
    Ok((Canal::nuevo(&h[..32])?, Canal::nuevo(&h[32..])?))
}

pub async fn emparejar(app: &Arc<App>, codigo: &str) -> Result<()> {
    let mut ws = match puente::conectar(&app.puente, &format!("/pm/{}", &codigo[..4])).await {
        Ok(ws) => ws,
        Err(Error::Http(r)) if r.status() == 404 => bail!("{}", aqui("Ninguna Playdate está mostrando ese código.", "No Playdate is showing that code.")),
        Err(Error::Http(r)) if r.status() == 429 => bail!("{}", aqui("Demasiados intentos; espera un minuto.", "Too many attempts; wait a minute.")),
        Err(e) => return Err(e).context(aqui("Sin conexión. Comprueba internet.", "No connection. Check your internet.").to_owned()),
    };
    let mia = rand::random::<[u8; 32]>();
    let publica = x25519_dalek::x25519(mia, base(codigo));
    ws.send(Message::binary(publica.to_vec())).await?;
    let mal = aqui("El código no coincide. Escribe el nuevo que muestre la Playdate.", "The code didn't match. Type the new one on your Playdate.");
    let mut leer = async || loop {
        match timeout(ESPERA, ws.next()).await {
            Ok(Some(Ok(Message::Binary(m)))) => return Ok(m),
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            _ => bail!("{}", aqui("La Playdate se ha desconectado.", "The Playdate disconnected.")),
        }
    };
    let (mut entra, mut sale) = canales(mia, &publica, &leer().await?)?;
    let prueba = leer().await?;
    let Ok((b'E', _)) = entra.abrir(&prueba).and_then(|m| descodificar(&m)) else { bail!("{mal}") };
    let ficha = app.consolas.clave_nueva();
    let datos = [&app.identidad.publica()[..], app.identidad.sala().as_bytes(), ficha.as_bytes()].concat();
    ws.send(Message::binary(sale.cerrar(&codificar(b'G', &datos))?)).await?;
    let recibo = timeout(ESPERA, ws.next()).await.ok().flatten().context(aqui("La Playdate no ha confirmado. Repítelo.", "The Playdate didn't confirm. Try again.").to_owned())??;
    ensure!(matches!(entra.abrir(&recibo.into_data()).and_then(|m| descodificar(&m)), Ok((b'O', _))), "{mal}");
    app.consolas.guardar(&ficha)?;
    let _ = ws.close(None).await;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_coinciden_con_el_mismo_codigo() {
        let (a, b) = (rand::random(), rand::random());
        let intento = |codigo_a: &str, codigo_b: &str| {
            let (pa, pb) = (x25519_dalek::x25519(a, base(codigo_a)), x25519_dalek::x25519(b, base(codigo_b)));
            let (mut entra, _) = canales(a, &pa, &pb).unwrap();
            // El otro lado calcula lo mismo con su clave.
            let h = Blake2b512::new()
                .chain_update(b"orbot-pareja")
                .chain_update(x25519_dalek::x25519(b, pa))
                .chain_update(pa)
                .chain_update(pb)
                .finalize();
            entra.abrir(&Canal::nuevo(&h[..32]).unwrap().cerrar(b"hola").unwrap()).is_ok()
        };
        assert!(intento("482190735", "482190735"));
        assert!(!intento("482190735", "482190736"));
        assert!(canales(a, &[1; 32], &[0; 32]).is_err(), "punto trampa");
    }
}
