"""Runs run_all.py on scenes of the layout tests and looks at what it wrote.

    python -m unittest discover -s tools/scene-parity -p "test_run_all.py"

Some tests open small windows at the bottom right of the screen for a few seconds, as those of
test_scene_shot.py do. SCENE_SHOT_BIN names a built scene_shot to use. Without it run_all.py
builds the example with cargo first, into CARGO_TARGET_DIR. MOCK_SERVER_BIN names a built
airship-mock-server that knows --scene. Without it the tests that need one are skipped.
"""

import contextlib
import http.client
import http.server
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

from PIL import Image

import run_all
from test_scene_shot import PAGER, layout, modal_with_image, pages_that_turn

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
FIXTURES = REPO / "crates" / "airship-layout" / "tests" / "fixtures"
MODAL = FIXTURES / "scenes" / "modal.json"
BANNER = FIXTURES / "scenes" / "banner.json"
# An embedded scene as wide as its place and 200 pixels high.
EMBEDDED = FIXTURES / "scenes" / "pager-100pct-by-200pt.json"
EMBEDDED_ID = "pager 100pct x 200pt"
# A link, a button with an address, and another background in the dark.
LINKS = HERE / "testdata" / "links.json"
# The middle of its link, which has no rectangle in the tree.
READ_MORE = [240, 112]
# A form on the second page of a modal, which can be sent once it holds an address.
SIGN_UP = REPO / "tools" / "web-reference" / "flows" / "desktop-scene.json"
# A message that is a web page, which a window without a web view cannot draw.
WEB_PAGE = FIXTURES / "messages" / "html-sized-airship.json"
# Where the first and the second picture of a sheet are.
FIRST = (8, 48, 488, 688)
SECOND = (496, 48, 976, 688)
# Port 1 of this computer, where nothing answers.
NOBODY = "http://127.0.0.1:1/red.png"
MOCK_SERVER = os.environ.get("MOCK_SERVER_BIN")
needs_mock_server = unittest.skipUnless(
    MOCK_SERVER, "MOCK_SERVER_BIN names no built airship-mock-server")


class RunAll(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="run-all-test-")
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.out = self.folder / "out"

    def run_all(self, *arguments):
        said = io.StringIO()
        with contextlib.redirect_stderr(said):
            code = run_all.main(["--out", str(self.out), *map(str, arguments)])
        return code, said.getvalue()

    def report(self):
        return json.loads((self.out / "run_all.json").read_text(encoding="utf-8"))

    def pixels(self, name, box=None):
        with Image.open(self.out / name) as picture:
            return picture.convert("RGB").crop(box).tobytes()

    def server_with(self, handler):
        """A server on a free local port until the test ends."""
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server

    def no_scene(self, name):
        file = self.folder / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text('{"name": "nothing"}', encoding="utf-8")
        return file

    def test_each_scene_gets_its_folder_and_the_sheet_shows_the_pictures(self):
        code, said = self.run_all("--jobs", 2, MODAL, BANNER)

        self.assertEqual(code, 0, said)
        report = self.report()
        self.assertEqual([scene["name"] for scene in report["scenes"]], ["modal", "banner"])
        self.assertEqual([scene["exit_code"] for scene in report["scenes"]], [0, 0])
        self.assertEqual((report["failed"], report["flat"]), ([], []))
        for scene in report["scenes"]:
            name = scene["name"]
            self.assertEqual(
                [(shot["name"], shot["png"], shot["tree"], shot["flat"])
                 for shot in scene["shots"]],
                [("open", f"{name}/gpui/open.png", f"{name}/gpui/tree-open.json", False)],
            )
            with Image.open(self.out / name / "gpui" / "open.png") as picture:
                self.assertEqual(picture.size, (480, 640))
            tree = json.loads((self.out / name / "gpui" / "tree-open.json")
                              .read_text(encoding="utf-8"))
            self.assertEqual(len(tree["nodes"]), scene["shots"][0]["tree_nodes"])
            self.assertTrue((self.out / name / "gpui" / "result.json").exists())
        self.assertEqual(report["sheets"], ["sheet-1.png"])
        self.assertEqual(self.pixels("sheet-1.png", FIRST), self.pixels("modal/gpui/open.png"))
        self.assertEqual(self.pixels("sheet-1.png", SECOND), self.pixels("banner/gpui/open.png"))
        self.assertNotEqual(self.pixels("modal/gpui/open.png"),
                            self.pixels("banner/gpui/open.png"))

    def test_a_scene_that_cannot_be_drawn_fails_the_run_and_the_sheet_has_a_place_for_it(self):
        code, said = self.run_all(WEB_PAGE, MODAL)

        self.assertEqual(code, 1, said)
        self.assertIn("1 of 2 scenes ran to the end, not: html-sized-airship", said)
        self.assertIn("run_all: html-sized-airship: step 0 (wait_for): the scene cannot be drawn", said)
        report = self.report()
        self.assertEqual(report["failed"], ["html-sized-airship"])
        web_page, modal = report["scenes"]
        self.assertEqual((web_page["exit_code"], web_page["shots"]), (1, []))
        self.assertEqual([step["op"] for step in web_page["failed_steps"]], ["wait_for"])
        self.assertIn("cannot be drawn", web_page["failed_steps"][0]["error"])
        self.assertIn("not_displayable", web_page["events"])
        self.assertEqual(modal["exit_code"], 0)
        with Image.open(self.out / "sheet-1.png") as sheet:
            place = sheet.convert("RGB").crop(FIRST)
        self.assertEqual(place.getpixel((0, 0)), run_all.WARNING, "the frame of an empty place")
        self.assertGreater(len(place.crop((12, 12, 468, 40)).getcolors(1 << 16)), 1,
                           "the reason is written into the place")
        self.assertEqual(self.pixels("sheet-1.png", SECOND), self.pixels("modal/gpui/open.png"))

    def test_a_picture_of_one_flat_colour_fails_the_run(self):
        banner = {
            "position": {"horizontal": "center", "vertical": "top"},
            "size": {"width": "100%", "height": 100},
            "background_color": {"default": {"hex": "#1f2329", "alpha": 1}},
        }
        scene = self.folder / "camouflaged.json"
        scene.write_text(json.dumps(layout("banner", banner)), encoding="utf-8")

        code, said = self.run_all(scene, "--background", "#1f2329")

        report = self.report()
        self.assertEqual((report["flat"], report["failed"]), (["camouflaged"], []))
        self.assertEqual(code, 1, said)
        self.assertIn("nothing to see in: camouflaged", said)

    def test_a_tree_of_a_later_moment_than_its_picture_fails_the_run(self):
        turns, flow = self.folder / "turns.json", self.folder / "flow.json"
        turns.write_text(json.dumps(pages_that_turn(0.1)), encoding="utf-8")
        flow.write_text(json.dumps({"steps": [{"op": "wait_for", "what": "scene"},
                                              {"op": "wait", "ms": 700},
                                              {"op": "shot", "name": "first"},
                                              {"op": "shot", "name": "second"}]}),
                        encoding="utf-8")

        code, said = self.run_all("--flow", flow, turns, MODAL)

        report = self.report()
        self.assertEqual([[shot["same_moment"] for shot in scene["shots"]]
                          for scene in report["scenes"]], [[False, False], [True, True]])
        self.assertEqual((report["moved"], report["failed"]), (["turns"], []))
        self.assertEqual(code, 1, said)
        self.assertIn("picture and tree are not of one moment in: turns (first, second)", said)

    def test_what_an_earlier_run_left_does_not_pass_for_this_run(self):
        earlier = self.out / "nothing" / "gpui"
        earlier.mkdir(parents=True)
        Image.new("RGB", (480, 640), (255, 0, 0)).save(earlier / "open.png")
        (earlier / "tree-open.json").write_text("{}", encoding="utf-8")
        (earlier / "result.json").write_text(json.dumps(
            {"steps": [], "shots": [{"name": "open", "png": "open.png", "tree": "tree-open.json",
                                     "tree_nodes": 3, "error": None}]}), encoding="utf-8")

        code, said = self.run_all(self.no_scene("nothing.json"))

        self.assertEqual(code, 1, said)
        scene = self.report()["scenes"][0]
        self.assertEqual((scene["exit_code"], scene["shots"]), (2, []))
        self.assertIn("display_type", scene["error"])
        self.assertEqual(sorted(file.name for file in earlier.iterdir()), ["scene_shot.log"])

    def test_a_folder_stands_for_its_json_files_in_the_order_of_their_names(self):
        self.no_scene("scenes/b.json")
        self.no_scene("scenes/a.json")
        (self.folder / "scenes" / "notes.txt").write_text("not a scene", encoding="utf-8")

        code, said = self.run_all(self.folder / "scenes")

        self.assertEqual(code, 1, said)
        self.assertEqual([scene["name"] for scene in self.report()["scenes"]], ["a", "b"])

    def test_the_colour_scheme_and_the_wish_to_hide_addresses_reach_every_run(self):
        flow = self.folder / "flow.json"
        flow.write_text(json.dumps({"name": "click", "steps": [
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 500},
            {"op": "shot", "name": "open"},
            {"op": "click", "at": READ_MORE},
        ]}), encoding="utf-8")
        code, said = self.run_all("--color-scheme", "dark", "--hide-urls", "--flow", flow, LINKS)

        self.assertEqual(code, 0, said)
        self.assertEqual(self.report()["color_scheme"], "dark")
        self.assertEqual(self.pixels("links/gpui/open.png", (20, 20, 21, 21)), b"\x10\x20\x30")
        result = (self.out / "links" / "gpui" / "result.json").read_text(encoding="utf-8")
        self.assertEqual([opened["url"] for opened in json.loads(result)["opened"]], ["https"])
        self.assertNotIn("example.com", result)

    def test_the_font_and_the_ring_of_the_page_reach_every_run(self):
        flow = self.folder / "flow.json"
        # The pager has the focus when it opens. The second stop after it is its close button, an image button.
        flow.write_text(json.dumps({"name": "tab", "steps": [
            {"op": "wait_for", "what": "scene"}, {"op": "wait", "ms": 500},
            *[{"op": "key", "key": "Tab"}] * 2, {"op": "wait", "ms": 300},
            {"op": "shot", "name": "open"}]}), encoding="utf-8")
        half = FIXTURES / "scenes" / "50pct-by-auto.json"
        pictures = []
        for page in [[], ["--font", "Courier New,24", "--button-ring", "6,#ff0000,1"]]:
            code, said = self.run_all("--flow", flow, *page, half, PAGER)
            self.assertEqual(code, 0, said)
            with Image.open(self.out / PAGER.stem / "gpui" / "open.png") as picture:
                counted = picture.convert("RGB").getcolors(1 << 24)
            red = sum(count for count, colour in counted if colour == (255, 0, 0))
            pictures.append((self.pixels("50pct-by-auto/gpui/open.png"), red))

        (text, red), (other_text, other_red) = pictures
        self.assertNotEqual(text, other_text, "the scene names no font, so it takes the one around it")
        self.assertEqual(red, 0)
        self.assertGreater(other_red, 100)
        report = self.report()
        self.assertEqual((report["font"], report["button_ring"]), ("Courier New,24", "6,#ff0000,1"))

    def test_a_run_that_takes_too_long_is_ended(self):
        code, said = self.run_all("--timeout", 1, MODAL)

        self.assertEqual(code, 1, said)
        scene = self.report()["scenes"][0]
        self.assertEqual(scene["exit_code"], None)
        self.assertEqual(scene["error"], "scene_shot did not end within 1 seconds")
        # Windows does not let go of a file that a living program still writes to.
        (self.out / "modal" / "gpui" / "scene_shot.log").unlink()

    @needs_mock_server
    def test_with_a_mock_server_the_whole_sdk_draws_the_same_picture(self):
        tokens = []
        environment = run_all.Mock.environment

        def listened(server):
            values = environment(server)
            tokens.append(values["AIRSHIP_TOKEN"])
            return values

        with mock.patch.object(run_all.Mock, "environment", listened):
            code, said = self.run_all("--mock", "--mock-bin", MOCK_SERVER, MODAL)

        self.assertEqual(code, 0, said)
        self.assertEqual(self.report()["source"], "mock")
        self.assertEqual(self.report()["scenes"][0]["events"], ["displayed", "report", "removed"])
        folder = self.out / "modal" / "gpui"
        result = json.loads((folder / "result.json").read_text(encoding="utf-8"))
        self.assertTrue(result["sent_at_end"]["ok"], result["sent_at_end"])
        requests = [json.loads(line) for line in
                    (folder / "requests.jsonl").read_text(encoding="utf-8").splitlines()]
        reports = [event["type"] for request in requests if request["path"] == "/warp9/"
                   for event in request["body"]]
        self.assertEqual(
            reports, ["enhanced_custom_event", "in_app_display", "in_app_resolution"],
            "what the window's end causes is on record, and nothing is there twice")
        for file in folder.iterdir():
            self.assertNotIn(tokens[0].encode(), file.read_bytes(), file.name)

        with_sdk = self.pixels("modal/gpui/open.png")
        code, said = self.run_all(MODAL)
        self.assertEqual(code, 0, said)
        self.assertEqual(with_sdk, self.pixels("modal/gpui/open.png"))

    @needs_mock_server
    def test_with_a_mock_server_an_embedded_scene_is_in_the_middle_of_its_place(self):
        code, said = self.run_all("--mock", "--mock-bin", MOCK_SERVER, EMBEDDED,
                                  "--embedded", f"{EMBEDDED_ID},400x300")

        self.assertEqual(code, 0, said)
        folder = self.out / EMBEDDED.stem / "gpui"
        tree = json.loads((folder / "tree-open.json").read_text(encoding="utf-8"))
        page = next(node for node in tree["nodes"] if node["kind"] == "container")
        self.assertEqual([page[side] for side in "xywh"], [2, 52, 396, 196],
                         "the scene without its border of 2 pixels")
        result = json.loads((folder / "result.json").read_text(encoding="utf-8"))
        self.assertEqual(result["embedded"], {"id": EMBEDDED_ID, "width": 400, "height": 300})

    def test_a_place_for_embedded_scenes_goes_with_the_mock_only(self):
        code, said = self.run_all(EMBEDDED, "--embedded", f"{EMBEDDED_ID},400x300")

        self.assertEqual(code, 2)
        self.assertIn("--embedded goes with --mock", said)

    @needs_mock_server
    def test_with_a_mock_server_no_other_server_is_asked(self):
        asked = []

        class Stranger(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                asked.append(self.path)
                self.send_error(404)

            def log_message(self, *_said):
                pass

        address = f"http://127.0.0.1:{self.server_with(Stranger).server_port}/red.png"
        scene = self.folder / "foreign.json"
        scene.write_text(json.dumps(modal_with_image(address)), encoding="utf-8")

        code, said = self.run_all("--mock", "--mock-bin", MOCK_SERVER, scene)

        self.assertEqual(asked, [])
        self.assertEqual(code, 1, "the SDK shows no message whose picture is missing: " + said)
        folder = self.out / "foreign" / "gpui"
        result = json.loads((folder / "result.json").read_text(encoding="utf-8"))
        self.assertIn(address, {it["url"] for it in result["fetched"]})
        self.assertEqual({it["ok"] for it in result["fetched"]}, {False})

    @needs_mock_server
    def test_with_a_mock_server_the_picture_waits_for_the_images_too(self):
        class SlowImages(http.server.BaseHTTPRequestHandler):
            """Hands every request on to the mock server, those for images 3 seconds late.

            The mock server names its own address in its answers. It becomes the address of this
            one, because scene_shot asks nobody else.
            """

            def do_GET(self):
                if self.path.startswith("/images/"):
                    time.sleep(3)
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                mock_server = http.client.HTTPConnection(self.server.behind, timeout=30)
                mock_server.request(self.command, self.path, body or None, dict(self.headers))
                answer = mock_server.getresponse()
                body = answer.read().replace(self.server.behind.encode(),
                                             self.headers["Host"].encode())
                mock_server.close()
                self.send_response(answer.status)
                for name, value in answer.getheaders():
                    if name.lower() not in ("content-length", "transfer-encoding", "connection"):
                        self.send_header(name, value)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            do_POST = do_PUT = do_GET

            def log_message(self, *_said):
                pass

        slow = self.server_with(SlowImages)
        site = f"http://127.0.0.1:{slow.server_port}"
        scene = self.folder / "slow-image.json"
        scene.write_text(json.dumps(modal_with_image(f"{site}/images/harbor.png")),
                         encoding="utf-8")
        running = run_all.Running()
        self.addCleanup(running.stop_all)
        server = run_all.Mock(running, MOCK_SERVER, 0, scene, self.folder / "requests.jsonl",
                              self.folder / "mock.log")
        self.addCleanup(server.stop)
        environment = server.environment()
        slow.behind = environment["AIRSHIP_SITE"].removeprefix("http://")

        scene_shot = (os.environ.get("SCENE_SHOT_BIN")
                      or run_all.built("airship-gpui", "--example", "scene_shot"))
        done = subprocess.run(
            [scene_shot, "--mock", site, "--flow", str(HERE / "scene-flow.json"),
             "--out", str(self.out)],
            env={**os.environ, **environment, "AIRSHIP_SITE": site}, capture_output=True,
            text=True, encoding="utf-8", timeout=90)

        self.assertEqual(done.returncode, 0, done.stderr)
        with Image.open(self.out / "open.png") as picture:
            colours = {colour for _, colour in picture.convert("RGB").getcolors(1 << 24)}
        self.assertIn((0xf2, 0xc1, 0x4e), colours, "the sun in the image that took 3 seconds")

    def red_with_a_picture_for(self, address, *arguments):
        """How many pixels are red when the picture at an address with nobody behind it is given."""
        scene = self.folder / "no-image.json"
        scene.write_text(json.dumps(modal_with_image(NOBODY)), encoding="utf-8")
        red = self.folder / "red.png"
        Image.new("RGB", (64, 64), (255, 0, 0)).save(red)
        given = ["--picture", f"{address}={red}"] if address else []
        code, said = self.run_all(scene, *given, *arguments)
        folder = self.out / "no-image" / "gpui"
        self.assertTrue((folder / "result.json").exists(), said)
        result = json.loads((folder / "result.json").read_text(encoding="utf-8"))
        with Image.open(folder / "open.png") as picture:
            seen = {colour: count for count, colour in picture.convert("RGB").getcolors(1 << 24)}
        return seen.get((255, 0, 0), 0), result

    def test_a_picture_from_disk_stands_for_the_address_it_is_given_for_and_no_other(self):
        cache = self.folder / "cache"
        red, result = self.red_with_a_picture_for(NOBODY, "--image-cache", cache)
        self.assertGreater(red, 1000)
        self.assertEqual([(it["url"], it["asked"]) for it in result["pictures"]], [(NOBODY, 1)])
        self.assertEqual([(it["url"], it["ok"], it["from_file"]) for it in result["fetched"]],
                         [(NOBODY, True, True)])
        self.assertEqual(len(self.report()["pictures"]), 1)

        red, result = self.red_with_a_picture_for(None, "--image-cache", cache)
        self.assertEqual(red, 0, "the picture of the run before is not in the cache")
        self.assertEqual((result["pictures"], [it["ok"] for it in result["fetched"]]), ([], [False]))

        red, result = self.red_with_a_picture_for(NOBODY + "?size=2")
        self.assertEqual(red, 0)
        self.assertEqual([it["asked"] for it in result["pictures"]], [0])
        self.assertEqual([it["ok"] for it in result["fetched"]], [False])

    @needs_mock_server
    def test_with_a_mock_server_a_picture_from_disk_reaches_the_sdk(self):
        red, result = self.red_with_a_picture_for(NOBODY, "--mock", "--mock-bin", MOCK_SERVER)
        self.assertGreater(red, 1000)
        self.assertGreater(result["pictures"][0]["asked"], 0)

    @needs_mock_server
    def test_a_flow_calls_the_sdk_as_an_app_does_and_clicks_the_scene_away(self):
        flow = json.loads((HERE / "scene-flow.json").read_text(encoding="utf-8"))
        flow["steps"] = [
            {"op": "create"},
            {"op": "channel.id", "save_as": "channel"},
            {"op": "contact.identify", "id": "user-1"},
            {"op": "channel.tags", "group": "device", "set": ["desktop"]},
            {"op": "iaa.display_delegate", "ready": True},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
            {"op": "event", "name": "show_scene"},
            {"op": "wait_for", "what": "scene", "timeout_ms": 10000},
            {"op": "click", "text": "Dial Modem"},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 5000},
            {"op": "shot", "name": "closed"},
        ]
        file = self.folder / "flow.json"
        file.write_text(json.dumps(flow), encoding="utf-8")

        code, said = self.run_all(
            "--mock", "--mock-bin", MOCK_SERVER, "--flow", file, MODAL)

        self.assertEqual(code, 0, said)
        folder = self.out / "modal" / "gpui"
        result = json.loads((folder / "result.json").read_text(encoding="utf-8"))
        requests = [json.loads(line) for line in
                    (folder / "requests.jsonl").read_text(encoding="utf-8").splitlines()]
        made = next(request["response_body"] for request in requests
                    if request["path"] == "/api/web-channels")
        self.assertEqual(result["saved"], {"channel": made["channel_id"]})
        self.assertEqual(
            [call["callback"] for call in result["delegate_calls"]],
            ["isMessageReadyToDisplay", "messageWillDisplay", "messageFinishedDisplaying"])
        sent = json.dumps([request["body"] for request in requests])
        for value in ["user-1", "desktop", "show_scene"]:
            self.assertIn(value, sent)
        resolution = next(event for request in requests if request["path"] == "/warp9/"
                          for event in request["body"] if event["type"] == "in_app_resolution")
        self.assertEqual(resolution["data"]["resolution"]["type"], "user_dismissed")

    @needs_mock_server
    def test_a_typed_text_is_sent_whole_with_the_form(self):
        flow = json.loads((HERE / "scene-flow.json").read_text(encoding="utf-8"))
        flow["steps"] += [
            {"op": "click", "text": "Continue"},
            {"op": "wait", "ms": 500},
            {"op": "type", "label": "Email", "text": "user@example.com"},
            {"op": "wait", "ms": 2000},
            {"op": "click", "text": "Send"},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 5000},
        ]
        file = self.folder / "flow.json"
        file.write_text(json.dumps(flow), encoding="utf-8")

        code, said = self.run_all("--mock", "--mock-bin", MOCK_SERVER, "--flow", file, SIGN_UP)

        self.assertEqual(code, 0, said)
        requests = [json.loads(line) for line in
                    (self.out / "desktop-scene" / "gpui" / "requests.jsonl")
                    .read_text(encoding="utf-8").splitlines()]
        [form] = [event["data"]["forms"] for request in requests if request["path"] == "/warp9/"
                  for event in request["body"] if event["type"] == "in_app_form_result"]
        self.assertEqual(form["signup"]["children"]["email"]["value"], "user@example.com")

    @needs_mock_server
    def test_every_address_that_the_sdk_opens_is_listed_once(self):
        flow = json.loads((HERE / "scene-flow.json").read_text(encoding="utf-8"))
        flow["steps"] += [
            {"op": "click", "at": READ_MORE},
            {"op": "wait", "ms": 300},
            {"op": "click", "text": "See the offer"},
            {"op": "wait", "ms": 300},
        ]
        file = self.folder / "flow.json"
        file.write_text(json.dumps(flow), encoding="utf-8")
        code, said = self.run_all("--mock", "--mock-bin", MOCK_SERVER, "--flow", file, LINKS)

        self.assertEqual(code, 0, said)
        result = json.loads((self.out / "links" / "gpui" / "result.json")
                            .read_text(encoding="utf-8"))
        self.assertEqual([(opened["url"], opened["target"]) for opened in result["opened"]],
                         [("https://example.com/more?user=user-1", None),
                          ("https://example.com/offer?user=user-1", None)])

    @needs_mock_server
    def test_a_scene_that_the_sdk_cannot_draw_is_told_with_the_reason(self):
        code, said = self.run_all("--mock", "--mock-bin", MOCK_SERVER, WEB_PAGE)

        self.assertEqual(code, 1, said)
        scene = self.report()["scenes"][0]
        self.assertEqual(scene["failed_steps"][0]["op"], "wait_for")
        self.assertIn("cannot be drawn: there is no web view",
                      scene["failed_steps"][0]["error"])
        self.assertEqual(scene["events"], ["not_displayable"])

    def test_a_mock_server_that_does_not_start_is_told_for_its_scene(self):
        # Python stands in for a server here. It does not know --port and ends at once.
        code, said = self.run_all("--mock", "--mock-bin", sys.executable, MODAL)

        self.assertEqual(code, 1, said)
        scene = self.report()["scenes"][0]
        self.assertEqual(scene["exit_code"], None)
        self.assertIn("the mock server did not start", scene["error"])
        self.assertFalse((self.out / "modal" / "gpui" / "scene_shot.log").exists(),
                         "scene_shot has nothing to draw without the server")

    def test_paths_count_from_the_folder_where_the_run_was_started(self):
        def of_the_repository():
            return subprocess.run(["git", "status", "--porcelain"], cwd=REPO, check=True,
                                  capture_output=True, text=True).stdout

        place = self.folder / "elsewhere"
        place.mkdir()
        steps = {"steps": [{"op": "wait_for", "what": "scene"},
                           {"op": "wait_for", "what": "idle"},
                           {"op": "wait", "ms": 500},
                           {"op": "shot", "name": "mine"}]}
        (place / "flow.json").write_text(json.dumps(steps), encoding="utf-8")
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(place)
        Image.new("RGB", (64, 64), (255, 0, 0)).save("red.png")
        Path("red.json").write_text(json.dumps(modal_with_image(NOBODY)), encoding="utf-8")
        before = of_the_repository()

        said = io.StringIO()
        with contextlib.redirect_stderr(said):
            code = run_all.main(["--out", "run", "--flow", "flow.json", "--image-cache", "cache",
                                 "--picture", f"{NOBODY}=red.png", "red.json"])

        self.assertEqual(code, 0, said.getvalue())
        self.assertTrue((place / "run" / "red" / "gpui" / "mine.png").is_file())
        self.assertEqual(of_the_repository(), before)

    def test_a_scene_with_an_error_has_failed_whatever_its_exit_code(self):
        silent = self.folder / "silent.cmd"
        silent.write_text("@exit /b 0\n", encoding="utf-8")

        code, said = self.run_all("--bin", silent, MODAL)

        self.assertEqual(code, 1, said)
        report = self.report()
        self.assertEqual(report["scenes"][0]["exit_code"], 0)
        self.assertEqual(report["scenes"][0]["error"], "scene_shot wrote no result.json")
        self.assertEqual(report["failed"], ["modal"])

    def test_two_scenes_of_one_name_are_refused(self):
        one = self.no_scene("one/scene.json")
        other = self.no_scene("other/scene.json")

        code, said = self.run_all(one, other)

        self.assertEqual(code, 2)
        self.assertIn("would both write to scene/gpui", said)
        self.assertFalse(self.out.exists())

    def test_a_scene_file_that_is_not_there_is_refused(self):
        code, said = self.run_all(MODAL, self.folder / "gone.json")

        self.assertEqual(code, 2)
        self.assertIn("gone.json is not there", said)
        self.assertFalse(self.out.exists())

    def test_an_image_cache_does_not_go_with_the_mock(self):
        code, said = self.run_all("--mock", "--image-cache", self.folder / "cache", MODAL)

        self.assertEqual(code, 2)
        self.assertIn("--image-cache does not go with --mock", said)
        self.assertFalse(self.out.exists())

    def test_the_script_runs_on_its_own(self):
        done = subprocess.run(
            [sys.executable, "-I", str(Path(run_all.__file__)), "--out", str(self.out),
             str(self.folder / "gone.json")],
            capture_output=True, text=True, encoding="utf-8", timeout=60,
        )

        self.assertEqual(done.returncode, 2, done.stderr)
        self.assertIn("gone.json is not there", done.stderr)


# Starts a program that would stay for a minute and says its process id. Python does not stand in
# here: the one from the Microsoft Store starts outside of every job.
PARENT = ["powershell.exe", "-NoProfile", "-Command",
          "$child = Start-Process -PassThru -NoNewWindow -RedirectStandardOutput NUL ping.exe "
          "'-n 60 127.0.0.1'; [Console]::WriteLine($child.Id); "]


@unittest.skipUnless(sys.platform == "win32", "elsewhere nothing but the program itself is ended")
class Ending(unittest.TestCase):
    def setUp(self):
        self.running = run_all.Running()
        self.addCleanup(self.running.stop_all)

    def is_there(self, pid):
        listed = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
                                capture_output=True, text=True, timeout=60)
        return f'"{pid}"' in listed.stdout

    def parent(self, then):
        process = self.running.start([*PARENT[:-1], PARENT[-1] + then],
                                     stdout=subprocess.PIPE, text=True)
        self.addCleanup(process.stdout.close)
        return process, int(process.stdout.readline())

    def test_a_slow_taskkill_does_not_hold_up_the_end(self):
        process, child = self.parent("Start-Sleep 60")
        run = subprocess.run

        def slow(command, **options):
            if command[0] == "taskkill":
                time.sleep(15)
            return run(command, **options)

        begun = time.monotonic()
        with mock.patch.object(run_all.subprocess, "run", slow):
            self.running.stop(process)

        self.assertLess(time.monotonic() - begun, 10)
        self.assertFalse(self.is_there(child))

    def test_what_a_program_left_behind_ends_with_it(self):
        process, child = self.parent("")
        self.assertEqual(process.wait(timeout=30), 0)
        self.assertTrue(self.is_there(child))

        self.running.stop(process)

        self.assertFalse(self.is_there(child))

    def test_nothing_stays_when_the_run_itself_is_ended(self):
        command = [*PARENT[:-1], PARENT[-1] + "Start-Sleep 60"]
        script = (f"import os, sys, time\nsys.path.insert(0, {str(HERE)!r})\nimport run_all\n"
                  f"print(os.getpid(), flush=True)\nrun_all.Running().start({command!r})\n"
                  "time.sleep(60)\n")
        run = subprocess.Popen([sys.executable, "-c", script], stdout=subprocess.PIPE, text=True)
        self.addCleanup(run.wait, 60)
        self.addCleanup(run.stdout.close)
        itself, child = int(run.stdout.readline()), int(run.stdout.readline())
        self.assertTrue(self.is_there(child))

        os.kill(itself, signal.SIGTERM)

        deadline = time.monotonic() + 20
        while self.is_there(child) and time.monotonic() < deadline:
            time.sleep(0.2)
        self.assertFalse(self.is_there(child))

    def test_nothing_stays_when_the_run_is_ended_while_it_starts_a_program(self):
        script = (f"import os, sys\nsys.path.insert(0, {str(HERE)!r})\nimport run_all\n"
                  "start = run_all.subprocess.Popen.__init__\n"
                  "def last_deed(process, *command, **options):\n"
                  "    start(process, *command, **options)\n"
                  "    print(process.pid, flush=True)\n"
                  "    os._exit(0)\n"
                  "run_all.subprocess.Popen.__init__ = last_deed\n"
                  "run_all.Running().start(['ping.exe', '-n', '60', '127.0.0.1'],"
                  " stdout=run_all.subprocess.DEVNULL)\n")
        run = subprocess.Popen([sys.executable, "-c", script], stdout=subprocess.PIPE, text=True)
        self.addCleanup(run.wait, 60)
        self.addCleanup(run.stdout.close)
        child = int(run.stdout.readline())

        deadline = time.monotonic() + 10
        while (stays := self.is_there(child)) and time.monotonic() < deadline:
            time.sleep(0.2)
        if stays:
            os.kill(child, signal.SIGTERM)
        self.assertFalse(stays)


if __name__ == "__main__":
    unittest.main()
