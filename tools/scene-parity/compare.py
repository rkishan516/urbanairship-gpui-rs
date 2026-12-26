"""Compares two pictures of one scene, pixel by pixel.

    python tools/scene-parity/compare.py REFERENCE CANDIDATE --out DIR [--max-share SHARE]

REFERENCE is the picture that the Web SDK tool took and CANDIDATE the one that scene_shot took.
DIR gets compare.json, difference.png and sheet.png, which shows reference, candidate and
difference side by side. The exit code is 0 when no limit was passed, 1 when one was or the
pictures are not of one size, and 2 when they could not be compared: a picture has one flat colour,
or an input could not be read, in which case nothing is written. Without a limit on the command
line nothing is judged and the exit code is 0.

The distance of two pixels is the largest difference of their red, green and blue values, from
0 to 255. A pixel differs when its distance is more than --tolerance.
"""

import argparse
import json
import math
import re
import sys
import textwrap
from pathlib import Path

from PIL import Image, ImageChops, ImageColor, ImageDraw, ImageFilter, ImageOps

sys.path.insert(0, str(Path(__file__).resolve().parent))
import controls
import outlines
import shapes
from shapes import apart
from treediff import is_only_a_box

# The kinds of node whose rectangle holds letters.
TEXT_KINDS = ("label", "button", "input", "dropdown")
# Letters reach over the rectangle of their node by a pixel or two.
TEXT_MARGIN = 2
# The kinds of TEXT_KINDS that paint a box around their letters. The border and the round corners
# of the box lie within this share of its smaller side.
BOX_KINDS = ("button", "input", "dropdown")
# A number score is a row of radios that show their digits. The text of any other radio is only
# read out.
WORDED_BOX_KINDS = (*BOX_KINDS, "radio")
BOX_EDGE = 0.15
# The arrow of a dropdown lies this close to its right end and to its middle, and this far from the
# border.
ARROW_ROOM = 28
ARROW_REACH = 8
ARROW_EDGE = 4
# The letters of a text may lie this many pixels off, and this share of their ink elsewhere.
LETTERS_OFF = 2
LETTERS_ELSEWHERE = 0.15
# The same for one word, which has fewer letters to even out what two text engines draw.
WORD_ELSEWHERE = 0.17
# How many pixels wider a digit of a score may be, and how many narrower. Those of the Web SDK are
# bolder on a dark ground: 646 equal numbers of 11 to 20 pixels in 4 families were 0.05 wider to
# 0.5 narrower. In a score that is a pixel larger, one was 0.2 wider or more wherever the share of
# the ink did not tell it.
DIGIT_WIDER = 0.12
DIGIT_NARROWER = 0.6
# So far from the edge of a score the line of a round cell can reach, softness included.
ROUND_LINE = 4
# How far a text or an icon on a picture may be from that of the other picture, and how much of a
# letter may have a colour that the other lacks. shapes.py says what was measured.
TEXT_ON_PICTURE = 0.38
ICON_ON_PICTURE = 0.25
OUTSIDE_ON_PICTURE = 0.15
# A border or a line that both pictures have, where the ground beside it is even. Equal ones are at
# most 0.02 pixels and 1 step of colour apart.
LINE_THICKNESS = 0.25
LINE_COLOUR = 4
# A dot of a pager may be this many pixels larger or smaller, and lie so far off.
DOT_PLAY, LARGEST_DOT = 1, 40
# The strongest pixels of a word are this close to the colour that the tree gives it.
COLOUR_REACH = 64
# The same for an icon, whose strokes are wider than those of a small letter.
ICON_COLOUR_REACH = 24
# The other kinds of node that may have a border. Its lines lie this close to the edge.
BORDERED_KINDS = ("checkbox", "radio", "toggle", "image", "container")
BORDER_REACH = 8
# The border and the round corners of a small control lie within this share of its smaller side. Its
# mark is what is further in.
MARK_ROOM = 0.2
# The kinds whose whole rectangle is one small picture. It shows something else when more than this
# share of its pixels is further off than PICTURE_DISTANCE from every pixel next to it.
SELECTABLE_KINDS = ("checkbox", "radio", "toggle")
PICTURE_KINDS = ("image", *SELECTABLE_KINDS)
PICTURE_DISTANCE = 32
# A picture is judged by the mean of so many pixels around each, because two programs that make a
# detailed picture smaller mix its pixels in different ways.
PICTURE_MEAN = 1
PICTURE_SHARE = 0.02
# A colour in this share of the pixels of a toggle is the flat one of its ground, track or thumb. The
# other picture has it too when a colour within LINE_COLOUR of it takes this smaller share there.
TRACK_SHARE, TRACK_SHARE_OF_OTHER = 0.05, 0.02
# A round corner of a large image is too little of it to show in the whole. So the triangles in each
# corner with sides of so many pixels are judged on their own, by the same distance.
CORNERS = ("top left", "top right", "bottom right", "bottom left")
CORNER_SIDES = (12, 24, 48)
CORNER_SHARE = 0.05
# A focus ring is only this wide on both sides of the edge of its element, so a corner of it is too
# little to show in the whole. Of the corners of equal rings no pixel was more than 23 off. With
# rings one pixel rounder or partly covered, 9 to 33 percent were more than PICTURE_DISTANCE off.
RING_REACH = 3
RING_SHARE = 0.04
# The smallest square of something else, outside all that is judged on its own, that is a mark. The
# edge of a shape that lies a pixel off, and its corner with another curve, are thinner.
MARK_SIDE = 5
# Under a text that can be judged, one colour covers at least this share of the rectangle.
FLAT_SHARE = 0.5
# The edge of the mark behind some words is mixed with what is around it.
MARK_EDGE = 1
# The ink is the mean of this share of the pixels of a text, those furthest from what is under
# it. The other pixels are the soft edges of the letters.
INK_SHARE = 0.1
ROW_MEAN = ImageFilter.Kernel((3, 3), (0, 0, 0, 1, 1, 1, 0, 0, 0))
# Differences are gathered in cells of this many pixels each way. Cells that touch are one
# cluster, so specks closer than this always are.
CELL = 8
GAP = 8
CAPTION = 20
PAPER = (245, 245, 245)
INK = (30, 30, 30)
MARK = (230, 0, 30)
FRAME = (0, 90, 255)


class Refusal(Exception):
    """An input that cannot be compared."""


def open_picture(path):
    try:
        with Image.open(path) as picture:
            return picture.convert("RGB")
    except FileNotFoundError as error:
        raise Refusal(f"{path} cannot be read: no such file") from error
    except OSError as error:
        raise Refusal(f"{path} is no picture: {error}") from error


def read_tree(path):
    try:
        tree = json.loads(Path(path).read_text(encoding="utf-8"))
    except OSError as error:
        raise Refusal(f"{path} cannot be read: {error.strerror or error}") from error
    except ValueError as error:
        raise Refusal(f"{path} is not JSON: {error}") from error
    nodes = tree.get("nodes") if isinstance(tree, dict) else None
    if not isinstance(nodes, list) or not all(isinstance(node, dict) for node in nodes):
        raise Refusal(f"{path} is no tree: it has no list of nodes")
    return tree


def on_canvas(picture, size, fill):
    if picture.size == size:
        return picture
    canvas = Image.new("RGB", size, fill)
    canvas.paste(picture, (0, 0))
    return canvas


def distances(reference, candidate, size):
    """A grey picture of the distance of each pixel. What only one picture has is 255 away."""
    common = (0, 0, min(reference.width, candidate.width), min(reference.height, candidate.height))
    red, green, blue = ImageChops.difference(reference.crop(common), candidate.crop(common)).split()
    distance = Image.new("L", size, 255)
    distance.paste(ImageChops.lighter(ImageChops.lighter(red, green), blue), (0, 0))
    return distance


def is_wordless(node):
    """Whether a control shows no words. The text of a button without a colour is only read out."""
    if node["kind"] not in BOX_KINDS:
        return False
    is_read_out = node["kind"] == "button" and "color" in node and node["color"] is None
    return is_read_out or node.get("text", "") in ("", None)


def shown(tree, kinds):
    """The nodes of these kinds on show, each with its place."""
    for node in tree["nodes"]:
        if node.get("kind") not in kinds or node.get("visible") is False:
            continue
        place = [node.get(member) for member in ("x", "y", "w", "h")]
        if not all(isinstance(value, (int, float)) for value in place):
            continue
        if place[2] > 0 and place[3] > 0:
            yield node, place


def text_nodes(tree):
    """The nodes on show that hold letters, each with its place."""
    return ((node, place) for node, place in shown(tree, (*TEXT_KINDS, "radio"))
            if not is_wordless(node) and (node["kind"] != "radio" or is_score(node)))


def is_score(node):
    """Whether a small control is a number of a score, whose digits are judged as text."""
    return node["kind"] == "radio" and bool(re.fullmatch("[0-9]{1,3}", node.get("text") or ""))


def holds(place, other):
    """Whether the middle of another place lies in this one."""
    x, y = other[0] + other[2] / 2, other[1] + other[3] / 2
    return place[0] <= x <= place[0] + place[2] and place[1] <= y <= place[1] + place[3]


def holds_all(place, other):
    """Whether all of another place lies in this one."""
    return all(place[at] <= other[at] and other[at] + other[at + 2] <= place[at] + place[at + 2]
               for at in (0, 1))


def is_same_place(one, other):
    """Whether two places cover each other by half and more."""
    across = min(one[0] + one[2], other[0] + other[2]) - max(one[0], other[0])
    down = min(one[1] + one[3], other[1] + other[3]) - max(one[1], other[1])
    if across <= 0 or down <= 0:
        return False
    both = across * down
    return both >= 0.5 * (one[2] * one[3] + other[2] * other[3] - both)


def without_twins(found):
    kept = []
    for node, place in found:
        if not any(is_same_place(place, other) for _node, other in kept):
            kept.append((node, place))
    return kept


def drawings_of(trees, size):
    """The places of the icons of both trees, each as (node, place, box). One program names an
    icon, the other only the control around it, which then has no words. The box has no border of
    the control and nothing that lies around it."""
    icons = [found for tree in trees for found in shown(tree, ("icon",))]
    words = [place for tree in trees for _node, place in text_nodes(tree)]
    controls = without_twins(
        (node, place) for tree in trees for node, place in shown(tree, BOX_KINDS)
        if is_wordless(node) and not any(holds(place, other) for other in words)
    )
    made = []
    for node, place in controls:
        x, y, w, h = place
        edge = BOX_EDGE * min(w, h)
        sides = [x + edge, y + edge, x + w - edge, y + h - edge]
        for _icon, (left, top, wide, high) in icons:
            if holds(place, (left, top, wide, high)):
                sides = [min(sides[0], left - 1), min(sides[1], top - 1),
                         max(sides[2], left + wide + 1), max(sides[3], top + high + 1)]
        # A focus ring may reach into the control by its two pixels.
        made.append((node, place, (max(sides[0], x + 2), max(sides[1], y + 2),
                                   min(sides[2], x + w - 2), min(sides[3], y + h - 2))))
    for node, place in without_twins(icons):
        if not any(holds(other, place) for _node, other in controls):
            x, y, w, h = place
            made.append((node, place, (x - TEXT_MARGIN, y - TEXT_MARGIN,
                                       x + w + TEXT_MARGIN, y + h + TEXT_MARGIN)))
    return clipped(made, size)


def clipped(made, size):
    """The drawings as whole pixels of the pictures, without those that have none."""
    boxes = (
        (node, place, (max(math.ceil(box[0]), 0), max(math.ceil(box[1]), 0),
                       min(math.floor(box[2]), size[0]), min(math.floor(box[3]), size[1])))
        for node, place, box in made
    )
    return [(node, place, box) for node, place, box in boxes
            if box[0] < box[2] and box[1] < box[3]]


def arrow_left(place):
    x, _y, w, h = place
    return x + w - min(ARROW_ROOM, w / 2, h)


def arrows_of(trees, size):
    """The places of the arrows of the dropdowns with words, as `drawings_of` gives them. The
    arrow of a dropdown without words is part of what `drawings_of` finds in it."""
    made = []
    for node, place in without_twins(
            found for tree in trees for found in text_nodes(tree) if found[0]["kind"] == "dropdown"):
        x, y, w, h = place
        reach = min(ARROW_REACH, h / 2 - ARROW_EDGE)
        box = within_cut(node, (arrow_left(place), y + h / 2 - reach,
                                x + w - ARROW_EDGE, y + h / 2 + reach))
        if box:
            made.append(({**node, "kind": "arrow"}, place, box))
    return clipped(made, size)


def marks_of(trees, size):
    """The places of the marks in the small controls, such as a check, as `drawings_of` gives them.
    A control made of a layout holds nodes, which are judged one by one."""
    nodes = [place for tree in trees
             for _node, place in shown(tree, {node.get("kind") for node in tree["nodes"]})]
    made = []
    for node, place in without_twins(
            found for tree in trees for found in shown(tree, SELECTABLE_KINDS)):
        if is_score(node) or any(holds(place, other) and other[2] * other[3] < place[2] * place[3]
               and not is_same_place(place, other) for other in nodes):
            continue
        x, y, w, h = place
        edge = MARK_ROOM * min(w, h)
        made.append((node, place, (x + edge, y + edge, x + w - edge, y + h - edge)))
    return clipped(made, size)


def is_icon_missing(trees, place, found):
    """Whether the trees give the icons of a place colours of which nothing stands out in either
    picture. A hard edge of the picture under it is a contrast too, but no icon."""
    colours = {
        node["color"][:7] for tree in trees for node, other in shown(tree, ("icon",))
        if (holds(place, other) or is_same_place(place, other))
        and isinstance(node.get("color"), str) and node["color"][7:].lower() in ("", "ff")
        and node.get("opacity") in (None, 1)
    }
    return bool(colours) and not any(
        found.shows(tuple(bytes.fromhex(colour[1:])), ICON_COLOUR_REACH)[1] for colour in colours)


def compare_drawings(trees, drawings, reference, candidate, tolerance):
    """The shape, the place and the colour of each icon in both pictures."""
    compared, on_picture, not_judged = [], [], []
    for node, place, box in drawings:
        named = {"kind": node["kind"], **dict(zip("xywh", place)), "box": list(box)}
        one, other = (shapes.Drawing(
            outlines.inside_of_circle(picture, place, box) if is_circle(node, place)
            else picture.crop(box), tolerance) for picture in (reference, candidate))
        if not (one.is_judged and other.is_judged):
            found = shapes.OnPicture((reference, candidate), box)
            apart_by, _outside = found.compare()
            measured = {**named, "contrast": found.contrast, "apart": round(apart_by, 3)}
            is_seen = found.contrast >= shapes.LEAST_CONTRAST
            # A control without words may show nothing. An icon has to.
            is_unknown = node["kind"] == "icon" and not is_seen or is_icon_missing(
                trees, place, found)
            if is_unknown and apart_by <= ICON_ON_PICTURE:
                not_judged.append(measured)
            else:
                on_picture.append(measured)
            continue
        if one.ink is None and other.ink is None:
            continue
        compared.append({**named, **drawing_apart(one, other)})
    return {"compared": compared, "on_picture": on_picture, "not_judged": not_judged}


def drawing_apart(one, other):
    """How far two drawings are apart. The shape is None when only one of them shows anything."""
    found = {
        "reference": one.ink and hexadecimal(one.colour),
        "candidate": other.ink and hexadecimal(other.colour),
        "same_shape": None, "offset": None, "missing": None, "distance": 255,
    }
    if one.ink and other.ink:
        excess, offset, missing = shapes.compare_shape(one.ink, other.ink)
        found.update(
            same_shape=excess <= 1, offset=offset,
            missing=[round(share, 3) for share in missing],
            distance=shapes.colour_distance(one, other),
        )
    return found


def placed(node):
    return f'{node["kind"]} {node["w"]:g}x{node["h"]:g} at {node["x"]:g},{node["y"]:g}'


def spans_of_looks(looks):
    one, other = looks
    return {way: {"reference": round(one.size[at], 2), "candidate": round(other.size[at], 2),
                  "offset": round(other.middle[at] - one.middle[at], 2)}
            for at, way in enumerate(("wide", "high"))}


def is_dot_sized(place):
    return max(place[2:]) <= LARGEST_DOT and abs(place[2] - place[3]) <= 1


def dots_of(trees):
    """The dots of the pagers. Those that the Web SDK tool gives a fill are listed as any box is, so
    each small one of the reference counts."""
    for index, tree in enumerate(trees):
        for node, place in shown(tree, ("container",)):
            if is_only_a_box(node) or (
                    index == 0 and node.get("background") and is_dot_sized(place)):
                yield node, place


def compare_dots(trees, reference, candidate):
    """The colour, the outline and the place of each dot. The trees tell nothing of its line, and
    of a dot that does not fill its box the Web SDK tool tells only the box."""
    size = (min(reference.width, candidate.width), min(reference.height, candidate.height))
    found = []
    for _node, place in without_twins(dots_of(trees)):
        x, y, w, h = place
        if not (0 <= x + w / 2 < size[0] and 0 <= y + h / 2 < size[1]):
            continue
        (colour, spans), (other_colour, other_spans) = (
            shapes.dot_of(picture, place) for picture in (reference, candidate))
        looks = controls.looks_of_dot((reference, candidate), place)
        ways = (spans_of_looks(looks) if looks
                else dict(zip(("wide", "high"), map(spans_of, spans, other_spans))))
        found.append({
            "kind": "dot", **dict(zip("xywh", place)), "reference": hexadecimal(colour),
            "candidate": hexadecimal(other_colour), "distance": apart(colour, other_colour), **ways,
            "outline": looks and {
                side: {"corner": round(look.cut, 2), "line": round(look.lengths[controls.LINE], 2),
                       "colour": look.colours[0] and hexadecimal(look.colours[0])}
                for side, look in zip(("reference", "candidate"), looks)},
        })
    return found


def faults_of_dots(dots, max_ink_distance):
    for dot in dots:
        if max_ink_distance is not None and dot["distance"] > min(LINE_COLOUR, max_ink_distance):
            yield (f'the colour of the {placed(dot)} is {dot["distance"]} off '
                   f'({dot["reference"]}, {dot["candidate"]})')
        if not dot["outline"]:
            yield from faults_of_spans(placed(dot), dot, DOT_PLAY, DOT_PLAY)
            continue
        yield from faults_of_spans(
            placed(dot), dot, controls.SIZE_PLAY_OF_DOT, controls.OFFSET_PLAY_OF_DOT)
        one, other = dot["outline"]["reference"], dot["outline"]["candidate"]
        cut = one["corner"] - other["corner"]
        if abs(cut) > controls.CORNER_PLAY_OF_DOT:
            yield (f'the corners of the {placed(dot)} are {abs(cut):.2g} px '
                   f'{"rounder" if cut > 0 else "less round"} in the candidate')
        if abs(one["line"] - other["line"]) > controls.LINE_PLAY:
            yield (f'the line around the {placed(dot)} is {one["line"]:g} px thick in the '
                   f'reference and {other["line"]:g} px in the candidate')
        elif max_ink_distance is not None and one["colour"] and other["colour"]:
            off = apart(*(ImageColor.getrgb(it["colour"]) for it in (one, other)))
            if off > min(LINE_COLOUR, max_ink_distance):
                yield (f'the colour of the line around the {placed(dot)} is {off} off '
                       f'({one["colour"]}, {other["colour"]})')


def faults_of_spans(name, found, size_play, offset_play):
    for way, more, less in (("wide", "to the right", "to the left"),
                            ("high", "lower", "higher")):
        span = found[way]
        if span["offset"] is None:
            for side, other in (("reference", "candidate"), ("candidate", "reference")):
                if span[side] is not None:
                    yield f'the {name} has no ground on both sides in the {other}'
            continue
        if abs(span["reference"] - span["candidate"]) > size_play:
            yield (f'the {name} is {span["reference"]:g} px {way} in the reference and '
                   f'{span["candidate"]:g} px in the candidate')
        if abs(span["offset"]) > offset_play:
            yield (f'the {name} lies {abs(span["offset"]):g} px '
                   f'{more if span["offset"] > 0 else less}')


def name_of_drawing(node):
    if node["kind"] == "arrow":
        return f'the arrow of {placed({**node, "kind": "dropdown"})}'
    what = "mark" if node["kind"] in SELECTABLE_KINDS else "icon"
    return f"the {what} of {placed(node)}"


def different_on_picture(node):
    return (f'looks different on its picture: {node["apart"]:.0%} of its contrast of '
            f'{node["contrast"]}')


def has_focus_ring(trees, place):
    """Whether a tree lists a focus ring around this place."""
    for ring in (ring for tree in trees for ring in tree.get("rings") or []):
        around = [ring.get(member) for member in ("x", "y", "w", "h")]
        if None not in around and holds(around, place) and max(
                around[2] - place[2], around[3] - place[3]) <= 2 * shapes.RING_REACH:
            return True
    return False


def is_circle(node, place):
    """Whether the tree tells that a radio is drawn as a circle that fills its place."""
    radii = node.get("radius")
    return node["kind"] == "radio" and node.get("tag") == "svg" and isinstance(radii, list) and all(
        isinstance(it, (int, float)) and it >= min(place[2:]) / 2 for it in radii)


def without_insides(pictures, outlined, trees):
    """The pictures without the controls that are judged on their own: the outlines that
    `compare_outlines` has measured, and the circles in a focus ring, whose colours
    `compare_pictures` judges. A line that lies between the pixels has no pixel of its own colour
    that tells how thick it is, and what touches a focus ring is not told from it."""
    places = [[node[side] for side in "xywh"] for node in outlined
              if node["line"]["reference"] or node["line"]["candidate"]]
    places += [place for tree in trees for node, place in shown(tree, ("radio",))
               if is_circle(node, place) and has_focus_ring(trees, place)]
    pictures = [picture.copy() for picture in pictures]
    for x, y, w, h in places:
        grounds = [outlines.ground_beyond(picture, (x, y, w, h)) for picture in pictures]
        if None not in grounds:
            for picture, ground in zip(pictures, grounds):
                picture.paste(ground, (round(x) + 1, round(y) + 1,
                                       round(x + w) - 1, round(y + h) - 1))
    return pictures


def compare_outlines(trees, reference, candidate, tolerance):
    """What the small controls show whose outline is smaller than their rectangle. The other small
    controls are judged by `compare_drawings` and `compare_pictures`."""
    size = (min(reference.width, candidate.width), min(reference.height, candidate.height))
    found = []
    for node, place, box in marks_of(trees, size):
        drawn = outlines.outlines_of(
            (reference, candidate), place, has_focus_ring(trees, place),
            is_circle(node, place))
        if drawn is None:
            continue
        inside_apart, whole_apart = drawn.apart_by()
        colours, thick, is_sure = zip(*drawn.lines())
        if (None in colours and not (any(colours) and all(is_sure))) or (
                None not in colours + thick and apart(*colours) > LINE_COLOUR
                and not outlines.have_whole_pixels(*thick)):
            hidden = drawn.hidden_lines()
            if hidden:
                (thick, colours), is_sure = zip(*hidden), (True, True)
            elif not any(colours):
                colours, thick = drawn.edges(), (None, None)
        line = {"is_sure": all(is_sure), "distance": None if None in colours else apart(*colours)}
        for side, colour, by in zip(("reference", "candidate"), colours, thick):
            line[side] = colour and {
                "colour": hexadecimal(colour), "thickness": by if by is None else round(by, 2)}
        measured = {"kind": node["kind"], **dict(zip("xywh", place)), "box": list(box),
                    "line": line, **dict(zip(("wide", "high"), map(spans_of, *drawn.spans()))),
                    "inside_apart": round(inside_apart, 3),
                    "whole_apart": round(whole_apart, 3), "fill": None, "mark": None}
        marks = drawn.marks(tolerance)
        if marks:
            (one, other), is_whole = marks
            measured["fill"] = {
                "reference": hexadecimal(one.ground), "candidate": hexadecimal(other.ground),
                "distance": apart(one.ground, other.ground)}
            if (one.ink or other.ink) and (is_whole or not (one.ink and other.ink)):
                measured["mark"] = drawing_apart(one, other)
        found.append(measured)
    return found


def spans_of(one, other):
    """How long the ink of a row is in both pictures, and how far apart its middles are."""
    return {
        "reference": one and round(one[1] - one[0], 2),
        "candidate": other and round(other[1] - other[0], 2),
        "offset": one and other and round((sum(other) - sum(one)) / 2, 2),
    }


def faults_of_outlines(found, max_ink_distance):
    limit = LINE_COLOUR if max_ink_distance is None else min(LINE_COLOUR, max_ink_distance)
    for node in found:
        name, line, fill = placed(node), node["line"], node["fill"]
        one, two = line["reference"], line["candidate"]
        seen = [("fill", fill["distance"], fill["reference"], fill["candidate"])] if fill else []
        if one and two:
            seen.append(("edge", line["distance"], one["colour"], two["colour"]))
        if line["is_sure"] and any(it and it["thickness"] for it in (one, two)):
            thick = [it["thickness"] if it else 0 for it in (one, two)]
            if abs(thick[0] - thick[1]) > outlines.LINE_PLAY:
                yield (f"the line around the {name} is {thick[0]:g} px thick in the reference and "
                       f"{thick[1]:g} px in the candidate")
        for what, distance, one, two in seen:
            if max_ink_distance is not None and distance > limit:
                yield f"the colour of the {what} of the {name} is {distance} off ({one}, {two})"
        yield from faults_of_spans(f"outline of the {name}", node,
                                   outlines.SIZE_PLAY, outlines.OFFSET_PLAY)
        faults = list(faults_of_drawings(
            {"on_picture": [], "compared": [{**node, **node["mark"]}] if node["mark"] else []},
            max_ink_distance))
        yield from faults
        inside, whole = outlines.shares_apart(node["wide"], node["high"])
        if not faults and node["inside_apart"] > inside:
            yield f'the {name} shows something else inside of its outline'
        elif not faults and node["whole_apart"] > whole:
            yield f'the {name} has another outline'


def compare_controls(trees, reference, candidate):
    """The looks of the small controls in both pictures, each as a drawing of a few numbers."""
    size = (min(reference.width, candidate.width), min(reference.height, candidate.height))
    found = []
    for node, place, _box in marks_of(trees, size):
        difference = controls.compare(
            (reference, candidate), place, node["kind"] == "radio", has_focus_ring(trees, place))
        if difference:
            found.append((
                {"kind": node["kind"], "text": None, **dict(zip("xywh", place))}, difference))
    for node, place in without_twins(it for tree in trees for it in shown(tree, ("radio",))):
        difference = is_score(node) and controls.compare(
            (reference, candidate), place, False, has_focus_ring(trees, place), is_score=True)
        if difference:
            found.append((
                {"kind": node["kind"], "text": node["text"], **dict(zip("xywh", place))},
                difference))
    return found


def report_of_control(node, difference):
    return {
        **node, **spans_of_looks(difference.looks),
        **{side: {
            "radius": round(look.lengths[controls.RADIUS], 2),
            "line": round(look.lengths[controls.LINE], 2),
            "dot": look.dot_shape and round(2 * look.lengths[controls.DOT], 2),
            "dot_shape": look.dot_shape,
            "colours": [colour and hexadecimal(colour) for colour in look.colours],
        } for side, look in zip(("reference", "candidate"), difference.looks)},
        "rise": round(difference.rise, 1),
        "mark": None if difference.is_score else {
            "reference": round(difference.whole.reference),
            "candidate": round(difference.whole.candidate),
            "shape_apart": round(difference.whole.shape_apart, 3),
            "peak": difference.whole.peak,
        },
    }


def faults_of_controls(found, max_ink_distance):
    for node, difference in found:
        name, (one, other) = name_of(node), difference.looks
        ways = report_of_control(node, difference)
        yield from faults_of_spans(
            f"outline of the {name}", ways, difference.size_play, difference.offset_play)
        if difference.is_other_corner:
            yield (f"the corners of the {name} are {abs(difference.corner):.2g} px "
                   f'{"rounder" if difference.corner > 0 else "less round"} in the candidate')
        if difference.is_other_line:
            thick = [look.lengths[controls.LINE] for look in (one, other)]
            yield (f"the line around the {name} is {thick[0]:.3g} px thick in the reference and "
                   f"{thick[1]:.3g} px in the candidate")
        if difference.other_dot == "missing":
            side = "reference" if one.dot_shape else "candidate"
            yield f"the dot of the {name} is only in the {side}"
        elif difference.other_dot == "shape":
            is_round = one.dot_shape == "disc"
            yield (f'the dot of the {name} is {"round" if is_round else "square"} in the reference '
                   f'and {"square" if is_round else "round"} in the candidate')
        elif difference.other_dot:
            wide = [2 * look.lengths[controls.DOT] for look in (one, other)]
            yield (f"the dot of the {name} is {wide[0]:.3g} px wide in the reference and "
                   f"{wide[1]:.3g} px in the candidate")
        if max_ink_distance is not None:
            for what, off, *colours in difference.other_colours(
                    min(controls.COLOUR_PLAY, max_ink_distance)):
                yield (f"the colour of the {what} of the {name} is {off} off "
                       f'({", ".join(map(hexadecimal, colours))})')
        if difference.other_mark == "one":
            is_first = difference.whole.reference > difference.whole.candidate
            yield f'the mark of {name} is only in the {"reference" if is_first else "candidate"}'
        elif difference.other_mark == "another":
            yield f"the mark of {name} is another drawing"
        elif difference.other_mark == "fainter":
            is_first = difference.whole.reference < difference.whole.candidate
            yield f'the mark of {name} is fainter in the {"reference" if is_first else "candidate"}'
        elif difference.other_mark:
            yield f"the {name} shows something else inside of its outline"


def with_known_look(nodes, found):
    """Each node with the difference of its control whose look tells all, or with None. Such a
    control is not judged by its pixels too, because soft and sharp ones are not the same."""
    for node in nodes:
        yield node, next((difference for known, difference in found
                          if node["kind"] == known["kind"] and not difference.is_doubtful
                          and is_same_place([node[side] for side in "xywh"],
                                            [known[side] for side in "xywh"])), None)


def without_known_looks(nodes, found):
    return [node for node, difference in with_known_look(nodes, found) if not difference]


def drawings_beside_looks(drawings, outlined, found):
    """The drawings that are judged by their pixels. The colour of a mark that has whole pixels is
    judged there in every control."""
    marks = [*drawings["compared"], *({**node, **node["mark"]} for node in outlined if node["mark"])]
    inks = [
        {**node, "same_shape": True, "offset": (0, 0)}
        for node, difference in with_known_look(marks, found)
        if difference and node["same_shape"] is not None
        and difference.least_size >= controls.LEAST_SIZE_OF_INK]
    return {**drawings, "compared": without_known_looks(drawings["compared"], found) + inks}


def faults_of_drawings(drawings, max_ink_distance):
    for node in drawings["on_picture"]:
        if node["apart"] > ICON_ON_PICTURE:
            yield f"{name_of_drawing(node)} {different_on_picture(node)}"
    for node in drawings["compared"]:
        name = name_of_drawing(node)
        if node["same_shape"] is None:
            side = "reference" if node["reference"] else "candidate"
            yield f"{name} is only in the {side}"
            continue
        if not node["same_shape"]:
            yield f"{name} is another drawing"
        else:
            right, down = node["offset"]
            if max(abs(right), abs(down)) > shapes.OFFSET_LIMIT:
                ways = [f'{abs(right)} to the {"right" if right > 0 else "left"}'] if right else []
                ways += [f'{abs(down)} {"lower" if down > 0 else "higher"}'] if down else []
                yield f'{name} lies {" and ".join(ways)}'
        if max_ink_distance is not None and node["distance"] > max_ink_distance:
            colours = f'{node["reference"]}, {node["candidate"]}'
            yield f'the ink of {name} is {node["distance"]} off ({colours})'


def line_places(trees, drawings, size):
    """Where the frames and lines of a scene are looked for: the node, the box of pixels, the
    shortest line from left to right and from top to bottom, and the part of the box that is left
    out. Controls and texts come first, so that a line is told with the nearest of them."""
    boxes = {id(node): box for node, _place, box in drawings}
    texts = [found for tree in trees for found in text_nodes(tree) if not is_score(found[0])]
    texts.sort(key=lambda found: found[0]["kind"] not in BOX_KINDS)
    nodes = without_twins([(node, place) for node, place, _box in drawings] + texts)
    bordered = [found for tree in trees for found in shown(tree, BORDERED_KINDS)]
    bordered.sort(key=lambda found: found[1][2] * found[1][3])
    reach = shapes.RING_REACH + max(shapes.COVER_REACHES)
    for node, (x, y, w, h) in nodes + without_twins(bordered):
        box = (max(math.floor(x) - reach, 0), max(math.floor(y) - reach, 0),
               min(math.ceil(x + w) + reach, size[0]), min(math.ceil(y + h) + reach, size[1]))
        if box[0] >= box[2] or box[1] >= box[3]:
            continue
        lengths, inner = (shapes.LINE_LENGTH,) * 2, boxes.get(id(node))
        if node["kind"] in BORDERED_KINDS:
            edge = min(BORDER_REACH, w / 4, h / 4)
            inner = [round(it) for it in (x + edge, y + edge, x + w - edge, y + h - edge)]
        # The bars of letters in a low container, as the mark behind some words, are no border.
        if inner and node["kind"] != "container":
            lengths = [max(4, min(shapes.LINE_LENGTH, math.ceil(shapes.SIDE_SHARE * side)))
                       for side in (w, h)]
        if inner:
            inner = (inner[0] - box[0], inner[1] - box[1], inner[2] - box[0], inner[3] - box[1])
        yield node, box, lengths, inner


def compare_lines(places, reference, candidate):
    """The frames and lines in and around each node that one picture lacks, and the colour of
    those that both have."""
    size = (min(reference.width, candidate.width), min(reference.height, candidate.height))
    told_of = {side: Image.new("L", size, 0) for side in ("reference", "candidate")}
    missing, compared = [], []
    for node, box, lengths, without in places:
        here = []
        named = {member: node.get(member) for member in ("kind", "text", "x", "y", "w", "h")}
        areas = {"reference": reference.crop(box), "candidate": candidate.crop(box)}
        for side, other in (("reference", "candidate"), ("candidate", "reference")):
            across, down = shapes.missing_lines(
                areas[side], areas[other], lengths, told_of[side].crop(box), without
            )
            bounds = ImageChops.lighter(across, down).getbbox()
            if bounds is not None:
                told_of[side].paste(255, box[:2], ImageChops.lighter(across, down))
                missing.append({
                    **named, "only_in": side,
                    "is_frame": bool(across.getbbox() and down.getbbox()),
                    "line": line_box(box, bounds),
                })
            both = shapes.line_colours(areas[side], areas[other], lengths, without)
            for way, lines in zip(("across", "down"), both):
                for bounds, *colours, thick, thicker in lines:
                    line = line_box(box, bounds)
                    distance = apart(*colours)
                    is_told = bool(thick) or thicker is not None
                    if any(way == it["way"] and touches(line, it["line"])
                           and (is_thickness_told(it) or not is_told) for it in compared) or any(
                        way == it["way"] and touches(line, it["line"])
                        and distance <= it["distance"] for it in here
                    ):
                        continue
                    seen = dict(zip((side, other), map(hexadecimal, colours)))
                    here.append({
                        **named, "way": way, "line": line, "reference": seen["reference"],
                        "candidate": seen["candidate"], "distance": distance,
                        "thickness": thick and {
                            it: round(value, 2) for it, value in zip((side, other), thick)
                        },
                        "thicker_by": thicker if thicker is None else round(
                            thicker if side == "candidate" else -thicker, 2),
                    })
        # The next node outwards may show the ground beside a line that the box of a text cuts off.
        compared = [it for it in compared if is_thickness_told(it) or not any(
            it["way"] == new["way"] and touches(it["line"], new["line"]) for new in here)] + here
    return {"missing": missing, "compared": compared}


def line_box(box, bounds):
    left, top, right, bottom = bounds
    return {"x": box[0] + left, "y": box[1] + top, "w": right - left, "h": bottom - top}


def touches(one, other):
    return all(one[at] < other[at] + other[size] + shapes.LINE_PLAY
               and other[at] < one[at] + one[size] + shapes.LINE_PLAY
               for at, size in (("x", "w"), ("y", "h")))


def name_of(node):
    text = textwrap.shorten(node["text"] or "", 40, placeholder="...")
    return f'{node["kind"]} "{text}"' if text else placed(node)


def is_thickness_told(line):
    return bool(line["thickness"]) or line["thicker_by"] is not None


def thickness_apart(line):
    thick = line["thickness"]
    return abs(thick["reference"] - thick["candidate"] if thick else line["thicker_by"] or 0)


def worst_by_node(lines, badness):
    """The worst line of each node, with the words for what it is a part of."""
    by_node = {}
    for line in lines:
        by_node.setdefault(tuple(line[it] for it in ("kind", "x", "y", "w", "h")), []).append(line)
    for found in by_node.values():
        is_frame = len({line["way"] for line in found}) > 1
        yield "a frame around" if is_frame else "a line in", max(found, key=badness)


def faults_of_lines(lines, max_ink_distance):
    for node in lines["missing"]:
        what = "a frame around" if node["is_frame"] else "a line in"
        yield f'{what} {name_of(node)} is only in the {node["only_in"]}'
    for what, worst in worst_by_node((
        line for line in lines["compared"] if thickness_apart(line) > LINE_THICKNESS
    ), thickness_apart):
        thick, by = worst["thickness"], worst["thicker_by"]
        yield f'{what} {name_of(worst)} is ' + (
            f'{thick["reference"]:.3g} px thick in the reference and {thick["candidate"]:.3g} px '
            'in the candidate' if thick else
            f'{abs(by):.3g} px {"thicker" if by > 0 else "thinner"} in the candidate')
    if max_ink_distance is None:
        return
    for what, worst in worst_by_node((
        line for line in lines["compared"]
        if line["distance"] > (min(LINE_COLOUR, max_ink_distance) if is_thickness_told(line)
                               else max_ink_distance)
    ), lambda line: line["distance"]):
        yield (f'the colour of {what} {name_of(worst)} is {worst["distance"]} off '
               f'({worst["reference"]}, {worst["candidate"]})')


def out_of_reach(reference, candidate, size):
    """A grey picture of how far each pixel of one picture is from the colours that the other has
    there and one pixel around. The soft edges of a shape that lies between the pixels are 0."""
    pictures = [on_canvas(picture, size, (0, 0, 0)) for picture in (reference, candidate)]
    furthest = Image.new("L", size, 0)
    for one, other in (pictures, reversed(pictures)):
        darkest = other.filter(ImageFilter.MinFilter(3)).split()
        lightest = other.filter(ImageFilter.MaxFilter(3)).split()
        for value, low, high in zip(one.split(), darkest, lightest):
            for beyond in (ImageChops.subtract(low, value), ImageChops.subtract(value, high)):
                furthest = ImageChops.lighter(furthest, beyond)
    return furthest


def corners_apart(beyond, box, without_text):
    """The corners of an image that show something else, such as a round one that is square in the
    other picture."""
    left, top, right, bottom = box
    found = []
    for named, across, down in zip(CORNERS, (1, -1, -1, 1), (1, 1, -1, -1)):
        x, y = left if across > 0 else right - 1, top if down > 0 else bottom - 1
        for side in CORNER_SIDES:
            reach = min(side, (right - left) // 2, (bottom - top) // 2) - 1
            if reach < 1:
                continue
            judged = Image.new("L", beyond.size, 0)
            ImageDraw.Draw(judged).polygon(
                [(x, y), (x + across * reach, y), (x, y + down * reach)], fill=255)
            histogram = beyond.histogram(ImageChops.darker(judged, without_text))
            if sum(histogram[PICTURE_DISTANCE + 1:]) > CORNER_SHARE * sum(histogram):
                found.append(named)
                break
    return found


def flat_colours_apart(one, other):
    """The flat colours of two pictures of a toggle, each beside the nearest one of the other
    picture, where these are not the same."""
    counted = [it.getcolors(it.width * it.height) for it in (one, other)]
    flat, known = ([[colour for count, colour in it if count > share * one.width * one.height]
                    for it in counted] for share in (TRACK_SHARE, TRACK_SHARE_OF_OTHER))
    pairs = [(it, min(known[1], key=lambda at: apart(at, it))) for it in flat[0] if known[1]]
    pairs += [(min(known[0], key=lambda at: apart(at, it)), it) for it in flat[1] if known[0]]
    return [pair for pair in dict.fromkeys(pairs) if apart(*pair) > LINE_COLOUR]


def compare_toggles(trees, reference, candidate):
    """The flat colours of each toggle that are not the same in both pictures."""
    size = (min(reference.width, candidate.width), min(reference.height, candidate.height))
    found = []
    for node, (x, y, w, h) in without_twins(
            it for tree in trees for it in shown(tree, ("toggle",))):
        box = (max(round(x), 0), max(round(y), 0),
               min(round(x + w), size[0]), min(round(y + h), size[1]))
        if box[0] < box[2] and box[1] < box[3]:
            found.append({
                "kind": node["kind"], "text": node.get("text"), "x": x, "y": y, "w": w, "h": h,
                "colours": [
                    {"reference": hexadecimal(one), "candidate": hexadecimal(two),
                     "distance": apart(one, two)}
                    for one, two in flat_colours_apart(reference.crop(box), candidate.crop(box))],
            })
    return found


def compare_pictures(trees, text, reference, candidate):
    """How much of each picture and each small control is something else, and which corners of an
    image are. The words over it do not count."""
    size = text.size
    smooth = ImageFilter.BoxBlur(PICTURE_MEAN)
    beyond = out_of_reach(reference, candidate, size)
    beyond_smooth = out_of_reach(reference.filter(smooth), candidate.filter(smooth), size)
    without_text = ImageChops.invert(text)
    found = []
    for node, place in without_twins(it for tree in trees for it in shown(tree, PICTURE_KINDS)):
        x, y, w, h = place
        box = (max(round(x), 0), max(round(y), 0),
               min(round(x + w), size[0]), min(round(y + h), size[1]))
        if box[0] >= box[2] or box[1] >= box[3]:
            continue
        judged = beyond_smooth if node["kind"] == "image" else beyond
        histogram = judged.crop(box).histogram(without_text.crop(box))
        pixels = sum(histogram)
        if pixels:
            differing = sum(histogram[PICTURE_DISTANCE + 1:])
            found.append({
                "kind": node["kind"], "text": node.get("text"), "x": x, "y": y, "w": w, "h": h,
                "pixels": pixels, "differing": differing, "share": round(differing / pixels, 6),
                "corners": corners_apart(judged, box, without_text)
                if node["kind"] == "image" else [],
            })
    return found


def faults_of_toggles(toggles):
    for node in toggles:
        for it in node["colours"]:
            yield (f'a colour of {name_of(node)} is {it["distance"]} off '
                   f'({it["reference"]}, {it["candidate"]})')


def faults_of_pictures(pictures):
    for node in pictures:
        if node["share"] > PICTURE_SHARE:
            yield f'{name_of(node)} shows something else in {node["share"]:.1%} of its pixels'
        elif node["corners"]:
            several = "s" if len(node["corners"]) > 1 else ""
            yield f'{name_of(node)} has another {" and ".join(node["corners"])} corner{several}'


def compare_rings(trees, distance):
    """Which round corners of each focus ring that a tree lists are not the same."""
    found = []
    for tree in trees:
        owners = {node.get("path"): node for node in tree["nodes"]}
        for ring in tree.get("rings") or []:
            place = [ring.get(member) for member in ("x", "y", "w", "h")]
            owner = owners.get(ring.get("path"), {})
            radii = owner.get("radius")
            if radii and owner.get("tag") == "svg":
                radii = [0] * 4
            if not (isinstance(radii, list) and len(radii) == 4
                    and all(isinstance(value, (int, float)) for value in [*place, *radii])):
                continue
            corners = [
                name for at, name in enumerate(CORNERS)
                if is_another_corner(distance, place, at, radii[at], reach_of(ring))
            ]
            found.append({
                "kind": owner.get("kind"), "text": owner.get("text"),
                **dict(zip(("x", "y", "w", "h"), place)), "corners": corners,
            })
    return found


def reach_of(ring):
    """How far the pixels of a ring may lie from the edge of its element."""
    if ring.get("style") == "auto":
        return RING_REACH
    lengths = [ring.get(member) for member in ("offset", "width")]
    return 1 + abs(sum(value for value in lengths if isinstance(value, (int, float))))


def is_another_corner(distance, place, at, radius, reach):
    x, y, w, h = place
    # A browser rounds its own ring on a square corner too.
    radius = max(min(radius, w / 2, h / 2), RING_REACH)
    is_right, is_low = at in (1, 2), at >= 2
    middle = (x + w - radius if is_right else x + radius,
              y + h - radius if is_low else y + radius)
    size = math.ceil(radius + reach)
    columns = range(math.floor(middle[0]), math.floor(middle[0]) + size) if is_right else range(
        math.floor(middle[0]) - size, math.ceil(middle[0]))
    rows = range(math.floor(middle[1]), math.floor(middle[1]) + size) if is_low else range(
        math.floor(middle[1]) - size, math.ceil(middle[1]))
    values = [
        distance.getpixel((column, row))
        for row in rows if 0 <= row < distance.height
        for column in columns if 0 <= column < distance.width
        if abs(math.hypot(column + 0.5 - middle[0], row + 0.5 - middle[1]) - radius) <= reach
    ]
    return sum(value > PICTURE_DISTANCE for value in values) > RING_SHARE * len(values)


def faults_of_rings(rings):
    for ring in rings:
        if ring["corners"]:
            several = "s" if len(ring["corners"]) > 1 else ""
            yield (f'the focus ring of {name_of(ring)} has another '
                   f'{" and ".join(ring["corners"])} corner{several}')


def find_marks(trees, judged, reference, candidate):
    """The spots where the pictures show something else and no node is there to be judged, such as
    the thumb of a scroll bar."""
    beyond = out_of_reach(reference, candidate, judged.size)
    beyond.paste(0, judged)
    draw = ImageDraw.Draw(beyond)
    for tree in trees:
        for _node, (x, y, w, h) in shown(tree, ("image",)):
            draw.rectangle((x - 1, y - 1, x + w, y + h), fill=0)
    differs = beyond.point([0 if value <= PICTURE_DISTANCE else 255 for value in range(256)])
    thick = differs.filter(ImageFilter.MinFilter(MARK_SIDE)).filter(
        ImageFilter.MaxFilter(MARK_SIDE)
    )
    return find_clusters(beyond, thick, None, PICTURE_DISTANCE)


def faults_of_marks(marks, max_ink_distance):
    for mark in marks:
        if max_ink_distance is not None and mark["max"] > max_ink_distance:
            yield (f'something else is drawn in {mark["w"]}x{mark["h"]} at '
                   f'{mark["x"]},{mark["y"]}, up to {mark["max"]} off')


def inside(kind, place, picture):
    """The pixels of a node that can hold letters, without the border of a box. None when the
    picture has none of them."""
    x, y, w, h = place
    edge = min(BOX_EDGE * min(w, h), BORDER_REACH) if kind in WORDED_BOX_KINDS else 0
    box = (
        max(math.floor(x + edge), 0), max(math.floor(y + edge), 0),
        min(math.ceil(x + w - edge), picture.width), min(math.ceil(y + h - edge), picture.height),
    )
    return box if box[0] < box[2] and box[1] < box[3] else None


def without_round_line(area, box, place, ground):
    """The cell of a score without the line of a round one, which its corners cut."""
    x, y, w, h = place
    inset = min(ROUND_LINE, w / 10, h / 10)
    fine = 4
    kept = Image.new("L", (area.width * fine, area.height * fine), 0)
    ImageDraw.Draw(kept).ellipse(
        [fine * (side - box[at % 2]) for at, side in enumerate(
            (x + inset, y + inset, x + w - inset, y + h - inset))], 255)
    kept = kept.resize(area.size, Image.Resampling.BOX).point(
        [0 if value < 128 else 255 for value in range(256)])
    return Image.composite(area, Image.new("RGB", area.size, ground), kept)


def colours_in(area, holes=()):
    """How often each colour is in an area, without the pixels of the holes."""
    if not holes:
        return area.getcolors(area.width * area.height)
    left = Image.new("L", area.size, 255)
    for hole in holes:
        left.paste(0, hole)
    cut = area.convert("RGB")
    cut.putalpha(left)
    return [(count, colour[:3]) for count, colour in cut.getcolors(area.width * area.height)
            if colour[3]]


def flat_ground(area, holes=()):
    """The colour under the letters of an area, or None when no colour covers enough of it."""
    colours = colours_in(area, holes)
    if not colours:
        return None
    count, ground = max(colours)
    return ground if count >= FLAT_SHARE * sum(count for count, _colour in colours) else None


def cut_texts(trees):
    """Writes the `cut` of each text that its parents cut in every tree that has it: what shows
    of it in any of them. Where one side does not cut it, all of its rectangle is judged."""
    found = [list(text_nodes(tree)) for tree in trees]
    for at, texts in enumerate(found):
        others = found[:at] + found[at + 1:]
        for node, place in texts:
            twins = [other for there in others for other, its_place in there
                     if other["kind"] == node["kind"] and is_same_place(place, its_place)]
            parts = [it.get("shown") for it in (node, *twins)]
            if all(parts):
                node["cut"] = (
                    min(math.floor(part["x"]) for part in parts),
                    min(math.floor(part["y"]) for part in parts),
                    max(math.ceil(part["x"] + part["w"]) for part in parts),
                    max(math.ceil(part["y"] + part["h"]) for part in parts),
                )


def within_cut(node, box):
    """What a cut leaves of a box of the text, or None when that is nothing."""
    if not box or "cut" not in node:
        return box
    left, top, right, bottom = node["cut"]
    box = max(box[0], left), max(box[1], top), min(box[2], right), min(box[3], bottom)
    return box if box[0] < box[2] and box[1] < box[3] else None


def text_areas(trees, icons, reference, candidate, tolerance):
    """A picture that is white where a tree has text on show. The rectangle of a label counts as a
    whole. In a box only the letters count, so that a wrong fill is not taken for text. An icon is
    no text."""
    size = (max(reference.width, candidate.width), max(reference.height, candidate.height))
    areas = Image.new("L", size, 0)
    draw = ImageDraw.Draw(areas)
    for node, place in (found for tree in trees for found in text_nodes(tree)):
        if node["kind"] in WORDED_BOX_KINDS:
            for picture in (reference, candidate):
                box = within_cut(node, inside(node["kind"], place, picture))
                letters = letters_in(picture.crop(box), tolerance) if box else None
                if letters:
                    areas.paste(255, box[:2], letters)
            continue
        x, y, w, h = place
        box = within_cut(node, (
            math.floor(x - TEXT_MARGIN),
            math.floor(y - TEXT_MARGIN),
            math.ceil(x + w + TEXT_MARGIN),
            math.ceil(y + h + TEXT_MARGIN),
        ))
        if box:
            draw.rectangle((*box[:2], box[2] - 1, box[3] - 1), fill=255)
    return ImageChops.subtract(areas, icons)


def icon_areas(drawings, reference, candidate, tolerance):
    """White where both pictures show the same icon in the same place. Its edges are softer in
    one of them, and its shape has been compared, so they are not counted with the rest."""
    size = (max(reference.width, candidate.width), max(reference.height, candidate.height))
    areas = Image.new("L", size, 0)
    for found in drawings["compared"]:
        if found["same_shape"] and max(map(abs, found["offset"])) <= shapes.OFFSET_LIMIT:
            for picture in (reference, candidate):
                box = found["box"]
                letters = letters_in(picture.crop(box), tolerance)
                if letters:
                    areas.paste(ImageChops.lighter(letters, areas.crop(box)), box[:2])
    return areas


def letters_in(area, tolerance):
    """White where an area is not its ground, and the margin around that. None without a flat
    ground, because nothing then tells the letters from what is under them."""
    ground = flat_ground(area)
    if ground is None:
        return None
    off = distances(Image.new("RGB", area.size, ground), area, area.size)
    inked = off.point([0 if value <= tolerance else 255 for value in range(256)])
    return inked.filter(ImageFilter.MaxFilter(2 * TEXT_MARGIN + 1))


def mean_of_most(colours, wanted, by):
    """The mean colour of the pixels that lie furthest off."""
    left, total = wanted, [0, 0, 0]
    for _distance, count, colour in sorted(
            ((by(colour), count, colour) for count, colour in colours), reverse=True):
        taken = min(count, left)
        total = [value + taken * channel for value, channel in zip(total, colour)]
        left -= taken
        if not left:
            break
    return [value / (wanted - left) for value in total]


def ink_of(area, ground, tolerance, holes=()):
    """The colour of the letters in an area, or None when all of it has the colour of the ground.

    Letters that are smoothed in thirds of a pixel have coloured edges, which cancel out over
    three pixels of a row. That mean tells the hue, but it is too faint. The channel in which the
    letters are furthest from the ground tells how strong the ink is."""
    letters = Image.new("RGB", (area.width + 4, area.height + 4), ground)
    letters.paste(area, (2, 2))
    for left, top, right, bottom in holes:
        letters.paste(ground, (left + 2, top + 2, right + 2, bottom + 2))
    inked = [(count, colour) for count, colour in colours_in(letters)
             if apart(colour, ground) > tolerance]
    if not inked:
        return None
    wanted = math.ceil(INK_SHARE * sum(count for count, _colour in inked))
    # Of two that are as far off, the one that is so in all channels is in the middle of a stroke.
    faint = mean_of_most(
        colours_in(letters.filter(ROW_MEAN)), wanted,
        lambda colour: (apart(colour, ground), sum(map(abs, map(int.__sub__, colour, ground)))))
    hue = [value - below for value, below in zip(faint, ground)]
    side = max(range(3), key=lambda channel: abs(hue[channel]))
    if not hue[side]:
        plain = mean_of_most(inked, wanted, lambda colour: apart(colour, ground))
        return tuple(map(round, plain))
    strong = mean_of_most(inked, wanted,
                          lambda colour: (colour[side] - ground[side]) * hue[side])
    scale = (strong[side] - ground[side]) / hue[side]
    return tuple(min(max(round(below + scale * value), 0), 255)
                 for below, value in zip(ground, hue))


def compare_inks(one, other):
    return {
        "reference": one and hexadecimal(one),
        "candidate": other and hexadecimal(other),
        "distance": apart(one, other) if one and other else 0 if one == other else 255,
    }


def compare_words(areas, grounds, greys, corner, tolerance, holes):
    """The word of a text whose letters lie elsewhere the most, and the one whose ink is furthest
    off. One word of a long text is too little of it to show in the whole."""
    words = []
    for box in shapes.words_of(greys):
        within = [tuple(side - box[at % 2] for at, side in enumerate(hole)) for hole in holes]
        inks = [ink_of(area.crop(box), ground, tolerance, within)
                for area, ground in zip(areas, grounds)]
        words.append({
            "x": corner[0] + box[0], "y": corner[1] + box[1],
            "w": box[2] - box[0], "h": box[3] - box[1],
            "elsewhere": shapes.ink_elsewhere([grey.crop(box) for grey in greys]),
            **compare_inks(*inks),
        })
    return {
        "count": len(words),
        **{f"worst_{by}": max(words, key=lambda word: word[by], default=None)
           for by in ("elsewhere", "distance")},
    }


def texts_of(trees):
    """The texts of the first tree, and those that only another one has."""
    found = list(text_nodes(trees[0]))
    for tree in trees[1:]:
        found += [
            (node, place) for node, place in text_nodes(tree)
            if not any(is_same_place(place, other) and (node["kind"] in WORDED_BOX_KINDS)
                       == (known["kind"] in WORDED_BOX_KINDS) for known, other in found)
        ]
    return found


def is_part(place, label):
    """Whether a place lies in that of a label, or reaches over it by a pixel or two, and is not
    the box around the label."""
    fits = all(
        label[side] - TEXT_MARGIN <= place[side]
        and place[side] + place[side + 2] <= label[side] + label[side + 2] + TEXT_MARGIN
        for side in (0, 1)
    )
    return fits and holds(label, place)


def parts_of_label(trees, label):
    """The places of the links in a label, and those of its marks. A mark is the filled box behind
    some of the words. The two trees measure it from other lines of the letters, so the place of
    a mark that both have is what lies in both."""
    links = [place for tree in trees for node, place in shown(tree, ("button",))
             if is_part(place, label) and not is_wordless(node)]
    marks = []
    for tree in trees:
        for node, place in shown(tree, ("container",)):
            if not node.get("background") or not is_part(place, label):
                continue
            twin = next((at for at, known in enumerate(marks) if is_same_place(known, place)), None)
            if twin is None:
                marks.append(place)
            else:
                known = marks[twin]
                x, y = max(known[0], place[0]), max(known[1], place[1])
                marks[twin] = [
                    x, y, min(known[0] + known[2], place[0] + place[2]) - x,
                    min(known[1] + known[3], place[1] + place[3]) - y,
                ]
    return links, marks


def ink_areas(trees, picture_size):
    """What each text of the trees is judged by: how to name it, the pixels, and the holes in
    them. The links and the marks of a label are judged on their own."""
    everything = Image.new("1", picture_size)
    for node, place in texts_of(trees):
        box = within_cut(node, inside(node["kind"], place, everything))
        if not box:
            continue
        links, marks = parts_of_label(trees, place) if node["kind"] == "label" else ([], [])
        holes = []
        for x, y, w, h in links + marks:
            hole = (
                math.floor(x - TEXT_MARGIN) - box[0], math.floor(y - TEXT_MARGIN) - box[1],
                math.ceil(x + w + TEXT_MARGIN) - box[0], math.ceil(y + h + TEXT_MARGIN) - box[1],
            )
            holes.append(hole)
        x, y, w, h = place
        named = {"kind": node["kind"], "text": node.get("text"), "x": x, "y": y, "w": w, "h": h}
        yield named, box, holes
        for x, y, w, h in marks:
            within = [x + MARK_EDGE, y + MARK_EDGE, w - 2 * MARK_EDGE, h - 2 * MARK_EDGE]
            box = within_cut(node, inside("label", within, everything))
            if box:
                yield {**named, "kind": "mark", "x": x, "y": y, "w": w, "h": h}, box, []


def drawings_in(trees, named):
    """The left, top, right and bottom side of what is drawn beside the letters of a control: its
    icons, and the arrow at the right end of a dropdown."""
    place = [named[side] for side in "xywh"]
    x, y, w, h = place
    if named["kind"] == "dropdown":
        yield arrow_left(place), y, x + w, y + h
    if named["kind"] in BOX_KINDS:
        for _icon, (left, top, wide, high) in (it for tree in trees for it in shown(tree, ("icon",))):
            if holds(place, (left, top, wide, high)):
                yield (left - TEXT_MARGIN, top - TEXT_MARGIN,
                       left + wide + TEXT_MARGIN, top + high + TEXT_MARGIN)


def has_to_show(trees, named, size, grounds, tolerance):
    """Whether the words of a text have to be seen in the pictures: all of it lies in them,
    nothing cuts it, and the words have another colour than what is under them."""
    place = [named[side] for side in "xywh"]
    if not all(0 <= start and start + length <= end
               for start, length, end in zip(place, place[2:], size)):
        return False
    return any(
        node["kind"] == named["kind"] and is_same_place(place, other) and "cut" not in node
        and (node.get("text") or "").strip() and (node["kind"] != "button" or "color" in node)
        and not any(is_unseen(node.get("color"), ground, tolerance) for ground in grounds)
        for tree in trees for node, other in text_nodes(tree)
    )


def is_unseen(colour, ground, tolerance):
    if not isinstance(colour, str):
        return False
    *ink, alpha = bytes.fromhex(colour[1:].ljust(8, "f"))
    return apart(ink, ground) * alpha / 255 <= tolerance


def faults_of_letters(ink):
    for node in ink["on_picture"]:
        if node["words_in"] == "neither":
            yield f"the words of {name_of(node)} are in neither picture"
        elif node["apart"] > TEXT_ON_PICTURE:
            yield f"{name_of(node)} {different_on_picture(node)}"
        elif node["outside"] > OUTSIDE_ON_PICTURE:
            yield (f'{name_of(node)} looks different on its picture: {node["outside"]:.0%} of a '
                   "letter has a colour that the other lacks")
    for node in ink["texts"]:
        if node["words_in"] == "neither":
            yield f"the words of {name_of(node)} are in neither picture"
        elif node["words_in"] in ("reference", "candidate"):
            yield f'the words of {name_of(node)} are only in the {node["words_in"]}'
        apart_by = node["letters"]
        if apart_by and apart_by["off"] > LETTERS_OFF:
            yield f'the letters of {name_of(node)} lie {apart_by["off"]} pixels off'
        elif apart_by and apart_by["elsewhere"] > LETTERS_ELSEWHERE:
            yield (f'the letters of {name_of(node)} have another shape: '
                   f'{apart_by["elsewhere"]:.0%} of their ink lies elsewhere')
        elif apart_by and not -DIGIT_NARROWER <= apart_by.get("wider", 0) <= DIGIT_WIDER:
            how = "wider" if apart_by["wider"] > 0 else "narrower"
            yield f'the digits of {name_of(node)} are {abs(apart_by["wider"])} pixels {how}'
        elif apart_by:
            word = node["words"]["worst_elsewhere"]
            if word and word["elsewhere"] > WORD_ELSEWHERE and has_ink_twice(word):
                yield (f'the letters of {word_in(word, node)} have another shape: '
                       f'{word["elsewhere"]:.0%} of their ink lies elsewhere')


def has_ink_twice(word):
    return word["reference"] and word["candidate"]


def word_in(word, node):
    return f'the word at {word["x"]}, {word["y"]} of {name_of(node)}'


def has_words_beside_its_parts(trees, named):
    """Whether a label has words that no link and no mark of it has."""
    label = [named[side] for side in "xywh"]
    links, marks = parts_of_label(trees, label)
    words = named["text"] or ""
    are_marks_told = False
    for tree in trees:
        # A mark over several lines is a node for each, all with the words of the whole mark.
        told = {}
        for node, place in shown(tree, ("button", "container")):
            if is_part(place, label):
                if node["kind"] == "button" and node.get("text"):
                    words = words.replace(node["text"], "", 1)
                elif node.get("marked"):
                    told[str(node.get("path")).split(":")[0]] = node["marked"]
        if not are_marks_told:
            for marked in told.values():
                words = words.replace(marked, "", 1)
            are_marks_told = bool(told)
    if not any(letter.isalnum() for letter in words):
        return False
    return are_marks_told or not marks or has_room_beside(trees, label, links + marks)


def has_room_beside(trees, label, parts):
    """Whether the lines of a label reach beyond its parts. One program may give the whole box of
    the label and the other its lines, so the smallest rectangle counts. Several lines always do,
    because the last one is shorter."""
    left, top, wide, high = min(
        [label] + [place for tree in trees for _node, place in shown(tree, ("label",))
                   if is_same_place(place, label)],
        key=lambda place: place[2] * place[3])
    line = min(h for _x, _y, _w, h in parts)
    if high >= 2 * line:
        return True
    reached = left
    for x, _y, w, _h in sorted(parts):
        if x - reached > line / 2:
            return True
        reached = max(reached, x + w)
    return left + wide - reached > line / 2


def compare_on_picture(trees, named, pictures, box, holes):
    """A text without a flat colour under it, and whether anything shows that it is there."""
    found = shapes.OnPicture(pictures, box, holes)
    apart_by, outside = found.compare()
    measured = {
        **named, "words_in": None,
        "contrast": found.contrast, "apart": round(apart_by, 3), "outside": round(outside, 3),
    }
    is_apart = apart_by > TEXT_ON_PICTURE or outside > OUTSIDE_ON_PICTURE
    is_seen = found.contrast >= shapes.LEAST_CONTRAST or is_apart
    colours = {
        node["color"][:7] for tree in trees for node, place in text_nodes(tree)
        if node["kind"] == named["kind"] and isinstance(node.get("color"), str)
        and node["color"][7:].lower() in ("", "ff")
        and is_same_place([named[side] for side in "xywh"], place)
    }
    if is_seen and not is_apart and colours and not holes and has_to_show(
            trees, named, pictures[0].size, [], 0):
        shown_as = [found.shows(tuple(bytes.fromhex(colour[1:])), COLOUR_REACH)
                    for colour in colours]
        is_seen = any(stands_out for _near, stands_out in shown_as)
        if not any(near for near, _stands_out in shown_as):
            is_seen, measured["words_in"] = True, "neither"
    return measured, is_seen


def compare_ink(trees, reference, candidate, tolerance):
    """The colour of each text of the trees, in the same place of both pictures."""
    texts, on_picture, not_judged = [], [], []
    pictures = (reference, candidate)
    common = (min(it.width for it in pictures), min(it.height for it in pictures))
    for named, box, holes in ink_areas(trees, common):
        areas = [picture.crop(box) for picture in pictures]
        grounds = [flat_ground(area, holes) for area in areas]
        drawn = holes + [
            tuple(round(side - box[at % 2]) for at, side in enumerate(sides))
            for sides in drawings_in(trees, named)
        ]
        if None in grounds:
            measured, is_seen = compare_on_picture(trees, named, pictures, box, drawn)
            if is_seen:
                on_picture.append(measured)
            elif not holes or has_words_beside_its_parts(trees, named):
                not_judged.append(measured)
            continue
        if named["kind"] == "radio":
            place = [named[side] for side in "xywh"]
            areas = [without_round_line(area, box, place, ground)
                     for area, ground in zip(areas, grounds)]
        one, other = (ink_of(area, ground, tolerance, drawn)
                      for area, ground in zip(areas, grounds))
        if holes and not one and not other:
            if has_words_beside_its_parts(trees, named):
                not_judged.append(named)
            continue
        if named["kind"] == "mark":
            named["behind"] = {
                "reference": hexadecimal(grounds[0]), "candidate": hexadecimal(grounds[1]),
                "distance": apart(*grounds),
            }
        words_in = "both" if one and other else "reference" if one else "candidate" if other else None
        if not words_in and has_to_show(trees, named, common, grounds, tolerance):
            words_in = "neither"
        greys = [shapes.coverage(area, ground, drawn) for area, ground in zip(areas, grounds)]
        letters = shapes.letters_apart(greys, tolerance)
        if letters and named["kind"] == "radio":
            one_wide, other_wide = map(shapes.ink_width, greys)
            letters["wider"] = round((other_wide - one_wide) / len(named["text"]), 2)
        texts.append({
            **named,
            "words_in": words_in,
            "letters": letters,
            "words": letters and compare_words(areas, grounds, greys, box, tolerance, drawn),
            **compare_inks(one, other),
        })
    return {"texts": texts, "on_picture": on_picture, "not_judged": not_judged}


def said_of_not_judged(ink, drawings):
    names = [f'the letters of {name_of(node)} at {node["x"]:g},{node["y"]:g}'
             for node in ink["not_judged"]]
    names += [name_of_drawing(node) for node in drawings["not_judged"]]
    if not names:
        return None
    listed = " and ".join(filter(None, (", ".join(names[:-1]), names[-1])))
    return f"nothing tells {listed} from what is under them"


def said_of_lines(lines):
    """The lines of which nothing says how thick they are. They have been found in both pictures and
    their colours compared, so this does not make the run one that compared nothing. What lies
    inside a label are the bars of its letters, which are judged as letters."""
    names = {f'a line in {name_of(line)}': None for line in lines["compared"]
             if not is_thickness_told(line) and not (
                 line["kind"] == "label"
                 and holds_all(*([it[side] for side in "xywh"]
                                 for it in (line, line["line"]))))}
    return names and f'nothing tells the thickness of {", ".join(names)}'


def ink_apart(inks):
    colours = ", ".join(inks[side] or "no ink" for side in ("reference", "candidate"))
    return f'{inks["distance"]} off ({colours})'


def hexadecimal(colour):
    return "#" + "".join(f"{channel:02x}" for channel in colour)


def measure(histogram, tolerance):
    """How many pixels differ, the sum of their distances, and the largest."""
    differing = sum(histogram[tolerance + 1:])
    total = sum(value * histogram[value] for value in range(tolerance + 1, 256))
    largest = max((value for value in range(tolerance + 1, 256) if histogram[value]), default=0)
    return differing, total, largest


def told(pixels, measured):
    differing, total, largest = measured
    return {
        "pixels": pixels,
        "differing": differing,
        "share": round(differing / pixels, 6) if pixels else 0,
        "mean": round(total / differing, 2) if differing else 0,
        "max": largest,
    }


def find_clusters(distance, differs, text, tolerance):
    """The differences, gathered where they lie together, the largest first."""
    box = differs.getbbox()
    if box is None:
        return []
    cells = {}
    for row in range(box[1] // CELL, (box[3] - 1) // CELL + 1):
        for column in range(box[0] // CELL, (box[2] - 1) // CELL + 1):
            area = (
                column * CELL,
                row * CELL,
                min((column + 1) * CELL, distance.width),
                min((row + 1) * CELL, distance.height),
            )
            inner = differs.crop(area).getbbox()
            if inner is None:
                continue
            here = distance.crop(area)
            left, top = area[0], area[1]
            cells[(column, row)] = {
                "box": (left + inner[0], top + inner[1], left + inner[2], top + inner[3]),
                "measured": measure(here.histogram(), tolerance),
                "text": measure(here.histogram(text.crop(area)), tolerance)[0] if text else None,
            }

    clusters = []
    while cells:
        start = next(iter(cells))
        members, reached = [cells.pop(start)], [start]
        while reached:
            column, row = reached.pop()
            for beside in [(column + dx, row + dy) for dx in (-1, 0, 1) for dy in (-1, 0, 1)]:
                if beside in cells:
                    members.append(cells.pop(beside))
                    reached.append(beside)
        left = min(member["box"][0] for member in members)
        top = min(member["box"][1] for member in members)
        right = max(member["box"][2] for member in members)
        bottom = max(member["box"][3] for member in members)
        differing = sum(member["measured"][0] for member in members)
        total = sum(member["measured"][1] for member in members)
        cluster = {
            "x": left, "y": top, "w": right - left, "h": bottom - top,
            "pixels": differing,
            "mean": round(total / differing, 2),
            "max": max(member["measured"][2] for member in members),
        }
        if text:
            cluster["text_pixels"] = sum(member["text"] for member in members)
        clusters.append(cluster)
    return sorted(clusters, key=lambda cluster: (-cluster["pixels"], cluster["y"], cluster["x"]))


def difference_picture(reference, distance, tolerance, clusters):
    """The reference in faint grey, red where the candidate differs, a frame around each
    cluster that the report lists."""
    grey = ImageOps.grayscale(reference)
    faint = Image.blend(grey, Image.new("L", grey.size, 255), 0.7).convert("RGB")
    strength = distance.point(
        [0 if value <= tolerance else 120 + value * 135 // 255 for value in range(256)]
    )
    marked = Image.composite(Image.new("RGB", grey.size, MARK), faint, strength)
    draw = ImageDraw.Draw(marked)
    for cluster in clusters:
        draw.rectangle(
            (
                cluster["x"] - 2, cluster["y"] - 2,
                cluster["x"] + cluster["w"] + 1, cluster["y"] + cluster["h"] + 1,
            ),
            outline=FRAME,
        )
    return marked


def sheet_of(panels):
    """One picture with the panels side by side and their names above them."""
    width = GAP + sum(picture.width + GAP for _name, _caption, picture in panels)
    height = CAPTION + max(picture.height for _name, _caption, picture in panels) + GAP
    sheet = Image.new("RGB", (width, height), PAPER)
    draw = ImageDraw.Draw(sheet)
    places, x = [], GAP
    for name, caption, picture in panels:
        draw.text((x, 4), caption, fill=INK)
        sheet.paste(picture, (x, CAPTION))
        places.append({"name": name, "x": x, "y": CAPTION, "w": picture.width, "h": picture.height})
        x += picture.width + GAP
    return sheet, places


def arguments(argv):
    parser = argparse.ArgumentParser(
        prog="compare.py", allow_abbrev=False,
        description="Compares two pictures of one scene, pixel by pixel.",
    )
    parser.add_argument("reference", help="the picture of the Web SDK tool")
    parser.add_argument("candidate", help="the picture of scene_shot")
    parser.add_argument("--out", required=True, metavar="DIR",
                        help="where compare.json, difference.png and sheet.png go")
    parser.add_argument("--tolerance", type=int, default=8, metavar="N",
                        help="how far a channel of a pixel may be off, of 255 (8)")
    parser.add_argument("--max-share", type=float, metavar="SHARE",
                        help="exit 1 when more than this share of all pixels differs, of 1")
    parser.add_argument("--max-text-share", type=float, metavar="SHARE",
                        help="exit 1 when more than this share of the pixels of text differs")
    parser.add_argument("--max-other-share", type=float, metavar="SHARE",
                        help="exit 1 when more than this share of the other pixels differs")
    parser.add_argument("--max-ink-distance", type=int, metavar="N",
                        help="exit 1 when the colour of a text or a mark is further off than this, "
                             "of 255, or only one picture has it")
    parser.add_argument("--reference-tree", metavar="FILE",
                        help="the tree of the reference, which says where its text is")
    parser.add_argument("--candidate-tree", metavar="FILE",
                        help="the tree of the candidate, which says where its text is")
    parser.add_argument("--clusters", type=int, default=10, metavar="N",
                        help="how many clusters of difference to list (10)")
    return parser.parse_args(argv)


def main(argv=None):
    try:
        options = arguments(argv)
    except SystemExit as stop:
        return 2 if stop.code else 0

    try:
        if not 0 <= options.tolerance <= 255:
            raise Refusal(f"--tolerance {options.tolerance} is not between 0 and 255")
        reference, candidate = open_picture(options.reference), open_picture(options.candidate)
        trees = [
            (name, read_tree(path))
            for name, path in (
                ("reference tree", options.reference_tree),
                ("candidate tree", options.candidate_tree),
            )
            if path
        ]
        if not trees:
            for option, limit in (("--max-text-share", options.max_text_share),
                                  ("--max-other-share", options.max_other_share),
                                  ("--max-ink-distance", options.max_ink_distance)):
                if limit is not None:
                    raise Refusal(
                        f"{option} needs --reference-tree or --candidate-tree, because only a "
                        "tree says where the text is"
                    )
    except Refusal as refusal:
        print(f"compare: {refusal}", file=sys.stderr)
        return 2

    size = (max(reference.width, candidate.width), max(reference.height, candidate.height))
    same_size = reference.size == candidate.size
    tolerance = options.tolerance
    distance = distances(reference, candidate, size)
    differs = distance.point([0 if value <= tolerance else 255 for value in range(256)])
    text = drawings = outlined = small_controls = dots = lines = small = toggles = rings = marks = None
    if trees:
        only_trees = [tree for _name, tree in trees]
        cut_texts(only_trees)
        places = drawings_of(only_trees, size)
        outlined = compare_outlines(only_trees, reference, candidate, tolerance)
        small_controls = compare_controls(only_trees, reference, candidate)
        with_outline = [[node[side] for side in "xywh"] for node in outlined]
        with_mark = [it for it in marks_of(only_trees, size)
                     if not any(is_same_place(it[1], other) for other in with_outline)]
        drawings = compare_drawings(
            only_trees, places + arrows_of(only_trees, size) + with_mark,
            reference, candidate, tolerance)
        dots = compare_dots(only_trees, reference, candidate)
        icons = icon_areas(drawings, reference, candidate, tolerance)
        text = text_areas(only_trees, icons, reference, candidate, tolerance)
        both = (min(reference.width, candidate.width), min(reference.height, candidate.height))
        around = without_insides((reference, candidate), outlined, only_trees)
        lines = compare_lines(line_places(only_trees, places, both), *around)
        small = [
            it for it in compare_pictures(only_trees, text, reference, candidate)
            if not any(is_same_place([it[side] for side in "xywh"], other)
                       for other in with_outline)]
        toggles = compare_toggles(only_trees, reference, candidate)
        rings = compare_rings(only_trees, distances(*around, size))
        marks = find_marks(only_trees, ImageChops.lighter(text, icons), reference, candidate)

    pixels = size[0] * size[1]
    whole = told(pixels, measure(distance.histogram(), tolerance))
    areas = None
    if text:
        text_pixels, icon_pixels = text.histogram()[255], icons.histogram()[255]
        rest = ImageChops.invert(ImageChops.lighter(text, icons))
        areas = {
            "from": [name for name, _tree in trees],
            "text": told(text_pixels, measure(distance.histogram(text), tolerance)),
            "icons": told(icon_pixels, measure(distance.histogram(icons), tolerance)),
            "other": told(
                pixels - text_pixels - icon_pixels, measure(distance.histogram(rest), tolerance)
            ),
        }
    ink = compare_ink(only_trees, reference, candidate, tolerance) if trees else None
    clusters = find_clusters(distance, differs, text, tolerance)
    listed = clusters[:max(options.clusters, 0)]

    above = []
    if not same_size:
        above.append(
            f"the sizes differ: reference {reference.width}x{reference.height}, "
            f"candidate {candidate.width}x{candidate.height}"
        )
    limits = (
        ("share", options.max_share, whole),
        ("share of the text", options.max_text_share, areas and areas["text"]),
        ("share of the rest", options.max_other_share, areas and areas["other"]),
    )
    for name, limit, measured in limits:
        if limit is not None and measured["differing"] > limit * measured["pixels"]:
            share = measured["differing"] / measured["pixels"]
            above.append(f"{name} {share:.6f} is above {limit}")
    if options.max_ink_distance is not None:
        for node in ink["texts"]:
            behind = node.get("behind")
            if behind and behind["distance"] > options.max_ink_distance:
                text = textwrap.shorten(node["text"] or "", 40, placeholder="...")
                above.append(
                    f'the colour behind the marked part of "{text}" is {behind["distance"]} off '
                    f'({behind["reference"]}, {behind["candidate"]})'
                )
            word = node["words"] and node["words"]["worst_distance"]
            if node["distance"] > options.max_ink_distance:
                above.append(f"the ink of {name_of(node)} is {ink_apart(node)}")
            elif word and word["distance"] > options.max_ink_distance:
                above.append(f"the ink of {word_in(word, node)} is {ink_apart(word)}")
    is_judged = (
        not same_size or options.max_ink_distance is not None
        or any(limit is not None for _name, limit, _measured in limits)
    )
    if is_judged and trees:
        above.extend(faults_of_controls(small_controls, options.max_ink_distance))
        above.extend(faults_of_drawings(
            drawings_beside_looks(drawings, outlined, small_controls),
            options.max_ink_distance))
        above.extend(faults_of_outlines(
            without_known_looks(outlined, small_controls), options.max_ink_distance))
        above.extend(faults_of_dots(dots, options.max_ink_distance))
        above.extend(faults_of_lines(
            {way: without_known_looks(found, small_controls) for way, found in lines.items()},
            options.max_ink_distance))
        above.extend(faults_of_pictures(without_known_looks(small, small_controls)))
        if options.max_ink_distance is not None:
            above.extend(faults_of_toggles(toggles))
        above.extend(faults_of_rings(rings))
        above.extend(faults_of_marks(marks, options.max_ink_distance))
        above.extend(faults_of_letters(ink))
    blank = [name for name, picture in (("reference", reference), ("candidate", candidate))
             if picture.getcolors(maxcolors=1)]
    moved = [name.split()[0] for name, tree in trees if tree.get("same_moment") is False]
    not_told = said_of_not_judged(ink, drawings) if trees else None
    not_compared = None
    if blank:
        not_compared = f"nothing is drawn in the {' and '.join(blank)}, which has one flat colour"
    elif moved:
        not_compared = (
            "the window changed between the picture and the tree of the " + " and the ".join(moved)
        )
    elif is_judged and not_told and not above:
        not_compared = not_told
    verdict = (
        "not compared" if not_compared else "above" if above
        else "within" if is_judged else "not judged"
    )

    out = Path(options.out)
    out.mkdir(parents=True, exist_ok=True)
    difference = difference_picture(
        on_canvas(reference, size, (0, 0, 0)), distance, tolerance, listed
    )
    difference.save(out / "difference.png")
    sheet, panels = sheet_of([
        ("reference", "reference", reference),
        ("candidate", "candidate", candidate),
        ("difference", f"difference: {whole['share']:.2%} of the pixels", difference),
    ])
    sheet.save(out / "sheet.png")

    report = {
        "reference": options.reference,
        "candidate": options.candidate,
        "size": {
            "reference": list(reference.size), "candidate": list(candidate.size), "same": same_size,
        },
        "tolerance": tolerance,
        "distance": "the largest difference of the red, green and blue values of a pixel, 0 to 255",
        **whole,
        "areas": areas,
        "ink": ink,
        "drawings": drawings,
        "outlines": outlined,
        "controls": small_controls and [report_of_control(*it) for it in small_controls],
        "dots": dots,
        "lines": lines,
        "pictures": small,
        "toggles": toggles,
        "rings": rings,
        "marks": marks,
        "clusters": listed,
        "clusters_total": len(clusters),
        "limits": {
            "max_share": options.max_share,
            "max_text_share": options.max_text_share,
            "max_other_share": options.max_other_share,
            "max_ink_distance": options.max_ink_distance,
        },
        "above": above,
        "not_compared": not_compared,
        "verdict": verdict,
        "files": {"difference": "difference.png", "sheet": "sheet.png", "panels": panels},
    }
    (out / "compare.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n"
    )

    said = not_compared or "; ".join(above) or f"{whole['share']:.2%} of {pixels} pixels differ"
    if verdict == "not judged":
        said += ", and no limit was given"
    if not_told and not_compared != not_told:
        said += f"; {not_told}"
    if trees and said_of_lines(lines):
        said += f"; {said_of_lines(lines)}"
    print(f"compare: {verdict}: {said}", file=sys.stderr)
    return 2 if not_compared else 1 if above else 0


if __name__ == "__main__":
    sys.exit(main())
