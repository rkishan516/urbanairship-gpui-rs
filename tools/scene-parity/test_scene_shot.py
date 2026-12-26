"""Runs the real scene_shot on scenes of the layout tests and looks at what it wrote.

    python -m unittest discover -s tools/scene-parity -p "test_scene_shot.py"

Each test opens a small window at the bottom right of the screen for a few seconds. The
window does not take the keyboard and the pointer is not moved. SCENE_SHOT_BIN names a built
scene_shot to use. Without it the example is built with cargo first, into CARGO_TARGET_DIR.
"""

import contextlib
import ctypes
import http.server
import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
SCENES = REPO / "crates" / "airship-layout" / "tests" / "fixtures" / "scenes"
MODAL = SCENES / "modal.json"
# A link, a button with an address, and another background in the dark.
LINKS = HERE / "testdata" / "links.json"
# The middle of its link, which has no rectangle in the tree.
READ_MORE = [240, 112]
# A message that is a web page, which a window without a web view cannot draw.
WEB_PAGE = SCENES.parent / "messages" / "html-sized-airship.json"
# Two pages, an indicator with two dots, and a close button with an icon.
PAGER = SCENES.parent / "messages" / "modal-pager-accessibility-actions.json"
STAGE = (0x1F, 0x23, 0x29)

_binary = None


def binary():
    global _binary
    if _binary is None:
        _binary = os.environ.get("SCENE_SHOT_BIN") or build()
    return _binary


def build():
    built = subprocess.run(
        ["cargo", "build", "-j", "4", "-p", "airship-gpui", "--example", "scene_shot",
         "--message-format=json"],
        cwd=REPO, capture_output=True, text=True, encoding="utf-8", timeout=1800,
    )
    if built.returncode != 0:
        raise RuntimeError("scene_shot does not build:\n" + built.stderr[-4000:])
    for line in built.stdout.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        target = message.get("target", {})
        if (message.get("reason") == "compiler-artifact" and target.get("name") == "scene_shot"
                and message.get("executable")):
            return message["executable"]
    raise RuntimeError("cargo built no scene_shot executable")


def start(*arguments):
    return subprocess.Popen(
        [binary(), *map(str, arguments)], cwd=REPO, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True, encoding="utf-8",
    )


def finish(process):
    try:
        out, err = process.communicate(timeout=120)
    except subprocess.TimeoutExpired:
        process.kill()
        out, err = process.communicate()
        raise AssertionError("scene_shot did not end:\n" + err[-2000:])
    return process.returncode, out, err


def run(*arguments):
    return finish(start(*arguments))


def colours(picture):
    return {colour for _count, colour in picture.convert("RGB").getcolors(maxcolors=1 << 24)}


def serve_slowly(body, hold):
    """A server on a free local port that answers every GET with `body` when `hold` returns."""
    class Slow(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            hold()
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_arguments):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Slow)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def modal_with_image(url):
    return {
        "source": "app-defined", "name": "slow image", "display_type": "modal",
        "display": {
            "template": "media_header_body", "background_color": "#ffffff",
            "heading": {"text": "Slow image", "color": "#000000", "size": 20},
            "media": {"url": url, "type": "image", "description": "A red square"},
            "buttons": [{"id": "ok", "label": {"text": "OK", "color": "#ffffff"},
                         "background_color": "#0000ff", "behavior": "dismiss"}],
        },
    }


def pages_that_turn(seconds):
    """A layout with pages that differ only in their words and turn by themselves."""
    white, black = ({"default": {"type": "hex", "hex": colour, "alpha": 1}}
                    for colour in ("#FFFFFF", "#000000"))
    pages = [{
        "identifier": f"page-{index}",
        "automated_actions": [{"identifier": f"turn-{index}", "delay": seconds,
                               "behaviors": ["pager_next_or_first"]}],
        "view": {"type": "label", "text": f"Harbour {index}", "text_appearance": {
            "font_size": 16, "color": black, "alignment": "start", "font_families": ["Arial"]}},
    } for index in range(60)]
    placement = {"size": {"width": 300, "height": 200}, "background_color": white,
                 "position": {"horizontal": "center", "vertical": "center"}}
    return {
        "version": 1, "presentation": {"type": "modal", "default_placement": placement},
        "view": {"type": "pager_controller", "identifier": "pages",
                 "view": {"type": "pager", "items": pages}},
    }


def layout(presentation, placement):
    """A layout with nothing in it."""
    return {
        "version": 1, "presentation": {"type": presentation, "default_placement": placement},
        "view": {"type": "container", "items": []},
    }


def score_between_pixels():
    """Five cells of 31 by 31 whose left edges lie half a pixel off. The corners have a radius of
    6 in the middle of the line, and of 7 at its outside."""
    def colour(hex_code):
        return {"default": {"type": "hex", "hex": hex_code, "alpha": 1}}

    def cell(fill, line):
        return {"shapes": [{"type": "rectangle", "color": colour(fill), "border": {
                    "stroke_width": 2, "stroke_color": colour(line), "radius": 6}}],
                "text_appearance": {"font_size": 14, "color": colour("#000000")}}

    scene = layout("modal", {
        "size": {"width": 400, "height": 200}, "background_color": colour("#FFFFFF")})
    scene["view"]["items"] = [{
        "position": {"horizontal": "center", "vertical": "top"},
        "size": {"width": 380, "height": 31},
        "view": {"type": "score", "identifier": "rate", "style": {
            "type": "number_range", "start": 1, "end": 5, "spacing": 4,
            "bindings": {"selected": cell("#3060C0", "#C06030"),
                         "unselected": cell("#E0F0D0", "#C06030")}}},
    }]
    return scene


def until(holds, seconds=75):
    deadline = time.monotonic() + seconds
    while not holds():
        if time.monotonic() > deadline:
            raise AssertionError(f"it did not happen within {seconds} s")
        time.sleep(0.05)


def windows_of(process):
    """The handles of the visible windows of a program, from the top down."""
    user32, found = ctypes.windll.user32, []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
    def each(window, _unused):
        owner = ctypes.c_ulong()
        user32.GetWindowThreadProcessId(ctypes.c_void_p(window), ctypes.byref(owner))
        if owner.value == process.pid and user32.IsWindowVisible(ctypes.c_void_p(window)):
            found.append(window)
        return True

    user32.EnumWindows(each, None)
    return found


@contextlib.contextmanager
def suspended(process):
    """The program stands still, and its window answers nothing."""
    ntdll, handle = ctypes.windll.ntdll, ctypes.c_void_p(int(process._handle))
    ntdll.NtSuspendProcess(handle)
    try:
        yield
    finally:
        ntdll.NtResumeProcess(handle)


class SceneShot(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="scene-shot-test-")
        self.addCleanup(folder.cleanup)
        self.out = Path(folder.name)

    def result(self, out=None):
        return json.loads(((out or self.out) / "result.json").read_text(encoding="utf-8"))

    def flow(self, *steps, name="flow.json"):
        path = self.out / name
        path.write_text(json.dumps({"name": "test", "steps": list(steps)}), encoding="utf-8")
        return path

    def pixel(self, shot, at):
        with Image.open(self.out / "run" / f"{shot}.png") as picture:
            return picture.convert("RGB").getpixel(at)

    def test_a_modal_is_drawn_at_the_size_of_the_viewport(self):
        code, _out, err = run("--scene", MODAL, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        with Image.open(self.out / "run" / "open.png") as picture:
            self.assertEqual(picture.size, (480, 640))
            seen = colours(picture)
            self.assertGreater(len(seen), 1, "the picture is one flat colour")
            self.assertEqual(picture.convert("RGB").getpixel((2, 2)), STAGE,
                             "the colour behind the scene")
            self.assertIn((0, 255, 0), seen, "the green border of this modal")
        result = self.result(self.out / "run")
        self.assertEqual(result["runner"], "gpui-window")
        self.assertEqual([step["op"] for step in result["steps"]][-1], "shot")
        self.assertTrue(all(step["ok"] for step in result["steps"]), result["steps"])
        self.assertEqual(result["scale"]["picture"], 1)

    def test_a_picture_of_a_scene_that_shows_nothing_fails(self):
        scene = self.out / "empty.json"
        whole_window = {"size": {"width": "100%", "height": "100%"}}
        scene.write_text(json.dumps(layout("modal", whole_window)), encoding="utf-8")

        code, _out, err = run("--scene", scene, "--out", self.out / "run")

        self.assertEqual(code, 1, err)
        shot = self.result(self.out / "run")["shots"][0]
        self.assertIn("nothing of it is on show", shot["error"])
        self.assertEqual(err.strip(), f"scene_shot: step 4 (shot open): {shot['error']}")
        self.assertEqual((shot["png"], shot["tree"]), ("open.png", "tree-open.json"))

    def test_the_start_of_the_script_that_reads_the_tree_is_no_part_of_a_shot(self):
        slow = self.out / "slow.ps1"
        slow.write_text("Start-Sleep -Seconds 27\n"
                        f"& '{HERE / 'uia_tree.ps1'}' -ProcessId $args[1] -Anchor $args[3] "
                        "-TimeoutMs $args[5]\nexit $LASTEXITCODE\n", encoding="utf-8")

        code, _out, err = run("--scene", MODAL, "--uia-helper", slow, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        steps = self.result(self.out / "run")["steps"]
        self.assertLess(steps[-1]["ms"], 20000,
                        "the scene goes on between the picture and the tree")

    @unittest.skipUnless(sys.platform == "win32", "the script is for Windows")
    def test_a_program_that_is_killed_leaves_no_script_behind(self):
        script = (HERE / "uia_tree.ps1").read_text(encoding="utf-8")
        *before, loop = script.rstrip().splitlines()
        self.assertIn("ReadLine", loop)
        hangs = self.out / "hangs.ps1"
        hangs.write_text("\n".join([
            *before, f"Set-Content '{self.out / 'pid'}.new' $PID",
            f"Move-Item '{self.out / 'pid'}.new' '{self.out / 'pid'}'", "Start-Sleep -Seconds 600",
        ]), encoding="utf-8")
        process = start("--scene", MODAL, "--uia-helper", hangs, "--out", self.out / "run")
        try:
            deadline = time.monotonic() + 75
            while not (self.out / "pid").exists() and time.monotonic() < deadline:
                time.sleep(0.05)
        finally:
            process.kill()
            begun = time.monotonic()
            # It returns when the last program that writes into the pipes has ended.
            closes = threading.Thread(target=process.communicate, daemon=True)
            closes.start()
            closes.join(10)
            is_left = closes.is_alive()
            if is_left:
                subprocess.run(["taskkill", "/F", "/PID", (self.out / "pid").read_text().strip()],
                               capture_output=True)
                closes.join(10)
        self.assertFalse(is_left, f"still there after {time.monotonic() - begun:.0f} s")

    def test_a_picture_after_the_scene_has_gone_is_no_failure(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene", "required": True},
            {"op": "click", "text": "Dial Modem"},
            {"op": "wait_for", "what": "no_scene"},
            {"op": "shot", "name": "gone"},
        )

        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 0, err + json.dumps(self.result(self.out / "run")["steps"]))

    @unittest.skipUnless(sys.platform == "win32", "the script is for Windows")
    def test_another_window_that_does_not_answer_does_not_hold_up_the_tree(self):
        photo = io.BytesIO()
        Image.new("RGB", (64, 64), (255, 0, 0)).save(photo, "PNG")
        other_hangs = threading.Event()
        server = serve_slowly(photo.getvalue(), lambda: other_hangs.wait(90))
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.addCleanup(other_hangs.set)
        scene = self.out / "slow-image.json"
        address = f"http://127.0.0.1:{server.server_port}/red.png"
        scene.write_text(json.dumps(modal_with_image(address)), encoding="utf-8")
        flow = self.flow({"op": "wait_for", "what": "scene", "required": True},
                         {"op": "wait_for", "what": "idle", "timeout_ms": 90000},
                         {"op": "shot", "name": "open"})
        waits = self.flow({"op": "wait", "ms": 600000}, name="waits.json")

        process = start("--scene", scene, "--flow", flow, "--out", self.out / "run")
        self.addCleanup(process.kill)
        until(lambda: windows_of(process))
        # Windows puts the later window above the first, so a search from the top meets it first.
        other = start("--scene", MODAL, "--flow", waits, "--out", self.out / "other")
        self.addCleanup(other.communicate)
        self.addCleanup(other.kill)
        until(lambda: windows_of(other))
        with suspended(other):
            other_hangs.set()
            code, _out, err = finish(process)

        steps = self.result(self.out / "run")["steps"]
        self.assertEqual(code, 0, err + json.dumps(steps))
        self.assertLess(steps[-1]["ms"], 8000, steps[-1])

    def test_a_tree_of_a_later_moment_than_its_picture_says_so(self):
        flow = self.flow(
            {"op": "wait", "ms": 700},
            *({"op": "shot", "name": f"page-{index}"} for index in range(4)),
        )
        for name, seconds, still in (("turns", 0.1, False), ("rests", 600, True)):
            with self.subTest(name=name):
                scene, out = self.out / f"{name}.json", self.out / name
                scene.write_text(json.dumps(pages_that_turn(seconds)), encoding="utf-8")

                code, _said, err = run("--scene", scene, "--flow", flow, "--out", out)

                self.assertEqual(code, 0, err)
                steps = [it for it in self.result(out)["steps"] if it["op"] == "shot"]
                trees = [json.loads((out / f"tree-page-{index}.json").read_text(encoding="utf-8"))
                         for index in range(4)]
                self.assertEqual([it.get("same_moment") for it in trees], [still] * 4)
                self.assertEqual(["window changed" in (it.get("note") or "") for it in steps],
                                 [not still] * 4)

    def test_the_picture_waits_for_the_images_of_the_scene(self):
        red = io.BytesIO()
        Image.new("RGB", (64, 64), (255, 0, 0)).save(red, "PNG")
        server = serve_slowly(red.getvalue(), lambda: time.sleep(3))
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        scene = self.out / "slow-image.json"
        address = f"http://127.0.0.1:{server.server_port}/red.png"
        scene.write_text(json.dumps(modal_with_image(address)), encoding="utf-8")

        code, _out, err = run("--scene", scene, "--out", self.out / "run")

        result = self.result(self.out / "run")
        self.assertEqual(code, 0, err + json.dumps(result["steps"], indent=1))
        self.assertEqual([(fetch["url"], fetch["ok"]) for fetch in result["fetched"]],
                         [(address, True)])
        with Image.open(self.out / "run" / "open.png") as picture:
            red = sum(count for count, colour in picture.convert("RGB").getcolors(1 << 24)
                      if colour == (255, 0, 0))
        self.assertGreater(red, 1000, "the image, which took 3 seconds to come")

    def test_the_tree_places_the_parts_of_the_scene(self):
        code, _out, err = run("--scene", MODAL, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        tree = json.loads((self.out / "run" / "tree-open.json").read_text(encoding="utf-8"))
        self.assertEqual(tree["viewport"], {"w": 480, "h": 640})
        button = next(node for node in tree["nodes"]
                      if node["kind"] == "button" and node["text"] == "Dial Modem")
        # 75% by 60% of the viewport, centred, with the button along its lower edge.
        self.assertTrue(60 <= button["x"] <= 70 and button["x"] + button["w"] <= 420, button)
        self.assertTrue(400 <= button["y"] and button["y"] + button["h"] <= 512, button)
        title = next(node for node in tree["nodes"]
                     if node["kind"] == "label" and node["text"] == "World Wide Web")
        self.assertLess(title["y"], button["y"])
        self.assertEqual(title["color"], "#00ff00ff", "the colour its letters were painted in")
        self.assertIsNone(title["font_size"], "nothing measures the size of a letter")
        self.assertIsNotNone(title["declared"]["font_size"])

    def test_what_the_tree_cannot_name_is_not_reported_as_missing(self):
        code, _out, err = run("--scene", PAGER, "--out", self.out / "run")
        self.assertEqual(code, 0, err)
        ours = self.out / "run" / "tree-open.json"
        tree = json.loads(ours.read_text(encoding="utf-8"))
        # The same picture in the words of the web reference tool.
        nodes = list(tree["nodes"])
        nodes.append({"kind": "pager", "text": None, "x": 24, "y": 128, "w": 432, "h": 384})
        nodes.append({"kind": "icon", "text": None, "x": 422, "y": 142, "w": 20, "h": 20})
        nodes.append({"kind": "indicator", "text": None, "x": 229, "y": 496, "w": 22, "h": 8})
        theirs = self.out / "reference.json"
        theirs.write_text(json.dumps({"viewport": tree["viewport"], "nodes": nodes}),
                          encoding="utf-8")

        def compared():
            done = subprocess.run(
                [sys.executable, "-I", str(HERE / "treediff.py"), str(theirs), str(ours)],
                capture_output=True, timeout=60,
            )
            return done.returncode, json.loads(done.stdout)

        code, report = compared()
        self.assertEqual(code, 0, json.dumps(report, indent=1))
        self.assertEqual([node["kind"] for node in report["left_out"]],
                         ["pager", "icon", "indicator"])

        # The indicator itself is not listed, but each of its dots is a box of its own.
        dot = next(node for node in nodes if node["kind"] == "container" and node["w"] < 20)
        nodes.append({**dot, "x": dot["x"] + 40})
        theirs.write_text(json.dumps({"viewport": tree["viewport"], "nodes": nodes}),
                          encoding="utf-8")
        code, report = compared()
        self.assertEqual(code, 1, json.dumps(report, indent=1))
        self.assertEqual([node["x"] for node in report["only_reference"]], [dot["x"] + 40])

    def test_a_border_is_part_of_the_node_it_runs_around(self):
        code, _out, err = run("--scene", MODAL, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        tree = json.loads((self.out / "run" / "tree-open.json").read_text(encoding="utf-8"))
        at_the_modal = [node for node in tree["nodes"]
                        if (node["x"], node["y"], node["w"], node["h"]) == (60, 128, 360, 384)]
        self.assertEqual([(node["kind"], node["background"]) for node in at_the_modal],
                         [("container", "#000000ff")],
                         "the black modal, and no node for its green border")

    def test_the_tree_sees_boxes_that_lie_between_pixels(self):
        scene = self.out / "score.json"
        scene.write_text(json.dumps(score_between_pixels()), encoding="utf-8")

        code, _out, err = run("--scene", scene, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        tree = json.loads((self.out / "run" / "tree-open.json").read_text(encoding="utf-8"))
        cells = [node for node in tree["nodes"] if node["text"] in tuple("12345")]
        self.assertEqual([node["text"] for node in cells], list("12345"), tree["nodes"])
        for at, cell in enumerate(cells):
            with self.subTest(cell=cell["text"]):
                self.assertAlmostEqual(cell["x"], 154.5 + at * 35, delta=0.5)
                self.assertAlmostEqual(cell["w"], 31, delta=0.01)
                self.assertAlmostEqual(cell["h"], 31, delta=0.01)
                self.assertEqual(cell["background"], "#e0f0d0ff")
                for corner in cell["radius"]:
                    self.assertAlmostEqual(corner, 7, delta=0.1)

    def test_the_tree_keeps_text_that_is_not_ascii(self):
        code, _out, err = run("--scene", MODAL, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        tree = json.loads((self.out / "run" / "tree-open.json").read_text(encoding="utf-8"))
        texts = [node["text"] for node in tree["nodes"] if node["text"]]
        # This paragraph of the scene has an en dash in it.
        paragraph = next((node for node in tree["nodes"]
                          if "1993\u20134" in (node["text"] or "")), None)
        self.assertIsNotNone(paragraph, texts)
        self.assertEqual(paragraph["declared"]["color"], "#00ff00ff")
        self.assertEqual(paragraph["declared"]["font_size"], 16)

    def test_the_viewport_can_have_another_size(self):
        code, _out, err = run("--scene", MODAL, "--out", self.out / "run", "--viewport", "360x500",
                              "--background", "#804020")

        self.assertEqual(code, 0, err)
        with Image.open(self.out / "run" / "open.png") as picture:
            self.assertEqual(picture.size, (360, 500))
            self.assertEqual(picture.convert("RGB").getpixel((2, 2)), (0x80, 0x40, 0x20))
        tree = json.loads((self.out / "run" / "tree-open.json").read_text(encoding="utf-8"))
        self.assertEqual(tree["viewport"], {"w": 360, "h": 500})

    def test_a_scene_for_a_place_in_the_app_has_the_window_as_its_place(self):
        # This scene asks for the whole width of its place and for 200 pixels of its height. It is
        # in the middle of the place, from 220 to 420.
        scene = SCENES / "pager-100pct-by-200pt.json"
        code, _out, err = run("--scene", scene, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        with Image.open(self.out / "run" / "open.png") as picture:
            picture = picture.convert("RGB")
        self.assertNotEqual(picture.getpixel((470, 320)), STAGE, "it ends before the right edge")
        self.assertEqual(picture.getpixel((240, 215)), STAGE, "it begins above its place")
        self.assertNotEqual(picture.getpixel((10, 225)), STAGE, "it begins below its place")
        self.assertNotEqual(picture.getpixel((10, 415)), STAGE, "it is lower than 200 pixels")
        self.assertEqual(picture.getpixel((240, 425)), STAGE, "it is higher than 200 pixels")

    def test_a_click_on_the_button_closes_the_scene(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene", "timeout_ms": 10000},
            {"op": "wait", "ms": 800},
            {"op": "click", "text": "Dial Modem"},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 5000},
            {"op": "wait", "ms": 800},
            {"op": "shot", "name": "closed"},
        )
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        result = self.result(self.out / "run")
        self.assertEqual(code, 0, err + json.dumps(result["steps"], indent=1))
        with Image.open(self.out / "run" / "closed.png") as picture:
            self.assertEqual(colours(picture), {STAGE}, "only the colour behind the scene is left")
        events = [event["event"] for event in result["scene_events"]]
        self.assertEqual(events[0], "displayed")
        self.assertEqual(events[-1], "dismissed")

    def test_escape_closes_the_scene(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 800},
            {"op": "key", "key": "Escape"},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 5000},
        )
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        result = self.result(self.out / "run")
        self.assertEqual(code, 0, err + json.dumps(result["steps"], indent=1))

    def test_a_click_at_a_point_presses_what_is_there(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 800},
            {"op": "click", "at": [240, 300]},
            {"op": "wait", "ms": 800},
            {"op": "wait_for", "what": "scene", "timeout_ms": 0},
            # The middle of the button.
            {"op": "click", "at": [240, 488]},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 5000},
        )
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 0, err)

    def test_a_drag_turns_the_page_and_one_with_a_shape_turns_it_back(self):
        first, second = (0xE6, 0x39, 0x46), (0x45, 0x7B, 0x9D)
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 500},
            {"op": "shot", "name": "before"},
            {"op": "drag", "from": [400, 320], "to": [80, 320], "hold_ms": 100},
            {"op": "wait", "ms": 1000},
            {"op": "shot", "name": "after"},
            {"op": "drag", "points": [[80, 320, 40], [240, 330, 60], [400, 320, 60]]},
            {"op": "wait", "ms": 1000},
            {"op": "shot", "name": "back"},
        )
        scene = SCENES / "pager-100pct-by-200pt.json"
        code, _out, err = run("--scene", scene, "--flow", flow, "--out", self.out / "run")

        result = self.result(self.out / "run")
        self.assertEqual(code, 0, err + json.dumps(result["steps"], indent=1))
        self.assertEqual([self.pixel(shot, (20, 320)) for shot in ("before", "after", "back")],
                         [first, second, first])
        straight, shaped = (step["ms"] for step in result["steps"] if step["op"] == "drag")
        self.assertGreaterEqual(straight, 20 * 20 + 100, "20 moves, one every 20 ms, and a rest")
        self.assertGreaterEqual(shaped, 40 + 60 + 60)

    def test_the_wheel_moves_what_scrolls_by_the_amount_that_a_browser_would(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 800},
            {"op": "shot", "name": "before"},
            {"op": "wheel", "at": [240, 300], "dy": 100},
            {"op": "shot", "name": "down"},
            {"op": "wheel", "at": [240, 300], "dy": -40},
            {"op": "shot", "name": "up"},
            {"op": "wheel", "at": [10, 10]},
            {"op": "shot", "name": "beside"},
        )
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        tops = []
        for shot in ("before", "down", "up", "beside"):
            tree = json.loads((self.out / "run" / f"tree-{shot}.json").read_text(encoding="utf-8"))
            tops += [node["y"] for node in tree["nodes"]
                     if (node["text"] or "").startswith("The World Wide Web (WWW)")]
        self.assertEqual([top - tops[0] for top in tops], [0, -100, -60, -60])

    def test_the_scene_is_drawn_in_the_colour_scheme_that_is_asked_for(self):
        for scheme, background in (("light", (255, 255, 255)), ("dark", (0x10, 0x20, 0x30))):
            code, _out, err = run("--scene", LINKS, "--color-scheme", scheme,
                                  "--out", self.out / "run")

            self.assertEqual(code, 0, err)
            self.assertEqual(self.pixel("open", (20, 20)), background, scheme)
            self.assertEqual(self.result(self.out / "run")["color_scheme"], scheme)

    def test_an_address_that_a_scene_opens_is_listed(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 500},
            {"op": "click", "at": READ_MORE},
        )
        code, _out, err = run("--scene", LINKS, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        (opened,) = self.result(self.out / "run")["opened"]
        self.assertGreaterEqual(opened.pop("t_ms"), 500, "since the run began")
        self.assertEqual(opened, {"url": "https://example.com/more?user=user-1", "target": None})

    def test_an_address_that_is_hidden_is_nowhere_in_the_result(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait", "ms": 500},
            {"op": "click", "at": READ_MORE},
            {"op": "click", "text": "See the offer"},
        )
        code, _out, err = run("--scene", LINKS, "--flow", flow, "--hide-urls",
                              "--out", self.out / "run")

        self.assertEqual(code, 0, err)
        result = self.result(self.out / "run")
        self.assertEqual([opened["url"] for opened in result["opened"]], ["https"])
        self.assertIn("run_actions", [event["event"] for event in result["scene_events"]])
        self.assertNotIn("example.com", json.dumps(result))

    def test_a_step_that_fails_is_reported_and_the_run_goes_on(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "click", "text": "No such button"},
            {"op": "create"},
            {"op": "shot", "name": "after"},
        )
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 1, err)
        steps = self.result(self.out / "run")["steps"]
        self.assertEqual([step["ok"] for step in steps], [True, False, True, True])
        self.assertIn("No such button", steps[1]["error"])
        self.assertTrue(steps[2]["skipped"], "a scene file is drawn without the SDK")
        self.assertTrue((self.out / "run" / "after.png").exists())

    def test_a_required_step_that_fails_stops_the_run(self):
        flow = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 300, "required": True},
            {"op": "shot", "name": "never"},
        )
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 1, err)
        result = self.result(self.out / "run")
        self.assertEqual([step["ok"] for step in result["steps"]], [True, False])
        self.assertIn("still on screen", result["steps"][1]["error"])
        self.assertIn("step 1", result["stopped"])
        self.assertFalse((self.out / "run" / "never.png").exists())

    def test_a_scene_that_cannot_be_drawn_ends_the_run_without_a_picture(self):
        code, _out, err = run("--scene", WEB_PAGE, "--out", self.out / "run")

        self.assertEqual(code, 1, err)
        result = self.result(self.out / "run")
        self.assertEqual([(step["op"], step["ok"]) for step in result["steps"]],
                         [("wait_for", False)])
        self.assertIn("cannot be drawn", result["steps"][0]["error"])
        self.assertIn("step 0", result["stopped"])
        self.assertEqual(list((self.out / "run").glob("*.png")), [],
                         "a picture of the empty window would pass for a picture of the scene")

    def test_an_unknown_op_stops_the_run_before_it_starts(self):
        flow = self.flow({"op": "wait", "ms": 10}, {"op": "fly", "to": "the moon"})
        code, _out, err = run("--scene", MODAL, "--flow", flow, "--out", self.out / "run")

        self.assertEqual(code, 2)
        self.assertIn('unknown op "fly"', err)
        self.assertFalse((self.out / "run" / "result.json").exists())

    def test_a_file_that_is_no_scene_is_refused(self):
        not_a_scene = self.out / "nothing.json"
        not_a_scene.write_text('{"name": "nothing"}', encoding="utf-8")
        code, _out, err = run("--scene", not_a_scene, "--out", self.out / "run")

        self.assertEqual(code, 2)
        self.assertIn("display_type", err)

    def test_a_run_first_removes_what_an_earlier_run_wrote_and_nothing_else(self):
        not_a_scene = self.out / "nothing.json"
        not_a_scene.write_text('{"name": "nothing"}', encoding="utf-8")
        not_a_flow = self.flow({"op": "fly"})
        stops_early = self.flow(
            {"op": "wait_for", "what": "scene"},
            {"op": "wait_for", "what": "no_scene", "timeout_ms": 300, "required": True},
            {"op": "shot", "name": "open"},
            name="early.json",
        )
        written = {"open.png", "tree-open.json", "no-tree.png", "result.json"}
        others = {"scene.json", "harbor.png", "scene_shot.log", "pictures"}
        for name, exit_code, left, arguments in (
            ("scene", 2, set(), ("--scene", not_a_scene)),
            ("flow", 2, set(), ("--scene", MODAL, "--flow", not_a_flow)),
            ("step", 1, {"result.json"}, ("--scene", MODAL, "--flow", stops_early)),
        ):
            with self.subTest(refused=name):
                out = self.out / f"run-{name}"
                (out / "pictures").mkdir(parents=True)
                for file in (written | others) - {"pictures"}:
                    (out / file).write_text("earlier", encoding="utf-8")
                (out / "result.json").write_text(
                    '{"shots": [{"name": "open"}, {"name": "no-tree"}, {"name": "../nothing"}]}',
                    encoding="utf-8")

                code, _out, err = run(*arguments, "--out", out)

                self.assertEqual(code, exit_code, err)
                self.assertEqual({file.name for file in out.iterdir()}, others | left)

    def test_two_at_once_draw_what_each_draws_alone(self):
        banner = SCENES / "banner.json"
        alone = {}
        for scene in (MODAL, banner):
            code, _out, err = run("--scene", scene, "--out", self.out / f"alone-{scene.stem}")
            self.assertEqual(code, 0, err)
            with Image.open(self.out / f"alone-{scene.stem}" / "open.png") as picture:
                alone[scene.stem] = picture.convert("RGB").tobytes()
        self.assertNotEqual(alone["modal"], alone["banner"])

        both = [start("--scene", scene, "--out", self.out / f"both-{scene.stem}")
                for scene in (MODAL, banner)]
        for process, scene in zip(both, (MODAL, banner)):
            code, _out, err = finish(process)
            self.assertEqual(code, 0, err)
            with Image.open(self.out / f"both-{scene.stem}" / "open.png") as picture:
                self.assertEqual(picture.convert("RGB").tobytes(), alone[scene.stem],
                                 f"{scene.stem} differs when another window is open")
            trees = [json.loads((self.out / f"{run}-{scene.stem}" / "tree-open.json")
                                .read_text(encoding="utf-8"))["nodes"] for run in ("alone", "both")]
            self.assertEqual(trees[0], trees[1])


if __name__ == "__main__":
    unittest.main()
