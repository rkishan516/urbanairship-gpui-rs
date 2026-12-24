//! Keeps the ledger small without changing what whole-history limits see.
//!
//! Tiers and backstop follow the Airship Android SDK (Apache-2.0).

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike};

use super::event::{LedgerEvent, LedgerEventKind, Row};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Younger events keep their own row.
const RAW_MAX_AGE_MS: i64 = 365 * DAY_MS;
/// Older ones share a row per year, those in between a row per month.
const YEARLY_MIN_AGE_MS: i64 = 2 * RAW_MAX_AGE_MS;

pub(super) const MAX_ROWS: usize = 10_000;

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Bucket {
    Raw(i64),
    Month(i32, u32),
    Year(i32),
}

impl Bucket {
    fn of(timestamp_ms: i64, now_ms: i64) -> Self {
        let age = now_ms.saturating_sub(timestamp_ms);
        match DateTime::from_timestamp_millis(timestamp_ms) {
            Some(date) if age >= YEARLY_MIN_AGE_MS => Self::Year(date.year()),
            Some(date) if age >= RAW_MAX_AGE_MS => Self::Month(date.year(), date.month()),
            _ => Self::Raw(timestamp_ms),
        }
    }
}

/// Everything but when and how often. Events with equal keys are interchangeable to every rule
/// that does not look at time.
type Key = String;

fn key(event: &LedgerEvent) -> Key {
    let kind = match &event.kind {
        LedgerEventKind::Triggered => serde_json::Value::Null,
        LedgerEventKind::Execution { result, cancel } => serde_json::json!([result, cancel]),
    };
    serde_json::json!([
        kind,
        event.schedule_id,
        event.shared_ids,
        event.trigger_id,
        event.variant_audience_id,
    ])
    .to_string()
}

pub(super) fn compact(rows: Vec<Row>, now_ms: i64, max_rows: usize) -> Vec<Row> {
    let mut unreadable = Vec::new();
    let mut histories: BTreeMap<Key, BTreeMap<Bucket, LedgerEvent>> = BTreeMap::new();
    for row in rows {
        let Row::Event(event) = row else {
            unreadable.push(row);
            continue;
        };
        let history = histories.entry(key(&event)).or_default();
        merge_into(history, Bucket::of(event.timestamp_ms, now_ms), event);
    }

    let mut count = unreadable.len() + histories.values().map(BTreeMap::len).sum::<usize>();
    if count > max_rows {
        let mut by_age: Vec<_> = histories.values_mut().collect();
        by_age.sort_by_key(|history| history.values().map(|e| e.timestamp_ms).min());
        for history in by_age {
            if count <= max_rows {
                break;
            }
            count -= history.len() - 1;
            let mut merged = BTreeMap::new();
            for event in std::mem::take(history).into_values() {
                merge_into(&mut merged, Bucket::Raw(0), event);
            }
            *history = merged;
        }
    }

    let mut events: Vec<_> = histories
        .into_values()
        .flat_map(BTreeMap::into_values)
        .collect();
    events.sort_by_key(|event| event.timestamp_ms);
    unreadable.extend(events.into_iter().map(Row::Event));
    unreadable
}

fn merge_into(history: &mut BTreeMap<Bucket, LedgerEvent>, bucket: Bucket, event: LedgerEvent) {
    history
        .entry(bucket)
        .and_modify(|merged| {
            merged.count = Some(merged.occurrences().saturating_add(event.occurrences()));
            merged.timestamp_ms = merged.timestamp_ms.max(event.timestamp_ms);
        })
        .or_insert(event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::ExecutionResult;

    const NOW: i64 = 1_767_225_600_000; // 2026-01-01

    fn shown(schedule_id: &str, age_days: i64) -> Row {
        Row::Event(LedgerEvent {
            schedule_id: schedule_id.into(),
            shared_ids: Vec::new(),
            trigger_id: None,
            session_id: None,
            variant_audience_id: None,
            timestamp_ms: NOW - age_days * DAY_MS,
            count: None,
            kind: LedgerEventKind::Execution {
                result: ExecutionResult::Succeeded,
                cancel: false,
            },
        })
    }

    fn summary(rows: &[Row]) -> Vec<(i64, u64)> {
        rows.iter()
            .filter_map(Row::event)
            .map(|e| ((NOW - e.timestamp_ms) / DAY_MS, e.occurrences()))
            .collect()
    }

    #[test]
    fn age_decides_how_coarse_a_row_is() {
        let rows = vec![
            shown("a", 1),
            shown("a", 2),
            // 2024-12-01 and 2024-12-31
            shown("a", 366),
            shown("a", 396),
            // 2024-11-30
            shown("a", 397),
            // 2023
            shown("a", 740),
            shown("a", 1000),
        ];
        assert_eq!(
            summary(&compact(rows, NOW, MAX_ROWS)),
            [(740, 2), (397, 1), (366, 2), (2, 1), (1, 1)]
        );
    }

    #[test]
    fn events_that_rules_tell_apart_never_merge() {
        let mut other = shown("a", 400);
        if let Row::Event(event) = &mut other {
            event.trigger_id = Some("t".into());
        }
        let rows = vec![shown("a", 400), other, shown("b", 400)];
        assert_eq!(compact(rows.clone(), NOW, MAX_ROWS).len(), 3);
    }

    #[test]
    fn over_the_cap_the_oldest_history_collapses_first() {
        let rows = vec![
            shown("old", 300),
            shown("old", 10),
            shown("new", 9),
            shown("new", 8),
            Row::Unreadable("from the future".into()),
        ];
        let compacted = compact(rows, NOW, 4);
        assert_eq!(compacted[0], Row::Unreadable("from the future".into()));
        assert_eq!(summary(&compacted), [(10, 2), (9, 1), (8, 1)]);
    }

    #[test]
    fn compacting_twice_changes_nothing() {
        let rows = vec![shown("a", 400), shown("a", 401), shown("a", 800)];
        let once = compact(rows, NOW, MAX_ROWS);
        assert_eq!(compact(once.clone(), NOW, MAX_ROWS), once);
    }
}
