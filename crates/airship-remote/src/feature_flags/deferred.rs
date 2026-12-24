//! Answers for flags that the server decides, and how long they are kept.

use std::{collections::HashMap, sync::Arc, time::Duration};

use airship_audience::{DeferredOutcome, DeferredRequest, DeferredResolver};
use airship_core::{
    ChannelId, ContactId, CoreContext, Error, Feature, FeatureSet, PrivacyObservation, Result,
    Storage, StorageExt,
    seams::{ContactInfo, Identity},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::wait::time_left;

use super::{
    evaluate::{Asker, Halt},
    model::{Row, Variables},
};

const STORAGE_KEY: &str = "feature_flags.deferred";
const MIN_TTL_MS: i64 = 60 * 1000;
/// How long past its TTL an answer may still stand in for a failed request.
const MAX_FALLBACK_AGE_MS: i64 = 72 * 60 * 60 * 1000;
/// Longer waits are left to the caller, who can ask again.
const MAX_INLINE_RETRY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub(super) enum Answer {
    Found(Found),
    Missing,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Found {
    pub is_eligible: bool,
    #[serde(default)]
    pub variables: Option<Variables>,
    #[serde(default)]
    pub reporting_metadata: Option<Value>,
}

/// What an answer depends on. An answer to another question is worthless.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Question {
    url: String,
    last_updated: String,
    channel_id: Option<ChannelId>,
    contact_id: ContactId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    question: Question,
    /// The response body, or `None` when the server does not know the flag.
    response: Option<Value>,
    expires_at_ms: i64,
}

impl Kept {
    fn answer(&self) -> Result<Answer> {
        let Some(response) = &self.response else {
            return Ok(Answer::Missing);
        };
        Found::deserialize(response)
            .map(Answer::Found)
            .map_err(|error| Error::InvalidResponse(error.to_string()))
    }
}

/// Locked while a flag is being resolved, so callers share one request.
#[derive(Default)]
struct Turn {
    failed_at_ms: i64,
    /// How long the server asked to be left alone.
    retry_after: Duration,
}

pub(super) struct DeferredFlags {
    core: CoreContext,
    resolver: DeferredResolver,
    kept: Arc<Mutex<HashMap<String, Kept>>>,
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Turn>>>>,
    _privacy: PrivacyObservation,
}

impl DeferredFlags {
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Self {
        let kept = core.storage.read(STORAGE_KEY).ok().flatten();
        let kept = Arc::new(Mutex::new(kept.unwrap_or_default()));
        if !are_flags_chosen(&core.privacy.chosen()) {
            forget(&*core.storage, &kept);
        }
        let (storage, observed) = (core.storage.clone(), kept.clone());
        let privacy = core.privacy.observe(move |chosen| {
            // The answers name the contact.
            if !are_flags_chosen(chosen) || !chosen.contains(&Feature::Contacts) {
                forget(&*storage, &observed);
            }
        });
        Self {
            kept,
            _privacy: privacy,
            turns: Mutex::default(),
            resolver: DeferredResolver::new(core.clone(), identity),
            core,
        }
    }

    pub async fn answer(&self, row: &Row, url: &str, asker: &Asker) -> Result<Answer, Halt> {
        let contact = asker.contact.clone()?;
        let question = Question {
            url: url.to_owned(),
            last_updated: row.last_updated.clone(),
            channel_id: asker.channel_id.clone(),
            contact_id: contact.contact_id.clone(),
        };
        let turn = self
            .turns
            .lock()
            .entry(row.flag_id.clone())
            .or_default()
            .clone();
        let mut turn = turn.lock().await;

        let kept = self.kept.lock().get(&row.flag_id).cloned();
        let kept = kept.filter(|kept| kept.question == question);
        // More time left than its TTL allows means that the clock was set back.
        let ttl_ms = self.ttl_ms(row);
        if let Some(kept) = &kept
            && (1..=ttl_ms).contains(&(kept.expires_at_ms.saturating_sub(self.core.clock.now_ms())))
        {
            return Ok(kept.answer()?);
        }

        let options = &row.flag.evaluation_options;
        match self.ask(row, url, contact, &mut turn).await {
            Ok((response, answer)) => {
                self.keep(row, question, response);
                Ok(answer)
            }
            Err(Halt::Failed(error)) if !options.disallow_stale_value => {
                let fallback = kept.filter(|kept| {
                    self.core.clock.now_ms()
                        < kept.expires_at_ms.saturating_add(MAX_FALLBACK_AGE_MS)
                });
                match fallback {
                    Some(kept) => {
                        tracing::debug!(%error, flag = row.flag.name, "reusing an expired answer");
                        Ok(kept.answer()?)
                    }
                    None => Err(error.into()),
                }
            }
            Err(halt) => Err(halt),
        }
    }

    async fn ask(
        &self,
        row: &Row,
        url: &str,
        contact: ContactInfo,
        turn: &mut Turn,
    ) -> Result<(Option<Value>, Answer), Halt> {
        let name = &row.flag.name;
        let clock = &self.core.clock;
        if !time_left(turn.failed_at_ms, turn.retry_after, clock.now_ms()).is_zero() {
            return Err(Error::Network(format!("too early to ask for flag {name:?} again")).into());
        }
        let request = DeferredRequest {
            url: url.to_owned(),
            contact: Some(contact),
            trigger: None,
        };
        let mut may_wait = true;
        loop {
            match self.resolver.resolve(request.clone()).await? {
                DeferredOutcome::Resolved(response) => {
                    let found = Found::deserialize(&response)
                        .map_err(|error| Error::InvalidResponse(error.to_string()))?;
                    return Ok((Some(response), Answer::Found(found)));
                }
                DeferredOutcome::NotFound => return Ok((None, Answer::Missing)),
                DeferredOutcome::OutOfDate => return Err(Halt::OutOfDate(row.info.clone())),
                DeferredOutcome::TimedOut => return Err(Error::Timeout.into()),
                DeferredOutcome::Retry(Some(after)) if may_wait && after <= MAX_INLINE_RETRY => {
                    may_wait = false;
                    clock.sleep(after).await;
                }
                DeferredOutcome::Retry(after) => {
                    turn.failed_at_ms = clock.now_ms();
                    turn.retry_after = after.unwrap_or_default();
                    return Err(
                        Error::Network(format!("flag {name:?} could not be resolved")).into(),
                    );
                }
            }
        }
    }

    fn ttl_ms(&self, row: &Row) -> i64 {
        match row.flag.evaluation_options.ttl {
            Some(ttl) => i64::try_from(ttl).unwrap_or(i64::MAX).max(MIN_TTL_MS),
            None => i64::try_from(self.core.config.feature_flag_deferred_ttl.as_millis())
                .unwrap_or(i64::MAX),
        }
    }

    fn keep(&self, row: &Row, question: Question, response: Option<Value>) {
        let now_ms = self.core.clock.now_ms();
        let mut kept = self.kept.lock();
        if !are_flags_chosen(&self.core.privacy.chosen()) {
            return;
        }
        kept.retain(|_, kept| now_ms < kept.expires_at_ms.saturating_add(MAX_FALLBACK_AGE_MS));
        kept.insert(
            row.flag_id.clone(),
            Kept {
                question,
                response,
                expires_at_ms: now_ms.saturating_add(self.ttl_ms(row)),
            },
        );
        if let Err(error) = self.core.storage.write(STORAGE_KEY, &*kept) {
            tracing::warn!(%error, "could not keep a deferred flag");
        }
    }
}

fn are_flags_chosen(chosen: &FeatureSet) -> bool {
    chosen.contains(&Feature::FeatureFlags)
}

fn forget(storage: &dyn Storage, kept: &Mutex<HashMap<String, Kept>>) {
    let mut kept = kept.lock();
    kept.clear();
    if let Err(error) = storage.remove(STORAGE_KEY) {
        tracing::warn!(%error, "could not forget the deferred flags");
    }
}
