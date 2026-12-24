//! The application server's half of Web Push encryption.

use aes_gcm::{Aes128Gcm, KeyInit, Nonce, aead::Aead};
use airship_push::crypto::{EncryptedMessage, SubscriptionKeys};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use hkdf::Hkdf;
use p256::{PublicKey, SecretKey, ecdh::diffie_hellman, elliptic_curve::sec1::ToEncodedPoint};
use sha2::Sha256;

pub fn b64(text: &str) -> Vec<u8> {
    BASE64_URL_SAFE_NO_PAD.decode(text).unwrap()
}

pub fn to_b64(bytes: impl AsRef<[u8]>) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

pub struct Sender {
    private: SecretKey,
    receiver: Vec<u8>,
    auth: Vec<u8>,
}

const SALT: [u8; 16] = *b"0123456789abcdef";

impl Sender {
    pub fn to(keys: &SubscriptionKeys) -> Self {
        Self::to_encoded(&keys.p256dh(), &keys.auth())
    }

    pub fn to_encoded(p256dh: &str, auth: &str) -> Self {
        Self {
            private: SecretKey::from_slice(&[9; 32]).unwrap(),
            receiver: b64(p256dh),
            auth: b64(auth),
        }
    }

    pub fn aes128gcm(&self, text: &[u8], record_size: usize, padding: usize) -> Vec<u8> {
        let room = record_size - 17;
        let pad = padding.min(room - 1);
        let mut records: Vec<Vec<u8>> = text.chunks(room - pad).map(<[u8]>::to_vec).collect();
        if records.is_empty() {
            records.push(Vec::new());
        }
        let last = records.len() - 1;
        for (index, record) in records.iter_mut().enumerate() {
            record.push(if index == last { 2 } else { 1 });
            record.resize(record.len() + pad, 0);
        }
        let records: Vec<&[u8]> = records.iter().map(Vec::as_slice).collect();
        self.aes128gcm_records(&records, record_size)
    }

    /// Seals plaintext records exactly as given.
    pub fn aes128gcm_records(&self, records: &[&[u8]], record_size: usize) -> Vec<u8> {
        let public = self.public();
        let info = [b"WebPush: info\0", self.receiver.as_slice(), &public].concat();
        let key = hkdf(&self.auth, &self.shared(), &info, 32);
        let mut body = SALT.to_vec();
        body.extend((record_size as u32).to_be_bytes());
        body.push(public.len() as u8);
        body.extend(&public);
        body.extend(seal(
            &hkdf(&SALT, &key, b"Content-Encoding: aes128gcm\0", 16),
            &hkdf(&SALT, &key, b"Content-Encoding: nonce\0", 12),
            records,
        ));
        body
    }

    pub fn aesgcm(&self, text: &[u8], record_size: usize, padding: usize) -> EncryptedMessage {
        let room = record_size - 2 - padding;
        let mut records: Vec<Vec<u8>> = text
            .chunks(room)
            .map(|data| {
                let mut record = (padding as u16).to_be_bytes().to_vec();
                record.resize(2 + padding, 0);
                record.extend(data);
                record
            })
            .collect();
        if records.last().is_none_or(|last| last.len() == record_size) {
            records.push(vec![0, 0]);
        }
        let records: Vec<&[u8]> = records.iter().map(Vec::as_slice).collect();
        self.aesgcm_records(&records, record_size)
    }

    pub fn aesgcm_records(&self, records: &[&[u8]], record_size: usize) -> EncryptedMessage {
        let public = self.public();
        let key = hkdf(&self.auth, &self.shared(), b"Content-Encoding: auth\0", 32);
        let info = |encoding: &[u8]| {
            [
                b"Content-Encoding: ",
                encoding,
                b"\0P-256\0\0\x41",
                &self.receiver,
                b"\0\x41",
                &public,
            ]
            .concat()
        };
        EncryptedMessage::AesGcm {
            body: seal(
                &hkdf(&SALT, &key, &info(b"aesgcm"), 16),
                &hkdf(&SALT, &key, &info(b"nonce"), 12),
                records,
            ),
            salt: SALT.to_vec(),
            sender_public_key: public,
            record_size,
        }
    }

    fn public(&self) -> Vec<u8> {
        let point = self.private.public_key().to_encoded_point(false);
        point.as_bytes().to_vec()
    }

    fn shared(&self) -> Vec<u8> {
        let receiver = PublicKey::from_sec1_bytes(&self.receiver).unwrap();
        diffie_hellman(self.private.to_nonzero_scalar(), receiver.as_affine())
            .raw_secret_bytes()
            .to_vec()
    }
}

fn seal(key: &[u8], nonce: &[u8], records: &[&[u8]]) -> Vec<u8> {
    let cipher = Aes128Gcm::new_from_slice(key).unwrap();
    let mut sealed = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let mut nonce = nonce.to_vec();
        nonce[11] ^= index as u8;
        nonce[10] ^= (index >> 8) as u8;
        sealed.extend(cipher.encrypt(Nonce::from_slice(&nonce), *record).unwrap());
    }
    sealed
}

fn hkdf(salt: &[u8], key: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    let mut output = vec![0; length];
    Hkdf::<Sha256>::new(Some(salt), key)
        .expand(info, &mut output)
        .unwrap();
    output
}
