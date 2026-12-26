"""Draws many scenes with scene_shot, a few windows at a time.

    python tools/scene-parity/run_all.py --out DIR SCENE...

SCENE is a scene file, or a folder whose .json files are meant. Each scene gets
DIR/<name>/gpui/ with the pictures, the trees and the result.json of scene_shot, where <name> is
the name of the file without .json. DIR also gets run_all.json, which says how each run went,
and the contact sheets sheet-1.png, sheet-2.png and so on, which show every picture.

With --mock each scene is served by a mock server of its own, and the whole SDK draws it.

The exit code is 0 when every run ended with 0 and without an error, 1 when one did not, when a
picture shows nothing, or when a picture and its tree are not of one moment, and 2 when nothing ran.
"""

import argparse
import ctypes
import json
import os
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from ctypes import wintypes
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
GAP = 8
CAPTION = 40
PAPER = (245, 245, 245)
INK = (30, 30, 30)
WARNING = (170, 0, 20)
# What the mock server prints when it has started, and the value of the flow that each is.
BANNER = {"url": "AIRSHIP_SITE", "app key": "AIRSHIP_APP_KEY", "app token": "AIRSHIP_TOKEN"}
MOCK_START_SECONDS = 30


class Refusal(Exception):
    """A reason why a run, or all of them, cannot go on."""


def scenes_of(paths):
    """The scene files that the paths stand for, each with the name of its folder of results."""
    files = []
    for path in map(Path, paths):
        if path.is_dir():
            inside = sorted(path.glob("*.json"))
            if not inside:
                raise Refusal(f"{path} holds no .json file")
            files.extend(inside)
        elif path.is_file():
            files.append(path)
        else:
            raise Refusal(f"{path} is not there")
    named = {}
    for file in files:
        other = named.setdefault(file.stem.lower(), file)
        if other is not file:
            raise Refusal(
                f"{other} and {file} would both write to {file.stem}/gpui. "
                "Run them with an --out of their own"
            )
    return [(file.stem, file.resolve()) for file in files]


def built(package, *target):
    """Builds a binary of this repository with cargo and says where it is."""
    name = target[-1] if target else package
    done = subprocess.run(
        ["cargo", "build", "-j", "4", "-p", package, *target, "--message-format=json"],
        cwd=REPO, capture_output=True, text=True, encoding="utf-8",
    )
    if done.returncode != 0:
        raise Refusal(f"{name} does not build:\n{done.stderr[-4000:]}")
    for line in done.stdout.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if (message.get("reason") == "compiler-artifact" and message.get("executable")
                and message.get("target", {}).get("name") == name):
            return message["executable"]
    raise Refusal(f"cargo built no {name}")


class StartupInfo(ctypes.Structure):
    """STARTUPINFOEXW of Windows."""

    _fields_ = [("size", wintypes.DWORD), ("names", wintypes.LPWSTR * 3),
                ("places", wintypes.DWORD * 7), ("flags", wintypes.DWORD),
                ("show_window", wintypes.WORD), ("reserved_size", wintypes.WORD),
                ("reserved", ctypes.c_void_p), ("streams", wintypes.HANDLE * 3),
                ("attributes", ctypes.c_void_p)]


class ProcessInformation(ctypes.Structure):
    """PROCESS_INFORMATION of Windows."""

    _fields_ = [("process", ctypes.c_void_p), ("thread", ctypes.c_void_p),
                ("process_id", wintypes.DWORD), ("thread_id", wintypes.DWORD)]


class ProcessInJob(subprocess.Popen):
    """A program that is in a job from its first moment. `Popen` can only add it to one later, and
    a program whose starter is ended before that stays for ever."""

    JOB_LIST = 0x2000D
    USE_STREAMS = 0x100
    UNICODE_ENVIRONMENT, EXTENDED_STARTUP_INFO = 0x400, 0x80000

    def __init__(self, job, command, **options):
        self.job = job
        super().__init__(command, **options)

    def _execute_child(self, args, executable, preexec_fn, close_fds, pass_fds, cwd, env,
                       startupinfo, creationflags, shell, *pipes_and_rest):
        """What `Popen` does on Windows, with the job named to `CreateProcessW`."""
        pipes = [int(pipe) for pipe in pipes_and_rest[:6]]
        read_by_it, _, _, written_by_it, _, errors_of_it = pipes
        kernel, done = self.job.kernel, self.job.done
        size = ctypes.c_size_t()
        kernel.InitializeProcThreadAttributeList(None, 1, 0, ctypes.byref(size))
        attributes = ctypes.create_string_buffer(size.value)
        jobs = (wintypes.HANDLE * 1)(self.job.handle)
        started = ProcessInformation()
        startup = StartupInfo(size=ctypes.sizeof(StartupInfo),
                              attributes=ctypes.addressof(attributes))
        if -1 not in (read_by_it, written_by_it, errors_of_it):
            startup.flags = self.USE_STREAMS
            startup.streams[:] = [read_by_it, written_by_it, errors_of_it]
        block = env and ctypes.create_unicode_buffer(
            "".join(f"{name}={value}\0" for name, value in env.items()))
        line = args if isinstance(args, str) else subprocess.list2cmdline(args)
        try:
            done(kernel.InitializeProcThreadAttributeList(attributes, 1, 0, ctypes.byref(size)))
            done(kernel.UpdateProcThreadAttribute(
                attributes, 0, ctypes.c_size_t(self.JOB_LIST), jobs,
                ctypes.c_size_t(ctypes.sizeof(jobs)), None, None))
            done(kernel.CreateProcessW(
                executable, ctypes.create_unicode_buffer(line), None, None, bool(startup.flags),
                creationflags | self.UNICODE_ENVIRONMENT | self.EXTENDED_STARTUP_INFO, block,
                cwd and os.fspath(cwd), ctypes.byref(startup), ctypes.byref(started)))
        finally:
            self._close_pipe_fds(*pipes_and_rest[:6])
        self._child_created = True
        self._handle = subprocess.Handle(started.process)
        self.pid = started.process_id
        kernel.CloseHandle(wintypes.HANDLE(started.thread))


class Job:
    """A job of Windows: a program and all that it starts, also what outlives it. Windows ends them
    when this process ends, whatever ends it."""

    KILL_ON_JOB_CLOSE = 0x2000
    BASIC_ACCOUNTING, EXTENDED_LIMITS = 1, 9

    class Limits(ctypes.Structure):
        _fields_ = [("times", ctypes.c_int64 * 2), ("flags", wintypes.DWORD),
                    ("sizes", ctypes.c_size_t * 2), ("processes", wintypes.DWORD),
                    ("affinity", ctypes.c_size_t), ("classes", wintypes.DWORD * 2),
                    ("io", ctypes.c_uint64 * 6), ("memory", ctypes.c_size_t * 4)]

    class Accounting(ctypes.Structure):
        _fields_ = [("times", ctypes.c_int64 * 4), ("faults", wintypes.DWORD),
                    ("total", wintypes.DWORD), ("active", wintypes.DWORD),
                    ("terminated", wintypes.DWORD)]

    def __init__(self):
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.kernel.CreateJobObjectW.restype = wintypes.HANDLE
        self.handle = wintypes.HANDLE(self.done(self.kernel.CreateJobObjectW(None, None)))
        limits = self.Limits(flags=self.KILL_ON_JOB_CLOSE)
        self.done(self.kernel.SetInformationJobObject(
            self.handle, self.EXTENDED_LIMITS, ctypes.byref(limits), ctypes.sizeof(limits)))

    @staticmethod
    def done(answer):
        if not answer:
            raise ctypes.WinError(ctypes.get_last_error())
        return answer

    def start(self, command, **options):
        return ProcessInJob(self, command, **options)

    def end(self, seconds=30):
        """Ends all that is in the job and waits for it, because an ending program still has its
        output files open."""
        self.done(self.kernel.TerminateJobObject(self.handle, 1))
        now, deadline = self.Accounting(), time.monotonic() + seconds
        while True:
            self.done(self.kernel.QueryInformationJobObject(
                self.handle, self.BASIC_ACCOUNTING, ctypes.byref(now), ctypes.sizeof(now), None))
            if now.active == 0 or time.monotonic() > deadline:
                break
            time.sleep(0.02)
        self.kernel.CloseHandle(self.handle)
        if now.active:
            raise Refusal(f"{now.active} programs did not end within {seconds} seconds")


class Running:
    """The programs that this run started and that have not ended."""

    def __init__(self):
        self.lock = threading.Lock()
        self.jobs = {}
        self.is_over = False

    def start(self, command, **options):
        with self.lock:
            if self.is_over:
                raise Refusal("the run was stopped")
            job = Job() if sys.platform == "win32" else None
            process = job.start(command, **options) if job else subprocess.Popen(command, **options)
            self.jobs[process] = job
        return process

    def stop(self, process):
        """Ends a program, and on Windows all that it started, also when it has ended itself."""
        with self.lock:
            job = self.jobs.pop(process, None)
        if job:
            job.end()
        elif process.poll() is None:
            process.kill()
        process.wait()

    def stop_all(self):
        """Ends what still runs. Nothing starts after this."""
        with self.lock:
            self.is_over = True
            left = list(self.jobs)
        for process in left:
            self.stop(process)


class Mock:
    """One mock server that serves one scene. Its token goes to scene_shot and nowhere else."""

    def __init__(self, running, binary, port, scene, record, log):
        self.running = running
        self.values = {}
        self.has_started = threading.Event()
        self.said_before = []
        self.process = running.start(
            [binary, "--port", str(port), "--scene", str(scene), "--record", str(record)],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8",
            errors="replace",
        )
        self.reader = threading.Thread(target=self.read, args=(log,), daemon=True)
        self.reader.start()

    def read(self, log):
        """Keeps what the server prints once it has started, which is a line for each request."""
        with open(log, "w", encoding="utf-8", newline="\n") as kept, self.process.stdout as said:
            for line in said:
                if self.has_started.is_set():
                    kept.write(line.replace(self.values["AIRSHIP_TOKEN"], "<token>"))
                    kept.flush()
                    continue
                key, _, value = line.partition("  ")
                if key in BANNER:
                    self.values[BANNER[key]] = value.strip()
                    if len(self.values) == len(BANNER):
                        self.has_started.set()
                else:
                    self.said_before.append(line.strip())

    def environment(self):
        """What the flow needs to reach this server. Waits until the server has said it."""
        deadline = time.monotonic() + MOCK_START_SECONDS
        while not self.has_started.wait(0.05):
            if self.process.poll() is not None:
                self.reader.join(timeout=5)
                why = self.said_before[0] if self.said_before else "it ended without a word"
                raise Refusal(f"the mock server did not start: {why}")
            if time.monotonic() > deadline:
                raise Refusal(f"the mock server did not start in {MOCK_START_SECONDS} seconds")
        return dict(self.values)

    def stop(self):
        self.running.stop(self.process)
        self.reader.join(timeout=5)


def run_scene(name, scene, options, binaries, running, port):
    """Draws one scene. The answer is its entry in run_all.json."""
    out = Path(options.out) / name / "gpui"
    out.mkdir(parents=True, exist_ok=True)
    # What an earlier run left here would pass for what this run wrote.
    for earlier in [*out.glob("*.png"), *out.glob("tree-*.json"), out / "result.json",
                    out / "requests.jsonl"]:
        earlier.unlink(missing_ok=True)
    entry = {"name": name, "scene": str(scene), "out": f"{name}/gpui", "exit_code": None,
             "seconds": 0, "shots": [], "failed_steps": [], "events": [], "error": None}
    command = [binaries["scene_shot"], "--out", str(out), "--viewport", options.viewport,
               "--background", options.background, "--color-scheme", options.color_scheme,
               "--uia-helper", str(HERE / "uia_tree.ps1")]
    if options.hide_urls:
        command.append("--hide-urls")
    for picture in options.picture:
        command += ["--picture", picture]
    for flag, value in (("--font", options.font), ("--button-ring", options.button_ring)):
        if value:
            command += [flag, value]
    environment = dict(os.environ)
    mock = None
    begun = time.monotonic()
    try:
        if options.mock:
            mock = Mock(running, binaries["mock"], port, scene, out / "requests.jsonl",
                        out / "mock.log")
            values = mock.environment()
            environment.update(values)
            command += ["--mock", values["AIRSHIP_SITE"], "--styles-from", str(scene),
                        "--flow", str(options.flow or HERE / "scene-flow.json")]
            if options.embedded:
                command += ["--embedded", options.embedded]
        else:
            command += ["--scene", str(scene)]
            if options.flow:
                command += ["--flow", str(options.flow)]
            if options.image_cache:
                command += ["--image-cache", str(options.image_cache)]
        with open(out / "scene_shot.log", "w", encoding="utf-8", newline="\n") as log:
            process = running.start(command, cwd=REPO, env=environment, stdout=log,
                                    stderr=subprocess.STDOUT)
            try:
                entry["exit_code"] = process.wait(timeout=options.timeout)
            except subprocess.TimeoutExpired:
                entry["error"] = f"scene_shot did not end within {options.timeout} seconds"
            finally:
                running.stop(process)
    except (Refusal, OSError) as trouble:
        entry["error"] = str(trouble)
    finally:
        if mock:
            mock.stop()
    entry["seconds"] = round(time.monotonic() - begun, 1)
    read_result(entry, out)
    return entry


def read_result(entry, out):
    """Adds what scene_shot wrote down about its run."""
    try:
        result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        if entry["error"] is None:
            log = out / "scene_shot.log"
            said = log.read_text(encoding="utf-8", errors="replace").strip() if log.exists() else ""
            entry["error"] = said.splitlines()[0] if said else "scene_shot wrote no result.json"
        return
    for shot in result.get("shots", []):
        told = {"name": shot["name"], "png": None, "tree": None,
                "tree_nodes": shot.get("tree_nodes", 0), "flat": None, "same_moment": None,
                "error": shot.get("error")}
        if shot.get("png"):
            told["png"] = f"{entry['out']}/{shot['png']}"
            with Image.open(out / shot["png"]) as picture:
                told["flat"] = picture.convert("RGB").getcolors(maxcolors=1) is not None
        if shot.get("tree"):
            told["tree"] = f"{entry['out']}/{shot['tree']}"
            tree = json.loads((out / shot["tree"]).read_text(encoding="utf-8"))
            told["same_moment"] = tree.get("same_moment")
        entry["shots"].append(told)
    entry["failed_steps"] = [
        {"index": step["index"], "op": step["op"], "error": step.get("error")}
        for step in result.get("steps", []) if not step.get("ok")
    ]
    entry["events"] = [event["event"] for event in result.get("scene_events", [])]


def letters(size):
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def wrapped(draw, text, font, width):
    lines, line = [], ""
    for word in text.split():
        longer = f"{line} {word}".strip()
        if line and draw.textlength(longer, font=font) > width:
            lines.append(line)
            line = word
        else:
            line = longer
    return lines + [line] if line else lines


def tiles_of(entries):
    """One tile for each picture, and one for each scene that has none."""
    tiles = []
    for entry in entries:
        trouble = entry["error"] or "; ".join(
            f"step {step['index']} ({step['op']}): {step['error']}"
            for step in entry["failed_steps"]
        )
        pictures = [shot for shot in entry["shots"] if shot["png"]]
        for shot in pictures:
            said = trouble or ("one flat colour" if shot["flat"] else
                               "the tree is of another moment" if shot["same_moment"] is False
                               else "")
            tiles.append((f"{entry['name']} / {shot['name']}", said, shot["png"]))
        if not pictures:
            tiles.append((entry["name"], trouble or "no picture was taken", None))
    return tiles


def sheets_of(entries, out, columns, rows, tile):
    """Writes the contact sheets and says how they are named."""
    tiles = tiles_of(entries)
    width, height = tile
    name_font, note_font = letters(15), letters(12)
    names = []
    for first in range(0, len(tiles), columns * rows):
        on_this = tiles[first:first + columns * rows]
        used_rows = -(-len(on_this) // columns)
        sheet = Image.new(
            "RGB",
            (GAP + columns * (width + GAP), GAP + used_rows * (CAPTION + height + GAP)), PAPER,
        )
        draw = ImageDraw.Draw(sheet)
        for index, (title, said, png) in enumerate(on_this):
            x = GAP + (index % columns) * (width + GAP)
            y = GAP + (index // columns) * (CAPTION + height + GAP)
            draw.text((x, y), title, fill=INK, font=name_font)
            note = wrapped(draw, said, note_font, width - 24)
            if png:
                if note:
                    draw.text((x, y + 20), note[0], fill=WARNING, font=note_font)
                with Image.open(out / png) as picture:
                    shown = picture.convert("RGB").crop((0, 0, width, height))
                sheet.paste(shown, (x, y + CAPTION))
            else:
                draw.rectangle((x, y + CAPTION, x + width - 1, y + CAPTION + height - 1),
                               outline=WARNING)
                draw.multiline_text((x + 12, y + CAPTION + 12), "\n".join(note), fill=WARNING,
                                    font=note_font, spacing=4)
        name = f"sheet-{len(names) + 1}.png"
        sheet.save(out / name)
        names.append(name)
    return names


def size_of(text, what):
    left, _, right = text.partition("x")
    if not (left.isdigit() and right.isdigit() and int(left) > 0 and int(right) > 0):
        raise Refusal(f"{what} {text} is not a size, for example 480x640")
    return int(left), int(right)


def arguments(argv):
    parser = argparse.ArgumentParser(
        prog="run_all.py", allow_abbrev=False,
        description="Draws many scenes with scene_shot, a few windows at a time.",
    )
    parser.add_argument("scenes", nargs="+", metavar="SCENE",
                        help="a scene file, or a folder whose .json files are meant")
    parser.add_argument("--out", required=True, metavar="DIR",
                        help="each scene gets DIR/<name>/gpui/")
    parser.add_argument("--jobs", type=int, default=4, metavar="N",
                        help="how many windows are open at a time (4)")
    parser.add_argument("--color-scheme", choices=("light", "dark"), default="light")
    parser.add_argument("--hide-urls", action="store_true",
                        help="write only the scheme of an address into result.json")
    parser.add_argument("--viewport", default="480x640", metavar="WxH")
    parser.add_argument("--background", default="#1f2329", metavar="RGB")
    parser.add_argument("--font", metavar="FAMILY,SIZE",
                        help="the font around the scene, as the body of a page sets it")
    parser.add_argument("--button-ring", metavar="WIDTH,RGB,OFFSET",
                        help="the focus ring of buttons, as outline and outline-offset of a page")
    parser.add_argument("--flow", metavar="FILE",
                        help="the steps of every run (with --mock: scene-flow.json)")
    parser.add_argument("--image-cache", metavar="DIR",
                        help="keep downloaded images here and use them again (not with --mock)")
    parser.add_argument("--picture", action="append", default=[], metavar="URL=FILE",
                        help="answer this address with the picture in FILE (may be repeated)")
    parser.add_argument("--mock", action="store_true",
                        help="serve each scene from a mock server and draw it with the SDK")
    parser.add_argument("--embedded", metavar="ID,WxH",
                        help="with --mock: a place of this size in the top left corner of every "
                             "window, where the SDK shows the embedded scenes of this embedded id")
    parser.add_argument("--base-port", type=int, default=0, metavar="N",
                        help="the port of the first mock server, the next scene gets the next "
                             "port (0: each takes a free one)")
    parser.add_argument("--bin", metavar="FILE",
                        help="a built scene_shot (SCENE_SHOT_BIN, else cargo builds it)")
    parser.add_argument("--mock-bin", metavar="FILE",
                        help="a built airship-mock-server (else cargo builds it)")
    parser.add_argument("--timeout", type=int, default=180, metavar="SECONDS",
                        help="how long one scene may take (180)")
    parser.add_argument("--sheet", default="3x2", metavar="CxR",
                        help="how many pictures a contact sheet holds, columns x rows (3x2)")
    return parser.parse_args(argv)


def resolve_paths(options):
    """Makes the paths absolute, because scene_shot runs in the folder of the repository."""
    for name in ("out", "flow", "image_cache", "bin", "mock_bin"):
        if getattr(options, name):
            setattr(options, name, str(Path(getattr(options, name)).resolve()))
    pictures = [picture.rpartition("=") for picture in options.picture]
    options.picture = [
        f"{address}={Path(file).resolve()}" if address and file else f"{address}{equals}{file}"
        for address, equals, file in pictures
    ]


def main(argv=None):
    try:
        options = arguments(argv)
    except SystemExit as stop:
        return 2 if stop.code else 0
    resolve_paths(options)

    running = Running()
    try:
        scenes = scenes_of(options.scenes)
        tile = size_of(options.viewport, "--viewport")
        columns, rows = size_of(options.sheet, "--sheet")
        if options.jobs < 1:
            raise Refusal(f"--jobs {options.jobs} is not a number of windows")
        if options.mock and options.image_cache:
            raise Refusal("--image-cache does not go with --mock, where the SDK loads the images")
        if options.embedded and not options.mock:
            raise Refusal("--embedded goes with --mock, else the window is the place")
        scene_shot = options.bin or os.environ.get("SCENE_SHOT_BIN")
        scene_shot = scene_shot and str(Path(scene_shot).resolve())
        for file in filter(None, (options.flow, scene_shot, options.mock_bin)):
            if not Path(file).is_file():
                raise Refusal(f"{file} is not there")
        binaries = {"scene_shot": scene_shot or built("airship-gpui", "--example", "scene_shot")}
        if options.mock:
            binaries["mock"] = options.mock_bin or built("airship-mock-server")
        out = Path(options.out)
        out.mkdir(parents=True, exist_ok=True)

        def numbered(index_and_scene):
            index, (name, scene) = index_and_scene
            port = options.base_port + index if options.base_port else 0
            return run_scene(name, scene, options, binaries, running, port)

        pool = ThreadPoolExecutor(max_workers=options.jobs)
        try:
            entries = list(pool.map(numbered, enumerate(scenes)))
        finally:
            running.stop_all()
            pool.shutdown(wait=True, cancel_futures=True)
    except Refusal as refusal:
        print(f"run_all: {refusal}", file=sys.stderr)
        return 2

    failed = [entry["name"] for entry in entries if entry["exit_code"] != 0 or entry["error"]]
    flat = [entry["name"] for entry in entries if any(shot["flat"] for shot in entry["shots"])]
    # A flow may take a picture after the scene has gone. That one is flat, and its tree is empty.
    unseen = [entry["name"] for entry in entries
              if any(shot["flat"] and shot["tree_nodes"] for shot in entry["shots"])]
    moved = {entry["name"]: names for entry in entries
             if (names := [shot["name"] for shot in entry["shots"]
                           if shot["same_moment"] is False])}
    report = {
        "out": str(out),
        "source": "mock" if options.mock else "scene",
        "color_scheme": options.color_scheme,
        "viewport": {"w": tile[0], "h": tile[1]},
        "background": options.background,
        "font": options.font,
        "button_ring": options.button_ring,
        # Each scene's result.json has the addresses, as --hide-urls allows.
        "pictures": [picture.rpartition("=")[2] for picture in options.picture],
        "jobs": options.jobs,
        "scenes": entries,
        "failed": failed,
        "flat": flat,
        "moved": list(moved),
        "sheets": sheets_of(entries, out, columns, rows, tile),
    }
    (out / "run_all.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n"
    )
    for entry in entries:
        for step in entry["failed_steps"]:
            print(f"run_all: {entry['name']}: step {step['index']} ({step['op']}): {step['error']}",
                  file=sys.stderr)
        if entry["error"]:
            print(f"run_all: {entry['name']}: {entry['error']}", file=sys.stderr)
    print(f"run_all: {len(entries) - len(failed)} of {len(entries)} scenes ran to the end"
          + (f", not: {', '.join(failed)}" if failed else "")
          + (f"; nothing to see in: {', '.join(unseen)}" if unseen else "")
          + ("; picture and tree are not of one moment in: "
             + ", ".join(f"{name} ({', '.join(shots)})" for name, shots in moved.items())
             if moved else ""), file=sys.stderr)
    return 1 if failed or unseen or moved else 0


if __name__ == "__main__":
    sys.exit(main())
