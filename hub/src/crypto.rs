//! Session tokens, password hashing, encryption of platform tokens at rest and signed media URLs.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

/// A random URL-safe token (session tokens, OAuth state).
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn sha256(input: &[u8]) -> Vec<u8> {
    Sha256::digest(input).to_vec()
}

pub fn hash_password(password: &str) -> AppResult<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(AppError::internal)
}

pub fn verify_password(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    }
}

/// Encrypts platform tokens before they go into Postgres and signs public media URLs.
pub struct Crypto {
    cipher: Aes256Gcm,
    sign_key: Vec<u8>,
}

impl Crypto {
    pub fn new(key: &[u8; 32]) -> Self {
        let mut derived = Sha256::new();
        derived.update(b"fanout media url signing\0");
        derived.update(key);
        Crypto {
            cipher: Aes256Gcm::new_from_slice(key).expect("32-byte key"),
            sign_key: derived.finalize().to_vec(),
        }
    }

    /// nonce (12 bytes) || ciphertext
    pub fn encrypt(&self, plaintext: &str) -> AppResult<Vec<u8>> {
        let mut nonce = [0u8; 12];
        rand::fill(&mut nonce);
        let nonce_arr = Nonce::try_from(&nonce[..]).map_err(AppError::internal)?;
        let ciphertext = self.cipher.encrypt(&nonce_arr, plaintext.as_bytes()).map_err(AppError::internal)?;
        let mut out = nonce.to_vec();
        out.extend(ciphertext);
        Ok(out)
    }

    pub fn decrypt(&self, data: &[u8]) -> AppResult<String> {
        if data.len() < 13 {
            return Err(AppError::internal("encrypted token too short"));
        }
        let (nonce, ciphertext) = data.split_at(12);
        let nonce = Nonce::try_from(nonce).map_err(AppError::internal)?;
        let plain = self.cipher.decrypt(&nonce, ciphertext).map_err(AppError::internal)?;
        String::from_utf8(plain).map_err(AppError::internal)
    }

    fn mac(&self, message: &str) -> Hmac<Sha256> {
        let mut mac = <Hmac<Sha256>>::new_from_slice(&self.sign_key).expect("hmac accepts any key length");
        mac.update(message.as_bytes());
        mac
    }

    /// Signature over `id:expires` for `/public/media/:id?exp=&sig=`.
    pub fn sign_media(&self, id: &str, expires: i64) -> String {
        URL_SAFE_NO_PAD.encode(self.mac(&format!("{id}:{expires}")).finalize().into_bytes())
    }

    pub fn verify_media(&self, id: &str, expires: i64, signature: &str) -> bool {
        let Ok(sig) = URL_SAFE_NO_PAD.decode(signature) else { return false };
        self.mac(&format!("{id}:{expires}")).verify_slice(&sig).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_roundtrip() {
        let c = Crypto::new(&[3; 32]);
        let enc = c.encrypt("ya29.secret").unwrap();
        assert_ne!(&enc[12..], b"ya29.secret");
        assert_eq!(c.decrypt(&enc).unwrap(), "ya29.secret");
    }

    #[test]
    fn media_signature() {
        let c = Crypto::new(&[3; 32]);
        let sig = c.sign_media("abc", 100);
        assert!(c.verify_media("abc", 100, &sig));
        assert!(!c.verify_media("abc", 101, &sig));
        assert!(!c.verify_media("abd", 100, &sig));
    }

    #[test]
    fn password_hash_verifies() {
        let h = hash_password("korrekt pferd batterie").unwrap();
        assert!(verify_password("korrekt pferd batterie", &h));
        assert!(!verify_password("falsch", &h));
    }
}
