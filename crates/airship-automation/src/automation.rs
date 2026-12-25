use std::{sync::Arc, time::Duration};

use airship_core::{
    CoreContext, PrivacyObservation, Result,
    runtime::TaskGuard,
    seams::{EventSink, Identity, RemoteDataFeed},
};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot, watch};
use url::Url;

use crate::{
    display::{Controls, CustomMessageDelegate, DisplayDelegate, Renderer, Settings},
    embedded::{EmbeddedBoard, EmbeddedMessage},
    engine::{self, Command, Parts, ScheduleStatus},
    reporter::Outbox,
    trigger::url_event,
};

/// Handle to in-app automation. Everything stops when the last clone is dropped, once the
/// reports made until then are handed over.
#[derive(Clone)]
pub struct InAppAutomation(Arc<Inner>);

struct Inner {
    core: CoreContext,
    controls: Arc<Controls>,
    board: EmbeddedBoard,
    commands: mpsc::UnboundedSender<Command>,
    outbox: Outbox,
    engine: Mutex<EngineTask>,
    _privacy: PrivacyObservation,
}

enum EngineTask {
    /// Collects app events until it starts.
    Waiting(Box<Parts>),
    Running {
        _guard: TaskGuard,
    },
    /// Switched off by the configuration.
    Off,
}

impl InAppAutomation {
    /// Shows nothing before [`start`](Self::start), but takes note of what the app does from
    /// here on.
    pub fn new(
        core: CoreContext,
        identity: Arc<dyn Identity>,
        events: Arc<dyn EventSink>,
        remote_feed: Arc<dyn RemoteDataFeed>,
        renderer: Arc<dyn Renderer>,
    ) -> Self {
        let controls = Arc::new(Controls::new(
            core.config.start_in_paused_state,
            core.config.display_interval,
        ));
        let (board, embedded_calls) = EmbeddedBoard::new();
        let (command_sender, commands) = mpsc::unbounded_channel();
        let (outbox, delivery) = Outbox::new(events);
        let engine = if core.config.in_app_automation_enabled {
            EngineTask::Waiting(Box::new(Parts {
                app_events: core.app_events.subscribe(),
                core: core.clone(),
                identity,
                feed: remote_feed,
                renderer,
                controls: controls.clone(),
                board: board.clone(),
                outbox: outbox.clone(),
                commands,
                embedded_calls,
            }))
        } else {
            EngineTask::Off
        };
        let privacy_changes = command_sender.clone();
        let privacy = core.privacy.observe(move |chosen| {
            let _ = privacy_changes.send(Command::Privacy(chosen.clone()));
        });
        // It ends by itself. A guard would cut the last reports off.
        drop(core.runtime.run(async move {
            delivery.await;
            Ok(())
        }));
        Self(Arc::new(Inner {
            core,
            controls,
            board,
            commands: command_sender,
            outbox,
            engine: Mutex::new(engine),
            _privacy: privacy,
        }))
    }

    /// Starts to run schedules. Calling it again changes nothing.
    pub fn start(&self) {
        let mut task = self.0.engine.lock();
        *task = match std::mem::replace(&mut *task, EngineTask::Off) {
            EngineTask::Waiting(parts) => EngineTask::Running {
                _guard: self.0.core.runtime.spawn(engine::run(*parts)),
            },
            other => other,
        };
    }

    /// Holds messages back. Triggers still count, and embedded messages still appear.
    pub fn pause(&self) {
        self.change(|settings| {
            settings.is_paused = true;
            settings.holds_messages = true;
        });
    }

    /// Ends a pause. The messages that waited show one after the other, and the display delegate
    /// is asked again about those it held back. This differs from the Web SDK on purpose. The Web
    /// SDK shows one of the messages and leaves the others until something else triggers, and it
    /// asks its delegate about a message only once.
    pub fn resume(&self) {
        let was_paused = |settings: &mut Settings| std::mem::take(&mut settings.is_paused);
        if self.0.controls.change(was_paused) {
            self.send(Command::Resume);
        }
    }

    pub fn is_paused(&self) -> bool {
        self.0.controls.get().is_paused
    }

    pub fn display_interval(&self) -> Duration {
        self.0.controls.get().interval
    }

    /// Sets the least time between two messages.
    pub fn set_display_interval(&self, interval: Duration) {
        self.change(|settings| settings.interval = interval);
    }

    pub fn set_display_delegate(&self, delegate: Option<Arc<dyn DisplayDelegate>>) {
        self.change(|settings| settings.delegate = delegate);
        self.notify_display_conditions_changed();
    }

    /// Set it before [`start`](Self::start): a custom message whose turn comes without a
    /// delegate is given up.
    pub fn set_custom_message_delegate(&self, delegate: Option<Arc<dyn CustomMessageDelegate>>) {
        self.change(|settings| settings.custom = delegate);
    }

    /// Asks the display delegate again about messages it held back.
    pub fn notify_display_conditions_changed(&self) {
        self.send(Command::AskAgain);
    }

    /// Tells `url_match` triggers where the user is, for apps whose places have URLs.
    pub fn set_url(&self, url: &Url) {
        self.send(Command::Observe(url_event(url)));
    }

    /// Every schedule and how far it got. Empty unless started.
    pub fn schedules(&self) -> impl Future<Output = Result<Vec<ScheduleStatus>>> + Send + use<> {
        let is_running = matches!(*self.0.engine.lock(), EngineTask::Running { .. });
        let (reply, statuses) = oneshot::channel();
        if is_running {
            self.send(Command::Status(reply));
        }
        self.0
            .core
            .runtime
            .run(async move { Ok(statuses.await.unwrap_or_default()) })
    }

    /// Waits until the reports made so far are handed to the event sink. Call it before the sink
    /// itself is flushed.
    pub fn flush(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let flush = self.0.outbox.flush();
        self.0.core.runtime.run(async move {
            flush.await;
            Ok(())
        })
    }

    /// The messages for the embedded view with this id, the one to show first in front.
    pub fn embedded_messages(&self, embedded_id: &str) -> watch::Receiver<Arc<[EmbeddedMessage]>> {
        self.0.board.watch(embedded_id)
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) {
        self.0.controls.change(change);
        self.send(Command::Refresh);
    }

    fn send(&self, command: Command) {
        // Nobody listens when automation is switched off.
        let _ = self.0.commands.send(command);
    }
}
