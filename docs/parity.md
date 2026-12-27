# Parity with the Airship Web SDK

This page lists the public API of version 2.25.2 of the Airship Web SDK, and what stands for it here. The rows follow Airship's class reference and web guide.

| Status | Meaning |
| --- | --- |
| yes | Does the same |
| different | Works, and differs as the note says |
| no | Not there. "Browser only" in the note means that it has no meaning in a desktop app |

"yes" means that the code does what Airship documents. Only a part has been tested against the live service, see the [status](../README.md#status).

<!-- counts -->
| Status | Rows |
| --- | --- |
| yes | 131 |
| different | 54 |
| no | 1 |
| no, browser only | 7 |
| All | 193 |
<!-- /counts -->

`python docs/parity_counts.py` counts the rows of this page and writes this table. With `--check` it changes nothing, and fails if the table is out of date. A row can stand for several names.

Names without a path are in the crate `airship`, and `airship-gpui` re-exports them all. `forms`, `scene_view`, and `preference_view` are modules of `airship-gpui`. Message Center is not part of the Web SDK, so it is not here either.

Airship's class reference also lists names from the inside of its SDK. They are not for apps, and the rows below leave them out: `_emitEffectiveFeatureChange`, `_sameFeatures`, `_transformNestedForm`, `applyRemoteConfig`, `createCountingEvaluate`, `createMockFeatureDb`, `createNotificationPermissionDelegate`, `isCompoundTrigger`, `isInAppEventTrigger`, `isPayloadOutOfDate`, `normalizeCss`, `queryPermission`, `transformTrackingFlags`, `IaxInteractionSubject`, and `IaxReportingSubject`.

## Set-up

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| Snippet and script, `UA.then` | `airship_gpui::init`, or `Airship::builder` without GPUI | different | A Rust crate. No script is loaded |
| `appKey`, `token` | `Config::builder`, `Credential::Token` | yes | `Credential::Secret` as well |
| US or EU script | `ConfigBuilder::site` | yes | `Site::Custom` takes any address, with a path if your proxy needs one |
| Custom domain proxy | `ConfigBuilder::site` with `Site::Custom` | different | One address stands for all hosts of Airship. The SDK asks a URL from remote data only if it is on your own host or, over https, on one of Airship's API hosts. Any other host gets no request, because the request would carry the credential of the app. The Web SDK asks such a host. Tried with a mock server behind a proxy, not with a real custom domain |
| `vapidPublicKey` | `ConfigBuilder::vapid_public_key` | yes | Push also needs a push server, see [Push](#push) |
| Default title, action URL, and icon for pushes | `ConfigBuilder::notification_defaults` | yes | A push without a title, an action URL, or an icon gets the default. GPUI's own system notifications show no icon, see [Push](#push) |
| `appVersion` | `ConfigBuilder::app_version` | yes | |
| `dataCollectionOptInEnabled` | `ConfigBuilder::data_collection_opt_in` | yes | The first start stores that everything is off, as the first visit does on the web. A user who never answered stays off in a later version of the app that leaves the option out |
| `enabledFeatures` | `ConfigBuilder::enabled_features` | yes | Cannot be combined with `data_collection_opt_in`. `build()` returns an error then, as the Web SDK refuses to start |
| `disableAnalytics` | `ConfigBuilder::disable_analytics` | yes | A call that would turn analytics on fails and changes nothing, `set_data_collection_enabled(true)` included |
| `workerUrl`, push worker | | no | Browser only |
| Secure bridge, AMP, tag manager | | no | Browser only |
| `components.inAppAutomation.enabled` | `ConfigBuilder::in_app_automation_enabled` | yes | |
| `components.inAppAutomation.startInPausedState` | `ConfigBuilder::start_in_paused_state` | yes | |
| `components.inAppAutomation.displayIntervalMs` | `ConfigBuilder::display_interval` | yes | A `Duration` |
| `components.inAppAutomation.displayBreakpoints` | `Options::display_breakpoints` | yes | The defaults are the Web SDK's, 1024 and 1920, for the longer side of the window |
| `components.inAppAutomation.matchBrowserDarkMode` | `Options::scheme` | different | A scene is light or dark as the window is when it opens, and keeps that. The next one follows the window again. `Scheme::Light` turns that off, and `Scheme::Dark` makes scenes dark everywhere. The option also applies to forms, prompts, and preference centers |
| `components.inAppAutomation.openUrlsInSameContext` | | no | Browser only. `Options::on_open_url` decides where a URL opens |
| `components.inAppAutomation.embeddedViews.selectors` | `Options::embedded_selectors` | different | A selector is the exact name of an `EmbeddedPlace` that the app draws, not a CSS selector |

## `UaSDK`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `isSupported` | | no | Browser only |
| `isAllowedPushRegistrationContext` | | no | Browser only |
| `isWebPushSupported` | `Push::is_supported` | different | True when the SDK has a push server and a VAPID key. The Web SDK says what the browser can do, so it is true there without a key |
| `canRegister()` | `Airship::can_register` | yes | |
| `create()` | `Airship::create` | yes | |
| `register()` | `Airship::register` | different | Asks the delegate for `display_notifications`, with `false` for `is_user_interaction`. The Web SDK asks the browser itself. After a failure of the network, the opt-in stands here and is sent later, so `is_opted_in` can be true. On the web it is false. See [Push](#push) |
| `ChannelRegistrationResult` | `ChannelId` | yes | |
| `getNotificationPermission()` | `Push::notification_permission` | yes | `Granted`, `Denied`, or `Prompt`. `None` stands for `undefined` |
| `isDataCollectionEnabled()` | `Airship::is_data_collection_enabled` | yes | Also false while remote data switches every feature off |
| `setDataCollectionEnabled()` | `Airship::set_data_collection_enabled` | yes | |
| Event `channel` | `Channel::id_changes` | yes | Yields the current id at once, then every change. `None` means there is no channel. `Channel::created` emits only the id of a new channel |
| Event `push` | `Push::messages` | yes | `Push::events` also says when to show and close a notification |
| `channel`, `contact`, `analytics`, `locale`, `permissions`, `components` | Methods of the same names on `Airship` | yes | |
| `privacyManager` | `Airship::privacy` | yes | |
| `handlers` | `Airship::set_navigation_handler` | yes | There is no object in between. See [Navigation](#navigation) |
| `CustomEvent`, `errors` | `CustomEvent`, `Error` | yes | |
| `plugins.get()`, `plugins.load()`, `Plugins` | | no | Browser only. The two plugins are part of `airship-gpui` |

`Airship` has these calls that the Web SDK does not need:

- `foreground` and `background` say whether a window of the app is active. `airship-gpui` calls them.
- `ready` waits until the SDK has started.
- `shutdown` sends what is queued, up to a time limit, and stops the SDK. `airship-gpui` calls it when the app quits. A page has no such moment.

## `UaSDK.Channel`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `id()` | `Channel::id` | yes | `wait_for_id` waits for the first one |
| `optedIn()` | `Channel::is_opted_in`, `Push::is_opted_in` | yes | False while the push feature is off, as on the web |
| `optOut()` | `Push::opt_out` | different | Both fail when Airship cannot be told. Here the opt-out stands and is sent later. On the web the user stays opted in. It also drops the push subscription, which the Web SDK keeps |
| `editTags()` | `Channel::edit_tags` | yes | |
| `editAttributes()` | `Channel::edit_attributes` | yes | |
| `subscriptions.list()`, `subscriptions.edit()` | `Channel::subscriptions` with `list` and `edit` | yes | |

## `UaSDK.Contact`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `identify()`, `reset()` | `Contact::identify`, `Contact::reset` | different | Without a channel, the Web SDK rejects the call and forgets it. Here it is kept and sent once there is a channel. After a failure that may pass, this SDK tries again and the Web SDK does not, so an error does not mean that the change will not happen |
| `editTags()`, `editAttributes()` | `Contact::edit_tags`, `Contact::edit_attributes` | different | An edit right before `identify` or `reset` goes to the contact it was made for. The Web SDK sends it to the next one |
| `subscriptions.list()`, `subscriptions.edit()` | `Contact::subscriptions` with `list` and `edit` | yes | |
| `associateChannel()` | `Contact::associate_channel` | yes | |
| `registerEmail()`, `TrackingConsent` | `Contact::register_email`, `EmailOptions`, `TrackingConsent` | yes | Opt-in dates, double opt-in, properties, and consent to open and click tracking. Returns the channel id |
| `registerSms()` | `Contact::register_sms` | yes | Returns the channel id |
| `registerOpen()` | `Contact::register_open` | yes | Takes identifiers as well |
| Event `conflict`, `ConflictEvent` | `Contact::conflicts`, `ContactConflict` | yes | `edits` holds the tags, attributes, and subscriptions as `AudienceEdits` |
| `AssociatedChannel` | `AssociatedChannel` | yes | |

The rest of `Contact` has no public counterpart in the Web SDK:

- `named_user_id` and `changes` tell the app who the contact is.
- `channels`, `resend_opt_in`, and `disassociate_channel` manage the email addresses and phone numbers of the contact. They call the endpoints of Airship's Android and iOS SDKs. The documentation of the Web SDK does not name these endpoints, so it is unconfirmed that Airship accepts these calls from a web channel. A preference center uses them where its definition asks for addresses.
- `validate_sms` checks a phone number with Airship. The Android SDK has the same call.

## Editors

In all of them, `apply` stores the change and returns, as on the web when there is a channel. Delivery happens in the background. Without a channel, the Web SDK rejects the change and loses it. Here it is kept and sent once there is a channel. After a server error or without a connection, the Web SDK waits for the next edit or the next visit, and a 429 throws the change away. This SDK keeps the change in all of these cases and tries again by itself.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `TagEditor` `add`, `remove`, `set`, `apply` | `TagEditor`, same names | yes | |
| `TagList`, `TagMutationsPayload` | `TagMutations` | yes | |
| `AttributeEditor.set()` with a string, number or date | `AttributeEditor::set`, `AttributeValue` | yes | |
| `AttributeEditor.set()` with an object | `AttributeEditor::set_json` | yes | The instance and the expiry are arguments, not part of the name and value |
| `AttributeEditor.remove()`, `apply()` | `remove`, `remove_json`, `apply` | yes | |
| `SubscriptionListManager`, `SubscriptionListEditor` `subscribe`, `unsubscribe`, `apply` | `ChannelSubscriptions`, `SubscriptionListEditor` | yes | |
| `ScopedSubscriptionListManager`, `ScopedSubscriptionListEditor`, `ScopedSubscriptionListIdentifier` | `ContactSubscriptions`, `ScopedSubscriptionListEditor`, `Scope` | yes | |
| `AssociatedIdentifiersManager` `list`, `edit` | `Analytics::associated_identifiers` with `list` and `edit` | yes | |
| `AssociatedIdentifiersEditor` `add`, `remove`, `set`, `clear`, `apply` | `AssociatedIdentifiersEditor`, same names | yes | A channel can have 20 identifiers. A key or an identifier has 1 to 255 characters. `apply` returns an error for more |

## `PrivacyManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `listEnabled()` | `PrivacyManager::enabled` | yes | `is_enabled` asks for one feature |
| `enable()`, `disable()` | `PrivacyManager::enable`, `PrivacyManager::disable` | yes | |
| `'all'` | `Feature::ALL` | yes | |
| `PrivacyManagerFeature` | `Feature` | yes | The same six features |
| Features disabled for the whole project | Applied from remote data | yes | What is stored stays until the feature is back |

## `AnalyticsManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `isEnabled()`, `setEnabled()` | `Analytics::is_enabled`, `Analytics::set_enabled` | yes | `is_enabled` is false without a channel, as on the web. Deprecated there in favor of the privacy manager |
| `trackScreen()` | `Analytics::track_screen`, `Airship::track_screen` | yes | `clear_screen` ends a screen without a new one |
| `associatedIdentifiers` | `Analytics::associated_identifiers` | yes | |

Sessions differ in two ways:

- The half hour after which a new session begins counts from the last time the user came to the app or left it. On the web it counts from the last load of a page. An app that stays open keeps its session, as an open page does. While the app is in front the SDK notes the time every five minutes, so a crash does not end the session.
- A click on a push begins a new session that is credited to the push if the user comes to the app within 20 seconds. It is enough that a running app comes to the front. On the web it takes the load of a page.

## `CustomEvent`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `new CustomEvent(name, value, properties, transactionId)` | `CustomEvent::new` with `value`, `property`, `properties`, `transaction_id` | yes | |
| `interactionId`, `interactionType` | `CustomEvent::interaction`, `interaction_id`, `interaction_type` | different | Without an id, the event carries the address that the app gave to `Airship::set_url`. The Web SDK reads the address of the page when the event is made, and this SDK reads it when the app calls `track` |
| `track()` | `Analytics::track` | different | Checks the event, the channel, and privacy, in this order as on the web, and fails with the first that applies. Without a channel that is `Error::MissingChannel`. `ConfigBuilder::custom_events_wait_for_channel` keeps the events until there is one. Events also wait while a channel that Airship lost is replaced. Returns the operation id. It refuses some events that the Web SDK sends, see below |
| `templates.account.RegisterEvent` | `templates::account::registered` | yes | |
| `templates.media` `BrowsedContentEvent`, `ConsumedContentEvent`, `StarredContentEvent`, `SharedContentEvent`, `MediaEvent` | `templates::media` `browsed`, `consumed`, `starred`, `shared`, `Content` | yes | |
| `templates.retail` `BrowsedEvent`, `AddedToCartEvent`, `PurchasedEvent`, `StarredProductEvent`, `SharedProductEvent`, `RetailEvent` | `templates::retail` `browsed`, `added_to_cart`, `purchased`, `starred`, `shared`, `Product` | yes | |

The name, the interaction type, the transaction id, and each text property can have 255 characters. `track` returns `Error::Validation` for a longer one. An interaction id that is too long is cut and gets a hash at its end, as on the web. All properties of an event together can have 32,768 characters as JSON.

The Web SDK sends some events that `track` refuses here with `Error::Validation`: a text property of more than 255 characters, a property that is `null` or an object, and a value that is `NaN` or infinite, which arrives as `null`. A value is rounded to six decimal places here, and the Web SDK sends a very small one such as `0.0000004` unrounded.

## `ComponentManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `featureFlags` | `Airship::feature_flags` | yes | |
| `inAppAutomation` | `Airship::in_app` | yes | |
| `embeddedViews` | `Airship::embedded`, `airship_gpui::EmbeddedView` | yes | |
| `preferenceCenters` | `Airship::preference_centers` | yes | |

`Airship::components` returns all four together.

## Feature flags

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `FeatureFlagManager.get()` | `FeatureFlags::get` | yes | |
| `FeatureFlagManager.trackInteraction()` | `FeatureFlags::track_interaction` | yes | |
| `FeatureFlag` `data`, `eligible`, `exists` | `FeatureFlag`, same names | yes | `name` as well |
| `FlagControlOptions`, `VariableControlOptions` | Evaluated inside the SDK | yes | An app cannot read them |
| Automated rollouts, A/B tests | Evaluated inside the SDK | yes | The rules for the audience follow the mobile SDKs |

Create the channel before you ask for a flag or a preference center. As in the Web SDK there are none without one, and nothing is fetched before the app asks for a channel. Until then both fail with `Error::MissingChannel`. While a channel is being created, `get` waits for it.

## In-app automation

The Web SDK calls this part `InAppAutomationManager`.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `isPaused()`, `setPaused()` | `InAppAutomation::is_paused`, `pause`, `resume` | different | After a pause, all messages that waited show one after the other. The Web SDK shows one of them and leaves the others until something else moves its queue |
| `getDisplayInterval()`, `setDisplayInterval()` | `InAppAutomation::display_interval`, `set_display_interval` | yes | A `Duration` |
| `setDisplayDelegate()` | `InAppAutomation::set_display_delegate` | different | The delegate is asked again about a message that it held back. The Web SDK asks once. See the next row |
| `InAppDisplayDelegate` `isMessageReadyToDisplay`, `messageWillDisplay`, `messageFinishedDisplaying` | `DisplayDelegate` `is_ready_to_display`, `will_display`, `finished_display` | different | The delegate is asked when it is the turn of the message. After a no it is asked again after 15 seconds, and at once when a pause ends, another message closes, the screen changes, the app comes to the front, or the app calls `InAppAutomation::notify_display_conditions_changed`. On the web a no stands until the page loads again |
| `InAppAutomationDetails`, `InAppCampaigns` | `MessageDetails` | yes | `message_type` is an `Option`, and `None` when the schedule names no type |
| `setCustomViewDelegate()`, `InAppCustomViewDelegate.onCustomViewShown()` | `airship_gpui::set_custom_view_delegate`, `CustomViewDelegate::custom_view_shown` | different | The app can set one delegate at a time, whenever it likes. It returns a GPUI view. A property that is no text comes as its JSON text, and the Web SDK gives the typed value. A custom view that nobody draws is an empty place in its message. `Options::require_custom_views` holds back such messages instead |
| `InAppCustomViewHandler.destroy()` | Dropping the view | yes | |
| `LedgerConfig`, `BaseLedgerEvent`, `ExecutionLedgerEvent`, `TriggeredLedgerEvent` | Evaluated inside the SDK | yes | An app cannot read them |
| `ExclusionRule`, `ExclusionSet`, `SelfExclusionRule`, `SelfExclusionSet` | Evaluated inside the SDK | yes | The rules follow the mobile SDKs |
| `AnySource`, `OwnScheduleSource`, `OtherSchedulesSource`, `ScheduleSource` | Evaluated inside the SDK | yes | |
| `BaseEventMatch`, `ExecutionEventMatch`, `TriggeredEventMatch` | Evaluated inside the SDK | yes | |
| `CurrentSharedGroup`, `NotCurrentSharedGroup`, `SharedGroupId` | Evaluated inside the SDK | yes | |
| `CurrentVariantAudience`, `NotCurrentVariantAudience`, `VariantAudienceId`, `VariantAudience` | Evaluated inside the SDK | yes | |

What messages can contain, from the web guide and the mobile SDKs:

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| Scenes and their forms, `EmailRegistrationReport`, `SmsRegistrationReport` | Drawn by `AirshipLayer` | different | Round corners cut boxes, buttons and images, also while they scroll. As in the Web SDK, what a `button_layout` or a stack holds and the figure of a `toggle` are not cut by the round border and take presses there. Text and the app's own views are not cut. An animated image that mixes with other layers of a background stands still. The events of a scene and their times are those of the Web SDK. Events of one moment can come in another order, which in the Web SDK can change from one time to the next. A message shows once its pictures are loaded, and not at all if one cannot load. The SDK waits 30 seconds for a picture that never answers, the Web SDK longer. Time in a minimized window does not count as display time. The first page of a pager inside a page counts as viewed when it is shown; the Web SDK reports it, and a summary of that pager, also if nobody saw it. A form whose only field is a child form that was not sent waits for that form; the Web SDK sends an empty result. Questions in a nested or second pager and beside a pager are reported once their pages were reached; the Web SDK leaves them out. Two different buttons send a form once, not twice. A space or Enter in a field or a dropdown inside a button does not press that button; in the Web SDK it does. A phone number is checked in an immediate form too: a wrong one holds the form back, where the Web SDK sends it as typed. A number check that failed is repeated, where the Web SDK can no longer send the form. An email address with blanks around it is reported without them; the Web SDK leaves it out. An attribute of an answer that was taken back is not set. Inputs, forms and pagers with one identifier, or with none, share one state as in the Web SDK; inputs of different kinds with one identifier keep their own values, which the Web SDK mixes. A page action that still waits for its delay holds no form back; in the Web SDK the answers of a form that is judged on demand go out only after it. A required field that is emptied makes an immediate form invalid also beside a page that turns by itself; in the Web SDK the form stays valid. The answers of a child form that is judged in the same moment as its parent are kept; the Web SDK loses them. `enabled` holds back buttons and tap handlers and no inputs, as in the Web SDK. Triggers that set each other off in a circle stop after one round; in the Web SDK they never end. A scene that comes to a view that cannot be read goes away at once and reports no end, as on the web, but tells the tap or the page action that led there once, not twice. A gesture, a way in, a label directive or a visibility with an unknown word is left out; the Web SDK shows nothing of such a scene |
| Banners, modals and full-screen messages | Drawn by `AirshipLayer` | yes | |
| HTML messages | `airship_webview::WebContent`, or `SceneExtensions` with `HostView::Web` | different | On Windows the crate `airship-webview` shows them inside the window. A plain colour that lets a page through is drawn in the page; gradients, pictures and layers of the app that let it through are not (README, "Web pages and videos"). While a web view is made, foreground tasks of the app wait, about a second each time. On other systems they show only if the app supplies a web view |
| Web views in scenes | `airship_webview::WebContent`, or `SceneExtensions` with `HostView::Web` | different | On Windows the crate `airship-webview` shows them inside the scene, with the same limits as an HTML message. On other systems, without a web view from the app, a button opens the page in the browser |
| Videos in scenes | `airship_webview::WebContent`, or `SceneExtensions` with `HostView::Video` | different | On Windows the crate `airship-webview` plays files, YouTube and Vimeo inside the scene, with the same limits as an HTML message. On other systems, without a player from the app, a button opens the video in the browser. After a video has ended the first press on play starts it again; in the Web SDK the second one does. A video in the background is left out everywhere. A video with controls keeps the mouse, so a drag on it turns no page |
| Multi-select dropdowns | `dropdown_input` | yes | Neither SDK has several choices in a dropdown. A dropdown takes one choice, as on the web |
| Dropdown options that change while the list is open | `Select::set_options` | different | The highlight, the keys and a click elsewhere do what they do in Edge: a highlight stays in its row, whatever option stands there then. If the chosen option goes, none is chosen here, where a browser takes the first |
| AI inference | `SceneExtensions::text_model`, `infer_from_text` | yes | The Web SDK ignores such settings, and so does this SDK as long as the app gives it no model. With a model, the result is reported in the form that Android sends |
| Region triggers | | no | They never fire. The web guide does not list them as triggers either |
| URL triggers | `Airship::set_url` | different | An app has no page URL, so it has to report where the user is. It can do so at any time, and each call counts as one visit, also with the same URL. The Web SDK looks at the URL when the page loads |
| Scene chaining, frequency limits, display windows | Evaluated inside the SDK | yes | |
| Actions in scenes | `Actions` | yes | Whatever the user does in a scene counts as an interaction, be it a click, a key, a gesture, or an answer. Only actions that run by themselves are passive. The SDK refuses to share or copy for those |
| Copy to clipboard | Action `clipboard_action` | yes | |
| Permission requests from scenes | Action `prompt_permission_action` | different | Needs a delegate for each permission. `airship-gpui` sets the one for notifications, and on Windows the one for the location. A delegate always hears `true` for `is_user_interaction` when a scene asks. On the web this action does nothing in a scene |
| Email tracking consent in scenes | Sent with the registration | yes | |
| Text input redaction | Applied to reports | yes | An input that nobody filled in says `REDACTED` too, as on the web |
| Live announcements for screen readers | Made by the SDK | different | Errors, notifications and new pages are live regions. A label with `is_accessibility_alert` and the page number that an indicator with `announce` asks for are told too, which the Web SDK does not do. Checked through Windows UI Automation, not with a screen reader |
| Names of the views of a scene for screen readers | `content_description`, `localized_content_description` | different | An override of either names every view. The Web SDK applies it only to `stack_image_button` and `stack_image_view`, and other views keep their first name. A label, stack, scroll area or `empty_view` with a description has it as its name here, and none on the web. A description without any words is passed over for the other one |
| Left-to-right and right-to-left scenes | `Options::layout_direction` | different | The Web SDK follows the `dir` of the page. Here the language decides, unless the app names the direction. In text fields a click, a drag, the caret, the selection, Home, End and the arrow keys go where they go in Edge 159, also in mixed text and around brackets, with these limits. A click or a drag in text with characters that embed or override a direction can end at other places. Beside any character that sets a direction, Ctrl with an arrow key, Backspace or Delete, and Left or Right from a selection, can stop elsewhere. So can Ctrl with these keys in a Hebrew word with a quote or an apostrophe in it. Text around an emoji that is joined from several has some places of its own. A selected emoji is marked in another width, and a double click on one does not take the word or blank before it. A double click on the blank at which a row wraps, beside words of the other direction, takes the blank and not the word. A drag upwards that starts with a triple click on an empty line or on a last line without a break takes whole lines, and Edge stops at a letter. In a left-to-right field, the places beside a joiner (U+200D) between a Hebrew or Arabic word and a line break can differ from Edge. In text that is wider than its field for one line, all places are a pixel or two off once it has scrolled. A number that is broken over two rows inside words from right to left has its caret at the break in the lower row, and Edge has it in the upper one. Up and Down can take the letter beside the one that Edge takes if the caret is within two pixels of a letter's middle or edge, and a click there can fall on its other side |
| Focus rings and scroll bars from the CSS of the page | `Options::host_style`, `HostStyle` | different | A scene has the focus rings and scroll bars of a browser by default, also in text fields for many lines. Typing and moving the caret bring it into view in every scroll area around the field, by as much as in Edge; dragging a selection past the edge of an area does not scroll that area, as it does in Edge. Page Up and Page Down put the caret at the top of the field and of the areas, as in Edge. In a field that shows less than about one row they move the caret by a row, where Edge scrolls the field. `button_focus_ring`, `scrollbar_width`, and `scrollbar_colors` change them. No CSS is read |
| Pages with `color-scheme: dark` | `HostStyle::scrollbar_colors` | different | Such a page also gives a scene dark inputs and another color for selected text. Here an app can change only the scroll bar |
| Letter spacing, `kerning` | Drawn by the SDK | yes | |
| Line breaking and soft hyphens | Drawn by the SDK | different | Rows break as in Edge 159, with these limits. Khmer, Lao and some Burmese texts break between other words, because the dictionary is another one. A soft hyphen at the end of a row is always drawn as "-", also in a font with a hyphen of its own. Arabic letters do not join where the style changes inside a word. A tab at the start of a line of markdown ends at a tab stop, where the Web SDK draws four spaces |
| Selecting the text of a scene | `HostStyle::selectable_text` | different | With the mouse and Ctrl+A, as in Edge 159. A double click in Chinese, Japanese or Thai text takes one character or a run of katakana, where Edge takes a word of its dictionary. [Selecting text](protocol/scene-view.md#selecting-text) names the other limits |
| Transitions of banners and modals | Drawn by the SDK | different | They look and last as on the web. An exit ends after 60 seconds at the latest. Meanwhile your app takes clicks and the wheel, as on the web |
| The app beside a banner | Drawn by `AirshipLayer` | different | It takes clicks as usual. On the web, the element around a banner takes every click, until the way out is over |
| Pages of a scene that turn by a drag, a button or a clock | Drawn by the SDK | different | With the distances, the speed, the slide and the holds of the Web SDK, also for a pager on a page of another one. As there, pages slide and pass over clicks only in a modal, and in banners and embedded scenes they change at once. Keys and the wheel turn no page there either. If the user wants reduced motion the page of a modal changes at once here, on the web it still slides and passes over clicks meanwhile. A dropdown keeps a drag that starts on it. Letting go always ends a hold, also outside of the window. So does a window that is hidden, and a drag that moves the banner around the pages. That one reports no hold, and of its release only the going on of the story runs. On the web, a story that such a hold has paused can stand still for ever |
| Keyboard focus of a scene | Set by the SDK | different | As on the web, a scene with several pages takes the focus when it opens and with each new page, also from your app. Here your app gets it back after every scene, also if several were open and whichever closed first, or if the view with the focus hid itself first, or if your app only stops to draw one, however often. On the web it gets it back only after a modal with a shade. Pages that are out of view have no tab stops here. A notification card keeps the focus that the user gave it. Tab also comes to a stack or container that runs on a tap; on the web no key does. Tab reaches every web page of a scene, on the web only one that lies between two other tab stops |
| Timed actions of a page | Run by the SDK | different | A delay can have a fraction of a second. Every action runs here. In tests of the Web SDK, actions with a delay of 0 or 1 second ran, and those with 0.3, 0.5, 0.9, 1.5 or 2.5 seconds never did |
| Scenes with a missing or a wrong part | Read by the SDK | different | Of 1001 varied scenes, the 726 that the Web SDK shows show here too. Known to be missing are only views inside more than 31 others. The Web SDK shows nothing of many scenes whose broken part is left out here, such as a color that is no object or a text of a label override that is a number. A scene that lacks a part ends when it does on the web, also if that part is hidden or on a later page ([layout.md](protocol/layout.md), "Views that lack a part or have a wrong one") |
| Views of one scene with the same identifier, or without any | They share one state | different | As on the web, two such inputs of one kind have one value, two such forms send one report, and two such pagers turn together. Inputs of different kinds keep their own values here, where the Web SDK mixes them, and pagers of different lengths or with `branching` differ in rare cases ([layout.md](protocol/layout.md), "Views of one name") |
| A button whose label names no `type` | Drawn by the SDK | different | The button shows its text here. On the web it is empty |
| Deferred content and audience checks at the server | Evaluated inside the SDK | different | Only hosts of Airship are asked, because the request carries the credential of the contact or channel. The Web SDK asks any host. When the contact changes while a message waits, the check is made again. The Web SDK keeps the first answer |

## Embedded views

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `EmbeddedViewManager.create()` | `airship_gpui::EmbeddedView::new` | different | A GPUI view, which the app renders where it wants. Every view with one id shows its own copy of the message and sends a display, and only the first is an impression. Closing one copy closes all. If the parent is higher than the message, the app puts a spacer on both sides, as the doc of `EmbeddedView` shows |
| `View.render()` | `EmbeddedView::render_now` | yes | Puts the message that waits into the view at once, and returns its details. The view also follows its messages by itself |
| `View.destroy()` | Dropping the view | yes | |
| `EmbeddedSelectorManager` `set`, `setAll`, `remove`, `removeAll` | `EmbeddedSelectors` `set`, `set_all`, `remove`, `remove_all`, with `EmbeddedPlace` | different | A selector is the exact name of a place that the app draws, not a CSS selector. Several places with one name show a copy each. They do not affect an `EmbeddedView` that the app made itself |

`EmbeddedViews::messages` lists the messages for an id, for an app that draws them itself.

## Preference centers

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `PreferenceCenterManager` `list`, `get` | `PreferenceCenters::list`, `PreferenceCenters::get` | yes | `changes` reports edits made at Airship. `open` and `save` help an app that draws its own |
| `PreferenceCenter`, `Options`, `CommonDisplay` | `PreferenceCenter`, `preference_center::Options`, `preference_center::Display` | yes | The model follows the mobile SDKs |
| `CommonSection`, `LabeledSectionBreak` | `preference_center::Section` | yes | |
| `ChannelSubscriptionItem`, `ContactSubscriptionItem` | `preference_center::Item` | yes | |
| `ContactSubscriptionGroupItem`, `ContactSubscriptionGroupItemComponent` | `preference_center::Item`, `GroupComponent` | yes | |
| `AlertItem`, `Button`, `IconDisplay` | `preference_center::Item`, `AlertButton`, `AlertDisplay` | yes | |
| `NotificationOptInCondition` | `preference_center::Condition` | yes | |
| `Options.merge_channel_data_to_contact` | `preference_center::Options` | yes | The page and `PreferenceCenters::open` count the lists of the channel as lists of the contact too |
| `Actions.enable_feature` | Action `enable_feature` | yes | |
| Preference center page | `airship_gpui::preference_center`, `open_preference_center` | different | Drawn in the app. The Web SDK leaves this to a hosted page or to your site. An app can also take the data alone from `Airship::preference_centers` and draw its own page |

A preference center needs a channel, as on the web. Until the app asks for one, `list` and `get` fail with `Error::MissingChannel`. Saved choices are sent once there is a channel.

## Navigation

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `HandlersManager.setNavigationHandler()` | `Options::on_open_url`, `Airship::set_navigation_handler` | yes | A relative URL arrives whole once the app has called `Airship::set_url` |
| `HandlersManager.createRouterNavigationHandler()`, `RouterNavigationHandlerOptions` | `RouterNavigation::new` | yes | One base URL stands for the origin and `basePath`. `navigate` returns a future, and if it fails, the SDK opens the URL itself, as on the web |
| `NavigationHandler.openUrl()` | `NavigationHandler::open_url` | different | Also gets the URL of a clicked push and links in the text of a scene, which the Web SDK does not pass on |

A URL that no handler takes opens in the system's browser, if its scheme is `http`, `https`, `mailto`, `tel` or `sms`. The SDK refuses other schemes. A relative URL starts from the base of the handler, or else from the address of `Airship::set_url`. Without either, only a handler can open it.

There is one handler at a time. `Options::on_open_url` sets it, and `Airship::set_navigation_handler` replaces it.

## `LocaleManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `get()`, `ResolvedLocale` | `LocaleManager::get`, `Locale` | yes | `changes` reports a new locale. On Windows the country is the one of the regional format if that has the language of the user interface, as in Edge |
| `set()`, `Locale` | `LocaleManager::set`, `set_language`, `set_country` | yes | |
| `clear()` | `LocaleManager::clear` | yes | |

## `PermissionsManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `checkPermissionStatus()` | `PermissionsManager::check` | yes | `NotSupported` without a delegate. `check_all` as well |
| `requestPermission(permission, isUserInteraction, enableAirshipUsageOnGrant)` | `PermissionsManager::request_permission` | yes | `request` is the short form, for a request that no user started |
| `setDelegate()` | `PermissionsManager::set_delegate`, `remove_delegate` | yes | |
| `PermissionDelegate` | `PermissionDelegate` | yes | A delegate that wants to know whether the user started the request implements `request_permission` |
| Built-in delegate for `display_notifications` | Set by `airship-gpui` | different | On Windows it reports what the system says. Elsewhere it remembers the answer to the SDK's own question, because GPUI cannot open a system dialog |
| Built-in delegate for `location` | Set by `airship-gpui` on Windows | different | It reports the system's consent to the location, and asks the system for it. Elsewhere the app supplies a delegate |

## Errors

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `AnalyticsDisabledError`, `DataCollectionDisabledError`, `FeatureCannotEnableError`, `FeatureDisabledError`, `InvalidConfigurationError`, `InvalidValueError`, `UnsupportedContextError`, `UserDeniedPermissionError`, `ValidationError` | The variants of `Error` with the same names, without the ending | yes | Without a channel, `track` returns `Error::MissingChannel`, where the Web SDK has a `DataCollectionDisabledError`. No call returns `FeatureCannotEnable`. Turning analytics on against `disable_analytics` gives `AnalyticsDisabled` |
| `ReportingDisabledError` | `Error::is_reporting_disabled`, `Error::is_data_collection_disabled` | different | Methods instead of parent classes. They answer as `instanceof` does on the web, also for `Error::MissingChannel` |

`Error` has more variants, for network, storage and server failures.

## Push

The Web SDK documents these as features of the browser and its service worker.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| The browser's push service | `Options::push_server`, `Options::push_transport` | different | The app chooses an autopush server, which keeps a push until the app takes it or its time to live is over. Delivery from Airship to it is unconfirmed |
| Push while no page is open | `Options::push_server` | different | A push that is sent while the app does not run arrives at the next start, unless its time to live is over by then. A browser in the background shows it at once |
| The browser asks for permission | `airship_gpui::opt_in_prompt` | different | Windows never asks, so the SDK draws the question. `register` opts in without one |
| The browser shows the notification | `Options::notifications` | different | System notifications by default on Windows. Cards in the window elsewhere, or when the app asks for them |
| A click opens the site if no tab is open | `Options::on_open_window` | different | The app opens its own window. Without the hook, only a URL opens. A click on a notification that an earlier run of the app left reaches nobody |
| Title, text and buttons | Shown | yes | |
| Icon and image | Shown in the cards and by Windows | yes | Windows leaves SVG and AVIF pictures out. GPUI's own system notifications show no pictures |
| Sound and badge | Sound of the system | different | A notification in Windows makes the system's sound, and a card makes none. Airship's web pushes have no field for a sound or a badge |
| Report of a dismissed notification | `Push::notification_dismissed` | yes | GPUI's own system notifications do not report it |
| Actions on click, for URLs, tags, subscription lists, scenes and custom events | Run by the SDK | yes | |

## Forms plugin

The Web SDK loads `AirshipSubscriptionFormFactory` as a plugin. Its options `EmailFormOptions`, `SmsFormOptions`, `FormOptionsBase`, and `DisplayOptions` are `SubscriptionOptions` here. `SubscriptionPluginModalOptions` is `ModalOptions`.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `embedForm()` | `airship_gpui::subscription_form` | yes | |
| `setupModalForm()` | `airship_gpui::subscription_modal` | yes | |
| `SubscriptionPluginForm.destroy()` | Dropping the entity | yes | |
| `SubscriptionPluginModalForm` `open`, `close`, `destroy` | `SubscriptionModal::open`, `close`, dropping it | yes | Escape closes it as well |
| Events `open`, `close`, `ModalEvents` | `ModalEvent::Opened`, `ModalEvent::Closed` | yes | |
| `onRegister`, `EmailRegistrationEvent`, `SmsRegistrationEvent` | `SubscriptionEvent::Registered`, `Registration` | yes | Carries the channel id as well. `SubscriptionEvent::Failed` reports an error |
| Event `registration` of the factory | `Options::on_registration` | yes | One callback for all forms and dialogs. Each also emits its own `SubscriptionEvent::Registered` |
| `platform` | `FormChannels` | yes | Email, SMS or both |
| `size` | `FormSize` | yes | |
| `i18n`, `defaultTranslation`, `Translation`, `Translations` | `Translations`, `FormText`, `FormString` | different | Texts are read as HTML, with links, lists, headings, and inline styles. Images and CSS classes are not drawn, and tables become plain rows |
| `dismissAfterSubmitDelay` | `ModalOptions::dismiss_after_success` | yes | |
| `automatic`, `SubscriptionPluginModalTiming` `appearDelay`, `disappearDelay`, `askAgainDelay`, `displayPredicate` | `ModalOptions::automatic`, `Automatic`, `Timing` | yes | All modals share one memory, unless the app gives them ids. `Automatic::skip_registered` spares users who registered already |
| Email `doubleOptIn` | `EmailChannel::commercial`, `CommercialOptIn::Double` | yes | |
| Email `getProperties` | `CommercialOptIn::Double` with `properties` | yes | The SDK asks for them right before it registers the address |
| `senderId` | `SmsChannel::new` | yes | |
| `country` | `SmsChannel::country`, `Country` | yes | The United States and Canada, as on the web. Other calling codes work too |
| HTML templates and CSS | `Theme::style` with `Part`, `CustomView` in `SubscriptionOptions::view` | different | A style for each part of a form, or a view that the app draws itself. No HTML template and no CSS is read |

Each field of `Translation` is a `FormString`, except `terms`:

| `Translation` | `FormString` |
| --- | --- |
| `terms` | The argument of `FormText::new` |
| `heading`, `footer`, `bannerUrl` | `Heading`, `Footer`, `BannerUrl` |
| `submitButton` | `Submit` |
| `successHeading`, `successMessage` | `SuccessHeading`, `SuccessMessage` |
| `placeholderEmail`, `placeholderMsisdn` | `EmailPlaceholder`, `PhonePlaceholder` |
| `invalidEmail`, `invalidMsisdn` | `InvalidEmail`, `InvalidPhone` |
| `genericError` | `Failed`. `Refused` and `Unreachable` say more about what went wrong |

Texts that you leave out are in English or French. The heading, the footer, the banner, and the success message show only if you give them, as on the web.

## HTML prompt plugin

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `type`, alert or bell | `PromptOptions::alert`, `PromptOptions::bell` | yes | |
| `appearDelay`, `disappearDelay`, `askAgainDelay` | `PromptOptions::timing` | yes | All three count from the call of `prompt`, not from the display, as on the web |
| `auto` | `PromptOptions::automatic` | yes | |
| `position` | `PromptOptions::edge`, `PromptOptions::align` | yes | |
| `i18n` | `PromptOptions::text` | yes | |
| `logo` | `PromptOptions::logo` | yes | |
| `stylesheet` | `PromptOptions::theme` with `Theme::style`, `CustomView` in `PromptOptions::view` | different | A style for each part of the prompt, or a view that the app draws itself. No CSS is read |
| `prompt()` | `OptInPrompt::prompt`, `prompt_with` | yes | `prompt_with` takes options for one call |
| `UA`, the name of the global variable | | no | Browser only |

Version 2.0 of the Web SDK removed the hosted registration page and other parts of version 1. They have no counterpart here.
