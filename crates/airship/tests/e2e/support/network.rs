use std::sync::atomic::{AtomicBool, Ordering};

use airship::{Error, Result, Transport};
use airship_core::{HttpRequest, HttpResponse, ReqwestTransport};
use async_trait::async_trait;

/// Real sockets, with a cable to pull.
pub struct Network {
    transport: ReqwestTransport,
    is_connected: AtomicBool,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            transport: ReqwestTransport::new().unwrap(),
            is_connected: AtomicBool::new(true),
        }
    }
}

impl Network {
    pub fn disconnect(&self) {
        self.is_connected.store(false, Ordering::Relaxed);
    }

    pub fn connect(&self) {
        self.is_connected.store(true, Ordering::Relaxed);
    }
}

#[async_trait]
impl Transport for Network {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        if self.is_connected.load(Ordering::Relaxed) {
            return self.transport.send(request).await;
        }
        Err(Error::Network("the cable is out".into()))
    }
}
