use std::sync::Arc;

use crate::{
    api::ApiClient,
    clock::{Clock, SystemClock},
    config::Config,
    emitter::Emitter,
    error::Result,
    locale::{Locale, LocaleManager},
    permissions::PermissionsManager,
    privacy::PrivacyManager,
    runtime::Runtime,
    seams::AppEvent,
    storage::{FileStorage, MemoryStorage, Storage},
    transport::{ReqwestTransport, Transport},
};

/// Shared services handed to every feature crate. Cheap to clone.
#[derive(Clone)]
pub struct CoreContext {
    pub config: Arc<Config>,
    pub runtime: Runtime,
    pub clock: Arc<dyn Clock>,
    pub storage: Arc<dyn Storage>,
    pub transport: Arc<dyn Transport>,
    pub api: ApiClient,
    pub privacy: PrivacyManager,
    pub locale: LocaleManager,
    pub permissions: PermissionsManager,
    /// What the app and its user do. Analytics publishes, automation triggers listen.
    pub app_events: Emitter<AppEvent>,
}

impl CoreContext {
    pub fn new(config: Config) -> Result<Self> {
        let storage: Arc<dyn Storage> = match &config.storage_dir {
            Some(dir) => Arc::new(FileStorage::open(dir)?),
            None => Arc::new(MemoryStorage::default()),
        };
        Self::with_services(
            config,
            Runtime::new()?,
            Arc::new(SystemClock),
            storage,
            Arc::new(ReqwestTransport::new()?),
            Locale::system(),
        )
    }

    pub fn with_services(
        config: Config,
        runtime: Runtime,
        clock: Arc<dyn Clock>,
        storage: Arc<dyn Storage>,
        transport: Arc<dyn Transport>,
        system_locale: Locale,
    ) -> Result<Self> {
        let config = Arc::new(config);
        Ok(Self {
            api: ApiClient::new(config.clone(), transport.clone()),
            privacy: PrivacyManager::new(
                storage.clone(),
                config.enabled_features.clone(),
                config.data_collection_opt_in,
            )?,
            locale: LocaleManager::new(storage.clone(), system_locale)?,
            permissions: PermissionsManager::default(),
            app_events: Emitter::default(),
            config,
            runtime,
            clock,
            storage,
            transport,
        })
    }
}
