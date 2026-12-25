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
import sys
import textwrap
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps

# The kinds of node whose rectangle holds letters.
TEXT_KINDS = ("label", "button", "input", "dropdown")
# Letters reach over the rectangle of their node by a pixel or two.
TEXT_MARGIN = 2
# The kinds of TEXT_KINDS that paint a box around their letters. The border and the round corners
# of the box lie within this share of its smaller side.
BOX_KINDS = ("button", "input", "dropdown")
BOX_EDGE = 0.15
# Under a text that can be judged, one colour covers at least this share of the rectangle.
FLAT_SHARE = 0.5
# The ink is the mean of this share of the pixels of a text, those furthest from what is under
# it. The other pixels are the soft edges of the letters.
INK_SHARE = 0.1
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


def text_nodes(tree):
    """The nodes on show that hold letters, each with its place."""
    for node in tree["nodes"]:
        if node.get("kind") not in TEXT_KINDS or node.get("visible") is False:
            continue
        place = [node.get(member) for member in ("x", "y", "w", "h")]
        if not all(isinstance(value, (int, float)) for value in place):
            continue
        if place[2] > 0 and place[3] > 0:
            yield node, place


def inside(kind, place, picture):
    """The pixels of a node that can hold letters, without the border of a box. None when the
    picture has none of them."""
    x, y, w, h = place
    edge = BOX_EDGE * min(w, h) if kind in BOX_KINDS else 0
    box = (
        max(math.floor(x + edge), 0), max(math.floor(y + edge), 0),
        min(math.ceil(x + w - edge), picture.width), min(math.ceil(y + h - edge), picture.height),
    )
    return box if box[0] < box[2] and box[1] < box[3] else None


def flat_ground(area):
    """The colour under the letters of an area, or None when no colour covers enough of it."""
    pixels = area.width * area.height
    count, ground = max(area.getcolors(pixels))
    return ground if count >= FLAT_SHARE * pixels else None


def text_areas(trees, reference, candidate, tolerance):
    """A picture that is white where a tree has text on show. The rectangle of a label counts as a
    whole. In a box only the letters count, so that a wrong fill is not taken for text."""
    size = (max(reference.width, candidate.width), max(reference.height, candidate.height))
    areas = Image.new("L", size, 0)
    draw = ImageDraw.Draw(areas)
    for node, place in (found for tree in trees for found in text_nodes(tree)):
        if node["kind"] in BOX_KINDS:
            for picture in (reference, candidate):
                box = inside(node["kind"], place, picture)
                letters = letters_in(picture.crop(box), tolerance) if box else None
                if letters:
                    areas.paste(255, box[:2], letters)
            continue
        x, y, w, h = place
        draw.rectangle(
            (
                math.floor(x - TEXT_MARGIN),
                math.floor(y - TEXT_MARGIN),
                math.ceil(x + w + TEXT_MARGIN) - 1,
                math.ceil(y + h + TEXT_MARGIN) - 1,
            ),
            fill=255,
        )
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


def apart(one, other):
    return max(abs(a - b) for a, b in zip(one, other))


def ink_of(area, tolerance):
    """The colour of the letters in an area, or None when all of it has one colour. The first
    value says whether the area can be judged: under the letters there has to be a flat colour."""
    ground = flat_ground(area)
    if ground is None:
        return False, None
    inked = sorted(
        ((apart(colour, ground), count, colour)
         for count, colour in area.getcolors(area.width * area.height)
         if apart(colour, ground) > tolerance),
        reverse=True,
    )
    if not inked:
        return True, None
    wanted = math.ceil(INK_SHARE * sum(count for _distance, count, _colour in inked))
    left, total = wanted, [0, 0, 0]
    for _distance, count, colour in inked:
        taken = min(count, left)
        total = [value + taken * channel for value, channel in zip(total, colour)]
        left -= taken
        if not left:
            break
    return True, tuple(round(value / wanted) for value in total)


def compare_ink(tree, reference, candidate, tolerance):
    """The colour of each text of a tree, in the same place of both pictures."""
    texts, not_judged = [], []
    for node, place in text_nodes(tree):
        boxes = [inside(node["kind"], place, picture) for picture in (reference, candidate)]
        if not all(boxes):
            continue
        x, y, w, h = place
        named = {"kind": node["kind"], "text": node.get("text"), "x": x, "y": y, "w": w, "h": h}
        inks = [ink_of(picture.crop(box), tolerance)
                for picture, box in zip((reference, candidate), boxes)]
        if not all(can_be_judged for can_be_judged, _ink in inks):
            not_judged.append(named)
            continue
        one, other = (ink for _can_be_judged, ink in inks)
        texts.append({
            **named,
            "reference": one and hexadecimal(one),
            "candidate": other and hexadecimal(other),
            "distance": apart(one, other) if one and other else 0 if one == other else 255,
        })
    return {"texts": texts, "not_judged": not_judged}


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
                        help="exit 1 when the colour of a text is further off than this, of 255, "
                             "or only one picture has the text")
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
    text = None
    if trees:
        text = text_areas([tree for _name, tree in trees], reference, candidate, tolerance)

    pixels = size[0] * size[1]
    whole = told(pixels, measure(distance.histogram(), tolerance))
    areas = None
    if text:
        text_pixels = text.histogram()[255]
        areas = {
            "from": [name for name, _tree in trees],
            "text": told(text_pixels, measure(distance.histogram(text), tolerance)),
            "other": told(
                pixels - text_pixels,
                measure(distance.histogram(ImageChops.invert(text)), tolerance),
            ),
        }
    ink = compare_ink(trees[0][1], reference, candidate, tolerance) if trees else None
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
            if node["distance"] > options.max_ink_distance:
                colours = ", ".join(node[side] or "no ink" for side in ("reference", "candidate"))
                text = textwrap.shorten(node["text"] or "", 40, placeholder="...")
                above.append(
                    f'the ink of {node["kind"]} "{text}" is {node["distance"]} off '
                    f"({colours})"
                )
    is_judged = (
        not same_size or options.max_ink_distance is not None
        or any(limit is not None for _name, limit, _measured in limits)
    )
    blank = [name for name, picture in (("reference", reference), ("candidate", candidate))
             if picture.getcolors(maxcolors=1)]
    not_compared = None
    if blank:
        not_compared = f"nothing is drawn in the {' and '.join(blank)}, which has one flat colour"
    elif options.max_ink_distance is not None and ink["not_judged"] and not ink["texts"]:
        not_compared = f"none of the {len(ink['not_judged'])} texts stands on a flat colour"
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
    print(f"compare: {verdict}: {said}", file=sys.stderr)
    return 2 if not_compared else 1 if above else 0


if __name__ == "__main__":
    sys.exit(main())
