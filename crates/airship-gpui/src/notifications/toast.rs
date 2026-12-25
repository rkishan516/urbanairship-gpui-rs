//! What Windows is asked to show for a push, and what it hands back when the user answers.

pub(crate) mod center;

use std::{
    fmt::Write as _,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

use airship::{PermissionDelegate, PermissionStatus, PushMessage};
use async_trait::async_trait;
use futures::channel::{
    mpsc::{UnboundedReceiver, UnboundedSender},
    oneshot,
};
use gpui::{App, SharedString};
use url::Url;

use crate::options::Notifications;

use center::Identity;

/// Windows draws no more.
const MAX_BUTTONS: usize = 5;
/// Stands before the id of a button in what Windows hands back, so that a button without an id
/// is still not a click on the notification itself.
const BUTTON: &str = "button:";

/// A notification of Windows.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Toast {
    pub title: String,
    pub body: String,
    /// Stands beside the text.
    pub icon: Option<PathBuf>,
    /// Lies above the text, as wide as the notification.
    pub image: Option<PathBuf>,
    pub buttons: Vec<ToastButton>,
    /// The sender wants an answer.
    pub stays: bool,
    pub is_silent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToastButton {
    pub id: String,
    pub label: String,
}

/// The bytes of the pictures of a notification. One that could not be fetched is left out.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Pictures {
    pub icon: Option<Vec<u8>>,
    pub image: Option<Vec<u8>>,
}

/// What the SDK asks of the notifications of Windows.
#[derive(Debug)]
pub(crate) enum Command {
    /// One with the same tag gives way.
    Show {
        tag: SharedString,
        /// Another push may have had this tag before.
        push_id: String,
        toast: Box<Toast>,
        pictures: Pictures,
    },
    /// From the screen and from the notification center.
    Remove { tag: SharedString },
    /// Whether the user lets the app show notifications. `None` if Windows does not say.
    Ask(oneshot::Sender<Option<bool>>),
}

/// What became of a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Event {
    pub tag: SharedString,
    pub push_id: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    /// On the notification itself, or on the button with this id.
    Clicked(Option<String>),
    /// Windows has it no more: the user sent it away, or it never showed.
    Gone,
}

/// The way to the notifications of Windows, and back.
pub(crate) struct Line {
    pub commands: UnboundedSender<Command>,
    pub events: UnboundedReceiver<Event>,
}

/// Stands in for Windows in a test, which holds the other ends of the line.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Wired {
    pub line: Option<Line>,
    /// Who the SDK said the notifications come from.
    pub identity: Option<Identity>,
}

#[cfg(test)]
impl gpui::Global for Wired {}

/// Opens the line if these notifications are for Windows to show, and it can.
pub(crate) fn open(mode: &Notifications, cx: &mut App) -> Option<Line> {
    let identity = match mode {
        Notifications::System { app_id, app_name } => Identity::chosen(app_id, app_name)?,
        Notifications::Automatic => Identity::of_program(&std::env::current_exe().ok()?)?,
        Notifications::InApp | Notifications::SystemSharedWithApp | Notifications::App => {
            return None;
        }
    };
    #[cfg(test)]
    if cx.has_global::<Wired>() {
        let wired = cx.global_mut::<Wired>();
        wired.identity = Some(identity);
        return wired.line.take();
    }
    // A test of the app shows nothing for real. An app in a package has another way to Windows.
    if cx.is_test() || center::is_packaged() {
        return None;
    }
    Some(center::open(identity, cx))
}

/// Windows knows whether the user lets the app show notifications, and never asks.
pub(crate) struct SystemPermission<D> {
    pub commands: UnboundedSender<Command>,
    /// Answers when Windows does not.
    pub otherwise: D,
}

impl<D> SystemPermission<D> {
    async fn is_allowed(&self) -> Option<bool> {
        let (answer, heard) = oneshot::channel();
        self.commands.unbounded_send(Command::Ask(answer)).ok()?;
        heard.await.ok()?
    }
}

#[async_trait]
impl<D: PermissionDelegate> PermissionDelegate for SystemPermission<D> {
    async fn check(&self) -> PermissionStatus {
        match self.is_allowed().await {
            Some(true) => PermissionStatus::Granted,
            Some(false) => PermissionStatus::Denied,
            None => self.otherwise.check().await,
        }
    }

    async fn request(&self) -> PermissionStatus {
        self.request_permission(false).await
    }

    async fn request_permission(&self, is_user_interaction: bool) -> PermissionStatus {
        match self.is_allowed().await {
            Some(true) => PermissionStatus::Granted,
            Some(false) => PermissionStatus::Denied,
            None => self.otherwise.request_permission(is_user_interaction).await,
        }
    }
}

impl Toast {
    /// The words and the buttons of a push. The pictures come later, as they have to be fetched.
    pub fn of(push: &PushMessage) -> Self {
        let (title, body) = super::words(push);
        let buttons = push.buttons.iter().map(|button| ToastButton {
            id: button.id.clone(),
            label: button.label.clone(),
        });
        Self {
            title,
            body,
            buttons: buttons.collect(),
            stays: push.require_interaction,
            ..Self::default()
        }
    }

    /// In the words of the toast schema.
    pub fn xml(&self) -> String {
        let mut xml = String::from("<toast");
        if self.stays {
            xml.push_str(" scenario=\"reminder\"");
        }
        xml.push_str("><visual><binding template=\"ToastGeneric\">");
        for text in [&self.title, &self.body] {
            if !text.is_empty() {
                let _ = write!(xml, "<text>{}</text>", escaped(text));
            }
        }
        let pictures = [("appLogoOverride", &self.icon), ("hero", &self.image)];
        for (placement, picture) in pictures {
            if let Some(address) = picture.as_deref().and_then(file_address) {
                let address = escaped(&address);
                let _ = write!(xml, "<image placement=\"{placement}\" src=\"{address}\"/>");
            }
        }
        xml.push_str("</binding></visual>");

        let buttons = self.buttons.iter().take(MAX_BUTTONS);
        let mut actions: String = buttons
            .map(|button| {
                let (label, id) = (escaped(&button.label), escaped(&button.id));
                format!("<action content=\"{label}\" arguments=\"{BUTTON}{id}\"/>")
            })
            .collect();
        if self.stays && actions.is_empty() {
            // Windows lets a toast stay only if it has a button. It words this one itself.
            actions
                .push_str("<action activationType=\"system\" arguments=\"dismiss\" content=\"\"/>");
        }
        if !actions.is_empty() {
            let _ = write!(xml, "<actions>{actions}</actions>");
        }
        if self.is_silent {
            xml.push_str("<audio silent=\"true\"/>");
        }
        xml.push_str("</toast>");
        xml
    }
}

/// The button that the user chose, or none for a click on the notification itself.
pub(crate) fn clicked_button(arguments: &str) -> Option<&str> {
    arguments.strip_prefix(BUTTON)
}

/// Stands for a text of any length where only a short and plain one will do. Windows takes 64
/// characters at most as the tag of a notification.
pub(crate) fn plain_name(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The ending of the file that a picture goes to, or none if Windows cannot draw it.
pub(crate) fn picture_extension(bytes: &[u8]) -> Option<&'static str> {
    let kinds: [(&[u8], &str); 4] = [
        (b"\x89PNG\r\n\x1a\n", "png"),
        (b"\xff\xd8\xff", "jpg"),
        (b"GIF8", "gif"),
        (b"BM", "bmp"),
    ];
    let kind = kinds.iter().find(|(start, _)| bytes.starts_with(start));
    kind.map(|(_, extension)| *extension)
}

/// An app without a package may show pictures from files only.
fn file_address(path: &Path) -> Option<String> {
    Url::from_file_path(path).ok().map(String::from)
}

/// For text and for attributes. Leaves out what XML has no way to write.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            // An attribute would turn them into spaces.
            '\n' | '\r' | '\t' => {
                let _ = write!(escaped, "&#{};", u32::from(character));
            }
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
pub(crate) mod wired;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use airship::PushMessage;
    use serde_json::json;
    use windows::{Data::Xml::Dom::XmlDocument, core::HSTRING};

    use super::*;

    fn push(payload: serde_json::Value) -> PushMessage {
        let mut payload = payload;
        payload["channel_id"] = "channel-1".into();
        PushMessage::parse(payload, &Default::default()).unwrap()
    }

    fn boarding() -> Toast {
        Toast {
            title: "Tidewater".into(),
            body: "The 9:40 is boarding".into(),
            ..Toast::default()
        }
    }

    /// What Windows makes of it. Nothing shows.
    fn parsed(toast: &Toast) -> XmlDocument {
        let document = XmlDocument::new().unwrap();
        document.LoadXml(&HSTRING::from(toast.xml())).unwrap();
        document
    }

    fn texts(document: &XmlDocument, tag: &str, attribute: &str) -> Vec<String> {
        let nodes = document.GetElementsByTagName(&HSTRING::from(tag)).unwrap();
        (0..nodes.Length().unwrap())
            .map(|index| {
                let node = nodes.Item(index).unwrap();
                if attribute.is_empty() {
                    return node.InnerText().unwrap().to_string();
                }
                let attributes = node.Attributes().unwrap();
                let named = attributes.GetNamedItem(&HSTRING::from(attribute));
                named.map_or_else(|_| String::new(), |it| it.InnerText().unwrap().to_string())
            })
            .collect()
    }

    #[test]
    fn a_toast_carries_the_title_and_the_text() {
        assert_eq!(
            boarding().xml(),
            "<toast><visual><binding template=\"ToastGeneric\">\
             <text>Tidewater</text><text>The 9:40 is boarding</text>\
             </binding></visual></toast>"
        );
    }

    #[test]
    fn a_push_without_a_title_shows_its_text_alone() {
        let toast = Toast::of(&push(json!({ "send_id": "deal", "body": "Half price" })));
        assert_eq!(texts(&parsed(&toast), "text", ""), ["Half price"]);
    }

    #[test]
    fn a_push_gives_its_words_and_its_buttons() {
        let toast = Toast::of(&push(json!({
            "send_id": "boarding",
            "title": "Tidewater",
            "body": "The 9:40 is boarding",
            "require_interaction": true,
            "buttons": [
                { "id": "seat", "label": "Pick a seat" },
                { "id": "later", "label": "Later" },
            ],
        })));
        assert_eq!(toast.title, "Tidewater");
        assert_eq!(toast.body, "The 9:40 is boarding");
        assert!(toast.stays);
        assert!(!toast.is_silent, "a browser plays the sound of the system");
        let document = parsed(&toast);
        assert_eq!(
            texts(&document, "action", "content"),
            ["Pick a seat", "Later"]
        );
        let arguments = texts(&document, "action", "arguments");
        let chosen: Vec<_> = arguments.iter().map(|it| clicked_button(it)).collect();
        assert_eq!(chosen, [Some("seat"), Some("later")]);
    }

    #[test]
    fn a_click_on_the_notification_itself_names_no_button() {
        let document = parsed(&boarding());
        assert_eq!(texts(&document, "toast", "launch"), [""]);
        assert_eq!(clicked_button(""), None);
        assert_eq!(clicked_button("button:"), Some(""));
    }

    #[test]
    fn what_the_sender_wrote_cannot_break_the_toast() {
        let toast = Toast {
            title: "Fish & <chips> \"today\"".into(),
            body: "It's \u{1}here\n]]>".into(),
            buttons: vec![ToastButton {
                id: "a\"b<c>&".into(),
                label: "Yes & <no>".into(),
            }],
            ..Toast::default()
        };
        let document = parsed(&toast);
        assert_eq!(
            texts(&document, "text", ""),
            ["Fish & <chips> \"today\"", "It's here\n]]>"]
        );
        assert_eq!(texts(&document, "action", "content"), ["Yes & <no>"]);
        let arguments = texts(&document, "action", "arguments");
        assert_eq!(clicked_button(&arguments[0]), Some("a\"b<c>&"));
    }

    #[test]
    fn the_pictures_are_files_that_windows_reads() {
        let toast = Toast {
            icon: Some(r"C:\Temp\airship toasts\icon.png".into()),
            image: Some(r"C:\Temp\airship toasts\image.jpg".into()),
            ..boarding()
        };
        let document = parsed(&toast);
        assert_eq!(
            texts(&document, "image", "placement"),
            ["appLogoOverride", "hero"]
        );
        assert_eq!(
            texts(&document, "image", "src"),
            [
                "file:///C:/Temp/airship%20toasts/icon.png",
                "file:///C:/Temp/airship%20toasts/image.jpg"
            ]
        );
    }

    #[test]
    fn a_toast_makes_the_sound_of_the_system_unless_it_is_silent() {
        assert!(texts(&parsed(&boarding()), "audio", "silent").is_empty());
        let silent = Toast {
            is_silent: true,
            ..boarding()
        };
        assert_eq!(texts(&parsed(&silent), "audio", "silent"), ["true"]);
    }

    #[test]
    fn a_toast_that_wants_an_answer_stays_and_can_be_sent_away() {
        assert_eq!(texts(&parsed(&boarding()), "toast", "scenario"), [""]);
        let lasting = Toast {
            stays: true,
            ..boarding()
        };
        let document = parsed(&lasting);
        assert_eq!(texts(&document, "toast", "scenario"), ["reminder"]);
        // Windows lets a toast stay only if it has a button.
        assert_eq!(texts(&document, "action", "activationType"), ["system"]);
        assert_eq!(texts(&document, "action", "arguments"), ["dismiss"]);

        let with_button = Toast {
            buttons: vec![ToastButton {
                id: "seat".into(),
                label: "Pick a seat".into(),
            }],
            ..lasting
        };
        let document = parsed(&with_button);
        assert_eq!(texts(&document, "action", "content"), ["Pick a seat"]);
    }

    #[test]
    fn windows_gets_no_more_buttons_than_it_draws() {
        let button = |id: usize| ToastButton {
            id: id.to_string(),
            label: format!("Choice {id}"),
        };
        let toast = Toast {
            buttons: (0..7).map(button).collect(),
            ..boarding()
        };
        assert_eq!(texts(&parsed(&toast), "action", "content").len(), 5);
    }

    #[test]
    fn a_tag_of_any_length_fits_windows() {
        let long = "airship:".to_owned() + &"sailing".repeat(40);
        assert_eq!(plain_name(&long), plain_name(&long));
        assert_ne!(plain_name(&long), plain_name("airship:sailing"));
        for tag in [long.as_str(), "airship:sailing", ""] {
            let short = plain_name(tag);
            assert!((1..=64).contains(&short.len()), "{short}");
        }
    }

    #[test]
    fn a_picture_goes_to_a_file_of_its_kind() {
        assert_eq!(picture_extension(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(picture_extension(b"\xff\xd8\xff\xe0...."), Some("jpg"));
        assert_eq!(picture_extension(b"GIF89a...."), Some("gif"));
        assert_eq!(picture_extension(b"BM......"), Some("bmp"));
        assert_eq!(picture_extension(b"<svg xmlns="), None);
        assert_eq!(picture_extension(b""), None);
    }
}
