//! Pairing a console with the 9-digit code it shows on screen.
//!
//! The first 4 digits say which bridge room it waits in. The last 5 are never sent: they are the password of
//! a CPace exchange (X25519 with Elligator 2), so the bridge can't impersonate anyone and whoever tries to
//! guess them has a single attempt before the console changes its code.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use blake2::{Blake2b512, Digest};
use futures_util::{SinkExt, StreamExt};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Error, Message};

use crate::{App, cipher::Channel, language::ui_text, protocol::{encode, decode}, bridge};

const WAIT: Duration = Duration::from_secs(15);

unsafe extern "C" {
    fn crypto_elligator_map(curve: *mut u8, hidden: *const u8);
}

// "orbot-codigo" and "orbot-pareja" are part of the protocol: the console uses the same bytes.
/// Starting point shared by those who know the code.
pub fn base(code: &str) -> [u8; 32] {
    let h = Blake2b512::new().chain_update(b"orbot-codigo").chain_update(code).finalize();
    let mut point = [0; 32];
    // Both buffers have the 32 bytes the function reads and writes.
    unsafe { crypto_elligator_map(point.as_mut_ptr(), h.as_ptr()) };
    point
}

/// (incoming channel, outgoing channel) as seen from the computer.
pub fn channels(mine: [u8; 32], public: &[u8; 32], theirs: &[u8]) -> Result<(Channel, Channel)> {
    let point: [u8; 32] = theirs.try_into().context(ui_text("Clave no válida", "Invalid key").to_owned())?;
    let shared = x25519_dalek::x25519(mine, point);
    ensure!(shared != [0; 32], "{}", ui_text("Clave no válida", "Invalid key"));
    let h = Blake2b512::new()
        .chain_update(b"orbot-pareja")
        .chain_update(shared)
        .chain_update(public)
        .chain_update(theirs)
        .finalize();
    Ok((Channel::new(&h[..32])?, Channel::new(&h[32..])?))
}

pub async fn pair(app: &Arc<App>, code: &str) -> Result<()> {
    let mut ws = match bridge::connect(&app.bridge, &format!("/pm/{}", &code[..4])).await {
        Ok(ws) => ws,
        Err(Error::Http(r)) if r.status() == 404 => bail!("{}", ui_text("Ninguna Playdate está mostrando ese código.", "No Playdate is showing that code.")),
        Err(Error::Http(r)) if r.status() == 429 => bail!("{}", ui_text("Demasiados intentos; espera un minuto.", "Too many attempts; wait a minute.")),
        Err(e) => return Err(e).context(ui_text("Sin conexión. Comprueba internet.", "No connection. Check your internet.").to_owned()),
    };
    let mine = rand::random::<[u8; 32]>();
    let public = x25519_dalek::x25519(mine, base(code));
    ws.send(Message::binary(public.to_vec())).await?;
    let wrong = ui_text("El código no coincide. Escribe el nuevo que muestre la Playdate.", "The code didn't match. Type the new one on your Playdate.");
    let mut read = async || loop {
        match timeout(WAIT, ws.next()).await {
            Ok(Some(Ok(Message::Binary(m)))) => return Ok(m),
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            _ => bail!("{}", ui_text("La Playdate se ha desconectado.", "The Playdate disconnected.")),
        }
    };
    let (mut incoming, mut outgoing) = channels(mine, &public, &read().await?)?;
    let proof = read().await?;
    let Ok((b'E', _)) = incoming.open(&proof).and_then(|m| decode(&m)) else { bail!("{wrong}") };
    let token = app.consoles.new_key();
    let data = [&app.identity.public()[..], app.identity.room().as_bytes(), token.as_bytes()].concat();
    ws.send(Message::binary(outgoing.close(&encode(b'G', &data))?)).await?;
    let receipt = timeout(WAIT, ws.next()).await.ok().flatten().context(ui_text("La Playdate no ha confirmado. Repítelo.", "The Playdate didn't confirm. Try again.").to_owned())??;
    ensure!(matches!(incoming.open(&receipt.into_data()).and_then(|m| decode(&m)), Ok((b'O', _))), "{wrong}");
    app.consoles.save(&token)?;
    let _ = ws.close(None).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_match_with_the_same_code() {
        let (a, b) = (rand::random(), rand::random());
        let attempt = |code_a: &str, code_b: &str| {
            let (pa, pb) = (x25519_dalek::x25519(a, base(code_a)), x25519_dalek::x25519(b, base(code_b)));
            let (mut incoming, _) = channels(a, &pa, &pb).unwrap();
            // The other side computes the same with its own key.
            let h = Blake2b512::new()
                .chain_update(b"orbot-pareja")
                .chain_update(x25519_dalek::x25519(b, pa))
                .chain_update(pa)
                .chain_update(pb)
                .finalize();
            incoming.open(&Channel::new(&h[..32]).unwrap().close(b"hello").unwrap()).is_ok()
        };
        assert!(attempt("482190735", "482190735"));
        assert!(!attempt("482190735", "482190736"));
        assert!(channels(a, &[1; 32], &[0; 32]).is_err(), "trap point");
    }
}
