use std::{collections::BTreeMap, fmt, sync::Arc};

use async_trait::async_trait;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::emitter::{Emitter, EventStream};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Permission {
    DisplayNotifications,
    Location,
    Custom(String),
}

impl Permission {
    pub fn as_str(&self) -> &str {
        match self {
            Self::DisplayNotifications => "display_notifications",
            Self::Location => "location",
            Self::Custom(name) => name,
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<String> for Permission {
    fn from(name: String) -> Self {
        match name.as_str() {
            "display_notifications" => Self::DisplayNotifications,
            "location" => Self::Location,
            _ => Self::Custom(name),
        }
    }
}

impl From<Permission> for String {
    fn from(value: Permission) -> Self {
        value.as_str().to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionStatus {
    Granted,
    Denied,
    #[default]
    NotDetermined,
    /// The host has no way to check or ask for this permission.
    NotSupported,
}

/// How the host checks and asks for one permission.
#[async_trait]
pub trait PermissionDelegate: Send + Sync + 'static {
    /// The status now. Must not ask the user.
    async fn check(&self) -> PermissionStatus;

    /// Asks the user and returns the status afterwards. The permission may be granted already.
    async fn request(&self) -> PermissionStatus;

    /// Like [`request`](Self::request), for a delegate that wants to know whether a user gesture
    /// started the request. A system may refuse to ask without one.
    ///
    /// Answers with `request` unless the delegate implements it.
    async fn request_permission(&self, is_user_interaction: bool) -> PermissionStatus {
        let _ = is_user_interaction;
        self.request().await
    }
}

/// What came of one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionChange {
    pub permission: Permission,
    /// The status before the user was asked.
    pub before: PermissionStatus,
    /// The status afterwards.
    pub status: PermissionStatus,
    /// The caller asked for the matching SDK feature to be turned on after a grant.
    pub enable_usage_on_grant: bool,
}

#[derive(Clone, Default)]
pub struct PermissionsManager(Arc<Inner>);

#[derive(Default)]
struct Inner {
    delegates: RwLock<BTreeMap<Permission, Arc<dyn PermissionDelegate>>>,
    requests: Emitter<PermissionChange>,
}

impl PermissionsManager {
    pub fn set_delegate(&self, permission: Permission, delegate: Arc<dyn PermissionDelegate>) {
        self.0.delegates.write().insert(permission, delegate);
    }

    pub fn remove_delegate(&self, permission: &Permission) {
        self.0.delegates.write().remove(permission);
    }

    /// `NotSupported` when no delegate is set.
    pub async fn check(&self, permission: &Permission) -> PermissionStatus {
        match self.delegate(permission) {
            Some(delegate) => delegate.check().await,
            None => PermissionStatus::NotSupported,
        }
    }

    pub async fn check_all(&self) -> BTreeMap<Permission, PermissionStatus> {
        let delegates = self.0.delegates.read().clone();
        let mut statuses = BTreeMap::new();
        for (permission, delegate) in delegates {
            statuses.insert(permission, delegate.check().await);
        }
        statuses
    }

    /// Returns the status afterwards. `NotSupported` when no delegate is set.
    ///
    /// For a caller that cannot tell what started the request. The delegate hears that no user
    /// gesture did.
    pub async fn request(
        &self,
        permission: Permission,
        enable_usage_on_grant: bool,
    ) -> PermissionStatus {
        self.request_change(permission, enable_usage_on_grant)
            .await
            .status
    }

    /// Like [`request`](Self::request), but also tells the status before.
    pub async fn request_change(
        &self,
        permission: Permission,
        enable_usage_on_grant: bool,
    ) -> PermissionChange {
        self.request_permission(permission, false, enable_usage_on_grant)
            .await
    }

    /// Asks the delegate and tells the status before and afterwards. `NotSupported` for both when
    /// no delegate is set.
    ///
    /// `is_user_interaction` goes to the delegate. Pass true when a click or a key press of the
    /// user started the request.
    pub async fn request_permission(
        &self,
        permission: Permission,
        is_user_interaction: bool,
        enable_usage_on_grant: bool,
    ) -> PermissionChange {
        let (before, status) = match self.delegate(&permission) {
            Some(delegate) => {
                let before = delegate.check().await;
                let status = delegate.request_permission(is_user_interaction).await;
                (before, status)
            }
            None => (
                PermissionStatus::NotSupported,
                PermissionStatus::NotSupported,
            ),
        };
        let change = PermissionChange {
            permission,
            before,
            status,
            enable_usage_on_grant,
        };
        self.0.requests.emit(change.clone());
        change
    }

    /// Emits the outcome of every request.
    pub fn requests(&self) -> EventStream<PermissionChange> {
        self.0.requests.subscribe()
    }

    fn delegate(&self, permission: &Permission) -> Option<Arc<dyn PermissionDelegate>> {
        self.0.delegates.read().get(permission).cloned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use parking_lot::Mutex;

    use super::*;

    /// Grants only what a user gesture asked for, as a browser does.
    #[derive(Default)]
    struct NeedsGesture(Mutex<Vec<bool>>);

    #[async_trait]
    impl PermissionDelegate for NeedsGesture {
        async fn check(&self) -> PermissionStatus {
            PermissionStatus::NotDetermined
        }

        async fn request(&self) -> PermissionStatus {
            self.request_permission(false).await
        }

        async fn request_permission(&self, is_user_interaction: bool) -> PermissionStatus {
            self.0.lock().push(is_user_interaction);
            match is_user_interaction {
                true => PermissionStatus::Granted,
                false => PermissionStatus::NotDetermined,
            }
        }
    }

    /// Knows nothing of gestures.
    struct Agrees;

    #[async_trait]
    impl PermissionDelegate for Agrees {
        async fn check(&self) -> PermissionStatus {
            PermissionStatus::NotDetermined
        }

        async fn request(&self) -> PermissionStatus {
            PermissionStatus::Granted
        }
    }

    #[tokio::test]
    async fn a_request_tells_the_delegate_whether_a_user_gesture_started_it() {
        use PermissionStatus::{Granted, NotDetermined};
        let permissions = PermissionsManager::default();
        let delegate = Arc::new(NeedsGesture::default());
        let location = Permission::Location;
        permissions.set_delegate(location.clone(), delegate.clone());

        let by_program = permissions
            .request_permission(location.clone(), false, false)
            .await;
        assert_eq!(
            (by_program.before, by_program.status),
            (NotDetermined, NotDetermined)
        );
        let by_user = permissions
            .request_permission(location.clone(), true, true)
            .await;
        assert_eq!((by_user.before, by_user.status), (NotDetermined, Granted));
        assert!(by_user.enable_usage_on_grant);
        assert_eq!(*delegate.0.lock(), [false, true]);

        let unknown = permissions.request(location, false).await;
        assert_eq!(unknown, NotDetermined, "a caller that cannot tell");
        assert_eq!(*delegate.0.lock(), [false, true, false]);
    }

    #[tokio::test]
    async fn a_delegate_that_ignores_gestures_is_asked_all_the_same() {
        use PermissionStatus::{Granted, NotDetermined, NotSupported};
        let permissions = PermissionsManager::default();
        let mut requests = permissions.requests();
        let location = Permission::Location;
        permissions.set_delegate(location.clone(), Arc::new(Agrees));
        let change = permissions
            .request_permission(location.clone(), true, false)
            .await;
        assert_eq!((change.before, change.status), (NotDetermined, Granted));
        assert_eq!(requests.recv().await, Some(change));

        permissions.remove_delegate(&location);
        let change = permissions.request_permission(location, true, false).await;
        assert_eq!((change.before, change.status), (NotSupported, NotSupported));
    }
}
