# Scene parity tools

These tools show an in-app scene in a real GPUI window and compare it with what the Airship Web SDK draws.

- `scene_shot` draws a scene in a window of 480x640 pixels and takes pictures of it. Each picture comes with a tree, which lists the labels, buttons, images and boxes of the scene with their places, sizes and colours.
- `run_all.py` runs `scene_shot` over many scene files and puts the pictures on contact sheets.
- `compare.py` compares two pictures pixel by pixel.
- `treediff.py` compares two trees node by node.

`scene_shot` is an example program of the crate `airship-gpui`, in `crates/airship-gpui/examples/scene_shot`. The Web SDK's half of a comparison comes from `drive.mjs`, one of the [Web SDK reference tools](../web-reference/README.md). Both programs run the same flow files.

## What you need

- Windows with a desktop session. `scene_shot` asks Windows UI Automation for the place of each node, through a PowerShell script. It has not been run on another system.
- Python 3 with Pillow, for the Python tools and their tests. They were run with Python 3.12 and Pillow 12.1.
- For a comparison with the Web SDK, what the [Web SDK reference tools](../web-reference/README.md) need.

`scene_shot` opens a small window at the bottom right of the main display and closes it when the run ends. The window does not take the keyboard focus, and the mouse pointer stays where it is. Other windows may cover it, because the picture comes from the renderer and not from the screen. A run opens no link and leaves the clipboard as it is.

Run the commands below in Git Bash, from the root of the repository. They write into `target`, which git ignores.

## Draw a scene

Give `scene_shot` a scene file and a folder for its output:

```sh
cargo run -p airship-gpui --example scene_shot -- \
	--scene crates/airship-layout/tests/fixtures/scenes/modal.json \
	--out target/scene-parity/modal/gpui
```

The folder then holds the picture `open.png`, the tree `tree-open.json` and the record of the run, `result.json`. This run uses neither the SDK nor a server. It loads the images of the scene from the addresses in its file.

## Act on a scene before the picture

Without `--flow`, `scene_shot` waits for the scene and its images and takes one picture. To do something first, write the steps into a flow file. This one drags a pager to its second page:

```json
{
	"name": "second-page",
	"steps": [
		{ "op": "wait_for", "what": "scene", "required": true },
		{ "op": "wait", "ms": 500 },
		{ "op": "drag", "from": [400, 320], "to": [80, 320], "hold_ms": 0 },
		{ "op": "wait", "ms": 1000 },
		{ "op": "shot", "name": "second-page" }
	]
}
```

Save it as `target/second-page.json` and name it with `--flow`:

```sh
cargo run -p airship-gpui --example scene_shot -- \
	--scene crates/airship-layout/tests/fixtures/messages/modal-pager-accessibility-actions.json \
	--flow target/second-page.json --out target/scene-parity/second-page
```

The section [Flow files](#flow-files) lists every step.

## Compare a scene with the Web SDK

Both SDKs get the scene from the mock server here, as an app gets it from Airship.

1. Start the mock server with the scene. It prints its address, its app key and its token. The key and the token are fixed, made-up values.

	```sh
	cargo run -p airship-mock-server -- --port 8400 \
		--scene crates/airship-layout/tests/fixtures/scenes/modal.json
	```

2. Open a second terminal and set the values that the flow file asks for:

	```sh
	export AIRSHIP_SITE=http://127.0.0.1:8400
	export AIRSHIP_APP_KEY=mockAppKey000000000000 AIRSHIP_TOKEN=mock-app-token
	```

3. Run the same flow in both programs:

	```sh
	RUN=target/scene-parity/modal
	cargo run -p airship-gpui --example scene_shot -- --mock $AIRSHIP_SITE \
		--flow tools/scene-parity/scene-flow.json \
		--styles-from crates/airship-layout/tests/fixtures/scenes/modal.json --out $RUN/gpui
	node tools/web-reference/drive.mjs --strict --mock $AIRSHIP_SITE --font "Segoe UI,16" \
		--flow tools/scene-parity/scene-flow.json --out $RUN/web
	```

	`--font` matters for a text that names no font. Without it `drive.mjs` draws such a text in the browser's own font, Times New Roman 16 on Windows, and `scene_shot` in Segoe UI 16. In the fixture `dropdown-survey.json` this alone made `compare.py` name seven texts that both SDKs draw alike.

4. Compare the pictures and the trees:

	```sh
	python tools/scene-parity/compare.py $RUN/web/open.png $RUN/gpui/open.png --out $RUN/compare \
		--reference-tree $RUN/web/tree-open.json --candidate-tree $RUN/gpui/tree-open.json \
		--max-other-share 0.01 --max-ink-distance 32
	python tools/scene-parity/treediff.py $RUN/web/tree-open.json $RUN/gpui/tree-open.json \
		--out $RUN/treediff.json
	```

5. Look into `target/scene-parity/modal`. There `compare/sheet.png` shows the Web SDK's picture, the picture of `scene_shot` and their difference side by side. `treediff.json` lists the places, sizes and colours that differ.

6. Stop the mock server with Ctrl+C.

Two text engines draw a letter with different pixels, so two pictures with text never match. `compare.py` counts the text and the rest apart when it has a tree. With `--max-other-share 0.01` it ends with exit code 1 when more than one percent of the pixels outside the text differ. With `--max-ink-distance 32` it does so when the letters of a text have another colour in the two pictures, or only one picture has them. The rectangle of a text is judged by the trees, and its letters by `compare.py`.

With any limit, `compare.py` also ends with 1 when an icon is another drawing, lies more than 1.5 pixels off or is in one picture only, and when a frame or a line at a control or a text is in one picture only. The Web SDK draws a black focus ring around the first control of a scene that opens, and a blue line around a scroll area that comes first. `scene_shot` draws both too. If only one picture has such a mark, the printed lines name the control or the area, and also the texts and icons that the line runs through. `treediff.py` leaves these two marks to `compare.py`. It says `1 focus ring in both, whose look compare.py judges`, or `1 focus ring only in the reference, which compare.py judges`. With the second line a scene that differs in nothing else ends with 1 in `compare.py` and with `same` in `treediff.py`. Any other ring or frame that only one side has is a difference in both trees, also when its colour is too pale for `compare.py`.

With any limit and a tree, `compare.py` also ends with 1 when an image, a checkbox, a radio button or a toggle shows something else in more than 2 percent of its own pixels. The whole picture is so large that a missing check mark does not show in its share. The line names the control and the share. The words over a picture do not count. In equal scenes that share was 0 for controls and at most 0.4 percent for images, also for a photo that was made eight times smaller. A missing check mark of 14 pixels in a box of 24 gave 8.7 percent or more, another picture 69 percent or more. A share says little about a large control, such as a card that is a toggle. So a piece of 5 by 5 pixels in a control is judged by its own size too, as a mark without a node is. With `--max-ink-distance`, the flat colours of a toggle, which are those of its ground, its track and its thumb, may be at most 4 off. A colour is flat when it covers more than 5 percent of the toggle. The check mark or the dot in a checkbox or a radio button is judged as an icon is, and the outline around it on its own.

An outline that is smaller than the rectangle of its control often lies between the pixels, and the two programs draw its soft edge in slightly different ways. So `compare.py` finds the outline in both pictures and judges what lies inside it apart from its edge. It ends with 1 when the outline is more than 1.75 pixels larger or smaller, when it lies more than 0.75 pixels off, when its line is more than 0.4 pixels thicker or thinner, when a colour is more than 4 off, or when something else is inside. Equal outlines were at most 1.51 pixels larger or smaller, 0.51 off and 0.24 thicker or thinner. That was measured with 28 scenes that both programs drew alike. They had checkboxes and radio buttons of 16, 20, 24, 32 and 40 pixels, chosen and not, dark and light, with outlines of 0.5 to 1 of the control. None of them was told. In 56 more scenes the mark was missing, smaller, of another colour or another drawing, or the outline had another colour. All of them were told. Those numbers hold for the outlines that the next paragraph does not judge.

Checkboxes, radio buttons, the cells of a score and the dots of a pager are judged as a whole first. `compare.py` looks for the outline, the corners, the line, the fill and the dot whose soft drawing comes closest to all pixels of the control, in each picture. So an outline between the pixels and one on whole pixels give the same numbers. It ends with 1 when the size is more than 0.9 pixels apart, the place more than 0.5, the corners more than 1.05, the line more than 0.5 or a colour more than 4, and when only one has a dot, or one has a round dot and the other a square one. Three limits are wider. The size may be 1.4 apart when the lines differ by more than 0.3, because a soft edge is explained by a thin line as well as by a larger outline without one. The cells of a score may be 1.25 apart in size and 1 in place. The colour of a line may be 7 off, and 8 more for each pixel by which the lines differ. Two lines thinner than 1.25 pixels are held against each other by their contrast times their thickness. Another line, colour or dot also has to explain the pixels clearly worse than the own one does. What no such drawing explains is the mark. Two marks are held against each other as whole soft pictures, at the shift under two pixels at which they agree best. That tells another colour and another drawing of the mark, such as a cross, also in a control with less than 8 pixels inside. A control that no such drawing explains is judged by its pixels, as the other paragraphs say.

Some differences of small controls stay within what equal ones show, and are not told:

- An outline that is 0.8 pixels larger or smaller, or 1.3 when its line is another too.
- A corner that is a pixel rounder or less round. Equal ones were up to 1.01 pixels apart.
- A corner of half the control instead of the usual one in a checkbox of 11 pixels. The two are 0.6 pixels apart.
- The line of a chosen checkbox in its usual colours. It has the colour of the fill, so another thickness does not show.
- A check mark that is a little thinner, smaller or moved by less than two pixels. Its strongest pixel is 26 to 50 off, and equal marks reach 56. Of 107 marks in unseen scenes that were 10 or 20 percent smaller or 20 percent larger, 41 were told.

Some equal controls are still told. The limits were fitted on 59 scenes with 12 random controls each, of 14 to 40 pixels with lines of 1 to 3. In 80 more scenes of this kind, which had no part in the fit, 34 of the 936 controls that have a look were named, and none of the 607 cells of scores. Most were named for a mark, the colour of a line or the size. Some of these differences are real: a cross of about 10 pixels can be paler in the Web SDK's picture, because it lies between the pixels there. `compare.py` as a whole ended with 1 in 47 of the 80 scenes, also for lines and letters in the numbers of a score. So look at the pictures before you call such a line a fault.

In three of the unseen scenes one property of all controls was changed at a time. An outline 1.5 pixels smaller or 1 pixel larger was told in 68 of 70 controls, and one moved by half a pixel in all 34. A line whose colour was 48 off was told in 35 of 36, 24 off in 32 and 12 off in 19. A fill 12 off was told in 30 of 36, a line that was a pixel thicker in 21 of 36 and one that was a pixel thinner in 24 of 33. A missing mark was told in 24 of 36 and another drawing in 20 of 35, and corners 3 pixels rounder in 14 of 36. What was not told is often not there to see: a control has no mark until it is chosen, and the line of a chosen checkbox can have the colour of its fill.

A line of one pixel that lies between the pixels is drawn as two paler ones, and a grey line between a dark page and a white control looks like the soft edge of that control. For these `compare.py` looks for the thickness and the colour that explain the pixels of both pictures. In drawings of 16 to 40 pixels, a grey line of 1.6 or 2 pixels on a dark page was told in all 80 cases when it was missing, and one of 2 pixels in all 40 when it was lighter. A line of two pixels that was 10 off in its colour was told on white and on #F4F6F8. Some differences are not told, because the pixels are the same: a missing line of one pixel, or one of another colour, between a dark page and a white control, a line of 1.6 pixels between the pixels against a lighter one of 2, and a line of one pixel against a paler one of two. A frame of one pixel around a button or another control without a look of this kind is not judged this way. When it lies between the pixels in one picture only, its colour is told as different.

The digits of a number score are judged as the letters of a text are, with the limits below. A digit is so small that another size changes little of its ink. So `compare.py` also ends with 1 when the digits are more than 0.12 pixels wider or more than 0.6 narrower, each. The Web SDK draws them bolder on a dark ground, so equal ones may be narrower. That was measured with 646 numbers that both programs drew alike, from 11 to 20 pixels, in four fonts that both have, dark and light: they were at most 0.05 pixels wider and 0.5 narrower, and none was told. The line of a round cell does not count for its digits. In 59 more scenes with a score of 5 to 11 numbers each, many in cells with an outline of 1 or 2 pixels, no digit was told as wider or narrower. In one of them, nine numbers were told as another shape, with 17 to 21 percent of their ink elsewhere. In 80 scenes the digits had another size, colour or number, or only the chosen one did. All of them were told. When a single "1" is a pixel larger or smaller, that may stay below the limits. The limit of 0.12 holds for letters that are smoothed in the same way. Two pictures of the Web SDK, one of them with `--disable-lcd-text`, had digits 0.18 to 0.24 pixels wider, and these are told.

With any limit and a tree, `compare.py` also ends with 1 when the letters of a text lie more than 2 pixels off, or have another shape because they are bold, italic or of another font. They have another shape when more than 15 percent of their ink lies elsewhere in the other picture. That was measured with 95 texts that the Web SDK and `scene_shot` drew alike, in labels and on dark and light buttons, from 13 to 28 pixels and in three fonts. They lay at most 1 pixel off, with at most 12 percent of the ink elsewhere. The same words in bold or italic gave 17 percent or more, in all of 101 texts.

`compare.py` judges each word of a text on its own too, because one word of a long label is too little of it to show in the whole. It reports the worst word with its place. A word has another shape when more than 17 percent of its ink lies elsewhere, and `--max-ink-distance` holds for its colour. In 645 words that the Web SDK and `scene_shot` drew alike none was told: at most 16.8 percent of the ink lay elsewhere, and the ink was at most 17 off. Then one word at a time was changed in 287 places. A missing word was told in all of them, and a colour 40 off or more in 756 of 757 trials. A bold word was told in 79 percent, an italic one in 82 percent.

With `--max-ink-distance` and a tree, `compare.py` also ends with 1 when a mark that has no node is in one picture only or has another colour, such as a dot on the ground or the thumb of a scroll bar. The line gives its place and size. A mark is told from 5 by 5 pixels on. In 40 pairs of pictures of the Web SDK and `scene_shot` it named only the button of two scenes, which stood at another height because a text broke its lines at another word.

The limit of 32 was measured with 150 texts that the Web SDK and `scene_shot` painted in the same colour, dark on light and light on dark, in labels and buttons and in three fonts, and with 11 scenes of the fixtures. The ink was at most 17 off in labels and buttons, and 24 in a dropdown when the arrow was still taken for a part of its words. `scene_shot` smooths its letters in thirds of a pixel, which gives them coloured edges. `compare.py` takes the hue from three pixels of a row together, where these edges cancel out. Letters whose real colour was 40 off in one channel were over the limit in 73 of 75 texts, and 30 and 31 off in the other two. With 60 they were 49 off or more in all 75.

## Draw many scenes

```sh
python tools/scene-parity/run_all.py --out target/scene-parity/all --image-cache target/scene-images \
	crates/airship-layout/tests/fixtures/messages crates/airship-layout/tests/fixtures/scenes
```

Each scene gets the folder `target/scene-parity/all/<name>/gpui`. The contact sheets `sheet-1.png`, `sheet-2.png` and so on show every picture with the name of its scene, and `run_all.json` says how each run went. The four `html-*` messages are web pages, which `scene_shot` cannot draw, so this command ends with exit code 1 and names them.

The page around a scene gives it the font of every text that names none, and the look of the focus ring around its `<button>` elements, which are the image buttons and the toggles. Both programs take the font as `--font "Segoe UI,16"`. When `drive.mjs` runs with a `--host-css` that sets them, give `run_all.py` or `scene_shot` the same values. For `body { font: 15px "Segoe UI" }` and `button:focus-visible { outline: 2px solid #5b5bd6; outline-offset: 2px }` they are `--font "Segoe UI,15" --button-ring "2,#5b5bd6,2"`.

An embedded scene shows only in a place of the app. To compare one, give `scene_shot --mock` and `drive.mjs` the same place, for example `--embedded "pager 100pct x 200pt,480x300"`. The part before the last comma is the `embedded_id` of the scene file. `run_all.py --mock` takes the option too, and gives every window this place.

The Web SDK does not show a message when a picture in it cannot be loaded. To compare such a scene, name a picture for its address with `--picture "https://pictures.example/harbor.png=harbor.png"`, and give `drive.mjs` the same option. `scene_shot`, `run_all.py` and `drive.mjs` answer exactly this address, with its query, from the file, and nothing else changes: any other picture that is missing stays missing. The address ends at the last `=`, so the name of the file cannot hold one. The file is a PNG, a JPEG, a GIF or a WebP. `result.json` lists the file under `pictures` with `asked`, the number of requests it answered. A 0 there means that the scene asked for another address. An address of the mock server is always answered by the mock server. A run with `--picture` puts nothing into the `--image-cache`.

To run each scene through the whole SDK, add `--mock` and leave out `--image-cache`. Every scene then has a mock server of its own, and its folder also gets `requests.jsonl`, the record of that server. As with `drive.mjs`, no other server is asked. A picture at another address, or behind a redirect to one, stays missing unless `--picture` names a file for it, and the SDK then does not show the message. `result.json` lists each such request under `fetched` with `ok` false.

## Exit codes

| Program | 0 | 1 | 2 |
| --- | --- | --- | --- |
| `scene_shot` | every step went well, and the SDK sent what it had queued | a step failed, or the SDK did not send everything. A `shot` fails when a scene is on screen and shows nothing: no node but a shade, or boxes without a fill, is on show | the run did not start, and there is no `result.json` |
| `run_all.py` | every scene ended with 0 | at least one scene did not, a picture has one flat colour while its tree has nodes, or a picture and its tree are not of one moment | nothing ran |
| `compare.py` | no limit was exceeded | a limit was exceeded, or the sizes differ | the pictures could not be compared: one of them has one flat colour, or a limit was given and nothing tells a text or an icon from the picture under it, which the printed line names. Or an input cannot be read, and nothing was written |
| `treediff.py` | the trees say the same | the trees differ | the trees could not be compared: one of them shows nothing of a scene, only a shade, boxes without a fill, or no visible node. Or a tree cannot be read, and there is no report |

A run that ends with 1 says why on stderr. `scene_shot` names each step that failed, with the name of the shot, and `run_all.py` puts the name of the scene before it.

Without a limit, `compare.py` judges nothing and ends with 0. The 2 of `compare.py` and `treediff.py` is never a pass. When the scene did not come up on either side, the two pictures and the two trees are equal and say nothing about the scene.

## `scene_shot` reference

### Options

```
usage: scene_shot (--scene FILE | --mock URL --flow FILE) --out DIR [options]

  --scene FILE        draw this scene file, without the SDK and without a server
  --mock URL          start the SDK against the mock server at URL, which is on this computer;
                      the flow triggers the scene
  --flow FILE         the steps to run (--scene alone: one shot "open" when the images are in)
  --out DIR           where the pictures, the trees and result.json go
  --viewport WxH      the size of the window in pixels at scale 1 (480x640)
  --background RGB    the colour behind the scene (#1f2329)
  --color-scheme NAME light or dark (light)
  --button-ring WIDTH,RGB,OFFSET
                      the focus ring of buttons, as outline and outline-offset of a page (2,#5b5bd6,2)
  --font FAMILY,SIZE  the font around the scene, as the body of a page sets it
  --embedded ID,WxH   with --mock: a place of this size in the top left corner of the window,
                      where the SDK shows the embedded scenes of this embedded id
  --picture URL=FILE  answer this address with the picture in FILE (may be repeated)
  --image-cache DIR   keep downloaded images here and use them again (--scene only)
  --styles-from FILE  with --mock: the scene file the mock serves, for `declared` in trees
  --hide-urls         write only the scheme of an address into result.json
  --uia-helper FILE   the script that reads the geometry (tools/scene-parity/uia_tree.ps1)
```

`scene_shot` prints this text when an option is wrong or missing.

A scene file is a message with `display_type` and `display`, or a layout with `presentation` and `view`. It may also be an object that holds a message as `in_app_message.message` or a layout as `layout`.

### Flow files

A flow file says what the app does, step by step. `scene-flow.json` in this folder is the one that the comparison above uses. This shorter one shows every part:

```json
{
	"name": "welcome",
	"config": {
		"app_key": "${AIRSHIP_APP_KEY}",
		"token": "${AIRSHIP_TOKEN}",
		"site": "${AIRSHIP_SITE}",
		"app_version": "1.0.0",
		"enabled_features": ["in_app_automation", "contacts", "analytics"],
		"in_app_automation": { "enabled": true, "start_paused": false }
	},
	"steps": [
		{ "op": "create" },
		{ "op": "event", "name": "show_scene" },
		{ "op": "wait_for", "what": "scene", "required": true },
		{ "op": "shot", "name": "open" }
	]
}
```

- `${NAME}` stands for the environment variable `NAME`. The run does not start when one is missing.
- `config` is the configuration of the SDK. A `--mock` run needs it. A `--scene` run ignores it and does not ask for its variables.
- `site` is the address of the mock server that `--mock` names.
- `app_version`, `enabled_features` and `in_app_automation` may be left out. Every feature is then on, and in-app automation is on and not paused.
- The features are `push`, `in_app_automation`, `tags_and_attributes`, `contacts`, `feature_flags` and `analytics`. `all` stands for every one of them. Neither SDK shows a scene unless both `in_app_automation` and `contacts` are on.
- A step that fails does not stop the run unless it has `"required": true`. `create` is always required.
- An unknown op keeps the run from starting, and so does an unknown member of a step or of `config`.

These steps ask something of the SDK. A `--scene` run has no SDK and skips them.

| Op | Members | What it does |
| --- | --- | --- |
| `create` | | starts the SDK and waits for its channel |
| `privacy.enable`, `privacy.disable` | `features` | turns features on or off |
| `data_collection` | `enabled` | turns data collection on or off |
| `contact.identify` | `id` | names the contact |
| `contact.reset` | | makes the contact anonymous again |
| `contact.attributes` | `set`, `remove` | sets attributes from an object, whose values are texts or numbers, and removes those in a list of names |
| `locale.set` | `language`, `country` | overrides the locale. `country` may be left out |
| `channel.tags` | `group`, `set`, `add`, `remove` | changes the tags of a group. Each of the last three is a list and may be left out |
| `channel.id` | `save_as` | keeps the channel id under that name in `saved` of `result.json` |
| `iaa.paused` | `value` | pauses in-app automation with `true` and resumes it with `false` |
| `iaa.display_delegate` | `ready` | sets a display delegate that answers `ready` for every message |
| `screen` | `name` | reports a screen |
| `event` | `name`, `value`, `properties` | sends a custom event. The number `value` and the object `properties` may be left out |

These steps are done in the window.

| Op | Members and their defaults | What it does |
| --- | --- | --- |
| `wait` | `ms` | waits |
| `wait_for` | `what`, `timeout_ms` 10000 | waits for `scene`, `no_scene` or `idle` |
| `shot` | `name` | writes `<name>.png` and `tree-<name>.json` |
| `click` | `text`, `index` 0 | clicks the middle of the element with that text |
| `click` | `at` | clicks a point |
| `drag` | `from`, `to`, `steps` 20, `step_ms` 20, `hold_ms` 400 | presses the left button at `from`, moves to `to` in equal parts, rests there and releases |
| `drag` | `points`, `hold_ms` 0 | drags along a list of `[x, y, ms]` |
| `wheel` | `at`, `dx` 0, `dy` 120 | turns the wheel once over a point |
| `type` | `label`, `text` | clicks the text input with that name or placeholder, or the only one there is, and types the text |
| `key` | `key` | presses `Escape`, `Enter`, `Tab`, `ArrowLeft`, `ArrowRight` or `Space` and lets it go. A button with the focus is pressed by the release |

- A point is `[x, y]` in pixels from the top left corner of the viewport.
- `idle` means that no request is in flight and none has started for 500 ms.
- A scene can be on screen before its images are loaded. To get them into the picture, wait as `scene-flow.json` does: 500 ms, then for `idle`, then another 1500 ms. The last wait is there because an image may still be decoding.
- A `shot` takes the picture and then reads the tree. That takes about a second, and longer on a busy computer. The scene goes on meanwhile, so `scene_shot` draws the window again after the reading. If anything in it changed, or a node vanished from two readings in a row, the tree may be of a later moment than the picture. The note of the step then says so, `same_moment` in the tree is `false`, and `compare.py` and `treediff.py` end with `not compared`. To compare a scene that moves by itself, take the picture while it rests. A scene that changes and is back at the start when the reading ends is not noticed. `run_all.py` names the scene and the shot and ends with 1. `drive.mjs` reads the tree before and after the picture and writes the same `same_moment`, the same kind of note and a line at the end of the run. It does not fail the step. With 210 pictures of a page that turns every second, 31 had the tree of another page. All 31 were told, with 3 that did match, and none of the other 176 was wrong.
- A `click` on a text and a `type` read the tree first, so they take as long.
- The script that reads the tree is a PowerShell that starts once, before the first step, when a step of the flow needs it. It has 75 seconds to start, which a busy computer can need, and 60 seconds for each answer. When the window has no tree after 20 seconds, the step fails. It asks only the window of `scene_shot`, so another program that hangs does not hold it up. When a node vanishes during a reading, the script reads once more. It ends with `scene_shot`, also when that is killed.
- A `click` prefers a whole text to a part of one, and a control to plain text. `index` counts the matches inside the window from 0. A link inside a label is a control with a text of its own. The click goes to the middle of its rectangle, which holds other words when the link goes over several lines, so click such a link with `at`.
- A `drag` with `points` presses at the first point and reaches each further point `ms` milliseconds after the one before it. The `ms` of the first point is an extra wait between the press and the first move.
- The note of a `drag` step says how late its events came at most. When that number is large, the window saw a slower movement than the flow describes.
- The amounts of a `wheel` are pixels as a browser counts them. A positive `dy` shows what is further down.
- Clicks, moves and keys go to the window from inside the program. They need neither the pointer nor the keyboard focus.

`drive.mjs` reads the same format, with these differences:

- It waits until motion has ended before a `shot`, a `drag`, a `wheel` and a `click` at a point. `scene_shot` does not, so put a `wait` before such a step.
- It waits up to 3 seconds for the target of a `click` on a text and of a `type`. `scene_shot` looks for the target once.
- It has the op `web.eval` and the member `settle` of a `shot`. `scene_shot` refuses both.
- It also takes `eu` and `us` as the `site` of a mock run. `scene_shot` takes only the address of the mock server.

### Output files

| File | Content |
| --- | --- |
| `<name>.png` | the picture of a `shot` step, in the size of the viewport |
| `tree-<name>.json` | the tree, read right after the picture |
| `result.json` | the record of the run |

At its start a run removes these files of an earlier run from the folder, also when it then refuses the scene or the flow. The pictures it removes are those that the old `result.json` lists or that have a tree. Every other file stays.

`result.json` has these members. Times in `t_ms` are milliseconds since the start of the run.

| Member | Content |
| --- | --- |
| `flow`, `runner` | the name of the flow, and `gpui-window` |
| `steps` | `index`, `op`, `ok`, `ms`, `skipped`, `error` and `note` of each step that ran |
| `saved` | what the `channel.id` steps kept |
| `delegate_calls` | `t_ms`, `callback`, `message_id` and `answer` of each call of the display delegate. `answer` is `null` for every callback but `isMessageReadyToDisplay` |
| `source` | the scene file and its shape, or the address of the mock server |
| `viewport`, `background`, `color_scheme` | the values of the options |
| `scale` | the scale of the display, the scale of the pictures, which is 1, and how the pictures are taken |
| `shots` | `name`, `png`, `tree`, `tree_nodes` and `error` of each `shot` step |
| `opened` | `t_ms`, `url` and `target` of each address that the scene asked its host to open. `target` is always `null` |
| `scene_events` | `t_ms`, `event` and `detail` of what the scene and the SDK told the app |
| `fetched` | `url`, `ok`, `status`, `bytes`, `from_cache`, `from_file` and `error` of each request for an address that is not the mock server's, such as an image. With `--mock` only `--picture` answers them, and none of them is sent. `from_file` is `true` for an answer of `--picture` |
| `pictures` | `url`, `file` and `asked` of each `--picture`. `asked` says how many requests got the file |
| `stopped` | why the run ended before its last step, or `null` |
| `sent_at_end` | `ok`, `ms` and `error` of the last upload of the SDK, or `null` in a run without the SDK |

- A scene tells the events `displayed`, `not_displayable`, `report`, `run_actions`, `set_attributes`, `register_channels`, `open_url`, `dismissed` and `removed`. The SDK adds `app_open_url` and `app_share`.
- A text that a button copies is only in the `run_actions` of that button.
- The token of the flow becomes `<token>` wherever it occurs in `result.json`.
- With `--hide-urls` an address becomes its scheme, for example `https`, and `null` when it names none. A longer text that mentions an address ends after the scheme.
- A `--scene` run lists only links in `opened`, because the SDK is what runs the action of a button.

A tree has these members:

| Member | Content |
| --- | --- |
| `viewport` | the size `w` and `h` |
| `sources` | where each group of members comes from, and how many nodes could not be read |
| `written_as` | kinds that UI Automation does not tell from another kind, each with the kind that is written instead |
| `left_out` | kinds that can be on screen without a node in the tree |
| `same_moment` | whether the window looked the same before and after the nodes were read. When it is `false`, no tool calls the scene equal |
| `nodes` | the nodes, in the order of painting |

A node has these members. `null` means that `scene_shot` cannot tell.

| Member | Content |
| --- | --- |
| `path` | the position in the accessibility tree, or `q<n>` for a painted rectangle that belongs to no node there. What is painted inside a checkbox, a radio button or a toggle without words or pictures in it is part of it, as in the web tree. A control made of a layout holds nodes of its own, such as its labels, a badge or a line |
| `kind` | `container`, `label`, `button`, `image`, `input`, `toggle`, `checkbox`, `radio`, `dropdown`, `scrollbar`, `shade` or `other` |
| `text`, `x`, `y`, `w`, `h` | the text and the rectangle that UI Automation reports, in pixels of the viewport. A dropdown has the rectangle of the box that was painted around it. A label that fills a higher box is where its lines are, as the Web SDK writes it. That place is measured from the painted letters, and [Limits](#limits) says when it cannot be. The text of a dropdown or a text field is what is in it: what was chosen or typed, else the placeholder. UI Automation does not tell the placeholder of a dropdown, so it comes from the scene file: the only one there, or the one that is also the name of the dropdown. Else the text is `null`. It is empty when no letter was painted in the box, whatever the control says is in it. A control without an accessible name has an empty text |
| `name` | on a dropdown and a text field only: its accessible name, which is empty when it has none |
| `background`, `radius` | the colour of the rectangle that was painted there, and the radii of its top left, top right, bottom right and bottom left corner. The `background` of an `image` is `null`, because a rectangle at its place is a node of its own. Its `radius` is that of the painted picture, with `null` for a corner that the picture does not reach or that a box around it cuts. The line of a focus ring around a button is not its box, so the `radius` of a button without a fill or a border is `null`. A scroll bar has `null` for both, and only `compare.py` sees the colour of its thumb |
| `color` | the colour that most letters inside the rectangle of a label or a button were painted in. A label counts without the letters of its links. The letters of a link over several lines are found by their place in the text of the label. When that is not possible, as with a ligature, the link and the label have `null`, and `treediff.py` counts the member as one that only one tree knew |
| `font_family`, `font_size`, `font_weight` | always `null`, because the painted letters do not say it |
| `declared` | `color`, `font_family`, `font_size` and `font_weight` of the text as the scene file asks for them. Where it declares nothing they are black, no family, 16 and 400. A `--mock` run knows them only with `--styles-from`. `treediff.py` does not compare them, but the place of a label in a higher box needs them |
| `opacity` | always `null` |
| `checked` | `true`, `false` or `mixed` of a checkbox, a radio button or a toggle. Other nodes do not have it |
| `loaded` | whether the picture of an `image` was painted. An icon has `false`. An image outside the viewport does not have it |
| `visible` | whether the rectangle reaches into the viewport. A label is visible only when one of its letters was painted there. Any other node that a scroll area cuts off counts as visible |
| `shown` | on a label or a button that a scroll area or another parent cuts: `x`, `y`, `w` and `h` of the part that is left. The place of the node is still that of the whole. `compare.py` judges only the letters in that part when both trees have it. `treediff.py` does not compare it, and uses it for the rule about blank edges below |

Colours are written as `#rrggbbaa`. The label of a button belongs to the button and has no node of its own. A node that only holds others is in the tree when it paints something. An icon is written as `image`, unless it has no node at all. A page indicator has no node, and each of its dots is a box. A scroll bar is one node, thumb included. A pager has no node, and a video is a button with the text `Watch video`.

## `run_all.py` reference

`run_all.py --help` lists the options with their defaults. `run_all.py` first builds `scene_shot` with cargo, unless `--bin` or `SCENE_SHOT_BIN` in the environment names a built one. With `--mock` it also builds the mock server, unless `--mock-bin` names one. The build goes to `target` in the repository, or to the directory that `CARGO_TARGET_DIR` names, and takes several GB there.

`<out>/<name>/gpui` gets the pictures, the trees and the `result.json` of `scene_shot`, and `scene_shot.log` with what it printed. With `--mock` it also gets `requests.jsonl` and `mock.log`. `run_all.py` first removes what an earlier run left there. It refuses two scene files of the same name.

With `--mock`, `run_all.py` sets `AIRSHIP_SITE`, `AIRSHIP_APP_KEY` and `AIRSHIP_TOKEN` for each flow by itself.

`run_all.json` lists the scenes with their exit code, time, pictures, failed steps and events. `failed` names the scenes that did not end with 0 or have an `error`. Relative paths count from the folder where `run_all.py` was started. `flat` names those with a picture of one flat colour, where nothing was drawn. `same_moment` of a picture is the one of its tree, and `moved` names the scenes where it is `false`.

## `compare.py` reference

`compare.py --help` lists the options with their defaults. The distance of two pixels is the largest difference of their red, green and blue values, from 0 to 255. A pixel differs when its distance is more than `--tolerance`. What only one of the pictures has is 255 away.

| File in `--out` | Content |
| --- | --- |
| `compare.json` | the numbers |
| `difference.png` | the reference in faint grey with every differing pixel in red, and a blue frame around each listed cluster |
| `sheet.png` | the reference, the candidate and the difference side by side |

In `compare.json`, `share` is the share of the pixels that differ, `mean` and `max` are their distances, and `areas` has the same numbers for `text`, `icons` and `other`. The icons are those that both pictures show alike and in the same place. Any other icon counts under `other`. The text is the rectangles of the visible labels in the trees and the letters in the visible buttons, text inputs and dropdowns, with two pixels around them. The letters of a box are the pixels that differ from its fill in one of the pictures. The fill and the border of the box belong to `other`, and so does everything in a box without a flat fill. `ink` lists the texts of the trees with the colour of their letters in both pictures and the distance of the two. `letters.off` is how many pixels their edges lie apart, and `letters.elsewhere` the share of their ink that lies elsewhere when a pixel of play is allowed. `letters.wider` is how many pixels each digit of a score is wider in the candidate. `words` has the number of words, and the ones with the largest `elsewhere` and the largest `distance`. The icon in a button and the arrow of a dropdown do not count for the ink or for `letters`. `null` means that there are no letters, which is 255 away from any colour. `words_in` says where the words of a text were seen: `both`, or only in the `reference` or the `candidate`, which is above any limit. `neither` is above any limit too: a tree has words there, all of their rectangle lies in the pictures, nothing cuts it, and their colour is not that of the ground. When these reasons explain it, or the tree has a button without its colour, it is `null`. The links and the marked parts of a label are judged on their own, and their letters do not count for the label. A `mark` is the filled box behind some words, and `behind` holds its colour in both pictures. `--max-ink-distance` holds for that colour too. `ink.on_picture` lists the texts that do not stand on a flat colour. They are judged together with the picture under them: `contrast` is how far a pixel is from the mean around it, `apart` is the largest difference of the two softened places as a share of that contrast, and `outside` is the share of a letter with a colour that the other picture lacks there. `ink.not_judged` lists the texts that nothing tells from what is under them, and the labels with words that neither they nor their links and marked parts show. Without `marked` in a tree, a label has such words when its marks leave room for more than half a line. The printed line names them. When a limit was given and nothing else was found, they make the exit code 2. `clusters` lists the places where the most pixels differ.

`drawings.compared` lists the icons, which are the `icon` nodes and the controls without words, the arrow of each dropdown with words as the kind `arrow`, and what lies further in than a fifth of the smaller side of a checkbox, a radio button or a toggle that holds no nodes. The printed line calls that `the mark of` the control. A checkbox or a radio button with an outline that is smaller than its rectangle is in `outlines` instead, and the number of a score in `ink`. `same_shape` says whether the two pictures show the same icon. `missing` has the two numbers behind that: the share of the ink of one picture that finds none in the other, with a pixel of play and without. `offset` is how far the icon of the candidate lies to the right and further down. `drawings.on_picture` lists the icons without one flat colour under them, which are judged like the texts on a picture. `drawings.not_judged` lists those that nothing tells from what is under them. An icon also stands there when a tree has its colour, no spot of either picture is within 24 of that colour and stands out, and the pictures are not further apart than the limit. The printed line names them, and they make the exit code 2 as the texts do. `lines` is about the frames and lines of at most 4 pixels in and around the texts, the controls and the pictures, and along the edges of the containers. `lines.missing` lists those that only one picture has. `lines.compared` lists those that both have, with the colour in each picture, the distance of the two, and the `thickness` in each picture in pixels. A thickness that is more than 0.25 apart is above any limit. When `--max-ink-distance` is given, the colours may be at most 4 apart. The thickness is `null` for a line that has no even ground beside it, as on a photo. When both pictures have the same ground there, `thicker_by` says how many pixels thicker the line is in the candidate, and the same two limits hold. When they do not, both are `null`, the colour is judged by the whole of `--max-ink-distance`, and the printed line ends with `nothing tells the thickness of` and the names. That does not change the exit code, because the line was found in both pictures and its colour was compared. The bars of letters are not named. `line` is the place of the line.

`outlines` lists the checkboxes and the radio buttons with an outline that is smaller than their rectangle. `wide` and `high` are the size of the outline in both pictures, with the `offset` of the candidate. `line` has its colour and its thickness, and `is_sure` says whether the thickness could be measured in both. `inside_apart` and `whole_apart` are the largest differences without and with the edge of the outline, as shares of its contrast. `fill` and `mark` are what lies inside of it.

`controls` lists the checkboxes, the radio buttons and the cells of a score that are judged by their look. For those the verdict does not use what `outlines`, `drawings`, `lines` and `pictures` say, unless something lies close to a limit. For each picture it has the `radius`, the thickness of the `line`, the size and the shape of the `dot` and the `colours` of the line, the fill and the dot. `rise` is how much worse the pixels are explained with the line, the dot and the colours of the other picture. `mark` has the strength of the mark in both, how far the two shapes are apart from 0 to 1, and the difference of the pixel that is furthest off.

`dots` lists the dots of a pager of which the web tree knows only the box and not what is painted in it. Their colour, size and place are measured in both pictures. `outline` has the length that the straight sides reach beyond the round `corner`, which is 0 for a circle, and the thickness and the colour of the `line`. A dot may be 1.25 pixels larger or smaller and lie 0.75 pixels off, its corners may be 0.75 pixels apart and its line 0.5. In 350 equal dots that both programs drew these were at most 1.18, 0.69 and 0.51, and the line was the same. `outline` is `null` when a picture shows no dot that a drawing explains. Then the size and the place may be 1 pixel apart, and nothing else but the colour is judged.

`pictures` lists the images and the small controls. `share` is the part of the `pixels` of each that shows something else. A pixel does when it is more than 32 away from every colour that the other picture has there or one pixel around. An image is first smoothed by the mean of 3x3 pixels. `corners` names the corners of an image where more than 5 percent of a small triangle in the corner shows something else, which is above any limit. Equal scenes had no such pixel. A square corner and one of radius 12 are told apart, and so are 12 and 24. Below about 8 pixels only `treediff.py` tells them.

`toggles` lists the toggles. `colours` has each flat colour of one picture that is more than 4 away from the nearest one of the other, with that one and the `distance`. It is empty when all agree.

`rings` lists the focus rings of the trees. `corners` names the round corners of a ring where more than 4 percent of its pixels are more than 32 away from the other picture, which is above any limit. In 16 scenes with equal rings no pixel of a corner was more than 23 away. In five scenes with a ring that was one pixel rounder, or that the border of its card covered at the corners, 9 to 33 percent were.

`marks` lists the places outside the texts, the icons and the images where at least 5 by 5 pixels show something else. `max` is the furthest that a pixel is off.

`verdict` is `above` when a limit was exceeded, `within` when none was, `not judged` without a limit, and `not compared` with the reason in `not_compared` when the exit code is 2.

## `treediff.py` reference

`treediff.py --help` lists the options with their defaults. The report goes to standard output or into the file that `--out` names.

`treediff.py` first pairs nodes of equal kind and text in their order, then those at another place in the order. Nodes without a text pair in their order only when the two rectangles cover at least half of the larger one. What is left it pairs by equal kind when the rectangles cover that much. A visible node without a text that still has no partner pairs with the closest visible one of its kind, so the report tells how far it moved. A filled box whose edges lie within 2 pixels of a label without a fill is the background of that label. The `verdict` is `same` when the viewports are equal, no pair differs, every visible node has a partner, no pair is visible in only one tree, and no two painted nodes that overlap lie the other way round. The printed line ends with the counts of what the report lists and the verdict leaves out. It is `not compared` when a tree shows nothing of a scene, and `nothing_on_show` names that tree. It is `not compared` too when a tree is not of the moment of its picture, and `of_two_moments` names it. Otherwise it is `different`.

| Member of the report | Content |
| --- | --- |
| `differing` | the pairs that differ, with both values of each member |
| `only_reference`, `only_candidate` | visible nodes without a partner |
| `hidden_only_reference`, `hidden_only_candidate` | hidden nodes without a partner |
| `left_out` | nodes of a kind that the other tree says it leaves out |
| `rings` | the focus rings that the verdict leaves out, because `compare.py` judges them. `in` says which side has the ring. With `both`, the web tree lists the outline and the tree of `scene_shot` has the boxes that paint it. How round those boxes are is compared: with a `radius` that does not follow the corners of the element, the ring stands under `differing` with the kind `ring`. With `reference`, it is one of the two that `scene_shot` is known to leave out when a scene opens: the browser's own ring, or the blue line of a scroll area. Any other ring that one side lacks stands under `only_reference` or `only_candidate`, with the kind `ring` for an outline |
| `in_neither` | the kinds that both trees leave out. A scene may show them, and `treediff.py` cannot know |
| `kinds_not_told` | pairs whose kinds differ because one tree cannot tell them apart |
| `not_compared` | how often only one of the trees knew a member |
| `visible` | pairs of which only one node is visible. Each makes the verdict `different`, but for a text of which only the blank edge shows |
| `covering` | two painted nodes that overlap in both trees, with the lower one first in each tree, when the trees disagree about which one it is. Painted is a node with a fill, or an image that is there. Two boxes of one colour are left out, because their order cannot be seen. A gradient has no fill in either tree, so its order is not judged |
| `out_of_order` | pairs at another place in the order. That alone is no difference, because `scene_shot` lists a node without a box of its own after its neighbours |

`checked` and `loaded` are compared when both trees know them. A `background` of `null` is a value, because nothing is painted there. The Web SDK writes the fill of an image on the image and `scene_shot` as a box below it, and the two count as the same. Any other `null` means that the member is not compared, with one exception: a visible dropdown or text field with an empty `text` has no letter in it, and with `null` it has some that the tree cannot tell, so the two differ. An empty `text` or `name` is a value too, so a control that lost its accessible name is a difference. The name of a field is compared with the name and its content with the content. Of a list of font families only the first name counts.

A scroll area can cut a text so that only the blank strip above or below its letters is left. The Web SDK calls such a text visible, because a part of its row shows. `scene_shot` does not, because no letter does. `treediff.py` counts the two as the same when the strip that is left is no higher than the blank part of the row: 0.16 of the font size at the top, or at the bottom of a text without a letter that goes below the line, and half of what the line height adds to 1.2 times the font size. The 0.16 was measured in the files of Arial, Courier New, Segoe UI, Tahoma, Times New Roman and Verdana, also in bold and italic. In any other font, and with letters outside ASCII, such a pair is a difference.

## Limits

- The pictures are drawn at scale 1 whatever the scale of the display is, but only a display at scale 1 has been tried.
- The Web SDK does not show messages whose `display_type` is `modal`, `banner` or `fullscreen`, so there is nothing to compare them with.
- `scene_shot` has no web view. The `wait_for` step of an `html` message fails and gives this reason.
- With `--embedded` the place has a size and nothing else. The Web SDK cuts off a scene that is higher than its place, and `EmbeddedView` leaves that to the app, so the two pictures of such a scene differ.
- An animated image keeps moving, and so does the progress bar of a pager that turns its pages by itself. Two runs of such a scene give different pictures.
- `scene_shot` does not measure the family, the size and the weight of a font, so `treediff.py` counts them under `not_compared`. Another size, weight or slant shows in the letters that `compare.py` judges. The font in `declared` is the one that the scene file asks for, also when the computer does not have it.
- When a checkbox or a radio button with the focus ring lies one pixel off together with its ring, nothing tells it. `treediff.py` allows one pixel, and `compare.py` takes no look at a control that it cannot tell from its ring. Without a ring half a pixel is told.
- A detail that covers less than 2 percent of an image can be missing without a word from `compare.py`.
- `scene_shot` lists what is painted in a checkbox, a radio button or a toggle only when a label or an image is in it. The web tree lists it for every control made of a layout. A layout with nothing but boxes in it is thus a difference for `treediff.py`, also when both look the same.
- A mark without a node that is less than 5 pixels wide or high can be missing, or have another colour, without a word from `compare.py`. `--max-other-share` still counts its pixels.
- One bold or italic word in a text can pass without a word from `compare.py` when it is as wide as the plain one. A line through or under a single word is told from 24 pixels of length on. Words of less than 8 pixels are judged together with a neighbour.
- A text or an icon on a photo or a gradient is judged together with what is under it. Each difference is held against the contrast of the picture within 5 pixels of it, so a hard edge of the photo beside a pale icon does not hide that icon. This was measured on six pictures (light, dark, busy, plain, a skyline and a sunset), in a light and a dark scheme. Equal texts are up to 35% of their contrast apart, and changed ones 39% and more. The limit is 38%. Equal icons are up to 23% apart, and changed ones 30% and more. The limit is 25%. The changes were another word, another letter, 15 px instead of 14 px, bold, #B0B0B0 instead of white, a tint, no text, and an icon of 0.4 or 0.6 instead of 0.5 of its button. A smaller change is not told, for example an icon in #5A7490 instead of #4A6480, and neither is a move of one pixel. The tree of `scene_shot` has no colour of an icon. When both pictures are its own, an icon that is too pale beside a hard edge can be missing without a word.
- When both pictures lack a text on a photo, this is told only when the tree has its colour and the photo does not. When the photo has this colour too, the text is named and the exit code is 2.
- A photo with details of about 3 pixels is made smaller in different ways by the browser and by GPUI. Two equal scenes with such a photo had 1.2% and 4.3% under "share of the rest", which is above the limit of 1%.
- A wrong colour on less than half of a button counts as its letters. `--max-ink-distance` sees it, `--max-other-share` does not.
- Icons of 17 pixels and less can look alike to `compare.py`. Of the 1560 pairs of two different icons in a button of 24x24, it took one for the same: a filled heart and an asterisk in a filled circle. From 28 pixels on it told all of them apart. An icon that fills a control to its edge is judged only when a tree has its `icon` node.
- A thin stroke of a small icon that falls between two rows of pixels is fainter. `--max-ink-distance` may then call the same icon another colour.
- A frame or a line is found from 24 pixels of length on, or from 60 percent of the side of a small control. Its thickness and its colour are measured where the ground beside it is the same along 90 percent of it, or along 48 pixels. In 177 pictures of the Web SDK and of `scene_shot`, equal lines on such a ground were at most 0.02 pixels and 1 step of colour apart. A difference is told from half a pixel of thickness and from 5 steps of colour on. On a photo or a gradient the two pictures are held against each other instead. Equal lines were at most 0.07 pixels apart there, and a border of 1 pixel instead of 2 was told as 1 pixel. When the pictures differ beside the line too, only a colour above `--max-ink-distance` is told, and the line is named.
- `scene_shot` tells the lines of a label in a higher box only when it knows the font: the first family of the text in the scene file, or that of `--font`, has to be on the computer. It does not tell them with a line height multiplier, for a label with links or other markup, with a ligature, or when the label has a fill or a border of its own. The label then has the rectangle of the whole box, and `treediff.py` reports a difference when the Web SDK gives that of the lines.
- A box with a corner larger than half of its short side is a path for GPUI, and `scene_shot` does not take that path for a box. So `treediff.py` says `only_reference` for such a container, and `null` for the `background` and the `radius` of such a button, also when both look the same. Look at `compare.py` then, which sees the box.
- When the corners of an element with a focus ring are not known, how round its ring is counts under `not_compared`.
- The rectangle of a link over several lines holds other words of its label too. The ink of the link is taken from all of it, and the ink of the label from none of it. `treediff.py` compares the colours of both.
- The ink of a text that a scroll area cuts in half is taken from its whole rectangle, with what else is painted there.
- In a `--scene` run each request for an image has 30 seconds, and an image may be redirected five times.
- At the end of a `--mock` run the window closes. The SDK reports an open scene as dismissed by the user. It then has 10 seconds to send its queue, while an app that quits gives it 200 ms.
- `--hide-urls` changes only `result.json`. The pictures and the trees still show an address that is a text of the scene.

### The smallest differences that are told

Measured with one scene of 480x640, `--max-other-share 0.01` and `--max-ink-distance 32`, by changing the picture of `scene_shot` step by step. Between the two numbers nothing was tried. What is not told here is told by neither `compare.py` nor `treediff.py`.

| Difference | Told from | Not told |
|---|---|---|
| place of a text, a control or an arrow | 2 px | 1 px |
| place of a button with only a border, or in a scroll area | 1 px | |
| thickness of a border | half a pixel | 0.25 px |
| colour of a border | 5 | 4 |
| colour of a button | 2, when both trees have it | |
| colour of the fill of a checkbox | 40 | 32 |
| colour of words | 36 | 32 |
| opacity of a button, a card or the whole window | 0.95 | 0.99 |
| radius of a button when a tree does not have it | | 14 px instead of 6 px |
| focus ring | 1 px | |
| free mark | 5x5 px | 4x4 px |
| free line of 1 px | 24 px long | 20 px long |
| pale patch of 60x10 px on white | grey 215 | grey 225 |
| patch on a photo of 380x150 px | 40x40 px | 30x30 px |
| photo that is brighter | by 16 | by 8 |
| photo that is moved | 2 px | 1 px |
| thumb of a scroll area that is moved | 5 px | 2 px |

A mark of 14x3 px within about 20 px of the arrow of a dropdown is not told.

## Run the tests

```sh
cargo test -p airship-gpui --example scene_shot
python -m unittest discover -s tools/scene-parity -p "test_*.py"
```

The Python tests open windows of `scene_shot`, which they build with cargo first. To use a program that is already built, name it in `SCENE_SHOT_BIN`. The tests of `run_all.py --mock` run only when `MOCK_SERVER_BIN` names a built `airship-mock-server`.
