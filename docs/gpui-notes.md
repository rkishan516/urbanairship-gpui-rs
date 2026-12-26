# GPUI 0.3.0 notes

Facts for code that draws the SDK's surfaces. `T` marks a fact that a test in
`crates/airship-ui/tests/gpui_notes.rs` or `tests/widgets/` checks. `W` marks one seen in the
running gallery on Windows. `S` marks one read in the 0.3.0 source and not run. A call without a
mark compiles in `airship-ui` or exists in the source with that signature. What could not be checked
says "unconfirmed".

Read the published source, not GPUI's `main` branch. The APIs differ. The published source is in
`~/.cargo/registry/src/*/gpui-0.3.0`, with `examples/` and `docs/` beside `src/`.

## Reach for `airship-ui` first

| Need | Use |
| --- | --- |
| Text field | `TextInput::single_line`, `TextInput::multi_line` |
| Press, check, choose, switch | `Button`, `Toggle::{checkbox, radio, switch}` |
| Drop-down list | `Select` |
| Styled text with links | `RichText`, `TextSpan`, `SpanStyle` |
| Image from a URL through the SDK's own client | `RemoteImage`, `ImageLoader`, `ImageFit` |
| Dialog over the app | `Modal` |
| Banner that slides in and closes itself | `Toast` |
| Tab order in your own container | `FocusScope::{focus_scope, focus_trap}` |
| Colours from the wire | `parse_hex`, `parse_hex_alpha`, `Scheme` |

Call `airship_ui::init(cx)` once before the first widget. A repeated call does nothing.
`examples/gallery.rs` uses every widget. Run it with `cargo run -p airship-ui --example gallery`.

## Settings that belong to the host

An `App` has one of each of these, and the last caller wins. The SDK must not set them silently.

- `cx.set_http_client(..)`. `img("https://..")` uses it. Load SDK images through `RemoteImage`.
- `cx.set_app_identity(id, name)`. System notifications need it.
- `cx.on_system_notification_response(..)`. A second registration replaces the first (T). Give the
  host a function that takes a `SystemNotificationResponse` and says whether the SDK handled it, or
  make the SDK's registration opt-in.
- `cx.set_window_appearance(..)`, `cx.set_quit_mode(..)`, `cx.set_reduce_motion(..)`.

`observe_*`, `on_window_closed` and `on_app_quit` add a listener, so they are safe to share.

## Async and tasks

`cx.spawn` runs on the main thread and may touch entities. `cx.background_spawn` runs a `Send`
future on the thread pool. Both return a `Task`. Dropping a `Task` cancels it, so store it in the
entity that owns the work. `.detach()` lets it run on. (T)

```rust
struct Inbox { unread: usize, _loop: Task<()> }

cx.new(|cx| Inbox {
    unread: 0,
    _loop: cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            let polled = cx.background_spawn(async { 1 }).await;
            let alive = this.update(cx, |inbox: &mut Inbox, cx| {
                inbox.unread += polled;
                cx.notify();
            });
            if alive.is_err() { break; }
        }
    }),
});
```

- In `Context<T>::spawn`, `this` is a `WeakEntity<T>`. `update` fails once the entity is gone.
- `cx.spawn_in(window, async move |this, cx| ..)` also gives access to the window.
- GPUI's executor is not tokio. A tokio future (reqwest, a tokio timer) must run on the SDK's
  runtime. `airship_core`'s `runtime.run(future)` returns a future that any executor can await.
- A cancelled task drops its future the next time the executor runs, not inside `drop`. (T)
- `cx.background_executor().timer(..)` and animations follow the test clock. `Instant::now()` does
  not. Use `cx.background_executor().now()`.
- `gpui::Result` is `anyhow::Result`, but `gpui::Error` does not exist. Build an error with
  `std::io::Error::other("..").into()` or depend on `anyhow`.

## Entities and globals

```rust
struct SharedInbox(Entity<Inbox>);
impl Global for SharedInbox {}

cx.set_global(SharedInbox(inbox));
cx.observe_global::<SharedInbox>(|cx| { /* set or updated */ }).detach();
let inbox = cx.try_global::<SharedInbox>();
```

- `cx.notify()` redraws an entity's view and runs `cx.observe(&entity, ..)`. `cx.emit(event)` runs
  `cx.subscribe(&entity, ..)` and needs `impl EventEmitter<Event> for T`.
- Every `Subscription` stops when dropped. Store it, or call `.detach()` to tie it to the entity.
- Updating an entity while it is already being updated panics. (T) Leave the update first with
  `cx.defer(..)`, `cx.defer_in(window, ..)` or `window.defer(cx, ..)`.
- A `RenderOnce` element keeps state between frames with
  `window.use_keyed_state(id, cx, |window, cx| State)`, which returns an `Entity<State>`. (T)

## Drawing over the app's window

GPUI has no way to add a layer to a window from outside its view tree. The host has to render one
SDK element somewhere. It does not have to wrap its root view. (T)

```rust
deferred(
    anchored()
        .position(point(px(0.), px(0.)))
        .child(div().w(viewport.width).h(viewport.height).occlude().child(content)),
)
.with_priority(1)
```

- `deferred` paints after the root tree and ignores the clipping of its ancestors. (T)
- `anchored().position(..)` uses window coordinates, whatever the parent's position is. (T)
- Deferred elements paint in rounds. One nested inside another paints in a later round, above it.
  Within a round, a higher priority paints later. (T)
- A deferred element keeps its parent's key context, focus path, element ids and text style. Set
  the font, size and colour again if the host's must not leak in.
- `airship-ui` uses these priorities: `Toast` 900, `Modal` 1000, a `Toast` above modals 1050,
  `Select` options 1100. The notification cards of `airship-gpui` have 1050 too.
- `.occlude()` blocks the mouse for everything below. `.block_mouse_except_scroll()` lets scrolling
  through. `.on_mouse_down_out(..)` reports a press outside the element.
- `anchored().snap_to_window_with_margin(px(8.))` keeps a popup inside the window.

If the host renders nothing of the SDK, open a window of your own instead.

## Whole pixels

- GPUI rounds the lengths of a style to whole device pixels before the layout, and the edges of each
  box after it. Percentages, flex shares and what is centred keep their fractions in between. (S)
- A half goes to the left and up. In a browser it goes to the right and down. A box of 33 px in the
  middle of one of 60 px starts at 13 px in GPUI and at 14 px in a browser. (S, W)
- `airship-scene-view` therefore moves a modal or a banner by 1/256 of a device pixel. An embedded
  scene stays, because the app's boxes around it round as GPUI does. A line of one pixel could show
  between them and a moved scene.
- The size, the limits and the margins of a modal or a banner are given to GPUI as parts of the window,
  so that none of them is rounded. With the display at 125 %, a margin of 10 px is 12.5 device pixels
  in a browser and would be 12 here. (S, W)
- GPUI says only at which whole pixel a panel begins. `draw/panel_room.rs` works out where it exactly
  is from what is around it, and the rows in it are counted from there. Otherwise a row in a panel of
  243.17 px in the middle of the window lies a pixel beside the one of a browser. (W)
  If the app itself puts an embedded scene of automatic height in the middle of a higher box, the
  scene knows only the whole pixel at which it begins. A row of text can then lie a pixel off. (W)
- A browser starts an inline `svg` on a whole pixel and draws it in its exact size. A path that is
  painted on a canvas starts where the canvas starts, so an icon gets an element that begins where
  the icon does. (W)
- A browser rounds each edge of a fitted image, a half to the right and down, and stretches the
  image to these pixels. `RemoteImage` does the same from the exact place of its box. In GPUI's
  rounded box, a logo of 289.8 by 46.4 px would be 3 px narrower. (W)
- The `bounds` that an element gets are rounded. A measured leaf as large as its parent is asked with
  the exact size, and boxes of less than a pixel tell the exact place. `remote_image/exact.rs` has
  a canvas that knows both, with a test.
- Boxes in a row end elsewhere than in a browser where a length is no whole number of device pixels.
  With the display at 125 %, 20 boxes of 5 px take 120 device pixels here and 125 there. (S)

## Round corners

- A content mask is a rectangle. `overflow_hidden` on a div with round corners cuts its children
  at the square box, so they show in its corners. (T)
- A div computes its style again when it paints. An element that wraps it can change
  `style().corner_radii` or `style().background` in `paint`, when it knows where it lies. (T)
- `window.paint_quad(fill(outline, color).corner_radii(radii))` inside
  `window.with_content_mask(Some(ContentMask { bounds }), ..)` paints the part of a round box that
  is in `bounds`. That is the exact shape of a fill that lies across a round corner. (T)
- `window.paint_image(bounds, image_bounds, corner_radii, ..)` rounds the visible `bounds`, not
  `image_bounds`. (S)
- `window.with_element_opacity` is private. `paint_quad` applies the opacity of the elements around
  it, so a fill painted by hand needs only the element's own opacity. (S)
- `airship_ui::round_clip(div)` does this. Its own round outline cuts the wrapped boxes, buttons
  and `RemoteImage`s inside it, and the outlines around it cut it. Text is not cut. A gradient, a
  border and a shadow follow the corners only while the box lies wholly inside the outline's bounds.
- The fill of an `airship_ui::Button` ends at a border that lets something through, as in the scenes. A
  button with a `hover` or `pressed` look keeps its fill below such a border, because GPUI sets the
  colour of these looks while it paints. (S)
- `airship_ui::paint_picture(..)` paints an image from a canvas and cuts it like a `RemoteImage`.

## Gradients and blend modes

- `linear_gradient(..)` takes two stops, and there is no radial one. (S)
- At an angle that is no multiple of 90 degrees it draws other colours than CSS. (S, W)
- It mixes colours without regard to their alpha. Half way from red to clear black is a dark red,
  where CSS has a clear red. (S, W)
- Whatever GPUI paints covers what is below as far as it is solid. There are no blend modes. (S)
- `airship-scene-view` therefore paints each gradient into an image as large as its layer, and so it
  does with layers that mix.

## Extra windows

```rust
let opening = cx.open_window(
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        kind: WindowKind::PopUp,
        focus: false,
        titlebar: None,
        ..Default::default()
    },
    |window, cx| cx.new(|cx| MyView::new(window, cx)),
);
let window: WindowHandle<MyView> = opening.await?;
window.update(cx, |view, window, cx| window.remove_window())?;
```

- `open_window` returns a `Task`. Await or detach it, because dropping it cancels the opening.
- `window.update(..)` fails after the window closes. (T)
- `cx.on_release_in(window, ..)` does not run for what a closed window kept. An app can draw a kept
  view in its next window, so use `cx.on_window_closed(..)` to stop the view in between. (T)
- `cx.on_window_closed(|cx, id| ..)` runs after the window has left `cx.windows()`. (T)
- The extra window counts as one of the app's windows. On Windows and Linux the default `QuitMode`
  quits when the last window closes, so an SDK window that stays open keeps the app alive. (S)
  Close it when the host's windows are gone.
- `Bounds::centered(None, size(..), cx)` centres on the main display. `cx.primary_display()` gives
  the display's bounds for a corner position.
- `WindowKind::AnchoredPopup(PopupOptions { .. })` attaches to a parent window. Platforms without
  it return `PopupNotSupportedError`. (S)
- `cx.open_url(url)` opens the default browser. Tests read it with `cx.opened_url()`. (S)

## Images

```rust
img(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
img("https://example.com/red.png")     // through the app's http client
```

- Both draw at the image's natural size when nothing else sets a size. (T)
- `cx.set_http_client(Arc<dyn HttpClient>)` takes any type that implements `user_agent`, `proxy`
  and `send(Request<AsyncBody>) -> BoxFuture<'static, gpui::Result<Response<AsyncBody>>>`. The trait
  is in `gpui::http_client`. `OneImage` in `gpui_notes.rs` is a complete example. (T)
- `img` needs an `.id(..)` to animate a gif and to show `.with_loading(..)`. The loading element
  appears after 200 ms. (S)
- `Image::to_image_data(cx.svg_renderer())` decodes to `Arc<RenderImage>`, one frame per gif frame.
  It draws svg at twice its size. `window.paint_image(..)` paints a frame and panics on a frame
  index that does not exist.
- `Image::to_image_data` has no limit, and a small gif can hold gigabytes of frames. `RemoteImage`
  keeps at most 128 MB, and a third more for smaller copies.
- A gif frame can be larger than the gif, and is decoded at its own size. A webp frame can hold a
  picture of another size than it says, on which `image` panics. `RemoteImage` counts the first with
  their own size, and ends an animation before the second. (T)
- Never give GPUI an svg from outside the app. `img` and `Image::to_image_data` read every file that
  an `<image href>` names, network shares included, and have no limit. `RemoteImage` draws an svg with
  its own `usvg` options: no file, no network, the 128 MB limit, and an end to files that would take
  too long. What `usvg` makes of a file can be far larger than the file: copies through `href`,
  `url(#..)` and CSS, a marker on every point, and arcs, which get more curves the larger they are. (T)
- GPUI ignores the rotation that a camera writes into a JPEG. `RemoteImage` applies it. (T)
- GPUI keeps one size of an image on the graphics card, and looks at four of its pixels for each one
  on the screen. An image that is drawn much smaller loses the rest and gets hard steps. (W)
  `RemoteImage` makes copies, each with half the pixels of the one before in both directions, and
  paints the smallest that is large enough. (T)
- `window.paint_image(..)` is an error for an image with a side that is too long for the graphics
  card, 16384 pixels with Direct3D 11. (S)
- GPUI frees an image on the graphics card when its last `Arc` is gone and no frame shows it. (S)
  `cx.drop_image(image, Some(window))` does that at once. `RemoteImage` uses it.
- GPUI packs images side by side into one texture and smooths each pixel with those next to it. An
  image that is drawn larger than it is takes colours of other images at its edges, also with `img`.
  (W) `RemoteImage` repeats the outermost pixels of each copy once around it. (T)
- `window.paint_image(bounds, image_bounds, ..)` cuts an image between two of its own pixels, so the
  rest is up to half a pixel of the image aside. `RemoteImage` paints the whole image under a content
  mask, unless a corner is round. The edges of a mask go outwards to whole device pixels, and the
  last digits of a whole one are enough for the next. (S, W)

## Animation

```rust
div().with_animation(
    "slide",
    Animation::new(Duration::from_millis(250)).with_easing(ease_out_quint()),
    |el, delta| el.opacity(delta),
)
```

- `delta` runs from 0 to 1 on the executor's clock. (T) The animation restarts when its id changes.
  (S)
- `Animation::repeat()` loops.
- `Animation::new(Duration::ZERO)` panics in a debug build. (T)
- `cx.reduce_motion()` reports the setting. When it is on, `with_animation` draws the last frame. (T)
- There is no exit animation. Keep the element until the animation ends, then remove it with a
  timer. `toast.rs` does this.

## Mouse

- `.is_pressed()`-like state from the last draw is too late for a quick click: down, move and up can
  all arrive before the next draw. Register the listeners always, and let them read the state. (T)

## Focus and key bindings

- Create one `FocusHandle` per control with `cx.focus_handle()`, keep it in state, and attach it with
  `.track_focus(&handle)`. Add `.tab_stop(true)` to put it in the tab order.
- GPUI does not bind tab. Bind it in a key context of your own, or use `FocusScope`. (T)
- While nothing has focus, as in a new window, GPUI sees no key context, and only bindings without one
  work. `FocusScope` lets tab in with `cx.intercept_keystrokes(..)`. Do the same for a key of your own
  that has to work then. (T)
- `window.focus_next(cx)` and `window.focus_prev(cx)` walk every tab stop in the window and wrap.
  They know nothing about modals. `focus_trap` handles that. (T)
- A handle can outlive its element, and focusing it then leaves the keyboard dead. Check
  `handle.is_rendered(window)` before you give focus back. (T)
- To focus something in the frame that first shows it, use `window.defer(cx, ..)`. (T)
- `cx.on_focus(&handle, window, ..)` and `cx.on_blur(..)` fire only in the active window.
  Deactivating a window fires blur, and activating it fires focus. (T)
- Key up is lost when focus or the window goes elsewhere while the key is down. End whatever a held key
  does in `cx.on_blur(..)`.
- `.on_click` on a focused element also fires for enter and space, on key up. (T)
- `.focus_visible(..)` styles focus that came from the keyboard.

```rust
actions!(my_surface, [Close]);

cx.bind_keys([KeyBinding::new("escape", Close, Some("MySurface"))]);

div()
    .key_context("MySurface")
    .track_focus(&self.focus)
    .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
```

- Bind only in your own contexts. A binding with `None` as its context changes the host's keys.
- `KeyBinding::new` panics on `secondary-` (cmd on macOS, ctrl elsewhere). `src/keys.rs` shows the
  `KeyBinding::load` form that accepts it. (T)
- Key bindings run before `.on_key_down` listeners. `cx.propagate()` in an action handler passes the
  key on.

## Text

- `div().text_align(..)`, `.line_clamp(n)` and `.text_ellipsis()` work on plain text.
- `StyledText::with_highlights` styles runs, but one element has one font size.
- `InteractiveText` cannot be reached by keyboard, and its hit testing ignores text alignment. (S)
  `RichText` handles mixed sizes, alignment and keyboard links. (T)
- No text of GPUI can be selected. `RichText::track_text` says which character is at a point and
  `RichText::selection` shows a part as selected. The view keeps what is selected. (T)
- On Windows GPUI replaces the font features that DirectWrite uses by itself, and `kern` is not
  among its own. Pairs such as "Ta" are then further apart than in a browser. Name `kern`, as
  `font_features` does. (S, T)
- Left and right in a `TextInput` go to the previous and next character of the text, and the other
  way round after `set_rtl(true)`. That is what Edge does. So inside of words of the other direction
  they move against the arrow on the screen. (T)
- GPUI has DirectWrite lay out every text as one from left to right and wraps it by the order on the
  screen. `TextInput` lays out each row of mixed text by itself, with invisible marks of direction
  around it. DirectWrite follows such marks and makes no glyph for them. (T)
- Use `on_scroll` and `ScrollEvent`. `on_scroll_wheel` is deprecated.
- The size that a measured element returns is rounded up to whole device pixels, and a length in a
  style to the nearest. So ten labels with rows of 16.8 px are 2 px too high together. Percentages,
  flex shares and a height that follows from `aspect_ratio` keep their fractions, and edges are
  rounded only when they are painted. `RichText` therefore takes its height from a box with an
  `aspect_ratio`. A text with rows of different heights is still rounded up. (T)

## Accessibility

GPUI builds an AccessKit tree the first time that assistive technology asks. Checked with Windows
UI Automation. macOS and Linux are unconfirmed.

```rust
div().id("save").role(Role::Button).on_click(..).child(gpui::text!("Save changes"))
```

- A string child is not in the tree. `gpui::text!(..)` is. (T, W)
- A button, checkbox, radio button and link take their name from the text inside. A switch does not.
  Set `.aria_label(..)` on it. (W)
- `Role::Label` reads its text from `.aria_value(..)`, not from `.aria_label(..)`. (W)
- By default a click request presses the middle of the element's bounds. It hits whatever covers
  that point, and misses an element that is scrolled away. Add
  `.on_a11y_action(AccessibleAction::Click, ..)`, as `focus::clickable` does. (W)
- An element with `.aria_expanded(..)` gets `Expand` and `Collapse` requests instead of `Click`. (W)
- States without an `aria_` method go through the AccessKit node of an element that has an id and a
  role: `.a11y_synthetic_children(|it| it.parent_node().set_disabled())`. An element keeps one such
  closure, so a second call replaces the first. (T)

  | Call | Effect on Windows and macOS (S) |
  | --- | --- |
  | `set_disabled()`, `set_required()`, `set_modal()` | reported |
  | `set_live(Live::Polite)` | reads the element when it appears or its name changes. Children inherit it, and on Windows each child with a name raises an event of its own, in no order (W). Name the element and keep named elements out of it. |
  | `set_hidden()` | leaves out the element and everything in it, so it cannot hide the app around a dialog |
  | `set_invalid(..)`, `set_error_message(..)` | none. Show a `Role::Alert` with `set_live(Live::Assertive)`. |

- `Role::Status` and `Role::Alert` alone announce nothing. Add `set_live`. (S)
- A live region without a name raises no event by itself on Windows. Only what has a name in it
  does. (S)
- The Invoke pattern of Windows UI Automation brings a window that is not in front to the front
  and gives it the keyboard (W). A script that only listens must press keys inside the app, as
  `crates/airship-scene-view/examples/show` does with `Window::dispatch_keystroke`.
- A focused element is clicked when enter or space is released after it was pressed, so a script
  sends a `KeyUpEvent` after `Window::dispatch_keystroke`. (W)
- `debug_a11y_tree_json` leaves these states out. `src/probe.rs` reads them in a test. (T)
- A disabled control also needs its click handler and tab stop removed. Keep `.track_focus(..)` on a
  control that has focus when it is turned off, or the keyboard loses its place. (T)
- Every `.on_click(..)` tells assistive technology that the element can be clicked. Use mouse events
  where only a part of the element reacts, such as the links in a text. (T)
- UI Automation offers to set the value of every text input and combo box that has a value. Add
  `.on_a11y_action(AccessibleAction::SetValue, ..)`, whose data is
  `gpui::accesskit::ActionData::Value`. (W)

## System notifications

```rust
cx.set_app_identity("com.example.app", "Example");
cx.show_system_notification(SystemNotification {
    tag: "message-1".into(),
    title: "Title".into(),
    body: "Body".into(),
    actions: vec![SystemNotificationAction { id: "open".into(), label: "Open".into() }],
});
cx.on_system_notification_response(|response, cx| {
    // response.tag, and response.action_id: None for a click on the body
});
cx.dismiss_system_notification("message-1").detach();
```

- A notification with the same tag replaces the earlier one. (T)
- Without an identity nothing appears, and no error comes back. (T)
- There is no image, sound, badge or permission API.
- Windows shows a silent toast. An unpackaged app gets a registry entry under
  `HKCU\Software\Classes\AppUserModelId`. Responses arrive only while the process that showed the
  toast runs. (S) Delivery on a real desktop is unconfirmed.
- macOS delivers only from an app bundle, according to GPUI's own example. Behaviour there and on
  Linux is unconfirmed.

## Activation, size, visibility and appearance

```rust
cx.observe_window_bounds(window, |this, window, cx| ..).detach();
cx.observe_window_activation(window, |this, window, cx| ..).detach();
cx.observe_window_visibility(window, |this, visibility, window, cx| ..).detach();
cx.observe_window_appearance(window, |this, window, cx| ..).detach();
```

- The app is in the foreground when `cx.active_window()` is `Some`. `window.is_window_active()`
  answers for one window. (T)
- The bounds observer also runs when activation changes. Compare `window.viewport_size()` with the
  last value. (T)
- There is no app-wide activation event. Observe each window. When focus moves between two windows
  of the app, `active_window()` may be `None` for a moment, so wait briefly before you treat that as
  background. The gap itself is unconfirmed.
- `WindowVisibility::Hidden` means that no part of the window is shown. Not every platform reports
  it. (S)
- `window.appearance()` is `Light`, `VibrantLight`, `Dark` or `VibrantDark`.
  `Scheme::from(window.appearance())` reduces it to two. The observer reacting to a live theme
  change is unconfirmed, because tests cannot simulate one.
- The callback of `cx.on_app_quit(..)` returns a future. GPUI polls it for up to 200 ms before it
  exits. (S)

## Headless tests

Enable `test-support` only in dev-dependencies:

```toml
[dev-dependencies]
gpui = { workspace = true, features = ["test-support"] }
```

```rust
#[gpui::test]
fn the_button_reports_a_click(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        MyView::new(window, cx)
    });
    let button = cx.debug_bounds("save").expect("the button is drawn");
    cx.simulate_click(button.center(), Modifiers::none());
    view.read_with(cx, |view, _| assert!(view.saved));
}
```

- Give an element a name with `.debug_selector(|| "save".into())`. `debug_bounds` returns its bounds,
  or `None` when it is not drawn.
- A release build ignores `.debug_selector(..)`, also with `test-support`, so tests that find elements
  by name are left out of it with `#![cfg(debug_assertions)]`. To run them optimised, set
  `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true` for `cargo test --release`.
- Call `window.activate_window()` in the setup, or focus listeners stay silent.
- Type with `cx.simulate_input("abc")`. Press keys with `cx.simulate_keystrokes("shift-left tab")`.
- `simulate_keystrokes` sends key down only. To press a focused button, also send the key up event.
  The `press` helper in `tests/widgets/main.rs` does both.
- Drag with `simulate_mouse_down`, `simulate_mouse_move` and `simulate_mouse_up`. Send anything else
  with `simulate_event(..)`.
- Move time with `cx.executor().advance_clock(d)`, then call `cx.run_until_parked()`. Call it before
  as well, so that the timer already exists.
- `simulate_resize`, `deactivate_window`, `simulate_visibility_change` and `simulate_close` change
  the window.
- `delivered_system_notifications()` and `simulate_system_notification_response(..)` cover
  notifications. `events(&entity)` collects emitted events.
- Call `simulate_accessibility_activation()`, then read `window.debug_a11y_tree_json()`. Tests cannot
  send accessibility requests.
- IME: call `EntityInputHandler` methods such as `replace_and_mark_text_in_range` on the entity.
- Every character is 0.6 em wide in tests, so check order and bounds, not real glyph widths.
- `#[gpui::test] async fn` works, and may await `cx.open_window(..)`.
