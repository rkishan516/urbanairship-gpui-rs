use airship_core::Result;
use airship_remote::preference_center::{ContactLists, PreferenceCenter, SubscriptionEdit};
use async_trait::async_trait;
use serde_json::{Map, Value};

/// What a preference center needs from the rest of the SDK.
///
/// The view polls these futures on GPUI's background executor, so work that needs tokio has to hop
/// to its runtime. Every call should end by itself: the view sets no time limit.
#[async_trait]
pub trait PreferenceCenterServices: Send + Sync + 'static {
    /// The current definition, or `None` if there is no preference center with this id.
    async fn center(&self, id: &str) -> Result<Option<PreferenceCenter>>;

    /// The subscription lists of this channel. Asked for only if the center shows them.
    async fn channel_lists(&self) -> Result<Vec<String>>;

    /// The subscription lists of the contact. Asked for only if the center shows them.
    async fn contact_lists(&self) -> Result<ContactLists>;

    /// Applies `edits` in order, all or none. The view never runs two saves at the same time.
    ///
    /// Once this returns `Ok`, both list methods must answer with the edits included.
    async fn save(&self, edits: Vec<SubscriptionEdit>) -> Result<()>;

    /// Runs the actions of an alert's button, keyed by action name.
    async fn run_actions(&self, actions: Map<String, Value>) -> Result<()>;
}
