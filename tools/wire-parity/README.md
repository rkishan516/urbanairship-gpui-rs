# wire-parity

Checks that this SDK sends the same requests as the Web SDK for the same calls of an app.

```
node tools/wire-parity/wire-parity.mjs --out DIR [FLOW...]
```

Each flow runs twice, once with the hosted Web SDK in headless Edge (`tools/web-reference/drive.mjs`) and once with this SDK. That is `live_check`, which has no window, or `scene_shot` for a flow that shows a scene and clicks in it. Each client talks to an `airship-mock-server` of its own on a free port. `tools/web-reference/wirediff.mjs` then compares the two recordings. The tool prints one line per flow:

```
both clients speak en-US
first-visit              ok       0 open, 12 accepted
events                   ok       0 open, 20 accepted
```

The exit code is 0 when no difference is open, 1 when one is open, and 2 when the tool or a flow could not run. A flow also counts as not run when a request of this SDK was refused or got no answer, when the mock server ended before the flow did, and when a client sent nothing in any run. Its line then says so. A request of the Web SDK that was refused or got no answer does not stop the comparison, because the Web SDK also sends requests that Airship refuses. It is an open difference in the `status` of the request. A client that sent something in an earlier run may be silent in the last one. When both are, they do the same. When only one is, what the other client sends is open, and the flow has no result when nothing is open.

## What it needs

- Node 24 and Microsoft Edge. Set `WEB_REFERENCE_EDGE` when Edge is not in its usual place.
- A Rust toolchain. The tool builds `airship-mock-server` and `live_check` with cargo, and `scene_shot` when one of the flows shows a scene. `--mock-server FILE`, `--live-check FILE` and `--scene-shot FILE` name programs that are built already, and the tool builds only what is not named. The build goes to `target` in the repository, or to the directory that `CARGO_TARGET_DIR` names. With `scene_shot` it takes about 6 GB there.
- The network, for the script of the Web SDK. Nothing else leaves the machine: the tool gives both clients the address of a mock server and an invented key and token, whatever the environment holds.

## Options

| Option | |
| --- | --- |
| `--out DIR` | where the outputs go. The directory must be new, empty, or an output of this tool |
| `--allow FILE` | another allow list than `allow.json` |
| `--live-check FILE`, `--scene-shot FILE`, `--mock-server FILE` | programs that are built already |
| `--list` | prints the flows, what each covers, and why one is left out |

Without a `FLOW` it runs every flow that is not left out, in about eight minutes. A flow that is left out runs when it is named.

## The outputs

`DIR/<flow>/wirediff.txt` lists the differences of a flow, `wirediff.json` holds them as data. `DIR/<flow>/web` and `DIR/<flow>/ours` hold the recording and the result of each client, with one directory for each run of the flow. `DIR/wire-parity.json` sums the flows up and names the version of the Web SDK. A run with the `--out` of an earlier one replaces only the flows that it runs. It names the others at the end and in `earlier` of `wire-parity.json`, because their reports are old.

## The flows

`flows.json` lists them. An entry has these members:

| Member | |
| --- | --- |
| `name`, `covers` | how the flow is called and what it is about |
| `runs` | the flow files, in the format of [tools/web-reference](../web-reference/README.md). With more than one, each run starts with what the run before has stored, and only the last one is compared |
| `scene`, `scene_event` | a scene for the mock server, and the event that starts it |
| `window` | `true` when `scene_shot` runs the flow for this SDK, which draws the scene in a window without focus. It needs a `scene` and has one run. The mock server records its requests |
| `pause_ms` | how long to wait between two runs |
| `may_fail` | ops that a client may refuse without spoiling the flow |
| `left_out` | why the flow does not run by default |

`live_check` waits after each step until no request was sent for 150 ms. `drive.mjs` goes straight on. So put a `wait` between two steps when their requests must not influence each other.

This SDK checks an email address 1.5 seconds after the last key, and a button that needs a valid form is disabled until then. The Web SDK lets the button be clicked sooner. So put a longer `wait` between a `type` and the click that sends the form.

## The allow list

`allow.json` holds the differences that stay. `allow` counts in every flow, `without_window` in the flows that `live_check` runs, `flows.<name>` in one. An entry of `allow` does not count in the flows that its member `except` lists. The page address that the Web SDK sends with an event is accepted this way, except in `event-fields`, where the app sets the interaction itself. An entry has the members that `wirediff` reads (`endpoint`, `part`, `kind`, `path`, with `*` for any text, and `left`, `right`, `body`, `about`, `times` for the one case it is for) and a `reason`, without which the tool refuses the list. The tool names every entry that accepted nothing, so that the list does not outlive its reasons. An entry about the order of two requests can accept nothing in a single run, because their order depends on the pace.

## Notes

- Both clients must speak one language, because it is part of many requests. The tool asks this SDK first and starts the browser with the same.
- The comparison numbers the ids of each side. It reports an edit or an event that goes to another contact than on the web, but not whether the web chose the right one.
- When the tool ends, also by Ctrl+C, it has ended its browsers and servers. When the tool itself is killed, they stay. The profiles are then in `DIR/kept`. End the browser as [tools/web-reference](../web-reference/README.md#what-the-tool-does) describes, with the name of a folder in `kept`, and `airship-mock-server` by its process id, which `Get-Process airship-mock-server` lists.

## Tests

```
node --test "tools/wire-parity/test/*.test.mjs"
```

They run without a browser, without cargo and without a network.
