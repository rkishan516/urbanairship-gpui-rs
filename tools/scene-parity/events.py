"""Compares what a scene reports in the Web SDK with what it reports here.

    python -I tools/scene-parity/events.py --out DIR [CASE...]

CASE is a file as in tools/scene-parity/events/, which are all run when none is given:

    {"scene": {...} or the path of a scene file, beside which it lies,
     "runs": {"<name>": [steps of a flow once the scene is on screen]}}

Every run is done twice, by drive.mjs in the browser and by scene_shot in a window, each against a
mock server of its own. The in-app events that reached the two servers are compared: how many there
are, their order, all their fields with their types, and when they came. Two events that one side
has in the same millisecond have no order. Ids that are new in every run count as equal when both
sides have one and repeat it in the same places. What comes after the last step on both sides, or
there on one side and never on the other, is left out, because the window closes then and the page
does not. A run without any event on both sides compares nothing and did not work. DIR/events.json
holds the events and what differs.

A time counts from the step of the flow that came before, because the two runners need different
times to find a button. The events at the opening count from the first of them. An event within the
tolerance of an input may be older or younger than it, so both steps are tried. A time that an event
names in its body is held against the events of its own side: the time of a display against the first
event, the time of a page against the views of the pages. How far it is off there may differ by the
tolerance between the sides. A time to which no event belongs is compared as it is.
A case waits for more than a second between typing and a button of the form, because the Web SDK
counts that second from the last key, and the runners need different times to get to the button.

A run in which only times differ, or the known order of two displays, is tried again, up to three
times. What the earlier attempts differed in is printed and in DIR/events.json as `earlier`. Any
other difference counts, and ends the attempts.

The exit code is 0 when nothing differs, 1 when something does, and 2 when a run did not work.
"""

import argparse
import itertools
import json
import math
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

# With -I the folder of the script is not searched.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from run_all import HERE, REPO, Mock, Refusal, Running, built

CASES = HERE / "events"
WEB_REFERENCE = REPO / "tools" / "web-reference" / "drive.mjs"
TOLERANCE_MS = 100
ATTEMPTS = 3
TRIGGER = "show_scene"
OPENING = [
    {"op": "create"},
    {"op": "wait_for", "what": "idle", "timeout_ms": 15000, "required": True},
    {"op": "event", "name": TRIGGER},
    {"op": "wait_for", "what": "scene", "timeout_ms": 10000, "required": True},
]
# The user does something in these, and the events that follow are the answer.
INPUTS = {"click", "drag", "wheel", "type", "key"}
# Stands for any index of a list in the places below. An author may use the same names in the
# reporting context and metadata, so a name alone says nothing.
EACH = object()
# Members that are new in every run.
RUN_IDS = {("session_id",), ("device", "channel_id"), ("device", "contact_id"),
           ("id", "message_id"), ("context", "display", "trigger_session_id")}
# Members that name the machine. Only that they say something is compared.
MACHINE = {("locale", "language"), ("locale", "country")}
TIMES = {("resolution", "display_time"), ("page_history", EACH, "display_time"),
         ("viewed_pages", EACH, "display_time"),
         ("context", "pager", "page_history", EACH, "display_time")}
# The Web SDK writes every time with three decimals, and Airship is not known to take another form.
SECONDS = re.compile(r"\d+\.\d{3}")


def milliseconds(text):
    """The seconds that `text` names, or None when it is no such number."""
    if not isinstance(text, str) or not SECONDS.fullmatch(text):
        return None
    time_ms = float(text) * 1000
    return time_ms if math.isfinite(time_ms) else None


def recorded(path):
    """The in-app events that a mock server accepted, in the order of their times."""
    events, trigger = [], None
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        request = json.loads(line)
        if request["method"] != "POST" or "/warp9" not in request["path"]:
            continue
        # A refused batch is sent again in parts.
        if request["status"] != 200:
            continue
        for event in request["body"]:
            time_ms = milliseconds(event["time"])
            if time_ms is None:
                raise Refusal(f"{path} has an event with the time {event['time']!r}")
            if event["type"].startswith("in_app_"):
                events.append({"type": event["type"], "ms": time_ms, "data": event["data"]})
            elif event["data"].get("event_name") == TRIGGER:
                trigger = time_ms
    if trigger is None:
        raise Refusal(f"{path} has no {TRIGGER} event")
    return sorted(events, key=lambda event: event["ms"]), trigger


def timed(events, trigger, steps):
    """The events, each with the number of the input before it and the time since. `also` has the
    other steps to which an event near an input may belong, and `late` marks what came after the last
    step."""
    inputs, now = [], None
    for step in steps:
        if step["op"] == "event":
            now = trigger + step["ms"]
        elif now is not None:
            now += step["ms"]
            if step["op"] in INPUTS:
                inputs.append(now)
    opened = events[0]["ms"] if events else 0
    for event in events:
        at = event["ms"]
        # A step ends a moment after its last input, and the event may be older than that.
        *also, (event["step"], event["after_ms"]) = [
            (step, round(at - since)) for step, since in enumerate([opened, *inputs])
            if (step == 0 or since <= at + TOLERANCE_MS)
            and (step == len(inputs) or at <= inputs[step] + TOLERANCE_MS)]
        if also:
            event["also"] = also
        if at > now:
            event["late"] = True
        event["ms"] = round(at - opened)
    return events


class Passing(str):
    """A difference that comes from the machine or from chance when a later attempt is without it."""


def leaves(value, path=()):
    """Every value in `value` with its path, of keys as text and indexes as numbers."""
    if isinstance(value, dict) and value:
        for key, inner in value.items():
            yield from leaves(inner, (*path, key))
    elif isinstance(value, list) and value:
        for index, inner in enumerate(value):
            yield from leaves(inner, (*path, index))
    else:
        yield path, value


def spelled(path):
    """The path as a sentence names it. A key that could be read as a path is in quotes."""
    return "".join(f".{part}" if isinstance(part, str) and part.isidentifier()
                   else f"[{json.dumps(part)}]" for part in path).removeprefix(".")


def says_something(value):
    return isinstance(value, str) and value != ""


class SameIds:
    """Which id of the web stands for which one here, in all events of a run."""

    def __init__(self):
        self.here, self.web = {}, {}

    def fit(self, web, here):
        if web not in self.here and here not in self.web:
            self.here[web], self.web[here] = here, web
        return self.here.get(web) == here


def times_by_the_events(events, index):
    """The milliseconds that the times in the body of an event should name, by the path of each,
    as far as the times of the events around it tell."""
    event = events[index]
    data, at = event["data"], event["ms"]
    # A scene counts from its first event, because the Web SDK reports the display of a big form up
    # to 150 ms after it began.
    told = {("resolution", "display_time"): at - events[0]["ms"]}
    in_context = data.get("context", {}).get("pager", {})
    for path, pager, pages in [
            (("page_history",), data.get("pager_identifier"), data.get("page_history")),
            (("viewed_pages",), data.get("pager_identifier"), data.get("viewed_pages")),
            (("context", "pager", "page_history"), in_context.get("identifier"),
             in_context.get("page_history"))]:
        views = [other for other in events if other["type"] == "in_app_page_view"
                 and other["data"].get("pager_identifier") == pager]
        ends = [view["ms"] for view in views[1:]] + [at]
        for number, (page, view, end) in enumerate(zip(pages or [], views, ends)):
            if page.get("page_identifier") == view["data"].get("page_identifier"):
                told[(*path, number, "display_time")] = end - view["ms"]
    return told


def fields_that_differ(web, here, by_events, tolerance_ms, ids):
    """`by_events` has what `times_by_the_events` tells of both sides."""
    web, here = dict(leaves(web)), dict(leaves(here))
    for path in sorted(web.keys() | here.keys(), key=spelled):
        name = spelled(path)
        place = tuple(EACH if isinstance(part, int) else part for part in path)
        both = [side.get(path) for side in (web, here)]
        times = [milliseconds(it) for it in both] if place in TIMES else [None]
        if path not in here:
            yield f"{name} is {json.dumps(web[path])} on web and missing here"
        elif path not in web:
            yield f"{name} is {json.dumps(here[path])} here and missing on web"
        elif None not in times:
            expected = [side.get(path) for side in by_events]
            known = None not in expected
            off = [time - by for time, by in zip(times, expected)] if known else times
            if abs(off[0] - off[1]) > tolerance_ms:
                yield Passing(
                    f"{name} is {web[path]} on web and {here[path]} here, "
                    + (f"by the events {expected[0] / 1000:.3f} and {expected[1] / 1000:.3f}, "
                       if known else "") + f"with {tolerance_ms} ms allowed")
        elif place in RUN_IDS and all(map(says_something, both)):
            if not ids.fit(*both):
                yield (f"{name} is {json.dumps(web[path])} on web and {json.dumps(here[path])} "
                       f"here, and one of them stands for another id elsewhere")
        elif place in MACHINE and all(map(says_something, both)):
            continue
        elif (place in RUN_IDS | MACHINE | TIMES or type(both[0]) is not type(both[1])
              or both[0] != both[1]):
            yield f"{name} is {json.dumps(web[path])} on web and {json.dumps(here[path])} here"


def data_unlike(web, here):
    """How many values differ of those that every run has alike."""
    web, here = ({path: json.dumps(value) for path, value in leaves(side)
                  if tuple(EACH if isinstance(part, int) else part for part in path)
                  not in RUN_IDS | MACHINE | TIMES} for side in (web, here))
    return sum(web.get(path) != here.get(path) for path in web.keys() | here.keys())


def in_order_of(web, here):
    """The events of `here` in the order of `web`, or None when they have another order. Events
    that one of the sides has in the same millisecond have none."""
    left, places = list(range(len(here))), []
    for event in web:
        place = next((at for at in left if here[at]["type"] == event["type"]), None)
        if place is None:
            return None
        left.remove(place)
        places.append(place)
    if left:
        return None

    def are_together(one, other):
        return (web[one]["ms"] == web[other]["ms"]
                or here[places[one]]["ms"] == here[places[other]]["ms"])

    pairs = list(itertools.combinations(range(len(web)), 2))
    for one, other in pairs:
        if web[one]["type"] == web[other]["type"] and are_together(one, other):
            theirs = [web[at]["data"] for at in (one, other)]
            ours = [here[places[at]]["data"] for at in (one, other)]
            if (sum(map(data_unlike, theirs, reversed(ours)))
                    < sum(map(data_unlike, theirs, ours))):
                places[one], places[other] = places[other], places[one]
    if any(places[one] > places[other] and not are_together(one, other) for one, other in pairs):
        return None
    return [here[at] for at in places]


def form_first(events):
    """The events with the display of a form before that of the scene when they are neighbours."""
    events = list(events)
    for index, pair in enumerate(zip(events, events[1:])):
        if [event["type"] for event in pair] == ["in_app_display", "in_app_form_display"]:
            events[index:index + 2] = reversed(pair)
            break
    return events


def compared(web, here, tolerance_ms=TOLERANCE_MS):
    """What differs between two lists of events from `timed`, as sentences."""
    # The runners end at different times, so an event may be late on one side only.
    in_time = max(sum("late" not in event for event in side) for side in (web, here))
    web, here = web[:in_time], here[:in_time]
    if not web and not here:
        raise Refusal("there is nothing to compare, because neither side reports an event")
    told, ids = [], SameIds()
    ordered = in_order_of(web, here)
    if ordered is None:
        order = [", ".join(event["type"] for event in side) for side in (web, here)]
        said = f"web reports {order[0] or 'nothing'}; here come {order[1] or 'none'}"
        web = form_first(web)
        ordered = in_order_of(web, form_first(here))
        if ordered is None:
            return [said]
        told.append(Passing(said))
    here = ordered
    for index, (theirs, ours) in enumerate(zip(web, here)):
        name = f"{index + 1} {theirs['type']}"
        after = [{**dict(event.get("also", [])), event["step"]: event["after_ms"]}
                 for event in (theirs, ours)]
        both = [(after[0][step], after[1][step]) for step in after[0].keys() & after[1].keys()]
        if not both:
            told.append(Passing(
                f"{name}: follows input {theirs['step']} on web and {ours['step']} here"))
        elif all(abs(on_web - in_ours) > tolerance_ms for on_web, in_ours in both):
            on_web, in_ours = min(both, key=lambda it: abs(it[0] - it[1]))
            told.append(Passing(
                f"{name}: comes after {on_web} ms on web and after {in_ours} ms here"))
        by_events = [times_by_the_events(side, index) for side in (web, here)]
        told += [type(what)(f"{name}: {what}") for what in fields_that_differ(
            theirs["data"], ours["data"], by_events, tolerance_ms, ids)]
    return told


def cases_of(paths):
    """Name, scene and steps of every run in the case files."""
    runs = []
    for path in map(Path, paths):
        try:
            case = json.loads(path.read_text(encoding="utf-8"))
            scene = case["scene"]
            if isinstance(scene, str):
                scene = json.loads((path.parent / scene).read_text(encoding="utf-8"))
            runs += [(f"{path.stem}-{name}", scene, steps)
                     for name, steps in case["runs"].items()]
        except (OSError, ValueError, KeyError) as trouble:
            raise Refusal(f"{path} is no case: {trouble!r}") from trouble
    return runs


def side(name, scene, steps, out, binaries, running, seconds):
    """Runs the steps with one of the runners. The answer is its events."""
    out.mkdir(parents=True, exist_ok=True)
    # What an earlier run left here would pass for what this run wrote.
    for earlier in (out / "mock.jsonl", out / "result.json"):
        earlier.unlink(missing_ok=True)
    scene_file, flow_file = out / "scene.json", out / "flow.json"
    scene_file.write_text(json.dumps(scene), encoding="utf-8")
    flow = json.loads((HERE / "scene-flow.json").read_text(encoding="utf-8"))
    flow["steps"] = OPENING + steps
    flow_file.write_text(json.dumps(flow), encoding="utf-8")
    mock = Mock(running, binaries["mock"], 0, scene_file, out / "mock.jsonl", out / "mock.log")
    try:
        values = mock.environment()
        if name == "web":
            command = ["node", str(WEB_REFERENCE), "--mock", values["AIRSHIP_SITE"], "--strict"]
            values["AIRSHIP_SITE"] = "eu"
        else:
            command = [binaries["scene_shot"], "--mock", values["AIRSHIP_SITE"],
                       "--styles-from", str(scene_file), "--uia-helper", str(HERE / "uia_tree.ps1")]
        command += ["--flow", str(flow_file), "--out", str(out)]
        with open(out / "run.log", "w", encoding="utf-8", newline="\n") as log:
            process = running.start(command, cwd=REPO, env={**os.environ, **values}, stdout=log,
                                    stderr=subprocess.STDOUT)
            try:
                code = process.wait(timeout=seconds)
            except subprocess.TimeoutExpired as trouble:
                raise Refusal(f"it did not end within {seconds} seconds") from trouble
            finally:
                running.stop(process)
    finally:
        mock.stop()
    said = (out / "run.log").read_text(encoding="utf-8", errors="replace").strip()
    try:
        result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as trouble:
        raise Refusal(f"it wrote no result: {said[-400:]}") from trouble
    failed = [f"step {step['index']} ({step['op']}): {step['error']}"
              for step in result["steps"] if not step["ok"]]
    if failed or code != 0:
        raise Refusal("; ".join(failed) or f"it ended with {code}: {said[-400:]}")
    return timed(*recorded(out / "mock.jsonl"), result["steps"])


def compare_run(run, options, binaries, running):
    """Tries a run up to three times when nothing but times and the known order differs. In some
    scenes the Web SDK reports the display of the form and of the scene now in one order and now in
    the other, and a machine under load shifts times. Any other difference counts at once."""
    earlier = []
    for attempt in range(1, ATTEMPTS + 1):
        entry = compare_once(run, options, binaries, running)
        entry.update(attempts=attempt, earlier=list(earlier))
        if not entry["differs"] or not all(isinstance(it, Passing) for it in entry["differs"]):
            break
        earlier += [f"attempt {attempt}: {what}" for what in entry["differs"]]
    return entry


def compare_once(run, options, binaries, running):
    name, scene, steps = run
    entry = {"name": name, "differs": [], "error": None}
    for which in ("web", "here"):
        try:
            entry[which] = side(which, scene, steps, Path(options.out) / name / which, binaries,
                                running, options.timeout)
        except (Refusal, OSError) as trouble:
            entry["error"] = f"{which}: {trouble}"
            return entry
    try:
        entry["differs"] = compared(entry["web"], entry["here"], options.tolerance_ms)
    except Refusal as trouble:
        entry["error"] = str(trouble)
    return entry


def arguments(argv):
    parser = argparse.ArgumentParser(
        prog="events.py", allow_abbrev=False,
        description="Compares what a scene reports in the Web SDK with what it reports here.")
    parser.add_argument("cases", nargs="*", metavar="CASE",
                        help="a case file (all in tools/scene-parity/events/)")
    parser.add_argument("--out", required=True, metavar="DIR")
    parser.add_argument("--only", metavar="TEXT", help="only runs with TEXT in their name")
    parser.add_argument("--jobs", type=int, default=3, metavar="N",
                        help="how many runs go on at a time (3)")
    parser.add_argument("--tolerance-ms", type=int, default=TOLERANCE_MS, metavar="N")
    parser.add_argument("--timeout", type=int, default=120, metavar="SECONDS",
                        help="how long one side of a run may take (120)")
    parser.add_argument("--bin", metavar="FILE",
                        help="a built scene_shot (SCENE_SHOT_BIN, else cargo builds it)")
    parser.add_argument("--mock-bin", metavar="FILE",
                        help="a built airship-mock-server (MOCK_SERVER_BIN, else cargo builds it)")
    return parser.parse_args(argv)


def main(argv=None):
    try:
        options = arguments(argv)
    except SystemExit as stop:
        return 2 if stop.code else 0
    running = Running()
    try:
        runs = [run for run in cases_of(options.cases or sorted(CASES.glob("*.json")))
                if (options.only or "") in run[0]]
        if not runs:
            raise Refusal("there is nothing to run")
        binaries = {
            "scene_shot": options.bin or os.environ.get("SCENE_SHOT_BIN")
            or built("airship-gpui", "--example", "scene_shot"),
            "mock": options.mock_bin or os.environ.get("MOCK_SERVER_BIN")
            or built("airship-mock-server"),
        }
        pool = ThreadPoolExecutor(max_workers=max(options.jobs, 1))
        try:
            entries = list(pool.map(
                lambda run: compare_run(run, options, binaries, running), runs))
        finally:
            running.stop_all()
            pool.shutdown(wait=True, cancel_futures=True)
    except Refusal as refusal:
        print(f"events: {refusal}", file=sys.stderr)
        return 2

    (Path(options.out) / "events.json").write_text(
        json.dumps(entries, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    for entry in entries:
        if entry["error"]:
            print(f"{entry['name']}: did not run, {entry['error']}")
        else:
            in_time = sum("late" not in event for event in entry["here"])
            print(f"{entry['name']}: {in_time} events, "
                  f"{len(entry['differs']) or 'no'} differences"
                  + (f" in attempt {entry['attempts']}" if entry["attempts"] > 1 else ""))
        for what in entry["differs"]:
            print(f"  {what}")
        for what in entry["earlier"]:
            print(f"  {what}")
    if any(entry["error"] for entry in entries):
        return 2
    return 1 if any(entry["differs"] for entry in entries) else 0


if __name__ == "__main__":
    sys.exit(main())
