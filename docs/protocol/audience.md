# Audiences, deferred content and the additional audience check

Shared by feature flags and in-app automation. Crate: `airship-audience`.

Sources: the hosted web SDK 2.25.2 for requests and responses, the Apache-2.0 Android SDK for
evaluation rules. The web SDK loads its audience evaluator from bundles that were not available, so
evaluation rules are **unconfirmed for web** unless marked otherwise. Examples are invented.

## Where an audience comes from

| Member | Shape |
| --- | --- |
| `device_audience`, legacy `audience` | a device selector |
| `compound_audience` | `{"selector": <compound selector>}` |

When an item has both, both must match (confirmed in web). No audience matches everyone. An audience
with a malformed member or an unknown `type` matches nobody, also when the bad part sits under a
`not` or an `or`. Unknown members of a device selector are ignored. `miss_behavior` belongs to
automation.

## Compound selectors

```json
{ "type": "and", "selectors": [
    { "type": "atomic", "audience": { "new_user": true } },
    { "type": "not", "selector": { "type": "atomic", "audience": { "locale": ["fr"] } } }
] }
```

`or` has the same shape as `and`. An empty `and` matches, an empty `or` does not. Evaluation goes
left to right and stops once the verdict is known. Reporting metadata is collected from every
selector that was evaluated, including misses.

## Device selector

Every member present must hold.

| Member | Value | Holds when |
| --- | --- | --- |
| `new_user` | bool | equals "installed at or after the item's creation" |
| `notification_opt_in` | bool | equals the push opt-in |
| `location_opt_in` | bool | equals "location permission is granted" |
| `requires_analytics` | bool | false, or the analytics feature is enabled |
| `locale` | `["en", "pt-BR"]` | language is equal, and country too if given. Empty holds |
| `app_version` | predicate | matches `{"web": {"version": "1.2.3"}}`. The `web` key is unconfirmed |
| `permissions` | predicate | matches `{"display_notifications": "granted", ...}` |
| `tags` | tag selector | the channel's `device` tags satisfy it |
| `test_devices` | base64 strings | one is the first 16 bytes of SHA-256(channel id). Empty holds |
| `device_types` | `["ios", "web"]` | contains `web`. Empty does not hold |
| `hash` | see below | the identifier is in the subset |

Tag selector: `{"tag": "a"}`, `{"and": [..]}`, `{"or": [..]}`, `{"not": {..}}`. Empty lists are
malformed.

## Hash

```json
{
  "audience_hash": {
    "hash_prefix": "0f0e:", "num_hash_buckets": 16384,
    "hash_identifier": "contact", "hash_algorithm": "farm_hash",
    "hash_identifier_overrides": { "contact-a": "contact-b" }
  },
  "audience_subset": { "min_hash_bucket": 0, "max_hash_bucket": 8191 },
  "sticky": { "id": "exp-1", "reporting_metadata": { "arm": "a" }, "last_access_ttl": 86400000 }
}
```

- `hash_identifier` is `channel` or `contact`. The identifier is replaced through
  `hash_identifier_overrides` first.
- `bucket = Fingerprint64(utf8(hash_prefix + identifier)) mod num_hash_buckets`. FarmHash
  Fingerprint64, unsigned.
- A subset includes both ends. A missing `min` is 0, a missing `max` is unbounded.
- `hash_seed` is parsed by the mobile SDKs and never used. This crate ignores it.

`audience_subset_overrides` replaces the subset on a schedule. The first active entry wins. Start is
inclusive, end exclusive, both in epoch milliseconds. A malformed entry is skipped.

```json
[{ "type": "static", "start_timestamp": 0, "end_timestamp": 9, "audience_subset": {} },
 { "type": "linear_ramp", "start_timestamp": 9, "end_timestamp": 99,
   "audience_subset_start": { "max_hash_bucket": 0 },
   "audience_subset_end": { "max_hash_bucket": 999 } }]
```

A ramp needs both timestamps. Each bound is `floor(start + (end - start) * progress)`.

Sticky: the first verdict, hit or miss, and its metadata are stored by identifier kind, identifier
and sticky id. Later evaluations return them whatever the buckets say. `last_access_ttl` is in
milliseconds and restarts at every use. Without it the verdict is kept for good. Metadata is
reported only for sticky hashes. Storage key: `audience.sticky`. The verdicts are erased once both
`feature_flags` and `in_app_automation` are turned off, and those kept by contact id as soon as
`contacts` is (ours).

## Predicates

Also used by triggers and scene view overrides.

```json
{ "and": [
    { "scope": ["properties"], "key": "price", "value": { "at_least": 10 } },
    { "not": [{ "key": "name", "value": { "equals": "Free" }, "ignore_case": true }] }
] }
```

`not` takes an object or a list of one. `scope` is a string or a list, and `key` is appended to it.
A missing path is tested as null.

| Value matcher | Matches |
| --- | --- |
| `{"equals": any}` | deep equality, `5` equals `5.0` |
| `{"at_least": n, "at_most": n}` | numbers, inclusive, either or both |
| `{"is_present": bool}` | null counts as absent |
| `{"version_matches": "[1.0,2.0["}`, alias `version` | version strings |
| `{"array_contains": predicate, "index": n}` | any element, or only the one at `index` |
| `{"array_length": predicate}` | the length. Wins over `array_contains` |
| `{"string_begins": s}`, `string_ends`, `string_contains` | strings |

`ignore_case` ignores case and accents.

Version constraints: exact (`1.2.3`), prefix (`1.2.+`), and ranges, where `[1.0,2.0]` includes both
ends, `]1.0,2.0[` neither, and `[1.0,)` or `(,2.0]` leave one end open. Anything from the first `-`
is ignored. Exact and prefix constraints compare text, so `1.2` is not `1.2.0`. Ranges compare the
first three parts as numbers, and missing parts count as 0.

## Deferred content

`POST` to the absolute URL in the payload, with the app credential (confirmed in web). No contact
credential and no extra headers. Timeout 61 s.

```json
{
  "platform": "web",
  "channel_id": "c-1", "contact_id": "u-1",
  "tag_overrides": {}, "attribute_overrides": [],
  "state_overrides": {
    "notification_opt_in": false, "app_version": "1.2.3", "sdk_version": "2.25.2",
    "locale_country": "US", "locale_language": "en"
  },
  "trigger": { "event": {}, "goal": 1, "type": "custom_event_count" }
}
```

- Flags send neither `trigger` nor the two locale members. Automations send all three.
- `app_version` is left out when the app never configured one.
- `tag_overrides` and `attribute_overrides` are recent local changes the server may not have yet.
  Web keeps an edit for 10 minutes after the server accepted it. They come from
  `Identity::audience_overrides`. Without an edit they are `{}` and `[]`, also for a flag.

| Response | Outcome |
| --- | --- |
| 2xx with a JSON body | resolved |
| 2xx, null or unreadable | retry |
| 404 | not found |
| 409 | out of date. The URL is not asked again while the resolver lives |
| 429 | store `Location`, retry after `Retry-After` |
| 307 with `Location`, no or zero `Retry-After` | store, follow at once. Only one hop per attempt |
| 307 otherwise | store `Location`, retry after `Retry-After` |
| other 4xx | permanent failure |
| 5xx and anything else | retry after `Retry-After` |
| timeout, no connection | timed out |

The 307, 409 and 429 rules come from mobile. `Retry-After` is seconds, an ISO 8601 date or an HTTP date.
Stored locations live in memory.

The request goes to the host that the URL or `Location` names, whatever address the app configured, as
on web (confirmed there for flags and the audience check). It carries the app credential and the
user's ids, so only two kinds of host get one (ours): the configured site, and over https the domains
`aswpapius.com` and `aswpapieu.com` with their subdomains. Any other gets no request. A flag then
fails, and an automation is skipped. A site configured without https is a server for tests, and what
it hands out does not lead to Airship's hosts.

Airship's guide to custom domains says that its support has to commit the domain to the project, and
that the URLs which Airship makes up are right from then on. Which host they name without that step
is unconfirmed.

## Additional audience check

App config `additional_audience_check`:

```json
{ "enabled": true, "bypass": false, "url": "https://example.test/check", "context": { "any": 1 } }
```

A schedule's `additional_audience_check_overrides` may replace `bypass`, `url` and `context`. No
config, `enabled: false` or an effective `bypass: true` passes without a request.

`POST` to the URL with the app credential and the headers `X-UA-Contact-ID: <contact id>` and
`X-UA-Device-Family: web`:

```json
{ "channel_id": "c-1", "contact_id": "u-1", "url": "https://example.test/check", "context": { "any": 1 } }
```

Response: `{"allowed": true, "cache_seconds": 600}`. The answer is stored by URL and reused for
`cache_seconds` while the whole request stays identical. Storage key: `audience.additional_check`. It
names the contact, so it is erased when `in_app_automation` or `contacts` is turned off (ours).
Automations that ask the same at the same time share one request. Different questions do not wait for
each other.

In web, a refusal cancels the automation and a temporary failure holds it back. An enabled check
without a URL lets the automation proceed. A URL on a host that is not trusted (see above) gets
no request. This crate reports it as `Error::InvalidValue`, and the automation is held back.
