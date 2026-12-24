use airship::{Error, Result};
use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
};
use gpui::{App, Task};

type Job = Box<dyn FnOnce(&mut App) + Send>;

/// Takes work from the SDK's threads to GPUI's.
#[derive(Clone)]
pub(crate) struct Foreground(mpsc::UnboundedSender<Job>);

impl Foreground {
    /// Jobs run, in order, until the task is dropped.
    pub fn start(cx: &App) -> (Self, Task<()>) {
        let (sender, mut jobs) = mpsc::unbounded::<Job>();
        let work = cx.spawn(async move |cx| {
            while let Some(job) = jobs.next().await {
                cx.update(job);
            }
        });
        (Self(sender), work)
    }

    /// Does nothing once the app has quit.
    pub fn send(&self, job: impl FnOnce(&mut App) + Send + 'static) {
        let _ = self.0.unbounded_send(Box::new(job));
    }

    pub async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut App) -> T + Send + 'static,
    ) -> Result<T> {
        let (answer, answered) = oneshot::channel();
        self.send(move |cx| {
            let _ = answer.send(job(cx));
        });
        answered.await.map_err(|_| Error::Shutdown)
    }
}
