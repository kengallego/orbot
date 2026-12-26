//! Tramas entre la Playdate y el Mac: 1 byte de tipo, 2 de longitud (little endian) y los datos.
//! Cada una viaja cifrada (ver cifra.rs) en un mensaje binario de WebSocket, y cruza el puente (puente/src/puente.js).
//! Al emparejar (emparejar.rs): `E` prueba del código · `G` clave del Mac, sala y ficha · `O` recibido.
//!
//! Consola → Mac: `H` identidad · `S` empieza a hablar · `A` audio · `E` fin · `X` cancelar ·
//!   `N` charla nueva [motor] · `L` pedir el historial · `V` abrir una charla (motor e identificador) ·
//!   `I` idioma (en, es, ja)
//! Mac → consola: `O` lista (motores) · `U` sin emparejar · `T` lo que has dicho ·
//! `W` estado · `D` texto · `P` audio · `F` fin del turno · `R` error · `C` cancelado ·
//!   `I` una charla del historial · `J` fin del historial · `B` empieza una charla abierta (motor) · `Y` ya está entera

use anyhow::{Result, ensure};

pub const RITMO_MICRO: usize = 14_700;
pub const RITMO_VOZ: usize = 22_050;
const MAX: usize = 4096;

pub type Trama = (u8, Vec<u8>);

pub fn codificar(tipo: u8, datos: &[u8]) -> Vec<u8> {
    assert!(datos.len() <= MAX, "trama demasiado larga");
    let mut t = Vec::with_capacity(3 + datos.len());
    t.push(tipo);
    t.extend((datos.len() as u16).to_le_bytes());
    t.extend(datos);
    t
}

pub fn descodificar(mensaje: &[u8]) -> Result<Trama> {
    ensure!(mensaje.len() >= 3, "trama no válida");
    let (cabecera, datos) = mensaje.split_at(3);
    let n = u16::from_le_bytes([cabecera[1], cabecera[2]]) as usize;
    ensure!(n == datos.len() && n <= MAX, "trama no válida");
    Ok((cabecera[0], datos.to_vec()))
}

/// Corta el texto en trozos de hasta `max` bytes sin partir caracteres.
pub fn trocear(mut texto: &str, max: usize) -> Vec<&str> {
    let mut trozos = Vec::new();
    while !texto.is_empty() {
        let (a, b) = texto.split_at(texto.floor_char_boundary(max));
        trozos.push(a);
        texto = b;
    }
    trozos
}

/// μ-law G.711: 8 bits por muestra con calidad de voz.
pub fn a_mulaw(muestra: i16) -> u8 {
    let signo = if muestra < 0 { 0x80 } else { 0 };
    let s = (muestra as i32).abs().min(32_635) + 132;
    let exp = 31 - s.leading_zeros() as i32 - 7;
    !(signo | (exp << 4) | ((s >> (exp + 3)) & 0x0f)) as u8
}

pub fn de_mulaw(byte: u8) -> i16 {
    let u = !byte as i32;
    let v = ((((u & 0x0f) << 3) + 132) << ((u >> 4) & 7)) - 132;
    (if u & 0x80 != 0 { -v } else { v }) as i16
}

/// Audio de la consola → 16 kHz normalizado, lo que espera Whisper.
pub fn a_16k(mulaw: &[u8]) -> Vec<f32> {
    if mulaw.is_empty() {
        return Vec::new();
    }
    let pcm: Vec<f32> = mulaw.iter().map(|&b| de_mulaw(b) as f32 / 32_768.0).collect();
    let media = pcm.iter().sum::<f32>() / pcm.len() as f32;
    let pico = pcm.iter().fold(1e-5_f32, |p, v| p.max((v - media).abs()));
    let ganancia = (0.8 / pico).min(12.0);
    (0..pcm.len() * 16_000 / RITMO_MICRO)
        .map(|i| {
            let x = i as f64 * RITMO_MICRO as f64 / 16_000.0;
            let (j, f) = (x as usize, x.fract() as f32);
            let siguiente = pcm.get(j + 1).copied().unwrap_or(pcm[j]);
            (pcm[j] * (1.0 - f) + siguiente * f - media) * ganancia
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn tramas_de_ida_y_vuelta() {
        assert_eq!(descodificar(&codificar(b'D', "añó".as_bytes())).unwrap(), (b'D', "añó".into()));
        assert_eq!(descodificar(&codificar(b'F', b"")).unwrap(), (b'F', vec![]));
        for mala in [&b""[..], b"A", b"A\xff\xff", b"A\x01\x00", b"A\x00\x00x"] {
            assert!(descodificar(mala).is_err());
        }
    }

    #[test]
    fn trocear_no_parte_caracteres() {
        let t = "ñ".repeat(1000);
        let trozos = trocear(&t, 101);
        assert_eq!(trozos.concat(), t);
        assert!(trozos.iter().all(|x| x.len() <= 101));
    }

    #[test]
    fn mulaw_conserva_la_senal() {
        for v in [0, 100, -100, 5000, -5000, 32_767, -32_768_i16] {
            let error = (de_mulaw(a_mulaw(v)) as i32 - v as i32).abs();
            assert!(error <= 8.max((v as i32).abs() / 20), "{v}: {error}");
        }
        assert_eq!(a_16k(&[0xff; RITMO_MICRO]).len(), 16_000);
        assert!(a_16k(&[]).is_empty());
    }
}
