//! End-to-end encryption between the console and the computer; the bridge only sees unreadable bytes.
//!
//! The console learns the computer's public key when pairing (see pairing.rs). On connecting, each side sends a
//! single-use public key (X25519). From there come two keys, one per direction, for XChaCha20-Poly1305 with a counter.

use std::{fs, io::Write, path::Path};

use anyhow::{Context, Result, anyhow};
use blake2::{Blake2b512, Digest};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::{language::ui_text, platform};

pub struct Identity(StaticSecret);

impl Identity {
    pub fn open(folder: &Path) -> Result<Self> {
        platform::private_dir(folder)?;
        let file = folder.join("identity.key");
        if !file.exists() {
            let mut f = platform::private_file().write(true).create_new(true).open(&file)?;
            f.write_all(&rand::random::<[u8; 32]>())?;
        }
        let key: [u8; 32] = fs::read(&file)?.try_into().ok().context(ui_text("identity.key está dañado", "identity.key is damaged"))?;
        Ok(Self(key.into()))
    }

    pub fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.0).to_bytes()
    }

    /// Bridge room where this computer waits. Only the bridge and the paired consoles know it.
    /// The Spanish label is part of the protocol: changing it would unpair every console.
    pub fn room(&self) -> String {
        crate::consoles::hex(&Blake2b512::new().chain_update(b"orbot-sala").chain_update(self.0.as_bytes()).finalize()[..16])
    }

    /// The console's single-use key → the computer's, the incoming channel and the outgoing one.
    pub fn agree(&self, console: &[u8]) -> Result<([u8; 32], Channel, Channel)> {
        let console = PublicKey::from(<[u8; 32]>::try_from(console)?);
        let mine = StaticSecret::from(rand::random::<[u8; 32]>());
        let public = PublicKey::from(&mine).to_bytes();
        let h = Blake2b512::new()
            .chain_update(b"orbot1")
            .chain_update(self.0.diffie_hellman(&console))
            .chain_update(mine.diffie_hellman(&console))
            .chain_update(console)
            .chain_update(self.public())
            .chain_update(public)
            .finalize();
        Ok((public, Channel::new(&h[..32])?, Channel::new(&h[32..])?))
    }
}

pub struct Channel {
    cipher: XChaCha20Poly1305,
    messages: u64,
}

impl Channel {
    pub fn new(key: &[u8]) -> Result<Self> {
        Ok(Self { cipher: XChaCha20Poly1305::new_from_slice(key).map_err(|e| anyhow!("{e}"))?, messages: 0 })
    }

    fn advance(&mut self) -> [u8; 24] {
        let mut n = [0; 24];
        n[..8].copy_from_slice(&self.messages.to_le_bytes());
        self.messages += 1;
        n
    }

    pub fn close(&mut self, plain: &[u8]) -> Result<Vec<u8>> {
        let n = self.advance();
        self.cipher.encrypt(&n.into(), plain).map_err(|_| anyhow!("could not encrypt"))
    }

    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>> {
        let n = self.advance();
        self.cipher.decrypt(&n.into(), sealed).map_err(|_| anyhow!("message tampered with or from another key"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_in_order_and_untouched() {
        let mut a = Channel::new(&[7; 32]).unwrap();
        let (one, two) = (a.close(b"one").unwrap(), a.close(b"two").unwrap());
        assert_eq!(one.len(), 3 + 16);
        let fresh = || Channel::new(&[7; 32]).unwrap();
        let mut b = fresh();
        assert_eq!(b.open(&one).unwrap(), b"one");
        assert_eq!(b.open(&two).unwrap(), b"two");
        assert!(b.open(&two).is_err(), "repeated");
        assert!(fresh().open(&two).is_err(), "out of order");
        let mut bad = one.clone();
        bad[0] ^= 1;
        assert!(fresh().open(&bad).is_err(), "tampered");
        assert!(Channel::new(&[8; 32]).unwrap().open(&one).is_err(), "another key");
    }

    #[test]
    #[cfg(unix)]
    fn identity_persists_and_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = Identity::open(dir.path()).unwrap().public();
        assert_eq!(p, Identity::open(dir.path()).unwrap().public());
        assert_eq!(fs::metadata(dir.path().join("identity.key")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
