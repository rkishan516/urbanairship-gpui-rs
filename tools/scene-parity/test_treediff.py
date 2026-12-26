"""What treediff.py says about two geometry trees.

    python -m unittest discover -s tools/scene-parity -p "test_treediff.py"
"""

import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import treediff

HERE = Path(__file__).resolve().parent


def node(kind, text, x, y, w, h, **members):
    is_text = kind in ("label", "button")
    made = {
        "path": members.pop("path", "0"),
        "kind": kind,
        "text": text,
        "x": x,
        "y": y,
        "w": w,
        "h": h,
        "color": "#ffffffff" if is_text else None,
        "background": None,
        "font_family": "Arial" if is_text else None,
        "font_size": 16 if is_text else None,
        "font_weight": 400 if is_text else None,
        "radius": 0,
        "opacity": 1,
        "visible": True,
    }
    made.update(members)
    return made


def tree(*nodes, **top):
    return {"viewport": {"w": 480, "h": 640}, "nodes": list(nodes), **top}


def modal(**title):
    """A modal as both tools would write it. `title` changes members of its heading."""
    return tree(
        node("shade", None, 0, 0, 480, 640, background="#00000080"),
        node("container", None, 60, 128, 360, 384, background="#ffffffff", radius=8),
        {**node("label", "Welcome", 80, 150, 320, 28), **title},
        node("label", "Thanks for booking.", 80, 190, 320, 40),
        node("button", "Continue", 80, 440, 320, 48, path="4", background="#0044ccff",
             radius=4),
    )


def modal_with(*nodes):
    made = modal()
    return {**made, "nodes": made["nodes"] + list(nodes)}


AUTO = {"style": "auto", "width": 1, "offset": 0, "color": "#101010ff"}
OF_A_SCROLL_AREA = {"style": "solid", "width": 2, "offset": -2, "color": "#0078d7ff"}
OF_THE_PAGE = {"style": "solid", "width": 2, "offset": 2, "color": "#5b5bd6ff"}


class Trees(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="treediff-test-")
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def write(self, name, content):
        path = self.folder / name
        text = content if isinstance(content, str) else json.dumps(content)
        path.write_text(text, encoding="utf-8")
        return path

    def run_on(self, reference, candidate, *options):
        """The exit code, the report that went to standard output, and standard error."""
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = treediff.main([str(reference), str(candidate), *options])
        report = json.loads(out.getvalue()) if out.getvalue().strip() else None
        return code, report, err.getvalue()

    def diff(self, reference, candidate, *options):
        return self.run_on(
            self.write("reference.json", reference), self.write("candidate.json", candidate),
            *options,
        )

    def differences(self, reference, candidate, *options):
        """For each pair that differs, its text or kind and what differs in it."""
        _code, report, _err = self.diff(reference, candidate, *options)
        return {
            pair["text"] or pair["kind"]: pair["differences"] for pair in report["differing"]
        }

    def test_two_trees_that_say_the_same_are_the_same(self):
        code, report, _err = self.diff(modal(), modal())

        self.assertEqual(code, 0)
        self.assertEqual(report["verdict"], "same")
        self.assertEqual(report["differing"], [])
        self.assertEqual(report["only_reference"], [])
        self.assertEqual(report["only_candidate"], [])
        self.assertEqual(report["nodes"], {"reference": 5, "candidate": 5, "paired": 5})

    def test_a_node_at_another_place_is_reported_with_the_distance(self):
        code, report, _err = self.diff(modal(), modal(x=84, y=150.5))

        self.assertEqual(code, 1)
        self.assertEqual(report["verdict"], "different")
        self.assertEqual(len(report["differing"]), 1)
        pair = report["differing"][0]
        self.assertEqual((pair["kind"], pair["text"]), ("label", "Welcome"))
        self.assertEqual(pair["differences"], {"x": {"reference": 80, "candidate": 84, "by": 4}})

    def test_a_node_of_another_size_is_reported(self):
        self.assertEqual(
            self.differences(modal(), modal(w=300, h=31)),
            {"Welcome": {
                "w": {"reference": 320, "candidate": 300, "by": -20},
                "h": {"reference": 28, "candidate": 31, "by": 3},
            }},
        )

    def test_the_tolerance_for_places_comes_from_the_command_line(self):
        moved = modal(x=84)

        self.assertEqual(self.diff(modal(), moved, "--tolerance", "4")[0], 0)
        self.assertEqual(self.diff(modal(), moved, "--tolerance", "3.5")[0], 1)

    def test_another_colour_of_the_text_is_reported(self):
        self.assertEqual(
            self.differences(modal(), modal(color="#fffffeff")),
            {"Welcome": {"color": {"reference": "#ffffffff", "candidate": "#fffffeff", "by": 1}}},
        )
        self.assertEqual(
            self.diff(modal(), modal(color="#fffffeff"), "--colour-tolerance", "1")[0], 0
        )

    def test_colours_are_the_same_however_they_are_spelled(self):
        self.assertEqual(self.diff(modal(color="#FFFFFF"), modal(color="#ffffffff"))[0], 0)

    def test_another_background_is_reported_and_so_is_one_that_is_missing(self):
        reference = tree(node("button", "Continue", 80, 440, 320, 48, background="#0044ccff"))
        other = tree(node("button", "Continue", 80, 440, 320, 48, background="#0044ddff"))
        none = tree(node("button", "Continue", 80, 440, 320, 48, background=None))

        self.assertEqual(
            self.differences(reference, other),
            {"Continue": {
                "background": {"reference": "#0044ccff", "candidate": "#0044ddff", "by": 17}
            }},
        )
        self.assertEqual(
            self.differences(reference, none),
            {"Continue": {"background": {"reference": "#0044ccff", "candidate": None}}},
        )

    def test_the_first_font_of_each_list_is_compared(self):
        listed = modal(font_family='"Geo", casual, sans-serif')

        self.assertEqual(self.diff(listed, modal(font_family="geo"))[0], 0)
        self.assertEqual(
            self.differences(listed, modal(font_family="casual")),
            {"Welcome": {"font_family": {"reference": "geo", "candidate": "casual"}}},
        )

    def test_another_size_or_weight_of_the_text_is_reported(self):
        self.assertEqual(
            self.differences(modal(font_size=20, font_weight="700"), modal(font_size=18)),
            {"Welcome": {
                "font_size": {"reference": 20, "candidate": 18, "by": -2},
                "font_weight": {"reference": 700, "candidate": 400, "by": -300},
            }},
        )
        self.assertEqual(self.diff(modal(font_weight="400"), modal(font_weight=400))[0], 0)
        self.assertEqual(self.diff(modal(font_size=16.4), modal())[0], 0)

    def test_each_corner_is_compared(self):
        for at in range(4):
            with self.subTest(corner=at):
                other = [12, 12, 12, 12]
                other[at] = 0
                told = {"reference": [12, 12, 12, 12], "candidate": other, "by": -12}
                self.assertEqual(
                    self.differences(modal(radius=[12, 12, 12, 12]), modal(radius=other)),
                    {"Welcome": {"radius": told}},
                )
        self.assertEqual(self.diff(modal(radius=[12, 12, 0, 0]), modal(radius=[12.5, 12, 0, 0]))[0], 0)
        self.assertEqual(self.diff(modal(radius=[8, 8, 8, 8]), modal(radius=8))[0], 0)

    def test_a_corner_that_is_wider_than_high_is_no_round_one(self):
        oval, round_one = [[20, 8], 8, 8, 8], [8, 8, 8, 8]

        self.assertEqual(
            self.differences(modal(radius=oval), modal(radius=round_one)),
            {"Welcome": {"radius": {"reference": oval, "candidate": round_one, "by": -12}}},
        )
        self.assertEqual(self.diff(modal(radius=oval), modal(radius=oval))[0], 0)

    def test_the_corners_of_an_image_are_those_of_its_picture_and_of_the_box_behind_it(self):
        def photo(radius, behind=None):
            boxes = [] if behind is None else [
                node("container", None, 60, 150, 200, 100, background="#eeeeeeff", radius=behind)]
            return tree(*boxes, node("image", "A boat", 60, 150, 200, 100, radius=radius))

        def filled(radius):
            made = photo(radius)
            made["nodes"][0]["background"] = "#eeeeeeff"
            return made

        square, one_round = [0, 0, 0, 0], [12, 0, 0, 0]
        for other in (one_round, [12] * 4, [0, 0, 0, 1]):
            self.assertEqual(self.diff(photo(square), photo(other))[0], 1, other)
            self.assertEqual(self.diff(photo(other), photo(square))[0], 1, other)

        unknown = [None, 0, 0, 0]
        code, report, _err = self.diff(photo(square), photo(unknown))
        self.assertEqual((code, report["not_compared"]), (0, {"radius": 1}))
        self.assertEqual(self.diff(photo([0, 0, 0, 12]), photo(unknown))[0], 1)

        for reference, picture, behind, code in (
            (12, 12, 12, 0), (12, 12, 0, 1), (12, 0, 12, 1), (0, 12, 0, 1), (0, 0, 12, 1),
            (12, [None] * 4, 12, 0), (12, [None] * 4, 0, 1),
        ):
            with self.subTest(reference=reference, picture=picture, behind=behind):
                self.assertEqual(
                    self.diff(filled(reference), photo(picture, behind))[0], code)

    def test_another_radius_or_opacity_is_reported(self):
        self.assertEqual(
            self.differences(modal(radius=6, opacity=0.5), modal()),
            {"Welcome": {
                "radius": {"reference": [6, 6, 6, 6], "candidate": [0, 0, 0, 0], "by": -6},
                "opacity": {"reference": 0.5, "candidate": 1, "by": 0.5},
            }},
        )

    def test_a_mark_or_a_picture_that_only_one_side_has_is_reported(self):
        def scene(checked, loaded):
            return tree(
                node("checkbox", "Morning", 80, 150, 24, 24, checked=checked),
                node("image", "A boat", 80, 190, 50, 50, loaded=loaded),
            )

        self.assertEqual(
            self.differences(scene("false", True), scene("true", False)),
            {
                "Morning": {"checked": {"reference": "false", "candidate": "true"}},
                "A boat": {"loaded": {"reference": True, "candidate": False}},
            },
        )
        code, report, _err = self.diff(scene("true", True), scene(None, None))
        self.assertEqual(code, 0)
        self.assertEqual(report["not_compared"], {"checked": 1, "loaded": 1})

    def test_what_one_side_could_not_read_is_counted_and_is_not_a_difference(self):
        unread = modal(opacity=None, radius=None, color=None, font_size=None)

        code, report, _err = self.diff(modal(), unread)

        self.assertEqual(code, 0)
        self.assertEqual(
            report["not_compared"], {"color": 1, "font_size": 1, "radius": 1, "opacity": 1}
        )

    def test_a_node_that_one_side_lacks_is_reported(self):
        more = modal()
        more["nodes"].append(node("label", "Terms apply", 80, 500, 320, 16))

        code, report, _err = self.diff(more, modal())
        self.assertEqual(code, 1)
        self.assertEqual([lone["text"] for lone in report["only_reference"]], ["Terms apply"])
        self.assertEqual(report["only_candidate"], [])
        self.assertEqual(report["only_reference"][0]["x"], 80)

        code, report, _err = self.diff(modal(), more)
        self.assertEqual(code, 1)
        self.assertEqual(report["only_reference"], [])
        self.assertEqual([lone["text"] for lone in report["only_candidate"]], ["Terms apply"])

    def test_nodes_are_paired_by_their_text_when_the_order_differs(self):
        reordered = modal()
        reordered["nodes"].insert(2, reordered["nodes"].pop(4))

        code, report, _err = self.diff(modal(), reordered)

        self.assertEqual(code, 0)
        self.assertEqual(report["nodes"]["paired"], 5)
        self.assertEqual([pair["text"] for pair in report["out_of_order"]], ["Continue"])

    def test_equal_texts_in_another_order_are_paired_with_the_nearest(self):
        rows = [node("label", text, 10, 10 + 30 * at, 50, 20)
                for at, text in enumerate(("Tides", "Tides", "Sails", "Maps", "Ropes"))]
        tides, more_tides, *others = rows

        code, report, _err = self.diff(
            tree(tides, more_tides, *others), tree(*others, more_tides, tides))

        self.assertEqual((code, report["differing"]), (0, []))

    def two_boxes(self, first, second, **top):
        """A photo, two boxes over it in this order, and the words on them."""
        return tree(
            node("image", "A pier", 40, 90, 400, 190, loaded=True), first, second,
            node("label", "New", 60, 100, 40, 14), **top,
        )

    def test_two_boxes_that_overlap_in_the_other_order_are_a_difference(self):
        amber = node("container", None, 340, 160, 70, 50, background="#ffe9a866")
        for name, over in (
            ("a clear box", node("container", None, 330, 180, 50, 30, background="#2060ff99")),
            ("a filled one", node("container", None, 330, 180, 50, 30, background="#2060ffff")),
            ("a button", node("button", "Go", 330, 180, 50, 30, background="#2060ff99")),
            ("a photo", node("image", "A boat", 330, 180, 50, 30, loaded=True)),
        ):
            for turn in (1, -1):
                with self.subTest(name, turn=turn):
                    trees = (self.two_boxes(amber, over), self.two_boxes(over, amber))[::turn]

                    code, report, err = self.diff(*trees)

                    self.assertEqual(code, 1)
                    self.assertEqual(report["verdict"], "different")
                    self.assertEqual(report["differing"], [])
                    self.assertEqual(len(report["covering"]), 1)
                    self.assertIn("1 overlap in the other order", err)

    def test_the_order_of_what_does_not_cover_each_other_is_no_difference(self):
        amber = node("container", None, 340, 160, 70, 50, background="#ffe9a866")

        def box(x=330, y=180, background="#2060ff99", **members):
            return node("container", None, x, y, 50, 30, background=background, **members)

        for name, other in (
            ("beside it", box(x=290)),
            ("a row of pixels in common", box(y=209)),
            ("no fill", box(background=None)),
            ("a fill of nothing", box(background="#2060ff00")),
            ("the same colour", box(background="#ffe9a866")),
            ("out of sight", box(visible=False)),
        ):
            with self.subTest(name):
                code, report, _err = self.diff(
                    self.two_boxes(amber, other), self.two_boxes(other, amber))

                self.assertEqual(code, 0)
                self.assertEqual(report["covering"], [])
                self.assertEqual(len(report["out_of_order"]), 1)

    def test_two_nodes_that_changed_places_are_paired_by_their_text(self):
        reference = tree(
            node("button", "Yes", 80, 400, 150, 48), node("button", "No", 250, 400, 150, 48)
        )
        candidate = tree(
            node("button", "No", 80, 400, 150, 48), node("button", "Yes", 250, 400, 150, 48)
        )

        code, report, _err = self.diff(reference, candidate)

        self.assertEqual(code, 1)
        self.assertEqual(report["only_reference"] + report["only_candidate"], [])
        self.assertEqual(
            {pair["text"]: pair["differences"] for pair in report["differing"]},
            {
                "Yes": {"x": {"reference": 80, "candidate": 250, "by": 170}},
                "No": {"x": {"reference": 250, "candidate": 80, "by": -170}},
            },
        )

    def test_a_node_that_moved_up_into_the_place_of_another_is_still_itself(self):
        reference = tree(
            node("label", "One", 80, 100, 320, 20), node("label", "Two", 80, 130, 320, 20)
        )
        candidate = tree(node("label", "Two", 80, 100, 320, 20))

        code, report, _err = self.diff(reference, candidate)

        self.assertEqual(code, 1)
        self.assertEqual([lone["text"] for lone in report["only_reference"]], ["One"])
        self.assertEqual(
            {pair["text"]: pair["differences"] for pair in report["differing"]},
            {"Two": {"y": {"reference": 130, "candidate": 100, "by": -30}}},
        )

    def test_two_texts_at_two_places_are_two_nodes(self):
        reference = tree(node("label", "Alpha", 80, 100, 320, 20))
        candidate = tree(node("label", "Beta", 80, 300, 320, 20))

        code, report, _err = self.diff(reference, candidate)

        self.assertEqual(code, 1)
        self.assertEqual(report["differing"], [])
        self.assertEqual([lone["text"] for lone in report["only_reference"]], ["Alpha"])
        self.assertEqual([lone["text"] for lone in report["only_candidate"]], ["Beta"])

    def test_a_control_that_lost_its_name_is_a_difference(self):
        def closed_by(name):
            return tree(node("button", name, 400, 10, 48, 48), node("label", "Welcome", 0, 0, 90, 20))

        for reference, candidate in (("Close", ""), ("", "Close")):
            with self.subTest(reference=reference, candidate=candidate):
                code, report, err = self.diff(closed_by(reference), closed_by(candidate))

                self.assertEqual(code, 1, err)
                self.assertEqual(
                    [pair["differences"] for pair in report["differing"]],
                    [{"text": {"reference": reference, "candidate": candidate}}],
                )
                self.assertEqual(report["not_compared"], {})

    def test_the_name_of_a_field_is_compared_with_the_name_and_what_is_in_it_with_that(self):
        def field(text, **members):
            return tree(node("input", text, 80, 440, 320, 48, **members))

        for text, name, other_text, other_name, told in (
            ("Harbor", "Your harbor", "Harbor", "Your harbor", {}),
            ("Harbor", "", "Harbor", "", {}),
            ("Harbor", "Your harbor", "Harbor", "",
             {"name": {"reference": "Your harbor", "candidate": ""}}),
            ("Harbor", "Your harbor", "Your harbor", "Your harbor",
             {"text": {"reference": "Harbor", "candidate": "Your harbor"}}),
        ):
            with self.subTest(text=text, name=name, other_text=other_text, other_name=other_name):
                code, report, _ = self.diff(
                    field(text, name=name), field(other_text, name=other_name)
                )
                found = report["differing"][0]["differences"] if report["differing"] else {}
                self.assertEqual((code, found), (1 if told else 0, told))

        code, report, _ = self.diff(field("Harbor", name="Your harbor"), field("Harbor", name=None))
        self.assertEqual((code, report["not_compared"]), (0, {"name": 1}))

    def test_a_field_with_nothing_written_in_it_is_not_one_with_unknown_words(self):
        for kind in ("dropdown", "input"):
            for one, other, code in (
                ("", None, 1), (None, "", 1), ("Harbor", "", 1), ("Harbor", None, 0), ("", "", 0),
            ):
                with self.subTest(kind=kind, one=one, other=other):
                    found, report, _err = self.diff(
                        tree(node(kind, one, 10, 10, 200, 40)),
                        tree(node(kind, other, 10, 10, 200, 40)))

                    self.assertEqual(found, code)
                    told = report["differing"][0]["differences"] if code else {}
                    self.assertEqual(
                        told, {"text": {"reference": one, "candidate": other}} if code else {})

            hidden = [tree(node("label", "Hello", 10, 80, 50, 20),
                           node(kind, text, 10, 10, 200, 40, visible=False)) for text in ("", None)]
            self.assertEqual(self.diff(*hidden)[0], 0)
        self.assertEqual(self.diff(tree(node("button", "", 10, 10, 200, 40)),
                                   tree(node("button", None, 10, 10, 200, 40)))[0], 0)

    def test_a_name_that_could_not_be_read_is_counted_and_not_compared(self):
        code, report, err = self.diff(modal(), modal(text=None))

        self.assertEqual(code, 0, err)
        self.assertEqual(report["not_compared"], {"text": 1})

    def test_nodes_with_the_same_text_are_paired_in_their_order(self):
        reference = tree(
            node("label", "Yes", 10, 10, 50, 20), node("label", "Yes", 10, 110, 50, 20)
        )
        candidate = tree(
            node("label", "Yes", 10, 10, 50, 20), node("label", "Yes", 10, 140, 50, 20)
        )

        code, report, _err = self.diff(reference, candidate)

        self.assertEqual(code, 1)
        self.assertEqual(
            [pair["differences"] for pair in report["differing"]],
            [{"y": {"reference": 110, "candidate": 140, "by": 30}}],
        )

    def test_a_text_is_no_partner_of_the_same_text_on_a_hidden_page(self):
        def pages(*nodes):
            return tree(node("label", "Harbor", 10, 10, 50, 20), *nodes)

        dot = node("container", None, 100, 60, 8, 8, background="#101820")
        hidden = node("label", "Harbor", 170, 10, 50, 20, visible=False)
        of_another_pager = node("label", "Harbor", 200, 14, 50, 20)

        code, report, _err = self.diff(
            pages(hidden, dot, of_another_pager), pages(of_another_pager, dot))

        self.assertEqual((code, report["differing"]), (0, []))
        self.assertEqual(len(report["hidden_only_reference"]), 1)

    def test_how_a_text_is_broken_into_lines_does_not_matter(self):
        reference = tree(node("label", "  Thanks for\n   booking. ", 80, 190, 320, 40))
        candidate = tree(node("label", "Thanks for booking.", 80, 190, 320, 40))

        self.assertEqual(self.diff(reference, candidate)[0], 0)

    def test_another_text_at_the_same_place_is_one_node_with_another_text(self):
        reference = tree(node("button", "Close", 400, 20, 40, 40))
        candidate = tree(node("button", "Dismiss", 401, 20, 40, 40))

        code, report, _err = self.diff(reference, candidate)

        self.assertEqual(code, 1)
        self.assertEqual(report["only_reference"], [])
        self.assertEqual(
            [pair["differences"] for pair in report["differing"]],
            [{"text": {"reference": "Close", "candidate": "Dismiss"}}],
        )

    def test_of_several_alike_the_one_at_the_same_place_is_the_pair(self):
        reference = tree(
            node("container", None, 0, 0, 480, 100, background="#ffffffff"),
            node("container", None, 60, 128, 360, 384, background="#ffffffff"),
        )
        candidate = tree(node("container", None, 60, 128, 360, 384, background="#ffffffff"))

        code, report, _err = self.diff(reference, candidate)

        self.assertEqual(code, 1)
        self.assertEqual(report["differing"], [])
        self.assertEqual([lone["y"] for lone in report["only_reference"]], [0])

    def test_a_node_that_paints_after_its_children_is_still_paired(self):
        frame_first = tree(
            node("container", None, 60, 128, 360, 384), node("label", "Welcome", 80, 150, 320, 28)
        )
        frame_last = tree(
            node("label", "Welcome", 80, 150, 320, 28), node("container", None, 60, 128, 360, 384)
        )

        for reference, candidate in ((frame_first, frame_last), (frame_last, frame_first)):
            with self.subTest(reference=[each["kind"] for each in reference["nodes"]]):
                code, report, _err = self.diff(reference, candidate)

                self.assertEqual(code, 0)
                self.assertEqual(report["nodes"]["paired"], 2)
                self.assertEqual([pair["kind"] for pair in report["out_of_order"]], ["container"])

    def test_a_box_is_no_partner_of_a_hidden_one_at_another_place(self):
        page = node("container", None, 0, 300, 480, 200, background="#112233ff")
        frame = node("container", None, 0, 50, 480, 200)
        hidden = node("container", None, 480, 50, 480, 200, visible=False)

        code, report, _err = self.diff(tree(frame, page, hidden), tree(page, frame))

        self.assertEqual(code, 0, report)
        self.assertEqual(report["nodes"]["paired"], 2)
        self.assertEqual([lone["x"] for lone in report["hidden_only_reference"]], [480])

    def test_a_box_that_moved_away_is_reported_with_the_distance(self):
        def dots(second):
            return tree(modal()["nodes"][1], *(
                node("container", None, x, 490, 8, 8, background="#888888ff", radius=4)
                for x in (220, second)
            ))

        self.assertEqual(
            self.differences(dots(234), dots(254)),
            {"container": {"x": {"reference": 234, "candidate": 254, "by": 20}}},
        )

    def test_a_box_that_only_one_side_shows_is_no_partner_of_a_hidden_one(self):
        behind = modal()["nodes"][1]
        shown = node("container", None, 20, 20, 30, 30, background="#ff0000ff")
        hidden = {**shown, "x": 500, "visible": False}

        code, report, _err = self.diff(tree(behind, hidden), tree(behind, shown))

        self.assertEqual(code, 1)
        self.assertEqual([lone["x"] for lone in report["only_candidate"]], [20])
        self.assertEqual([lone["x"] for lone in report["hidden_only_reference"]], [500])

    def ringed(self, *outlines):
        """The modal of the Web SDK, whose button has these outlines."""
        button = {"path": "4", "x": 80, "y": 440, "w": 320, "h": 48}
        return {**modal(), "rings": [{**button, **outline} for outline in outlines]}

    def boxed(self, *rooms, radius=4, **members):
        """The modal of scene_shot with a box this far around the button for each of `rooms`."""
        return tree(*modal()["nodes"], *(
            node("container", None, 80 - room, 440 - room, 320 + 2 * room, 48 + 2 * room,
                 path=f"q{room}", radius=radius, **members)
            for room in rooms
        ))

    def test_the_box_right_below_a_picture_may_be_the_fill_of_the_picture(self):
        """The web writes the fill of an image on the image, and scene_shot always apart."""
        at = (52, 165, 376, 160)
        fill = {"background": "#20a060ff", "radius": [16, 16, 16, 16]}
        picture, box = node("image", "A boat", *at), node("container", None, *at, **fill)
        picture["radius"] = fill["radius"]
        filled = {**picture, **fill}
        self.assertEqual(self.diff(tree(filled), tree(box, picture))[0], 0)
        self.assertEqual(self.diff(tree(box, picture), tree(box, picture))[0], 0)
        self.assertEqual(self.diff(tree(filled), tree(picture, box))[0], 1, "it covers the picture")
        self.assertEqual(self.diff(tree(picture), tree(box, picture))[0], 1)
        moved = {**box, "x": 54, "w": 374}
        self.assertEqual(self.diff(tree(filled), tree(moved, picture))[0], 1)

    def test_a_box_around_a_control_in_one_tree_only_is_a_difference(self):
        for name, box in (
            ("a frame of one pixel", self.boxed(1)),
            ("a frame of three pixels", self.boxed(3)),
            ("the two lines of a focus ring", self.boxed(2, 1)),
            ("the border of a container",
             self.boxed(2, border={"width": 1, "color": "#000000ff"})),
        ):
            for only_in, sides in (
                ("candidate", (self.ringed(), box)), ("reference", (box, modal()))
            ):
                with self.subTest(name=name, only_in=only_in):
                    code, report, err = self.diff(*sides)
                    self.assertEqual((code, report["rings"]), (1, []), err)
                    self.assertTrue(report[f"only_{only_in}"])

    def test_a_focus_ring_that_both_draw_is_left_to_compare_py(self):
        for name, outline, rooms, radius in (
            ("the browser's own", AUTO, (2, 1), 5),
            ("the browser's own over a border", AUTO, (1, 0), 5),
            ("one of the page", OF_THE_PAGE, (4,), 8),
            ("one inside of the edge", {**OF_THE_PAGE, "offset": -4}, (-2,), 2),
        ):
            with self.subTest(name=name):
                here = self.boxed(*rooms, radius=radius)
                code, report, err = self.diff(self.ringed(outline), here)
                self.assertEqual((code, [it["in"] for it in report["rings"]]), (0, ["both"]), err)
                self.assertIn("1 focus ring in both, whose look compare.py judges", err)

    def test_a_focus_ring_tells_how_round_a_button_without_a_fill_is(self):
        """scene_shot cannot tell the corners of such a button, and its ring follows them."""
        at = (80, 440, 320, 48)

        def sides(outline, rooms, corner, drawn):
            web = tree(node("button", "Close", *at, radius=corner))
            here = tree(node("button", "Close", *at, radius=None), *(
                node("container", None, 80 - by, 440 - by, 320 + 2 * by, 48 + 2 * by,
                     radius=drawn, path=f"q{by}") for by in rooms))
            return {**web, "rings": [{"path": "0", "x": 80, "y": 440, "w": 320, "h": 48,
                                      **outline}]}, here

        for outline, rooms, corner, drawn, differs in (
            (AUTO, (2, 1), 0, 4, False),
            (AUTO, (2, 1), 12, 13, False),
            (AUTO, (2, 1), 0, 13, True),
            (AUTO, (2, 1), 12, 4, True),
            (AUTO, (2, 1), [12, 12, 0, 12], [13, 13, 4, 13], False),
            (AUTO, (2, 1), [12, 12, 0, 12], 13, True),
            (AUTO, (2, 1), 24, [[25, 25]] * 4, False),
            (OF_THE_PAGE, (4,), 0, 0, False),
            (OF_THE_PAGE, (4,), 6, 10, False),
            (OF_THE_PAGE, (4,), 0, 4, True),
            (OF_THE_PAGE, (4,), 24, 28, False),
        ):
            with self.subTest(outline=outline["style"], corner=corner, drawn=drawn):
                web, here = sides(outline, rooms, corner, drawn)
                for pair in ((web, here), (here, web)):
                    code, report, err = self.diff(*pair)
                    self.assertEqual(code, int(differs), err)
                    told = [(it["kind"], it["text"], list(it["differences"]))
                            for it in report["differing"]]
                    self.assertEqual(told, [("ring", "Close", ["radius"])] * differs)

    def test_the_ring_of_a_drawn_control_follows_its_square_box(self):
        """The Web SDK draws the circle of a radio in an svg, whose ring the browser rounds by 4."""
        at = {"path": "1", "x": 68, "y": 274, "w": 40, "h": 40}
        circle = {"background": "#ffffffff", "radius": [20] * 4}
        web = {**tree(node("radio", "", *(at[it] for it in "xywh"), path="1", **circle,
                           tag="svg")), "rings": [{**at, **AUTO}]}
        for corner, code in ((4, 0), (21, 1)):
            with self.subTest(corner=corner):
                here = tree(node("radio", "", *(at[it] for it in "xywh"), **circle), *(
                    node("container", None, 68 - by, 274 - by, 40 + 2 * by, 40 + 2 * by,
                         radius=[corner] * 4) for by in (2, 1)))
                found, _report, err = self.diff(web, here)
                self.assertEqual(found, code, err)

    def test_the_inner_line_of_a_ring_may_be_told_on_a_control_without_a_fill(self):
        """scene_shot gives a control the corners of the line that lies within a pixel of it when no
        fill does, and lists the outer line alone."""
        at = {"path": "1", "x": 68, "y": 274, "w": 40, "h": 40}
        place = [at[it] for it in "xywh"]
        for kind in ("checkbox", "radio"):
            web = {**tree(node(kind, "", *place, radius=[0] * 4, tag="svg")),
                   "rings": [{**at, **AUTO}]}
            for name, corner, members, by, code in (
                ("the outer line", 4, {}, 2, 0),
                ("no corners on the control", 0, {}, 2, 1),
                ("a control with a fill", 4, {"background": "#ffffffff"}, 2, 1),
                ("a line that is no part of a ring", 4, {}, 6, 1),
            ):
                with self.subTest(kind=kind, name=name):
                    here = tree(
                        node("container", None, 68 - by, 274 - by, 40 + 2 * by, 40 + 2 * by,
                             radius=[4] * 4),
                        node(kind, "", *place, radius=[corner] * 4, **members))
                    found, report, err = self.diff(web, here)
                    self.assertEqual(found, code, err)
                    if not code:
                        self.assertEqual([it["in"] for it in report["rings"]], ["both"])

    def test_a_focus_ring_whose_corners_cannot_be_told_is_counted(self):
        web, here = self.ringed({**AUTO, "path": "elsewhere"}), self.boxed(2, 1, radius=13)
        code, report, _err = self.diff(web, here)
        self.assertEqual((code, report["not_compared"].get("radius")), (0, 2), "both lines")

    def test_the_lines_around_a_card_are_not_taken_for_the_card(self):
        page = {"x": 40, "y": 0, "w": 400, "h": 640}
        card = node("container", None, *page.values(), background="#000000ff", radius=11)
        lines = [node("container", None, 40 - by, -by, 400 + 2 * by, 640 + 2 * by, radius=4)
                 for by in (2, 0)]
        web = {**tree(card), "rings": [{**page, **AUTO}]}
        code, report, err = self.diff(web, tree(*lines, card))
        self.assertEqual((code, [it["in"] for it in report["rings"]]), (0, ["both"]), err)
        code, _, err = self.diff(web, tree(*lines, {**card, "background": "#303030ff"}))
        self.assertEqual(code, 1, err)

    def test_a_focus_ring_excuses_no_other_box(self):
        for outline, rooms, radius, left in (
            (AUTO, (3, 2, 1), 5, ["q3"]), (AUTO, (3,), 5, ["q3"]), (OF_THE_PAGE, (4, 2), 8, ["q2"]),
        ):
            with self.subTest(outline=outline, rooms=rooms):
                here = self.boxed(*rooms, radius=radius)
                code, report, _ = self.diff(self.ringed(outline), here)
                self.assertEqual(code, 1)
                self.assertEqual([it["path"] for it in report["only_candidate"]], left)

    def test_only_the_rings_that_scene_shot_is_known_to_leave_out_are_no_difference(self):
        for outline, code, listed, told in (
            (AUTO, 0, ["reference"], []),
            (OF_A_SCROLL_AREA, 0, ["reference"], []),
            (OF_THE_PAGE, 1, [], ["ring"]),
        ):
            with self.subTest(outline=outline):
                found, report, err = self.diff(self.ringed(outline), modal())
                self.assertEqual(found, code, err)
                self.assertEqual([it["in"] for it in report["rings"]], listed)
                self.assertEqual([it["kind"] for it in report["only_reference"]], told)
                said = "1 focus ring only in the reference, which compare.py judges"
                self.assertEqual(said in err, code == 0)

    def test_two_trees_of_the_web_sdk_have_the_same_rings_or_differ(self):
        self.assertEqual(self.diff(self.ringed(AUTO), self.ringed(AUTO))[0], 0)
        self.assertEqual(self.diff(self.ringed(AUTO), self.ringed())[0], 1)
        self.assertEqual(self.diff(self.ringed(), self.ringed(AUTO))[0], 1)
        pale = {**OF_THE_PAGE, "color": "#dcdcdcff"}
        self.assertEqual(self.diff(self.ringed(OF_THE_PAGE), self.ringed(pale))[0], 1)

    def test_the_box_at_the_place_of_a_label_is_the_background_of_the_label(self):
        behind = modal()["nodes"][1]
        plain = node("label", "Everything counts", 80, 200, 200, 24)
        filled = {**plain, "background": "#ffe27aff"}

        def mark(**members):
            return node("container", None, 80, 201.4, 200, 21.2,
                        **{"background": "#ffe27aff", **members})

        for name, one, other, code, differences in (
            ("equal", [plain, mark()], [filled], 0, []),
            ("another colour", [plain, mark(background="#ff0000ff")], [filled], 1,
             [{"background": {"reference": "#ff0000ff", "candidate": "#ffe27aff", "by": 226}}]),
            ("no mark", [plain], [filled], 1,
             [{"background": {"reference": None, "candidate": "#ffe27aff"}}]),
        ):
            for turned in (False, True):
                with self.subTest(name, turned=turned):
                    trees = [tree(behind, *one), tree(behind, *other)]
                    got, report, _err = self.diff(*(reversed(trees) if turned else trees))
                    self.assertEqual(got, code, report)
                    if not turned:
                        self.assertEqual(
                            [pair["differences"] for pair in report["differing"]], differences)
                    self.assertEqual(report["only_reference"] + report["only_candidate"], [])

        code, report, _err = self.diff(
            tree(behind, plain, {**mark(), "w": 120}), tree(behind, filled))
        self.assertEqual(code, 1)
        self.assertEqual(len(report["only_reference"]), 1, "half of the words are marked")

    def test_a_drawing_smaller_than_its_node_is_left_to_the_pictures(self):
        """The Web SDK tool tells the box of a dot and of a control, and a fill only when it covers
        that box. scene_shot tells the dot that was painted, and a fill up to 1 px from the edge."""
        def web(kind, side, **members):
            return node(kind, None, 216, 448, side, side, **{"tag": "svg", **members})

        for side in (10, 9.6, 6):
            with self.subTest(dot=side):
                at = (216 + (12 - side) / 2, 448 + (12 - side) / 2)
                painted = node("container", None, *at, side, side, background="#1b2430ff",
                               radius=[side / 2] * 4)
                box = web("container", 12, tag="div", radius=None)
                _code, report, _err = self.diff(modal_with(box), modal_with(painted))
                self.assertEqual((report["verdict"], report["differing"]), ("same", []))
                self.assertGreaterEqual(report["not_compared"]["background"], 1)

        painted = node("checkbox", None, 216, 448, 24, 24, background="#ffffffff", radius=[4] * 4)
        _code, report, _err = self.diff(modal_with(web("checkbox", 24, radius=[0] * 4)), modal_with(painted))
        self.assertEqual((report["verdict"], report["differing"]), ("same", []))

    def test_a_drawing_that_its_node_tells_is_still_compared(self):
        dot = node("container", None, 216, 448, 12, 12, tag="div", radius=None)
        painted = node("container", None, 217, 449, 10, 10, background="#1b2430ff", radius=5)
        control = node("checkbox", None, 216, 448, 24, 24, tag="svg", radius=[0] * 4)
        filled = {**control, "tag": None, "background": "#ffffffff"}
        for named, one, other, members in (
            ("a dot beside the middle", dot, {**painted, "x": 220}, ["x", "w", "h"]),
            ("a dot larger than its box", dot, {**painted, "x": 214, "y": 446, "w": 16, "h": 16},
             ["x", "y", "w", "h"]),
            ("a fill that the Web SDK tool tells", {**dot, "background": "#c4cad2ff"}, painted,
             ["w", "h", "background"]),
            ("a box without a fill", {**dot, "radius": [0] * 4}, painted, None),
            ("a control of another size", control, {**filled, "w": 28}, ["w"]),
            ("a control that is on", {**control, "checked": "true"},
             {**filled, "checked": "false"}, ["checked"]),
            ("two trees of the Web SDK", control, {**filled, "tag": "svg"}, ["background"]),
        ):
            with self.subTest(named):
                _code, report, _err = self.diff(modal_with(one), modal_with(other))
                self.assertEqual(report["verdict"], "different")
                if members:
                    self.assertEqual(list(report["differing"][0]["differences"]), members)
        _code, report, _err = self.diff(modal_with(dot), modal())
        self.assertEqual(len(report["only_reference"]), 1)

    def test_kinds_that_a_tree_cannot_tell_apart_are_paired(self):
        reference = tree(
            node("icon", None, 400, 20, 24, 24), node("indicator", None, 200, 600, 80, 12)
        )
        pictures = [node("image", None, 400, 20, 24, 24), node("image", None, 200, 600, 80, 12)]

        code, report, _err = self.diff(reference, tree(*pictures))
        self.assertEqual(code, 1)
        self.assertEqual([lone["kind"] for lone in report["only_reference"]], ["icon", "indicator"])
        self.assertEqual([lone["kind"] for lone in report["only_candidate"]], ["image", "image"])

        told = tree(*pictures, written_as={"icon": "image", "indicator": "image"})
        code, report, _err = self.diff(reference, told)
        self.assertEqual(code, 0)
        self.assertEqual(report["nodes"]["paired"], 2)
        self.assertEqual(
            [(pair["reference_kind"], pair["candidate_kind"]) for pair in report["kinds_not_told"]],
            [("icon", "image"), ("indicator", "image")],
        )

    def test_a_kind_that_a_tree_leaves_out_is_not_missed_in_it(self):
        reference = tree(
            node("pager", None, 60, 128, 360, 384), node("label", "Welcome", 80, 150, 320, 28)
        )
        label = node("label", "Welcome", 80, 150, 320, 28)

        code, report, _err = self.diff(reference, tree(label))
        self.assertEqual(code, 1)
        self.assertEqual([lone["kind"] for lone in report["only_reference"]], ["pager"])

        code, report, _err = self.diff(reference, tree(label, left_out=["pager"]))
        self.assertEqual(code, 0)
        self.assertEqual(report["only_reference"], [])
        self.assertEqual([lone["kind"] for lone in report["left_out"]], ["pager"])

    def test_a_kind_that_both_trees_leave_out_is_named(self):
        reference, candidate = modal(), modal()
        reference["left_out"] = candidate["left_out"] = ["pager", "icon"]

        code, report, err = self.diff(reference, candidate)

        self.assertEqual((code, report["in_neither"]), (0, ["icon", "pager"]))
        self.assertIn("not judged: any icon, which neither tree lists", err)

    def test_a_hidden_node_that_one_side_lacks_is_listed_apart(self):
        more = modal()
        more["nodes"].append(node("label", "Page two", 560, 150, 320, 28, visible=False))

        code, report, _err = self.diff(more, modal())

        self.assertEqual(code, 0)
        self.assertEqual(report["only_reference"], [])
        self.assertEqual([lone["text"] for lone in report["hidden_only_reference"]], ["Page two"])

    def test_a_node_that_only_one_side_calls_visible_makes_the_trees_different(self):
        code, report, err = self.diff(modal(visible=False), modal())

        self.assertEqual((code, report["verdict"]), (1, "different"))
        self.assertIn("1 visible in only one tree", err)
        self.assertEqual(report["differing"], [])
        self.assertEqual(
            [(pair["text"], pair["reference"], pair["candidate"]) for pair in report["visible"]],
            [("Welcome", False, True)],
        )

    def test_a_text_of_which_only_the_blank_edge_shows_is_on_show_in_neither(self):
        def last_line(top, height, text="Boat number 3", **members):
            """The line of the Web SDK, of which a parent leaves this much."""
            shown = {"x": 58, "y": 264.8 + top, "w": 105, "h": height}
            return tree(modal()["nodes"][1], node(
                "label", text, 58, 264.8, 105, 19.2,
                **{"line_height": "19.2px", "shown": shown, **members}))

        def cut_off(text="Boat number 3", **members):
            return tree(modal()["nodes"][1],
                        node("label", text, 58, 265, 105, 19, visible=False, **members))

        for blank in (last_line(0, 0.4), last_line(0, 2.44), last_line(18.2, 1)):
            for pair in ((blank, cut_off()), (cut_off(), blank)):
                code, report, err = self.diff(*pair)
                self.assertEqual((code, report["visible"]), (0, []), err)

        for case, seen, text in (
            ("the tops of the letters", last_line(0, 5), "Boat number 3"),
            ("the bottoms of the letters", last_line(14.2, 5), "Boat number 3"),
            ("the tail of a letter", last_line(18.2, 1, "Boat of my age"), "Boat of my age"),
            ("the accent of a letter", last_line(0, 2.4, "\u00c9t\u00e9"), "\u00c9t\u00e9"),
            ("the whole line", last_line(0, 19.2), "Boat number 3"),
            ("rows without a blank edge", last_line(0, 2.4, line_height="12px"), "Boat number 3"),
            ("a font whose letters reach higher", last_line(0, 2.4, font_family="Consolas"),
             "Boat number 3"),
            ("rows of an unknown height", last_line(0, 2.4, line_height="normal"),
             "Boat number 3"),
        ):
            with self.subTest(case):
                code, report, _err = self.diff(seen, cut_off(text))
                self.assertEqual(code, 1)
                self.assertEqual([it["reference"] for it in report["visible"]], [True])

    def test_the_printed_line_counts_what_the_verdict_leaves_out(self):
        reference, candidate = modal(font_size=None, font_weight=None), modal()
        nodes = candidate["nodes"]
        nodes[2], nodes[3] = nodes[3], nodes[2]
        reference["nodes"].append(node("icon", None, 400, 140, 16, 16))
        reference["nodes"].append(node("label", "Page two", 560, 150, 320, 28, visible=False))
        candidate["left_out"] = ["icon"]

        code, report, err = self.diff(reference, candidate)

        self.assertEqual((code, report["verdict"]), (0, "same"))
        self.assertIn(
            "not judged: 1 out of order, 1 left out by the other tree (icon), 1 hidden "
            "without a partner, 2 members that only one tree knew", err)

        _code, _report, err = self.diff(modal(), modal())
        self.assertNotIn("not judged", err)

    def test_a_tree_of_a_later_moment_than_its_picture_cannot_be_compared(self):
        moved = {**modal(), "same_moment": False}
        still = {**modal(), "same_moment": True}
        self.assertEqual(self.diff(still, still)[0], 0)

        for reference, candidate, sides in (
            (still, moved, ["candidate"]),
            (moved, still, ["reference"]),
            (moved, {**modal(y=300), "same_moment": False}, ["reference", "candidate"]),
        ):
            with self.subTest(sides=sides):
                code, report, err = self.diff(reference, candidate)

                self.assertEqual((code, report["verdict"]), (2, "not compared"))
                self.assertEqual(report["of_two_moments"], sides)
                self.assertIn(
                    f"not compared: the window changed between the picture and the tree of the "
                    f"{' and the '.join(sides)}", err)

    def test_a_tree_with_nothing_on_show_cannot_be_compared(self):
        nothing = tree()
        hidden = tree(node("label", "Page two", 560, 150, 320, 28, visible=False))
        empty = tree(
            node("shade", None, 0, 0, 480, 640, background="#00000080"),
            node("container", None, 60, 128, 360, 384),
            node("container", None, 60, 128, 360, 384, background="#ffffff00"),
        )

        for name, reference, candidate, side in (
            ("both", nothing, nothing, "reference and candidate"),
            ("reference", hidden, modal(), "reference"),
            ("candidate", modal(), hidden, "candidate"),
            ("a shade and boxes without a fill", empty, empty, "reference and candidate"),
        ):
            with self.subTest(name=name):
                code, report, err = self.diff(reference, candidate)

                self.assertEqual(code, 2)
                self.assertEqual(report["verdict"], "not compared")
                self.assertIn(f"not compared: no node is on show in the {side}", err)

    def test_trees_of_windows_of_another_size_are_different(self):
        small = modal()
        small["viewport"] = {"w": 360, "h": 500}

        code, report, _err = self.diff(modal(), small)

        self.assertEqual(code, 1)
        self.assertEqual(report["verdict"], "different")
        self.assertEqual(
            report["viewport"],
            {"reference": {"w": 480, "h": 640}, "candidate": {"w": 360, "h": 500}, "same": False},
        )

    def test_members_that_the_contract_does_not_name_are_left_alone(self):
        extra = modal(role="heading", line_height=30, border={"width": 1, "color": "#000000ff"})
        extra["sources"] = {"order": "as painted"}

        self.assertEqual(self.diff(extra, modal())[0], 0)

    def test_a_file_that_is_missing_or_is_no_tree_is_refused(self):
        good = self.write("good.json", modal())
        cases = {
            "missing": self.folder / "none.json",
            "not json": self.write("broken.json", "{"),
            "no nodes": self.write("flat.json", {"viewport": {"w": 480, "h": 640}}),
            "no viewport": self.write("bare.json", {"nodes": []}),
            "node without a kind": self.write(
                "kindless.json", {"viewport": {"w": 480, "h": 640}, "nodes": [{"text": "a"}]}
            ),
        }
        for name, bad in cases.items():
            for reference, candidate in ((bad, good), (good, bad)):
                with self.subTest(name=name, bad_is_reference=reference is bad):
                    code, report, err = self.run_on(reference, candidate)
                    self.assertEqual(code, 2)
                    self.assertIsNone(report)
                    self.assertIn(bad.name, err)

    def test_the_report_goes_to_a_file_when_one_is_named(self):
        reference = self.write("reference.json", modal())
        candidate = self.write("candidate.json", modal(x=90))
        report = self.folder / "deep" / "report.json"

        done = subprocess.run(
            [sys.executable, "-I", str(HERE / "treediff.py"), str(reference), str(candidate),
             "--out", str(report)],
            capture_output=True, text=True, encoding="utf-8", timeout=60,
        )

        self.assertEqual(done.returncode, 1, done.stderr)
        self.assertEqual(done.stdout, "")
        written = json.loads(report.read_text(encoding="utf-8"))
        self.assertEqual(written["verdict"], "different")
        self.assertEqual(written["reference"], str(reference))
        self.assertIn("1 of 5 pairs differ", done.stderr)

    def test_a_piped_report_holds_every_text(self):
        wave = "Welcome \U0001F44B"
        reference = self.write("reference.json", modal(text=wave))
        candidate = self.write("candidate.json", modal(text=wave, x=90))

        done = subprocess.run(
            [sys.executable, "-I", str(HERE / "treediff.py"), str(reference), str(candidate)],
            capture_output=True, timeout=60,
        )

        self.assertEqual(done.returncode, 1, done.stderr)
        report = json.loads(done.stdout.decode("utf-8"))
        self.assertEqual([pair["text"] for pair in report["differing"]], [wave])

    def test_an_option_that_does_not_exist_is_refused(self):
        code, report, err = self.diff(modal(), modal(), "--tolerence", "3")

        self.assertEqual(code, 2)
        self.assertIsNone(report)
        self.assertIn("--tolerence", err)


if __name__ == "__main__":
    unittest.main()
