use std::{future::Future, sync::Arc};

use tokio::{runtime::Handle, task::AbortHandle};

use crate::error::{Error, Result};

/// The SDK's own tokio runtime.
///
/// Public futures run here and hand their result back, so callers may await them from any
/// executor.
#[derive(Clone)]
pub struct Runtime {
    handle: Handle,
    _owned: Option<Arc<Owned>>,
}

struct Owned(Option<tokio::runtime::Runtime>);

impl Drop for Owned {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

impl Runtime {
    pub fn new() -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("airship")
            .enable_all()
            .build()
            .map_err(|error| Error::UnsupportedContext(error.to_string()))?;
        Ok(Self {
            handle: runtime.handle().clone(),
            _owned: Some(Arc::new(Owned(Some(runtime)))),
        })
    }

    /// Runs on the tokio runtime the caller is already inside.
    pub fn current() -> Self {
        Self {
            handle: Handle::current(),
            _owned: None,
        }
    }

    /// Runs `future` to completion on the runtime, even if the returned future is dropped.
    pub fn run<T, F>(&self, future: F) -> impl Future<Output = Result<T>> + Send + use<T, F>
    where
        T: Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let task = self.handle.spawn(future);
        async move { task.await.unwrap_or(Err(Error::Shutdown)) }
    }

    /// Runs `future` in the background. Drop the guard to stop it.
    #[must_use = "the task stops when the guard is dropped"]
    pub fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) -> TaskGuard {
        TaskGuard(self.handle.spawn(future).abort_handle())
    }
}

pub struct TaskGuard(AbortHandle);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}
