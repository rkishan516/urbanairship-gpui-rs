"""What compare.py says about two pictures of one scene.

    python -m unittest discover -s tools/scene-parity -p "test_compare.py"
"""

import contextlib
import io
import itertools
import json
import random
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

import compare

HERE = Path(__file__).resolve().parent
STAGE = (0x1F, 0x23, 0x29)
WHITE = (255, 255, 255)
SIZE = (120, 80)


def picture(*blocks, size=SIZE):
    """A dark stage with a white card on it, and then each block as (x, y, w, h, colour)."""
    made = Image.new("RGB", size, STAGE)
    made.paste(WHITE, (20, 10, 100, 70))
    for x, y, w, h, colour in blocks:
        made.paste(colour, (x, y, x + w, y + h))
    return made


def tree(*nodes):
    return {
        "viewport": {"w": SIZE[0], "h": SIZE[1]},
        "nodes": [
            {"path": str(index), "kind": kind, "text": "text", "x": x, "y": y, "w": w, "h": h,
             "visible": visible}
            for index, (kind, x, y, w, h, visible) in enumerate(nodes)
        ],
    }


class Pictures(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="compare-test-")
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.out = self.folder / "out"
        self.seen = {}

    def tearDown(self):
        """No picture that a test drew is above a limit when it is held against itself."""
        for (content, *trees), size in self.seen.items():
            path = self.save("itself.png", Image.frombytes("RGB", size, content))
            options = []
            for name, tree in zip(("reference", "candidate"), trees):
                if tree:
                    self.folder.joinpath(f"{name}.json").write_text(tree, encoding="utf-8")
                    options += [f"--{name}-tree", self.folder / f"{name}.json",
                                "--max-other-share", 0]
            with self.subTest(itself=options):
                _code, report, err = self.run_on(
                    path, path, *(options and [*options, "--max-ink-distance", 0]),
                    "--max-share", 0)
                known = [it for it in report["above"] if "are in neither picture" not in it]
                self.assertEqual(known, [], err)

    def save(self, name, content):
        path = self.folder / name
        if isinstance(content, Image.Image):
            content.save(path)
        else:
            path.write_text(json.dumps(content), encoding="utf-8")
        return path

    def run_on(self, reference, candidate, *options):
        """The exit code, the report that was written, and standard error."""
        err = io.StringIO()
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
            code = compare.main(
                [str(reference), str(candidate), "--out", str(self.out), *map(str, options)]
            )
        written = self.out / "compare.json"
        report = json.loads(written.read_text(encoding="utf-8")) if written.exists() else None
        return code, report, err.getvalue()

    def stored(self, name):
        with Image.open(self.out / name) as picture:
            return picture.convert("RGB")

    def compare(self, reference, candidate, *options):
        trees = [
            Path(options[at + 1]).read_text(encoding="utf-8")
            for at, option in enumerate(options[:-1])
            if option in ("--reference-tree", "--candidate-tree") and Path(options[at + 1]).is_file()
        ]
        for picture in (reference, candidate):
            if isinstance(picture, Image.Image):
                self.seen[(picture.convert("RGB").tobytes(), *trees)] = picture.size
        return self.run_on(
            self.save("reference.png", reference), self.save("candidate.png", candidate), *options
        )

    def test_two_pictures_that_are_the_same_do_not_differ(self):
        code, report, _err = self.compare(picture(), picture(), "--max-share", "0")

        self.assertEqual(code, 0)
        self.assertEqual(report["verdict"], "within")
        self.assertEqual(
            report["size"], {"reference": [120, 80], "candidate": [120, 80], "same": True}
        )
        self.assertEqual((report["pixels"], report["differing"], report["share"]), (9600, 0, 0))
        self.assertEqual((report["mean"], report["max"]), (0, 0))
        self.assertEqual(report["clusters"], [])

    def test_a_block_of_another_colour_is_counted_and_found(self):
        changed = picture((30, 20, 20, 10, (255, 215, 255)))

        code, report, _err = self.compare(picture(), changed)

        self.assertEqual(report["differing"], 200)
        self.assertEqual(report["share"], round(200 / 9600, 6))
        self.assertEqual((report["mean"], report["max"]), (40, 40))
        self.assertEqual(
            report["clusters"],
            [{"x": 30, "y": 20, "w": 20, "h": 10, "pixels": 200, "mean": 40, "max": 40}],
        )
        self.assertEqual(report["clusters_total"], 1)

    def test_a_picture_of_one_flat_colour_cannot_be_compared(self):
        blank = Image.new("RGB", SIZE, STAGE)

        for name, reference, candidate, side in (
            ("both", blank, blank, "reference and candidate"),
            ("reference", blank, picture(), "reference"),
            ("candidate", picture(), blank, "candidate"),
        ):
            for limits in ((), ("--max-share", "1")):
                with self.subTest(name=name, limits=limits):
                    code, report, err = self.compare(reference, candidate, *limits)

                    self.assertEqual(code, 2)
                    self.assertEqual(report["verdict"], "not compared")
                    self.assertIn(
                        f"not compared: nothing is drawn in the {side}, which has one flat colour",
                        err,
                    )

    def test_a_tree_of_a_later_moment_than_its_picture_cannot_be_compared(self):
        still, moved = {**tree(), "same_moment": True}, {**tree(), "same_moment": False}
        for reference, candidate, code, sides in (
            (still, still, 0, None),
            (still, moved, 2, "candidate"),
            (moved, still, 2, "reference"),
            (moved, moved, 2, "reference and the candidate"),
        ):
            with self.subTest(sides=sides):
                got, report, err = self.compare(
                    picture(), picture(), "--reference-tree", self.save("a.json", reference),
                    "--candidate-tree", self.save("b.json", candidate), "--max-other-share", "1")

                self.assertEqual(got, code)
                if sides:
                    self.assertEqual(report["verdict"], "not compared")
                    self.assertIn(f"not compared: the window changed between the picture and the "
                                  f"tree of the {sides}", err)

    def test_without_a_limit_nothing_is_judged(self):
        code, report, _err = self.compare(picture(), picture((30, 20, 20, 10, (0, 0, 0))))

        self.assertEqual(code, 0)
        self.assertEqual(report["verdict"], "not judged")
        self.assertEqual(report["above"], [])

    def test_more_than_the_limit_is_exit_code_1(self):
        changed = picture((30, 20, 20, 10, (0, 0, 0)))

        code, report, err = self.compare(picture(), changed, "--max-share", "0.02")
        self.assertEqual(code, 1)
        self.assertEqual(report["verdict"], "above")
        self.assertEqual(report["above"], ["share 0.020833 is above 0.02"])
        self.assertIn("share 0.020833 is above 0.02", err)

        code, report, _err = self.compare(picture(), changed, "--max-share", "0.021")
        self.assertEqual(code, 0)
        self.assertEqual(report["verdict"], "within")

    def test_a_pixel_differs_when_a_channel_is_further_off_than_the_tolerance(self):
        changed = picture((30, 20, 20, 10, (255, 252, 254)))

        self.assertEqual(self.compare(picture(), changed, "--tolerance", "3")[1]["differing"], 0)
        self.assertEqual(self.compare(picture(), changed, "--tolerance", "2")[1]["differing"], 200)
        self.assertEqual(self.compare(picture(), changed)[1]["tolerance"], 8)
        self.assertEqual(self.compare(picture(), changed)[1]["differing"], 0)

    def test_mean_and_max_are_those_of_the_pixels_that_differ(self):
        within_the_tolerance = (30, 40, 10, 10, (250, 255, 255))
        changed = picture(
            (30, 20, 10, 10, (255, 255, 215)), (40, 20, 10, 10, (175, 255, 255)),
            within_the_tolerance,
        )

        _code, report, _err = self.compare(picture(), changed)

        self.assertEqual((report["differing"], report["mean"], report["max"]), (200, 60, 80))

    def test_differences_far_apart_are_clusters_of_their_own_with_the_largest_first(self):
        changed = picture((24, 14, 4, 4, (0, 0, 0)), (70, 40, 20, 20, (255, 0, 0)))

        _code, report, _err = self.compare(picture(), changed)

        self.assertEqual(report["clusters_total"], 2)
        self.assertEqual(
            report["clusters"],
            [
                {"x": 70, "y": 40, "w": 20, "h": 20, "pixels": 400, "mean": 255, "max": 255},
                {"x": 24, "y": 14, "w": 4, "h": 4, "pixels": 16, "mean": 255, "max": 255},
            ],
        )

    def test_specks_close_to_each_other_are_one_cluster(self):
        specks = [(30 + 3 * step, 20 + 2 * step, 1, 1, (0, 0, 0)) for step in range(10)]

        _code, report, _err = self.compare(picture(), picture(*specks))

        self.assertEqual(
            report["clusters"],
            [{"x": 30, "y": 20, "w": 28, "h": 19, "pixels": 10, "mean": 255, "max": 255}],
        )

    def test_only_the_largest_clusters_are_listed(self):
        changed = picture((24, 14, 4, 4, (0, 0, 0)), (70, 40, 20, 20, (255, 0, 0)))

        _code, report, _err = self.compare(picture(), changed, "--clusters", "1")

        self.assertEqual(report["clusters_total"], 2)
        self.assertEqual([cluster["pixels"] for cluster in report["clusters"]], [400])

    def test_pictures_of_another_size_are_above_any_limit(self):
        wide = picture(size=(130, 80))

        code, report, err = self.compare(picture(), wide)

        self.assertEqual(code, 1)
        self.assertEqual(report["verdict"], "above")
        self.assertEqual(
            report["size"], {"reference": [120, 80], "candidate": [130, 80], "same": False}
        )
        self.assertEqual(report["above"], ["the sizes differ: reference 120x80, candidate 130x80"])
        self.assertIn("the sizes differ", err)
        self.assertEqual((report["pixels"], report["differing"]), (10400, 800))
        self.assertEqual(
            report["clusters"],
            [{"x": 120, "y": 0, "w": 10, "h": 80, "pixels": 800, "mean": 255, "max": 255}],
        )
        self.assertEqual(self.stored("difference.png").size, (130, 80))

    def test_with_a_tree_text_and_the_rest_are_counted_apart(self):
        label = tree(("label", 30, 20, 40, 12, True))
        in_text = (32, 22, 10, 5, (0, 0, 0))
        elsewhere = (70, 50, 10, 10, (0, 0, 0))

        _code, report, _err = self.compare(
            picture(), picture(in_text, elsewhere),
            "--candidate-tree", self.save("candidate-tree.json", label),
        )

        # The rectangle of the label, and 2 pixels around it for letters that reach over.
        text_pixels = 44 * 16
        self.assertEqual(
            report["areas"],
            {
                "from": ["candidate tree"],
                "text": {"pixels": text_pixels, "differing": 50,
                         "share": round(50 / text_pixels, 6), "mean": 255, "max": 255},
                "icons": {"pixels": 0, "differing": 0, "share": 0, "mean": 0, "max": 0},
                "other": {"pixels": 9600 - text_pixels, "differing": 100,
                          "share": round(100 / (9600 - text_pixels), 6), "mean": 255, "max": 255},
            },
        )
        self.assertEqual(
            [(cluster["pixels"], cluster["text_pixels"]) for cluster in report["clusters"]],
            [(100, 0), (50, 50)],
        )

    def test_each_area_has_a_limit_of_its_own(self):
        label = self.save("tree.json", tree(("label", 30, 20, 40, 12, True)))
        word = (32, 22, 10, 5, (0, 0, 0))
        plain = picture(word)
        in_text = picture((*word[:4], (200, 0, 0)))
        elsewhere = picture(word, (70, 50, 10, 10, (0, 0, 0)))
        limits = (
            "--reference-tree", str(label), "--max-text-share", "0.2", "--max-other-share", "0",
        )

        code, report, _err = self.compare(plain, in_text, *limits)
        self.assertEqual((code, report["verdict"]), (0, "within"))

        code, report, _err = self.compare(plain, elsewhere, *limits)
        self.assertEqual((code, report["verdict"]), (1, "above"))
        self.assertEqual(
            report["above"], [f"share of the rest {100 / (9600 - 704):.6f} is above 0.0"]
        )

        code, report, _err = self.compare(
            plain, in_text, "--reference-tree", str(label), "--max-text-share", "0.05"
        )
        self.assertEqual((code, report["verdict"]), (1, "above"))
        self.assertEqual(report["above"], [f"share of the text {50 / 704:.6f} is above 0.05"])

    def test_text_areas_are_the_shown_text_nodes_of_both_trees(self):
        reference = tree(("label", 30, 20, 40, 12, True), ("container", 20, 10, 80, 60, True))
        candidate = tree(("label", 30, 50, 40, 12, True), ("label", 0, 0, 20, 8, False),
                         ("image", 60, 12, 20, 6, True))

        _code, report, _err = self.compare(
            picture(), picture(),
            "--reference-tree", self.save("reference-tree.json", reference),
            "--candidate-tree", self.save("candidate-tree.json", candidate),
        )

        self.assertEqual(report["areas"]["from"], ["reference tree", "candidate tree"])
        self.assertEqual(report["areas"]["text"]["pixels"], 2 * 44 * 16)

    def letters(self, ink, fill=WHITE, frame=None):
        """The picture of a node of 40x12 at (30, 20), with strokes of one colour as its text."""
        strokes = [(36 + 6 * step, 24, 2, 5, ink) for step in range(4)] if ink else []
        return picture((30, 20, 40, 12, frame or fill), (31, 21, 38, 10, fill), *strokes)

    def test_the_letters_of_a_box_are_its_text_area_and_its_fill_is_not(self):
        whole = 44 * 16
        # Four strokes of 2x5, 6 pixels apart, with 2 pixels around them.
        strokes = 24 * 9
        kinds = {
            "label": whole, "button": strokes, "input": strokes, "dropdown": strokes,
            "container": 0, "image": 0, "icon": 0, "pager": 0, "indicator": 0, "toggle": 0,
            "checkbox": 0, "radio": 0, "video": 0, "web": 0, "shade": 0, "other": 0,
        }
        shown = self.letters((0, 0, 0), fill=(0, 85, 204))
        empty = self.letters(None, fill=(0, 85, 204))
        for kind, pixels in kinds.items():
            one = self.save("tree.json", tree((kind, 30, 20, 40, 12, True)))
            for name, pair in (("both", (shown, shown)), ("one", (empty, shown))):
                with self.subTest(kind=kind, letters=name):
                    _code, report, _err = self.compare(*pair, "--reference-tree", one)

                    self.assertEqual(report["areas"]["text"]["pixels"], pixels)

    def test_another_fill_of_a_button_is_above_the_limit_of_the_rest(self):
        for kind in ("button", "input", "dropdown"):
            for ink in (WHITE, None):
                with self.subTest(kind=kind, ink=ink):
                    shown = self.save("tree.json", tree((kind, 30, 20, 40, 12, True)))

                    code, report, err = self.compare(
                        self.letters(ink, fill=(0, 85, 204)), self.letters(ink, fill=(255, 0, 0)),
                        "--reference-tree", shown, "--max-other-share", "0.01",
                    )

                    self.assertEqual((code, report["verdict"]), (1, "above"))
                    self.assertIn("share of the rest", err)

    def test_a_box_without_a_flat_fill_has_no_text_area(self):
        shown = self.save("tree.json", tree(("button", 30, 40, 40, 12, True)))
        photo = picture(*[(step, 32, 1, 28, (step, 0, 0)) for step in range(SIZE[0])])

        _code, report, _err = self.compare(photo, photo, "--reference-tree", shown)

        self.assertEqual(report["areas"]["text"]["pixels"], 0)

    def test_a_text_in_another_colour_is_above_the_limit_of_the_ink(self):
        shown = self.save("tree.json", tree(("label", 30, 20, 40, 12, True)))
        limits = ("--reference-tree", shown, "--max-other-share", "0", "--max-ink-distance", "32")
        dark, red, near = (26, 26, 26), (255, 0, 0), (26, 40, 26)

        code, report, _err = self.compare(self.letters(dark), self.letters(near), *limits)
        self.assertEqual((code, report["verdict"]), (0, "within"))

        code, report, err = self.compare(self.letters(dark), self.letters(red), *limits)
        self.assertEqual((code, report["verdict"]), (1, "above"))
        word = {"x": 34, "y": 22, "w": 24, "h": 9, "elsewhere": 0,
                "reference": "#1a1a1a", "candidate": "#ff0000", "distance": 229}
        self.assertEqual(
            report["ink"]["texts"],
            [{"kind": "label", "text": "text", "x": 30, "y": 20, "w": 40, "h": 12,
              "words_in": "both", "letters": {"off": 0, "elsewhere": 0},
              "words": {"count": 1, "worst_elsewhere": word, "worst_distance": word},
              "reference": "#1a1a1a", "candidate": "#ff0000", "distance": 229}],
        )
        self.assertIn('the ink of label "text" is 229 off (#1a1a1a, #ff0000)', err)

    def test_the_coloured_edges_of_letters_are_not_their_ink(self):
        """One program smooths a stroke in thirds of a pixel, the other in whole ones."""
        def strokes(ink, *edges):
            return picture(*[
                (36 + 6 * stroke + at, 24, 1, 7, tuple(
                    round(255 + part * (channel - 255)) for part, channel in zip(edge, ink)))
                for stroke in range(8) for at, edge in enumerate(edges)
            ])
        in_thirds = ((0, 0, 1 / 3), (2 / 3, 1, 2 / 3), (1 / 3, 0, 0))
        in_whole = ((1 / 9,) * 3, (7 / 9,) * 3, (1 / 9,) * 3)
        shown = self.save("tree.json", tree(("button", 30, 16, 60, 24, True)))
        limits = ("--reference-tree", shown, "--max-ink-distance", "32")
        dark, brown = (0x1B, 0x2A, 0x38), (0x60, 0x2A, 0x10)

        code, report, err = self.compare(
            strokes(dark, *in_whole), strokes(dark, *in_thirds), *limits)
        self.assertEqual(code, 0, err)

        code, report, err = self.compare(
            strokes(dark, *in_whole), strokes(brown, *in_thirds), *limits)
        self.assertEqual(code, 1)
        self.assertIn('the ink of button "text" is', err)

    YELLOW, DARK, RED, BLUE = (255, 255, 0), (32, 32, 32), (255, 0, 0), (0, 0, 255)

    def marked(self, words=DARK, marked=DARK, behind=YELLOW, link=None):
        """A label at (24, 20) of 72x14 with two words, and a mark or a link at its end."""
        start = [(26 + 6 * step, 24, 2, 6, words) for step in range(4)]
        end = [(60 + 6 * step, 24, 2, 6, link or marked) for step in range(4)]
        back = [(56, 21, 30, 12, behind)] if behind and not link else []
        return picture(*start, *back, *end)

    def test_the_ink_of_a_marked_part_is_taken_from_inside_the_mark(self):
        nodes = tree(("label", 24, 20, 72, 14, True), ("container", 56, 20, 30, 14, True))
        nodes["nodes"][1]["background"] = "#ffff00ff"
        shown = self.save("tree.json", nodes)
        limits = ("--reference-tree", shown, "--max-ink-distance", "32")

        code, report, _err = self.compare(self.marked(), self.marked(), *limits)
        self.assertEqual((code, report["verdict"]), (0, "within"))
        # The mean of three pixels is rounded, so the ink may be one step off.
        self.assertEqual(
            [(node["kind"], node["reference"]) for node in report["ink"]["texts"]],
            [("label", "#202020"), ("mark", "#20201f")],
        )

        for name, candidate, fault in (
            ("words", self.marked(words=self.RED), 'ink of label "text" is 223 off'),
            ("marked words", self.marked(marked=self.RED), 'ink of mark "text" is 223 off'),
            ("colour behind", self.marked(behind=(255, 0, 255)),
             'behind the marked part of "text" is 255 off (#ffff00, #ff00ff)'),
            ("no mark", self.marked(behind=None),
             'behind the marked part of "text" is 255 off (#ffff00, #ffffff)'),
        ):
            with self.subTest(fault=name):
                code, report, err = self.compare(self.marked(), candidate, *limits)
                self.assertEqual((code, report["verdict"]), (1, "above"))
                self.assertIn(fault, err)

    def test_the_ink_of_a_label_is_not_that_of_its_link(self):
        shown = self.save("tree.json", tree(
            ("label", 24, 20, 72, 14, True), ("button", 56, 20, 30, 14, True)
        ))
        limits = ("--reference-tree", shown, "--max-ink-distance", "32")
        reference = self.marked(link=self.BLUE)

        code, _report, _err = self.compare(reference, self.marked(link=self.BLUE), *limits)
        self.assertEqual(code, 0)
        code, _report, err = self.compare(
            reference, self.marked(words=(0, 120, 0), link=self.BLUE), *limits
        )
        self.assertEqual(code, 1)
        self.assertIn('ink of label "text" is 88 off (#202020, #007800)', err)

    def test_a_label_whose_words_all_lie_in_the_box_of_its_link_is_judged_by_the_link(self):
        shown = self.save("tree.json", tree(
            ("label", 24, 20, 72, 14, True), ("button", 24, 20, 72, 14, True)
        ))
        shot = self.marked(link=self.BLUE)

        code, report, _err = self.compare(
            shot, shot, "--reference-tree", shown, "--max-ink-distance", "32"
        )

        self.assertEqual(code, 0)
        self.assertEqual(report["ink"]["not_judged"], [])
        self.assertEqual([node["kind"] for node in report["ink"]["texts"]], ["button"])

    def test_words_beside_a_link_that_no_picture_shows_are_named(self):
        nodes = tree(("label", 24, 20, 72, 14, True), ("button", 24, 20, 72, 14, True))
        nodes["nodes"][0]["text"] = "Read the text"
        shown = self.save("tree.json", nodes)
        shot = self.marked(link=self.BLUE)

        code, report, err = self.compare(
            shot, shot, "--reference-tree", shown, "--max-ink-distance", "32"
        )

        self.assertEqual((code, report["verdict"]), (2, "not compared"))
        self.assertIn('nothing tells the letters of label "Read the text" at 24,20', err)

    def test_words_beside_a_mark_that_no_picture_shows_are_named(self):
        both = [("container", 24, 20, 30, 14, True), ("container", 58, 20, 38, 14, True)]
        for name, marks, told, code in (
            ("words of the tree", both[:1], ["Read"], 2),
            ("words of the tree, all marked", both, ["Read", "the text"], 0),
            ("a mark without its words", both[:1], [None], 2),
            ("marks without their words over all", both, [None, None], 0),
        ):
            nodes = tree(("label", 24, 20, 72, 14, True), *marks)
            nodes["nodes"][0]["text"] = "Read the text"
            for at, words in enumerate(told, 1):
                nodes["nodes"][at].update(path=f"0/{at}", background="#ffff00ff", marked=words)
            shown = self.save("tree.json", nodes)
            shot = picture(*((x, y, w, h, self.YELLOW) for _kind, x, y, w, h, _shown in marks))
            with self.subTest(name=name):
                found, report, err = self.compare(
                    shot, shot, "--reference-tree", shown, "--max-ink-distance", "32")
                self.assertEqual(found, code, err)
                self.assertEqual(len(report["ink"]["not_judged"]), 1 if code else 0)

    def test_a_text_that_only_one_picture_has_is_above_the_limit_of_the_ink(self):
        for kind in ("label", "button", "input", "dropdown"):
            with self.subTest(kind=kind):
                shown = self.save("tree.json", tree((kind, 30, 20, 40, 12, True)))
                border = None if kind == "label" else (200, 200, 200)

                code, report, err = self.compare(
                    self.letters((0, 0, 0), frame=border), self.letters(None, frame=border),
                    "--reference-tree", shown, "--max-ink-distance", "32",
                )

                self.assertEqual((code, report["verdict"]), (1, "above"))
                self.assertEqual(report["ink"]["texts"][0]["candidate"], None)
                self.assertEqual(report["ink"]["texts"][0]["distance"], 255)
                self.assertIn("(#000000, no ink)", err)

    PHOTOS = {
        "light": ((170, 190, 205), (255, 250, 235)), "dark": ((0, 5, 20), (70, 40, 60)),
        "busy": ((0, 0, 0), (255, 255, 255)),
    }

    def photo(self, kind, seed=3):
        """A made-up picture with soft spots between two colours."""
        low, high = self.PHOTOS[kind]
        chance = random.Random(seed)
        small = Image.new("RGB", (30, 20))
        small.putdata([tuple(chance.randint(a, b) for a, b in zip(low, high)) for _ in range(600)])
        return small.resize(SIZE, Image.Resampling.BICUBIC)

    def on_photo(self, kind, *strokes, ink=WHITE, at=(0, 0), width=2):
        """Strokes over such a picture, or over one of your own, which may lie between the pixels."""
        mask = Image.new("L", (SIZE[0] * 8, SIZE[1] * 8), 0)
        draw = ImageDraw.Draw(mask)
        for line in strokes:
            draw.line([((48 + x + at[0]) * 8, (28 + y + at[1]) * 8) for x, y in line],
                      fill=255, width=width * 8)
        made = kind.copy() if isinstance(kind, Image.Image) else self.photo(kind)
        made.paste(ink, (0, 0), mask.resize(SIZE, Image.Resampling.BOX))
        return made

    # Upright strokes of 12 pixels, as those of letters.
    WORD = tuple(((x, 4), (x, 16)) for x in (1, 5, 11, 15, 21))

    def test_a_text_over_a_picture_is_judged_with_the_picture(self):
        shown = self.save("tree.json", tree(("label", 46, 30, 28, 16, True)))
        for kind, ink, other in (("light", (0, 0, 0), WHITE), ("dark", WHITE, (0, 0, 0)),
                                 ("busy", WHITE, (0, 0, 0))):
            one = self.on_photo(kind, *self.WORD, ink=ink)
            for name, second, code in (
                ("the same", one, 0),
                ("half a pixel off", self.on_photo(kind, *self.WORD, ink=ink, at=(.5, 0)), 0),
                ("no words", self.photo(kind), 1),
                ("other words", self.on_photo(kind, *self.WORD[1:4], ink=ink), 1),
                ("another colour", self.on_photo(kind, *self.WORD, ink=other), 1),
                ("three pixels off", self.on_photo(kind, *self.WORD, ink=ink, at=(3, 0)), 1),
            ):
                with self.subTest(photo=kind, second=name):
                    said, report, err = self.compare(
                        one, second, "--reference-tree", shown, *self.WITH_LIMITS)

                    self.assertEqual(said, code, err)
                    self.assertEqual(report["ink"]["not_judged"], [])
                    self.assertEqual(len(report["ink"]["on_picture"]), 1)
                    if code:
                        self.assertIn('label "text" looks different on its picture', err)

    def test_words_that_neither_picture_shows_over_a_picture_are_told(self):
        nodes = tree(("label", 46, 30, 28, 16, True))
        nodes["nodes"][0]["color"] = "#ffffffff"
        shown = self.save("tree.json", nodes)
        for name, shot, code in (("words", self.on_photo("dark", *self.WORD), 0),
                                 ("no words", self.photo("dark"), 1)):
            with self.subTest(name):
                said, _report, err = self.compare(
                    shot, shot, "--reference-tree", shown, *self.WITH_LIMITS)

                self.assertEqual(said, code, err)
                if code:
                    self.assertIn('the words of label "text" are in neither picture', err)

    def test_an_icon_over_a_picture_is_judged_with_the_picture(self):
        shown = self.save("tree.json", tree(("icon", 46, 26, 28, 28, True)))
        for kind, ink in (("light", (0, 0, 0)), ("dark", WHITE), ("busy", WHITE)):
            one = self.on_photo(kind, *self.CROSS, ink=ink)
            smaller = [[(12 + (x - 12) * .6, 12 + (y - 12) * .6) for x, y in line]
                       for line in self.CROSS]
            for name, second, code in (
                ("the same", one, 0),
                ("half a pixel off", self.on_photo(kind, *self.CROSS, ink=ink, at=(.4, 0)), 0),
                ("none", self.photo(kind), 1),
                ("another", self.on_photo(kind, *self.CHECK, ink=ink), 1),
                ("smaller", self.on_photo(kind, *smaller, ink=ink), 1),
                ("red", self.on_photo(kind, *self.CROSS, ink=(200, 0, 0)), 1),
            ):
                with self.subTest(photo=kind, second=name):
                    said, report, err = self.compare(
                        one, second, "--reference-tree", shown, "--max-ink-distance", "32")

                    self.assertEqual(said, code, err)
                    self.assertEqual(report["drawings"]["not_judged"], [])
                    if code:
                        self.assertIn("the icon of icon 28x28 at 46,26 looks different on its "
                                      "picture", err)

    def test_a_hard_edge_of_the_picture_does_not_hide_what_stands_beside_it(self):
        water = picture(*((step, 0, 1, SIZE[1], (20, 35 + step // 4, 60 + step // 4))
                          for step in range(SIZE[0])), (72, 0, 48, SIZE[1], WHITE))
        for kind, what in (("icon", self.CROSS), ("label", self.WORD)):
            shown = self.save("tree.json", tree((kind, 46, 26, 28, 28, True)))

            def shot(*strokes, ink=(60, 88, 112)):
                return self.on_photo(water, *strokes, ink=ink)

            one = shot(*what)
            for name, second, code in (
                ("the same", one, 0),
                ("a shade lighter", shot(*what, ink=(63, 91, 115)), 0),
                ("none", shot(), 1),
                ("another", shot(*self.CHECK), 1),
            ):
                with self.subTest(kind=kind, second=name):
                    said, _report, err = self.compare(
                        one, second, "--reference-tree", shown, "--max-ink-distance", "32")

                    self.assertEqual(said, code, err)

    def test_an_icon_that_neither_picture_shows_beside_a_hard_edge_is_named(self):
        ink = (60, 88, 112)
        water = picture(*((step, 0, 1, SIZE[1], (20, 35 + step // 4, 60 + step // 4))
                          for step in range(SIZE[0])), (72, 0, 48, SIZE[1], WHITE))
        nodes = tree(("icon", 46, 26, 28, 28, True), ("button", 40, 20, 40, 40, True))
        nodes["nodes"][1]["text"] = ""
        nodes["nodes"][0]["color"] = "#3c5870ff"
        for name, shown in (("an icon", {**nodes, "nodes": nodes["nodes"][:1]}),
                            ("in a button", nodes)):
            shown = self.save("tree.json", shown)
            for what, shot, code in (
                ("shown", self.on_photo(water, *self.CROSS, ink=ink), 0),
                ("thin", self.on_photo(water, *self.CROSS, ink=ink, width=1), 0),
                ("not there", water, 2),
            ):
                with self.subTest(name=name, what=what):
                    said, _report, err = self.compare(
                        shot, shot, "--reference-tree", shown, "--max-ink-distance", "32")

                    self.assertEqual(said, code, err)
                    self.assertEqual("nothing tells the icon of" in err, code == 2, err)

    def test_what_nothing_tells_from_its_picture_is_named_and_is_no_pass(self):
        shown = self.save("tree.json", tree(
            ("label", 30, 20, 40, 12, True), ("label", 30, 40, 40, 12, True),
            ("icon", 32, 60, 20, 12, True)))
        slope = [(step, 0, 1, SIZE[1], (180 + step // 2,) * 3) for step in range(SIZE[0])]
        shot = picture(*slope, (36, 24, 6, 5, (0, 0, 0)))
        for name, second, code in (
            ("the same", shot, 2),
            ("a fault beside it", picture(*slope, (36, 24, 6, 5, (255, 0, 0))), 1),
        ):
            with self.subTest(name):
                said, report, err = self.compare(
                    shot, second, "--reference-tree", shown, *self.WITH_LIMITS)

                self.assertEqual(said, code, err)
                self.assertEqual([node["y"] for node in report["ink"]["not_judged"]], [40])
                self.assertEqual(len(report["drawings"]["not_judged"]), 1)
                self.assertIn('nothing tells the letters of label "text" at 30,40 and the icon '
                              'of icon 20x12 at 32,60 from what is under them', err)

    def test_a_text_without_a_contrast_to_its_picture_is_named_without_a_limit_too(self):
        shown = self.save("tree.json", tree(("label", 30, 20, 40, 12, True),
                                            ("label", 30, 40, 40, 12, True)))
        stripes = [(step, 32, 1, 28, (step, 0, 0)) for step in range(SIZE[0])]
        photo = picture(*stripes, (36, 22, 6, 5, (0, 0, 0)))

        code, report, err = self.compare(photo, photo, "--reference-tree", shown)

        self.assertEqual(code, 0)
        self.assertIn('nothing tells the letters of label "text" at 30,40', err)
        self.assertEqual(len(report["ink"]["texts"]), 1)
        self.assertEqual([(node["y"], node["w"]) for node in report["ink"]["not_judged"]],
                         [(40, 40)])

    def test_a_limit_of_the_ink_that_judged_no_text_is_no_pass(self):
        over_a_picture = self.save("tree.json", tree(("label", 30, 40, 40, 12, True)))
        photo = picture(*[(step, 32, 1, 28, (step, 0, 0)) for step in range(SIZE[0])])

        code, report, err = self.compare(
            photo, photo, "--reference-tree", over_a_picture, "--max-ink-distance", "32"
        )

        self.assertEqual((code, report["verdict"]), (2, "not compared"))
        self.assertIn('not compared: nothing tells the letters of label "text" at 30,40', err)

    def drawn(self, *strokes, frame=None, at=(0, 0), ink=(32, 32, 32), width=2):
        """A white page with a button of 40x40 at (40, 20) and an icon of strokes in it, drawn
        eight times as large and made smaller, so that it may lie between the pixels."""
        large = Image.new("RGB", (SIZE[0] * 8, SIZE[1] * 8), WHITE)
        draw = ImageDraw.Draw(large)
        for line in strokes:
            points = [((48 + x + at[0]) * 8, (28 + y + at[1]) * 8) for x, y in line]
            draw.line(points, fill=ink, width=width * 8)
        made = large.resize(SIZE, Image.Resampling.BOX)
        if frame:
            ImageDraw.Draw(made).rectangle((37, 17, 82, 62), outline=frame, width=2)
        # The pictures of the tests are never of one flat colour.
        made.paste(STAGE, (0, 0, 10, 80))
        return made

    CROSS = (((2, 2), (22, 22)), ((22, 2), (2, 22)))
    CHECK = (((1, 13), (8, 20), (23, 5)),)
    WITH_LIMITS = ("--max-other-share", "0.01", "--max-ink-distance", "32")

    def icon_trees(self):
        """How the two programs write a button with an icon: one names the icon, one has a button
        without letters."""
        named = tree(("button", 40, 20, 40, 40, True), ("icon", 48, 28, 24, 24, True))
        plain = tree(("button", 40, 20, 40, 40, True))
        plain["nodes"][0]["text"] = None
        described = tree(("button", 40, 20, 40, 40, True))
        described["nodes"][0]["color"] = None
        return {name: self.save(f"{name}.json", content) for name, content in
                (("named", named), ("plain", plain), ("described", described))}

    def test_an_icon_that_is_another_icon_is_above(self):
        for name, path in self.icon_trees().items():
            for one, other in ((self.CROSS, self.CHECK), (self.CHECK, self.CROSS),
                               (self.CROSS, self.CROSS[:1])):
                with self.subTest(tree=name, reference=len(one), candidate=len(other)):
                    code, report, err = self.compare(
                        self.drawn(*one), self.drawn(*other),
                        "--reference-tree", path, *self.WITH_LIMITS,
                    )

                    self.assertEqual((code, report["verdict"]), (1, "above"))
                    self.assertEqual(report["drawings"]["compared"][0]["same_shape"], False)
                    self.assertIn("is another drawing", err)

    def test_an_icon_between_the_pixels_is_the_same_and_its_offset_is_told(self):
        for name, path in self.icon_trees().items():
            code, report, err = self.compare(
                self.drawn(*self.CROSS), self.drawn(*self.CROSS, at=(0.5, 0.5)),
                "--candidate-tree", path, *self.WITH_LIMITS,
            )

            with self.subTest(tree=name):
                self.assertEqual((code, report["verdict"]), (0, "within"), err)
                (found,) = report["drawings"]["compared"]
                self.assertEqual((found["same_shape"], found["offset"]), (True, [0.5, 0.5]))

    def test_an_icon_that_moved_is_above_and_not_called_another(self):
        path = self.icon_trees()["named"]

        code, _report, err = self.compare(
            self.drawn(*self.CROSS), self.drawn(*self.CROSS, at=(3, 0)),
            "--reference-tree", path, *self.WITH_LIMITS,
        )

        self.assertEqual(code, 1)
        self.assertIn("lies 3.0 to the right", err)
        self.assertNotIn("another drawing", err)

    def test_an_icon_of_one_picture_and_an_icon_of_another_colour_are_above(self):
        path = self.icon_trees()["named"]
        for other, said in ((self.drawn(), "only in the reference"),
                            (self.drawn(*self.CROSS, ink=(200, 0, 0)), "#202020, #c80000")):
            with self.subTest(said=said):
                code, _report, err = self.compare(
                    self.drawn(*self.CROSS), other, "--reference-tree", path, *self.WITH_LIMITS
                )

                self.assertEqual(code, 1)
                self.assertIn(said, err)

    def test_a_focus_ring_that_one_picture_lacks_is_above(self):
        ring, bare = self.drawn(*self.CROSS, frame=(0, 0, 0)), self.drawn(*self.CROSS)
        for name, path in self.icon_trees().items():
            for one, other, side in ((ring, bare, "reference"), (bare, ring, "candidate")):
                with self.subTest(tree=name, side=side):
                    code, report, err = self.compare(
                        one, other, "--reference-tree", path, *self.WITH_LIMITS
                    )

                    self.assertEqual((code, report["verdict"]), (1, "above"))
                    self.assertIn("a frame around button", err)
                    self.assertIn(f"only in the {side}", err)
                    self.assertNotIn("another drawing", err)

        code, _report, err = self.compare(
            ring, ring, "--reference-tree", path, *self.WITH_LIMITS
        )
        self.assertEqual(code, 0, err)

    def test_a_focus_ring_of_another_colour_is_above(self):
        ring = self.drawn(*self.CROSS, frame=(0x5B, 0x5B, 0xD6))
        for name, path in self.icon_trees().items():
            for colour, code, said in (
                ((0xD0, 0, 0), 1, "is 214 off (#5b5bd6, #d00000)"),
                ((0x5B, 0x60, 0xD6), 1, "is 5 off (#5b5bd6, #5b60d6)"),
                ((0x5B, 0x5F, 0xD6), 0, None),
            ):
                with self.subTest(tree=name, colour=colour):
                    found, _report, err = self.compare(
                        ring, self.drawn(*self.CROSS, frame=colour),
                        "--reference-tree", path, "--max-ink-distance", "32",
                    )

                    self.assertEqual(found, code, err)
                    if said:
                        self.assertIn("the colour of a frame around button", err)
                        self.assertIn(said, err)
                        self.assertNotIn("only in the", err)

    def test_a_thin_border_of_another_colour_is_above(self):
        """Of a button with words, of a container and of a small checkbox."""
        def bordered(place, colour, width):
            x, y, w, h = place
            return picture((x, y, w, h, colour),
                           (x + width, y + width, w - 2 * width, h - 2 * width, (240, 240, 240)),
                           (x + 8, y + 9, 2, 5, (0, 0, 0)))

        for kind, place, width in (
            ("button", (30, 20, 80, 40), 1), ("container", (30, 20, 80, 40), 2),
            ("checkbox", (40, 30, 20, 20), 2),
        ):
            shown = self.save("tree.json", tree((kind, *place, True)))
            with self.subTest(kind=kind):
                grey = bordered(place, (16, 16, 16), width)
                code, _report, err = self.compare(
                    grey, bordered(place, (16, 16, 255), width),
                    "--reference-tree", shown, "--max-ink-distance", "32",
                )
                self.assertEqual(code, 1, err)
                self.assertIn("is 239 off (#101010, #1010ff)", err)

                code, _report, err = self.compare(
                    grey, bordered(place, (20, 16, 16), width),
                    "--reference-tree", shown, "--max-ink-distance", "32",
                )
                self.assertEqual(code, 0, err)

    def test_a_border_of_another_thickness_is_above(self):
        """In a scene drawn by both programs, equal borders were at most 0.02 pixels apart."""
        def bordered(width, by=0.0, colour=(99, 101, 107), ground=None):
            """A frame of any thickness: the pixels that it covers in part are in part its colour."""
            shown = ground.copy() if ground else picture()
            x, y, w, h = 30, 20, 80, 50
            pixels = shown.load()
            for row in range(shown.height):
                for column in range(shown.width):
                    def inside(edge):
                        across = min(column + 1, x + by + w - edge) - max(column, x + by + edge)
                        down = min(row + 1, y + by + h - edge) - max(row, y + by + edge)
                        return max(min(across, 1), 0) * max(min(down, 1), 0)
                    share = inside(0) - inside(width)
                    if share:
                        pixels[column, row] = tuple(
                            round(ground + share * (its - ground))
                            for ground, its in zip(pixels[column, row], colour))
            return shown

        photo = picture()
        photo.putdata([((x * 37 + y * 11) % 160 + 90, (x * 5 + y * 71) % 160 + 90, 220)
                       for y in range(photo.height) for x in range(photo.width)])
        for kind in ("container", "button", "input"):
            shown = self.save("tree.json", tree((kind, 30, 20, 80, 50, True)))
            for name, one, other, said in (
                ("twice", bordered(1), bordered(2), "is 1 px thick in the reference and 2 px"),
                ("three times", bordered(1), bordered(3), "is 1 px thick in the reference and 3 px"),
                ("thinner", bordered(2), bordered(1), "is 2 px thick in the reference and 1 px"),
                ("thick ones", bordered(3), bordered(4), "is 3 px thick in the reference and 4 px"),
                ("half a pixel", bordered(1), bordered(1.5), "is 1 px thick in the reference and 1.5"),
                ("itself", bordered(1), bordered(1), None),
                ("nearly", bordered(2), bordered(2.1), None),
                ("between the pixels", bordered(2), bordered(2, by=0.4), None),
                ("on a photo", bordered(1, ground=photo, colour=(0, 0, 0)),
                 bordered(1, ground=photo, colour=(0, 0, 0)), None),
            ):
                with self.subTest(kind=kind, name=name):
                    code, _report, err = self.compare(
                        one, other, "--reference-tree", shown, "--max-ink-distance", "32")

                    self.assertEqual(code, 1 if said else 0, err)
                    if said:
                        self.assertIn("a frame around", err)
                        self.assertIn(said, err)

    def test_a_border_on_a_photo_of_another_thickness_or_colour_is_above(self):
        photo = picture()
        photo.putdata([((x * 7 + y * 3) % 90 + 20, 60 + (x * x // 40 + y * 5) % 70, 40 + y)
                       for y in range(photo.height) for x in range(photo.width)])

        def bordered(width, colour=WHITE):
            shown = photo.copy()
            ImageDraw.Draw(shown).rectangle((30, 20, 109, 69), outline=colour, width=width)
            return shown

        for kind in ("container", "button"):
            shown = self.save("tree.json", tree((kind, 30, 20, 80, 50, True)))
            for name, one, other, said in (
                ("thicker", bordered(1), bordered(2), r"1(\.0\d)? px thicker in the candidate"),
                ("thinner", bordered(3), bordered(2), r"1(\.0\d)? px thinner in the candidate"),
                ("a shade", bordered(2), bordered(2, (240, 240, 240)), r"is 15 off \(#ffffff"),
                ("itself", bordered(2), bordered(2), None),
            ):
                with self.subTest(kind=kind, name=name):
                    code, _report, err = self.compare(
                        one, other, "--reference-tree", shown, "--max-ink-distance", "32")

                    self.assertEqual(code, 1 if said else 0, err)
                    self.assertRegex(err, said or "^compare: within")
                    self.assertNotIn("nothing tells the thickness", err)

    def test_a_border_whose_thickness_nothing_tells_is_named(self):
        """The two photos are not the same beside the border, so no difference is that of it."""
        def bordered(by):
            shown = picture()
            shown.putdata([((x * 37 + y * 11 + by) % 160 + 90, (x * 5 + y * 71 + by) % 160 + 90, 220)
                           for y in range(shown.height) for x in range(shown.width)])
            ImageDraw.Draw(shown).rectangle((30, 20, 109, 69), outline=(0, 0, 0), width=2)
            return shown

        shown = self.save("tree.json", tree(("container", 30, 20, 80, 50, True)))
        _code, _report, err = self.compare(
            bordered(0), bordered(20), "--reference-tree", shown, "--max-ink-distance", "32")

        self.assertIn('nothing tells the thickness of a line in container "text"', err)

    def test_a_ring_of_two_colours_is_held_against_the_same_line_of_the_other(self):
        """The focus ring of a browser: a dark line between two light ones."""
        def ringed(dark=(16, 16, 16), by=0, light=WHITE):
            def around(room, colour):
                return (40 - room + by, 30 - room, 60 + 2 * room, 30 + 2 * room, colour)
            return picture((20, 10, 100, 70, (90, 90, 90)), around(4, light), around(3, dark),
                           around(1, light), around(0, (90, 90, 90)))

        shown = self.save("tree.json", tree(("container", 40, 30, 60, 30, True)))
        for name, other, code, said in (
            ("itself", ringed(), 0, None),
            ("a pixel further", ringed(by=1), 0, None),
            ("another dark line", ringed(dark=(200, 16, 16)), 1, "is 184 off (#101010, #c81010)"),
            ("other light lines", ringed(light=(255, 200, 40)), 1,
             "is 215 off (#ffffff, #ffc828)"),
        ):
            with self.subTest(name=name):
                found, _report, err = self.compare(
                    ringed(), other, "--reference-tree", shown, "--max-ink-distance", "32",
                )

                self.assertEqual(found, code, err)
                if said:
                    self.assertIn(said, err)

    def test_a_ring_or_a_border_at_any_place_equals_itself(self):
        """The focus ring of a browser around a control with a border, on a light card with a dark
        stage around it. One that lies close to the edge of the card has several lines there."""
        def drawn(gap, high, border, radius, ground, by):
            made = Image.new("RGB", (100, high + 2 * gap + 24), (16, 16, 16) if by else STAGE)
            draw = ImageDraw.Draw(made)
            draw.rectangle((8, 8, 91, made.height - 9), fill=ground)
            x, y = 8 + gap, 12 + gap
            right, bottom = 91 - gap, y + high - 1
            for room, colour in ((3, WHITE), (2, (16, 16, 16)), (0, ground)):
                draw.rounded_rectangle((x - room, y - room, right + room, bottom + room),
                                       radius and radius + room, fill=colour)
            draw.rounded_rectangle((x, y, right, bottom), radius, fill=(0, 80, 200),
                                   outline=(99, 101, 107), width=border)
            draw.rectangle((40, y + high // 2 - 4, 41, y + high // 2 + 4), fill=WHITE)
            return made, tree(("container", 8, 8, 84, made.height - 16, True),
                              ("button", x, y, right - x + 1, high, True))

        for place in itertools.chain(
                itertools.product((0, 3, 5, 6, 7, 10), (14, 34, 60), (0, 1), (6,), (WHITE,), (True,)),
                itertools.product((5, 6), (34,), (0, 3), (0, 6), (WHITE, (240, 240, 244)),
                                  (False, True))):
            made, shown = drawn(*place)
            with self.subTest(place=place):
                code, report, err = self.compare(
                    made, made, "--reference-tree", self.save("tree.json", shown),
                    "--max-ink-distance", "0", "--max-other-share", "0")

                self.assertEqual((code, report["above"]), (0, []), err)
        self.seen.clear()

    def test_a_small_control_or_picture_that_shows_something_else_is_above(self):
        """Its pixels are a small share of the picture and a large one of the node."""
        def box(*blocks):
            return picture((40, 30, 24, 24, (16, 16, 16)), (42, 32, 20, 20, WHITE), *blocks)

        mark = (46, 41, 12, 3, (16, 16, 16))
        lower = (46, 42, 12, 3, (16, 16, 16))
        blue, red = (40, 30, 24, 24, (40, 80, 200)), (40, 30, 24, 24, (200, 80, 40))
        for kind, one, other in (
            ("checkbox", box(mark), box()), ("radio", box(), box(mark)),
            ("toggle", box(mark), box()), ("image", picture(blue), picture(red)),
            ("image", picture(blue), picture()),
        ):
            with self.subTest(kind=kind):
                shown = self.save("tree.json", tree((kind, 40, 30, 24, 24, True)))
                code, report, err = self.compare(
                    one, other, "--reference-tree", shown, "--max-ink-distance", "32",
                )
                self.assertEqual(code, 1, err)
                self.assertRegex(err, f'{kind} "text" shows something else in [0-9.]+% of its')
                self.assertEqual(len(report["pictures"]), 1)

        shown = self.save("tree.json", tree(("checkbox", 40, 30, 24, 24, True)))
        code, report, err = self.compare(
            box(mark), box(lower), "--reference-tree", shown, "--max-ink-distance", "32",
        )
        self.assertEqual(code, 0, err)
        self.assertEqual(report["pictures"][0]["share"], 0, "a pixel of play")

    def test_a_small_change_of_the_track_of_a_toggle_is_told(self):
        def toggle(track, thumb=WHITE):
            made = picture((0, 0, *SIZE, (238, 242, 248)))
            draw = ImageDraw.Draw(made)
            draw.rounded_rectangle((44, 37, 69, 46), 5, track)
            draw.ellipse((42, 34, 57, 49), thumb)
            return made

        shown = self.save("tree.json", tree(("toggle", 35, 28, 50, 28, True)))
        for name, other, expected in (
                ("the same", toggle((176, 184, 192)), 0), ("2 off", toggle((178, 186, 194)), 0),
                ("12 off", toggle((188, 196, 204)), 1), ("24 off", toggle((152, 160, 168)), 1),
                ("another thumb", toggle((176, 184, 192), (243, 243, 243)), 1)):
            with self.subTest(name=name):
                code, _report, err = self.compare(
                    toggle((176, 184, 192)), other, "--reference-tree", shown,
                    "--max-ink-distance", "32")
                self.assertEqual(code, expected, err)
                if expected:
                    self.assertRegex(err, "a colour of toggle .* is [0-9]+ off")

    def test_the_line_at_the_edge_of_a_control_is_not_taken_for_its_ground(self):
        def box(ink, *blocks):
            return picture((40, 30, 24, 24, ink), (43, 33, 18, 18, WHITE), *blocks)

        shown = self.save("tree.json", tree(("checkbox", 40, 30, 24, 24, True)))
        for name, other in (("recoloured", box((16, 16, 72))),
                            ("cut", box((16, 16, 16), (40, 36, 3, 12, WHITE)))):
            with self.subTest(name=name):
                code, report, err = self.compare(
                    box((16, 16, 16)), other, "--reference-tree", shown,
                    "--max-ink-distance", "32")
                self.assertEqual(code, 1, err)
                self.assertEqual(report["outlines"], [])

    def test_a_missing_piece_of_a_large_control_is_judged_by_its_own_size(self):
        """A control made of a layout is a card, of which a badge is less than 2 percent."""
        def card(*blocks):
            return picture((22, 12, 76, 56, (238, 242, 246)), *blocks)

        dot, green = (30, 20, 8, 8), (20, 140, 80)
        for kind in ("radio", "checkbox", "toggle"):
            shown = self.save("tree.json", tree((kind, 22, 12, 76, 56, True),
                                                ("container", *dot, True)))
            for name, other in (
                ("gone", card()), ("recoloured", card((*dot, (32, 96, 160)))),
                ("moved", card((38, 20, 8, 8, green))), ("larger", card((30, 20, 14, 14, green))),
            ):
                with self.subTest(kind=kind, name=name):
                    code, _report, err = self.compare(
                        card((*dot, green)), other, "--reference-tree", shown,
                        "--max-ink-distance", "32")

                    self.assertEqual(code, 1, err)
                    self.assertIn("something else is drawn in", err)

    def test_the_mark_of_a_small_control_is_judged_as_a_drawing(self):
        def box(side, ink=WHITE, ground=(34, 170, 102)):
            high = side * 3 // 10
            return picture((40, 25, 30, 30, ground),
                           (55 - side // 2, 40 - high // 2, side, high, ink))

        for kind in ("checkbox", "radio", "toggle"):
            shown = self.save("tree.json", tree((kind, 40, 25, 30, 30, True)))
            for name, other, said in (
                ("itself", box(14), None),
                ("larger", box(18), "is another drawing"),
                ("smaller", box(10), "is another drawing"),
                ("another ink", box(14, (208, 240, 208)), "the ink of the mark of"),
            ):
                with self.subTest(kind=kind, name=name):
                    code, _report, err = self.compare(
                        box(14), other, "--reference-tree", shown, "--max-ink-distance", "32")

                    self.assertEqual(code, 1 if said else 0, err)
                    self.assertIn(said or "", err)

    def small_control(self, kind, side, scale, snapped, mark=0.5, ink=None, ground=WHITE,
                      line=(0, 80, 200), by=0.0, wider=0.0, chosen=True, ring=False, thick=2,
                      corner=4, shape=None):
        """A checkbox with a check or a radio with a dot whose outline is `scale` of its place at
        20,20. Both programs draw it between the pixels, but not at the very same place."""
        fine = 10
        made = Image.new("RGB", (SIZE[0] * fine, SIZE[1] * fine), ground)
        draw = ImageDraw.Draw(made)

        def around(length):
            start, end = 20 + (side - length) / 2 + by, 20 + (side + length) / 2 + by
            if snapped:
                start, end = round(2 * start) / 2, round(2 * end) / 2
            return [round(fine * start)] * 2 + [round(fine * end) - 1] * 2

        outline, width = around(side * scale + wider), round(thick * fine)
        if kind == "radio":
            draw.ellipse(outline, WHITE, line, width)
            if chosen and mark:
                (draw.rectangle if shape == "square" else draw.ellipse)(
                    around(side * scale * mark), ink or line)
        else:
            draw.rounded_rectangle(
                outline, corner * fine, line if chosen else WHITE, line, width)
            strokes = {"cross": (((-0.7, -0.7), (0.7, 0.7)), ((-0.7, 0.7), (0.7, -0.7))),
                       "arrow": (((-0.8, -0.4), (0, 0.4), (0.8, -0.4)),)}.get(
                           shape, (((-1, 0), (-0.3, 0.7), (1, -0.7)),))
            reach = side * scale * mark / 2 if chosen else 0
            for stroke in strokes if reach else ():
                draw.line([(fine * (20 + side / 2 + by + x * reach),
                            fine * (20 + side / 2 + by + y * reach)) for x, y in stroke],
                          ink or WHITE, round(fine * side * scale / 10), "curve")
        for reach, colour in ((2, WHITE), (1, (16, 16, 16))) if ring else ():
            draw.rounded_rectangle(
                [fine * (20 - reach)] * 2 + [fine * (20 + side + reach) - 1] * 2,
                4 * fine, None, colour, 2 * fine)
        return made.resize(SIZE, Image.Resampling.BOX)

    def compare_small(self, kind, side, one, other, ring=False, **members):
        shown = tree((kind, 20, 20, side, side, True))
        shown["nodes"][0].update(text="", path="0", **members)
        shown["rings"] = [{"path": "0", "x": 20, "y": 20, "w": side, "h": side, "style": "auto",
                           "width": 1, "offset": 0, "color": "#101010ff"}] if ring else []
        code, _report, err = self.compare(
            one, other, "--reference-tree", self.save("tree.json", shown),
            "--max-ink-distance", "32")
        return code, err

    def test_the_outline_of_a_scaled_checkbox_is_no_part_of_its_mark(self):
        self.check_scaled_outlines("checkbox")

    def test_the_outline_of_a_scaled_radio_is_no_part_of_its_mark(self):
        self.check_scaled_outlines("radio")

    def check_scaled_outlines(self, kind):
        """The Web SDK draws an outline of 9.6 pixels with soft edges and scene_shot one of 10."""
        for side, scale, chosen, ground in itertools.product(
                (16, 20, 24, 32, 40), (0.5, 0.6, 0.7, 0.75, 0.8, 0.9), (True, False),
                (WHITE, STAGE)):
            with self.subTest(kind=kind, side=side, scale=scale, chosen=chosen, ground=ground):
                look = {"chosen": chosen, "ground": ground}
                code, err = self.compare_small(
                    kind, side, self.small_control(kind, side, scale, False, **look),
                    self.small_control(kind, side, scale, True, **look))
                self.assertEqual(code, 0, err)

    def test_the_outline_of_a_scaled_checkbox_is_measured_inside_its_focus_ring(self):
        self.check_outlines_in_a_ring("checkbox")

    def test_the_outline_of_a_scaled_radio_is_measured_inside_its_focus_ring(self):
        self.check_outlines_in_a_ring("radio")

    def check_outlines_in_a_ring(self, kind):
        chosen, empty = {"chosen": True}, {"chosen": False}
        for side, scale, ground in itertools.product(
                (16, 20, 24, 32, 40), (0.6, 0.8, 0.9), (WHITE, STAGE)):
            for one, other, expected in (
                    (chosen, chosen, 0), (empty, empty, 0), (chosen, {"mark": 0}, 1),
                    (empty, {**empty, "line": (200, 0, 80)}, 1)):
                with self.subTest(kind=kind, side=side, scale=scale, ground=ground, other=other):
                    look = {"ground": ground, "ring": True}
                    code, err = self.compare_small(
                        kind, side, self.small_control(kind, side, scale, False, **look, **one),
                        self.small_control(kind, side, scale, True, **look, **other), True)
                    self.assertEqual(code, expected, err)

    def score(self, size, digit="2", ink=(27, 36, 48), fill=(244, 246, 248), ground=WHITE,
              in_thirds=False, by=0.0, line=None, thick=0, round_one=True, beside=None, inset=0.0):
        """A round score of 36 pixels at 20,20. The Web SDK smooths its digits in grey and
        scene_shot in thirds of a pixel, so that they have edges of other colours."""
        fine = 12
        made = Image.new("RGB", (SIZE[0] * fine, SIZE[1] * fine), ground)
        draw = ImageDraw.Draw(made)
        for left, colour in ((20, fill), *(((-18, beside), (58, beside)) if beside else ())):
            draw.rounded_rectangle(
                (round((left + inset) * fine), round((20 + inset) * fine),
                 round((left + 36 - inset) * fine) - 1, round((56 - inset) * fine) - 1),
                (18 - inset if round_one else 4) * fine, colour, line, round(thick * fine))
        round_box = made.resize(SIZE, Image.Resampling.BOX)
        stroke, high = size * 0.13, size * 0.72
        strokes = {
            "1": [(-0.25, -0.3), (0.05, -0.5), (0.05, 0.5)],
            "2": [(-0.3, -0.3), (-0.12, -0.48), (0.15, -0.48), (0.3, -0.25), (0.2, 0),
                  (-0.3, 0.46), (0.34, 0.46)],
            "7": [(-0.3, -0.46), (0.3, -0.46), (-0.1, 0.5)],
        }
        letters = Image.new("L", made.size, 0)
        if digit:
            ImageDraw.Draw(letters).line(
                [(fine * (38 + by + x * high), fine * (38 + y * high))
                 for x, y in strokes[digit]], 255, round(stroke * fine), "curve")
        shares = []
        for third in (-1, 0, 1):
            moved = ImageChops.offset(letters, -third * fine // 3, 0) if in_thirds else letters
            shares.append(moved.resize(SIZE, Image.Resampling.BOX))
        channels = [
            Image.composite(Image.new("L", SIZE, colour), channel, share)
            for colour, channel, share in zip(ink, round_box.split(), shares)]
        return Image.merge("RGB", channels)

    def compare_scores(self, one, other, digit="2", at=20):
        shown = tree(("radio", at, at, 36, 36, True))
        shown["nodes"][0].update(text=digit, path="0", color=None)
        code, _report, err = self.compare(
            one, other, "--reference-tree", self.save("tree.json", shown),
            "--max-ink-distance", "32")
        return code, err

    def test_the_digits_of_a_score_are_judged_as_text(self):
        looks = {
            "light": {"ink": (27, 36, 48), "fill": (244, 246, 248)},
            "light, chosen": {"ink": WHITE, "fill": (0, 80, 200)},
            "dark": {"ink": (242, 244, 247), "fill": (45, 52, 63), "ground": STAGE},
            "dark, chosen": {"ink": (16, 24, 32), "fill": (120, 170, 255), "ground": STAGE},
        }
        for (name, look), size, digit, by in itertools.product(
                looks.items(), (12, 14, 16), "127", (0, 0.4)):
            with self.subTest(look=name, size=size, digit=digit, by=by):
                code, err = self.compare_scores(
                    self.score(size, digit, by=by, **look),
                    self.score(size, digit, by=by, in_thirds=True, **look), digit)
                self.assertEqual(code, 0, err)

        for (name, look), size in itertools.product(looks.items(), (12, 14, 16)):
            ink = tuple((3 * it + other) // 4 for it, other in zip(look["ink"], look["fill"]))
            for what, change in (("no digit", {"digit": ""}), ("another digit", {"digit": "7"}),
                                 ("another colour", {"ink": ink}), ("moved", {"by": 3}),
                                 ("smaller", {"size": size - 1})):
                with self.subTest(look=name, size=size, what=what):
                    code, err = self.compare_scores(
                        self.score(size, **look),
                        self.score(**{"size": size, "in_thirds": True, **look, **change}))
                    self.assertEqual(code, 1, err)
            for digit in "27":
                with self.subTest(look=name, size=size, what="larger", digit=digit):
                    code, err = self.compare_scores(
                        self.score(size, digit, **look),
                        self.score(size + 1, digit, in_thirds=True, **look), digit)
                    self.assertEqual(code, 1, err)

    def test_a_score_with_an_outline_equals_itself(self):
        """The Web SDK draws the cell a quarter of a pixel smaller. The next cell is two pixels off,
        so that the ground of the page shows only above and below."""
        for thick, round_one, size, digit, beside in itertools.product(
                (1, 2), (True, False), (12, 14, 16), "27", (None, (0, 80, 200))):
            look = {"line": (138, 146, 156), "thick": thick, "round_one": round_one,
                    "beside": beside, "fill": WHITE}
            with self.subTest(thick=thick, round_one=round_one, size=size, digit=digit,
                              beside=beside):
                code, err = self.compare_scores(
                    self.score(size, digit, inset=0.25, **look),
                    self.score(size, digit, in_thirds=True, **look), digit)
                self.assertEqual(code, 0, err)

    def test_a_score_that_fills_the_picture_equals_itself(self):
        """No ground shows beyond it on any side."""
        for at in ((18, 18, 58, 58), (18, 18, 100, 58), (18, 18, 58, 100)):
            with self.subTest(at=at):
                code, err = self.compare_scores(*(
                    self.score(14, in_thirds=it).crop(at) for it in (False, True)), at=2)
                self.assertEqual(code, 0, err)

    def test_another_outline_of_a_score_is_told(self):
        for round_one, beside in itertools.product((True, False), (None, (0, 80, 200))):
            look = {"line": (138, 146, 156), "thick": 2, "round_one": round_one,
                    "beside": beside, "fill": WHITE}
            for name, change, said in (
                ("a thinner line", {"thick": 1}, "the line around .* px thick"),
                ("a line of another colour", {"line": (90, 146, 200)}, "the colour of the edge"),
                ("another fill", {"fill": (250, 236, 220)}, "the colour of the fill"),
                ("other corners", {"round_one": not round_one}, "the corners of"),
            ):
                with self.subTest(name, round_one=round_one, beside=beside):
                    code, err = self.compare_scores(
                        self.score(14, inset=0.25, **look),
                        self.score(14, in_thirds=True, **{**look, **change}))
                    self.assertEqual(code, 1, err)
                    self.assertRegex(err, said)

    def test_a_radio_that_fills_its_place_equals_itself(self):
        """The Web SDK draws its circle a quarter of a pixel further in than scene_shot. Beside a
        focus ring the arc has no ground to tell its line from."""
        for side, ground, ring in itertools.product(
                (16, 20, 24, 32, 40), (WHITE, STAGE), (False, True)):
            def radio(is_snapped=True, **look):
                return self.small_control(
                    "radio", side, 1, is_snapped, ground=ground, ring=ring, **look)

            for name, other, code in (
                ("on whole pixels", radio(), 0),
                ("a line of another colour", radio(line=(64, 144, 200), ink=(0, 80, 200)), 1),
                ("a much thicker line", radio(thick=4), 1),
                ("no dot", radio(mark=0), 1),
            ):
                with self.subTest(side=side, ground=ground, ring=ring, name=name):
                    found, err = self.compare_small(
                        "radio", side, radio(False, wider=-0.5), other, ring, radius=[side / 2] * 4,
                        tag="svg")
                    self.assertEqual(found, code, err)

    def test_a_dot_close_to_its_line_equals_itself(self):
        """A quarter of a radio of 14 pixels, as the two programs draw it: how much of its colour
        each pixel has. Less than a pixel of the ground is between the line and the dot."""
        quarters = ((
            "  0   0   0   0   0   0   0", "  0   0   0   0  13  45  63", "  0   0   0  48 100 100 100",
            "  0   0  48 100 100  70  66", "  0  13 100 100  68 100 100", "  0  45 100  70 100 100 100",
            "  0  63 100  66 100 100 100"), (
            "  0   0   0   0   0   0   0", "  0   0   0   0  48  81  98", "  0   0  16  82 100 100 100",
            "  0   0  82 100  86  87 100", "  0  48 100  86 100 100 100", "  0  81 100  87 100 100 100",
            "  0  98 100 100 100 100 100"))
        for ground, ink in ((WHITE, (0, 80, 200)), (STAGE, (240, 160, 32))):
            made = []
            for rows in quarters:
                rows = [[int(it) for it in row.split()] for row in rows]
                drawn = Image.new("RGB", SIZE, ground)
                for x, y in itertools.product(range(14), repeat=2):
                    share = rows[min(y, 13 - y)][min(x, 13 - x)] / 100
                    drawn.putpixel((20 + x, 20 + y), tuple(
                        round(a + share * (b - a)) for a, b in zip(ground, ink)))
                made.append(drawn)
            with self.subTest(ground=ground):
                code, err = self.compare_small("radio", 14, *made)
                self.assertEqual(code, 0, err)

    def test_another_mark_or_outline_of_a_scaled_control_is_above(self):
        for kind, side, scale in itertools.product(
                ("checkbox", "radio"), (16, 24, 40), (0.5, 0.7, 0.9)):
            shape = side * scale
            for name, look, least in (
                ("no mark", {"mark": 0}, 11),
                ("a mark of another colour", {"ink": (160, 192, 240)}, 14),
                ("a smaller mark", {"mark": 0.25}, 14),
                ("a line of another colour", {"line": (64, 144, 200)}, 8),
                ("a thicker line", {"thick": 3, "chosen": False}, 8),
                ("a larger outline", {"wider": 2.6}, 8),
                ("an outline further right and down", {"by": 1.6}, 8),
            ):
                if shape < least or shape + look.get("wider", 0) > side:
                    continue
                with self.subTest(kind=kind, side=side, scale=scale, name=name):
                    code, err = self.compare_small(
                        kind, side, self.small_control(
                            kind, side, scale, False, chosen=look.get("chosen", True)),
                        self.small_control(kind, side, scale, True, **look))
                    self.assertEqual(code, 1, err)
        for side in (24, 40):
            with self.subTest("a round outline", side=side):
                code, err = self.compare_small(
                    "checkbox", side, self.small_control("checkbox", side, 0.7, False, chosen=False),
                    self.small_control("radio", side, 0.7, True, chosen=False))
                self.assertEqual(code, 1, err)

    def test_a_line_between_the_colours_beside_it_is_judged(self):
        """A grey line around a white control on a dark page looks like the soft edge of one. A
        thin one that lies between the pixels gives the same pixels as a lighter one can."""
        for kind, side, scale, thick in itertools.product(
                ("checkbox", "radio"), (16, 24, 30, 40), (0.6, 0.7, 0.75, 0.8, 0.9), (1.6, 2)):
            def control(is_snapped, line=(99, 101, 107), thick=2):
                return self.small_control(
                    kind, side, scale, is_snapped, chosen=False, ground=STAGE, line=line,
                    thick=thick)

            for name, other, expected in (
                    ("itself", control(True), 0),
                    ("no line", control(True, line=WHITE), 1),
                    ("a lighter line", control(True, line=(170, 171, 175)), 1)):
                if name == "a lighter line" and thick < 2:
                    continue
                with self.subTest(kind=kind, side=side, scale=scale, thick=thick, name=name):
                    code, err = self.compare_small(kind, side, control(False, thick=thick), other)
                    self.assertEqual(code, expected, err)

    def test_a_thin_line_between_the_pixels_equals_a_sharp_one(self):
        """A line of one pixel is drawn as two paler ones when it lies between the pixels. On a
        dark page a white control has the same pixels with such a line and with a soft edge."""
        for kind, side, scale, ground in itertools.product(
                ("checkbox", "radio"), (16, 24, 32, 40), (0.6, 0.7, 0.8, 0.9), (WHITE, STAGE)):
            def control(is_snapped, line=(138, 146, 156), thick=1):
                return self.small_control(
                    kind, side, scale, is_snapped, chosen=False, ground=ground, line=line,
                    thick=thick)

            for name, other, expected in (
                    ("itself", control(True), 0),
                    ("a darker line", control(True, line=(74, 82, 92)), 1),
                    ("a thicker line", control(True, thick=2), 1)):
                if name == "a darker line" and ground == STAGE:
                    continue
                with self.subTest(kind=kind, side=side, scale=scale, ground=ground, name=name):
                    code, err = self.compare_small(kind, side, control(False), other)
                    self.assertEqual(code, expected, err)

    def test_a_small_change_of_a_line_of_two_pixels_is_told(self):
        for kind, side, ground in itertools.product(
                ("checkbox", "radio"), (20, 24, 32, 40), (WHITE, (244, 246, 248))):
            def control(line, is_snapped):
                return self.small_control(
                    kind, side, 0.8, is_snapped, chosen=False, ground=ground, line=line)

            for is_snapped in (True, False):
                with self.subTest(kind=kind, side=side, ground=ground, is_snapped=is_snapped):
                    code, err = self.compare_small(
                        kind, side, control((138, 146, 156), is_snapped),
                        control((128, 136, 146), True))
                    self.assertEqual(code, 1, err)

    def check_changes(self, kind, side, scale, ground, base, changes, chosen=True, ring=False):
        """Each change is told with its words, whichever program draws the reference."""
        for is_snapped, (name, change, said) in itertools.product((True, False), changes):
            with self.subTest(kind=kind, side=side, ground=ground, is_snapped=is_snapped, name=name):
                look = {"chosen": chosen, "ground": ground, "ring": ring, **base}
                code, err = self.compare_small(
                    kind, side, self.small_control(kind, side, scale, is_snapped, **look),
                    self.small_control(kind, side, scale, True, **{**look, **change}), ring)
                self.assertEqual(code, 1, err)
                self.assertRegex(err, said)

    def test_the_mark_of_a_small_scaled_checkbox_is_judged(self):
        """Less than 8 pixels of these controls are inside of their line."""
        for side, scale, ground in ((16, 0.8, WHITE), (16, 0.8, STAGE), (16, 1, WHITE)):
            self.check_changes("checkbox", side, scale, ground, {"mark": 0.6}, (
                ("no mark", {"mark": 0}, "the mark of .* is only in the reference"),
                ("an orange mark", {"ink": (240, 140, 20)}, "the mark of .* is another drawing"),
                ("a cross", {"shape": "cross"}, "the mark of .* is another drawing"),
                ("an arrow", {"shape": "arrow"}, "the mark of .* is another drawing"),
            ))

    def test_an_outline_that_is_a_little_larger_or_smaller_is_told(self):
        for (kind, change), chosen in itertools.product((("checkbox", 1.5), ("radio", -1.5)),
                                                        (True, False)):
            self.check_changes(kind, 24, 0.8, WHITE, {"line": (74, 82, 92)}, (
                (f"{change} px", {"wider": change}, "the outline of .* px wide"),), chosen)

    def test_the_corners_of_a_small_checkbox_are_judged(self):
        for side, scale, chosen in itertools.product((16, 24), (0.8, 1), (True, False)):
            self.check_changes("checkbox", side, scale, WHITE, {}, (
                ("no round corners", {"corner": 0}, "the corners of .* less round"),
                ("a circle", {"corner": side * scale / 2}, "the corners of .* rounder"),
            ), chosen)

    def test_the_dot_of_a_small_radio_is_judged(self):
        for side, scale in ((16, 0.8), (16, 1), (24, 0.8)):
            self.check_changes("radio", side, scale, WHITE, {}, (
                ("no dot", {"mark": 0}, "the dot of .* is only in the reference"),
                ("a square dot", {"shape": "square"},
                 "the dot of .* is round in the reference and square in the candidate"),
                ("a disc without a ring", {"mark": 1}, "is only in the reference"),
            ))

    def test_the_line_of_a_small_radio_is_judged(self):
        for (side, scale), chosen, ring in itertools.product(
                ((16, 0.8), (16, 1), (24, 0.8)), (True, False), (False, True)):
            self.check_changes("radio", side, scale, WHITE, {"line": (138, 146, 156)}, (
                # A focus ring covers a line of one pixel but for its corners.
                ("a thinner line", {"thick": 1},
                 "the line around .* px thick|a frame around .* px thinner|the outline of .* px wide"),
                ("a thicker line", {"thick": 3}, "the line around .* px thick"),
                ("a line of another colour", {"line": (90, 146, 200), "ink": (138, 146, 156)},
                 "the colour of the edge of .* is .* off"),
            ), chosen, ring)

    def test_a_drawing_on_an_empty_small_control_is_told(self):
        for kind, (side, scale), ring in itertools.product(
                ("checkbox", "radio"), ((16, 0.8), (24, 0.8)), (False, True)):
            look = {"line": (138, 146, 156), "ring": ring}
            empty = self.small_control(kind, side, scale, False, chosen=False, **look)
            drawn = self.small_control(kind, side, scale, True, chosen=False, **look)
            strokes = ImageDraw.Draw(drawn)
            middle = 20 + side / 2
            for way in (-1, 1):
                strokes.line((middle - 3, middle - 3 * way, middle + 2, middle + 2 * way),
                             (200, 40, 40))
            with self.subTest(kind=kind, side=side, ring=ring):
                code, err = self.compare_small(kind, side, empty, drawn, ring)
                self.assertEqual(code, 1, err)
                self.assertRegex(err, "something else inside of its outline|only in the candidate")

    def test_a_round_outline_of_the_same_size_is_another_one(self):
        """Its line of two pixels hides the difference of the corners but for half a pixel."""
        square, round_one = (
            self.small_control(kind, 24, 20 / 24, True, chosen=False, line=(138, 146, 156))
            for kind in ("checkbox", "radio"))
        code, err = self.compare_small("checkbox", 24, square, round_one)
        self.assertEqual(code, 1, err)

    def pager_dot(self, side, ink=(196, 202, 210), x=60, y=40, corner=None, line=None, thick=0):
        made = Image.new("RGB", (SIZE[0] * 10, SIZE[1] * 10), WHITE)
        reach = 5 * side
        if side:
            ImageDraw.Draw(made).rounded_rectangle(
                (10 * x - reach, 10 * y - reach, 10 * x + reach - 1, 10 * y + reach - 1),
                reach if corner is None else 10 * corner, ink, line, round(10 * thick))
        made = made.resize(SIZE, Image.Resampling.BOX)
        made.paste(STAGE, (0, 0, 120, 10))
        return made

    def test_the_dot_of_a_pager_is_measured_in_the_pictures(self):
        """The Web SDK tool tells only the box around a dot that does not fill it. The Web SDK draws
        a dot of 9.6 pixels with soft edges and scene_shot one of 10."""
        ink, ring = (196, 202, 210), {"line": (0, 80, 200), "thick": 1}
        soft, ringed = self.pager_dot(9.6), self.pager_dot(9.6, WHITE, **ring)
        shown = {name: self.save(f"{name}.json", {**tree(), "nodes": [
            {"path": "0", "kind": "container", "tag": "div", "x": 54, "y": 34, "w": 12, "h": 12,
             "background": None, "radius": None, **look}]})
                 for name, look in (("box", {}), ("filled", {"background": "#c4cad2ff"}))}
        for name, one, other, said in (
            ("on whole pixels", soft, self.pager_dot(10), None),
            ("a ring on whole pixels", ringed, self.pager_dot(10, WHITE, **ring), None),
            ("six tenths of a pixel to the right", soft, self.pager_dot(9.6, x=60.6), None),
            ("smaller", soft, self.pager_dot(8), "9.56 px high in the reference and 7.94 px in the"),
            ("gone", soft, self.pager_dot(0), "is 59 off (#c4cad2, #ffffff)"),
            ("another colour", soft, self.pager_dot(10, (188, 202, 210)),
             "is 8 off (#c4cad2, #bccad2)"),
            ("a pixel to the right", soft, self.pager_dot(9.6, x=61.2), "px to the right"),
            ("two pixels higher", soft, self.pager_dot(10, y=38), "lies 2 px higher"),
            ("a square", soft, self.pager_dot(10, corner=0), "px less round in the candidate"),
            ("a ring", self.pager_dot(10, ink), self.pager_dot(10, ink, **ring),
             "the line around the dot 12x12 at 54,34 is 0 px thick in the reference and"),
            ("a thicker ring", ringed, self.pager_dot(10, WHITE, **{**ring, "thick": 2}),
             "the line around the dot 12x12 at 54,34 is"),
            ("a ring of another colour", ringed,
             self.pager_dot(10, WHITE, **{**ring, "line": (0, 120, 90)}),
             "the colour of the line around the dot 12x12 at 54,34 is"),
        ):
            for known, path in shown.items():
                with self.subTest(name, tree=known):
                    code, _report, err = self.compare(
                        one, other, "--reference-tree", path, "--max-ink-distance", "32")

                    self.assertEqual(code, 1 if said else 0, err)
                    self.assertIn(said or "", err)

    def test_a_detailed_picture_that_another_scaler_made_small_is_the_same(self):
        grain = random.Random(4)
        detailed = Image.new("RGB", (200, 200))
        detailed.putdata([tuple(grain.randrange(64, 192) for _ in range(3)) for _ in range(40000)])
        shown = self.save("tree.json", tree(("image", 35, 15, 50, 50, True)))
        small = [picture(), picture()]
        for made, scaler in zip(small, (Image.Resampling.BOX, Image.Resampling.NEAREST)):
            made.paste(detailed.resize((50, 50), scaler), (35, 15))

        _code, report, err = self.compare(*small, "--reference-tree", shown,
                                          "--max-other-share", "1")

        self.assertLess(report["pictures"][0]["share"], 0.02, err)

    def test_a_corner_of_an_image_that_is_round_in_one_picture_is_above(self):
        size, ends = (400, 300), (31, 21, 370, 270)

        def photo(radius, *corners, by=0):
            made = picture(size=size)
            place = ends[0], ends[1] + by, ends[2], ends[3] + by
            ImageDraw.Draw(made).rounded_rectangle(place, radius, (43, 96, 122), corners=corners)
            return made

        every = (True,) * 4
        shown = self.save("tree.json", tree(("image", 31, 21, 340, 250, True)))
        for one, other, told in (
            (photo(0), photo(12, *every), compare.CORNERS),
            (photo(12, *every), photo(24, *every), compare.CORNERS),
            (photo(24, *every), photo(40, *every), compare.CORNERS),
            *((photo(0), photo(12, *(at == lone for at in range(4))),
               [("top left", "top right", "bottom right", "bottom left")[lone]])
              for lone in range(4)),
        ):
            for pictures in ((one, other), (other, one)):
                with self.subTest(told=told):
                    code, report, err = self.compare(
                        *pictures, "--reference-tree", shown, "--max-ink-distance", "32",
                    )
                    self.assertEqual(code, 1, err)
                    self.assertEqual(report["pictures"][0]["corners"], list(told))
                    self.assertIn(f'image "text" has another {" and ".join(told)} corner', err)

        code, report, err = self.compare(
            photo(12, *every), photo(12, *every, by=1),
            "--reference-tree", shown, "--max-ink-distance", "32",
        )
        self.assertEqual((code, report["pictures"][0]["corners"]), (0, []), err)

    def test_a_focus_ring_with_other_round_corners_is_above(self):
        """Measured on a card of 400x420 with a border of 3, whose ring the border covered at the
        corners only: 0.33% of the picture, up to 208 off."""
        size, card = (200, 160), (30, 30, 140, 100)
        ring = ((1, (255, 255, 255)), (0, (16, 16, 16)))

        def drawn(radius, border=None, over=(), follow=None):
            """The lines of the ring one after the other, and then the border on the corners `over`."""
            made = Image.new("RGB", (size[0] * 4, size[1] * 4), (22, 24, 29))
            draw = ImageDraw.Draw(made)
            x, y, w, h = card

            def line(reach, round_by, width, colour, fill=None):
                place = [4 * (x - reach), 4 * (y - reach),
                         4 * (x + w + reach) - 1, 4 * (y + h + reach) - 1]
                draw.rounded_rectangle(place, 4 * round_by, fill, colour, 4 * width)

            line(0, radius, 1, (255, 255, 255), (255, 255, 255))
            if border:
                line(0, radius, 3, border)
            for reach, colour in ring:
                line(reach, max(radius if follow is None else follow, 3) + 1, 2, colour)
            if over:
                above = made.copy()
                draw = ImageDraw.Draw(above)
                line(0, radius, 3, border)
                for left, top in over:
                    part = [4 * (x + left * (w - radius)), 4 * (y + top * (h - radius))]
                    part += [part[0] + 4 * radius, part[1] + 4 * radius]
                    made.paste(above.crop(part), part)
            return made.resize(size, Image.Resampling.BOX)

        red = (224, 64, 32)
        every = [(0, 0), (1, 0), (1, 1), (0, 1)]
        for radius, one, other, told in (
            (40, drawn(40, red), drawn(40, red, every), compare.CORNERS),
            (12, drawn(12, red), drawn(12, red, every), compare.CORNERS),
            (24, drawn(24, red), drawn(24, red, every[1:2]), ["top right"]),
            (30, drawn(30), drawn(30, follow=32), compare.CORNERS),
            (40, drawn(40, red), drawn(40, red), []),
            (0, drawn(0, red), drawn(0, red), []),
        ):
            with self.subTest(radius=radius, told=told):
                shown = tree(("container", *card, True))
                shown["nodes"][0].update(path="0/1", radius=[radius] * 4, text=None)
                shown["rings"] = [{
                    "path": "0/1", **dict(zip("xywh", card)), "style": "auto", "width": 1,
                    "offset": 0, "color": "#101010ff",
                }]
                code, report, err = self.compare(
                    one, other, "--reference-tree", self.save("tree.json", shown),
                    "--max-other-share", "0.05", "--max-ink-distance", "32",
                )
                self.assertEqual([it["corners"] for it in report["rings"]], [list(told)], err)
                self.assertEqual(code, 1 if told else 0, err)
                if told:
                    self.assertIn(f'the focus ring of container 140x100 at 30,30 has another '
                                  f'{" and ".join(told)} corner', err)

    def test_a_mark_that_no_node_names_is_above(self):
        shown = self.save("tree.json", tree(("label", 24, 12, 40, 12, True)))
        bar = (90, 20, 9, 40)
        for one, other, place in (
            (picture((60, 50, 6, 6, (0, 120, 215))), picture(), (60, 50, 6, 6)),
            (picture(), picture((60, 50, 6, 6, (0, 120, 215))), (60, 50, 6, 6)),
            (picture((*bar, (128, 128, 128))), picture((*bar, (190, 128, 128))), bar),
        ):
            with self.subTest(place=place):
                code, report, err = self.compare(
                    one, other, "--reference-tree", shown, "--max-ink-distance", "32",
                )
                self.assertEqual(code, 1, err)
                x, y, w, h = place
                self.assertIn(f"something else is drawn in {w}x{h} at {x},{y}", err)
                self.assertEqual([[mark[side] for side in "xywh"] for mark in report["marks"]],
                                 [list(place)])

    def test_a_block_one_pixel_off_is_no_mark(self):
        shown = self.save("tree.json", tree(("label", 24, 12, 40, 12, True)))
        code, report, err = self.compare(
            picture((60, 40, 20, 20, (0, 120, 215)), (28, 14, 6, 6, (0, 0, 0))),
            picture((61, 41, 20, 20, (0, 120, 215)), (28, 14, 6, 6, (0, 0, 0))),
            "--reference-tree", shown, "--max-ink-distance", "32",
        )
        self.assertEqual((code, report["marks"]), (0, []), err)

    def test_words_over_a_picture_are_not_part_of_it(self):
        shown = self.save("tree.json", tree(
            ("image", 20, 10, 80, 60, True), ("label", 30, 20, 40, 20, True),
        ))
        code, report, err = self.compare(
            picture((34, 24, 30, 10, (0, 0, 0))), picture(),
            "--reference-tree", shown, "--max-other-share", "0.01",
        )

        self.assertEqual(report["pictures"][0]["share"], 0)

    def strokes(self, left=30, width=1, lean=0, top=26):
        """A picture with ten upright strokes in a row, which lean to the right by some pixels."""
        return picture(*[
            (left + 4 * stroke + (lean * (9 - row)) // 9, top + row, width, 1, (0, 0, 0))
            for stroke in range(10) for row in range(10)
        ])

    def test_letters_at_another_place_or_of_another_shape_are_above(self):
        for changed, message in (
            ({"left": 50}, 'the letters of button "text" lie 20 pixels off'),
            ({"top": 31}, 'the letters of button "text" lie 5 pixels off'),
            ({"width": 2}, 'the letters of button "text" have another shape'),
            ({"lean": 2}, 'the letters of button "text" have another shape'),
        ):
            with self.subTest(changed=changed):
                shown = self.save("tree.json", tree(("button", 22, 16, 76, 40, True)))
                code, _report, err = self.compare(
                    self.strokes(), self.strokes(**changed), "--reference-tree", shown,
                    "--max-other-share", "1")

                self.assertEqual(code, 1, err)
                self.assertIn(message, err)

    def test_the_letters_of_a_cut_text_are_judged_where_it_shows(self):
        """A scroll area ends at 40, and the text of a button lies below it."""
        def drawn(top=34, ends=40):
            made = self.strokes(top=top)
            made.paste(WHITE, (20, ends, 100, 70))
            for at in range(6):
                made.paste((0, 0, 0), (40 + 5 * at, 60, 42 + 5 * at, 68))
            return made

        def label(name, shown):
            text = tree(("label", 22, 26, 76, 48, True))
            text["nodes"][0].update(shown and {"shown": dict(zip("xywh", shown))})
            return self.save(name, text)

        whole, cut = label("whole.json", {}), label("cut.json", (22, 26, 76, 14))
        deeper = label("deeper.json", (22, 26, 76, 20))

        def faults(candidate, reference_tree=cut, candidate_tree=cut):
            _code, _report, err = self.compare(
                drawn(), candidate, "--reference-tree", reference_tree,
                "--candidate-tree", candidate_tree,
                "--max-other-share", "1", "--max-ink-distance", "32")
            return err

        moved_below = drawn()
        moved_below.paste(WHITE, (20, 60, 100, 68))
        for at in range(6):
            moved_below.paste((0, 0, 0), (52 + 5 * at, 60, 54 + 5 * at, 68))
        about_letters = 'the letters of label "text"'
        self.assertIn(about_letters, faults(moved_below, whole, whole))
        self.assertNotIn(about_letters, faults(moved_below))
        self.assertIn(f"{about_letters} lie 4 pixels off", faults(drawn(top=30)))
        for trees in [(cut, whole), (whole, cut)]:
            self.assertIn(about_letters, faults(moved_below, *trees), "only one side cuts it")
        self.assertIn(about_letters, faults(drawn(ends=46), cut, deeper))

    def test_the_same_letters_one_pixel_off_are_within(self):
        shown = self.save("tree.json", tree(("button", 22, 16, 76, 40, True)))
        code, report, err = self.compare(
            self.strokes(), self.strokes(left=31, top=27), "--reference-tree", shown,
            "--max-other-share", "1")

        self.assertEqual(code, 0, err)
        self.assertEqual(report["ink"]["texts"][0]["letters"], {"off": 1, "elsewhere": 0})

    def words(self, changed=None, ink=(0, 0, 0), width=1, lean=0, strokes=4):
        """A picture with a long label of three lines. One of its words may be another one, and
        0 strokes leave it out."""
        drawn = []
        for word in range(36):
            is_changed = word == changed
            left, top = 24 + 24 * (word % 12), 20 + 16 * (word // 12)
            for stroke in range(strokes if is_changed else 4):
                for row in range(10):
                    drawn.append((
                        left + 4 * stroke + (lean * (9 - row) // 9 if is_changed else 0),
                        top + row, width if is_changed else 1, 1, ink if is_changed else (0, 0, 0)))
        made = Image.new("RGB", (320, 80), WHITE)
        for x, y, w, h, colour in drawn:
            made.paste(colour, (x, y, x + w, y + h))
        return made

    def test_one_word_of_a_long_label_that_is_another_is_above(self):
        shown = self.save("tree.json", tree(("label", 22, 18, 290, 48, True)))
        limits = ("--reference-tree", shown, "--max-ink-distance", "32")
        place = 'the word at 142, 34 of label "text"'
        for changed, message in (
            ({"strokes": 0}, f"the ink of {place} is 255 off (#000000, no ink)"),
            ({"ink": (90, 0, 0)}, f"the ink of {place} is 90 off (#000000, #5a0000)"),
            ({"width": 2}, f"the letters of {place} have another shape: "),
            ({"lean": 3}, f"the letters of {place} have another shape: "),
        ):
            with self.subTest(changed=changed):
                code, report, err = self.compare(
                    self.words(), self.words(changed=17, **changed), *limits)

                self.assertEqual(code, 1, err)
                self.assertEqual([message in it for it in report["above"]], [True], err)

        code, _report, err = self.compare(self.words(), self.words(changed=17), *limits)
        self.assertEqual(code, 0, err)

    def test_the_letters_at_the_top_of_a_high_input_are_judged(self):
        shown = self.save("tree.json", tree(("input", 22, 12, 76, 56, True)))
        code, _report, err = self.compare(
            self.strokes(top=21), self.strokes(top=21, lean=2), "--reference-tree", shown,
            "--max-other-share", "1")
        whole = self.compare(
            self.strokes(top=21), self.strokes(top=21), "--reference-tree", shown)[1]

        self.assertEqual(code, 1, err)
        self.assertEqual(whole["ink"]["texts"][0]["reference"], "#000000")

    def test_the_icon_in_a_button_and_the_arrow_of_a_dropdown_are_no_letters(self):
        for kind, icon in (("button", ("icon", 70, 25, 14, 14, True)), ("dropdown", None)):
            with self.subTest(kind=kind):
                nodes = [(kind, 22, 16, 76, 40, True)] + ([icon] if icon else [])
                shown = self.save("tree.json", tree(*nodes))
                word = [(28 + 4 * stroke, 30, 1, 10, (0, 0, 0)) for stroke in range(4)]
                code, report, _err = self.compare(
                    picture(*word, (72, 28, 8, 3, (0, 0, 0))),
                    picture(*word, (72, 28, 3, 8, (0, 0, 0))),
                    "--reference-tree", shown)

                self.assertEqual(report["ink"]["texts"][0]["letters"], {"off": 0, "elsewhere": 0})

    def dropdown(self, words=DARK, arrow=DARK, turned=False):
        """A dropdown with four strokes for its words and an arrow at its right end."""
        blocks = [(28 + 4 * at, 30, 2, 10, words) for at in range(4)] if words else []
        if arrow:
            blocks += [(82 + at, (39 if turned else 34) + (-at if turned else at), 10 - 2 * at, 1,
                        arrow) for at in range(5)]
        return picture(*blocks)

    def test_a_dropdown_whose_words_one_picture_lacks_is_above(self):
        described = tree(("dropdown", 22, 16, 76, 40, True))
        empty = tree(("dropdown", 22, 16, 76, 40, True))
        empty["nodes"][0]["text"] = None
        shown, unread = self.save("tree.json", described), self.save("empty.json", empty)
        for ink in (self.DARK, (0x40, 0x40, 0x40), (0x90, 0x90, 0x90)):
            full, bare = self.dropdown(ink, ink), self.dropdown(None, ink)
            for side, pictures, trees in (
                ("reference", (full, bare), (shown, unread)),
                ("candidate", (bare, full), (unread, shown)),
            ):
                for limits in (("--max-ink-distance", "32"), ("--max-other-share", "1")):
                    with self.subTest(ink=ink, side=side, limits=limits):
                        code, _report, err = self.compare(
                            *pictures, "--reference-tree", trees[0],
                            "--candidate-tree", trees[1], *limits)

                        self.assertEqual(code, 1, err)
                        self.assertIn(
                            f'the words of dropdown "text" are only in the {side}', err)

    def test_the_arrow_of_a_dropdown_is_judged_on_its_own(self):
        shown = self.save("tree.json", tree(("dropdown", 22, 16, 76, 40, True)))
        limits = ("--reference-tree", shown, "--max-ink-distance", "32")
        name = "the arrow of dropdown 76x40 at 22,16"
        for changed, message in (
            ({"arrow": None}, f"{name} is only in the reference"),
            ({"turned": True}, f"{name} is another drawing"),
            ({"arrow": (200, 0, 0)}, f"the ink of {name} is "),
        ):
            with self.subTest(changed=changed):
                code, _report, err = self.compare(
                    self.dropdown(), self.dropdown(**changed), *limits)

                self.assertEqual(code, 1, err)
                self.assertIn(message, err)

        code, _report, err = self.compare(self.dropdown(), self.dropdown(), *limits)
        self.assertEqual(code, 0, err)

    def test_words_of_a_tree_that_neither_picture_shows_are_above(self):
        for kind in ("label", "button", "input", "dropdown"):
            with self.subTest(kind=kind):
                described = tree((kind, 22, 16, 76, 40, True))
                described["nodes"][0]["color"] = "#202020ff"
                bare = self.dropdown(None, self.DARK if kind == "dropdown" else None)
                shown = self.save("tree.json", described)
                code, _report, err = self.compare(
                    bare, bare, "--reference-tree", shown, *self.WITH_LIMITS)

                self.assertEqual(code, 1, err)
                self.assertIn(f'the words of {kind} "text" are in neither picture', err)

        for name, changed in (
            ("no colour", {"color": "#00000000"}), ("that of the ground", {"color": "#ffffffff"}),
            ("blank", {"text": " \n"}), ("cut", {"shown": {"x": 22, "y": 16, "w": 76, "h": 3}}),
            ("not all in the picture", {"y": 70}),
        ):
            with self.subTest(name=name):
                described = tree(("label", 22, 16, 76, 40, True))
                described["nodes"][0].update(changed)
                shown = self.save("tree.json", described)
                code, _report, err = self.compare(
                    picture(), picture(), "--reference-tree", shown, *self.WITH_LIMITS)

                self.assertEqual(code, 0, err)

    def test_words_that_only_one_tree_and_one_picture_have_are_above(self):
        bare = tree(("button", 40, 20, 40, 40, True))
        bare["nodes"][0]["text"] = None
        trees = ("--reference-tree", self.save("bare.json", bare),
                 "--candidate-tree", self.save("words.json", tree(("button", 40, 20, 40, 40, True))))
        words = picture(*[(48 + 6 * step, 36, 2, 7, (0, 0, 0)) for step in range(4)])

        code, _report, err = self.compare(picture(), words, *trees, *self.WITH_LIMITS)

        self.assertEqual(code, 1)
        self.assertIn('the ink of button "text" is 255 off (no ink, #000000)', err)

    def test_a_line_in_a_text_that_one_picture_lacks_is_above(self):
        shown = self.save("tree.json", tree(("label", 30, 20, 60, 20, True)))
        text = [(36 + 6 * step, 24, 2, 5, (0, 0, 0)) for step in range(8)]
        lined = picture(*text, (36, 31, 44, 1, (0, 0, 0)))
        lower = picture(*text, (36, 32, 44, 1, (0, 0, 0)))
        limits = ("--reference-tree", shown, *self.WITH_LIMITS)

        code, _report, err = self.compare(lined, picture(*text), *limits)
        self.assertEqual(code, 1)
        self.assertIn('a line in label "text" is only in the reference', err)

        code, _report, err = self.compare(lined, lower, *limits)
        self.assertEqual(code, 0, err)

    def test_letters_near_a_missing_line_do_not_stand_for_it(self):
        shown = self.save("tree.json", tree(("label", 30, 20, 60, 20, True)))
        # The bars of letters in the rows where the other picture has its line.
        text = [(36 + 6 * step, 28, 5, 1, (0, 0, 0)) for step in range(8)]

        code, _report, err = self.compare(
            picture(*text, (36, 30, 48, 1, (0, 0, 0))), picture(*text),
            "--reference-tree", shown, *self.WITH_LIMITS,
        )

        self.assertEqual(code, 1)
        self.assertIn('a line in label "text" is only in the reference', err)

    def test_a_tolerance_that_is_no_distance_is_refused(self):
        for tolerance in ("-1", "256"):
            with self.subTest(tolerance=tolerance):
                code, report, err = self.compare(
                    picture(), picture(), "--tolerance", tolerance, "--max-share", "0"
                )

                self.assertEqual(code, 2)
                self.assertIsNone(report)
                self.assertIn("--tolerance", err)

    def test_a_limit_for_text_without_a_tree_is_refused(self):
        for option in ("--max-text-share", "--max-other-share", "--max-ink-distance"):
            with self.subTest(option=option):
                code, report, err = self.compare(picture(), picture(), option, "0")

                self.assertEqual(code, 2)
                self.assertIsNone(report)
                self.assertIn("tree", err)

    def test_a_picture_or_tree_that_cannot_be_read_is_refused(self):
        good = self.save("good.png", picture())
        text = self.folder / "text.png"
        text.write_text("no picture", encoding="utf-8")
        cases = {
            "missing reference": (self.folder / "none.png", good, ()),
            "missing candidate": (good, self.folder / "none.png", ()),
            "no picture": (good, text, ()),
            "missing tree": (good, good, ("--reference-tree", str(self.folder / "none.json"))),
            "no tree": (good, good, ("--candidate-tree", str(self.save("flat.json", {"a": 1})))),
        }
        for name, (reference, candidate, options) in cases.items():
            with self.subTest(name=name):
                code, report, err = self.run_on(reference, candidate, *options)

                self.assertEqual(code, 2)
                self.assertIsNone(report)
                self.assertFalse((self.out / "sheet.png").exists())
                self.assertIn("compare: ", err)

    def test_the_difference_picture_marks_what_differs(self):
        changed = picture((30, 20, 20, 10, (0, 0, 0)))

        _code, report, _err = self.compare(picture(), changed)

        difference = self.stored(report["files"]["difference"])
        self.assertEqual(difference.size, SIZE)
        red, green, blue = difference.getpixel((35, 25))
        self.assertGreater(red, green + 100)
        self.assertGreater(red, blue + 100)
        for same in ((5, 5), (60, 60)):
            red, green, blue = difference.getpixel(same)
            self.assertTrue(red == green == blue, (same, red, green, blue))
        # A frame goes around the cluster, 2 pixels outside it.
        for on_the_frame in ((28, 18), (40, 18), (51, 31), (28, 25)):
            red, green, blue = difference.getpixel(on_the_frame)
            self.assertGreater(blue, red + 100, on_the_frame)

    def test_the_sheet_holds_reference_candidate_and_difference_side_by_side(self):
        reference, changed = picture(), picture((30, 20, 20, 10, (0, 0, 0)))

        _code, report, _err = self.compare(reference, changed)

        sheet = self.stored(report["files"]["sheet"])
        panels = {panel["name"]: panel for panel in report["files"]["panels"]}
        self.assertEqual(list(panels), ["reference", "candidate", "difference"])

        def cut(name):
            panel = panels[name]
            box = (panel["x"], panel["y"], panel["x"] + panel["w"], panel["y"] + panel["h"])
            return sheet.crop(box)

        difference = self.stored(report["files"]["difference"])
        self.assertEqual(cut("reference").tobytes(), reference.tobytes())
        self.assertEqual(cut("candidate").tobytes(), changed.tobytes())
        self.assertEqual(cut("difference").tobytes(), difference.tobytes())
        self.assertLess(panels["reference"]["x"] + SIZE[0], panels["candidate"]["x"] + 1)
        self.assertLess(panels["candidate"]["x"] + SIZE[0], panels["difference"]["x"] + 1)

    def test_it_runs_as_a_script(self):
        reference = self.save("reference.png", picture())
        candidate = self.save("candidate.png", picture((30, 20, 20, 10, (0, 0, 0))))

        done = subprocess.run(
            [sys.executable, "-I", str(HERE / "compare.py"), str(reference), str(candidate),
             "--out", str(self.out), "--max-share", "0.01"],
            capture_output=True, text=True, encoding="utf-8", timeout=60,
        )

        self.assertEqual(done.returncode, 1, done.stderr)
        report = json.loads((self.out / "compare.json").read_text(encoding="utf-8"))
        self.assertEqual(report["reference"], str(reference))
        self.assertEqual(report["candidate"], str(candidate))
        self.assertEqual(report["limits"], {"max_share": 0.01, "max_text_share": None,
                                            "max_other_share": None,
                                            "max_ink_distance": None})
        self.assertIn("above", done.stderr)

    def test_an_option_that_does_not_exist_is_refused(self):
        code, report, err = self.compare(picture(), picture(), "--max-shair", "0.1")

        self.assertEqual(code, 2)
        self.assertIsNone(report)
        self.assertIn("--max-shair", err)


if __name__ == "__main__":
    unittest.main()
