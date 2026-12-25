//! Turns what happens to a displayed message into `in_app_*` events.

mod form;
mod outbox;
mod pager;
#[cfg(test)]
mod scene_tests;

use std::{collections::HashSet, sync::Arc};

use airship_core::{
    ContactId, CoreContext, Permission, PermissionStatus,
    seams::{AnalyticsEvent, MeteredUsage},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

pub use form::{Form, FormAnswer, FormAnswers};
pub(crate) use outbox::Outbox;
pub use pager::{PageSwipe, PageView};

use crate::history::{DisplayContext, DisplayHistory};
use pager::Pagers;

/// Everything reports about one execution need. Stored while it runs, so that an interrupted
/// one can still be reported after a restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ReportInfo {
    pub schedule_id: String,
    pub trigger_session_id: String,
    pub campaigns: Option<Value>,
    pub reporting_context: Option<Value>,
    pub experiments: Vec<Value>,
    pub product_id: Option<String>,
    pub contact_id: Option<ContactId>,
    pub is_reporting_enabled: bool,
    pub is_embedded: bool,
}

/// How a display ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// A button closed the message.
    ButtonClick {
        id: String,
    },
    /// A tap on the message itself, which legacy banners allow.
    MessageClick,
    UserDismissed,
    TimedOut,
}

/// Why a message that fired was never displayed, or not to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Withheld {
    Interrupted,
    Control,
    VariantControl,
    VariantMiss,
}

/// Reports on one display of one message. Clones report on the same display.
///
/// Calls return at once and never fail: events are sent in order in the background. The most
/// recently used pager and form are attached to each event.
#[derive(Clone)]
pub struct InAppReporter(Arc<Inner>);

struct Inner {
    core: CoreContext,
    info: ReportInfo,
    history: DisplayHistory,
    outbox: Outbox,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    displayed_ms: Option<i64>,
    display: Option<DisplayContext>,
    is_resolved: bool,
    pagers: Pagers,
    form: Option<Form>,
    submitted_forms: HashSet<String>,
}

impl State {
    /// How long the message has been on screen since its last display.
    fn shown_ms(&self, now_ms: i64) -> i64 {
        self.displayed_ms.map_or(0, |since| now_ms - since)
    }
}

impl InAppReporter {
    pub(crate) fn new(
        core: CoreContext,
        info: ReportInfo,
        history: DisplayHistory,
        outbox: Outbox,
    ) -> Self {
        Self(Arc::new(Inner {
            core,
            info,
            history,
            outbox,
            state: Mutex::default(),
        }))
    }

    /// The message is on screen. Call it again each time an embedded message comes back.
    pub fn displayed(&self) {
        self.begin_display(None);
    }

    /// Records what a scene that keeps its own state reports. `layout` is where in the scene it
    /// happened, and replaces the pager and form this reporter would attach.
    ///
    /// Displays and resolutions count as they do with [`Self::displayed`] and
    /// [`Self::resolved`]. For one display use either this or the other methods, not both.
    ///
    /// Several views may show an embedded message, together or one after the other. Their pages
    /// become one history here, whatever each view counted: `layout` and `body` are corrected,
    /// and what a view repeats of another is left out.
    pub fn scene_reported(&self, event_type: &str, mut body: Value, layout: Map<String, Value>) {
        if event_type == "in_app_display" {
            return self.begin_display(Some(layout));
        }
        let mut state = self.0.state.lock();
        let is_resolution = event_type == "in_app_resolution";
        if is_resolution && std::mem::replace(&mut state.is_resolved, true) {
            return;
        }
        if self.0.info.is_embedded {
            let now_ms = self.now_ms();
            if is_resolution {
                body["resolution"]["display_time"] = display_time(state.shown_ms(now_ms)).into();
            }
            match state.pagers.merge(event_type, body, now_ms) {
                Some(merged) => body = merged,
                None => return,
            }
        }
        let layout = self.with_shared_pager(&state, layout);
        self.send(&state, event_type, body, layout);
    }

    fn with_shared_pager(
        &self,
        state: &State,
        mut layout: Map<String, Value>,
    ) -> Map<String, Value> {
        if self.0.info.is_embedded
            && let Some(pager) = state.pagers.context(self.now_ms())
        {
            layout.insert("pager".into(), pager);
        }
        layout
    }

    fn begin_display(&self, layout: Option<Map<String, Value>>) {
        let Inner { info, .. } = &*self.0;
        let (display, is_impression) = self.0.history.displayed(
            &info.schedule_id,
            &info.trigger_session_id,
            info.is_embedded,
        );
        let now_ms = self.now_ms();
        let mut state = self.0.state.lock();
        state.displayed_ms = Some(now_ms);
        state.display = Some(display);
        let layout = match layout {
            Some(layout) => self.with_shared_pager(&state, layout),
            None => self.layout_context(&state),
        };
        self.send(&state, "in_app_display", json!({}), layout);
        if let Some(product) = info.product_id.clone().filter(|_| is_impression) {
            self.0.outbox.send_usage(MeteredUsage {
                event_id: Uuid::new_v4().to_string(),
                usage_type: "in_app_experience_impression".into(),
                product,
                entity_id: info.schedule_id.clone(),
                reporting_context: info.reporting_context.clone(),
                contact_id: info.contact_id.clone(),
                timestamp_ms: now_ms,
            });
        }
    }

    /// The message left the screen. Only the first call counts.
    pub fn resolved(&self, resolution: Resolution) {
        let now_ms = self.now_ms();
        let mut state = self.0.state.lock();
        if std::mem::replace(&mut state.is_resolved, true) {
            return;
        }
        let mut body = match &resolution {
            Resolution::ButtonClick { id } => json!({ "type": "button_click", "button_id": id }),
            Resolution::MessageClick => json!({ "type": "message_click" }),
            Resolution::UserDismissed => json!({ "type": "user_dismissed" }),
            Resolution::TimedOut => json!({ "type": "timed_out" }),
        };
        body["display_time"] = display_time(state.shown_ms(now_ms)).into();
        self.record(&state, "in_app_resolution", json!({ "resolution": body }));
        if resolution == Resolution::TimedOut {
            return;
        }
        for (pager, pages) in state.pagers.summaries(now_ms) {
            let body = json!({ "pager_identifier": pager, "viewed_pages": pages });
            self.record(&state, "in_app_pager_summary", body);
        }
    }

    pub fn button_tapped(&self, button_identifier: &str, reporting_metadata: Option<&Value>) {
        self.record_tap(
            "in_app_button_tap",
            "button_identifier",
            button_identifier,
            reporting_metadata,
        );
    }

    pub fn gesture(&self, gesture_identifier: &str, reporting_metadata: Option<&Value>) {
        self.record_tap(
            "in_app_gesture",
            "gesture_identifier",
            gesture_identifier,
            reporting_metadata,
        );
    }

    /// A page ran one of its automated actions.
    pub fn page_action(&self, action_identifier: &str, reporting_metadata: Option<&Value>) {
        self.record_tap(
            "in_app_page_action",
            "action_identifier",
            action_identifier,
            reporting_metadata,
        );
    }

    pub fn form_displayed(&self, form: Form) {
        let mut body = json!({
            "form_identifier": form.identifier,
            "form_type": form.report_type(),
        });
        if let Some(response_type) = &form.response_type {
            body["form_response_type"] = response_type.as_str().into();
        }
        let mut state = self.0.state.lock();
        state.form = Some(form);
        self.record(&state, "in_app_form_display", body);
    }

    /// An NPS form without a `score_id` counts as submitted but has no event, as on web.
    pub fn form_submitted(&self, form: Form, answers: &FormAnswers) {
        let report = answers.report(form.report_type());
        let is_reported = answers.is_reported(form.report_type());
        let forms = Map::from_iter([(form.identifier.clone(), report)]);
        let mut state = self.0.state.lock();
        state.submitted_forms.insert(form.identifier.clone());
        state.form = Some(form);
        if !is_reported {
            return;
        }
        self.record(&state, "in_app_form_result", json!({ "forms": forms }));
    }

    /// Reports before it that the pager was completed, the first time a view says so.
    pub fn page_viewed(&self, view: &PageView) {
        let mut state = self.0.state.lock();
        let has_completed = state.pagers.view(view, self.now_ms());
        let viewed = json!({
            "pager_identifier": view.pager_identifier,
            "page_index": view.page_index,
            "page_count": view.page_count,
            "viewed_count": state.pagers.views_of_page(&view.page_identifier),
            "page_identifier": view.page_identifier,
            "completed": state.pagers.is_completed(&view.pager_identifier),
        });
        if has_completed {
            let body = json!({
                "pager_identifier": view.pager_identifier,
                "page_index": view.page_index,
                "page_count": view.page_count,
                "page_identifier": view.page_identifier,
            });
            self.record(&state, "in_app_pager_completed", body);
        }
        self.record(&state, "in_app_page_view", viewed);
    }

    pub fn page_swiped(&self, swipe: &PageSwipe) {
        let body = json!({
            "pager_identifier": swipe.pager_identifier,
            "to_page_index": swipe.to_page_index,
            "to_page_identifier": swipe.to_page_identifier,
            "from_page_index": swipe.from_page_index,
            "from_page_identifier": swipe.from_page_identifier,
        });
        self.record(&self.0.state.lock(), "in_app_page_swipe", body);
    }

    /// The message asked for a permission.
    pub fn permission_result(
        &self,
        permission: &Permission,
        before: PermissionStatus,
        after: PermissionStatus,
    ) {
        let body = json!({
            "permission": permission,
            "starting_permission_status": before,
            "ending_permission_status": after,
        });
        self.record(&self.0.state.lock(), "in_app_permission_result", body);
    }

    fn record_tap(&self, event_type: &str, key: &str, id: &str, metadata: Option<&Value>) {
        let mut body = json!({ key: id });
        if let Some(metadata) = metadata {
            body["reporting_metadata"] = metadata.clone();
        }
        self.record(&self.0.state.lock(), event_type, body);
    }

    fn record(&self, state: &State, event_type: &str, body: Value) {
        self.send(state, event_type, body, self.layout_context(state));
    }

    fn layout_context(&self, state: &State) -> Map<String, Value> {
        let mut layout = Map::new();
        if let Some(form) = &state.form {
            let mut context = json!({
                "identifier": form.identifier,
                "type": form.report_type(),
                "submitted": state.submitted_forms.contains(&form.identifier),
            });
            if let Some(response_type) = &form.response_type {
                context["response_type"] = response_type.as_str().into();
            }
            layout.insert("form".into(), context);
        }
        if let Some(pager) = state.pagers.context(self.now_ms()) {
            layout.insert("pager".into(), pager);
        }
        layout
    }

    fn send(&self, state: &State, event_type: &str, body: Value, mut layout: Map<String, Value>) {
        if let Some(display) = &state.display {
            layout.insert("display".into(), json!(display));
        }
        self.0.info.send(&self.0.outbox, event_type, body, layout);
    }

    fn now_ms(&self) -> i64 {
        self.0.core.clock.now_ms()
    }
}

impl ReportInfo {
    /// Reports a resolution for a message nobody saw to its end.
    pub fn withheld(&self, outbox: &Outbox, reason: Withheld) {
        let reason = match reason {
            Withheld::Interrupted => "interrupted",
            Withheld::Control => "control",
            Withheld::VariantControl => "variant_control",
            Withheld::VariantMiss => "variant_miss",
        };
        let body = json!({ "resolution": { "type": reason, "display_time": display_time(0) } });
        self.send(outbox, "in_app_resolution", body, Map::new());
    }

    fn send(&self, outbox: &Outbox, event_type: &str, body: Value, layout: Map<String, Value>) {
        if !self.is_reporting_enabled {
            return;
        }
        let mut id = json!({ "message_id": self.schedule_id });
        if let Some(campaigns) = &self.campaigns {
            id["campaigns"] = campaigns.clone();
        }
        let mut context = Map::new();
        if let Some(reporting_context) = &self.reporting_context {
            context.insert("reporting_context".into(), reporting_context.clone());
        }
        if !self.experiments.is_empty() {
            context.insert("experiments".into(), self.experiments.clone().into());
        }
        context.extend(layout);
        let mut event = Map::from_iter([
            ("id".to_owned(), id),
            ("source".to_owned(), "urban-airship".into()),
            ("context".to_owned(), context.into()),
        ]);
        if let Value::Object(body) = body {
            event.extend(body);
        }
        outbox.send(AnalyticsEvent {
            event_type: event_type.to_owned(),
            body: event,
        });
    }
}

/// Seconds with three decimals.
fn display_time(ms: i64) -> String {
    format!("{:.3}", ms.max(0) as f64 / 1000.0)
}
