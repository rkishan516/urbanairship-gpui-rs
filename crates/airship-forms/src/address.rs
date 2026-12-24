//! What counts as an email address or a phone number before the server is asked.

use gpui::SharedString;

const EMAIL_LENGTH: usize = 254;
const EMAIL_LOCAL_LENGTH: usize = 64;
/// The shortest numbers in use, and the most that E.164 allows, country code included.
const PHONE_LENGTH: std::ops::RangeInclusive<usize> = 7..=15;
const NORTH_AMERICA: &str = "1";
/// Italian numbers keep the zero that other countries drop after the country code.
const ITALY: &str = "39";

pub(crate) fn email(input: &str) -> Option<String> {
    let address = input.trim();
    let (local, domain) = address.rsplit_once('@')?;
    let valid = address.len() <= EMAIL_LENGTH && is_local_part(local) && is_domain(domain);
    valid.then(|| address.to_owned())
}

fn is_local_part(local: &str) -> bool {
    if local.is_empty() || local.len() > EMAIL_LOCAL_LENGTH {
        return false;
    }
    if let Some(quoted) = local
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return !quoted.is_empty() && !quoted.contains(['"', '\\']) && !has_control(quoted);
    }
    local.split('.').all(|part| {
        !part.is_empty()
            && !has_control(part)
            && !part.contains(char::is_whitespace)
            && !part.contains(['<', '>', '(', ')', '[', ']', '\\', ',', ';', ':', '@', '"'])
    })
}

fn has_control(text: &str) -> bool {
    text.contains(char::is_control)
}

fn is_domain(domain: &str) -> bool {
    if let Some(ip) = domain
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return ip.parse::<std::net::Ipv4Addr>().is_ok();
    }
    let Some((parents, top)) = domain.rsplit_once('.') else {
        return false;
    };
    let is_label = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    parents.split('.').all(is_label)
        && is_label(top)
        && top.chars().count() >= 2
        && (top.starts_with("xn--") || top.chars().all(char::is_alphabetic))
}

/// A country whose phone numbers can be typed without its calling code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Country {
    pub(crate) code: SharedString,
    pub(crate) name: SharedString,
    pub(crate) calling_code: SharedString,
}

impl Country {
    /// `code` is the two-letter code of the country, such as `GB`, and `calling_code` the
    /// digits that start its numbers, such as `44`.
    pub fn new(
        code: impl Into<SharedString>,
        name: impl Into<SharedString>,
        calling_code: &str,
    ) -> Self {
        Self {
            code: code.into(),
            name: name.into(),
            calling_code: calling_code
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .into(),
        }
    }

    pub fn united_states() -> Self {
        Self::new("US", "United States", NORTH_AMERICA)
    }

    pub fn canada() -> Self {
        Self::new("CA", "Canada", NORTH_AMERICA)
    }

    /// The full number for one typed the way people in this country write it, or for one of
    /// this country in full.
    pub(crate) fn phone(&self, input: &str) -> Option<String> {
        let code = self.calling_code.as_ref();
        let typed = without_punctuation(input);
        if let Some(number) = in_full(&typed) {
            return self.check(number.to_owned());
        }
        if code == NORTH_AMERICA && typed.len() == 11 {
            return self.check(typed);
        }
        let national = match typed.strip_prefix('0') {
            Some(rest) if code != ITALY => rest,
            _ => &typed,
        };
        self.check(format!("{code}{national}"))
    }

    fn check(&self, number: String) -> Option<String> {
        let code = self.calling_code.as_ref();
        let fits = is_number(&number)
            && number.starts_with(code)
            && (code != NORTH_AMERICA || number.len() == 11);
        fits.then_some(number)
    }
}

/// The digits of a number typed with its country code, with or without a plus sign.
pub(crate) fn phone(input: &str) -> Option<String> {
    let typed = without_punctuation(input);
    let number = in_full(&typed).unwrap_or(&typed);
    is_number(number).then(|| number.to_owned())
}

/// What follows the sign that a number starts with its country code.
fn in_full(typed: &str) -> Option<&str> {
    typed.strip_prefix('+').or_else(|| typed.strip_prefix("00"))
}

fn without_punctuation(input: &str) -> String {
    let punctuation = |c: char| c.is_whitespace() || "()-./\u{2010}\u{2011}\u{2013}".contains(c);
    input.replace(punctuation, "")
}

fn is_number(digits: &str) -> bool {
    PHONE_LENGTH.contains(&digits.len())
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_addresses_that_mail_can_be_sent_to() {
        for address in [
            "ann@shop.example",
            "ann.b+news@mail.shop.example",
            "o'neil@shop.co",
            "\"ann b\"@shop.example",
            "ann@[192.0.2.7]",
            "jörg@bücher.example",
            "ann@shop.xn--p1ai",
        ] {
            assert_eq!(email(address).as_deref(), Some(address));
        }
        assert_eq!(
            email("  ann@shop.example ").as_deref(),
            Some("ann@shop.example")
        );
    }

    #[test]
    fn refuses_what_is_no_address() {
        let long = format!("{}@shop.example", "a".repeat(65));
        for address in [
            "",
            "ann",
            "ann@",
            "@shop.example",
            "ann@shop",
            "ann@shop.e",
            "ann@shop.123",
            "ann@-shop.example",
            "ann@shop..example",
            ".ann@shop.example",
            "ann..b@shop.example",
            "ann b@shop.example",
            "ann@bob@shop.example",
            "ann@[300.0.2.7]",
            "Ann <ann@shop.example>",
            &long,
        ] {
            assert_eq!(email(address), None, "{address:?}");
        }
    }

    #[test]
    fn completes_north_american_numbers() {
        let us = Country::united_states();
        for number in [
            "(503) 555-0142",
            "503.555.0142",
            "1 503 555 0142",
            "+1 503 555 0142",
        ] {
            assert_eq!(us.phone(number).as_deref(), Some("15035550142"), "{number}");
        }
        for number in ["555-0142", "+44 20 7946 0958", "503555014x", "25035550142"] {
            assert_eq!(us.phone(number), None, "{number}");
        }
    }

    #[test]
    fn completes_numbers_of_other_countries() {
        let britain = Country::new("GB", "United Kingdom", "+44");
        for number in ["020 7946 0958", "20 7946 0958", "+44 20 7946 0958"] {
            assert_eq!(britain.phone(number).as_deref(), Some("442079460958"));
        }
        assert_eq!(britain.phone("+33 1 99 00 12 34"), None);
        let italy = Country::new("IT", "Italy", "39");
        assert_eq!(italy.phone("06 1234 5678").as_deref(), Some("390612345678"));
    }

    #[test]
    fn takes_full_numbers_without_a_country() {
        assert_eq!(phone("+44 20 7946 0958").as_deref(), Some("442079460958"));
        assert_eq!(phone("0044 2079460958").as_deref(), Some("442079460958"));
        assert_eq!(phone("442079460958").as_deref(), Some("442079460958"));
        for number in ["", "020 7946 0958", "12", "1234567890123456", "+44 call me"] {
            assert_eq!(phone(number), None, "{number}");
        }
    }
}
