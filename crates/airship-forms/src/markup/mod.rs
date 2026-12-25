//! The HTML that the texts of a form or a prompt may hold, read as a browser reads it.
//!
//! On the web these texts go into the page as HTML. Here they become rows of styled text:
//! paragraphs, headings, lists, quotations, rules, preformatted text, the rows of a table,
//! and inside a row links, weights, sizes, colours and families. A tag that is not known
//! leaves its text. Images, style sheets and class names have no effect.

mod css;
mod entities;

use airship_ui::{RichText, SpanStyle, TextSpan};
use gpui::{
    App, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, TextAlign, Window, div, prelude::FluentBuilder, px, rgb,
};

use self::css::Size;
use crate::OpenUrl;

/// Elements whose content is no text of the page.
const RAW: [&str; 8] = [
    "script", "style", "textarea", "title", "iframe", "noscript", "noembed", "noframes",
];

/// Elements that have no content.
const VOID: [&str; 11] = [
    "wbr", "input", "area", "base", "col", "embed", "link", "meta", "param", "source", "track",
];

/// Elements that a browser does not show, or shows as something that is no text.
const HIDDEN: [&str; 7] = [
    "template", "svg", "select", "datalist", "video", "audio", "canvas",
];

/// Elements that start on a row of their own.
const BLOCKS: [&str; 43] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "caption",
    "center",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "legend",
    "li",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "tfoot",
    "thead",
    "tr",
    "ul",
];

/// Elements that end an open paragraph when they start.
const CLOSES_PARAGRAPH: [&str; 38] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "li",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "ul",
];

/// Elements that stay open when the block around them closes.
const FORMATTING: [&str; 14] = [
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];

const LISTS: [&str; 4] = ["ul", "ol", "menu", "dir"];

/// Elements that mean nothing outside a table.
const TABLE_PARTS: [&str; 9] = [
    "td", "th", "tr", "tbody", "thead", "tfoot", "caption", "colgroup", "col",
];

/// What stops the search for an open paragraph.
const PARAGRAPH_WALLS: [&str; 7] = [
    "td", "th", "caption", "table", "object", "button", "marquee",
];

/// How the page around a text draws its links and its small letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Base {
    /// Without a colour a link is text like any other.
    link: Option<Hsla>,
    /// How many times the size around it `small` is.
    small: f32,
    /// The same for `sub` and `sup`.
    script: f32,
}

impl Base {
    /// The style sheet of the web form makes `small` 80% and `sub` and `sup` 75%.
    pub(crate) fn form(link: Hsla) -> Self {
        Self {
            link: Some(link),
            small: 0.8,
            script: 0.75,
        }
    }

    /// The web prompt leaves all three to the browser, which makes them "smaller".
    pub(crate) fn prompt(link: Hsla) -> Self {
        Self {
            link: Some(link),
            small: 1. / 1.2,
            script: 1. / 1.2,
        }
    }
}

/// One row of a text: a paragraph, an item of a list, a heading or a rule.
#[derive(Clone, Debug, Default, PartialEq)]
struct Block {
    spans: Vec<TextSpan>,
    /// The room above, which is the largest of the margins that meet there.
    above: Pixels,
    indent: Pixels,
    /// The sign or the number of an item of a list.
    marker: Option<TextSpan>,
    align: Option<TextAlign>,
    is_rule: bool,
}

/// The text alone, as assistive technology reads it.
pub(crate) fn plain(markup: &str) -> SharedString {
    // Neither the size nor the colour reaches the text.
    let base = Base::form(gpui::black());
    let rows = parse(markup, px(16.), &base)
        .into_iter()
        .filter_map(|block| {
            let row: String = block.spans.iter().map(|span| span.text.as_ref()).collect();
            (!row.is_empty()).then(|| row.replace('\n', " "))
        });
    rows.collect::<Vec<_>>().join(" ").into()
}

/// A text of a form or a prompt with its HTML. Size, colour and font are those of the element
/// around it.
#[derive(Clone, IntoElement)]
pub struct Html {
    id: SharedString,
    markup: SharedString,
    base: Base,
    open_url: Option<OpenUrl>,
}

impl Html {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        markup: SharedString,
        base: Base,
        open_url: &OpenUrl,
    ) -> Self {
        Self {
            id: id.into(),
            markup,
            base,
            open_url: Some(open_url.clone()),
        }
    }

    /// For a text inside a button, from which a link would take the click. What cannot be
    /// opened shall not look as if it could.
    pub(crate) fn without_links(mut self) -> Self {
        self.base.link = None;
        self.open_url = None;
        self
    }

    /// The words alone, for the name of a button.
    pub fn plain(&self) -> SharedString {
        plain(&self.markup)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.markup.is_empty()
    }

    fn row(&self, ix: usize, block: Block, size: Pixels) -> Div {
        let id = self.id.clone();
        let row = div().mt(block.above).flex();
        if block.is_rule {
            let rule = div().flex_1().h(px(2.)).bg(rgb(0x808080));
            return row.pl(block.indent).child(rule);
        }
        let text = RichText::new((id.clone(), ix), block.spans)
            .when_some(block.align, |text, align| text.text_align(align))
            .when_some(self.base.link, |text, link| text.focus_ring(link))
            .when_some(self.open_url.clone(), |text, open_url| {
                text.on_link(move |link, _, cx| open_url(link, cx))
            });
        let text = div()
            .debug_selector(move || format!("{id}-{ix}"))
            .flex_1()
            .min_w_0()
            .child(text);
        if block.indent == px(0.) {
            return row.child(text);
        }
        let sign = block.marker.map(|marker| {
            RichText::new(
                (SharedString::from(format!("{}-sign", self.id)), ix),
                [marker],
            )
            .flex_none()
        });
        // A sign wider than the indent grows to the left, as on the web.
        let gutter = div()
            .w(block.indent)
            .flex_none()
            .flex()
            .justify_end()
            .pr(size * 0.4)
            .children(sign);
        row.child(gutter).child(text)
    }
}

impl RenderOnce for Html {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        let blocks = parse(&self.markup, size, &self.base)
            .into_iter()
            .enumerate();
        let rows = blocks.map(|(ix, block)| self.row(ix, block, size));
        div().flex().flex_col().min_w_0().children(rows)
    }
}

/// Reads `markup` as text around which the letters have `size`.
fn parse(markup: &str, size: Pixels, base: &Base) -> Vec<Block> {
    let mut reader = Reader::new(size, base);
    let mut rest = markup;
    while !rest.is_empty() {
        let (token, after) = token(rest);
        rest = after;
        match token {
            Token::Text(text) => reader.text(text),
            Token::Open(tag) if RAW.contains(&tag.name.as_str()) => {
                rest = after_raw(rest, &tag.name);
            }
            Token::Open(tag) => {
                if matches!(tag.name.as_str(), "pre" | "listing") {
                    // A browser drops the end of a line right after the tag.
                    let after_line_end = rest.strip_prefix("\r\n");
                    rest = after_line_end
                        .or_else(|| rest.strip_prefix('\n'))
                        .unwrap_or(rest);
                }
                reader.open(&tag);
            }
            Token::Close(name) => reader.close_tag(&name),
            Token::Nothing => {}
        }
    }
    reader.finish()
}

enum Token<'a> {
    Text(&'a str),
    Open(Tag),
    Close(String),
    /// What a browser drops: a comment, a declaration, a tag that never ends.
    Nothing,
}

struct Tag {
    name: String,
    attributes: Vec<(String, String)>,
}

impl Tag {
    fn get(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        let (_, value) = attributes.find(|(known, _)| known == name)?;
        Some(value)
    }
}

/// The first token of `markup`, which is not empty, and what follows it.
fn token(markup: &str) -> (Token<'_>, &str) {
    let Some(after) = markup.strip_prefix('<') else {
        let end = markup.find('<').unwrap_or(markup.len());
        return (Token::Text(&markup[..end]), &markup[end..]);
    };
    let after_closing = || after.find('>').map_or("", |at| &after[at + 1..]);
    if let Some(comment) = after.strip_prefix("!--") {
        // `<!-->` and `<!--->` are whole comments.
        let empty = comment.strip_prefix('>');
        let rest = match empty.or_else(|| comment.strip_prefix("->")) {
            Some(rest) => rest,
            None => comment.find("-->").map_or("", |at| &comment[at + 3..]),
        };
        return (Token::Nothing, rest);
    }
    if after.starts_with(['!', '?']) {
        return (Token::Nothing, after_closing());
    }
    let is_name = |text: &str| text.starts_with(|first: char| first.is_ascii_alphabetic());
    if let Some(closer) = after.strip_prefix('/') {
        if closer.is_empty() {
            return (Token::Text(markup), "");
        }
        if !is_name(closer) {
            return (Token::Nothing, after_closing());
        }
        return match tag(closer) {
            Some((tag, rest)) => (Token::Close(tag.name), rest),
            None => (Token::Nothing, ""),
        };
    }
    if !is_name(after) {
        return (Token::Text("<"), after);
    }
    match tag(after) {
        Some((tag, rest)) => (Token::Open(tag), rest),
        None => (Token::Nothing, ""),
    }
}

/// Reads a tag from its name on. `None` when the text ends inside the tag.
fn tag(text: &str) -> Option<(Tag, &str)> {
    let is_space = |c: char| c.is_ascii_whitespace();
    let name_end = text.find(|c: char| is_space(c) || c == '/' || c == '>')?;
    let mut tag = Tag {
        name: text[..name_end].to_ascii_lowercase(),
        attributes: Vec::new(),
    };
    let mut rest = &text[name_end..];
    loop {
        rest = rest.trim_start_matches(|c: char| is_space(c) || c == '/');
        if let Some(after) = rest.strip_prefix('>') {
            return Some((tag, after));
        }
        // The name of an attribute may start with `=`.
        let mut later = rest.char_indices().skip(1);
        let (name_end, _) = later.find(|(_, c)| is_space(*c) || matches!(c, '/' | '>' | '='))?;
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start_matches(is_space);
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start_matches(is_space);
            (value, rest) = match after.chars().next()? {
                quote @ ('"' | '\'') => {
                    let end = after[1..].find(quote)?;
                    (&after[1..=end], &after[end + 2..])
                }
                _ => {
                    let end = after.find(|c: char| is_space(c) || c == '>')?;
                    after.split_at(end)
                }
            };
        }
        if tag.get(&name).is_none() {
            let value = entities::decode(value, true);
            tag.attributes.push((name, value));
        }
    }
}

/// What follows the end tag of a raw element.
fn after_raw<'a>(rest: &'a str, name: &str) -> &'a str {
    // Lower case keeps the place of every byte.
    let lower = rest.to_ascii_lowercase();
    let closer = format!("</{name}");
    let mut from = 0;
    while let Some(at) = lower[from..].find(&closer) {
        let end = from + at + closer.len();
        let ends_name =
            lower[end..].starts_with(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>');
        if ends_name {
            return lower[end..]
                .find('>')
                .map_or("", |close| &rest[end + close + 1..]);
        }
        from = end;
    }
    ""
}

/// What an open element changes in the look of its text. `None` leaves what is around.
#[derive(Clone, Default)]
struct Look {
    bold: Option<bool>,
    italic: Option<bool>,
    /// Lines under and through the text reach everything inside, whatever it says.
    underline: bool,
    strikethrough: bool,
    color: Option<Hsla>,
    highlight: Option<Hsla>,
    family: Option<SharedString>,
    size: Option<Size>,
    link: Option<SharedString>,
}

#[derive(Clone, Copy)]
enum List {
    Signs(char),
    /// The number of the next item, and `1`, `a`, `A`, `i` or `I` for how it is written.
    Numbers(i64, char),
    Bare,
}

/// An element that is open.
#[derive(Default)]
struct Frame {
    name: String,
    look: Look,
    is_block: bool,
    /// The margin above and below, in pixels.
    margin: f32,
    indent: f32,
    align: Option<TextAlign>,
    list: Option<List>,
    hides: bool,
    /// Whether white space stays as typed. `None` leaves what is around.
    keeps_space: Option<bool>,
}

struct Reader<'a> {
    base: &'a Base,
    /// The size of the letters around the text, in pixels.
    size_around: f32,
    stack: Vec<Frame>,
    blocks: Vec<Block>,
    /// The text of the block that is being read.
    pieces: Vec<(String, SpanStyle)>,
    /// The largest margin since the last block.
    gap: f32,
    /// A space that came now would collapse into nothing.
    after_space: bool,
    /// The block has a line break, so it takes a row even without text.
    had_break: bool,
    /// The sign of the item that is being read, until a block takes it.
    marker: Option<TextSpan>,
}

impl<'a> Reader<'a> {
    fn new(size_around: Pixels, base: &'a Base) -> Self {
        Self {
            base,
            size_around: size_around.into(),
            stack: Vec::new(),
            blocks: Vec::new(),
            pieces: Vec::new(),
            gap: 0.,
            after_space: true,
            had_break: false,
            marker: None,
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.close(0);
        self.end_block();
        self.blocks
    }

    fn is_hidden(&self) -> bool {
        self.stack.iter().any(|frame| frame.hides)
    }

    fn is_open(&self, name: &str) -> bool {
        self.stack.iter().any(|frame| frame.name == name)
    }

    /// The size of the letters, in pixels.
    fn size(&self) -> f32 {
        let frames = self.stack.iter();
        frames.fold(self.size_around, |size, frame| sized(size, frame.look.size))
    }

    fn style(&self) -> SpanStyle {
        let mut style = SpanStyle::default();
        for frame in &self.stack {
            let look = &frame.look;
            style.bold = look.bold.unwrap_or(style.bold);
            style.italic = look.italic.unwrap_or(style.italic);
            style.underline |= look.underline;
            style.strikethrough |= look.strikethrough;
            style.color = look.color.or(style.color);
            style.highlight = look.highlight.or(style.highlight);
            if look.family.is_some() {
                style.font_family = look.family.clone();
            }
            if look.link.is_some() {
                style.link = look.link.clone();
            }
        }
        let size = self.size();
        let differs = (size - self.size_around).abs() > 0.01;
        style.size = differs.then(|| px(size));
        style
    }

    fn text(&mut self, raw: &str) {
        self.letters(&entities::decode(raw, false));
    }

    fn letters(&mut self, text: &str) {
        if text.is_empty() || self.is_hidden() {
            return;
        }
        let mut frames = self.stack.iter().rev();
        let keeps_space = frames.find_map(|frame| frame.keeps_space).unwrap_or(false);
        let mut shown = String::with_capacity(text.len());
        if keeps_space {
            let mut column = self.column();
            for character in text.chars() {
                match character {
                    '\r' => continue,
                    '\t' => {
                        let fill = 8 - column % 8;
                        shown.extend(std::iter::repeat_n(' ', fill));
                        column += fill;
                    }
                    '\n' => {
                        shown.push('\n');
                        column = 0;
                        self.had_break = true;
                    }
                    other => {
                        shown.push(other);
                        column += 1;
                    }
                }
                self.after_space = character == '\n';
            }
        } else {
            for character in text.chars() {
                let is_space = matches!(character, ' ' | '\t' | '\n' | '\r' | '\x0c');
                if !is_space {
                    shown.push(character);
                } else if !self.after_space {
                    shown.push(' ');
                }
                self.after_space = is_space;
            }
        }
        self.append(shown);
    }

    /// How many letters the last line of the block has.
    fn column(&self) -> usize {
        let mut column = 0;
        for (text, _) in self.pieces.iter().rev() {
            let Some(line_end) = text.rfind('\n') else {
                column += text.chars().count();
                continue;
            };
            return column + text[line_end + 1..].chars().count();
        }
        column
    }

    fn append(&mut self, more: String) {
        if more.is_empty() {
            return;
        }
        let style = self.style();
        match self.pieces.last_mut() {
            Some((text, last)) if *last == style => text.push_str(&more),
            _ => self.pieces.push((more, style)),
        }
    }

    /// Takes back the space that ends a line.
    fn trim_space(&mut self) {
        if let Some((text, _)) = self.pieces.last_mut()
            && self.after_space
            && text.ends_with(' ')
        {
            text.pop();
            if text.is_empty() {
                self.pieces.pop();
            }
        }
    }

    fn line_break(&mut self) {
        if self.is_hidden() {
            return;
        }
        self.trim_space();
        self.append("\n".into());
        self.after_space = true;
        self.had_break = true;
    }

    /// Where a block that ends now stands.
    fn place(&self) -> Block {
        let above = if self.blocks.is_empty() { 0. } else { self.gap };
        let shown = self.stack.iter().take_while(|frame| !frame.hides);
        let (indent, align) = shown.fold((0., None), |(indent, align), frame| {
            (indent + frame.indent, frame.align.or(align))
        });
        Block {
            above: px(above),
            indent: px(indent),
            align,
            ..Block::default()
        }
    }

    fn end_block(&mut self) {
        self.trim_space();
        // A line break at the end of a block adds no row.
        if let Some((text, _)) = self.pieces.last_mut()
            && text.ends_with('\n')
        {
            text.pop();
            if text.is_empty() {
                self.pieces.pop();
            }
        }
        self.after_space = true;
        let had_break = std::mem::take(&mut self.had_break);
        if self.pieces.is_empty() && !had_break {
            return;
        }
        let pieces = self.pieces.drain(..);
        let spans = pieces.map(|(text, style)| TextSpan::new(text, style));
        let block = Block {
            spans: spans.collect(),
            marker: self.marker.take(),
            ..self.place()
        };
        self.blocks.push(block);
        self.gap = 0.;
    }

    fn rule(&mut self) {
        if self.is_hidden() {
            return;
        }
        self.end_block();
        let margin = self.size() / 2.;
        self.gap = self.gap.max(margin);
        let rule = Block {
            is_rule: true,
            ..self.place()
        };
        self.blocks.push(rule);
        self.gap = margin;
    }

    fn open(&mut self, tag: &Tag) {
        let name = tag.name.as_str();
        if TABLE_PARTS.contains(&name) && !self.is_open("table") {
            return;
        }
        self.close_implied(name);
        match name {
            "br" => return self.line_break(),
            "hr" => return self.rule(),
            // Nothing loads the image, so it shows the text that stands in for it.
            "img" => return self.letters(tag.get("alt").unwrap_or_default()),
            _ if VOID.contains(&name) => return,
            _ => {}
        }
        let frame = self.frame(tag);
        let is_shown = !frame.hides && !self.is_hidden();
        if is_shown && frame.is_block {
            self.end_block();
            self.gap = self.gap.max(frame.margin);
        }
        if matches!(name, "td" | "th") {
            // The cells of a row stand side by side.
            self.letters(" ");
        }
        let is_inner_quote = self.is_open("q");
        self.stack.push(frame);
        if name == "q" {
            self.letters(if is_inner_quote { "‘" } else { "“" });
        }
        if name == "li" && is_shown {
            self.marker = self.sign(tag);
        }
    }

    /// What the element of `tag` is, by its name and its own style.
    fn frame(&self, tag: &Tag) -> Frame {
        let name = tag.name.as_str();
        let mut frame = Frame {
            name: tag.name.clone(),
            is_block: BLOCKS.contains(&name),
            hides: HIDDEN.contains(&name)
                || tag.get("hidden").is_some()
                || (name == "dialog" && tag.get("open").is_none()),
            ..Frame::default()
        };
        // The margin in times the size of the element's own letters.
        let mut margin = 0.;
        let mut align = tag.get("align").and_then(alignment);
        let look = &mut frame.look;
        match name {
            "b" | "strong" | "th" => look.bold = Some(true),
            "i" | "em" | "cite" | "dfn" | "var" | "address" => look.italic = Some(true),
            "u" | "ins" => look.underline = true,
            "s" | "strike" | "del" => look.strikethrough = true,
            "small" => look.size = Some(Size::Times(self.base.small)),
            "big" => look.size = Some(Size::Times(1.2)),
            "sub" | "sup" => look.size = Some(Size::Times(self.base.script)),
            "code" | "kbd" | "samp" | "tt" => look.family = Some(monospace()),
            "pre" | "listing" => {
                look.family = Some(monospace());
                frame.keeps_space = Some(true);
                margin = 1.;
            }
            "mark" => {
                look.highlight = Some(rgb(0xffff00).into());
                look.color = Some(gpui::black());
            }
            "abbr" | "acronym" => look.underline = tag.get("title").is_some(),
            "a" => {
                if let Some(color) = self.base.link
                    && let Some(target) = link_target(tag.get("href"))
                {
                    look.link = Some(target);
                    look.underline = true;
                    look.color = Some(color);
                }
            }
            "font" => {
                look.color = tag.get("color").and_then(css::old_color);
                look.size = tag.get("size").and_then(css::old_font_size);
                look.family = tag.get("face").and_then(family);
            }
            "center" => align = Some(TextAlign::Center),
            "p" | "dl" => margin = 1.,
            "blockquote" | "figure" => {
                margin = 1.;
                frame.indent = 40.;
            }
            "dd" => frame.indent = 40.,
            "ul" | "ol" | "menu" | "dir" => {
                let open = self.stack.iter();
                let depth = open.filter(|frame| frame.list.is_some()).count();
                if depth == 0 {
                    margin = 1.;
                }
                frame.indent = 40.;
                frame.list = Some(list(tag, depth));
            }
            _ => {
                if let Some((times, margin_of_heading)) = heading(name) {
                    look.bold = Some(true);
                    look.size = Some(Size::Times(times));
                    margin = margin_of_heading;
                }
            }
        }
        for (property, value) in css::declarations(tag.get("style").unwrap_or_default()) {
            let lower = value.to_ascii_lowercase();
            let names = |word: &str| lower.split_whitespace().any(|part| part == word);
            match property.as_str() {
                "color" => look.color = css::color(value).or(look.color),
                "background" | "background-color" => {
                    look.highlight = css::color(value).or(look.highlight);
                }
                "font-weight" => {
                    look.bold = match lower.as_str() {
                        "bold" | "bolder" => Some(true),
                        "normal" | "lighter" => Some(false),
                        number => number.parse().ok().map(|weight: f32| weight >= 600.),
                    }
                    .or(look.bold);
                }
                "font-style" => {
                    look.italic = match lower.as_str() {
                        "italic" | "oblique" => Some(true),
                        "normal" => Some(false),
                        _ => look.italic,
                    };
                }
                "text-decoration" | "text-decoration-line" => {
                    look.underline = names("underline");
                    look.strikethrough = names("line-through");
                }
                "font-size" => look.size = css::font_size(value).or(look.size),
                "font-family" => look.family = family(value).or(look.family.take()),
                "text-align" => align = alignment(value).or(align),
                "display" => match lower.as_str() {
                    "none" => frame.hides = true,
                    "inline" | "inline-block" | "inline-flex" | "contents" => {
                        frame.is_block = false;
                    }
                    "block" | "list-item" | "flex" | "grid" | "table" | "flow-root" => {
                        frame.is_block = true;
                    }
                    _ => {}
                },
                "white-space" => {
                    let keeps = matches!(lower.as_str(), "pre" | "pre-wrap" | "break-spaces");
                    frame.keeps_space = Some(keeps);
                }
                "list-style" | "list-style-type" if names("none") && frame.list.is_some() => {
                    frame.list = Some(List::Bare);
                }
                _ => {}
            }
        }
        if frame.is_block {
            frame.align = align;
            frame.margin = margin * sized(self.size(), frame.look.size);
        } else {
            // Only a block has a place of its own.
            frame.indent = 0.;
        }
        frame
    }

    /// The sign or the number of the item of `tag`, which is the last open element.
    fn sign(&mut self, tag: &Tag) -> Option<TextSpan> {
        let mut style = self.style();
        style.underline = false;
        style.strikethrough = false;
        style.highlight = None;
        style.link = None;
        let mut frames = self.stack.iter_mut().rev();
        let list = frames.find_map(|frame| frame.list.as_mut())?;
        let text = match list {
            List::Bare => return None,
            List::Signs(sign) => sign.to_string(),
            List::Numbers(next, kind) => {
                let value = tag.get("value").and_then(|value| value.trim().parse().ok());
                let number = value.unwrap_or(*next);
                *next = number.saturating_add(1);
                format!("{}.", ordinal(number, *kind))
            }
        };
        let has_none = |(property, value): (String, &str)| {
            property.starts_with("list-style") && value.eq_ignore_ascii_case("none")
        };
        let is_bare = css::declarations(tag.get("style").unwrap_or_default()).any(has_none);
        (!is_bare).then(|| TextSpan::new(text, style))
    }

    /// Ends what a browser ends without being told when `name` starts.
    fn close_implied(&mut self, name: &str) {
        if CLOSES_PARAGRAPH.contains(&name) {
            self.close_nearest(&["p"], &PARAGRAPH_WALLS);
        }
        match name {
            "li" => {
                self.close_nearest(&["li"], &LISTS);
            }
            "dd" | "dt" => {
                self.close_nearest(&["dd", "dt"], &["dl"]);
            }
            "tr" => {
                self.close_nearest(&["tr"], &["table"]);
            }
            "td" | "th" => {
                self.close_nearest(&["td", "th"], &["tr", "table"]);
            }
            "a" => {
                // A link cannot hold a link.
                let open = self.stack.iter().rposition(|frame| frame.name == "a");
                if let Some(at) = open {
                    self.stack.remove(at);
                }
            }
            _ => {
                let top = self.stack.last();
                let is_on_heading = top.is_some_and(|frame| heading(&frame.name).is_some());
                if heading(name).is_some() && is_on_heading {
                    self.close(self.stack.len() - 1);
                }
            }
        }
    }

    /// Closes the nearest open element with one of `names`, unless one of `walls` is
    /// nearer. Says whether it closed one.
    fn close_nearest(&mut self, names: &[&str], walls: &[&str]) -> bool {
        let is_one = |frame: &Frame, of: &[&str]| of.contains(&frame.name.as_str());
        let mut frames = self.stack.iter();
        let nearest = frames.rposition(|frame| is_one(frame, names) || is_one(frame, walls));
        match nearest {
            Some(at) if is_one(&self.stack[at], names) => {
                self.close(at);
                true
            }
            _ => false,
        }
    }

    fn close_tag(&mut self, name: &str) {
        match name {
            "br" => return self.line_break(),
            "p" => {
                // A browser reads `</p>` without a paragraph as an empty paragraph.
                if !self.close_nearest(&["p"], &PARAGRAPH_WALLS) && !self.is_hidden() {
                    self.end_block();
                    self.gap = self.gap.max(self.size());
                }
                return;
            }
            "li" => {
                self.close_nearest(&["li"], &LISTS);
                return;
            }
            _ => {}
        }
        let is_named = |frame: &Frame| match heading(name) {
            // The end of a heading ends a heading of any level.
            Some(_) => heading(&frame.name).is_some(),
            None => frame.name == name,
        };
        let Some(at) = self.stack.iter().rposition(is_named) else {
            return;
        };
        let is_under_block = self.stack[at + 1..].iter().any(|frame| frame.is_block);
        if !is_under_block || self.stack[at].is_block {
            self.close(at);
        } else if FORMATTING.contains(&name) {
            // The blocks inside stay open and lose this look.
            self.stack.remove(at);
        }
    }

    /// Closes the open elements from `at` on. Formatting that was open inside goes on,
    /// as a browser opens it again.
    fn close(&mut self, at: usize) {
        let mut goes_on = Vec::new();
        while self.stack.len() > at {
            let depth = self.stack.len() - 1;
            let is_shown = !self.is_hidden();
            if self.stack[depth].name == "q" {
                let is_inner_quote = self.stack[..depth].iter().any(|frame| frame.name == "q");
                self.letters(if is_inner_quote { "’" } else { "”" });
            }
            if is_shown && self.stack[depth].is_block {
                let is_item = self.stack[depth].name == "li";
                // An item without text still has its row and its sign.
                self.had_break |= is_item && self.marker.is_some();
                self.end_block();
                if is_item {
                    self.marker = None;
                }
                self.gap = self.gap.max(self.stack[depth].margin);
            }
            let Some(frame) = self.stack.pop() else {
                break;
            };
            if depth > at && FORMATTING.contains(&frame.name.as_str()) {
                goes_on.push(frame);
            }
        }
        self.stack.extend(goes_on.into_iter().rev());
    }
}

fn sized(around: f32, own: Option<Size>) -> f32 {
    match own {
        Some(Size::Times(times)) => around * times,
        Some(Size::Pixels(pixels)) => pixels,
        None => around,
    }
}

/// How many times larger the letters of a heading are, and its margin in times that size.
fn heading(name: &str) -> Option<(f32, f32)> {
    let heading = match name {
        "h1" => (2., 0.67),
        "h2" => (1.5, 0.83),
        "h3" => (1.17, 1.),
        "h4" => (1., 1.33),
        "h5" => (0.83, 1.67),
        "h6" => (0.67, 2.33),
        _ => return None,
    };
    Some(heading)
}

/// The list that `tag` opens inside `depth` other lists.
fn list(tag: &Tag, depth: usize) -> List {
    let kind = tag.get("type").unwrap_or_default();
    if tag.name == "ol" {
        let start = tag.get("start").and_then(|start| start.trim().parse().ok());
        let kind = kind.chars().next().filter(|kind| "aAiI".contains(*kind));
        return List::Numbers(start.unwrap_or(1), kind.unwrap_or('1'));
    }
    let sign = match (kind.to_ascii_lowercase().as_str(), depth) {
        ("disc", _) => '•',
        ("circle", _) => '◦',
        ("square", _) => '▪',
        (_, 0) => '•',
        (_, 1) => '◦',
        _ => '▪',
    };
    List::Signs(sign)
}

fn alignment(value: &str) -> Option<TextAlign> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" | "justify" => Some(TextAlign::Left),
        "center" => Some(TextAlign::Center),
        "right" | "end" => Some(TextAlign::Right),
        _ => None,
    }
}

/// The first family that a `font-family` names.
fn family(value: &str) -> Option<SharedString> {
    match css::font_family(value)? {
        Ok(name) => Some(name.to_owned().into()),
        Err(css::Monospace) => Some(monospace()),
    }
}

fn monospace() -> SharedString {
    let family = if cfg!(target_os = "windows") {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "monospace"
    };
    family.into()
}

/// Where a link leads. An address that would run a script in a page is no link here.
fn link_target(href: Option<&str>) -> Option<SharedString> {
    let target = href?.trim();
    let lower = target.to_ascii_lowercase();
    let mut scripts = ["javascript:", "vbscript:", "data:"].into_iter();
    let is_link = !target.is_empty() && !scripts.any(|scheme| lower.starts_with(scheme));
    is_link.then(|| target.to_owned().into())
}

/// A number as a list of kind `1`, `a`, `A`, `i` or `I` writes it.
fn ordinal(number: i64, kind: char) -> String {
    let lower = match kind.to_ascii_lowercase() {
        'a' if number > 0 => alphabetic(number),
        'i' if (1..4000).contains(&number) => roman(number),
        _ => return number.to_string(),
    };
    if kind.is_ascii_uppercase() {
        lower.to_ascii_uppercase()
    } else {
        lower
    }
}

/// `a` to `z`, then `aa`, `ab` and so on.
fn alphabetic(mut number: i64) -> String {
    let mut letters = Vec::new();
    while number > 0 {
        number -= 1;
        let letter = u8::try_from(number % 26).unwrap_or(0);
        letters.push(char::from(b'a' + letter));
        number /= 26;
    }
    letters.iter().rev().collect()
}

fn roman(mut number: i64) -> String {
    const PARTS: [(i64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut text = String::new();
    for (value, letters) in PARTS {
        while number >= value {
            text.push_str(letters);
            number -= value;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use gpui::Rgba;

    use super::*;

    fn link() -> Hsla {
        rgb(0x0000ee).into()
    }

    /// One text for each row: `^16` for the room above, `>40` for the indent, the sign of
    /// an item in round brackets, `=center` or `=right` for the alignment. Then `---` for
    /// a rule, or each piece of text in quotes with its style in braces: `b`, `i`, `u`,
    /// `s`, the size, the family, the colour, `bg` and the colour behind, `->` and the
    /// target of a link.
    fn rows(blocks: &[Block]) -> Vec<String> {
        let row = |block: &Block| {
            let mut parts = Vec::new();
            if block.above != px(0.) {
                parts.push(format!("^{}", number(block.above)));
            }
            if block.indent != px(0.) {
                parts.push(format!(">{}", number(block.indent)));
            }
            if let Some(marker) = &block.marker {
                parts.push(format!("({})", marker.text));
            }
            match block.align {
                Some(TextAlign::Center) => parts.push("=center".into()),
                Some(TextAlign::Right) => parts.push("=right".into()),
                _ => {}
            }
            if block.is_rule {
                parts.push("---".into());
            } else if block.spans.is_empty() {
                parts.push("(empty row)".into());
            }
            parts.extend(block.spans.iter().map(piece));
            parts.join(" ")
        };
        blocks.iter().map(row).collect()
    }

    fn number(pixels: Pixels) -> String {
        let text = format!("{:.2}", f32::from(pixels));
        text.trim_end_matches('0').trim_end_matches('.').into()
    }

    fn piece(span: &TextSpan) -> String {
        let style = &span.style;
        let mut flags: Vec<String> = Vec::new();
        let marks = [
            (style.bold, "b"),
            (style.italic, "i"),
            (style.underline, "u"),
            (style.strikethrough, "s"),
        ];
        flags.extend(
            marks
                .iter()
                .filter(|(is_set, _)| *is_set)
                .map(|(_, mark)| (*mark).into()),
        );
        flags.extend(style.size.map(|size| format!("{}px", number(size))));
        flags.extend(style.font_family.as_ref().map(|family| {
            let name = if *family == monospace() {
                "mono"
            } else {
                family.as_ref()
            };
            name.to_owned()
        }));
        flags.extend(style.color.map(hexadecimal));
        flags.extend(
            style
                .highlight
                .map(|color| format!("bg{}", hexadecimal(color))),
        );
        flags.extend(style.link.as_ref().map(|target| format!("->{target}")));
        let text = span.text.replace('\n', "\\n");
        if flags.is_empty() {
            format!("'{text}'")
        } else {
            format!("'{text}'{{{}}}", flags.join(" "))
        }
    }

    fn hexadecimal(color: Hsla) -> String {
        let color = Rgba::from(color);
        let part = |share: f32| (share * 255.).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}",
            part(color.r),
            part(color.g),
            part(color.b)
        )
    }

    fn read(markup: &str) -> Vec<String> {
        rows(&parse(markup, px(16.), &Base::form(link())))
    }

    fn read_in_prompt(markup: &str) -> Vec<String> {
        rows(&parse(markup, px(16.), &Base::prompt(link())))
    }

    #[track_caller]
    fn reads(markup: &str, expected: &[&str]) {
        assert_eq!(read(markup), expected, "{markup}");
    }

    #[test]
    fn finds_links() {
        reads(
            r#"I accept the <a target="_blank" href='https://shop.example/t?a=1&amp;b=2'>terms</a>."#,
            &["'I accept the ' 'terms'{u #0000ee ->https://shop.example/t?a=1&b=2} '.'"],
        );
        reads("<A HREF=X>y</A>", &["'y'{u #0000ee ->X}"]);
        reads(r#"<a href = "s" >w</a>"#, &["'w'{u #0000ee ->s}"]);
        reads(r#"<a href='q"r'>z</a>"#, &[r#"'z'{u #0000ee ->q"r}"#]);
        reads(
            r#"<a href=" https://x.example/ ">sp</a>"#,
            &["'sp'{u #0000ee ->https://x.example/}"],
        );
        reads(
            r##"<a href="#top">f</a><a href="/rel">r</a>"##,
            &["'f'{u #0000ee ->#top} 'r'{u #0000ee ->/rel}"],
        );
        reads(
            r#"<a href="?a=1&copy=2">q</a>"#,
            &["'q'{u #0000ee ->?a=1&copy=2}"],
        );
        reads(
            r#"<a href="x"><b>bold</b> link</a>"#,
            &["'bold'{b u #0000ee ->x} ' link'{u #0000ee ->x}"],
        );
        reads(
            r#"<a href="x">one <a href="y">two</a>"#,
            &["'one '{u #0000ee ->x} 'two'{u #0000ee ->y}"],
        );
        reads(
            r#"<p><a href="x">link</p>after"#,
            &["'link'{u #0000ee ->x}", "^16 'after'{u #0000ee ->x}"],
        );
    }

    #[test]
    fn takes_no_link_without_a_place_to_go() {
        for no_link in [
            r#"<a data-href="x">t</a>"#,
            "<a nohref>t</a>",
            "<a>t</a>",
            r#"<a href="">t</a>"#,
            r#"<a href="javascript:void(0)">t</a>"#,
            r#"<a href=" JavaScript:void(0)">t</a>"#,
            r#"<a href="data:text/html,x">t</a>"#,
        ] {
            reads(no_link, &["'t'"]);
        }
    }

    #[test]
    fn keeps_the_text_of_tags_it_does_not_know() {
        reads("1 < 2 &amp; <span>so</span> on", &["'1 < 2 & so on'"]);
        reads("<xyz>a</xyz>b<my-tag>c</my-tag>", &["'abc'"]);
        reads("a< br>b a<3 b a<>b", &["'a< br>b a<3 b a<>b'"]);
        reads("&lt;b&gt;not bold&lt;/b&gt;", &["'<b>not bold</b>'"]);
        reads("<button>x</button>y<object>z</object>", &["'xyz'"]);
        reads("a</b>b</div>c</li>d</span>e", &["'abcde'"]);
        reads("", &[]);
    }

    #[test]
    fn drops_what_a_browser_drops() {
        reads("never <a href=\"x", &["'never'"]);
        reads("never <b", &["'never'"]);
        reads("a<!-- no -->b<!-->c<!--->d<!-- open", &["'abcd'"]);
        reads("<!doctype html>a</ b>c<?php x ?>d</>e", &["'acde'"]);
        for hidden in [
            "<script>x</script>",
            "<SCRIPT>x</Script >",
            "<style>x</style>",
            "<title>x</title>",
            "<textarea>x</textarea>",
            "<template>x</template>",
            "<select><option>x</option></select>",
            "<noscript>x</noscript>",
            "<iframe>x</iframe>",
            "<video>x</video>",
            "<canvas>x</canvas>",
            "<audio>x</audio>",
            "<svg><text>x</text></svg>",
            r#"<span style="display:none">x</span>"#,
            "<span hidden>x</span>",
            "<div hidden><p>x</p></div>",
            "<dialog>x</dialog>",
        ] {
            reads(&format!("a{hidden}b"), &["'ab'"]);
        }
        reads("a<script>x", &["'a'"]);
    }

    #[test]
    fn reads_character_references() {
        reads(
            "&copy; 2026 &mdash; caf&eacute; &#169; &#x1F600; &unknown; AT&T",
            &["'© 2026 — café © \u{1f600} &unknown; AT&T'"],
        );
    }

    #[test]
    fn collapses_white_space_as_a_browser_does() {
        reads(
            "\n  one\n  two <b> three</b><br>\n four",
            &["'one two ' 'three'{b} '\\nfour'"],
        );
        reads("a <b> b </b> c", &["'a ' 'b '{b} 'c'"]);
        reads("a <span> </span> b", &["'a b'"]);
        reads("<b>a</b> <i>b</i>", &["'a'{b} ' ' 'b'{i}"]);
        reads("tab\there one\n\ntwo", &["'tab here one two'"]);
        reads("a&nbsp; &nbsp;b", &["'a\u{a0} \u{a0}b'"]);
        reads(" &#32; x ", &["'x'"]);
        reads("<code>a  b</code>", &["'a b'{mono}"]);
    }

    #[test]
    fn breaks_lines() {
        reads(
            r#"one<br/>two<BR>three</br>four<br clear="all">five"#,
            &["'one\\ntwo\\nthree\\nfour\\nfive'"],
        );
        reads("a <br> b", &["'a\\nb'"]);
        reads("one<br>", &["'one'"]);
        reads("<br>a", &["'\\na'"]);
        reads("a<br><br>b", &["'a\\n\\nb'"]);
        reads("<p>one<br></p><p>two</p>", &["'one'", "^16 'two'"]);
        reads("<p><br></p>x", &["(empty row)", "^16 'x'"]);
        reads(
            "<p>a</p><br><p>b</p>",
            &["'a'", "^16 (empty row)", "^16 'b'"],
        );
        reads("<div>a<br></div>b", &["'a'", "'b'"]);
        reads("a<br><p>b</p>", &["'a'", "^16 'b'"]);
        reads("<p>a</p><br>", &["'a'", "^16 (empty row)"]);
        reads(
            "<p>one</p>two<br>three<p>four</p>",
            &["'one'", "^16 'two\\nthree'", "^16 'four'"],
        );
    }

    #[test]
    fn lays_out_blocks_with_the_margins_of_a_browser() {
        reads("<p>one<p>two", &["'one'", "^16 'two'"]);
        reads("<p>a</p>b<p>c</p>", &["'a'", "^16 'b'", "^16 'c'"]);
        reads("a </p> b", &["'a'", "^16 'b'"]);
        reads("<p></p>x", &["'x'"]);
        reads("a<p></p><p></p>b", &["'a'", "^16 'b'"]);
        reads("x<div></div>y", &["'x'", "'y'"]);
        reads("<p>a<div>b</div>c</p>", &["'a'", "^16 'b'", "'c'"]);
        reads("<div>a</div><div>b</div>", &["'a'", "'b'"]);
        reads("a<div>b</div>c", &["'a'", "'b'", "'c'"]);
        reads("<p>  a  </p>  <p>  b  </p>", &["'a'", "^16 'b'"]);
        reads("<p>a</p> <b>b</b>", &["'a'", "^16 'b'{b}"]);
        reads("<p/>x<div/>y", &["'x'", "^16 'y'"]);
        reads(
            "<div><p>a</p></div><div><p>b</p></div>",
            &["'a'", "^16 'b'"],
        );
        reads("<blockquote>q</blockquote>x", &[">40 'q'", "^16 'x'"]);
        reads(
            "<blockquote><p>q</p></blockquote>x",
            &[">40 'q'", "^16 'x'"],
        );
        reads("<address>a</address>x", &["'a'{i}", "'x'"]);
        reads(
            "<dl><dt>t</dt><dd>d</dd></dl>x",
            &["'t'", ">40 'd'", "^16 'x'"],
        );
        reads("<b>a</p>b</b>", &["'a'{b}", "^16 'b'{b}"]);
        reads("<p><b>a</p>b", &["'a'{b}", "^16 'b'{b}"]);
        reads(r#"<span style="display:block">a</span>b"#, &["'a'", "'b'"]);
        reads("<form>a</form>b", &["'a'", "'b'"]);
    }

    #[test]
    fn draws_a_rule_with_half_a_line_around_it() {
        reads("x<hr>y", &["'x'", "^8 ---", "^8 'y'"]);
        reads("<hr>x", &["---", "^8 'x'"]);
        reads("<p>a</p><hr><p>b</p>", &["'a'", "^16 ---", "^16 'b'"]);
    }

    #[test]
    fn aligns_blocks() {
        reads(
            "<center>a<p>b</p></center>",
            &["=center 'a'", "^16 =center 'b'"],
        );
        reads(
            r#"<p align="right">r</p><div style="text-align: center">c</div>"#,
            &["=right 'r'", "^16 =center 'c'"],
        );
        reads(r#"<span style="text-align:right">x</span>"#, &["'x'"]);
    }

    #[test]
    fn sizes_headings() {
        reads("<h1>t</h1>x", &["'t'{b 32px}", "^21.44 'x'"]);
        reads("<h3>t</h3><p>p</p>", &["'t'{b 18.72px}", "^18.72 'p'"]);
        reads("<p>p</p><h3>t</h3>", &["'p'", "^18.72 't'{b 18.72px}"]);
        reads(
            "<h4>a</h4><h5>b</h5><h6>c</h6>x",
            &[
                "'a'{b}",
                "^22.18 'b'{b 13.28px}",
                "^24.98 'c'{b 10.72px}",
                "^24.98 'x'",
            ],
        );
        reads("<h1>a<h2>b</h2>", &["'a'{b 32px}", "^21.44 'b'{b 24px}"]);
        reads("<h1>t</h2>x", &["'t'{b 32px}", "^21.44 'x'"]);
        reads("<h1></h1>x", &["'x'"]);
        reads(
            "<h2>a <small>b</small></h2>",
            &["'a '{b 24px} 'b'{b 19.2px}"],
        );
        assert_eq!(
            read_in_prompt("<h2>a <small>b</small></h2>"),
            ["'a '{b 24px} 'b'{b 20px}"]
        );
    }

    #[test]
    fn draws_lists() {
        reads("<ul><li>a<li>b</ul>", &[">40 (•) 'a'", ">40 (•) 'b'"]);
        reads(
            "<ul><li>a<ul><li>b</li></ul></li></ul>",
            &[">40 (•) 'a'", ">80 (◦) 'b'"],
        );
        reads(
            r#"<ol start="3"><li>a<li>b</ol>"#,
            &[">40 (3.) 'a'", ">40 (4.) 'b'"],
        );
        reads(
            r#"<ol type="a"><li>a<li>b</ol>"#,
            &[">40 (a.) 'a'", ">40 (b.) 'b'"],
        );
        reads(r#"<ol type="I" start="4"><li>a</ol>"#, &[">40 (IV.) 'a'"]);
        reads(
            r#"<ol><li>a</li><li value="5">b</li><li>c</li></ol>"#,
            &[">40 (1.) 'a'", ">40 (5.) 'b'", ">40 (6.) 'c'"],
        );
        let largest = i64::MAX;
        reads(
            &format!(r#"<ol start="{largest}"><li>a</ol>"#),
            &[&format!(">40 ({largest}.) 'a'")],
        );
        reads("<ul><li>a</li></ul>x", &[">40 (•) 'a'", "^16 'x'"]);
        reads("x<ul><li>a</li></ul>", &["'x'", "^16 >40 (•) 'a'"]);
        reads(
            "<ul><li><p>a</p></li></ul><p>p</p>",
            &[">40 (•) 'a'", "^16 'p'"],
        );
        reads(
            "<p>a<ul><li>b</li></ul>c</p>",
            &["'a'", "^16 >40 (•) 'b'", "^16 'c'"],
        );
        reads(
            "<ul><li>a</li></ul><ol><li>b</li></ol>",
            &[">40 (•) 'a'", "^16 >40 (1.) 'b'"],
        );
        reads("<li>a</li><li>b</li>", &["'a'", "'b'"]);
        reads(
            "<ul><li></li><li>b</li></ul>",
            &[">40 (•) (empty row)", ">40 (•) 'b'"],
        );
        reads(
            r#"<ul style="list-style:none"><li>a</li></ul>"#,
            &[">40 'a'"],
        );
        reads(r#"<ul type="square"><li>a</li></ul>"#, &[">40 (▪) 'a'"]);
        reads("<ul>text<li>a</li></ul>", &[">40 'text'", ">40 (•) 'a'"]);
        reads(
            "<ul><li>a<ul></li><li>b</ul></ul>",
            &[">40 (•) 'a'", ">80 (◦) 'b'"],
        );
        reads(
            "<ul><li><b>a</li><li>b</li></ul>",
            &[">40 (•) 'a'{b}", ">40 (•) 'b'{b}"],
        );
        reads(
            "<ul><li>a<ol><li>b<ul><li>c<ul><li>d</li></ul></li></ul></li></ol></li></ul>",
            &[
                ">40 (•) 'a'",
                ">80 (1.) 'b'",
                ">120 (▪) 'c'",
                ">160 (▪) 'd'",
            ],
        );
        reads(
            "<ul><li>a<br></li><li><br>b</li></ul>",
            &[">40 (•) 'a'", ">40 (•) '\\nb'"],
        );
        reads(
            "<p>Hi</p>\n<ul>\n  <li>one</li>\n  <li>two</li>\n</ul>\n<p>Bye</p>\n",
            &["'Hi'", "^16 >40 (•) 'one'", ">40 (•) 'two'", "^16 'Bye'"],
        );
    }

    #[test]
    fn styles_inline_tags() {
        reads("<b><i>x</b>y</i>z", &["'x'{b i} 'y'{i} 'z'"]);
        reads(
            "<strong>a<em>b</strong>c</em>d",
            &["'a'{b} 'b'{b i} 'c'{i} 'd'"],
        );
        reads("a<b>b<p>c</b>d", &["'a' 'b'{b}", "^16 'c'{b} 'd'"]);
        reads("<b/>x", &["'x'{b}"]);
        reads(
            r#"<b><span style="color:red">x</b>y"#,
            &["'x'{b #ff0000} 'y'"],
        );
        reads("<span><b>x</span>y", &["'xy'{b}"]);
        reads(
            "<u>u</u><ins>n</ins><s>s</s><del>d</del><strike>k</strike>",
            &["'un'{u} 'sdk'{s}"],
        );
        reads(
            "<cite>c</cite><dfn>d</dfn><var>v</var> <kbd>k</kbd><samp>s</samp><tt>t</tt>",
            &["'cdv'{i} ' ' 'kst'{mono}"],
        );
        reads("<big>x</big>", &["'x'{19.2px}"]);
        reads("<mark>m</mark>", &["'m'{#000000 bg#ffff00}"]);
        reads(
            r#"<abbr title="for example">e.g.</abbr> <abbr>etc.</abbr>"#,
            &["'e.g.'{u} ' etc.'"],
        );
        reads("<q>a <q>b</q></q>", &["'“a ‘b’”'"]);
        reads(r#"<img alt="logo" src="x">text"#, &["'logotext'"]);
        reads("<s>a<p>b</p></s>", &["'a'{s}", "^16 'b'{s}"]);
    }

    #[test]
    fn makes_small_text_as_small_as_the_web_form_and_the_web_prompt_do() {
        reads("<small><small>x</small></small>", &["'x'{10.24px}"]);
        reads("x<sub>2</sub><sup>3</sup>", &["'x' '23'{12px}"]);
        assert_eq!(
            read_in_prompt("<small><small>x</small></small>"),
            ["'x'{11.11px}"]
        );
        assert_eq!(
            read_in_prompt("x<sub>2</sub><sup>3</sup>"),
            ["'x' '23'{13.33px}"]
        );
        assert_eq!(
            read_in_prompt("<small>a<p>b</p></small>c"),
            ["'a'{13.33px}", "^13.33 'b'{13.33px}", "^13.33 'c'"]
        );
    }

    #[test]
    fn reads_inline_styles() {
        reads(
            r#"<span style="color: blue; font-weight: bold; font-size: 20px">s</span>"#,
            &["'s'{b 20px #0000ff}"],
        );
        reads(
            r#"<span style="color:red"><span style="color: inherit">x</span></span>"#,
            &["'x'{#ff0000}"],
        );
        reads(
            r#"<u>a<span style="text-decoration:none">b</span></u>"#,
            &["'ab'{u}"],
        );
        reads(
            r#"<b>a<span style="font-weight:normal">b</span></b>"#,
            &["'a'{b} 'b'"],
        );
        reads(r#"<i style="font-style:normal">n</i>"#, &["'n'"]);
        reads(
            r#"<span style="font-weight:600">a</span><span style="font-weight:500">b</span>"#,
            &["'a'{b} 'b'"],
        );
        reads(
            r##"<font color="#f00" size="5" face="Courier New">f</font>"##,
            &["'f'{24px Courier New #ff0000}"],
        );
        reads(
            r#"<a href="x" style="text-decoration: none; color: green">plain link</a>"#,
            &["'plain link'{#008000 ->x}"],
        );
        reads(
            r#"<span style="background-color: #ff0; font-style: italic; font-family: Georgia, serif">g</span>"#,
            &["'g'{i Georgia bg#ffff00}"],
        );
        reads(
            r#"<span style="font-family: monospace; text-decoration: underline line-through">x</span>"#,
            &["'x'{u s mono}"],
        );
        reads(
            r#"<p style="font-size: 12px">small print</p>x"#,
            &["'small print'{12px}", "^12 'x'"],
        );
        reads(
            r#"<span style="font-size:1.5em">a<span style="font-size:50%">b</span></span>"#,
            &["'a'{24px} 'b'{12px}"],
        );
        reads(
            r#"<span style="font-size:larger">l</span><span style="font-size:x-large">x</span>"#,
            &["'l'{19.2px} 'x'{24px}"],
        );
        reads(
            r#"<div style="font-weight:bold">a<p>b</p></div>c"#,
            &["'a'{b}", "^16 'b'{b}", "^16 'c'"],
        );
        reads(r#"<p style="display:inline">a</p> b"#, &["'a b'"]);
    }

    #[test]
    fn keeps_the_white_space_of_preformatted_text() {
        reads("<pre>\nline1\n  line2</pre>", &["'line1\\n  line2'{mono}"]);
        reads("<pre>a\tb</pre>b", &["'a       b'{mono}", "^16 'b'"]);
        reads("<pre>a\n</pre>", &["'a'{mono}"]);
        reads("<pre>\n\n</pre>x", &["(empty row)", "^16 'x'"]);
        reads(r#"<span style="white-space: pre">a  b</span>"#, &["'a  b'"]);
        reads("<listing>\na  b</listing>", &["'a  b'{mono}"]);
    }

    #[test]
    fn shows_the_rows_of_a_table_as_lines() {
        reads(
            "<table><tr><td>a</td><td>b</td></tr><tr><th>c</th><td>d</td></tr></table>",
            &["'a b'", "'c'{b} ' d'"],
        );
        reads("<table><tr><td>a<td>b<tr><td>c</table>", &["'a b'", "'c'"]);
        reads("<td>a</td><td>b</td>", &["'ab'"]);
        reads(
            "<p>a<table><tr><td>t</td></tr></table>b</p>",
            &["'a'", "^16 't'", "'b'"],
        );
    }

    #[test]
    fn gives_the_text_alone_to_assistive_technology() {
        let text = plain("<p>Sign <b>up</b></p><ul><li>now<br>or later</li></ul>");
        assert_eq!(text.as_ref(), "Sign up now or later");
        assert_eq!(plain("Fish &amp; chips").as_ref(), "Fish & chips");
        assert_eq!(plain("<hr><p></p>").as_ref(), "");
    }
}
