use std::{borrow::Cow, sync::LazyLock};

use icu_segmenter::{
    LineSegmenter, LineSegmenterBorrowed,
    options::{LineBreakOptions, LineBreakStrictness},
};
use unicode_segmentation::UnicodeSegmentation;

/// Finds the places by the Unicode line breaking rules, with a dictionary for the languages of
/// South East Asia that have no blanks between their words.
static SEGMENTER: LazyLock<LineSegmenterBorrowed<'static>> = LazyLock::new(|| {
    let mut options = LineBreakOptions::default();
    options.strictness = Some(LineBreakStrictness::Normal);
    LineSegmenter::new_dictionary(options)
});

/// `text` without the blanks that take no room at the end of a row.
pub(crate) fn without_hanging_blanks(text: &str) -> &str {
    text.trim_end_matches(hangs)
}

/// Whether a blank takes no room at the end of a row. A no-break space and the blanks of a fixed
/// width, such as an em space, do take room in a browser.
pub(super) fn hangs(it: char) -> bool {
    matches!(it, ' ' | '\t' | '\u{3000}' | '\r' | '\u{c}')
}

/// `text` for the Unicode rules, which end a line at each `\r`. A browser does so only at `\n`.
pub(super) fn with_inner_returns(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        text.replace('\r', "\u{1}").into()
    } else {
        text.into()
    }
}

/// The offsets inside `line` where a new row may start in Chromium. That has rules of its own
/// between two ASCII characters and beside blanks, and a newer version of the Unicode rules.
pub(crate) fn break_points(line: &str) -> Vec<usize> {
    let line = &*with_inner_returns(line);
    if line.is_ascii() {
        let bytes = line.as_bytes();
        let is_break = |at: &usize| {
            let before = at.checked_sub(2).map(|ix| bytes[ix] as char);
            breaks_ascii(before, bytes[at - 1] as char, bytes[*at] as char)
        };
        return (1..line.len()).filter(is_break).collect();
    }
    let mut by_unicode = SEGMENTER.segment_str(line).peekable();
    let mut found = Vec::new();
    let mut before = None;
    let mut characters = line.char_indices().peekable();
    while let Some((_, last)) = characters.next() {
        let Some(&(at, next)) = characters.peek() else {
            break;
        };
        while by_unicode.next_if(|it| *it < at).is_some() {}
        let is_break = if last == ' ' || last.is_ascii() && next.is_ascii() {
            breaks_ascii(before, last, next)
        } else {
            by_unicode.peek() == Some(&at) || breaks_in_newer_rules(before, last, next, &line[at..])
        };
        let is_after_blank = last.is_whitespace() || last == '\u{200b}';
        if is_break && (is_after_blank || !is_dependent_mark(next)) {
            found.push(at);
        }
        before = Some(last);
    }
    found
}

fn breaks_ascii(before: Option<char>, last: char, next: char) -> bool {
    match last {
        ' ' => !matches!(next, ' ' | '\t' | '\u{3000}'),
        '\t' => !next.is_whitespace(),
        _ if !next.is_ascii_graphic() => false,
        '-' if next.is_ascii_digit() => before.is_some_and(|it| it.is_ascii_alphanumeric()),
        '-' => !matches!(
            next,
            '!' | '$' | ')' | ',' | '.' | '/' | ':' | ';' | '?' | ']' | '}'
        ),
        '?' => !matches!(
            next,
            '!' | '"' | '\'' | ')' | ',' | '.' | '/' | ':' | ';' | '?' | ']' | '}'
        ),
        '!' | '"' | '#' | '%' | '&' | ')' | '*' | '+' | ',' | '.' | ':' | ';' | '=' | '>'
        | '\\' | ']' | '|' | '}' | '~' => matches!(next, '(' | '<' | '[' | '{'),
        _ => false,
    }
}

/// Breaks that `icu_segmenter` does not have. `rest` starts with `next`.
fn breaks_in_newer_rules(before: Option<char>, last: char, next: char, rest: &str) -> bool {
    let is_opening = |it| matches!(it, '(' | '[' | '{' | '\u{300c}' | '\u{ff08}');
    let is_closing = |it| {
        matches!(
            it,
            ')' | ']' | '}' | '\u{3001}' | '\u{3002}' | '\u{300d}' | '\u{300f}' | '\u{ff09}'
        ) || matches!(it, '\u{ff0c}' | '\u{ff0e}')
    };
    let after = rest.chars().nth(1);
    let is_digit = |it: Option<char>| it.is_some_and(char::is_numeric);
    if is_unit(last) && is_opening(next) {
        return !is_digit(after);
    }
    if is_closing(last) && is_unit(next) {
        return !is_digit(before);
    }
    if matches!(last, '-' | '\u{ad}' | '\u{5be}' | '\u{2010}' | '\u{2013}') {
        return before.is_some_and(is_hebrew) && is_hebrew(next);
    }
    // The Unicode rules keep a Hebrew word and what is behind the blank after it together.
    if last.is_whitespace() && before.is_some_and(is_hebrew) {
        return breaks_between(last, next);
    }
    // Between wide characters a quotation mark is a bracket.
    if matches!(last, '\u{bb}' | '\u{2019}' | '\u{201d}' | '\u{203a}') {
        return before.is_some_and(is_wide) && is_wide(next) && breaks_between('\u{300d}', next);
    }
    if matches!(next, '\u{ab}' | '\u{2018}' | '\u{201c}' | '\u{2039}') {
        return is_wide(last) && after.is_some_and(is_wide) && breaks_between(last, '\u{300c}');
    }
    false
}

fn breaks_between(last: char, next: char) -> bool {
    let both = String::from_iter([last, next]);
    SEGMENTER.segment_str(&both).any(|at| at == last.len_utf8())
}

/// Whether a character belongs to the one before it. The dictionary finds words between such a mark
/// and its letter, where the Unicode rules have no break.
fn is_dependent_mark(it: char) -> bool {
    if it < '\u{300}' || is_wide(it) {
        return false;
    }
    // The marks that take room of their own and are characters of their own in UAX 29.
    let is_apart = matches!(
        it,
        '\u{102b}' | '\u{102c}' | '\u{1038}' | '\u{1062}'..='\u{1064}'
            | '\u{1067}'..='\u{106d}' | '\u{1083}' | '\u{1087}'..='\u{108c}' | '\u{108f}'
            | '\u{109a}'..='\u{109c}' | '\u{1a61}' | '\u{1a63}' | '\u{1a64}' | '\u{aa7b}'
            | '\u{aa7d}' | '\u{11720}' | '\u{11721}'
    );
    let mut bytes = [b'a'; 5];
    let end = 1 + it.encode_utf8(&mut bytes[1..]).len();
    let with_letter = std::str::from_utf8(&bytes[..end]).unwrap_or_default();
    is_apart || with_letter.graphemes(true).nth(1).is_none()
}

/// The signs beside a number, such as those of a currency.
fn is_unit(it: char) -> bool {
    matches!(
        it,
        '$' | '%' | '+' | '\u{a2}'..='\u{a5}' | '\u{b0}' | '\u{b1}' | '\u{2030}'..='\u{2037}'
            | '\u{20a0}'..='\u{20cf}' | '\u{2103}' | '\u{2109}' | '\u{2116}' | '\u{2212}'
            | '\u{ff04}' | '\u{ff05}' | '\u{ffe0}' | '\u{ffe1}' | '\u{ffe5}' | '\u{ffe6}'
    )
}

fn is_hebrew(it: char) -> bool {
    matches!(it, '\u{5d0}'..='\u{5ea}' | '\u{5ef}'..='\u{5f2}' | '\u{fb1d}'..='\u{fb4f}')
}

/// The characters as wide as a Chinese one, and those of Korean.
fn is_wide(it: char) -> bool {
    matches!(
        it,
        '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{303e}' | '\u{3041}'..='\u{a4cf}'
            | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}'
            | '\u{fe30}'..='\u{fe6f}' | '\u{ff00}'..='\u{ffdc}' | '\u{ffe0}'..='\u{ffe6}'
            | '\u{1f300}'..='\u{1faff}' | '\u{20000}'..='\u{3fffd}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of `line` with `|` between them.
    fn broken(line: &str) -> String {
        let mut start = 0;
        let ends = break_points(line).into_iter().chain([line.len()]);
        let parts = ends.map(|end| &line[std::mem::replace(&mut start, end)..end]);
        parts.collect::<Vec<_>>().join("|")
    }

    /// Each text as Edge 159 breaks it in a box without width.
    #[test]
    fn a_line_breaks_where_edge_breaks_it() {
        for rows in [
            "",
            "Hi, |(you)  |there",
            "re-|enter |3-|4",
            "ABCD-|1234 |-5 |x-|5 |a-|-|b",
            "https://shop.example/summer/sale?|item=12&size=big#top",
            "and/or |50% |off |$5.00 |wait...what |what?!now |a!b",
            "(a)|(b) |x=1&y=2 |user@mail.example",
            "don't |“Hi” |she",
            "a|\u{2014}|b |c |\u{2013} |d\u{2013}|e",
            "won\u{ad}|der\u{ad}|ful",
            "one\u{200b}|two",
            "ab\u{200b}|\u{301}cd |ab\u{200b}|\u{200d}cd |טוב\u{200b}|\u{5b8}ב",
            "wait\u{2026}|what",
            "a\u{2010}|b |a\u{2011}b |a\u{a0}b",
            "é-|è |é/|è |é?|è",
            "10€|(neu) |€(5) |(5)€",
            "漢|字。|で|す",
            "カ|ー|ソ|ル|っ|ぽ|い",
            "『漢|字』|と|（か|な）",
            "他|说|“你|好”|然|后",
            "他|说“ok”然|后",
            "“漢”|（漢 |（“漢”） |漢|“漢”、|漢",
            "漢|«漢»|漢",
            "안|녕|하|세|요 |여|러|분",
            "שלום-|עולם |שלום־|עולם |א־5",
            "טוב\u{3000}|apple |טוב\u{3000}|עולם |טוב\u{3000}.x",
            "טוב\u{2003}|עולם |טוב\u{2003}|apple |טוב\u{a0}עולם",
            "สวัสดี|ครับ|ยินดี|ต้อนรับ",
            "ร้าน|เปิด|ทุก|วัน |Shop",
            "ខ្ញុំ|ស្រឡាញ់|ភាសាខ្មែរ",
            "ကျွန်တော်|မြန်မာ|စကား",
            "လျှော့|စျေး|ရှိ",
            "စျေး|ကောင်း",
            "ပစ္စည်း|များ",
            "သွား|မယ်",
            "漢\u{1038}|漢\u{301}|漢",
            "a |\u{301}b |\u{1038}b",
            "ສະບາຍດີ|ຕອນເຊົ້າ",
            "😀|“😀”|😀 |👍🏽|👍🏽",
        ] {
            assert_eq!(broken(&rows.replace('|', "")), rows);
        }
    }
}
