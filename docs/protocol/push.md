# Push

Three contracts meet here: what a push payload looks like, how a push service encrypts and
delivers it, and what the channel must be told about the subscription.

Sources: the Airship Web SDK 2.25.2, whose hosted script also holds the service worker; the
`autopush-rs` source and docs; RFC 8030, 8188, 8291, 8292 and the fourth draft of webpush
encryption. All examples are invented. Items marked **unconfirmed** were not seen in any of these.

## Subscription and channel

| Channel field | Value |
| --- | --- |
| `push_address` | subscription endpoint URL |
| `web.subscription.p256dh` | public key, uncompressed P-256 point, 65 bytes |
| `web.subscription.auth` | authentication secret, 16 bytes |

- Keys are base64url without padding.
- The app's VAPID public key is given to the push service at subscription time. Only the holder of
  the private half can then push to the endpoint.
- When the VAPID key changes, the old subscription is dropped and a new one is made.
- On opt-out the web SDK reports the channel as opted out and keeps the browser subscription. This
  SDK also drops the subscription, because its private key lies in a plain file.

## Payload

The decrypted message is a JSON object. It is an Airship push only if `channel_id` and `send_id`
are both strings.

```json
{
  "channel_id": "2f6f4a52-0000-4000-8000-000000000001",
  "send_id": "send-42",
  "title": "Spring sale",
  "body": "Half price until Sunday",
  "icon": "https://shop.example/icon.png",
  "image": "https://shop.example/banner.png",
  "require_interaction": true,
  "expiry": 1800000000,
  "action": { "^u": "https://shop.example/sale", "^+t": "saw-sale" },
  "buttons": [
    {
      "id": "later",
      "label": "Remind me",
      "actions": { "add_tag": "remind", "open": { "type": "home" } }
    }
  ]
}
```

| Field | Meaning | When absent |
| --- | --- | --- |
| `send_id` | push id, used for click events and attribution | not an Airship push |
| `title` | notification title | default title; an empty string is kept |
| `body` | notification text | silent push: nothing is shown, the app still receives it |
| `icon` | icon URL | default icon, also when empty |
| `image` | large image URL | none |
| `require_interaction` | stays on screen until dismissed | `false` |
| `expiry` | Unix time in seconds | never expires |
| `action` | actions of a click on the body | open the default URL |
| `buttons` | `id`, `label`, optional `icon`, `actions` | none |

Defaults come from the app's configuration, not from the push.

Each arriving push also closes displayed notifications that are past their `expiry`, except those
with its own `send_id`.

**Unconfirmed.** The service worker reads none of these. The parser accepts them if present:

- custom key-value pairs, as `extra` or `extras`. The REST API calls them `extra` when sending.
- `tag`, a key by which one notification replaces another.
- an embedded in-app message, as `in_app` or `in_app_message`.

## Actions

The body uses short names and buttons use long ones. The values are the same, except for opening.

| Body `action` | Button `actions` | Value |
| --- | --- | --- |
| `^u`, `^d_a`, `^p_a` | `open` | see below |
| `^+t` | `add_tag` | tag or list of tags |
| `^-t` | `remove_tag` | tag or list of tags |
| `^t` | `tag_action` | list of tag changes |
| `^sl` | `subscription_list` | list of subscription changes |
| `^+e` | `add_custom_event` | custom event |
| `^sc` | `scene_action` | scene |

Opening:

- A body click opens the first non-empty URL of `^u`, `^d_a`, `^p_a`, else the default URL.
- A button opens `{"type": "url", "content": "https://..."}`, or the default URL for
  `{"type": "home"}`.
- A button without `open` opens nothing, unless it has a scene. Then it opens the default URL.

```json
{
  "tag_action": [
    { "type": "channel", "action": "add", "tags": ["sale"] },
    { "type": "contact", "action": "remove", "group": "loyalty", "tags": ["gold"] }
  ],
  "subscription_list": [
    { "type": "contact", "action": "subscribe", "list": "news", "scope": "web" }
  ],
  "add_custom_event": { "name": "tapped", "value": 1.5, "properties": { "place": "push" } },
  "scene_action": { "dsl": "q1YqSy0qzszPU7IyrAUA", "reporting_context": { "id": "ctx" } }
}
```

- `type` is `channel` or `contact`. `group` defaults to `device`. `scope` applies to contacts only.
- Any tag `action` other than `add` removes. Any list `action` other than `subscribe`
  unsubscribes.
- `dsl` is a scene layout in JSON, compressed with raw deflate and encoded as base64. It is shown
  once, the next time the app is in the foreground, and needs the `in_app_automation` feature.

Order of work after a click:

1. Tags and subscription lists, if `tags_and_attributes` is on.
2. If `analytics` is on: the click event (see `analytics.md`), then the `send_id` is stored for
   attribution, then the custom event, with the opened URL as its interaction id.
3. The scene.
4. The URL.

`PushMessage` returns all of this as data. The app or the facade carries it out.

## Encryption

Two content encodings are in use. The receiver holds a P-256 key pair and a 16-byte secret.

| | `aes128gcm` (RFC 8188, 8291) | `aesgcm` (draft 04) |
| --- | --- | --- |
| Salt, record size, sender key | in front of the body | in headers |
| Header | 16-byte salt, 4-byte record size, 1-byte key length, 65-byte key | `encryption: salt=...;rs=...`, `crypto-key: dh=...` |
| Record size counts | plaintext, padding and tag | plaintext and padding, without the tag |
| Default record size | none | 4096 |
| Padding | after the data: `1` (or `2` in the last record), then zeros | before the data: 2-byte length, then zeros |
| End of message | the last record's delimiter `2` | a record shorter than the maximum |

- Both derive a content key and a nonce with HKDF-SHA-256 from the ECDH secret, the
  authentication secret and the salt. Both encrypt with AES-128-GCM.
- The nonce of record *n* is the base nonce with *n* XORed into its last 8 bytes.
- The record size in `aes128gcm` is not authenticated. A changed value that still puts the whole
  message in one record goes unnoticed, and is harmless.
- `crypto-key` can hold several comma-separated entries. The VAPID key is one of them.

## Autopush WebSocket

One JSON object per text frame. The server closes the connection when a message breaks the rules.

| Client sends | Server answers |
| --- | --- |
| `hello` with `use_webpush: true`, `broadcasts`, and `uaid` if known | `hello` with `uaid`, `status` |
| `register` with `channelID`, `key` | `register` with `channelID`, `status`, `pushEndpoint` |
| `unregister` with `channelID`, `code` 200 | `unregister` with `channelID`, `status` |
| `ack` with `updates` | nothing |
| `{}` | `{}` |

```json
{ "messageType": "register", "channelID": "0b0f6a52-0000-4000-8000-000000000002", "key": "BExample" }
```

```json
{
  "messageType": "notification",
  "channelID": "0b0f6a52-0000-4000-8000-000000000002",
  "version": "message-7",
  "data": "base64url-body",
  "headers": { "encoding": "aes128gcm" }
}
```

```json
{
  "messageType": "ack",
  "updates": [
    { "channelID": "0b0f6a52-0000-4000-8000-000000000002", "version": "message-7", "code": 100 }
  ]
}
```

- `hello` comes first. The client picks the `channelID`, a lowercase UUID with dashes.
- The `uaid` names this client. A different one in the reply means the server forgot the client,
  so every registration is gone and must be made again. The endpoint changes with it.
- `register` status 200 is success. 4xx is final for that request. Others may be retried.
- `data` and `headers` are absent for a push without a payload. The header names are `encoding`,
  `encryption` and `crypto_key`.
- Ack codes: 100 delivered, 101 could not decrypt, 102 not delivered. Each of them deletes the
  message. The server holds back stored messages until those already sent are acknowledged, and
  sends unacknowledged ones again after a reconnect with the same `version`.
- `broadcast` and unknown messages are ignored.
- A client that pings more often than about once a minute is disconnected.

Client behavior of `AutopushTransport`, not required by the protocol:

| | |
| --- | --- |
| Ping | after 5 minutes of silence |
| Reply timeout | 30 seconds |
| Reconnect delay | 1 second, doubling to 5 minutes, half of it random |
| Delay resets | after a connection of 60 seconds |
| Ack 100 | once the app has dealt with the push, also if it ignored it, and only on the connection that brought it |
| Ack 101 and 102 | at once |
| During shutdown | disconnected first, and a push that arrives after that is not acknowledged, so the server sends it again |
| Unsubscribed while offline | tried again until the server has answered, in a later run if need be, then disconnected |
| `unregister` fails with 5xx | tried again on the next connection, given up after 10 failures in one run, or after one while a subscription is in use |
| `register` refused with 4xx | asked again with a new `channelID` and growing delays, by the push manager |

### Which server

`AutopushTransport::new` needs a server URL and has no default. Mozilla runs a production service
for its own products. Whether another app may use it is a question about Mozilla's terms that the
integrator must settle. `autopush-rs` can be self-hosted. Its endpoint must be reachable by
Airship. Whether Airship delivers to endpoints outside the large browser vendors is
**unconfirmed**.

## Storage

| Key | Content |
| --- | --- |
| `push.state` | opt-in, and the ids of the last 200 pushes |
| `push.autopush` | server, `uaid`, registration with its private key, channels still to unregister |

Both are plain files. Whoever can read them can read the user's pushes.
