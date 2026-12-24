//! Runs the action maps of automations, scenes, buttons and preference centers.

mod builtin;
mod parse;

use std::{collections::HashMap, panic::AssertUnwindSafe, sync::Arc};

use airship_automation::InAppReporter;
use airship_core::{Error, Result, Runtime};
use async_trait::async_trait;
use futures::{FutureExt, future::join_all};
use parking_lot::RwLock;
use serde_json::{Map, Value};

pub(crate) use builtin::{BuiltIns, SCENE_PAGE_PRODUCT};
pub(crate) use parse::Cancellation;

/// What the app does when a payload names the action.
#[async_trait]
pub trait Action: Send + Sync + 'static {
    /// `value` is what the payload gives the action. An error is reported as
    /// [`ActionOutcome::Failed`] and does not stop the other actions.
    async fn run(&self, value: &Value, context: &ActionContext) -> Result<()>;
}

/// Where an action map came from.
#[derive(Clone)]
pub struct ActionContext {
    is_user_interaction: bool,
    scene: Option<SceneOrigin>,
}

/// The display that ran the actions, so that they can report to it.
#[derive(Clone)]
pub(crate) struct SceneOrigin {
    pub reporter: InAppReporter,
    pub layout: Map<String, Value>,
}

impl ActionContext {
    /// The user started the actions, with a click, a key, or a gesture for example.
    pub fn user_interaction() -> Self {
        Self {
            is_user_interaction: true,
            scene: None,
        }
    }

    /// The actions run by themselves. Sharing and copying are refused then.
    pub fn passive() -> Self {
        Self {
            is_user_interaction: false,
            scene: None,
        }
    }

    pub(crate) fn of_scene(is_user_interaction: bool, scene: SceneOrigin) -> Self {
        Self {
            is_user_interaction,
            scene: Some(scene),
        }
    }

    /// False when the actions run by themselves, as when a scene opens or a time is over.
    pub fn is_user_interaction(&self) -> bool {
        self.is_user_interaction
    }

    fn require_user_interaction(&self) -> Result<()> {
        if self.is_user_interaction {
            return Ok(());
        }
        Err(Error::UnsupportedContext(
            "the action needs a user interaction".into(),
        ))
    }
}

/// How one action of an action map ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionOutcome {
    /// The action ran without an error.
    Done,
    /// The action returned this error.
    Failed(Error),
    /// Neither the SDK nor the app knows the action.
    Unknown,
}

/// The actions the SDK brings along and those the app registered.
#[derive(Clone)]
pub struct Actions(Arc<Inner>);

struct Inner {
    runtime: Runtime,
    registered: RwLock<HashMap<String, Arc<dyn Action>>>,
    built_in: BuiltIns,
}

impl Actions {
    pub(crate) fn new(runtime: Runtime, built_in: BuiltIns) -> Self {
        Self(Arc::new(Inner {
            runtime,
            registered: RwLock::default(),
            built_in,
        }))
    }

    /// Adds an action, or replaces one, built-in ones included.
    ///
    /// An action that holds an `Airship` keeps it alive. Give it a `WeakAirship` instead.
    pub fn register(&self, name: &str, action: Arc<dyn Action>) {
        let name = canonical(name).to_owned();
        self.0.registered.write().insert(name, action);
    }

    /// A replaced built-in action works again afterwards.
    pub fn unregister(&self, name: &str) {
        self.0.registered.write().remove(canonical(name));
    }

    pub(crate) fn unregister_all(&self) {
        self.0.registered.write().clear();
    }

    /// Runs all actions at the same time. A failure does not stop the others.
    ///
    /// They run to their end even if the returned future is dropped.
    pub fn run(
        &self,
        actions: &Map<String, Value>,
        context: ActionContext,
    ) -> impl Future<Output = Vec<(String, ActionOutcome)>> + Send + use<> {
        let this = self.clone();
        let actions = actions.clone();
        let outcomes = self.0.runtime.run(async move {
            let runs = actions.iter().map(|(name, value)| {
                let run = this.run_one(name, value, &context);
                async move { (name.clone(), run.await) }
            });
            Ok(join_all(runs).await)
        });
        async move { outcomes.await.unwrap_or_default() }
    }

    async fn run_one(&self, name: &str, value: &Value, context: &ActionContext) -> ActionOutcome {
        let known = canonical(name);
        let registered = self.0.registered.read().get(known).cloned();
        let run = async {
            match &registered {
                Some(action) => Some(action.run(value, context).await),
                None => self.0.built_in.run(known, value, context).await,
            }
        };
        match AssertUnwindSafe(run).catch_unwind().await {
            Ok(Some(Ok(()))) => ActionOutcome::Done,
            Ok(Some(Err(error))) => {
                tracing::warn!(action = name, %error, "action failed");
                ActionOutcome::Failed(error)
            }
            Ok(None) => {
                tracing::warn!(action = name, "skipped an unknown action");
                ActionOutcome::Unknown
            }
            Err(_) => {
                tracing::error!(action = name, "action panicked");
                ActionOutcome::Failed(Error::UnsupportedContext("the action panicked".into()))
            }
        }
    }
}

/// Payloads may use the short name of an action, or the name an older SDK had for it.
fn canonical(name: &str) -> &str {
    match name {
        "^+t" => "add_tags_action",
        "^-t" => "remove_tags_action",
        "^t" => "tag_action",
        "^+e" => "add_custom_event_action",
        "^a" | "set_attributes_action" => "modify_attributes_action",
        "^sl" | "^sla" | "subscription_list_action" => "edit_subscription_list_action",
        "^u" | "^w" | "wallet_action" => "open_external_url_action",
        "^d" => "deep_link_action",
        "^p" => "landing_page_action",
        "^s" => "share_action",
        "^c" => "clipboard_action",
        "^ef" => "enable_feature",
        "^pp" => "prompt_permission_action",
        "^sa" => "schedule_actions",
        "^csa" => "cancel_scheduled_actions",
        "^sc" => "scene_action",
        other => other,
    }
}
