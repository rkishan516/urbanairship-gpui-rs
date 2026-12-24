use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    config::Config,
    emitter::{Emitter, EventStream},
    error::{Error, Result},
    storage::{Storage, StorageExt},
};

const KEY: &str = "privacy";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Push,
    InAppAutomation,
    TagsAndAttributes,
    Contacts,
    FeatureFlags,
    Analytics,
}

impl Feature {
    pub const ALL: [Self; 6] = [
        Self::Push,
        Self::InAppAutomation,
        Self::TagsAndAttributes,
        Self::Contacts,
        Self::FeatureFlags,
        Self::Analytics,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::InAppAutomation => "in_app_automation",
            Self::TagsAndAttributes => "tags_and_attributes",
            Self::Contacts => "contacts",
            Self::FeatureFlags => "feature_flags",
            Self::Analytics => "analytics",
        }
    }
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub type FeatureSet = BTreeSet<Feature>;

#[derive(Clone, Default, Serialize)]
struct Stored {
    enabled: Option<FeatureSet>,
    data_collection: Option<bool>,
}

impl Stored {
    /// Names from a newer version are skipped. Anything else unreadable counts as switched off,
    /// because the lost choice may have been an opt-out.
    fn parse(document: &Value) -> Self {
        let Some(document) = document.as_object() else {
            return Self {
                enabled: Some(FeatureSet::new()),
                data_collection: Some(false),
            };
        };
        let choice = |name| document.get(name).filter(|value| !value.is_null());
        Self {
            enabled: choice("enabled").map(|names| {
                let names = names.as_array().into_iter().flatten();
                names
                    .filter_map(|name| Feature::deserialize(name).ok())
                    .collect()
            }),
            data_collection: choice("data_collection")
                .map(|choice| choice.as_bool().unwrap_or(false)),
        }
    }
}

#[derive(Clone)]
struct State {
    stored: Stored,
    remotely_disabled: FeatureSet,
}

struct Inner {
    storage: Arc<dyn Storage>,
    default_enabled: FeatureSet,
    opt_in_required: bool,
    analytics_allowed: bool,
    state: RwLock<State>,
    changes: Emitter<FeatureSet>,
    /// Held for a whole change, so observers see changes in order.
    observers: Mutex<Observers>,
}

type Observer = Arc<dyn Fn(&FeatureSet) + Send + Sync>;

#[derive(Default)]
struct Observers {
    next_id: u64,
    by_id: BTreeMap<u64, Observer>,
}

/// Ends the observation when dropped.
#[must_use]
pub struct PrivacyObservation {
    privacy: PrivacyManager,
    id: u64,
}

impl Drop for PrivacyObservation {
    fn drop(&mut self) {
        self.privacy.0.observers.lock().by_id.remove(&self.id);
    }
}

/// Decides which features may collect or send data.
#[derive(Clone)]
pub struct PrivacyManager(Arc<Inner>);

impl PrivacyManager {
    pub fn new(storage: Arc<dyn Storage>, config: &Config) -> Result<Self> {
        let stored = storage.get(KEY)?;
        let stored = stored.as_ref().map(Stored::parse).unwrap_or_default();
        Ok(Self(Arc::new(Inner {
            storage,
            default_enabled: config.enabled_features.clone(),
            opt_in_required: config.data_collection_opt_in,
            analytics_allowed: !config.disable_analytics,
            state: RwLock::new(State {
                stored,
                remotely_disabled: FeatureSet::new(),
            }),
            changes: Emitter::default(),
            observers: Mutex::default(),
        })))
    }

    /// The features in effect, after data collection and remote switches are applied. They decide
    /// what may be collected, used and sent.
    pub fn enabled(&self) -> FeatureSet {
        let state = self.0.state.read();
        let mut features = self.chosen_in(&state);
        features.retain(|feature| !state.remotely_disabled.contains(feature));
        features
    }

    /// The features the app and the user chose, none without data collection. They decide what may
    /// stay stored: a feature that Airship switched off remotely is still chosen, because that
    /// switch may be lifted by the next app config.
    pub fn chosen(&self) -> FeatureSet {
        self.chosen_in(&self.0.state.read())
    }

    pub fn is_enabled(&self, feature: Feature) -> bool {
        self.enabled().contains(&feature)
    }

    pub fn require(&self, feature: Feature) -> Result<()> {
        if !self.is_data_collection_enabled() {
            return Err(Error::DataCollectionDisabled);
        }
        if self.is_enabled(feature) {
            Ok(())
        } else {
            Err(Error::FeatureDisabled(feature))
        }
    }

    /// A feature that is switched off remotely takes effect once that switch is lifted.
    ///
    /// Fails with `AnalyticsDisabled`, and changes nothing, when `features` has analytics but the
    /// configuration rules them out.
    pub fn enable(&self, features: impl IntoIterator<Item = Feature>) -> Result<()> {
        let features: FeatureSet = features.into_iter().collect();
        if !self.0.analytics_allowed && features.contains(&Feature::Analytics) {
            return Err(Error::AnalyticsDisabled);
        }
        self.update(|enabled| enabled.extend(features))
    }

    pub fn disable(&self, features: impl IntoIterator<Item = Feature>) -> Result<()> {
        let features: FeatureSet = features.into_iter().collect();
        self.update(|enabled| enabled.retain(|f| !features.contains(f)))
    }

    pub fn is_data_collection_enabled(&self) -> bool {
        self.data_collection(&self.0.state.read())
    }

    /// Fails with `FeatureCannotEnable` when it is turned on while no feature is enabled.
    pub fn set_data_collection_enabled(&self, enabled: bool) -> Result<()> {
        self.change(|state| {
            if enabled && self.available(state).is_empty() {
                return Err(Error::FeatureCannotEnable);
            }
            state.stored.data_collection = Some(enabled);
            self.0.storage.write(KEY, &state.stored)
        })
    }

    /// Applies the switches Airship sends in app config. They last until the next app config.
    pub fn set_remotely_disabled(&self, features: FeatureSet) {
        let _ = self.change(|state| {
            state.remotely_disabled = features;
            Ok(())
        });
    }

    /// Emits the features in effect each time they change.
    pub fn changes(&self) -> EventStream<FeatureSet> {
        self.0.changes.subscribe()
    }

    /// Runs `observer` with the [chosen](Self::chosen) features during each change of them or of
    /// the ones in effect, before the call that made the change returns. Data accepted after a
    /// feature came back on is then never mistaken for data from before it went off. The observer
    /// must not change privacy settings, and must not drop its own observation.
    pub fn observe(
        &self,
        observer: impl Fn(&FeatureSet) + Send + Sync + 'static,
    ) -> PrivacyObservation {
        let mut observers = self.0.observers.lock();
        let id = observers.next_id;
        observers.next_id += 1;
        observers.by_id.insert(id, Arc::new(observer));
        PrivacyObservation {
            privacy: self.clone(),
            id,
        }
    }

    fn data_collection(&self, state: &State) -> bool {
        state
            .stored
            .data_collection
            .unwrap_or(!self.0.opt_in_required)
    }

    fn locally_enabled(&self, state: &State) -> FeatureSet {
        state
            .stored
            .enabled
            .clone()
            .unwrap_or_else(|| self.0.default_enabled.clone())
    }

    fn chosen_in(&self, state: &State) -> FeatureSet {
        if self.data_collection(state) {
            self.available(state)
        } else {
            FeatureSet::new()
        }
    }

    /// What the user chose, as far as the configuration allows it.
    fn available(&self, state: &State) -> FeatureSet {
        let mut features = self.locally_enabled(state);
        if !self.0.analytics_allowed {
            features.remove(&Feature::Analytics);
        }
        features
    }

    fn update(&self, edit: impl FnOnce(&mut FeatureSet)) -> Result<()> {
        self.change(|state| {
            let mut enabled = self.locally_enabled(state);
            edit(&mut enabled);
            state.stored.enabled = Some(enabled);
            self.0.storage.write(KEY, &state.stored)
        })
    }

    fn change(&self, apply: impl FnOnce(&mut State) -> Result<()>) -> Result<()> {
        let observers = self.0.observers.lock();
        let (chosen_before, before) = (self.chosen(), self.enabled());
        let mut next = self.0.state.read().clone();
        apply(&mut next)?;
        *self.0.state.write() = next;
        let (chosen, after) = (self.chosen(), self.enabled());
        if chosen_before != chosen || before != after {
            for observer in observers.by_id.values() {
                observer(&chosen);
            }
        }
        if before != after {
            self.0.changes.emit(after);
        }
        Ok(())
    }
}
