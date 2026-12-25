# Drawing scenes with GPUI

Which GPUI elements stand for which parts of a layout, and where the picture differs from the web SDK.
Crate: `airship-scene-view`. The format and the behaviour are in [layout.md](layout.md), and
`SceneState` of `airship-layout` decides all of it. The view turns input into `SceneEvent`s and carries
out `SceneEffect`s.

## Where things are

| Path in `src` | Holds |
| --- | --- |
| `scene_view/` | the entity, the clock, effects, gestures of a pager |
| `presentation/` | the box, place, entrance and way out of modal, banner and embedded |
| `draw/` | one function per view type, starting at `draw` in `draw/mod.rs` |
| `style.rs` | `Slot`, the size a parent gives to a view, and corners, margins, shadows |
| `check.rs`, `services.rs`, `event.rs` | what the host asks, provides and hears |

## Presentations

| Presentation | Drawn as |
| --- | --- |
| modal | `deferred` over the window at priority 1000, a `FocusScope` with a focus trap. Escape closes it, and so does a press on the shade if the layout allows. With `web.ignore_shade` it has no shade and no trap: a click beside it is for the app, it takes no focus when it opens, tab goes through it as a part of the page, and Escape closes it only while it has the focus. |
| banner | `deferred` at the priority below, without a trap. A drag of 35% of its height or 80 px toward its edge closes it. Its time goes on under the pointer, during a drag and while it has keyboard focus, as on the web. |
| embedded | in place, in the middle of the host's element and by the rules in [layout.md](layout.md), except that a width in points ends at the margins too. It comes and goes at once, whatever `transition` says. Escape is left to the host. |

A modal and a banner are laid out in the window, wherever the host renders the entity. One with an `auto`
height and a vertical `scroll_layout` in it grows to the window or to its `max_height`. Then the scroll
layout gives way, so that what stands above and below it stays in view. One with an `auto` height that has
nothing to scroll is as high as its content or its `max_height`, even in a lower window: its `position`
says which end is cut off, and in the center both are. The Web SDK does the same. It also lets one that
scrolls grow past the window to a `max_height` in points, which hides what stands below. Here it does not.

They come and go like in the Web SDK, on the CSS curves `ease-in` and `ease-out`:

| Transition | Modal | Banner |
| --- | --- | --- |
| none stated | fades, 200 ms in and 300 ms out | slides over its own edge by its own height, 300 ms, and fades on its way out |
| `fade` | the same | fades in its place, 300 ms |
| `slide` | moves by the whole window to or from `edge` | the same as with none, whatever `edge` says |
| `explode` | moves by the whole window to or from `corner` | the same as with none |

A `duration_milliseconds` wins over these times, up to 3 s, so that no layout keeps the app covered. A
transition may state only `in` or only `out`. The shade of a modal fades meanwhile and carries the panel,
so that a panel that moves fades with it, and one that fades itself does so twice. The Web SDK does not
show a modal at all whose `slide` has no `edge` or whose `explode` has no `corner`. Here the first comes
from the bottom, and the second fades.

The clock sleeps until `SceneState::next_deadline`, so a scene that waits for the user draws nothing.
While a story indicator moves, it ticks every 100 ms. It stops while the window is hidden or
minimized, and while the host says `set_on_page(false)`. It goes on while the window is inactive or
covered by another one. The web SDK also counts the time in which its tab is hidden.

The clock also counts the way out. The resolution and the pager summaries come at its end, right before
`SceneViewEvent::Dismissed`. A host whose window closes, or that quits, calls `SceneView::end`, which
returns these events at once.

`SceneServices::loaded_image` gives the scene an image that the host has loaded before, which is then
there in the first frame. airship-gpui loads all pictures of a message before it shows it, see
[automation.md](automation.md#life-of-a-schedule).

A scene does not wait forever for the host. A page goes on without an image or a video after 30 s. A
check of an address and an async view are given up after 60 s.

Apart from such an `auto` height, a modal or banner is never larger than the window without its margin,
whatever `min_width` and `min_height` say. A percentage of the window is what the box takes of it with
its margin, as for an item of a container: `width: 50%` with margins of 10 and 30 in a window 1000 wide
is 460 wide. The same goes for `min_width`, `max_width`, `min_height` and `max_height`. The Android and
iOS SDKs count the same way.

## View types

| `type` | Drawn as |
| --- | --- |
| `container` | a grid of one cell, so that every item lies in it and an `auto` height is that of the tallest |
| `linear_layout` | a flex row or column. Rows turn round in RTL. Like a container, it cuts off what does not fit, as on the web. |
| `scroll_layout` | airship-ui `ScrollArea`, always a focus stop, as on the web. Keys scroll it as a browser on Windows does: arrows 40 px, a page 7/8 of the area, Space only while the area or a link has the focus. A notch of the wheel scrolls 100 px. The arrows, the track and the thumb of its bar work as there. A control that gets the focus from the keyboard comes into view. |
| `grid_layout` | rows of fixed columns, measured once and sent back as `GridResized` |
| `label` | airship-ui `RichText`, between its icons if it has any. Such an icon is as large as the font size, whatever scale it states, as on the web. Links are focus stops. A label or button of a stated height shows the rows that fit and ends in an ellipsis if there are more. |
| `media` | airship-ui `RemoteImage`. Videos: see below. |
| `stack_image_view` | images, icons and shapes over each other. A shape takes the square in the middle of its box, or what its `aspect_ratio` leaves of that square, and is cut to the box, as on the web. The shapes of a control do the same. |
| `icon_view` | paths drawn in `draw/icon.rs`, our own drawings, as large and as heavy as the icons of the Web SDK |
| `label_button`, `image_button`, `stack_image_button`, `button_layout` | airship-ui `Button`. It looks the same under the pointer and while it is held, whatever its `tap_effect` says, as on the web. One that cannot be pressed shows at 38% of its strength, a label or an image in it on white. A `label` without a `type` of its own is not drawn, and the button stays empty, as on the web. |
| `text_input` | airship-ui `TextInput`, with a `Select` for the country of an SMS number. Fields and dropdowns write with the font and the size of the app around the scene, as on the web, and take only colour, weight, style, alignment and `kerning` from the layout. An SMS field with `locales` also takes the font and the size of the layout, and shows the flag of the chosen country without its prefix. A field for one line that has no width of its own is as wide as an `<input>`: 20 letters of its font. A field for many lines starts with one row and grows. A field that has no height of its own is one row high. |
| `dropdown_input` | airship-ui `Select`. Without a width of its own it is as wide as its longest option. The arrow and the room around it grow with the `font_size` of the layout. |
| `checkbox`, `radio_input`, `toggle`, `score`, and their `_layout` types | shapes in a `Button` with the role and state of the control. A `toggle` with the style `switch` has a figure of 32 px in every size of the view, and the figure of the others fills a square. The Web SDK draws the figure the same in light and dark. A `_layout` type has no background and no border of its own, and the numbers of a score ignore `kerning`, as on the web. |
| `pager` | the page, and during a drag or a turn its neighbour. Turning takes 300 ms, a swipe needs 60 px or 20% of a narrow pager. |
| `pager_indicator`, `story_indicator` | shapes and bars. A screen reader does not find them, whatever `content_description` says, as on the web. It finds the number of the page on the pager. A dot is at most 32 px high. The bars of a story are equal and lie in a row, whatever its `direction` and `sizing` say, as on the web. |
| controllers, `async_view_controller` | their child, or their placeholder |
| `custom_view`, `web_view`, videos | a view of the host, from `SceneServices::host_view` |

A negative margin pulls a view over the edge of its parent or over the view before it. A side whose
size is a percentage ignores it, as on the web.

The `border` of `media`, an `image_button` or a `stack_image_button` only rounds the corners and draws no
line, and a `stack_image_button` shows no `background_color`, as on the web.

Disabled and required controls say so to assistive technology. A list tells how many items show, and an
item which one of them it is.
A wrong input is read out once the user changed it, or once an `on_demand` form was checked.

What a screen reader is told by itself, as Windows UI Automation raises it for a window that is not in front:

| When | Told |
| --- | --- |
| A modal opens | the opening of a dialog that has the first text of the scene as its name |
| A pager turns | one polite status with the words of the page in reading order. "2 / 3" comes before them where a `pager_indicator` or `story_indicator` of the same `pager_controller` has `automated_accessibility_actions` with `announce`. The page that a scene opens with is not told. |
| A label with `is_accessibility_alert` appears, or its text changes | its `content_description`, or else its text, at once |
| A wrong input | "Invalid input", at once |

In the web SDK a pager is a polite live region too. It ignores `is_accessibility_alert` and `announce`, which
the Android SDK follows as is done here.

The example `show` and the script `listen.ps1` beside it tell these for any layout file.

## Selecting text

As in a browser, people select the text of labels with the mouse, across labels too, and copy it with
Ctrl+C (cmd on macOS). A double click takes a word and a triple click a paragraph. Ctrl+A takes the scene.

- Copied labels are a line each. Fields, image buttons and layouts that work as a button or a toggle put
  an empty line in between. The text of a label button is left out.
- A drag selects nothing if it starts on a button or a link. A link that is dragged 3 px does not open.
- A pager with several pages turns when it is dragged, so its text is selected with clicks.
- A banner whose text is dragged stays where it is.
- `HostStyle::selectable_text` switches this off. It stands for `user-select: none` on a page.

Left and right arrows turn a pager to the side they point to, so left goes forward in RTL.

## Focus rings

Measured with the web SDK 2.25.2 in Chromium. `FocusRing` of airship-ui paints them.

| What has the focus | Its mark |
| --- | --- |
| button, link, checkbox, radio button, toggle, score, a banner that is one button | the ring of the browser |
| `scroll_layout` | a line of 2 px in `rgb(0, 120, 215)` inside its edge, above the content |
| `pager` | the ring of the browser, below the page |
| `text_input`, `dropdown_input` | no ring. The border has 0.7 of its opacity |
| a modal in which nothing takes the keyboard | the ring of the browser around the whole dialog |

- The ring of the browser is a white line of 2 px from the edge outward, and over it a line of 2 px in
  `rgb(16, 16, 16)`, half of it inside the edge. The outer radius of both is `max(corner, 3) + 1`. If the
  control has a border, both lie 1 px further in.
- The ring of a link lies 1 px further out, around the letters. Rows of a link that are close to each
  other have one line around all of them.
- A ring shows once a key brought the focus. It stays while the mouse moves, until the focus goes.
- A scene also opens with a ring if nobody has pressed a mouse button in the window yet. GPUI does not
  tell, so `AirshipLayer` notes the first press. A browser even shows the ring if the last press was on an
  empty place and either nothing had the focus or a key had brought it. Here such a press counts like any
  other.
- A box that cuts its content cuts the ring too.
- A disabled button stays a tab stop that does nothing, and can have the first focus. Its ring is as
  pale as the button.
- `HostStyle::button_focus_ring` replaces the ring of what is a `<button>` in the web SDK: image buttons,
  stack image buttons, button layouts and toggle layouts. It is what a page says with `button:focus-visible`.

## Light and dark

The web SDK reads the colour scheme of the browser when it opens a scene. The scene keeps its colours
when the scheme changes, and the next scene has the new ones. Scenes here do the same.

## What GPUI cannot show

GPUI has neither web views nor videos. `SceneServices::provides` says which of them the host has. It is
asked with the address of the page, so a host can refuse one page and show another. On Windows the
crate `airship-webview` supplies both, in child windows over the window of the app. Without a host view:

- `can_display` refuses an HTML in-app message, because only a web view can offer the bridge that closes
  it. The same goes for a custom view.
- A `web_view` in a scene becomes a button that opens the page in the browser.
- A video becomes a button that opens it.

A background video is left out with and without a host view, because a child window would cover the
content in front of it.

A child window also covers what the scene draws later at the same place, for example the button that
closes it. So a host view gets a `HostPlace`. It names the shape that the last frame gave the view, and
the patches that later items painted over it, where that frame painted them. The host cuts those patches
out of its window. Such a hole shows the background of the scene around the item, and not the page or
the video. A plain colour with an alpha below 1 is no hole. `HostPlace::shades` names it with its place,
and the host shows it in its own window: `airship-webview` runs a script that lays it over the page.
Gradients and images that let the page through are not named.

## Known differences

| Topic | Here |
| --- | --- |
| Rounded clipping | GPUI clips to rectangles, so boxes, buttons and images take over the round corners around them where they reach them, also while they scroll or a page slides. A plain colour is cut exactly. A border and a shadow are not cut while their box lies across the edge of the round container. A box that ends beside a corner gets a round corner of its own that fits inside. Text and the app's own views are not cut. |
| Percent of an `auto` height | counts as `auto`, except in a `container`, where it means a part of the other items |
| Pager with an `auto` height | as high as the current page |
| Generic font names | on Windows the fonts that Edge takes (`sans-serif` is Arial, `monospace` Consolas). Those of macOS and Linux come from documents and are not measured |
| Layers of `backgrounds` | They mix with their `blend_mode` as CSS defines the modes, and those that mix become one picture. An animated image among them shows its first frame. A layer with `parallax` is longer than its view by all that it moves, and in a pager it follows the pages under the finger. |
| Shadows | The blur is as wide as CSS draws it. The corners of a shadow do not grow with its `radius`, and a view that is not opaque shows its shadow through itself, where CSS and Android draw only what lies outside the view. |
| Buttons that cannot be pressed | Over a plain colour the whole button fades as one picture, as on the web. Over an image, a gradient or another view each part of it fades for itself, so its words are fainter than on the web. |
| Orientation lock | ignored, as on the web |
| Assistive technology | The SDK cannot hide the app behind a modal, only mark the modal. A wrong answer is announced as `ua_invalid_input` ("Invalid input"), as neither Windows nor macOS learns of an invalid field from GPUI 0.3. |
| Radio buttons and scores | each is a tab stop of its own. Arrow keys do not move between them. |
| Limits | a font has at most 500 px, an icon a scale of at most 100, and a score at most 500 numbers. The Web SDK draws all numbers of a score. |
| Views of an unknown type | The place stays empty, as on the web. `can_display` refuses a scene of nothing else, for which the web opens an empty dialog. |
| Unnamed image buttons | have no name for assistive technology if the layout gives none |
