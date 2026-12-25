//! Refresh rules for one source of remote data.

use std::time::Duration;

use airship_core::{ContactId, Error};
use parking_lot::Mutex;
use tokio::sync::Notify;

use super::record::{Record, RecordKey};
use crate::wait::time_left;

/// A listing this old is refetched before it is trusted again.
const MAX_AGE_MS: i64 = 72 * 60 * 60 * 1000;
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(5 * 60);
/// The longest wait a server can ask for.
const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Freshness {
    Current,
    /// Usable, but something happened that may have changed the listing.
    Stale,
    /// Missing, too old, rejected by the server, or fetched for another locale or SDK version.
    Outdated,
}

#[derive(Default)]
pub(super) struct Source {
    /// Held while a refresh runs, so there is never more than one.
    pub in_flight: tokio::sync::Mutex<()>,
    /// Wakes the source's refresh loop.
    pub wake: Notify,
    pub state: Mutex<State>,
}

#[derive(Default)]
pub(super) struct State {
    pub record: Option<Record>,
    /// Whether the server answered for the record since this run began.
    pub is_confirmed: bool,
    /// Counts the events that made the listing stale.
    demand: u64,
    /// The demand the listing meets. A stored one meets that of a new process.
    met: u64,
    /// The server rejected content from the current record, so a 304 is not good enough.
    pub refetch_whole: bool,
    failures: u32,
    failed_at_ms: i64,
    retry_after: Duration,
    /// How long the server asked to be left alone with its last refusal.
    asked_wait: Duration,
    last_error: Option<Error>,
    /// The contact the listing must belong to, once known.
    pub contact_id: Option<ContactId>,
}

impl State {
    pub fn freshness(&self, now_ms: i64, is_for: impl Fn(&RecordKey) -> bool) -> Freshness {
        match &self.record {
            None => Freshness::Outdated,
            Some(record)
                if self.refetch_whole
                    || now_ms - record.fetched_at_ms >= MAX_AGE_MS
                    || !is_for(&record.key) =>
            {
                Freshness::Outdated
            }
            Some(_) if self.met != self.demand => Freshness::Stale,
            Some(_) => Freshness::Current,
        }
    }

    /// Starts an attempt. Returns the demand it is going to meet.
    pub fn begin(&mut self) -> u64 {
        self.asked_wait = Duration::ZERO;
        self.demand
    }

    /// Asks for a refresh now, whatever the backoff says. Only a wait the server asked for stands.
    pub fn mark_stale(&mut self) {
        self.demand += 1;
        self.retry_after = Duration::ZERO;
    }

    /// The last failure, while it is too early to try again.
    pub fn backing_off(&self, now_ms: i64) -> Option<Error> {
        self.last_error
            .clone()
            .filter(|_| self.retry_wait(now_ms) > Duration::ZERO)
    }

    pub fn retry_in(&self, now_ms: i64) -> Option<Duration> {
        self.last_error.is_some().then(|| self.retry_wait(now_ms))
    }

    fn retry_wait(&self, now_ms: i64) -> Duration {
        let wait = self.retry_after.max(self.asked_wait);
        time_left(self.failed_at_ms, wait, now_ms)
    }

    /// The contact settled and the listing is still current, so nothing is left to retry.
    pub fn recovered(&mut self) {
        self.failures = 0;
        self.last_error = None;
    }

    pub fn succeeded(&mut self, record: Record, demand: u64) {
        self.record = Some(record);
        self.is_confirmed = true;
        self.met = demand;
        if self.demand == demand {
            self.refetch_whole = false;
        }
        self.recovered();
    }

    /// The server refused, and named the time to come back.
    pub fn asked_to_wait(&mut self, wait: Duration) {
        self.asked_wait = wait.min(LONGEST_WAIT);
    }

    /// Whether the last attempt ended without a request of the server to be left alone.
    pub fn may_ask_again(&self) -> bool {
        self.asked_wait == Duration::ZERO
    }

    pub fn failed(&mut self, error: Error, now_ms: i64) {
        self.retry_after = FIRST_RETRY
            .saturating_mul(2_u32.saturating_pow(self.failures))
            .min(MAX_RETRY);
        self.failures = self.failures.saturating_add(1);
        self.failed_at_ms = now_ms;
        self.last_error = Some(error);
    }
}
