# Analytics, sessions, push reports and metered usage

Crate: `airship-analytics`. Sources: the hosted web SDK 2.25.2 for the wire format, the Apache-2.0
Android SDK for behaviour that a web page has no counterpart for. Nothing here was checked against a
live server. Facts come from reading the web SDK unless marked otherwise. Examples are invented.

## Endpoints

| Endpoint | Carries | Body |
| --- | --- | --- |
| `POST /warp9/` | custom events, screens, identifiers, in-app, feature flags | array, 1 to 100 |
| `POST /api/web-events` | notification clicks and session starts | array, 1 to 100 |
| `POST /api/metered-usage` | billable in-app displays | `{"usage": [..]}`, 1 to 100 |

All use app auth. `/api/web-events/ff_interaction` is named in the web SDK but never called.

Extra headers:

| Header | `/warp9/` | web events | usage |
| --- | --- | --- | --- |
| `Accept: application/json` | yes | default | default |
| `X-UA-Sent-At: 1767225600.500` (seconds) | yes | | |
| `X-UA-Device-Family: web` | yes | | yes |
| `X-UA-Channel-ID` | yes | | yes |
| `X-UA-Contact-ID` | when known | | |

One request holds events of one channel and contact, because the headers name them.
Without a channel a custom event is refused, as on the web, unless the app lets its events wait or
a channel that the server lost is being replaced. Reports of the SDK itself, such as screens, always
wait for the channel.
An event names the contact that was current when it happened, also when there was no channel yet.
An identify or reset takes effect when the app asks for it, before the server answers. An event
belongs to the contact that the last such request before it leads to. So with "identify Ada, event,
identify Bob" the event is Ada's, also if all of it happens offline or the app restarts in between.
It waits for the answer that names Ada's contact, not for Bob's. If the identify is refused, the
event belongs to the contact that stayed. If contacts are turned off first, or were off when it
happened, it names none. The same
holds for metered usage.

## Delivery

| Answer | Web | Here |
| --- | --- | --- |
| success | remove the batch | same |
| 400, 413, 422 | drop the batch | several records are sent again in halves, a single one is dropped. After three dropped ones as for the next row |
| 401, 403, 404 and other 4xx | drop the batch | keep it, retry after 61 s, doubling up to 1 h |
| 408, 429 | drop the batch | keep it, retry after 61 s |
| anything else, no answer | retry after 61 s | same |

The refusals in the second 4xx row are about the credential, the address or a proxy, not about the
reports. They end when that is repaired, for example once a new token arrives. A flush returns them.

Halves are ours: a request holds up to 100 events, and one that the server rejects must not take the
others with it. After an accepted request the next one may be twice as large, but after a 413 no
larger than what that led to. A server that rejects everything gets about ten requests and then the
pause of the other refusals.

A longer pause that the server asks for with `Retry-After` (seconds, an HTTP date or an ISO 8601 date) is kept, up to a day.
Without the header only the pause after such a refusal grows. The others stay the same, as on web.

Reports are gathered for 500 ms before a request. Queues here hold up to 1000 records and 2 MiB
each, and the oldest are dropped first. A request holds at most 100 records and 500 KiB. These size
limits are ours.

A batch leaves the queue only after an answer. A crash between the server's acceptance and the
removal sends it again with the same `event_id`. Whether the server removes such duplicates is
**unconfirmed**.

## `/warp9/` events

```json
{
  "type": "enhanced_custom_event",
  "event_id": "0b0e6b0a-9d64-4a55-8df2-0a4d9d3a3c55",
  "time": "1767225600.000",
  "data": {
    "source": "urban-airship",
    "device": { "channel_id": "ch-1", "contact_id": "co-1" },
    "locale": { "language": "en", "country": "US" },
    "session_id": "se-1",
    "event_name": "ate_food",
    "event_value": 34500000,
    "properties": { "breakfast": "pancakes" }
  }
}
```

Times and durations are text, in seconds with three decimals. `device`, `locale`, `session_id` and
`source` are on every type except `associate_identifiers`. A reporter may set `device` itself, for
example when a message was shown to an earlier contact. The headers then name that device.

### `enhanced_custom_event`

| Member | Value |
| --- | --- |
| `event_name` | 1 to 255 characters |
| `event_value` | value times 1,000,000, whole. Left out when there is no value |
| `properties` | object, at most 32768 characters of JSON |
| `interaction_id`, `interaction_type` | web defaults to the page URL when the event is made, and `url`. Here the URL is the last one that the app gave before `track()`, and without one there is no default |
| `transaction_id` | up to 255 characters |
| `conversion_send_id` | the push that started the session |
| `conversion_metadata` | see push reports |

An interaction id over 255 characters becomes its first 230, `...`, and 20 hex digits of its
SHA-256. The documentation limits a property to a number, a boolean, an array or
text of up to 255 characters. The web SDK does not enforce it. We do.

`track()` is documented to resolve to `{"ok": true, "operation_id": "<uuid>"}`. The code read
resolves to nothing, so the meaning of `operation_id` is **unconfirmed**. Here it is the `event_id`.

### Templates

A template is a custom event with fixed names. Web does not send a `template_type` (Android does).

| Template | Event names | Properties |
| --- | --- | --- |
| account | `registered_account` | `category` |
| media | `browsed_content`, `consumed_content`, `starred_content`, `shared_content` | `identifier`, `category`, `description`, `type`, `author`, `feature`, `published_date`; `source`, `medium` when shared |
| retail | `browsed`, `added_to_cart`, `purchased`, `starred_product`, `shared_product` | `id`, `category`, `description`, `brand`, `new_item`; `source`, `medium` when shared |

`ltv: true` is added to account, media and `purchased` events that have a value other than zero.

### `screen_tracking`

Members: `screen`, `entered_time`, `exited_time`, `duration`. It is sent for the screen being left.
Every call ends the visit, also when the name is the same. Web does not send the previous screen
(Android sends `previous_screen`). Web keeps the open visit across page loads. Here it lives in
memory. Leaving the application ends the visit and coming back starts a new one, as on Android.

### `associate_identifiers`

`data` is the whole map and nothing else, for example `{"crm": "42"}`. At most 20 identifiers, with
ids and values of 1 to 255 characters. An edit that changes nothing sends nothing.

### Reports from other crates

`feature_flag_interaction` and `in_app_*` (`display`, `resolution`, `button_tap`, `form_display`,
`form_result`, `page_view`, `page_swipe`, `page_action`, `pager_completed`, `pager_summary`,
`gesture`, `permission_result`). Their crates build the body. Unknown types pass through.

## `/api/web-events`

```json
{
  "event_type": "session",
  "event_id": "5ab6c1f2-6c42-4c57-9d2b-0f6f2b7f3f10",
  "occurred": "2026-01-01T00:00:00",
  "session_id": "se-1",
  "send_id": "push-1",
  "channel": {
    "channel_id": "ch-1", "device_type": "web", "opt_in": true, "app_version": "1.2.3",
    "timezone": "Europe/Paris", "locale_country": "FR", "locale_language": "fr",
    "web": {
      "user_agent_string": "airship-gpui/0.1.0 (windows; x86_64)", "web_sdk_version": "2.25.2",
      "browser_name": "unknown", "browser_version": "unknown-0.1.0", "browser_type": "desktop"
    }
  }
}
```

`click` has `send_id` and no `session_id`. `session` has `send_id` only when a push started it.
`app_version` is left out when the application did not set one. Web uses `unknown` for a browser it
does not list. That the server accepts our `browser_*` and user agent values is **unconfirmed**.

## Sessions

The first run of the application begins a session, also while analytics is off. A run starts with
`create` on the web and with `Airship::start` here. Afterwards a new session begins

- with a run that starts more than 30 minutes after the last activity. A clock that was set back by
  more than that counts too.
  Here the last activity is the time the user last came or left, and while the app is in front it is
  noted every five minutes, so that a crash does not end the session (ours).
- when the user comes less than 20 seconds after a click on a notification. Its send id becomes
  `conversion_send_id`.

The web event `session` goes out only if analytics is on at that moment. Switching it on later sends
none, but the events carry the `session_id`. Here a start may come before the channel exists. Then
the event waits for the channel: its `occurred` is the time the channel was created, and analytics
has to be on then. Starts that never get a channel report nothing, however many there are, and the
first one with a channel reports one session. The session does not change while the application stays
open, also not after an hour in the background. Switching analytics off ends it. From then on events
carry no `session_id`, until a start more than 30 minutes later. All of this was measured on the Web
SDK 2.25.2.

The id is a UUID kept in storage, so a quick restart continues the session. Ours: while analytics is
off the id lives in memory only, so a restart in that state begins another session.

## Push reports

| What happened | Report |
| --- | --- |
| push received | none, it only counts for automation triggers |
| notification dismissed | none |
| notification body clicked | web event `click` |
| notification button clicked | custom event, below |

```json
{
  "event_name": "button--yes",
  "interaction_type": "ua_interactive_notification",
  "conversion_metadata": "push-1",
  "properties": {}
}
```

The button id is lowercased. Whether the web SDK's own worker, which is served per project, reports
more than this is **unconfirmed**.

The push action `add_custom_event` has the value `{"name": .., "value": .., "properties": ..}`. Web
tracks it with a new transaction id and the opened URL as interaction id.

## Metered usage

```json
{ "usage": [{
    "event_id": "8f0c3a52-1d0e-4c55-a9c5-0d1c5f3f7f11", "usage_type": "web_impression",
    "product": "product-1", "occurred": "2026-01-01T00:00:00",
    "entity_id": "message-1", "reporting_context": {}, "contact_id": "co-1"
}] }
```

Reported only when app config turns it on (`metered_usage.enabled`, off by default) and the message
names a product. Android calls the type `iax_impression`. Until app config arrives, usage waits.

With analytics off, web leaves out `entity_id`, `reporting_context` and `contact_id` but keeps the
channel header and `occurred`. Android also leaves out the channel and the time. Here the channel
header goes and `occurred` stays. That the server takes web usage without a channel is
**unconfirmed**.

## Privacy

| State | Events | Usage | Identifiers |
| --- | --- | --- | --- |
| analytics off | refused, queue discarded | sent anonymously, queued entries included | removed, as on Android. Web keeps them |
| analytics switched off remotely | refused, queue waits, a screen visit counts from the end of the switch | sent anonymously, queued entries included | kept |
| data collection off | refused, queue discarded | refused, queue discarded | removed |
