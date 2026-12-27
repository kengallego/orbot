//! Cifrado de extremo a extremo entre la consola y el Mac; el túnel solo ve bytes ilegibles.
//!
//! La consola aprende la clave pública del Mac al emparejarse (ver emparejar.rs). Al conectar, cada lado manda una clave
//! pública de un solo uso (X25519). De ahí salen dos claves, una por sentido, para XChaCha20-Poly1305 con contador.

use std::{fs, io::Write, path::Path};

use anyhow::{Context, Result, anyhow};
use blake2::{Blake2b512, Digest};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::equipo;

pub struct Identidad(StaticSecret);

impl Identidad {
    pub fn abrir(carpeta: &Path) -> Result<Self> {
        equipo::carpeta_privada(carpeta)?;
        let archivo = carpeta.join("identidad.key");
        if !archivo.exists() {
            let mut f = equipo::archivo_privado().write(true).create_new(true).open(&archivo)?;
            f.write_all(&rand::random::<[u8; 32]>())?;
        }
        let clave: [u8; 32] = fs::read(&archivo)?.try_into().ok().context("identidad.key está dañado")?;
        Ok(Self(clave.into()))
    }

    pub fn publica(&self) -> [u8; 32] {
        PublicKey::from(&self.0).to_bytes()
    }

    /// Sala del puente donde espera este ordenador. Solo la conocen el puente y las consolas emparejadas.
    pub fn sala(&self) -> String {
        crate::consolas::hex(&Blake2b512::new().chain_update(b"orbot-sala").chain_update(self.0.as_bytes()).finalize()[..16])
    }

    /// Clave de un solo uso de la consola → la del Mac, el canal de entrada y el de salida.
    pub fn acordar(&self, consola: &[u8]) -> Result<([u8; 32], Canal, Canal)> {
        let consola = PublicKey::from(<[u8; 32]>::try_from(consola)?);
        let mia = StaticSecret::from(rand::random::<[u8; 32]>());
        let publica = PublicKey::from(&mia).to_bytes();
        let h = Blake2b512::new()
            .chain_update(b"orbot1")
            .chain_update(self.0.diffie_hellman(&consola))
            .chain_update(mia.diffie_hellman(&consola))
            .chain_update(consola)
            .chain_update(self.publica())
            .chain_update(publica)
            .finalize();
        Ok((publica, Canal::nuevo(&h[..32])?, Canal::nuevo(&h[32..])?))
    }
}

pub struct Canal {
    cifra: XChaCha20Poly1305,
    mensajes: u64,
}

impl Canal {
    pub fn nuevo(clave: &[u8]) -> Result<Self> {
        Ok(Self { cifra: XChaCha20Poly1305::new_from_slice(clave).map_err(|e| anyhow!("{e}"))?, mensajes: 0 })
    }

    fn siguiente(&mut self) -> [u8; 24] {
        let mut n = [0; 24];
        n[..8].copy_from_slice(&self.mensajes.to_le_bytes());
        self.mensajes += 1;
        n
    }

    pub fn cerrar(&mut self, claro: &[u8]) -> Result<Vec<u8>> {
        let n = self.siguiente();
        self.cifra.encrypt(&n.into(), claro).map_err(|_| anyhow!("no se pudo cifrar"))
    }

    pub fn abrir(&mut self, cifrado: &[u8]) -> Result<Vec<u8>> {
        let n = self.siguiente();
        self.cifra.decrypt(&n.into(), cifrado).map_err(|_| anyhow!("mensaje alterado o de otra clave"))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_se_abre_en_orden_y_sin_tocar() {
        let mut a = Canal::nuevo(&[7; 32]).unwrap();
        let (uno, dos) = (a.cerrar(b"uno").unwrap(), a.cerrar(b"dos").unwrap());
        assert_eq!(uno.len(), 3 + 16);
        let abre = || Canal::nuevo(&[7; 32]).unwrap();
        let mut b = abre();
        assert_eq!(b.abrir(&uno).unwrap(), b"uno");
        assert_eq!(b.abrir(&dos).unwrap(), b"dos");
        assert!(b.abrir(&dos).is_err(), "repetido");
        assert!(abre().abrir(&dos).is_err(), "desordenado");
        let mut mala = uno.clone();
        mala[0] ^= 1;
        assert!(abre().abrir(&mala).is_err(), "alterado");
        assert!(Canal::nuevo(&[8; 32]).unwrap().abrir(&uno).is_err(), "otra clave");
    }

    #[test]
    fn la_identidad_se_conserva_y_es_privada() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = Identidad::abrir(dir.path()).unwrap().publica();
        assert_eq!(p, Identidad::abrir(dir.path()).unwrap().publica());
        assert_eq!(fs::metadata(dir.path().join("identidad.key")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
