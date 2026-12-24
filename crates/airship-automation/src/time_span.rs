use serde::Deserialize;

/// Epoch milliseconds, the end excluded. An absent bound is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct TimeSpan {
    #[serde(rename = "start_timestamp")]
    pub start_ms: Option<i64>,
    #[serde(rename = "end_timestamp")]
    pub end_ms: Option<i64>,
}

impl TimeSpan {
    pub fn contains(self, ms: i64) -> bool {
        self.start_ms.is_none_or(|start| ms >= start) && !self.is_past(ms)
    }

    pub fn is_past(self, ms: i64) -> bool {
        self.end_ms.is_some_and(|end| ms >= end)
    }
}
