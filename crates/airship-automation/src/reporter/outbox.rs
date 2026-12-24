use std::sync::Arc;

use airship_core::{
    Error,
    seams::{AnalyticsEvent, EventSink, MeteredUsage},
};
use tokio::sync::mpsc;

enum Letter {
    Event(AnalyticsEvent),
    Usage(MeteredUsage),
}

/// Hands reports to the event sink one at a time, in the order they were made.
#[derive(Clone)]
pub(crate) struct Outbox(mpsc::UnboundedSender<Letter>);

impl Outbox {
    /// The future delivers until every clone of the outbox is gone.
    pub fn new(sink: Arc<dyn EventSink>) -> (Self, impl Future<Output = ()> + Send + 'static) {
        let (sender, mut letters) = mpsc::unbounded_channel();
        let deliver = async move {
            while let Some(letter) = letters.recv().await {
                let result = match letter {
                    Letter::Event(event) => sink.record(event).await,
                    Letter::Usage(usage) => sink.record_usage(usage).await,
                };
                match result {
                    Ok(()) => {}
                    Err(Error::AnalyticsDisabled | Error::DataCollectionDisabled) => {}
                    Err(error) => tracing::warn!(%error, "an in-app report was lost"),
                }
            }
        };
        (Self(sender), deliver)
    }

    pub fn send(&self, event: AnalyticsEvent) {
        let _ = self.0.send(Letter::Event(event));
    }

    pub fn send_usage(&self, usage: MeteredUsage) {
        let _ = self.0.send(Letter::Usage(usage));
    }
}
