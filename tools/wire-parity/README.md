# wire-parity

Checks that this SDK sends the same requests as the Web SDK for the same calls of an app.

```
node tools/wire-parity/wire-parity.mjs --out DIR [FLOW...]
```

Each flow runs twice, once with the hosted Web SDK in headless Edge (`tools/web-reference/drive.mjs`) and once with this SDK (`live_check`). Each client talks to an `airship-mock-server` of its own on a free port. `tools/web-reference/wirediff.mjs` then compares the two recordings. The tool prints one line per flow:

```
both clients speak en-US
first-visit              ok       0 open, 29 accepted
events                   differs  2 open, 33 accepted
```

The exit code is 0 when no difference is open, 1 when one is open, and 2 when the tool or a flow could not run. A flow also counts as not run when a request was refused or got no answer, when the mock server ended before the flow did, and when a client sent nothing. Its line then says so.

## What it needs

- Node 24 and Microsoft Edge. Set `WEB_REFERENCE_EDGE` when Edge is not in its usual place.
- A Rust toolchain. The tool builds `airship-mock-server` and `live_check` with cargo. `--mock-server FILE` and `--live-check FILE` name programs that are built already.
- The network, for the script of the Web SDK. Nothing else leaves the machine: the tool gives both clients the address of a mock server and an invented key and token, whatever the environment holds.

## Options

| Option | |
| --- | --- |
| `--out DIR` | where the outputs go. The directory must be new, empty, or an output of this tool |
| `--allow FILE` | another allow list than `allow.json` |
| `--live-check FILE`, `--mock-server FILE` | programs that are built already |
| `--list` | prints the flows, what each covers, and why one is left out |

Without a `FLOW` it runs every flow that is not left out, in about six minutes. A flow that is left out runs when it is named.

## The outputs

`DIR/<flow>/wirediff.txt` lists the differences of a flow, `wirediff.json` holds them as data. `DIR/<flow>/web` and `DIR/<flow>/ours` hold the recording and the result of each client, with one directory for each run of the flow. `DIR/wire-parity.json` sums the flows up and names the version of the Web SDK.

## The flows

`flows.json` lists them. An entry has these members:

| Member | |
| --- | --- |
| `name`, `covers` | how the flow is called and what it is about |
| `runs` | the flow files, in the format of [tools/web-reference](../web-reference/README.md). With more than one, each run starts with what the run before has stored, and only the last one is compared |
| `scene`, `scene_event` | a scene for the mock server, and the event that starts it |
| `pause_ms` | how long to wait between two runs |
| `may_fail` | ops that a client may refuse without spoiling the flow |
| `left_out` | why the flow does not run by default |

`live_check` waits after each step until its requests have ended. The Web SDK does not. So put a `wait` between two steps when their requests must not influence each other.

## The allow list

`allow.json` holds the differences that stay. `allow` counts in every flow, `flows.<name>` in one. An entry has the members that `wirediff` reads (`endpoint`, `part`, `kind`, `path`, with `*` for any text) and a `reason`, without which the tool refuses the list. The tool names every entry that accepted nothing, so that the list does not outlive its reasons.

## Notes

- Both clients must speak one language, because it is part of many requests. The tool asks this SDK first and starts the browser with the same.
- The comparison replaces ids and times. That an id is the right one, for example that an edit goes to the contact it was made for, has to be read in the recordings.
- When the tool ends, also by Ctrl+C, it has ended its browsers and servers. When the tool itself is killed, they stay. The profiles are then in `DIR/kept`. End the browser as [tools/web-reference](../web-reference/README.md#what-the-tool-does) describes, with the name of a folder in `kept`, and `airship-mock-server` by its process id, which `Get-Process airship-mock-server` lists.

## Tests

```
node --test "tools/wire-parity/test/*.test.mjs"
```

They run without a browser, without cargo and without a network.
