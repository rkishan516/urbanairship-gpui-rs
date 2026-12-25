use airship_webview::{Scope, UrlAllowList};

fn list(patterns: &[&str]) -> UrlAllowList {
    patterns
        .iter()
        .fold(UrlAllowList::empty(), |list, pattern| {
            list.allow(pattern).expect("a valid pattern")
        })
}

fn opens(list: &UrlAllowList, url: &str) -> bool {
    list.is_allowed(url, Scope::OpenUrl)
}

fn bridges(list: &UrlAllowList, url: &str) -> bool {
    list.is_allowed(url, Scope::JavascriptInterface)
}

#[test]
fn an_empty_list_allows_nothing() {
    let list = UrlAllowList::empty();

    assert!(!opens(&list, "https://example.com/"));
    assert!(!bridges(&list, "https://example.com/"));
}

#[test]
fn the_default_list_loads_every_page_and_gives_the_bridge_to_airship_hosts_only() {
    let list = UrlAllowList::default();

    assert!(opens(&list, "https://example.com/page"));
    assert!(opens(
        &list,
        "https://dl.urbanairship.com/binary/public/abc/page.html"
    ));
    assert!(!bridges(&list, "https://example.com/page"));
    assert!(bridges(
        &list,
        "https://dl.urbanairship.com/binary/public/abc/page.html"
    ));
    assert!(bridges(&list, "https://www.airship.com/"));
    assert!(bridges(&list, "https://airship.com"));
    assert!(bridges(&list, "https://dl.asnapieu.com/x"));
    assert!(!bridges(&list, "http://dl.urbanairship.com/page.html"));
}

#[test]
fn a_star_allows_every_address() {
    let list = list(&["*"]);

    assert!(opens(&list, "https://example.com/a?b=c"));
    assert!(opens(&list, "mailto:someone@example.com"));
    assert!(opens(&list, "file:///C:/pages/a.html"));
    assert!(bridges(&list, "https://example.com/"));
}

#[test]
fn a_pattern_without_a_path_allows_every_path_of_the_host() {
    let list = list(&["https://example.com"]);

    assert!(opens(&list, "https://example.com"));
    assert!(opens(&list, "https://example.com/"));
    assert!(opens(&list, "https://example.com/a/b.html?c=d#e"));
    assert!(!opens(&list, "http://example.com/"));
    assert!(!opens(&list, "https://www.example.com/"));
    assert!(!opens(&list, "https://example.com.evil.test/"));
}

#[test]
fn a_host_that_starts_with_star_dot_allows_the_domain_and_what_is_below_it() {
    let list = list(&["https://*.example.com"]);

    assert!(opens(&list, "https://example.com/"));
    assert!(opens(&list, "https://www.example.com/"));
    assert!(opens(&list, "https://a.b.example.com/"));
    assert!(!opens(&list, "https://badexample.com/"));
    assert!(!opens(&list, "https://example.com.evil.test/"));
}

#[test]
fn a_star_in_the_scheme_stands_for_any_run_of_characters() {
    let any = list(&["*://example.com"]);
    let both = list(&["http*://example.com"]);

    assert!(opens(&any, "https://example.com/"));
    assert!(opens(&any, "ftp://example.com/"));
    assert!(opens(&both, "http://example.com/"));
    assert!(opens(&both, "https://example.com/"));
    assert!(!opens(&both, "ftp://example.com/"));
}

#[test]
fn a_star_in_the_path_stands_for_any_run_of_characters() {
    let list = list(&["https://example.com/pages/*.html"]);

    assert!(opens(&list, "https://example.com/pages/a.html"));
    assert!(opens(&list, "https://example.com/pages/more/b.html"));
    assert!(opens(
        &list,
        "https://example.com/pages/a.html?from=message"
    ));
    assert!(!opens(&list, "https://example.com/pages/a.htm"));
    assert!(!opens(&list, "https://example.com/other/a.html"));
}

#[test]
fn a_path_cannot_be_left_through_dot_segments() {
    let list = list(&["https://example.com/public/*"]);

    assert!(opens(&list, "https://example.com/public/a.html"));
    assert!(!opens(
        &list,
        "https://example.com/public/../private/a.html"
    ));
    assert!(!opens(
        &list,
        "https://example.com/public/%2e%2e/private/a.html"
    ));
}

#[test]
fn the_host_is_what_the_browser_would_connect_to() {
    let list = list(&["https://example.com"]);

    assert!(opens(&list, "HTTPS://EXAMPLE.COM/"));
    assert!(opens(&list, "https://user@example.com/"));
    assert!(!opens(&list, "https://example.com@evil.test/"));
    assert!(!opens(&list, "https://evil.test\\@example.com/"));
    assert!(!opens(&list, "https://evil.test/https://example.com/"));
}

#[test]
fn a_pattern_without_a_port_allows_every_port_and_one_with_a_port_only_that_one() {
    let any = list(&["http://127.0.0.1"]);
    let one = list(&["http://127.0.0.1:8080"]);

    assert!(opens(&any, "http://127.0.0.1/"));
    assert!(opens(&any, "http://127.0.0.1:8080/"));
    assert!(opens(&one, "http://127.0.0.1:8080/"));
    assert!(!opens(&one, "http://127.0.0.1:9090/"));
    assert!(!opens(&one, "http://127.0.0.1/"));
}

#[test]
fn a_scheme_alone_allows_addresses_without_a_host() {
    let list = list(&["mailto:"]);

    assert!(opens(&list, "mailto:someone@example.com"));
    assert!(!opens(&list, "tel:5551234"));
}

#[test]
fn file_patterns_can_be_written_with_one_or_three_slashes() {
    let one = list(&["file:/pages/*"]);
    let three = list(&["file:///pages/*"]);

    assert!(opens(&one, "file:///pages/a.html"));
    assert!(opens(&three, "file:///pages/a.html"));
    assert!(!opens(&three, "file:///other/a.html"));
}

#[test]
fn an_entry_for_one_scope_does_not_allow_the_other() {
    let list = UrlAllowList::empty()
        .allow_open_url("https://pages.example.com")
        .and_then(|list| list.allow_javascript_interface("https://bridge.example.com"))
        .expect("valid patterns");

    assert!(opens(&list, "https://pages.example.com/"));
    assert!(!bridges(&list, "https://pages.example.com/"));
    assert!(bridges(&list, "https://bridge.example.com/"));
    assert!(!opens(&list, "https://bridge.example.com/"));
}

#[test]
fn what_is_not_an_address_is_not_allowed() {
    let list = list(&["*"]);

    assert!(!opens(&list, ""));
    assert!(!opens(&list, "not an address"));
    assert!(!opens(&list, "/relative/path"));
}

#[test]
fn patterns_that_cannot_work_are_refused() {
    for pattern in [
        "",
        "example.com",
        "https://exa*mple.com",
        "https://*example.com",
        "https://example.com/a b",
        "://example.com",
        "https://user@example.com",
        "https://example.com:port",
        "https://example.com/a?b=c",
    ] {
        let refused = UrlAllowList::empty().allow(pattern);

        assert!(refused.is_err(), "{pattern:?} was accepted");
    }
}

#[test]
fn a_refused_pattern_says_which_one_it_was() {
    let error = UrlAllowList::empty()
        .allow("https://exa*mple.com")
        .expect_err("a star inside a host name");

    assert!(error.to_string().contains("https://exa*mple.com"));
}
