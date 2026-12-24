//! Percentage audiences: an identifier is hashed into a bucket and the bucket is range checked.

use std::collections::HashMap;

use airship_core::{Error, Result};
use serde_json::Value;

use crate::{
    farm_hash::fingerprint64,
    json::{Object, integer, invalid, object, optional, required, string, unsigned},
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HashSelector {
    prefix: String,
    pub identifier: HashIdentifier,
    /// Never zero.
    buckets: u64,
    /// Identifiers to hash as if they were another one.
    replacements: HashMap<String, String>,
    subset: Subset,
    overrides: Vec<SubsetOverride>,
    pub sticky: Option<Sticky>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HashIdentifier {
    Channel,
    Contact,
}

impl HashIdentifier {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Contact => "contact",
        }
    }
}

/// Remembers the first verdict for an identifier until it goes unused for `last_access_ttl_ms`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sticky {
    pub id: String,
    pub reporting_metadata: Option<Value>,
    /// `None` keeps the verdict for good.
    pub last_access_ttl_ms: Option<i64>,
}

impl HashSelector {
    pub(crate) fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        let hash = object(required(map, "audience_hash")?)?;
        let identifier = match string(required(hash, "hash_identifier")?)?.as_str() {
            "channel" => HashIdentifier::Channel,
            "contact" => HashIdentifier::Contact,
            other => return Err(unknown("hash identifier", other)),
        };
        let algorithm = string(required(hash, "hash_algorithm")?)?;
        if algorithm != "farm_hash" {
            return Err(unknown("hash algorithm", &algorithm));
        }
        let buckets = required(hash, "num_hash_buckets")?;
        let replacements = match optional(hash, "hash_identifier_overrides") {
            Some(json) => object(json)?
                .iter()
                .filter_map(|(from, to)| Some((from.clone(), to.as_str()?.to_owned())))
                .collect(),
            None => HashMap::new(),
        };
        let overrides = match optional(map, "audience_subset_overrides") {
            Some(json) => json
                .as_array()
                .ok_or_else(|| invalid("a list", json))?
                .iter()
                .filter_map(|json| {
                    SubsetOverride::parse(json)
                        .inspect_err(|error| tracing::warn!(%error, "skipping subset override"))
                        .ok()
                })
                .collect(),
            None => Vec::new(),
        };
        Ok(Self {
            prefix: string(required(hash, "hash_prefix")?)?,
            identifier,
            buckets: match unsigned(buckets)? {
                0 => return Err(invalid("at least one bucket", buckets)),
                buckets => buckets,
            },
            replacements,
            subset: Subset::parse(required(map, "audience_subset")?)?,
            overrides,
            sticky: optional(map, "sticky").map(Sticky::parse).transpose()?,
        })
    }

    pub(crate) fn contains(&self, id: &str, now_ms: i64) -> bool {
        let id = self.replacements.get(id).map_or(id, String::as_str);
        let bucket = fingerprint64(format!("{}{id}", self.prefix).as_bytes()) % self.buckets;
        self.overrides
            .iter()
            .find_map(|subset| subset.at(now_ms))
            .unwrap_or(self.subset)
            .contains(bucket)
    }
}

impl Sticky {
    fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        Ok(Self {
            id: string(required(map, "id")?)?,
            reporting_metadata: optional(map, "reporting_metadata").cloned(),
            last_access_ttl_ms: optional(map, "last_access_ttl").map(integer).transpose()?,
        })
    }
}

/// An inclusive range of buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Subset {
    min: u64,
    max: u64,
}

impl Subset {
    fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        let bound = |key| optional(map, key).map(unsigned).transpose();
        Ok(Self {
            min: bound("min_hash_bucket")?.unwrap_or(0),
            max: bound("max_hash_bucket")?.unwrap_or(u64::MAX),
        })
    }

    fn contains(self, bucket: u64) -> bool {
        (self.min..=self.max).contains(&bucket)
    }

    fn interpolate(self, end: Self, progress: f64) -> Self {
        let between = |from: u64, to: u64| {
            if from == to {
                return from;
            }
            let (from, to) = (from as f64, to as f64);
            (from + (to - from) * progress).floor() as u64
        };
        Self {
            min: between(self.min, end.min),
            max: between(self.max, end.max),
        }
    }
}

/// Replaces the subset while its schedule is active, start inclusive and end exclusive.
#[derive(Debug, Clone, PartialEq)]
enum SubsetOverride {
    Static {
        start_ms: Option<i64>,
        end_ms: Option<i64>,
        subset: Subset,
    },
    LinearRamp {
        start_ms: i64,
        end_ms: i64,
        from: Subset,
        to: Subset,
    },
}

impl SubsetOverride {
    fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        let subset = |key| Subset::parse(required(map, key)?);
        match string(required(map, "type")?)?.as_str() {
            "static" => Ok(Self::Static {
                start_ms: timestamp(map, "start_timestamp")?,
                end_ms: timestamp(map, "end_timestamp")?,
                subset: subset("audience_subset")?,
            }),
            "linear_ramp" => Ok(Self::LinearRamp {
                start_ms: integer(required(map, "start_timestamp")?)?,
                end_ms: integer(required(map, "end_timestamp")?)?,
                from: subset("audience_subset_start")?,
                to: subset("audience_subset_end")?,
            }),
            other => Err(unknown("subset override", other)),
        }
    }

    /// `None` while the schedule is inactive.
    fn at(&self, now_ms: i64) -> Option<Subset> {
        match *self {
            Self::Static {
                start_ms,
                end_ms,
                subset,
            } => {
                let active = start_ms.is_none_or(|start| start <= now_ms)
                    && end_ms.is_none_or(|end| now_ms < end);
                active.then_some(subset)
            }
            Self::LinearRamp {
                start_ms,
                end_ms,
                from,
                to,
            } => (start_ms..end_ms).contains(&now_ms).then(|| {
                let elapsed = now_ms as f64 - start_ms as f64;
                let length = end_ms as f64 - start_ms as f64;
                from.interpolate(to, elapsed / length)
            }),
        }
    }
}

fn timestamp(map: &Object, key: &str) -> Result<Option<i64>> {
    optional(map, key).map(integer).transpose()
}

fn unknown(what: &str, name: &str) -> Error {
    Error::InvalidValue(format!("unknown {what} {name:?}"))
}
