"""Tests of events.py.

    python -I -m unittest discover -s tools/scene-parity -p "test_events.py"

One test runs a scene in the browser and in a window. It needs SCENE_SHOT_BIN and MOCK_SERVER_BIN,
as test_run_all.py explains, and is skipped without them.
"""

import contextlib
import copy
import io
import json
import os
import tempfile
import unittest
from pathlib import Path

import events

CASES = Path(__file__).resolve().parent / "events"
needs_both_runners = unittest.skipUnless(
    os.environ.get("SCENE_SHOT_BIN") and os.environ.get("MOCK_SERVER_BIN"),
    "SCENE_SHOT_BIN and MOCK_SERVER_BIN name no built programs")


def recording(*reported, trigger=1000.0, status=200):
    """What a mock server writes down, with events at milliseconds after the trigger."""
    bodies = [[{"type": "enhanced_custom_event", "time": f"{trigger:.3f}",
                "data": {"event_name": "show_scene"}}],
              [{"type": kind, "time": f"{trigger + ms / 1000:.3f}", "data": data}
               for kind, ms, data in reported]]
    return "".join(json.dumps({"method": "POST", "path": "/warp9/", "status": status,
                               "body": body}) + "\n"
                   for body in bodies)


def display_and_end(display_ms, end_ms, display_time):
    return [("in_app_display", display_ms, {"session_id": "s", "locale": {"language": "en"},
                                              "page_index": 1}),
            ("in_app_resolution", end_ms, {"resolution": {"display_time": display_time}})]


def flow(wait_ms, click_ms):
    return [{"op": "create", "ms": 900}, {"op": "event", "ms": 5}, {"op": "wait", "ms": wait_ms},
            {"op": "click", "ms": click_ms}, {"op": "wait", "ms": 1000}]


class Events(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="events-test-")
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def side(self, reported, steps):
        record = self.folder / "mock.jsonl"
        record.write_text(recording(*reported), encoding="utf-8")
        return events.timed(*events.recorded(record), steps)

    def test_a_time_counts_from_the_input_before_it(self):
        side = self.side(display_and_end(200, 1315, "1.115"), flow(1000, 10))
        self.assertEqual([(it["step"], it["after_ms"]) for it in side], [(0, 0), (1, 300)])

    def test_what_comes_when_the_window_closes_is_left_out(self):
        side = self.side(display_and_end(200, 2100, "1.9"), flow(1000, 10))
        self.assertEqual([it["type"] for it in side], ["in_app_display"])

    def test_a_refused_batch_does_not_count(self):
        record = self.folder / "mock.jsonl"
        reported = display_and_end(200, 1315, "1.115")
        record.write_text(recording(*reported, status=400) + recording(*reported),
                          encoding="utf-8")
        reported, _ = events.recorded(record)
        self.assertEqual([it["type"] for it in reported], ["in_app_display", "in_app_resolution"])

    def test_a_runner_that_needs_longer_is_no_difference(self):
        web = self.side(display_and_end(200, 1315, "1.115"), flow(1000, 10))
        here = self.side(display_and_end(250, 2350, "2.100"), flow(1000, 1040))
        self.assertEqual(events.compared(web, here), [])

    def test_every_kind_of_difference_is_told(self):
        web = self.side(display_and_end(200, 1315, "1.115"), flow(1000, 10))

        def changed(change):
            here = copy.deepcopy(web)
            change(here)
            return events.compared(web, here)

        cases = {
            "here come in_app_resolution, in_app_display": lambda it: it.reverse(),
            "here come in_app_display": lambda it: it.pop(),
            "comes after 300 ms on web and after 401 ms here":
                lambda it: it[1].update(after_ms=401),
            "follows input 1 on web and 0 here": lambda it: it[1].update(step=0),
            'session_id is "s" on web and missing here': lambda it: it[0]["data"].pop("session_id"),
            "extra is null here and missing on web": lambda it: it[0]["data"].update(extra=None),
            "display_time is 1.115 on web and 1.300 here, with 100 ms allowed":
                lambda it: it[1]["data"]["resolution"].update(display_time="1.300"),
            'display_time is "1.115" on web and 1.115 here':
                lambda it: it[1]["data"]["resolution"].update(display_time=1.115),
            'display_time is "1.115" on web and "nan" here':
                lambda it: it[1]["data"]["resolution"].update(display_time="nan"),
            'display_time is "1.115" on web and "soon" here':
                lambda it: it[1]["data"]["resolution"].update(display_time="soon"),
            "page_index is 1 on web and true here":
                lambda it: it[0]["data"].update(page_index=True),
            "page_index is 1 on web and 1.0 here":
                lambda it: it[0]["data"].update(page_index=1.0),
            'session_id is "s" on web and null here':
                lambda it: it[0]["data"].update(session_id=None),
            'session_id is "s" on web and "" here':
                lambda it: it[0]["data"].update(session_id=""),
            'language is "en" on web and "" here':
                lambda it: it[0]["data"]["locale"].update(language=""),
        }
        for expected, change in cases.items():
            with self.subTest(expected):
                told = changed(change)
                self.assertEqual(len(told), 1, told)
                self.assertIn(expected, told[0])
        self.assertEqual(changed(lambda it: it[0]["data"].update(session_id="t")), [])
        self.assertEqual(changed(lambda it: it[0]["data"]["locale"].update(language="de")), [])

    def compared_data(self, web, here):
        return events.compared(*([{"type": "in_app_display", "step": 0, "after_ms": 0, "ms": 0,
                                   "data": data}] for data in (web, here)))

    def test_what_an_author_names_like_a_run_id_a_time_or_the_machine_is_compared(self):
        for place in ["reporting_context", "reporting_metadata"]:
            for name, web, here in [("country", "NZ", "PE"), ("language", "basic", "cobol"),
                                    ("session_id", "winter", "summer"),
                                    ("message_id", "first", "second"),
                                    ("display_time", "5.000", "5.050")]:
                with self.subTest(place=place, name=name):
                    self.assertEqual(
                        self.compared_data({place: {name: web}}, {place: {name: here}}),
                        [f'1 in_app_display: {place}.{name} is "{web}" on web and "{here}" here'])

    def test_the_time_of_a_page_may_differ_a_little_wherever_an_event_names_it(self):
        def pages(time):
            page = [{"display_time": "1.000"}, {"display_time": time}]
            return {"context": {"pager": {"page_history": page}}, "page_history": page,
                    "viewed_pages": page}

        self.assertEqual(self.compared_data(pages("5.000"), pages("5.050")), [])
        self.assertEqual(len(self.compared_data(pages("5.000"), pages("5.200"))), 3)

    def test_a_key_with_a_dot_or_a_bracket_is_no_path(self):
        for web, here, name in [({"a.b": 1}, {"a": {"b": 1}}, '["a.b"]'),
                                ({"a[0]": 1}, {"a": [1]}, '["a[0]"]'),
                                ({"0": 1}, [1], '["0"]')]:
            with self.subTest(web):
                told = self.compared_data({"note": web}, {"note": here})
                self.assertEqual(len(told), 2, told)
                self.assertIn(f"note{name} is 1 on web and missing here", "\n".join(told))

    def test_an_id_repeats_where_it_does_on_the_other_side(self):
        def side(*ids):
            return [{"type": "in_app_display", "step": 0, "after_ms": 0, "ms": 0,
                     "data": {"session_id": session,
                              "context": {"display": {"trigger_session_id": trigger}}}}
                    for trigger, session in zip(ids[::2], ids[1::2])]

        web = side("a", "b", "a", "c")
        self.assertEqual(events.compared(web, side("1", "2", "1", "3")), [])
        for other in [("1", "2", "4", "3"), ("1", "2", "1", "2"), ("1", "1", "1", "3")]:
            with self.subTest(other):
                self.assertEqual(len(events.compared(web, side(*other))), 1)

    def test_two_sides_without_events_are_not_equal(self):
        with self.assertRaisesRegex(events.Refusal, "nothing to compare"):
            events.compared([], [])

    def test_an_event_without_a_time_is_no_recording(self):
        for time in ["nan", "inf", "soon"]:
            with self.subTest(time):
                record = self.folder / "mock.jsonl"
                record.write_text(recording(*display_and_end(200, 1315, "1.115"))
                                  .replace('"1001.315"', f'"{time}"'), encoding="utf-8")
                with self.assertRaisesRegex(events.Refusal, "time"):
                    events.recorded(record)

    def test_the_cases_of_the_repository_can_be_read(self):
        runs = events.cases_of(sorted(CASES.glob("*.json")))
        self.assertGreaterEqual(len({name.rsplit("-", 1)[0] for name, _, _ in runs}), 5)

    def run_events(self, *arguments):
        said = io.StringIO()
        with contextlib.redirect_stderr(said), contextlib.redirect_stdout(said):
            code = events.main(["--out", str(self.folder / "out"), *map(str, arguments)])
        return code, said.getvalue()

    def test_a_case_that_cannot_be_read_ends_with_2(self):
        broken = self.folder / "broken.json"
        broken.write_text('{"scene": "nowhere.json", "runs": {}}', encoding="utf-8")
        code, said = self.run_events(broken)
        self.assertEqual(code, 2)
        self.assertIn("broken.json is no case", said)

    @needs_both_runners
    def test_the_exit_code_says_whether_anything_differs(self):
        same = ["--only", "modal-escape"]
        self.assertEqual(self.run_events(*same)[0], 0)
        code, said = self.run_events(*same, "--tolerance-ms", "-1")
        self.assertEqual(code, 1, said)
        self.assertIn("comes after", said)


if __name__ == "__main__":
    unittest.main()
