//! Ivy style version constraints: `1.2.3`, `1.2.+`, `[1.0,2.0[`, `]1.0,)`.

use std::cmp::Ordering;

use airship_core::{Error, Result};

/// A parsed version constraint.
///
/// Anything after the first `-` in a version is ignored, on both sides. Ranges look at the first
/// three components only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionMatcher(Constraint);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Constraint {
    Any,
    Exact(String),
    Prefix(String),
    Range {
        start: Option<Bound>,
        end: Option<Bound>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Bound {
    version: Components,
    inclusive: bool,
}

type Components = [u64; 3];

impl VersionMatcher {
    pub fn parse(constraint: &str) -> Result<Self> {
        let compact: String = constraint.chars().filter(|c| !c.is_whitespace()).collect();
        parse_constraint(&compact).map(Self).ok_or_else(|| {
            Error::InvalidValue(format!("invalid version constraint {constraint:?}"))
        })
    }

    pub fn matches(&self, version: &str) -> bool {
        let version = normalize(version);
        match &self.0 {
            Constraint::Any => true,
            Constraint::Exact(expected) => version == expected,
            Constraint::Prefix(prefix) => version.starts_with(prefix.as_str()),
            Constraint::Range { start, end } => {
                let Some(version) = components(version) else {
                    return false;
                };
                let above = start.as_ref().is_none_or(|bound| {
                    version > bound.version || (bound.inclusive && version == bound.version)
                });
                let below = end.as_ref().is_none_or(|bound| {
                    version < bound.version || (bound.inclusive && version == bound.version)
                });
                above && below
            }
        }
    }
}

/// Orders two versions by their first three components. `None` when either is not numeric.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    Some(components(normalize(a))?.cmp(&components(normalize(b))?))
}

fn parse_constraint(constraint: &str) -> Option<Constraint> {
    if constraint == "+" {
        return Some(Constraint::Any);
    }
    if let Some(prefix) = constraint.strip_suffix('+') {
        return Some(Constraint::Prefix(normalize(prefix).to_owned()));
    }
    let exact = normalize(constraint);
    if is_version(exact) {
        return Some(Constraint::Exact(exact.to_owned()));
    }
    parse_range(constraint)
}

fn parse_range(constraint: &str) -> Option<Constraint> {
    let mut chars = constraint.chars();
    let (open, close) = (chars.next()?, chars.next_back()?);
    let (start, end) = chars.as_str().split_once(',')?;
    let (start, end) = (parse_bound(start)?, parse_bound(end)?);
    let start = match (open, start) {
        ('[', version) => version.map(|version| Bound::new(version, true)),
        (']', version) => version.map(|version| Bound::new(version, false)),
        ('(', None) => None,
        _ => return None,
    };
    let end = match (close, end) {
        (']', version) => version.map(|version| Bound::new(version, true)),
        ('[', version) => version.map(|version| Bound::new(version, false)),
        (')', None) => None,
        _ => return None,
    };
    Some(Constraint::Range { start, end })
}

impl Bound {
    fn new(version: Components, inclusive: bool) -> Self {
        Self { version, inclusive }
    }
}

/// The outer `None` is a malformed bound, the inner one an open bound.
fn parse_bound(text: &str) -> Option<Option<Components>> {
    let version = normalize(text);
    if version.is_empty() {
        return Some(None);
    }
    is_version(version)
        .then(|| components(version))
        .flatten()
        .map(Some)
}

fn normalize(version: &str) -> &str {
    let version = version.trim();
    version
        .split_once('-')
        .map_or(version, |(number, _)| number)
}

/// Digits, or digits, a dot, digits and then anything.
fn is_version(version: &str) -> bool {
    let rest = version.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == version.len() {
        return false;
    }
    rest.is_empty()
        || rest
            .strip_prefix('.')
            .is_some_and(|minor| minor.starts_with(|c: char| c.is_ascii_digit()))
}

/// Missing components count as zero.
fn components(version: &str) -> Option<Components> {
    let mut components = Components::default();
    let version = version.trim_end_matches('.');
    if version.is_empty() {
        return Some(components);
    }
    for (slot, part) in components.iter_mut().zip(version.split('.')) {
        *slot = part.parse().ok()?;
    }
    Some(components)
}
