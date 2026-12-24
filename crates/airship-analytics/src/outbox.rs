use std::{collections::VecDeque, sync::Arc};

use airship_core::{ChannelId, ContactId, Storage, StorageExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_RECORDS: usize = 1_000;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_BATCH_RECORDS: usize = 100;
const MAX_BATCH_BYTES: usize = 500 * 1024;

/// Who a record is about. Requests name one device in their headers, so a batch never mixes them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Device {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_id: Option<ContactId>,
}

/// One report waiting for the server to accept it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub id: String,
    /// `None` until the channel and contact are known. Such a record is not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
    /// The contact it happened under, which the server may not know by this id. `None` while
    /// contacts were turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<ContactId>,
    pub body: Value,
}

pub(crate) struct Batch {
    pub device: Device,
    pub records: Vec<Record>,
}

impl Batch {
    pub fn bodies(&self) -> Vec<&Value> {
        self.records.iter().map(|record| &record.body).collect()
    }
}

struct Entry {
    record: Record,
    bytes: usize,
}

impl From<Record> for Entry {
    fn from(record: Record) -> Self {
        let bytes = record.body.to_string().len();
        Self { record, bytes }
    }
}

/// Reports in the order they happened, kept on disk until they are removed.
///
/// Bounded. When full, the oldest records make room for new ones.
pub(crate) struct Outbox {
    key: &'static str,
    storage: Arc<dyn Storage>,
    entries: Mutex<VecDeque<Entry>>,
}

impl Outbox {
    pub fn open(key: &'static str, storage: Arc<dyn Storage>) -> Self {
        let stored: Vec<Value> = storage
            .read(key)
            .inspect_err(|error| tracing::warn!(key, %error, "could not read queued reports"))
            .ok()
            .flatten()
            .unwrap_or_default();
        let entries = stored
            .into_iter()
            .filter_map(|value| serde_json::from_value::<Record>(value).ok())
            .map(Entry::from)
            .collect();
        Self {
            key,
            storage,
            entries: Mutex::new(entries),
        }
    }

    pub fn push(&self, record: Record) {
        let mut entries = self.entries.lock();
        entries.push_back(record.into());
        let mut bytes: usize = entries.iter().map(|entry| entry.bytes).sum();
        let mut dropped = 0;
        while entries.len() > 1 && (entries.len() > MAX_RECORDS || bytes > MAX_BYTES) {
            if let Some(oldest) = entries.pop_front() {
                bytes -= oldest.bytes;
                dropped += 1;
            }
        }
        if dropped > 0 {
            tracing::warn!(key = self.key, dropped, "report queue is full");
        }
        self.save(&entries);
    }

    /// The records whose device is not known yet, with the contact each one happened under.
    pub fn unattributed(&self) -> Vec<(String, Option<ContactId>)> {
        self.entries
            .lock()
            .iter()
            .filter(|entry| entry.record.device.is_none())
            .map(|entry| (entry.record.id.clone(), entry.record.contact.clone()))
            .collect()
    }

    /// Gives a device to those of `ids` that still have none.
    pub fn attribute(&self, ids: &[String], assign: impl Fn(&mut Value) -> Device) {
        self.edit(|record| {
            if record.device.is_some() || !ids.contains(&record.id) {
                return false;
            }
            record.device = Some(assign(&mut record.body));
            true
        });
    }

    /// `change` reports whether it changed the record.
    pub fn edit(&self, mut change: impl FnMut(&mut Record) -> bool) {
        let mut entries = self.entries.lock();
        let mut changed = false;
        for entry in entries.iter_mut() {
            if change(&mut entry.record) {
                entry.bytes = entry.record.body.to_string().len();
                changed = true;
            }
        }
        if changed {
            self.save(&entries);
        }
    }

    /// The oldest sendable records that share a device, at most `limit` of them.
    pub fn next_batch(&self, limit: usize) -> Option<Batch> {
        let entries = self.entries.lock();
        let mut batch: Option<Batch> = None;
        let mut bytes = 0;
        for entry in entries.iter() {
            let Some(device) = &entry.record.device else {
                continue;
            };
            let batch = batch.get_or_insert_with(|| Batch {
                device: device.clone(),
                records: Vec::new(),
            });
            bytes += entry.bytes;
            let full =
                batch.records.len() >= limit.min(MAX_BATCH_RECORDS) || bytes > MAX_BATCH_BYTES;
            if !batch.records.is_empty() && (full || batch.device != *device) {
                break;
            }
            batch.records.push(entry.record.clone());
        }
        batch
    }

    pub fn has_sendable(&self) -> bool {
        self.entries
            .lock()
            .iter()
            .any(|entry| entry.record.device.is_some())
    }

    pub fn remove(&self, batch: &Batch) {
        let mut entries = self.entries.lock();
        entries.retain(|entry| batch.records.iter().all(|sent| sent.id != entry.record.id));
        self.save(&entries);
    }

    /// Also removes a stored queue that could not be read.
    pub fn clear(&self) {
        let mut entries = self.entries.lock();
        entries.clear();
        self.save(&entries);
    }

    /// A failed write keeps the records in memory, so they are still sent by this process.
    fn save(&self, entries: &VecDeque<Entry>) {
        let result = if entries.is_empty() {
            self.storage.remove(self.key)
        } else {
            let records: Vec<&Record> = entries.iter().map(|entry| &entry.record).collect();
            self.storage.write(self.key, &records)
        };
        if let Err(error) = result {
            tracing::warn!(key = self.key, %error, "could not save queued reports");
        }
    }
}

#[cfg(test)]
mod tests {
    use airship_core::MemoryStorage;
    use serde_json::json;

    use super::*;

    fn outbox(storage: &MemoryStorage) -> Outbox {
        Outbox::open("outbox", Arc::new(storage.clone()))
    }

    fn record(id: impl ToString, contact: Option<&str>) -> Record {
        Record {
            id: id.to_string(),
            device: contact.map(|contact| Device {
                channel_id: Some("channel".into()),
                contact_id: Some(contact.into()),
            }),
            contact: None,
            body: json!({"n": id.to_string()}),
        }
    }

    fn ids(batch: Option<Batch>) -> Vec<String> {
        batch
            .map(|b| b.records.into_iter().map(|r| r.id).collect())
            .unwrap_or_default()
    }

    #[test]
    fn batches_hold_one_device_and_at_most_a_hundred_records() {
        let outbox = outbox(&MemoryStorage::default());
        outbox.push(record("a", Some("one")));
        outbox.push(record("waiting", None));
        outbox.push(record("b", Some("one")));
        outbox.push(record("c", Some("two")));
        outbox.push(record("d", Some("one")));
        let first = outbox.next_batch(usize::MAX).unwrap();
        outbox.remove(&first);
        assert_eq!(ids(Some(first)), ["a", "b"]);
        assert_eq!(ids(outbox.next_batch(usize::MAX)), ["c"]);

        outbox.clear();
        for n in 0..101 {
            outbox.push(record(n, Some("one")));
        }
        assert_eq!(outbox.next_batch(usize::MAX).unwrap().records.len(), 100);
    }

    #[test]
    fn batches_are_bounded_by_size_but_never_empty() {
        let outbox = outbox(&MemoryStorage::default());
        for n in 0..3 {
            outbox.push(Record {
                body: json!("x".repeat(300 * 1024)),
                ..record(n, Some("one"))
            });
        }
        outbox.push(Record {
            body: json!("x".repeat(600 * 1024)),
            ..record("huge", Some("one"))
        });
        for expected in ["0", "1", "2", "huge"] {
            let batch = outbox.next_batch(usize::MAX).unwrap();
            outbox.remove(&batch);
            assert_eq!(ids(Some(batch)), [expected]);
        }
        assert!(outbox.next_batch(usize::MAX).is_none());
    }

    #[test]
    fn a_full_queue_drops_the_oldest() {
        let outbox = outbox(&MemoryStorage::default());
        for n in 0..MAX_RECORDS + 1 {
            outbox.push(record(n, Some("one")));
        }
        assert_eq!(outbox.next_batch(usize::MAX).unwrap().records[0].id, "1");

        outbox.clear();
        for n in 0..3 {
            outbox.push(Record {
                body: json!("x".repeat(MAX_BYTES / 2)),
                ..record(n, Some("one"))
            });
        }
        assert_eq!(outbox.next_batch(usize::MAX).unwrap().records[0].id, "2");
    }

    #[test]
    fn records_survive_a_restart_and_a_damaged_neighbour() {
        let storage = MemoryStorage::default();
        let first = outbox(&storage);
        first.push(record("a", Some("one")));
        first.push(record("b", Some("one")));
        let mut stored = storage.get("outbox").unwrap().unwrap();
        stored.as_array_mut().unwrap().insert(1, json!({"id": 7}));
        storage.set("outbox", stored).unwrap();

        assert_eq!(ids(outbox(&storage).next_batch(usize::MAX)), ["a", "b"]);
    }
}
