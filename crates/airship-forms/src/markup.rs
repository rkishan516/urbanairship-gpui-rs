//! The small part of HTML that terms and footers are written in.

use airship_ui::{SpanStyle, TextSpan};
use gpui::{Hsla, SharedString};

/// Links, bold, italic, underline and line breaks. Other tags are dropped and their text
/// stays. A `<` that opens no tag is text. Runs of white space count as one space.
pub(crate) fn parse(markup: &str, link_color: Hsla) -> Vec<TextSpan> {
    let mut spans = Vec::new();
    let mut open = Open::default();
    let mut text = String::new();
    let mut after_space = true;
    let mut rest = markup;
    while let Some(at) = rest.find('<') {
        push_collapsed(&mut text, &rest[..at], &mut after_space);
        rest = &rest[at..];
        let Some((tag, after)) = tag(rest) else {
            push_collapsed(&mut text, "<", &mut after_space);
            rest = &rest[1..];
            continue;
        };
        rest = after;
        if tag.name == "br" {
            text.push('\n');
            after_space = true;
        } else {
            open.flush(&mut text, link_color, &mut spans);
            open.apply(&tag);
        }
    }
    push_collapsed(&mut text, rest, &mut after_space);
    open.flush(&mut text, link_color, &mut spans);
    spans
}

fn push_collapsed(text: &mut String, more: &str, after_space: &mut bool) {
    for c in more.chars() {
        let is_space = c.is_ascii_whitespace();
        if !is_space {
            text.push(c);
        } else if !*after_space {
            text.push(' ');
        }
        *after_space = is_space;
    }
}

/// The text alone, for assistive technology.
pub(crate) fn plain(spans: &[TextSpan]) -> SharedString {
    let text: String = spans.iter().map(|span| span.text.as_ref()).collect();
    text.into()
}

struct Tag<'a> {
    name: String,
    attributes: &'a str,
    closes: bool,
}

/// The tag that `markup` starts with, and what follows it.
fn tag(markup: &str) -> Option<(Tag<'_>, &str)> {
    let inside = markup.strip_prefix('<')?;
    let closes = inside.starts_with('/');
    let inside = inside.strip_prefix('/').unwrap_or(inside);
    if !inside.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut quote = None;
    let end = inside.find(|c| {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
        c == '>' && quote.is_none()
    })?;
    let (body, after) = (&inside[..end], &inside[end + 1..]);
    let name_end = body
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(body.len());
    let tag = Tag {
        name: body[..name_end].to_ascii_lowercase(),
        attributes: &body[name_end..],
        closes,
    };
    Some((tag, after))
}

#[derive(Default)]
struct Open {
    bold: usize,
    italic: usize,
    underline: usize,
    link: Option<SharedString>,
}

impl Open {
    fn apply(&mut self, tag: &Tag) {
        let depth = match tag.name.as_str() {
            "b" | "strong" => &mut self.bold,
            "i" | "em" => &mut self.italic,
            "u" => &mut self.underline,
            "a" => {
                self.link = href(tag.attributes).filter(|_| !tag.closes);
                return;
            }
            _ => return,
        };
        *depth = if tag.closes {
            depth.saturating_sub(1)
        } else {
            *depth + 1
        };
    }

    fn flush(&self, text: &mut String, link_color: Hsla, spans: &mut Vec<TextSpan>) {
        if text.is_empty() {
            return;
        }
        let style = SpanStyle {
            bold: self.bold > 0,
            italic: self.italic > 0,
            underline: self.underline > 0 || self.link.is_some(),
            color: self.link.as_ref().map(|_| link_color),
            link: self.link.clone(),
            ..SpanStyle::default()
        };
        spans.push(TextSpan::new(unescape(text), style));
        text.clear();
    }
}

fn href(attributes: &str) -> Option<SharedString> {
    let lower = attributes.to_ascii_lowercase();
    let (at, name) = lower
        .match_indices("href")
        .find(|(at, _)| lower[..*at].ends_with(char::is_whitespace))?;
    let value = attributes[at + name.len()..]
        .trim_start()
        .strip_prefix('=')?;
    let value = value.trim_start();
    let target = match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split(quote).next()?,
        _ => value.split(char::is_whitespace).next()?,
    };
    (!target.is_empty()).then(|| unescape(target).into())
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(markup: &str) -> Vec<(String, Option<String>)> {
        parse(markup, gpui::blue())
            .into_iter()
            .map(|span| {
                let link = span.style.link.map(|link| link.to_string());
                (span.text.to_string(), link)
            })
            .collect()
    }

    fn text(text: &str) -> (String, Option<String>) {
        (text.into(), None)
    }

    #[test]
    fn finds_links_between_text() {
        assert_eq!(
            parsed(
                r#"I accept the <a target="_blank" href='https://shop.example/t?a=1&amp;b=2'>terms</a>."#
            ),
            [
                text("I accept the "),
                (
                    "terms".into(),
                    Some("https://shop.example/t?a=1&b=2".into())
                ),
                text("."),
            ]
        );
    }

    #[test]
    fn keeps_the_text_of_broken_and_unknown_markup() {
        assert_eq!(
            parsed("1 < 2 &amp; <span>so</span> on"),
            [text("1 < 2 & "), text("so"), text(" on")]
        );
        assert_eq!(parsed("never <a href=\"x"), [text("never <a href=\"x")]);
        assert_eq!(parsed("<a>no target</a>"), [text("no target")]);
        assert_eq!(parsed("one<br/>two"), [text("one\ntwo")]);
        assert_eq!(parsed(""), []);
    }

    #[test]
    fn collapses_white_space() {
        assert_eq!(
            parsed("\n  one\n  two <b> three</b><br>\n four"),
            [text("one two "), text("three"), text("\nfour")]
        );
    }

    #[test]
    fn nests_styles() {
        let spans = parse("<b>all <i>both</i></b> none", gpui::blue());
        let styles: Vec<_> = spans
            .iter()
            .map(|s| (s.style.bold, s.style.italic))
            .collect();
        assert_eq!(styles, [(true, false), (true, true), (false, false)]);
    }
}
