# Scenes and in-app message formats

The layout documents that Airship sends, how a scene behaves, and what its renderer has to do.
Crate: `airship-layout`. It draws nothing, reads no clock and opens no connection. When a message is
shown and how its reports are sent is in [automation.md](automation.md).

Sources: the hosted web SDK 2.25.2 for wire facts, the Apache-2.0 Android and iOS SDKs for rules,
samples and test vectors. Where they differ, web wins. "Unconfirmed" marks the rest. Examples are
invented.

## For the renderer

```rust
let content = DisplayContent::parse(display_type, display)?;   // any message format
let Some(layout) = content.into_layout() else { /* custom: the app draws it */ };
let mut scene = SceneState::new(Arc::new(layout), environment, seed);
for effect in scene.apply(SceneEvent::Displayed) { /* do it, in this order */ }
```

- `seed` fixes shuffled orders. Use something stable for one display of one user, such as the
  schedule id with the channel id.
- `unsupported_views()` lists the views that this version cannot show. Refuse the message if
  `stopping_views_in(environment, seed)` lists any. `stopping_views()` does not know the window, on which it
  can depend what is hidden. Leave the place of the others empty and show the rest, as web does. Empty
  stay a view of an unknown type, media without a known `media_type`, a `custom_view` without a `name`,
  and a `pager_indicator` without `bindings`, or without `selected` or `unselected` in them, outside of a
  pager controller. Any other stops the message. A label counts as it is after its `view_overrides`: an
  override can give it the `text` or `text_appearance` that it lacks. Once no override does so any more,
  the message is taken away like one that comes to an unreadable view. A `score` needs both of its
  `bindings`, and a `text_appearance` in `unselected` if it has numbers. Without the one in `selected` web
  takes the message away when a number is picked. Here it stays.
- When a missing part stops the message depends on when web reads it. Null counts as missing, except where
  the first row says otherwise.

  | Missing | Web shows nothing |
  | --- | --- |
  | `items` of a `container` or `linear_layout`, and the `view` or `size` of an item in it; the `view` of an item of a `grid_layout` or `pager`; the `image` of an `image_button`; the `url` of an image in `media`. Also `items` or the one `view` of any other layout, controller or stack, if it is null | at all, wherever the view is, because web looks through the whole scene for pictures first. It leaves out the header and the footer of a grid: there an image in `media` without a `url` leaves its place empty, and any other of these parts stops the message once the grid is built |
  | `style` of a `checkbox`, `radio_input` or `toggle`; `items` of a `grid_layout`, and `columns` in its `config`; the `view` of its `header` or `footer` | once it builds what the view is in, even if the view is hidden |
  | the `view` of a layout or controller that has one; `items` of a `pager` or a stack; `text` or `text_appearance` of a `label`; `label` of a `label_button`; `text_appearance` of a `text_input` or `dropdown_input`; the `styles` in any of these looks, if they are null; `options` of a `dropdown_input`; `position` of an item of a `container`; `reporting_value` of a `radio_input`, a `radio_input_toggle_layout` or a `score_toggle_layout`; `type` or `toggle_colors` in the `style` of a `toggle`; `style` of a `score`; `source` or `style` of a `story_indicator`; `request` or `placeholder` of an `async_view_controller`; `shape` of a shape in a stack; `bindings` of a `pager_indicator` in a pager controller | once it builds the view |

  Five pictures without a `url` differ here. A `url` of `""`, one that is missing in the `backgrounds` of a stack or
  a pager, and one in an `image_url` item of a stack leave their place empty, where web shows nothing of the
  scene. One as the `label` of a `label_button` stops the message, where web shows the button.

  The first row also holds for a wrong kind: `items` that is no list, an item or a `view` that is no object,
  an item of a stack that is null, and a `url` of an `image_button` that is no text. Web builds only what is
  switched on, and only the page that shows and the next. So a part of the last row does no harm while the
  view is hidden or on a page behind the next one, and one of the second while it is on such a page or in
  something hidden. `Unsupported::stops_unseen` and `stops_hidden` name the first two rows, and
  `crates/airship-layout/tests/fixtures/needed_keys.json` holds the cases. What else is wrong with a hidden
  button, such as its colour, stops nothing.
- When the user gets to such a view after all, web takes the whole message away at once and sends no
  `in_app_resolution`, not even if the same tap dismisses it. Ask `SceneState::is_broken` after each event
  and do the same. The scene view does. An image in `media` without a `url` takes no open message away, also
  not in content that loads late. Its place stays empty.
- Walk `scene.layout().view`. A view's own data is in `View::kind`. Anything that can change is a
  question to `SceneState`, asked with `View::id`: `is_visible`, `is_enabled`, `border`,
  `background_color`, `shadow`, `description`, `label`, `button_image`, `stack_items`, `icon`,
  `item_order`, `item_config`, `grid_config`, `pager`, `video`, `async_content`. Ask again after every
  `apply`.
- Make every view with `is_tappable` clickable and focusable, and expose it as a button. Clicks on
  others fall through to what is behind, in the end to `PagerTapped` and `MessageTapped`.
- `label(..).runs(text)` gives styled runs. `refs`, then `ref`, are translation keys: use the first
  one the app can translate, else `text`.

| The host does | Then sends |
| --- | --- |
| shows the scene | `Displayed`. Each view of an embedded scene has a `SceneState` of its own and sends it once. |
| reaches `SceneState::next_deadline()`, or is about to send another event | `Tick(elapsed)`, the time on screen since the last one. To pause a scene, stop. |
| draws the progress of a story | `Tick(elapsed)` about ten times a second |
| sees the window, theme or frame change | `EnvironmentChanged` |
| closes on escape, outside click or swipe | `DismissRequested(Resolution::UserDismissed)` |
| loads an image or video of a page | `MediaLoading`, later `MediaReady`. Optional; the page clock waits. |
| has taken the scene off the screen, asked by `SceneEffect::Dismiss` or not | `Gone` |
| lays out a grid | `GridResized` |
| finishes `ValidateInput` | `InputValidated`, with `Unavailable` when the check itself failed |
| finishes `LoadAsyncView` | `AsyncViewLoaded` or `AsyncViewFailed` |

A banner's own timeout is counted by `Tick` and needs nothing from the host.

`SceneEffect::Dismiss` starts the exit animation. As on web, everything that waits at that moment still
runs, with the triggers it sets off: actions, state, page turns. Lifetimes of the state and automated
actions go on too. A second dismissal changes nothing. Until `Gone` the scene listens to `Tick` alone.
`Gone` returns the resolution and the pager summaries, as the web SDK sends them: when the scene has
left the screen, and with the time that the animation took in `display_time`. Send it at once if the
window closes or the app quits before that.

## Document

```json
{
  "version": 1,
  "presentation": { "type": "modal", "default_placement": { "size": { "width": "80%", "height": "auto" } } },
  "view": { "type": "label", "text": "Hi", "text_appearance": { "font_size": 14, "alignment": "start" } }
}
```

| Member | Meaning |
| --- | --- |
| `version` | decides nothing, as on the web: a layout of any version is shown. What is no whole number counts as 1. |
| `presentation` | `modal`, `banner` or `embedded` |
| `view` | the root view |
| `options.state_restoration.restore_id` | keep the state between displays under this id. The web SDK does not, and no host here does yet |
| `content_description` | `description` and `additional_context`, for assistive technology and AI |
| `environment_state.conditions` | named values that the environment picks, see below |
| `references.colors` | named colours |

Unknown members are ignored and an unknown view type keeps its neighbours. An `input_type` that is
unknown or absent is `text`, and a button with an unknown icon has no picture. A selector or predicate
that does not decode is dropped, never read as "always". A whole number may be written `1.0`; it is
read and reported as `1`. A size that is not a finite number does not decode.

### Presentation

All types have `default_placement` and `placement_selectors: [{..conditions.., "placement": {}}]`. The
first match wins, and one without a `placement` stands for the default. If what applies has no `size`,
nothing is shown, and a scene that is open goes away when the window comes to such a size. A `modal`
without a default that has a `size` never shows, whatever the selectors say.

| Type | Members | Placement |
| --- | --- | --- |
| `modal` | `dismiss_on_touch_outside` | `size`, `position`, `margin`, `shade_color`, `background_color`, `border`, `shadow`, `transition`, `ignore_safe_area`, `web.ignore_shade` (no shade, and the app around the modal stays usable) |
| `banner` | `duration_seconds`, or `duration_milliseconds` in older layouts | as above without shade, with `swipe_to_dismiss` (default true) |
| `embedded` | `embedded_id` | `size`, `margin`, `border`, `background_color`, and `transition`, which is ignored as on the web |

A page that hosts embedded scenes names a place and an embedded id; the scene with that
`embedded_id` goes there. Several places with one id show a copy each.

The Web SDK places an embedded scene by these rules, measured in 2.25.2:

- The place keeps the height that the page gives it. Without one it is as high as the scene with its
  top and bottom margins, where a percentage counts as `auto`. A `min-height` is not a height.
- A percentage is a part of the whole place, margins included. A percentage width ends at the
  margins.
- The scene with its margins is in the middle, across and down. One that is too large in points or
  by its content begins at its start or top margin.
- The place cuts off what is outside of it, and does not scroll.

### Values

- Size: `width` and `height` are points, `"50%"` or `"auto"`, with an optional `aspect_ratio` (width
  by height). Placements add `min_width`, `max_width`, `min_height`, `max_height`.
  Web hands a text on to CSS, so `"10px"` is 10 points, while `"10"` has no unit and counts as `"auto"`.
  So does each other text that is no length, and a length below 0. As a limit it sets none.
  The units are `px`, `in`, `cm`, `mm`, `pt`, `pc` and `Q`, in capitals or not, with 96 points to the inch.
  Units that depend on a font or a window, such as `2em` and `10vw`, count as `"auto"` here. Web follows them.
- Position: `horizontal` is `start`, `center`, `end`; `vertical` is `top`, `center`, `bottom`.
- Margin: `top`, `bottom`, `start`, `end`.
- Colour: `{"default": {"type": "hex", "hex": "#112233", "alpha": 1}, "selectors": [{"dark_mode": true, "color": {..}}]}`,
  or a reference to a name in `references.colors`. `SceneState::color` resolves both. A `hex` can have
  3, 4, 6, 7 or 8 digits. Four are red, green, blue and alpha, eight begin with alpha, and both make the
  `alpha` beside them count for nothing. The seventh digit is ignored.
- Border: `radius` or `corner_radius: {top_left, ..}`, `stroke_width`, `stroke_color`.
  The line of a shape, unlike that of a view, leaves an eighth of its width free around it, and the
  radius of a shape is the one of the middle of its line.
- Shadow: `selectors: [{"platform": "web", "shadow": {"box_shadow": {color, radius, blur_radius, offset_x, offset_y}}}]`.
  `radius` is the spread.
- Text appearance: `color`, `font_size` (default 16, as on the web), `alignment` (without it the web centres a label of one row and starts the rows of a longer one at `start`, and centres all rows in a `button_layout`, but not in a `label_button`; Android and iOS centre labels too), `styles` (`bold`, `italic`,
  `underlined`), `font_families` (without any, the font of the app; if none is installed, the one of `serif`; the entries are read as one CSS list that ends at a semicolon, and a list that is not valid CSS counts as none), `font_weight` (100 to 900, wins over `bold`, and 0 is none), `kerning`,
  `line_height_multiplier` (a row is that many font sizes high, and 1.2 without it).

### Conditions

A selector may test `platform`, `dark_mode`, `window_size` (`small`, `medium`, `large`),
`orientation` and `environment_conditions` (name to value). All stated tests must pass.

On web a window is medium from 1024 and large from 1920 points of its longer side, whichever that is. A
square window is portrait. The application can set
other limits, here `Environment::breakpoints`. Web can also switch off dark mode matching, which is
`dark_mode: false`, and skips the orientation test while the orientation is locked, which does not
occur on a desktop. The scene platform defaults to `web`.

## Views

Every view may have `border`, `background_color`, `shadow`, `visibility`, `event_handlers`, `enabled`,
`state_triggers`, `view_overrides`, `content_description`, `localized_content_description` and
`accessibility_hidden`. As on the web, a screen reader hears `localized_content_description` when a
view has both descriptions, except on a `score`. One without any words does not count. An override of one
of them goes before both. On the web that is so only for `stack_image_button` and `stack_image_view`, and
other views keep their first name.

| Type | Own members |
| --- | --- |
| `container` | `items[] {position, size, margin, view}`, drawn on top of each other |
| `linear_layout` | `direction`, `spacing`, `randomize_children`, `items[] {size, margin, position, config.order, accessibility_role, view}`, `accessibility_role` |
| `grid_layout` | `config {columns, column_spacing, row_spacing, ..}`, `items`, `header`, `footer`, `grid_state`, `accessibility_role` |
| `scroll_layout` | `direction`, `view` |
| `label` | `text`, `ref`, `refs`, `text_appearance`, `markdown`, `icon_start`, `icon_end`, `accessibility_role`, `labels` |
| `media` | `url`, `url_selectors`, `media_type` (`image`, `video`, `youtube`, `vimeo`), `media_fit`, `position`, `video` |
| `icon_view`, `stack_image_view` | `icon`; `items[]` of image, icon or shape |
| `label_button`, `image_button`, `stack_image_button`, `button_layout` | `identifier`, `label` / `image` / `items` / `view`, outcomes, `reporting_metadata`, `tap_effect` |
| `web_view`, `empty_view` | `url`; nothing |
| `custom_view` | `name`, `properties`. The app draws it. |
| `pager_controller`, `pager` | `identifier`, `branching`; `items[]`, `gestures`, `disable_swipe` |
| `pager_indicator`, `story_indicator` | `bindings`, `spacing`; `source`, `style` |
| `form_controller`, `nps_form_controller` | see Forms |
| `checkbox_controller`, `radio_input_controller`, `score_controller` | group the options below them into one field |
| `checkbox`, `radio_input`, `toggle`, `score`, `text_input`, `dropdown_input` | inputs |
| `basic_toggle_layout`, `checkbox_toggle_layout`, `radio_input_toggle_layout`, `score_toggle_layout` | inputs drawn by a `view` |
| `state_controller` | `initial_state`, `view` |
| `video_controller` | `identifier`, `video_scope`, `play_group`, `mute_group` |
| `async_view_controller` | `request {type: "content", url, auth}`, `placeholder`, `retry {max_retries, initial_backoff_seconds, max_backoff_seconds}` |

The `label` of a `label_button` needs no `type` here. Web SDK 2.25.2 draws the button without words when
`"type": "label"` is missing, so a scene that is also shown on the web should have it. The label can also be
any other view, such as a `linear_layout`. The button leaves 12 points around it in each direction in which
it is as large as its content. A label that is `null` or absent stops the scene, and anything else that is no
view leaves the button empty, both as on web.

Items with `randomize_children` are shuffled, then sorted by `config.order` (absent is 0). Read the
result from `item_order`.

The columns of a grid are `{type: "fixed", count}` or `{type: "fit", min_width, max_width, max}`, which is
as many as fit. Web SDK 2.25.2 shows none of the items when `max` is missing, here there is then no limit.
`column_spacing` and `row_spacing` are `{type: "fixed", space}` or
`{type: "spread", min_space, max_space}`, which takes up the space that the cells leave. A plain number is
ignored, as on web. An item covers `config.column_span` columns from `config.column_start` on, counted
from 0. `partial_row_position` places the rows that are not full. `content_position {horizontal, vertical}`
places all of it, at the start and at the top when it is absent. A percentage as the height of an item is
a part of its row, or with `percent_height_basis: "tallest_row"` of the tallest row that holds such an
item. With `cell_aspect_ratio` the height of a row follows from the width of a column.

The `accessibility_role` `{type: "list_view"}` makes a linear layout or a grid a list. The items of the
list are the items with the role `list_item`, or all cells of the grid.

Media fits: `center_inside` shows all of it as large as its box allows, `center_crop` fills and crops,
`fit_crop` fills and crops around `position`. `center` is the same as `center_inside` on web, and keeps
the natural size on Android. Without a `media_fit` web shows all of a picture, as with `center_inside`.
It pulls a picture over the whole box, out of its proportions, if the fit is null or a name that it does
not know. Both was measured with a picture that loads. A video that has no fit looks the same as one with
`center_inside`.

`custom_view` properties keep their JSON types, as on the web. `airship-gpui` hands them to a
`CustomViewDelegate` as text, a value that is not text as its JSON.

### Views that lack a part or have a wrong one

Web SDK 2.25.2 shows a scene in spite of these gaps, and so does this. Null counts as absent. The table was
measured part by part; `crates/airship-layout/tests/fixtures/web_outcomes.json` holds all cases.

| Without | Shows |
| --- | --- |
| the `identifier` of a controller, a grid, an input or a page of a pager | all of it. Null and an empty `identifier` are names like any other. See "Views of one name" for what is shared and "Odd identifiers" for what is reported |
| `icon` of an `icon_view`, or an icon with an unknown name | an empty place, with no size of its own |
| `type` or `icon` of the picture of an `image_button` | the button, empty |
| the `color` of an icon, `on` or `off` of `toggle_colors`, `progress_color` or `track_color` | that part unpainted |
| `url` of a `web_view` or a video | an empty place. The host is not asked for it. |
| `type` in the `request` of an `async_view_controller` | the content of its `url` |
| `url` in that `request`, or with an `auth` of another name | the `placeholder`, as after a failed request |
| `type` in the `source` or `style` of a `story_indicator` | as `current_page`, `linear_progress` |
| `type` in the `style` of a `score` or a `radio_input` | as `number_range`, `checkbox`. The `style` of a `checkbox` and a `toggle` needs it. |
| `reporting_value` of a `checkbox_toggle_layout` or an option of a dropdown | an answer of null |
| `label` of an option of a dropdown, `preset` of its `options` | an option without words, no options |
| `type` or `count` in the `columns` of a grid | one column. Web draws the cells on top of each other. |

A value of a wrong kind is read as web reads it:

| Value | Read as |
| --- | --- |
| a `hex` or an `alpha` that is none, such as `"red"`, or a `hex` with `0x` for one of its colours | black. A bar of a `story_indicator` stays unpainted. |
| `alpha` as a text, `"0.5"` or `"50%"` | that number |
| `width` or `height` that is no size, or a `size` that is no object | `"auto"` |
| a length above 33,554,428, such as `1e39` | 33,554,428, the longest that Edge has |
| `position` of a banner without a word that is known | `start` and `top`, each on its own |
| `position` of a modal: absent, or an unknown word | the centre, or `start` and `top` |
| `submit` of a form: `""`, `false` or `0`, or anything else | a child form, or a form that reports by itself |
| `toggle_colors`, a `placeholder` or `columns` that is no object | one that is empty |
| `start` or `end` of a `score`: a text, null, a boolean, a list with one item | the number that JavaScript makes of it. A score counts from `start` in ones up to `end`, also from a fraction: 0.5 to 3 is 0.5, 1.5 and 2.5. A score with more numbers than fit into a list stops the message. |
| `identifier` of a page: a number, a boolean, a list, an object | that value as JSON text. Web reports the value itself. |
| a list in the place of a view, or as the `text` of a label | an empty place, the texts in a row |

The other way round, this shows many broken scenes of which web shows nothing. Examples, not the whole list:

- A colour whose `default` is missing or no object, or whose `hex` is no text, in a label, a shadow or a
  border. The part looks as it does without a colour, and the shadow is left out.
- A `default` of a colour or a palette entry without a `hex`, or `selectors` of a colour that are no list.
  Web fails only when it draws the part and comes to what is wrong, so it depends on the window, the state
  and the overrides of the moment.
- An override that gives a label a `text` that is no text, such as `5`, `false` or an object. The label
  keeps the text that it had.
- An item of a list that is null or no object, such as a shape or a country of a phone number. What cannot
  be read is left out.
- The options of a dropdown as a bare list, which Android reads too.
- A gesture, a behaviour, a predicate or a value matcher that is unknown.
- `selectors`, `view_overrides` or `shapes` of a wrong kind, and a radio button whose `bindings` are empty.

`tests/fixtures/web_outcomes.json` holds 1001 varied scenes. Web shows 726 of them, and so does this. It also
shows 24 of the 275 others.

## State and predicates

A message has one state, a JSON object. `visibility`, `view_overrides`, triggers and branching test it, in every
view and also without a `state_controller`. What one view sets, all others see. Each display begins anew, and
two messages share nothing. Measured in the Web SDK 2.25.2:

- The state begins with the `initial_state` of the first controller that is built, as a whole. No other one adds
  to it. One without an `initial_state` counts too, and the state begins empty.
- A controller inside another one comes first, then the order in the message counts. Those on the pages of a pager
  that is new come after all that is around the pager.
- A controller that is hidden, on a page that is not built yet or in content that has not loaded comes later. It
  gives the state its values only if nothing has begun it by then. A `set` begins it too, also to null or of
  `$environment`, which it cannot change, but a `clear` does not.
- A controller that goes and comes back changes nothing. `clear` removes every value for the whole message, and
  no initial value returns. What forms and pagers hold stays.
- The triggers that are built along with that first controller look at the state while it is still empty, and then
  again with its values. So a trigger that waits for a key to be absent fires at once. If it is inside the
  controller or before it, what it sets begins the state, and the `initial_state` is lost. If the controller is on
  a page, triggers on the pages of a pager beside it or in it come too late to see the empty state.
  One case differs: with that controller on a page, web lets the triggers around the pager go first, and what they
  set begins the state before those on the page look. Here both see the empty state.
- A trigger works only while its view is built: its own `visibility` does not count, but it waits while something
  around it is hidden or its page is not built yet. When it is built again it can fire again.
- Of triggers that fire together, one inside another comes first and then the order in the message counts.
- The first time that a pager is built its pages come a step after what is around it, and those of a pager on them
  another step later. A trigger there looks at what the earlier steps left behind. A page that a turn builds comes
  at once, and so do the pages of a pager that was hidden, so their triggers fire together with the others. The values of the first controller reach all triggers built until
  a step after it at the same time.

```json
{ "invert_when_state_matches": { "key": "answer", "value": { "equals": "yes" } }, "default": false }
```

Both members of `visibility` can be absent or null. Without `default` the view is hidden, and without
`invert_when_state_matches` nothing flips it. Any other `default` counts as in JavaScript: `0` and `""` hide,
and `1`, `"yes"` and even `"false"` show. A `visibility` whose predicate does not decode is dropped, and the
view shows. Web shows nothing of such a scene.

A predicate is `{"and": []}`, `{"or": []}`, `{"not": [one]}` or a matcher: `key`, `scope` (a path),
`ignore_case`, `value`. A value matcher is one of `equals`, `at_least` with or without `at_most`,
`is_present`, `version_matches` (alias `version`), `array_contains` with an optional `index`,
`array_length`, `string_begins`, `string_ends`, `string_contains`. Versions match exactly, by prefix
`1.2.+`, or by range. A bracket that faces the numbers includes its end, one that faces away does not:
`[1.0,2.0[`. An open end is `[1.0,)` or `(,2.0]`.

`view_overrides` maps a property to `[{"when_state_matches": {}, "value": {}}]`. The first match wins;
one without `value` restores the original.

Beside its own keys, a predicate sees:

| Path | Holds |
| --- | --- |
| `$forms.current.status.type` | `valid`, `invalid`, `pending_validation`, `validating`, `error`, `submitted` |
| `$forms.current.data.children.<id>` | `{type, value, status: {type}}`, without `value` while nothing is chosen. An untouched text is `""` (null on Android). A submitted child form is a `form` or `nps_form` with `{children}` as its value. Android also has `data.type` and `data.score_id`. Web has neither, and neither are they here. |
| `$pagers.current.paused` | boolean, of the pager that was switched on first |
| `$video.current` | `playing`, `muted`. Both true without a controller, and in one until something switches them, as on web. |
| `$asyncView.current` | `status`, `identifier`, `error {type, http_status_code?}` |
| `$grids.current.conditions` | the values that `grid_state` picked for the grid's width |
| `$ai.current.text_input_inference` | absent until the host sends `TextInferenceChanged`, as on web. Then whether the app's model can be used. |
| `$environment` | `platform`, `dark_mode`, `text_scale`, `layout_direction`, `locale`, `window {size, orientation}`, `conditions` |

State actions: `{"type": "set", "key", "value", "ttl_seconds"}` (null removes), `{"type": "clear"}`,
`{"type": "set_form_value", "key", "ttl_seconds"}`. A lifetime of 0 is none. A value that is set again loses its lifetime here.
On web a new value without one still went when the old lifetime ended. A trigger runs `on_trigger` each time the state
comes to match `trigger_when_state_matches`, as on web: its `outcomes`, or else its `state_actions`. `button_click`,
`behaviors` and `actions` in there do nothing, as on web. While `reset_when_state_matches` matches it never fires, and
after that it fires at the next change also if the state matched all along. What one tap sets and changes again does
not count. A chain of triggers runs to its end. Triggers that set each other off in a circle never end on web. Here
they stop once the scene is as it was before, so after one round, and any chain stops after 100 rounds of triggers for
one event from outside. All that follows from one such event ends after 1000 outcomes and reports, also when a single
button lists more. The page where the scene stops is still reported with that event.

## Outcomes

Old documents say what an interaction does with `button_click` (or `behaviors`), `actions` and
`state_actions`. New ones have one list, `outcomes`, which then replaces the others. Both decode into
`Outcome`.

| `outcomes` type | Members | Old names |
| --- | --- | --- |
| `airship_action` | `actions` | `actions` |
| `dismiss` | `cancel` | `dismiss`, `cancel` |
| `pager_step_navigation` | `direction`, `boundary_behavior` (`ignore`, `dismiss`, `wrap`) | `pager_next`, `pager_previous`, `pager_next_or_dismiss`, `pager_next_or_first` |
| `pager_jump_navigation` | `page` (`start`, `end`) | `pager_start`, `pager_end` |
| `pager_playback` | `command` | `pager_pause`, `pager_resume`, `pager_toggle_pause` |
| `media_playback`, `media_audio` | `command` | `video_play`, .., `video_toggle_mute` |
| `form` | `command` (`validate`, `submit`) | `form_validate`, `form_submit` |
| `state_action` | `action` | `state_actions` |
| `async_view` | | `async_view_retry` |

A button does its `state_actions` only as part of a handler in its `event_handlers`, as on web. Directly
on the button they do nothing.

The old lists run state actions first, then behaviours by rank (form, pager, playback, dismissal) and
not in list order, then actions. In `actions`, `platform_action_overrides.web` replaces entries and a
null removes one.

A button tap clears the focus, validates the form if any outcome needs it and stops when that fails,
submits, reports the tap, and runs the rest. So the result of a form comes before the tap that handed
it in, and before every other tap that waited with it, as on web. Web also reports the tap of a button
with a form outcome without its `reporting_metadata`, and so does this. Form outcomes outside a button
do nothing.

`enabled` lists what must hold: `form_validation`, `form_submission`, `pager_next`, `pager_previous`.
Until then the view itself takes no tap. What is inside it still does, as on the web and on Android.
Outside every pager, also right beside one, `pager_next` and `pager_previous` never hold. Outside every
form the other two always do. A name that is not listed here is passed over. All of this is as on web.

Buttons go by it, and so do the tap handlers of every other view. An input does not: a text input,
dropdown, toggle, checkbox, radio button, score or toggle layout with `enabled` can be used all the time
and is not dimmed, until its form is submitted. Only its tap handlers wait. Those of a score run beside
its numbers, also after the submission. A pager, a web view, a video and a player of YouTube or Vimeo never
run tap handlers of their own. Taps on a pager are for its `gestures`. `enabled` on a form, or on
the controller of checkboxes, radio buttons or a score, holds nothing back. This too is as on web.

A click on a control inside something else that takes taps runs only the control, as on the web. A
number of a score, a text field, a web view and a player of YouTube or Vimeo keep the click too, also
without a tap of their own. A button that is off, a dropdown, a pager and its dots or bars, a video, and a
label or a stack leave it to what they are in, which runs after their own tap if they have one. Once the
form is submitted, a checkbox, radio button, toggle, dropdown, text field and the numbers of a score still
keep the click, and a toggle layout leaves it. A press with the left mouse button is no click if another
mouse button goes up before it ends.

The action of a screen reader runs only what it is for. Enter and space are as on the web:

- A key runs what has the focus, as it goes down. Other keys, and shift, ctrl and alt, change nothing, on
  any control but a dropdown. The rest of the stroke does not press what the key opens or turns on, unless that
  is a control on which a held key clicks again, such as a `button_layout`. The next but one point names them.
- A button that is off keeps its tab stop and leaves the key to what it is in. A `container` with a tap
  handler takes only enter from a `label_button` that is off, and both keys from the other buttons.
- On a `button_layout`, `image_button`, `stack_image_button` and toggle layout each repeat of a held enter is
  one more click, and so is the end of a held space. A toggle layout turns each time. No other control repeats.
- Each repeat also runs every view around the focused control that has a tap handler, unless that view is a
  control, a score or a `container`. A text field and a dropdown keep their repeats.
- A button passes over a click that comes less than 100 ms after its last one, by mouse too. That click goes to
  what the button is in.
- For 500 ms after a page of a pager in a modal came up, clicks on its pages are lost. See [How pages turn](scene-view.md).
- On a link in a button or toggle both keys press that control, and the link does not open. On any other link
  enter opens it and also runs what it is in. Space runs only a stack around it that has a tap handler.

## Pagers

- Pages: `items[] {identifier, view, automated_actions, accessibility_actions, display_outcomes, branching}`.
- An automated action has `identifier`, `delay` in seconds and outcomes. The first one that moves on
  or dismisses sets the length of the page, and so its story progress. Other pages show progress 0.
  Its outcomes come from `outcomes`, or else from `behaviors` and `actions` (an object or a list).
  `button_click` and `state_actions` directly in the entry do nothing, as on web.
  A `delay` can have a fraction, and every action runs. In tests of Web SDK 2.25.2 only delays of 0 and
  1 ran, those of 0.3, 0.5, 0.9, 1.5 and 2.5 never did. An action without outcomes that end the page, with
  another action after it, ran there about every 108 ms until a second was over. That is a fault, and here
  each action runs once.
- The clock stops while paused, while held, and while media of the page loads. A page whose media is
  not there yet waits again when the user comes back to it.
- Pages that arrive later, inside an async view, start from the first page and count as a new visit.
- Gestures: `tap` with a `location`, `swipe` `up` or `down`, `hold` with press and release. Without
  `outcomes` (`press_outcomes`, `release_outcomes`) a gesture does what its `behavior` (`press_behavior`,
  `release_behavior`) has under `behaviors` and `actions`. `button_click`, `state_actions` and `outcomes`
  in there do nothing, as on web. A press holds nested pagers from the inside out. Start and
  end regions are the outer 30 percent; a corner belongs to the nearer edge. A swipe to the left goes
  to the next page. Right to left text mirrors both.
- With `branching` on the controller, "next" is the first of the page's
  `branching.next_page.selectors[] {when_state_matches, page_id}` that matches, "previous" follows the
  path walked. A page can lead back to one that was seen, and the path then holds that page once. The
  path ahead ends where it would repeat itself. `page_count` is reported as -1, and
  `pager_completions[]` say when it is complete.
  Without it, showing the last page completes it.
- Several page steps at once, in one list of outcomes, are one turn, as on web. Only the page they end
  on is viewed. The pages in between are not in the summary, and their actions do not run. Steps that
  end where they began view nothing. Coming to the last page on the way completes a pager without
  `branching`. One with `branching` is completed on the page where the turn ends. When the last step
  closes the scene, the page before it is not viewed either.
- A pager that the state switches off and on again (`visibility`, its own or of a view around it) starts
  its page anew, as on web: it is viewed once more, `display_outcomes` and `automated_actions` run again
  and the clock begins at 0. The time without the pager counts for the view before. A turn ends when the
  pager shows: until then the new page is neither viewed nor does it complete the pager. When one list of
  outcomes hides the pager first and then ends on the page where it began, Web 2.25.2 completes it at
  once.
- With a pager inside a page, the outer page is viewed first when the scene opens and last whenever both
  come on screen later, as when the outer pager was switched off. Both then start anew. The actions of
  one moment run in the same order, those of a later moment always from the inside out.
- A page that is left at once by its own `display_outcomes` or by a trigger is viewed and those actions
  run, but none of its `automated_actions`, also those without a delay. As on web.
- `automated_actions` with the same `delay` all run, as on web, also when one of them turns the page or
  closes the scene. Their page steps are one turn. Actions with a longer `delay` do not run once the
  page was left.

### Triggers at open

A trigger can match the state that a scene starts with. A scene that it closes is still displayed
first: `in_app_display`, then the resolution. Whether it turns a page depends on where it stands, as on
web:

| Trigger | Turns the page |
| --- | --- |
| before the pager in the document | never. Its other pager commands do nothing either |
| after the pager or around it | at once. The page before it is not viewed |
| in the page, set off by another trigger, or by a value of `initial_state` | after the display. Both pages are viewed |

A step back from the first page does nothing, whatever its `boundary_behavior`.

## Forms

| Member | Meaning |
| --- | --- |
| `identifier` | the name of the form in reports |
| `response_type` | `nps` makes the reports of a form say `nps`, anything else or nothing `form`, whatever the type of its view is |
| `nps_identifier` | the score input of an `nps_form_controller`, reported as `score_id` |
| `submit` | `submit_event` on a form that reports. A form without it is a field of the form around it, once submitted. With no form around it, it reports as well. |
| `validation_mode.type` | `immediate` (default) or `on_demand`, see below |
| `form_enabled` | nothing. The inputs of a form stay usable until the form itself is submitted, whatever this lists. |

Fields have `required`, `on_edit`, `on_valid`, `on_error`, and mostly `attribute_name {channel, contact}`
with an `attribute_value`. A form and each of its fields have a status, as in Web SDK 2.25.2:

- A choice is `valid` or `invalid` at once. A text is `validating` for 1 s after the last keystroke, an
  email address or a phone number until the host has answered too. A text that was emptied is settled at
  once. An untouched field is `pending_validation` if it is required. A radio, score, dropdown or SMS
  input is so even if it is not.
- A form starts as `pending_validation`. A button that validates or submits makes it `validating`. The
  verdict comes 1 s later, or 1 s after the last text is settled, and only then the button goes on. It
  is `valid`, `invalid`, or `error` when a check could not be carried out.
- That second begins anew with whatever happens in the scene, as on web: a report, an outcome that runs,
  a new page, an edit in another form, or a value of the state that changes or expires. What leads to
  nothing does not count, such as another press of the same button, and neither do Escape, a press
  outside and a view that only dismisses. So a button that closes the scene within the second holds
  the answers back, unless the exit takes longer than the second. A verdict that would come when
  the exit ends or later does not come. The exit takes `transition.out.duration_milliseconds`, or 300 ms
  if the layout does not say, and an `embedded` scene has none.
- What the clock of a page does holds up an `on_demand` form, as on web: beside a story that turns more
  often than once a second it gets no verdict. It never holds up an `immediate` form, whose verdict
  comes within the usual second and changes with its answers. Web 2.25.2 calls an `immediate` form beside
  a page that turns by itself `valid` with the first edit, and leaves it so also when a required field is
  emptied again.
- A page action that still waits for its delay does not hold the answers back here. On Web 2.25.2 the
  verdict of an `on_demand` form comes only after it, so that with an action after 5 s the answers go out
  after more than 5 s, or not at all if the user closes the scene before that.
- Forms whose second ends at the same moment go out in the order of the layout, whichever button was
  pressed first, and a form inside another one before that one. The answers of such a form are then
  part of those of the form around it. Web 2.25.2 loses them if both end at once.
- With `immediate` an edit of a text makes the form `validating` too. Any other edit takes it back to
  `pending_validation`, and a button that was waiting does nothing more.
- An `immediate` form with an edited text gets its verdict after the usual second here, whatever lies on
  the page. Web 2.25.2 leaves it `validating` until a button with `form_validate` is shown or the page
  turns. So with a text inside a pager web mostly runs `on_valid` once, after the turn, and sometimes
  twice. Here it runs twice, at the verdict and at the turn.
- `on_edit` runs with every edit, `on_valid` or `on_error` of every field when its form gets a verdict.
  A `toggle` runs none of them, a `basic_toggle_layout` only `on_edit`. Of a signal the `outcomes` and
  `state_actions` run. Its `actions` and `behaviors` do nothing, as on web.
- Once there is a verdict, each page turn, forward or back, runs `on_valid` or `on_error` again for the
  inputs inside that pager, on every page up to the new one (with `branching` on the pages of the way
  taken). A pager around the form does the same. Inputs beside the pager hear nothing, nor does anyone
  after the submission or when a turn ends on the page where it began. Web 2.25.2 does this only for
  the first pager of a form, here every pager does it.
- An `on_valid` that turns the page brings the next verdict with it. In a pager that wraps, or beside a
  page that turns back, this never ends on web, or only after some 130 rounds. Here a signal that follows
  from another one runs once for each situation of the scene, so most scenes come to rest after
  one or two rounds. A few go on until 1000 steps have followed
  from one event. A chain that ends by itself runs as on web.
- `form_validation` turns a view off while an `on_demand` form is `validating` or `invalid`, and while
  an `immediate` form lacks an answer that it requires. After the submission it stays off. Where form
  controllers of one identifier differ in `validation_mode`, each view goes by that of the controller
  around it, as on web.

Email and SMS need a check by the host (`ValidateInput`), which is asked for 1 s after the last
keystroke. On `Unavailable` the field has an `error`. The next press of a button asks again, and an
`immediate` form asks by itself after 3 s, doubling up to 15 s. A verdict on older text is dropped.
The host gets the text as it was typed, without the spaces around it. Web 2.25.2 keeps them, takes such
an email address as valid and leaves it out of the result.

In a pager without `branching`, the fields of every page up to the current one count, also of pages that
a jump left out. With `branching` only the pages on the way taken count. In a pager inside a page the
fields count once the outer pager has reached that page and the inner one theirs. Web 2.25.2 counts
nothing but the pages of the first pager: it loses fields beside it, in a second pager and in a pager
inside a page.

A field that `visibility` switches off, itself or a view around it, is no part of its form until it is
switched on for the first time. After that it stays and keeps its answer. It runs `on_valid` and
`on_error` only while it is on, and once more when it comes back to a form with a verdict.

### Views of one name

Inputs, forms and pagers with one identifier share one state, as on web, and so do those without any.

- Inputs of one kind in one form are one field. All of them show its value, and the result has it once.
  Until the user answers, `required`, the attribute and the options are those of the first input, then
  those of the one that was used last. `on_edit` runs for the input that was used, `on_valid` and
  `on_error` for each input that is switched on. Inputs of different forms share nothing.
- Each SMS input of a field shows the country that was picked in it. The number is checked and registered
  with the country picked last in any of them, whichever is typed in later. Where nobody picked one it is
  the first country of the input that was typed in first.
- Without an identifier the field is called `undefined` in the state and in the result. A text input
  without one runs `on_edit`, but neither `on_valid` nor `on_error`.
- Form controllers of one identifier are one form, wherever they are. Each reports its own display, with
  its own `response_type`. There is one result with the answers of all, and a second press sends nothing.
  How the form is validated goes by the controller around the input or button that was used last. Whether
  it reports or becomes an answer of the form around it goes by the controller around the button.
- `$forms.current` is the form around a view. A view outside all forms, or in one without an identifier
  or with an empty one, hears of the form that was built first. One inside another form is built before it, and a form that was
  switched off and comes back is the last. If that has no identifier or an empty one, `$forms`
  says nothing.
- Inputs of different kinds with one identifier keep their own values. In the result one that the user
  changed counts, and one that was left alone does not replace it. Web 2.25.2 mixes the values: a text
  after a switch reads `trueabc`.
- Pagers of one identifier are one pager, wherever they are: one page index, one path, one clock, one
  history. A turn or a pause of one holds for all. Each shows its own page at that index, or nothing if
  it has fewer, and the last one of the layout that is switched on says how far they go. Each page is
  viewed and runs its `display_outcomes`, but only the one viewed last runs its `automated_actions`. There
  is one summary.
- A pager that was switched off and comes back takes its place in the layout again. Its page is viewed and
  runs its `automated_actions`, until the next turn. Web 2.25.2 does so only with as many pages as the last
  one has. Else it runs those of the last one on the first page, and none on another.
- Pagers without an identifier turn together too.
- `$pagers.current.paused` tells of one pager to all views, also to those inside another one: the one
  that was switched on first, an outer one before one inside it. It stays the first when it is switched
  off.
- A pause ends when the pager, or another one of its identifier, is switched on again, when a turn comes
  to another page, and when the page around the pager is left. One button that turns and pauses leaves no
  pause, in either order, and a turn that leads back to the same page ends none.
- Pagers of one identifier with `branching` walk one path here. Web 2.25.2 counts their pages on across
  both, and "previous" can then do nothing.
- Pagers of one identifier can differ in length. If the longer one was at a page that the shorter one
  lacks, is switched off, and comes back after the shorter one turned back, its page is viewed and runs
  its `automated_actions` here. Web 2.25.2 views it without them.
- Where several pagers of one identifier are completed and a turn comes to their last page or leaves
  it, the `page_history` of a page view names also the pages that were viewed in the same moment, and its
  `viewed_count` counts them. In all other turns both go by those before it, as on web.
  Where the verdicts of a form turn one pager in a circle, a `viewed_count` can be one higher than on web.
- Where a pager lies on a page of another one of its identifier, a turn that leaves that page takes the
  inner one away, and only the outer one reports a view. Web 2.25.2 reports the next page of the inner
  one too. It can also go on with the `automated_actions` of a pager whose page the user has left.
- Inputs outside every form share nothing. On web a text input or a switch there fails when it is used.
- Web 2.25.2 can stay `validating` for good when form controllers of one identifier have different
  `validation_mode`s. Here such a form gets its verdict.

Submitting emits, in this order where present, the form result report, `SetAttributes` and
`RegisterChannels`. The report has the `valid` fields. One that was left empty is in it as `""` or
`[]`, but an email address or a phone number is left out. A text goes out as it was typed, also as an
attribute, and spaces alone count as an answer. `email_registration` and
`locales[].registration` say how to register; `registration_overrides.email[]` can change that by state.
A valid form without any answer is submitted too, one without any field is not.

A form inside another one has its own status, at any depth. Submitting one leaves the others as they
are, so a form with its own `submit` sends its answers before the form around it or after. The answers of
a child form are lost when the form around it goes out first, as on the web. A form whose only field is
a child form that was not submitted waits for it. Web 2.25.2 sends an empty result.

A `dropdown_input` holds one choice. Its `options` are a list, the name of a preset,
`{"type": "preset", "preset"}`, or `{"options"}` with or without a `type`. `selection_mode` is not
read. A dropdown that is not required starts with an entry that takes the answer back
(`OptionCleared`). A cleared dropdown is reported as `single_choice` with the value `""`.

A text input of type `text`, `text_multiline` or `number` inside a form may have `ai_inference`
`{prompt, output_schema, additional_context?, subject_hints?}`. It does nothing until the host sends
`TextInferenceChanged`, because Web SDK 2.25.2 does not read the key. After that the scene emits `InferFromText`
2 s after the last keystroke, or at once when a button waits, and the host answers with
`TextInferred`. The field then has `status.ai` in state, `{"status": "complete", "result"}` or
`{"status": "failed"}`, and the form result has `ai_inference` beside the value of the field,
`{"result": "success", "output"}` with only the parts of the output whose schema says
`"x-ua-report-property": true` (no `output` when there is none), or `{"result": "failed"}`. An output
that does not fit the schema counts as failed. Only a real answer is kept for its text. While the
host says that the model cannot be used, the field is `failed` at once and the form does not wait.

### Odd identifiers

Web SDK 2.25.2 was measured with an empty `identifier`, null, a number, a switch and none.

| Identifier | Name in reports and answers | In the context of other reports, in `$forms` |
| --- | --- | --- |
| a text | the text | yes |
| `""` | the empty text | a page or an input is, a pager or a form is not |
| null | `null` | the same |
| `5` or `true` | `5` or `true` | yes |
| none | see below | a pager, a page or a form is not |

- A form without one reports its display without a `form_identifier`, and its result as `undefined`. An
  input without one answers as `undefined`.
- A pager without one has no page views, no completion and no summary.
- A page without one, in a pager that has one, runs its `display_outcomes`, but is not viewed, is not in
  the history and is no part of the context. The page before it stays there, and its `display_time` runs
  on. Whoever turns back to that page does not view it again. A pager that is completed on a page without
  an identifier says so at the next one that has one, or never.
- Only the first page runs its `automated_actions` when the pager or the page has none, each time it is
  shown. A page that is not viewed again runs them only if it is the first.

Different from web:

- Web sends a page or a pager named null, `5` or `true` as such a value. Here it is a text. So is an
  object, `{"a":1}`, which web calls `[object Object]` in the summary of a pager.
- Something with the identifier `"undefined"` counts as without one. On web it is a name.
- "Next" on web never leaves a page whose neighbour has the same identifier, or none like itself. Here
  it does.
- A child form in a form named `""` or null reports a display of its own on web, and none here.

## Reports

`SceneEffect::Report` carries a `Report` (`event_type()`, `body()`) and a `LayoutContext`
(`to_json()`). The event envelope is made elsewhere. Times are strings of seconds with three decimals.

| Event | Body |
| --- | --- |
| `in_app_display` | `{}` |
| `in_app_resolution` | `{"resolution": {"type": "user_dismissed", "display_time": "1.200"}}`. Older messages also have `button_click` with a `button_id`, `message_click` and `timed_out` |
| `in_app_button_tap`, `in_app_gesture`, `in_app_page_action` | `button_identifier`, `gesture_identifier`, `action_identifier`, each with an optional `reporting_metadata`. The tap of a button with a form outcome has none, as on web |
| `in_app_page_view` | `pager_identifier`, `page_identifier`, `page_index`, `page_count`, `viewed_count`, `completed`, `page_history[]` with the pages before this one, as in `viewed_pages` |
| `in_app_page_swipe` | `pager_identifier`, `from_page_index`, `from_page_identifier`, `to_page_index`, `to_page_identifier` |
| `in_app_pager_completed` | `pager_identifier`, `page_identifier`, `page_index`, `page_count` |
| `in_app_pager_summary` | `pager_identifier`, `viewed_pages[] {page_identifier, page_index, display_time}` |
| `in_app_form_display` | `form_identifier` unless the form has none, `form_type` (`nps` if that is the `response_type`, else `form`), `form_response_type` as the layout has it |
| `in_app_form_result` | `{"forms": {"survey": {"type": "form", "response_type": "user_feedback", "children": {}}}}`, or `"type": "nps", "response_type": "nps", "score_id": "rating"` |

As on web, a form with another `response_type`, or with none, is reported under `user_feedback`. A
form with the `response_type` `nps` that names no score is submitted without this event.

A form child is `{"type", "value"}` with type `text_input`, `email_input`, `sms_input`, `score`,
`toggle`, `single_choice` (radio and dropdown) or `multiple_choice`. A nested form has the shape of a
form with the `response_type` of its layout. It is of the type `nps` with a `score_id` if it names a score.
A text with `redact_input` is `{"type": "text_input", "value": "REDACTED", "is_redacted": true}`,
also when it is empty.
An email or SMS child whose address the form registers also has `registration`. It holds the options
that go into `RegisterChannels`, which are the `email_registration` after the overrides of the form
or the `registration` of the chosen country. Web 2.25.2 and Android add it too. Web leaves it out for
the inputs of a nested form, whose addresses it does not register. This registers them, as Android
does, and reports them with it. View state never has `registration` or `ai_inference`.

The first reports of a scene come in a fixed order, and all of them know the pager. With several
pages: the page view, which does not know the form yet, page actions without a delay, the display of
the form, the display of the scene. Web 2.25.2 now and then swaps the last two. With one page: the completion
of the pager, the display of the form, the display of the scene, the page view. Whenever a page view
completes a pager, the completion goes out first and the view after everything else of that moment.
This also holds when the page's own state actions satisfy `pager_completions[]`. Web 2.25.2 does the
same.

Events of one moment can come in another order than on web, where it is not always the same either.
Seen on Web 2.25.2:
- A trigger that turns the page at open: the view of the second page can come before the display of the
  scene. Here it comes after it.
- A trigger that dismisses and sets another one off: the actions of the second can run before the rest
  of the first. Here each list of outcomes runs to its end first.
- A button whose step goes past the last page and so closes the scene: the tap can come after the
  resolution and the summary. Here it comes first.

However a scene ends, by a button that
dismisses or cancels, a step past the last page, Escape, a press outside or the timeout of a banner, it
resolves as `user_dismissed` without a `button_id`, followed by a summary for each pager. Web 2.25.2
does the same.

The first page of a pager inside a page is viewed when the user gets to it, and only then has the pager
a summary. Web 2.25.2 reports both when the scene opens, also for a page that nobody saw.

A form reports its display when it has its first field, on whatever page. One inside another form
goes first. A form that was switched off itself reports it again when it comes back. A form without any
field never does.

The context has `pager {identifier, page_identifier, page_index, completed, count, page_history[]}`
and `form {identifier, submitted, type, response_type}`. The pager is the one whose page was viewed
last, also for a tap inside another one, as on web. The form is the one that was displayed or
handed in last, also for a tap inside another one, as on web. The button of a tap is only in
`LayoutContext::button_identifier`, because web does not send it.

## Content that loads later

`async_view_controller` shows its `placeholder` until the content arrives. The answer is a view, or
`{"type": "async_response", "view": {}, "references": {"colors": {}}}`, whose colours add to those of the
layout. `auth` is `app`, `channel` or `contact`. Web waits 60 s, and tries again only after a server
error with a 5xx code: up to 3 times, after 1 s doubled each time and at most 10 s, unless
`retry` says otherwise. When the host cannot supply the credentials, answer
`AsyncViewError::Client`, and also for an empty address, which stands for a `request` without a usable `url`.
The content of a page is asked for as soon as the page is built, which is while the page before it still
shows, as on web. Triggers in the content count in the order of the message like all others.
When several contents arrive in the same instant and their triggers wait for the same state, the scene
can end in another state than on web.
Web stops waiting for an answer or for the next try when the view is hidden, and asks anew when it shows again.
Here the request and the tries go on, and the content that shows in the end is the same.
Content of an unknown type leaves the place empty. Content with a view that cannot be read takes the
scene away when that view would show, as on web.

## Label markdown

`label.markdown.disabled` switches it off. Inline marks only: `**bold**` or `__bold__`, `*italic*` or
`_italic_`, `~~struck~~`, `==highlight==`, `^^super^^`, `,{sub},`, `[text]{color:name}`, `[text](address)`
and bare `http(s)://`, `www.` and e-mail addresses (these go to `mailto:`). Headings, lists, code, HTML
and entities are plain text, as in the web SDK. Links go to http, https, mailto, tel, sms and relative addresses; one with another
scheme shows as text, and one without words shows nothing. `markdown.appearance` styles links (`anchor`)
and highlights (`highlight`). A link without a colour is #0000EE, and #FF0000 while it is pressed, and
only `styles` gives it a line. iOS draws a highlight without a colour in rgb(255, 214, 10) at 30
percent. A style colour names an entry of `references.colors`; an unknown name keeps the label's colour. A tab
at the start of a line counts as four spaces. One after a space there does too, one after a word does not.

An address is read up to 4096 bytes, with its title. A longer one is no link. At most 32 marks can
be open at once, not counting emphasis; the oldest then becomes text.

## Older message formats

`display_type` and `display` of a message. The web SDK 2.25.2 draws only `layout` itself; the facts here
are from the mobile SDKs.

| Type | `display` |
| --- | --- |
| `layout` | `{"layout": document}` |
| `banner` | `heading`, `body`, `media`, `buttons` (2 at most), `button_layout`, `template` (`media_left`, `media_right`), `placement` (`top`, `bottom`), `duration` in seconds, `background_color`, `dismiss_button_color`, `border_radius`, `actions` |
| `modal` | `heading`, `body`, `media`, `footer`, `buttons`, `button_layout`, `template` (`header_media_body`, `media_header_body`, `header_body_media`), colours, `border_radius`, `allow_fullscreen_display` |
| `fullscreen` | as `modal` without the last two |
| `html` | `url`, `width`, `height`, `aspect_lock`, `require_connectivity`, colours, `border_radius`, `allow_fullscreen_display`, `force_fullscreen_display` |
| `custom` | anything |

- Text: `text`, `color`, `size`, `alignment` (`left`, `center`, `right`), `style` (`bold`, `italic`,
  `underline`), `font_family`. Colours are `#RRGGBB` or `#AARRGGBB`.
- Button: `id` (1 to 100 characters), `label` (a text), `behavior` (`dismiss`, `cancel`), `actions`,
  `background_color`, `border_color`, `border_radius`.
- Media: `url`, `type` (`image`, `video`, `youtube`, `vimeo`), `description`.
- `button_layout`: `stacked` (default), `joined`, `separate`.

Without a heading and a body the message is an error, as is a banner with three buttons or an HTML
message without an address. A broken button or media is dropped alone.

`into_layout` builds the equivalent scene for all but `custom`. Its measures follow the default themes
of the mobile SDKs. What stays different from a scene is in `AirshipLayout::legacy`: a click on a banner
with `actions` closes it as `message_click` and runs them (`is_message_tappable`, `MessageTapped`), and
button taps have no event of their own. The close control resolves as `user_dismissed`. Over a picture or
a web page its icon gets a round plate that contrasts with it, which the mobile SDKs do not draw.
`require_connectivity` is on `legacy::Html` only, for whoever prepares the message.

Choices where the mobile SDKs differ: white background and a duration of 15 s, both as on Android.
iOS has no default duration and a black modal. Media in a card reaches both side edges.

## Deviations and limits

- A view inside 31 others is the deepest that is read (`View::MAX_DEPTH`). What is below it counts
  as a view this version cannot show, so that no layout can use up the stack. Web has no such limit and
  shows columns that are 33 deep. Here 32 views in each other take up to 809 KB in a debug build, and the main
  thread of Windows has 1 MB. The deepest sample has 18 views on top of each other. The views around an async view count for its content too.
- A page identifier can be a number. One beyond 2^53 is reported with all its digits. Web rounds it.
- Text is drawn in any size. Edge draws none larger than 10000 px.
- Forms differ from Web SDK 2.25.2 where it loses an answer or takes a wrong one:
  - A form goes out once, also when two different buttons submit it while it is being checked. Web
    sends the same result twice.
  - The attribute of an answer that was taken back is not set.
  - A phone number is checked in an `immediate` form too, and a wrong one holds the form back. Web asks
    for no check there and sends the number as typed, also one that is too short for its country. The
    checked number is the one that is reported.
  - A check that failed is repeated: by itself in an `immediate` form, at the next press on the button
    in an `on_demand` form. On web such a form can no longer be sent.
  - An email address is reported without the blanks around it. Web takes one with blanks as valid and
    leaves it out of the result.
  - Fields beside a pager, in a second pager and in a pager inside a page count, each once every pager
    around it has reached its page. Web counts only those directly on the pages of the outermost first
    pager, and leaves the others out of the result.
  - A submitted child form keeps its answers when the user goes back.
  - A text that two pages share is in the result, whichever page the user hands the form in from. Web
    leaves it out after the user filled in both and went back to the first.
- Not supported: subscription list controllers, orientation lock, markdown links around email
  addresses without `mailto:`.

Unconfirmed: how web reports the accessibility actions of a page (here they run without a report);
whether web reads `![text](address)` as an image (here it is a link after an exclamation mark);
`AsyncViewError` handling of redirects; whether Airship keeps a form result with `ai_inference` that
comes from a web channel (the Android SDK sends the key, Web SDK 2.25.2 never does, and the mock server
of this workspace refuses it).
