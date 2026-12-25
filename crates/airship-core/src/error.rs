use crate::privacy::Feature;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("analytics are disabled")]
    AnalyticsDisabled,
    #[error("data collection is disabled")]
    DataCollectionDisabled,
    #[error("feature `{0}` is disabled")]
    FeatureDisabled(Feature),
    #[error("data collection cannot be enabled while every feature is disabled")]
    FeatureCannotEnable,
    #[error("the user denied permission")]
    UserDeniedPermission,
    #[error("unsupported in this environment: {0}")]
    UnsupportedContext(String),
    #[error("invalid configuration: {0}")]
    InvalidConfiguration(String),
    #[error("invalid value: {0}")]
    InvalidValue(String),
    #[error("validation failed: {0}")]
    Validation(String),
    #[error("this operation needs a registered channel")]
    MissingChannel,
    #[error("the server answered with status {status}")]
    Http { status: u16, body: String },
    #[error("network failure: {0}")]
    Network(String),
    #[error("the request timed out")]
    Timeout,
    #[error("unexpected response: {0}")]
    InvalidResponse(String),
    #[error("storage failure: {0}")]
    Storage(String),
    #[error("the SDK has shut down")]
    Shutdown,
}

impl Error {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Http { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn is_client_error(&self) -> bool {
        matches!(self.status(), Some(400..=499))
    }

    /// Whether the same request may succeed later without being changed.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Network(_) | Self::Timeout => true,
            Self::Http { status, .. } => matches!(status, 408 | 429 | 500..),
            _ => false,
        }
    }

    /// Whether the call was refused because the user's privacy choices rule out reporting.
    ///
    /// The counterpart of the Web SDK's `ReportingDisabledError`, the parent class of
    /// `AnalyticsDisabledError`, `DataCollectionDisabledError` and, through the latter,
    /// `FeatureCannotEnableError`.
    pub fn is_reporting_disabled(&self) -> bool {
        matches!(self, Self::AnalyticsDisabled) || self.is_data_collection_disabled()
    }

    /// The counterpart of the Web SDK's `DataCollectionDisabledError`, which is also the
    /// parent class of `FeatureCannotEnableError`.
    pub fn is_data_collection_disabled(&self) -> bool {
        matches!(
            self,
            Self::DataCollectionDisabled | Self::FeatureCannotEnable
        )
    }
}
