use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Something a schedule did that its limit, or the limit of a related schedule, may count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEvent {
    pub schedule_id: String,
    /// Sorted and free of duplicates, see [`canonical_shared_ids`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_id: Option<String>,
    /// The trigger session of an execution, so that it is recognised after a crash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_audience_id: Option<String>,
    #[serde(rename = "timestamp")]
    pub timestamp_ms: i64,
    /// How many events compaction folded into this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(flatten)]
    pub kind: LedgerEventKind,
}

impl LedgerEvent {
    pub fn occurrences(&self) -> u64 {
        self.count.unwrap_or(1)
    }

    pub fn is_execution(&self) -> bool {
        matches!(self.kind, LedgerEventKind::Execution { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LedgerEventKind {
    Triggered,
    Execution {
        result: ExecutionResult,
        /// The execution also ended the schedule for good.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cancel: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionResult {
    Succeeded,
    /// Withheld by a holdout experiment.
    Holdout,
    VariantControl,
    VariantMiss,
    AudienceMiss,
    Backfill,
    Interrupted,
    /// From a newer SDK. Still counts, but no rule can name it.
    #[serde(untagged)]
    Other(String),
}

/// A stored row. One this version cannot read stays in place and counts against the size cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Row {
    Event(LedgerEvent),
    Unreadable(Value),
}

impl Row {
    pub(super) fn event(&self) -> Option<&LedgerEvent> {
        match self {
            Self::Event(event) => Some(event),
            Self::Unreadable(_) => None,
        }
    }
}

pub fn canonical_shared_ids(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut ids: Vec<_> = ids.into_iter().filter(|id| !id.is_empty()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
