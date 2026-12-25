use airship_core::Result;
use serde_json::Map;

use crate::{
    analytics::{Analytics, Tracked},
    custom_event::EVENT_TYPE,
};

/// What the push feature tells analytics.
///
/// Airship learns of a displayed push from the push service, so neither receiving nor dismissing
/// a notification is reported.
impl Analytics {
    /// The user clicked the body of a notification. Call this before
    /// [`foreground`](Self::foreground), so the new session is credited to the push.
    pub fn notification_clicked(&self, send_id: &str) -> Result<()> {
        let _recording = self.recorder.require_enabled()?;
        let now = self.moment();
        self.recorder
            .sessions
            .notification_opened(send_id.to_owned(), now.now_ms);
        let mut fields = Map::new();
        fields.insert("send_id".into(), send_id.into());
        self.recorder.report_web_event("click", fields, now.now_ms);
        Ok(())
    }

    /// The user clicked a button on a notification. Credits the next session like
    /// [`notification_clicked`](Self::notification_clicked).
    pub fn notification_button_clicked(&self, send_id: &str, button_id: &str) -> Result<Tracked> {
        let _recording = self.recorder.require_enabled()?;
        let now = self.moment();
        let mut data = Map::new();
        data.insert(
            "event_name".into(),
            format!("button--{}", button_id.to_lowercase()).into(),
        );
        data.insert(
            "interaction_type".into(),
            "ua_interactive_notification".into(),
        );
        data.insert("conversion_metadata".into(), send_id.into());
        data.insert("properties".into(), Map::new().into());
        let tracked = self.recorder.report(EVENT_TYPE, data, &now)?;
        self.recorder
            .sessions
            .notification_opened(send_id.to_owned(), now.now_ms);
        Ok(tracked)
    }
}
