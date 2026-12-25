# Flows

A flow file lists calls into the SDK as JSON. [live_check](../../crates/airship/examples/live_check/README.md) runs a flow with this SDK and without a window, and its README describes the format.

| Flow | What it does |
| --- | --- |
| `desktop-flow.json` | The calls of a desktop app from its start to the end of a session. The flow sets the privacy features, creates the channel, resets and identifies the contact, and sets an attribute, the locale, and the device tags. It then turns on in-app automation and analytics, tracks a screen and an event, waits for an in-app message, and turns data collection off |
| `sign-out.json` | The calls of an app when the user signs out. The flow pauses in-app automation, turns data collection off, disables every feature, enables `contacts`, resets the contact, and disables every feature again |

Both flows take the app key, the app token, and the site from the environment variables `AIRSHIP_APP_KEY`, `AIRSHIP_TOKEN`, and `AIRSHIP_SITE`. `desktop-flow.json` also takes the id of the user from `TEST_USER`.

A run against an Airship project changes that project. `desktop-flow.json` registers a channel, identifies the user, sets the attribute `email` of that contact to `someone@example.com`, and sets the tags of the group `device`. Use a test user.

```sh
cargo run -p airship --example live_check -- --flow tools/flows/desktop-flow.json --out live-check-out
```

Steps 17 to 20 of `desktop-flow.json` need a window. `live_check` skips them.

A fresh install has no user to sign out. To run `sign-out.json` on the install of an earlier run, give both runs the same `--storage` directory.

`desktop-flow.json` ends with data collection off. To see what the next start of the same install sends, run `desktop-flow.json` twice with the same `--storage` directory.
