//! Turns a schedule that fired into something that can run, or finds out why it must not.

use std::{sync::Arc, time::Duration};

use airship_audience::{
    AdditionalAudienceCheckConfig, AdditionalAudienceChecker, Audience, AudienceEvaluator,
    DeferredOutcome, DeferredRequest, DeferredResolver,
};
use airship_core::{
    ContactId, CoreContext, Result,
    seams::{ContactInfo, Identity, RemoteDataFeed, RemoteDataInfo},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    display::Renderer,
    experiments::{Experiment, enroll},
    limits::{Allowance, FrequencyLimits},
    message::{InAppMessage, resolve_actions},
    reporter::ReportInfo,
    schedule::{Content, Deferred, DeferredKind, MissBehavior, Schedule, VariantAudience},
    trigger::{Trigger, TriggerEvent},
};

/// The trigger that made a schedule run, and the session that starts with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Firing {
    pub trigger_id: String,
    pub at_ms: i64,
    pub session_id: String,
    /// `trigger` of a deferred request.
    pub context: Value,
    /// The frequency constraints that already count this firing. A display that is taken back
    /// and offered again is still one display.
    #[serde(default)]
    pub charged: Vec<String>,
}

impl Firing {
    pub fn new(trigger: &Trigger, event: &TriggerEvent, at_ms: i64) -> Self {
        Self {
            trigger_id: trigger.id.clone(),
            at_ms,
            session_id: uuid::Uuid::new_v4().to_string(),
            context: json!({
                "event": event.body(),
                "goal": number(trigger.goal),
                "type": trigger.trigger_type,
            }),
            charged: Vec::new(),
        }
    }

    pub fn uncharged(&self, schedule: &Schedule) -> Vec<String> {
        let ids = schedule.frequency_constraint_ids.iter();
        ids.filter(|id| !self.charged.contains(id))
            .cloned()
            .collect()
    }
}

/// Writes `1.0` as `1`, as the Web SDK does.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

/// Everything a preparation reads, as it was when it began.
pub(crate) struct Job {
    pub schedule: Arc<Schedule>,
    pub info: RemoteDataInfo,
    pub firing: Firing,
    /// This listing was called outdated before, and nothing newer came.
    pub is_known_outdated: bool,
    pub experiments: Arc<[Experiment]>,
    pub additional_check: Option<AdditionalAudienceCheckConfig>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Preparation {
    Ready(Box<Prepared>),
    /// The user is not in the audience.
    Missed(MissBehavior),
    /// Refused by a frequency limit, or by the server.
    Skipped,
    /// Based on a listing the server replaced.
    Outdated,
    /// Something was out of reach. Try again, after the given time if the server named one.
    Held(Option<Duration>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prepared {
    pub content: Runnable,
    pub report: ReportInfo,
    pub group: Group,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Runnable {
    Message(Arc<InAppMessage>),
    Actions(Map<String, Value>),
}

/// The part this user plays in the experiments around a message. Only `Treatment` sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Treatment,
    Holdout,
    VariantControl,
    VariantMiss,
}

/// What a deferred URL answers.
#[derive(Deserialize)]
struct DeferredAnswer {
    audience_match: bool,
    message: Option<Value>,
    actions: Option<Value>,
    miss_behavior: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Preparer {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    feed: Arc<dyn RemoteDataFeed>,
    renderer: Arc<dyn Renderer>,
    limits: FrequencyLimits,
    evaluator: AudienceEvaluator,
    deferred: DeferredResolver,
    additional: AdditionalAudienceChecker,
}

impl Preparer {
    pub fn new(
        core: CoreContext,
        identity: Arc<dyn Identity>,
        feed: Arc<dyn RemoteDataFeed>,
        renderer: Arc<dyn Renderer>,
        limits: FrequencyLimits,
    ) -> Self {
        Self {
            evaluator: AudienceEvaluator::new(core.clone(), identity.clone()),
            deferred: DeferredResolver::new(core.clone(), identity.clone()),
            additional: AdditionalAudienceChecker::new(core.clone(), identity.clone()),
            core,
            identity,
            feed,
            renderer,
            limits,
        }
    }

    /// The outcome, and the contact it is about if it is about one.
    pub async fn prepare(&self, job: Job) -> (Option<ContactId>, Preparation) {
        let mut contact = None;
        let checked = match self.may_run(&job).await {
            Some(refusal) => Ok(refusal),
            None => self.check(&job, &mut contact).await,
        };
        let preparation = checked.unwrap_or_else(|error| {
            tracing::warn!(schedule = job.schedule.id, %error, "cannot prepare a schedule yet");
            Preparation::Held(None)
        });
        if preparation == Preparation::Outdated {
            self.feed.mark_outdated(&job.info).await;
        }
        (contact.map(|contact| contact.contact_id), preparation)
    }

    /// What stands in the way whoever the user is.
    async fn may_run(&self, job: &Job) -> Option<Preparation> {
        let schedule = &*job.schedule;
        if !self.feed.is_current(&job.info).await {
            return Some(Preparation::Outdated);
        }
        match self.limits.check(&job.firing.uncharged(schedule)) {
            Allowance::Allowed => None,
            Allowance::Exceeded => Some(Preparation::Skipped),
            Allowance::Unknown if job.is_known_outdated => {
                tracing::warn!(
                    schedule = schedule.id,
                    "skipped, for a frequency constraint is missing"
                );
                Some(Preparation::Skipped)
            }
            Allowance::Unknown => Some(Preparation::Outdated),
        }
    }

    /// Any error means that the answer is not known yet.
    async fn check(&self, job: &Job, asked: &mut Option<ContactInfo>) -> Result<Preparation> {
        let schedule = &*job.schedule;
        // Asked once, so that everything below is about the same person.
        *asked = match self.identity.contact().await {
            Ok(contact) => Some(contact),
            Err(error) if error.is_retryable() => return Err(error),
            // There is nobody to ask about, which the audience may still accept.
            Err(_) => None,
        };
        let contact = asked.as_ref();
        let audience = self
            .evaluator
            .evaluate(schedule.audience.as_ref(), schedule.created_ms, contact)
            .await?;
        if !audience.is_match {
            return Ok(Preparation::Missed(schedule.miss_behavior));
        }

        let enrollment = enroll(
            &job.experiments,
            schedule,
            &self.evaluator,
            contact,
            self.core.clock.now_ms(),
        )
        .await?;
        let mut experiments = enrollment.metadata;
        let mut group = if enrollment.is_held_out {
            Group::Holdout
        } else {
            Group::Treatment
        };
        if let Some(variant) = schedule.variant.as_ref().filter(|_| !schedule.is_actions()) {
            if group == Group::Treatment {
                group = self.variant_group(variant, contact).await?;
            }
            experiments.extend(variant.reporting_context.clone());
        }

        let content = match &schedule.content {
            Content::Message(message) => Runnable::Message(message.clone()),
            Content::Actions(actions) => Runnable::Actions(resolve_actions(actions)),
            Content::Deferred(deferred) => {
                match self.resolve(job, deferred, contact.cloned()).await? {
                    Ok(content) => content,
                    Err(preparation) => return Ok(preparation),
                }
            }
        };

        let config = job.additional_check.as_ref();
        let overrides = schedule.additional_check.as_ref();
        let may_show = self.additional.check(config, overrides, contact).await?;
        if !may_show {
            return Ok(Preparation::Missed(MissBehavior::Cancel));
        }
        if let Runnable::Message(message) = &content {
            self.renderer.prepare(message).await?;
        }

        let message = match &content {
            Runnable::Message(message) => Some(message),
            Runnable::Actions(_) => None,
        };
        Ok(Preparation::Ready(Box::new(Prepared {
            report: ReportInfo {
                schedule_id: schedule.id.clone(),
                trigger_session_id: job.firing.session_id.clone(),
                campaigns: schedule.campaigns.clone(),
                reporting_context: schedule.reporting_context.clone(),
                experiments,
                product_id: schedule.product_id.clone(),
                contact_id: contact.map(|contact| contact.contact_id.clone()),
                is_reporting_enabled: message.is_some_and(|message| message.reporting_enabled),
                is_embedded: message.is_some_and(|message| message.embedded_id().is_some()),
            },
            content,
            group,
        })))
    }

    async fn variant_group(
        &self,
        variant: &VariantAudience,
        contact: Option<&ContactInfo>,
    ) -> Result<Group> {
        for (subset, group) in [
            (Some(&variant.audience_subset), Group::Treatment),
            (variant.holdout_subset.as_ref(), Group::VariantControl),
        ] {
            let Some(subset) = subset.filter(|subset| !subset.is_null()) else {
                continue;
            };
            let audience = Audience::from(json!({
                "hash": { "audience_hash": variant.audience_hash, "audience_subset": subset },
            }));
            let answer = self.evaluator.evaluate(Some(&audience), 0, contact);
            if answer.await?.is_match {
                return Ok(group);
            }
        }
        Ok(Group::VariantMiss)
    }

    /// The inner error is a preparation that ended without content.
    async fn resolve(
        &self,
        job: &Job,
        deferred: &Deferred,
        contact: Option<ContactInfo>,
    ) -> Result<Result<Runnable, Preparation>> {
        // Fails here when there is no channel yet, which is not an answer from the server.
        self.identity.channel_id().await?;
        let request = DeferredRequest {
            url: deferred.url.clone(),
            contact,
            trigger: Some(job.firing.context.clone()),
        };
        let miss_behavior = job.schedule.deferred_miss_behavior;
        let outcome = match self.deferred.resolve(request).await {
            Err(error) if !error.is_retryable() => {
                let id = &job.schedule.id;
                tracing::warn!(schedule = id, %error, "the server refused deferred content");
                return Ok(Err(Preparation::Skipped));
            }
            outcome => outcome?,
        };
        let answer = match outcome {
            DeferredOutcome::Resolved(answer) => answer,
            DeferredOutcome::OutOfDate | DeferredOutcome::NotFound => {
                return Ok(Err(Preparation::Outdated));
            }
            DeferredOutcome::Retry(after) => return Ok(Err(Preparation::Held(after))),
            DeferredOutcome::TimedOut if deferred.retry_on_timeout => {
                return Ok(Err(Preparation::Held(None)));
            }
            DeferredOutcome::TimedOut => return Ok(Err(Preparation::Missed(miss_behavior))),
        };
        let unusable = |error: String| airship_core::Error::InvalidResponse(error);
        let answer: DeferredAnswer =
            serde_json::from_value(answer).map_err(|error| unusable(error.to_string()))?;
        if !answer.audience_match {
            let named = answer
                .miss_behavior
                .as_deref()
                .and_then(MissBehavior::parse);
            return Ok(Err(Preparation::Missed(named.unwrap_or(miss_behavior))));
        }
        let content = match deferred.kind {
            DeferredKind::InAppMessage => answer.message,
            DeferredKind::Actions => answer.actions,
        };
        let content = content.ok_or_else(|| unusable("deferred content is missing".into()))?;
        Ok(Ok(match deferred.kind {
            DeferredKind::InAppMessage => {
                let message = serde_json::from_value(content);
                Runnable::Message(Arc::new(message.map_err(|e| unusable(e.to_string()))?))
            }
            DeferredKind::Actions => Runnable::Actions(resolve_actions(&content)),
        }))
    }
}
