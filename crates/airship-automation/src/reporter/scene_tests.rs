use std::sync::Arc;

use airship_core::{
    Result,
    seams::{AnalyticsEvent, EventSink, MeteredUsage},
    testing::harness,
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use super::{InAppReporter, Outbox, ReportInfo};
use crate::history::DisplayHistory;

#[derive(Default)]
struct Sent {
    events: Mutex<Vec<(String, Value)>>,
    usage: Mutex<Vec<MeteredUsage>>,
}

#[async_trait]
impl EventSink for Sent {
    async fn record(&self, event: AnalyticsEvent) -> Result<()> {
        self.events
            .lock()
            .push((event.event_type, event.body.into()));
        Ok(())
    }

    async fn record_usage(&self, usage: MeteredUsage) -> Result<()> {
        self.usage.lock().push(usage);
        Ok(())
    }
}

#[tokio::test]
async fn a_scenes_own_reports_share_the_envelope_and_the_display_history() {
    let core = harness().context;
    let info = ReportInfo {
        schedule_id: "survey".into(),
        trigger_session_id: "session".into(),
        campaigns: Some(json!({ "categories": ["trips"] })),
        reporting_context: None,
        experiments: Vec::new(),
        product_id: Some("in_app_message".into()),
        contact_id: None,
        is_reporting_enabled: true,
        is_embedded: false,
    };
    let sent = Arc::new(Sent::default());
    let (outbox, deliver) = Outbox::new(sent.clone());
    let reporter = InAppReporter::new(
        core.clone(),
        info,
        DisplayHistory::load(core),
        outbox.clone(),
    );
    let pager = json!({ "identifier": "pages", "page_identifier": "welcome" });
    let layout = Map::from_iter([("pager".to_owned(), pager.clone())]);

    reporter.scene_reported("in_app_display", json!({}), Map::new());
    reporter.scene_reported(
        "in_app_button_tap",
        json!({ "button_identifier": "start" }),
        layout.clone(),
    );
    let resolution = json!({ "resolution": { "type": "user_dismissed", "display_time": "1.250" } });
    reporter.scene_reported("in_app_resolution", resolution.clone(), layout.clone());
    reporter.scene_reported("in_app_resolution", resolution, layout);
    drop((reporter, outbox));
    deliver.await;

    let events = sent.events.lock();
    let kinds: Vec<_> = events.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["in_app_display", "in_app_button_tap", "in_app_resolution"]
    );
    let (_, tap) = &events[1];
    assert_eq!(
        tap["id"],
        json!({ "message_id": "survey", "campaigns": { "categories": ["trips"] } })
    );
    assert_eq!(tap["button_identifier"], "start");
    assert_eq!(tap["context"]["pager"], pager);
    assert_eq!(tap["context"]["display"]["trigger_session_id"], "session");
    assert_eq!(events[2].1["resolution"]["display_time"], "1.250");
    let usage = sent.usage.lock();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].entity_id, "survey");
}
