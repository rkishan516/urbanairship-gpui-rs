//! One fetched listing and what makes it reusable.

use airship_core::{
    Error, HttpResponse, Locale, Result,
    clock::parse_iso8601,
    seams::{RemoteDataInfo, RemoteDataPayload},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The inputs that shape a listing. A listing fetched for other inputs is out of date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RecordKey {
    /// The app key or the contact id.
    pub source_id: String,
    pub sdk_version: String,
    pub random_value: u16,
    pub locale: Locale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Record {
    pub key: RecordKey,
    pub fetched_at_ms: i64,
    pub info: RemoteDataInfo,
    pub payloads: Vec<RemoteDataPayload>,
}

#[derive(Deserialize)]
struct WireListing {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    payloads: Value,
}

#[derive(Deserialize)]
struct WirePayload {
    #[serde(rename = "type")]
    payload_type: String,
    #[serde(default)]
    timestamp: Value,
    #[serde(default)]
    data: Value,
}

pub(super) fn parse_payloads(
    response: &HttpResponse,
    info: &RemoteDataInfo,
) -> Result<Vec<RemoteDataPayload>> {
    let listing: WireListing = response.json()?;
    if !listing.ok {
        return Err(Error::InvalidResponse(
            "remote data listing is not ok".into(),
        ));
    }
    Ok(crate::json::items::<WirePayload>(&listing.payloads)
        .into_iter()
        .map(|payload| RemoteDataPayload {
            payload_type: payload.payload_type,
            timestamp_ms: payload
                .timestamp
                .as_str()
                .and_then(parse_iso8601)
                .unwrap_or_default(),
            data: payload.data,
            info: info.clone(),
        })
        .collect())
}

/// The date form HTTP headers use.
pub(super) fn http_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string()
}
