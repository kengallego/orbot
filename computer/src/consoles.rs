//! Which Playdates may come in. Only the hash of each key is stored, never the key.

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::Result;
use sha2::{Digest, Sha256};

use crate::platform;

pub struct Consoles {
    file: PathBuf,
    hashes: Mutex<BTreeSet<String>>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Consoles {
    pub fn open(folder: &Path) -> Result<Self> {
        platform::private_dir(folder)?;
        let file = folder.join("consoles.json");
        let hashes = if file.exists() { serde_json::from_slice(&fs::read(&file)?)? } else { BTreeSet::new() };
        Ok(Self { file, hashes: Mutex::new(hashes) })
    }

    pub fn none(&self) -> bool {
        self.hashes.lock().unwrap().is_empty()
    }

    pub fn knows(&self, key: &[u8]) -> bool {
        self.hashes.lock().unwrap().contains(&hex(&Sha256::digest(key)))
    }

    pub fn new_key(&self) -> String {
        hex(&rand::random::<[u8; 16]>())
    }

    pub fn save(&self, key: &str) -> Result<()> {
        let mut hashes = self.hashes.lock().unwrap();
        hashes.insert(hex(&Sha256::digest(key)));
        let mut f = platform::private_file().write(true).create(true).truncate(true).open(&self.file)?;
        f.write_all(&serde_json::to_vec(&*hashes)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paired_consoles_get_in() {
        let dir = tempfile::tempdir().unwrap();
        let c = Consoles::open(dir.path()).unwrap();
        let key = c.new_key();
        assert!(c.none() && !c.knows(b"") && !c.knows(key.as_bytes()));
        c.save(&key).unwrap();
        let other = Consoles::open(dir.path()).unwrap();
        assert!(other.knows(key.as_bytes()) && !other.knows(b"other"));
        assert!(!fs::read_to_string(dir.path().join("consoles.json")).unwrap().contains(&key));
    }
}
