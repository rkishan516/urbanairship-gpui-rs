//! Cases marked (Android) come from ValueMatcherTest, JsonMatcherTest and JsonPredicateTest in the
//! Airship Android SDK (Apache-2.0).

use airship_audience::JsonPredicate;
use serde_json::{Value, json};

fn matches(predicate: &Value, value: &Value) -> bool {
    JsonPredicate::parse(predicate)
        .expect("predicate parses")
        .matches(value)
}

/// `value` against a bare value matcher, case sensitive and then not.
fn matches_value(matcher: &Value, value: &Value) -> (bool, bool) {
    (
        matches(&json!({ "value": matcher }), value),
        matches(&json!({ "value": matcher, "ignore_case": true }), value),
    )
}

const BOTH: (bool, bool) = (true, true);
const NEITHER: (bool, bool) = (false, false);
const IGNORING_CASE: (bool, bool) = (false, true);

/// (Android)
#[test]
fn equals_is_deep() {
    let list = json!({ "equals": ["first-value", "second-value", null] });
    let map = json!({ "equals": { "null-key": null, "some-key": "some-value" } });
    for (matcher, value, expected) in [
        (json!({ "equals": 5 }), json!(5), BOTH),
        (json!({ "equals": 5 }), json!(5.0), BOTH),
        (json!({ "equals": 5 }), json!(6), NEITHER),
        (json!({ "equals": 5 }), json!("5"), NEITHER),
        (json!({ "equals": true }), json!(true), BOTH),
        (json!({ "equals": true }), json!(false), NEITHER),
        (json!({ "equals": "test" }), json!("TEST"), IGNORING_CASE),
        (json!({ "equals": "i" }), json!("İ"), IGNORING_CASE),
        (
            list.clone(),
            json!(["first-value", "second-value", null]),
            BOTH,
        ),
        (
            list.clone(),
            json!(["FIRST-value", "Second-Value", null]),
            IGNORING_CASE,
        ),
        (list, json!(["first-value", "second-value"]), NEITHER),
        (
            map.clone(),
            json!({ "some-key": "some-value", "null-key": null }),
            BOTH,
        ),
        (
            map.clone(),
            json!({ "some-key": "SOME-value", "null-key": null }),
            IGNORING_CASE,
        ),
        (
            map,
            json!({ "some-key": "some-value", "other": null }),
            NEITHER,
        ),
    ] {
        assert_eq!(
            matches_value(&matcher, &value),
            expected,
            "{matcher} {value}"
        );
    }
}

/// (Android)
#[test]
fn strings() {
    for (matcher, value, expected) in [
        (json!({ "string_begins": "foo" }), json!("foobar"), BOTH),
        (
            json!({ "string_begins": "foo" }),
            json!("FOOBAR"),
            IGNORING_CASE,
        ),
        (json!({ "string_begins": "foo" }), json!("barfoo"), NEITHER),
        (
            json!({ "string_begins": "i" }),
            json!("İfoo"),
            IGNORING_CASE,
        ),
        (json!({ "string_ends": "bar" }), json!("foobar"), BOTH),
        (json!({ "string_ends": "i" }), json!("fooİ"), IGNORING_CASE),
        (json!({ "string_ends": "bar" }), json!("barfoo"), NEITHER),
        (json!({ "string_contains": "oob" }), json!("foobar"), BOTH),
        (
            json!({ "string_contains": "iẞAR" }),
            json!("FOOİẞAR"),
            IGNORING_CASE,
        ),
        (
            json!({ "string_contains": "oob" }),
            json!(["foobar"]),
            NEITHER,
        ),
    ] {
        assert_eq!(
            matches_value(&matcher, &value),
            expected,
            "{matcher} {value}"
        );
    }
}

#[test]
fn ignoring_case_also_ignores_accents() {
    let matcher = json!({ "equals": "Café" });
    assert_eq!(matches_value(&matcher, &json!("CAFE")), IGNORING_CASE);
}

/// (Android)
#[test]
fn number_ranges_are_inclusive() {
    let range = json!({ "at_least": 5, "at_most": 7 });
    for (value, expected) in [
        (json!(5), BOTH),
        (json!(6.5), BOTH),
        (json!(7.0), BOTH),
        (json!(4), NEITHER),
        (json!(7.1), NEITHER),
        (json!("6"), NEITHER),
        (Value::Null, NEITHER),
    ] {
        assert_eq!(matches_value(&range, &value), expected, "{value}");
    }
    assert_eq!(matches_value(&json!({ "at_most": 7 }), &json!(-1)), BOTH);
}

#[test]
fn presence_treats_null_as_absent() {
    let present = json!({ "key": "a", "value": { "is_present": true } });
    let absent = json!({ "key": "a", "value": { "is_present": false } });
    for (value, expected) in [
        (json!({ "a": 0 }), true),
        (json!({ "a": null }), false),
        (json!({}), false),
        (json!("a"), false),
    ] {
        assert_eq!(matches(&present, &value), expected, "{value}");
        assert_eq!(matches(&absent, &value), !expected, "{value}");
    }
}

#[test]
fn versions_only_match_strings() {
    for key in ["version_matches", "version"] {
        let matcher = json!({ key: "1.+" });
        assert_eq!(matches_value(&matcher, &json!("1.2.4")), BOTH);
        assert_eq!(matches_value(&matcher, &json!("2.0.0")), NEITHER);
        assert_eq!(matches_value(&matcher, &json!(1.2)), NEITHER);
    }
}

/// (Android)
#[test]
fn arrays() {
    let bingo = json!({ "value": { "equals": "bingo" } });
    let words = json!(["that's", "a", "bingo"]);
    for (index, expected) in [
        (Value::Null, BOTH),
        (json!(2), BOTH),
        (json!(1), NEITHER),
        (json!(-1), NEITHER),
        (json!(50), NEITHER),
    ] {
        let matcher = json!({ "array_contains": bingo, "index": index });
        assert_eq!(matches_value(&matcher, &words), expected, "{index}");
    }
    let three = json!({ "array_length": { "value": { "equals": 3 } } });
    assert_eq!(matches_value(&three, &words), BOTH);
    assert_eq!(matches_value(&three, &json!(["a"])), NEITHER);
    assert_eq!(matches_value(&three, &json!("abc")), NEITHER);
}

/// (Android)
#[test]
fn length_wins_over_contains() {
    let predicate = json!({ "value": {
        "array_contains": { "value": { "equals": 2 } },
        "array_length": { "value": { "equals": 1 } },
    }});
    assert!(matches(&predicate, &json!([2])));
    assert!(!matches(&predicate, &json!([0, 1, 2])));
}

#[test]
fn paths_join_scope_and_key() {
    let event = json!({ "properties": { "inner": { "key": "value" }, "items": [{ "id": 7 }] } });
    let value = json!({ "equals": "value" });
    for (predicate, expected) in [
        (
            json!({ "scope": ["properties", "inner"], "key": "key", "value": value }),
            true,
        ),
        (
            json!({ "scope": ["properties", "inner", "key"], "value": value }),
            true,
        ),
        (
            json!({ "scope": "properties", "key": "key", "value": value }),
            false,
        ),
        (
            json!({ "scope": ["properties", "items", "0"], "key": "id", "value": { "equals": 7 } }),
            true,
        ),
    ] {
        assert_eq!(matches(&predicate, &event), expected, "{predicate}");
    }
}

/// (Android)
#[test]
fn boolean_operators() {
    let legs = json!({ "key": "legs", "value": { "equals": 4 } });
    let name = json!({ "key": "name", "value": { "equals": "mittens" } });
    let cat = json!({ "legs": 4, "name": "paws" });
    for (predicate, expected) in [
        (json!({ "and": [legs, name] }), false),
        (json!({ "or": [legs, name] }), true),
        (json!({ "not": legs }), false),
        (json!({ "not": [name] }), true),
        (json!({ "and": [legs, { "not": name }] }), true),
        (
            json!({ "or": [{ "and": [legs, name] }, { "not": [legs] }] }),
            false,
        ),
    ] {
        assert_eq!(matches(&predicate, &cat), expected, "{predicate}");
    }
}

#[test]
fn malformed_predicates_are_errors() {
    for json in [
        json!("not valid"),
        json!({}),
        json!({ "key": "value" }),
        json!({ "value": {} }),
        json!({ "value": { "sounds_like": "x" } }),
        json!({ "value": { "at_least": "5" } }),
        json!({ "value": { "version_matches": "[1.0" } }),
        json!({ "scope": 5, "value": { "is_present": true } }),
        json!({ "not": [] }),
        json!({ "and": { "value": { "is_present": true } } }),
        json!({ "or": [{ "value": { "is_present": true } }, 5] }),
    ] {
        assert!(JsonPredicate::parse(&json).is_err(), "{json}");
        assert!(serde_json::from_value::<JsonPredicate>(json).is_err());
    }
}
