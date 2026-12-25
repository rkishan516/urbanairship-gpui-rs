//! The consent of Windows to tell an app where the device is.

use std::sync::Arc;

use airship::{Airship, Permission, PermissionDelegate, PermissionStatus};
use async_trait::async_trait;
use futures::{channel::oneshot, future::BoxFuture};
use gpui::{App, BackgroundExecutor};
use windows::{
    Devices::Geolocation::{GeolocationAccessStatus, Geolocator},
    Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus},
    core::{Result, h},
};

use crate::foreground::Foreground;

/// Has the SDK ask Windows, until the app brings a delegate of its own.
pub(crate) fn install(airship: &Airship, foreground: &Foreground, cx: &App) {
    // A test of an app must not put a dialog of the system on the screen.
    if cx.is_test() {
        return;
    }
    let location = SystemLocation {
        consent: Arc::new(System),
        foreground: foreground.clone(),
        background: cx.background_executor().clone(),
    };
    airship
        .permissions()
        .set_delegate(Permission::Location, Arc::new(location));
}

/// The part of Windows that keeps the consent.
pub(crate) trait Consent: Send + Sync + 'static {
    /// What Windows holds now. Asks nobody.
    fn held(&self) -> Result<AppCapabilityAccessStatus>;

    /// The answer of the user. Windows asks once for an app and remembers.
    fn asked(&self) -> BoxFuture<'static, Result<GeolocationAccessStatus>>;
}

pub(crate) struct System;

impl Consent for System {
    fn held(&self) -> Result<AppCapabilityAccessStatus> {
        AppCapability::Create(h!("location"))?.CheckAccess()
    }

    fn asked(&self) -> BoxFuture<'static, Result<GeolocationAccessStatus>> {
        Box::pin(async { Geolocator::RequestAccessAsync()?.await })
    }
}

/// Tells the SDK what Windows says about the place of the device.
pub(crate) struct SystemLocation<C = System> {
    pub consent: Arc<C>,
    pub foreground: Foreground,
    pub background: BackgroundExecutor,
}

#[async_trait]
impl<C: Consent> PermissionDelegate for SystemLocation<C> {
    async fn check(&self) -> PermissionStatus {
        let consent = self.consent.clone();
        // Windows takes tens of milliseconds over its answer. The thread that draws may be the
        // one that wants to know.
        let held = self.background.spawn(async move { consent.held() });
        match held.await {
            Ok(AppCapabilityAccessStatus::Allowed) => PermissionStatus::Granted,
            Ok(AppCapabilityAccessStatus::UserPromptRequired) => PermissionStatus::NotDetermined,
            // A package that does not declare the capability is never asked on its behalf.
            Ok(AppCapabilityAccessStatus::NotDeclaredByApp) => PermissionStatus::NotSupported,
            Ok(_) => PermissionStatus::Denied,
            Err(error) => not_told(&error),
        }
    }

    async fn request(&self) -> PermissionStatus {
        let consent = self.consent.clone();
        let (answer, answered) = oneshot::channel();
        // Windows documents that the question must come from the thread of the windows. A task
        // asks, so that GPUI is not in the middle of a change to the app while the dialog is up.
        self.foreground.send(move |cx| {
            let ask = cx.spawn(async move |_| {
                let _ = answer.send(consent.asked().await);
            });
            ask.detach();
        });
        match answered.await {
            Ok(Ok(GeolocationAccessStatus::Allowed)) => PermissionStatus::Granted,
            Ok(Ok(GeolocationAccessStatus::Denied)) => PermissionStatus::Denied,
            Ok(Err(error)) => not_told(&error),
            // The user closed the question, or the app has quit.
            Ok(Ok(_)) | Err(_) => PermissionStatus::NotDetermined,
        }
    }
}

fn not_told(error: &windows::core::Error) -> PermissionStatus {
    tracing::warn!(%error, "Windows does not say whether the app may know where the device is");
    PermissionStatus::NotSupported
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{
        any, env, process,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        thread::{self, ThreadId},
        time::{Duration, Instant},
    };

    use futures::{
        FutureExt as _,
        future::{self, Either},
    };
    use gpui::{Task, TestAppContext};
    use windows::core::{Error, HRESULT};

    use crate::{Options, options::Notifications};

    use super::{super::toast::wired::World, *};

    const PATIENCE: Duration = Duration::from_secs(20);
    /// `E_ACCESSDENIED`, for a Windows that gives no answer.
    const REFUSED: HRESULT = HRESULT(0x8007_0005_u32 as i32);

    /// A Windows that the test plays.
    struct Played {
        held: Result<AppCapabilityAccessStatus>,
        answer: Result<GeolocationAccessStatus>,
        looks: AtomicUsize,
        asked_on: Mutex<Vec<ThreadId>>,
    }

    impl Played {
        fn holding(held: AppCapabilityAccessStatus) -> Self {
            Self {
                held: Ok(held),
                answer: Ok(GeolocationAccessStatus::Unspecified),
                looks: AtomicUsize::default(),
                asked_on: Mutex::default(),
            }
        }

        fn answering(answer: GeolocationAccessStatus) -> Self {
            Self {
                held: Ok(AppCapabilityAccessStatus::UserPromptRequired),
                answer: Ok(answer),
                looks: AtomicUsize::default(),
                asked_on: Mutex::default(),
            }
        }

        fn silent() -> Self {
            Self {
                held: Err(Error::from_hresult(REFUSED)),
                answer: Err(Error::from_hresult(REFUSED)),
                looks: AtomicUsize::default(),
                asked_on: Mutex::default(),
            }
        }

        fn times_asked(&self) -> usize {
            self.asked_on.lock().unwrap().len()
        }
    }

    impl Consent for Played {
        fn held(&self) -> Result<AppCapabilityAccessStatus> {
            self.looks.fetch_add(1, Ordering::SeqCst);
            self.held.clone()
        }

        fn asked(&self) -> BoxFuture<'static, Result<GeolocationAccessStatus>> {
            self.asked_on.lock().unwrap().push(thread::current().id());
            let answer = self.answer.clone();
            Box::pin(async move { answer })
        }
    }

    /// The delegate of an app that runs, in front of `played`.
    fn delegate(
        played: Played,
        cx: &mut TestAppContext,
    ) -> (SystemLocation<Played>, Arc<Played>, Task<()>) {
        let consent = Arc::new(played);
        let (foreground, jobs) = cx.update(|cx| Foreground::start(cx));
        let location = SystemLocation {
            consent: consent.clone(),
            foreground,
            background: cx.executor(),
        };
        (location, consent, jobs)
    }

    #[gpui::test]
    async fn the_app_hears_what_windows_holds_and_the_user_is_not_asked(cx: &mut TestAppContext) {
        for (held, told) in [
            (
                AppCapabilityAccessStatus::Allowed,
                PermissionStatus::Granted,
            ),
            (
                AppCapabilityAccessStatus::DeniedByUser,
                PermissionStatus::Denied,
            ),
            (
                AppCapabilityAccessStatus::DeniedBySystem,
                PermissionStatus::Denied,
            ),
            (
                AppCapabilityAccessStatus::UserPromptRequired,
                PermissionStatus::NotDetermined,
            ),
            (
                AppCapabilityAccessStatus::NotDeclaredByApp,
                PermissionStatus::NotSupported,
            ),
        ] {
            let (location, consent, _jobs) = delegate(Played::holding(held), cx);
            assert_eq!(location.check().await, told, "{held:?}");
            assert_eq!(consent.times_asked(), 0, "{held:?}");
        }
    }

    #[gpui::test]
    async fn the_app_hears_what_the_user_answered(cx: &mut TestAppContext) {
        for (answer, told) in [
            (GeolocationAccessStatus::Allowed, PermissionStatus::Granted),
            (GeolocationAccessStatus::Denied, PermissionStatus::Denied),
            (
                GeolocationAccessStatus::Unspecified,
                PermissionStatus::NotDetermined,
            ),
        ] {
            let (location, consent, _jobs) = delegate(Played::answering(answer), cx);
            assert_eq!(location.request().await, told, "{answer:?}");
            assert_eq!(consent.times_asked(), 1, "{answer:?}");
        }
    }

    #[gpui::test]
    async fn a_windows_that_gives_no_answer_does_not_support_the_permission(
        cx: &mut TestAppContext,
    ) {
        let (location, _, _jobs) = delegate(Played::silent(), cx);
        assert_eq!(location.check().await, PermissionStatus::NotSupported);
        assert_eq!(location.request().await, PermissionStatus::NotSupported);
    }

    /// Windows takes tens of milliseconds over its answer, which is too long for the thread that
    /// draws.
    #[gpui::test]
    async fn the_thread_that_wants_to_know_does_not_wait_for_windows(cx: &mut TestAppContext) {
        let played = Played::holding(AppCapabilityAccessStatus::Allowed);
        let (location, consent, _jobs) = delegate(played, cx);
        let mut check = location.check();
        assert!(futures::poll!(&mut check).is_pending());
        assert_eq!(consent.looks.load(Ordering::SeqCst), 0);
        assert_eq!(check.await, PermissionStatus::Granted);
    }

    /// Windows documents that it refuses a question from any other thread.
    #[gpui::test]
    fn windows_is_asked_from_the_thread_of_the_windows(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let played = Played::answering(GeolocationAccessStatus::Allowed);
        let (location, consent, _jobs) = delegate(played, cx);

        let caller = thread::spawn(move || futures::executor::block_on(location.request()));
        let patience = Instant::now() + PATIENCE;
        while !caller.is_finished() {
            assert!(Instant::now() < patience, "the request never came back");
            cx.run_until_parked();
            thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(caller.join().unwrap(), PermissionStatus::Granted);
        let asked_on = consent.asked_on.lock().unwrap().clone();
        assert_eq!(asked_on, [thread::current().id()]);
    }

    #[gpui::test]
    async fn nobody_is_left_waiting_when_the_app_has_quit(cx: &mut TestAppContext) {
        let played = Played::answering(GeolocationAccessStatus::Allowed);
        let (location, consent, jobs) = delegate(played, cx);
        drop(jobs);
        assert_eq!(location.request().await, PermissionStatus::NotDetermined);
        assert_eq!(consent.times_asked(), 0);
    }

    /// A test of an app must not put a dialog of the system on the screen.
    #[gpui::test]
    async fn on_the_test_platform_the_app_supplies_the_delegate(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let world = World::new();
        let options = world.options();
        let airship = cx.update(|cx| crate::init(options, cx).unwrap());
        let status = airship.permissions().check(&Permission::Location).await;
        assert_eq!(status, PermissionStatus::NotSupported);
    }

    /// What a process finds in its environment when a test started it for itself.
    const OWN_PROCESS: &str = "AIRSHIP_GPUI_TEST_IN_ITS_OWN_PROCESS";

    /// Gives `test` a process of its own, and tells whether this is that process.
    ///
    /// A second app that starts the SDK in one process is the end of that process: the SDK looks
    /// up the time zone through a part of Windows that is gone once the first app has quit. A
    /// program is one app, and so is the process of a test that starts the SDK for real.
    fn has_the_process_to_itself<T>(_test: &T) -> bool {
        if env::var_os(OWN_PROCESS).is_some() {
            return true;
        }
        // The test binary knows its tests without the name of the crate.
        let (_, name) = any::type_name::<T>().split_once("::").unwrap();
        let again = process::Command::new(env::current_exe().unwrap())
            .args([name, "--exact", "--ignored", "--nocapture"])
            .env(OWN_PROCESS, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&again.stdout);
        // For the one who runs the test with --nocapture.
        for line in said.lines() {
            println!("    {line}");
        }
        assert!(
            again.status.success() && said.contains("1 passed"),
            "{name} failed in a process of its own\n{}",
            String::from_utf8_lossy(&again.stderr)
        );
        false
    }

    #[test]
    #[ignore = "asks the Windows of this machine, whose answer is the choice of its user"]
    fn an_app_is_told_what_windows_holds_about_its_location() {
        if !has_the_process_to_itself(&an_app_is_told_what_windows_holds_about_its_location) {
            return;
        }
        let world = World::new();
        let options: Options = world.options().notifications(Notifications::InApp);
        let told = Arc::new(Mutex::new(None));
        let tell = told.clone();
        gpui_platform::application().run(move |cx: &mut App| {
            let airship = crate::init(options, cx).unwrap();
            cx.spawn(async move |cx| {
                let permissions = airship.permissions();
                let start = Instant::now();
                let mut check = Box::pin(permissions.check(&Permission::Location));
                let is_pending = futures::poll!(&mut check).is_pending();
                let held_up = start.elapsed();
                let status = check.await;
                println!("times|{is_pending}|{held_up:?}|{:?}", start.elapsed());
                *tell.lock().unwrap() = Some(status);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let status = told.lock().unwrap().take().unwrap();
        println!("location|{status:?}");
        assert_ne!(status, PermissionStatus::NotSupported);
    }

    /// Never where Windows would have to ask: the dialog would open on the screen of whoever
    /// sits at this machine, and the answer is theirs to give.
    #[test]
    #[ignore = "asks the Windows of this machine, and only where its user has agreed already"]
    fn windows_answers_a_request_that_needs_no_question() {
        if !has_the_process_to_itself(&windows_answers_a_request_that_needs_no_question) {
            return;
        }
        let world = World::new();
        let options: Options = world.options().notifications(Notifications::InApp);
        let told = Arc::new(Mutex::new(None));
        let tell = told.clone();
        gpui_platform::application().run(move |cx: &mut App| {
            let airship = crate::init(options, cx).unwrap();
            let executor = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                let permissions = airship.permissions();
                let location = Permission::Location;
                if permissions.check(&location).await == PermissionStatus::Granted {
                    let start = Instant::now();
                    let request = permissions.request_permission(location, true, false);
                    let patience = executor.timer(Duration::from_secs(5));
                    let change = match future::select(request.boxed(), patience.boxed()).await {
                        Either::Left((change, _)) => Some(change),
                        Either::Right(_) => None,
                    };
                    println!("asked|{:?}", start.elapsed());
                    *tell.lock().unwrap() = Some(change.map(|it| (it.before, it.status)));
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let granted = (PermissionStatus::Granted, PermissionStatus::Granted);
        let told = told.lock().unwrap().take();
        assert_eq!(told.expect("Windows would have to ask"), Some(granted));
    }
}
