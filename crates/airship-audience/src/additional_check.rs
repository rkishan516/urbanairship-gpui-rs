use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use airship_core::{
    ApiRequest, CoreContext, Feature, FeatureSet, PrivacyObservation, Result, Storage, StorageExt,
    seams::{ContactInfo, Identity},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const KEY: &str = "audience.additional_check";

/// `additional_audience_check` from the remote app config. Applies to every automation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdditionalAudienceCheckConfig {
    pub enabled: bool,
    pub bypass: bool,
    pub url: Option<String>,
    /// Passed to the server as is.
    pub context: Option<Value>,
}

/// `additional_audience_check_overrides` of one automation. Each member that is present
/// replaces the one in [`AdditionalAudienceCheckConfig`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdditionalAudienceCheckOverrides {
    pub bypass: Option<bool>,
    pub url: Option<String>,
    pub context: Option<Value>,
}

/// Asks the server whether the user may see an automation, right before it is prepared.
#[derive(Clone)]
pub struct AdditionalAudienceChecker {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    /// One lock per question, held across its request, so that automations preparing together
    /// share one answer and those with another question do not wait for it.
    questions: Arc<Mutex<HashMap<String, Question>>>,
    /// Held while the stored answers are changed.
    storing: Arc<Mutex<()>>,
    _privacy: Arc<PrivacyObservation>,
}

type Question = Arc<tokio::sync::Mutex<()>>;

/// The last answer from one URL. Only good for an identical request.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Answer {
    request: Value,
    allowed: bool,
    expires_at_ms: i64,
}

#[derive(Deserialize)]
struct CheckResponse {
    allowed: bool,
    cache_seconds: f64,
}

impl AdditionalAudienceChecker {
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Self {
        let storing = Arc::<Mutex<()>>::default();
        if !is_automation_chosen(&core.privacy.chosen()) {
            forget(&*core.storage, &storing);
        }
        let (storage, observed) = (core.storage.clone(), storing.clone());
        let privacy = core.privacy.observe(move |chosen| {
            // The answers name the contact.
            if !is_automation_chosen(chosen) || !chosen.contains(&Feature::Contacts) {
                forget(&*storage, &observed);
            }
        });
        Self {
            core,
            identity,
            questions: Arc::default(),
            storing,
            _privacy: Arc::new(privacy),
        }
    }

    /// True when the automation may be shown. Also true, without a request, when `config` is
    /// absent or disabled, the check is bypassed or there is no url to ask.
    ///
    /// [`Error::InvalidValue`] means the url may not receive the app credential. After any other
    /// error, hold the automation and check again later.
    pub async fn check(
        &self,
        config: Option<&AdditionalAudienceCheckConfig>,
        overrides: Option<&AdditionalAudienceCheckOverrides>,
        contact: Option<&ContactInfo>,
    ) -> Result<bool> {
        let Some(config) = config.filter(|config| config.enabled) else {
            return Ok(true);
        };
        let none = AdditionalAudienceCheckOverrides::default();
        let overrides = overrides.unwrap_or(&none);
        if overrides.bypass.unwrap_or(config.bypass) {
            return Ok(true);
        }
        let Some(url) = overrides.url.as_ref().or(config.url.as_ref()).cloned() else {
            return Ok(true);
        };
        let context = overrides.context.as_ref().or(config.context.as_ref());

        let (checker, context, contact) = (self.clone(), context.cloned(), contact.cloned());
        self.core
            .runtime
            .run(async move { checker.ask(url, context, contact).await })
            .await
    }

    async fn ask(
        &self,
        url: String,
        context: Option<Value>,
        contact: Option<ContactInfo>,
    ) -> Result<bool> {
        let channel_id = self.identity.channel_id().await?;
        let contact = match contact {
            Some(contact) => contact,
            None => self.identity.contact().await?,
        };
        let mut request = Map::new();
        request.insert("channel_id".into(), json!(channel_id.as_str()));
        request.insert("contact_id".into(), json!(contact.contact_id.as_str()));
        request.insert("url".into(), json!(url));
        if let Some(context) = context {
            request.insert("context".into(), context);
        }
        let request = Value::Object(request);

        let question = self.question(&request);
        let _answering = question.lock().await;
        if let Some(answer) = self.answers()?.remove(&url)
            && answer.request == request
        {
            return Ok(answer.allowed);
        }

        let response = ApiRequest::post(url.as_str())
            .header("X-UA-Contact-ID", contact.contact_id.as_str())
            .header("X-UA-Device-Family", "web")
            .timeout(self.core.config.deferred_timeout)
            .json(&request)?;
        let response = self.core.api.send_ok(response).await?;
        let Ok(response) = response.json::<CheckResponse>() else {
            tracing::warn!("the audience check answer is malformed, so the check fails");
            return Ok(false);
        };

        let ttl_ms = (response.cache_seconds.max(0.0) * 1000.0) as i64;
        let answer = Answer {
            request,
            allowed: response.allowed,
            expires_at_ms: self.core.clock.now_ms().saturating_add(ttl_ms),
        };
        let _storing = self.storing.lock();
        if is_automation_chosen(&self.core.privacy.chosen()) {
            let mut answers = self.answers()?;
            answers.insert(url, answer);
            self.core.storage.write(KEY, &answers)?;
        }
        Ok(response.allowed)
    }

    /// The lock for `request`. Forgets those that nobody holds.
    fn question(&self, request: &Value) -> Question {
        let mut questions = self.questions.lock();
        questions.retain(|_, question| Arc::strong_count(question) > 1);
        questions.entry(request.to_string()).or_default().clone()
    }

    /// Answers that have not expired, by URL.
    fn answers(&self) -> Result<BTreeMap<String, Answer>> {
        let now = self.core.clock.now_ms();
        let mut answers: BTreeMap<String, Answer> =
            self.core.storage.read(KEY)?.unwrap_or_default();
        answers.retain(|_, answer| now < answer.expires_at_ms);
        Ok(answers)
    }
}

fn is_automation_chosen(chosen: &FeatureSet) -> bool {
    chosen.contains(&Feature::InAppAutomation)
}

fn forget(storage: &dyn Storage, storing: &Mutex<()>) {
    let _storing = storing.lock();
    if let Err(error) = storage.remove(KEY) {
        tracing::warn!(%error, "could not forget the audience checks");
    }
}
