//! The SDK of a `--mock` run: how it starts, what the steps of a flow ask of it, and how it ends.

use std::{
    fmt::Display,
    future::Future,
    pin::pin,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use airship_core::{CoreContext, Runtime, SystemClock, Transport};
use airship_gpui::{
    Action, ActionContext, Airship, AttributeValue, Config, Credential, CustomEvent,
    DisplayDelegate, Feature, FeatureSet, Locale, MemoryStorage, MessageDetails, Options,
    ScheduleState, Site, scene_view::HostStyle,
};
use async_trait::async_trait;
use futures::future::{Either, select};
use gpui::{App, BackgroundExecutor};
use serde_json::{Map, Value, json};
use url::Url;

use crate::{
    flow::{FlowConfig, SdkOp},
    result::{DelegateCall, SentAtEnd},
};

/// The mock server answers at once. The limit only ends a run whose SDK hangs.
const CALL_LIMIT: Duration = Duration::from_secs(60);
/// The SDK has this long to send what it has queued when the run ends.
const END_LIMIT: Duration = Duration::from_secs(10);
/// Reports on a message reach the queue of the SDK from another thread, and only what is in the
/// queue is sent.
const LAST_REPORTS: Duration = Duration::from_millis(250);
/// The schedules are only read to word an error.
const LOOK_LIMIT: Duration = Duration::from_secs(2);

type Calls = Arc<Mutex<Vec<DelegateCall>>>;

/// The configuration of the SDK for this flow. The run talks to the mock server and to nothing
/// else, so a flow for another site is refused.
pub fn config(flow: &FlowConfig, mock: &Url) -> Result<Config, String> {
    let site = Url::parse(&flow.site)
        .ok()
        .filter(|site| site.origin() == mock.origin())
        .ok_or_else(|| {
            format!(
                "the flow is for the site {}, and this run only talks to the mock server at {}",
                flow.site,
                mock.origin().ascii_serialization()
            )
        })?;
    let mut config = Config::builder(flow.app_key.clone(), Credential::Token(flow.token.clone()))
        .site(Site::Custom(site))
        .in_app_automation_enabled(flow.in_app_automation.enabled)
        .start_in_paused_state(flow.in_app_automation.start_paused);
    if let Some(version) = &flow.app_version {
        config = config.app_version(version.clone());
    }
    if let Some(names) = &flow.enabled_features {
        config = config.enabled_features(features(names)?);
    }
    config
        .build()
        .map_err(|error| format!("the SDK refuses the configuration: {error}"))
}

/// Feature names as the Web SDK spells them, plus `all`.
pub fn features(names: &[String]) -> Result<FeatureSet, String> {
    let mut features = FeatureSet::new();
    for name in names {
        if name == "all" {
            features.extend(Feature::ALL);
            continue;
        }
        let feature = Feature::ALL
            .into_iter()
            .find(|feature| feature.as_str() == name)
            .ok_or_else(|| {
                format!(
                    "\"{name}\" is not a feature; the features are {}, and all",
                    Feature::ALL.map(Feature::as_str).join(", ")
                )
            })?;
        features.insert(feature);
    }
    Ok(features)
}

fn attribute(name: &str, value: &Value) -> Result<AttributeValue, String> {
    match value {
        Value::String(text) => Ok(AttributeValue::String(text.clone())),
        Value::Number(number) => number.as_f64().map(AttributeValue::Number).ok_or_else(|| {
            format!("the attribute {name} is the number {number}, which is out of range")
        }),
        other => Err(format!(
            "the attribute {name} is {other}, and an attribute is text or a number"
        )),
    }
}

/// Where the schedules of the SDK stand, for example `schedules: 2 idle, 1 executing`.
fn standing(states: &[ScheduleState]) -> String {
    let counts: Vec<String> = [
        (ScheduleState::Idle, "idle"),
        (ScheduleState::Triggered, "triggered"),
        (ScheduleState::Prepared, "prepared"),
        (ScheduleState::Executing, "executing"),
        (ScheduleState::Paused, "paused"),
        (ScheduleState::Finished, "finished"),
    ]
    .into_iter()
    .filter_map(|(state, name)| {
        let count = states.iter().filter(|other| **other == state).count();
        (count > 0).then(|| format!("{count} {name}"))
    })
    .collect();
    if counts.is_empty() {
        "the SDK has no schedule".into()
    } else {
        format!("schedules: {}", counts.join(", "))
    }
}

/// Answers the SDK as the flow said, and writes down every call.
struct Delegate {
    is_ready: bool,
    calls: Calls,
    started: Instant,
}

impl Delegate {
    fn log(&self, callback: &'static str, message: &MessageDetails, answer: Option<bool>) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(DelegateCall {
                t_ms: self.started.elapsed().as_millis() as u64,
                callback,
                message_id: message.id.clone(),
                answer,
            });
    }
}

#[async_trait]
impl DisplayDelegate for Delegate {
    async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
        self.log("isMessageReadyToDisplay", message, Some(self.is_ready));
        self.is_ready
    }

    async fn will_display(&self, message: &MessageDetails) {
        self.log("messageWillDisplay", message, None);
    }

    async fn finished_display(&self, message: &MessageDetails) {
        self.log("messageFinishedDisplaying", message, None);
    }
}

/// Takes the place of an action that would change something outside the window.
struct LeftOut;

#[async_trait]
impl Action for LeftOut {
    async fn run(&self, _: &Value, _: &ActionContext) -> airship_gpui::Result<()> {
        Ok(())
    }
}

/// The SDK of a run, started.
pub struct Session {
    airship: Airship,
    executor: BackgroundExecutor,
    started: Instant,
    saved: Map<String, Value>,
    calls: Calls,
}

impl Session {
    /// Starts the SDK as an app does, before its window opens. Every run is a first start:
    /// nothing is read from disk and nothing stays there.
    ///
    /// `asked` hears what the SDK asks of the app, a URL to open or a text to share. The run
    /// does neither, and it copies nothing, so that it opens no browser and leaves the clipboard
    /// as it is.
    pub fn start(
        config: Config,
        transport: Arc<dyn Transport>,
        style: HostStyle,
        started: Instant,
        asked: impl Fn(&'static str, Value) + Clone + 'static,
        cx: &mut App,
    ) -> Result<Self, String> {
        let runtime = Runtime::new().map_err(not_started)?;
        let core = CoreContext::with_services(
            config,
            runtime,
            Arc::new(SystemClock),
            Arc::new(MemoryStorage::default()),
            transport,
            Locale::system(),
        )
        .map_err(not_started)?;
        let (opened, shared) = (asked.clone(), asked);
        let options = Options::with_core(core)
            .host_style(move |_, _| style)
            .on_open_url(move |url, is_clicked, _| {
                opened("app_open_url", json!({"url": url, "clicked": is_clicked}));
                true
            })
            .on_share(move |text, _| shared("app_share", json!({"text": text})));
        // Not only scenes are light or dark.
        let options = match style.scheme {
            Some(scheme) => options.scheme(scheme),
            None => options,
        };
        let airship = airship_gpui::init(options, cx).map_err(not_started)?;
        airship
            .actions()
            .register("clipboard_action", Arc::new(LeftOut));
        // An app says this when its window becomes the active one, which the window of a run
        // never is.
        airship.foreground();
        Ok(Self {
            airship,
            executor: cx.background_executor().clone(),
            started,
            saved: Map::new(),
            calls: Calls::default(),
        })
    }

    /// Does what the step asks of the SDK. The note is what a reader of the result would
    /// otherwise have to look up.
    pub async fn call(&mut self, op: &SdkOp) -> Result<Option<String>, String> {
        let sdk = &self.airship;
        match op {
            SdkOp::PrivacyEnable { features: names } => {
                sdk.privacy().enable(features(names)?).map_err(refused)?;
                Ok(Some(enabled(sdk)))
            }
            SdkOp::PrivacyDisable { features: names } => {
                sdk.privacy().disable(features(names)?).map_err(refused)?;
                Ok(Some(enabled(sdk)))
            }
            SdkOp::DataCollection {
                enabled: is_enabled,
            } => {
                sdk.set_data_collection_enabled(*is_enabled)
                    .map_err(refused)?;
                Ok(Some(enabled(sdk)))
            }
            SdkOp::Create {} => {
                let id = self.within(sdk.create()).await?;
                Ok(Some(format!("channel {id}")))
            }
            SdkOp::ContactReset {} => {
                self.within(sdk.contact().reset()).await?;
                Ok(None)
            }
            SdkOp::ContactIdentify { id } => {
                self.within(sdk.contact().identify(id)).await?;
                Ok(None)
            }
            SdkOp::ContactAttributes { set, remove } => {
                let mut editor = sdk.contact().edit_attributes();
                for (name, value) in set {
                    editor = editor.set(name, attribute(name, value)?);
                }
                for name in remove {
                    editor = editor.remove(name);
                }
                editor.apply().map_err(refused)?;
                Ok(None)
            }
            SdkOp::LocaleSet { language, country } => {
                let name = match country {
                    Some(country) => format!("{language}-{country}"),
                    None => language.clone(),
                };
                let locale: Locale = name.parse().map_err(refused)?;
                sdk.locale().set(locale).map_err(refused)?;
                Ok(None)
            }
            SdkOp::ChannelTags {
                group,
                set,
                add,
                remove,
            } => {
                let mut editor = sdk.channel().edit_tags();
                if let Some(tags) = set {
                    editor = editor.set(group, tags.clone());
                }
                if !add.is_empty() {
                    editor = editor.add(group, add.clone());
                }
                if !remove.is_empty() {
                    editor = editor.remove(group, remove.clone());
                }
                editor.apply().map_err(refused)?;
                Ok(None)
            }
            SdkOp::ChannelId { save_as } => {
                let id = sdk.channel().id().ok_or("there is no channel yet")?;
                self.saved.insert(save_as.clone(), json!(id.as_str()));
                Ok(Some(id.to_string()))
            }
            SdkOp::IaaPaused { value } => {
                if *value {
                    sdk.in_app().pause();
                } else {
                    sdk.in_app().resume();
                }
                Ok(None)
            }
            SdkOp::IaaDisplayDelegate { ready } => {
                sdk.in_app().set_display_delegate(Some(Arc::new(Delegate {
                    is_ready: *ready,
                    calls: self.calls.clone(),
                    started: self.started,
                })));
                Ok(None)
            }
            SdkOp::Screen { name } => {
                self.within(sdk.track_screen(name)).await?;
                Ok(None)
            }
            SdkOp::Event {
                name,
                value,
                properties,
            } => {
                let mut event = CustomEvent::new(name.clone());
                if let Some(value) = value {
                    event = event.value(*value);
                }
                if !properties.is_empty() {
                    event = event.properties(properties.clone());
                }
                self.within(sdk.analytics().track(event)).await?;
                Ok(None)
            }
        }
    }

    /// Where the schedules of the SDK stand, for the error of a wait that got no scene.
    pub async fn standing(&self) -> String {
        let schedules = pin!(self.airship.in_app().schedules());
        match select(schedules, pin!(self.executor.timer(LOOK_LIMIT))).await {
            Either::Left((Ok(schedules), _)) => {
                let states: Vec<ScheduleState> =
                    schedules.iter().map(|schedule| schedule.state).collect();
                standing(&states)
            }
            Either::Left((Err(error), _)) => {
                format!("the SDK does not say where its schedules stand: {error}")
            }
            Either::Right(_) => "the SDK does not say where its schedules stand".into(),
        }
    }

    /// No other message takes the place of one that leaves with the window.
    pub fn hold_messages(&self) {
        self.airship.in_app().pause();
    }

    /// Ends the SDK as the end of an app does: the app goes to the background and the SDK sends
    /// what it has queued. GPUI gives the SDK 200 ms for this when an app quits. A run waits
    /// until it is done, because the record of the mock server is what gets compared.
    pub async fn end(&self) -> SentAtEnd {
        self.executor.timer(LAST_REPORTS).await;
        self.airship.background();
        let begun = Instant::now();
        let sent = self.airship.clone().shutdown(END_LIMIT).await;
        SentAtEnd {
            ok: sent.is_ok(),
            ms: begun.elapsed().as_millis() as u64,
            error: sent.err().map(|error| error.to_string()),
        }
    }

    /// What `channel.id` steps saved, and what the display delegate was asked.
    pub fn record(&self) -> (Map<String, Value>, Vec<DelegateCall>) {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        (self.saved.clone(), calls.clone())
    }

    async fn within<T>(
        &self,
        call: impl Future<Output = airship_gpui::Result<T>>,
    ) -> Result<T, String> {
        match select(pin!(call), pin!(self.executor.timer(CALL_LIMIT))).await {
            Either::Left((answer, _)) => answer.map_err(refused),
            Either::Right(_) => Err(format!(
                "the SDK gave no answer within {} s",
                CALL_LIMIT.as_secs()
            )),
        }
    }
}

fn not_started(error: impl Display) -> String {
    format!("the SDK did not start: {error}")
}

fn refused(error: impl Display) -> String {
    error.to_string()
}

fn enabled(sdk: &Airship) -> String {
    let names: Vec<&str> = sdk
        .privacy()
        .enabled()
        .into_iter()
        .map(Feature::as_str)
        .collect();
    if names.is_empty() {
        "nothing is enabled".into()
    } else {
        format!("enabled: {}", names.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use airship_core::testing::{MockTransport, json_response};
    use airship_gpui::ActionOutcome;
    use gpui::TestAppContext;

    use super::*;
    use crate::flow::InAppAutomationConfig;

    const MOCK: &str = "http://127.0.0.1:4010/";

    fn settings(site: &str) -> FlowConfig {
        FlowConfig {
            app_key: "app-key-1".into(),
            token: "token-1".into(),
            site: site.into(),
            app_version: Some("1.2.3".into()),
            enabled_features: Some(vec!["contacts".into(), "tags_and_attributes".into()]),
            in_app_automation: InAppAutomationConfig {
                enabled: true,
                start_paused: true,
            },
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_sdk_is_configured_as_the_flow_says_with_the_mock_as_its_site() {
        let mock = Url::parse(MOCK).unwrap();

        let config = config(&settings("http://127.0.0.1:4010"), &mock).unwrap();

        assert_eq!(config.app_key, "app-key-1");
        assert!(
            matches!(&config.site, Site::Custom(site) if site == &mock),
            "{:?}",
            config.site
        );
        assert_eq!(config.app_version, "1.2.3");
        assert_eq!(
            config.enabled_features,
            FeatureSet::from([Feature::Contacts, Feature::TagsAndAttributes])
        );
        assert!(config.in_app_automation_enabled);
        assert!(config.start_in_paused_state);
        assert_eq!(config.storage_dir, None, "nothing of a run stays on disk");
    }

    #[test]
    fn a_flow_that_leaves_things_out_gets_what_the_sdk_does_by_itself() {
        let mock = Url::parse(MOCK).unwrap();
        let settings = FlowConfig {
            app_version: None,
            enabled_features: None,
            in_app_automation: InAppAutomationConfig::default(),
            ..settings(MOCK)
        };

        let config = config(&settings, &mock).unwrap();

        assert_eq!(config.enabled_features, FeatureSet::from(Feature::ALL));
        assert!(config.in_app_automation_enabled);
        assert!(!config.start_in_paused_state);
    }

    #[test]
    fn a_flow_for_another_server_than_the_mock_is_refused() {
        let mock = Url::parse(MOCK).unwrap();

        for site in [
            "eu",
            "us",
            "http://127.0.0.1:4011",
            "https://127.0.0.1:4010",
            "nowhere",
        ] {
            let error = config(&settings(site), &mock).unwrap_err();
            assert!(
                error.contains(site) && error.contains("http://127.0.0.1:4010"),
                "{site} gave {error}"
            );
        }
    }

    #[test]
    fn a_configuration_that_the_sdk_refuses_is_refused_with_its_reason() {
        let mock = Url::parse(MOCK).unwrap();
        let no_key = FlowConfig {
            app_key: String::new(),
            ..settings(MOCK)
        };
        let error = config(&no_key, &mock).unwrap_err();
        assert!(error.contains("refuses the configuration"), "{error}");

        let odd_feature = FlowConfig {
            enabled_features: Some(names(&["contacts", "location"])),
            ..settings(MOCK)
        };
        let error = config(&odd_feature, &mock).unwrap_err();
        assert!(error.contains("location"), "{error}");
    }

    #[test]
    fn features_are_named_as_the_web_sdk_names_them() {
        assert_eq!(
            features(&names(&["push", "in_app_automation", "feature_flags"])).unwrap(),
            FeatureSet::from([
                Feature::Push,
                Feature::InAppAutomation,
                Feature::FeatureFlags
            ])
        );
        assert_eq!(
            features(&names(&["all"])).unwrap(),
            FeatureSet::from(Feature::ALL)
        );
        assert_eq!(features(&[]).unwrap(), FeatureSet::new());

        let error = features(&names(&["analytics", "location"])).unwrap_err();
        assert!(error.contains("\"location\""), "{error}");
    }

    #[test]
    fn an_attribute_is_text_or_a_number() {
        assert_eq!(
            attribute("name", &json!("Ada")).unwrap(),
            AttributeValue::String("Ada".into())
        );
        assert_eq!(
            attribute("seats", &json!(4)).unwrap(),
            AttributeValue::Number(4.0)
        );

        let error = attribute("member", &json!(true)).unwrap_err();
        assert!(error.contains("member"), "{error}");
    }

    #[test]
    fn the_schedules_of_the_sdk_are_counted_by_how_far_they_got() {
        assert_eq!(standing(&[]), "the SDK has no schedule");
        assert_eq!(
            standing(&[
                ScheduleState::Executing,
                ScheduleState::Idle,
                ScheduleState::Finished,
                ScheduleState::Idle
            ]),
            "schedules: 2 idle, 1 executing, 1 finished"
        );
    }

    #[gpui::test]
    async fn a_text_that_a_scene_copies_does_not_reach_the_clipboard(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let config = config(&settings(MOCK), &Url::parse(MOCK).unwrap()).unwrap();
        let transport = MockTransport::new(|_| json_response(200, json!({})));
        let session = cx.update(|cx| {
            let asked = |_, _| {};
            Session::start(
                config,
                transport,
                HostStyle::default(),
                Instant::now(),
                asked,
                cx,
            )
            .unwrap()
        });

        let copy = Map::from_iter([("clipboard_action".to_owned(), json!("A text"))]);
        let actions = session.airship.actions();
        let outcomes = actions.run(&copy, ActionContext::user_interaction()).await;

        assert_eq!(outcomes, [("clipboard_action".into(), ActionOutcome::Done)]);
        assert_eq!(cx.read_from_clipboard(), None);
    }

    #[test]
    fn every_call_of_the_display_delegate_is_written_down_with_its_answer() {
        let calls = Calls::default();
        let delegate = Delegate {
            is_ready: false,
            calls: calls.clone(),
            started: Instant::now(),
        };
        let message = MessageDetails {
            id: "message-1".into(),
            name: "A message".into(),
            campaigns: None,
            extras: None,
            message_type: Some("transactional".into()),
        };

        let answer = futures::executor::block_on(async {
            let answer = delegate.is_ready_to_display(&message).await;
            delegate.will_display(&message).await;
            delegate.finished_display(&message).await;
            answer
        });

        assert!(!answer, "the delegate answers what the flow said");
        let calls = calls.lock().unwrap_or_else(PoisonError::into_inner);
        let seen: Vec<_> = calls
            .iter()
            .map(|call| (call.callback, call.message_id.as_str(), call.answer))
            .collect();
        assert_eq!(
            seen,
            [
                ("isMessageReadyToDisplay", "message-1", Some(false)),
                ("messageWillDisplay", "message-1", None),
                ("messageFinishedDisplaying", "message-1", None),
            ]
        );
    }
}
