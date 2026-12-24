//! Audience selectors as typed values.
//!
//! A selector that cannot be understood is an error for the whole audience. Skipping the bad part
//! could turn a miss into a match, above all inside `not`.

use std::collections::BTreeSet;

use airship_core::{Error, Result};
use serde_json::Value;

use crate::{
    hash::HashSelector,
    json::{Object, boolean, invalid, list, object, optional, required, string, strings},
    predicate::JsonPredicate,
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Selector {
    Device(Box<DeviceSelector>),
    And(Vec<Selector>),
    Or(Vec<Selector>),
    Not(Box<Selector>),
}

impl Selector {
    /// Accepts a device audience, a compound selector, or the `{"selector": ..}` envelope that
    /// `compound_audience` arrives in.
    pub(crate) fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        if optional(map, "type").is_some() {
            return Self::parse_compound(json);
        }
        match optional(map, "selector") {
            Some(selector) => Self::parse_compound(selector),
            None => Self::parse_device(json),
        }
    }

    fn parse_compound(json: &Value) -> Result<Self> {
        let map = object(json)?;
        let children = || list(required(map, "selectors")?, Self::parse_compound);
        match string(required(map, "type")?)?.as_str() {
            "atomic" => Self::parse_device(required(map, "audience")?),
            "and" => children().map(Self::And),
            "or" => children().map(Self::Or),
            "not" => Self::parse_compound(required(map, "selector")?)
                .map(|child| Self::Not(Box::new(child))),
            other => Err(Error::InvalidValue(format!(
                "unknown audience type {other:?}"
            ))),
        }
    }

    fn parse_device(json: &Value) -> Result<Self> {
        DeviceSelector::parse(object(json)?).map(|selector| Self::Device(Box::new(selector)))
    }
}

/// Conditions that must all hold. Absent ones always do, and unknown members are ignored.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct DeviceSelector {
    pub new_user: Option<bool>,
    pub notification_opt_in: Option<bool>,
    pub location_opt_in: Option<bool>,
    pub requires_analytics: bool,
    pub locales: Vec<String>,
    pub app_version: Option<JsonPredicate>,
    pub permissions: Option<JsonPredicate>,
    pub tags: Option<TagSelector>,
    pub test_devices: Vec<String>,
    pub device_types: Option<Vec<String>>,
    pub hash: Option<HashSelector>,
}

impl DeviceSelector {
    fn parse(map: &Object) -> Result<Self> {
        let flag = |key| optional(map, key).map(boolean).transpose();
        let words = |key| optional(map, key).map(strings).transpose();
        let predicate = |key| optional(map, key).map(JsonPredicate::parse).transpose();
        Ok(Self {
            new_user: flag("new_user")?,
            notification_opt_in: flag("notification_opt_in")?,
            location_opt_in: flag("location_opt_in")?,
            requires_analytics: flag("requires_analytics")?.unwrap_or_default(),
            locales: words("locale")?.unwrap_or_default(),
            app_version: predicate("app_version")?,
            permissions: predicate("permissions")?,
            tags: optional(map, "tags").map(TagSelector::parse).transpose()?,
            test_devices: words("test_devices")?.unwrap_or_default(),
            device_types: words("device_types")?,
            hash: optional(map, "hash").map(HashSelector::parse).transpose()?,
        })
    }
}

/// A boolean expression over the channel's `device` tags.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TagSelector {
    Tag(String),
    And(Vec<TagSelector>),
    Or(Vec<TagSelector>),
    Not(Box<TagSelector>),
}

impl TagSelector {
    fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        if let Some(tag) = optional(map, "tag") {
            return string(tag).map(Self::Tag);
        }
        let children = |json| match list(json, Self::parse)? {
            children if children.is_empty() => Err(invalid("at least one tag selector", json)),
            children => Ok(children),
        };
        if let Some(json) = optional(map, "or") {
            return children(json).map(Self::Or);
        }
        if let Some(json) = optional(map, "and") {
            return children(json).map(Self::And);
        }
        if let Some(json) = optional(map, "not") {
            return Self::parse(json).map(|child| Self::Not(Box::new(child)));
        }
        Err(invalid("a tag selector", json))
    }

    pub(crate) fn matches(&self, tags: &BTreeSet<String>) -> bool {
        match self {
            Self::Tag(tag) => tags.contains(tag),
            Self::And(children) => children.iter().all(|child| child.matches(tags)),
            Self::Or(children) => children.iter().any(|child| child.matches(tags)),
            Self::Not(child) => !child.matches(tags),
        }
    }
}
