use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"HOLLOW\0\0";
const FORMAT: u8 = 1;
const MEMORY_KIB: u32 = 128 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("Wrong password.")]
    WrongPassword,
    #[error("This isn't a Hollow wallet file, or it's damaged.")]
    Corrupt,
    #[error("{0}")]
    Io(#[from] io::Error),
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Meta {
    pub name: String,
    pub network: String,
    #[serde(default)]
    pub view_only: bool,
}

#[derive(Clone)]
struct Header {
    memory: u32,
    passes: u32,
    lanes: u32,
    salt: [u8; 16],
    meta: Meta,
}

impl Header {
    fn fresh(meta: Meta) -> Header {
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);

        Header { memory: MEMORY_KIB, passes: PASSES, lanes: LANES, salt, meta }
    }

    fn encode(&self) -> Vec<u8> {
        let meta = serde_json::to_vec(&self.meta).expect("meta serializes");
        let mut out = Vec::with_capacity(64 + meta.len());
        out.extend_from_slice(MAGIC);
        out.push(FORMAT);
        out.extend_from_slice(&self.memory.to_le_bytes());
        out.extend_from_slice(&self.passes.to_le_bytes());
        out.extend_from_slice(&self.lanes.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&(meta.len() as u16).to_le_bytes());
        out.extend_from_slice(&meta);

        out
    }

    fn decode(bytes: &[u8]) -> Result<(Header, usize), VaultError> {
        let fixed = 8 + 1 + 12 + 16 + 2;
        if bytes.len() < fixed || &bytes[..8] != MAGIC || bytes[8] != FORMAT {
            return Err(VaultError::Corrupt);
        }

        let word = |pos: usize| u32::from_le_bytes(bytes[pos..pos + 4].try_into().expect("4 bytes"));
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&bytes[21..37]);
        let meta_len = u16::from_le_bytes([bytes[37], bytes[38]]) as usize;
        let end = fixed + meta_len;
        if bytes.len() < end {
            return Err(VaultError::Corrupt);
        }

        let meta: Meta = serde_json::from_slice(&bytes[fixed..end]).map_err(|_| VaultError::Corrupt)?;
        let header = Header { memory: word(9), passes: word(13), lanes: word(17), salt, meta };
        if header.memory < 8 * 1024 || header.memory > 4 * 1024 * 1024 || header.passes == 0 || header.passes > 64 || header.lanes == 0 || header.lanes > 16 {
            return Err(VaultError::Corrupt);
        }

        Ok((header, end))
    }

    fn derive(&self, password: &str) -> Zeroizing<[u8; 32]> {
        let params = Params::new(self.memory, self.passes, self.lanes, Some(32)).expect("argon2 params");
        let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let mut key = Zeroizing::new([0u8; 32]);
        argon.hash_password_into(password.as_bytes(), &self.salt, key.as_mut()).expect("argon2");

        key
    }
}

pub struct Vault {
    path: PathBuf,
    header: Header,
    key: Zeroizing<[u8; 32]>,
}

impl Vault {
    pub fn create(path: &Path, meta: Meta, password: &str) -> Vault {
        let header = Header::fresh(meta);
        let key = header.derive(password);

        Vault { path: path.to_path_buf(), header, key }
    }

    pub fn unlock(path: &Path, password: &str) -> Result<(Vault, Zeroizing<Vec<u8>>), VaultError> {
        let bytes = fs::read(path)?;
        let (header, end) = Header::decode(&bytes)?;
        if bytes.len() < end + 24 + 16 {
            return Err(VaultError::Corrupt);
        }

        let key = header.derive(password);
        let plain = decrypt(&key, &bytes[..end], &bytes[end..end + 24], &bytes[end + 24..])?;
        let vault = Vault { path: path.to_path_buf(), header, key };

        Ok((vault, plain))
    }

    pub fn meta(&self) -> &Meta {
        &self.header.meta
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn check(&self, password: &str) -> bool {
        let candidate = self.header.derive(password);

        candidate.as_slice().ct_eq(self.key.as_slice()).into()
    }

    pub fn rekey(&mut self, password: &str) {
        self.header = Header::fresh(self.header.meta.clone());
        self.key = self.header.derive(password);
    }

    pub fn rename(&mut self, name: &str) {
        self.header.meta.name = name.to_string();
    }

    pub fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let aad = self.header.encode();
        let mut nonce = [0u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(self.key.as_slice()));
        let sealed = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: &aad }).expect("encrypt");
        let mut out = aad;
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);

        out
    }

    pub fn write(&self, plain: &[u8]) -> io::Result<()> {
        write_atomic(&self.path, &self.seal(plain))
    }
}

fn decrypt(key: &[u8; 32], aad: &[u8], nonce: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let plain = cipher.decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad }).map_err(|_| VaultError::WrongPassword)?;

    Ok(Zeroizing::new(plain))
}

pub fn read_meta(path: &Path) -> Result<Meta, VaultError> {
    let mut buf = vec![0u8; 4096];
    let len = {
        use std::io::Read;
        let mut file = File::open(path)?;
        file.read(&mut buf)?
    };
    let (header, _) = Header::decode(&buf[..len])?;

    Ok(header.meta)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    ensure_private_dir(dir)?;
    let tmp = path.with_extension("tmp");
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    {
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    fs::rename(&tmp, path)?;
    sync_dir(dir)
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open() {
        let dir = std::env::temp_dir().join(format!("hollow-vault-{}", std::process::id()));
        let path = dir.join("w.hollow");
        let meta = Meta { name: "Test".into(), network: "stagenet".into(), view_only: false };
        let vault = Vault::create(&path, meta.clone(), "correct horse");
        vault.write(b"secret payload").unwrap();

        assert_eq!(read_meta(&path).unwrap(), meta);
        assert!(matches!(Vault::unlock(&path, "wrong"), Err(VaultError::WrongPassword)));
        let (opened, plain) = Vault::unlock(&path, "correct horse").unwrap();
        assert_eq!(plain.as_slice(), b"secret payload");
        assert!(opened.check("correct horse"));
        assert!(!opened.check("correct horsf"));

        let mut bytes = fs::read(&path).unwrap();
        bytes[45] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(Vault::unlock(&path, "correct horse").is_err());

        #[cfg(unix)]
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        fs::remove_dir_all(&dir).unwrap();
    }
}
