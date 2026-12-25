use std::{sync::Arc, time::Duration};

use airship::{Airship, Error, Permission, Result};
use airship_ui::ImageLoader;
use gpui::{App, BorrowAppContext, Global, Subscription, Task};

use crate::{
    foreground::Foreground,
    host::{AppNavigation, Desktop, NotificationPermission},
    images::image_loader,
    lifecycle::{self, Lifecycle},
    notifications::Notifier,
    options::{Hooks, Options},
    pictures::Pictures,
    renderer::Presenter,
    slot::{self, Slots},
    stage::{self, Stage},
};

/// GPUI waits 200 ms for everything that wants to finish when the app quits.
const LAST_REPORTS: Duration = Duration::from_millis(20);
const LAST_REQUESTS: Duration = Duration::from_millis(150);

/// The running SDK and what this crate knows about the app around it.
pub(crate) struct Sdk {
    pub airship: Airship,
    pub hooks: Hooks,
    pub images: ImageLoader,
    pub pictures: Pictures,
    pub stage: Stage,
    pub slots: Slots,
    pub notifier: Notifier,
    pub lifecycle: Lifecycle,
    pub foreground: Foreground,
    _jobs: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl Global for Sdk {}

/// Starts Airship. Everything that needs it finds it in `cx` from then on.
///
/// Call it once, before the app opens its windows. The channel is only created by
/// [`Airship::create`] or [`Airship::register`], so that the app decides when.
///
/// After an error Airship does not run, and `init` can be called again.
pub fn init(options: impl Into<Options>, cx: &mut App) -> Result<Airship> {
    if cx.has_global::<Sdk>() {
        let reason = "Airship runs in this app already";
        return Err(Error::InvalidConfiguration(reason.into()));
    }
    let mut options = options.into();
    let theme = &mut options.hooks.preference_center_theme;
    theme.scheme = theme.scheme.or(options.hooks.scheme);
    airship_scene_view::init(cx);

    let (foreground, jobs) = Foreground::start(cx);
    let presenter = foreground.clone();
    let airship = options
        .builder
        .renderer(move |scenes| Arc::new(Presenter::new(scenes.clone(), presenter)))
        .host(Arc::new(Desktop(foreground.clone())))
        .build()?;
    if options.hooks.open_url.is_some() {
        airship.set_navigation_handler(Some(Arc::new(AppNavigation(foreground.clone()))));
    }
    let permission = NotificationPermission(airship.core().storage.clone());
    airship
        .permissions()
        .set_delegate(Permission::DisplayNotifications, Arc::new(permission));
    #[cfg(windows)]
    crate::notifications::location::install(&airship, &foreground, cx);

    let position = options.notification_position;
    let notifier = Notifier::start(options.notifications, position, &airship, cx);
    cx.set_global(Sdk {
        images: image_loader(airship.core()),
        pictures: Pictures::default(),
        airship: airship.clone(),
        hooks: options.hooks,
        stage: Stage::default(),
        slots: Slots::default(),
        notifier,
        lifecycle: Lifecycle::default(),
        foreground,
        _jobs: jobs,
        _subscriptions: [
            cx.on_app_quit(finish),
            cx.on_window_closed(|cx, window| stage::window_closed(window, cx)),
        ],
    });
    if let Some(prepare) = options.before_start
        && let Err(error) = prepare(&airship, cx)
    {
        stage::close(cx);
        cx.remove_global::<Sdk>();
        return Err(error);
    }
    airship.start();
    lifecycle::check(cx);
    for (selector, embedded_id) in options.embedded_selectors {
        crate::embedded::EmbeddedSelectors::set(selector, embedded_id, cx);
    }
    // For layers that are there already.
    cx.refresh_windows();
    Ok(airship)
}

fn finish(cx: &mut App) -> impl Future<Output = ()> + use<> {
    stage::close(cx);
    slot::close(cx);
    let airship = cx.airship().clone();
    airship.background();
    // Reports on messages reach the queue from another thread, and only what is in the queue
    // is sent.
    let queued = cx.background_executor().timer(LAST_REPORTS);
    async move {
        queued.await;
        if let Err(error) = airship.shutdown(LAST_REQUESTS).await {
            tracing::info!(%error, "the rest is sent when the app runs again");
        }
    }
}

/// Finds the running SDK in an [`App`], and in every context that derefs to one.
pub trait AirshipExt {
    /// Clone the handle to use it in a task.
    ///
    /// # Panics
    ///
    /// Before [`init`] succeeded.
    fn airship(&self) -> &Airship;

    /// Nothing before [`init`] succeeded.
    fn try_airship(&self) -> Option<&Airship>;
}

impl AirshipExt for App {
    #[track_caller]
    fn airship(&self) -> &Airship {
        self.try_airship()
            .expect("call airship_gpui::init before using Airship")
    }

    fn try_airship(&self) -> Option<&Airship> {
        self.try_global::<Sdk>().map(|sdk| &sdk.airship)
    }
}

/// Changes the state of this crate, if there is any.
pub(crate) fn update<T>(cx: &mut App, change: impl FnOnce(&mut Sdk) -> T) -> Option<T> {
    cx.has_global::<Sdk>()
        .then(|| cx.update_global(|sdk: &mut Sdk, _| change(sdk)))
}
