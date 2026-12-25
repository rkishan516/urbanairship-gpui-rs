# Subscription form and opt-in prompt

What the web SDK's two form plugins do, and which requests a registration makes. The crate is
`airship-forms`.

Sources: the public Airship docs for the web SDK, and the hosted scripts of the subscription form
and HTML prompt plugins, read for option names, defaults and timing. All examples are invented.
Items marked **unconfirmed** were not seen in any of these. Nothing here was tried against a live
project.

## Requests

The form registers an address, and then associates the new channel with the contact.
`airship_channel::Contact` sends both requests.

`POST /api/channels/restricted/email`

```json
{
  "channel": {
    "type": "email",
    "address": "ann@shop.example",
    "commercial_opted_in": "2026-01-01T00:00:00",
    "transactional_opted_in": "2026-01-01T00:00:00",
    "timezone": "Europe/Berlin",
    "locale_country": "DE",
    "locale_language": "de"
  },
  "operation_metadata": { "source": "SDK" }
}
```

`POST /api/channels/restricted/sms`

```json
{
  "msisdn": "15035550142",
  "sender": "15035550100",
  "timezone": "America/New_York",
  "locale_country": "US",
  "locale_language": "en"
}
```

Both answer `{ "ok": true, "channel_id": "2f6f4a52-0000-4000-8000-000000000001" }`.

| Consent | Body |
| --- | --- |
| single opt-in | `commercial_opted_in` and `transactional_opted_in` are both now |
| double opt-in | `opt_in_mode` is `double`, only `transactional_opted_in` is now, `properties` may be added |

- `properties` personalise the confirmation email. The web form asks for them only with double
  opt-in.
- Since version 2.25.0 the web SDK can also send consent to email tracking, as `optedIn` or
  `optedOut` with a date. The body then holds `open_tracking_opted_in` or `open_tracking_opted_out`,
  and the same for `click_tracking`. A flag that is left out sends neither.
- **unconfirmed**: the status and body the server answers for an address it does not like. This SDK
  takes 400 and 422 for a refused address, and every other failure for a problem that is not the
  user's.
- `POST /api/channels/sms/format` can validate a number. Neither form uses it.

## Subscription form options

| Web option | Here |
| --- | --- |
| `platform` | `FormChannels`, which also offers both in one form |
| `size`: `small` (default), `large` | `FormSize` |
| `doubleOptIn`, `getProperties` | `CommercialOptIn::Double { properties }` |
| none documented | `EmailChannel::{open_tracking, click_tracking}`, dated when the form is submitted |
| `senderId` | `SmsChannel::new` |
| `country`: `US`, `CA` | `SmsChannel::country`, any calling code. Several make a list to choose from |
| `defaultTranslation`, `i18n` | `Translations<FormText>` |
| `onRegister`, `registration` event of a form | `SubscriptionEvent::Registered` |
| `registration` event of the plugin | `airship_gpui::Options::on_registration`, for all forms at once, also after a form has left the screen |
| form stylesheet | `Theme`, with fixed colours if `Theme::scheme` is set. `Theme::style` changes one part, and a `CustomView` draws the whole form |

Texts: only `terms` is required. The web form puts every text into the page as HTML, except the
placeholders. This SDK draws links, paragraphs, headings, lists, quotations, code and inline styles.
Images and class names have no effect, a table becomes plain rows, and a tag that is not known leaves
its text. `Environment::open_url` opens the links. In `airship-gpui` that is the open URL action, so
`Options::on_open_url` hears of them first.

| Rule | Web | Here |
| --- | --- | --- |
| phone number, US and CA | spaces, brackets, hyphens, dots and plus signs dropped, `1` put in front unless the number starts with one, then 11 digits | same |
| phone number, no country | the same characters dropped, then 2 to 15 digits, no leading 0 | same |
| phone number, another country | not offered | 7 to 15 digits with the calling code, which goes in front of a national number |
| when mistakes are shown | after the first submit, then while typing | same |
| submit during a submit | ignored | same |
| failure | one general message, what was typed stays | same, with a message per kind of failure |

## Modal timing

| Web option | Unit | Default | Meaning |
| --- | --- | --- | --- |
| `appearDelay` | ms | required | from page load to opening |
| `disappearDelay` | ms | never | from opening to closing, unless the user touched the form |
| `askAgainDelay` | ms | 0 | from the last automatic opening to the next |
| `displayPredicate` | | yes | asked right before opening |
| `dismissAfterSubmitDelay` | ms | 5000 | from success to closing, 0 keeps it open |

- The documentation says that a user who touches the form stops `disappearDelay`. In the hosted plugin
  2.25.2 nothing stopped it. This SDK follows the documentation.
- It asks again only once more than the delay has passed.
- Only an automatic opening is remembered. A predicate that says no is not.
- Opening or closing by hand cancels the timers. Here an opening that is refused leaves them alone.
- Here a submit counts as touching the form, so the modal stays while mistakes are corrected.
- Here a form that is reset after a success stays open too, because the user is filling it in again.
- One modal is open at a time.
- The web SDK keeps the last opening under one browser storage key for all modals.

## Prompt timing

| Web option | Unit | Default | Meaning |
| --- | --- | --- | --- |
| `type` | | `alert` | `alert` is a box with two buttons. `bell` is a round button that accepts |
| `position` | | `top`, `bottom-left` | `top` or `bottom` for an alert, one of four corners for a bell |
| `appearDelay` | ms | 0 | from the call to the prompt |
| `disappearDelay` | ms | 0 | also from the call. 0 keeps it, and so does a time that is over before it appears |
| `askAgainDelay` | s | 1209600 | two weeks, counted per type |
| `auto` | | `false` | asks on page load |

| State of the user | Outcome |
| --- | --- |
| opted in | nothing |
| notifications denied or unsupported | nothing |
| permission granted, opted out since | nothing |
| permission granted, never opted in | nothing on the web. `airship-gpui` asks, because a desktop system often grants it unasked |
| undecided | asks, unless it asked too recently |

The user counts as asked from the call, not from the moment the prompt appears.
`OptInStatus::Permitted` makes a prompt opt in without asking. `airship-gpui` never reports it.

## Stored records

One JSON record per modal id, and per prompt type.

| Key | Used by |
| --- | --- |
| `forms.<id>` | a modal, `modal` by default |
| `forms.prompt.alert`, `forms.prompt.bell` | the prompts |

```json
{ "asked_at_ms": 1767225600000, "registered": true }
```

## Differences from the web SDK

- `Automatic::skip_registered` spares a user who registered through a modal. The web SDK asks such a
  user again, and so does this SDK by default.
- Escape closes a modal.
- Only the first answer to a prompt counts, also while it slides out. Then focus goes back to where it
  was, also when the prompt leaves by itself.
- What was submitted is registered even if the form, its modal or the window goes away, and the
  modal remembers it.
- A form for both kinds of address registers one after the other. If one fails, the next attempt
  sends only that one.
- `OptInPrompt::prompt_with` takes options for one call, as the guide describes. The hosted plugin
  2.25.2 ignores them.
- There are no HTML templates. `Theme::style` changes one part of a prompt, and a `CustomView` draws all
  of it. There is no "powered by" line.
- The opted-in event of a prompt carries no channel id. The app has it already.
