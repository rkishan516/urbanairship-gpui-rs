//! What survives a restart.

use std::{collections::BTreeMap, sync::Arc};

use airship_core::{CoreContext, StorageExt, seams::RemoteDataInfo};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::entry::{Entry, Record};
use crate::{schedule::Schedule, trigger::Progress};

const DEFINITIONS: &str = "automation.definitions";
const RECORDS: &str = "automation.schedules";
const TRIGGERS: &str = "automation.triggers";
const VERSION: &str = "automation.version";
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

/// The running app version, if another one ran before it. Remembers it for the next time.
pub(super) fn new_app_version(core: &CoreContext) -> Option<String> {
    let version = core.config.app_version.clone();
    if version == NO_VERSION {
        return None;
    }
    let last: Option<String> = read(core, VERSION);
    if last.as_ref() != Some(&version) {
        write(core, VERSION, &version);
    }
    last.filter(|last| *last != version).map(|_| version)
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
