//! The timestamp formats the API speaks.

use chrono::{DateTime, NaiveDateTime, SubsecRound, Utc};

const HTTP_DATE: &str = "%a, %d %b %Y %H:%M:%S GMT";

pub fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(0)
}

pub fn utc_seconds() -> String {
    format_utc_seconds(now())
}

/// No zone suffix: the web client appends the `Z` itself and rejects a string that has one.
pub fn format_utc_seconds(time: DateTime<Utc>) -> String {
    time.format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn http_date(time: DateTime<Utc>) -> String {
    time.format(HTTP_DATE).to_string()
}

pub fn parse_http_date(text: &str) -> Option<DateTime<Utc>> {
    let parsed = NaiveDateTime::parse_from_str(text, HTTP_DATE).ok()?;
    Some(parsed.and_utc())
}
