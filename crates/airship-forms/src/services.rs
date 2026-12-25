use airship_channel::{Contact, EmailOptions};
use airship_core::Result;
use async_trait::async_trait;

/// Registers addresses with Airship.
///
/// The futures are polled on GPUI's executor, so they must not rely on a tokio context.
/// They run to their end even if the form is dropped.
#[async_trait]
pub trait SubscriptionServices: Send + Sync {
    /// Returns the id of the email channel.
    async fn register_email(&self, address: &str, options: EmailOptions) -> Result<String>;

    /// Returns the id of the SMS channel. `msisdn` is digits only, with the country code.
    async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String>;
}

#[async_trait]
impl SubscriptionServices for Contact {
    async fn register_email(&self, address: &str, options: EmailOptions) -> Result<String> {
        self.register_email(address, options).await
    }

    async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String> {
        self.register_sms(msisdn, sender).await
    }
}

/// How far the user is from receiving push notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptInStatus {
    /// Already opted in. Nothing to ask.
    OptedIn,
    /// The system lets the app notify, but the user has not opted in with Airship.
    Permitted,
    /// The user has not decided yet.
    Undecided,
    /// The user opted in once and has opted out since. A prompt leaves such a user alone.
    OptedOut,
    /// Notifications are denied, unsupported or switched off, so asking is pointless.
    Unavailable,
}

/// Opts the user in to push notifications.
///
/// The same rules about futures hold as for [`SubscriptionServices`].
#[async_trait]
pub trait OptInServices: Send + Sync {
    async fn status(&self) -> OptInStatus;

    /// Asks the system for permission if need be, and registers for push.
    async fn opt_in(&self) -> Result<()>;
}
