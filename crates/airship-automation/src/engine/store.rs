//! What survives a restart.

use std::{collections::BTreeMap, sync::Arc};

use airship_core::{CoreContext, StorageExt, seams::RemoteDataInfo};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use uuid::Uuid;

use super::entry::{Entry, Record};
use crate::{schedule::Schedule, trigger::Progress};

const DEFINITIONS: &str = "automation.definitions";
const RECORDS: &str = "automation.schedules";
const TRIGGERS: &str = "automation.triggers";
const VERSION: &str = "automation.version";
const SESSION: &str = "automation.session";
/// How long the user may stay away before a return begins a new session, as on web.
const LONGEST_BREAK_MS: u64 = 30 * 60 * 1000;
/// How often to note that the user is still here. After a crash the break counts from the last
/// note and so seems up to this much longer than it was. Each note is a write to the disk.
const NOTE_EVERY_MS: u64 = 5 * 60 * 1000;
/// What a configuration without an app version reports.
const NO_VERSION: &str = "0.0.0";

#[derive(Serialize, Deserialize)]
struct Definition {
    definition: Value,
    created_ms: i64,
    info: RemoteDataInfo,
    is_listed: bool,
}

/// Which documents no longer match what is stored.
#[derive(Default)]
pub(super) struct Dirty {
    pub definitions: bool,
    pub records: bool,
    pub progress: bool,
}

pub(super) fn load(core: &CoreContext) -> BTreeMap<String, Entry> {
    let definitions: BTreeMap<String, Value> = read(core, DEFINITIONS);
    let mut records: BTreeMap<String, Value> = read(core, RECORDS);
    let mut progress: BTreeMap<String, Value> = read(core, TRIGGERS);
    let mut entries = BTreeMap::new();
    for (id, stored) in definitions {
        let entry = usable::<Definition>(&id, stored).and_then(|stored| {
            let schedule = Schedule::parse(&stored.definition, stored.created_ms)
                .inspect_err(|error| tracing::warn!(id, %error, "a stored schedule is unusable"));
            let mut entry = Entry::new(Arc::new(schedule.ok()?), stored.info, stored.created_ms);
            entry.is_listed = stored.is_listed;
            Some(entry)
        });
        let Some(mut entry) = entry else { continue };
        let record = records.remove(&id);
        if let Some(record) = record.and_then(|record| usable::<Record>(&id, record)) {
            entry.record = record;
        }
        let progress = progress.remove(&id);
        entry.progress = progress
            .and_then(|progress| usable::<BTreeMap<String, Progress>>(&id, progress))
            .unwrap_or_default();
        entries.insert(id, entry);
    }
    entries
}

pub(super) fn save(core: &CoreContext, entries: &BTreeMap<String, Entry>, dirty: &mut Dirty) {
    let dirty = std::mem::take(dirty);
    if dirty.definitions {
        let definitions = entries.iter().map(|(id, entry)| {
            let definition = Definition {
                definition: entry.schedule.raw.clone(),
                created_ms: entry.schedule.created_ms,
                info: entry.info.clone(),
                is_listed: entry.is_listed,
            };
            (id, definition)
        });
        write(core, DEFINITIONS, &definitions.collect::<BTreeMap<_, _>>());
    }
    if dirty.records {
        let records = entries.iter().map(|(id, entry)| (id, &entry.record));
        write(core, RECORDS, &records.collect::<BTreeMap<_, _>>());
    }
    if dirty.progress {
        let progress = entries
            .iter()
            .filter(|(_, entry)| !entry.progress.is_empty())
            .map(|(id, entry)| (id, &entry.progress));
        write(core, TRIGGERS, &progress.collect::<BTreeMap<_, _>>());
    }
}

/// The app versions that `version` triggers compare.
pub(super) struct AppVersion {
    running: String,
    /// The last one whose arrival the triggers of a listing could count.
    last: Option<String>,
}

impl AppVersion {
    pub fn load(core: &CoreContext) -> Self {
        Self {
            running: core.config.app_version.clone(),
            last: read(core, VERSION),
        }
    }

    /// The running version, if another one ran before it.
    pub fn new_one(&self) -> Option<String> {
        let is_new = self.running != NO_VERSION
            && self.last.as_ref().is_some_and(|last| *last != self.running);
        is_new.then(|| self.running.clone())
    }

    /// Remembers the running version. An update stays news to later runs unless it `was_seen`.
    pub fn note(&mut self, core: &CoreContext, was_seen: bool) {
        let is_noted = self.last.as_ref() == Some(&self.running);
        if self.running == NO_VERSION || is_noted || self.last.is_some() && !was_seen {
            return;
        }
        write(core, VERSION, &self.running);
        self.last = Some(self.running.clone());
    }
}

/// The sessions that `active_session` triggers count. A session is a stretch of use without a
/// break of half an hour, and survives restarts.
///
/// The clock can be set back, so distances in time count in both directions.
pub(super) struct Sessions {
    last: Option<Session>,
    is_stored: bool,
}

#[derive(Serialize, Deserialize)]
struct Session {
    id: String,
    last_active_ms: i64,
}

impl Sessions {
    pub fn load(core: &CoreContext) -> Self {
        Self {
            last: read(core, SESSION),
            is_stored: true,
        }
    }

    /// The user came to the app. Returns the session that this is part of.
    pub fn arrive(&mut self, now_ms: i64) -> String {
        let last = self.last.take();
        let continued =
            last.filter(|last| now_ms.abs_diff(last.last_active_ms) <= LONGEST_BREAK_MS);
        let id = continued.map_or_else(|| Uuid::new_v4().to_string(), |last| last.id);
        self.last = Some(Session {
            id: id.clone(),
            last_active_ms: now_ms,
        });
        self.is_stored = false;
        id
    }

    /// The user is still here. Returns when to say so again.
    pub fn stay(&mut self, now_ms: i64) -> Option<i64> {
        let last = self.last.as_mut()?;
        if now_ms.abs_diff(last.last_active_ms) >= NOTE_EVERY_MS {
            last.last_active_ms = now_ms;
            self.is_stored = false;
        }
        Some(last.last_active_ms + NOTE_EVERY_MS as i64)
    }

    /// The user left. The break counts from here.
    pub fn leave(&mut self, now_ms: i64) {
        if let Some(last) = &mut self.last {
            last.last_active_ms = now_ms;
            self.is_stored = false;
        }
    }

    pub fn save(&mut self, core: &CoreContext) {
        if !std::mem::replace(&mut self.is_stored, true) {
            write(core, SESSION, &self.last);
        }
    }
}

fn read<T: DeserializeOwned + Default>(core: &CoreContext, key: &str) -> T {
    let value = core.storage.read(key).unwrap_or_else(|error| {
        tracing::warn!(key, %error, "cannot read stored automation data");
        None
    });
    value.unwrap_or_default()
}

fn write(core: &CoreContext, key: &str, value: &impl Serialize) {
    if let Err(error) = core.storage.write(key, value) {
        tracing::warn!(key, %error, "cannot store automation data");
    }
}

fn usable<T: DeserializeOwned>(id: &str, value: Value) -> Option<T> {
    serde_json::from_value(value)
        .inspect_err(|error| tracing::warn!(id, %error, "stored automation data is unusable"))
        .ok()
}
