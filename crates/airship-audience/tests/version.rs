use std::cmp::Ordering;

use airship_audience::{VersionMatcher, compare_versions};

/// Constraint, versions it matches, versions it does not.
///
/// From IvyVersionMatcherTest in the Airship Android SDK (Apache-2.0).
const CASES: &[(&str, &[&str], &[&str])] = &[
    (
        "[1.22.6.189,)",
        &["1.22.6", "1.22.6.189", "1.22.6.188", "1.22.7"],
        &["1.22.5"],
    ),
    (
        "[ 1.2 , 2.0 ]",
        &["1.2", "1.2.0", "1.2.1", "2.0", "2.0.0"],
        &["1.1", "1.1.0", "2.0.1", "2.1"],
    ),
    (
        "1.0",
        &[
            "1.0",
            "1.0-SNAPSHOT",
            "1.0-alpha",
            "1.0-beta",
            "1.0-rc",
            "1.0-rc1",
            " 1.0",
            "1.0 ",
            " 1.0 ",
        ],
        &[],
    ),
    (
        "1",
        &["1", "1-SNAPSHOT"],
        &[" 0.9", "1.1 ", " 2.0", " 2.0 "],
    ),
    (
        " 1.0",
        &["1.0", " 1.0", "1.0 ", " 1.0 ", "1.0-alpha ", " 1.0-beta"],
        &[" 0.9", "1.1 ", " 2.0", " 2.0 "],
    ),
    (
        "1.0   ",
        &["1.0", " 1.0", "1.0 ", " 1.0 ", " 1.0-rc01 "],
        &[" 0.9", "1.1 ", " 2.0", " 2.0 "],
    ),
    (
        " 1.0 ",
        &["1.0", " 1.0", "1.0 ", " 1.0 ", " 1.0-SNAPSHOT"],
        &[" 0.9", "1.1 ", " 2.0", " 2.0 "],
    ),
    (
        "1.0.+",
        &["1.0.1", "1.0.5", "1.0.a", "1.0.0-SNAPSHOT"],
        &["1", "1.0", "1.01", "1.11", "2", "1.0-SNAPSHOT", "1.1-beta"],
    ),
    (
        "1.0+",
        &["1.0", "1.0-alpha", "1.0.1", "1.00", "1.01", "1.01-beta"],
        &["1", "1.11", "2", "2-SNAPSHOT"],
    ),
    (
        " 1.0+",
        &["1.0", "1.0-alpha", "1.0.1", "1.00", "1.01", "1.01-beta"],
        &["1", "1.11", "2", "2-SNAPSHOT"],
    ),
    (
        "1.0+ ",
        &["1.0", "1.0-alpha", "1.0.1", "1.00", "1.01", "1.01-beta"],
        &["1", "1.11", "2", "2-SNAPSHOT"],
    ),
    (
        " 1.0+  ",
        &["1.0", "1.0-alpha", "1.0.1", "1.00", "1.01", "1.01-beta"],
        &["1", "1.11", "2", "2-SNAPSHOT"],
    ),
    (
        "+",
        &[
            "1.0",
            "1.0.1",
            "1.00",
            "1.01",
            "1",
            "1.11",
            "2",
            "1.0-alpha",
            "2.2.2-beta",
            "2-SNAPSHOT",
        ],
        &[],
    ),
    (
        "[1.0, 2.0]",
        &[
            "1.0",
            "1.0.1",
            "1.5",
            "1.9.9",
            "2.0",
            "1.0-SNAPSHOT",
            "1.9.9-rc1",
            "2.0-beta",
        ],
        &["0.0", "0.9.9", "2.0.1", "3.0", "3.0-alpha"],
    ),
    (
        "[1.0 ,2.0[",
        &["1.0", "1.0.1", "1.5", "1.9.9", "1.0-SNAPSHOT", "1.9.9-rc1"],
        &[
            "0.0",
            "0.9.9",
            "2.0",
            "2.0.1",
            "3.0",
            "2.0-beta",
            "3.0-alpha",
        ],
    ),
    (
        "]1.0 , 2.0]",
        &["1.0.1", "1.5", "1.9.9", "2.0", "1.0.1-beta", "2.0-beta"],
        &["0.0", "0.9.9", "1.0", "2.0.1", "3.0", "1.0-SNAPSHOT"],
    ),
    (
        "] 1.0,2.0[",
        &["1.0.1", "1.5", "1.9.9", "1.0.1-beta"],
        &[
            "0.0",
            "0.9.9",
            "1.0",
            "2.0",
            "2.0.1",
            "3.0",
            "2.0-beta",
            "3.0-SNAPSHOT",
        ],
    ),
    (
        "[1.0, )",
        &[
            "1.0",
            "1.0.1",
            "1.5",
            "1.9.9",
            "2.0",
            "2.0.1",
            "3.0",
            "999.999.999",
            "3.0-SNAPSHOT",
        ],
        &["0.0", "0.9.9", "0.1-rc3"],
    ),
    (
        "]1.0,) ",
        &[
            "1.0.1",
            "1.5",
            "1.9.9",
            "2.0",
            "2.0.1",
            "3.0",
            "999.999.999",
            "2.0-alpha01",
        ],
        &["0.0", "0.9.9", "1.0", "1.0-alpha01"],
    ),
    (
        " (,2.0]",
        &[
            "0.0",
            "0.9.9",
            "1.0",
            "1.0.1",
            "1.5",
            "1.9.9",
            "2.0",
            "2.0-beta3",
        ],
        &["2.0.1", "3.0", "999.999.999", "3.0-alpha01"],
    ),
    (
        " ( , 2.0 [ ",
        &["0.0", "0.9.9", "1.0", "1.0.1", "1.5", "1.9.9", "1.1-rc1"],
        &["2.0", "2.0.1", "3.0", "999.999.999", "3.0-beta33"],
    ),
    (
        "1.0-beta",
        &[
            "1.0-SNAPSHOT",
            "1.0-alpha",
            "1.0-alpha01",
            "1.0-beta",
            "1.0-beta01",
            "1.0-rc",
            "1.0-rc1",
            "1.0",
        ],
        &[
            "1.0.0-SNAPSHOT",
            "1.0.0-alpha",
            "1.0.0-alpha01",
            "1.0.0-beta",
            "1.0.0-beta01",
            "1.0.0-rc",
            "1.0.0-rc1",
            "1.0.0",
        ],
    ),
    (
        "[1.0-alpha, 2.0-alpha01]",
        &[
            "1.0",
            "1.0-SNAPSHOT",
            "1.0.1",
            "1.5",
            "1.9.9",
            "1.9.9-rc1",
            "2.0-beta",
            "2.0",
        ],
        &["0.0", "0.9.9", "2.0.1", "3.0", "3.0-alpha"],
    ),
    (
        "]17.0.0-beta,)",
        &[
            "17.0.1",
            "17.0.1-SNAPSHOT",
            "17.0.1-alpha",
            "17.0.1-beta",
            "17.0.1-rc",
            "18.0.0",
            "18.0.0-SNAPSHOT",
            "18.0.0-alpha",
            "18.0.0-beta",
            "999.999.999",
            "999.999.999-rc",
        ],
        &[
            "17.0.0",
            "17.0.0-SNAPSHOT",
            "17.0.0-alpha",
            "17.0.0-beta",
            "17.0.0-rc",
        ],
    ),
    (
        "1.0-rc1+",
        &["1.0", "1.0-alpha", "1.0.1", "1.00", "1.01", "1.01-beta"],
        &["1", "1.11", "2", "2-SNAPSHOT"],
    ),
];

#[test]
fn constraints() {
    for (constraint, matching, others) in CASES {
        let matcher = VersionMatcher::parse(constraint).unwrap();
        for version in *matching {
            assert!(matcher.matches(version), "{constraint} matches {version}");
        }
        for version in *others {
            assert!(!matcher.matches(version), "{constraint} excludes {version}");
        }
    }
}

#[test]
fn malformed_constraints_are_errors() {
    for constraint in [
        "",
        "1.a",
        "(1.0,2.0]",
        "[1.0,2.0)",
        "),2.0]",
        "[1.0,2.0(",
        "[1.0]",
        "[",
        "[a,b]",
        "[1,2,3]",
        "é,é",
    ] {
        assert!(VersionMatcher::parse(constraint).is_err(), "{constraint:?}");
    }
}

#[test]
fn versions_that_are_not_numeric_are_outside_every_range() {
    let any_range = VersionMatcher::parse("[0,)").unwrap();
    assert!(!any_range.matches("nightly"));
    assert!(!any_range.matches("99999999999999999999999"));
}

#[test]
fn ordering() {
    assert_eq!(compare_versions("1.10", "1.9.9"), Some(Ordering::Greater));
    assert_eq!(compare_versions("2-beta", "2.0.0"), Some(Ordering::Equal));
    assert_eq!(compare_versions("1.2", "1.2.1"), Some(Ordering::Less));
    assert_eq!(compare_versions("latest", "1"), None);
}
