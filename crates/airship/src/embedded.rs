use std::sync::Arc;

use airship_automation::{EmbeddedMessage, InAppAutomation};
use tokio::sync::watch;

/// Messages shown inside the app's own views.
#[derive(Clone)]
pub struct EmbeddedViews(pub(crate) InAppAutomation);

impl EmbeddedViews {
    /// The messages for the view with this id, the one to show first in front.
    ///
    /// Report and dismiss a message through
    /// [`Scenes::embedded_session`](crate::Scenes::embedded_session) and
    /// [`EmbeddedMessage::dismiss`].
    pub fn messages(&self, embedded_id: &str) -> watch::Receiver<Arc<[EmbeddedMessage]>> {
        self.0.embedded_messages(embedded_id)
    }
}
