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
    /// The counterpart of the Web SDK's `FeatureCannotEnableError`. No call returns it.
    #[error("the configuration rules out enabling this feature")]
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

    /// Whether the error is a `ReportingDisabledError` on the web: the parent class of
    /// `AnalyticsDisabledError` and `DataCollectionDisabledError`.
    pub fn is_reporting_disabled(&self) -> bool {
        matches!(self, Self::AnalyticsDisabled) || self.is_data_collection_disabled()
    }

    /// Whether the error is a `DataCollectionDisabledError` on the web, which is also the parent
    /// class of `FeatureCannotEnableError`.
    ///
    /// True for [`MissingChannel`](Self::MissingChannel) as well. The Web SDK collects nothing
    /// before there is a channel, and reports that with the same class.
    pub fn is_data_collection_disabled(&self) -> bool {
        matches!(
            self,
            Self::DataCollectionDisabled | Self::FeatureCannotEnable | Self::MissingChannel
        )
    }
}
