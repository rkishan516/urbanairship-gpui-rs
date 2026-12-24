use std::sync::atomic::{AtomicBool, Ordering};

use airship::{Error, Result, Transport};
use airship_core::{HttpRequest, HttpResponse, Method, ReqwestTransport};
use async_trait::async_trait;
use tokio::sync::watch;

/// Real sockets, with a cable to pull.
pub struct Network {
    transport: ReqwestTransport,
    is_connected: AtomicBool,
    held: watch::Sender<Option<Held>>,
}

/// Requests that do not get through until they are released.
#[derive(Clone, Copy)]
struct Held {
    method: Method,
    path: &'static str,
    count: usize,
}

impl Held {
    fn covers(&self, request: &HttpRequest) -> bool {
        self.method == request.method && request.url.contains(self.path)
    }
}

impl Default for Network {
    fn default() -> Self {
        Self {
            transport: ReqwestTransport::new().unwrap(),
            is_connected: AtomicBool::new(true),
            held: watch::Sender::default(),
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

    /// Keeps requests with this method and part of the path from the server.
    pub fn hold(&self, method: Method, path: &'static str) {
        let count = 0;
        self.held.send_replace(Some(Held {
            method,
            path,
            count,
        }));
    }

    pub fn is_holding(&self) -> bool {
        self.held.borrow().is_some_and(|held| held.count > 0)
    }

    pub fn release(&self) {
        self.held.send_replace(None);
    }
}

#[async_trait]
impl Transport for Network {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.held.send_if_modified(|held| {
            let held = held.as_mut().filter(|held| held.covers(&request));
            held.map(|held| held.count += 1).is_some()
        });
        let mut held = self.held.subscribe();
        let is_free = |held: &Option<Held>| !held.is_some_and(|held| held.covers(&request));
        drop(held.wait_for(is_free).await);
        if self.is_connected.load(Ordering::Relaxed) {
            return self.transport.send(request).await;
        }
        Err(Error::Network("the cable is out".into()))
    }
}
