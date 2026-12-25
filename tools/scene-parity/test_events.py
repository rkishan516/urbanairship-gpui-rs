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
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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
        without = self.side(display_and_end(200, 2100, "1.9")[:1], flow(1000, 10))
        self.assertEqual(events.compared(side, without), [])
        self.assertEqual(events.compared(without, side), [])

    def test_an_event_at_the_end_counts_unless_both_sides_have_it_after_the_end(self):
        def ends(at, kind="in_app_page_view"):
            return self.side([("in_app_display", 200, {}), (kind, at, {})], flow(1000, 10))

        alone = self.side([("in_app_display", 200, {})], flow(1000, 10))
        # The last step ends 2015 ms after the trigger.
        early, late = ends(1995), ends(2035)
        self.assertEqual(events.compared(early, late), [])
        self.assertEqual(events.compared(late, early), [])
        self.assertEqual(events.compared(late, ends(2900, "in_app_resolution")), [])
        self.assertIn("comes after", events.compared(ends(1800), late)[0])
        for other in [alone, ends(2035, "in_app_resolution")]:
            self.assertIn("in_app_page_view; here come in_app_display",
                          events.compared(early, other)[0])

    def test_two_sides_with_events_after_the_end_only_are_not_equal(self):
        late = self.side([("in_app_display", 2100, {})], flow(1000, 10))
        with self.assertRaisesRegex(events.Refusal, "nothing to compare"):
            events.compared(late, late)

    def test_an_event_close_to_an_input_may_be_before_it_or_after_it(self):
        def view(at, click_ms=45):
            return self.side([("in_app_display", 100, {}), ("in_app_page_view", at, {})],
                             flow(1000, click_ms))

        # The click ends 1050 ms after the trigger.
        for web, here in [(960, 940), (1130, 1160), (1000, 1080)]:
            with self.subTest(web=web, here=here):
                self.assertEqual(events.compared(view(web), view(here)), [])
                self.assertEqual(events.compared(view(here), view(web)), [])
        with self.subTest("a timer, and a runner that needs longer to click"):
            self.assertEqual(events.compared(view(1080), view(1070, click_ms=400)), [])
        for web, here, said in [(1080, 900, "comes after"), (1160, 940, "follows input"),
                                (1200, 1060, "comes after")]:
            with self.subTest(web=web, here=here):
                self.assertIn(said, events.compared(view(web), view(here))[0])
        with self.subTest("the answer to a later click"):
            self.assertIn("follows input 1 on web and 0 here",
                          events.compared(view(1160), view(1160, click_ms=400))[0])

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

    def tour(self, slower, change=float):
        """Two pages, shown by a runner that takes `slower` times as long, with every time of the
        bodies put through `change`."""
        def page(name, seconds):
            return {"page_identifier": name, "display_time": f"{change(seconds * slower):.3f}"}

        def view(name, history):
            return {"pager_identifier": "tour", "page_identifier": name, "page_history": history,
                    "context": {"pager": {"identifier": "tour", "page_history": history}}}

        first, second = page("one", 1.0), page("two", 0.5)
        return self.side([
            ("in_app_page_view", 100, view("one", [])),
            ("in_app_display", 110, {}),
            ("in_app_page_view", 100 + 1000 * slower, view("two", [first])),
            ("in_app_resolution", 100 + 1500 * slower,
             {"resolution": {"display_time": f"{change(1.5 * slower):.3f}"}}),
            ("in_app_pager_summary", 100 + 1500 * slower,
             {"pager_identifier": "tour", "viewed_pages": [first, second]}),
        ], [{"op": "event", "ms": 0}, {"op": "click", "ms": 100 + 1000 * slower},
            {"op": "click", "ms": 500 * slower}, {"op": "wait", "ms": 1000}])

    def test_a_time_in_a_body_is_judged_by_the_events_of_its_own_side(self):
        for slower in [1, 3]:
            with self.subTest(slower=slower):
                self.assertEqual(events.compared(self.tour(1), self.tour(slower)), [])
                self.assertEqual(events.compared(self.tour(slower), self.tour(1)), [])
            for wrong in [lambda it: 0, lambda it: it / 10, lambda it: it * 2]:
                with self.subTest(slower=slower, wrong=wrong(1)):
                    told = events.compared(self.tour(1), self.tour(slower, wrong))
                    self.assertEqual(len(told), 5, told)
                    self.assertTrue(all("display_time is" in it for it in told), told)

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
            "is 1.115 on web and 1.300 here, by the events 1.115 and 1.115, with 100 ms allowed":
                lambda it: it[1]["data"]["resolution"].update(display_time="1.300"),
            'display_time is "1.115" on web and 1.115 here':
                lambda it: it[1]["data"]["resolution"].update(display_time=1.115),
            'display_time is "1.115" on web and "nan" here':
                lambda it: it[1]["data"]["resolution"].update(display_time="nan"),
            'display_time is "1.115" on web and "soon" here':
                lambda it: it[1]["data"]["resolution"].update(display_time="soon"),
            'display_time is "1.115" on web and "1.1" here':
                lambda it: it[1]["data"]["resolution"].update(display_time="1.1"),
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

    def test_events_of_one_millisecond_have_no_order(self):
        def side(*reported):
            return self.side([("in_app_display", 200, {}), *reported], flow(1000, 10))

        summary, end = "in_app_pager_summary", "in_app_resolution"
        together = side((summary, 1315, {}), (end, 1315, {}))
        crossed = side((end, 1315, {}), (summary, 1315, {}))
        apart = side((end, 1315, {}), (summary, 1316, {}))
        for web, here in [(together, crossed), (together, apart), (apart, together)]:
            self.assertEqual(events.compared(web, here), [])
        told = events.compared(side((summary, 1315, {}), (end, 1316, {})), apart)
        self.assertEqual(len(told), 1, told)
        self.assertIn("here come in_app_display, in_app_resolution, in_app_pager_summary", told[0])
        self.assertNotIsInstance(told[0], events.Passing)
        self.assertEqual(len(events.compared(together, side((end, 1315, {}), (end, 1315, {})))), 1)

        view = "in_app_page_view"
        first, second = {"page_index": 0}, {"page_index": 1}
        web = side((view, 1315, first), (view, 1315, second))
        self.assertEqual(events.compared(web, side((view, 1315, second), (view, 1315, first))), [])
        self.assertEqual(
            len(events.compared(web, side((view, 1315, second), (view, 1315, second)))), 1)
        web = side((view, 1315, first), (view, 1317, second))
        self.assertEqual(
            len(events.compared(web, side((view, 1315, second), (view, 1317, first)))), 2)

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
        endless = pages("9" * 400)
        self.assertEqual(len(self.compared_data(pages("5.000"), endless)), 3)
        self.assertEqual(len(self.compared_data(pages("8" * 400), endless)), 3)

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
        for time in ["nan", "inf", "soon", "9" * 400]:
            with self.subTest(time[:4]):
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

    def test_what_an_earlier_run_left_does_not_pass_for_this_run(self):
        for name in ["web", "here"]:
            out = self.folder / name
            out.mkdir()
            (out / "mock.jsonl").write_text(recording(*display_and_end(200, 1315, "1.115")),
                                            encoding="utf-8")
            (out / "result.json").write_text(json.dumps({"steps": flow(1000, 10)}),
                                             encoding="utf-8")
            running = events.Running()
            self.addCleanup(running.stop_all)
            start = running.start
            # A runner that ends well and writes nothing.
            running.start = lambda _command, **options: start([sys.executable, "-c", ""], **options)
            with self.subTest(name), mock.patch.object(events, "Mock") as server:
                server.return_value.environment.return_value = {"AIRSHIP_SITE": "http://127.0.0.1"}
                with self.assertRaisesRegex(events.Refusal, "it wrote no result"):
                    events.side(name, {}, [], out, {"mock": "", "scene_shot": ""}, running, 30)
                self.assertFalse((out / "mock.jsonl").exists())

    def test_scene_shot_gets_the_scene_file_so_that_its_tree_can_tell_where_words_are(self):
        running, begun = events.Running(), []
        self.addCleanup(running.stop_all)
        start = running.start

        def record(command, **options):
            begun.append(command)
            return start([sys.executable, "-c", ""], **options)

        running.start = record
        with mock.patch.object(events, "Mock") as server:
            server.return_value.environment.return_value = {"AIRSHIP_SITE": "http://127.0.0.1"}
            with self.assertRaises(events.Refusal):
                events.side("here", {}, [], self.folder / "here", {"mock": "", "scene_shot": ""},
                            running, 30)
        command, = begun
        self.assertEqual(command[command.index("--styles-from") + 1],
                         str(self.folder / "here" / "scene.json"))

    def run_attempts(self, *attempts):
        """Runs one case whose attempts have these events, a pair of web and here for each."""
        (self.folder / "out").mkdir(exist_ok=True)
        sides = iter([copy.deepcopy(side) for pair in attempts for side in pair])
        with mock.patch.object(events, "side", lambda *_: next(sides)):
            code, said = self.run_events("--only", "modal-escape", "--bin", "-", "--mock-bin", "-")
        entry, = json.loads((self.folder / "out" / "events.json").read_text(encoding="utf-8"))
        return code, said, entry

    def test_a_later_attempt_forgives_times_and_the_known_order_only(self):
        web = self.side(display_and_end(200, 1315, "1.115"), flow(1000, 10))
        form = {"type": "in_app_form_display", "step": 0, "after_ms": 0, "ms": 1, "data": {}}

        def changed(change):
            here = copy.deepcopy(web)
            change(here)
            return web, here

        late = changed(lambda it: it[1].update(after_ms=600))
        wrong_time = changed(lambda it: it[1]["data"]["resolution"].update(display_time="9.000"))
        order = [form, *web], [web[0], form, web[1]]
        for name, attempt in {"late": late, "time": wrong_time, "order": order}.items():
            with self.subTest(name):
                code, said, entry = self.run_attempts(attempt, (web, web))
                self.assertEqual((code, entry["differs"], entry["attempts"]), (0, [], 2), said)
                self.assertEqual(len(entry["earlier"]), 1)
                self.assertIn(entry["earlier"][0], said)
                self.assertEqual(self.run_attempts(*[attempt] * 3)[0], 1)

        other = {
            "session_id": changed(lambda it: it[0]["data"].pop("session_id")),
            "here come in_app_resolution, in_app_display": changed(lambda it: it.reverse()),
            "here come in_app_display": changed(lambda it: it.pop()),
            "session_id is": ([form, *web], [changed(lambda it: it[0]["data"].pop("session_id"))
                                             [1][0], form, web[1]]),
        }
        for expected, attempt in other.items():
            for attempts in [(attempt, (web, web)), (late, attempt, (web, web))]:
                with self.subTest(expected, attempts=len(attempts)):
                    code, said, entry = self.run_attempts(*attempts)
                    self.assertEqual(code, 1, said)
                    self.assertIn(expected, "\n".join(entry["differs"]))
                    self.assertIn(expected, said)

    @needs_both_runners
    def test_the_exit_code_says_whether_anything_differs(self):
        """A busy machine shifts the times of a real run, so equal sides are a recorded one."""
        with mock.patch.object(events, "ATTEMPTS", 1):
            code, said = self.run_events("--only", "modal-escape", "--tolerance-ms", "-1")
        self.assertEqual(code, 1, said)
        entry, = json.loads((self.folder / "out" / "events.json").read_text(encoding="utf-8"))
        for what in entry["differs"] + entry["earlier"]:
            self.assertRegex(what, "comes after|follows input|ms allowed", said)
        code, said, _ = self.run_attempts((entry["web"], entry["web"]))
        self.assertEqual(code, 0, said)


if __name__ == "__main__":
    unittest.main()
