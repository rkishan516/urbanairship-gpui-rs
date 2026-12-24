//! History of what schedules did. The only source for execution limits.

mod compact;
mod event;
mod limit;

use std::{collections::HashSet, sync::Arc};

use airship_core::{CoreContext, StorageExt};
use parking_lot::Mutex;

pub use event::{ExecutionResult, LedgerEvent, LedgerEventKind, canonical_shared_ids};
pub(crate) use limit::LimitConfig;
pub use limit::{LimitRules, LimitSubject};

use event::Row;

const KEY: &str = "automation.ledger";

#[derive(Clone)]
pub(crate) struct Ledger {
    core: CoreContext,
    rows: Arc<Mutex<Vec<Row>>>,
}

impl Ledger {
    pub(crate) fn load(core: CoreContext) -> Self {
        // An unreadable ledger must not block messages, so it reads as empty.
        let rows = core
            .storage
            .read(KEY)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "cannot read the automation ledger");
                None
            })
            .unwrap_or_default();
        Self {
            core,
            rows: Arc::new(Mutex::new(rows)),
        }
    }

    pub(crate) fn record(&self, event: LedgerEvent) {
        let mut rows = self.rows.lock();
        rows.push(Row::Event(event));
        if rows.len() > compact::MAX_ROWS {
            let all = std::mem::take(&mut *rows);
            *rows = compact::compact(all, self.core.clock.now_ms(), compact::MAX_ROWS);
        }
        self.save(&rows);
    }

    /// Counts `under_way` as if it were recorded.
    pub(crate) fn is_over_limit(
        &self,
        rules: &LimitRules,
        subject: &LimitSubject,
        under_way: &[LedgerEvent],
    ) -> bool {
        let rows = self.rows.lock();
        let recorded = rows.iter().filter_map(Row::event);
        rules.is_reached(subject, recorded.chain(under_way))
    }

    /// The execution that belongs to a trigger session, if it is over.
    pub(crate) fn execution_in(&self, session_id: &str) -> Option<LedgerEventKind> {
        let rows = self.rows.lock();
        let mut events = rows.iter().rev().filter_map(Row::event);
        events
            .find(|event| event.session_id.as_deref() == Some(session_id))
            .map(|event| event.kind.clone())
    }

    pub(crate) fn execution_count(&self, schedule_id: &str) -> u64 {
        self.executions(schedule_id, i64::MIN)
    }

    /// Executions of one schedule at or after `since_ms`.
    pub(crate) fn executions(&self, schedule_id: &str, since_ms: i64) -> u64 {
        self.rows
            .lock()
            .iter()
            .filter_map(Row::event)
            .filter(|event| {
                event.is_execution()
                    && event.schedule_id == schedule_id
                    && event.timestamp_ms >= since_ms
            })
            .map(LedgerEvent::occurrences)
            .sum()
    }

    /// Drops the history of schedules that are gone and that no live schedule counts, then
    /// folds old rows.
    pub(crate) fn retain(&self, live_schedules: &HashSet<&str>, live_groups: &HashSet<&str>) {
        let mut rows = self.rows.lock();
        let before = rows.clone();
        let mut kept = std::mem::take(&mut *rows);
        kept.retain(|row| {
            row.event().is_none_or(|event| {
                live_schedules.contains(event.schedule_id.as_str())
                    // A group may be named after the schedule it started from.
                    || live_groups.contains(event.schedule_id.as_str())
                    || event
                        .shared_ids
                        .iter()
                        .any(|id| live_groups.contains(id.as_str()))
            })
        });
        *rows = compact::compact(kept, self.core.clock.now_ms(), compact::MAX_ROWS);
        if *rows != before {
            self.save(&rows);
        }
    }

    fn save(&self, rows: &Vec<Row>) {
        if let Err(error) = self.core.storage.write(KEY, rows) {
            tracing::warn!(%error, "cannot save the automation ledger");
        }
    }
}
