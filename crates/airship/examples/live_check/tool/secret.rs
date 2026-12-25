//! Keeps credentials out of everything the tool writes.

use std::sync::Arc;

use parking_lot::Mutex;

pub const TOKEN: &str = "<token>";
pub const CONTACT_TOKEN: &str = "<contact-token>";

/// A shorter value could be part of ordinary text, and removing it would damage the output.
const SHORTEST_LEARNED: usize = 16;
/// An environment variable with one of these in its name holds a credential.
const CREDENTIALS: [&str; 3] = ["TOKEN", "SECRET", "PASSWORD"];

/// The credentials of a run, in every spelling they may be written in.
#[derive(Clone, Default)]
pub struct Secret(Arc<Mutex<Vec<Form>>>);

struct Form {
    text: Vec<u8>,
    stands_in: &'static str,
}

impl Secret {
    /// The app token is removed however short it is.
    pub fn learn_token(&self, token: &str) {
        self.add(token, TOKEN);
    }

    /// Learns the value of an environment variable if the name says that it is a credential.
    pub fn learn_variable(&self, name: &str, value: &str) {
        let name = name.to_ascii_uppercase();
        if CREDENTIALS.iter().any(|it| name.contains(it)) {
            self.learn(value, TOKEN);
        }
    }

    /// A contact token is a bearer credential like the SDK token, but the server issues it
    /// while the run is under way.
    pub fn learn_contact_token(&self, token: &str) {
        self.learn(token, CONTACT_TOKEN);
    }

    fn learn(&self, value: &str, stands_in: &'static str) {
        if value.len() >= SHORTEST_LEARNED {
            self.add(value, stands_in);
        }
    }

    fn add(&self, value: &str, stands_in: &'static str) {
        let mut forms = self.0.lock();
        for text in spellings(value) {
            let text = text.into_bytes();
            if !text.is_empty() && forms.iter().all(|form| form.text != text) {
                forms.push(Form { text, stands_in });
            }
        }
        // The longest first: one spelling may begin with another.
        forms.sort_by_key(|form| std::cmp::Reverse(form.text.len()));
    }

    pub fn clean(&self, text: &str) -> String {
        let cleaned = self.clean_bytes(text.as_bytes());
        // A spelling is whole characters, so taking one out leaves whole characters.
        String::from_utf8(cleaned)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
    }

    /// One pass from left to right. What was put in is not looked at again.
    pub fn clean_bytes(&self, bytes: &[u8]) -> Vec<u8> {
        let forms = self.0.lock();
        if forms.is_empty() {
            return bytes.to_vec();
        }
        let mut cleaned = Vec::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let rest = &bytes[at..];
            match forms.iter().find(|form| rest.starts_with(&form.text)) {
                Some(form) => {
                    cleaned.extend_from_slice(form.stands_in.as_bytes());
                    at += form.text.len();
                }
                None => {
                    cleaned.push(bytes[at]);
                    at += 1;
                }
            }
        }
        cleaned
    }
}

/// How `value` looks as it is, inside JSON text, in a URL and in a form body.
fn spellings(value: &str) -> Vec<String> {
    let in_json = serde_json::to_string(value)
        .map(|quoted| quoted[1..quoted.len() - 1].to_owned())
        .unwrap_or_default();
    let mut spellings = vec![value.to_owned(), in_json];
    for is_form in [false, true] {
        for is_upper in [false, true] {
            spellings.push(encoded(value, is_form, is_upper));
        }
    }
    spellings
}

/// Percent-encoded as in a URL, or as in a form body, where a space is a plus sign.
fn encoded(value: &str, is_form: bool, is_upper: bool) -> String {
    let kept: &[u8] = if is_form { b"*-._" } else { b"-._~" };
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || kept.contains(&byte) {
            encoded.push(char::from(byte));
        } else if is_form && byte == b' ' {
            encoded.push('+');
        } else if is_upper {
            encoded.push_str(&format!("%{byte:02X}"));
        } else {
            encoded.push_str(&format!("%{byte:02x}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of_token(token: &str) -> Secret {
        let secret = Secret::default();
        secret.learn_token(token);
        secret
    }

    #[test]
    fn a_token_is_removed_in_every_spelling() {
        let secret = of_token("a b/\"c\"+d");

        assert_eq!(secret.clean("x a b/\"c\"+d y"), "x <token> y");
        assert_eq!(secret.clean(r#"{"t":"a b/\"c\"+d"}"#), r#"{"t":"<token>"}"#);
        assert_eq!(secret.clean("?t=a%20b%2F%22c%22%2Bd&u=1"), "?t=<token>&u=1");
        assert_eq!(secret.clean("?t=a%20b%2f%22c%22%2bd&u=1"), "?t=<token>&u=1");
        assert_eq!(secret.clean("t=a+b%2F%22c%22%2Bd"), "t=<token>");
    }

    #[test]
    fn what_was_put_in_is_not_cleaned_again() {
        // A token that is part of its own stand-in must not loop or nest.
        let secret = of_token("token");

        assert_eq!(secret.clean("token token"), "<token> <token>");
    }

    #[test]
    fn bytes_that_are_no_text_are_cleaned_too() {
        let secret = of_token("s3cret-value");
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend_from_slice(b"s3cret-value");
        bytes.push(0xff);

        let cleaned = secret.clean_bytes(&bytes);

        assert_eq!(cleaned, [&[0xff, 0xfe][..], b"<token>", &[0xff]].concat());
    }

    #[test]
    fn a_contact_token_is_learned_unless_it_is_too_short_to_be_one() {
        let secret = of_token("app-token");
        secret.learn_contact_token("contact-token-0123456789");
        secret.learn_contact_token("ok");

        assert_eq!(
            secret.clean("ok: contact-token-0123456789 and app-token"),
            "ok: <contact-token> and <token>"
        );
    }

    #[test]
    fn a_variable_is_learned_when_its_name_says_credential_and_its_value_is_long() {
        let secret = Secret::default();
        secret.learn_variable("MY_TOKEN_2", "value-of-token-1");
        secret.learn_variable("api_secret", "value-of-secret-");
        secret.learn_variable("Db_Password", "value-of-password");
        secret.learn_variable("OTHER_TOKEN", "fifteen-letters");
        secret.learn_variable("TEST_USER", "value-of-the-user");

        assert_eq!(
            secret.clean("value-of-token-1 value-of-secret- value-of-password"),
            "<token> <token> <token>"
        );
        let ordinary = "fifteen-letters value-of-the-user";
        assert_eq!(secret.clean(ordinary), ordinary);
    }

    #[test]
    fn no_credential_leaves_the_text_alone() {
        assert_eq!(Secret::default().clean("as it is"), "as it is");
    }
}
