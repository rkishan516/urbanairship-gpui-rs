"""The look of a small control, such as a checkbox or a radio, as a drawing of a few numbers. A
control is an outline with a line, a fill and, in a radio, a dot. The numbers are those whose drawing
comes closest to all pixels of the control, soft ones too. So an outline between the pixels has the
same numbers as one on whole pixels. What no such drawing explains is the mark, and marks are
compared as whole soft pictures at the shift under two pixels at which they agree most."""

import dataclasses
import functools
import itertools
import math

from PIL import Image, ImageChops, ImageFilter, ImageStat

import outlines
import shapes

# The numbers of a look that are lengths in pixels, by their place in the list that is searched.
MIDDLE_X, MIDDLE_Y, HALF_WIDE, HALF_HIGH, RADIUS, LINE, DOT, DOT_X, DOT_Y = range(9)
SIDES = ((HALF_WIDE, HALF_HIGH), (MIDDLE_X,), (MIDDLE_Y,), (HALF_WIDE,), (HALF_HIGH,))
THICKEST_LINE = 4.6
DOT_REACH = 1.1
COARSE, FINE = (0.5, 0.25), (0.25, 0.12, 0.06, 0.03)
TURNS = 10
# Pixels so far beyond the outline are the ground.
BEYOND = 1.6
# A colour no further from the ground is the ground. Two parts so close are one.
FLAT, ONE_COLOUR = 6, 4
LEAST_PIXELS, LEAST_PIXELS_OF_DOT = 20, 8
# A focus ring reaches into its control by at most this share of it.
DEEPEST_RING = 0.3
RING_FLAT, RING_WIDTH = 4, 4
# A look with more left over than this explains nothing. Under a focus ring a line may be hidden.
UNEXPLAINED, UNEXPLAINED_IN_RING, UNEXPLAINED_BOX = 18, 10, 24
# A round look that has to fill its place and leaves more over than this may be smaller.
NOT_IN_ITS_PLACE = 3
# A round look that leaves over no more than this tells all that is there.
EXPLAINED = 3
# How far two looks of one control may be apart. Of 704 equal ones of the Web SDK and scene_shot, 95
# in 100 are within 0.32 pixels in size and all within 0.22 in place, but 5 have corners that are
# 0.87 to 1.01 rounder or less round.
SIZE_PLAY, OFFSET_PLAY, CORNER_PLAY = 0.9, 0.5, 1.05
# A soft edge is explained by a thin line as well as by a somewhat larger outline without one. So the
# sizes may be this far apart where the lines are not equally thick.
SIZE_PLAY_BY_LINE, OTHER_LINE = 1.4, 0.3
LINE_PLAY, DOT_PLAY, COLOUR_PLAY = 0.5, 1.6, 4
# The colours of equally thick lines of equal controls are up to 7 apart, and a soft line of two
# pixels in one colour is about one of 1.5 pixels in a stronger one.
COLOUR_OF_LINE, COLOUR_BY_LINE = 3, 8
# Two lines thinner than this never cover a whole pixel, so that a thinner one in a stronger colour
# looks the same. They are told apart by their contrast times their thickness.
THIN_LINE, INK_PLAY = 1.25, 20
# Another line, dot or colour counts when the pixels are this much further from it than from the own.
LEAST_RISE = 11
# Without a pixel that shows only the fill, its colour is known less well.
CLEAR_RISE = 25
# With equally thick lines nothing but the colour can raise it.
SAME_LINE, LEAST_RISE_OF_COLOUR = 0.1, 9.2
# A dot smaller than 3 pixels in only one picture raises that by less.
SMALL_DOT, LEAST_RISE_OF_DOT = 3, 4.5
# A mark is as strong as this, and one with less than this share of the other is missing.
LEAST_MARK, MISSING_MARK = 250, 0.45
# Up to this size a control gives its mark too few pixels to tell its shape as sharply.
SMALL = 14.5
SHAPE_APART, SMALL_SHAPE_APART = 0.335, 0.42
# How far a single pixel of two marks may be apart, and that of a control without a mark.
PEAK, FOREIGN_PEAK, FOREIGN_PEAK_INSIDE = 62, 30, 28
# The same for two controls whose outlines, fills and lines are the same.
SAME_PEAK, SMALL_SAME_PEAK = 52, 40
SAME_SHAPE, FAINTER = 0.1, 0.85
# From this peak on a fainter mark is told in outlines that differ too. Equal marks reach 56.
FAINTER_PEAK = 60
# Close below the limits.
DOUBTFUL_PEAK, DOUBTFUL_SIZE = 55, 0.8
# The digits of a score lie deeper in it than this. Its look has to leave less over than a control's
# and to fill most of its place, because without a line and a fill only the digits are there.
DEPTH_OF_DIGITS = 5.5
UNEXPLAINED_SCORE, LEAST_OF_SCORE = 12, 0.6
# The cells of a score may lie as far apart as treediff.py lets any two places. Equal ones are up to
# 1.0 pixels apart in size.
SIZE_PLAY_OF_SCORE, OFFSET_PLAY_OF_SCORE = 1.25, 1
# A dot has no more than a line and a fill. In 350 equal dots the size was up to 1.2 px and
# the place up to 0.7 px apart.
SIZE_PLAY_OF_DOT, OFFSET_PLAY_OF_DOT, CORNER_PLAY_OF_DOT = 1.25, 0.75, 0.75
# From this size on the colour of a mark has whole pixels.
LEAST_SIZE_OF_INK = 22
CLEAR = (128, 128, 128)
SOFT = ImageFilter.Kernel((3, 3), (1, 2, 1, 2, 4, 2, 1, 2, 1))


@dataclasses.dataclass(frozen=True)
class Area:
    """The pixels of a control, as `x`, `y` and colour. The middle of its place is the origin."""

    points: tuple
    ground: tuple
    box: tuple
    # Whether the outline seems to fill the place, because a focus ring touches it.
    is_known: bool


@dataclasses.dataclass(frozen=True)
class Look:
    lengths: tuple
    # The colours of the line, of the fill and of the dot. None where the control has no such part.
    colours: tuple
    is_round: bool
    dot_shape: str | None
    # How far the drawing is from the pixels, on average.
    residual: float

    @property
    def middle(self):
        return self.lengths[:2]

    @property
    def size(self):
        return 2 * self.lengths[HALF_WIDE], 2 * self.lengths[HALF_HIGH]

    @property
    def cut(self):
        """How far the straight sides reach beyond the round corners: 0 for a circle."""
        return min(self.lengths[2:4]) - self.lengths[RADIUS]


def beyond_edge(x, y, wide, high, radius):
    """How far a point lies outside of a rounded rectangle around the origin."""
    across, down = x - wide + radius, y - high + radius
    if across > 0 and down > 0:
        return math.hypot(across, down) - radius
    return max(across, down) - radius


def covered(beyond):
    return min(max(0.5 - beyond, 0.0), 1.0)


def shares_at(x, y, dot_x, dot_y, lengths, dot_shape):
    """The shares of a pixel that the line, the fill and the dot cover."""
    _, _, wide, high, radius, line, dot, _, _ = lengths
    radius = min(max(radius, 0), wide, high)
    beyond = beyond_edge(x, y, wide, high, radius)
    if beyond >= 0.5:
        return 0.0, 0.0, 0.0
    inside = whole = covered(beyond)
    if line and beyond > -line - 0.5:
        inside = min(whole, covered(beyond_edge(
            x, y, wide - line, high - line, max(radius - line, 0))))
    in_dot = min(inside, covered(beyond_edge(
        dot_x, dot_y, dot, dot, dot if dot_shape == "disc" else 0))) if dot_shape and dot > 0 else 0.0
    return whole - inside, inside - in_dot, in_dot


def shares_of(points, lengths, dot_shape):
    middle_x, middle_y, *_, dot_x, dot_y = lengths
    return [shares_at(abs(x - middle_x), abs(y - middle_y), abs(x - middle_x - dot_x),
                      abs(y - middle_y - dot_y), lengths, dot_shape) for x, y, _ in points]


def depth_in(point, lengths, radius=None):
    middle_x, middle_y, wide, high, own = lengths[:5]
    return -beyond_edge(abs(point[0] - middle_x), abs(point[1] - middle_y), wide, high,
                        min(own if radius is None else radius, wide, high))


def solve(rows, wanted):
    """The unknowns of a few linear equations, or None when they do not tell them."""
    count = len(wanted)
    rows = [[*row, value] for row, value in zip(rows, wanted)]
    for at in range(count):
        best = max(range(at, count), key=lambda it: abs(rows[it][at]))
        rows[at], rows[best] = rows[best], rows[at]
        if abs(rows[at][at]) < 1e-6:
            return None
        for other in range(count):
            if other != at and rows[other][at]:
                share = rows[other][at] / rows[at][at]
                for column in range(at, count + 1):
                    rows[other][column] -= share * rows[at][column]
    return [rows[at][count] / rows[at][at] for at in range(count)]


class Drawing:
    """How well the drawings of all lengths explain some pixels, each with its best colours."""

    def __init__(self, points, ground, dot_shape, fixed=(None, None, None), is_round=False):
        self.points, self.ground = points, ground
        self.dot_shape, self.fixed, self.is_round = dot_shape, fixed, is_round
        self.all = sum((value - of_ground) ** 2 for *_, colour in points
                       for value, of_ground in zip(colour, ground))
        self.folded, self.errors = {}, {}

    def whole(self, lengths):
        lengths = list(lengths)
        if self.is_round:
            lengths[RADIUS] = min(lengths[HALF_WIDE], lengths[HALF_HIGH])
        return lengths

    def fold(self, lengths):
        """The pixels that lie alike to both axes of the control are one, which is much faster."""
        key = middle_x, middle_y, dot_x, dot_y = (*lengths[:2], *lengths[DOT_X:])
        if key not in self.folded:
            folded = {}
            for x, y, colour in self.points:
                at = (abs(x - middle_x), abs(y - middle_y),
                      abs(x - middle_x - dot_x), abs(y - middle_y - dot_y))
                sums = folded.setdefault(at, [0, 0, 0, 0])
                sums[0] += 1
                for channel in range(3):
                    sums[channel + 1] += colour[channel] - self.ground[channel]
            self.folded[key] = list(folded.items())
        return self.folded[key]

    def error(self, lengths):
        key = tuple(self.whole(lengths))
        if key not in self.errors:
            self.errors[key] = self.explain(key)[0]
        return self.errors[key]

    def explain(self, lengths):
        """The sum of the squares that are left, and the colours of the parts."""
        lengths = self.whole(lengths)
        most = [0, 0, 0]
        weights = [[0.0] * 3 for _ in range(3)]
        sums = [[0.0] * 3 for _ in range(3)]
        for at, (count, *seen) in self.fold(lengths):
            shares = shares_at(*at, lengths, self.dot_shape)
            for part, share in enumerate(shares):
                if share:
                    most[part] = max(most[part], share)
                    weighted = count * share
                    for other in range(part, 3):
                        weights[part][other] += weighted * shares[other]
                    for channel in range(3):
                        sums[part][channel] += share * seen[channel]
        for part, other in ((1, 0), (2, 0), (2, 1)):
            weights[part][other] = weights[other][part]
        parts = [part for part in range(3) if most[part] > 0.02]
        left, colours = self.all, [[None] * 3 for _ in range(3)]
        for channel, ground in enumerate(self.ground):
            off = self.best_values(parts, weights, [it[channel] for it in sums], channel)
            left -= 2 * sum(value * sums[part][channel] for part, value in off.items())
            left += sum(off[part] * off[other] * weights[part][other]
                        for part in off for other in off)
            for part, value in off.items():
                colours[part][channel] = ground + value
        return max(left, 0), tuple(None if it[0] is None else tuple(it) for it in colours)

    def best_values(self, parts, weights, sums, channel):
        """How far the parts are from the ground in a channel. No colour is beyond 0 or 255."""
        ground = self.ground[channel]
        found = {part: self.fixed[part][channel] - ground for part in parts if self.fixed[part]}
        free = [part for part in parts if part not in found]
        while free:
            solved = solve(
                [[weights[part][other] for other in free] for part in free],
                [sums[part] - sum(weights[part][it] * value for it, value in found.items())
                 for part in free])
            if solved is None:
                least = min(free, key=lambda part: weights[part][part])
                found[least] = 0.0
                free.remove(least)
                continue
            worst, part, value = max((max(-ground - value, value - 255 + ground), part, value)
                                     for part, value in zip(free, solved))
            if worst <= 0.01:
                found.update(zip(free, solved))
                break
            found[part] = -ground if value < 0 else 255 - ground
            free.remove(part)
        return found

    def search(self, start, ways, steps, room, is_near=lambda _lengths: True):
        """Goes from some lengths to better ones, some of them at once, until no step helps."""
        best, lengths = self.error(start), list(start)
        for step in steps:
            for _ in range(TURNS):
                before = best
                for way, sign in itertools.product(ways, (1, -1)):
                    tried = list(lengths)
                    for at in way:
                        tried[at] += sign * step * (2 if at == RADIUS else 1)
                    if not are_possible(tried, room) or not is_near(tried):
                        continue
                    error = self.error(tried)
                    if error < best - 1e-9:
                        best, lengths = error, tried
                if before - best < 1e-3 * before + 1e-6:
                    break
        return best, lengths

    def look(self, starts, ways, room):
        """The best look that is found from some lengths."""
        nearest = sorted((self.error(start), at) for at, start in enumerate(starts))[:3]
        _, lengths = min((self.search(starts[at], ways, COARSE, room) for _, at in nearest),
                         key=lambda it: it[0])
        error, lengths = self.search(lengths, ways, FINE, room)
        lengths = self.whole(lengths)
        colours = self.explain(lengths)[1]
        return lengths, colours, math.sqrt(error / 3 / max(len(self.points), 1))

    def look_of(self, starts, ways, room):
        return look_from(*self.look(starts, ways, room), self.dot_shape, self.is_round)


def are_possible(lengths, room):
    return (0 <= lengths[LINE] <= THICKEST_LINE and 0 <= lengths[RADIUS] <= room + 1.5
            and 0 <= lengths[DOT] <= room + 0.5 and min(lengths[2:4]) > 1
            and max(abs(lengths[DOT_X]), abs(lengths[DOT_Y])) <= DOT_REACH)


def look_from(lengths, colours, residual, dot_shape, is_round):
    """A look without the parts that have the colour of the fill."""
    lengths = list(lengths)
    lengths[RADIUS] = min(lengths[RADIUS], lengths[HALF_WIDE], lengths[HALF_HIGH])
    line, fill, dot = (it and tuple(map(round, it)) for it in colours)
    if not lengths[LINE] or line is None or fill and shapes.apart(line, fill) <= ONE_COLOUR:
        lengths[LINE], line = 0, None
    if not lengths[DOT] or dot is None or fill and shapes.apart(dot, fill) <= ONE_COLOUR:
        lengths[DOT], dot = 0, None
    return Look(tuple(lengths), (line, fill, dot), is_round, dot and dot_shape, residual)


@functools.lru_cache(4096)
def look_at(area, is_circle):
    """The look that explains the pixels of a control best."""
    left, top, right, bottom = area.box
    middle = (left + right) / 2, (top + bottom) / 2
    wide, high = (right - left) / 2, (bottom - top) / 2
    room = min(wide, high)
    start = (*middle, wide, high, 0, 0, 0, 0, 0)
    points = [it for it in area.points if depth_in(it, start) > -BEYOND]
    place = () if area.is_known else SIDES
    smaller = (0,) if area.is_known else (0, 0.75)
    best = None
    if is_circle:
        # From 0 and 0.75 alone the search can miss a dot that is less than a pixel from its line.
        between = smaller if area.is_known else (0, 0.4, 0.75)
        best = circle_in(points, area, middle, wide, high, place, between)
        if area.is_known and (best.dot_shape or best.residual > NOT_IN_ITS_PLACE):
            free = circle_in(points, area, middle, wide, high, SIDES, (0.5, 1, 1.5))
            # An empty control that is smaller than its place looks like a large dot in a line.
            needs_less = best.dot_shape and not free.dot_shape
            if free.residual < (1.3 if needs_less else 0.6) * best.residual:
                best = free
        if best.residual < 12 or area.is_known:
            return best
    box = box_in(points, area, middle, wide, high, place, smaller)
    explained = [explained_by(it, points, area.ground) for it in (best, box) if it]
    return best if best and explained[0] >= explained[1] else box


def circle_in(points, area, middle, wide, high, place, smaller):
    room = min(wide, high)
    both = ((HALF_WIDE, HALF_HIGH, LINE),) if place else ()
    ways = (*place, (LINE,), *both)

    def starts(dots):
        return [(*middle, wide - by, high - by, room, line, room * dot, 0, 0)
                for by in smaller for line in (1, 2, 3) for dot in dots]

    best = Drawing(points, area.ground, None, is_round=True).look_of(starts((0,)), ways, room)
    if best.residual <= 1.5:
        return best
    with_dot = (*place, (LINE,), *both, (DOT,), (LINE, DOT))
    from_lengths = starts((0.3, 0.4, 0.5, 0.6))
    for shape in ("disc", "square"):
        drawing = Drawing(points, area.ground, shape, is_round=True)
        lengths, colours, residual = drawing.look(from_lengths, with_dot, room)
        from_lengths = [lengths]
        found = look_from(lengths, colours, residual, shape, True)
        if residual > 4 and shape == "disc":
            moved = drawing.look_of(
                [(*lengths[:DOT_X], x, y)
                 for x, y in itertools.product((-0.5, 0, 0.5), repeat=2)],
                (*place, (LINE,), *both, (DOT,), (DOT_X,), (DOT_Y,)), room)
            if moved.residual < 0.7 * residual:
                found = moved
        if found.residual < 0.8 * best.residual - 0.3:
            best = found
    return best


def box_in(points, area, middle, wide, high, place, smaller):
    """The look of a checkbox. Its mark may cover much of it, so the fill is the colour of most of
    the inside. In a small one that may be the colour of its line, so there both are tried."""
    whole = (*middle, wide, high, 0)
    fills = []
    for depth in (1.7, 3.2) if min(wide, high) < 7 else (3,):
        inner = [colour for *at, colour in points if depth_in(at, whole, 0) > depth]
        most = max(set(inner), key=lambda it: (inner.count(it), it)) if inner else None
        if not fills or most and shapes.apart(most, fills[0]) > ONE_COLOUR:
            fills.append(most)
    looks = [box_with(it, points, area, middle, wide, high, place, smaller) for it in fills]
    told = [explained_by(it, points, area.ground) for it in looks]
    return looks[-1] if told[-1] > 1.03 * told[0] + 2 else looks[0]


def box_with(most, points, area, middle, wide, high, place, smaller):
    """The look of a checkbox with a known fill. The pixels near the edge that are no mark tell its
    line."""
    room = min(wide, high)
    whole = (*middle, wide, high, 0)
    radii = (0, room * 0.25, room * 0.5, room * 0.95)

    def near_edge(reach, point):
        return depth_in(point, whole, room * 0.6) < reach

    plain = Drawing([it for it in points if near_edge(1.7, it)], area.ground, None).look_of(
        [(*middle, wide - by, high - by, radius, 0, 0, 0, 0) for by in smaller for radius in radii],
        (*place, (RADIUS,)), room)
    if most and plain.colours[1] and shapes.apart(plain.colours[1], most) <= ONE_COLOUR:
        plain = dataclasses.replace(plain, colours=(None, most, None))
    band = [it for it in points if near_edge(3.6, it)
            or most and shapes.apart(it[2], most) <= 2 and near_edge(5, it)]
    both = ((HALF_WIDE, HALF_HIGH, LINE),) if place else ()
    ways = (*place, (RADIUS,), (LINE,), *both)
    drawing = Drawing(band, area.ground, None, (None, most, None))
    lengths, colours, residual = drawing.look(
        [(*middle, wide - by, high - by, radius, line, 0, 0, 0)
         for by in smaller for radius in radii for line in (1, 2, 3)], ways, room)
    if residual > 1.5:
        kept = [point for point, off in zip(band, left_over(band, lengths, colours, None, area.ground))
                if depth_in(point, lengths) < 1.5 or max(map(abs, off)) <= 24]
        if len(kept) < len(band):
            drawing = Drawing(kept, area.ground, None, (None, most, None))
            lengths, colours, residual = drawing.look([lengths], ways, room)
    lined = look_from(lengths, colours, residual, None, False)
    told = [explained_by(it, points, area.ground) for it in (plain, lined)]
    return lined if told[1] > 1.03 * told[0] + 2 else plain


def left_over(points, lengths, colours, dot_shape, ground):
    """How far each pixel is from what the drawing gives it, by channel."""
    line, fill, dot = colours
    colours = [line or fill or dot or ground, fill or line or dot or ground,
               dot or fill or line or ground]
    return [
        tuple(point[2][at] - ground[at] - sum(
            share * (colour[at] - ground[at]) for share, colour in zip(shares, colours))
              for at in range(3))
        for point, shares in zip(points, shares_of(points, lengths, dot_shape))]


def explained_by(look, points, ground):
    """How many pixels have about the colour that the look gives them."""
    return sum(max(map(abs, off)) <= 16 for off in left_over(
        points, look.lengths, look.colours, look.dot_shape, ground))


def is_mixture(colour, one, other):
    """Whether a colour is a mixture of two others."""
    length = sum((b - a) ** 2 for a, b in zip(one, other))
    if not length:
        return False
    share = sum((it - a) * (b - a) for it, a, b in zip(colour, one, other)) / length
    return 0 < share < 1 and shapes.apart(
        colour, [round(a + share * (b - a)) for a, b in zip(one, other)]) <= FLAT


def ring_reach(picture, box, ground):
    """How many pixels of a control its focus ring covers on a side."""
    left, top, right, bottom = box
    middle = (left + right) // 2, (top + bottom) // 2
    seen, deepest = picture.load(), 0
    for x, y, right_by, down_by in ((left, middle[1], 1, 0), (right - 1, middle[1], -1, 0),
                                    (middle[0], top, 0, 1), (middle[0], bottom - 1, 0, -1)):
        if not (0 <= x - right_by < picture.width and 0 <= y - down_by < picture.height):
            continue
        ring = seen[x - right_by, y - down_by]
        if shapes.apart(ring, ground) <= FLAT:
            continue

        def at(steps):
            return seen[x + steps * right_by, y + steps * down_by]

        def is_in(steps):
            return (0 <= x + steps * right_by < picture.width
                    and 0 <= y + steps * down_by < picture.height)

        steps, room = 0, (right - left) // 2
        while steps < room and shapes.apart(at(steps), ring) <= RING_FLAT:
            steps += 1
        # A ring between the pixels is soft at both of its sides, and a pale line beside it is not.
        outer = next((step for step in range(-2, -RING_WIDTH - 2, -1)
                      if not is_in(step) or shapes.apart(at(step), ring) > RING_FLAT), None)
        is_soft = (0 < steps < room - 1 and is_mixture(at(steps), ring, at(steps + 1))
                   and outer is not None and is_in(outer - 1)
                   and is_mixture(at(outer), ring, at(outer - 1)))
        deepest = max(deepest, steps + is_soft)
    return deepest


def is_ringed(picture, place, ground):
    """Whether one colour that is not the ground lies at all four sides of a control."""
    x, y, w, h = place
    left, top, right, bottom = (math.floor(x) - 1, math.floor(y) - 1, math.ceil(x + w),
                                math.ceil(y + h))
    if left < 0 or top < 0 or right >= picture.width or bottom >= picture.height:
        return False
    middle = round(x + w / 2), round(y + h / 2)
    ring, *others = (picture.getpixel(at) for at in (
        (left, middle[1]), (right, middle[1]), (middle[0], top), (middle[0], bottom)))
    return shapes.apart(ring, ground) > FLAT and all(
        shapes.apart(ring, it) <= RING_FLAT for it in others)


def area_of(picture, place, is_circle, has_ring, around=2, ground=None,
            least_pixels=LEAST_PIXELS):
    """The pixels of a control and `around` it, without its focus ring, or None when nothing is
    drawn there, or when the control lies on a picture or beside something else."""
    x, y, w, h = place
    ground = ground or outlines.ground_beyond(picture, place)
    if ground is None:
        return None
    # On halves of a pixel the pixels on both sides of the middle have the same distances.
    origin = round(2 * x + w) / 2, round(2 * y + h) / 2
    has_ring = has_ring or is_ringed(picture, place, ground)
    if has_ring:
        box = (math.ceil(x - 0.05), math.ceil(y - 0.05),
               math.floor(x + w + 0.05), math.floor(y + h + 0.05))
        reach = ring_reach(picture, box, ground)
        if reach > DEEPEST_RING * (box[2] - box[0]):
            return None
        box = box[0] + reach, box[1] + reach, box[2] - reach, box[3] - reach
    else:
        box = (math.floor(x) - around, math.floor(y) - around,
               math.ceil(x + w) + around, math.ceil(y + h) + around)
    part = picture.crop(box)
    wide, high = part.size
    seen = part.load()

    def to_corner(column, row):
        return min(column, wide - 1 - column) + min(row, high - 1 - row)

    def points(is_kept=lambda *_at: True):
        return tuple((box[0] + column + 0.5 - origin[0], box[1] + row + 0.5 - origin[1],
                      ground if has_ring and to_corner(column, row) <= 3 else seen[column, row])
                     for row in range(high) for column in range(wide) if is_kept(column, row))

    if has_ring and any(shapes.apart(seen[at], ground) > FLAT for at in (
            (0, high // 2), (wide - 1, high // 2), (wide // 2, 0), (wide // 2, high - 1))):
        if not is_circle:
            return None
        return Area(points(lambda *at: to_corner(*at) > max(3, 0.25 * wide)), ground,
                    (x - origin[0], y - origin[1], x + w - origin[0], y + h - origin[1]), True)
    found = points()
    if not has_ring and any(shapes.apart(seen[at], ground) > FLAT for at in itertools.chain(
            itertools.product(range(wide), (0, high - 1)),
            itertools.product((0, wide - 1), range(high)))):
        return None
    inked = [(column, row) for column, row, colour in found if shapes.apart(colour, ground) > FLAT]
    if len(inked) < least_pixels:
        return None
    columns, rows = zip(*inked)
    return Area(found, ground, (min(columns) - 0.5, min(rows) - 0.5,
                                max(columns) + 0.5, max(rows) + 0.5), False)


def area_of_score(picture, place, has_ring):
    """The pixels of a score near its edge, where its line and its corners are. The next score may
    be 2 px away, so the ground is looked for above and below."""
    around = outlines.colours_around(picture, place)
    ground = around[2] if len(around) == 4 and around[2] == around[3] else None
    area = (area_of(picture, place, False, has_ring, ground=ground)
            or area_of(picture, place, False, has_ring, around=1, ground=ground))
    if area is None:
        return None
    left, top, right, bottom = area.box
    wide, high = (right - left) / 2, (bottom - top) / 2
    whole = (left + wide, top + high, wide, high, min(wide, high) * 0.6)
    return dataclasses.replace(
        area, points=tuple(it for it in area.points if depth_in(it, whole) < DEPTH_OF_DIGITS))


def is_cell(look, place):
    return (look.residual <= UNEXPLAINED_SCORE
            and min(look.size) >= LEAST_OF_SCORE * min(place[2:]))


def rise_with(area, own, other):
    """How much worse the pixels of a control are explained with the line, the dot and the colours
    of another, on average over the pixels at its edge. Its size, its place and its corners stay
    free, because they are judged as lengths."""
    points = [it for it in area.points if depth_in(it, own.lengths) > -BEYOND]
    # What the look itself does not explain is a mark.
    points = [point for point, off in zip(points, left_over(
        points, own.lengths, own.colours, own.dot_shape, area.ground)) if max(map(abs, off)) <= 48]
    room = min(own.size) / 2
    best = Drawing(points, area.ground, own.dot_shape, filled(own.colours),
                   own.is_round).error(own.lengths)
    lengths = list(own.lengths)
    lengths[LINE], lengths[DOT] = other.lengths[LINE], other.lengths[DOT]
    if not own.lengths[DOT]:
        lengths[DOT_X:] = other.lengths[DOT_X:]
    drawing = Drawing(points, area.ground, other.dot_shape, filled(other.colours), other.is_round)
    start = tuple(lengths)

    # The ring hides the edge of an outline that is a little smaller than its place.
    farthest = 0.5 if area.is_known else 1

    def is_near(tried):
        return abs(tried[DOT] - start[DOT]) <= 0.5 and all(
            abs(tried[at] - start[at]) <= farthest for at in (HALF_WIDE, HALF_HIGH))

    ways = ((HALF_WIDE, HALF_HIGH),) if area.is_known else SIDES if other.is_round else (*SIDES, (RADIUS,))
    if other.lengths[DOT]:
        ways = (*ways, (DOT,))
    worse, _ = drawing.search(start, ways, FINE[:3], room + 1, is_near)
    return math.sqrt(max(0, worse - best) / 3 / (8 * room))


def filled(colours):
    line, fill, dot = colours
    return line or fill or dot, fill or line or dot, dot or fill or line


def mark_of(area, look):
    """What a look does not explain, as a soft picture whose ground is `CLEAR`, and how deep each
    of its pixels lies in the control. Half the difference of a channel is one step."""
    off = left_over(area.points, look.lengths, look.colours, look.dot_shape, area.ground)
    return {(round(x - 0.5), round(y - 0.5)): (depth_in((x, y), look.lengths) - look.lengths[LINE], it)
            for (x, y, _), it in zip(area.points, off)}


def picture_of(mark, box, least_depth):
    left, top, right, bottom = box
    made = Image.new("RGB", (right - left, bottom - top), CLEAR)
    for (x, y), (depth, off) in mark.items():
        if depth >= least_depth:
            made.putpixel((x - left, y - top),
                          tuple(min(max(round(128 + it / 2), 0), 255) for it in off))
    return made.filter(SOFT)


def strength(picture):
    return 2 * math.sqrt(sum(ImageStat.Stat(picture).sum2))


def compare_marks(marks, least_depth):
    """How strong two marks are, how strong their difference is where they agree most, and the
    largest difference of a pixel there."""
    if not any(marks):
        return Marks(0, 0, 0, 0, (0, 0))
    columns, rows = zip(*itertools.chain(*marks))
    box = min(columns) - 4, min(rows) - 4, max(columns) + 7, max(rows) + 7
    one, other = (picture_of(it, box, least_depth) for it in marks)
    clear = Image.new("RGB", one.size, CLEAR)

    def apart(right, down):
        moved = other.transform(one.size, Image.Transform.AFFINE, (1, 0, right, 0, 1, down),
                                Image.Resampling.BILINEAR, fillcolor=CLEAR)
        return ImageChops.difference(one, moved)

    def nearest(*shifts):
        return min((strength(apart(*it)), it) for it in shifts)

    _, (right, down) = nearest(*itertools.product((-1, -0.5, 0, 0.5, 1), repeat=2))
    left, shift = nearest(*((right + x, down + y)
                            for x, y in itertools.product((0, -0.25, 0.25), repeat=2)))
    return Marks(*(strength(ImageChops.difference(it, clear)) for it in (one, other)), left,
                 2 * max(high for _, high in apart(*shift).getextrema()), shift)


@dataclasses.dataclass(frozen=True)
class Marks:
    reference: float
    candidate: float
    apart: float
    peak: int
    shift: tuple

    @property
    def shape_apart(self):
        """How far two marks are apart when one may be stronger in all pixels, from 0 to 1."""
        both = self.reference * self.candidate
        if both < 1:
            return 1.0
        alike = (self.reference ** 2 + self.candidate ** 2 - self.apart ** 2) / 2 / both
        return math.sqrt(max(0, 1 - alike * alike)) if alike > 0 else 1.0


@dataclasses.dataclass(frozen=True)
class Difference:
    """How far the looks of a control in two pictures are apart, the second from the first."""

    looks: tuple
    size: tuple
    offset: tuple
    corner: float
    line: float
    dot: float
    # How far the colours of the line, the fill and the dot are apart. 255 for a missing part.
    colours: tuple
    # How much worse a picture is explained with the line, the dot and the colours of the other.
    rise: float
    # The marks without the pixels at the edge, and with them.
    inner: Marks
    whole: Marks
    is_ringed: bool
    # Whether both pictures have pixels that show nothing but the fill.
    has_clear_fill: bool
    is_score: bool

    @property
    def is_small(self):
        return self.least_size < SMALL

    @property
    def least_size(self):
        return min(side for look in self.looks for side in look.size)

    @property
    def size_play(self):
        if self.is_score:
            return SIZE_PLAY_OF_SCORE
        return SIZE_PLAY_BY_LINE if abs(self.line) > OTHER_LINE else SIZE_PLAY

    @property
    def offset_play(self):
        return OFFSET_PLAY_OF_SCORE if self.is_score else OFFSET_PLAY

    @property
    def is_other_size(self):
        return max(map(abs, self.size)) > self.size_play

    @property
    def is_other_corner(self):
        return abs(self.corner) > CORNER_PLAY

    @property
    def is_other_line(self):
        return self.rise > LEAST_RISE and abs(self.line) > LINE_PLAY

    @property
    def has_same_ink_of_line(self):
        """Whether both lines are thin and differ no more than a softer drawing of one does."""
        lines = [look.lengths[LINE] for look in self.looks]
        parts = [look.colours[part] for part in (0, 1) for look in self.looks]
        if max(lines) >= THIN_LINE or None in parts:
            return False
        apart = max(abs((a - (c + d) / 2) * lines[0] - (b - (c + d) / 2) * lines[1])
                    for a, b, c, d in zip(*parts))
        return apart <= INK_PLAY * max(lines)

    @property
    def other_dot(self):
        """What is another at the dot: that it is `missing`, its `shape` or its `size`."""
        one, other = (look.dot_shape for look in self.looks)
        if None in (one, other) and one != other:
            least = LEAST_RISE_OF_DOT if abs(self.dot) < SMALL_DOT else LEAST_RISE
            return "missing" if self.rise > least else None
        if self.rise <= LEAST_RISE:
            return None
        return "shape" if one != other else "size" if abs(self.dot) > DOT_PLAY else None

    def other_colours(self, limit):
        """The names of the parts with another colour, each with how far it is off."""
        if self.rise <= (LEAST_RISE_OF_COLOUR if abs(self.line) < SAME_LINE else LEAST_RISE):
            return []
        by_line = {"edge": COLOUR_OF_LINE + COLOUR_BY_LINE * abs(self.line),
                   "fill": 0 if self.has_clear_fill or self.rise > CLEAR_RISE else 255}
        parts = zip(("edge", "fill", "dot"), self.colours, *(it.colours for it in self.looks))
        return [(name, off, one, other) for name, off, one, other in parts
                if one and other and off > limit + by_line.get(name, 0)
                and not (name == "edge" and self.has_same_ink_of_line)]

    @property
    def is_doubtful(self):
        """Whether something near a limit is left that no part of the looks tells, so that the
        pixels have to be judged one by one too."""
        if all(it.is_round and it.residual <= EXPLAINED for it in self.looks):
            return False
        return self.is_ringed or not self.is_small and (
            self.whole.peak >= DOUBTFUL_PEAK or max(map(abs, self.size)) > DOUBTFUL_SIZE)

    @property
    def is_same_look(self):
        one, other = self.looks
        return (max(map(abs, (*self.size, *self.offset))) < 0.12 and abs(self.corner) < 0.2
                and abs(self.line) < 0.08 and abs(self.dot) < 0.15 and max(self.colours) <= 8
                and abs(one.residual - other.residual) < 2)

    @property
    def other_mark(self):
        """What is another at the mark: that it is in `one` picture only, that it is `another`
        drawing or `fainter`, or that a control without a mark shows something `foreign`."""
        if self.is_other_line or self.is_other_size or self.other_dot in ("shape", "size"):
            return None
        whole = self.whole
        weak, strong = sorted((whole.reference, whole.candidate))
        peak = max(whole.peak, self.inner.peak)
        if self.looks[0].is_round or strong < LEAST_MARK:
            is_foreign = whole.peak >= FOREIGN_PEAK or self.inner.peak >= FOREIGN_PEAK_INSIDE
            return "foreign" if is_foreign and not self.other_dot else None
        if weak < MISSING_MARK * strong:
            return "one"
        if whole.shape_apart > (SMALL_SHAPE_APART if self.is_small else SHAPE_APART):
            return "another"
        is_fainter = whole.shape_apart < SAME_SHAPE and weak < FAINTER * strong
        if is_fainter and peak >= FAINTER_PEAK:
            return "fainter"
        if self.is_same_look:
            if is_fainter and whole.shift == (0, 0):
                return "fainter"
            if peak >= (SMALL_SAME_PEAK if self.is_small else SAME_PEAK):
                return "another"
        return "another" if not self.is_small and whole.peak >= PEAK else None


def is_same_around(pictures, place):
    x, y, w, h = place
    box = math.floor(x) - 3, math.floor(y) - 3, math.ceil(x + w) + 3, math.ceil(y + h) + 3
    one, other = (picture.crop(box) for picture in pictures)
    return ImageChops.difference(one, other).getbbox() is None


def shows_its_fill(area, look):
    fill = look.colours[1]
    return fill is None or sum(
        shapes.apart(colour, fill) <= 2 and depth_in(at, look.lengths) > look.lengths[LINE]
        for *at, colour in area.points) >= 4


def looks_of_dot(pictures, place):
    """The looks of a dot of a pager in two pictures, or None when one shows no such dot."""
    areas = [area_of(it, place, False, False, least_pixels=LEAST_PIXELS_OF_DOT) for it in pictures]
    return None if None in areas else tuple(look_at(it, False) for it in areas)


def compare(pictures, place, is_circle, has_ring, is_score=False):
    """How far the looks of a control in two pictures are apart. None when both are the same, or
    when a picture shows no control that a look explains. The digits of a score are no mark."""
    if is_same_around(pictures, place):
        return None
    areas = [area_of_score(it, place, has_ring) if is_score
             else area_of(it, place, is_circle, has_ring) for it in pictures]
    if None in areas:
        return None
    looks = one, other = tuple(look_at(it, is_circle) for it in areas)
    ringed = has_ring or any(is_ringed(it, place, area.ground)
                             for it, area in zip(pictures, areas))
    if any(it.residual > (UNEXPLAINED_BOX if not it.is_round else
                          UNEXPLAINED_IN_RING if ringed else UNEXPLAINED)
           or is_score and not is_cell(it, place) for it in looks):
        return None
    line = other.lengths[LINE] - one.lengths[LINE]
    dot = 2 * (other.lengths[DOT] - one.lengths[DOT])
    colours = tuple(0 if a is b is None else 255 if None in (a, b) else shapes.apart(a, b)
                    for a, b in zip(one.colours, other.colours))
    is_suspect = (abs(line) > LINE_PLAY or abs(dot) > DOT_PLAY or max(colours) > COLOUR_PLAY
                  or one.dot_shape != other.dot_shape)
    marks = [{} if is_score else mark_of(*it) for it in zip(areas, looks)]
    return Difference(
        looks=looks,
        size=tuple(b - a for a, b in zip(one.size, other.size)),
        offset=tuple(b - a for a, b in zip(one.middle, other.middle)),
        corner=0 if one.is_round and other.is_round else one.cut - other.cut,
        line=line, dot=dot, colours=colours,
        rise=min(rise_with(areas[0], one, other),
                 rise_with(areas[1], other, one)) if is_suspect else 0,
        inner=compare_marks(marks, 1), whole=compare_marks(marks, -math.inf),
        is_ringed=ringed, has_clear_fill=all(map(shows_its_fill, areas, looks)),
        is_score=is_score)
