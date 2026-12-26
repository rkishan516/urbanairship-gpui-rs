//! The inline markdown of labels, as runs of styled text.
//!
//! Only inline formatting exists: a heading, list, quote, table, code span or
//! HTML tag stays as it was typed, and so do line breaks. A marker without a
//! partner is ordinary text.

use std::borrow::Cow;
use std::collections::HashMap;

/// Text that is styled in one way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub style: RunStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub highlight: bool,
    /// Where a tap goes. Draw the run with the label's anchor appearance.
    pub link: Option<String>,
    /// Whether the text is bold because of markers inside of its link, and not only around it.
    pub is_bold_in_link: bool,
    /// A name for the layout's palette. An unknown name keeps the label's own
    /// colour. Never set on a link.
    pub color: Option<String>,
    /// How far to raise the text, as a part of the label's font size. Negative
    /// lowers.
    pub baseline_shift: f64,
    /// How large the text is, as a part of the label's font size.
    pub size: f64,
}

impl Default for RunStyle {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            strikethrough: false,
            highlight: false,
            link: None,
            is_bold_in_link: false,
            color: None,
            baseline_shift: 0.,
            size: 1.,
        }
    }
}

impl RunStyle {
    /// Puts the run into raised or lowered text. Groups close from the inside out.
    fn shift(&mut self, by: f64) {
        self.baseline_shift = SHIFTED_SIZE * (by + self.baseline_shift);
        self.size *= SHIFTED_SIZE;
    }
}

/// How large raised and lowered text is in parts of the text around it.
const SHIFTED_SIZE: f64 = 0.75;
/// How far it is shifted, in parts of its own size.
const SUPERSCRIPT_SHIFT: f64 = 0.5;
const SUBSCRIPT_SHIFT: f64 = -0.25;
/// A link to anything else is shown as its text.
const LINK_SCHEMES: [&str; 5] = ["http", "https", "mailto", "tel", "sms"];
const PLAIN_URL_STARTS: [&str; 3] = ["https://", "http://", "www."];
/// The longest address that becomes a link, in bytes and with its title. This
/// and the next limit keep a long hostile text from taking quadratic time.
const MAX_ADDRESS: usize = 4096;
/// The most groups that can be open at once. The oldest gives way.
const MAX_OPEN_GROUPS: usize = 32;

/// `text` as one run, for a label with markdown turned off.
pub fn plain(text: &str) -> Vec<Run> {
    merge(vec![Run {
        text: text.to_owned(),
        style: RunStyle::default(),
    }])
}

pub fn parse(source: &str) -> Vec<Run> {
    let source = with_plain_line_starts(source);
    let mut parser = Parser {
        source: &source,
        at: 0,
        addresses_from: 0,
        pieces: Vec::new(),
        sealed: 0,
        openers: Vec::new(),
    };
    while let Some(next) = parser.rest().chars().next() {
        parser.step(next);
    }
    parser.resolve_emphasis(0);
    merge(parser.pieces.into_iter().map(|it| it.run).collect())
}

/// Every line end as `\n`, and as four spaces each of the first tabs of a line that has nothing but
/// spaces before them. U+2028 and U+2029 end a line as well.
fn with_plain_line_starts(source: &str) -> Cow<'_, str> {
    if !source.contains(['\t', '\r']) {
        return source.into();
    }
    let source = source.replace("\r\n", "\n").replace('\r', "\n");
    let line = |line: &str| {
        let tabs = line.trim_start_matches(' ');
        let text = tabs.trim_start_matches('\t');
        let spaces = &line[..line.len() - tabs.len()];
        spaces.to_owned() + &"    ".repeat(tabs.len() - text.len()) + text
    };
    source
        .split_inclusive(['\n', '\u{2028}', '\u{2029}'])
        .map(line)
        .collect()
}

/// Drops empty runs and joins neighbours that look the same.
fn merge(runs: Vec<Run>) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::new();
    for mut run in runs {
        if run.text.is_empty() {
            continue;
        }
        if run.style.link.is_some() {
            run.style.color = None;
        }
        match merged.last_mut() {
            Some(last) if last.style == run.style => last.text.push_str(&run.text),
            _ => merged.push(run),
        }
    }
    merged
}

struct Piece {
    run: Run,
    /// Whether the link was typed as a bare address. A link around it wins.
    is_bare_link: bool,
    /// Set while the piece is a row of `*`, `_` or `~` that can still pair up.
    emphasis: Option<Emphasis>,
}

#[derive(Clone, Copy)]
struct Emphasis {
    marker: char,
    /// Before any of the markers were used.
    length: usize,
    can_open: bool,
    can_close: bool,
}

impl Emphasis {
    /// Closers of one kind fit the same openers.
    fn kind(self) -> (char, usize, bool) {
        let length = match self.marker {
            '~' => self.length,
            _ => self.length % 3,
        };
        (self.marker, length, self.can_open)
    }

    /// The CommonMark conditions, and equal lengths for `~` as on GitHub.
    fn is_closed_by(self, closer: Self) -> bool {
        if !self.can_open || self.marker != closer.marker {
            return false;
        }
        if self.marker == '~' {
            return self.length == closer.length;
        }
        let is_ambiguous = self.can_close || closer.can_open;
        !is_ambiguous
            || !(self.length + closer.length).is_multiple_of(3)
            || (self.length.is_multiple_of(3) && closer.length.is_multiple_of(3))
    }
}

/// How many pairs of emphasis markers lie around a piece. As a step, how the
/// numbers change at a piece.
#[derive(Clone, Copy, Default)]
struct Pairs {
    bold: isize,
    italic: isize,
    strikethrough: isize,
}

impl Pairs {
    fn add(&mut self, other: Self) {
        self.bold += other.bold;
        self.italic += other.italic;
        self.strikethrough += other.strikethrough;
    }

    fn count(&mut self, marker: char, used: usize, step: isize) {
        match (marker, used) {
            ('~', _) => self.strikethrough += step,
            (_, 1) => self.italic += step,
            _ => self.bold += step,
        }
    }
}

/// The start of a group that wins over emphasis.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    /// A link or a coloured span, which only its end tells apart.
    Bracket,
    Highlight,
    Superscript,
    Subscript,
}

struct Opener {
    group: Group,
    piece: usize,
}

struct Parser<'a> {
    source: &'a str,
    at: usize,
    /// No e-mail address starts before this place.
    addresses_from: usize,
    pieces: Vec<Piece>,
    /// Text joins the last piece only if that piece comes after this many.
    sealed: usize,
    openers: Vec<Opener>,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn step(&mut self, next: char) {
        if matches!(next, 'h' | 'w') && self.take_plain_url() || self.take_email() {
            return;
        }
        let rest = self.rest();
        match next {
            '\\' => {
                let escaped = rest[1..].chars().next();
                match escaped.filter(char::is_ascii_punctuation) {
                    Some(escaped) => {
                        self.push_text(escaped);
                        self.at += 2;
                    }
                    None => self.take_text(next),
                }
            }
            '*' | '_' | '~' => self.take_emphasis(next),
            '=' if rest.starts_with("==") => self.take_symmetric("==", Group::Highlight),
            '^' if rest.starts_with("^^") => self.take_symmetric("^^", Group::Superscript),
            ',' if rest.starts_with(",{") => self.open(",{", Group::Subscript),
            '}' if rest.starts_with("},")
                && self.close(Group::Subscript, |style| style.shift(SUBSCRIPT_SHIFT)) =>
            {
                self.at += 2;
            }
            '[' => self.open("[", Group::Bracket),
            ']' => self.take_bracket_end(),
            _ => self.take_text(next),
        }
    }

    fn take_text(&mut self, next: char) {
        self.push_text(next);
        self.at += next.len_utf8();
    }

    fn push_text(&mut self, next: char) {
        if self.pieces.len() > self.sealed
            && let Some(last) = self.pieces.last_mut()
        {
            last.run.text.push(next);
            return;
        }
        self.pieces.push(Piece {
            run: Run {
                text: next.into(),
                style: RunStyle::default(),
            },
            is_bare_link: false,
            emphasis: None,
        });
    }

    fn push_sealed(&mut self, text: &str, link: Option<String>, emphasis: Option<Emphasis>) {
        let is_bare_link = link.is_some();
        self.pieces.push(Piece {
            run: Run {
                text: text.to_owned(),
                style: RunStyle {
                    link,
                    ..RunStyle::default()
                },
            },
            is_bare_link,
            emphasis,
        });
        self.sealed = self.pieces.len();
        self.at += text.len();
    }

    fn take_emphasis(&mut self, marker: char) {
        let rest = self.rest();
        let length = rest.len() - rest.trim_start_matches(marker).len();
        let before = Side::of(self.source[..self.at].chars().next_back());
        let after = Side::of(rest[length..].chars().next());
        let is_left = after != Side::Space && (after == Side::Letter || before != Side::Letter);
        let is_right = before != Side::Space && (before == Side::Letter || after != Side::Letter);
        let (can_open, can_close) = match marker {
            // Leaves snake_case alone.
            '_' => (
                is_left && (!is_right || before == Side::Punctuation),
                is_right && (!is_left || after == Side::Punctuation),
            ),
            '~' if length > 2 => (false, false),
            _ => (is_left, is_right),
        };
        let emphasis = Emphasis {
            marker,
            length,
            can_open,
            can_close,
        };
        self.push_sealed(&rest[..length], None, Some(emphasis));
    }

    fn open(&mut self, text: &str, group: Group) {
        if self.openers.len() == MAX_OPEN_GROUPS {
            self.openers.remove(0);
        }
        self.openers.push(Opener {
            group,
            piece: self.pieces.len(),
        });
        self.push_sealed(text, None, None);
    }

    /// For groups that end the way they start.
    fn take_symmetric(&mut self, marker: &str, group: Group) {
        let is_open = self.openers.iter().any(|it| it.group == group);
        let is_closed = self.close(group, |style| match group {
            Group::Highlight => style.highlight = true,
            _ => style.shift(SUPERSCRIPT_SHIFT),
        });
        if is_closed {
            self.at += marker.len();
        } else if is_open {
            // Nothing lies between the two, so the first one stays open.
            self.push_sealed(marker, None, None);
        } else {
            self.open(marker, group);
        }
    }

    fn close(&mut self, group: Group, apply: impl Fn(&mut RunStyle)) -> bool {
        self.openers
            .iter()
            .rposition(|it| it.group == group)
            .is_some_and(|opener| self.close_at(opener, apply))
    }

    /// Styles everything after the opener. False when that is nothing.
    fn close_at(&mut self, opener: usize, apply: impl Fn(&mut RunStyle)) -> bool {
        let is_empty = self.openers[opener].piece + 1 == self.pieces.len();
        if !is_empty {
            self.take_group(opener, apply);
        }
        !is_empty
    }

    /// Takes the opener out of the text and styles everything after it.
    fn take_group(&mut self, opener: usize, apply: impl Fn(&mut RunStyle)) {
        let start = self.openers[opener].piece;
        self.resolve_emphasis(start + 1);
        self.pieces[start].run.text.clear();
        for piece in &mut self.pieces[start + 1..] {
            apply(&mut piece.run.style);
        }
        self.openers.truncate(opener);
        self.sealed = self.pieces.len();
    }

    fn take_bracket_end(&mut self) {
        let last = self
            .openers
            .iter()
            .rposition(|it| it.group == Group::Bracket);
        if let Some(opener) = last {
            let after = beginning(&self.rest()[1..]);
            if let Some((url, length)) = link_target(after) {
                let first = self.openers[opener].piece + 1;
                for piece in self.pieces[first..].iter_mut().filter(|it| it.is_bare_link) {
                    piece.run.style.link = None;
                }
                // A link without words is still a link, and shows nothing.
                self.take_group(opener, |style| {
                    if style.link.is_none() {
                        style.link.clone_from(&url);
                        style.is_bold_in_link = style.bold && url.is_some();
                    }
                });
                self.at += 1 + length;
                return;
            }
            if let Some((name, length)) = color_name(after)
                && self.close_at(opener, |style| {
                    style.color.get_or_insert_with(|| name.to_owned());
                })
            {
                self.at += 1 + length;
                return;
            }
            self.openers.remove(opener);
        }
        self.take_text(']');
    }

    /// Links an address that was typed as it is, but not inside brackets.
    fn take_plain_url(&mut self) -> bool {
        let rest = self.rest();
        let before = self.source[..self.at].chars().next_back();
        let is_inside_brackets = self.openers.iter().any(|it| it.group == Group::Bracket);
        if is_inside_brackets
            || before.is_some_and(char::is_alphanumeric)
            || !PLAIN_URL_STARTS.iter().any(|it| rest.starts_with(it))
        {
            return false;
        }
        let near = beginning(rest);
        let end = match near.find(|it: char| it.is_whitespace() || it == '<') {
            Some(end) => end,
            None if near.len() < rest.len() => return false,
            None => rest.len(),
        };
        let url = self.without_trailing_markup(&rest[..end]);
        let host = url.split_once("://").map_or(url, |(_, host)| host);
        if !host.contains('.') || host.starts_with('.') || host.ends_with("www") {
            return false;
        }
        let target = if url.starts_with("www.") {
            format!("http://{url}")
        } else {
            url.to_owned()
        };
        self.push_sealed(url, Some(target), None);
        true
    }

    /// Links an e-mail address that was typed as it is.
    fn take_email(&mut self) -> bool {
        if self.at < self.addresses_from {
            return false;
        }
        let rest = self.rest();
        let name = rest.find(|it: char| !it.is_ascii_alphanumeric() && !"._+-".contains(it));
        let name = name.unwrap_or(rest.len());
        self.addresses_from = self.at + name;
        let host = rest[name..].strip_prefix('@').filter(|_| name > 0);
        let Some(host) = host.and_then(host_length) else {
            return false;
        };
        let address = &rest[..name + 1 + host];
        self.push_sealed(address, Some(format!("mailto:{address}")), None);
        true
    }

    /// Leaves out the punctuation of the sentence, and the end of a group that
    /// started before the address.
    fn without_trailing_markup<'u>(&self, mut url: &'u str) -> &'u str {
        let ends = [
            ("==", Group::Highlight),
            ("^^", Group::Superscript),
            ("},", Group::Subscript),
        ];
        for (end, group) in ends {
            if self.openers.iter().any(|it| it.group == group)
                && let Some(at) = url.find(end)
            {
                url = &url[..at];
            }
        }
        let count = |bracket| url.matches(bracket).count();
        let mut unopened = count(')').saturating_sub(count('('));
        loop {
            let is_unbalanced = url.ends_with(')') && unopened > 0;
            if is_unbalanced {
                unopened -= 1;
            } else if !url.ends_with(['?', '!', '.', ',', ':', ';', '*', '_', '~', '\'', '"']) {
                return url;
            }
            url = &url[..url.len() - 1];
        }
    }

    /// Pairs up the emphasis markers from `start` on. What is left is text.
    fn resolve_emphasis(&mut self, start: usize) {
        let pieces = &mut self.pieces[start..];
        let mut steps = vec![Pairs::default(); pieces.len() + 1];
        let mut openers: Vec<(usize, Emphasis)> = Vec::new();
        // Up to these pieces, no opener fits a closer of the kind.
        let mut searched = HashMap::new();
        for at in 0..pieces.len() {
            let Some(emphasis) = pieces[at].emphasis.take() else {
                continue;
            };
            while emphasis.can_close && !pieces[at].run.text.is_empty() {
                let from = searched.get(&emphasis.kind()).copied().unwrap_or(0);
                let found = openers
                    .iter()
                    .enumerate()
                    .rev()
                    .take_while(|(_, (index, _))| *index >= from)
                    .find(|(_, (_, opener))| opener.is_closed_by(emphasis))
                    .map(|(place, (index, _))| (place, *index));
                let Some((place, opener)) = found else {
                    searched.insert(emphasis.kind(), at);
                    break;
                };
                openers.truncate(place + 1);
                let left = |index: usize| pieces[index].run.text.len();
                let used = match emphasis.marker {
                    '~' => emphasis.length,
                    _ => left(opener).min(left(at)).min(2),
                };
                steps[opener + 1].count(emphasis.marker, used, 1);
                steps[at].count(emphasis.marker, used, -1);
                for index in [opener, at] {
                    let text = &mut pieces[index].run.text;
                    text.truncate(text.len() - used);
                }
                if pieces[opener].run.text.is_empty() {
                    openers.pop();
                }
            }
            if emphasis.can_open && !pieces[at].run.text.is_empty() {
                openers.push((at, emphasis));
            }
        }
        let mut around = Pairs::default();
        for (piece, step) in pieces.iter_mut().zip(steps) {
            around.add(step);
            let style = &mut piece.run.style;
            style.bold |= around.bold > 0;
            style.italic |= around.italic > 0;
            style.strikethrough |= around.strikethrough > 0;
        }
    }
}

/// How long the host of an e-mail address at the start of `text` is. Browsers show the Web SDK's
/// labels with this rule: each part after a dot ends in a letter or a digit, and no `-` or `_`
/// follows the host, so one at its end takes the character before it along.
fn host_length(text: &str) -> Option<usize> {
    let is_joiner = |it: u8| matches!(it, b'-' | b'_');
    let end = text.find(|it: char| !it.is_ascii_alphanumeric() && !"-_.".contains(it));
    let mut parts = text[..end.unwrap_or(text.len())].split('.');
    let mut start = parts.next().filter(|it| !it.is_empty())?.len() + 1;
    let mut found = None;
    for part in parts {
        let bytes = part.as_bytes();
        let ends_at = |end: &usize| {
            bytes[end - 1].is_ascii_alphanumeric()
                && bytes.get(*end).is_none_or(|next| !is_joiner(*next))
        };
        let Some(length) = (1..=bytes.len()).rev().find(ends_at) else {
            break;
        };
        found = Some(start + length);
        if length < bytes.len() {
            break;
        }
        start += bytes.len() + 1;
    }
    found
}

/// What lies next to an emphasis marker.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Space,
    Punctuation,
    Letter,
}

impl Side {
    fn of(character: Option<char>) -> Self {
        match character {
            None => Self::Space,
            Some(it) if it.is_whitespace() => Self::Space,
            Some(it) if it.is_alphanumeric() => Self::Letter,
            Some(_) => Self::Punctuation,
        }
    }
}

/// As much of `text` as a link target can take up.
fn beginning(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_ADDRESS)]
}

/// Reads `(url)` or `(url "title")`. Gives the length, and the address unless
/// its scheme is not allowed.
fn link_target(text: &str) -> Option<(Option<String>, usize)> {
    let inner = text.strip_prefix('(')?;
    let trimmed = inner.trim_start();
    let (raw, rest) = match trimmed.strip_prefix('<') {
        Some(bracketed) => bracketed.split_once('>')?,
        None => trimmed.split_at(bare_target_length(trimmed)),
    };
    let rest = match rest.trim_start() {
        titled if titled.starts_with(['"', '\'']) && titled.len() < rest.len() => {
            let quote = &titled[..1];
            titled[1..].split_once(quote)?.1.trim_start()
        }
        rest => rest,
    };
    let length = text.len() - rest.strip_prefix(')')?.len();
    let url = unescape(raw);
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    let is_allowed = scheme.is_none_or(|it| {
        // A colon later in a relative address does not end a scheme.
        !it.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
            || LINK_SCHEMES.contains(&it.as_str())
    });
    Some((is_allowed.then_some(url), length))
}

/// Up to a space or the bracket that ends the link.
fn bare_target_length(text: &str) -> usize {
    let mut depth = 0;
    let mut is_escaped = false;
    for (index, next) in text.char_indices() {
        match next {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '(' => depth += 1,
            ')' if depth == 0 => return index,
            ')' => depth -= 1,
            _ if next.is_whitespace() => return index,
            _ => {}
        }
    }
    text.len()
}

fn unescape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(next) = rest.next() {
        match rest.next_if(|it| next == '\\' && it.is_ascii_punctuation()) {
            Some(escaped) => result.push(escaped),
            None => result.push(next),
        }
    }
    result
}

/// Reads `{color:name}` and gives the length.
fn color_name(text: &str) -> Option<(&str, usize)> {
    let (name, _) = text.strip_prefix("{color:")?.split_once('}')?;
    let is_name = !name.is_empty()
        && name
            .chars()
            .all(|it| it.is_alphanumeric() || it == '_' || it == '-');
    is_name.then_some((name, "{color:".len() + name.len() + 1))
}
