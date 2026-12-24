//! The application-server side of Web Push: message encryption (RFC 8291) and VAPID (RFC 8292).

use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use p256::ecdsa::signature::{Signer, Verifier};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey, ecdh};
use serde_json::{Value, json};
use sha2::Sha256;

/// Push services refuse larger bodies.
pub const MAX_BODY_BYTES: usize = 4096;
const RECORD_SIZE: u32 = 4096;
const END_OF_LAST_RECORD: u8 = 2;

/// A client's push subscription.
#[derive(Clone, Debug)]
pub struct Subscription {
    pub endpoint: url::Url,
    pub p256dh: Vec<u8>,
    pub auth: Vec<u8>,
}

impl Subscription {
    /// Reads it out of a channel registration. `None` when the channel cannot receive pushes.
    pub fn from_registration(registration: &Value) -> Option<Self> {
        let keys = &registration["web"]["subscription"];
        Some(Self {
            endpoint: registration["push_address"].as_str()?.parse().ok()?,
            p256dh: decode_key(keys["p256dh"].as_str()?)?,
            auth: decode_key(keys["auth"].as_str()?)?,
        })
    }

    /// The `aes128gcm` body that carries `message`.
    pub fn encrypt(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        encrypt(
            message,
            &self.p256dh,
            &self.auth,
            &random_key(),
            &rand::random(),
        )
    }
}

pub fn encode_key(key: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(key)
}

pub fn decode_key(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

fn random_key() -> SecretKey {
    loop {
        // A handful of 256-bit values lie outside the curve order.
        if let Ok(key) = SecretKey::from_slice(&rand::random::<[u8; 32]>()) {
            return key;
        }
    }
}

fn encrypt(
    message: &[u8],
    client_public: &[u8],
    auth: &[u8],
    server_key: &SecretKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>, String> {
    let client_key = PublicKey::from_sec1_bytes(client_public)
        .map_err(|_| "p256dh is not a point on the P-256 curve".to_string())?;
    let shared = ecdh::diffie_hellman(server_key.to_nonzero_scalar(), client_key.as_affine());
    let server_public = server_key.public_key().to_encoded_point(false);

    let key_info = [b"WebPush: info\0", client_public, server_public.as_bytes()].concat();
    let input_key: [u8; 32] = derive(auth, shared.raw_secret_bytes(), &key_info)?;
    let content_key: [u8; 16] = derive(salt, &input_key, b"Content-Encoding: aes128gcm\0")?;
    let nonce: [u8; 12] = derive(salt, &input_key, b"Content-Encoding: nonce\0")?;

    let record = [message, &[END_OF_LAST_RECORD]].concat();
    let sealed = Aes128Gcm::new(&content_key.into())
        .encrypt(Nonce::from_slice(&nonce), record.as_slice())
        .map_err(|_| "encryption failed".to_string())?;

    let mut body = salt.to_vec();
    body.extend(RECORD_SIZE.to_be_bytes());
    body.push(server_public.len() as u8);
    body.extend(server_public.as_bytes());
    body.extend(sealed);
    Ok(body)
}

fn derive<const N: usize>(salt: &[u8], input: &[u8], info: &[u8]) -> Result<[u8; N], String> {
    let mut output = [0; N];
    Hkdf::<Sha256>::new(Some(salt), input)
        .expand(info, &mut output)
        .map_err(|error| error.to_string())?;
    Ok(output)
}

/// The key pair that identifies this server to push services.
pub struct Vapid(SigningKey);

impl Vapid {
    /// Always the same pair, so a demo configured once keeps working. It protects nothing.
    pub fn fixed() -> Self {
        let mut seed = 0_u8;
        loop {
            seed += 1;
            if let Ok(key) = SigningKey::from_slice(&[seed; 32]) {
                return Self(key);
            }
        }
    }

    pub fn public_key(&self) -> String {
        encode_key(self.0.verifying_key().to_encoded_point(false).as_bytes())
    }

    /// The `Authorization` value for a message to `endpoint`.
    pub fn authorization(&self, endpoint: &url::Url, now: i64) -> String {
        let encode = |value: Value| encode_key(value.to_string().as_bytes());
        let header = encode(json!({ "typ": "JWT", "alg": "ES256" }));
        let claims = encode(json!({
            "aud": endpoint.origin().ascii_serialization(),
            "exp": now + 12 * 60 * 60,
            "sub": "mailto:mock@example.com",
        }));
        let signed = format!("{header}.{claims}");
        let signature: Signature = self.0.sign(signed.as_bytes());
        let signature = encode_key(&signature.to_bytes());
        format!("vapid t={signed}.{signature}, k={}", self.public_key())
    }
}

/// Checks a push request's `Authorization` the way a push service does. Returns the public key.
pub fn verify_vapid(authorization: &str, audience: &str, now: i64) -> Result<String, String> {
    let parameters = authorization
        .strip_prefix("vapid ")
        .ok_or("expected the vapid scheme")?;
    let parameter = |name: &str| {
        parameters.split(',').find_map(|part| {
            let (key, value) = part.trim().split_once('=')?;
            (key == name).then_some(value)
        })
    };
    let token = parameter("t").ok_or("missing t parameter")?;
    let key = parameter("k").ok_or("missing k parameter")?;

    let (signed, signature) = token.rsplit_once('.').ok_or("t is not a JWT")?;
    let verifying = decode_key(key).and_then(|key| VerifyingKey::from_sec1_bytes(&key).ok());
    let signature = decode_key(signature).and_then(|bytes| Signature::from_slice(&bytes).ok());
    let (Some(verifying), Some(signature)) = (verifying, signature) else {
        return Err("the key or the signature is malformed".into());
    };
    verifying
        .verify(signed.as_bytes(), &signature)
        .map_err(|_| "the signature does not match")?;

    let claims: Value = signed
        .split_once('.')
        .and_then(|(_, claims)| serde_json::from_slice(&decode_key(claims)?).ok())
        .ok_or("the claims are not JSON")?;
    if claims["aud"] != audience {
        return Err(format!("aud must be \"{audience}\", got {}", claims["aud"]));
    }
    match claims["exp"].as_i64() {
        Some(expiry) if expiry <= now => Err("the token has expired".into()),
        Some(expiry) if expiry > now + 24 * 60 * 60 => Err("exp is over 24 hours away".into()),
        Some(_) => Ok(key.into()),
        None => Err("missing exp claim".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8291, appendix A.
    #[test]
    fn encryption_matches_the_published_vector() {
        let key = |text: &str| decode_key(text).unwrap();
        let server = SecretKey::from_slice(&key("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"));
        let body = encrypt(
            b"When I grow up, I want to be a watermelon",
            &key(
                "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            ),
            &key("BTBZMqHH6r4Tts7J_aSIgg"),
            &server.unwrap(),
            key("DGv6ra1nlYgDCS1FRnbzlw").as_slice().try_into().unwrap(),
        );
        assert_eq!(
            encode_key(&body.unwrap()),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn a_vapid_token_is_good_only_for_its_audience_and_lifetime() {
        let vapid = Vapid::fixed();
        let endpoint = "http://127.0.0.1:9000/push/abc".parse().unwrap();
        let header = vapid.authorization(&endpoint, 1_000);
        assert_eq!(
            verify_vapid(&header, "http://127.0.0.1:9000", 1_001),
            Ok(vapid.public_key())
        );
        assert!(verify_vapid(&header, "https://elsewhere.example", 1_001).is_err());
        assert!(verify_vapid(&header, "http://127.0.0.1:9000", 100_000).is_err());
        let forged = header.replacen("t=ey", "t=eY", 1);
        assert!(verify_vapid(&forged, "http://127.0.0.1:9000", 1_001).is_err());
    }
}
