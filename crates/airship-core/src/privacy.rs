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

/// The stored choice: the features that are on.
#[derive(Serialize)]
struct Document<'a> {
    features: &'a FeatureSet,
}

/// Reads the stored choice. Names from a newer version are skipped. Anything else unreadable
/// counts as switched off, because the lost choice may have been an opt-out.
fn parse(document: &Value) -> FeatureSet {
    let names = document["features"].as_array().into_iter().flatten();
    names
        .filter_map(|name| Feature::deserialize(name).ok())
        .collect()
}

#[derive(Clone)]
struct State {
    /// `None` until the app or the user chooses. The default counts until then. Opt-in mode
    /// starts with the choice of nothing.
    stored: Option<FeatureSet>,
    remotely_disabled: FeatureSet,
}

struct Inner {
    storage: Arc<dyn Storage>,
    /// What is on while nothing is stored.
    default_enabled: FeatureSet,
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
        let stored = match storage.get(KEY)? {
            Some(document) => Some(parse(&document)),
            // A later version of the app may leave opt-in mode. Who was never asked did not agree.
            None if config.data_collection_opt_in => {
                let features = FeatureSet::new();
                let document = Document {
                    features: &features,
                };
                storage.write(KEY, &document)?;
                Some(features)
            }
            None => None,
        };
        Ok(Self(Arc::new(Inner {
            storage,
            default_enabled: config.enabled_features.clone(),
            analytics_allowed: !config.disable_analytics,
            state: RwLock::new(State {
                stored,
                remotely_disabled: FeatureSet::new(),
            }),
            changes: Emitter::default(),
            observers: Mutex::default(),
        })))
    }

    /// The features in effect, after remote switches are applied. They decide what may be
    /// collected, used and sent.
    pub fn enabled(&self) -> FeatureSet {
        let state = self.0.state.read();
        let mut features = self.chosen_in(&state);
        features.retain(|feature| !state.remotely_disabled.contains(feature));
        features
    }

    /// The features the app and the user chose, as far as the configuration allows them. They
    /// decide what may stay stored: a feature that Airship switched off remotely is still chosen,
    /// because that switch may be lifted by the next app config.
    pub fn chosen(&self) -> FeatureSet {
        self.chosen_in(&self.0.state.read())
    }

    pub fn is_enabled(&self, feature: Feature) -> bool {
        self.enabled().contains(&feature)
    }

    /// Fails while the feature is not in effect, with the error of its area in the Web SDK:
    /// `DataCollectionDisabled` for tags and attributes, `AnalyticsDisabled` for analytics unless
    /// no feature at all is in effect, which is `DataCollectionDisabled`, and `FeatureDisabled`
    /// for any other feature.
    pub fn require(&self, feature: Feature) -> Result<()> {
        let enabled = self.enabled();
        if enabled.contains(&feature) {
            return Ok(());
        }
        Err(match feature {
            Feature::TagsAndAttributes => Error::DataCollectionDisabled,
            Feature::Analytics if enabled.is_empty() => Error::DataCollectionDisabled,
            Feature::Analytics => Error::AnalyticsDisabled,
            Feature::Push
            | Feature::InAppAutomation
            | Feature::Contacts
            | Feature::FeatureFlags => Error::FeatureDisabled(feature),
        })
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

    /// Whether any feature is in effect. Also false while Airship has switched off remotely
    /// whatever was [`chosen`](Self::chosen). The Web SDK keeps no switch of its own for this either: its
    /// `setDataCollectionEnabled` stands for all features at once.
    pub fn is_data_collection_enabled(&self) -> bool {
        !self.enabled().is_empty()
    }

    /// Turns all features on, or all of them off: [`enable`](Self::enable) and
    /// [`disable`](Self::disable) with [`Feature::ALL`]. Where the configuration rules out
    /// analytics, it therefore cannot turn anything on.
    pub fn set_data_collection_enabled(&self, enabled: bool) -> Result<()> {
        if enabled {
            self.enable(Feature::ALL)
        } else {
            self.disable(Feature::ALL)
        }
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

    fn locally_enabled(&self, state: &State) -> FeatureSet {
        let stored = state.stored.clone();
        stored.unwrap_or_else(|| self.0.default_enabled.clone())
    }

    /// What the app and the user chose, as far as the configuration allows it.
    fn chosen_in(&self, state: &State) -> FeatureSet {
        let mut features = self.locally_enabled(state);
        if !self.0.analytics_allowed {
            features.remove(&Feature::Analytics);
        }
        features
    }

    fn update(&self, edit: impl FnOnce(&mut FeatureSet)) -> Result<()> {
        self.change(|state| {
            let mut features = self.locally_enabled(state);
            edit(&mut features);
            let document = Document {
                features: &features,
            };
            self.0.storage.write(KEY, &document)?;
            state.stored = Some(features);
            Ok(())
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
