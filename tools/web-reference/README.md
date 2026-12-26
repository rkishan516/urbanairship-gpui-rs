# Web SDK reference tools

Three tools that show what the real Airship Web SDK does, so that this SDK can be compared with it.

- `drive.mjs` runs the unmodified Web SDK in headless Microsoft Edge, lets a flow file act as the app, and records what the SDK sends and shows.
- `airship-mock-server --record FILE --scene FILE` answers the SDK and serves one scene of your choice.
- `wirediff.mjs` compares two recordings of requests and lists what differs.

The Web SDK script is Airship's property. The tools load it from Airship's CDN each run and never store it. A recording holds only its size and its SHA-256. Edge runs without its caches for files and for compiled code, because they would leave copies of the script in the browser profile.

## What you need

- Node 24. The tools use its built-in `WebSocket`, `fetch` and test runner. There is no `package.json` and nothing to install.
- Microsoft Edge. Set `WEB_REFERENCE_EDGE` to the browser's path when it is not in its usual place.
- Network access to the SDK's script host. Everything else is answered locally in a mock run.

## Tests

```sh
node --test "tools/web-reference/test/*.test.mjs"
cargo test -p airship-mock-server
```

The Node tests need no browser and no network. They cover the arguments, the flow format, the harness page, the pointer events, the start with a kept browser profile, the routing of requests, the redaction, the tree of a screenshot and the comparison of recordings. What the tool does inside the browser shows only in a run.

## Drive the Web SDK

```
usage: node drive.mjs --flow FILE --out DIR (--mock URL | --live) [options]

  --flow FILE          the flow to run
  --out DIR            where the outputs go
  --mock URL           answer the SDK's API requests from the mock server at URL
  --live               let every request through and only record it
  --site eu|us         which SDK script to load when the flow's site is a mock URL (default eu)
  --origin URL         the origin of the page (default http://localhost:8080); a path, a query
                       and a fragment in it are where the page is loaded
  --background COLOR   the page background (default #1f2329)
  --font FAMILY,SIZE   the font of the page's body (default: the browser's own, Times New Roman 16
                       on Windows); scene_shot has the same option
  --host-css FILE      a stylesheet for the page, as an app that hosts the SDK has one
  --html-attr NAME=V   an attribute for the page's html element (may be repeated)
  --embedded ID,WxH    a place of this size in the top left corner of the page, where the SDK shows
                       the embedded scenes of this embedded id
  --viewport WxH       the viewport in CSS pixels (default 480x640)
  --color-scheme S     light or dark, what prefers-color-scheme answers (default light)
  --language TAG       the browser's only language, like en-US (default: what the system is set to)
  --allow-host HOST    in a mock run, let requests to this host through (may be repeated)
  --picture URL=FILE   in a mock run, answer this address with the picture in FILE (may be repeated)
  --push-worker FILE   the script to serve at /push-worker.js (default: a 404)
  --notifications S    granted, denied or prompt, the page's permission to show notifications
                       (default: what the headless browser says)
  --sdk-options JSON   merged over the options the SDK is created with
  --step-timeout MS    how long one step may take (default 30000)
  --pending-after MS   go on when an SDK call's promise has not settled by then (default 5000)
  --profile DIR        keep the browser profile in DIR (default: a new one under <out>, removed at the end,
                       but not when something kills this program)
  --hide-urls          keep only the scheme of each address under "opened" in result.json
  --strict             exit with 1 when any step failed, not only a required one
```

The desktop flow against the mock, in two terminals:

```sh
cargo run -p airship-mock-server -- --port 8400 --record out/mock-requests.jsonl \
  --scene tools/web-reference/flows/desktop-scene.json --scene-event app_opened

AIRSHIP_APP_KEY=mockAppKey000000000000 AIRSHIP_TOKEN=mock-app-token AIRSHIP_SITE=eu TEST_USER=user-1 \
  node tools/web-reference/drive.mjs --flow tools/web-reference/flows/desktop-flow.json \
  --out out --strict --mock http://127.0.0.1:8400
```

A scene run shows one scene file and takes a picture of it:

```sh
cargo run -p airship-mock-server -- --port 8400 \
  --scene crates/airship-layout/tests/fixtures/scenes/dropdown-survey.json

AIRSHIP_APP_KEY=mockAppKey000000000000 AIRSHIP_TOKEN=mock-app-token AIRSHIP_SITE=eu \
  node tools/web-reference/drive.mjs --flow tools/web-reference/flows/scene.json \
  --out out --strict --mock http://127.0.0.1:8400
```

The pointer flow uses the mouse and the keyboard on a scene with two pages and takes a picture after each step, so the pictures show what turns the page. At the end it clicks a link and a button on the second page, and `opened` in `result.json` holds the address of each:

```sh
cargo run -p airship-mock-server -- --port 8400 \
  --scene tools/web-reference/flows/pointer-scene.json

AIRSHIP_APP_KEY=mockAppKey000000000000 AIRSHIP_TOKEN=mock-app-token AIRSHIP_SITE=eu \
  node tools/web-reference/drive.mjs --flow tools/web-reference/flows/pointer-flow.json \
  --out out --strict --mock http://127.0.0.1:8400
```

The exit code is 0 when the run finished, 1 when the harness failed or lost a request, a required step failed or steps were skipped, 2 for wrong arguments and 130 after an interrupt. With `--strict` any failed step gives 1. The errors of the harness stand in the printed summary and under `harness_errors` in `result.json`. The commands here use `--strict`, because a run in which a click found nothing recorded something else than the flow says.

### What the tool does

It starts headless Edge with a new profile and a DevTools connection, at 480x640 and device scale factor 1. It stops the browser by process id and removes the profile when the run ends, also after a failure or Ctrl+C. On a busy computer Windows can hold the files for longer than the 3 seconds that the tool tries. The last lines of the run then name the folder, and the next run into the same output directory removes it.

When something kills `drive.mjs` itself, such as the time limit of a CI job or of a script that calls it, the browser goes on without a window and the folder `.edge-profile-*` stays in the output directory. To clean up on Windows, end the processes that name this folder and then delete it:

```powershell
$name = '.edge-profile-1234-1798173230000'
Get-CimInstance Win32_Process -Filter "Name = 'msedge.exe'" | Where-Object CommandLine -like "*$name*" |
	ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
```

Once the processes have ended, the next run into the same output directory also deletes the folder.

The harness page loads the SDK the way Airship's documented snippet does, from `https://aswpsdkeu.com/notify/v2/ua-sdk.min.js` for site `eu` or `https://aswpsdkus.com/notify/v2/ua-sdk.min.js` for site `us`. The page has no real host. The tool answers every request to the page's origin itself through the DevTools Fetch domain, so `--origin http://tauri.localhost` works without any server. A path, a query and a fragment in `--origin` are where the page is loaded, for example `--origin "http://localhost:8080/shop/shoes?size=9#top"`. They are part of that one argument because Git Bash on Windows rewrites an argument that starts with a slash.

A text that names no font gets that of the page. `--font "Segoe UI,16"` sets it, as `body { font: 16px "Segoe UI" }` in a stylesheet does. Without the option the page names no font, and the browser takes its own, while `scene_shot` takes Segoe UI 16. So give both programs the same `--font` when you compare them. A font in `--host-css` comes later and wins. `font` in `result.json` holds `family` and `size`, or `null` without the option.

`--host-css` and `--html-attr` let the page stand for the page of an app that hosts the SDK, for example `--host-css app.css --html-attr data-theme=dark --html-attr class=desktop`. The stylesheet comes after the page's own styles and before the SDK starts. The tool serves no other file of the app. A relative address in the stylesheet gets a 404, and another host needs `--allow-host`. A `data:` URL works.

An embedded scene shows only on a page that has a place for its embedded id. `--embedded "home banner,480x200"` puts an element of that size in the top left corner of the page and gives it to the SDK with `sdk.components.embeddedViews.create(element, "home banner")`, before the first step of the flow. `scene_shot --mock` has the same option for the same place. The id may hold commas, because the size begins after the last one. When the SDK does not take the element, the SDK's start fails with its reason.

The SDK does not show a message when a picture in it cannot be loaded. `--picture "https://pictures.example/harbor.png=harbor.png"` answers this one address, with its query, from a file. `scene_shot` has the same option. The address ends at the last `=`, and the file is a PNG, a JPEG, a GIF or a WebP. Any other address goes the way of the table below, so another missing picture stays missing. `pictures` in `result.json` lists `url`, `file` and `asked`, the number of requests the file answered. A 0 there means that the page never asked for the address, or that the page's own origin, the script host, the mock or an API host answered it.

The page is the only entry in the browser's history, as in an app window. With an entry before it, the browser would take a wide turn of the wheel to the left as the gesture to go back, and the page would be gone.

The tool opens no address that a scene asks the host to open. It lists the address under `opened` in `result.json` instead. It replaces `window.open` before the SDK loads, with a function that records the call and returns `null`. The browser follows a link in a text without a call of `window.open`, so the tool cancels a click on such a link and records it. The page of a web view runs in its own frame, where nothing is replaced. The tool records a tab that such a page opens and closes the tab before it loads.

The SDK is created with the options of the flow's `config`, in this shape:

```json
{ "appKey": "...", "token": "...", "appVersion": "1.0.0",
  "enabledFeatures": ["contacts", "tags_and_attributes"],
  "components": { "inAppAutomation": { "enabled": true, "startInPausedState": true } },
  "debug": false }
```

`--sdk-options` is merged over it, one level deep inside `components`.

Every request of the page is intercepted. In a mock run it falls into one of these kinds.

| Kind | What it is | What happens |
| --- | --- | --- |
| `page` | the page's own origin | answered by the tool, 200 at the page's path and for `--push-worker`, 404 elsewhere |
| `script` | a `GET` over https to the SDK's script host | let through |
| `preflight` | a CORS preflight to an API host or to the mock | answered 204 with the headers a browser demands |
| `api` | one of Airship's API hosts | the same method, path, query, headers and body go to the mock, and its answer goes to the page with CORS headers |
| `mock` | the mock's own address, which remote data may name | sent to the mock in the same way |
| `picture` | a `GET` of an address named by `--picture` | answered 200 with the picture from disk |
| `allowed` | a host named by `--allow-host` | let through |
| `internal` | an address that is not http, such as a `data:` URL | let through |
| `blocked` | anything else | failed, and listed under `blocked` in `result.json` |

A mock run cannot send anything to Airship's API. Two locks see to that. The interception above answers or fails every HTTP request. The browser is also started with host resolver rules that resolve only the script host, the mock and the allowed hosts, which covers WebSockets and anything else the interception does not see. `--allow-host` refuses an API host.

In a live run the tool still answers the page's own origin. Every other request goes through unchanged and is recorded as `script`, `api` or `other`.

### What the SDK needs from a headless page

Measured with Web SDK 2.25.2 in Edge 159.

- A secure context. `http://localhost` is one. For any other `http:` origin the tool starts the browser with the flag that treats that origin as secure. No SDK code is changed.
- A service worker script. The SDK registers `/push-worker.js` when it starts. Without `--push-worker` the tool answers 404, the SDK logs an error to the console and carries on. With it the SDK's push worker runs, but a mock run cannot reach the browser's push service, so the page needs a stand-in for `PushManager`.
- The debugger must resume every target it is offered. Otherwise the service worker stays paused and `window.UA` never resolves.
- IndexedDB and `sessionStorage`. The new profile of each run has both.
- Focus. A headless page has none, so the tool turns on focus emulation. A scene can then take the focus as it does in a window.

### Outputs

| File | Content |
| --- | --- |
| `requests.jsonl` | every request and its answer, in the recording format below |
| `result.json` | the steps, the saved values, the delegate calls and the run's own facts |
| `console.jsonl` | console messages and uncaught errors, `{t_ms, source, level, text, url, target}` |
| `<name>.png` | the picture of a `shot` step, exactly the viewport's size |
| `tree-<name>.json` | what the SDK drew at that moment, in the tree format below |
| `dom-<name>.txt` | the elements the SDK added to the page, as an outline |
| `harness.log` | what the tool did, with times |

At its start a run removes these files of an earlier run from the folder, also when it then refuses the flow. The pictures it removes are those that the old `result.json` lists or that have a tree. Every other file stays.

A `shot` waits until transitions have ended, at most 3 seconds, so that two runs give the same picture. `"settle": false` turns that off. The tool reads the tree before and after the picture. When the two differ, `same_moment` in the tree and in the entry of `shots` is `false`, the step has a note, and the end of the run names the picture. The tree may then be of another moment than the picture, and `compare.py` and `treediff.py` of `tools/scene-parity` do not compare it. A `click` at a point, a `drag` and a `wheel` wait for the same before they start. A `click` on a text and a `type` wait up to 3 seconds for their target, since the step before may have started a page change. After the last step the tool waits until the page has sent nothing for 1.5 seconds, at most 8 seconds, so that the SDK's last upload is in the recording.

## The mock server's flags

```
usage: airship-mock-server [--port N] [--record FILE] [--scene FILE [--scene-event NAME]]
```

`--record FILE` writes every request the mock handles to FILE in the recording format, with `recorder` set to `mock`.

`--scene FILE` makes the scene the only in-app automation in remote data. One custom event named NAME, `show_scene` by default, triggers it. It has no audience condition, no delay and no frequency limit, and it may be shown again each time the event fires. The file is a message object with `display_type` and `display`, or a bare layout with `presentation` and `view`. It may also be an object that holds a message as `in_app_message.message` or a layout as `layout`. The mock then serves what is inside and nothing of what is around it. Any other shape is refused at start.

The mock prints its app key and its app token when it starts. Both are fixed made-up values.

## Compare two recordings

```
usage: node wirediff.mjs LEFT RIGHT --out DIR [--allow FILE]
```

LEFT is the reference, as a rule the Web SDK's recording. The tool writes `wirediff.txt` and `wirediff.json` to DIR and prints the text. It exits with 0 when no difference is open, 1 when differences remain that the allow list does not cover, and 2 when it could not run or when a recording holds no request of the SDK.

- Requests are paired by method and path. A UUID, the app key and a number in a path become placeholders.
- Page, script, preflight, blocked, allowed, picture and internal lines and every `OPTIONS` request are left out.
- Requests to the contact identify endpoint are paired by the type of their action, and push service messages by direction and message type.
- `POST /warp9/`, `POST /api/web-events` and `POST /api/metered-usage` carry batches. Their entries are compared one by one, however they were split into requests. The Web SDK itself splits them differently from run to run. Each request is compared with the one that carried the same entries, for its headers and its status. A request without an entry is an endpoint of its own, such as `POST /warp9/ [empty]`.
- Per endpoint the report lists requests only one side made, order differences, header names only one side sent, header values that differ, and body differences as JSON paths with the kinds `missing`, `extra`, `type` and `value`.
- The order of neighbouring `in_app_*` events is not compared when their times are less than 0.1 seconds apart on both sides. The Web SDK reports what happens to a scene in one moment in an order that changes from run to run.
- Values that always differ are normalised first. These are ids, times, time spans, the random value of a remote-data query, the SDK version, the user agent, the authorization value and the port of a local address. The report prints the whole table of rules.
- How ids and times relate is compared all the same. An id of the left has to stand for the same id of the right in every path, header, query and body, so an edit that goes to another contact shows as `<uuid 2>` against `<uuid 5>`. An entry of a batch counts with the headers `x-ua-channel-id` and `x-ua-contact-id` of the request that carried it, so an event that goes out for the wrong contact shows under the name of the event, also when the entries were split in another way. A time has to be as far from its request on both sides, up to 1.5 seconds and its share of what one run took longer. An event has to be as far from the event before it, up to half a second and what the requests of the two are further apart on one side, and events that follow each other must not have equal or reversed times on the other side. A span has to be as long, up to half a second, or as long as the time between the same two events of its run. Two runs of one client stayed within these limits. A recording whose answers have no `date` header is measured by its `x-ua-sent-at` headers, so a clock that is wrong in every one of them does not show. `if-modified-since` is only compared in its format, since the server chose the time.
- An id is compared at its place in a pair of requests. When one side makes a request more, the later ones of that endpoint are paired with others, and an id can differ for that reason alone. Read the difference together with the requests that only one side made.
- Not compared are the host of a request, the headers and the body of an answer, and into how many requests the entries of a batch were split.

An allow list is a JSON file. Each entry needs a reason and at least one of `endpoint`, `part`, `kind` and `path`, which name what it covers. A `*` in one of them stands for any text.

```json
{ "allow": [
  { "endpoint": "POST /api/web-channels", "part": "body", "kind": "missing",
    "path": "$.channel.web.browser_version", "reason": "a desktop app has no browser" }
] }
```

`part` is one of `request`, `status`, `query`, `headers`, `body`. `kind` is one of `only_left`, `only_right`, `order`, `missing`, `extra`, `type`, `value`. `path` is a JSON path into the body, or the name of a header or of a query parameter.

Five more members narrow an entry to the one case it is for. `left` and `right` are values as the report shows them, for example `"left": 400, "right": 200` for a status or `"right": {"device": []}` for a member of a body. `about` is an id that the path of the requests has to have, by the number the report gives it, for example `<uuid 2>`. The numbers follow the order in which the left recording names the ids. `times` is how many such differences are accepted. One more is open. `body` is a part of the body that each request or event with this difference has to have. A list in it has to be as long as the list in the body. When some requests with a difference are covered and others are not, the report lists the two groups apart.

An entry that matched nothing is listed in the report.

## Formats

### Recording

One JSON object per line, one line per request, in the order the requests started.

```json
{ "seq": 1, "t_ms": 1153, "recorder": "web", "method": "POST",
  "url": "https://aswpapieu.com/api/web-channels", "path": "/api/web-channels", "query": {},
  "headers": { "authorization": "<redacted>", "content-type": "application/json" },
  "body": { "channel": { "device_type": "web" } },
  "status": 201, "response_headers": { "content-type": "application/json" },
  "response_body": { "ok": true, "channel_id": "..." } }
```

- `seq` counts from 1. `t_ms` is the time since the recorder started. `recorder` is `web`, `gpui` or `mock`.
- `url` is what the client sent. The mock writes its own URL there.
- `query` is decoded. A repeated name keeps its last value. Header names are lower case.
- A body is parsed JSON, `{"text": "..."}`, `{"base64": "..."}` or `null`. `status` is `null` when no answer came.
- A message of the push service is a line with method `WS`.
- The value of an `authorization` header becomes `"<redacted>"`. Every occurrence of the configured SDK token, anywhere in the line, becomes `"<token>"`.

What the tools add to that:

- `drive.mjs` adds `kind` (the table above) and `resource` (what the browser asked for) to each line.
- `drive.mjs` writes `{"omitted": "sdk script", "bytes", "sha256"}` in place of the SDK script, `{"omitted": "harness page"}` in place of its own page, and `{"omitted": "large body", "bytes", "sha256"}` for a body above 256 KiB.
- `drive.mjs` also keeps out a token that a server issues. A top-level text member `token` of an answer, 16 characters or longer, becomes `"<issued token>"` everywhere from then on. This is how the contact token stays out of a web recording.
- `drive.mjs` writes `<contact-1>`, `<contact-2>` and so on for the ids of contacts, in all its outputs, as `live_check` does. It learns an id of 16 characters or more from the path of a request about a contact, from the header `x-ua-contact-id` and from every member `contact_id` of a body. A page that names an id before the first request with it is not covered.
- The mock adds `direction` to `WS` lines and `violations` to a line whose request broke the protocol. The mock's recording still holds the contact token the mock itself made up. It is not a secret.

A recording holds the time zone and the locale of the machine the browser ran on, since the SDK reports both. Replace them before you publish a recording.

### Flow

```json
{ "name": "desktop-flow",
  "config": { "app_key": "${AIRSHIP_APP_KEY}", "token": "${AIRSHIP_TOKEN}", "site": "${AIRSHIP_SITE}",
    "app_version": "1.0.0", "enabled_features": ["contacts", "tags_and_attributes"],
    "in_app_automation": { "enabled": true, "start_paused": true } },
  "steps": [ { "op": "create" }, { "op": "event", "name": "app_opened" } ] }
```

| Op | Members | Web SDK call |
| --- | --- | --- |
| `privacy.enable`, `privacy.disable` | `features` | `privacyManager.enable`, `disable` |
| `data_collection` | `enabled` | `setDataCollectionEnabled` |
| `create` | | `create` |
| `contact.reset` | | `contact.reset` |
| `contact.identify` | `id` | `contact.identify` |
| `contact.tags` | as `channel.tags` | `contact.editTags` |
| `contact.attributes` | `set`, `remove` | `contact.editAttributes` |
| `contact.subscriptions` | `scope`, `subscribe`, `unsubscribe` | `contact.subscriptions.edit` |
| `locale.set` | `language`, `country` | `locale.set` |
| `channel.tags` | `group`, and `set`, `add` or `remove`, or `groups` | `channel.editTags` |
| `channel.attributes` | `set`, `remove` | `channel.editAttributes` |
| `channel.subscriptions` | `subscribe`, `unsubscribe` | `channel.subscriptions.edit` |
| `channel.id` | `save_as` | `channel.id`, kept under `saved` in the result |
| `iaa.paused` | `value` | `setPaused` |
| `iaa.display_delegate` | `ready` | `setDisplayDelegate`, whose readiness callback answers `ready` |
| `screen` | `name` | `analytics.trackScreen` |
| `event` | `name`, `value`, `properties`, `transaction_id`, `interaction_type`, `interaction_id` | `new CustomEvent(...)` and `track` |
| `identifiers` | `add`, `remove` | `analytics.associatedIdentifiers.edit` |
| `flag.get` | `name` | `featureFlags.get` |
| `flag.interaction` | `name` | `featureFlags.get` and `trackInteraction` |
| `preference_center.list` | | `preferenceCenters.list` |
| `preference_center.get` | `id` | `preferenceCenters.get` |
| `wait` | `ms` | |
| `wait_for` | `what`, `timeout_ms` | `idle`, `scene` or `no_scene` |
| `shot` | `name` | |
| `click` | `text`, `index` from 0, or `at` | |
| `drag` | `from`, `to`, `steps`, `step_ms`, `hold_ms`, or `points`, `hold_ms` | |
| `wheel` | `at`, `dx`, `dy` | |
| `type` | `label`, `text` | |
| `key` | `key` | `Escape`, `Enter`, `Tab`, `ArrowLeft`, `ArrowRight`, `Space` |

- `${NAME}` is taken from the environment. The run does not start when one is missing.
- `site` is `eu`, `us` or the base URL of a mock.
- `idle` means that no request is in flight and none started for 500 ms.
- An unknown op stops the run with an error that names it. This tool finds it before the browser starts.
- A failed step does not stop the run unless it has `"required": true`. `create` is always required.
- Mouse and key input is synthetic input inside the headless page. Nothing touches the real pointer or keyboard.

`groups` edits several groups in one edit, `{ "device": { "set": ["desktop"] }, "loyalty": { "add": ["gold"] } }`. `subscribe` and `unsubscribe` are lists of list ids.

`live_check` does not know `contact.tags`, `contact.subscriptions`, `channel.attributes`, `channel.subscriptions`, `identifiers`, `flag.get`, `flag.interaction`, `preference_center.list` and `preference_center.get` yet, nor the member `groups` and the members of `event` after `properties`.

A point is `[x, y]` in pixels from the top left corner of the viewport.

`click` with `at` clicks a point. It is for what has no text, such as a page dot or the shade around a modal.

`drag` presses the left mouse button at the point `from`, moves to the point `to` in `steps` equal parts, one every `step_ms`, rests there for `hold_ms`, and releases. The defaults are 20 parts, 20 ms and 400 ms.

A drag with a shape has `points` instead, a list of `[x, y, ms]`. It presses at the first point and reaches each further point `ms` milliseconds after the one before it. The `ms` of the first point is a wait between the press and the first move, on top of the second point's own `ms`. Such a drag rests at its end only when `hold_ms` says so.

A `drag` returns `late_ms`, the longest delay of any of its events. The page saw a slower movement than the step describes when that number is large.

`wheel` turns the mouse wheel once over the point `at`. `dx` and `dy` are pixels as a browser counts them, 0 and 120 by default. A positive `dy` shows what is further down.

One op exists only here, and a flow that uses it cannot be run by the other tools. `web.eval` has `expression`, the body of `async (sdk) => { ... }`, and an optional `save_as`.

A promise of the SDK that has not settled after `--pending-after` is noted on the step as `pending`, and the run goes on. Setting the display delegate before `create` is such a call.

### Result

```json
{ "flow": "desktop-flow", "runner": "web",
  "steps": [ { "index": 0, "op": "create", "ok": true, "ms": 52, "skipped": false, "error": null, "note": null } ],
  "saved": { "channel_id": "..." },
  "delegate_calls": [ { "t_ms": 1473, "callback": "isMessageReadyToDisplay", "message_id": "...", "answer": true } ],
  "opened": [ { "t_ms": 12708, "url": "https://tidewater.example/fares", "target": "_blank" } ] }
```

`opened` has one entry for each address that the scene asked the host to open. `url` is the address as the scene names it. `target` is the target of the `window.open` call or of the link, and `null` when it has none. For a tab from the page of a web view, `url` is the address that the browser resolved, and `target` is the tab's name or `_blank`.

With `--hide-urls`, `url` is only the scheme, for example `https`, and `null` for an address that names none. The option changes nothing else. The recording, the trees and the outlines still name the addresses in the scene.

This runner adds `t_ms`, `pending`, `settled_t_ms` and `returned` to a step, `arguments` to a delegate call, and these members to the result: `mode`, `site`, `script_url`, `sdk_script`, `origin`, `page`, `viewport`, `background`, `font`, `host_css`, `html_attributes`, `embedded`, `color_scheme`, `sdk_options`, `pictures`, `blocked`, `web_sockets`, `shots`, `storage`, `harness_errors`, `end`, `profile_left`, `error`, `requests`. `storage` holds names only: the keys of `localStorage` and `sessionStorage`, the IndexedDB databases, the cookies, the caches and the service workers the SDK created.

### Tree

```json
{ "viewport": { "w": 480, "h": 640 },
  "nodes": [ { "path": "0/0/0/1", "kind": "label", "text": "Welcome aboard", "x": 48, "y": 152, "w": 191.63, "h": 28.8,
    "color": "#1b2a38ff", "background": null, "font_family": "sans-serif, \"sans-serif\"", "font_size": 24,
    "font_weight": 700, "radius": [0, 0, 0, 0], "opacity": 1 } ] }
```

The kinds are `container`, `label`, `button`, `image`, `icon`, `pager`, `indicator`, `input`, `toggle`, `checkbox`, `radio`, `dropdown`, `scrollbar`, `video`, `web`, `shade` and `other`. Colours are written like `#ffffffff`. A member that cannot be read, or that the kind does not have, is `null`. The `text` of a control without an accessible name is empty. The `text` of a text field or a dropdown is what is in it, and `name` is the name the browser computes for it: its label, else its `title`, else its placeholder. The nodes are in drawing order.

The text of a label has every word in it, those of its links and of its bold, slanted, struck and marked parts too. A link in a label is a `button` of its own, as high as its lines. A marked part is a `container` with the colour behind it, one for each line it is on, and `marked` has its words. The other formatted parts are no nodes. A link that begins and ends on different lines is as wide as its words, without the blank at the end of a line.

What stands in a checkbox, a radio button or a toggle that is made of a layout is listed as nodes, as anywhere else. What the SDK draws for its own checkbox or switch is part of the control. A box that the SDK draws around a control at the same place, or as the frame around a text field, is no node of its own. The control has its fill, its corners and its border. The box stays when the control lets it show. The fill of a checkbox is that of the shape the SDK draws for it. After an `indicator` each of its dots is a `container`. A `scrollbar` is listed when it takes room, without colours, because the page does not tell them.

The tool walks the elements the SDK added to the page, shadow roots and same-origin frames included. It adds `visible`, `tag` and, where they apply, `role`, `item_id`, `src`, `loaded`, `natural`, `fit`, `name`, `placeholder`, `input_type`, `multiple`, `options`, `checked`, `background_image`, `border`, `shadow`, `marked`, `text_align` and `line_height`. The file also has `rings`, the outlines on show, each with the rectangle of its element and its `style`, `width`, `offset` and `color`. The browser's own focus ring has the style `auto`. It also has `fonts`, the fonts the browser really drew with per computed font family.

`visible` is false for a node that is hidden, fully transparent, or cut away entirely by an ancestor that clips or by the viewport. The pages of a pager other than the current one are listed that way, at the place the browser laid them out. A text that is cut away in part has the member `shown`, with `x`, `y`, `w` and `h` of the part that is left.

`radius` holds the radii of the top left, top right, bottom right and bottom left corner, as a viewer sees them. The SDK may round a dialog on an element that paints nothing and cuts what is inside. A painted box that fills such an element is listed with that element's radius. Radii that do not fit beside each other on a side are written as the browser draws them, which is all four smaller by the same factor. So a bar of 46 pixels with radii of 40 pixels at its top corners only keeps them. A corner that is wider than high is a list of its two radii, across and down. A button that draws no words has `color` null, also when it has a name that is read out.

## What was measured

Web SDK 2.25.2 in headless Edge 159 on Windows, 480x640, origin `http://localhost:8080`, against the mock. Each line was seen in a run of this tool. The protocol itself is described in `docs/protocol/mock-server.md`.

### Start and requests

- The SDK works against the mock. The desktop flow passes all 24 steps with no violation and nothing blocked.
- Nothing is sent to an API host before `create`. `create` resolves to an object with the channel id.
- The API host for site `eu` is `aswpapieu.com` and for site `us` `aswpapius.com`. The SDK ignores the API URLs that remote data names and keeps using that host. It does use the audience check URL from remote data as it stands.
- The API requests are cross-origin and carry credentials, so the browser sends a preflight first. The tool's answer to it sets no lifetime. The browser keeps the answer for a few seconds, and a further request to the same address within that time has no preflight of its own. The longest such gap was 4.9 seconds.
- With analytics off, a registration has `web_sdk_version` as the only member of `web` and no `app_version`. With analytics on at `create` it also has `app_version`, `user_agent_string`, `browser_name`, `browser_version` and `browser_type`, and the SDK sends a `session` web event. Enabling analytics later sent no registration update within 4 seconds.
- Events are uploaded in batches, between half a second and a good second after they were recorded. A flow that turns data collection off sooner loses them. The desktop flow does that to the resolution of its scene.
- Each time in-app automation goes from on to off, through the privacy manager or through data collection, the SDK logs one uncaught error that says so.
- `setDataCollectionEnabled(false)` sends a registration update that clears the channel's tags and resets the contact. `setDataCollectionEnabled(true)` afterwards enables six features, not the ones that were on before.
- After a reload the SDK starts from its stored channel by itself and keeps its session id.
- With `--profile`, a later run into the same directory starts with what the SDK stored. The SDK keeps its channel. A second and a third run within the same minute sent no request to an API host.
- After three runs of the desktop flow into the same `--profile` directory, no file in it held one of the SDK's five scripts or named its address. With Edge's usual caches four of them were there as whole files after the first run, and the cache for compiled code held files of up to 664 kB after the second.
- The SDK created no cookie and no `localStorage` key. It created one `sessionStorage` key and three IndexedDB databases.

### Privacy, events, push

- `enabledFeatures` together with `dataCollectionOptInEnabled` keeps the SDK from starting. `window.UA` rejects and no API request is made.
- With `dataCollectionOptInEnabled` alone, `create` rejects until a feature is enabled or data collection is turned on.
- `track()` rejects before `create` and while analytics is off. Otherwise it resolves to nothing.
- A custom event without an interaction gets the page URL as `interaction_id` and `url` as `interaction_type`.
- Without push set up, `getNotificationPermission()` returns `"prompt"`. `channel.optOut()` resolves to nothing and sends a registration update with `opt_in` false.

### In-app automation

- Each of the three delegate callbacks gets one argument, the details of the message with `id` and `name` and, when the schedule has them, the campaigns, the message type and the extras. Readiness is asked first, the will-display callback follows within 4 ms, and the finished callback comes about 300 ms after the dismissal.
- A message whose readiness callback answered false is not asked again within the page load. Nothing tried brought it back: 70 seconds of waiting, another event, a screen view, focus changes, pausing and resuming, another message shown in between. After a reload the SDK reports it as `interrupted` with a display time of zero, and a new trigger event asks again.
- A message triggered while automation is paused is kept. `setPaused(false)` shows it, once after 102 ms and once after 11 ms.
- The display interval is 0 by default. It counts from the end of the previous display.
- A `url_match` trigger fires once per page load, from the address the page had when the SDK's script loaded. `history.pushState`, a hash change and `history.back()` do not fire it. Its predicate sees `source` (the whole address), `pathname`, `search` with its question mark, `hash` with its number sign, `search_params` as a list of values per name, and the groups that `path_groups` and `hash_groups` patterns such as `/shop/:item` capture. A `path_groups` pattern that does not fit the path keeps the trigger from firing.

### Which messages are shown

- Scenes are shown as a modal, a banner or embedded content, with pagers and forms.
- Classic banners, modals, full-screen messages and HTML messages are not shown. The trigger fires and the audience check is made. Then the SDK logs one uncaught error and draws nothing, reports nothing and calls no delegate callback.
- A video is a frame with the video site's embed address. A `web_view` is a frame with the URL as its source. A custom view is an empty box of the layout's size, handed to the custom view delegate.
- A dropdown is a native single-choice select, reported as `single_choice`.
- A text input with AI inference settings is shown as a plain text input. No request for an inference is made, and a pager that branches on its result stays on its page.
- A scene whose image cannot be loaded is not shown.
- A button whose label lacks its `type` member is drawn without text.

### How a scene is drawn

- In the page's own DOM, appended to the body. No shadow root and no frame. Styles come from style elements the SDK adds to the head.
- A modal has a fixed container of the viewport's size with `z-index` 9999, an element with `role="dialog"` and `aria-modal="true"`, a shade and the dialog box. A banner scene has `role="region"`.
- Sizes are percentages of the viewport. 90% by 70% in 480x640 is a box of 432x448 at 24, 96.
- The shade is the placement's `shade_color`. A placement without one has no shade.
- The `window_size` and the `orientation` of a placement selector follow the viewport and not the screen, which was 800x600 and landscape in every run. The size class comes from the longer side of the viewport, small below 1024 and large from 1920 on. At 600x1023 a `small` selector applied and at 600x1024 it did not. At 1919x900 a `large` selector did not apply and at 1920x900 it did. `displayBreakpoints` moves both limits. A square viewport counts as portrait.
- A scene inherits the font of the page. A label without font families is drawn in the page's font, which is the browser's default serif on the harness page unless `--font` names another. `sans-serif` is Arial on Windows.
- The rules of the page's stylesheet apply to a scene too. What the SDK sets itself stays: a stylesheet with rules for `button` and `input` changed neither the background nor the border of a scene's close button and text input. What the SDK does not set comes from the page. A letter spacing on the body spaced out every label of a scene but not its text input, and a rule for `*` changed the `box-sizing` of many of its elements.
- A label's line is 1.2 times its font size high, whatever line height the page has. A text input and a dropdown take the family and the size of the page's font, not those of their own text appearance. Its colours they do use. Where a layout asked for 15 px they were 16 px on the harness page, and 13 px on a page set to 13 px.
- A modal fades in over 200 ms and out over 300 ms. A pager slides for 500 ms. A banner slides in over 300 ms.
- A placeholder has the layout's `place_holder_color`. Without one it has the colour of the text and not the browser's grey.
- A modal takes the focus when it opens, and Tab stays inside it. A pager with two pages or more takes the focus to its current page when the scene opens and at every page change. It does so in a banner and in an embedded scene too, which take no focus otherwise. A modal without such a pager gives the focus to its first tab stop, for example the box around a pager with one page, a scroll area, a link or a form control, and to the dialog itself when there is none. It passes over a web page, a video and a view of the app. Tab then comes to the video, if it has controls, and to the view of the app. It comes to a web page only between two other tab stops of the modal, and never to one that is the first or the last. In the fixture with the YouTube video it stayed on the body of the harness page.
- What marks the focus depends on the element. A page has no mark. A scroll area has an outline of 2 pixels in `#0078d7` inside its edge, so a modal whose scroll area comes first shows that outline as soon as it opens. A text input and a dropdown have no outline, and their border keeps 0.7 of its opacity. Buttons, links and the dialog have the browser's own focus ring.
- Escape dismisses a modal and not a banner. A click outside dismisses only when the layout says so.
- Dark selectors of a layout follow the browser's colour scheme by default. `matchBrowserDarkMode: false` keeps the light colours.

### Turning pages, the wheel and the keys

- A person turns the page of a pager with a drag, or with a button that the layout provides for it. The arrow keys, Space, Enter, the wheel and a click on a page dot do not turn it.
- A drag starts with the first move that is 8 pixels or more away from the press on one axis. The page follows it if that move went further sideways than up or down. It jumps these first pixels and then follows the pointer one to one, or by 0.35 of the distance where no further page is.
- The reach of a drag is its distance from the press to the release plus 200 ms times its speed. The page turns if the reach is more than a quarter of the pager's width. The speed is taken from the record before the last one to the release. The press is a record, and so is each move of the drag that comes more than 30 ms after the last record. This rule gives the measured page for each of 650 drags.
- So a slow drag turns the page from just under a quarter of its width on. With 20 moves of 20 ms and a rest of 400 ms, a page 400 pixels wide turned at 95 pixels and not at 90, and a page 200 pixels wide turned at 48 pixels and not at 40. A quick drag needs less. On the wide page 30 pixels in 48 ms turned it, and 30 pixels in 100 ms did not. A drag that went 200 pixels and came back to 10 did not turn the page. A drag to the right on the second page turns back to the first.
- After the release the page slides for 500 ms with `cubic-bezier(0.25, 0.46, 0.45, 0.94)` from where it is, to the next page or back. After a button or a timer it slides the same way. A drag that starts during a slide stops it, and how far the page is from its place then counts for the reach.
- A drag that starts on a button turns the page and does not press the button. After 3 to 7 pixels sideways, or 25 pixels down inside the button, the release still pressed it. With `disable_swipe` the page does not move, and 10 pixels sideways still pressed the button.
- A tap on a page lasts less than 400 ms and moves 30 pixels at most. A longer press is a hold. A swipe up or down goes 250 pixels or more in a straight line and at most 15 degrees off the vertical, at any speed. `disable_swipe` does not forbid it.
- The pager is a live region with `aria-live="polite"` and `aria-atomic="true"`, so a screen reader hears the new page. The number of the page is in no element, also where an indicator asks for `announce`.
- The wheel scrolls the content of a page by its own number of pixels and stops at the end. Sideways it does nothing. A page that is lower than its content has the browser's own scroll bar at the right edge.
- A click on a page dot gives the dot the focus and a focus ring. Enter, Space and the arrow keys do nothing there.
- In `flows/pointer-scene.json` the first Tab goes to the scroll area of the current page. The next Tab goes to the scroll area of the page that is off screen. The pager does not follow, and no outline is visible.

### What a scene opens

- A button whose `open_external_url_action` is a URL calls `window.open` with that URL and `_blank`. That holds for `https:` and `mailto:` alike, and also when the button dismisses the scene.
- The action opens nothing when its value is an object with a `url` member, when the layout names it `^u`, or when its URL is relative. The tap is still reported.
- `deep_link_action` opens nothing. The SDK logs one uncaught error that says so.
- A markdown link in a label is an element that the browser follows. Its target is `_blank`. The SDK neither calls `window.open` for it nor cancels the click. A bare address in the text becomes such a link too.
- The frame of a web view has no `sandbox` attribute, so its page can open tabs. A web view with a `data:` URL stays empty, since the SDK sets no source on its frame.

### Events of a scene

- A scene with a pager and a form reports `in_app_page_view`, `in_app_form_display` and `in_app_display` when it opens, `in_app_button_tap` for a button, `in_app_pager_completed` when the last page is reached, `in_app_form_result` for a submitted form, and `in_app_resolution` with `in_app_pager_summary` at the time of the finished callback. It also sends one `web_impression` to the metered usage endpoint.
- Every dismissal of a shown scene is reported as `user_dismissed`. That includes a button with a dismiss or cancel behaviour and a banner whose time ran out.
- A button with a cancel behaviour also ends the schedule. A further trigger event did not ask the delegate and showed nothing within 6 seconds, in the same page load and after a reload of the page. After a button with a dismiss behaviour the same event showed the scene again in both cases.
- A branching pager reports a `page_count` of -1 and no `in_app_pager_completed`.
- The response type of a form's layout goes into `form_response_type` as it stands and is left out when the layout has none. The submitted form's own `response_type` was `user_feedback` with `user_feedback`, `feedback` and no response type in the layout.
- A text input for an email address is reported as `email_input`.

## Limits

- One browser and one platform were measured. Fonts and default sizes differ in other browsers.
- Push was not measured. The harness page has no service worker script and no push subscription.
- A link in the page of a web view that starts another program, such as a `mailto:` link, is not stopped. This follows from how the tool works and was not tried.
- A blocked video frame shows the browser's own placeholder. `--allow-host` lets the video site through when a picture of the player is wanted.
- The order of some neighbouring requests and of events inside one batch changes from run to run.
- One picture of 143 that show a control on an opaque background lacked the box of a dropdown, although its tree names the box with border and colour. Nine more runs of that scene showed the box. The cause is not known. When a picture looks wrong, compare it with its tree and run the flow again.
- A browser profile is sometimes still locked by Windows when a run ends. The tool then leaves it, says so in `result.json` under `profile_left`, and removes it at the next run into the same directory.
