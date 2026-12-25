//! Automation schedules made on this device, by an action or a clicked push.
//!
//! The automation engine reads schedules from remote data. [`LocalSchedules`] stands between the
//! two: it passes remote data on with the local schedules added and the cancelled ones left out.

use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
};

use airship_core::{
    CoreContext, Error, Feature, PrivacyObservation, Result, StorageExt,
    clock::{iso8601, parse_iso8601},
    runtime::TaskGuard,
    seams::{
        RemoteDataFeed, RemoteDataInfo, RemoteDataPayload, RemoteDataSnapshot, RemoteDataSource,
    },
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;
use uuid::Uuid;

use crate::actions::Cancellation;

const KEY: &str = "airship.schedules";
/// Both the type of the payload and the key of the list in it.
const PAYLOAD: &str = "in_app_messages";
/// Marks remote data that never came from a server.
const LOCAL_URL: &str = "airship-local:";
const PUSH_SOURCE: &str = "push-action";
const KEPT_PUSH_SCENES: usize = 3;
const SCENE_LIFETIME_MS: i64 = 24 * 60 * 60 * 1000;

/// A scene to show once, as soon as the app is in the foreground.
pub(crate) struct LandingScene {
    pub id: String,
    pub layout: Value,
    pub reporting_context: Option<Value>,
    pub product_id: Option<String>,
    pub is_from_push: bool,
}

#[derive(Clone)]
pub(crate) struct LocalSchedules(Arc<Inner>);

struct Inner {
    core: CoreContext,
    remote: Arc<dyn RemoteDataFeed>,
    stored: Mutex<Stored>,
    merged: watch::Sender<Arc<RemoteDataSnapshot>>,
    following: Mutex<Option<TaskGuard>>,
    withdrawal: Mutex<Option<PrivacyObservation>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    schedules: Vec<Value>,
    /// Ids that must not run any more. Never forgotten, as remote data may list a schedule for the
    /// first time or again later. They say nothing about the user, so they stay without consent.
    cancelled: BTreeSet<String>,
}

impl LocalSchedules {
    pub fn new(core: CoreContext, remote: Arc<dyn RemoteDataFeed>) -> Result<Self> {
        let mut updates = remote.watch();
        let inner = Arc::new(Inner {
            stored: Mutex::new(core.storage.read(KEY)?.unwrap_or_default()),
            merged: watch::Sender::default(),
            following: Mutex::default(),
            withdrawal: Mutex::default(),
            core,
            remote,
        });
        updates.mark_unchanged();
        inner.merge(&inner.stored.lock());

        let this = Arc::downgrade(&inner);
        let withdrawal = inner.core.privacy.observe(move |chosen| {
            if !chosen.contains(&Feature::InAppAutomation)
                && let Some(inner) = this.upgrade()
            {
                inner.forget_schedules();
            }
        });
        *inner.withdrawal.lock() = Some(withdrawal);
        if !(inner.core.privacy.chosen()).contains(&Feature::InAppAutomation) {
            inner.forget_schedules();
        }

        let this = Arc::downgrade(&inner);
        *inner.following.lock() = Some(inner.core.runtime.spawn(async move {
            while updates.changed().await.is_ok() {
                let Some(inner) = Weak::upgrade(&this) else {
                    break;
                };
                inner.merge(&inner.stored.lock());
            }
        }));
        Ok(Self(inner))
    }

    /// Adds a schedule in the format remote data uses, or replaces the one with the same id.
    /// Returns its id. Fails while the user has not agreed to in-app automation.
    pub fn add(&self, mut schedule: Value) -> Result<String> {
        let inner = &self.0;
        if !schedule["triggers"].is_array() {
            return Err(Error::InvalidValue("a schedule needs triggers".into()));
        }
        let id = match id_of(&schedule) {
            Some(id) => id.to_owned(),
            None => {
                let id = Uuid::new_v4().to_string();
                schedule["id"] = id.as_str().into();
                id
            }
        };
        if schedule.get("created").is_none() {
            schedule["created"] = iso8601(inner.core.clock.now_ms()).into();
        }
        inner.change(|stored| {
            // Under the lock, so that nothing is added behind the back of `forget_schedules`.
            inner.core.privacy.require(Feature::InAppAutomation)?;
            stored.cancelled.remove(&id);
            stored
                .schedules
                .retain(|known| id_of(known) != Some(id.as_str()));
            stored.schedules.push(schedule);
            stored.drop_surplus_push_scenes();
            Ok(())
        })?;
        Ok(id)
    }

    pub fn show_scene(&self, scene: LandingScene) -> Result<String> {
        let now_ms = self.0.core.clock.now_ms();
        let mut schedule = json!({
            "id": scene.id,
            "type": "in_app_message",
            "created": iso8601(now_ms),
            "last_updated": iso8601(now_ms),
            "end": iso8601(now_ms + SCENE_LIFETIME_MS),
            "priority": i32::MIN,
            "bypass_holdout_groups": true,
            // Fires in the session that is running too, unlike a `foreground` trigger.
            "triggers": [{ "type": "active_session", "goal": 1 }],
            "message": {
                "name": format!("Scene Landing Page ({})", scene.id),
                "display_type": "layout",
                "display": { "layout": scene.layout },
                "display_behavior": "immediate",
            },
        });
        if scene.is_from_push {
            schedule["message"]["source"] = PUSH_SOURCE.into();
        }
        if let Some(context) = scene.reporting_context {
            schedule["reporting_context"] = context;
        }
        if let Some(product) = scene.product_id {
            schedule["product_id"] = product.into();
        }
        self.add(schedule)
    }

    /// Schedules that are only named by their group or as actions must be known by now. Ids may be
    /// cancelled ahead of the schedule.
    pub fn cancel(&self, which: &Cancellation) -> Result<()> {
        let is_meant = |schedule: &Value| match which {
            Cancellation::AllActions => schedule["type"] == "actions",
            Cancellation::Some { ids, groups } => {
                id_of(schedule).is_some_and(|id| ids.contains(id))
                    || schedule["group"]
                        .as_str()
                        .is_some_and(|group| groups.contains(group))
            }
        };
        let remote = self.0.remote.watch().borrow().clone();
        self.0.change(|stored| {
            stored.schedules.retain(|schedule| !is_meant(schedule));
            let cancelled = remote_schedules(&remote).filter(|schedule| is_meant(schedule));
            stored
                .cancelled
                .extend(cancelled.filter_map(id_of).map(Into::into));
            if let Cancellation::Some { ids, .. } = which {
                stored.cancelled.extend(ids.iter().cloned());
            }
            Ok(())
        })
    }

    /// Forgets schedules that are over: the ones in `finished`, and those past their end.
    pub fn prune(&self, finished: &BTreeSet<String>) -> Result<()> {
        let now_ms = self.0.core.clock.now_ms();
        self.0.change(|stored| {
            stored.schedules.retain(|schedule| {
                let has_ended = schedule["end"]
                    .as_str()
                    .and_then(parse_iso8601)
                    .is_some_and(|end_ms| end_ms <= now_ms);
                !has_ended && !id_of(schedule).is_some_and(|id| finished.contains(id))
            });
            Ok(())
        })
    }
}

#[async_trait]
impl RemoteDataFeed for LocalSchedules {
    fn watch(&self) -> watch::Receiver<Arc<RemoteDataSnapshot>> {
        self.0.merged.subscribe()
    }

    async fn is_current(&self, info: &RemoteDataInfo) -> bool {
        info.url == LOCAL_URL || self.0.remote.is_current(info).await
    }

    async fn mark_outdated(&self, info: &RemoteDataInfo) {
        if info.url != LOCAL_URL {
            self.0.remote.mark_outdated(info).await;
        }
    }
}

impl Inner {
    fn change(&self, edit: impl FnOnce(&mut Stored) -> Result<()>) -> Result<()> {
        let mut stored = self.stored.lock();
        let mut next = stored.clone();
        edit(&mut next)?;
        if next == *stored {
            return Ok(());
        }
        self.core.storage.write(KEY, &next)?;
        *stored = next;
        self.merge(&stored);
        Ok(())
    }

    /// What was scheduled for the user goes with the consent, even if that cannot be saved.
    fn forget_schedules(&self) {
        let mut stored = self.stored.lock();
        if stored.schedules.is_empty() {
            return;
        }
        stored.schedules.clear();
        if let Err(error) = self.core.storage.write(KEY, &*stored) {
            tracing::warn!(%error, "schedules left in storage without consent");
        }
        self.merge(&stored);
    }

    /// The borrow of `stored` keeps two merges from overtaking each other.
    fn merge(&self, stored: &Stored) {
        let merged = stored.merged_with(&self.remote.watch().borrow());
        self.merged.send_if_modified(|current| {
            let is_new = !Arc::ptr_eq(current, &merged) && **current != *merged;
            *current = merged;
            is_new
        });
    }
}

impl Stored {
    fn merged_with(&self, remote: &Arc<RemoteDataSnapshot>) -> Arc<RemoteDataSnapshot> {
        if *self == Self::default() {
            return remote.clone();
        }
        let mut merged = RemoteDataSnapshot::clone(remote);
        for payload in &mut merged.payloads {
            if payload.payload_type == PAYLOAD
                && let Some(Value::Array(schedules)) = payload.data.get_mut(PAYLOAD)
            {
                schedules.retain(|schedule| {
                    !id_of(schedule).is_some_and(|id| self.cancelled.contains(id))
                });
            }
        }
        merged.payloads.push(RemoteDataPayload {
            payload_type: PAYLOAD.into(),
            timestamp_ms: 0,
            data: json!({ PAYLOAD: self.schedules }),
            info: RemoteDataInfo {
                url: LOCAL_URL.into(),
                last_modified: None,
                source: RemoteDataSource::App,
                contact_id: None,
            },
        });
        Arc::new(merged)
    }

    fn drop_surplus_push_scenes(&mut self) {
        let is_push_scene = |schedule: &Value| schedule["message"]["source"] == PUSH_SOURCE;
        let count = self.schedules.iter().filter(|it| is_push_scene(it)).count();
        let mut surplus = count.saturating_sub(KEPT_PUSH_SCENES);
        self.schedules.retain(|schedule| {
            let is_dropped = surplus > 0 && is_push_scene(schedule);
            surplus -= usize::from(is_dropped);
            !is_dropped
        });
    }
}

fn id_of(schedule: &Value) -> Option<&str> {
    schedule.get("id")?.as_str().filter(|id| !id.is_empty())
}

fn remote_schedules(remote: &RemoteDataSnapshot) -> impl Iterator<Item = &Value> {
    remote
        .of_type(PAYLOAD)
        .filter_map(|payload| payload.data.get(PAYLOAD)?.as_array())
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use airship_core::testing::{TestHarness, harness};

    use super::*;

    struct Feed(watch::Sender<Arc<RemoteDataSnapshot>>);

    #[async_trait]
    impl RemoteDataFeed for Feed {
        fn watch(&self) -> watch::Receiver<Arc<RemoteDataSnapshot>> {
            self.0.subscribe()
        }

        async fn is_current(&self, _info: &RemoteDataInfo) -> bool {
            false
        }

        async fn mark_outdated(&self, _info: &RemoteDataInfo) {}
    }

    fn listing(schedules: Value) -> Arc<RemoteDataSnapshot> {
        Arc::new(RemoteDataSnapshot {
            is_loaded: true,
            is_confirmed: true,
            payloads: vec![RemoteDataPayload {
                payload_type: PAYLOAD.into(),
                timestamp_ms: 1,
                data: json!({ PAYLOAD: schedules }),
                info: RemoteDataInfo {
                    url: "https://ferry.example".into(),
                    last_modified: None,
                    source: RemoteDataSource::App,
                    contact_id: None,
                },
            }],
        })
    }

    fn open(harness: &TestHarness, feed: &Arc<Feed>) -> LocalSchedules {
        LocalSchedules::new(harness.context.clone(), feed.clone()).expect("schedules")
    }

    fn ids(schedules: &LocalSchedules) -> Vec<String> {
        let snapshot = schedules.watch().borrow().clone();
        remote_schedules(&snapshot)
            .filter_map(id_of)
            .map(Into::into)
            .collect()
    }

    fn some_ids(ids: &[&str]) -> Cancellation {
        Cancellation::Some {
            ids: ids.iter().map(|id| (*id).into()).collect(),
            groups: BTreeSet::new(),
        }
    }

    #[tokio::test]
    async fn local_and_cancelled_schedules_survive_a_restart_and_a_new_listing() {
        let harness = harness();
        let remote = json!([{ "id": "a" }, { "id": "b", "group": "tips" }, { "id": "c" }]);
        let feed = Arc::new(Feed(watch::Sender::new(listing(remote.clone()))));
        let schedules = open(&harness, &feed);
        assert_eq!(ids(&schedules), ["a", "b", "c"]);

        let added = schedules.add(json!({ "id": "mine", "triggers": [] }));
        assert_eq!(added.as_deref(), Ok("mine"));
        schedules.cancel(&some_ids(&["a"])).expect("cancel");
        let tips = Cancellation::Some {
            ids: BTreeSet::new(),
            groups: ["tips".to_owned()].into(),
        };
        schedules.cancel(&tips).expect("cancel");
        assert_eq!(ids(&schedules), ["c", "mine"]);
        drop(schedules);

        let schedules = open(&harness, &feed);
        assert_eq!(ids(&schedules), ["c", "mine"]);
        let mut updates = schedules.watch();
        feed.0
            .send_replace(listing(json!([{ "id": "a" }, { "id": "d" }])));
        updates.changed().await.expect("an update");
        assert_eq!(ids(&schedules), ["d", "mine"]);

        // Listed again, for example for another locale.
        feed.0.send_replace(listing(remote));
        updates.changed().await.expect("an update");
        assert_eq!(ids(&schedules), ["c", "mine"]);
    }

    #[tokio::test]
    async fn an_id_can_be_cancelled_ahead_and_scheduled_again() {
        let harness = harness();
        let feed = Arc::new(Feed(watch::Sender::new(listing(json!([])))));
        let schedules = open(&harness, &feed);
        schedules.cancel(&some_ids(&["a"])).expect("cancel");
        let mine = json!({ "id": "mine", "triggers": [] });
        schedules.add(mine.clone()).expect("a schedule");
        schedules.cancel(&some_ids(&["mine"])).expect("cancel");
        assert!(ids(&schedules).is_empty());

        schedules.add(mine).expect("a schedule");
        let mut updates = schedules.watch();
        feed.0
            .send_replace(listing(json!([{ "id": "a" }, { "id": "b" }])));
        updates.changed().await.expect("an update");
        assert_eq!(ids(&schedules), ["b", "mine"]);
    }

    #[tokio::test]
    async fn schedules_go_with_the_feature_and_cancellations_stay() {
        let harness = harness();
        let feed = Arc::new(Feed(watch::Sender::new(listing(json!([{ "id": "a" }])))));
        let schedules = open(&harness, &feed);
        let mine = json!({ "id": "mine", "triggers": [] });
        schedules.add(mine.clone()).expect("a schedule");
        schedules.cancel(&some_ids(&["a"])).expect("cancel");

        let privacy = &harness.context.privacy;
        privacy.disable([Feature::InAppAutomation]).expect("off");
        assert!(ids(&schedules).is_empty());
        let refused = schedules.add(mine);
        assert_eq!(
            refused,
            Err(Error::FeatureDisabled(Feature::InAppAutomation))
        );
        privacy.enable([Feature::InAppAutomation]).expect("on");
        assert!(ids(&schedules).is_empty());
    }

    #[tokio::test]
    async fn schedules_outlast_a_remote_switch_off_and_a_restart_during_it() {
        let harness = harness();
        let feed = Arc::new(Feed(watch::Sender::new(listing(json!([])))));
        let schedules = open(&harness, &feed);
        let mine = json!({ "id": "mine", "triggers": [] });
        schedules.add(mine).expect("a schedule");

        let privacy = &harness.context.privacy;
        privacy.set_remotely_disabled([Feature::InAppAutomation].into());
        assert_eq!(ids(&schedules), ["mine"]);
        drop(schedules);
        let schedules = open(&harness, &feed);
        assert_eq!(ids(&schedules), ["mine"]);

        // The user's own opt-out counts during the switch-off too.
        privacy.disable([Feature::InAppAutomation]).expect("off");
        assert!(ids(&schedules).is_empty());
    }

    #[tokio::test]
    async fn only_the_newest_push_scenes_are_kept_and_all_end_after_a_day() {
        let harness = harness();
        let feed = Arc::new(Feed(watch::Sender::new(listing(json!([])))));
        let schedules = open(&harness, &feed);
        for id in ["1", "2", "3", "4"] {
            schedules
                .show_scene(LandingScene {
                    id: id.into(),
                    layout: json!({}),
                    reporting_context: None,
                    product_id: None,
                    is_from_push: true,
                })
                .expect("a schedule");
        }
        assert_eq!(ids(&schedules), ["2", "3", "4"]);
        schedules.prune(&["3".to_owned()].into()).expect("prune");
        assert_eq!(ids(&schedules), ["2", "4"]);
        harness
            .clock
            .advance(std::time::Duration::from_secs(86_400));
        schedules.prune(&BTreeSet::new()).expect("prune");
        assert!(ids(&schedules).is_empty());
    }

    #[tokio::test]
    async fn the_action_schedules_can_be_cancelled_all_at_once() {
        let harness = harness();
        let remote = json!([{ "id": "a", "type": "actions" }, { "id": "b", "type": "deferred" }]);
        let feed = Arc::new(Feed(watch::Sender::new(listing(remote))));
        let schedules = open(&harness, &feed);
        schedules
            .add(json!({ "id": "mine", "type": "actions", "triggers": [] }))
            .expect("a schedule");
        schedules.cancel(&Cancellation::AllActions).expect("cancel");
        assert_eq!(ids(&schedules), ["b"]);
    }

    #[tokio::test]
    async fn dropping_the_schedules_stops_following_remote_data() {
        let harness = harness();
        let feed = Arc::new(Feed(watch::Sender::new(listing(json!([])))));
        let schedules = open(&harness, &feed);
        drop(schedules);
        feed.0.closed().await;
    }
}
