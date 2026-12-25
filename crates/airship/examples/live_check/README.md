# live_check

`live_check` runs a flow file with this SDK and without a window. It records every request that the SDK sends and every answer, and it saves what the project serves. Run it against an Airship project or against the mock server.

## Run a flow

A run against an Airship project changes that project. The SDK registers a channel there, which may affect your bill. The steps then act on that channel and on the contact of the user that the flow identifies. Use a test user.

```sh
cargo run -p airship --example live_check -- --flow tools/flows/desktop-flow.json --out live-check-out
```

| Argument | Meaning |
| --- | --- |
| `--flow FILE` | The flow file |
| `--out DIR` | The directory for the files of the run. The tool creates it. In a directory that exists, the tool replaces `requests.jsonl`, `result.json`, `automations.json`, `remote-data`, and `scenes`, and leaves everything else alone |
| `--storage DIR` | The directory in which the SDK keeps its state. The tool creates it. Without this argument, each run is a fresh install in a temporary directory, and the tool removes that directory at the end |

When the tool creates one of these two directories, it puts a `.gitignore` with the single line `*` there, so git ignores the whole directory. A directory that existed before gets no such file. If you name one inside a repository, tell git yourself to ignore it.

`--help` prints the arguments and the exit codes.

All configuration comes from the `config` of the flow, which names environment variables as `${NAME}`. The flows in [tools/flows](../../../../tools/flows) name these variables:

| Variable | Value |
| --- | --- |
| `AIRSHIP_APP_KEY` | The app key |
| `AIRSHIP_TOKEN` | The app token |
| `AIRSHIP_SITE` | `eu`, `us`, or the address of a mock server, such as `http://127.0.0.1:8400` |
| `TEST_USER` | The id of the user that `desktop-flow.json` identifies |

If a variable that the flow names is not set or is empty, the tool names the variable and does not start. It sends nothing and leaves the output directory as it was.

The tool does not start either when the value for the app key or for the site has the wrong form. It does not repeat that value, because the token may stand in the wrong variable.

The tool never prints the app token and never writes it to a file. [What the tool removes](#what-the-tool-removes) has the rules.

| Exit code | Meaning |
| --- | --- |
| 0 | Every step worked, every request got an answer with a status below 400, and the SDK shut down in order. A step that needs a window is skipped, and does not count as failed |
| 1 | A step failed, a request was refused with status 400 or above or got no answer, the run was interrupted, or the SDK did not shut down in order |
| 2 | The tool could not run the flow. The arguments are wrong, a file cannot be read or written, the flow is not valid, a variable is missing, or the SDK refuses the configuration |

A refused request counts even when the SDK recovers from it, as it does when the token of the contact has expired and it asks for a new one.

## Run it against the mock server

Start the mock server. It prints its address, its app key, and its app token.

```sh
cargo run -p airship-mock-server -- --port 8400
```

In a second terminal, set the variables to the values that the mock server printed, and run the flow.

```sh
export AIRSHIP_APP_KEY='<app key>'
export AIRSHIP_TOKEN='<app token>'
export AIRSHIP_SITE=http://127.0.0.1:8400
export TEST_USER=user-1
cargo run -p airship --example live_check -- --flow tools/flows/desktop-flow.json --out live-check-out
```

The default data of the mock server has no automation that starts on the screen `home` or on the event `app_opened`. Step 16, `wait_for scene`, therefore fails, and the exit code is 1.

## Stop a run

Press Ctrl+C to end a run early. The tool starts no further step. It shuts down the SDK, writes every file, and removes the temporary install, as it does after the last step. This usually takes less than a second, and up to half a minute when the server does not answer. A second Ctrl+C does not make it faster.

The exit code is 1. The tool prints at which step the run was interrupted, and `result.json` says so under `interrupted`. While it shuts down, the SDK sends the changes and events that are queued, but it gives up an open request for remote data. The tool lists such a request as one without an answer.

If you end the tool in any other way, such as closing the terminal or killing the process, it cannot clean up. It leaves this behind:

- In the output directory, only `requests.jsonl`. The file ends before the first request that was still open, so it also lacks later requests that have an answer.
- In the temporary directory of your system, a directory whose name begins with `live-check-`, if the run had no `--storage`. It holds the token of the contact and its id. Delete it.

## Read what a run prints

That run prints a table like this one:

```text
live_check: flow desktop-flow, 24 steps, against mock server at http://127.0.0.1:8400, as a fresh install
 #  op                    result      ms  http           note
    (start)                               200            sent by the SDK on its own when it started
 0  privacy.disable       ok           6  -              enabled: tags_and_attributes, contacts
 1  privacy.enable        ok           9  -              enabled: tags_and_attributes, contacts
 2  create                ok          47  201 200x2 304  channel f7c02796-3313-41ac-8eea-a2f179083690
 3  contact.reset         ok          24  200x2 304
 4  privacy.enable        ok          14  -              enabled: tags_and_attributes, contacts
 5  contact.identify      ok          11  200x2 304
 6  contact.attributes    ok           5  200
 7  locale.set            ok           5  200x3
 8  channel.tags          ok          13  200
 9  channel.id            ok           0  -              f7c02796-3313-41ac-8eea-a2f179083690
10  privacy.enable        ok           7  200x2          enabled: in_app_automation, tags_and_attributes, contacts, analytics
11  iaa.display_delegate  ok           0  -
12  iaa.paused            ok           0  -
13  screen                ok           0  -
14  event                 ok          20  -
15  wait_for              ok        1148  200x2
16  wait_for              FAILED   10026  -              no in-app message came up within 10000 ms (schedules: 1 executing, 7 idle)
17  shot                  skipped      0  -              needs a window
18  click                 skipped      0  -              needs a window
19  type                  skipped      0  -              needs a window
20  key                   skipped      0  -              needs a window
21  wait                  ok         505  -
22  data_collection       ok          30  200x2          nothing is enabled
23  privacy.disable       ok           7  -              nothing is enabled

4 of the 24 steps need a window and were skipped
1 step failed:
  16 wait_for: no in-app message came up within 10000 ms (schedules: 1 executing, 7 idle)
no in-app message was handed over for display
  in the embedded view home_hero: 690b91b4-fbe4-5ce6-a011-2becebf3151a "Home hero"
  schedules in the engine after the last step: 8 idle
the project serves 8 automations in 6 answers with remote data: 6 messages, of which this SDK can display 6
22 requests recorded; 15 files in live-check-out
```

| Column | Meaning |
| --- | --- |
| `#` | The index of the step, counted from 0 |
| `result` | `ok`, `FAILED`, or `skipped` |
| `ms` | How long the call into the SDK took. For `wait` and `wait_for`, how long the tool waited |
| `http` | The status of each request that started during the step, in the order in which the requests started. `200x2` stands for two answers with status 200 in a row, `err` for a request without an answer, and `-` for no request |
| `note` | What the step found, or why it failed |

The rows `(start)` and `(end)` hold the requests that the SDK sends on its own before the first step and while it shuts down. The tool prints such a row only when it has requests.

The lines below the table hold these facts:

- Which steps failed, and why.
- Each request that was refused or got no answer, with the step during which it started, and the error of a shutdown that did not work.
- Which in-app messages the SDK handed over for display, and which ones it put into an embedded view.
- How often the SDK called each callback of the display delegate.
- In which states the schedules of the SDK's engine are after the last step.
- What the project serves, and which messages this SDK cannot display.

### A step can be `ok` although the server refused its request

Most calls into the SDK only queue a change. The SDK sends it later, and the call does not return what the server says. The step is `ok` when the call worked. If the server then refuses the request, the tool names the request below the table and exits with code 1.

### A request belongs to the step during which it started

Most calls into the SDK return before the SDK sends anything. After each step, the tool therefore waits until every request has its answer and the SDK has neither started nor finished a request for 150 ms. It waits for 5 seconds at most. The tool does not wait after `wait`, after `wait_for`, or after a step that needs a window.

A request that starts later belongs to the step that runs at that time. Analytics gathers events for half a second before it sends them. In the table above, the event of step 14 leaves during step 15.

## Write a flow file

A flow is a JSON object with a `name`, a `config`, and a list of `steps`. Each step is an object with an `op` and the members of that op.

```json
{
	"name": "sign-in",
	"config": {
		"app_key": "${AIRSHIP_APP_KEY}",
		"token": "${AIRSHIP_TOKEN}",
		"site": "${AIRSHIP_SITE}",
		"app_version": "1.0.0",
		"enabled_features": ["contacts", "tags_and_attributes"],
		"in_app_automation": {"enabled": true, "start_paused": true}
	},
	"steps": [
		{"op": "create"},
		{"op": "contact.identify", "id": "${TEST_USER}"},
		{"op": "wait_for", "what": "idle", "timeout_ms": 15000}
	]
}
```

| Member of `config` | Value |
| --- | --- |
| `app_key` | The app key, which has 22 characters of `A-Z`, `a-z`, `0-9`, `_`, and `-`. Required |
| `token` | The app token. Required |
| `site` | `eu`, `us`, or the `http` or `https` address of a mock server. Required |
| `app_version` | The version of the app that the SDK reports. The SDK's default is `0.0.0` |
| `enabled_features` | The features that are on before a step changes anything. The SDK's default is all of them |
| `in_app_automation` | An object with the members `enabled` and `start_paused`. The SDK's defaults are `true` and `false` |

The tool names any other member of `config` in a note, and does not use it.

| Op | Members | Call in this SDK | Call in the Web SDK |
| --- | --- | --- | --- |
| `privacy.enable` | `features` | `privacy().enable(features)` | `sdk.privacyManager.enable(...features)` |
| `privacy.disable` | `features` | `privacy().disable(features)` | `sdk.privacyManager.disable(...features)` |
| `data_collection` | `enabled` | `set_data_collection_enabled(enabled)` | `sdk.setDataCollectionEnabled(enabled)` |
| `create` | None | `create()`, which waits until the channel exists | `sdk.create()` |
| `contact.reset` | None | `contact().reset()` | `sdk.contact.reset()` |
| `contact.identify` | `id` | `contact().identify(id)` | `sdk.contact.identify(id)` |
| `contact.attributes` | `set`, an object of texts and numbers, and `remove`, a list of names | `contact().edit_attributes()`, then `set`, `remove`, and `apply` | `sdk.contact.editAttributes().set(name, value).remove(name).apply()` |
| `locale.set` | `language`, and optionally `country` | `locale().set(locale)` | `sdk.locale.set({language, country})` |
| `channel.tags` | `group`, and the lists `set`, `add`, and `remove` | `channel().edit_tags()`, then `set`, `add`, `remove`, and `apply` | `sdk.channel.editTags().set(group, tags).apply()` |
| `channel.id` | `save_as`, which is `channel_id` when absent | `channel().id()` | `sdk.channel.id()` |
| `iaa.paused` | `value` | `in_app().pause()` or `in_app().resume()` | `sdk.components.inAppAutomation.setPaused(value)` |
| `iaa.display_delegate` | `ready`, which is `true` when absent | `in_app().set_display_delegate(delegate)` | `sdk.components.inAppAutomation.setDisplayDelegate(delegate)` |
| `screen` | `name` | `track_screen(name)` | `sdk.analytics.trackScreen(name)` |
| `event` | `name`, `value`, a number or `null`, and `properties`, an object | `analytics().track(event)` | `new sdk.CustomEvent(name, value, properties).track()` |
| `wait` | `ms` | None. The tool sleeps | None |
| `wait_for` | `what`, and `timeout_ms`, which is 10000 when absent | None. The tool watches the SDK | None |
| `shot`, `click`, `type`, `key`, `drag`, `wheel` | Any | None. The tool skips the step with the note `needs a window` | None |

These rules apply to every flow:

- A text value may contain `${NAME}`. The tool takes the value from its environment. It does not read that value for more names.
- A feature is `push`, `in_app_automation`, `tags_and_attributes`, `contacts`, `feature_flags`, or `analytics`. A list of features may also hold `all` or `none`.
- A step that fails does not stop the run, unless the step has `"required": true`. `create` is always required. The steps after a required step that failed do not run.
- If a flow has an op that the tool does not know, the tool names the op and exits with code 2 before it sends anything.
- `channel.id` puts the id under the name `save_as` into the member `saved` of `result.json`.

`wait_for` waits for one of three states, and fails when `timeout_ms` is over.

| `what` | The step succeeds when |
| --- | --- |
| `idle` | Every request has its answer, and the SDK has neither started nor finished a request for 750 ms |
| `scene` | The SDK has handed over an in-app message for display, and the message is still held. The next section says what that means |
| `no_scene` | No in-app message is held |

The flow format asks `idle` for 500 ms without a new request. The tool waits for 750 ms, because a window of 500 ms could end just before analytics sends the events that it gathered.

## See which messages would be on screen

The tool draws nothing. It gives the SDK a renderer and a custom message delegate. Both hold each message that the SDK hands over until the run ends. To the SDK, a held message is on screen, so the SDK keeps other messages waiting as it does while a window shows one.

- `result.json` lists each such message under `ready_to_display`, with the members `t_ms`, `id`, `name`, `type`, `presentation`, `message_type`, `priority`, and `handed_to`. `handed_to` is `renderer` or `custom_message_delegate`.
- `iaa.display_delegate` sets a display delegate that logs each call under `delegate_calls`, with the members `t_ms`, `callback`, `message_id`, and `answer`. `callback` is `isMessageReadyToDisplay`, `messageWillDisplay`, or `messageFinishedDisplaying`. `ready` is what `isMessageReadyToDisplay` answers.
- The SDK does not hand over a message for an embedded view. It puts the message into the list of that view. After each step, the tool reads the list of every embedded view that the remote data names, and writes what it finds under `embedded`.

When the run ends, the tool tells the SDK that each held message is not displayable, with the reason `live_check has no window`. The call of `messageFinishedDisplaying` that follows has `"at_end": true`. The SDK counts no execution for a message that is not displayable, and keeps its schedule off until the definition of the schedule changes. That matters only with `--storage`, where the next run is the same install.

The tool never tells the SDK that the user saw a message or did something in it.

## Read the files of a run

| File | What it holds |
| --- | --- |
| `requests.jsonl` | Every request and its answer |
| `result.json` | The steps and what the tool saw in the SDK |
| `remote-data/NNNN-app.json`, `remote-data/NNNN-contact.json` | Each answer with remote data and status 200, as the SDK received it. `NNNN` is the `seq` of the request |
| `automations.json` | Every automation in the remote data, in words |
| `scenes/<id>.json` | Each in-app message, as an object with `display_type` and `display` |

### `requests.jsonl`

The file has one JSON object on each line and one line for each request, in the order in which the requests started. The tool writes a line as soon as the request and every request before it have ended.

| Member | Value |
| --- | --- |
| `seq` | The number of the request, counted from 1 |
| `t_ms` | The milliseconds from the start of the recorder to the start of the request |
| `recorder` | `gpui`. A recording of the Web SDK in this format has `web`, and one of the mock server has `mock` |
| `method`, `url`, `path` | What the SDK sent |
| `query` | The decoded query as an object. A name that repeats keeps its last value |
| `headers`, `response_headers` | Objects with the names in lower case |
| `body`, `response_body` | The parsed value when the body is JSON, `{"text": "..."}` for other text, `{"base64": "..."}` for bytes, and `null` for an empty body |
| `status` | The status of the answer, or `null` when no answer came |

### What the tool removes

These rules apply to the recording, to every other file, and to everything that the tool prints, including the error for a flow that it refuses.

- The value of an `authorization` header becomes `<redacted>`.
- Every occurrence of the app token becomes `<token>`, also where the token is escaped for JSON or percent-encoded. The value of a variable becomes `<token>` too when the flow names the variable, the name contains `TOKEN`, `SECRET`, or `PASSWORD`, and the value has 16 characters or more.
- The server answers an identify request with a token for the contact. From that answer on, every occurrence of that token becomes `<contact-token>`. The tool learns a token from the top-level member `token` of a JSON answer, if the value has 16 characters or more.
- The id of a contact becomes `<contact-1>` for the first contact of the run, `<contact-2>` for the next one, and so on. A contact has the same stand-in everywhere in one run, so you can still see which contact a request is about. The next run starts again at 1. The tool learns an id from the path of a request, from the header `x-ua-contact-id`, and from every member `contact_id` in a JSON body, if the id has 16 characters or more.

Everything else stays as it is. That includes the id of the user and the attribute values, which come from your flow, and the channel id.

### `result.json`

| Member | Value |
| --- | --- |
| `flow` | The `name` of the flow |
| `runner` | `gpui-headless` |
| `site` | `eu`, `us`, or `mock server at` and the address |
| `steps` | One object for each step, with `index`, `op`, `ok`, `ms`, `skipped`, `error`, `note`, `t_ms`, and `requests`. `t_ms` is when the step began. Each request has `seq`, `t_ms`, `method`, `path`, `status`, and `error` |
| `saved` | What `channel.id` saved |
| `delegate_calls`, `ready_to_display`, `embedded` | See [the section about messages](#see-which-messages-would-be-on-screen) |
| `failed` | The number of steps that ran and failed |
| `stopped` | `true` when the run stopped at a required step that failed |
| `interrupted` | Where Ctrl+C ended the run, such as `during step 3, channel.tags`, or `null` |
| `problems` | One object for each request that was refused or got no answer, and for a shutdown that did not work, with `step`, `op`, `seq`, `method`, `path`, `status`, and `error`. Outside of the steps, `step` is `null` and `op` is `(start)` or `(end)`. For the shutdown, only `op` and `error` have a value |
| `schedules` | The schedules of the SDK's engine, with `id`, `name`, `group`, `state`, `states_seen`, `execution_count`, `priority`, `is_listed`, and `is_in_engine`. The tool reads them after each step, so `states_seen` misses a state that came and went within one step |
| `before_first_step`, `after_last_step` | The requests of the rows `(start)` and `(end)` |
| `shutdown` | How long the SDK took to shut down, and the error if the shutdown failed. The tool gives the SDK 10 seconds |
| `storage` | Whether the install stays, and where |
| `requests` | The numbers of requests that started, that got no answer, and that the SDK tried after the recording was closed |
| `project` | The numbers behind the line `the project serves`, and each message that this SDK cannot display. `app_answers` counts the answers with what the project serves to everyone |
| `files` | The files of the run |
| `notes` | What else the reader of the result needs to know |

The members after `delegate_calls` are additions of this tool to the result format, as are `t_ms` and `requests` in a step and `at_end` in a delegate call.

### `automations.json`

The remote data comes in two kinds of answers, one for the app and one for the contact. The tool builds this file from the newest answer of each kind. `listings` names every answer and its file, and `frequency_constraints` holds the constraints of the project. `notes` holds remarks, such as the trigger types in the remote data that this SDK never fires.

Each entry of `automations` has these members:

| Member | Value |
| --- | --- |
| `id`, `metadata`, `delay`, `start`, `end`, `priority` | As the remote data has them |
| `source` | `app` or `contact` |
| `kind` | The type of the schedule, which is `in_app_message`, `actions`, or `deferred` |
| `name` | The name of the message |
| `message_type` | The display type of the message, which is `layout`, `banner`, `modal`, `fullscreen`, `html`, or `custom` |
| `presentation`, `embedded_id` | Where a layout goes, which is `modal`, `banner`, or `embedded`, and the id of the embedded view |
| `schedule_message_type` | What the remote data calls `message_type`, such as `transactional` |
| `triggers` | For each trigger, the `type`, the `goal`, the `predicate` in words, and `fires_in_sdk`, which is `false` for a type that this SDK never fires. A trigger that combines others lists them under `children` |
| `audience` | The audience in words, or `everyone` when the automation has none |
| `limits` | `limit`, `interval_seconds`, and the `frequency_constraints` that the schedule names. `limit` is 1 when the remote data gives none, and `unlimited` when it gives 0 |
| `can_display`, `why_not`, `needs_from_app` | Whether this SDK can draw the message with nothing from the app, the reason when it cannot, and what the app has to supply. `can_display` is `null` when the automation has no message |
| `scene_file` | The file under `scenes` |
| `accepted_by_sdk` | Whether the SDK's engine listed the schedule during the run. The engine does not list a schedule that it cannot read. The value is `null` when the engine listed no schedule at all, as it does while in-app automation is off |
| `actions`, `deferred` | As the remote data has them, for an automation of that kind |

## Keep the install between runs

With `--storage DIR`, the SDK keeps its state in `DIR`, and the next run with the same directory is the same install. It has the same channel and the same contact.

```sh
cargo run -p airship --example live_check -- --flow tools/flows/desktop-flow.json --out live-check-out/first --storage live-check-install
cargo run -p airship --example live_check -- --flow tools/flows/sign-out.json --out live-check-out/second --storage live-check-install
```

The directory holds the token of the contact and its id. Keep it as safe as the app token.

The SDK also keeps the remote data there. The server answers 304 to a request for remote data that has not changed, and the run then does not receive that data. `automations.json` lists only what the run received.

| The run received | The tool prints | `automations.json` lists |
| --- | --- | --- |
| No remote data | `the SDK received no remote data in this run` | No automation |
| Remote data for the contact only | `the SDK received remote data for the contact only in this run` | The automations for the contact |

The second case happens when the contact changes on an install that has the remote data of the app. In both cases, the automations that the project serves to everyone are missing from the file. To list them, run the flow without `--storage`. A fresh install has no remote data, so the server sends it.

## Limits

- The recording has no line for a message of the push service. Those messages do not pass through the `Transport` of `airship-core`, which is where the tool records, and a flow has no member for a push server.
- The recording has only the headers that the SDK sets. It misses the headers that the HTTP client adds, such as `user-agent`, `host`, and `content-length`.
- An answer body is recorded as the SDK receives it, after decompression. A response header whose value is not UTF-8 is missing.
- `can_display` repeats the rules of `airship-scene-view` by hand, because that crate needs GPUI. `fires_in_sdk` repeats the trigger types of `airship-automation` by hand. Both can fall behind the crates.
- The tool reads schedules and embedded views after each step, not in between.
