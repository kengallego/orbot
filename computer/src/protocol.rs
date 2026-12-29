//! Frames between the Playdate and the computer: 1 type byte, 2 length bytes (little endian) and the data.
//! Each one travels encrypted (see cipher.rs) in a binary WebSocket message, and crosses the bridge (bridge/src/bridge.js).
//! When pairing (pairing.rs): `E` proof of the code · `G` computer's key, room and token · `O` received.
//!
//! Console → computer: `H` identity · `S` starts talking · `A` audio · `E` end · `X` cancel ·
//!   `N` new chat [engine] · `L` request the history · `V` open a chat (engine and identifier) ·
//!   `I` language (en, es, ja)
//! Computer → console: `O` ready (engines) · `U` not paired · `T` what you said ·
//! `W` status · `D` text · `P` audio · `F` end of turn · `R` error · `C` cancelled ·
//!   `I` a chat from the history · `J` end of the history · `B` an opened chat starts (engine) · `Y` it is complete

use anyhow::{Result, ensure};

pub const MIC_RATE: usize = 14_700;
pub const VOICE_RATE: usize = 22_050;
const MAX: usize = 4096;

pub type Frame = (u8, Vec<u8>);

pub fn encode(kind: u8, data: &[u8]) -> Vec<u8> {
    assert!(data.len() <= MAX, "frame too long");
    let mut t = Vec::with_capacity(3 + data.len());
    t.push(kind);
    t.extend((data.len() as u16).to_le_bytes());
    t.extend(data);
    t
}

pub fn decode(message: &[u8]) -> Result<Frame> {
    ensure!(message.len() >= 3, "invalid frame");
    let (header, data) = message.split_at(3);
    let n = u16::from_le_bytes([header[1], header[2]]) as usize;
    ensure!(n == data.len() && n <= MAX, "invalid frame");
    Ok((header[0], data.to_vec()))
}

/// Cuts the text into chunks of up to `max` bytes without splitting characters.
pub fn split_text(mut text: &str, max: usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    while !text.is_empty() {
        let (a, b) = text.split_at(text.floor_char_boundary(max));
        chunks.push(a);
        text = b;
    }
    chunks
}

/// μ-law G.711: 8 bits per sample with voice quality.
pub fn to_mulaw(sample: i16) -> u8 {
    let sign = if sample < 0 { 0x80 } else { 0 };
    let s = (sample as i32).abs().min(32_635) + 132;
    let exp = 31 - s.leading_zeros() as i32 - 7;
    !(sign | (exp << 4) | ((s >> (exp + 3)) & 0x0f)) as u8
}

pub fn from_mulaw(byte: u8) -> i16 {
    let u = !byte as i32;
    let v = ((((u & 0x0f) << 3) + 132) << ((u >> 4) & 7)) - 132;
    (if u & 0x80 != 0 { -v } else { v }) as i16
}

/// Console audio → normalised 16 kHz, what Whisper expects.
pub fn to_16k(mulaw: &[u8]) -> Vec<f32> {
    if mulaw.is_empty() {
        return Vec::new();
    }
    let pcm: Vec<f32> = mulaw.iter().map(|&b| from_mulaw(b) as f32 / 32_768.0).collect();
    let mean = pcm.iter().sum::<f32>() / pcm.len() as f32;
    let peak = pcm.iter().fold(1e-5_f32, |p, v| p.max((v - mean).abs()));
    let gain = (0.8 / peak).min(12.0);
    (0..pcm.len() * 16_000 / MIC_RATE)
        .map(|i| {
            let x = i as f64 * MIC_RATE as f64 / 16_000.0;
            let (j, f) = (x as usize, x.fract() as f32);
            let advance = pcm.get(j + 1).copied().unwrap_or(pcm[j]);
            (pcm[j] * (1.0 - f) + advance * f - mean) * gain
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        assert_eq!(decode(&encode(b'D', "añó".as_bytes())).unwrap(), (b'D', "añó".into()));
        assert_eq!(decode(&encode(b'F', b"")).unwrap(), (b'F', vec![]));
        for bad in [&b""[..], b"A", b"A\xff\xff", b"A\x01\x00", b"A\x00\x00x"] {
            assert!(decode(bad).is_err());
        }
    }

    #[test]
    fn split_text_keeps_characters_whole() {
        let t = "ñ".repeat(1000);
        let chunks = split_text(&t, 101);
        assert_eq!(chunks.concat(), t);
        assert!(chunks.iter().all(|x| x.len() <= 101));
    }

    #[test]
    fn mulaw_preserves_the_signal() {
        for v in [0, 100, -100, 5000, -5000, 32_767, -32_768_i16] {
            let error = (from_mulaw(to_mulaw(v)) as i32 - v as i32).abs();
            assert!(error <= 8.max((v as i32).abs() / 20), "{v}: {error}");
        }
        assert_eq!(to_16k(&[0xff; MIC_RATE]).len(), 16_000);
        assert!(to_16k(&[]).is_empty());
    }
}
