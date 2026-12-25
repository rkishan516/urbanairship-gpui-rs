# Mock server protocol reference

What `airship-mock-server` accepts and answers. The request side was derived from the hosted Web SDK 2.25.2 and the Apache-2.0 Android and iOS SDKs, without looking at the client crates. A disagreement between a client crate and this page is therefore worth checking against the reference.

**Unconfirmed** marks anything the reference material does not settle. The server's side of a conversation is visible there only through what the client reads, so exact status codes are the mock's choice wherever the client only tests for a class of codes.

## Rules for every request

Checks run in this order. The first group that fails decides the status.

| Status | Checked |
| --- | --- |
| 404, 405 | The path exists and the method fits |
| 401 | Credentials |
| 404 | The app key in a remote-data path |
| 406 | `Accept` |
| 400 | Headers and query. A repeated header or an unknown `X-UA-*` header or query parameter is refused |
| 415 | `Content-Type: application/json` when there is a body |
| 400 | The body. Unknown members, wrong types and broken limits are all listed |

App credentials come in two forms:

- `Authorization: Bearer <app token>` with `X-UA-Appkey: <app key>`
- `Authorization: Basic base64(<app key>:<app secret>)`

`Accept` is `application/vnd.urbanairship+json; version=3;`, with or without the last semicolon. `/warp9/` wants `application/json` instead.

Timestamps are UTC seconds without a zone, `2026-01-02T03:04:05`. Analytics uses strings of epoch seconds with three decimals, `"1767323045.123"`.

A refusal looks like this. The shape is the mock's own.

```json
{ "ok": false, "error": "channel: unknown member \"colour\"", "details": ["channel: unknown member \"colour\""] }
```

## Endpoints

| Method and path | Extra headers | Answer |
| --- | --- | --- |
| POST `/api/web-channels` | | 201 `{ok, channel_id}` |
| PUT `/api/web-channels/{id}` | | 200 `{ok, channel_id}` |
| PUT `/api/channels/sdk/batch/{id}` | | 200 `{ok}` |
| POST `/api/channels/sms/format` | | 200 `{ok, valid, msisdn}` |
| POST `/api/channels/restricted/{email,sms,open}` | | 201 `{ok, channel_id}` |
| POST `/api/contacts/identify/v2_web` | `X-UA-Channel-ID` | 200, see Contacts |
| POST `/api/contacts/{id}` | | 200 `{ok}` |
| GET `/api/contacts/associated_types/{id}` | contact token as bearer, `Accept` | 200 `{ok, channels}` |
| POST `/api/contacts/disassociate/{id}` | contact token as bearer, `Accept` | 200 `{ok}` |
| POST `/api/channels/resend` | `Accept` | 200 `{ok}` |
| GET `/api/subscription_lists/channels/{id}` | | 200 `{ok, list_ids}` |
| GET `/api/subscription_lists/contacts/{id}` | | 200 `{ok, subscription_lists: [{scope, list_ids}]}` |
| GET `/api/remote-data/app/{app key}/web/` | | 200 or 304 |
| GET `/api/remote-data-contact/web/{contact id}` | contact token as bearer | 200 or 304 |
| POST `/warp9/` | `X-UA-Channel-ID`, `X-UA-Device-Family: web`, `X-UA-Sent-At` | 200 `{ok}` |
| POST `/api/web-events` | | 200 `{ok}` |
| POST `/api/metered-usage` | `X-UA-Appkey`, `X-UA-Channel-ID`, `X-UA-Device-Family` | 200 `{ok}` |
| POST `/deferred/flags/{name}` | | 200, as scripted |
| POST `/deferred/automations/{name}` | | 200, as scripted |
| POST `/audience-check` | `X-UA-Contact-ID`, `X-UA-Device-Family` | 200 `{allowed, cache_seconds}` |

The last three are the mock's own paths. Clients find them as URLs in remote data.

`/api/web-events/ff_interaction` appears in the SDK's configuration, but 2.25.2 never calls it. Flag interactions travel as analytics events. The mock answers 404 and says so.

Events recorded before the first resolve carry the contact id the client made for itself, as the web SDK sends them. `/warp9/` accepts such an id once a resolve or identify has named it.

Unconfirmed: the exact success codes, whether `/warp9/` may omit `X-UA-Contact-ID` (the mock accepts both), and what the real service does with an unknown channel. The mock answers 404 and records a violation.

## Channels

```json
{ "channel": {
  "device_type": "web", "opt_in": true, "timezone": "Europe/Berlin",
  "locale_country": "DE", "locale_language": "de", "app_version": "1.4.0",
  "push_address": "https://push.example/abc", "set_tags": true, "tags": ["night_owl"],
  "web": {
    "web_sdk_version": "2.25.2", "user_agent_string": "...",
    "browser_name": "firefox", "browser_version": "firefox-140", "browser_type": "desktop",
    "subscription": { "p256dh": "<65 bytes, base64url>", "auth": "<16 bytes, base64url>" }
  }
} }
```

- Required: `device_type`, `timezone`, `locale_country`, `locale_language`, `web.web_sdk_version`. The locale parts may be empty strings.
- `channel_id` appears only in updates and equals the id in the path.
- `tags` appears only with `set_tags: true`. It replaces the `device` tag group.
- `opt_in: true` needs a `push_address`.

The batch has at least one of these members:

```json
{ "tags": { "add": { "crm": ["gold"] }, "remove": { "crm": ["silver"] }, "set": { "region": ["north"] } },
  "attributes": [
    { "action": "set", "key": "visits", "value": "3", "timestamp": "2026-01-02T03:04:05" },
    { "action": "remove", "key": "city", "timestamp": "2026-01-02T03:04:05" }],
  "subscription_lists": [{ "action": "subscribe", "list_id": "news", "timestamp": "2026-01-02T03:04:05" }] }
```

- Attribute numbers and dates are sent as strings. A JSON attribute is sent as an object.
- One batch holds each attribute key once and each list once. It never adds and removes the same tag.
- Tag groups starting with `ua_` are reserved.

SMS format takes `msisdn` with a `sender` or a country calling code in `prefix`. The mock calls 7 to 15 digits valid.

## Contacts

Identify body: `{"device_info": {"device_type": "web"}, "action": {...}}`, where the action is one of:

```json
{ "type": "resolve", "contact_id": "optional" }
{ "type": "identify", "named_user_id": "ada", "contact_id": "optional" }
{ "type": "reset" }
```

Answer:

```json
{ "ok": true,
  "contact": { "contact_id": "c-1", "is_anonymous": true, "channel_association_timestamp": "2026-01-02T03:04:05" },
  "token": "contact-token-...", "token_expires_in": 3600000 }
```

`token_expires_in` is in milliseconds. The token authorises only that contact's remote data, its list of addresses, and removing one. An expired token answers 401 without a violation, because every client meets one. A made-up token, or one of another contact, answers 401 with a violation.

Which contact an action leads to (unconfirmed, inferred from what the SDKs expect):

- `resolve` keeps the channel's contact, or creates an anonymous one.
- `identify` joins the named user's contact. When there is none, an anonymous contact is promoted and keeps its id.
- `reset` creates a new anonymous contact.

The contact batch is the channel batch with three differences: list changes need a `scope` of `app`, `web`, `email` or `sms`, a list may change once per scope, and `associate` adds channels as `{"channel_id", "device_type"}`. The `device` tag group is refused. Associating a channel that was never registered is a violation.

Restricted registrations all carry `timezone`, `locale_country` and `locale_language`:

```json
{ "opt_in_mode": "double",
  "channel": { "type": "email", "address": "ada@example.com", "transactional_opted_in": "2026-01-02T03:04:05",
    "timezone": "UTC", "locale_country": "GB", "locale_language": "en" },
  "operation_metadata": { "source": "SDK" }, "properties": { "place": "footer" } }
```

```json
{ "msisdn": "4915112345678", "sender": "12345", "timezone": "UTC", "locale_country": "GB", "locale_language": "en" }
```

```json
{ "channel": { "type": "open", "address": "desk-7", "opt_in": true,
    "open": { "open_platform_name": "kiosk", "identifiers": { "floor": "2" } },
    "timezone": "UTC", "locale_country": "GB", "locale_language": "en" } }
```

`opt_in_mode` is present only for double opt-in, which excludes `commercial_opted_in`. Registering an address again returns the same channel id (unconfirmed).

The list holds the email and SMS channels of the contact with masked addresses. A phone number is never confirmed, because nobody replies to the text. Resend takes `{"channel_id", "channel_type"}`, remove the same with `opt_out: true`. Resending to a channel that was never registered is a violation. Removing one that the contact does not have answers 404 without a violation (the mock's own choice).

## Remote data

Query: `sdk_version` and `random_value` (an integer) are required, `language` and `country` come together or not at all. `If-Modified-Since` repeats the last `Last-Modified` and gives 304 while nothing changed.

```json
{ "ok": true, "payloads": [{ "type": "feature_flags", "timestamp": "2026-01-02T03:04:05", "data": { "feature_flags": [] } }] }
```

Types: `app_config`, `app_config:web`, `preference_forms`, `feature_flags`, `in_app_messages`, `experiments`.

## Deferred requests

```json
{ "platform": "web", "channel_id": "ch-1", "contact_id": "c-1",
  "tag_overrides": { "add": { "crm": ["gold"] } },
  "attribute_overrides": [{ "action": "set", "key": "city", "value": "Lyon" }],
  "state_overrides": { "notification_opt_in": false, "app_version": "1.4.0", "sdk_version": "2.25.2" } }
```

Automations may add `state_overrides.locale_country`, `state_overrides.locale_language` and `trigger: {"type", "goal", "event"}`. The overrides are changes the server may not have seen yet.

Answers: a flag gives `{"is_eligible", "variables", "reporting_metadata"}`, an automation `{"audience_match", "message"}`. The audience check takes `{"channel_id", "contact_id", "named_user_id", "url", "context"}`, where `named_user_id` and `context` are optional.

## Analytics

`/warp9/` takes an array of 1 to 100 events.

```json
{ "event_id": "<uuid>", "time": "1767323045.123", "type": "screen_tracking", "data": {
  "source": "urban-airship", "device": { "channel_id": "ch-1", "contact_id": "c-1" },
  "locale": { "language": "en", "country": "GB" }, "session_id": "s-1",
  "screen": "home", "entered_time": "1767323000.000", "exited_time": "1767323045.123", "duration": "45.123" } }
```

| Type | Own members of `data` |
| --- | --- |
| `screen_tracking` | as above |
| `enhanced_custom_event` | `event_name` up to 255 characters, optional `event_value` number, `properties` up to 32768 characters of JSON, `interaction_id`, `interaction_type`, `transaction_id`, `conversion_send_id`, `conversion_metadata` |
| `feature_flag_interaction` | `flag_name`, `eligible`, `reporting_metadata`, optional `superseded_reporting_metadata` |
| `associate_identifiers` | nothing but a flat map of up to 20 strings, 255 characters each |
| `in_app_display` | the shared in-app members only |
| `in_app_resolution` | `resolution: {type, display_time}`, with `button_id` for `button_click`. Other types: `user_dismissed`, `timed_out`, `interrupted`, `control` |
| `in_app_button_tap` | `button_identifier`, optional `reporting_metadata` |
| `in_app_form_display` | `form_identifier`, `form_type`, optional `form_response_type` of any text that is not empty |
| `in_app_form_result` | `forms`, holding exactly one form by its identifier |
| `in_app_page_view` | `pager_identifier`, `page_identifier`, `page_index`, `page_count`, `viewed_count`, `completed`, `page_history`. `page_count` is -1 for a pager that branches |
| `in_app_page_swipe` | `pager_identifier` and the `to_` and `from_` page members |
| `in_app_pager_completed` | `pager_identifier`, `page_identifier`, `page_index`, `page_count` |
| `in_app_pager_summary` | `pager_identifier`, `viewed_pages` |
| `in_app_permission_result` | `permission`, `starting_permission_status`, `ending_permission_status` |
| `in_app_gesture`, `in_app_page_action` | `gesture_identifier` or `action_identifier`, optional `reporting_metadata` |

All in-app events share `id: {"message_id", "campaigns"}` and `context`, which may hold `reporting_context`, `experiments`, `display`, `form` and `pager`. The `response_type` of `context.form` is optional text, as `form_response_type` is. The Web SDK passes on what the layout says and leaves both out when the layout has none. In a submitted form, `forms.<id>.response_type` is `user_feedback` or `nps`.

## Web events and metered usage

`/api/web-events` takes an array of 1 to 100 entries. A `click` needs `send_id`, a `session` needs `session_id`. `channel` repeats the registration's description of the device without its subscription.

```json
[{ "event_type": "click", "event_id": "<uuid>", "occurred": "2026-01-02T03:04:05", "send_id": "send-1",
   "channel": { "channel_id": "ch-1", "device_type": "web", "timezone": "UTC", "locale_country": "GB",
     "locale_language": "en", "web": { "web_sdk_version": "2.25.2" } } }]
```

```json
{ "usage": [{ "event_id": "<uuid>", "usage_type": "web_impression", "product": "in_app_message",
  "occurred": "2026-01-02T03:04:05", "entity_id": "m-1", "reporting_context": {}, "contact_id": "c-1" }] }
```

`occurred`, `entity_id`, `reporting_context` and `contact_id` are left out when analytics is off.

## Push

The push service at `/_autopush` speaks Mozilla's autopush protocol. The Airship material does not cover it, so this part is unconfirmed against a real autopush server.

| Client sends | Server answers |
| --- | --- |
| `{"messageType": "hello", "uaid": "", "use_webpush": true}` | `{"messageType": "hello", "uaid", "status": 200, "use_webpush": true, "broadcasts": {}}` |
| `{"messageType": "register", "channelID": "<uuid>", "key": "<VAPID key>"}` | `{"messageType": "register", "channelID", "status": 200, "pushEndpoint"}` |
| `{"messageType": "unregister", "channelID"}` | `{"messageType": "unregister", "channelID", "status": 200}` |
| `{"messageType": "ack", "updates": [{"channelID", "version"}]}` | nothing |
| `{"messageType": "nack", "version"}` | nothing |
| `{}` | `{}` |

A message arrives as `{"messageType": "notification", "channelID", "version", "ttl", "data", "headers": {"encoding": "aes128gcm"}}`, with `data` in unpadded base64url. It is delivered again after a reconnect with the same `uaid` until it is acknowledged. A malformed message closes the socket with code 1008.

The push endpoint wants `TTL`, `Content-Encoding: aes128gcm`, at most 4096 bytes, and a VAPID `Authorization` when the subscription named a key. It answers 201, 400, 401, 410 for an ended subscription, or 413.

The payload inside is JSON. The web worker needs `channel_id` and `send_id`. Optional members are `title`, `body`, `icon`, `image`, `require_interaction`, `expiry` in epoch seconds, `buttons` and `action`.

## Controls

These are not logged as requests.

- `POST /_mock/push`: the body is the push payload. With a `channel_id` it goes to that channel, otherwise to every subscribed one. Answers `{"ok", "sent_to"}`, 400 for a body that is not JSON, 409 when nobody is subscribed, 502 when delivery failed.
- `GET /_mock/state`: everything the server knows, violations included.

```sh
cargo run -p airship-mock-server -- --port 8400
curl -d '{"title": "Harbour closed", "body": "Storm until noon"}' http://127.0.0.1:8400/_mock/push
```

The binary accepts channel and contact ids from an earlier run. The library does so only with `adopt_unknown_ids(true)`.

## Recording and scene runs

```
usage: airship-mock-server [--port N] [--record FILE] [--scene FILE [--scene-event NAME]]
```

A wrong argument prints the usage and exits with 2.

`--record FILE` writes one JSON line per handled request, in the order the requests started. The controls above are not recorded.

```json
{ "seq": 1, "t_ms": 412, "recorder": "mock", "method": "POST", "url": "http://127.0.0.1:8400/api/web-channels",
  "path": "/api/web-channels", "query": {}, "headers": { "authorization": "<redacted>" },
  "body": { "channel": { "device_type": "web" } }, "status": 201,
  "response_headers": { "content-type": "application/json" }, "response_body": { "ok": true, "channel_id": "..." } }
```

`seq` counts from 1 and `t_ms` is the time since the server started. `query` is decoded, and a repeated name keeps its last value. Header names are lower case. A body is parsed JSON, `{"text": "..."}`, `{"base64": "..."}` or `null`. A message of the push service is a line with method `WS` and a `direction`. A request that broke the protocol also has `violations`. The value of an `authorization` header becomes `"<redacted>"`, and the app token becomes `"<token>"` wherever it stands. The contact token the mock makes up is written as it is.

`--scene FILE` replaces the default automations with one. FILE is a message object with `display_type` and `display`, or a bare layout with `presentation` and `view`. Any other shape is refused at start. The schedule has one trigger, a custom event named NAME, `show_scene` by default. It has no audience condition, no delay and no limit, so the scene is shown again each time the event fires. Its id is derived from the event name and the file's content, so the same file gives the same id in every run.

```sh
cargo run -p airship-mock-server -- --port 8400 --record requests.jsonl \
  --scene crates/airship-layout/tests/fixtures/scenes/dropdown-survey.json
```

## Default remote data

Written for this project, about an invented ferry line. The files are in `crates/airship-mock-server/src/fixtures`. Images are painted by the server under `/images/`.

| Automation | Shows | Start it with |
| --- | --- | --- |
| trip survey | modal scene with a three-page pager and a form | event `trip_completed` or screen `survey` |
| midweek deals | banner scene | screen `deals` |
| home hero | embedded scene, id `home_hero` | an active session |
| booking confirmed | legacy modal | event `booking_confirmed` |
| weather notice | legacy banner, at most twice a day | screen `timetable` |
| abandoned checkout | modal scene behind a compound trigger | screen `checkout`, then screen `home` or event `cart_cleared` |
| loyalty survey | deferred NPS modal | event `points_redeemed` |
| route watcher | nothing, it adds the tag `interests:frequent_browser` | event `route_viewed`, three times |

| Flag | Kind |
| --- | --- |
| `quick_rebook` | static, fixed variables |
| `fare_calendar` | static, two variants split by channel hash |
| `loyalty_offer` | deferred |
| `live_seat_map` | control group |
| `crew_tools` | only for channels tagged `crew` |
| `regatta_2025` | its time window is over |

The preference center is `tidewater_preferences`. It uses channel subscriptions, contact subscriptions, scoped subscription groups, contact management for email and SMS, an alert, a labeled break and both opt-in conditions.

Web SDK 2.25.2 does not show legacy in-app displays, as the next section says, so the two legacy messages follow the mobile SDKs. Unconfirmed: the `platforms` member of a flag is also taken from mobile.

## Checked against the real Web SDK

Measured with the unmodified Web SDK 2.25.2 in headless Edge, driven by `tools/web-reference/drive.mjs`. That tool's README lists everything that was seen. This is what bears on the mock.

- The SDK runs against the mock. The desktop flow of `tools/web-reference/flows/desktop-flow.json` makes 16 or 17 API requests, depending on how the SDK batches its events, and one audience check. The mock reports no violation.
- Two rules of the mock were wrong and were changed. A pager that branches reports a `page_count` of -1 in `in_app_page_view`. The response type of a form is passed on from the layout, so `form_response_type` and the `response_type` of `context.form` are any text or absent.
- The SDK does not follow the `airship_config` URLs of remote data. It keeps sending to the API host of its site. It does post to the URL of `additional_audience_check` as it stands.
- A browser sends a CORS preflight before each of these requests and sends credentials with them. The mock answers a preflight with 405 and counts it as a violation, so the tool answers preflights itself and passes only the real request on.
- With analytics off, a registration has no `app_version`, and `web` holds `web_sdk_version` only. With analytics on it also has `app_version` and, in `web`, `user_agent_string`, `browser_name`, `browser_version` and `browser_type`.
- `/api/web-events` got one `session` entry when a session began, and only with analytics on. A reload of the page kept the session and sent none.
- A scene that is shown sends one `web_impression` to `/api/metered-usage`.
- Every dismissal of a scene that was shown came as `in_app_resolution` with the type `user_dismissed`, also for a button that dismisses or cancels and for a banner whose time ran out. A message that was prepared and never shown came as `interrupted` with a display time of `"0.000"` after a reload.
- The legacy modal, banner and full-screen displays and the HTML display are not shown. The SDK makes the audience check, logs one error and reports nothing.
- A `url_match` trigger fires once per page load. Its predicate sees `source`, `pathname`, `search`, `hash`, `search_params` as a list of values per name, and the groups of `path_groups` and `hash_groups` patterns.

Not measured: push, the push service, feature flags, preference centers, deferred schedules and the `click` web event.
