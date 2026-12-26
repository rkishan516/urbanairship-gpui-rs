//! Label markdown as styled runs. Many cases come from the Airship Android SDK
//! (Apache-2.0).

use std::time::{Duration, Instant};

use airship_layout::markdown::{Run, RunStyle, parse, plain};

const URL: &str = "https://www.airship.com";

fn text(text: &str) -> Run {
    Run {
        text: text.into(),
        style: RunStyle::default(),
    }
}

fn styled(text: &str, change: impl Fn(&mut RunStyle)) -> Run {
    let mut style = RunStyle::default();
    change(&mut style);
    Run {
        text: text.into(),
        style,
    }
}

fn bold(text: &str) -> Run {
    styled(text, |it| it.bold = true)
}

fn italic(text: &str) -> Run {
    styled(text, |it| it.italic = true)
}

fn linked(text: &str, url: &str) -> Run {
    styled(text, |it| it.link = Some(url.into()))
}

fn colored(text: &str) -> Run {
    styled(text, |it| it.color = Some("brand".into()))
}

/// `shift` and `size` are parts of the label's font size.
fn shifted(text: &str, shift: f64, size: f64) -> Run {
    styled(text, |it| (it.baseline_shift, it.size) = (shift, size))
}

fn assert_literal(sources: &[&str]) {
    for source in sources {
        assert_eq!(parse(source), [text(source)], "{source}");
    }
}

#[test]
fn each_marker_styles_what_it_surrounds() {
    let both = styled("x", |it| (it.bold, it.italic) = (true, true));
    let strike = styled("x", |it| it.strikethrough = true);
    let highlight = styled("x", |it| it.highlight = true);
    for (source, run) in [
        ("**x**", bold("x")),
        ("__x__", bold("x")),
        ("*x*", italic("x")),
        ("_x_", italic("x")),
        ("***x***", both),
        ("~~x~~", strike.clone()),
        ("~x~", strike),
        ("==x==", highlight),
        ("^^x^^", shifted("x", 0.375, 0.75)),
        (",{x},", shifted("x", -0.1875, 0.75)),
        ("[x]{color:brand}", colored("x")),
        ("[x](https://www.airship.com)", linked("x", URL)),
    ] {
        assert_eq!(
            parse(&format!("a {source} b")),
            [text("a "), run, text(" b")],
            "{source}"
        );
    }
}

#[test]
fn styles_nest() {
    assert_eq!(
        parse("**a _b_** ==c **d**=="),
        [
            bold("a "),
            styled("b", |it| (it.bold, it.italic) = (true, true)),
            text(" "),
            styled("c ", |it| it.highlight = true),
            styled("d", |it| (it.highlight, it.bold) = (true, true)),
        ]
    );
    assert_eq!(
        parse("^^a,{b},^^"),
        [shifted("a", 0.375, 0.75), shifted("b", 0.234375, 0.5625)]
    );
}

#[test]
fn a_marker_without_a_partner_stays() {
    assert_literal(&[
        "**unclosed bold",
        "*unclosed",
        "_unclosed",
        "~~unclosed",
        "==unclosed",
        "^^unclosed",
        ",{unclosed",
        "a}, b",
        "2 * 3 * 4",
        "snake_case_name",
        "~~~x~~~",
        "====",
        "[]{color:brand}",
        "[x]{color:not a name}",
    ]);
}

#[test]
fn block_syntax_code_html_and_entities_stay() {
    assert_literal(&[
        "# Heading\n- item\n1. item\n> quote",
        "`code`",
        "<b>x</b>",
        "&amp; &#65;",
        "a\n\n b  c",
        "| a | b |",
    ]);
    assert_eq!(
        parse("`code **x**`"),
        [text("`code "), bold("x"), text("`")]
    );
}

#[test]
fn a_backslash_makes_punctuation_literal() {
    for (source, expected) in [
        (r"\==not highlight==", "==not highlight=="),
        (r"\^^not sup^^", "^^not sup^^"),
        (r"\,{not sub},", ",{not sub},"),
        (r"\*not italic\* \\", r"*not italic* \"),
        (r"\[x]{color:brand}", "[x]{color:brand}"),
        (r"C:\dir", r"C:\dir"),
        ("end\\", "end\\"),
    ] {
        assert_eq!(parse(source), [text(expected)], "{source}");
    }
    assert_eq!(parse(r"**a\=b**"), [bold("a=b")]);
    assert_eq!(parse(r"\[_note_\]"), [text("["), italic("note"), text("]")]);
    assert_eq!(parse(r"[\[tag\]]{color:brand}"), [colored("[tag]")]);
}

#[test]
fn links_carry_the_style_inside_and_around_them() {
    let run = |text: &str, bold, italic| {
        styled(text, |it| {
            it.link = Some(URL.into());
            it.bold = bold;
            it.italic = italic;
        })
    };
    let mut bold_inside = run("bold", true, false);
    bold_inside.style.is_bold_in_link = true;
    assert_eq!(
        parse("[**bold** _it_ in link](https://www.airship.com)"),
        [
            bold_inside,
            run(" ", false, false),
            run("it", false, true),
            run(" in link", false, false),
        ]
    );
    assert_eq!(
        parse("**[bold _it_](https://www.airship.com)** after"),
        [
            run("bold ", true, false),
            run("it", true, true),
            text(" after")
        ]
    );
}

#[test]
fn emphasis_beside_a_link_follows_the_word_rules() {
    assert_eq!(
        parse("foo**[x](https://www.airship.com)**bar"),
        [text("foo**"), linked("x", URL), text("**bar")]
    );
    assert_eq!(
        parse("a *[x](https://www.airship.com)*b"),
        [text("a *"), linked("x", URL), text("*b")]
    );
    assert_eq!(
        parse("[*a.**](https://www.airship.com)"),
        [linked("*a.**", URL)]
    );
}

#[test]
fn link_targets() {
    assert_eq!(
        parse(r#"[two](https://example.com/a_(b) "title") [m](mailto:a@b.co) [r](/docs)"#),
        [
            linked("two", "https://example.com/a_(b)"),
            text(" "),
            linked("m", "mailto:a@b.co"),
            text(" "),
            linked("r", "/docs"),
        ]
    );
    assert_literal(&["[x] (/docs)", "[x](/docs", "[x]", "x](/docs)"]);
}

#[test]
fn a_link_with_a_scheme_that_runs_code_is_text() {
    assert_eq!(parse("[x](javascript:alert)"), [text("x")]);
    assert_eq!(parse("[x](file:///etc/passwd) y"), [text("x y")]);
}

#[test]
fn a_link_without_words_shows_nothing() {
    for source in ["[](https://example.com)", "[](/docs \"title\")"] {
        assert_eq!(parse(source), [], "{source}");
    }
    assert_eq!(parse("a[](https://example.com)b"), [text("ab")]);
    assert_eq!(parse("a[](javascript:alert)b"), [text("ab")]);
    assert_eq!(parse("**a[](/docs)b**"), [bold("ab")]);
}

#[test]
fn a_link_inside_link_text_keeps_its_own_target() {
    assert_eq!(
        parse("[a [b](https://x.com)](https://y.com)"),
        [linked("a ", "https://y.com"), linked("b", "https://x.com")]
    );
    assert_eq!(
        parse("[a [](https://x.com) b](https://y.com)"),
        [linked("a  b", "https://y.com")]
    );
    assert_eq!(parse("[[](https://x.com)](https://y.com)"), []);
    let depth = 2_000;
    let source = format!(
        "{}[b](https://x.com){}",
        "[a ".repeat(depth),
        "](/y)".repeat(depth)
    );
    assert!(parse(&source).contains(&linked("b", "https://x.com")));
}

#[test]
fn a_color_never_reaches_a_link() {
    assert_eq!(
        parse("[[link](https://www.airship.com) in color]{color:brand}"),
        [linked("link", URL), colored(" in color")]
    );
    assert_eq!(
        parse("[[colored]{color:brand} in link](https://www.airship.com)"),
        [linked("colored in link", URL)]
    );
}

#[test]
fn plain_addresses_become_links() {
    assert_eq!(
        parse("see https://www.airship.com/?a=1&b=2_c_d."),
        [
            text("see "),
            linked(
                "https://www.airship.com/?a=1&b=2_c_d",
                "https://www.airship.com/?a=1&b=2_c_d"
            ),
            text("."),
        ]
    );
    assert_eq!(
        parse("(www.airship.com) ==http://a.co=="),
        [
            text("("),
            linked("www.airship.com", "http://www.airship.com"),
            text(") "),
            styled("http://a.co", |it| {
                it.link = Some("http://a.co".into());
                it.highlight = true;
            }),
        ]
    );
    assert_eq!(
        parse("[www.airship.com](https://www.airship.com)"),
        [linked("www.airship.com", URL)]
    );
    assert_literal(&["https://", "http://nodot", "www.", "xhttps://a.co", "how"]);
}

#[test]
fn e_mail_addresses_become_links() {
    let mail = |address: &str| linked(address, &format!("mailto:{address}"));
    for (before, address, after) in [
        ("Write to ", "help@example.com", " today."),
        ("", "a.b+c-d_e@mail.example.co.uk", ", now"),
        ("see:", "help@example.com", "."),
        ("(", "help@example.com", ")"),
        ("\u{e9}", "help@example.com", "/path"),
        ("a@", "b@example.com", ""),
        ("", "help@-exam_ple.com", "?subject=x"),
        ("<", "help@example.com", ">"),
        ("", "help@example.co", "m-"),
        ("", "_help@example.co", "m_"),
        ("[see ", "help@example.com", "]"),
    ] {
        let mut runs = vec![text(before), mail(address), text(after)];
        runs.retain(|run| !run.text.is_empty());
        assert_eq!(parse(&format!("{before}{address}{after}")), runs);
    }
    let italic = Run {
        style: RunStyle {
            italic: true,
            ..mail("help@example.com").style
        },
        ..mail("help@example.com")
    };
    assert_eq!(parse("*help@example.com*"), [italic]);
    assert_eq!(
        parse("[help@example.com](https://www.airship.com)"),
        [linked("help@example.com", URL)]
    );
    assert_literal(&["x@y z", "help@@example.com", "help@example..com", "a@b.c_"]);
}

#[test]
fn text_beyond_ascii_survives() {
    assert_eq!(
        parse("\u{e000} **\u{4f60}\u{597d}** \u{fc}"),
        [text("\u{e000} "), bold("\u{4f60}\u{597d}"), text(" \u{fc}")]
    );
}

#[test]
fn plain_text_is_one_run_and_empty_text_is_none() {
    assert_eq!(plain("**x**"), [text("**x**")]);
    assert_eq!(plain(""), []);
    assert_eq!(parse(""), []);
}

#[test]
fn a_long_text_full_of_markers_is_read_fast() {
    // Took minutes when every marker looked at all the ones before it.
    let start = Instant::now();
    let nested = format!("{}x{}", "*a ".repeat(40_000), " a*".repeat(40_000));
    assert_eq!(parse(&nested).len(), 1);
    for unit in ["a* ", "~~a", "[a](b "] {
        assert!(!parse(&unit.repeat(20_000)).is_empty());
    }
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn an_address_without_an_end_is_no_link() {
    let long = "a".repeat(5000);
    assert_literal(&[
        &format!("https://a.co/{long}"),
        &format!("[a](https://a.co/{long})"),
    ]);
}

#[test]
fn markers_that_never_close_do_not_stop_a_later_link() {
    let open = "[".repeat(100);
    assert_eq!(
        parse(&format!("{open}[a](https://www.airship.com)")),
        [text(&open), linked("a", URL)]
    );
}

#[test]
fn a_tab_at_the_start_of_a_line_is_four_spaces() {
    for (source, shown) in [
        ("\tx", "    x"),
        ("\t\tx", "        x"),
        (" \tx", "     x"),
        ("\t x", "     x"),
        ("a\n\tx", "a\n    x"),
        ("a\r\n\tx\ry", "a\n    x\ny"),
        ("a\n\t\nb", "a\n    \nb"),
        ("\t- x\n\t1. y", "    - x\n    1. y"),
        ("**\tx**", "**\tx**"),
        ("a\tb \t", "a\tb \t"),
        ("\u{a0}\tx", "\u{a0}\tx"),
        ("x **\n\ty** \tz", "x **\n    y** \tz"),
        // Only the first run of tabs counts, after spaces alone.
        (" \t\tx", "         x"),
        ("\t \tx", "     \tx"),
        ("  \t\t \t x", "           \t x"),
        ("\t\u{a0}\tx", "    \u{a0}\tx"),
        ("\u{feff}\tx", "\u{feff}\tx"),
        ("a\u{b}\tx", "a\u{b}\tx"),
        ("a\u{85}\tx", "a\u{85}\tx"),
        ("a\u{2028}\tx", "a\u{2028}    x"),
        ("a\u{2029} \t \tx", "a\u{2029}      \tx"),
    ] {
        assert_eq!(parse(source), [text(shown)], "{source:?}");
    }
    assert_eq!(parse("\t**x**"), [text("    "), bold("x")]);
    assert_eq!(parse("**a\n\tx**"), [bold("a\n    x")]);
    assert_eq!(plain("\tx"), [text("\tx")]);
}

#[test]
fn text_knows_whether_it_is_bold_inside_of_its_link() {
    let marks = |source| {
        let runs = parse(source).into_iter();
        let marks = runs.map(|run| (run.style.bold, run.style.is_bold_in_link));
        marks.collect::<Vec<_>>()
    };
    assert_eq!(marks("[**a**](https://a.example)"), [(true, true)]);
    assert_eq!(marks("**[a](https://a.example)**"), [(true, false)]);
    assert_eq!(
        marks("[a **b**](https://a.example)"),
        [(false, false), (true, true)]
    );
    assert_eq!(marks("**https://a.example**"), [(true, false)]);
    assert_eq!(marks("**a**"), [(true, false)]);
}
