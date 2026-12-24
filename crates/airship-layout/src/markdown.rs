//! The inline markdown of labels, as runs of styled text.
//!
//! Only inline formatting exists: a heading, list, quote, table, code span or
//! HTML tag stays as it was typed, and so do line breaks. A marker without a
//! partner is ordinary text.

/// Text that is styled in one way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub style: RunStyle,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub highlight: bool,
    /// Where a tap goes. Draw the run with the label's anchor appearance.
    pub link: Option<String>,
    /// A name for the layout's palette. An unknown name keeps the label's own
    /// colour. Never set on a link.
    pub color: Option<String>,
    /// How far to raise the text, as a part of the font size. Negative lowers.
    pub baseline_shift: f64,
}

const SUPERSCRIPT_SHIFT: f64 = 0.4;
const SUBSCRIPT_SHIFT: f64 = -0.2;
/// A link to anything else is shown as its text.
const LINK_SCHEMES: [&str; 5] = ["http", "https", "mailto", "tel", "sms"];
const PLAIN_URL_STARTS: [&str; 3] = ["https://", "http://", "www."];

/// `text` as one run, for a label with markdown turned off.
pub fn plain(text: &str) -> Vec<Run> {
    merge(vec![Run {
        text: text.to_owned(),
        style: RunStyle::default(),
    }])
}

pub fn parse(source: &str) -> Vec<Run> {
    let mut parser = Parser {
        source,
        at: 0,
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

/// The start of a group that wins over emphasis.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    /// A link or a coloured span, which only its end tells apart. There is no
    /// link around a link.
    Bracket {
        can_link: bool,
    },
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
                && self.close(Group::Subscript, |style| {
                    style.baseline_shift += SUBSCRIPT_SHIFT;
                }) =>
            {
                self.at += 2;
            }
            '[' => self.open("[", Group::Bracket { can_link: true }),
            ']' => self.take_bracket_end(),
            'h' | 'w' if self.take_plain_url() => {}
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
            emphasis: None,
        });
    }

    fn push_sealed(&mut self, text: &str, link: Option<String>, emphasis: Option<Emphasis>) {
        self.pieces.push(Piece {
            run: Run {
                text: text.to_owned(),
                style: RunStyle {
                    link,
                    ..RunStyle::default()
                },
            },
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
            _ => style.baseline_shift += SUPERSCRIPT_SHIFT,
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
        let start = self.openers[opener].piece;
        if start + 1 == self.pieces.len() {
            return false;
        }
        self.resolve_emphasis(start + 1);
        self.pieces[start].run.text.clear();
        for piece in &mut self.pieces[start + 1..] {
            apply(&mut piece.run.style);
        }
        self.openers.truncate(opener);
        self.sealed = self.pieces.len();
        true
    }

    fn take_bracket_end(&mut self) {
        let last = self
            .openers
            .iter()
            .rposition(|it| matches!(it.group, Group::Bracket { .. }));
        if let Some(opener) = last {
            let after = &self.rest()[1..];
            let can_link = self.openers[opener].group == Group::Bracket { can_link: true };
            if can_link
                && let Some((url, length)) = link_target(after)
                && self.close_at(opener, |style| style.link = url.clone())
            {
                self.at += 1 + length;
                for opener in &mut self.openers {
                    if let Group::Bracket { can_link } = &mut opener.group {
                        *can_link = false;
                    }
                }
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
        let is_inside_brackets = self
            .openers
            .iter()
            .any(|it| matches!(it.group, Group::Bracket { .. }));
        if is_inside_brackets
            || before.is_some_and(char::is_alphanumeric)
            || !PLAIN_URL_STARTS.iter().any(|it| rest.starts_with(it))
        {
            return false;
        }
        let end = rest
            .find(|it: char| it.is_whitespace() || it == '<')
            .unwrap_or(rest.len());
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
        loop {
            let is_unbalanced =
                url.ends_with(')') && url.matches(')').count() > url.matches('(').count();
            if !is_unbalanced
                && !url.ends_with(['?', '!', '.', ',', ':', ';', '*', '_', '~', '\'', '"'])
            {
                return url;
            }
            url = &url[..url.len() - 1];
        }
    }

    /// Pairs up the emphasis markers from `start` on. What is left is text.
    fn resolve_emphasis(&mut self, start: usize) {
        let mut at = start;
        while at < self.pieces.len() {
            let closer = self.pieces[at].emphasis.filter(|it| it.can_close);
            let opener = closer.and_then(|closer| {
                (start..at).rev().find(|&index| {
                    self.pieces[index]
                        .emphasis
                        .is_some_and(|it| it.is_closed_by(closer))
                })
            });
            let (Some(closer), Some(opener)) = (closer, opener) else {
                at += 1;
                continue;
            };
            let left = |piece: &Piece| piece.run.text.len();
            let used = match closer.marker {
                '~' => closer.length,
                _ => left(&self.pieces[opener])
                    .min(left(&self.pieces[at]))
                    .min(2),
            };
            for piece in &mut self.pieces[opener + 1..at] {
                piece.emphasis = None;
                let style = &mut piece.run.style;
                match (closer.marker, used) {
                    ('~', _) => style.strikethrough = true,
                    (_, 1) => style.italic = true,
                    _ => style.bold = true,
                }
            }
            for index in [opener, at] {
                let piece = &mut self.pieces[index];
                piece.run.text.drain(..used);
                if piece.run.text.is_empty() {
                    piece.emphasis = None;
                }
            }
        }
        for piece in &mut self.pieces[start..] {
            piece.emphasis = None;
        }
    }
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
