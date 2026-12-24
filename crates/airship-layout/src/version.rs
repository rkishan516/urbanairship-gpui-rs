//! Version constraints: exact (`1.2`), prefix (`1.2.+`) and range (`[1.0,2.0[`).

use std::cmp::Ordering;

use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionMatcher {
    Any,
    Prefix(String),
    Exact(String),
    Range {
        lower: Option<Bound>,
        upper: Option<Bound>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    version: [u64; 3],
    inclusive: bool,
}

impl VersionMatcher {
    /// Returns `None` when the text is no known form.
    pub fn parse(constraint: &str) -> Option<Self> {
        let text: String = constraint
            .chars()
            .filter(|it| !it.is_whitespace())
            .collect();
        if let Some(prefix) = text.strip_suffix('+') {
            // "+" alone and ".+" match every version.
            return Some(match prefix {
                "" | "." => Self::Any,
                prefix => Self::Prefix(prefix.to_owned()),
            });
        }
        if text.starts_with(|it: char| it.is_ascii_digit()) {
            let normalized = without_suffix(&text);
            parse_version(normalized)?;
            return Some(Self::Exact(normalized.to_owned()));
        }
        Self::parse_range(&text)
    }

    fn parse_range(text: &str) -> Option<Self> {
        let (start, rest) = split_first(text)?;
        let (rest, end) = split_last(rest)?;
        let (low, high) = rest.split_once(',')?;
        let lower = match start {
            '[' => Some(bound(low, true)?),
            ']' => Some(bound(low, false)?),
            '(' if low.is_empty() => None,
            _ => return None,
        };
        let upper = match end {
            ']' => Some(bound(high, true)?),
            '[' => Some(bound(high, false)?),
            ')' if high.is_empty() => None,
            _ => return None,
        };
        (lower.is_some() || upper.is_some()).then_some(Self::Range { lower, upper })
    }

    pub fn matches(&self, version: &str) -> bool {
        let version = without_suffix(version.trim());
        match self {
            Self::Any => true,
            Self::Prefix(prefix) => version.starts_with(prefix.as_str()),
            Self::Exact(exact) => version == exact,
            Self::Range { lower, upper } => {
                let Some(version) = parse_version(version) else {
                    return false;
                };
                let inside = |bound: &Option<Bound>, side: Ordering| {
                    bound.as_ref().is_none_or(|bound| {
                        let order = version.cmp(&bound.version);
                        order == side || (bound.inclusive && order == Ordering::Equal)
                    })
                };
                inside(lower, Ordering::Greater) && inside(upper, Ordering::Less)
            }
        }
    }
}

impl<'de> Deserialize<'de> for VersionMatcher {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not a version constraint"))
    }
}

fn split_first(text: &str) -> Option<(char, &str)> {
    let first = text.chars().next()?;
    Some((first, &text[first.len_utf8()..]))
}

fn split_last(text: &str) -> Option<(&str, char)> {
    let last = text.chars().next_back()?;
    Some((&text[..text.len() - last.len_utf8()], last))
}

fn bound(text: &str, inclusive: bool) -> Option<Bound> {
    Some(Bound {
        version: parse_version(without_suffix(text))?,
        inclusive,
    })
}

/// `1.2.3-beta` compares as `1.2.3`.
fn without_suffix(version: &str) -> &str {
    version.split_once('-').map_or(version, |(head, _)| head)
}

/// Reads up to three numeric parts and ignores the rest.
fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut version = [0; 3];
    let mut parts = text.split('.');
    for (index, slot) in version.iter_mut().enumerate() {
        match parts.next() {
            Some(part) => *slot = part.parse().ok()?,
            None if index == 0 => return None,
            None => break,
        }
    }
    Some(version)
}
