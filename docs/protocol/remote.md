# Remote data, app config, feature flags and preference centers

Crate: `airship-remote`. Audience selectors and the deferred request are in
[audience.md](audience.md).

Sources: the hosted web SDK 2.25.2 for requests and payload types, the Apache-2.0 Android and iOS
SDKs where the web SDK is silent. Nothing was checked against a live server. Examples are invented.
"Mobile" means the rule was read in the mobile SDKs and not seen in web, so it is **unconfirmed**
for a `web` channel.

## Listings

| Source | Request | Auth |
| --- | --- | --- |
| app | `GET /api/remote-data/app/{app_key}/web/` | app |
| contact | `GET /api/remote-data-contact/web/{contact_id}` | contact bearer token, renewed once on 401. Not sent with the token of another contact |

| Query | Value |
| --- | --- |
| `sdk_version` | `2.25.2` |
| `random_value` | 0 to 9999, drawn once, stored with the first request |
| `language`, `country` | sent together, only when the country is known |

`If-Modified-Since` makes the request conditional. A 304 keeps the stored listing. A 304 without a
stored listing is an error.

| | Web | Here |
| --- | --- | --- |
| `If-Modified-Since` value | time of its own last fetch | the server's `Last-Modified`, else the last fetch time |
| Header left out when | no listing is stored for the locale, SDK version, random value and source | the same, or a deferred endpoint called the listing outdated |

```json
{
  "ok": true,
  "payloads": [
    { "type": "feature_flags", "timestamp": "2026-02-03T04:05:06Z", "data": { "feature_flags": [] } }
  ]
}
```

`ok` other than `true` is a failed fetch. A payload that does not parse is skipped, the rest stay.

### When a listing is fetched

| Trigger | Origin |
| --- | --- |
| the first channel | web |
| start, return to the foreground: unless the stored listing is younger than 5 minutes | web |
| locale change, contact change, app config change | web |
| data collection comes back: a listing that is missing or older than 5 minutes | ours |
| every 5 minutes while in the foreground | ours |
| failure: again after 5 s, doubling to 5 minutes | ours |
| failure with `Retry-After`: not before that, whatever else happens, up to a day | ours |

Nothing is fetched before the app asks for a channel. Until then a flag and a preference center fail
at once with a missing channel. The web SDK rejects both calls too, and sends nothing to an API host
before `create`.

The first fetch waits for the channel and then for the contact, as on the web. The app listing waits
5 s for them at most, the contact listing 15 s (ours).

A contact change refreshes the app listing as well as the contact listing, each once. The first
contact of a run is not a change, and neither is the contact that is there when the feature
`contacts` comes back. That one's listing is fetched at once if `in_app_automation` is on, and else
when somebody asks for it.

Nothing is fetched in the background or while data collection is off. A listing older than 72 hours
counts as outdated (web). A failed fetch leaves the previous listing in use. Readers wait at most
15 s for a fetch (ours).

The contact listing is fetched only when the `contacts` feature is on and app config sets
`fetch_contact_remote_data`. It is dropped as soon as the contact changes. Turning `contacts` off
deletes it from disk at once, and a start without `contacts` deletes what an earlier run left.

Payloads are read app source first, then contact.

## App config

Payload types `app_config`, then `app_config:web`. Top-level members of the second replace those of
the first.

```json
{
  "airship_config": {
    "device_api_url": "https://device.example.test",
    "analytics_url": "https://events.example.test",
    "metered_usage_url": "https://meter.example.test"
  },
  "metered_usage": { "enabled": true },
  "fetch_contact_remote_data": true,
  "disabled_features": ["analytics"],
  "additional_audience_check": {
    "enabled": true, "url": "https://check.example.test", "context": { "a": 1 }, "bypass": false
  }
}
```

The web SDK stores `device_api_url` and `analytics_url` but never reads them back, so this SDK does
not switch hosts at run time either.

These are the members web reads. `contact_config`, `in_app_config` and
`remote_data_refresh_interval` exist on mobile only and are ignored. Unknown feature names in
`disabled_features` are ignored. A missing payload means
defaults. Web differs for the three URLs: it keeps the last one it was given.

## Feature flags

Payload type `feature_flags`, entries in `data.feature_flags`.

```json
{
  "flag_id": "f-1",
  "created": "2026-01-01T00:00:00Z",
  "last_updated": "2026-01-02T00:00:00Z",
  "flag": {
    "name": "new_checkout",
    "type": "static",
    "reporting_metadata": { "flag_id": "f-1" },
    "audience_selector": { "new_user": true },
    "compound_audience": { "selector": { "type": "atomic", "audience": { "locale": ["en"] } } },
    "time_criteria": { "start_timestamp": 1767225600000, "end_timestamp": 1769904000000 },
    "variables": {
      "type": "variant",
      "variants": [
        { "id": "a", "reporting_metadata": { "variant": "a" }, "data": { "color": "blue" } }
      ]
    },
    "control": {
      "type": "flag",
      "compound_audience": { "selector": { "type": "atomic", "audience": { "locale": ["en-CA"] } } },
      "reporting_metadata": { "holdout": "h-1" }
    }
  }
}
```

| Member | Values |
| --- | --- |
| `type` | `static`, or `deferred` with `deferred: { "url" }` |
| `variables` | `{ "type": "fixed", "data" }`, or `variant` as above |
| `variants[]` | may carry `audience_selector` and `compound_audience` |
| `control.type` | `flag` turns the flag off, `variables` replaces its data with `control.data` |
| `evaluation_options` | `{ "disallow_stale_value": bool, "ttl": ms }` (mobile) |
| `platforms` | ignored, the listing path already names the platform |

### Evaluation

Several entries can share a name. Rules below were read in web unless marked.

1. An entry outside its window is skipped. The start is inclusive, the end exclusive.
2. The first eligible entry decides. If none is eligible, the last one does.
3. No remaining entry means the flag does not exist.
4. A deferred flag is requested only after its audience matches.
5. The holdout is checked after that. Then the first variant whose audience matches gives the data.
   No match leaves the flag on without data.
6. A `control` without `compound_audience` holds out everyone.
7. A missing or unreadable `created` counts as the time of the listing, for `new_user` (ours).

Variant metadata takes the place of flag metadata. Metadata displaced by a holdout is reported as
superseded, latest first.

| | Web | Here |
| --- | --- | --- |
| Last entry is outside its window, earlier ones were not eligible | flag missing | the last evaluated entry decides |
| `variables` in the deferred response | not read | used, else the listing's (mobile) |
| `variables` holdout when no variant matches | not applied | applied (mobile) |

### Deferred answers

```json
{ "is_eligible": true, "variables": { "type": "fixed", "data": {} }, "reporting_metadata": {} }
```

| Rule | Origin |
| --- | --- |
| `reporting_metadata` of an answer is not used. Interactions report that of the listing | web |
| Answers are kept for 10 minutes by default | web |
| `ttl` replaces the default, with a minimum of 60 s | mobile |
| An answer belongs to one URL, `last_updated`, channel and contact | ours |
| 404 means the flag does not exist | mobile |
| 409 means the listing is outdated: fetch it, evaluate once more, then fail | mobile |
| `Retry-After` up to 5 s is waited out once, a longer one fails until it has passed | mobile |
| An expired answer covers a failure for 72 hours, unless `disallow_stale_value` | ours |
| Turning `feature_flags` or `contacts` off erases the answers, which name the contact | ours |
| The previous listing is used after a failed fetch | web |
| Not so when an entry for the flag has `disallow_stale_value` | mobile |

### Interaction event

Event type `feature_flag_interaction`.

```json
{
  "flag_name": "new_checkout",
  "eligible": true,
  "reporting_metadata": { "variant": "a" },
  "superseded_reporting_metadata": [{ "flag_id": "f-1" }],
  "device": { "channel_id": "ch-1", "contact_id": "co-1" }
}
```

`superseded_reporting_metadata` is left out when empty. `source`, `locale` and `session_id` are added
by `airship-analytics`. Flags are not metered on web or mobile.

## Preference centers

Payload type `preference_forms`, centers in `data.preference_forms[].form`. Web hands the form to the
page as it came. The whole model below is therefore from mobile.

```json
{
  "id": "news",
  "display": { "name": "News", "description": "What we send" },
  "options": { "merge_channel_data_to_contact": true },
  "sections": [
    {
      "type": "section",
      "id": "s-1",
      "display": { "name": "Topics" },
      "items": [
        {
          "type": "contact_subscription",
          "id": "i-1",
          "subscription_id": "weekly",
          "scopes": ["app", "email"],
          "display": { "name": "Weekly" },
          "conditions": [{ "type": "notification_opt_in", "when_status": "opt_in" }]
        }
      ]
    }
  ]
}
```

| `type` | Notes |
| --- | --- |
| section `section`, `labeled_section_break` | |
| item `channel_subscription` | toggles a channel list |
| item `contact_subscription` | toggles a contact list for all `scopes` |
| item `contact_subscription_group` | `components[]`, each with its own `scopes` and `display` |
| item `alert` | text and an optional button |
| item `contact_management` | lists and registers email or SMS channels, by `platform` |

Scopes are `app`, `web`, `email`, `sms`.

- One condition that holds is enough. An unknown condition never holds, so an item with only unknown
  conditions stays hidden (ours).
- Sections and items of an unknown type are skipped. Unknown scopes are ignored, and an item left
  without a scope is skipped (ours).
- A contact toggle is on when any of its scopes is subscribed.
- With the merge option, channel subscriptions count as contact subscriptions in scope `app`.
- Turning off a merged toggle also unsubscribes the channel, otherwise it would turn on again (ours).

## Unconfirmed

- Whether the listing endpoints honour the server's `Last-Modified` echoed back. Web never does it.
- Every row marked mobile, on a `web` channel.
- Whether condition and `contact_management` items are ever served to `web`.
