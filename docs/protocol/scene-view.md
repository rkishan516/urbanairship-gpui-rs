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
| modal | `deferred` over the window at priority 1000, a `FocusScope` with a focus trap. Escape and a press on the shade close it if the layout allows. |
| banner | `deferred` at the priority below, without a trap. A drag of 35% of its height or 80 px toward its edge closes it. Its time stands still under the pointer, during a drag and while it has keyboard focus. |
| embedded | in place. It takes the size of the host's element, or hugs its content if the height is `auto`. Escape is left to the host. |

A modal and a banner are laid out in the window, wherever the host renders the entity. They come and go
over 300 ms unless the layout names a transition, which may take 3 s at most. The shade of a modal
fades in and out whatever the transition is, also while the modal slides, as in the Android and iOS
SDKs.

The clock sleeps until `SceneState::next_deadline`, so a scene that waits for the user draws nothing.
While a story indicator moves, it ticks every 100 ms. It stops while the window is hidden, while the
host says `set_on_page(false)`, and while a banner is held. It goes on while the window is visible and
inactive.

A scene does not wait forever for the host. A page goes on without an image or a video after 30 s. A
check of an address and an async view are given up after 60 s.

A modal or banner is never larger than the window without its margin, whatever `min_width` and
`min_height` say. A percentage of the window is what the box takes of it with its margin, as for an item
of a container: `width: 50%` with margins of 10 and 30 in a window 1000 wide is 460 wide. The same goes
for `min_width`, `max_width`, `min_height` and `max_height`. The Android and iOS SDKs count the same way.

## View types

| `type` | Drawn as |
| --- | --- |
| `container` | a grid of one cell, so that every item lies in it and an `auto` height is that of the tallest |
| `linear_layout` | a flex row or column. Rows turn round in RTL. Like a container, it cuts off what does not fit, as on the web. |
| `scroll_layout` | an `overflow_scroll` element with a focus stop and arrow keys once it overflows |
| `grid_layout` | rows of fixed columns, measured once and sent back as `GridResized` |
| `label` | airship-ui `RichText`, or a wrapping row of words if there are icons in it. Links are focus stops. A label or button of a stated height shows the rows that fit and ends in an ellipsis if there are more. |
| `media` | airship-ui `RemoteImage`. Videos: see below. |
| `stack_image_view` | images, icons and shapes over each other |
| `icon_view` | paths drawn in `draw/icon.rs`, in the manner of the named icons |
| `label_button`, `image_button`, `stack_image_button`, `button_layout` | airship-ui `Button`. A pressed button fades unless its tap effect is `none`. |
| `text_input` | airship-ui `TextInput`, with a `Select` for the country of an SMS number |
| `dropdown_input` | airship-ui `Select` |
| `checkbox`, `radio_input`, `toggle`, `score`, and their `_layout` types | shapes in a `Button` with the role and state of the control |
| `pager` | the page, and during a drag or a turn its neighbour. Turning takes 300 ms, a swipe needs 60 px or 20% of a narrow pager. |
| `pager_indicator`, `story_indicator` | shapes and bars that read out their numbers. A dot is at most 32 px high. The bars of a story are equal and lie in a row, whatever its `direction` and `sizing` say, as on the web. |
| controllers, `async_view_controller` | their child, or their placeholder |
| `custom_view`, `web_view`, videos | a view of the host, from `SceneServices::host_view` |

Disabled and required controls say so to assistive technology.
A wrong input is read out once the user changed it, or once an `on_demand` form was checked.

What a screen reader is told by itself, as Windows UI Automation raises it for a window that is not in front:

| When | Told |
| --- | --- |
| A modal opens | the opening of a dialog that has the first text of the scene as its name |
| A pager turns | one polite status with the words of the page in reading order. "2 / 3" comes before them where a `pager_indicator` or `story_indicator` of the same `pager_controller` has `automated_accessibility_actions` with `announce`. The page that a scene opens with is not told. |
| A label with `is_accessibility_alert` appears, or its text changes | its `content_description`, or else its text, at once |
| A wrong input | "Invalid input", at once |

The example `show` and the script `listen.ps1` beside it tell these for any layout file.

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

GPUI has neither web views nor videos. `SceneServices::provides` says which of them the host has.
Without one:

- `can_display` refuses an HTML in-app message, because only a web view can offer the bridge that closes
  it. The same goes for a custom view and for a view type that `airship-layout` does not know.
- A `web_view` in a scene becomes a button that opens the page in the browser.
- A video becomes a button that opens it. A background video is left out.

## Known differences

| Topic | Here |
| --- | --- |
| Rounded clipping | GPUI clips to rectangles, so boxes, buttons and images take over the round corners around them where they reach them, also while they scroll or a page slides. A plain colour is cut exactly. A gradient, a border and a shadow are not cut while their box lies across the edge of the round container. A box that ends beside a corner gets a round corner of its own that fits inside. Text and the app's own views are not cut. |
| Percent of an `auto` height | counts as `auto`, except in a `container`, where it means a part of the other items |
| Pager with an `auto` height | as high as the current page |
| Text | no kerning control. Raised and lowered text is only smaller. A highlight has square corners. |
| Generic font names | `serif` and `monospace` become a common font of the system, `sans-serif` the font of the window |
| Images | An image in its natural size is cut at a box of known height, and else shrinks to the width of its parent. |
| Layers of `backgrounds` | Plain colours mix with their `blend_mode` as CSS defines the modes. A blend mode is not applied where a gradient or an image is among the layers that mix, and the layer covers what is below. A layer with `parallax` is longer than its view by all that it moves, and in a pager it follows the pages under the finger. |
| Gradients | several stops are layers of two colours each. A radial one is a drawn image. |
| Shadows | The blur is as wide as CSS draws it. The corners of a shadow do not grow with its `radius`, and a view that is not opaque shows its shadow through itself, where CSS and Android draw only what lies outside the view. |
| Explode transition | fades and comes a little out of its corner, without scaling. The Android and iOS SDKs bring the scene in from that corner across the whole window and do not fade it. |
| Orientation lock | ignored, as on the web |
| Assistive technology | The SDK cannot hide the app behind a modal, only mark the modal. A wrong answer is announced as `ua_invalid_input` ("Invalid input"), as neither Windows nor macOS learns of an invalid field from GPUI 0.3. |
| Radio buttons and scores | each is a tab stop of its own. Arrow keys do not move between them. |
| Limits | a font has at most 500 px, an icon a scale of at most 100, and a line at most 100 scores |
| Unnamed image buttons | have no name for assistive technology if the layout gives none |
