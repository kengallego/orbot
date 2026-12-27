//! Qué Playdates pueden entrar. Solo se guarda la huella de cada clave, nunca la clave.

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::Result;
use sha2::{Digest, Sha256};

use crate::equipo;

pub struct Consolas {
    archivo: PathBuf,
    huellas: Mutex<BTreeSet<String>>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Consolas {
    pub fn abrir(carpeta: &Path) -> Result<Self> {
        equipo::carpeta_privada(carpeta)?;
        let archivo = carpeta.join("consolas.json");
        let huellas = if archivo.exists() { serde_json::from_slice(&fs::read(&archivo)?)? } else { BTreeSet::new() };
        Ok(Self { archivo, huellas: Mutex::new(huellas) })
    }

    pub fn ninguna(&self) -> bool {
        self.huellas.lock().unwrap().is_empty()
    }

    pub fn conoce(&self, clave: &[u8]) -> bool {
        self.huellas.lock().unwrap().contains(&hex(&Sha256::digest(clave)))
    }

    pub fn clave_nueva(&self) -> String {
        hex(&rand::random::<[u8; 16]>())
    }

    pub fn guardar(&self, clave: &str) -> Result<()> {
        let mut huellas = self.huellas.lock().unwrap();
        huellas.insert(hex(&Sha256::digest(clave)));
        let mut f = equipo::archivo_privado().write(true).create(true).truncate(true).open(&self.archivo)?;
        f.write_all(&serde_json::to_vec(&*huellas)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_entra_quien_se_empareja() {
        let dir = tempfile::tempdir().unwrap();
        let c = Consolas::abrir(dir.path()).unwrap();
        let clave = c.clave_nueva();
        assert!(c.ninguna() && !c.conoce(b"") && !c.conoce(clave.as_bytes()));
        c.guardar(&clave).unwrap();
        let otra = Consolas::abrir(dir.path()).unwrap();
        assert!(otra.conoce(clave.as_bytes()) && !otra.conoce(b"otra"));
        assert!(!fs::read_to_string(dir.path().join("consolas.json")).unwrap().contains(&clave));
    }
}
