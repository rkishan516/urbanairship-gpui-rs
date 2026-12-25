# Channel and contact protocol

What `airship-channel` sends and expects. All values in the examples are invented. "Unconfirmed" marks what could not be checked against a real server or an official SDK.

Every request here is JSON and carries the app credential, except for two that carry the contact token (see Contact channels). Timestamps are UTC in the form `2026-01-31T09:30:00`. Unknown response fields are ignored.

| Purpose | Request |
| --- | --- |
| Create the channel | `POST /api/web-channels` |
| Update the channel | `PUT /api/web-channels/{channel_id}` |
| Channel tags, attributes, lists | `PUT /api/channels/sdk/batch/{channel_id}` |
| Contact tags, attributes, lists | `POST /api/contacts/{contact_id}` |
| Add channels to a contact | `POST /api/contacts/{contact_id}` |
| Resolve, identify, reset | `POST /api/contacts/identify/v2_web` |
| Channel subscription lists | `GET /api/subscription_lists/channels/{channel_id}` |
| Contact subscription lists | `GET /api/subscription_lists/contacts/{contact_id}` |
| Register an email, SMS or open channel | `POST /api/channels/restricted/{email,sms,open}` |
| Check a phone number | `POST /api/channels/sms/format` |
| List the addresses of a contact | `GET /api/contacts/associated_types/{contact_id}` |
| Ask again to confirm an address | `POST /api/channels/resend` |
| Take an address from a contact | `POST /api/contacts/disassociate/{contact_id}` |

## Registration

```json
{
  "channel": {
    "device_type": "web",
    "timezone": "Europe/Vienna",
    "locale_country": "AT",
    "locale_language": "de",
    "opt_in": true,
    "app_version": "3.1.0",
    "push_address": "https://push.example/device-7",
    "web": {
      "user_agent_string": "airship-gpui/0.1.0 (windows; x86_64)",
      "browser_name": "unknown",
      "browser_version": "unknown-0.1.0",
      "browser_type": "desktop",
      "web_sdk_version": "2.25.2",
      "subscription": { "p256dh": "BPk...", "auth": "k9..." }
    }
  }
}
```

- Creation answers `{"ok": true, "channel_id": "..."}`. An update adds `channel_id` to `channel`, and its response body is not used.
- `locale_country` is an empty string if unknown.
- `push_address` and `web.subscription` are present only while opted in.
- With the analytics feature off, `app_version` is left out and `web` holds only `web_sdk_version`.
- `set_tags: true` with `tags` replaces the device tags. It is sent once in an update after the tags feature was turned off while the server may have known device tags, normally with an empty list. It also restores the tags on a channel that replaces another one. All other device tag changes go through the edit endpoint, as group `device`.
- The payload is sent again when it differs from the last accepted one, and otherwise every 24 hours. What only comes with analytics (`app_version`, `user_agent_string` and the `browser_` members) is no reason to send it: switching analytics on or off and a new version of the app send nothing. The next registration carries the values of its time. Measured on the Web SDK 2.25.2.
- `browser_version` is the name of the browser and its version. The Web SDK sends `unknown-159.0.0.0` in Edge. This SDK sends its own version there.
- Unconfirmed: whether the server accepts `browser_name: "unknown"` for a client that is not a browser.
- 409 to an update means the channel can no longer be used. A new one is created at once, as the Android SDK does. Custom events tracked before it exists wait for it. Any other refusal is not repeated until the payload changes or 24 hours pass.
- A creation that is accepted without `ok` or a channel id is repeated twice, then given up until the app asks for a channel again. Unconfirmed: when the server answers like this.
- Unconfirmed: whether the server answers 409 or something else for a channel it has deleted.

## Edits

The channel and contact endpoints take the same body. Empty sections are left out.

```json
{
  "tags": {
    "add": { "loyalty": ["gold"] },
    "remove": { "loyalty": ["silver"] },
    "set": { "interests": ["climbing"] }
  },
  "attributes": [
    { "action": "set", "key": "seats", "value": "4", "timestamp": "2026-01-31T09:30:00" },
    { "action": "set", "key": "booking#42", "value": { "city": "Graz", "exp": 1770000000 }, "timestamp": "2026-01-31T09:30:00" },
    { "action": "remove", "key": "nickname", "timestamp": "2026-01-31T09:30:00" }
  ],
  "subscription_lists": [
    { "action": "subscribe", "list_id": "news", "scope": "app", "timestamp": "2026-01-31T09:30:00" }
  ]
}
```

- Tag groups starting with `ua_` are reserved. Contacts may not use the group `device`.
- Numbers and dates are sent as strings, a date in the timestamp form above.
- A JSON attribute has the key `name#instance`. It must not be empty or contain `exp`, which holds the expiry in epoch seconds. The expiry lies in the future and at most 731 days away. Neither name nor instance may contain `#`. These limits come from the Android SDK and the public docs.
- `scope` is `app`, `web`, `email` or `sms`. It is present for contacts and absent for channels.
- Edits wait until none has followed for 500 ms, and then go out in one request each for the channel and the contact. The two share this wait, and it has no upper limit (web). A contact edit goes out at once when an identify or a reset follows it (ours).
- Pending edits collapse. The last edit of a tag, attribute or list wins. Tags stay in the order of the app, a repeated one at its first place. A `set` replaces all earlier edits of its group. What is added and removed after it stands beside it: `set` of `b` and `a`, then `remove` of `b` sends `{"remove": {"device": ["b"]}, "set": {"device": ["b", "a"]}}`. We take it that the server applies `set` first, as the mock server does (unconfirmed).
- A `set` without tags names its group with an empty list, which clears the group (ours). The web SDK sends `{"tags": {}}` for it, which names no group.

## Contact

`X-UA-Channel-ID` names the channel on every identify request.

```json
{
  "device_info": { "device_type": "web" },
  "action": { "type": "identify", "contact_id": "c-1", "named_user_id": "user-17" }
}
```

| Action | Fields |
| --- | --- |
| `resolve` | `contact_id` |
| `identify` | `contact_id`, `named_user_id` |
| `reset` | none |

```json
{
  "ok": true,
  "contact": { "contact_id": "c-2", "is_anonymous": false },
  "token": "eyJ...",
  "token_expires_in": 3600000
}
```

- `token_expires_in` is in milliseconds, counted here from when the request was sent. A token is replaced 30 seconds before it expires.
- Before the first answer the contact has a locally made UUID, which is sent as `contact_id`.
- An anonymous contact is sent along with an identify, and the server may answer with the same id or another one. If the contact already has a different named user, a new local UUID is sent instead.
- Turning contacts off sends one `reset`. Its answer names the contact that is in use when contacts come back, so nothing is sent then.
- A named user counts as current for 30 days after the identify, after which the same name is sent again.
- A conflict is reported when the contact id changes or the name is lost, and something was known about the old contact: a named user, delivered or pending edits, or associated channels. Replacing one named user with another by identify is not a conflict. The old name is reported also when it is older than 30 days.

Associating a channel:

```json
{ "associate": [{ "channel_id": "ch-9", "device_type": "email" }] }
```

`device_type` is `web`, `email`, `sms`, `open`, `ios`, `android` or `amazon`.

## Contact channels

Each registration answers `{"ok": true, "channel_id": "..."}`. The new channel is then associated with the contact.

Email. Consent fields are dates and optional:

```json
{
  "channel": {
    "type": "email",
    "address": "ann@shop.example",
    "commercial_opted_in": "2026-01-31T09:30:00",
    "transactional_opted_in": "2026-01-31T09:30:00",
    "open_tracking_opted_in": "2026-01-31T09:30:00",
    "click_tracking_opted_out": "2026-01-31T09:30:00",
    "timezone": "Europe/Vienna",
    "locale_country": "AT",
    "locale_language": "de"
  },
  "operation_metadata": { "source": "SDK" },
  "properties": { "place": "shop" }
}
```

A double opt-in sends `"opt_in_mode": "double"` beside `channel` and no `commercial_opted_in`.

SMS:

```json
{ "msisdn": "15035550100", "sender": "54321", "timezone": "Europe/Vienna", "locale_country": "AT", "locale_language": "de" }
```

Open:

```json
{
  "channel": {
    "type": "open",
    "address": "till-3",
    "opt_in": true,
    "open": { "open_platform_name": "till", "identifiers": { "model": "kiosk" } },
    "timezone": "Europe/Vienna",
    "locale_country": "AT",
    "locale_language": "de"
  }
}
```

The phone number check takes `{"msisdn": "...", "sender": "..."}` or `{"msisdn": "...", "prefix": "+1"}` and answers `{"valid": true, "msisdn": "15035550100"}` or `{"valid": false}`. The shape comes from the mobile SDKs. Unconfirmed: whether the server accepts it with web app credentials.

### List, resend, remove

The web SDK has none of these. The facts come from the Android SDK, and nothing was checked against a real server with web app credentials. All three send `Accept: application/vnd.urbanairship+json; version=3;`. Listing and removing carry the contact token as bearer. After a 401 the token is replaced and the request is repeated once. Resending carries the app credential.

The list:

```json
{ "ok": true, "channels": [
  { "type": "email", "channel_id": "ch-9", "email_address": "a**@s***.example", "commercial_opted_in": "2026-01-31T09:30:00" },
  { "type": "sms", "channel_id": "ch-10", "msisdn": "*******0100", "sender": "54321", "opt_in": false }
] }
```

- An email address counts as confirmed if `commercial_opted_in` is later than `commercial_opted_out`, a phone number if `opt_in` is true. Entries of another type or without an id are skipped.
- The list is asked for each time. The Android SDK keeps it for 10 minutes.
- The server may take a while to show a change. For 10 minutes an address that was registered here is listed also if the answer lacks it, and one that was removed here is left out. This is kept in memory only. Until the server lists such an address, all but the first letter of its name, or all but the last four digits, are masked here.

Resend, for email and SMS only:

```json
{ "channel_id": "ch-9", "channel_type": "email" }
```

Remove, which also opts the address out:

```json
{ "channel_id": "ch-9", "channel_type": "email", "opt_out": true }
```

Unconfirmed: what the server answers if the contact does not have the channel.

## Subscription lists

```json
{ "ok": true, "list_ids": ["news", "offers"] }
```

```json
{ "ok": true, "subscription_lists": [{ "scope": "app", "list_ids": ["news"] }] }
```

- The first shape is for channels, the second for contacts. Entries with an unknown scope or a wrong type are skipped.
- An answer is reused for 5 minutes. If a refresh fails, the old answer is reused for another 30 seconds.
- Edits show on top of an answer while they are pending and for 10 minutes after delivery.

## Delivery

- Nothing is sent in the background before the app asks for a channel. Contact channel requests and phone number checks are sent when the app makes them.
- Contact operations are sent one at a time in the order they were made. Each edit is sent to the contact that was current when it was made.
- The queue has no limit: every identify and reset made offline is sent. What the last 100 contact ids stood for is remembered. A login usually takes two of them, a local one and the one from the server, so that is about 50 contacts. An event of an older one names no contact.
- Network errors, timeouts, unreadable answers, 408, 429 and 5xx are repeated after 5 seconds, doubling up to 10 minutes. A longer pause that the server asks for with `Retry-After` (seconds, an HTTP date or an ISO 8601 date) is kept, up to a day. An identify or reset does not end that pause. It is queued, and the caller gets the failure at once. A change of the privacy settings and a flush do end it. Any other 4xx drops the edit. A refused identify or reset also drops the edits made for the contact it would have led to. A refused resolve of a contact the server has not confirmed is repeated after 10 minutes.
- The web SDK drops edits on 408 and 429 as well.
- A flush, as at shutdown, tries at once whatever the pause and reports the first failure.
- Contact channel requests and phone number checks are sent once and report failure to the caller.

## Privacy

| Turned off | Effect |
| --- | --- |
| `push` | The channel reports `opt_in: false`. The stored push address is used again if the feature comes back. |
| `tags_and_attributes` | Pending edits, cached lists and device tags are forgotten. Device tags are cleared on the server. |
| `contacts` | The named user, the contact id and its token are forgotten at once, and the contact is a new local one. The contact queue is replaced by one reset, if the server may tie the channel to the old contact. That includes an identify that was sent and never answered, also before a restart. |
| `analytics` | The next registration leaves out the app version and user agent details. Nothing is sent for the change itself. |
| Data collection | All of the above, then no more requests. |

The channel, contact and list records are first stored once a feature is on (ours).

This is about a choice of the app or the user. A remote switch only holds edits, device tags,
lists and a reset by the app back, see [airship.md](airship.md#switched-off-by-choice-or-from-afar).
