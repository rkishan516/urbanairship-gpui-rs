# Airship for GPUI

[![CI](https://github.com/rkishan516/urbanairship-gpui-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/rkishan516/urbanairship-gpui-rs/actions/workflows/ci.yml)

An Airship client for desktop apps written in Rust with [GPUI](https://crates.io/crates/gpui). It gives such an app what the Airship Web SDK gives a website: channels and contacts, custom events, feature flags, push notifications, scenes, embedded views, preference centers, and subscription forms. Everything the user sees is drawn with GPUI.

This is an unofficial project. Airship did not make it and does not support it.

It follows version 2.25.2 of the Web SDK, and registers the app as a `web` channel. [docs/parity.md](docs/parity.md) compares the two, API by API.

## Status

- The crates are version 0.1.0 and are not published on crates.io. Cargo takes them from this repository.
- **Only a part has been tested against Airship's live service.** A few runs against one test project in the EU data center covered the channel, a named user, tags, attributes, events, a scene in a window with its reports, and sign-out. Pushes, forms and preference centers were not among them. The tests and the demo run against `airship-mock-server`, a stand-in written for this project. Try your own test project before you rely on anything.
- It has been tested on Windows only. For macOS and Linux, CI builds an app with it, and nobody has run one.

Read [Limits](#limits) before you choose this SDK for a product.

## Quick start

You need Rust 1.95 or newer, and an Airship project with a configured web channel. The values you need are in `snippet.html` of the SDK bundle that the Airship dashboard offers for download: `appKey`, `token`, and for push `vapidPublicKey`.

Depend on the crate in this repository:

```toml
[dependencies]
airship-gpui = { git = "https://github.com/rkishan516/urbanairship-gpui-rs" }
gpui = "=0.3.0"
gpui_platform = { version = "=0.3.0", features = ["font-kit", "wayland", "x11"] }
tracing-subscriber = "0.3"
```

Cargo keeps the commit it finds first in your `Cargo.lock`. To choose one yourself, add `rev = "<commit>"`.

The features of `gpui_platform` are for macOS and Linux. Without them, GPUI draws no text on macOS and opens no window on Linux.

This is a whole program. It starts the SDK, and puts an `AirshipLayer` into the root view of its window. Each window that may show messages needs one:

```rust,no_run
use airship_gpui::ui::FocusScope;
use airship_gpui::{AirshipLayer, Config, Credential, Options};
use gpui::{App, Context, Entity, Window, WindowOptions, div, prelude::*};

struct Shop {
    airship: Entity<AirshipLayer>,
}

impl Render for Shop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .focus_scope()
            .size_full()
            .child("Your app")
            .child(self.airship.clone())
    }
}

fn start_airship(cx: &mut App) -> airship_gpui::Result<()> {
    let config = Config::builder("your app key", Credential::Token("your token".into()))
        .storage_dir("airship-data")
        .app_version("1.2.0")
        .build()?;
    let airship = airship_gpui::init(Options::new(config), cx)?;

    cx.spawn(async move |_| match airship.create().await {
        Ok(channel) => println!("Airship channel: {channel}"),
        Err(error) => eprintln!("No Airship channel yet: {error}"),
    })
    .detach();
    Ok(())
}

fn main() {
    tracing_subscriber::fmt::init();
    gpui_platform::application().run(|cx: &mut App| {
        if let Err(error) = start_airship(cx) {
            eprintln!("Airship did not start: {error}");
        }
        cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| Shop {
                airship: cx.new(|cx| AirshipLayer::new(window, cx)),
            })
        })
        .detach();
    });
}
```

What to know about these lines:

- `init` starts the SDK. Call it once, before the app opens a window.
- `create` registers the app as a channel. Airship counts a channel as a user, which may affect your bill, so you choose when to call it. Until then, the SDK keeps your changes and its own events, and sends none of them. A custom event is refused until there is a channel, see [Custom events and screens](#custom-events-and-screens).
- `storage_dir` is where the SDK keeps the channel, queued events, and settings. Give it a directory that belongs to your app. Without one, everything is forgotten when the app quits, and each start creates a new channel.
- For a project in Airship's EU data center, add `.site(Site::Eu)`.
- `AirshipLayer` takes no room in the layout. It draws messages above everything else in the window, and tells the SDK at once when the user comes to the window. Render it for as long as the window is open: a layer that is not drawn gets no messages.
- `focus_scope` makes tab move the keyboard focus, and F6 reach notifications. GPUI does neither by itself. Leave it out if your app handles tab already.

`cx.airship()` returns the SDK everywhere else in the app. The trait `AirshipExt` provides it. Its futures run in any GPUI task, and you do not need tokio.

## From here to a message, a preference center, and a push

To see all three without an account, [run the demo](#run-the-demo) first. Then try them in your app. Of these steps only the second has been done with the live service, so expect surprises, above all in the last one:

1. Start the program above. It prints the id of its channel. Keep the id, because you can use it to send to this one app.
2. **A message.** Make a scene or an in-app message for web channels in the Airship dashboard. Give it a trigger that your app reaches, such as the start of the app or a screen, and an audience that contains your channel. Publish it, and start the program again. The message appears in the `AirshipLayer`. For a screen trigger, report the screen as in [Custom events and screens](#custom-events-and-screens).
3. **A preference center.** Make one in the dashboard, and copy its id. Call `airship_gpui::open_preference_center("the id", cx)` from a button or a menu item. [Preference center](#preference-center) shows how to put it on a page instead.
4. **A push.** This step needs a push server that you choose, so it is the hardest. Set the server and your VAPID public key as in [Push notifications](#push-notifications), call `airship.register()` once the user agrees, and send a push to your channel from Airship. It is unconfirmed that Airship delivers to such a server.

If nothing appears, read the log of the SDK. It writes the log with the crate `tracing`, and the program above prints it. Set the environment variable `RUST_LOG` to `debug` to see more.

## Identify a contact

```rust
use airship_gpui::AirshipExt;

fn signed_in(user_id: String, cx: &mut gpui::App) {
    let airship = cx.airship().clone();
    cx.spawn(async move |_| {
        if let Err(error) = airship.contact().identify(&user_id).await {
            eprintln!("Airship: {error}");
        }
    })
    .detach();
}
```

When the user signs out, call `airship.contact().reset().await`. To register an email address or a phone number, use a [form](#subscription-forms), or `register_email` and `register_sms` on the contact.

## Tags, attributes, and subscription lists

```rust
use airship_gpui::{Airship, Scope};

fn save_choices(airship: &Airship) -> airship_gpui::Result<()> {
    airship
        .channel()
        .edit_tags()
        .add("interests", ["coffee", "tea"])
        .remove("interests", ["juice"])
        .apply()?;

    airship
        .contact()
        .edit_attributes()
        .set("first_name", "Ada")
        .set("loyalty_points", 120)
        .apply()?;

    airship
        .contact()
        .subscriptions()
        .edit()
        .subscribe("weekly_offers", Scope::Email)
        .apply()
}
```

The channel and the contact have the same editors. `apply` stores the change and returns. The SDK sends it in the background, together with the edits that follow within half a second, and tries again when the network is back.

## Custom events and screens

```rust
use airship_gpui::{Airship, CustomEvent};

async fn bought(airship: Airship) -> airship_gpui::Result<()> {
    airship.track_screen("receipt").await?;

    let event = CustomEvent::new("purchased")
        .value(34.5)
        .property("product_id", 1337)
        .transaction_id("order-1042");
    airship.analytics().track(event).await?;
    Ok(())
}
```

Events and screens also trigger in-app messages. The module `templates` has ready-made events for retail, media, and accounts.

`track` returns `Error::MissingChannel` while there is no channel, and the event is not kept, as in the Web SDK. To keep such events and send them once there is a channel, add `.custom_events_wait_for_channel(true)` to the configuration. If Airship no longer knows your app's channel and the SDK replaces it, the events that you track meanwhile wait for the new one.

An event without an interaction id reports the address that your app last gave to `Airship::set_url` before it called `track`, with the type `url`. The address goes to Airship with its query and fragment, so leave out what Airship must not see. An app that never calls `set_url` sends neither field. `CustomEvent::interaction` sets both, and `interaction_id` and `interaction_type` set one of them.

`Error::is_reporting_disabled` stands for the Web SDK's `ReportingDisabledError`. It is true for every error that says that reporting is off, and also for `Error::MissingChannel`, as on the web.

## Feature flags

```rust
use airship_gpui::Airship;

async fn shows_new_checkout(airship: Airship) -> airship_gpui::Result<bool> {
    let flags = airship.feature_flags();
    let flag = flags.get("new_checkout").await?;
    if flag.eligible {
        flags.track_interaction(&flag).await?;
    }
    Ok(flag.eligible)
}
```

`flag.data` holds the variables of the flag. Call `track_interaction` when the user meets the feature.

Create the channel before you ask for a flag or a preference center. Without one, both fail with `Error::MissingChannel`.

## Push notifications

A desktop app has no browser that receives pushes for it. This SDK connects to a server that speaks Mozilla's autopush protocol, and gives Airship the endpoint that this server hands out. You choose the server, and there is no default.

```rust
use airship_gpui::{Config, Credential, Options};

fn with_push(server: &str) -> Result<Options, Box<dyn std::error::Error>> {
    let config = Config::builder("your app key", Credential::Token("your token".into()))
        .vapid_public_key("your VAPID public key")
        .storage_dir("airship-data")
        .build()?;
    Ok(Options::new(config)
        .push_server(server.parse()?)
        .system_notifications("com.example.shop", "Shop"))
}
```

Before you build on this, check these two points:

- Nobody has confirmed that Airship delivers to an autopush endpoint of your choice.
- Mozilla runs its push service for its own products, and its terms apply to you if you use it. You can host the open-source server `autopush-rs` yourself. Airship must be able to reach it.

If you have another way to receive Web Push messages, implement `PushTransport` and pass it to `Options::push_transport`.

Pushes arrive while the app runs. One that is sent while it does not run waits at the push server and shows at the next start, unless its time to live is over by then. `Options::notifications` says who shows them:

| `Notifications` | Shown by |
| --- | --- |
| `Automatic` (default) | The operating system on Windows, under the name of your program. Cards in the window everywhere else |
| `InApp` | Cards in the corner of the window. They wait while the window is hidden or another app is in front |
| `System { app_id, app_name }` | The operating system. `system_notifications` is short for it |
| `SystemSharedWithApp` | The operating system, for an app that sends notifications of its own |
| `App` | Your code, which follows `airship.push().events()` |

On Windows a notification shows the icon, the image, and up to five buttons of the push, and makes the sound of the system. Windows shows only the notifications of an app it knows. So before the first one the SDK writes the name of your app to `Software\Classes\AppUserModelId` in the registry of the user. An app in a package gets the cards from `Automatic`.

Cards leave after eight seconds in view, unless the push requires an interaction. `Options::notification_position` moves them to another edge or corner. F6 takes the keyboard to the cards and back, wherever `FocusScope` moves it with tab. For another key, bind the action `FocusNotifications`.

If your app can run without a window, set `Options::on_open_window`. It runs when the user clicks a system notification and no window is open. The click takes effect as soon as the new window has an `AirshipLayer`.

All notifications go when the Push feature is switched off.

Desktop systems have no permission dialog that GPUI can open. Ask the user yourself, and call `airship.register()` when the answer is yes. The opt-in prompt does both:

```rust
use airship_gpui::forms::{OptInPrompt, PromptOptions};
use gpui::{App, Entity};

fn ask_for_notifications(cx: &mut App) -> Entity<OptInPrompt> {
    let prompt = airship_gpui::opt_in_prompt(PromptOptions::alert(), cx);
    prompt.update(cx, |prompt, cx| prompt.prompt(cx));
    prompt
}
```

Render the returned entity anywhere in the window. `prompt.prompt_with(options, cx)` asks this once with other options. `airship.push().opt_out().await` turns notifications off again.

On Windows, `airship.push().notification_permission()` says whether the user turned your app's notifications off in the settings. The SDK also sets a delegate for `Permission::Location` there. It asks the system for consent when something requests the permission, for example a button in a scene. A delegate of your own takes its place.

## Scenes and in-app automation

Scenes, banners, and modals that you make in the Airship dashboard appear in the `AirshipLayer` when their triggers fire. You need a channel, and nothing else. Report screens and events, as above, so that triggers have something to react to.

To hold messages back, during a checkout for example:

```rust
use airship_gpui::Airship;

fn set_checkout_open(airship: &Airship, is_open: bool) {
    if is_open {
        airship.in_app().pause();
    } else {
        airship.in_app().resume();
    }
}
```

`Config::builder(..).start_in_paused_state(true)` starts paused, and `display_interval` sets the time between messages. For a decision about each message, implement `DisplayDelegate` and pass it to `in_app().set_display_delegate`.

A scene can contain a custom view, which your app draws:

```rust
use airship_gpui::scene_view::{HostNeed, HostView};
use airship_gpui::{Options, SceneExtensions};
use gpui::{AnyView, App, Context, Window, div, prelude::*};

struct StoreMap {
    city: String,
}

impl Render for StoreMap {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(format!("Stores in {}", self.city))
    }
}

struct ShopViews;

impl SceneExtensions for ShopViews {
    fn provides(&self, need: HostNeed<'_>) -> bool {
        matches!(need, HostNeed::CustomView("store_map"))
    }

    fn view(&self, view: HostView, _: &mut Window, cx: &mut App) -> Option<AnyView> {
        let HostView::Custom { properties, .. } = view else {
            return None;
        };
        let city = properties.get("city")?.as_str()?.to_owned();
        Some(cx.new(|_| StoreMap { city }).into())
    }
}

fn with_store_map(options: Options) -> Options {
    options.scene_extensions(ShopViews)
}
```

The place of a custom view that your app does not provide stays empty. With `Options::require_custom_views`, a message with such a view does not show at all.

If you port an app from the Web SDK, `airship_gpui::set_custom_view_delegate` may be closer to what you have. It takes a `CustomViewDelegate` at any time, as `setCustomViewDelegate()` does.

Scenes and preference centers are light or dark as the window is. A scene keeps the colors that it opened with, and the next one follows the window again. If your app has a theme of its own, choose with `Options::scheme`. It applies to forms and prompts too.

The language decides whether a scene runs from left to right or from right to left. If your app knows better, say it with `Options::layout_direction`.

Scenes have the focus rings and scroll bars of a browser, also in text fields for many lines. `Options::host_style` changes them, where a web page would use its style sheet.

### Web pages and videos

GPUI has no web view and no video player. On Windows the crate `airship-webview` adds both. It shows HTML messages, and the web pages and videos of a scene, inside the window of your app. It needs the WebView2 runtime, which is part of Windows 11.

```toml
airship-webview = { git = "https://github.com/rkishan516/urbanairship-gpui-rs" }
```

```rust
use airship_gpui::{Config, Options};
use airship_webview::WebContent;

fn start(config: Config, cx: &mut gpui::App) -> airship_gpui::Result<()> {
    let content = WebContent::new(cx);
    airship_gpui::init(Options::new(config).scene_extensions(content), cx)?;
    Ok(())
}
```

- `WebContent::extensions` takes your own `SceneExtensions`, so that your translations and custom views stay. Your own web view and video player are used where the crate cannot show any.
- `WebContent::allow_list` says which addresses may show and which pages get the `UAirship` object. By default every address may show, and only Airship's own pages get the object. A list that you make from the default keeps "every address". Start with an empty list if you want only the addresses that you name. The list judges the address that a message opens. A page may go elsewhere from there, and loses the object if the list does not give it to the new page.
- `WebContent::data_directory` says where the browser keeps its cookies and its cache.
- `WebContent::is_available` says whether pages and videos can show on this computer.

The browser lies over what GPUI draws. A button or a text that a scene puts over a page or a video still shows, in a cut-out with the background of the scene around it. A video behind the content of a scene is left out.

Everything that the SDK draws on top of the window is above a page too: other messages, the notification cards, the prompts and the preference center. Your own menus and dialogs go under a page unless you name them with `airship_gpui::over_pages`. Each layer needs a name of its own.

```rust
use airship_gpui::over_pages;
use gpui::{IntoElement, ParentElement, Styled, div, px, white};

fn menu() -> impl IntoElement {
    over_pages("app-menu", div().absolute().top(px(32.)).bg(white()).child("Settings"))
}
```

The page is left out where the layer is, so a layer that lets the app shine through shows the window there and not the page. A shadow ends at the edge of the layer. A layer that is to lie over a modal message has to be `deferred` with a priority above 1000.

A plain colour that lets a page through, such as the shade behind a message or a half-transparent background in a scene, is drawn by the page itself. This has limits:

- The colour takes the mouse, not the page: a tap on it runs what the scene has there, and the wheel does not scroll the page. A colour with an alpha of 0 does the same. So does a view without any background, as in the Web SDK. Only the margin around a view leaves the mouse to the page.
- Over a colour that covers a part of a page, the mouse pointer keeps the shape that it had.
- Text or a button on top of the colour stands in a rectangle without the page.
- Where the page itself is transparent, and in the bars beside a video, the colour shows twice.
- A page that is still loading gets the colour when it has loaded.
- Gradients and pictures that let a page through do not show over it.
- The close button of an HTML message keeps its colour.

GPUI and the browser share a thread. While a web view is made, animations go on, but tasks that your app runs in the foreground wait. That took about a second on a busy computer, and up to three for the first web view.

`cargo run -p airship-webview --example web_content` opens a window with a button for each kind. The sample `video` needs a video file as second argument.

Without the crate, and on macOS and Linux, a video or a web view in a scene is a button that opens it in the browser, and an HTML message is not shown. You can supply your own views through `SceneExtensions`.

## Embedded views

An `EmbeddedView` shows the messages for one place in your app. Its id is the one that you give to the embedded content in the Airship dashboard.

```rust
use airship_gpui::EmbeddedView;
use gpui::{Context, Entity, Window, div, prelude::*, px};

struct Home {
    offers: Entity<EmbeddedView>,
}

impl Home {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offers = cx.new(|cx| {
            EmbeddedView::new("home_offers", window, cx)
                .placeholder(|_, _| div().child("No offers today"))
        });
        Self { offers }
    }
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w_full().h(px(240.)).child(self.offers.clone())
    }
}
```

The view is as wide as its parent, and as high as the message with its margins. If the parent is higher and the message should be in its middle, make the parent `.flex().flex_col().overflow_hidden()` and put a `div().flex_1()` before and after the view. A message that is higher than the parent then starts at its top and is cut off, as on the web. A message whose height is a percentage takes that share of the parent's height, so give the parent a height and nothing else that needs room. Without a height, a percentage below 100 cuts the message off. Without a message, the view is as high as its placeholder.

You can keep the view while another tab of your app is open. A message counts as displayed when the view is first drawn with it, and a story in it stands still while the view is not drawn. If you drop the view and make a new one, the message starts on its first page and counts as displayed again.

If you create several views with the same id, each shows its own copy of the message and counts as displayed. Only the first display is an impression. When the user closes one copy, all of them close.

To decide later which messages a place shows, draw an `EmbeddedPlace` with a name, and set the id for that name with `Options::embedded_selectors` or `EmbeddedSelectors::set`.

## Preference center

```rust
use airship_gpui::preference_view::PreferenceCenterView;
use gpui::{App, Entity, Window};

fn settings_page(window: &mut Window, cx: &mut App) -> Entity<PreferenceCenterView> {
    airship_gpui::preference_center("my_preferences", window, cx)
}

fn show_settings_over_the_window(cx: &mut App) -> airship_gpui::Result<()> {
    airship_gpui::open_preference_center("my_preferences", cx)
}
```

Give the page a parent that has a height. Set colors, fonts, and texts with `Options::preference_center_theme` and `preference_center_text`. To draw a preference center yourself, read its definition with `airship.preference_centers()`.

## Subscription forms

A form that registers an email address, a phone number, or both. The terms are required, because the user agrees to them.

```rust
use airship_gpui::forms::{
    Country, EmailChannel, FormChannels, FormString, FormText, SmsChannel, SubscriptionForm,
    SubscriptionOptions, Translations,
};
use gpui::{App, Entity, Window};

fn newsletter_form(window: &mut Window, cx: &mut App) -> Entity<SubscriptionForm> {
    let text = FormText::new("I agree to the <a href=\"https://example.com/terms\">terms</a>.")
        .set(FormString::Heading, "Get our offers");
    let sms = SmsChannel::new("15035550100").country(Country::united_states());
    let options = SubscriptionOptions::new(
        FormChannels::Both(EmailChannel::default(), sms),
        Translations::new("en", text),
    );
    airship_gpui::subscription_form(options, window, cx)
}
```

`15035550100` stands for the number that your project sends messages from. `subscription_modal` shows the same form in a dialog, which can open by itself after a time that you set.

Every text is read as HTML. Links, lists, headings, and inline styles show as on a web page. Images do not show, and tables become plain rows. A form has a heading, a footer, a banner, and a success message only if you set them.

`Theme::style` changes how one part of a form, a dialog, or a prompt looks, as a rule in a style sheet does on a web page:

```rust
use airship_gpui::forms::{Part, SubscriptionOptions};
use gpui::{Styled, px};

fn restyle(options: &mut SubscriptionOptions) {
    options.theme = std::mem::take(&mut options.theme)
        .style(Part::Form, |form, _| form.p(px(16.)))
        .style(Part::Submit, |button, _| button.rounded_full())
        .style(Part::Footer, |footer, _| footer.hidden());
}
```

To draw a form or a prompt yourself, set `SubscriptionOptions::view` or `PromptOptions::view` to a `CustomView`. The SDK still checks what the user types, sends it, keeps the timing, and reports the events. The documentation of both fields has an example.

## Privacy and consent

By default all features are on. To collect nothing until the user agrees, start with everything off:

```rust
use airship_gpui::{Airship, Config, Credential, Feature};

fn config() -> airship_gpui::Result<Config> {
    Config::builder("your app key", Credential::Token("your token".into()))
        .storage_dir("airship-data")
        .data_collection_opt_in(true)
        .build()
}

fn consent_given(airship: &Airship) -> airship_gpui::Result<()> {
    airship.set_data_collection_enabled(true)
}

fn turn_off_analytics(airship: &Airship) -> airship_gpui::Result<()> {
    airship.privacy().disable([Feature::Analytics])
}
```

The SDK remembers the choice for the next start. An app that starts with everything off stores that at its first start. A user who never answered then stays off, also after an update of the app that leaves `data_collection_opt_in` out.

The features are `Push`, `InAppAutomation`, `TagsAndAttributes`, `Contacts`, `FeatureFlags`, and `Analytics`. Calls that need a disabled feature return an error.

`set_data_collection_enabled(true)` turns all features on, and `false` turns all of them off, as in the Web SDK. You can also turn on one feature alone:

```rust
use airship_gpui::{Airship, Feature};

fn messages_allowed(airship: &Airship) -> airship_gpui::Result<()> {
    airship.privacy().enable([Feature::InAppAutomation])
}
```

`Config::builder(..).enabled_features(..)` chooses what is on for a new user. It cannot be combined with `data_collection_opt_in(true)`. `build()` then returns an error, as the Web SDK refuses to start.

What happens to the data depends on who switches a feature off:

- When your app switches a feature off, the SDK deletes what it stored for it: queued events and identifiers, unsent edits, and what it knows about the contact. Switching off `Contacts` also starts a new contact.
- When someone switches a feature off for the whole project at Airship, the SDK stops using it and keeps the data. It goes on when the feature is back.

For an app that must never send analytics, `Config::builder(..).disable_analytics(true)` turns them off for good. A call that would turn them on returns `Error::AnalyticsDisabled` and changes nothing. `set_data_collection_enabled(true)` is such a call, so this app has to turn on the other features by name.

Informing your users and collecting their consent is your responsibility.

## Custom domain

If your project has a custom domain, give its address as the site:

```rust
use airship_gpui::{Config, Credential, Site};

fn config() -> airship_gpui::Result<Config> {
    let domain = "https://airship.example.com".parse().expect("a valid address");
    Config::builder("your app key", Credential::Token("your token".into()))
        .site(Site::Custom(domain))
        .build()
}
```

The SDK then sends its requests to that address, with Airship's paths, as with `apiUrl` in the Web SDK. The address can have a path of its own.

Airship's support has to set up the domain too. [Airship's guide](https://www.airship.com/docs/guides/getting-started/messaging/custom-domain-proxy/) says how to ask for it. Airship can name another address for a feature flag, for a message that it makes for each user, or for an audience check. The SDK asks it only if it is on your domain or, over https, on one of Airship's API hosts. It sends nothing to any other host, because the request would carry your app's credential. The flag then fails with an error, and the message does not show.

## Actions

Buttons, scenes, and pushes can carry actions, such as opening a link or adding a tag. The SDK runs Airship's own actions. Your app can add more:

```rust
use std::sync::Arc;

use airship_gpui::{Action, ActionContext, Options};
use async_trait::async_trait;
use serde_json::Value;

struct AddToCart;

#[async_trait]
impl Action for AddToCart {
    async fn run(&self, value: &Value, _: &ActionContext) -> airship_gpui::Result<()> {
        println!("Add to the cart: {value}");
        Ok(())
    }
}

fn with_cart(options: Options) -> Options {
    options.before_start(|airship, _| {
        airship.actions().register("add_to_cart", Arc::new(AddToCart));
        Ok(())
    })
}
```

This one needs the crates `async-trait` and `serde_json`. If `before_start` returns an error, the SDK does not start, and `init` returns that error.

An action that opens a URL uses the system's browser. To open some URLs in your app instead, return true from `Options::on_open_url`. Only `http`, `https`, `mailto`, `tel`, and `sms` URLs reach the system. Your handler sees all of them, so it can deal with a scheme such as `myshop:`. `airship::is_plain_web_link` says whether an address is an `http` or `https` page without a user name or a password. A relative URL starts from the address that you gave to `Airship::set_url`. Without one, your handler gets it as it is, and the system cannot open it.

For an app with its own routes there is `RouterNavigation::new(base, navigate)`. Install it with `airship.set_navigation_handler(Some(Arc::new(router)))`. It takes the place of `Options::on_open_url`, because there is one handler. `navigate` gets the path below `base` with its query and fragment, and returns a future of a `Result`. The SDK waits for it. When it fails, or when the URL is not below `base`, the SDK opens the URL in the system's browser. A relative URL starts from `base`. The SDK logs the error that `navigate` returns, so leave the query out of it.

## Run the demo

```sh
cargo run -p airship-gpui --example demo
```

The demo has a page for every part of the SDK, and shows the requests that the SDK sends. It talks to a mock server inside its own process. It needs no account, and nothing leaves your computer.

With `-- --system-notifications` at the end, pushes appear as system notifications.

To run the demo against your Airship project, set these environment variables. The first start registers a channel there, which may affect your bill. Later starts use the same channel. The demo keeps it in the directory `airship-gpui-demo-<hash of the app key>` in the system's temporary directory. Delete the directory to start with a new channel.

| Variable | Value |
| --- | --- |
| `AIRSHIP_APP_KEY` | The app key. When it is set, the demo talks to Airship |
| `AIRSHIP_TOKEN` | The app token. Required with the app key |
| `AIRSHIP_SITE` | `eu` for the EU data center |
| `AIRSHIP_VAPID_KEY` | The VAPID public key |
| `AIRSHIP_PREFERENCE_CENTER` | The id of a preference center |
| `AIRSHIP_EMBEDDED_ID` | The id of an embedded view |

The demo receives no pushes then, because it sets no push server.

Smaller examples show one part each: `gallery` in `airship-ui`, `scenes` in `airship-scene-view`, `forms` in `airship-forms`, and `preference_center` in `airship-preference-view`.

## Crates

A GPUI app needs only `airship-gpui`, which re-exports the others where you need them. For a program without GPUI, use `airship`.

| Crate | What it holds |
| --- | --- |
| `airship-gpui` | The SDK for GPUI apps |
| `airship` | The SDK without a user interface |
| `airship-core` | Configuration, storage, HTTP, privacy, locale, permissions |
| `airship-channel` | Channels, contacts, tags, attributes, subscription lists |
| `airship-analytics` | Events, screens, sessions, associated identifiers |
| `airship-audience` | Audience rules, evaluated on the device |
| `airship-remote` | Remote data, feature flags, preference center definitions |
| `airship-automation` | Triggers, limits, and the queue of in-app messages |
| `airship-layout` | Scenes as data and state, without drawing |
| `airship-push` | Web Push messages and the autopush connection |
| `airship-ui` | GPUI widgets that know nothing about Airship |
| `airship-scene-view` | Draws scenes |
| `airship-webview` | Shows web pages and videos of messages inside the window, on Windows |
| `airship-preference-view` | Draws preference centers |
| `airship-forms` | The subscription form and the opt-in prompt |
| `airship-mock-server` | The stand-in for Airship's API, for tests and the demo |

The notes in [docs/protocol](docs/protocol) describe what the SDK sends and expects, and mark what is unconfirmed.

## Platform notes

| | Windows | macOS | Linux |
| --- | --- | --- | --- |
| Built | Yes | Yes | Yes |
| Tested | Yes | No | No |
| System notifications | Text, pictures, buttons, and sound | Only from an app bundle, untested | Untested |

- On macOS and Linux, for an app in a package on Windows, and with `SystemSharedWithApp`, GPUI sends the system notifications. They carry a title, a text, and buttons, and the SDK does not learn that one was dismissed.
- On Windows a notification leaves SVG and AVIF pictures out, and a click on one that an earlier run of the app left reaches nobody.
- GPUI has no share sheet. Text that a message shares goes to the clipboard, unless `Options::on_share` does something else.

## Limits

Unconfirmed against Airship's service:

- Requests that the live check does not make. The [live check](crates/airship/examples/live_check) ran against a test project in the EU data center: channel, named user, tags, attributes, remote data, events, a scene that was shown and closed with its reports, and sign-out. The other formats come from the documentation and from the behavior of the public SDKs.
- Push delivery to an autopush endpoint, as described [above](#push-notifications).
- Audience rules, frequency limits, message variants, and the preference center model. The Web SDK documentation covers them only in part, so they follow Airship's mobile SDKs.

Not there:

- Region triggers.
- Pushes at the moment they are sent, while the app is not running. They show at the next start unless their time to live is over.
- A web view and video playback on macOS and Linux. There a video or web view in a scene is a button that opens it in the browser, and an HTML message is not shown. Your app can supply both through `SceneExtensions`. On Windows the crate `airship-webview` shows them inside the window, except for a video behind the content of a scene. What does not show over a page is [above](#web-pages-and-videos).
- The action `rate_app_action`. The SDK skips it like an unknown action.
- The Message Center, which the Web SDK does not have either.
- APIs that only mean something in a browser, such as service workers, the secure bridge, AMP, and plugin loading.

Different because of GPUI:

- Rounded corners cut the boxes, buttons and images that lie or scroll in them. Text and the app's own views are not cut.
- An animated image that mixes with other layers of a background stands still.
- The SDK tells screen readers the names, states and errors of its controls, and announces new pages and messages. Nobody has tried it with a screen reader. The app behind a dialog stays visible to them, because GPUI cannot hide it.
- Each star or number of a score is a tab stop of its own. The arrow keys do not move between them.

Limits that this SDK sets itself:

- An image can take 128 MB of memory once it is decoded, and a third more for its smaller copies. A longer animation is cut to the frames that fit, and a larger photo or SVG is kept in a smaller size. A still image of more than 134 million pixels, and an animation with a single frame above the limit, are not shown.
- A message shows once all its pictures are loaded. If a picture cannot be loaded, or does not arrive within 30 seconds, the message does not show until the app starts again.
- An SVG image cannot read files or load anything from the network, so pictures and styles that it links to are missing.
- Text in a scene is at most 500 pixels high, and a score has at most 500 numbers.

[docs/parity.md](docs/parity.md) has the full list.

## What an app may notice after an upgrade

If your app used an earlier state of this SDK, these changes can show.

Errors and data:

- `track` fails with `Error::MissingChannel` while there is no channel. `custom_events_wait_for_channel` keeps the events instead.
- `build()` fails if `data_collection_opt_in` and `enabled_features` are combined, and for a custom site with user info, a query, a fragment, or a path that begins with two slashes.
- On Windows the reported country is the one of the regional format, for example `IN` instead of `US` with the interface in English (US) and the format English (India). Audiences by country follow it.
- A session goes on after a crash, for up to 30 minutes after the app was last in use.
- A permission delegate hears `true` for `is_user_interaction` for every request of a scene.
- With `disable_analytics`, `set_data_collection_enabled(true)` fails and turns nothing on.
- `Analytics::is_enabled` is false until there is a channel.
- After `Airship::set_url`, relative URLs reach your handler as whole URLs, and custom events without an interaction id carry that address.
- Nothing is fetched before your app asks for a channel. Until then flags and preference centers fail with `Error::MissingChannel`.
- Edits of tags, attributes, and lists go out half a second after the last one. `Airship::shutdown` sends them at once.
- A start within five minutes of the last one uses the stored messages, flags, and preference centers.
- A session is reported only if analytics is on when the app starts. If there is no channel yet, analytics has to be on when the channel is created, and the report carries that time. Switching analytics on or off sends no registration.
- Tags, attributes, and lists that your app edits right before `identify` or `contact.reset` go to the contact they were made for. The Web SDK sends them to the next one.

Events of scenes:

- The resolution goes out after the exit motion, and the display time counts that motion. The actions of a button run before.
- Every end of a scene is reported as `user_dismissed` without a button. Other messages report as before.
- Taps of buttons that validate or submit a form carry no reporting metadata.
- The first page event has no form context. The view of the last page comes after the completion of the pager.
- The result of a form comes before the button tap, and includes untouched texts and checkboxes. Texts are not trimmed, and spaces satisfy a required text.
- A form without a submit button reports too. A submitted form reports the type that its layout names, and an NPS form without a score reports no result.
- If a press closes a scene, the gestures of all pagers under the pointer are reported before the resolution.

What users see:

- On Windows, the system shows the notifications by default. `Options::notifications` brings the cards back.
- Every `EmbeddedView` with one id shows a copy of the message, and closing one closes all.
- A message shows even if your app does not draw its custom view, unless you set `Options::require_custom_views`.
- Text in a scene that names only fonts the computer does not have is in Times New Roman on Windows, or the serif font elsewhere, as in a browser. If one name in the `font_families` of a scene is not valid CSS, the text keeps the font of your app, as on the web: the author of the scene has to write a name such as `Source Sans 3` in single quotes. Names after a semicolon do not count. A name such as "Segoe UI Light" or "Arial Black" is that weight of its family. GPUI cannot draw widths, so "Bahnschrift Condensed" is as wide as "Bahnschrift", and bold text in a light, regular or medium font named this way has the bold letters of the family, which are wider than in a browser. Fonts without bold letters of their own, such as Impact, get thickened ones from GPUI, which are 3 to 6 % wider than those of Edge. Register your brand font with GPUI (`cx.text_system().add_fonts`), and name it in scenes by its family.
- A label in a scene that states no alignment shows a single row in the middle, and starts longer text at the left, as on the web. In a button all rows are in the middle.
- Text in a scene without a size is 16 pixels high, `sans-serif` is Arial, and links are blue.
- A scene that scrolls has a bar 15 pixels wide, and can be reached with tab.
- The pages of a scene turn by a drag with the mouse as in the Web SDK. A drag can start on a button, and then presses nothing. The arrow keys, Space, Enter, and the wheel turn no page.
- A tap on a page ends within 0.4 seconds, a hold begins then, and a swipe up or down takes 250 pixels.
- A scene with a pager on a page of another pager gives a tap, a hold and a swipe up or down to both.
- A link on a page that can be dragged opens if the mouse moved less than 8 pixels, elsewhere up to 3.
- A banner with several pages can be dragged away by its pages, and a press on a scroll bar counts for the page too. A drag of 8 pixels up or down moves the banner alone, also from a button, a switch or a score: nothing on it is tapped, its pages report no tap, hold or swipe, and its links do not open. Text fields and dropdowns keep a drag that starts on them.
- A scene with several pages takes the keyboard focus when it opens and with each new page, also as a banner or an embedded view. Any other dialog opens with the focus on its first control, and shows the ring if nobody has clicked in the window yet. Your app gets the focus back when the scene closes.
- The longer side of the window decides which design of a scene shows.
- An open scene keeps its colors when the window turns light or dark.
- Banners and modals come and go with the transitions of the Web SDK.
- A message shows only once all its pictures are loaded. A picture of a kind or size that is not drawn here, such as AVIF, does not hold the message back: it shows without that picture. Of a damaged PNG, JPEG or GIF the part that arrived shows.
- A picture can be inside the layout, in a `data:` address. An SVG needs the type `image/svg+xml` there.
- A banner leaves on time, also under the pointer or with the keyboard in it.
- Checking or handing in a form takes one second, or up to two right after typing. An edit meanwhile takes the press back. The buttons of an invalid form do nothing until an answer changes.
- Forms have no heading and no success message of their own.
- All subscription modals share one memory of when they were shown, unless you give them ids.

Web pages and videos, with the crate `airship-webview`:

- Buttons and texts that a scene puts over a page or a video show. So does what the SDK itself draws over the window. Your own layers need `airship_gpui::over_pages` for that.
- The shade of a modal message also darkens the page of an embedded one.
- A button or a tappable box with a see-through background works over a page, and the page hears nothing of the tap. Quick clicks on both sides of the edge of the page count apart, so a double click across it is two single ones.
- Pages and videos have the round corners of their frame, and tab reaches them.
- A video in a video controller starts by itself and without sound, whatever its own options say.
- A video without controls leaves the mouse to the scene, one with controls keeps it. A video stands still while its story is paused.
- The colors of a video file differ by up to 4 of 255.
- A page opens the user's browser only after a click or a key of the user in it. `window.close()` does nothing.
- An HTML message whose address your allow list denies does not count as displayed.
- An HTML message closes when its browser ends or cannot start.
- If your app quits while a web view is being made, it waits for the browser. That took 1.7 to 2.6 seconds in 15 runs, no longer with five web views than with one, and it never takes more than ten.
- An action that a page runs with a callback gives its error to the callback, and sends no event of the scene.
- Your own web view and video player in `WebContent::extensions` are asked where the crate cannot show any.
- Logs leave out the query of an address.

Code that no longer compiles:

- `SceneOptions::follows_appearance` is gone.
- `TagGroupMutation` is a struct with `set` and `change` instead of an enum.
- `SpanStyle` and `RunStyle` have new fields. Add `..Default::default()` where you build one.
- If you drive `SceneState` yourself, send `SceneEvent::Gone` once the scene has left the screen. `SceneView::end` does it for a view.
- If you implement `Identity`, `contact_token` returns the contact together with the token. `RemoteDataSnapshot` has the new field `is_confirmed`.
- `Transition::enter` and `Transition::exit` are an `Option<TransitionEffect>`, and `ModalPlacement` has the new field `web`.
- `HostView::Web` and `VideoPlayer` have the new field `place`. `VideoPlayer` also has `fit`, `position`, and `is_held`.
- `HostNeed::WebView` carries the address of the page.
- `PageEnvironment` has new fields, and `PageRequest` has the new variant `RunAction`.
- `HostPlace::covers` also gives the layers over the window. If you cut your own web view, read it once the frame is over, and show `HostPlace::shades` in your page.

## Tests

```sh
cargo test --workspace
```

The tests use GPUI's test platform and the mock server. They open no windows, and connect only to your own computer. One more test shows web pages and videos in a real window. It needs Windows with the WebView2 runtime, runs on a desktop of its own that you do not see, and takes one to two minutes: `cargo test -p airship-webview --test desktop -- --ignored`. The Rust examples in this file are part of the tests, so they compile.

## License

Apache-2.0. See [LICENSE](LICENSE), and [NOTICE](NOTICE) for the work of others that this project builds on.

Airship is a trademark of its owner. This project uses the name only to say what it works with.
