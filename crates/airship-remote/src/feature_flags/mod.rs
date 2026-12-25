//! Feature flags: who has them, with which variables, and reports of their use.

mod deferred;
mod evaluate;
mod model;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use airship_audience::AudienceEvaluator;
use airship_core::{
    ChannelId, ContactId, CoreContext, Error, Feature, Result,
    seams::{AnalyticsEvent, EventSink, Identity, RemoteDataFeed},
};
use serde_json::{Map, Value, json};

use crate::{prompt_identity::PromptIdentity, remote_data::RemoteData, wait::within_limit};
use deferred::DeferredFlags;
use evaluate::{Asker, Evaluator, Halt};

const INTERACTION_EVENT: &str = "feature_flag_interaction";

/// What a flag is for the current user.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureFlag {
    pub name: String,
    /// Whether the user has the feature.
    pub eligible: bool,
    /// Whether Airship lists the flag at all.
    pub exists: bool,
    /// The flag's variables, if the user is eligible and it has any.
    pub data: Option<Value>,
    report: Option<Report>,
}

/// What an interaction report says about how the flag was decided.
#[derive(Debug, Clone, PartialEq)]
struct Report {
    reporting: Value,
    superseded: Vec<Value>,
    channel_id: Option<ChannelId>,
    contact_id: Option<ContactId>,
}

/// Evaluates feature flags for the current channel and contact.
#[derive(Clone)]
pub struct FeatureFlags(Arc<Inner>);

struct Inner {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    remote: RemoteData,
    sink: Arc<dyn EventSink>,
    evaluator: Evaluator,
}

impl FeatureFlags {
    pub fn new(
        core: CoreContext,
        identity: Arc<dyn Identity>,
        remote: RemoteData,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        let identity: Arc<dyn Identity> = Arc::new(PromptIdentity(identity));
        Self(Arc::new(Inner {
            evaluator: Evaluator {
                core: core.clone(),
                audiences: AudienceEvaluator::new(core.clone(), identity.clone()),
                deferred: DeferredFlags::new(core.clone(), identity.clone()),
            },
            core,
            identity,
            remote,
            sink,
        }))
    }

    /// Evaluates the flag called `name`. An unknown name is not an error, see
    /// [`FeatureFlag::exists`].
    ///
    /// Fails when the listing or the server's decision is unavailable and nothing usable is
    /// cached. Treat that as "not eligible for now", not as an answer. A flag that depends on the
    /// channel or contact fails with [`Error::MissingChannel`] while there is no channel and none
    /// is being created.
    pub async fn get(&self, name: &str) -> Result<FeatureFlag> {
        let inner = self.0.clone();
        let name = name.to_owned();
        self.0
            .core
            .runtime
            .run(async move { inner.get(name).await })
            .await
    }

    /// Reports that the user interacted with the feature. Does nothing for a flag that does not
    /// exist. Fails with [`Error::DataCollectionDisabled`] while analytics are off.
    pub async fn track_interaction(&self, flag: &FeatureFlag) -> Result<()> {
        let privacy = &self.0.core.privacy;
        privacy.require(Feature::FeatureFlags)?;
        if !privacy.is_enabled(Feature::Analytics) {
            return Err(Error::DataCollectionDisabled);
        }
        let Some(report) = &flag.report else {
            tracing::debug!(
                flag = flag.name,
                "ignored an interaction with an unknown flag"
            );
            return Ok(());
        };
        let event = AnalyticsEvent {
            event_type: INTERACTION_EVENT.into(),
            body: report.body(flag),
        };
        let sink = self.0.sink.clone();
        self.0
            .core
            .runtime
            .run(async move { sink.record(event).await })
            .await
    }
}

impl Inner {
    async fn get(&self, name: String) -> Result<FeatureFlag> {
        self.core.privacy.require(Feature::FeatureFlags)?;
        let mut refreshed = self.remote.refresh_if_due().await;
        let asker = Asker {
            channel_id: self.identity.current_channel_id(),
            contact: within_limit(&*self.core.clock, self.identity.contact()).await,
        };
        let mut may_start_again = true;
        loop {
            let rows = self.rows(&name, refreshed)?;
            match self.evaluator.evaluate(&rows, &asker).await {
                Ok(decision) => {
                    let Some(decision) = decision else {
                        return Ok(FeatureFlag {
                            name,
                            eligible: false,
                            exists: false,
                            data: None,
                            report: None,
                        });
                    };
                    return Ok(FeatureFlag {
                        name,
                        eligible: decision.eligible,
                        exists: true,
                        data: decision.data,
                        report: Some(Report {
                            reporting: decision.reporting,
                            superseded: decision.superseded,
                            channel_id: asker.channel_id,
                            contact_id: asker.contact.ok().map(|contact| contact.contact_id),
                        }),
                    });
                }
                Err(Halt::Failed(error)) => return Err(error),
                Err(Halt::OutOfDate(info)) if may_start_again => {
                    may_start_again = false;
                    self.remote.mark_outdated(&info).await;
                    refreshed = self.remote.refresh_if_due().await;
                }
                Err(Halt::OutOfDate(_)) => {
                    return Err(Error::InvalidResponse(format!(
                        "the listing for flag {name:?} is out of date"
                    )));
                }
            }
        }
    }

    /// The cached listing stands in for a failed refresh, unless a row for the flag forbids it.
    fn rows(&self, name: &str, refreshed: Result<()>) -> Result<Vec<model::Row>> {
        if !self.remote.has_app_listing() {
            refreshed?;
            return Ok(Vec::new());
        }
        let rows = model::rows(&self.remote.snapshot(), name);
        let must_be_current = rows
            .iter()
            .any(|row| row.flag.evaluation_options.disallow_stale_value);
        if must_be_current && !self.remote.is_app_listing_current() {
            refreshed?;
        }
        Ok(rows)
    }
}

impl Report {
    fn body(&self, flag: &FeatureFlag) -> Map<String, Value> {
        let mut body = Map::new();
        body.insert("flag_name".into(), flag.name.as_str().into());
        body.insert("eligible".into(), flag.eligible.into());
        body.insert("reporting_metadata".into(), self.reporting.clone());
        if !self.superseded.is_empty() {
            body.insert(
                "superseded_reporting_metadata".into(),
                self.superseded.clone().into(),
            );
        }
        let mut device = Map::new();
        if let Some(channel_id) = &self.channel_id {
            device.insert("channel_id".into(), json!(channel_id.as_str()));
        }
        if let Some(contact_id) = &self.contact_id {
            device.insert("contact_id".into(), json!(contact_id.as_str()));
        }
        body.insert("device".into(), device.into());
        body
    }
}
