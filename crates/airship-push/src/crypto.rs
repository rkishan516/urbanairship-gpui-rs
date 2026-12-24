//! Web Push message encryption, receiving side: RFC 8291 (`aes128gcm`) and the
//! draft-ietf-webpush-encryption-04 form (`aesgcm`) that some senders still use.

use std::fmt;

use aes_gcm::{
    Aes128Gcm, KeyInit, Nonce,
    aead::{Aead, generic_array::GenericArray},
};
use hkdf::Hkdf;
use p256::{
    PublicKey, SecretKey,
    ecdh::diffie_hellman,
    elliptic_curve::{rand_core::OsRng, sec1::ToEncodedPoint},
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::base64url;

const TAG_LEN: usize = 16;
const SALT_LEN: usize = 16;
/// salt, record size, key id length
const AES128GCM_FIXED_HEADER: usize = SALT_LEN + 4 + 1;
const AESGCM_DEFAULT_RECORD_SIZE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DecryptError {
    #[error("the content encoding is not supported")]
    UnsupportedEncoding,
    #[error("the encryption parameters are missing or malformed")]
    InvalidParameters,
    #[error("the sender key is not a P-256 point")]
    InvalidSenderKey,
    #[error("the message ends early")]
    Truncated,
    #[error("the padding is malformed")]
    InvalidPadding,
    #[error("the message does not authenticate")]
    Unauthentic,
}

/// An encrypted push body with the parameters its content encoding needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncryptedMessage {
    /// RFC 8188. The parameters are at the start of the body.
    Aes128Gcm { body: Vec<u8> },
    /// The older draft. The parameters travel in headers.
    AesGcm {
        body: Vec<u8>,
        salt: Vec<u8>,
        sender_public_key: Vec<u8>,
        record_size: usize,
    },
}

impl EncryptedMessage {
    /// `encryption` and `crypto_key` are the headers of the same name. Only `aesgcm` reads them.
    pub fn from_headers(
        encoding: &str,
        encryption: Option<&str>,
        crypto_key: Option<&str>,
        body: Vec<u8>,
    ) -> Result<Self, DecryptError> {
        match encoding.trim().to_ascii_lowercase().as_str() {
            "aes128gcm" => Ok(Self::Aes128Gcm { body }),
            "aesgcm" => {
                let parameter = |header: Option<&str>, name| {
                    header
                        .and_then(|header| header_parameter(header, name))
                        .and_then(|value| base64url::decode(&value))
                        .ok_or(DecryptError::InvalidParameters)
                };
                let record_size = match encryption.and_then(|h| header_parameter(h, "rs")) {
                    Some(size) => size.parse().map_err(|_| DecryptError::InvalidParameters)?,
                    None => AESGCM_DEFAULT_RECORD_SIZE,
                };
                Ok(Self::AesGcm {
                    body,
                    salt: parameter(encryption, "salt")?,
                    sender_public_key: parameter(crypto_key, "dh")?,
                    record_size,
                })
            }
            _ => Err(DecryptError::UnsupportedEncoding),
        }
    }
}

/// Finds `name=value` in a header such as `a=1; b="2", c=3`.
fn header_parameter(header: &str, name: &str) -> Option<String> {
    header.split([',', ';']).find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// The receiver's half of a push subscription.
///
/// It serializes to base64url text with the private key in the clear. Whoever reads that text can
/// read every message sent to the subscription.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "EncodedKeys", into = "EncodedKeys")]
pub struct SubscriptionKeys {
    private: SecretKey,
    auth: [u8; 16],
}

#[derive(Serialize, Deserialize)]
struct EncodedKeys {
    private_key: String,
    auth: String,
}

impl TryFrom<EncodedKeys> for SubscriptionKeys {
    type Error = &'static str;

    fn try_from(keys: EncodedKeys) -> Result<Self, Self::Error> {
        Self::from_base64url(&keys.private_key, &keys.auth)
            .ok_or("expected a P-256 private key and a 16 byte auth secret")
    }
}

impl From<SubscriptionKeys> for EncodedKeys {
    fn from(keys: SubscriptionKeys) -> Self {
        Self {
            private_key: base64url::encode(keys.private.to_bytes()),
            auth: keys.auth(),
        }
    }
}

impl fmt::Debug for SubscriptionKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubscriptionKeys")
            .field("p256dh", &self.p256dh())
            .finish_non_exhaustive()
    }
}

impl SubscriptionKeys {
    pub fn generate() -> Self {
        Self {
            private: SecretKey::random(&mut OsRng),
            auth: rand::rng().random(),
        }
    }

    /// `None` unless both parts decode to a valid key and a 16 byte secret.
    pub fn from_base64url(private_key: &str, auth: &str) -> Option<Self> {
        Some(Self {
            private: SecretKey::from_slice(&base64url::decode(private_key)?).ok()?,
            auth: base64url::decode(auth)?.try_into().ok()?,
        })
    }

    /// The uncompressed public key, base64url without padding.
    pub fn p256dh(&self) -> String {
        base64url::encode(self.public_key())
    }

    /// The auth secret, base64url without padding.
    pub fn auth(&self) -> String {
        base64url::encode(self.auth)
    }

    pub fn decrypt(&self, message: &EncryptedMessage) -> Result<Vec<u8>, DecryptError> {
        match message {
            EncryptedMessage::Aes128Gcm { body } => self.decrypt_aes128gcm(body),
            EncryptedMessage::AesGcm {
                body,
                salt,
                sender_public_key,
                record_size,
            } => self.decrypt_aesgcm(body, salt, sender_public_key, *record_size),
        }
    }

    fn public_key(&self) -> Box<[u8]> {
        self.private.public_key().to_encoded_point(false).to_bytes()
    }

    fn shared_secret(&self, sender_public_key: &[u8]) -> Result<[u8; 32], DecryptError> {
        let sender = PublicKey::from_sec1_bytes(sender_public_key)
            .map_err(|_| DecryptError::InvalidSenderKey)?;
        let secret = diffie_hellman(self.private.to_nonzero_scalar(), sender.as_affine());
        Ok((*secret.raw_secret_bytes()).into())
    }

    fn decrypt_aes128gcm(&self, body: &[u8]) -> Result<Vec<u8>, DecryptError> {
        let (header, rest) = body
            .split_at_checked(AES128GCM_FIXED_HEADER)
            .ok_or(DecryptError::Truncated)?;
        let (salt, sizes) = header.split_at(SALT_LEN);
        let record_size = u32::from_be_bytes([sizes[0], sizes[1], sizes[2], sizes[3]]) as usize;
        let (sender, ciphertext) = rest
            .split_at_checked(usize::from(sizes[4]))
            .ok_or(DecryptError::Truncated)?;
        // A record holds at least the padding delimiter and one more octet besides its tag.
        if record_size < TAG_LEN + 2 {
            return Err(DecryptError::InvalidParameters);
        }

        let mut info = b"WebPush: info\0".to_vec();
        info.extend_from_slice(&self.public_key());
        info.extend_from_slice(sender);
        let input_key: [u8; 32] = derive(&self.auth, &self.shared_secret(sender)?, &info);
        let cipher = RecordCipher {
            cipher: Aes128Gcm::new(&GenericArray::from(derive::<16>(
                salt,
                &input_key,
                b"Content-Encoding: aes128gcm\0",
            ))),
            nonce: derive(salt, &input_key, b"Content-Encoding: nonce\0"),
        };

        if ciphertext.is_empty() {
            return Err(DecryptError::Truncated);
        }
        let mut plaintext = Vec::with_capacity(ciphertext.len());
        let mut records = ciphertext.chunks(record_size).enumerate().peekable();
        while let Some((sequence, record)) = records.next() {
            let padded = cipher.open(sequence, record)?;
            let end = padded
                .iter()
                .rposition(|byte| *byte != 0)
                .ok_or(DecryptError::InvalidPadding)?;
            match (padded[end], records.peek().is_none()) {
                (2, true) | (1, false) => plaintext.extend_from_slice(&padded[..end]),
                // Only the final record is marked 2, so a missing mark means records were cut off.
                (1, true) => return Err(DecryptError::Truncated),
                _ => return Err(DecryptError::InvalidPadding),
            }
        }
        Ok(plaintext)
    }

    fn decrypt_aesgcm(
        &self,
        body: &[u8],
        salt: &[u8],
        sender: &[u8],
        record_size: usize,
    ) -> Result<Vec<u8>, DecryptError> {
        const PAD_LEN: usize = 2;
        let sealed_size = record_size
            .checked_add(TAG_LEN)
            .filter(|_| record_size > PAD_LEN && salt.len() == SALT_LEN)
            .ok_or(DecryptError::InvalidParameters)?;

        let input_key: [u8; 32] = derive(
            &self.auth,
            &self.shared_secret(sender)?,
            b"Content-Encoding: auth\0",
        );
        let receiver = self.public_key();
        let info = |encoding: &str| {
            let mut info = format!("Content-Encoding: {encoding}\0P-256\0").into_bytes();
            for key in [receiver.as_ref(), sender] {
                info.extend_from_slice(&(key.len() as u16).to_be_bytes());
                info.extend_from_slice(key);
            }
            info
        };
        let cipher = RecordCipher {
            cipher: Aes128Gcm::new(&GenericArray::from(derive::<16>(
                salt,
                &input_key,
                &info("aesgcm"),
            ))),
            nonce: derive(salt, &input_key, &info("nonce")),
        };

        // The end is marked by a short record. A body that stops on a full one was cut off.
        if body.len().is_multiple_of(sealed_size) {
            return Err(DecryptError::Truncated);
        }
        let mut plaintext = Vec::with_capacity(body.len());
        for (sequence, record) in body.chunks(sealed_size).enumerate() {
            let padded = cipher.open(sequence, record)?;
            let (pad_len, rest) = padded
                .split_first_chunk::<PAD_LEN>()
                .ok_or(DecryptError::InvalidPadding)?;
            let (padding, data) = rest
                .split_at_checked(usize::from(u16::from_be_bytes(*pad_len)))
                .ok_or(DecryptError::InvalidPadding)?;
            if padding.iter().any(|byte| *byte != 0) {
                return Err(DecryptError::InvalidPadding);
            }
            plaintext.extend_from_slice(data);
        }
        Ok(plaintext)
    }
}

struct RecordCipher {
    cipher: Aes128Gcm,
    nonce: [u8; 12],
}

impl RecordCipher {
    fn open(&self, sequence: usize, record: &[u8]) -> Result<Vec<u8>, DecryptError> {
        if record.len() <= TAG_LEN {
            return Err(DecryptError::Truncated);
        }
        let mut nonce = self.nonce;
        for (byte, counter) in nonce[4..].iter_mut().zip((sequence as u64).to_be_bytes()) {
            *byte ^= counter;
        }
        self.cipher
            .decrypt(Nonce::from_slice(&nonce), record)
            .map_err(|_| DecryptError::Unauthentic)
    }
}

fn derive<const N: usize>(salt: &[u8], input_key: &[u8], info: &[u8]) -> [u8; N] {
    let mut output = [0; N];
    Hkdf::<Sha256>::new(Some(salt), input_key)
        .expand(info, &mut output)
        .expect("every derived length is far below the HKDF limit");
    output
}
