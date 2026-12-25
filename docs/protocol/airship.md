# The wired SDK

What `crates/airship` relies on when it connects the other crates. Requests and payloads of one
feature are in that feature's own reference. This one covers the action maps, clicks on
notifications, landing scenes and the reports of a displayed scene.

Sources: the Airship Web SDK 2.25.2, and the iOS and Android SDKs where marked **mobile**. All
examples are invented. Items marked **unconfirmed** were not seen in any of these.

## Action maps

A map from action name to value. Buttons, scenes, `actions` schedules, messages and preference
centers carry one. All actions of a map run, whatever the others do, and in no order.

```json
{
  "add_tags_action": { "channel": { "trips": ["ferry"] } },
  "open_external_url_action": "https://tidewater.example/deals"
}
```

| Name | Short | Value | Seen in |
| --- | --- | --- | --- |
| `add_tags_action`, `remove_tags_action` | `^+t`, `^-t` | a tag, a list of tags, or `{"channel": {group: [tag]}, "named_user": {..}, "device": [tag]}` | web |
| `tag_action` | `^t` | `[{"type": "channel", "action": "add", "group": "trips", "tags": ["ferry"]}]` | web |
| `modify_attributes_action`, `set_attributes_action` | `^a` | `{"channel": {"set": {name: value}, "remove": [name]}, "named_user": {..}}`, or `[{"type", "action": "set", "name", "value"}]` | web, second name and short name mobile |
| `edit_subscription_list_action`, `subscription_list_action` | `^sl`, `^sla` | `[{"type": "contact", "action": "subscribe", "list": "fare_deals", "scope": "web"}]` | web, `^sla` mobile |
| `add_custom_event_action` | `^+e` | `{"event_name", "event_value", "properties", "transaction_id", "interaction_type", "interaction_id"}`, or `name` and `value` | web |
| `open_external_url_action` | `^u` | a URL, or `{"url": ".."}` | web with a URL, object and short name mobile |
| `deep_link_action` | `^d` | as above | mobile |
| `landing_page_action`, `wallet_action` | `^p`, `^w` | as above | mobile |
| `share_action`, `clipboard_action` | `^s`, `^c` | a text, or `{"text": ".."}` | web |
| `enable_feature` | `^ef` | `"user_notifications"`, `"background_location"` | web, short name mobile |
| `prompt_permission_action` | `^pp` | `{"permission": "display_notifications", "enable_airship_usage": true}` | mobile |
| `open_preference_center_action` | none | an id, or `{"preference_center_id": ".."}` | Android |
| `schedule_actions` | `^sa` | a schedule as in remote data. `type` defaults to `actions`, `id` and `created` are filled in | mobile |
| `cancel_scheduled_actions` | `^csa` | `"all"`, or `{"ids": [..], "groups": [..]}` | mobile |
| `scene_action` | `^sc` | `{"dsl": "..", "reporting_context": {..}}` | web |

- A scene button of Web SDK 2.25.2 opens a full URL in a new tab. It opens nothing for an object, for `^u`,
  for a relative URL and for `deep_link_action`. This SDK takes the object, the short name and the deep link too (ours).
- `contact` and `named_user` mean the same.
- `share_action` and `clipboard_action` need a user interaction.
- `"all"` cancels schedules of type `actions` only.
- `rate_app_action` exists on mobile only. This SDK skips it like any unknown action.
- `schedule_actions` and `scene_action` fail while the `in_app_automation` feature is off. A choice
  to turn it off erases what they stored (ours).
- Remote data may list a cancelled id later, or again. Cancelled ids are therefore kept for good,
  also without consent, until the app schedules the same id again (ours).

This SDK hands only `http`, `https`, `mailto`, `tel` and `sms` URLs to the system. Any other scheme
needs a navigation handler, because it could start whatever program the user has installed. A
relative URL starts from the page on web. Here it starts from the base that the navigation handler
names, or else from the address of `Airship::set_url`. Without either it cannot be opened outside
the app.

## A click on a notification

In this order:

1. Channel tags, tag changes, subscription lists.
2. The click. For the body it is a `click` web event with the `send_id`. For a button it is a
   custom event:

   ```json
   {
     "event_name": "button--rebook",
     "interaction_type": "ua_interactive_notification",
     "conversion_metadata": "send-42",
     "properties": {}
   }
   ```
3. The push's custom event. With a URL in the same push it carries `interaction_type` `url`, and
   here also the URL as `interaction_id`.
4. The push's scene.
5. The URL.

Step 1 is left out while tags and attributes are off, steps 2 and 3 while analytics is off, step 4
while in-app automation is off.

## Landing scenes

`dsl` is a layout, deflated without a header and encoded as standard base64. It becomes a schedule
that shows once and ends after 24 hours:

- `product_id` is `scene_page`, `priority` is the lowest there is, holdout groups are bypassed and
  `display_behavior` is `immediate`.
- One from a push takes the `send_id` as its id and has the `source` `push-action`. Three of
  those are kept, newer ones replace older ones.
- The web SDK triggers it with `foreground`. This SDK uses `active_session`, because a desktop app
  is often in front already when a notification is clicked.

## Reports of a displayed scene

The scene counts its own pages, forms and time. Bodies are in `layout.md`, the envelope is in
`automation.md`.

- `in_app_page_view` has a top level `page_history` with the pages before this one, next to the
  one in `context.pager`.
- Every `display_time` is a string with three decimals, such as `"3.000"`.
- The web SDK sends no `button` in `context`.
- A permission asked for by a scene is reported as `in_app_permission_result`, with
  `permission`, `starting_permission_status` and `ending_permission_status`.

## Addresses typed into a scene

- An email address is checked on the device: something before the `@`, and a host with a dot.
- A phone number is checked with `POST /api/channels/sms/format`. The `sender` goes with it if the
  chosen country has a registration, or else the `prefix`. The path is in the web SDK, the body is
  from mobile.
- Submitting the form registers the addresses with the contact. Commercial consent is only claimed
  if the form's `commercial_opted_in` is true.

## Consent and shutdown

| Web configuration | Here |
| --- | --- |
| `dataCollectionOptInEnabled` | `data_collection_opt_in`: every feature is off until the user agrees |
| `enabledFeatures` | `enabled_features`: what is on for a new user |
| `disableAnalytics` | `disable_analytics`: analytics stays off. A call that would turn it on fails and changes nothing, also `set_data_collection_enabled(true)` |

Web refuses the first two together, and so does the builder. In opt-in mode the first start stores
that everything is off, as the first visit does on web. A user who never answered then stays off in a
later version of the app without the option. While nothing is on, no request is made and no record
about the user is stored.

`shutdown` stops taking pushes first, then sends pending channel and contact edits and pending
events, those of an open message included, within the limit the app gives. Offline it fails at once.
What is left is sent in the next session (ours).

## Switched off by choice or from afar

A feature is in effect when the app and the user chose it and Airship does not list it in
`disabled_features`. The two ways to be off differ in what happens to stored data (ours):

| Off because | Collecting, using, sending | Stored data |
| --- | --- | --- |
| the app or the user chose so, or data collection is off | stops | erased at once, or at the next start |
| only Airship switched it off | stops | kept until Airship lifts the switch or the choice changes |

A remote switch lasts until the next app config, so it must not destroy what cannot be fetched
again. During one the SDK keeps events, the user and pending edits, device tags, schedules of the
device and what already fired. It offers no message, and it sends none of this. A choice made during
the switch counts at once: an opt-out erases, and still tells the server to clear device tags and to
leave the contact. A new run applies the switches of the cached app config before it sends anything.
Contact remote data is dropped in both cases, because it is fetched again.

Android treats both ways alike. A remote switch there deletes events, identifiers and tags, and
signs the user out. Only its in-app automation is merely paused.

## Web push needs a push service

A browser brings its own. The SDK has no default for a desktop app, so the app names an autopush
server or brings a transport. **Unconfirmed**: that Airship delivers to the endpoint of a push
service other than those of the big browsers.
