use std::ops::Range;

/// U+202F, which many languages write between the digits of a number.
const NARROW_BLANK: char = '\u{202f}';

/// The parts of `text` that get no letter spacing in Chromium, in order: the words in scripts
/// whose letters are joined, with the marks and digits that count to them. Those take the script
/// of what is before them, and at the start that of the first word.
pub(crate) fn joined(text: &str) -> Vec<Range<usize>> {
    let has_joined = |it| it == NARROW_BLANK || joins_letters(it);
    if text.is_ascii() || !text.chars().any(has_joined) {
        return Vec::new();
    }
    let mut scripts = text.char_indices();
    let mut is_joined = scripts
        .find_map(|(at, it)| script_at(text, at, it))
        .unwrap_or(false);
    let mut brackets = Vec::new();
    let mut found: Vec<Range<usize>> = Vec::new();
    for (at, character) in text.char_indices() {
        if matches!(character, ' ' | '\u{a0}') {
            continue;
        }
        if let Some(script) = script_at(text, at, character) {
            is_joined = script;
        } else if let Some(closing) = closing_bracket(character) {
            brackets.push((closing, is_joined));
        } else if let Some(ix) = brackets.iter().rposition(|it| it.0 == character) {
            // Both brackets of a pair are in the same script.
            is_joined = brackets[ix].1;
            brackets.truncate(ix);
        }
        if !is_joined {
            continue;
        }
        let end = at + character.len_utf8();
        match found.last_mut() {
            Some(last) if last.end == at => last.end = end,
            _ => found.push(at..end),
        }
    }
    found
}

/// Whether the byte `at` is in one of these parts.
pub(crate) fn is_in(parts: &[Range<usize>], at: usize) -> bool {
    let next = parts.partition_point(|it| it.end <= at);
    parts.get(next).is_some_and(|it| it.start <= at)
}

/// The same as [`script_of`], but U+202F is in the scripts of the Latin and the Mongolian letters.
/// It is Latin if the nearest letter before or after it is, and else Mongolian.
fn script_at(text: &str, at: usize, it: char) -> Option<bool> {
    if it != NARROW_BLANK {
        return script_of(it);
    }
    let has_script = |it: &char| script_of(*it).is_some();
    let before = text[..at].chars().rfind(has_script);
    let after = text[at..].chars().find(has_script);
    Some(!before.into_iter().chain(after).any(is_latin))
}

/// Whether the letters of the script of a character are joined, or none for a mark or a digit that
/// many scripts share.
fn script_of(it: char) -> Option<bool> {
    let is_joined = joins_letters(it);
    (is_joined || it.is_alphabetic()).then_some(is_joined)
}

/// The characters of Arabic, Syriac, Mandaic, N'Ko, Mongolian, Phags-pa and Hanifi Rohingya.
fn joins_letters(it: char) -> bool {
    matches!(
        it,
        '\u{600}'..='\u{77f}' | '\u{7c0}'..='\u{7ff}' | '\u{840}'..='\u{8ff}'
            | '\u{1800}'..='\u{18af}' | '\u{a840}'..='\u{a877}' | '\u{fb50}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}' | '\u{10d00}'..='\u{10d3f}' | '\u{10ec0}'..='\u{10eff}'
            | '\u{11660}'..='\u{1167f}'
    )
}

fn is_latin(it: char) -> bool {
    it.is_alphabetic()
        && matches!(
            it,
            '\0'..='\u{2af}' | '\u{1e00}'..='\u{1eff}' | '\u{2c60}'..='\u{2c7f}'
                | '\u{a720}'..='\u{a7ff}' | '\u{ab30}'..='\u{ab6f}' | '\u{fb00}'..='\u{fb06}'
                | '\u{ff21}'..='\u{ff5a}'
        )
}

fn closing_bracket(opening: char) -> Option<char> {
    let closing = match opening {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '\u{3008}' => '\u{3009}',
        '\u{300a}' => '\u{300b}',
        '\u{300c}' => '\u{300d}',
        '\u{300e}' => '\u{300f}',
        '\u{3010}' => '\u{3011}',
        '\u{ff08}' => '\u{ff09}',
        _ => return None,
    };
    Some(closing)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each text with `_` for every character that Edge 159 gives no letter spacing.
    #[test]
    fn letters_are_spaced_where_edge_spaces_them() {
        for (text, wanted) in [
            ("ab, (cd)", "ab, (cd)"),
            ("שלום 12", "שלום 12"),
            ("สวัสดี", "สวัสดี"),
            ("سلام سلام", "____ ____"),
            ("سَلام", "_____"),
            ("سلام\u{a0}سلام", "____\u{a0}____"),
            ("سلام\u{a0}\u{a0}12", "____\u{a0}\u{a0}__"),
            ("سلام\n12 ab", "_______ ab"),
            ("12 سلام", "__ ____"),
            ("!!سلام", "______"),
            ("ab 12 سلام", "ab 12 ____"),
            ("ab, سلام", "ab, ____"),
            ("سلام, 12 ab", "_____ __ ab"),
            ("سلام - ab", "____ _ ab"),
            ("سلام 👍 ab", "____ _ ab"),
            ("سلام 漢。", "____ 漢。"),
            ("سلام שלום!", "____ שלום!"),
            ("ab (سلام) cd", "ab (____) cd"),
            ("(سلام) ab", "______ ab"),
            ("سلام (ab) سلام", "____ _ab_ ____"),
            ("سلام (12) ab", "____ ____ ab"),
            ("a(سلام!)b", "a(_____)b"),
            ("«سلام» ab", "______ ab"),
            ("سلام” ab “سلام”", "_____ ab “_____"),
            ("1، 2", "__ _"),
            ("ab، cd", "ab_ cd"),
            ("ab ـ cd", "ab _ cd"),
            ("ab ١٢ cd", "ab __ cd"),
            ("ܫܠܡܐ ߒߞߏ ᠮᠣᠩ", "____ ___ ___"),
            ("12\u{202f}345", "______"),
            ("12\u{202f}345 ab", "12\u{202f}345 ab"),
            ("ab 12\u{202f}345", "ab 12\u{202f}345"),
            ("цена 12\u{202f}345 руб", "цена 12____ руб"),
            ("цена 12\u{202f}345 ab", "цена 12\u{202f}345 ab"),
            ("é 1\u{202f}2 руб 3\u{202f}4", "é 1\u{202f}2 руб 3__"),
            ("漢\u{202f}1\u{202f}2 ab", "漢\u{202f}1\u{202f}2 ab"),
            ("שלום\u{202f}12", "שלום___"),
            ("سلام\u{202f}12 ab", "____\u{202f}12 ab"),
        ] {
            let parts = joined(text);
            let shown = text.char_indices().map(|(at, it)| match is_in(&parts, at) {
                true => '_',
                false => it,
            });
            assert_eq!(shown.collect::<String>(), wanted, "{text}");
        }
    }
}
