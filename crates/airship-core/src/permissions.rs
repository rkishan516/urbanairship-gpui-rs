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
    async fn check(&self) -> PermissionStatus;
    async fn request(&self) -> PermissionStatus;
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
        let (before, status) = match self.delegate(&permission) {
            Some(delegate) => (delegate.check().await, delegate.request().await),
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
