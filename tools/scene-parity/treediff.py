"""Compares two geometry trees of one scene, node by node.

    python tools/scene-parity/treediff.py REFERENCE CANDIDATE [--out FILE] [--tolerance PX]

REFERENCE is the tree-<name>.json that the Web SDK tool wrote and CANDIDATE the one that
scene_shot wrote, though any two trees of the same format will do. The report is JSON, on
standard output or in the file that --out names. The exit code is 0 when the trees say the
same, 1 when they differ, and 2 when they could not be compared: a tree has no node on show, or
it could not be read, in which case there is no report.
"""

import argparse
import json
import re
import sys
from pathlib import Path

PLACE = ("x", "y", "w", "h")
COLOURS = ("color", "background")
# Members whose null means that the tool could not read them. A background that is null is a
# value: nothing is painted there.
MEASURES = {"font_size": "font_size", "font_weight": None, "opacity": "opacity"}
# What a node says, and what a field is called.
WORDS = ("text", "name")
# The kinds that a user fills in. A tree gives "" for one in which nothing is written, and null
# when it cannot tell the words that are.
FIELDS = ("dropdown", "input")
# The kinds that the Web SDK may draw with SVG.
CONTROLS = ("checkbox", "radio", "toggle")
# The look of an outline.
RING = ("style", "width", "offset", "color")
# Whether a control is on and whether the picture of an image is there.
STATES = ("checked", "loaded")
# How much of the larger of two rectangles the smaller must cover for two nodes of unlike text,
# or of no text, to count as the same node.
SAME_PLACE = 0.5
# The kinds that can take the fill of a box, with how far its edges may lie from theirs. The
# browser fills the height of the letters behind a marked text, 1 px less than its line of 24 px
# above and below.
FILLED = {"label": 2, "image": 1}
# The line that the Web SDK draws around a scroll area with the focus.
SCROLL_RING = (0x00, 0x78, 0xd7, 0xff)
# How much of the font size is blank above the letters of a row that is ROW times as high, and
# below the letters without a tail. The files of these fonts give 0.160 or more, bold and italic
# too, and those of others, such as Consolas, down to 0.04.
BLANK, ROW = 0.16, 1.2
MEASURED = ("arial", "courier new", "segoe ui", "tahoma", "times new roman", "verdana")
WITHOUT_ACCENT = re.compile(r"[ -~]+")
WITHOUT_TAIL = re.compile(r"[A-PR-Za-ehik-or-xz0-9 .:!?'\"*+=<>^~%&#-]+")


class Refusal(Exception):
    """An input that cannot be compared."""


def squash(text):
    return " ".join(text.split()) if isinstance(text, str) else ""


def number(value):
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return value
    if isinstance(value, str):
        try:
            return float(value) if "." in value else int(value)
        except ValueError:
            return None
    return None


def colour(value):
    """The four channels of "#rrggbb" or "#rrggbbaa", or None when there is no colour."""
    if not isinstance(value, str) or not re.fullmatch(r"#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})", value):
        return None
    digits = value[1:].lower() + ("ff" if len(value) == 7 else "")
    return tuple(int(digits[at:at + 2], 16) for at in (0, 2, 4, 6))


def corners(value):
    """How far each of the four corners reaches across and down. One number stands for all four
    corners, and for both ways of one corner. A corner that the tool could not read is None."""
    radii = value if isinstance(value, list) else [value] * 4
    reaches = [tuple(map(number, radius if isinstance(radius, list) else [radius] * 2))
               for radius in radii]
    reaches = [it if len(it) == 2 and None not in it else None for it in reaches]
    return reaches if len(reaches) == 4 and any(reaches) else None


def told_corners(reaches):
    return [it and (plain(it[0]) if it[0] == it[1] else list(map(plain, it))) for it in reaches]


def corners_apart(reference, candidate, limit):
    """The corners of two nodes that differ, those of the box behind a picture too, and whether a
    tool could not read one of them."""
    is_unread, found = False, None
    members = ("radius", "radius_behind")
    for one, other in ((one, other) for one in members for other in members):
        if one not in reference or other not in candidate:
            continue
        ones, others = corners(reference[one]), corners(candidate[other])
        if ones is None or others is None:
            is_unread |= ones is not others
            continue
        pairs = [pair for pair in zip(ones, others) if None not in pair]
        is_unread |= len(pairs) < 4
        by = max((b - a for pair in pairs for a, b in zip(*pair)), key=abs, default=0)
        if abs(by) > limit and (found is None or abs(by) > abs(found["by"])):
            found = {"reference": told_corners(ones), "candidate": told_corners(others),
                     "by": plain(round(by, 2))}
    return found, is_unread


def spelled(channels):
    return "#" + "".join(f"{channel:02x}" for channel in channels)


def first_family(value):
    """The first name of a list of fonts as CSS writes it, without quotes and in lower case."""
    if not isinstance(value, str):
        return None
    first = value.split(",")[0].strip().strip("\"'").strip().lower()
    return first or None


def plain(value):
    """A number without a needless fraction, so that 4.0 reads as 4."""
    return int(value) if isinstance(value, float) and value.is_integer() else value


def read_tree(path):
    try:
        tree = json.loads(Path(path).read_text(encoding="utf-8"))
    except OSError as error:
        raise Refusal(f"{path} cannot be read: {error.strerror or error}") from error
    except ValueError as error:
        raise Refusal(f"{path} is not JSON: {error}") from error
    viewport = tree.get("viewport") if isinstance(tree, dict) else None
    nodes = tree.get("nodes") if isinstance(tree, dict) else None
    if (not isinstance(viewport, dict) or number(viewport.get("w")) is None
            or number(viewport.get("h")) is None):
        raise Refusal(f"{path} is no tree: it has no viewport with w and h")
    if not isinstance(nodes, list):
        raise Refusal(f"{path} is no tree: it has no list of nodes")
    for index, node in enumerate(nodes):
        if not isinstance(node, dict) or not isinstance(node.get("kind"), str):
            raise Refusal(f"{path} is no tree: node {index} has no kind")
    return tree


def rect(node):
    values = [number(node.get(member)) for member in PLACE]
    return None if None in values else tuple(values)


def closeness(one, other):
    """1 for the same rectangle, less the further apart two are, 0 when one has none."""
    if one is None or other is None:
        return 0.0
    return 1.0 / (1.0 + sum(abs(a - b) for a, b in zip(one, other)))


def overlap(one, other):
    """The share of the larger rectangle that both cover."""
    if one is None or other is None:
        return 0.0
    width = min(one[0] + one[2], other[0] + other[2]) - max(one[0], other[0])
    height = min(one[1] + one[3], other[1] + other[3]) - max(one[1], other[1])
    larger = max(one[2] * one[3], other[2] * other[3])
    return width * height / larger if width > 0 and height > 0 and larger > 0 else 0.0


def is_near(one, other, room):
    """Whether every edge of one rectangle lies within `room` of that edge of the other."""
    return all(
        abs(one[at] - other[at]) <= room
        and abs(one[at] + one[at + 2] - other[at] - other[at + 2]) <= room
        for at in (0, 1)
    )


def grown(box, by):
    return box[0] - by, box[1] - by, box[2] + 2 * by, box[3] + 2 * by


def reaches_of(ring):
    """How far the lines of this outline reach out of its element, for each way to draw it. A
    browser draws its own ring as two lines, one pixel further in when the element has a border."""
    if ring.get("style") == "auto":
        return (2, 1), (1, 0)
    return ((number(ring.get("offset")) or 0) + (number(ring.get("width")) or 0),),


def ring_corners(ring, owner, box):
    """The corners that this outline has on its element when `box` is painted for it, or None when
    the corners of the element are not known. A browser rounds its own ring on a square element
    too, and follows the corners of the element with any other outline. An svg is square, whatever
    is drawn in it."""
    reaches = corners(0 if owner.get("tag") == "svg" else owner.get("radius")) if owner else None
    if reaches is None:
        return None
    by, = reaches_of(ring)[0] if ring.get("style") != "auto" else (1,)
    least = 3 if ring.get("style") == "auto" else 0
    most = min(box[2:]) / 2

    def follow(corner):
        corner = max(corner, least)
        return min(max(corner + by, 0), most) if corner else 0

    return [it and list(map(follow, it)) for it in reaches]


def rings_of(tree):
    """The outlines on show, or None when the tool that wrote the tree does not list them."""
    rings = tree.get("rings")
    return [ring for ring in rings if rect(ring)] if isinstance(rings, list) else None


def is_left_out_ring(ring):
    """Whether it marks the focus of a scene that opens. Such a mark has a strong colour, so
    compare.py sees it."""
    return ring.get("style") == "auto" or colour(ring.get("color")) == SCROLL_RING


class Side:
    """The nodes of one tree, with the kinds as the other tree would write them."""

    def __init__(self, tree, other):
        written_as = other.get("written_as")
        written_as = written_as if isinstance(written_as, dict) else {}
        self.nodes = tree["nodes"]
        self.kinds = [written_as.get(node["kind"], node["kind"]) for node in self.nodes]
        self.texts = [squash(node.get("text")) for node in self.nodes]
        self.rects = [rect(node) for node in self.nodes]
        self.rings = rings_of(tree)

    def is_filled(self, at):
        return self.kinds[at] in FILLED and colour(self.nodes[at].get("background")) is not None

    def boxes_of_ring(self, ring, free, room):
        """The free boxes without a fill that paint this outline of the other tree. All of its
        lines have to be there."""
        for reaches in reaches_of(ring):
            found = []
            for reach in reaches:
                edge = grown(rect(ring), reach)
                near = [at for at in free if at not in found and self.is_empty_box(at)
                        and is_near(self.rects[at], edge, room)]
                if near:
                    found.append(max(near, key=lambda at: closeness(self.rects[at], edge)))
            if len(found) == len(reaches) or (
                    len(found) == 1 and self.has_line_of_ring(ring, found[0])):
                return found
        return []

    def has_line_of_ring(self, ring, outer):
        """Whether the control in this ring was given the corners of the inner line of the ring,
        which scene_shot does when no fill lies within a pixel of the control."""
        return ring.get("style") == "auto" and any(
            self.kinds[at] in CONTROLS and self.rects[at] is not None
            and is_near(self.rects[at], rect(ring), 1)
            and is_near(self.rects[outer], grown(self.rects[at], 2), 1)
            and colour(node.get("background")) is None and any(map(any, told))
            and told == corners(self.nodes[outer].get("radius"))
            for at, node in enumerate(self.nodes)
            if (told := corners(node.get("radius"))) and None not in told)

    def owner_of(self, ring):
        """The node that this tree lists for the element of its outline."""
        path = ring.get("path")
        return next((node for node in self.nodes if path and node.get("path") == path), None)

    def is_empty_box(self, at):
        node = self.nodes[at]
        return (self.kinds[at] == "container" and self.rects[at] is not None and is_on_show(node)
                and colour(node.get("background")) is None and not node.get("border"))

    def take_mark(self, at, free, shown):
        """Gives the label or the image the fill of the free box at its place, if it has none of
        its own. A box that comes after an image covers it."""
        if self.kinds[at] not in FILLED or self.is_filled(at) or self.rects[at] is None:
            return
        for box in free:
            if self.kinds[at] == "image" and box > at:
                continue
            fill = self.nodes[box].get("background")
            if (self.kinds[box] == "container" and colour(fill) is not None
                    and self.rects[box] is not None and is_on_show(self.nodes[box])
                    and is_near(self.rects[box], self.rects[at], FILLED[self.kinds[at]])):
                behind = self.nodes[box].get("radius")
                shown[at] = {**self.nodes[at], "background": fill}
                is_round_itself = self.kinds[at] == "image" and corners(self.nodes[at].get("radius"))
                shown[at]["radius_behind" if is_round_itself else "radius"] = behind
                free.remove(box)
                return


def pair_rings(reference, candidate, free_reference, free_candidate, room):
    """The focus rings that the verdict leaves out, each with the trees that have it, those of
    each side that the other should have and does not, and the pairs of an outline and the boxes
    that paint it. The boxes of a ring are no longer free."""
    listed, lone, painted = [], ([], []), []
    theirs = list(candidate.rings or [])
    for ring in reference.rings or []:
        twin = next((it for it in theirs if is_near(rect(it), rect(ring), room)
                     and all(it.get(member) == ring.get(member) for member in RING)), None)
        if twin is not None:
            theirs.remove(twin)
            listed.append({**ring, "in": "both"})
            continue
        boxes = place_ring(ring, "reference", candidate, free_candidate, room, listed, lone[0])
        painted += [paired_ring(ring, reference, candidate, box) for box in boxes]
    for ring in theirs:
        boxes = place_ring(ring, "candidate", reference, free_reference, room, listed, lone[1])
        painted += [paired_ring(ring, candidate, reference, box)[::-1] for box in boxes]
    return listed, lone, painted


def paired_ring(ring, side, other, box):
    """The outline of one side as the box would have to be that the other side paints for it, and
    that box."""
    owner = side.owner_of(ring)
    text = owner.get("text") if owner else None
    outline = {"kind": "ring", "path": ring.get("path"), "text": text,
               "radius": ring_corners(ring, owner, other.rects[box])}
    drawn = other.nodes[box]
    return outline, {"kind": "ring", "path": drawn.get("path"), "text": text,
                     "radius": drawn.get("radius")}


def place_ring(ring, side, other, free, room, listed, lone):
    """Looks for the ring of one side among the boxes of the other. The answer is those boxes."""
    boxes = other.boxes_of_ring(ring, free, room)
    free[:] = [at for at in free if at not in boxes]
    if boxes:
        listed.append({**ring, "in": "both"})
    elif other.rings is None and is_left_out_ring(ring):
        listed.append({**ring, "in": side})
    else:
        lone.append({**ring, "kind": "ring"})
    return boxes


def pair_up(reference, candidate, room):
    """Pairs of positions in the two sides, each with whether the pair keeps the order, the
    positions left over, the two sides' nodes with the background that a box gives them, the
    focus rings that the verdict leaves out, those that only one side has, and the outlines with
    the boxes that paint them."""
    pairs = in_order(reference, candidate)
    taken_reference = {a for a, _ in pairs}
    taken_candidate = {b for _, b in pairs}
    free_reference = [at for at in range(len(reference.nodes)) if at not in taken_reference]
    free_candidate = [at for at in range(len(candidate.nodes)) if at not in taken_candidate]
    found = [(a, b, True) for a, b in pairs]

    # The same kind and text at another place in the order, the nearest first. What only one side
    # shows is the last choice.
    twins = sorted(
        (not are_shown_alike(reference, a, candidate, b),
         -closeness(reference.rects[a], candidate.rects[b]), a, b)
        for a in free_reference for b in free_candidate
        if reference.texts[a]
        and reference.kinds[a] == candidate.kinds[b]
        and reference.texts[a] == candidate.texts[b]
    )
    for *_, a, b in twins:
        if a in free_reference and b in free_candidate:
            found.append((a, b, False))
            free_reference.remove(a)
            free_candidate.remove(b)

    # The same kind at the same place, whatever the text.
    near = sorted(
        ((overlap(reference.rects[a], candidate.rects[b]),
          not are_filled_alike(reference, a, candidate, b), a, b)
         for a in free_reference for b in free_candidate
         if reference.kinds[a] == candidate.kinds[b]),
        key=lambda entry: (-entry[0], *entry[1:]),
    )
    for share, _, a, b in near:
        if share >= SAME_PLACE and a in free_reference and b in free_candidate:
            found.append((a, b, False))
            free_reference.remove(a)
            free_candidate.remove(b)

    shown_reference, shown_candidate = list(reference.nodes), list(candidate.nodes)
    for a, b, _ in found:
        if candidate.is_filled(b):
            reference.take_mark(a, free_reference, shown_reference)
        elif reference.is_filled(a):
            candidate.take_mark(b, free_candidate, shown_candidate)

    rings, lone_rings, painted = pair_rings(reference, candidate, free_reference, free_candidate,
                                            room)

    # A box without a text that lies elsewhere, so that the report tells how far it moved.
    far = sorted(
        ((-closeness(reference.rects[a], candidate.rects[b]), a, b)
         for a in free_reference for b in free_candidate
         if reference.kinds[a] == candidate.kinds[b]
         and not reference.texts[a] and not candidate.texts[b]
         and is_on_show(reference.nodes[a]) and is_on_show(candidate.nodes[b])),
    )
    for _, a, b in far:
        if a in free_reference and b in free_candidate:
            found.append((a, b, False))
            free_reference.remove(a)
            free_candidate.remove(b)

    return (sorted(found), free_reference, free_candidate, shown_reference, shown_candidate,
            rings, lone_rings, painted)


def may_pair(reference, a, candidate, b):
    """Whether two nodes say the same. Without a text only the place tells one from another."""
    if (reference.kinds[a] != candidate.kinds[b]
            or reference.texts[a] != candidate.texts[b]):
        return False
    if reference.texts[a]:
        return are_shown_alike(reference, a, candidate, b)
    one, other = reference.rects[a], candidate.rects[b]
    return one is None or other is None or overlap(one, other) >= SAME_PLACE


def are_shown_alike(reference, a, candidate, b):
    """Whether both are on show or both are not. A hidden page of a pager can hold the same text."""
    return is_on_show(reference.nodes[a]) == is_on_show(candidate.nodes[b])


def are_filled_alike(reference, a, candidate, b):
    """Whether both have a fill or both have none. The lines of a focus ring lie at the place of
    the box they surround, and only the fill tells them from it."""
    one, other = (colour(side.nodes[at].get("background"))
                  for side, at in ((reference, a), (candidate, b)))
    return (one is None) == (other is None)


def in_order(reference, candidate):
    """The most pairs of equal kind and text that keep the order of both sides. Among equally
    many, the most with a text, then the most that are filled alike, then the ones whose rectangles
    lie closest."""
    rows, columns = len(reference.nodes), len(candidate.nodes)
    nothing = (0, 0, 0, 0.0)
    best = [[nothing] * (columns + 1) for _ in range(rows + 1)]
    step = [[None] * (columns + 1) for _ in range(rows + 1)]
    for a in range(rows - 1, -1, -1):
        for b in range(columns - 1, -1, -1):
            choices = []
            if may_pair(reference, a, candidate, b):
                count, texts, alike, near = best[a + 1][b + 1]
                gained = (
                    count + 1,
                    texts + (1 if reference.texts[a] else 0),
                    alike + are_filled_alike(reference, a, candidate, b),
                    near + closeness(reference.rects[a], candidate.rects[b]),
                )
                choices.append((gained, "pair"))
            choices.append((best[a + 1][b], "skip reference"))
            choices.append((best[a][b + 1], "skip candidate"))
            best[a][b], step[a][b] = max(choices, key=lambda choice: choice[0])
    pairs, a, b = [], 0, 0
    while a < rows and b < columns:
        if step[a][b] == "pair":
            pairs.append((a, b))
            a, b = a + 1, b + 1
        elif step[a][b] == "skip reference":
            a += 1
        else:
            b += 1
    return pairs


def is_only_a_box(node):
    """Whether the Web SDK tool tells the box of a drawing and not what is painted in it. It gives
    the drawing of a control and the dot of a pager a fill only when the shape covers the box."""
    is_drawing = (node["kind"] in CONTROLS and node.get("tag") == "svg"
                  or node["kind"] == "container" and node.get("radius", 0) is None)
    return bool(node.get("tag") and is_drawing and colour(node.get("background")) is None)


def is_in_the_middle(painted, box, room):
    """Whether a rectangle lies in another, as far from each side as from the one across."""
    return painted and box and all(
        painted[at + 2] <= box[at + 2] + room
        and abs(painted[at] + painted[at + 2] / 2 - box[at] - box[at + 2] / 2) <= room
        for at in (0, 1))


def compare_pair(reference, candidate, tolerance):
    """What differs between two nodes, and which members one of them could not tell."""
    differences, unread = {}, []
    of_drawing = ()
    for box, painted in ((reference, candidate), (candidate, reference)):
        if is_only_a_box(box) and not painted.get("tag"):
            of_drawing = ("background", "radius")
            if box["kind"] == "container" and is_in_the_middle(
                    rect(painted), rect(box), tolerance["position"]):
                of_drawing += PLACE

    def measure(member, limit):
        one, other = number(reference.get(member)), number(candidate.get(member))
        if one is None and other is None:
            return
        if one is None or other is None or abs(other - one) > limit and member in of_drawing:
            unread.append(member)
        elif abs(other - one) > limit:
            differences[member] = {
                "reference": plain(one), "candidate": plain(other),
                "by": plain(round(other - one, 2)),
            }

    for member in PLACE:
        measure(member, tolerance["position"])
    for member, named in MEASURES.items():
        measure(member, tolerance[named] if named else 0)

    radius, is_unread = corners_apart(reference, candidate, tolerance["radius"])
    if radius and "radius" not in of_drawing:
        differences["radius"] = radius
    elif radius or is_unread:
        unread.append("radius")

    for member in COLOURS:
        one, other = colour(reference.get(member)), colour(candidate.get(member))
        if one is None and other is None:
            continue
        if one is None or other is None:
            if member == "background" and member not in of_drawing:
                differences[member] = {
                    "reference": spelled(one) if one else None,
                    "candidate": spelled(other) if other else None,
                }
            else:
                unread.append(member)
            continue
        by = max(abs(a - b) for a, b in zip(one, other))
        if by > tolerance["colour"]:
            differences[member] = {
                "reference": spelled(one), "candidate": spelled(other), "by": by,
            }

    one = first_family(reference.get("font_family"))
    other = first_family(candidate.get("font_family"))
    if one is None or other is None:
        if one is not other:
            unread.append("font_family")
    elif one != other:
        differences["font_family"] = {"reference": one, "candidate": other}

    for member in STATES:
        one, other = reference.get(member), candidate.get(member)
        if one is None or other is None:
            if one is not other:
                unread.append(member)
        elif one != other:
            differences[member] = {"reference": one, "candidate": other}

    is_field = reference.get("kind") in FIELDS and is_on_show(reference) and is_on_show(candidate)
    for member in WORDS:
        one, other = reference.get(member), candidate.get(member)
        if one is None or other is None:
            if member == "text" and is_field and "" in (one, other):
                differences[member] = {"reference": one, "candidate": other}
            elif one is not other:
                unread.append(member)
        elif squash(one) != squash(other):
            differences[member] = {"reference": squash(one), "candidate": squash(other)}

    return differences, unread


def is_on_show(node):
    return node.get("visible", True) is not False


def is_blank_edge(node):
    """Whether a parent leaves so little of this text that no letter is in it. The Web SDK tells
    that a part of the row shows, and scene_shot whether a letter was painted."""
    left, whole, text = node.get("shown"), rect(node), node.get("text")
    left = rect(left) if isinstance(left, dict) else None
    size = number(node.get("font_size"))
    row = re.fullmatch(r"([0-9.]+)px", str(node.get("line_height")))
    if (None in (left, whole, size, row) or not isinstance(text, str)
            or first_family(node.get("font_family")) not in MEASURED):
        return False
    blank = BLANK * size + (float(row[1]) - ROW * size) / 2
    top, bottom = left[1] - whole[1], whole[1] + whole[3] - left[1] - left[3]
    return bool(
        WITHOUT_ACCENT.fullmatch(text) and left[3] + top <= blank
        or WITHOUT_TAIL.fullmatch(text) and left[3] + bottom <= blank
    )


def shows_the_scene(node):
    """A shade is no scene yet, and neither is a box without a fill, which may be a focus ring."""
    if not is_on_show(node) or node.get("kind") == "shade":
        return False
    fill = colour(node.get("background"))
    return node.get("kind") != "container" or (fill is not None and fill[3] > 0)


def brief(node):
    told = {member: node.get(member) for member in ("path", "kind", "text", *PLACE)}
    told["visible"] = is_on_show(node)
    return told


def paints(one, other):
    """Whether this node covers what is under it in both trees."""
    if not (is_on_show(one) and is_on_show(other)):
        return False
    if one["kind"] == other["kind"] == "image":
        return False not in (one.get("loaded"), other.get("loaded"))
    return all((colour(node.get("background")) or (0,))[-1] > 0 for node in (one, other))


def cover_each_other(one, other, room):
    """Whether two rectangles have more in common than a rounded edge."""
    return all(
        min(one[at] + one[at + 2], other[at] + other[at + 2]) - max(one[at], other[at]) > room
        for at in (0, 1)
    )


def covering_differently(pairs, shown_reference, shown_candidate, room):
    """The pairs of painted nodes that overlap in both trees and lie the other way round in one.
    Two boxes of one colour look the same in either order."""
    painted = [(a, b) for a, b, _ in pairs if paints(shown_reference[a], shown_candidate[b])
               and rect(shown_reference[a]) and rect(shown_candidate[b])]
    found = []
    for at, (a, b) in enumerate(painted):
        for c, d in painted[at + 1:]:
            if (a < c) == (b < d):
                continue
            sides = ((shown_reference[a], shown_reference[c]),
                     (shown_candidate[b], shown_candidate[d]))
            if (all(cover_each_other(rect(one), rect(other), room) for one, other in sides)
                    and any("image" in (one["kind"], other["kind"])
                            or colour(one.get("background")) != colour(other.get("background"))
                            for one, other in sides)):
                found.append({"reference": list(map(brief, sides[0])),
                              "candidate": list(map(brief, sides[1][::-1]))})
    return found


def compare(reference_tree, candidate_tree, tolerance):
    reference = Side(reference_tree, candidate_tree)
    candidate = Side(candidate_tree, reference_tree)
    (pairs, free_reference, free_candidate, shown_reference, shown_candidate, rings,
     lone_rings, painted) = pair_up(reference, candidate, tolerance["position"])

    differing, out_of_order, kinds_not_told, visible, not_compared = [], [], [], [], {}
    for a, b, keeps_order in pairs:
        one, other = shown_reference[a], shown_candidate[b]
        named = {
            "kind": one["kind"],
            "text": squash(one.get("text")) or squash(other.get("text")) or None,
            "reference_path": one.get("path"),
            "candidate_path": other.get("path"),
        }
        differences, unread = compare_pair(one, other, tolerance)
        for member in unread:
            not_compared[member] = not_compared.get(member, 0) + 1
        if differences:
            differing.append({**named, "differences": differences})
        if not keeps_order:
            out_of_order.append(named)
        if one["kind"] != other["kind"]:
            kinds_not_told.append(
                {**named, "reference_kind": one["kind"], "candidate_kind": other["kind"]}
            )
        seen = [is_on_show(node) for node in (one, other)]
        if seen[0] != seen[1] and not is_blank_edge(one if seen[0] else other):
            visible.append({**named, "reference": seen[0], "candidate": seen[1]})

    covering = covering_differently(pairs, shown_reference, shown_candidate, tolerance["position"])

    of_rings = []
    for one, other in painted:
        apart, is_unread = corners_apart(one, other, tolerance["radius"])
        if is_unread:
            not_compared["radius"] = not_compared.get("radius", 0) + 1
        said = {"kind": "ring", "text": squash(one["text"]) or None,
                "reference_path": one["path"], "candidate_path": other["path"],
                "differences": {"radius": apart}}
        # The two lines of a ring say the same about its corners.
        if apart and not any(it["text"] == said["text"] and it["differences"] == said["differences"]
                             for it in of_rings):
            of_rings.append(said)
    differing += of_rings

    def lone(side, free, other_tree):
        left_out = other_tree.get("left_out")
        left_out = left_out if isinstance(left_out, list) else []
        shown, hidden, expected = [], [], []
        for at in free:
            told = brief(side.nodes[at])
            if told["kind"] in left_out:
                expected.append(told)
            elif told["visible"]:
                shown.append(told)
            else:
                hidden.append(told)
        return shown, hidden, expected

    only_reference, hidden_reference, left_out_reference = lone(
        reference, free_reference, candidate_tree
    )
    only_candidate, hidden_candidate, left_out_candidate = lone(
        candidate, free_candidate, reference_tree
    )

    only_reference += map(brief, lone_rings[0])
    only_candidate += map(brief, lone_rings[1])

    lists = [tree["left_out"] if isinstance(tree.get("left_out"), list) else []
             for tree in (reference_tree, candidate_tree)]
    left_out_of_both = sorted(set(map(str, lists[0])) & set(map(str, lists[1])))

    viewports = [
        {"w": plain(number(tree["viewport"]["w"])), "h": plain(number(tree["viewport"]["h"]))}
        for tree in (reference_tree, candidate_tree)
    ]
    same_viewport = viewports[0] == viewports[1]
    is_same = same_viewport and not (
        differing or only_reference or only_candidate or visible or covering)
    nothing_on_show = [
        name for name, side in (("reference", reference), ("candidate", candidate))
        if not any(map(shows_the_scene, side.nodes))
    ]
    of_two_moments = [
        name for name, tree in (("reference", reference_tree), ("candidate", candidate_tree))
        if tree.get("same_moment") is False
    ]
    return {
        "tolerance": tolerance,
        "viewport": {"reference": viewports[0], "candidate": viewports[1], "same": same_viewport},
        "nodes": {
            "reference": len(reference.nodes), "candidate": len(candidate.nodes),
            "paired": len(pairs),
        },
        "verdict": (
            "not compared" if nothing_on_show or of_two_moments
            else "same" if is_same else "different"
        ),
        "nothing_on_show": nothing_on_show,
        "of_two_moments": of_two_moments,
        "differing": differing,
        "only_reference": only_reference,
        "only_candidate": only_candidate,
        "hidden_only_reference": hidden_reference,
        "hidden_only_candidate": hidden_candidate,
        "left_out": left_out_reference + left_out_candidate,
        "rings": rings,
        "in_neither": left_out_of_both,
        "kinds_not_told": kinds_not_told,
        "not_compared": not_compared,
        "visible": visible,
        "covering": covering,
        "out_of_order": out_of_order,
    }


def not_judged(report):
    """What the report lists and the verdict leaves out, so that `same` does not hide it."""
    hidden = report["hidden_only_reference"] + report["hidden_only_candidate"]
    kinds = ", ".join(sorted({node["kind"] for node in report["left_out"]}))
    rings = [ring["in"] for ring in report["rings"]]
    counts = (
        (len(report["out_of_order"]), "out of order"),
        (len(report["left_out"]), f"left out by the other tree ({kinds})"),
        (rings.count("both"), "focus ring in both, whose look compare.py judges"),
        (rings.count("reference"), "focus ring only in the reference, which compare.py judges"),
        (rings.count("candidate"), "focus ring only in the candidate, which compare.py judges"),
        (len(hidden), "hidden without a partner"),
        (len(report["kinds_not_told"]), "pairs of two kinds"),
        (sum(report["not_compared"].values()), "members that only one tree knew"),
    )
    said = [f"{count} {what}" for count, what in counts if count]
    said += [f"any {kind}, which neither tree lists" for kind in report["in_neither"]]
    return f"; not judged: {', '.join(said)}" if said else ""


def arguments(argv):
    parser = argparse.ArgumentParser(
        prog="treediff.py", allow_abbrev=False,
        description="Compares two geometry trees of one scene, node by node.",
    )
    parser.add_argument("reference", help="tree-<name>.json of the Web SDK tool")
    parser.add_argument("candidate", help="tree-<name>.json of scene_shot")
    parser.add_argument("--out", metavar="FILE",
                        help="write the report here, not to standard output")
    parser.add_argument("--tolerance", type=float, default=1.0, metavar="PX",
                        help="how far x, y, w and h may be apart (1)")
    parser.add_argument("--colour-tolerance", type=int, default=0, metavar="N",
                        help="how far a channel of a colour may be apart, of 255 (0)")
    parser.add_argument("--font-size-tolerance", type=float, default=0.5, metavar="PX",
                        help="how far font sizes may be apart (0.5)")
    parser.add_argument("--radius-tolerance", type=float, default=0.5, metavar="PX",
                        help="how far corner radii may be apart (0.5)")
    parser.add_argument("--opacity-tolerance", type=float, default=0.01, metavar="SHARE",
                        help="how far opacities may be apart, of 1 (0.01)")
    return parser.parse_args(argv)


def main(argv=None):
    try:
        options = arguments(argv)
    except SystemExit as stop:
        return 2 if stop.code else 0
    tolerance = {
        "position": options.tolerance,
        "colour": options.colour_tolerance,
        "font_size": options.font_size_tolerance,
        "radius": options.radius_tolerance,
        "opacity": options.opacity_tolerance,
    }
    try:
        reference, candidate = read_tree(options.reference), read_tree(options.candidate)
    except Refusal as refusal:
        print(f"treediff: {refusal}", file=sys.stderr)
        return 2

    report = {
        "reference": options.reference, "candidate": options.candidate,
        **compare(reference, candidate, tolerance),
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    if options.out:
        out = Path(options.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(text, encoding="utf-8", newline="\n")
    else:
        sys.stdout.write(text)

    if report["nothing_on_show"]:
        print(
            "treediff: not compared: no node is on show in the "
            + " and ".join(report["nothing_on_show"]),
            file=sys.stderr,
        )
        return 2
    if report["of_two_moments"]:
        print(
            "treediff: not compared: the window changed between the picture and the tree of the "
            + " and the ".join(report["of_two_moments"]),
            file=sys.stderr,
        )
        return 2
    print(
        f"treediff: {report['verdict']}: {len(report['differing'])} of "
        f"{report['nodes']['paired']} pairs differ, {len(report['only_reference'])} only in the "
        f"reference, {len(report['only_candidate'])} only in the candidate, "
        f"{len(report['visible'])} visible in only one tree"
        + (f", {len(report['covering'])} overlap in the other order" if report["covering"] else "")
        + not_judged(report),
        file=sys.stderr,
    )
    return 0 if report["verdict"] == "same" else 1


if __name__ == "__main__":
    # A pipe on Windows has the code page of the system, which lacks most characters.
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
