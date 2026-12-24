use airship::{
    AppHost, DisplayOutcome, NavigationHandler, PermissionDelegate, PermissionStatus,
    PreparedMessage, Renderer, Result, Scenes,
};
use async_trait::async_trait;
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};
use url::Url;

use super::OpenScene;

/// Remembers what the desktop was asked for.
#[derive(Default)]
pub struct FakeHost {
    did: Mutex<Vec<String>>,
}

impl FakeHost {
    pub fn did(&self) -> Vec<String> {
        self.did.lock().clone()
    }

    fn record(&self, what: String) -> Result<()> {
        self.did.lock().push(what);
        Ok(())
    }
}

#[async_trait]
impl AppHost for FakeHost {
    async fn open_url(&self, url: &Url) -> Result<()> {
        self.record(format!("opened {url}"))
    }

    async fn share_text(&self, text: &str) -> Result<()> {
        self.record(format!("shared {text}"))
    }

    async fn copy_text(&self, text: &str) -> Result<()> {
        self.record(format!("copied {text}"))
    }

    async fn open_preference_center(&self, id: &str) -> Result<()> {
        self.record(format!("showed preference center {id}"))
    }
}

/// The app's own router. It leaves web pages to the host.
#[async_trait]
impl NavigationHandler for FakeHost {
    async fn open_url(&self, url: &str, _is_user_interaction: bool) -> bool {
        let is_own = url.starts_with("tidewater:");
        if is_own {
            self.record(format!("went to {url}")).unwrap();
        }
        is_own
    }
}

/// A permission the user was not asked for yet.
pub struct FakePermission {
    status: Mutex<PermissionStatus>,
    answer: PermissionStatus,
}

impl FakePermission {
    pub fn answered_with(answer: PermissionStatus) -> Self {
        Self {
            status: Mutex::default(),
            answer,
        }
    }

    /// What the user does in the system's settings.
    pub fn change_to(&self, status: PermissionStatus) {
        *self.status.lock() = status;
    }
}

#[async_trait]
impl PermissionDelegate for FakePermission {
    async fn check(&self) -> PermissionStatus {
        *self.status.lock()
    }

    async fn request(&self) -> PermissionStatus {
        let mut status = self.status.lock();
        if *status == PermissionStatus::NotDetermined {
            *status = self.answer;
        }
        *status
    }
}

/// Hands each message to the test, which plays the user.
pub struct FakeRenderer {
    scenes: Scenes,
    shown: mpsc::UnboundedSender<Display>,
}

/// A message on screen.
pub struct Display {
    pub message: PreparedMessage,
    scenes: Scenes,
    done: oneshot::Sender<DisplayOutcome>,
}

impl FakeRenderer {
    pub fn new(scenes: Scenes, shown: mpsc::UnboundedSender<Display>) -> Self {
        Self { scenes, shown }
    }
}

#[async_trait]
impl Renderer for FakeRenderer {
    async fn display(&self, message: PreparedMessage) -> DisplayOutcome {
        let (done, outcome) = oneshot::channel();
        let display = Display {
            message,
            scenes: self.scenes.clone(),
            done,
        };
        drop(self.shown.send(display));
        outcome.await.unwrap_or(DisplayOutcome::Finished)
    }
}

impl Display {
    pub fn close(self, outcome: DisplayOutcome) {
        drop(self.done.send(outcome));
    }

    /// Runs the scene in this message.
    pub fn open_scene(self) -> OpenScene {
        let session = self.scenes.session(&self.message);
        let message = self.message.message.clone();
        OpenScene::new(&message, session, move |outcome| {
            drop(self.done.send(outcome));
        })
    }
}
