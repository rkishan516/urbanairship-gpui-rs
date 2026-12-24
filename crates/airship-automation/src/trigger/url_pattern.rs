use airship_core::{Error, Result};
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

/// A path or fragment pattern: `:name` matches one segment and `*` matches anything.
///
/// `:name` may carry its own expression, `:id(\d+)`, and may be optional, `/shop/:item?`.
#[derive(Debug, Clone)]
pub(super) struct UrlPattern {
    regex: Regex,
    /// In the order of the `g0`, `g1`, ... groups of `regex`.
    names: Vec<String>,
}

impl UrlPattern {
    pub fn parse(pattern: &str) -> Result<Self> {
        let mut names = Vec::new();
        let mut source = String::from("^");
        let mut rest = pattern;
        while let Some(next) = rest.chars().next() {
            rest = &rest[next.len_utf8()..];
            let name_len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            if next == '*' {
                source.push_str(".*");
            } else if next == ':' && name_len > 0 {
                let (name, after) = rest.split_at(name_len);
                let (expression, after) = custom_expression(after).unwrap_or(("[^/]+?", after));
                let group = format!("(?P<g{}>{expression})", names.len());
                names.push(name.to_owned());
                rest = after;
                match rest.strip_prefix('?') {
                    Some(after) => {
                        rest = after;
                        // The slash before an optional segment goes with it.
                        let slash = if source.ends_with('/') {
                            source.pop();
                            "/"
                        } else {
                            ""
                        };
                        source.push_str(&format!("(?:{slash}{group})?"));
                    }
                    None => source.push_str(&group),
                }
            } else {
                source.push_str(&regex::escape(next.encode_utf8(&mut [0; 4])));
            }
        }
        source.push('$');
        let regex = RegexBuilder::new(&source)
            .case_insensitive(true)
            .build()
            .map_err(|_| Error::InvalidResponse(format!("bad url pattern {pattern:?}")))?;
        Ok(Self { regex, names })
    }

    /// The named parts of `text`, percent-decoded, or `None` when it does not match.
    pub fn groups(&self, text: &str) -> Option<Map<String, Value>> {
        let captures = self.regex.captures(text)?;
        let groups = self.names.iter().enumerate().filter_map(|(index, name)| {
            let value = captures.name(&format!("g{index}"))?.as_str();
            Some((name.clone(), percent_decode(value).into()))
        });
        Some(groups.collect())
    }
}

/// Splits `(expression)rest` at the parenthesis that closes the first one.
fn custom_expression(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    let mut is_escaped = false;
    for (index, c) in text.char_indices() {
        match c {
            _ if is_escaped => {
                is_escaped = false;
                continue;
            }
            '\\' => is_escaped = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return (index > 1).then(|| (&text[1..index], &text[index + 1..]));
        }
    }
    None
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        decoded.push(hex.unwrap_or(bytes[index]));
        index += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn groups(pattern: &str, text: &str) -> Option<Value> {
        let pattern = UrlPattern::parse(pattern).unwrap();
        pattern.groups(text).map(Value::Object)
    }

    #[test]
    fn names_match_one_segment_and_stars_match_any() {
        assert_eq!(
            groups("/shop/:item/*", "/Shop/red%20shoe/a/b"),
            Some(json!({"item": "red shoe"}))
        );
        assert_eq!(groups("/shop/:item", "/shop/a/b"), None);
        assert_eq!(groups("/shop", "/shopping"), None);
        assert_eq!(groups("/a.b", "/aXb"), None);
    }

    #[test]
    fn names_may_be_optional_or_bring_their_own_expression() {
        assert_eq!(groups("/shop/:item?", "/shop"), Some(json!({})));
        assert_eq!(
            groups("/shop/:item?", "/shop/a"),
            Some(json!({"item": "a"}))
        );
        assert_eq!(groups(r"/o/:id(\d+)", "/o/12"), Some(json!({"id": "12"})));
        assert_eq!(groups(r"/o/:id(\d+)", "/o/x"), None);
    }

    #[test]
    fn a_broken_expression_is_an_error() {
        assert!(UrlPattern::parse("/o/:id(+)").is_err());
    }
}
