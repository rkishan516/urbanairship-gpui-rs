# Parity with the Airship Web SDK

This page lists the public API of version 2.25.2 of the Airship Web SDK, and what stands for it here. The rows follow Airship's class reference and web guide.

| Status | Meaning |
| --- | --- |
| yes | Does the same |
| different | Works, and differs as the note says |
| no | Not there. "Browser only" in the note means that it has no meaning in a desktop app |

"yes" means that the code does what Airship documents. Nothing has been tested against the live service.

Names without a path are in the crate `airship`, and `airship-gpui` re-exports them all. `forms`, `scene_view` and `preference_view` are modules of `airship-gpui`. Message Center is not part of the Web SDK, so it is not here either.

## Set-up

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| Snippet and script, `UA.then` | `airship_gpui::init`, or `Airship::builder` without GPUI | different | A Rust crate. No script is loaded |
| `appKey`, `token` | `Config::builder`, `Credential::Token` | yes | `Credential::Secret` as well |
| US or EU script | `ConfigBuilder::site` | yes | `Site::Custom` takes any address. The EU hosts are unconfirmed |
| `vapidPublicKey` | `ConfigBuilder::vapid_public_key` | yes | Push also needs a push server, see [Push](#push) |
| `appVersion` | `ConfigBuilder::app_version` | yes | |
| `dataCollectionOptInEnabled` | `ConfigBuilder::data_collection_opt_in` | yes | |
| `enabledFeatures` | `ConfigBuilder::enabled_features` | different | The Web SDK refuses to start when this is set together with `dataCollectionOptInEnabled`. This SDK accepts both |
| `disableAnalytics` | `enabled_features` without `Feature::Analytics` | different | Only a default, which `PrivacyManager::enable` can undo. There is no permanent switch |
| `workerUrl`, push worker | | no | Browser only |
| Secure bridge, AMP | | no | Browser only |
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
| `getNotificationPermission()` | `Push::permission` | different | `NotSupported` instead of `undefined` |
| `isDataCollectionEnabled()` | `Airship::is_data_collection_enabled` | yes | |
| `setDataCollectionEnabled()` | `Airship::set_data_collection_enabled` | yes | |
| Event `channel` | `Channel::created` | yes | A stream of channel ids |
| Event `push` | `Push::messages` | yes | `Push::events` also says when to show and close a notification |
| `channel`, `contact`, `analytics`, `locale`, `permissions`, `components` | Methods of the same names on `Airship` | yes | |
| `privacyManager` | `Airship::privacy` | yes | |
| `handlers` | `Airship::set_navigation_handler` | yes | There is no object in between |
| `CustomEvent`, `errors` | `CustomEvent`, `Error` | yes | |
| `plugins.get()`, `plugins.load()` | | no | Browser only. The two plugins are part of `airship-gpui` |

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
| `registerEmail()` | `Contact::register_email`, `EmailOptions` | yes | Opt-in dates, double opt-in, properties, and consent to open and click tracking. Returns the channel id |
| `registerSms()` | `Contact::register_sms` | yes | Returns the channel id |
| `registerOpen()` | `Contact::register_open` | yes | Takes identifiers as well |
| Event `conflict`, `ConflictEvent` | `Contact::conflicts`, `ContactConflict` | different | The data is the same. `airship` does not export the type of the field `edits`, so an app can read the field and cannot name its type |
| `AssociatedChannel` | `AssociatedChannel` | yes | |

`Contact` also has `named_user_id`, `changes` and `validate_sms`, which the Web SDK does not document. `channels`, `resend_opt_in` and `disassociate_channel` manage the email addresses and phone numbers of the contact, as in the mobile SDKs.

## Editors

In all of them, `apply` stores the change and returns. Delivery happens in the background. The Web SDK's `apply()` returns a promise.

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `TagEditor` `add`, `remove`, `set`, `apply` | `TagEditor`, same names | yes | |
| `TagList`, `TagMutationsPayload` | `TagMutations` in `airship-channel` | different | Not exported by `airship` |
| `AttributeEditor.set()` with a string, number or date | `AttributeEditor::set`, `AttributeValue` | yes | |
| `AttributeEditor.set()` with an object | `AttributeEditor::set_json` | yes | The instance and the expiry are arguments, not part of the name and value |
| `AttributeEditor.remove()`, `apply()` | `remove`, `remove_json`, `apply` | yes | |
| `SubscriptionListManager`, `SubscriptionListEditor` | `ChannelSubscriptions`, `SubscriptionListEditor` | yes | |
| `ScopedSubscriptionListManager`, `ScopedSubscriptionListEditor` | `ContactSubscriptions`, `ScopedSubscriptionListEditor`, `Scope` | yes | |
| `AssociatedIdentifiersManager` `list`, `edit` | `Analytics::associated_identifiers` with `list` and `edit` | yes | |
| `AssociatedIdentifiersEditor` `add`, `remove`, `set`, `clear`, `apply` | `AssociatedIdentifiersEditor`, same names | yes | |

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
| `track()` | `Analytics::track` | yes | Returns the operation id |
| `templates.account.RegisterEvent` | `templates::account::registered` | yes | |
| `templates.media` `BrowsedContentEvent`, `ConsumedContentEvent`, `StarredContentEvent`, `SharedContentEvent`, `MediaEvent` | `templates::media` `browsed`, `consumed`, `starred`, `shared`, `Content` | yes | |
| `templates.retail` `BrowsedEvent`, `AddedToCartEvent`, `PurchasedEvent`, `StarredProductEvent`, `SharedProductEvent`, `RetailEvent` | `templates::retail` `browsed`, `added_to_cart`, `purchased`, `starred`, `shared`, `Product` | yes | |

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

## In-app automation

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
| `ExclusionRule`, `ExclusionSet`, `SelfExclusionRule`, `SelfExclusionSet` | Evaluated inside the SDK | yes | The limits follow the mobile SDKs |
| `AnySource`, `OwnScheduleSource`, `OtherSchedulesSource`, `ScheduleSource` | Evaluated inside the SDK | yes | |
| `BaseEventMatch`, `ExecutionEventMatch`, `TriggeredEventMatch` | Evaluated inside the SDK | yes | |
| `CurrentSharedGroup`, `NotCurrentSharedGroup`, `SharedGroupId` | Evaluated inside the SDK | yes | |
| `CurrentVariantAudience`, `NotCurrentVariantAudience`, `VariantAudienceId`, `VariantAudience` | Evaluated inside the SDK | yes | |

What messages can contain, from the web guide and the mobile SDKs:

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| Scenes and their forms | Drawn by `AirshipLayer` | different | Rounded corners do not clip what scrolls through them. There are no blend modes and no parallax |
| Banners, modals and full-screen messages | Drawn by `AirshipLayer` | yes | |
| HTML messages | `SceneExtensions` with `HostView::Web` | different | Shown only if the app supplies a web view |
| Web views in scenes | `SceneExtensions` with `HostView::Web` | different | Without one, a button opens the page in the browser |
| Videos in scenes | `SceneExtensions` with `HostView::Video` | different | Without a player, a button opens the video in the browser. A video in the background is left out |
| Multi-select dropdowns | | no | The web guide does not mention them |
| AI inference | | no | Such settings are ignored. The web guide does not mention it |
| Region triggers | | no | They never fire, on the web either |
| URL triggers | `Airship::set_url` | different | An app has no page URL, so it has to report where the user is |
| Scene chaining | Evaluated inside the SDK | yes | |
| Actions in scenes | `Actions` | different | An action from a tap on anything but a button counts as passive, so sharing and copying do not run there |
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
| `PreferenceCenterManager` `list`, `get` | `PreferenceCenters::list`, `PreferenceCenters::get` | yes | `open` and `save` help an app that draws its own |
| `PreferenceCenter`, `Options`, `CommonDisplay` | `PreferenceCenter`, `preference_center::Options`, `preference_center::Display` | yes | The model follows the mobile SDKs |
| `CommonSection`, `LabeledSectionBreak` | `preference_center::Section` | yes | |
| `ChannelSubscriptionItem`, `ContactSubscriptionItem` | `preference_center::Item` | yes | |
| `ContactSubscriptionGroupItem`, `ContactSubscriptionGroupItemComponent` | `preference_center::Item`, `GroupComponent` | yes | |
| `AlertItem`, `Button`, `IconDisplay` | `preference_center::Item`, `AlertButton`, `AlertDisplay` | yes | |
| `NotificationOptInCondition` | `preference_center::Condition` | yes | |
| `Actions.enable_feature` | Action `enable_feature` | yes | |
| Preference center page | `airship_gpui::preference_center`, `open_preference_center` | different | Drawn in the app. The Web SDK leaves this to a hosted page or to your site |

## Navigation

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `HandlersManager.setNavigationHandler()` | `Options::on_open_url`, `Airship::set_navigation_handler` | yes | |
| `HandlersManager.createRouterNavigationHandler()` | `RouterNavigation::new` | yes | One base URL instead of `basePath` |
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
| Image, sound and badge | | no | GPUI has none for notifications |
| Report of a dismissed notification | `Push::notification_dismissed` | different | Windows does not tell the app about it |
| Actions on click, for URLs, tags, subscription lists, scenes and custom events | Run by the SDK | yes | |

## Forms plugin

| Web | Here | Status | Note |
| --- | --- | --- | --- |
| `embedForm()` | `airship_gpui::subscription_form` | yes | |
| `setupModalForm()` | `airship_gpui::subscription_modal` | yes | |
| `SubscriptionPluginForm.destroy()` | Dropping the entity | yes | |
| `SubscriptionPluginModalForm` `open`, `close`, `destroy` | `SubscriptionModal::open`, `close`, dropping it | yes | Escape closes it as well |
| Events `open`, `close` | `ModalEvent` | yes | |
| `onRegister`, event `registration`, `EmailRegistrationEvent`, `SmsRegistrationEvent` | `SubscriptionEvent::Registered`, `Registration` | yes | Carries the channel id as well |
| `platform` | `FormChannels` | yes | Email, SMS or both |
| `size` | `FormSize` | yes | |
| `i18n`, `defaultTranslation`, `Translation`, `Translations` | `Translations`, `FormText`, `FormString` | different | The terms and the footer may contain links, bold, italic and underlined text and line breaks. Other HTML is not drawn |
| `dismissAfterSubmitDelay` | `ModalOptions::dismiss_after_success` | yes | |
| `automatic` `appearDelay`, `disappearDelay`, `askAgainDelay`, `displayPredicate` | `Automatic`, `Timing` | different | The SDK never opens a modal for a user who registered through it. Each modal id has its own memory, and on the web all modals share one |
| Email `doubleOptIn`, `getProperties` | `CommercialOptIn::Double` | yes | |
| `senderId` | `SmsChannel::new` | yes | |
| `country` | `SmsChannel::country` | different | Any calling code, and several countries to choose from. The Web SDK knows two countries |
| HTML templates and CSS | | no | `Theme` sets colours, the font and the corner radius |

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

Version 2.0 of the Web SDK removed the hosted registration page, so it has no counterpart here.
