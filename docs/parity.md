# Parity with the Airship Web SDK

This page lists the public API of version 2.25.2 of the Airship Web SDK, and what stands for it here. The rows follow Airship's class reference and web guide.

| Status | Meaning |
| --- | --- |
| yes | Does the same |
| different | Works, and differs as the note says |
| no | Not there. "Browser only" in the note means that it has no meaning in a desktop app |

"yes" means that the code does what Airship documents. Nothing has been tested against the live service.

<!-- counts -->
| Status | Rows |
| --- | --- |
| yes | 120 |
| different | 38 |
| no | 9 |
| no, browser only | 9 |
| All | 176 |
<!-- /counts -->

`python docs/parity_counts.py` counts the rows of this page and writes this table. With `--check` it changes nothing, and fails if the table is out of date. A row can stand for several names.

Names without a path are in the crate `airship`, and `airship-gpui` re-exports them all. `forms`, `scene_view`, and `preference_view` are modules of `airship-gpui`. Message Center is not part of the Web SDK, so it is not here either.

Airship's class reference also lists names from the inside of its SDK. They are not for apps, and the rows below leave them out: `_emitEffectiveFeatureChange`, `_sameFeatures`, `_transformNestedForm`, `applyRemoteConfig`, `createCountingEvaluate`, `createMockFeatureDb`, `createNotificationPermissionDelegate`, `isCompoundTrigger`, `isInAppEventTrigger`, `isPayloadOutOfDate`, `normalizeCss`, `queryPermission`, `transformTrackingFlags`, `IaxInteractionSubject`, and `IaxReportingSubject`.

## Set-up

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| Snippet and script, `UA.then` | `airship_gpui::init`, or `Airship::builder` without GPUI | different | A Rust crate. No script is loaded |
| `appKey`, `token` | `Config::builder`, `Credential::Token` | yes | `Credential::Secret` as well |
| US or EU script | `ConfigBuilder::site` | yes | `Site::Custom` takes any address. The EU hosts are unconfirmed |
| Custom domain proxy | `ConfigBuilder::site` with `Site::Custom` | different | One address stands for all hosts of Airship. Nobody has tried it with a real proxy |
| `vapidPublicKey` | `ConfigBuilder::vapid_public_key` | yes | Push also needs a push server, see [Push](#push) |
| Default title, action URL, and icon for pushes | `ConfigBuilder::notification_defaults` | different | GPUI draws no icon in a system notification |
| `appVersion` | `ConfigBuilder::app_version` | yes | |
| `dataCollectionOptInEnabled` | `ConfigBuilder::data_collection_opt_in` | yes | |
| `enabledFeatures` | `ConfigBuilder::enabled_features` | different | The Web SDK refuses to start when this is set together with `dataCollectionOptInEnabled`. This SDK accepts both |
| `disableAnalytics` | `ConfigBuilder::disable_analytics` | yes | Nothing can turn analytics on at runtime |
| `workerUrl`, push worker | | no | Browser only |
| Secure bridge, AMP, tag manager | | no | Browser only |
| `components.inAppAutomation.enabled` | `ConfigBuilder::in_app_automation_enabled` | yes | |
| `components.inAppAutomation.startInPausedState` | `ConfigBuilder::start_in_paused_state` | yes | |
| `components.inAppAutomation.displayIntervalMs` | `ConfigBuilder::display_interval` | yes | A `Duration` |
| `components.inAppAutomation.displayBreakpoints` | `Options::display_breakpoints` | yes | The defaults are the Web SDK's, 1024 and 1920 |
| `components.inAppAutomation.matchBrowserDarkMode` | `Options::scheme` | different | Scenes follow the light or dark appearance of the window. `Scheme::Light` turns that off, and `Scheme::Dark` makes them dark everywhere |
| `components.inAppAutomation.openUrlsInSameContext` | | no | Browser only. `Options::on_open_url` decides where a URL opens |
| `components.inAppAutomation.embeddedViews.selectors` | | no | Browser only |

## `UaSDK`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `isSupported` | | no | Browser only |
| `isAllowedPushRegistrationContext` | | no | Browser only |
| `isWebPushSupported` | `Push::is_supported` | different | True when the SDK has a push server and a VAPID key |
| `canRegister()` | `Airship::can_register` | yes | |
| `create()` | `Airship::create` | yes | |
| `register()` | `Airship::register` | yes | See [Push](#push) |
| `ChannelRegistrationResult` | `ChannelId` | yes | |
| `getNotificationPermission()` | `Push::permission` | different | `NotSupported` instead of `undefined` |
| `isDataCollectionEnabled()` | `Airship::is_data_collection_enabled` | yes | |
| `setDataCollectionEnabled()` | `Airship::set_data_collection_enabled` | yes | |
| Event `channel` | `Channel::created`, `Channel::id`, `Channel::wait_for_id` | different | The web event fires when a channel is registered, loaded, or changed. `created` emits only the id of a new channel. Read `id` when your app starts, or await `wait_for_id`, and follow `created` after that |
| Event `push` | `Push::messages` | yes | `Push::events` also says when to show and close a notification |
| `channel`, `contact`, `analytics`, `locale`, `permissions`, `components` | Methods of the same names on `Airship` | yes | |
| `privacyManager` | `Airship::privacy` | yes | |
| `handlers` | `Airship::set_navigation_handler` | yes | There is no object in between |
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
| `optOut()` | `Push::opt_out` | different | Returns an error where the web returns false. It also drops the push subscription |
| `editTags()` | `Channel::edit_tags` | yes | |
| `editAttributes()` | `Channel::edit_attributes` | yes | |
| `subscriptions.list()`, `subscriptions.edit()` | `Channel::subscriptions` with `list` and `edit` | yes | |

## `UaSDK.Contact`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `identify()`, `reset()` | `Contact::identify`, `Contact::reset` | yes | |
| `editTags()`, `editAttributes()` | `Contact::edit_tags`, `Contact::edit_attributes` | yes | |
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

In all of them, `apply` stores the change and returns. Delivery happens in the background. The Web SDK's `apply()` returns a promise.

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
| Features disabled for the whole project | Applied from remote data | yes | |

## `AnalyticsManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `isEnabled()`, `setEnabled()` | `Analytics::is_enabled`, `Analytics::set_enabled` | yes | Deprecated on the web in favour of the privacy manager |
| `trackScreen()` | `Analytics::track_screen`, `Airship::track_screen` | yes | `clear_screen` ends a screen without a new one |
| `associatedIdentifiers` | `Analytics::associated_identifiers` | yes | |

## `CustomEvent`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `new CustomEvent(name, value, properties, transactionId)` | `CustomEvent::new` with `value`, `property`, `properties`, `transaction_id` | yes | |
| `interactionId`, `interactionType` | `CustomEvent::interaction` | different | The Web SDK fills in the page URL when they are absent. This SDK leaves them out |
| `track()` | `Analytics::track` | different | On the web it rejects while there is no channel. Here the event waits in the queue, and the SDK sends it once there is one. It returns the operation id. With analytics or data collection off, both refuse the event |
| `templates.account.RegisterEvent` | `templates::account::registered` | yes | |
| `templates.media` `BrowsedContentEvent`, `ConsumedContentEvent`, `StarredContentEvent`, `SharedContentEvent`, `MediaEvent` | `templates::media` `browsed`, `consumed`, `starred`, `shared`, `Content` | yes | |
| `templates.retail` `BrowsedEvent`, `AddedToCartEvent`, `PurchasedEvent`, `StarredProductEvent`, `SharedProductEvent`, `RetailEvent` | `templates::retail` `browsed`, `added_to_cart`, `purchased`, `starred`, `shared`, `Product` | yes | |

The name, the interaction type, the transaction id, and each text property can have 255 characters. `track` returns `Error::Validation` for a longer one. An interaction id that is too long is cut and gets a hash at its end, as on the web. All properties of an event together can have 32,768 characters as JSON.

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

Create the channel before you ask for a flag. The Web SDK has no flags without one. In this SDK, `get` waits for the channel and the contact first. After 15 seconds or more it answers for a flag that depends on neither, and fails with `Error::Timeout` for one that does.

## In-app automation

The Web SDK calls this part `InAppAutomationManager`.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `isPaused()`, `setPaused()` | `InAppAutomation::is_paused`, `pause`, `resume` | yes | |
| `getDisplayInterval()`, `setDisplayInterval()` | `InAppAutomation::display_interval`, `set_display_interval` | yes | A `Duration` |
| `setDisplayDelegate()` | `InAppAutomation::set_display_delegate` | yes | |
| `InAppDisplayDelegate` `isMessageReadyToDisplay`, `messageWillDisplay`, `messageFinishedDisplaying` | `DisplayDelegate` `is_ready_to_display`, `will_display`, `finished_display` | yes | |
| `InAppAutomationDetails`, `InAppCampaigns` | `MessageDetails` | yes | |
| `setCustomViewDelegate()`, `InAppCustomViewDelegate.onCustomViewShown()` | `Options::scene_extensions`, `SceneExtensions::view` with `HostView::Custom` | different | Set once at the start. The app returns a GPUI view. A message with a custom view that the app does not provide is not shown |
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
| Scenes and their forms, `EmailRegistrationReport`, `SmsRegistrationReport` | Drawn by `AirshipLayer` | different | Rounded corners do not clip what scrolls through them. There are no blend modes and no parallax |
| Banners, modals and full-screen messages | Drawn by `AirshipLayer` | yes | |
| HTML messages | `SceneExtensions` with `HostView::Web` | different | Shown only if the app supplies a web view |
| Web views in scenes | `SceneExtensions` with `HostView::Web` | different | Without one, a button opens the page in the browser |
| Videos in scenes | `SceneExtensions` with `HostView::Video` | different | Without a player, a button opens the video in the browser. A video in the background is left out |
| Multi-select dropdowns | | no | The web guide does not mention them |
| AI inference | | no | Such settings are ignored. The web guide does not mention it |
| Region triggers | | no | They never fire, on the web either |
| URL triggers | `Airship::set_url` | different | An app has no page URL, so it has to report where the user is. It can do so at any time. The Web SDK looks at the URL when the page loads |
| Scene chaining, frequency limits, display windows | Evaluated inside the SDK | yes | |
| Actions in scenes | `Actions` | yes | Whatever the user does in a scene counts as an interaction, be it a click, a key, a gesture, or an answer. Only actions that run by themselves are passive. The SDK refuses to share or copy for those |
| Copy to clipboard | Action `clipboard_action` | yes | |
| Permission requests from scenes | Action `prompt_permission_action` | yes | Needs a delegate for each permission except notifications |
| Email tracking consent in scenes | Sent with the registration | yes | |
| Text input redaction | Applied to reports | yes | |
| Live announcements for screen readers | | no | GPUI has no live regions |

## Embedded views

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `EmbeddedViewManager.create()` | `airship_gpui::EmbeddedView::new` | different | A GPUI view, which the app renders where it wants |
| `View.render()` | | no | The view draws itself again when its content changes |
| `View.destroy()` | Dropping the view | yes | |
| `EmbeddedSelectorManager` `set`, `setAll`, `remove`, `removeAll` | | no | Browser only |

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
| Preference center page | `airship_gpui::preference_center`, `open_preference_center` | different | Drawn in the app. The Web SDK leaves this to a hosted page or to your site |

On the web, a preference center needs a channel. Here `list` and `get` work without one, but the first call can wait 15 seconds for the contact if the project has data of its own for each contact. Saved choices are sent once there is a channel.

## Navigation

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `HandlersManager.setNavigationHandler()` | `Options::on_open_url`, `Airship::set_navigation_handler` | yes | |
| `HandlersManager.createRouterNavigationHandler()`, `RouterNavigationHandlerOptions` | `RouterNavigation::new` | different | One base URL stands for the origin and `basePath`. The Web SDK waits for `navigate`, and opens the URL itself if that fails. Here `navigate` returns nothing, so implement `NavigationHandler` if your router can refuse a path |
| `NavigationHandler.openUrl()` | `NavigationHandler::open_url` | different | Also gets the URL of a clicked push, which the Web SDK does not pass on. Neither passes links in the text of a scene |

A URL that no handler takes opens in the system's browser, if its scheme is `http`, `https`, `mailto`, `tel` or `sms`. The SDK refuses other schemes.

There is one handler at a time. `Options::on_open_url` sets it, and `Airship::set_navigation_handler` replaces it.

## `LocaleManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `get()`, `ResolvedLocale` | `LocaleManager::get`, `Locale` | yes | `changes` reports a new locale |
| `set()`, `Locale` | `LocaleManager::set`, `set_language`, `set_country` | yes | |
| `clear()` | `LocaleManager::clear` | yes | |

## `PermissionsManager`

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `checkPermissionStatus()` | `PermissionsManager::check` | yes | `NotSupported` without a delegate. `check_all` as well |
| `requestPermission(permission, isUserInteraction, enableAirshipUsageOnGrant)` | `PermissionsManager::request` | different | There is no `isUserInteraction`. Browsers block prompts without a click, desktop systems do not |
| `setDelegate()` | `PermissionsManager::set_delegate`, `remove_delegate` | yes | |
| `PermissionDelegate` | `PermissionDelegate` | different | `request` does not learn whether the user interacted, for the same reason |
| Built-in delegate for `display_notifications` | Set by `airship-gpui` | different | It remembers that the user agreed. GPUI cannot open a system dialog |
| Built-in delegate for `location` | | no | The app supplies one |

## Errors

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `AnalyticsDisabledError`, `DataCollectionDisabledError`, `FeatureCannotEnableError`, `FeatureDisabledError`, `InvalidConfigurationError`, `InvalidValueError`, `UnsupportedContextError`, `UserDeniedPermissionError`, `ValidationError` | The variants of `Error` with the same names, without the ending | yes | |
| `ReportingDisabledError` | `Error::AnalyticsDisabled`, `Error::DataCollectionDisabled` | different | The web SDK uses it as the parent class of these two. Match both |

`Error` has more variants, for network, storage and server failures.

## Push

The Web SDK documents these as features of the browser and its service worker.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| The browser's push service | `Options::push_server`, `Options::push_transport` | different | The app chooses an autopush server. Delivery from Airship to it is unconfirmed |
| Push while no page is open | | no | Pushes arrive only while the app runs |
| The browser asks for permission | `airship_gpui::opt_in_prompt` | different | The question is drawn by the SDK. `register` opts in without asking |
| The browser shows the notification | `Options::notifications` | different | Cards in the window by default, or system notifications |
| A click opens the site if no tab is open | `Options::on_open_window` | different | The app opens its own window. Without the hook, only a URL opens |
| Title, text and buttons | Shown | yes | |
| Icon and image | Shown in the cards | different | GPUI draws neither in a system notification |
| Sound and badge | | no | GPUI has none for notifications |
| Report of a dismissed notification | `Push::notification_dismissed` | different | Windows does not tell the app about it |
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
| Event `registration` of the factory | `SubscriptionEvent::Registered` | different | On the web, one event covers all forms. Here each form and each modal emits its own, so subscribe to each |
| `platform` | `FormChannels` | yes | Email, SMS or both |
| `size` | `FormSize` | yes | |
| `i18n`, `defaultTranslation`, `Translation`, `Translations` | `Translations`, `FormText`, `FormString` | different | The terms and the footer may contain links, bold, italic and underlined text and line breaks. Other HTML is not drawn |
| `dismissAfterSubmitDelay` | `ModalOptions::dismiss_after_success` | yes | |
| `automatic`, `SubscriptionPluginModalTiming` `appearDelay`, `disappearDelay`, `askAgainDelay`, `displayPredicate` | `ModalOptions::automatic`, `Automatic`, `Timing` | different | The SDK never opens a modal for a user who registered through it. Each modal id has its own memory, and on the web all modals share one |
| Email `doubleOptIn` | `EmailChannel::commercial`, `CommercialOptIn::Double` | yes | |
| Email `getProperties` | `CommercialOptIn::Double` with `properties` | yes | The SDK asks for them right before it registers the address |
| `senderId` | `SmsChannel::new` | yes | |
| `country` | `SmsChannel::country` | different | Any calling code, and several countries to choose from. The Web SDK knows two countries |
| HTML templates and CSS | | no | `Theme` sets colours, the font and the corner radius |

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

Texts that you leave out are in English or French. The Web SDK shows no success message when `successMessage` is missing. This SDK shows its own.

## HTML prompt plugin

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `type`, alert or bell | `PromptOptions::alert`, `PromptOptions::bell` | yes | |
| `appearDelay`, `disappearDelay`, `askAgainDelay` | `PromptOptions::timing` | different | The prompt counts as asked when it appears |
| `auto` | `PromptOptions::automatic` | yes | |
| `position` | `PromptOptions::edge`, `PromptOptions::align` | yes | |
| `i18n` | `PromptOptions::text` | yes | |
| `logo` | `PromptOptions::logo` | yes | |
| `stylesheet` | `PromptOptions::theme` | different | Colours, no CSS |
| `prompt()` | `OptInPrompt::prompt` | different | Takes no options for one call |
| `UA`, the name of the global variable | | no | Browser only |

Version 2.0 of the Web SDK removed the hosted registration page and other parts of version 1. They have no counterpart here.
