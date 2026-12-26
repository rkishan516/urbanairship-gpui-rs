use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::SceneState;
use super::deadline::seconds;
use super::protocol::{AsyncViewError, SceneEffect};
use crate::lossy;
use crate::model::{AsyncViewRequest, NodeId, Palette, View, ViewKind};

#[derive(Debug, Clone)]
pub(super) struct AsyncView {
    pub node: NodeId,
    pub identifier: String,
    pub phase: AsyncViewPhase,
    pub content: Option<Arc<View>>,
    /// Requests that failed since the last one that was asked for.
    failures: u32,
    pub retry_at: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsyncViewPhase {
    /// Not on screen yet, so not requested.
    Idle,
    Loading,
    Loaded,
    Failed(AsyncViewError),
}

impl AsyncView {
    pub fn new(node: NodeId, identifier: String) -> Self {
        Self {
            node,
            identifier,
            phase: AsyncViewPhase::Idle,
            content: None,
            failures: 0,
            retry_at: None,
        }
    }

    /// `$asyncView.current`.
    pub fn payload(&self) -> Value {
        let mut payload = match self.phase {
            AsyncViewPhase::Idle => json!({ "status": "idle" }),
            AsyncViewPhase::Loading => json!({ "status": "loading" }),
            AsyncViewPhase::Loaded => json!({ "status": "loaded" }),
            AsyncViewPhase::Failed(error) => {
                let error = match error {
                    AsyncViewError::Client => json!({ "type": "client_error" }),
                    AsyncViewError::Timeout => json!({ "type": "timeout" }),
                    AsyncViewError::Server { status } => {
                        json!({ "type": "server_error", "http_status_code": status })
                    }
                };
                json!({ "status": "error", "error": error })
            }
        };
        payload["identifier"] = self.identifier.as_str().into();
        payload
    }
}

/// The body of an answer: a view, or a view with colours of its own. It goes
/// below `depth` views. One that cannot be read is an answer too, because it stops the scene.
fn decode(content: Value, depth: usize) -> Option<(View, Palette)> {
    let Value::Object(mut object) = lossy::with_whole_numbers(content) else {
        return None;
    };
    let mut palette = Palette::default();
    if object.get("type").and_then(Value::as_str) == Some("async_response") {
        if let Some(colors) = object
            .get_mut("references")
            .and_then(|it| it.get_mut("colors"))
        {
            palette = serde_json::from_value(colors.take()).unwrap_or_default();
        }
        object = match object.remove("view") {
            Some(Value::Object(view)) => view,
            _ => Map::new(),
        };
    }
    let view = View::at_depth(depth, object);
    let is_unknown = matches!(&view.kind, ViewKind::Unsupported(it) if !it.is_known);
    (!is_unknown).then_some((view, palette))
}

impl SceneState {
    pub(super) fn load_async_view(&mut self, index: usize) {
        let it = &mut self.async_views[index];
        it.phase = AsyncViewPhase::Loading;
        it.retry_at = None;
        let controller = it.node;
        let Some(node) = self.nodes.get(&controller) else {
            return;
        };
        if let ViewKind::AsyncViewController(view) = &node.view.kind {
            let AsyncViewRequest::Content { url, auth } = &view.request;
            if url.is_empty() {
                self.async_views[index].phase = AsyncViewPhase::Failed(AsyncViewError::Client);
                return;
            }
            self.effects.push(SceneEffect::LoadAsyncView {
                controller,
                url: url.clone(),
                auth: *auth,
            });
        }
    }

    /// The `async_view_retry` behaviour.
    pub(super) fn reload_async_view(&mut self, index: usize) {
        if matches!(self.async_views[index].phase, AsyncViewPhase::Failed(_)) {
            self.async_views[index].failures = 0;
            self.load_async_view(index);
        }
    }

    /// A scene that is displayed anew can be a copy, whose requests nobody answers.
    pub(super) fn forget_requests(&mut self) {
        for it in &mut self.async_views {
            if it.phase == AsyncViewPhase::Loading && it.retry_at.is_none() {
                it.phase = AsyncViewPhase::Idle;
            }
        }
    }

    pub(super) fn retry_async_views(&mut self) {
        for index in 0..self.async_views.len() {
            if self.async_views[index]
                .retry_at
                .is_some_and(|at| at <= self.clock)
            {
                self.load_async_view(index);
            }
        }
    }

    fn loading_async_view(&self, controller: NodeId) -> Option<usize> {
        self.async_views.iter().position(|it| {
            it.node == controller && it.phase == AsyncViewPhase::Loading && it.retry_at.is_none()
        })
    }

    pub(super) fn async_view_loaded(&mut self, controller: NodeId, content: Value) {
        let Some(index) = self.loading_async_view(controller) else {
            return;
        };
        let Some((view, palette)) = decode(content, self.depth(controller)) else {
            self.async_views[index].phase = AsyncViewPhase::Failed(AsyncViewError::Client);
            return;
        };
        let view = Arc::new(view);
        self.async_views[index].phase = AsyncViewPhase::Loaded;
        self.async_views[index].content = Some(view.clone());
        self.palette.0.extend(palette.0);
        if let Some(scope) = self.nodes.get(&controller).map(|it| it.scope) {
            self.add_view(&view, Some(controller), scope);
            self.sort_triggers();
        }
    }

    /// Triggers in content that has loaded fire where the content is in the message.
    fn sort_triggers(&mut self) {
        let mut places = HashMap::new();
        let root = self.layout.view.clone();
        self.count_views(&root, &mut places);
        self.triggers
            .sort_by_key(|it| places.get(&it.node).copied());
    }

    /// Numbers the views, those inside another one first.
    fn count_views(&self, view: &View, places: &mut HashMap<NodeId, usize>) {
        for child in view.children() {
            self.count_views(child, places);
        }
        let mut loaded = self.async_views.iter().filter(|it| it.node == view.id);
        if let Some(content) = loaded.next().and_then(|it| it.content.as_ref()) {
            self.count_views(content, places);
        }
        places.insert(view.id, places.len());
    }

    pub(super) fn async_view_failed(&mut self, controller: NodeId, error: AsyncViewError) {
        let Some(index) = self.loading_async_view(controller) else {
            return;
        };
        let retry = match self.nodes.get(&controller).map(|it| &it.view.kind) {
            Some(ViewKind::AsyncViewController(it)) => it.retry,
            _ => return,
        };
        let it = &mut self.async_views[index];
        it.failures += 1;
        // Only a server that is in trouble is worth asking again.
        let can_retry = matches!(error, AsyncViewError::Server { status: 500..=599 });
        if can_retry && it.failures <= retry.max_retries {
            let wait = seconds(retry.backoff(it.failures));
            it.retry_at = Some(self.clock.saturating_add(wait));
        } else {
            it.phase = AsyncViewPhase::Failed(error);
        }
    }
}
