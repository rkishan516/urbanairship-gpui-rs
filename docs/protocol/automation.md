# In-app automation

What decides that a message is shown, and what is reported about it. Crate: `airship-automation`.
Audience evaluation, deferred requests and the additional audience check are in
[audience.md](audience.md).

Sources: the hosted web SDK 2.25.2 for wire formats, the Apache-2.0 Android SDK for engine rules and
test vectors. "Unconfirmed" marks what the available web bundles do not contain. Examples are
invented.

## Remote data

| Payload type | Member | Holds |
| --- | --- | --- |
| `in_app_messages` | `in_app_messages` | schedules |
| | `frequency_constraints` | constraints they refer to |
| `experiments` | `experiments` | holdout experiments |
| `app_config`, `app_config:web` | `additional_audience_check` | see audience.md |

Payloads of the app and contact sources are concatenated. A malformed item is dropped alone.

## Schedule

```json
{
  "id": "0f3c", "type": "in_app_message", "created": "2026-01-01T00:00:00Z",
  "group": "g", "priority": 0, "limit": 1, "interval": 0, "edit_grace_period": 14,
  "start": "2026-01-01T00:00:00Z", "end": "2026-02-01T00:00:00Z",
  "triggers": [{ "id": "t1", "type": "custom_event_count", "goal": 1 }],
  "message": { "name": "Hello", "display_type": "banner", "display": {} }
}
```

| Member | Meaning |
| --- | --- |
| `type` | `in_app_message`, `actions` or `deferred`; the member of that content is `message`, `actions`, `deferred` |
| `priority` | lower first, default 0 |
| `last_updated` | ISO 8601, breaks ties between schedules of one priority; without it `created` counts, while web never shows the message |
| `limit` | executions, default 1, 0 is unlimited |
| `interval` | seconds to rest after an execution |
| `edit_grace_period` | days an ended schedule is remembered |
| `start`, `end` | ISO 8601, end excluded |
| `delay` | see below |
| `audience`, `compound_audience` | see audience.md; each may have a `miss_behavior` |
| `frequency_constraint_ids` | all must allow the display |
| `campaigns`, `reporting_context`, `metadata` | opaque |
| `product_id` | enables impressions |
| `message_type` | default `transactional`; experiments may exclude it |
| `bypass_holdout_groups` | default false |
| `additional_audience_check_overrides` | see audience.md |
| `queue` | schedules in one queue prepare a few at a time. Unconfirmed |
| `ledger_config`, `limit_config`, `variant_audience` | see below. Unconfirmed |
| `min_sdk_version` | ignored: it names mobile SDK versions, and web does not read it |

A date without a time is its midnight in UTC. A `created` or `last_updated` that is no date counts as
missing. A schedule whose `start` or `end` is no date is dropped, since it could show at the wrong
time (ours).

A schedule that leaves the listing ends at that moment. When it returns or its `end` moves, it
resumes with its counts.

### Message

`display_type` is `layout` (a scene), `modal`, `banner`, `fullscreen`, `html` or `custom`. `display`
belongs to the renderer. A layout whose `display.layout.presentation` is
`{"type": "embedded", "embedded_id": "home"}` is shown by the view with that id.
`display_behavior: "immediate"` skips the queue and the display interval, not a pause.
`reporting_enabled: false` silences events, not impressions. `extra` goes to the application.

In `actions`, `platform_action_overrides.web` replaces common actions, and a null removes one.

### Deferred

```json
{ "type": "deferred", "deferred": { "type": "in_app_message", "url": "https://...", "retry_on_timeout": false } }
```

The request carries `"trigger": {"type": "custom_event_count", "goal": 1, "event": {...}}`.
The answer is `{"audience_match": true, "message": {...}}` (or `actions`), or
`{"audience_match": false, "miss_behavior": "skip"}`.

| Answer | Leads to |
| --- | --- |
| no match | the named miss behaviour, else that of `audience`, else `penalize` |
| timeout or no network | a miss, or another try with `retry_on_timeout` |
| 404, 409 | the listing is outdated; refresh and prepare again |
| 429, 5xx | another try, after `Retry-After` if given |
| any other 4xx, a URL that is not trusted | the trigger is given up, without an execution (this SDK's rule; Android tries again) |
| anything unusable | another try |

## Triggers

| Type | Counts | Predicate sees |
| --- | --- | --- |
| `app_init`, `foreground`, `background` | occurrences | null |
| `screen` | screen views | the name |
| `custom_event_count` | custom events | the event body |
| `custom_event_value` | the sum of their values, 1 if absent | the event body |
| `feature_flag_interaction` | interactions | the event body |
| `in_app_display`, `in_app_resolution`, ... | in-app events of other schedules | the event body |
| `url_match` | visited URLs | parts of the URL, `search_params`, `path_groups`, `hash_groups` |
| `active_session` | once per session, also when it began before the schedule arrived | null |
| `version` | once per app version that differs from the last one run | `{"version": "2.0.0"}` |
| `and`, `or`, `chain` | `children` | |

An unknown type never counts. `region_enter` and `region_exit` are among them, as on web. That the
first run of an app does not fire `version` is unconfirmed. An update is news until a listing that is
not the cached one has arrived, in a later run if need be (ours).

A session ends when the user stays away for more than half an hour. A restart alone does not end it.
While the app is in front the time is stored every five minutes, so after a crash the break seems up
to that much longer than it was (ours).

```json
{ "type": "chain", "id": "c", "goal": 1, "children": [
    { "trigger": { "id": "a", "type": "foreground", "goal": 3 }, "is_sticky": true },
    { "trigger": { "id": "b", "type": "screen", "goal": 1 }, "reset_on_increment": true }
] }
```

`and` counts once all children reached their goals, `or` once any did. In a `chain` each child
counts only after those before it. When the parent counts, children start over unless `is_sticky`.
`reset_on_increment` children start over whenever they push the parent forward. The two child flags
are unconfirmed for web. Progress is stored by trigger id.

A schedule that is new in a listing also counts events of the last 30 seconds, at most 100. This rule
comes from Android. Until the server has answered for the listing of the app once since the start, a
new schedule counts everything since the start instead, as measured on the web. An answer that
nothing changed (304) counts as one, the stored listing and a failed refresh do not. Of more than
100 events the first are kept until then, and the last afterwards. A schedule of the stored listing
counts each event once, when it happens. None of this counts what another contact did (ours). An
event from between two logins that the server has not confirmed yet has no known owner. It counts
for 30 seconds, and then only for the same contact. That the app started or came to the foreground counts for whoever it is.

Such an event keeps the time when it happened. The order of the messages and the end of a `delay`
are then as if the listing had been there before it (ours). Web was measured to count these events
too, but as if they had all happened at once.

## Delay

`delay` holds `seconds`, `app_state` (`foreground`, `background`), `screen` (a name or a list),
`region_id`, `cancellation_triggers`, and `display_window` (`execution_window` on mobile). All must
hold at once. Preparation starts at most 30 seconds before `seconds` have passed (unconfirmed). A
cancellation trigger sends the schedule back to idle. This SDK has no regions, so `region_id` is
never met.

A window:

```json
{ "include": [{ "type": "weekly", "days_of_week": [2, 3],
      "time_range": { "start_hour": 9, "start_minute": 0, "end_hour": 17, "end_minute": 30 },
      "time_zone": { "type": "identifiers", "identifiers": ["Europe/Paris"],
        "fallback_seconds_from_utc": 3600, "on_failure": "skip" } }],
  "exclude": [{ "type": "monthly", "months": [12], "days_of_month": [25] }] }
```

Rules are `daily`, `weekly` (1 is Sunday) and `monthly`. Zones are `utc`, `local` and
`identifiers`. A range that ends before it starts runs past midnight. Exclusions win.

## Life of a schedule

`idle` → `triggered` → `prepared` → `executing` → `paused` (interval) → `idle`, or `finished` when
the limit, the end or a cancellation is reached.

Preparation asks in this order: listing current, frequency limits, audience, experiments, variant,
deferred content, additional audience check, renderer assets. An unknown constraint id means the
listing is outdated. If the listing stays the same after a refresh, the trigger is given up, as on
Android. Web would refresh again.

The last step loads every picture that the scene opens with, on all pages: `media` images, images of
`backgrounds`, and the images of buttons and stacks, each in the variant of `url_selectors` that fits.
The message shows once they are all there, so its first frame is complete. If one of them cannot be
loaded, the message does not show and reports nothing, and the picture is not asked for again until
the app starts anew. Other messages go on. Videos and images that only `view_overrides` name are not
waited for. Measured with the Web SDK 2.25.2, for messages that cover the app and for embedded ones.
Two things differ. Web waits for a server that never answers, and lower priorities wait too, while
this SDK gives a picture 30 seconds. And an image that browsers know but this SDK cannot draw, such as
AVIF, does not keep the message away. It shows without that picture.

| Miss behaviour | Execution counted | Afterwards |
| --- | --- | --- |
| `penalize` (default) | yes | paused or idle |
| `skip` | no | idle |
| `cancel` | yes | finished for good |

A failed additional audience check is a `cancel`. Failed tries are repeated after 15 seconds,
doubling up to 5 minutes (this SDK's numbers).

Right before a display the listing is checked again, the application is asked, and the frequency
limits are charged. The application has 10 seconds to answer, then it counts as a refusal (this SDK's
number).

A refused message is asked about again after 15 seconds. That happens earlier when a pause ends,
another message closes, the screen changes, the app comes to the front, or the application says that
its answer may have changed. Web asks once, as soon as the message is prepared, and not again before
the page is loaded anew. This SDK asks again on purpose, so that a message the application had no
time for is not lost.

One message is on screen at a time, lowest `priority` first, then the one that was triggered first,
then the one that was edited last. The display interval runs from the end of a display. Embedded
messages and actions take no turn. Actions ignore a pause.

The last of the three rules is the one of Airship's guide, "the more recently updated message
appears first". Web was measured to follow the first two only. Messages that one event triggered show
there in the order of the listing at the first visit, and in the order of their ids at the next. This
SDK keeps the rule of the guide, because it gives the same order at every start.

After a pause all messages that waited show one after the other, also when the engine started paused.
Web shows one of them, and the others wait until something else moves its queue, such as another
message that is triggered. This differs on purpose. The guide describes a pause as a delay and no
more.

After a restart, a schedule that was waiting is prepared again. One that was on screen counts as
executed and reports `interrupted`; an embedded one is offered again instead. An execution that was
counted right before a crash is neither counted nor shown a second time.

What was prepared for one contact is not shown to the next. After a change of contact the waiting
schedule is prepared again, with audience, deferred content and limits asked anew. An embedded
message is taken back within about a second. A message that covers the app stays, as on Android.

An app or user that turns the `in_app_automation` feature off gives up every trigger that has fired,
also on disk. Trigger counts stay. The end of a message still on screen is reported if privacy
allows it, but what is stored about it no longer names the contact. The same goes for `contacts`.
While only Airship switches the feature off, nothing counts and nothing new shows, but
what has fired is prepared again afterwards.

The state of a schedule is stored right before its trigger counts. A crash between the two keeps the
message but not the restart of the count, so the next time a trigger with a goal above one fires after
a single event. The other order would lose the message instead.

An embedded message that no view has shown yet is taken back when its schedule was edited, left the
listing, or ended. After an edit it is prepared again. Taken back or offered again, it is charged to
each frequency constraint once per trigger.

### Views of an embedded message

Every view with the id shows a copy of the message, on a page of its own. Each copy sends an
`in_app_display`, and only the first says `is_first_display: true`. A dismissal in one view closes
all of them, with one resolution, whose `display_time` runs from the last display.

A view that goes away reports nothing, and the message stays on offer. The next view starts on the
first page and is another display in the same trigger session.

All views, at the same time or one after the other, add to one history of pages. `viewed_count` goes
on, a pager that was completed stays completed and is not reported again, and one summary holds the
pages of all views. The history runs on the wall clock, also while no view is there. It ends with the
process, and an app that starts again begins a new one.

## Frequency constraints

`{"id": "daily", "boundary": 2, "range": 1, "period": "days"}` allows 2 displays per day. Periods
are `seconds`, `minutes`, `hours`, `days`, `weeks`, `months` (30 days) and `years` (365 days).
A constraint that leaves the listing keeps its history for its range, in case it comes back. A new
range starts a new history.

## Experiments

```json
{ "experiment_id": "e1", "created": "2026-01-01T00:00:00Z", "experiment_definition": {
    "experiment_type": "holdout", "type": "static",
    "reporting_metadata": { "experiment_id": "e1" },
    "audience_selector": {}, "compound_audience": {},
    "message_exclusions": [{ "message_type": <predicate>, "campaigns": <predicate> }],
    "time_criteria": { "start_timestamp": 0, "end_timestamp": 1800000000000 } } }
```

Experiments are asked in order until one matches the user, who then belongs to its holdout. The
metadata of every experiment asked is reported as `experiments`. Other kinds are ignored. A held
out message charges frequency limits, counts as an execution and reports `control`.

`variant_audience` (unconfirmed) holds `id`, `audience_hash`, `audience_subset`, `holdout_subset`
and `reporting_context`. In the subset the message is shown, in the holdout subset it reports
`variant_control`, elsewhere `variant_miss`. The latter two charge no frequency limit.

## Ledger

Unconfirmed for web, taken from Android. A history of `triggered` and `execution` events that
limits count over. Results are `succeeded`, `holdout`, `variant_control`, `variant_miss`,
`audience_miss`, `interrupted` and `backfill`.

```json
{ "ledger_config": { "shared_ids": ["welcome"] },
  "limit_config": { "type": "shared", "exclude": { "or": [
    { "source": { "type": "other_schedules" },
      "match": { "type": "execution", "results": ["audience_miss"], "cancel": false } } ] } } }
```

`limit_config` is `self` (default) or `shared`, which also counts schedules that have a shared id in
common. Those on screen or on offer in an embedded view count as if they had ended.

Sources are `own_schedule`, `other_schedules`, `schedule` with `schedule_id`, and `any`;
`self` rules have no source. A match may name `time_bounds`, `shared_group`, `variant_audience`
and `trigger_id`. An unknown source or match excludes nothing.

An `execution` also carries the `session_id` of the trigger it belongs to (ours), which is how a
restart recognises one that was counted before a crash.

Events over a year old are folded by month, over two years by year. Above 10,000 rows, whole
histories are folded, oldest first.

## Events

```json
{ "id": { "message_id": "0f3c", "campaigns": {} }, "source": "urban-airship",
  "context": {
    "reporting_context": {}, "experiments": [],
    "display": { "trigger_session_id": "...", "is_first_display": true, "is_first_display_trigger_session": true },
    "pager": { "identifier": "p", "completed": false, "count": 1, "page_identifier": "a", "page_index": 0, "page_history": [] },
    "form": { "identifier": "f", "type": "form", "submitted": false, "response_type": "..." } } }
```

Members of `context` without a value are left out. `page_history` holds the pages before the
current one. `reporting_metadata` is missing on the tap of a button that validates or submits a
form. The members below are added next to `id`.

| Event | Members |
| --- | --- |
| `in_app_display` | |
| `in_app_resolution` | `resolution` |
| `in_app_button_tap` | `button_identifier`, `reporting_metadata` |
| `in_app_gesture` | `gesture_identifier`, `reporting_metadata` |
| `in_app_page_action` | `action_identifier`, `reporting_metadata` |
| `in_app_page_view` | `pager_identifier`, `page_index`, `page_count`, `viewed_count`, `page_identifier`, `completed` |
| `in_app_page_swipe` | `pager_identifier`, `to_page_index`, `to_page_identifier`, `from_page_index`, `from_page_identifier` |
| `in_app_pager_completed` | `pager_identifier`, `page_index`, `page_count`, `page_identifier` |
| `in_app_pager_summary` | `pager_identifier`, `viewed_pages` |
| `in_app_form_display` | `form_identifier`, `form_type`, `form_response_type` |
| `in_app_form_result` | `forms` |
| `in_app_permission_result` | `permission`, `starting_permission_status`, `ending_permission_status` |

A resolution is `{"type": "...", "display_time": "2.000"}`, in seconds with three decimals, as a string. Types are
`button_click` (with `button_id`), `user_dismissed`, `timed_out`, `interrupted`, `control`,
`message_click`, `variant_control` and `variant_miss`. Every scene that was shown ends as
`user_dismissed`, as on web 2.25.2. Only older messages have `button_click`, `timed_out` and
`message_click`. The Android and iOS SDKs
send the last three, no web bundle names them, and whether the server takes them from web is
unconfirmed. Those for messages nobody saw to
their end (`interrupted`, `control` and the variant ones) have a time of `"0.000"` and carry no layout
context.

`in_app_pager_completed` comes before the page view that completes the pager. One summary per pager
follows the resolution. A page in `viewed_pages` and `page_history` is
`{"page_identifier": "a", "page_index": 0, "display_time": "3.000"}`.

```json
{ "forms": { "f": { "type": "nps", "score_id": "s", "response_type": "nps", "children": {
    "s": { "type": "score", "value": 9 },
    "t": { "type": "text_input", "value": "REDACTED", "is_redacted": true } } } } }
```

A form with another `response_type` than `nps`, or without one, has `"type": "form"`,
`"response_type": "user_feedback"` and no `score_id`. `form_response_type` and the context keep what
the layout says, and so does a nested form.

Children are `multiple_choice`, `single_choice`, `score`, `toggle`, `text_input`, `email_input`,
`sms_input`, and nested `form` or `nps`. The tap that hands a form in follows its result. The tap of a
button that validates or submits a form has no `reporting_metadata`.

## Impressions

Usage of type `in_app_experience_impression`, for schedules with a `product_id`, sent on display.
An embedded message that is displayed again within one trigger session counts again only after more
than 30 minutes, whether in a second view or in a new one.
