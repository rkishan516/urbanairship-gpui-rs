//! What the character references of HTML stand for.
//!
//! The tables hold the names that texts plausibly use. A browser was asked for every entry.

use std::{collections::HashMap, sync::LazyLock};

/// Names that the browser also takes without the closing semicolon.
const BARE: &str = "quot=\" amp=& lt=< gt=> nbsp=\u{a0} iexcl=¡ cent=¢ pound=£ curren=¤ yen=¥ brvbar=¦ sect=§ \
    uml=¨ copy=© ordf=ª laquo=« not=¬ shy=\u{ad} reg=® macr=¯ deg=° plusmn=± sup2=² sup3=³ \
    acute=´ micro=µ para=¶ middot=· cedil=¸ sup1=¹ ordm=º raquo=» frac14=¼ frac12=½ frac34=¾ \
    iquest=¿ Agrave=À Aacute=Á Acirc=Â Atilde=Ã Auml=Ä Aring=Å AElig=Æ Ccedil=Ç Egrave=È \
    Eacute=É Ecirc=Ê Euml=Ë Igrave=Ì Iacute=Í Icirc=Î Iuml=Ï ETH=Ð Ntilde=Ñ Ograve=Ò Oacute=Ó \
    Ocirc=Ô Otilde=Õ Ouml=Ö times=× Oslash=Ø Ugrave=Ù Uacute=Ú Ucirc=Û Uuml=Ü Yacute=Ý THORN=Þ \
    szlig=ß agrave=à aacute=á acirc=â atilde=ã auml=ä aring=å aelig=æ ccedil=ç egrave=è eacute=é \
    ecirc=ê euml=ë igrave=ì iacute=í icirc=î iuml=ï eth=ð ntilde=ñ ograve=ò oacute=ó ocirc=ô \
    otilde=õ ouml=ö divide=÷ oslash=ø ugrave=ù uacute=ú ucirc=û uuml=ü yacute=ý thorn=þ yuml=ÿ \
    AMP=& LT=< GT=> QUOT=\" COPY=© REG=®";

/// Names that need the closing semicolon.
const CLOSED: &str = "apos=' OElig=Œ oelig=œ Scaron=Š scaron=š Yuml=Ÿ circ=ˆ tilde=˜ ensp=\u{2002} emsp=\u{2003} \
    thinsp=\u{2009} zwnj=\u{200c} zwj=\u{200d} lrm=\u{200e} rlm=\u{200f} ndash=– mdash=— lsquo=‘ \
    rsquo=’ sbquo=‚ ldquo=“ rdquo=” bdquo=„ dagger=† Dagger=‡ permil=‰ lsaquo=‹ rsaquo=› euro=€ \
    fnof=ƒ Alpha=Α Beta=Β Gamma=Γ Delta=Δ Epsilon=Ε Zeta=Ζ Eta=Η Theta=Θ Iota=Ι Kappa=Κ Lambda=Λ \
    Mu=Μ Nu=Ν Xi=Ξ Omicron=Ο Pi=Π Rho=Ρ Sigma=Σ Tau=Τ Upsilon=Υ Phi=Φ Chi=Χ Psi=Ψ Omega=Ω \
    alpha=α beta=β gamma=γ delta=δ epsilon=ε zeta=ζ eta=η theta=θ iota=ι kappa=κ lambda=λ mu=μ \
    nu=ν xi=ξ omicron=ο pi=π rho=ρ sigmaf=ς sigma=σ tau=τ upsilon=υ phi=φ chi=χ psi=ψ omega=ω \
    thetasym=ϑ upsih=ϒ piv=ϖ bull=• hellip=… prime=′ Prime=″ oline=‾ frasl=⁄ weierp=℘ image=ℑ \
    real=ℜ trade=™ alefsym=ℵ larr=← uarr=↑ rarr=→ darr=↓ harr=↔ crarr=↵ lArr=⇐ uArr=⇑ rArr=⇒ \
    dArr=⇓ hArr=⇔ forall=∀ part=∂ exist=∃ empty=∅ nabla=∇ isin=∈ notin=∉ ni=∋ prod=∏ sum=∑ \
    minus=− lowast=∗ radic=√ prop=∝ infin=∞ ang=∠ and=∧ or=∨ cap=∩ cup=∪ int=∫ there4=∴ sim=∼ \
    cong=≅ asymp=≈ ne=≠ equiv=≡ le=≤ ge=≥ sub=⊂ sup=⊃ nsub=⊄ sube=⊆ supe=⊇ oplus=⊕ otimes=⊗ \
    perp=⊥ sdot=⋅ lceil=⌈ rceil=⌉ lfloor=⌊ rfloor=⌋ lang=⟨ rang=⟩ loz=◊ spades=♠ clubs=♣ \
    hearts=♥ diams=♦ Tab=\u{9} NewLine=\u{a} excl=! num=# dollar=$ percnt=% lpar=( rpar=) ast=* \
    plus=+ comma=, period=. sol=/ colon=: semi=; equals== quest=? commat=@ lbrack=[ lsqb=[ \
    bsol=\\ rbrack=] rsqb=] Hat=^ lowbar=_ grave=` lbrace={ lcub={ verbar=| vert=| rbrace=} \
    rcub=} hyphen=‐ dash=‐ numsp=\u{2007} puncsp=\u{2008} hairsp=\u{200a} \
    ZeroWidthSpace=\u{200b} NoBreak=\u{2060} bullet=• mldr=… nldr=‥ horbar=― half=½ frac13=⅓ \
    frac23=⅔ frac15=⅕ frac18=⅛ frac38=⅜ frac58=⅝ frac78=⅞ TRADE=™ check=✓ checkmark=✓ cross=✗ \
    star=☆ starf=★ bigstar=★ phone=☎ female=♀ male=♂ malt=✠ sext=✶ copysr=℗ incare=℅ caret=⁁ \
    centerdot=· div=÷ pm=± PlusMinus=± rightarrow=→ leftarrow=← uparrow=↑ downarrow=↓ \
    leftrightarrow=↔ RightArrow=→ LeftArrow=← UpArrow=↑ DownArrow=↓ Rightarrow=⇒ Leftarrow=⇐ \
    longrightarrow=⟶ longleftarrow=⟵ srarr=→ slarr=← rarrw=↝ map=↦ mapsto=↦ NotEqual=≠ leq=≤ \
    geq=≥ approx=≈ thickapprox=≈ simeq=≃ propto=∝ infintie=⧝ angle=∠ Sqrt=√ Sum=∑ Product=∏ \
    Integral=∫ PartialD=∂ Del=∇ Element=∈ because=∵ therefore=∴ ohm=Ω angst=Å ell=ℓ hbar=ℏ \
    planck=ℏ aleph=ℵ beth=ℶ bigcirc=◯ cir=○ squ=□ square=□ blacksquare=▪ squf=▪ utri=▵ utrif=▴ \
    dtri=▿ dtrif=▾ ltri=◃ ltrif=◂ rtri=▹ rtrif=▸ lozf=⧫ sung=♪ flat=♭ natural=♮ sharp=♯ \
    spadesuit=♠ clubsuit=♣ heartsuit=♥ diamondsuit=♦ OpenCurlyQuote=‘ CloseCurlyQuote=’ \
    OpenCurlyDoubleQuote=“ CloseCurlyDoubleQuote=” rsquor=’ lsquor=‚ rdquor=” ldquor=„ \
    ThinSpace=\u{2009} emsp13=\u{2004} emsp14=\u{2005} MediumSpace=\u{205f}";

/// What the numbers 128 to 159 stand for in a browser, which is not what Unicode has there.
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

struct Names {
    bare: HashMap<&'static str, char>,
    closed: HashMap<&'static str, char>,
    longest_bare: usize,
}

static NAMES: LazyLock<Names> = LazyLock::new(|| {
    let read = |table: &'static str| -> HashMap<&'static str, char> {
        let entries = table.split(' ').filter_map(|entry| {
            let (name, character) = entry.split_once('=')?;
            Some((name, character.chars().next()?))
        });
        entries.collect()
    };
    let bare = read(BARE);
    Names {
        longest_bare: bare.keys().map(|name| name.len()).max().unwrap_or(0),
        closed: read(CLOSED),
        bare,
    }
});

/// Replaces character references as a browser does. What is no reference stays as typed.
///
/// In the value of an attribute, a name without its semicolon stays as typed before `=`, a
/// letter or a digit. That keeps the meaning of an address like `?a=1&copy=2`.
pub(super) fn decode(text: &str, in_attribute: bool) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        decoded.push_str(&rest[..at]);
        rest = &rest[at..];
        match reference(rest, in_attribute) {
            Some((character, length)) => {
                decoded.push(character);
                rest = &rest[length..];
            }
            None => {
                decoded.push('&');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

/// What the reference at the start of `text` stands for, and how long the reference is.
fn reference(text: &str, in_attribute: bool) -> Option<(char, usize)> {
    let after = &text[1..];
    if let Some(number) = after.strip_prefix('#') {
        return numeric(number).map(|(character, length)| (character, length + 2));
    }
    let name_end = after
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(after.len());
    let name = &after[..name_end];
    let names = &*NAMES;
    if after[name_end..].starts_with(';')
        && let Some(character) = names.bare.get(name).or_else(|| names.closed.get(name))
    {
        return Some((*character, name_end + 2));
    }
    // `&copyright` is a copyright sign and `right`.
    let longest = name.len().min(names.longest_bare);
    let (character, length) = (1..=longest)
        .rev()
        .find_map(|length| Some((*names.bare.get(&name[..length])?, length)))?;
    let next = after[length..].chars().next();
    let goes_on = next.is_some_and(|c| c == '=' || c.is_ascii_alphanumeric());
    (!(in_attribute && goes_on)).then_some((character, length + 1))
}

/// Reads what follows `&#`.
fn numeric(text: &str) -> Option<(char, usize)> {
    let (digits, radix, prefix) = match text.strip_prefix(['x', 'X']) {
        Some(hexadecimal) => (hexadecimal, 16, 1),
        None => (text, 10, 0),
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    // A number too long for the type is too large for a character as well.
    let code = u32::from_str_radix(&digits[..end], radix).unwrap_or(u32::MAX);
    let character = match code {
        0x80..=0x9f => WINDOWS_1252[(code - 0x80) as usize],
        _ => char::from_u32(code)
            .filter(|character| *character != '\0')
            .unwrap_or(char::REPLACEMENT_CHARACTER),
    };
    let semicolon = usize::from(digits[end..].starts_with(';'));
    Some((character, prefix + end + semicolon))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(markup: &str) -> String {
        decode(markup, false)
    }

    fn attribute(value: &str) -> String {
        decode(value, true)
    }

    #[test]
    fn reads_names_with_their_semicolon() {
        assert_eq!(
            text(
                "&lt;b&gt; &amp; &quot;x&quot; &apos;y&apos; &copy; &eacute; &euro; &mdash; &hellip; &rarr;"
            ),
            "<b> & \"x\" 'y' © é € — … →"
        );
        assert_eq!(text("a&nbsp;b&ensp;c"), "a\u{a0}b\u{2002}c");
        assert_eq!(text("&notin; &Eacute; &AMP;"), "∉ É &");
    }

    #[test]
    fn reads_the_old_names_without_a_semicolon() {
        assert_eq!(text("&copy 2026, &amp more"), "© 2026, & more");
        assert_eq!(text("&copyright"), "©right");
        assert_eq!(text("&notit;"), "¬it;");
        assert_eq!(text("&region=eu"), "®ion=eu");
        assert_eq!(text("&ampere"), "&ere");
        assert_eq!(text("&notin"), "¬in");
    }

    #[test]
    fn leaves_what_is_no_reference() {
        for typed in [
            "a & b",
            "&;",
            "&#;",
            "&unknown;",
            "&lang=en",
            "&hellip",
            "&#x;",
            "AT&T",
            "&",
            "a&",
        ] {
            assert_eq!(text(typed), typed);
        }
    }

    #[test]
    fn reads_numbers() {
        assert_eq!(text("&#65;&#x42;&#X43;&#x64"), "ABCd");
        assert_eq!(text("&#65 b"), "A b");
        assert_eq!(text("&#128512;&#x1F600;"), "\u{1f600}\u{1f600}");
        assert_eq!(text("&#13;"), "\r");
        assert_eq!(text("&#128;&#150;&#153;&#x99;"), "€–™™");
        assert_eq!(text("&#129;"), "\u{81}");
        for bad in ["&#0;", "&#xD800;", "&#x110000;", "&#99999999999;"] {
            assert_eq!(text(bad), "\u{fffd}", "{bad}");
        }
    }

    #[test]
    fn keeps_the_parameters_of_an_address() {
        assert_eq!(attribute("?a=1&copy=2"), "?a=1&copy=2");
        assert_eq!(attribute("?a&notx"), "?a&notx");
        assert_eq!(attribute("?a=1&copy;=2"), "?a=1©=2");
        assert_eq!(attribute("?a=1&copy"), "?a=1©");
        assert_eq!(attribute("?a&not it"), "?a¬ it");
        assert_eq!(attribute("?a=1&amp;b=2"), "?a=1&b=2");
        assert_eq!(attribute("?a&#38;b"), "?a&b");
    }

    #[test]
    fn every_entry_of_the_tables_is_read() {
        let names = &*NAMES;
        assert_eq!(names.bare.len(), BARE.split(' ').count());
        assert_eq!(names.closed.len(), CLOSED.split(' ').count());
        assert!(
            names
                .bare
                .keys()
                .all(|name| !names.closed.contains_key(name))
        );
    }
}
