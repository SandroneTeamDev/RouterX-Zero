//! RouterX-Zero secure storage: `.rxbk` encrypted backup envelope.
//!
//! Envelope (same shape as the All In AIBK format, but a new magic):
//!   magic "RXBK" (4) | version (1) | kdf (1) | flags (2) | iterations (4)
//!   | salt (16) | nonce (12)  = 40-byte header, used as AES-GCM AAD
//!   | ciphertext + 16-byte GCM tag
//! Key: PBKDF2-HMAC-SHA256(password, salt, 600000) -> 32 bytes.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use sha2::{Digest, Sha256};

pub const MAGIC: [u8; 4] = *b"RXBK";
pub const VERSION_1: u8 = 1;
pub const KDF_PBKDF2_HMAC_SHA256: u8 = 1;
pub const ITERATIONS: u32 = 600_000;
pub const HEADER_BYTES: usize = 40;
pub const SALT_BYTES: usize = 16;
pub const NONCE_BYTES: usize = 12;
pub const TAG_BYTES: usize = 16;
pub const MAX_BACKUP_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PLAINTEXT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum BackupError {
    BadMagic,
    UnsupportedVersion(u8),
    UnsupportedKdf(u8),
    UnsupportedFlags(u16),
    Truncated,
    TooLarge,
    BadPassword,
    Crypto,
    Json(serde_json::Error),
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackupError::BadMagic => write!(f, "not a RouterX-Zero backup (bad magic)"),
            BackupError::UnsupportedVersion(v) => write!(f, "unsupported backup version: {v}"),
            BackupError::UnsupportedKdf(k) => write!(f, "unsupported kdf: {k}"),
            BackupError::UnsupportedFlags(fl) => write!(f, "unsupported backup flags: {fl}"),
            BackupError::Truncated => write!(f, "backup is truncated"),
            BackupError::TooLarge => write!(f, "backup is too large"),
            BackupError::BadPassword => write!(f, "wrong password or corrupted backup"),
            BackupError::Crypto => write!(f, "crypto error"),
            BackupError::Json(e) => write!(f, "json error: {e}"),
        }
    }
}

impl std::error::Error for BackupError {}

impl From<serde_json::Error> for BackupError {
    fn from(e: serde_json::Error) -> Self {
        BackupError::Json(e)
    }
}

fn derive_key(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, ITERATIONS, &mut key);
    key
}

fn random_bytes(n: usize) -> Vec<u8> {
    use rand::Rng;
    let mut rng = rand::rng();
    let mut buf = vec![0u8; n];
    rng.fill_bytes(&mut buf);
    buf
}

pub fn encrypt(plaintext: &[u8], password: &str) -> Result<Vec<u8>, BackupError> {
    if password.is_empty() {
        return Err(BackupError::BadPassword);
    }
    if plaintext.len() > MAX_PLAINTEXT_BYTES {
        return Err(BackupError::TooLarge);
    }
    let salt = random_bytes(SALT_BYTES);
    let nonce = random_bytes(NONCE_BYTES);
    let mut header = Vec::with_capacity(HEADER_BYTES);
    header.extend_from_slice(&MAGIC);
    header.push(VERSION_1);
    header.push(KDF_PBKDF2_HMAC_SHA256);
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(&ITERATIONS.to_le_bytes());
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce);
    debug_assert_eq!(header.len(), HEADER_BYTES);

    let key = derive_key(password, &salt);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| BackupError::Crypto)?;
    let nonce_ref = Nonce::try_from(nonce.as_slice()).map_err(|_| BackupError::Crypto)?;
    let ct = cipher
        .encrypt(
            &nonce_ref,
            Payload {
                msg: plaintext,
                aad: &header,
            },
        )
        .map_err(|_| BackupError::Crypto)?;
    let mut out = header;
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn decrypt(backup: &[u8], password: &str) -> Result<Vec<u8>, BackupError> {
    if backup.len() < HEADER_BYTES + TAG_BYTES {
        return Err(BackupError::Truncated);
    }
    if backup.len() > MAX_BACKUP_BYTES {
        return Err(BackupError::TooLarge);
    }
    if backup[0..4] != MAGIC {
        return Err(BackupError::BadMagic);
    }
    let version = backup[4];
    if version != VERSION_1 {
        return Err(BackupError::UnsupportedVersion(version));
    }
    let kdf = backup[5];
    if kdf != KDF_PBKDF2_HMAC_SHA256 {
        return Err(BackupError::UnsupportedKdf(kdf));
    }
    let flags = u16::from_le_bytes([backup[6], backup[7]]);
    if flags != 0 {
        return Err(BackupError::UnsupportedFlags(flags));
    }
    let iterations = u32::from_le_bytes([backup[8], backup[9], backup[10], backup[11]]);
    if iterations == 0 || iterations > 10_000_000 {
        return Err(BackupError::Crypto);
    }
    let salt = &backup[12..28];
    let nonce = &backup[28..40];
    let header = &backup[..HEADER_BYTES];
    let body = &backup[HEADER_BYTES..];

    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, iterations, &mut key);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| BackupError::Crypto)?;
    let nonce_ref = Nonce::try_from(nonce).map_err(|_| BackupError::Crypto)?;
    cipher
        .decrypt(
            &nonce_ref,
            Payload {
                msg: body,
                aad: header,
            },
        )
        .map_err(|_| BackupError::BadPassword)
}

/// Serialize a JSON value into an `.rxbk` envelope.
pub fn encrypt_json<T: serde::Serialize>(
    value: &T,
    password: &str,
) -> Result<Vec<u8>, BackupError> {
    let json = serde_json::to_vec(value)?;
    encrypt(&json, password)
}

/// Decrypt an `.rxbk` envelope into a JSON value.
pub fn decrypt_json<T: serde::de::DeserializeOwned>(
    backup: &[u8],
    password: &str,
) -> Result<T, BackupError> {
    let plain = decrypt(backup, password)?;
    Ok(serde_json::from_slice(&plain)?)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>, BackupError> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|_| BackupError::Crypto)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_tamper_detection() {
        let payload = br#"{"version":1,"note":"hello"}"#;
        let enc = encrypt(payload, "hunter2").unwrap();
        assert_eq!(&enc[..4], b"RXBK");
        let dec = decrypt(&enc, "hunter2").unwrap();
        assert_eq!(dec, payload);
        assert!(matches!(
            decrypt(&enc, "wrong"),
            Err(BackupError::BadPassword)
        ));

        let mut bad = enc.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        assert!(matches!(
            decrypt(&bad, "hunter2"),
            Err(BackupError::BadPassword)
        ));
    }

    #[test]
    fn header_aad_is_authenticated() {
        let enc = encrypt(b"abc", "pw").unwrap();
        let mut bad = enc.clone();
        bad[30] ^= 0xff;
        assert!(decrypt(&bad, "pw").is_err());
    }

    #[test]
    fn json_roundtrip() {
        let v = serde_json::json!({"a": 1, "b": "x"});
        let enc = encrypt_json(&v, "pw").unwrap();
        let out: serde_json::Value = decrypt_json(&enc, "pw").unwrap();
        assert_eq!(v, out);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut enc = encrypt(b"abc", "pw").unwrap();
        enc[0] = b'X';
        assert!(matches!(decrypt(&enc, "pw"), Err(BackupError::BadMagic)));
    }
}
