#![allow(clippy::unwrap_used)]

mod support;

use airship_push::crypto::{DecryptError, EncryptedMessage, SubscriptionKeys};
use support::encrypt::{Sender, b64};

fn aes128gcm(body: Vec<u8>) -> EncryptedMessage {
    EncryptedMessage::from_headers("aes128gcm", None, None, body).unwrap()
}

/// RFC 8291, appendix A.
fn rfc_keys() -> SubscriptionKeys {
    SubscriptionKeys::from_base64url(
        "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94",
        "BTBZMqHH6r4Tts7J_aSIgg",
    )
    .unwrap()
}

const RFC_BODY: &str = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";

#[test]
fn decrypts_the_rfc_8291_example() {
    let keys = rfc_keys();
    assert_eq!(
        keys.p256dh(),
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"
    );
    assert_eq!(
        keys.decrypt(&aes128gcm(b64(RFC_BODY))).unwrap(),
        b"When I grow up, I want to be a watermelon"
    );
}

/// draft-ietf-webpush-encryption-04, section 5.
#[test]
fn decrypts_the_aesgcm_draft_example() {
    let keys = SubscriptionKeys::from_base64url(
        "9FWl15_QUQAWDaD3k3l50ZBZQJ4au27F1V4F0uLSD_M",
        "R29vIGdvbyBnJyBqb29iIQ",
    )
    .unwrap();
    let message = EncryptedMessage::from_headers(
        "aesgcm",
        Some(r#"keyid="dhkey"; salt="lngarbyKfMoi9Z75xYXmkg""#),
        Some(
            r#"keyid="dhkey"; dh="BNoRDbb84JGm8g5Z5CFxurSqsXWJ11ItfXEWYVLE85Y7CYkDjXsIEc4aqxYaQ1G8BqkXCJ6DPpDrWtdWj_mugHU", p256ecdsa=AAAA"#,
        ),
        b64("6nqAQUME8hNqw5J3kl8cpVVJylXKYqZOeseZG8UueKpA"),
    )
    .unwrap();
    assert_eq!(keys.decrypt(&message).unwrap(), b"I am the walrus");
}

#[test]
fn round_trips_every_record_layout_in_both_encodings() {
    let keys = SubscriptionKeys::generate();
    let sender = Sender::to(&keys);
    let text: Vec<u8> = (0..200u8).collect();
    for record_size in [18, 19, 40, 217, 218, 4096] {
        for padding in [0, 1, 16] {
            let body = sender.aes128gcm(&text, record_size, padding);
            assert_eq!(
                keys.decrypt(&aes128gcm(body)).unwrap(),
                text,
                "aes128gcm rs={record_size} pad={padding}"
            );
        }
    }
    for record_size in [3, 40, 200, 202, 4096] {
        let message = sender.aesgcm(&text, record_size, 0);
        assert_eq!(
            keys.decrypt(&message).unwrap(),
            text,
            "aesgcm {record_size}"
        );
    }
    assert_eq!(keys.decrypt(&sender.aesgcm(&text, 64, 9)).unwrap(), text);
    assert_eq!(
        keys.decrypt(&aes128gcm(sender.aes128gcm(b"", 4096, 0))),
        Ok(Vec::new())
    );
}

#[test]
fn rejects_a_message_meant_for_another_subscription() {
    let body = Sender::to(&SubscriptionKeys::generate()).aes128gcm(b"hi", 4096, 0);
    assert_eq!(
        SubscriptionKeys::generate().decrypt(&aes128gcm(body)),
        Err(DecryptError::Unauthentic)
    );
}

#[test]
fn rejects_a_flipped_bit_anywhere_but_the_record_size() {
    let keys = rfc_keys();
    let body = b64(RFC_BODY);
    // The format leaves the record size unauthenticated, and one record fits in any larger size.
    let record_size = 16..20;
    for index in (0..body.len()).filter(|index| !record_size.contains(index)) {
        let mut damaged = body.clone();
        damaged[index] ^= 1;
        assert!(keys.decrypt(&aes128gcm(damaged)).is_err(), "byte {index}");
    }
}

#[test]
fn rejects_every_truncation() {
    let keys = SubscriptionKeys::generate();
    let sender = Sender::to(&keys);
    let body = sender.aes128gcm(&[7; 100], 40, 0);
    for length in 0..body.len() {
        assert!(
            keys.decrypt(&aes128gcm(body[..length].to_vec())).is_err(),
            "aes128gcm cut to {length}"
        );
    }
    let EncryptedMessage::AesGcm {
        body,
        salt,
        sender_public_key,
        record_size,
    } = sender.aesgcm(&[7; 100], 40, 0)
    else {
        unreachable!()
    };
    for length in 0..body.len() {
        let cut = EncryptedMessage::AesGcm {
            body: body[..length].to_vec(),
            salt: salt.clone(),
            sender_public_key: sender_public_key.clone(),
            record_size,
        };
        assert!(keys.decrypt(&cut).is_err(), "aesgcm cut to {length}");
    }
}

#[test]
fn a_message_cut_at_a_record_boundary_is_truncated() {
    let keys = SubscriptionKeys::generate();
    let body = Sender::to(&keys).aes128gcm(&[7; 100], 40, 0);
    let first_record_only = body[..86 + 40].to_vec();
    assert_eq!(
        keys.decrypt(&aes128gcm(first_record_only)),
        Err(DecryptError::Truncated)
    );
}

#[test]
fn rejects_malformed_padding() {
    let keys = SubscriptionKeys::generate();
    let sender = Sender::to(&keys);
    for record in [&b"\0\0\0"[..], b"hi\x03", b"hi"] {
        assert_eq!(
            keys.decrypt(&aes128gcm(sender.aes128gcm_records(&[record], 4096))),
            Err(DecryptError::InvalidPadding),
            "{record:?}"
        );
    }
    let early_end = sender.aes128gcm_records(&[b"0123456789\x02", b"rest\x02"], 27);
    assert_eq!(
        keys.decrypt(&aes128gcm(early_end)),
        Err(DecryptError::InvalidPadding)
    );
    for record in [&b"\0"[..], b"\0\x09hi", b"\0\x01\x01hi"] {
        assert_eq!(
            keys.decrypt(&sender.aesgcm_records(&[record], 4096)),
            Err(DecryptError::InvalidPadding),
            "{record:?}"
        );
    }
}

#[test]
fn rejects_bad_parameters() {
    let keys = SubscriptionKeys::generate();
    let sender = Sender::to(&keys);
    let mut tiny_records = sender.aes128gcm(b"hi", 4096, 0);
    tiny_records[16..20].copy_from_slice(&17u32.to_be_bytes());
    assert_eq!(
        keys.decrypt(&aes128gcm(tiny_records)),
        Err(DecryptError::InvalidParameters)
    );
    let mut off_curve = sender.aes128gcm(b"hi", 4096, 0);
    off_curve[30..86].fill(0xff);
    assert_eq!(
        keys.decrypt(&aes128gcm(off_curve)),
        Err(DecryptError::InvalidSenderKey)
    );

    let parse = |encoding, encryption, key| {
        EncryptedMessage::from_headers(encoding, encryption, key, Vec::new())
    };
    assert_eq!(
        parse("gzip", None, None),
        Err(DecryptError::UnsupportedEncoding)
    );
    for (encryption, key) in [
        (None, Some("dh=AAAA")),
        (Some("salt=AAAA"), None),
        (Some("salt=!!"), Some("dh=AAAA")),
        (Some("salt=AAAA;rs=many"), Some("dh=AAAA")),
    ] {
        assert_eq!(
            parse("aesgcm", encryption, key),
            Err(DecryptError::InvalidParameters)
        );
    }
}

#[test]
fn stored_keys_still_decrypt_and_debug_output_hides_them() {
    let keys = SubscriptionKeys::generate();
    let stored = serde_json::to_string(&keys).unwrap();
    let restored: SubscriptionKeys = serde_json::from_str(&stored).unwrap();
    let body = Sender::to(&keys).aes128gcm(b"hi", 4096, 0);
    assert_eq!(restored.decrypt(&aes128gcm(body)).unwrap(), b"hi");

    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    let debug = format!("{keys:?}");
    assert!(!debug.contains(stored["private_key"].as_str().unwrap()));
    assert!(!debug.contains(stored["auth"].as_str().unwrap()));
    assert!(
        serde_json::from_str::<SubscriptionKeys>(r#"{"private_key":"AA","auth":"AA"}"#).is_err()
    );
}
