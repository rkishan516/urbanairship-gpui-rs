"""The outline of a small control, such as a checkbox, that is drawn smaller than its rectangle, and
what lies inside it. compare.py uses it, because one program draws such an outline between the
pixels and the other on whole ones, so its edges are no part of the mark in it."""

import functools
import itertools
import math
import operator
import statistics

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps

import shapes

# An outline is a line of two pixels, of which half a pixel may lie further in and another may be
# soft. What is so many pixels in from its edge is judged for its colour and its shape.
OUTLINE = 3
# A pixel less has the soft edge too. Softened by a pixel and with a pixel of play, equal controls
# stay under 0.37 of their contrast there. A dot that is missing, of another colour or 0.3 instead
# of 0.5 of its outline begins at 0.44. Measured with outlines of 8 to 36 pixels.
OUTLINE_SOFT = 2
INSIDE_APART = 0.4
# The whole control differs by up to 0.59, at the round corners of a checkbox. A round outline
# instead of a square one differs by all of it.
WHOLE_APART = 0.7
# Outlines whose sizes and middles agree to this many pixels are equal to 0.25 inside and to 0.29 in
# the whole. Round corners instead of square ones begin at 0.36 and 0.64.
ALIGNED = 0.3
ALIGNED_INSIDE_APART = 0.3
ALIGNED_WHOLE_APART = 0.45
# Equal outlines are up to 1.51 pixels larger or smaller and lie up to 0.51 pixels off.
SIZE_PLAY = 1.75
# The lines around equal outlines are up to 0.24 pixels thicker or thinner.
LINE_PLAY = 0.4
OFFSET_PLAY = 0.75
# In less than this a check mark is cut by the outline, so only that it is there can be judged.
WHOLE_MARK = 8
# An outline fills this share of the rectangle around it, and a check mark without one does not.
PLUMP = 0.7
GROUND = 128
# A circle fills 0.79 of the rectangle around it. A check mark of 8 pixels covers half of the edge.
SQUARE = 0.87
EDGE_SHARE = 0.4
LEAST_ROOM = 0.5
# The ground is the fill of an outline too when it has this share of the inside.
PART = 0.2
# A line that is no further from its ground and its fill has no colour of its own.
LEAST_LINE = 24
LINE_ENDS = 0.1
# A line up to three pixels thick is looked for in so many pixels, in steps of a tenth of a pixel.
ACROSS = 6
LINE_STEP = 0.05
COLOUR_PLAY = 4
WHOLE_LINE = 1.5
NARROW, WIDE = ImageFilter.MinFilter(3), ImageFilter.MaxFilter(3)


def edge_of(size):
    width, height = size
    return [(x, y) for x in range(width) for y in (0, height - 1)] + [
        (x, y) for y in range(height) for x in (0, width - 1)]


def further_in(mask, steps):
    """A mask without the pixels at its edge. Outside of the mask nothing is white."""
    framed = Image.new("L", (mask.width + 2, mask.height + 2), 0)
    framed.paste(mask, (1, 1))
    for _ in range(steps):
        framed = framed.filter(NARROW)
    return framed.crop((1, 1, mask.width + 1, mask.height + 1))


def closed(mask):
    """A mask without its gaps of a pixel or two, such as where a check mark cuts the edge."""
    framed = Image.new("L", (mask.width + 4, mask.height + 4), 0)
    framed.paste(mask, (2, 2))
    return framed.filter(WIDE).filter(NARROW).crop((2, 2, mask.width + 2, mask.height + 2))


def body_of(area):
    """White where an area shows a control: all that the ground at its edge does not reach. None
    without a flat ground around the control. A corner may hold the end of a focus ring."""
    ground = shapes.ground_of(area)
    if ground is None:
        return None
    body = shapes.distance_from(area, ground).point(
        [255 if value > shapes.FLAT else 0 for value in range(256)])
    width, height = area.size
    if any(body.getpixel((x, y))
           and (width / 4 <= x < width * 3 / 4 or height / 4 <= y < height * 3 / 4)
           for x, y in edge_of(area.size)):
        return None
    for at in edge_of(area.size):
        if body.getpixel(at) != GROUND:
            ImageDraw.floodfill(body, at, GROUND)
    body = closed(body.point([0 if value == GROUND else 255 for value in range(256)]))
    box = body.getbbox()
    if box is None:
        return None
    room = (box[2] - box[0]) * (box[3] - box[1])
    return body if body.histogram()[255] >= PLUMP * room else None


def is_square(body):
    left, top, right, bottom = body.getbbox()
    return body.histogram()[255] >= SQUARE * (right - left) * (bottom - top)


def bend_of(body):
    """How far a circle lies from a straight edge on average within the two rows in its middle."""
    left, _, right, _ = body.getbbox()
    return 1 / (3 * (right - left))


def colour_at_edge(area, mask):
    """The colour of most of the edge of a mask, or None."""
    edge = ImageChops.subtract(mask, further_in(mask, 1))
    colours = Image.composite(area.convert("RGBA"), Image.new("RGBA", area.size), edge)
    found = [(count, colour[:3]) for count, colour in colours.getcolors(area.width * area.height)
             if colour[3]]
    if not found:
        return None
    count, colour = max(found)
    return colour if count >= shapes.GROUND_SHARE * sum(count for count, _ in found) else None


def from_mixtures(colour, one, other):
    """How far a colour is from all mixtures of two others."""
    way = [b - a for a, b in zip(one, other)]
    length = sum(it * it for it in way)
    off = [b - a for a, b in zip(one, colour)]
    share = min(max(sum(map(operator.mul, off, way)) / length, 0), 1) if length else 0
    return math.dist(off, [share * it for it in way])


def rows_into(area, body):
    """The outer pixels of an outline, from its edge inwards, in the middle of its four sides."""
    left, top, right, bottom = body.getbbox()
    wide, high = (right - left) // 3, (bottom - top) // 3
    steps = range(OUTLINE + 1)
    rows = [[(left + at, y) for at in steps] for y in range(top + high, bottom - high)]
    rows += [[(right - 1 - at, y) for at in steps] for y in range(top + high, bottom - high)]
    rows += [[(x, top + at) for at in steps] for x in range(left + wide, right - wide)]
    rows += [[(x, bottom - 1 - at) for at in steps] for x in range(left + wide, right - wide)]
    return [[area.getpixel(at) for at in row] for row in rows]


def thickness(shares):
    """How thick a line is, from the shares that its pixels have of its colour, the outer first."""
    peak = shares.index(max(shares))
    found = 0
    for at, share in enumerate(shares):
        if at > peak and share < LINE_ENDS:
            break
        found += min(share, 1)
    return found


def rows_across(area, ground, body):
    """One row for each side of an outline, in its middle, from a pixel outside of it inwards."""
    left, top, right, bottom = body.getbbox()
    x, y = (left + right) // 2, (top + bottom) // 2
    middles = [(at, 0) for at in range(ACROSS)]
    for pixels in (
            [((left - 1 + at, y - 1), (left - 1 + at, y)) for at, _ in middles],
            [((right - at, y - 1), (right - at, y)) for at, _ in middles],
            [((x - 1, top - 1 + at), (x, top - 1 + at)) for at, _ in middles],
            [((x - 1, bottom - at), (x, bottom - at)) for at, _ in middles]):
        yield [
            [statistics.mean(channel) for channel in zip(*(
                area.getpixel(at) if 0 <= at[0] < area.width and 0 <= at[1] < area.height
                else ground for at in pair))]
            for pair in pixels]


@functools.cache
def lines_of_steps():
    """Lines as the share of each pixel of a row that is ground, line and fill, by thickness."""
    def share(at, start, end):
        return max(min(at + 1, end) - max(at, start), 0)

    return [(thick / 10, [(share(at, 0, edge / 10), share(at, edge / 10, (edge + thick) / 10),
                           share(at, (edge + thick) / 10, ACROSS)) for at in range(ACROSS)])
            for edge in range(21) for thick in range(0, 31)]


def lines_that_explain(row, ground, fill, step):
    """The thickness and the colour of each line that gives a row its colours."""
    near = step * max(shapes.apart(ground, pixel) for pixel in row) + 2
    found = []
    for thick, shares in lines_of_steps():
        rest = [[seen - of_ground * low - of_fill * high
                 for seen, low, high in zip(pixel, ground, fill)]
                for pixel, (of_ground, _, of_fill) in zip(row, shares)]
        weight = sum(share * share for _, share, _ in shares)
        line = [min(max(sum(share * it[channel] for it, (_, share, _) in zip(rest, shares))
                        / weight, 0), 255) if weight else fill[channel] for channel in range(3)]
        if all(abs(it - share * of_line) <= near
               for pixel, (_, share, _) in zip(rest, shares) for it, of_line in zip(pixel, line)):
            found.append((thick, tuple(map(round, line))))
    return found


def have_whole_pixels(one, other):
    """Whether two lines of this thickness show their own colour. One of a single pixel that lies
    between the pixels looks like a paler one of two pixels, but then the other is thinner."""
    return min(one, other) >= WHOLE_LINE and abs(one - other) <= LINE_PLAY


def lines_apart(one, other):
    """How far two lines are apart, as a multiple of what equal ones may be."""
    colour = shapes.apart(one[1], other[1]) if one[0] and other[0] else 0
    return max(abs(one[0] - other[0]) / LINE_PLAY, colour / COLOUR_PLAY)


class Outlines:
    """The same control in two pictures, with an outline that both draw inside its rectangle."""

    def __init__(self, areas, bodies):
        self.areas = areas
        self.grounds = [shapes.ground_of(area) for area in areas]
        self.bodies = bodies
        self.body = ImageChops.darker(*bodies)

    def spans(self):
        """Where the outline begins and ends in the middle row and column of each picture."""
        width, height = self.body.size
        return [
            (shapes.extent([area.getpixel((x, height // 2)) for x in range(width)]),
             shapes.extent([area.getpixel((width // 2, y)) for y in range(height)]))
            for area in self.areas]

    def fill_of(self, area, ground):
        """The colour between the outline and its mark, and whether it is sure. The gap around a
        small dot may have no pixel of its own colour, so it is what differs most from the dot."""
        inside = further_in(self.body, OUTLINE_SOFT).load()
        seen = [area.getpixel((x, y)) for x in range(area.width) for y in range(area.height)
                if inside[x, y]]
        if not seen or sum(shapes.apart(colour, ground) <= shapes.FLAT
                           for colour in seen) >= PART * len(seen):
            return ground, bool(seen)
        most = max(set(seen), key=lambda colour: (seen.count(colour), colour))
        middle = area.getpixel((area.width // 2, area.height // 2))
        other = max(seen, key=lambda colour: (shapes.apart(colour, most), colour))
        if shapes.apart(most, middle) > shapes.FLAT or shapes.apart(most, other) <= shapes.FLAT:
            return most, True
        beside = [colour for row in rows_into(area, self.body) for colour in row[OUTLINE:]]
        return (most, True) if 2 * beside.count(most) > len(beside) else (other, False)

    def line_of(self, area, ground, body):
        """The colour of the line around the outline, how thick it is, and whether that is sure. A
        line without a colour of its own is None. The soft pixels on both sides of a line are mixed
        from its colour and that of the ground or of the fill, so the line has the colour that is
        furthest from all mixtures of those two."""
        fill, is_sure = self.fill_of(area, ground)
        met = rows_into(area, body)
        strongest = [max(row[:OUTLINE], key=lambda it: (from_mixtures(it, ground, fill), it))
                     for row in met]
        colour = max(set(strongest), key=lambda it: (strongest.count(it), it))
        whole = from_mixtures(colour, ground, fill)
        if whole < LEAST_LINE:
            return None, None, is_sure
        return colour, statistics.median(
            thickness([from_mixtures(it, ground, fill) / whole for it in row])
            for row in met), is_sure

    def edges(self):
        """The colour right inside of the soft edge of each outline, or None for a round outline,
        whose edge is soft all along, and where the mark covers most of it."""
        found = []
        for area, body in zip(self.areas, self.bodies):
            seen = [colour for row in rows_into(area, body) for colour in row[1:OUTLINE]]
            most = max(set(seen), key=lambda colour: (seen.count(colour), colour))
            is_told = is_square(body) and seen.count(most) >= EDGE_SHARE * len(seen)
            found.append(most if is_told else None)
        return found

    def hidden_lines(self):
        """The lines of a colour between those of the ground and of the fill, which look like a soft
        edge. Of all lines that explain the pixels of a side, the two most alike count, and of the
        four sides the second worst. None without one fill."""
        pictures = []
        for area, ground, body in zip(self.areas, self.grounds, self.bodies):
            rows = list(rows_across(area, ground, body))
            beyond = [tuple(map(round, pixel)) for row in rows for pixel in row[ACROSS // 2:]]
            fill = max(set(beyond), key=lambda colour: (beyond.count(colour), colour))
            if 2 * beyond.count(fill) < len(beyond):
                return None
            near = LINE_STEP + (0 if is_square(body) else bend_of(body))
            pictures.append([lines_that_explain(row, ground, fill, near) for row in rows])
        sides = [min((lines_apart(*it), it) for it in itertools.product(one, other))
                 for one, other in zip(*pictures) if one and other]
        return sorted(sides)[-2][1] if len(sides) == 4 else None

    def lines(self):
        """The line in each picture as `line_of` tells it. When the fill is not sure, the line may
        have been taken for a mixture, so the two most alike colours at the edges count."""
        found = [self.line_of(*it) for it in zip(self.areas, self.grounds, self.bodies)]
        if all(is_sure for *_line, is_sure in found) or None in (found[0][0], found[1][0]):
            return found
        one, other = (
            {colour for row in rows_into(area, body) for colour in row[:OUTLINE]
             if shapes.apart(colour, ground) > LEAST_LINE}
            for area, ground, body in zip(self.areas, self.grounds, self.bodies))
        alike = min(itertools.product(one, other), key=lambda pair: (shapes.apart(*pair), pair))
        return [(colour, None, False) for colour in alike]

    def apart_by(self):
        """The largest difference inside of the outline and in the whole place of the control, as
        shares of the contrast of the control."""
        inside = further_in(self.body, OUTLINE_SOFT)
        strongest = max(shapes.distance_from(*it).getextrema()[1]
                        for it in zip(self.areas, self.grounds))
        one, other = (area.filter(shapes.SOFTENED) for area in self.areas)
        moved = [shapes.largest_channel(ImageChops.difference(one, ImageChops.offset(other, *by)))
                 for by in itertools.product((-1, 0, 1), repeat=2)]
        return (min(ImageChops.darker(inside, it).getextrema()[1] for it in moved) / strongest,
                min(it.getextrema()[1] for it in moved) / strongest)

    def marks(self, tolerance):
        """What each picture shows on the fill inside of the outline as drawings, and whether the
        outline leaves enough of them to tell their shape. None without one fill."""
        inside = further_in(self.body, OUTLINE)
        if not inside.getbbox():
            inside = further_in(self.body, OUTLINE_SOFT)
        if not inside.getbbox():
            return None
        fills = [colour_at_edge(area, inside) for area in self.areas]
        softer = [colour_at_edge(area, further_in(self.body, OUTLINE_SOFT)) for area in self.areas]
        if None in fills or None in softer or any(
                shapes.apart(*it) > shapes.FLAT for it in zip(fills, softer)):
            return None
        drawn = []
        for area, fill in zip(self.areas, fills):
            framed = Image.new("RGB", (area.width + 2, area.height + 2), fill)
            framed.paste(area, (1, 1), inside)
            drawn.append(shapes.Drawing(framed, tolerance))
        left, top, right, bottom = inside.getbbox()
        return drawn, min(right - left, bottom - top) >= WHOLE_MARK


def shares_apart(wide, high):
    """How far equal controls may be apart inside of their outlines and in the whole."""
    is_aligned = all(
        span["offset"] is not None and abs(span["offset"]) < ALIGNED
        and abs(span["reference"] - span["candidate"]) < ALIGNED for span in (wide, high))
    return ((ALIGNED_INSIDE_APART, ALIGNED_WHOLE_APART) if is_aligned
            else (INSIDE_APART, WHOLE_APART))


def colours_around(picture, place):
    """The colours in the middle of the four sides of a control, beyond its focus ring."""
    x, y, w, h = place
    reach = shapes.RING_REACH + 1
    beside = ((x - reach, y + h / 2), (x + w + reach, y + h / 2),
              (x + w / 2, y - reach), (x + w / 2, y + h + reach))
    return [picture.getpixel((int(left), int(top))) for left, top in beside
            if 0 <= left < picture.width and 0 <= top < picture.height]


def has_ground_around(picture, place, ground):
    """Whether a control stands on this colour."""
    return any(shapes.apart(colour, ground) <= shapes.FLAT
               for colour in colours_around(picture, place))


def ground_beyond(picture, place):
    """The colour of the most sides of a control, beyond its focus ring, or None."""
    found = colours_around(picture, place)
    return max(set(found), key=lambda colour: (found.count(colour), colour)) if found else None


def inside_of_circle(picture, place, box):
    """The part of a picture in a box, in which the fill of a circle that fills its place goes on
    where the box holds a corner of its line."""
    x, y, w, h = place
    part = picture.crop(box)
    middle = x + w / 2 - round(box[0]) - 0.5, y + h / 2 - round(box[1]) - 0.5
    beyond = {at: math.dist(at, middle) - min(w, h) / 2 + OUTLINE
              for at in itertools.product(range(part.width), range(part.height))}
    beside = [part.getpixel(at) for at, by in beyond.items() if -1 < by <= 0]
    if not beside:
        return part
    fill = max(set(beside), key=lambda colour: (beside.count(colour), colour))
    if beside.count(fill) >= shapes.GROUND_SHARE * len(beside):
        for at, by in beyond.items():
            if by > 0:
                part.putpixel(at, fill)
    return part


def outlines_of(pictures, place, has_ring, is_full):
    """The outlines of a control in two pictures, or None when one of them has none inside the
    rectangle of the control. A focus ring may reach into the control by a pixel, and a soft edge
    may begin right at the edge of the rectangle. A control that is known to fill its place has no
    outline that touches its ring."""
    size = min(place[2:]) + 2
    for reach in (-1,) if has_ring else (0, 1):
        found = outlines_in(pictures, place, reach)
        if found and all(
            has_ground_around(picture, place, ground)
            for picture, ground in zip(pictures, found.grounds)
        ) and (reach < 1 or all(
            span and min(span[0], size - span[1]) >= 1 + LEAST_ROOM
            for spans in found.spans() for span in spans
        )):
            return found
    return outlines_in(pictures, place, -1, True) if has_ring and not is_full else None


def outlines_in(pictures, place, reach, is_framed=False):
    """The outlines within so many pixels around a place. An outline that touches its focus ring has
    no ground beside it, so it is framed with the ground beyond the ring. Three pixels in
    each corner are the ring's."""
    x, y, w, h = place
    box = (max(round(x) - reach, 0), max(round(y) - reach, 0),
           min(round(x + w) + reach, *(it.width for it in pictures)),
           min(round(y + h) + reach, *(it.height for it in pictures)))
    if min(box[2] - box[0], box[3] - box[1]) <= 2 * OUTLINE:
        return None
    areas = [picture.crop(box) for picture in pictures]
    if is_framed:
        grounds = [ground_beyond(picture, place) for picture in pictures]
        if None in grounds:
            return None
        for area, ground in zip(areas, grounds):
            for x, y in itertools.product((0, area.width - 1), (0, area.height - 1)):
                for at in ((x, y), (abs(x - 1), y), (x, abs(y - 1))):
                    area.putpixel(at, ground)
        areas = [ImageOps.expand(area, OUTLINE, ground) for area, ground in zip(areas, grounds)]
    bodies = [body_of(area) for area in areas]
    return None if None in bodies else Outlines(areas, bodies)
