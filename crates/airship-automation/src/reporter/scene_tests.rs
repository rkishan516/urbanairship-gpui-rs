use std::{pin::Pin, sync::Arc, time::Duration};

use airship_core::{
    Result,
    seams::{AnalyticsEvent, EventSink, MeteredUsage},
    testing::{TestHarness, harness},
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

const PAGES: [&str; 2] = ["welcome", "offer"];

struct Message {
    core: TestHarness,
    reporter: InAppReporter,
    sent: Arc<Sent>,
    deliver: BoxFuture,
}

type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

impl Message {
    fn new(is_embedded: bool) -> Self {
        let core = harness();
        let info = ReportInfo {
            schedule_id: "survey".into(),
            trigger_session_id: "session".into(),
            campaigns: Some(json!({ "categories": ["trips"] })),
            reporting_context: None,
            experiments: Vec::new(),
            product_id: Some("in_app_message".into()),
            contact_id: None,
            is_reporting_enabled: true,
            is_embedded,
        };
        let sent = Arc::new(Sent::default());
        let (outbox, deliver) = Outbox::new(sent.clone());
        let history = DisplayHistory::load(core.context.clone());
        Self {
            reporter: InAppReporter::new(core.context.clone(), info, history, outbox),
            core,
            sent,
            deliver: Box::pin(deliver),
        }
    }

    /// What a view reports of itself, with a context that knows no other view.
    fn report(&self, kind: &str, body: Value) {
        let pager = json!({ "identifier": "pages", "page_identifier": "own" });
        let layout = Map::from_iter([("pager".to_owned(), pager)]);
        self.reporter.scene_reported(kind, body, layout);
    }

    fn page(&self, index: usize) {
        let mut body = page(index);
        body["viewed_count"] = 1.into();
        body["completed"] = (index == 1).into();
        body["page_history"] = json!([]);
        self.report("in_app_page_view", body);
    }

    fn end(&self, resolution: &str) {
        let resolution = json!({ "type": resolution, "display_time": "9.000" });
        self.report("in_app_resolution", json!({ "resolution": resolution }));
        let own = json!({ "pager_identifier": "pages", "viewed_pages": [] });
        self.report("in_app_pager_summary", own);
    }

    async fn events(self) -> Vec<(String, Value)> {
        drop(self.reporter);
        self.deliver.await;
        std::mem::take(&mut self.sent.events.lock())
    }
}

fn page(index: usize) -> Value {
    json!({
        "pager_identifier": "pages",
        "page_identifier": PAGES[index],
        "page_index": index,
        "page_count": 2,
    })
}

fn visits(visits: &[(usize, &str)]) -> Value {
    let visit = |(index, time): &(usize, &str)| {
        json!({
            "page_identifier": PAGES[*index],
            "page_index": index,
            "display_time": time,
        })
    };
    visits.iter().map(visit).collect()
}

fn kinds(events: &[(String, Value)]) -> Vec<&str> {
    events.iter().map(|(kind, _)| kind.as_str()).collect()
}

#[tokio::test]
async fn a_scenes_own_reports_share_the_envelope_and_the_display_history() {
    let Message {
        reporter,
        sent,
        deliver,
        ..
    } = Message::new(false);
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
    drop(reporter);
    deliver.await;

    let events = sent.events.lock();
    assert_eq!(
        kinds(&events),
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

#[tokio::test]
async fn the_views_of_an_embedded_message_share_its_history() {
    let message = Message::new(true);
    let wait = |ms| message.core.clock.advance(Duration::from_millis(ms));
    message.report("in_app_display", json!({}));
    message.page(0);
    wait(1000);
    message.report("in_app_display", json!({}));
    message.page(0);
    wait(2000);
    message.page(1);
    message.report("in_app_pager_completed", page(1));
    wait(500);
    message.page(1);
    message.report("in_app_pager_completed", page(1));
    message.report("in_app_button_tap", json!({ "button_identifier": "start" }));
    wait(250);
    message.end("user_dismissed");
    message.end("user_dismissed");
    let sent = message.sent.clone();
    let events = message.events().await;

    assert_eq!(
        kinds(&events),
        [
            "in_app_display",
            "in_app_page_view",
            "in_app_display",
            "in_app_page_view",
            "in_app_page_view",
            "in_app_pager_completed",
            "in_app_page_view",
            "in_app_button_tap",
            "in_app_resolution",
            "in_app_pager_summary",
        ]
    );
    let views = events.iter().filter(|(kind, _)| kind == "in_app_page_view");
    let views: Vec<_> = views
        .map(|(_, view)| (&view["viewed_count"], &view["completed"]))
        .collect();
    assert_eq!(
        json!(views),
        json!([[1, false], [2, false], [1, true], [2, true]])
    );
    let before = visits(&[(0, "1.000"), (0, "2.000"), (1, "0.500")]);
    assert_eq!(events[6].1["page_history"], before);
    let context = json!({
        "identifier": "pages",
        "page_identifier": "offer",
        "page_index": 1,
        "completed": true,
        "count": 2,
        "page_history": before,
    });
    for (kind, event) in &events[6..] {
        assert_eq!(event["context"]["pager"], context, "{kind}");
    }
    let first: Vec<_> = events
        .iter()
        .filter(|(kind, _)| kind == "in_app_display")
        .map(|(_, event)| &event["context"]["display"]["is_first_display"])
        .collect();
    assert_eq!(first, [true, false]);
    let (_, resolution) = &events[8];
    assert_eq!(resolution["resolution"]["display_time"], "2.750");
    let all = visits(&[(0, "1.000"), (0, "2.000"), (1, "0.500"), (1, "0.250")]);
    assert_eq!(events[9].1["viewed_pages"], all);
    assert_eq!(sent.usage.lock().len(), 1);
}

#[tokio::test]
async fn a_completion_that_comes_before_its_page_view_is_one_visit() {
    let message = Message::new(true);
    message.page(0);
    message.core.clock.advance(Duration::from_millis(1000));
    message.report("in_app_pager_completed", page(1));
    message.page(1);
    message.core.clock.advance(Duration::from_millis(500));
    message.end("user_dismissed");
    let events = message.events().await;

    let (kind, completed) = &events[1];
    assert_eq!(kind, "in_app_pager_completed");
    assert_eq!(completed["context"]["pager"]["page_identifier"], "offer");
    assert_eq!(events[2].1["viewed_count"], 1);
    let all = visits(&[(0, "1.000"), (1, "0.500")]);
    assert_eq!(events[4].1["viewed_pages"], all);
}
