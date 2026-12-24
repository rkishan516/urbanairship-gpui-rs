//! Cases from the Airship Android SDK (Apache-2.0).

use serde_json::{Value, json};

use super::*;

const SECOND: i64 = 1;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// Walks a window through time.
struct Walk {
    window: ExecutionWindow,
    now: i64,
}

impl Walk {
    fn new(window: Value, start: &str) -> Self {
        Self {
            window: serde_json::from_value(window).unwrap(),
            now: DateTime::parse_from_rfc3339(start).unwrap().timestamp(),
        }
    }

    fn after(mut self, seconds: i64) -> Self {
        self.now += seconds;
        self
    }

    #[track_caller]
    fn is(self, expected: Availability) -> Self {
        let actual = self.window.availability(self.now * 1000).unwrap();
        assert_eq!(actual, expected);
        self
    }

    #[track_caller]
    fn open(self) -> Self {
        self.is(Availability::Now)
    }

    #[track_caller]
    fn shut_for(self, seconds: i64) -> Self {
        self.is(Availability::After(Duration::from_secs(seconds as u64)))
    }
}

/// A Monday.
const JAN_1: &str = "2024-01-01T00:00:00Z";
/// A Wednesday, day 4 of its week.
const JAN_3: &str = "2024-01-03T00:00:00Z";

fn hours(start: u32, end: u32) -> Value {
    json!({"start_hour": start, "end_hour": end})
}

fn offset(seconds: i64) -> Value {
    json!({"type": "identifiers", "identifiers": [], "fallback_seconds_from_utc": seconds})
}

fn daily(start: u32, end: u32) -> Value {
    json!({"type": "daily", "time_range": hours(start, end), "time_zone": {"type": "utc"}})
}

fn weekly(days: &[u32]) -> Value {
    json!({"type": "weekly", "days_of_week": days, "time_zone": {"type": "utc"}})
}

fn monthly(months: &[u32], days: &[u32]) -> Value {
    json!({"type": "monthly", "months": months, "days_of_month": days, "time_zone": {"type": "utc"}})
}

fn with(mut rule: Value, key: &str, value: Value) -> Value {
    rule[key] = value;
    rule
}

fn include(rule: Value) -> Value {
    json!({"include": [rule]})
}

fn exclude(rule: Value) -> Value {
    json!({"exclude": [rule]})
}

#[test]
fn an_empty_window_is_always_open() {
    Walk::new(json!({}), JAN_1).open();
}

#[test]
fn daily_hours() {
    Walk::new(include(daily(3, 4)), JAN_1)
        .shut_for(3 * HOUR)
        .after(3 * HOUR)
        .open()
        .after(HOUR)
        .shut_for(23 * HOUR);
    Walk::new(include(daily(0, 0)), JAN_1)
        .open()
        .after(SECOND)
        .shut_for(DAY - SECOND)
        .after(-2 * SECOND)
        .shut_for(SECOND);
}

#[test]
fn excluded_hours() {
    Walk::new(exclude(daily(0, 0)), JAN_1)
        .shut_for(SECOND)
        .after(SECOND)
        .open()
        .after(-2 * SECOND)
        .open();
    Walk::new(exclude(daily(3, 0)), JAN_1)
        .open()
        .after(3 * HOUR)
        .shut_for(21 * HOUR)
        .after(21 * HOUR)
        .open();
    Walk::new(exclude(daily(23, 1)), JAN_1)
        .after(23 * HOUR)
        .shut_for(2 * HOUR)
        .after(HOUR)
        .shut_for(HOUR)
        .after(HOUR)
        .open();
    let both = json!({"include": [daily(3, 0)], "exclude": [daily(3, 0)]});
    Walk::new(both, JAN_1).after(3 * HOUR).shut_for(21 * HOUR);
}

#[test]
fn days_of_the_week() {
    Walk::new(include(weekly(&[3, 5])), JAN_3)
        .shut_for(DAY)
        .after(DAY)
        .open()
        .after(DAY)
        .shut_for(4 * DAY)
        .after(3 * DAY)
        .shut_for(DAY)
        .after(DAY)
        .open();
    let timed = with(weekly(&[3, 5]), "time_range", hours(3, 0));
    Walk::new(include(timed.clone()), JAN_3)
        .shut_for(DAY + 3 * HOUR)
        .after(DAY + 3 * HOUR)
        .open()
        .after(21 * HOUR - SECOND)
        .open()
        .after(SECOND)
        .shut_for(4 * DAY + 3 * HOUR);
    Walk::new(
        include(with(timed.clone(), "time_zone", offset(HOUR))),
        JAN_3,
    )
    .shut_for(DAY + 2 * HOUR)
    .after(DAY + 2 * HOUR)
    .open()
    .after(21 * HOUR)
    .shut_for(4 * DAY + 3 * HOUR);
    Walk::new(exclude(timed), JAN_3)
        .open()
        .after(DAY + 3 * HOUR - SECOND)
        .open()
        .after(SECOND)
        .shut_for(21 * HOUR)
        .after(21 * HOUR - SECOND)
        .shut_for(SECOND)
        .after(SECOND)
        .open();
}

#[test]
fn days_of_the_month() {
    let rule = monthly(&[2, 4], &[15, 10]);
    Walk::new(include(rule.clone()), JAN_1)
        .shut_for(40 * DAY)
        .after(40 * DAY)
        .open()
        .after(DAY)
        .shut_for(4 * DAY)
        .after(4 * DAY)
        .open()
        .after(DAY)
        .shut_for(54 * DAY)
        .after(55 * DAY)
        .shut_for(4 * DAY)
        .after(5 * DAY)
        .shut_for(300 * DAY);
    Walk::new(include(with(rule, "time_zone", offset(7 * HOUR))), JAN_1)
        .shut_for(40 * DAY - 7 * HOUR);
}

#[test]
fn months_or_days_alone() {
    let shut = |months: &[u32], days: &[u32], start: &str, wait| {
        Walk::new(include(monthly(months, days)), start).shut_for(wait);
    };
    shut(&[], &[15], "2024-01-16T00:00:00Z", 30 * DAY);
    shut(&[1, 3], &[], "2024-02-16T00:00:00Z", 14 * DAY);
    shut(&[1], &[14], "2024-02-15T00:00:00Z", 334 * DAY);
    shut(&[2, 10], &[31], JAN_1, 304 * DAY);
    shut(&[], &[31], JAN_1, 30 * DAY);
    shut(&[], &[31], "2024-03-01T00:00:00Z", 30 * DAY);
    shut(&[], &[31], "2024-02-01T00:00:00Z", 59 * DAY);
    let mut walk = Walk::new(include(monthly(&[10, 12], &[])), JAN_1)
        .shut_for(274 * DAY)
        .after(274 * DAY);
    for _ in 0..31 {
        walk = walk.open().after(DAY);
    }
    walk.shut_for(30 * DAY);
}

#[test]
fn a_date_that_does_not_exist() {
    let never = monthly(&[2], &[31]);
    Walk::new(include(never.clone()), JAN_1).shut_for(366 * DAY);
    Walk::new(exclude(never), JAN_1).open();
}

#[test]
fn rules_combine() {
    let window = json!({
        "include": [
            with(daily(1, 2), "time_zone", offset(HOUR)),
            with(weekly(&[5]), "time_range", hours(3, 5)),
            with(monthly(&[2, 4], &[2]), "time_range", hours(10, 22)),
        ],
        "exclude": [monthly(&[1, 3, 5, 7, 9, 11], &[])],
    });
    let mut walk = Walk::new(window, JAN_1);
    for _ in 0..31 {
        walk = walk.shut_for(DAY).after(DAY);
    }
    walk.open()
        .after(HOUR)
        .shut_for(2 * HOUR)
        .after(2 * HOUR)
        .open()
        .after(2 * HOUR)
        .shut_for(19 * HOUR)
        .after(19 * HOUR)
        .open()
        .after(HOUR)
        .shut_for(9 * HOUR)
        .after(9 * HOUR)
        .open()
        .after(12 * HOUR - SECOND)
        .open()
        .after(SECOND)
        .shut_for(2 * HOUR);
}

#[test]
fn clock_changes() {
    let zone = json!({"type": "identifiers", "identifiers": ["America/Los_Angeles"]});
    let window = include(with(daily(2, 4), "time_zone", zone));
    // The hour from two to three is skipped.
    Walk::new(window.clone(), "2024-03-10T00:00:00-08:00")
        .shut_for(2 * HOUR)
        .after(HOUR)
        .shut_for(HOUR)
        .after(HOUR)
        .open()
        .after(HOUR)
        .shut_for(22 * HOUR);
    // The hour from one to two comes twice.
    Walk::new(window, "2024-11-03T00:00:00-07:00").shut_for(3 * HOUR);
}

#[test]
fn unknown_time_zones() {
    let window = |on_failure: &str| -> ExecutionWindow {
        let zone = json!({
            "type": "identifiers", "identifiers": ["Mars/Olympus"], "on_failure": on_failure,
        });
        serde_json::from_value(include(with(daily(3, 4), "time_zone", zone))).unwrap()
    };
    assert!(window("error").availability(0).is_err());
    assert_eq!(window("skip").availability(0), Ok(Availability::Now));
}

#[test]
fn impossible_rules_do_not_parse() {
    for rule in [
        json!({"type": "daily"}),
        json!({"type": "hourly", "time_range": hours(0, 1)}),
        daily(24, 1),
        weekly(&[]),
        weekly(&[0]),
        monthly(&[], &[]),
        monthly(&[13], &[]),
        monthly(&[], &[32]),
    ] {
        let window = include(rule.clone());
        assert!(
            serde_json::from_value::<ExecutionWindow>(window).is_err(),
            "{rule}"
        );
    }
}
