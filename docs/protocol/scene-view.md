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
| modal | `deferred` over the window at priority 1000, a `FocusScope` with a focus trap. Escape closes it, and so does a press on the shade if the layout allows. With `web.ignore_shade` it has no shade and no trap: a click beside it is for the app, tab goes through it as a part of the page, and Escape closes it only while it has the focus. |
| banner | `deferred` at the priority below, without a trap. A drag of 35% of its height or 80 px toward its edge closes it. Its time goes on under the pointer, during a drag and while it has keyboard focus, as on the web. |
| embedded | in place, in the middle of the host's element and by the rules in [layout.md](layout.md), except that a width in points ends at the margins too. It comes and goes at once, whatever `transition` says. Escape is left to the host. |

A modal and a banner are laid out in the window, wherever the host renders the entity. One with an `auto`
height and a vertical `scroll_layout` in it grows to the window or to its `max_height`. Then the scroll
layout gives way, so that what stands above and below it stays in view. One with an `auto` height that has
nothing to scroll is as high as its content or its `max_height`, even in a lower window: its `position`
says which end is cut off, and in the center both are. The Web SDK does the same. It also lets one that
scrolls grow past the window to a `max_height` in points, which hides what stands below. Here it does not.

A banner with an `auto` height and a `max_height` scrolls when its layout is higher than that. Its bar is
beside the layout, so one with an `auto` width gets wider by the bar. A modal and any panel with a stated
height only cut off the rest. The wheel does not move them, but what gets the focus from the keyboard or on
opening is brought into view, also if it is a scroll layout. A `scroll_layout` that has no room left between
the boxes above and below it is as high as its content, up to the window. In a panel with a stated height
it takes its room from the window too, so the panel can cut it off. These differ from the Web SDK:

- A margin below 0 counts as 0, and a minimum that is larger than the free room is cut to that room.
- A lone carriage return in a Markdown label breaks the line.
- The wheel moves a banner also over a text and over a scroll layout that shows all of its content. One turn
  moves only one of two areas that are in each other.
- A `scroll_layout` that a panel of a stated height cuts off stays below the views after it. In the Web SDK it
  covers those that are no layout, such as a button.
- An embedded scene whose height is a part of its element stays in that element, and its `scroll_layout`
  scrolls. In the Web SDK the scene grows to its content, and the element cuts it off.
- The scrollbar is cut off at round corners.

They come and go like in the Web SDK, on the CSS curves `ease-in` and `ease-out`:

| Transition | Modal | Banner |
| --- | --- | --- |
| none stated | fades, 200 ms in and 300 ms out | slides over its own edge by its own height, 300 ms, and fades on its way out |
| `fade` | the same | fades in its place, 300 ms |
| `slide` | moves by the whole window to or from `edge` | the same as with none, whatever `edge` says |
| `explode` | moves by the whole window to or from `corner` | the same as with none |

A `duration_milliseconds` wins over these times, as on web. Only an exit ends after 60 s at the latest,
so that no layout keeps a picture over the app. `SceneState::exit_duration` says how long. From the start
of the exit the app under the scene has clicks and the wheel, and the scene has none, as on web. The
focus goes back at the same moment. On web that is so for a modal with a shade. After a modal without
one, and after a banner, the focus stays on the pressed button until the exit is over. The next message
shows when the exit is over, on both. A transition may state only `in` or only `out`. The shade of a
modal fades meanwhile and carries the panel, so that a panel that moves fades with it, and one that fades
itself does so twice. The Web SDK does not show a modal at all whose `slide` has no `edge` or whose
`explode` has no `corner`. Here the first comes from the bottom, and the second fades.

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

The places of containers, linear layouts, grids and scroll layouts do not come from GPUI's layout. It gives a
box of automatic width more room than there is, among other things. `draw/web_tree.rs` makes the boxes that
the Web SDK makes of a scene, `draw/css.rs` sizes them by the rules of CSS, and `draw/placed.rs` puts each
view at its place. GPUI measures texts and controls for that. Edges are moved to whole pixels one by one, so a
box can be a pixel larger or smaller than in a browser.

| `type` | Drawn as |
| --- | --- |
| `container` | a box of one cell, so that every item lies in it and an `auto` height is that of the tallest. A column of `auto` height is as high as a container of known height if percentages of 100 and more share it with another item, so a button below content that scrolls stays in sight |
| `linear_layout` | a row or column. Rows turn round in RTL. Like a container, it cuts off what does not fit, as on the web. In a column that is too low, texts give way to nothing first. A view keeps the room down to the last button, field or view of fixed height in it, and a label button keeps its padding. Once those need more than the room, or stated heights alone take all of it, counted in whole pixels, the texts show in full, each at most as high as the column. Margins come on top of that. In a column of its own in such a column, whose width is stated, a label button gets the room of its padding but shows in full, and the next one lies over it. An item too high for its row goes past the edges that its `position` does not name, without one past both. In a row of stated height, an item of automatic height is at most as high as the row and starts at its top, unless it is a `linear_layout` whose width is a percentage. An item without a `position` also starts at the top in a row of automatic width and height that such a column makes lower. In a column without `spacing` in another row or column, where the column and its items have automatic sizes, the margins between two items meet, and only the larger one counts. In a column whose width comes from its items, a percentage is a part of the widest other item where the column has less room than that asks for, and at most as wide as the column. |
| `scroll_layout` | airship-ui `ScrollArea`, always a focus stop, as on the web. Its content is 15 px narrower where it is too high and as wide as the area, which is the room of the bar. Height of content and area are compared in whole pixels. Keys scroll it as a browser on Windows does: arrows 40 px, a page 7/8 of the area, Space only while the area or a link has the focus. A notch of the wheel scrolls 100 px. The arrows, the track and the thumb of its bar work as there. A control that gets the focus from the keyboard comes into view. |
| `grid_layout` | rows of fixed columns, measured once and sent back as `GridResized`. A grid in views of automatic width takes the width of the nearest view around it whose width is known, or of the window. An item with a width in points is at most as wide as its column, if that has any room. Each cell, also of the header and the footer, is cut at the width of its column and the height of its row, as on the web: a shadow or a switch that goes further does not show there and takes no press |
| `label` | airship-ui `RichText`, between its icons if it has any. Such an icon is as large as the font size, whatever scale it states, as on the web. Links are focus stops. In a vertical `linear_layout` that sits in another `linear_layout`, has automatic width and height and no spacing, and holds only items of automatic width, a stated height of a label or label button counts for nothing. A label or button of a stated height shows the rows that fit and ends in an ellipsis if there are more. Where only one row fits, its text does not break, and the ellipsis stands at the far end of the room. Otherwise the ellipsis stands beside the last row that shows and does not move its words. Letters that are wider than the box of the rows are cut there. A row shows here if less than half a point of its height is missing, and on the web not. Rows lower than their letters, with a `line_height_multiplier` below 1, cut them at the box of the rows. A label of `auto` height that a low column makes lower than its words shows the top of them. |
| `media` | airship-ui `RemoteImage`. Videos: see below. |
| `stack_image_view` | images, icons and shapes over each other. A shape takes the square in the middle of its box, or what its `aspect_ratio` leaves of that square, and is cut to the box, as on the web. The shapes of a control do the same. |
| `icon_view` | paths drawn in `draw/icon.rs`, our own drawings, as large and as heavy as the icons of the Web SDK. An icon or an `image_button` with an icon whose width is automatic is up to 300 px wide, as a browser makes a drawing without a size, and as high as its width times its `scale`, at most 1. With a stated height it is that times its `scale` wide. |
| `label_button`, `image_button`, `stack_image_button`, `button_layout` | airship-ui `Button`. A label button that is a part of a container or of a grid cell wide or high keeps the padding of 12 at those sides, as on the web, and in a row or a column it does not. If its height is such a part, its text has all its rows and stands out above and below. The focus ring goes around the button, and in Edge also around the text that stands out. A fill that lets something through lies there twice inside the border and once below it, as on the web. It looks the same under the pointer and while it is held, whatever its `tap_effect` says, as on the web. One that cannot be pressed shows at 38% of its strength, a label or an image in it on white. |
| `text_input` | airship-ui `TextInput`, with a `Select` for the country of an SMS number. Fields and dropdowns write with the font and the size of the app around the scene, as on the web, and take only colour, weight, style, alignment and `kerning` from the layout. An SMS field with `locales` also takes the font and the size of the layout, and shows the flag of the chosen country without its prefix. A field for one line that has no width of its own is as wide as an `<input>`: 20 letters of its font. A field for many lines without any size starts with room for a caret and grows with its text, up to the width of its parent. With only a height it is 20 letters wide, with room for a scroll bar. Selected text is white on the blue of a browser, in light and dark. When the text is higher than the field, the field has a scroll bar as wide as those of scroll layouts, and the text wraps beside it. The wheel over it moves a scroll layout around it first, and the text once that layout is at its end. A field that has no height of its own is one row high. |
| `dropdown_input` | airship-ui `Select`. Without a width of its own it is as wide as its longest option, unless its parent is narrower. A name that does not fit in the control is cut off without dots. The list lies on the background of the view, is as wide as its longest option, and gives each option one row. A screen reader hears the placeholder as the value until an option is chosen. As in a browser it is not the name: that comes from `content_description` or from a label. The arrow and the room around it grow with the `font_size` of the layout. Its keys are those of Chromium on Windows: an arrow or a letter chooses while the list is closed, and highlights while it is open. Escape, tab and a press elsewhere choose what is highlighted by keys. The list opens below the control, or above it if there is more room, never over it. |
| `checkbox`, `radio_input`, `toggle`, `score`, and their `_layout` types | shapes in a `Button` with the role and state of the control. A `toggle` with the style `switch` has a figure of 32 px in every size of the view, and the figure of the others fills a square. The Web SDK draws the figure the same in light and dark. A `_layout` type has no background and no border of its own, and the numbers of a score ignore `kerning`, as on the web. A checkbox or radio layout directly in its controller stands in a line of text, as on the web, so the controller can be a few pixels higher than the layout. |
| `pager` | the page, and the pages beside it while they move, see [How pages turn](#how-pages-turn) |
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
| A pager turns | one polite status with the words of the page in reading order. It comes one frame after the focus is on the page, because a screen reader stops reading when the focus moves. "2 / 3" comes before the words where a `pager_indicator` or `story_indicator` of the same `pager_controller` has `automated_accessibility_actions` with `announce`, and where the focus was in the pager before. A focus that comes from outside has it read anyway, as the name of the pager. The page that a scene opens with is not told. |
| A label with `is_accessibility_alert` appears, or its text changes | its `content_description`, or else its text, at once |
| A wrong input | "Invalid input", at once |

In the web SDK a pager is a polite live region too. It ignores `is_accessibility_alert` and `announce`, which
the Android SDK follows as is done here.

The example `show` and the script `listen.ps1` beside it tell these for any layout file.

## How pages turn

Buttons of the scene, the clock, gestures and a drag with the mouse turn pages. Keys, the wheel and a click on
a dot do not. The rules and numbers are those of the Web SDK 2.25.2, measured with `tools/web-reference`:

- A press becomes a drag at the first move of 8 px or more on one axis. The pages follow the pointer if it went
  further sideways than up or down by then, and had not left the pager.
- They follow 1:1, also outside of the pager, and by 0.35 of the way to a side without a page.
- The release turns the page if the way since the press and 0.2 s more at the last speed come to more than a
  quarter of the pager's width. One drag turns one page at most.
- The last speed is measured from the last move but one. Only moves more than 30 ms after each other count.
- In a modal, pages slide to their place in 500 ms on `cubic-bezier(0.25, 0.46, 0.45, 0.94)`, whatever turned them.
  A drag takes them over where they are. Where the system asks for less motion they are there at once.
- In a banner and an embedded scene pages are at their place at once and take clicks at once, whatever turned them,
  also after a drag. A preview goes by the presentation of the message, not by where the host draws it.
- A page that comes by the clock ends a drag.
- In a modal, every click on the pages is lost for the 500 ms after another page came up, whatever turned them. That
  goes for all that the pager holds, also pagers on its pages, and for what the pager is in, which does not hear of
  the click either. Then it is the end of the click that counts, not the press. A lost click does not count for the
  100 ms between two clicks on a button. What is beside the pages, such as a button below them, takes clicks at once.
- In that time enter opens no link on the pages. The other keys and enter on a control work, a press gives a field the
  focus, and drags and the gestures below go on.
- On the web a turn back within the 500 ms is shorter, and so is the time without clicks. There the pages of a modal
  also slide where the system asks for less motion, and lose clicks meanwhile. If a drag catches them on their way and
  they spring back, a browser loses clicks until the next page has come. Here each turn takes its 500 ms.
- Pages that only spring back after a drag lose no click, and neither do those that are there at once.

A press on a pager can also be a gesture that the scene waits for:

- A tap ends within 0.4 s and at most 30 px from where it began. The area where it ends is the one that was tapped.
- From 0.4 s on a press holds the page, until the button comes up, wherever that is, or until the pager does not show
  any more. In the last case the hold is neither reported nor released, and a page that it has paused goes on.
  On the web it is released for the pager that still shows, if a pager around it turned the page away by the
  clock, and also for the one that went, if it is back by then.
- A swipe up or down goes 250 px or more and leans to a side by 15 degrees at most. It can take any time. It also
  counts where `disable_swipe` keeps the pages from being dragged.
- A tap and a swipe have to end on the pager.
- A press that drags the pages is no tap, and holds the page only if it already did. It can still be a swipe up or
  down. The scene then hears of the page first, of the end of the hold next, and of the swipe last.

The view in front, under the pointer, decides what a press can be:

| In front | Drags the pages | Holds the page, swipes up or down | Taps the page |
| --- | --- | --- | --- |
| the page and what it shows. Also words and boxes that have a tap of their own, videos, custom views and the gaps between the numbers of a `score` | yes | yes | yes |
| a button, a checkbox, a radio button, a toggle, a number of a `score`, also a disabled one, and a link | yes | yes | no |
| a `text_input`, also its scroll bar, or a `dropdown_input` | no | yes | no |
| the scroll bar of a `scroll_layout`, which scrolls all the same | no | yes | yes |
| a view over the pager, a `web_view`, a YouTube or Vimeo video | no | no | no |

- The end of a drag of the pages presses nothing. Any other press on a button still presses it, whatever else it was,
  if it ends on the button.
- For a tap it counts where the button of the mouse comes up. A press that begins on a control and ends beside it taps
  the page, and one that begins beside it and ends on it does nothing.
- A link on the pages opens if the press begins and ends on it and does not drag the pages, so up to 8 px. Pages that
  cannot be dragged but wait for a gesture open it after any way.
- A view of the host keeps a press for itself if it stops the event.
- A banner with pages follows a drag up and down while its pages follow it to the side. One drag can turn a page and
  close the banner.
- A press goes on outside the window, and when the window loses the focus.
- A video file with controls keeps the mouse where `airship-webview` plays it. On the web a press on it counts for
  the page too.

A press on a page that holds another pager is on both. Each judges it for itself, the inner one first:

- Both can report the tap, the hold and the swipe up or down.
- A drag to the side moves only the inner one, also where it has no page on that side. If it has a single page, the
  drag moves the outer one 1:1.
- An inner pager with several pages and `disable_swipe` keeps the drags towards its next page, and moves for none.
  Those towards the previous page move the outer one, from every page. This was measured from left to right only.
- A `scroll_layout` that scrolls sideways keeps the drags to a side as long as it can scroll there.
- After a drag, the pagers around the one that was dragged can still take the press for a tap or a hold. For those on
  its pages it is no tap. What the press began on does not matter to them.

## Selecting text

As in a browser, people select the text of labels with the mouse, across labels too, and copy it with
Ctrl+C (cmd on macOS). A double click takes a word and a triple click a paragraph. Ctrl+A takes the scene.

- Copied labels are a line each. Fields, image buttons and layouts that work as a button or a toggle put
  an empty line in between. The text of a label button is left out.
- A label has `white-space: pre-wrap`. A drag past the end of a row, or down to the next one, takes the blanks at
  which the row wraps. Soft hyphens are copied too, whether they show or not.
- A label with room for one row and no line break in its text has `white-space: nowrap`: it shows one space for all
  the spaces and tabs that follow each other. Unlike in Edge, they are all copied.
- A drag in one row that ends beside a word of the other direction selects that word if it went over it, as in Edge.
  A click with Shift selects up to the place that was clicked.
- A drag selects nothing if it starts on a button or a link. Off the pages of a pager, a link
  that is dragged 4 px to a side, up or down does not open, and if it is in a button nothing is tapped.
- A drag on a pager selects nothing if it can turn a page or if the pager has a gesture of any kind. Clicks still
  select there.
- A drag that is held near an edge of the scroll area that it began in scrolls it, sideways too. The belt is 20 px
  wide inside each edge. Every frame scrolls by as many pixels as the pointer is past the inner side of the belt,
  also when it is outside of the area.
- Ctrl+A takes the page that is on screen. The Web SDK also takes the text of the next page, which nobody sees.
- A banner whose text is dragged stays where it is.
- Chinese, Japanese and Thai words come from a dictionary in Edge. Here a double click takes one character of
  such a text, or a run of katakana. Words with an underscore at their start or end, a Roman number sign after a
  full stop, and two flags in a row are also cut in another way than in Edge.
- After a double click on the first word of a wrapped row, a drag to the end of the row above empties the selection
  in Edge, and it often stays empty as the drag goes on. Here the drag goes on selecting. By words, a drag in a
  text from right to left with words from left to right can end at another word than in Edge.
- The mark of a row that wraps at a tab and also changes its direction can end 3 to 6 px before that of Edge. The
  text that is copied is the same.
- `HostStyle::selectable_text` switches this off. It stands for `user-select: none` on a page.

## Where the focus goes

Measured with the web SDK 2.25.2 in Chromium.

| What opens | What gets the focus |
| --- | --- |
| a scene with a pager of two pages or more, in any presentation | the box around its page |
| any other modal with a shade | its first tab stop, which can be a control, a `scroll_layout` or the box of a `pager_controller`. The dialog, if it has none |
| any other scene | nothing. The app keeps the focus |

- Each new page takes the focus, whatever turned it and whatever had the focus, also a control of the app. Only an
  open modal keeps it from a page behind, and here also a notification card, as a notification of the system does.
- A pager of two pages or more that appears later takes the focus too. Of several that appear at once the last one
  gets it, or the one that is on the page of another.
- Tab comes to the box of the `pager_controller`, then to the pager, to its page, and to what is on the page.
- A `scroll_layout` is a tab stop even if it shows all.
- The first focus passes over all that is in a `grid_layout`, its header and footer too. If nothing else can have it,
  the dialog gets it. Tab comes to the controls in the grid afterwards. A control that is covered, cut off or has no
  width can get the first focus.
- The first focus passes over a view that has only a tap handler and is no control. On the web that is no tab
  stop at all. Here Tab comes to it.
- A banner that scrolls is a tab stop itself if there is no other in it. A view that has only a tap handler
  comes after it.
- A page that takes the focus by itself moves nothing. Tab brings it into view, and also the pager and the
  box of its controller.
- The first focus passes over a `web_view`, a video and a `custom_view`. Tab comes to them afterwards. On the web it
  comes to a `web_view` only if that lies between two other tab stops of the modal.
- A scene that closes while it has the focus gives it back to what had it before. If that was another scene that is
  gone by now, what had it before that one gets it. If nothing of that is there, the stop before the scene gets it.

## Focus rings

Measured with the web SDK 2.25.2 in Chromium. `FocusRing` of airship-ui paints them.

| What has the focus | Its mark |
| --- | --- |
| button, link, checkbox, radio button, toggle, score, a banner that is one button | the ring of the browser |
| `scroll_layout` | a line of 2 px in `rgb(0, 120, 215)` inside its edge, above its background and its scroll bar, below what is in it |
| `pager`, `pager_controller` | the ring of the browser, below what is in it. The view after a `pager` covers its part of the ring. On the web it does not |
| a page of a pager | none |
| `text_input`, `dropdown_input` | no ring. The border has 0.7 of its opacity |
| a modal in which nothing takes the keyboard | the ring of the browser around the whole dialog |

- The ring of the browser is a white line of 2 px from the edge outward, and over it a line of 2 px in
  `rgb(16, 16, 16)`, half of it inside the edge. The outer radius of both is `max(corner, 3) + 1`. If the
  control has a border, both lie 1 px further in.
- What a layout, a scroll area, a grid, a pager or a stack of images in a button or toggle layout paints
  covers the part of the ring inside the border, and so does all that lies in front of `backgrounds`. A
  label, a picture and an empty view stay below the ring.
- The ring of a link lies 1 px further out, around the letters. Rows of a link that are close to each
  other have one line around all of them. The box around the rows of the text cuts it, so in a text of
  one row only its sides toward other words show.
- The blank at which a row wraps belongs to the link: its ring, its line and the area for a click go on
  over it. The line leaves out a tab there.
- The figure of a `toggle` is a square from the upper corner of its inside: 32 px wide in the style of a
  switch, and as wide as the inside in the style of a checkbox. It can stick out of the toggle. Then all
  of it shows, a press on it counts, and the ring goes around both. In a `linear_layout`, what comes after the
  toggle takes the presses on the part of the figure below it, as on the web. A checkbox and a radio button keep
  the ring around their own box.
- A ring shows once a key brought the focus. It stays while the mouse moves, until the focus goes. A
  click gives a ring only to a checkbox, a radio button and a number of a score.
- A click beside the controls of a modal takes the focus from them. The next Tab goes to the first one. A
  click on its shade leaves the focus and the ring where they are.
- A click beside the controls of a banner or an embedded scene takes the focus from them, and from the app. The
  next Tab goes on from the clicked place. Escape does not close the banner until a control in it has the focus.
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
In the Web SDK such a layer takes the press and the wheel, whatever its alpha is, and the page hears
nothing. So `HostPlace::shades` names clear colours too, and `airship-webview` lays a window of its own
over that part of the page, which shows nothing and hands the mouse to the scene.
Gradients and images that let the page through are not named.

## Known differences

| Topic | Here |
| --- | --- |
| Rounded clipping | GPUI clips to rectangles, so boxes, buttons and images take over the round corners around them where they reach them, also while they scroll or a page slides. A plain colour is cut exactly. A border keeps the round inside of its own box where the container cuts it. Where GPUI cannot make the shape of a cut border or shadow, it is cut by rows of pixels, without a soft edge. Images are cut like that too, so single dots of the fill below one can show at a round border. What a `button_layout` or a stack holds, the picture of an image button and the figure of a `toggle` stay square over the round border around them and take presses there, as on the web. Text and the app's own views are not cut. |
| Percent of an `auto` height | counts as `auto`, except in a `container` with another item that has a height, where it means a part of that. A label with a part below 100 makes such a container higher only by its border and padding |
| Pager with an `auto` height | as high as the current page |
| Pager with an `auto` width | as wide as its widest page. On the web it is as wide as all pages together, as far as the room allows |
| Generic font names | on Windows the fonts that Edge takes (`sans-serif` is Arial, `monospace` Consolas). Those of macOS and Linux come from documents and are not measured |
| Layers of `backgrounds` | They mix with their `blend_mode` as CSS defines the modes, and those that mix become one picture. An animated image among them shows its first frame. A layer with `parallax` is longer than its view by all that it moves, and in a pager it follows the pages under the finger. Here it slides along with every turn. In a modal of the Web SDK it jumps to its new place as the first turn begins, and slides from the second turn on. |
| Shadows | The blur is as wide as CSS draws it. The corners of a shadow do not grow with its `radius`. A shadow without a blur is one smooth shape. A view that is not opaque shows no shadow through itself, as on the web. A negative `radius` of half of the shorter side or more leaves no shadow, as on the web. Where the box has edges between two pixels, a shadow with such a large negative `radius` can be a pixel larger or smaller than there. |
| Borders that let something through | The fill of a view ends at its border, so what lies behind the view shows through the border, as on the web. Only a `label_button` has its fill below the border too, and one that cannot be pressed has white there. |
| Buttons that cannot be pressed | Over a plain colour, or a view of a plain colour that lies below all of it, the whole button fades as one picture, as on the web. Over an image, a gradient, words, a view with round corners or a part of a view each part of it fades for itself. There a fill shows only where no opaque view or image in the button hides it, so these look as on the web. Words, icons, shapes and images with see-through pixels still let the fill below them through, so they are fainter than on the web. |
| Ring and hand around a `toggle` whose figure sticks out | The ring goes around the rectangle that holds the toggle and its figure, with square corners, where on the web it follows a round border. The hand cursor shows in all of that rectangle, also where it is empty. |
| Orientation lock | ignored, as on the web |
| Assistive technology | The SDK cannot hide the app behind a modal, only mark the modal. A wrong answer is announced as `ua_invalid_input` ("Invalid input"), as neither Windows nor macOS learns of an invalid field from GPUI 0.3. |
| Radio buttons and scores | each is a tab stop of its own. Arrow keys do not move between them. |
| Focus | Nothing on a page out of view is a tab stop, and a pager there does not take the focus when the scene opens. A way through a branching pager that gets longer moves no focus. The app gets the focus back after every scene, also if the view that had it hid itself before. On the web that is so only after a modal with a shade. If the scene goes while the window is inactive, the app has the focus when the window is active again. |
| A pager on a page out of view | Its clock stands still until the user is back on that page, and then it goes on. On the web it runs on, and turns pages that nobody sees. If it was past its first page, it can stand still for good on the web once the user is back, and its buttons do nothing. |
| Limits | a font has at most 500 px, an icon a scale of at most 100, and a score at most 500 numbers. The Web SDK draws all numbers of a score. |
| Views of an unknown type | The place stays empty, as on the web. `can_display` refuses a scene of nothing else, for which the web opens an empty dialog. |
| Sizes in other units | Such as `em`, `vw` and `calc()`, they count as `auto`. The web hands them on to CSS. A percentage below 0 is `auto` too, on the web only in a `linear_layout`, and 0 in a `container` and for the scene itself. |
| Unknown words | A gesture, a way in (`transition.in`) or a label directive (`labels`) of an unknown `type` is left out, and so is a `visibility` whose predicate cannot be read. The web shows nothing of such a scene. A `visibility` that is a list is left out too, on the web it hides the view. An unknown icon name only leaves out its icon, as on the web. |
| Views that cannot be read | They stop the scene if they show when it opens. One that is hidden then, on a later page or in content that loads later takes the whole scene away when it would show, as on the web: at once, with `Dismissed` and without a report of the end. In a pager that is when the page is the current one, or beside it, or was so before. The web reports the tap or the page action that led there twice, here it comes once. A tap that cancels the message and breaks the scene does not cancel it: it can show again, as on the web. The web loads the content of the page beside the current one, and breaks on it, before the user gets there. Here it loads when it shows. |
| After a scene that breaks | The next message shows, and the display counts. The web shows no further message until the page loads anew. |
| Unnamed image buttons | have no name for assistive technology if the layout gives none |
