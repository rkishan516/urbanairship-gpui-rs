//! What counts as an email address or a phone number before the server is asked.

use gpui::SharedString;

const EMAIL_LENGTH: usize = 254;
const EMAIL_LOCAL_LENGTH: usize = 64;
/// The shortest numbers in use, and the most that E.164 allows, country code included.
const PHONE_LENGTH: std::ops::RangeInclusive<usize> = 7..=15;
/// What the Web SDK takes for a number in full.
const FULL_LENGTH: std::ops::RangeInclusive<usize> = 2..=15;
const NORTH_AMERICA: &str = "1";
const NORTH_AMERICAN_LENGTH: usize = 11;
/// What the Web SDK takes out of a typed number, wherever it stands.
const WEB_PUNCTUATION: [char; 6] = [' ', '(', ')', '-', '+', '.'];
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

    /// `country: "US"` of the Web SDK. A number is taken and refused exactly as there: spaces,
    /// brackets, hyphens, dots and plus signs are dropped, a one goes in front unless the
    /// number starts with one, and eleven digits must be left.
    pub fn united_states() -> Self {
        Self::new("US", "United States", NORTH_AMERICA)
    }

    /// `country: "CA"` of the Web SDK, with the rule of [`Country::united_states`].
    pub fn canada() -> Self {
        Self::new("CA", "Canada", NORTH_AMERICA)
    }

    /// Whether this is one of the two countries that the Web SDK knows. Their numbers are
    /// checked by its rules, and no code stands beside the field.
    pub(crate) fn is_north_american(&self) -> bool {
        self.calling_code.as_ref() == NORTH_AMERICA
    }

    /// The full number for one typed the way people in this country write it, or for one of
    /// this country in full.
    pub(crate) fn phone(&self, input: &str) -> Option<String> {
        if self.is_north_american() {
            return north_american(input);
        }
        let code = self.calling_code.as_ref();
        let typed = without_punctuation(input);
        if let Some(number) = in_full(&typed) {
            return self.check(number.to_owned());
        }
        let national = match typed.strip_prefix('0') {
            Some(rest) if code != ITALY => rest,
            _ => &typed,
        };
        self.check(format!("{code}{national}"))
    }

    fn check(&self, number: String) -> Option<String> {
        let fits = is_number(&number) && number.starts_with(self.calling_code.as_ref());
        fits.then_some(number)
    }
}

/// A number of the United States or Canada by the rule of the Web SDK: the country code goes
/// in front unless a one is there already, and eleven digits must come out of it.
fn north_american(input: &str) -> Option<String> {
    let typed = web_digits(input)?;
    let number = if typed.starts_with(NORTH_AMERICA) {
        typed
    } else {
        format!("{NORTH_AMERICA}{typed}")
    };
    (number.len() == NORTH_AMERICAN_LENGTH).then_some(number)
}

/// The digits of a number typed with its country code, by the rule of the Web SDK for a form
/// without a country.
pub(crate) fn phone(input: &str) -> Option<String> {
    let number = web_digits(input)?;
    let fits = FULL_LENGTH.contains(&number.len()) && !number.starts_with('0');
    fits.then_some(number)
}

/// What is left once the few characters are gone that the Web SDK lets a number be written
/// with. Anything else that is no digit makes the number invalid there.
fn web_digits(input: &str) -> Option<String> {
    let typed = input.replace(WEB_PUNCTUATION, "");
    typed.bytes().all(|b| b.is_ascii_digit()).then_some(typed)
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
        for country in [Country::united_states(), Country::canada()] {
            for number in [
                "5035550142",
                "(503) 555-0142",
                "503.555.0142",
                "1 503 555 0142",
                "+1 503 555 0142",
                "1+503+555+0142",
                " 503 555 0142 ",
            ] {
                let full = country.phone(number);
                assert_eq!(full.as_deref(), Some("15035550142"), "{number:?}");
            }
        }
    }

    #[test]
    fn refuses_what_the_web_sdk_refuses_for_north_america() {
        let us = Country::united_states();
        for number in [
            "",
            "555-0142",
            "1503555014",
            "05035550142",
            "25035550142",
            "115035550142",
            "001 503 555 0142",
            "+44 20 7946 0958",
            "503555014x",
            "503/555/0142",
            "503_555_0142",
            "503\t555\t0142",
            "503\u{a0}555\u{a0}0142",
            "503\u{2010}555\u{2010}0142",
            "503\u{2013}555\u{2013}0142",
            "\u{ff15}\u{ff10}\u{ff13}5550142",
        ] {
            assert_eq!(us.phone(number), None, "{number:?}");
        }
    }

    #[test]
    fn puts_the_code_before_ten_digits_even_if_they_start_with_a_zero() {
        // No such number exists. The Web SDK sends it, so the server answers the same here.
        let canada = Country::canada();
        assert_eq!(canada.phone("0503555014").as_deref(), Some("10503555014"));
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
        for number in [
            "442079460958",
            "+44 20 7946 0958",
            "44.20.7946.0958",
            "(44) 20-7946-0958",
        ] {
            assert_eq!(phone(number).as_deref(), Some("442079460958"), "{number}");
        }
        // The Web SDK asks for no more than two digits.
        assert_eq!(phone("12").as_deref(), Some("12"));
        assert_eq!(phone("1-2").as_deref(), Some("12"));
        let longest = "123456789012345";
        assert_eq!(phone(longest).as_deref(), Some(longest));
    }

    #[test]
    fn refuses_what_the_web_sdk_refuses_without_a_country() {
        for number in [
            "",
            "1",
            "00",
            "020 7946 0958",
            "0044 2079460958",
            "+0442079460958",
            "1234567890123456",
            "+44 call me",
            "44/20/7946/0958",
            "44\u{2013}2079460958",
        ] {
            assert_eq!(phone(number), None, "{number:?}");
        }
    }
}
