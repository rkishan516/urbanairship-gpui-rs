//! Hands notifications to Windows, and hears from it what the user did with them.
//!
//! Every call here crosses to another process, and Windows runs the window procedures of the
//! calling thread while it waits. So none of it may run on the thread of the app's windows.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use futures::{
    FutureExt as _, StreamExt as _,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
    future::{self, Either},
    stream,
};
use gpui::{App, SharedString};
use windows::{
    ApplicationModel::Package,
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{
        NotificationSetting, ToastActivatedEventArgs, ToastDismissedEventArgs, ToastNotification,
        ToastNotificationManager, ToastNotifier,
    },
    core::{HSTRING, IInspectable, Interface as _, Result, h},
};
use windows_registry::CURRENT_USER;

use super::{
    Answer, Command, Event, Line, MAX_ICON, MAX_IMAGE, Pictures, Toast, clicked_button, drawable,
    plain_name,
};

/// An app user model id is no longer.
const MAX_ID: usize = 128;
/// Windows does not tell when the user clears the notification center, so the SDK asks what is
/// left. A browser asks every ten minutes.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// Who the notifications come from, in the eyes of Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    /// The app user model id.
    pub id: String,
    /// Stands above every notification.
    pub name: String,
    /// The app chose them. If not, a name that Windows knows already stays.
    pub is_chosen: bool,
}

impl Identity {
    /// None for an id that Windows could not know an app by.
    pub fn chosen(id: &str, name: &str) -> Option<Self> {
        (!id.trim().is_empty()).then(|| Self {
            id: id.into(),
            name: name.into(),
            is_chosen: true,
        })
    }

    /// For an app that did not say who it is: the name of its program.
    pub fn of_program(program: &Path) -> Option<Self> {
        let name = program.file_stem()?.to_str()?.trim();
        let is_plain = |it: &char| it.is_ascii_alphanumeric() || "._-".contains(*it);
        let plain = |it: char| Some(it).filter(is_plain).unwrap_or('-');
        let id: String = name.chars().map(plain).take(MAX_ID).collect();
        id.contains(|it: char| it.is_ascii_alphanumeric())
            .then(|| Self {
                id,
                name: name.into(),
                is_chosen: false,
            })
    }

    fn classes_key(&self) -> String {
        format!(r"Software\Classes\AppUserModelId\{}", self.id)
    }

    /// Where the pictures of the notifications lie while Windows reads them. The SDK empties it,
    /// so the id is not its name: that can read as a path to somewhere else.
    fn folder(&self) -> PathBuf {
        let folder = std::env::temp_dir().join("airship-notifications");
        folder.join(plain_name(&self.id))
    }

    /// Windows takes the notification of an app it does not know, and shows nothing.
    fn register(&self) {
        let written = CURRENT_USER.create(self.classes_key()).and_then(|key| {
            if self.is_chosen || key.get_string("DisplayName").is_err() {
                key.set_string("DisplayName", &self.name)?;
            }
            Ok(())
        });
        if let Err(error) = written {
            tracing::warn!(%error, "Windows may hide the notifications of an app it does not know");
        }
    }
}

/// An app in a package has its identity from the package, and Windows knows it already.
pub(crate) fn is_packaged() -> bool {
    Package::Current().is_ok()
}

/// Starts the work with Windows away from the thread of the app's windows.
pub(crate) fn open(identity: Identity, cx: &App) -> Line {
    let (commands, asked) = unbounded();
    let (answers, events) = unbounded();
    let executor = cx.background_executor().clone();
    let pause = {
        let executor = executor.clone();
        move || executor.timer(LOOK_EVERY)
    };
    executor
        .spawn(serve(identity, asked, answers, pause))
        .detach();
    Line { commands, events }
}

enum Input {
    Command(Command),
    Signal(Signal),
    /// The SDK is gone.
    Closed,
}

/// Does what the SDK asks, one after the other, and tells it what Windows says.
async fn serve<P>(
    identity: Identity,
    commands: UnboundedReceiver<Command>,
    events: UnboundedSender<Event>,
    pause: impl Fn() -> P,
) where
    P: Future<Output = ()> + Send + 'static,
{
    let (mut center, signals) = Center::new(identity);
    let closed = stream::once(future::ready(Input::Closed));
    let commands = commands.map(Input::Command).chain(closed);
    let mut inputs = stream::select(commands, signals.map(Input::Signal));
    let tell = |tag, push_id, answer| {
        let _ = events.unbounded_send(Event {
            tag,
            push_id,
            answer,
        });
    };
    let mut look = pause().boxed();
    loop {
        let input = match future::select(inputs.next(), look).await {
            Either::Left((input, later)) => {
                look = later;
                input
            }
            Either::Right(((), _)) => {
                look = pause().boxed();
                Some(Input::Signal(Signal::Left))
            }
        };
        match input {
            Some(Input::Command(Command::Show {
                tag,
                push_id,
                toast,
                pictures,
            })) => {
                let shown = center.show(tag.clone(), push_id.clone(), *toast, pictures);
                if let Err(error) = shown {
                    tracing::warn!(%error, "Windows did not take a notification");
                    tell(tag, push_id, Answer::Gone);
                }
            }
            Some(Input::Command(Command::Remove { tag })) => center.remove(&tag),
            Some(Input::Command(Command::Ask(answer))) => {
                let _ = answer.send(center.is_allowed());
            }
            Some(Input::Signal(Signal::Clicked {
                tag,
                push_id,
                button,
            })) => {
                center.forget(&tag, &push_id);
                tell(tag, push_id, Answer::Clicked(button));
            }
            Some(Input::Signal(Signal::Left)) => {
                for (tag, push_id) in center.gone() {
                    tell(tag, push_id, Answer::Gone);
                }
            }
            Some(Input::Closed) | None => return,
        }
    }
}

/// What Windows calls back with, on a thread of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Signal {
    Clicked {
        tag: SharedString,
        push_id: String,
        button: Option<String>,
    },
    /// A notification left the screen. It may lie in the notification center now.
    Left,
}

struct Center {
    identity: Identity,
    notifier: Option<ToastNotifier>,
    /// Windows knows the app, and the folder for the pictures is there.
    is_prepared: bool,
    /// What Windows may still have, by the tag that the SDK gave.
    kept: HashMap<SharedString, Kept>,
    /// How many notifications there were. Keeps their files apart.
    count: u64,
    signals: UnboundedSender<Signal>,
}

struct Kept {
    push_id: String,
    system_tag: HSTRING,
    /// Windows tells of a click only as long as this lives.
    _notification: ToastNotification,
    _files: Files,
}

/// The files of the pictures of one notification. They go when it goes.
#[derive(Default)]
struct Files(Vec<PathBuf>);

impl Drop for Files {
    fn drop(&mut self) {
        for file in &self.0 {
            let _ = fs::remove_file(file);
        }
    }
}

impl Center {
    fn new(identity: Identity) -> (Self, UnboundedReceiver<Signal>) {
        let (signals, heard) = unbounded();
        let center = Self {
            identity,
            notifier: None,
            is_prepared: false,
            kept: HashMap::new(),
            count: 0,
            signals,
        };
        (center, heard)
    }

    /// Whether the user lets this app show notifications. `None` if Windows does not say.
    fn is_allowed(&mut self) -> Option<bool> {
        let setting = self.notifier().and_then(|it| it.Setting()).ok()?;
        Some(setting == NotificationSetting::Enabled)
    }

    /// One with the same tag gives way.
    fn show(
        &mut self,
        tag: SharedString,
        push_id: String,
        mut toast: Toast,
        pictures: Pictures,
    ) -> Result<()> {
        let notifier = self.notifier()?;
        self.prepare();
        self.count += 1;
        let system_tag = plain_name(&tag);
        let mut files = Files::default();
        let mut file = |kind: &str, bytes: Option<Vec<u8>>, most| {
            // Windows may still read the files of the one that had this tag before.
            let name = format!("{system_tag}-{}-{kind}.png", self.count);
            let path = self.identity.folder().join(name);
            let written = drawable(&bytes?, most).and_then(|png| Ok(fs::write(&path, png)?));
            if let Err(error) = written {
                tracing::warn!(%error, "a notification goes without its picture");
                return None;
            }
            files.0.push(path.clone());
            Some(path)
        };
        toast.icon = file("icon", pictures.icon, MAX_ICON);
        toast.image = file("image", pictures.image, MAX_IMAGE);

        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(toast.xml()))?;
        let notification = ToastNotification::CreateToastNotification(&document)?;
        let system_tag = HSTRING::from(system_tag);
        notification.SetTag(&system_tag)?;
        notification.SetGroup(group())?;

        let (signals, clicked) = (self.signals.clone(), (tag.clone(), push_id.clone()));
        notification.Activated(&TypedEventHandler::<_, IInspectable>::new(
            move |_, arguments| {
                let arguments = arguments
                    .as_ref()
                    .and_then(|it| it.cast::<ToastActivatedEventArgs>().ok())
                    .and_then(|it| it.Arguments().ok())
                    .map(|it| it.to_string())
                    .unwrap_or_default();
                let (tag, push_id) = clicked.clone();
                let _ = signals.unbounded_send(Signal::Clicked {
                    tag,
                    push_id,
                    button: clicked_button(&arguments).map(str::to_owned),
                });
                Ok(())
            },
        ))?;
        let signals = self.signals.clone();
        notification.Dismissed(&TypedEventHandler::<_, ToastDismissedEventArgs>::new(
            move |_, _| {
                let _ = signals.unbounded_send(Signal::Left);
                Ok(())
            },
        ))?;

        notifier.Show(&notification)?;
        let kept = Kept {
            push_id,
            system_tag,
            _notification: notification,
            _files: files,
        };
        self.kept.insert(tag, kept);
        Ok(())
    }

    /// Takes a notification from the screen and from the notification center.
    fn remove(&mut self, tag: &str) {
        let Some(kept) = self.kept.remove(tag) else {
            return;
        };
        let id = HSTRING::from(&self.identity.id);
        let removed = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupedTagWithId(&kept.system_tag, group(), &id));
        if let Err(error) = removed {
            tracing::warn!(%error, "Windows keeps a notification that should go");
        }
    }

    /// Windows took this one away itself when the user clicked it.
    fn forget(&mut self, tag: &str, push_id: &str) {
        let is_kept = |kept: &Kept| kept.push_id == push_id;
        if self.kept.get(tag).is_some_and(is_kept) {
            self.kept.remove(tag);
        }
    }

    /// The notifications that Windows has no more, which are forgotten here too.
    fn gone(&mut self) -> Vec<(SharedString, String)> {
        if self.kept.is_empty() {
            return Vec::new();
        }
        let present = match self.present() {
            Ok(present) => present,
            Err(error) => {
                tracing::warn!(%error, "Windows does not say which notifications it has");
                return Vec::new();
            }
        };
        let gone = self
            .kept
            .extract_if(|_, kept| !present.contains(&kept.system_tag));
        gone.map(|(tag, kept)| (tag, kept.push_id)).collect()
    }

    /// The tags of the SDK's notifications on the screen and in the notification center.
    fn present(&self) -> Result<Vec<HSTRING>> {
        let history = ToastNotificationManager::History()?;
        let mut tags = Vec::new();
        for notification in history.GetHistoryWithId(&HSTRING::from(&self.identity.id))? {
            if notification.Group()? == *group() {
                tags.push(notification.Tag()?);
            }
        }
        Ok(tags)
    }

    fn notifier(&mut self) -> Result<ToastNotifier> {
        if let Some(notifier) = &self.notifier {
            return Ok(notifier.clone());
        }
        let id = HSTRING::from(&self.identity.id);
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&id)?;
        self.notifier = Some(notifier.clone());
        Ok(notifier)
    }

    /// Before the first notification, not before: an app that shows none leaves no trace.
    fn prepare(&mut self) {
        if self.is_prepared {
            return;
        }
        self.is_prepared = true;
        self.identity.register();
        let folder = self.identity.folder();
        // What an earlier run of the app left.
        let _ = fs::remove_dir_all(&folder);
        if let Err(error) = fs::create_dir_all(&folder) {
            tracing::warn!(%error, "notifications go without their pictures");
        }
    }
}

/// Sets the notifications of the SDK apart from those that the app shows itself.
fn group() -> &'static HSTRING {
    h!("airship")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{
        collections::HashSet,
        io::Cursor,
        process,
        sync::{Arc, Mutex, MutexGuard},
        thread::{self, JoinHandle, sleep},
        time::Instant,
    };

    use futures::channel::oneshot;
    use image::ImageFormat;

    use super::super::ToastButton;
    use super::*;

    const TITLE: &str = "Airship SDK test";
    /// A square of 48 pixels in one color, and a field of 364 by 180 pixels in another.
    const ICON: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x30\x00\x00\x00\x30\x01\x03\x00\x00\x00\x6d\xcc\x6b\xc4\x00\x00\x00\x06\x50\x4c\x54\x45\x32\x8c\xc1\xff\xff\xff\x56\x8c\xed\x8b\x00\x00\x00\x0d\x49\x44\x41\x54\x78\xda\x63\x60\x18\x05\xd4\x04\x00\x01\x50\x00\x01\x34\xb8\x3a\xd9\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
    const IMAGE: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x01\x6c\x00\x00\x00\xb4\x01\x03\x00\x00\x00\x8a\x4b\x84\x0c\x00\x00\x00\x06\x50\x4c\x54\x45\xe0\x7a\x5f\xff\xff\xff\x93\x91\x63\xc5\x00\x00\x00\x1f\x49\x44\x41\x54\x78\xda\xed\xc1\x01\x0d\x00\x00\x00\xc2\xa0\xf7\x4f\x6d\x0f\x07\x14\x00\x00\x00\x00\x00\x00\x00\xc0\x8f\x01\x21\x0c\x00\x01\xd1\xd7\x78\xd8\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
    const ICON_COLOR: &str = "328cc1";
    const IMAGE_COLOR: &str = "e07a5f";
    /// How often the worker of a test asks Windows what is left.
    const LOOK: Duration = Duration::from_millis(500);

    /// Windows has one screen and one list of notifications.
    static ALONE: Mutex<()> = Mutex::new(());

    fn identity() -> Identity {
        Identity::chosen("example.airship-sdk-test", "Airship SDK test app").unwrap()
    }

    fn settings_key() -> String {
        let settings = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
        format!(r"{settings}\{}", identity().id)
    }

    /// Takes everything of the test app out of Windows.
    fn clean() {
        let identity = identity();
        let id = HSTRING::from(&identity.id);
        let _ = ToastNotificationManager::History().and_then(|it| it.ClearWithId(&id));
        let _ = CURRENT_USER.remove_tree(identity.classes_key());
        let _ = CURRENT_USER.remove_tree(settings_key());
        let _ = fs::remove_dir_all(identity.folder());
    }

    /// How many notifications of the test app Windows has, on the screen or in the notification
    /// center.
    fn present() -> u32 {
        let history = ToastNotificationManager::History().unwrap();
        let id = HSTRING::from(&identity().id);
        history.GetHistoryWithId(&id).unwrap().Size().unwrap()
    }

    fn until(what: &str, check: impl Fn() -> bool) {
        let start = Instant::now();
        while !check() {
            assert!(start.elapsed() < Duration::from_secs(5), "no {what}");
            sleep(Duration::from_millis(50));
        }
    }

    /// The test app in Windows, the way the SDK talks to it. It leaves nothing behind.
    struct Machine {
        commands: UnboundedSender<Command>,
        events: UnboundedReceiver<Event>,
        worker: Option<JoinHandle<()>>,
        _alone: MutexGuard<'static, ()>,
    }

    impl Machine {
        fn new() -> Self {
            let alone = ALONE.lock().unwrap_or_else(|it| it.into_inner());
            clean();
            let (commands, asked) = unbounded();
            let (answers, events) = unbounded();
            let pause = || {
                let (done, waited) = oneshot::channel();
                thread::spawn(move || {
                    sleep(LOOK);
                    let _ = done.send(());
                });
                waited.map(drop)
            };
            let work = serve(identity(), asked, answers, pause);
            Self {
                commands,
                events,
                worker: Some(thread::spawn(|| futures::executor::block_on(work))),
                _alone: alone,
            }
        }

        fn show(&self, tag: &str, push_id: &str, toast: Toast, pictures: Pictures) {
            let show = Command::Show {
                tag: tag.to_owned().into(),
                push_id: push_id.into(),
                toast: Box::new(toast),
                pictures,
            };
            self.commands.unbounded_send(show).unwrap();
        }

        fn is_allowed(&self) -> Option<bool> {
            let (answer, heard) = oneshot::channel();
            self.commands.unbounded_send(Command::Ask(answer)).unwrap();
            futures::executor::block_on(heard).unwrap()
        }

        /// What the SDK hears next, if it hears anything in this time.
        fn event(&mut self, within: Duration) -> Option<Event> {
            let start = Instant::now();
            while start.elapsed() < within {
                if let Ok(event) = self.events.try_recv() {
                    return Some(event);
                }
                sleep(Duration::from_millis(50));
            }
            None
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            self.commands.close_channel();
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
            clean();
        }
    }

    fn quiet(body: &str) -> Toast {
        Toast {
            title: TITLE.into(),
            body: body.into(),
            is_silent: true,
            ..Toast::default()
        }
    }

    fn event(tag: &str, push_id: &str, answer: Answer) -> Event {
        Event {
            tag: tag.to_owned().into(),
            push_id: push_id.into(),
            answer,
        }
    }

    /// What the banner on the screen holds, as `banner.ps1` prints it, or none if there is no
    /// banner within these seconds. Presses the part of that name.
    fn banner(press: &str, seconds: u32) -> Option<String> {
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/notifications/toast/banner.ps1"
        );
        let colors = [ICON_COLOR, IMAGE_COLOR].join(",");
        let output = process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive"])
            .args(["-ExecutionPolicy", "Bypass", "-File", script])
            .args(["-Needle", TITLE, "-Press", press, "-Colors", &colors])
            .args(["-Seconds", &seconds.to_string()])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        // For the one who runs the test with --nocapture.
        println!("{said}");
        match output.status.code() {
            Some(0) => Some(said),
            Some(1) => None,
            code => {
                let error = String::from_utf8_lossy(&output.stderr);
                panic!("the banner could not be read ({code:?}): {said}{error}");
            }
        }
    }

    fn has(banner: &str, start: &str) -> bool {
        banner.lines().any(|line| line.starts_with(start))
    }

    /// How many pixels of the banner have about this color.
    fn pixels(banner: &str, color: &str) -> u32 {
        let start = format!("pixels|{color}|");
        let count = banner.lines().find_map(|line| line.strip_prefix(&start));
        count.unwrap().trim().parse().unwrap()
    }

    /// How long Windows leaves an ordinary banner on the screen.
    fn ordinary_stay() -> Duration {
        let settings = CURRENT_USER.open(r"Control Panel\Accessibility");
        let seconds = settings.and_then(|it| it.get_u32("MessageDuration"));
        Duration::from_secs(seconds.unwrap_or(5).into())
    }

    #[test]
    fn a_program_gives_its_name_to_its_notifications() {
        let of = |program: &str| Identity::of_program(Path::new(program));
        let tidewater = of(r"C:\Apps\Tide Water\Tide Water.exe").unwrap();
        assert_eq!(tidewater.name, "Tide Water");
        assert_eq!(tidewater.id, "Tide-Water");
        assert!(
            !tidewater.is_chosen,
            "a name that Windows has already stays"
        );
        assert_eq!(
            of(r"C:\Apps\tide.water_2-beta.exe").unwrap().id,
            "tide.water_2-beta"
        );
        assert_eq!(
            of(&format!(r"C:\Apps\{}.exe", "a".repeat(300)))
                .unwrap()
                .id
                .len(),
            128
        );
        // Nothing that Windows could know an app by.
        assert_eq!(of(r"C:\Apps\---.exe"), None);
        assert_eq!(of(""), None);
        assert_eq!(Identity::chosen(" ", "Tidewater"), None);
    }

    /// The SDK empties the folder. An id that reads as a path must not lead it anywhere else.
    #[test]
    fn every_app_has_a_folder_of_its_own_for_its_pictures() {
        let ids = [
            "example.tidewater",
            r"example.tidewater\beta",
            "example/tidewater",
            "example:tidewater",
            r"C:\Apps\Tidewater",
            r"..\..",
            "..",
            ".",
        ];
        let all = std::env::temp_dir().join("airship-notifications");
        let folders = ids.map(|id| {
            let folder = Identity::chosen(id, "Tidewater").unwrap().folder();
            assert_eq!(folder.parent(), Some(&*all), "{id}");
            assert!(folder.file_name().is_some(), "{id}");
            folder
        });
        assert_eq!(HashSet::from(folders).len(), ids.len());
    }

    #[test]
    #[ignore = "shows a real system notification"]
    fn windows_shows_the_words_the_pictures_and_the_buttons_and_tells_which_button_was_chosen() {
        let mut machine = Machine::new();
        let button = |id: &str, label: &str| ToastButton {
            id: id.into(),
            label: label.into(),
        };
        let toast = Toast {
            buttons: vec![button("seat", "Pick a seat"), button("later", "Later")],
            ..quiet("The 9:40 is boarding")
        };
        // A kind that a browser shows and Windows itself may not.
        let mut icon = Cursor::new(Vec::new());
        image::load_from_memory(ICON)
            .and_then(|it| it.write_to(&mut icon, ImageFormat::WebP))
            .unwrap();
        let pictures = Pictures {
            icon: Some(icon.into_inner()),
            image: Some(IMAGE.to_vec()),
        };
        machine.show("airship:sailing", "boarding", toast, pictures);

        let banner = banner("Pick a seat", 8).expect("no banner");
        for part in [
            "ControlType.Text|SenderName|Airship SDK test app|",
            "ControlType.Text|Title|Airship SDK test|",
            "ControlType.Text|MessageText|The 9:40 is boarding|",
            "ControlType.Button|VerbButton|Pick a seat|True",
            "ControlType.Button|VerbButton|Later|True",
        ] {
            assert!(has(&banner, part), "no {part} in\n{banner}");
        }
        assert!(pixels(&banner, ICON_COLOR) > 1_000, "no icon in\n{banner}");
        assert!(
            pixels(&banner, IMAGE_COLOR) > 20_000,
            "no image in\n{banner}"
        );

        let chosen = Answer::Clicked(Some("seat".into()));
        let heard = machine.event(Duration::from_secs(5));
        assert_eq!(heard, Some(event("airship:sailing", "boarding", chosen)));
        until("end of the notification", || present() == 0);
    }

    #[test]
    #[ignore = "shows a real system notification"]
    fn a_notification_is_gone_when_the_user_clears_it_and_not_when_it_leaves_the_screen() {
        let mut machine = Machine::new();
        let deal = quiet("Half price on Tuesdays");
        machine.show("airship:deal", "deal", deal, Pictures::default());
        // The X of a banner moves it to the notification center.
        let banner = banner("DismissButton", 8).expect("no banner");
        assert!(pixels(&banner, ICON_COLOR) < 100, "{banner}");
        assert!(pixels(&banner, IMAGE_COLOR) < 100, "{banner}");
        assert_eq!(
            machine.event(LOOK * 6),
            None,
            "it lies in the notification center"
        );
        assert_eq!(present(), 1);

        // What the user does in the notification center.
        let id = HSTRING::from(&identity().id);
        let history = ToastNotificationManager::History().unwrap();
        history.ClearWithId(&id).unwrap();
        let heard = machine.event(Duration::from_secs(5));
        assert_eq!(heard, Some(event("airship:deal", "deal", Answer::Gone)));
        assert_eq!(machine.event(LOOK * 3), None, "it is gone once");
    }

    #[test]
    #[ignore = "shows a real system notification"]
    fn a_notification_that_wants_an_answer_stays_until_the_sdk_takes_it_back() {
        let mut machine = Machine::new();
        let call = Toast {
            stays: true,
            ..quiet("Last call")
        };
        machine.show("airship:call", "call", call, Pictures::default());
        assert!(banner("", 8).is_some(), "no banner");
        sleep(ordinary_stay() + Duration::from_secs(4));
        assert!(banner("", 2).is_some(), "the banner left by itself");

        let tag = "airship:call".into();
        machine
            .commands
            .unbounded_send(Command::Remove { tag })
            .unwrap();
        until("end of the notification", || present() == 0);
        assert_eq!(banner("", 2), None, "the banner is still there");
        assert_eq!(machine.event(LOOK * 3), None, "the SDK took it back itself");
    }

    // The other answer needs the hand of the user: Windows takes it from its settings page, and
    // not from the registry value that the page writes.
    #[test]
    #[ignore = "asks the Windows of this machine, where the user may have turned notifications off"]
    fn windows_lets_an_app_notify_that_the_user_did_not_turn_off() {
        let machine = Machine::new();
        assert_eq!(machine.is_allowed(), Some(true));
    }

    #[test]
    #[ignore = "shows a real system notification"]
    fn an_app_hears_of_a_click_on_its_notification() {
        let alone = ALONE.lock().unwrap_or_else(|it| it.into_inner());
        clean();
        let heard = Arc::new(Mutex::new(None));
        let tell = heard.clone();
        gpui_platform::application().run(move |cx: &mut App| {
            let Line {
                commands,
                mut events,
            } = open(identity(), cx);
            let executor = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                let (answer, allowed) = oneshot::channel();
                commands.unbounded_send(Command::Ask(answer)).unwrap();
                let is_allowed = allowed.await.unwrap();
                commands
                    .unbounded_send(Command::Show {
                        tag: "airship:deal".into(),
                        push_id: "deal".into(),
                        toast: Box::new(quiet("Half price on Tuesdays")),
                        pictures: Pictures::default(),
                    })
                    .unwrap();
                let banner = executor.spawn(async { banner("NormalToastView", 8) }).await;
                let patience = executor.timer(Duration::from_secs(5));
                let event = match future::select(events.next(), patience.boxed()).await {
                    Either::Left((event, _)) => event,
                    Either::Right(_) => None,
                };
                *tell.lock().unwrap() = Some((is_allowed, banner.is_some(), event));
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        clean();
        drop(alone);
        let clicked = event("airship:deal", "deal", Answer::Clicked(None));
        let heard = heard.lock().unwrap().take();
        assert_eq!(heard, Some((Some(true), true, Some(clicked))));
    }
}
