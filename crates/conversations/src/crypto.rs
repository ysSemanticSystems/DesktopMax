//! Encryption for conversation content at rest.
//!
//! - **ML-KEM-768** seed in OS keychain → decapsulate `crypto_meta` ciphertext → HKDF → content key
//! - **XChaCha20-Poly1305** AEAD for message JSON (`enc:v2:` with per-message random nonce + AAD)
//!
//! In this single-device threat model the ML-KEM layer is key-wrapping equivalent to storing a
//! 32-byte symmetric key in the keychain directly; load-bearing protections are AEAD + keychain custody.
//! See `docs/CONVERSATIONS.md` for the full threat model.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chacha20poly1305::aead::{Aead, KeyInit as AeadKeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use ml_kem::kem::{Decapsulate, Encapsulate, KeyExport};
use ml_kem::{DecapsulationKey, Kem, MlKem768, Seed};
use rand::RngCore;
use sha2::Sha256;
use uuid::Uuid;
use zeroize::ZeroizeOnDrop;

use crate::error::{ConversationsError, Result};

const KEYCHAIN_SERVICE: &str = "desktopmax";
const KEYCHAIN_USER: &str = "conversations-ml-kem768-seed";
const ENVELOPE_PREFIX: &[u8; 4] = b"DMX1";
const HKDF_INFO: &[u8] = b"desktopmax-conversations-v1-dek";
const STORED_PREFIX_V1: &str = "enc:v1:";
const STORED_PREFIX_V2: &str = "enc:v2:";
const ENVELOPE_VERSION_V1: u8 = 1;
const ENVELOPE_VERSION_V2: u8 = 2;

type ContentKey = [u8; 32];

#[derive(ZeroizeOnDrop)]
struct DerivedKeys {
    content_key: ContentKey,
}

impl DerivedKeys {
    fn from_shared(shared: &[u8]) -> Self {
        let hk = Hkdf::<Sha256>::new(None, shared);
        let mut content_key = ContentKey::default();
        hk.expand(HKDF_INFO, &mut content_key)
            .expect("HKDF expand to 32 bytes");
        Self { content_key }
    }
}

pub struct CryptoContext {
    _decapsulation_key: DecapsulationKey<MlKem768>,
    kem_ciphertext: Vec<u8>,
    public_key: Vec<u8>,
    derived: DerivedKeys,
}

pub struct CryptoMetaRow {
    pub kem_algorithm: String,
    pub kem_ciphertext: Vec<u8>,
    pub public_key: Vec<u8>,
}

impl CryptoContext {
    /// Initialize new crypto for a database (generates ML-KEM keypair + encapsulation).
    pub fn initialize() -> Result<(Self, CryptoMetaRow)> {
        let (dk, ek) = MlKem768::generate_keypair();
        let (ct, shared) = ek.encapsulate();
        let derived = DerivedKeys::from_shared(shared.as_ref());
        store_secret_key(&dk)?;
        let meta = CryptoMetaRow {
            kem_algorithm: "ml-kem-768".into(),
            kem_ciphertext: ct.as_slice().to_vec(),
            public_key: ek.to_bytes().as_slice().to_vec(),
        };
        Ok((
            Self {
                _decapsulation_key: dk,
                kem_ciphertext: meta.kem_ciphertext.clone(),
                public_key: meta.public_key.clone(),
                derived,
            },
            meta,
        ))
    }

    /// Unlock from persisted metadata + keychain (or test env).
    pub fn unlock(meta: &CryptoMetaRow) -> Result<Self> {
        if meta.kem_algorithm != "ml-kem-768" {
            return Err(ConversationsError::Crypto(format!(
                "unsupported KEM algorithm: {}",
                meta.kem_algorithm
            )));
        }
        let dk = load_secret_key()?;
        let shared = dk
            .decapsulate_slice(&meta.kem_ciphertext)
            .map_err(|e| ConversationsError::Crypto(format!("ML-KEM decapsulation failed: {e}")))?;
        let derived = DerivedKeys::from_shared(shared.as_ref());
        Ok(Self {
            _decapsulation_key: dk,
            kem_ciphertext: meta.kem_ciphertext.clone(),
            public_key: meta.public_key.clone(),
            derived,
        })
    }

    pub fn meta(&self) -> CryptoMetaRow {
        CryptoMetaRow {
            kem_algorithm: "ml-kem-768".into(),
            kem_ciphertext: self.kem_ciphertext.clone(),
            public_key: self.public_key.clone(),
        }
    }

    pub fn encrypt_content(&self, message_id: Uuid, plaintext: &str) -> Result<String> {
        let cipher = XChaCha20Poly1305::new_from_slice(&self.derived.content_key)
            .map_err(|e| ConversationsError::Crypto(e.to_string()))?;
        let mut nonce_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = XNonce::from_slice(&nonce_bytes);
        let aad = message_id.to_string();
        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext.as_bytes(),
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|e| ConversationsError::Crypto(format!("encrypt failed: {e}")))?;

        let mut envelope = Vec::with_capacity(4 + 1 + 24 + ciphertext.len());
        envelope.extend_from_slice(ENVELOPE_PREFIX);
        envelope.push(ENVELOPE_VERSION_V2);
        envelope.extend_from_slice(&nonce_bytes);
        envelope.extend_from_slice(&ciphertext);
        Ok(format!("{STORED_PREFIX_V2}{}", B64.encode(&envelope)))
    }

    /// Decrypt `enc:v2:` (AAD = message id) or legacy `enc:v1:` (no AAD).
    pub fn decrypt_content(&self, message_id: Uuid, stored: &str) -> Result<String> {
        if let Some(payload) = stored.strip_prefix(STORED_PREFIX_V2) {
            return self.decrypt_envelope(message_id, payload, ENVELOPE_VERSION_V2);
        }
        if let Some(payload) = stored.strip_prefix(STORED_PREFIX_V1) {
            return self.decrypt_envelope(message_id, payload, ENVELOPE_VERSION_V1);
        }
        Err(ConversationsError::Crypto(
            "missing encryption prefix".into(),
        ))
    }

    fn decrypt_envelope(
        &self,
        message_id: Uuid,
        payload_b64: &str,
        envelope_version: u8,
    ) -> Result<String> {
        let envelope = B64
            .decode(payload_b64)
            .map_err(|e| ConversationsError::Crypto(format!("invalid base64: {e}")))?;
        if envelope.len() < 4 + 1 + 24 + 16 {
            return Err(ConversationsError::Crypto("envelope too short".into()));
        }
        if &envelope[..4] != ENVELOPE_PREFIX {
            return Err(ConversationsError::Crypto("invalid envelope magic".into()));
        }
        if envelope[4] != envelope_version {
            return Err(ConversationsError::Crypto(format!(
                "unsupported envelope version: {}",
                envelope[4]
            )));
        }
        let nonce = XNonce::from_slice(&envelope[5..29]);
        let ciphertext = &envelope[29..];

        let cipher = XChaCha20Poly1305::new_from_slice(&self.derived.content_key)
            .map_err(|e| ConversationsError::Crypto(e.to_string()))?;
        let plaintext = if envelope_version == ENVELOPE_VERSION_V2 {
            let aad = message_id.to_string();
            cipher
                .decrypt(
                    nonce,
                    Payload {
                        msg: ciphertext,
                        aad: aad.as_bytes(),
                    },
                )
                .map_err(|_| {
                    ConversationsError::Crypto(
                        "decryption failed (wrong key, tampered data, or message id mismatch)"
                            .into(),
                    )
                })?
        } else {
            cipher.decrypt(nonce, ciphertext).map_err(|_| {
                ConversationsError::Crypto("decryption failed (wrong key or tampered data)".into())
            })?
        };
        String::from_utf8(plaintext)
            .map_err(|e| ConversationsError::Crypto(format!("invalid UTF-8 after decrypt: {e}")))
    }

    pub fn is_encrypted_stored(stored: &str) -> bool {
        stored.starts_with(STORED_PREFIX_V1) || stored.starts_with(STORED_PREFIX_V2)
    }

    pub fn is_v1_stored(stored: &str) -> bool {
        stored.starts_with(STORED_PREFIX_V1)
    }
}

fn parse_seed(bytes: &[u8]) -> Result<Seed> {
    Seed::try_from(bytes).map_err(|_| {
        ConversationsError::Crypto(format!("ML-KEM seed must be 64 bytes, got {}", bytes.len()))
    })
}

fn store_secret_key(dk: &DecapsulationKey<MlKem768>) -> Result<()> {
    let seed = dk.to_bytes();
    if cfg!(test) || std::env::var("DESKTOPMAX_TEST_ENCRYPTION").ok().as_deref() == Some("1") {
        store_test_seed(seed.as_slice());
        return Ok(());
    }
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
        .map_err(|e| ConversationsError::Crypto(format!("keychain entry: {e}")))?;
    entry
        .set_secret(seed.as_slice())
        .map_err(|e| ConversationsError::Crypto(format!(
            "failed to store ML-KEM secret in OS keychain (service={KEYCHAIN_SERVICE}, user={KEYCHAIN_USER}): {e}"
        )))?;
    Ok(())
}

fn load_secret_key() -> Result<DecapsulationKey<MlKem768>> {
    if cfg!(test) || std::env::var("DESKTOPMAX_TEST_ENCRYPTION").ok().as_deref() == Some("1") {
        let bytes = load_test_seed()?;
        let seed = parse_seed(&bytes)?;
        return Ok(DecapsulationKey::from_seed(seed));
    }
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
        .map_err(|e| ConversationsError::Crypto(format!("keychain entry: {e}")))?;
    let secret = entry.get_secret().map_err(|e| {
        ConversationsError::Crypto(format!(
            "ML-KEM secret not found in OS keychain — enable encryption on this machine first: {e}"
        ))
    })?;
    let seed = parse_seed(&secret)?;
    Ok(DecapsulationKey::from_seed(seed))
}

fn store_test_seed(seed: &[u8]) {
    #[cfg(test)]
    {
        TEST_MLKEM_SEED.with(|cell| {
            *cell.borrow_mut() = Some(seed.to_vec());
        });
    }
    #[cfg(not(test))]
    {
        std::env::set_var("DESKTOPMAX_TEST_MLKEM_SEED", hex::encode(seed));
    }
}

fn load_test_seed() -> Result<Vec<u8>> {
    #[cfg(test)]
    {
        TEST_MLKEM_SEED.with(|cell| {
            cell.borrow().clone().ok_or_else(|| {
                ConversationsError::Crypto(
                    "test ML-KEM seed not set — call CryptoContext::initialize first".into(),
                )
            })
        })
    }
    #[cfg(not(test))]
    {
        let hex_seed = std::env::var("DESKTOPMAX_TEST_MLKEM_SEED").map_err(|_| {
            ConversationsError::Crypto(
                "DESKTOPMAX_TEST_MLKEM_SEED not set (required with DESKTOPMAX_TEST_ENCRYPTION=1)"
                    .into(),
            )
        })?;
        hex::decode(hex_seed.trim())
            .map_err(|e| ConversationsError::Crypto(format!("invalid test seed hex: {e}")))
    }
}

#[cfg(test)]
thread_local! {
    static TEST_MLKEM_SEED: std::cell::RefCell<Option<Vec<u8>>> = const {
        std::cell::RefCell::new(None)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_context() -> CryptoContext {
        let (ctx, _meta) = CryptoContext::initialize().unwrap();
        ctx
    }

    #[test]
    fn encrypt_decrypt_round_trip() {
        let ctx = test_context();
        let message_id = Uuid::new_v4();
        let plain = r#"[{"Text":{"text":"Hello encrypted world"}}]"#;
        let enc = ctx.encrypt_content(message_id, plain).unwrap();
        assert!(enc.starts_with(STORED_PREFIX_V2));
        assert!(!enc.contains("Hello"));
        let dec = ctx.decrypt_content(message_id, &enc).unwrap();
        assert_eq!(dec, plain);
    }

    #[test]
    fn v2_rejects_wrong_message_id_aad() {
        let ctx = test_context();
        let message_id = Uuid::new_v4();
        let enc = ctx.encrypt_content(message_id, "bound to id").unwrap();
        assert!(ctx.decrypt_content(Uuid::new_v4(), &enc).is_err());
    }

    #[test]
    fn unlock_from_meta() {
        let (ctx, meta) = CryptoContext::initialize().unwrap();
        let message_id = Uuid::new_v4();
        let plain = "secret message content";
        let enc = ctx.encrypt_content(message_id, plain).unwrap();
        let ctx2 = CryptoContext::unlock(&meta).unwrap();
        assert_eq!(ctx2.decrypt_content(message_id, &enc).unwrap(), plain);
    }

    #[test]
    fn tampered_ciphertext_rejected() {
        let ctx = test_context();
        let message_id = Uuid::new_v4();
        let mut enc = ctx.encrypt_content(message_id, "data").unwrap();
        enc.push('x');
        assert!(ctx.decrypt_content(message_id, &enc).is_err());
    }
}
