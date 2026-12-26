"""The shape of the icons of two pictures, and the frames and lines around their controls and
texts. compare.py uses it for what a count of differing pixels does not tell."""

import itertools
import math
import statistics

from PIL import Image, ImageChops, ImageFilter

# An icon is compared twice, because two programs draw the edges of one icon differently. Each
# value is the share of the ink of one picture that finds no ink in the other. Measured with the
# 40 icons of a scene, drawn by the Web SDK and by scene_shot in three sizes: one icon stays under
# 0.011 and 0.106, and two different ones pass at least one of the limits from 28 pixels up.
#
# The ink from this strength on, of the strongest ink of the icon, compared with a pixel of play.
WIDE_INK = 0.25
WIDE_LIMIT = 0.03
# The strong ink, which must find at least weak ink in the same pixel.
STRONG_INK = 0.8
WEAK_INK = 0.08
STRONG_LIMIT = 0.11
# Two drawings have as much ink when the amounts differ by no more than this share. A colour
# that is 32 of 255 fainter changes the amount by as much.
AMOUNT_PLAY = 0.125
# An icon further off than this has moved. Less is told and not judged.
OFFSET_LIMIT = 1.5
# One colour covers at least this share of the edge of a place whose icon can be judged.
GROUND_SHARE = 0.5

# How far a line of up to 4 pixels is from what is on both sides of it, and how far the same line
# has to be from it in the other picture. A pale border does not stand for a black ring.
LINE_CONTRASTS = ((40, 20), (120, 60))
LINE_REACHES = (2, 4)
# What a line may have become in the other picture: up to 6 pixels thick.
COVER_REACHES = (2, 4, 6)
LINE_LENGTH = 24
# The sides of a small control are lines from this share of its size on.
SIDE_SHARE = 0.6
# A line may be this far off in the other picture, and may have gaps there, as an underline has
# at the letters that reach through it.
LINE_PLAY = 2
# Two neighbours that are at most so far apart are one ground, and no soft edge of a line. The
# ground of a line is looked for so many pixels beyond it.
FLAT = 6
EDGE_REACH = 9
# A line is measured where its ground is even along this share of it, or along so many pixels.
EVEN_SHARE = 0.9
EVEN_LENGTH = 48
# On uneven ground a line and all its soft edges end within so many pixels of its marked rows.
LINE_BESIDE = 3

# A letter begins where it has this share of the strongest colour of its text.
LETTER_EDGE = 0.35
# The same letters may lie a pixel further in the other picture.
LETTER_PLAY = 1
# The words of a line are this far apart, or by this share of the height of their letters, and the
# lines by more than LINE_GAP. Below WORD_WIDTH the edges of the letters are most of a word.
WORD_GAP = 3
WORD_GAP_SHARE = 0.2
LINE_GAP = 2
WORD_WIDTH = 8
WORD_MARGIN = 2
SLIVER = 4
# The pieces between such gaps. The bars of letters are shorter.
PIECE_LENGTH = 8
GAP_SHARE = 0.6
# A focus ring lies this far around its control.
RING_REACH = 5

# What stands on a picture has no ground to take its ink from. So the two places are laid over each
# other, softened by a pixel and with a pixel of play, and each difference that is left is taken as
# a share of the contrast near it, which is how far a pixel is from the mean around it. The contrast
# of the whole place would count a hard edge of the picture beside a pale icon. Measured with 200
# places that both programs draw alike: texts stay under 0.36 and icons under 0.24. Changed icons
# begin at 0.30. Of the changed texts some lie below the limit of 0.38.
SOFTENED = ImageFilter.BoxBlur(1)
NEAR_CONTRAST = ImageFilter.MaxFilter(11)
AROUND = ImageFilter.BoxBlur(8)
PICTURE_MARGIN = 8
# Two letters in one place even out their difference when it is softened, and a paler colour hides
# in it. So a text is also judged by its pixels that are further than OUTSIDE from every colour next
# to them in the other picture, as a share of a window of a letter's size. Equal texts have up to
# 0.09, a grey instead of a white one 0.45 and more.
OUTSIDE = 40
LETTER_WINDOW = (5, 7)
# Less contrast than this does not show that anything stands on the picture.
LEAST_CONTRAST = 24


def moved(picture, dx, dy):
    """The picture shifted, with black where nothing was."""
    width, height = picture.size
    return picture.crop((-dx, -dy, width - dx, height - dy))


def ground_of(area):
    """The colour of most of the edge of an area, or None. The edge tells it, because a filled
    icon may cover more of the area than its ground."""
    width, height = area.size
    pixels = area.load()
    edge = [pixels[x, y] for x in range(width) for y in (0, height - 1)]
    edge += [pixels[x, y] for y in range(height) for x in (0, width - 1)]
    ground = max(set(edge), key=lambda colour: (edge.count(colour), colour))
    return ground if edge.count(ground) >= GROUND_SHARE * len(edge) else None


def apart(one, other):
    """The largest difference of the red, green and blue values of two colours."""
    return max(abs(a - b) for a, b in zip(one, other))


def largest_channel(area):
    red, green, blue = area.split()
    return ImageChops.lighter(ImageChops.lighter(red, green), blue)


def distance_from(area, ground):
    return largest_channel(ImageChops.difference(area, Image.new("RGB", area.size, ground)))


def from_strength(ink, share):
    return ink.point([255 if value > share * 255 else 0 for value in range(256)])


def extent(line):
    """Where the ink of a row of pixels begins and ends, to a part of a pixel, or None without a
    ground of one colour at both ends or without ink."""
    if apart(line[0], line[-1]) > FLAT:
        return None
    inked = [at for at, colour in enumerate(line) if apart(colour, line[0]) > FLAT]
    if not inked:
        return None
    first, last = inked[0], inked[-1]

    def covered(at, inwards):
        whole = max(apart(line[it], line[0]) for it in (at, min(max(at + inwards, first), last)))
        return apart(line[at], line[0]) / whole

    if first == last:
        return first, first + 1
    return first + 1 - covered(first, 1), last + covered(last, -1)


def dot_of(picture, place):
    """The colour in the middle of a dot, and where it begins and ends across and down."""
    x, y, w, h = place
    left, top = max(math.floor(x) - 1, 0), max(math.floor(y) - 1, 0)
    right, bottom = min(math.ceil(x + w) + 1, picture.width), min(
        math.ceil(y + h) + 1, picture.height)
    middle = min(int(x + w / 2), right - 1), min(int(y + h / 2), bottom - 1)
    return picture.getpixel(middle), (
        extent([picture.getpixel((at, middle[1])) for at in range(left, right)]),
        extent([picture.getpixel((middle[0], at)) for at in range(top, bottom)]),
    )


def share_outside(ink, other):
    return ImageChops.subtract(ink, other).histogram()[255] / max(ink.histogram()[255], 1)


def centre_of(ink):
    total = across = down = 0
    pixels = ink.load()
    for y in range(ink.height):
        for x in range(ink.width):
            strength = pixels[x, y]
            total += strength
            across += strength * x
            down += strength * y
    return across / total, down / total


class Drawing:
    """What an area shows on its ground: an icon, or nothing."""

    def __init__(self, area, tolerance):
        self.ground = ground_of(area)
        self.is_judged = self.ground is not None
        self.ink = None
        if not self.is_judged:
            return
        distance = distance_from(area, self.ground)
        strongest = distance.getextrema()[1]
        if strongest <= tolerance:
            return
        # From 0 to 255 for the strongest ink of the drawing.
        self.ink = distance.point([min(255, value * 255 // strongest) for value in range(256)])
        self.amount = sum(value * count for value, count in enumerate(distance.histogram()))
        pixels, strengths = area.load(), distance.load()
        self.colour = next(pixels[x, y] for y in range(area.height) for x in range(area.width)
                           if strengths[x, y] == strongest)


def colour_distance(one, other):
    """How far the colours of two drawings are apart. A thin stroke between two rows of pixels
    is fainter than one within a row, but both have as much ink. That is no other colour."""
    strengths = [
        [channel - under for channel, under in zip(drawing.colour, drawing.ground)]
        for drawing in (one, other)
    ]
    plain = max(abs(a - b) for a, b in zip(one.colour, other.colour))
    if one.ground != other.ground or abs(one.amount / other.amount - 1) > AMOUNT_PLAY:
        return plain
    reaches = [max(map(abs, strength)) for strength in strengths]
    evened = [[channel * min(reaches) / reach for channel in strength]
              for strength, reach in zip(strengths, reaches)]
    return min(plain, round(max(abs(a - b) for a, b in zip(*evened))))


def outside_of(area, other):
    """How far each pixel is from the colours that the other area has around it."""
    highest, lowest = (other.filter(around(3))
                       for around in (ImageFilter.MaxFilter, ImageFilter.MinFilter))
    return largest_channel(ImageChops.lighter(ImageChops.subtract(area, highest),
                                              ImageChops.subtract(lowest, area)))


def densest(mask):
    """The largest share of a window of a letter's size that is white."""
    across, down = LETTER_WINDOW
    padded = Image.new("L", (mask.width + 2 * across, mask.height + 2 * down), 0)
    padded.paste(mask, LETTER_WINDOW)
    return padded.filter(ImageFilter.BoxBlur(LETTER_WINDOW)).getextrema()[1] / 255


class OnPicture:
    """One place of two pictures of a size, without the holes, which are boxes in that place."""

    def __init__(self, pictures, box, holes=()):
        self.pictures = pictures
        size = [min(sides) for sides in zip(*(picture.size for picture in pictures))]
        self.around = [max(side - PICTURE_MARGIN, 0) for side in box[:2]]
        self.around += [min(side + PICTURE_MARGIN, end) for side, end in zip(box[2:], size)]
        self.judged = Image.new(
            "L", [end - start for start, end in zip(self.around, self.around[2:])], 0)
        # Two pixels at the edge of the pictures are softened with what lies outside of them.
        inner = [max(side, 2) for side in box[:2]]
        inner += [min(side, end - 2) for side, end in zip(box[2:], size)]
        inner = [side - self.around[at % 2] for at, side in enumerate(inner)]
        if inner[0] < inner[2] and inner[1] < inner[3]:
            self.judged.paste(255, tuple(inner))
        for hole in holes:
            sides = [box[at % 2] - self.around[at % 2] + round(side) + (2 if at > 1 else -2)
                     for at, side in enumerate(hole)]
            if sides[0] < sides[2] and sides[1] < sides[3]:
                self.judged.paste(0, tuple(sides))
        self.areas = [picture.crop(self.around) for picture in pictures]
        self.sharp = [largest_channel(ImageChops.difference(area, area.filter(AROUND)))
                      for area in self.areas]
        self.contrast = max(self.within(sharp).getextrema()[1] for sharp in self.sharp)

    def within(self, mask):
        return ImageChops.darker(mask, self.judged)

    def shows(self, colour, reach):
        """Whether a picture has the colour here, and whether it stands out from what is around."""
        near, stands_out = False, False
        for area, sharp in zip(self.areas, self.sharp):
            close = self.within(distance_from(area, colour).point(
                [255 if value <= reach else 0 for value in range(256)]))
            near = near or close.getbbox() is not None
            seen = ImageChops.darker(close, sharp.point(
                [255 if value >= LEAST_CONTRAST else 0 for value in range(256)]))
            stands_out = stands_out or seen.getbbox() is not None
        return near, stands_out

    def compare(self):
        """The largest difference as a share of the contrast near it, and the densest share of
        pixels with a colour that the other picture lacks there."""
        left, top, right, bottom = self.around
        area, other = self.areas[0], self.pictures[1]
        soft = area.filter(SOFTENED)
        strong = [255 if value > OUTSIDE else 0 for value in range(256)]
        contrasts = self.within(ImageChops.lighter(*self.sharp)).filter(NEAR_CONTRAST).tobytes()
        apart_by, outside = [], []
        for dx, dy in itertools.product((-1, 0, 1), repeat=2):
            second = other.crop((left + dx, top + dy, right + dx, bottom + dy))
            off = largest_channel(ImageChops.difference(soft, second.filter(SOFTENED)))
            apart_by.append(max(value / max(contrast, LEAST_CONTRAST) for value, contrast
                                in zip(self.within(off).tobytes(), contrasts)))
            beyond = ImageChops.lighter(outside_of(area, second), outside_of(second, area))
            outside.append(densest(self.within(beyond.point(strong))))
        return min(apart_by), min(outside)


def centres_of(ink):
    """The middle of the ink by its weight, and the middle of the box around it. A spinner is
    turned further in one of two pictures, which moves the first and not the second."""
    left, top, right, bottom = from_strength(ink, WIDE_INK).getbbox()
    return centre_of(ink), ((left + right - 1) / 2, (top + bottom - 1) / 2)


def compare_shape(one, other):
    """How far the second ink lies from the first, and the shares of each that the other lacks
    when it is laid over it."""
    offsets = [
        [round(b - a, 1) for a, b in zip(*centres)]
        for centres in zip(centres_of(one), centres_of(other))
    ]
    wide = ImageFilter.MaxFilter(3)
    inks, strong, weak = ([from_strength(ink, share) for ink in (one, other)]
                          for share in (WIDE_INK, STRONG_INK, WEAK_INK))
    spread = [ink.filter(wide) for ink in inks]
    best = None
    for offset in offsets:
        for dx, dy in ((dx, dy) for dx in (-1, 0, 1) for dy in (-1, 0, 1)):
            by = (dx - round(offset[0]), dy - round(offset[1]))
            back = (-by[0], -by[1])
            shares = [
                max(share_outside(ink[0], moved(under[1], *by)),
                    share_outside(ink[1], moved(under[0], *back)))
                for ink, under in ((inks, spread), (strong, weak))
            ]
            excess = max(shares[0] / WIDE_LIMIT, shares[1] / STRONG_LIMIT)
            if best is None or excess < best[0]:
                best = (excess, offset, shares)
    return best


def line_parts(area, reaches, contrast):
    """White where an area has a thin line across it: a channel that is lower, or higher, than
    what lies on both sides."""
    found = Image.new("L", area.size, 0)
    high = [255 if value > contrast else 0 for value in range(256)]
    for reach in reaches:
        above, below = moved(area, 0, reach), moved(area, 0, -reach)
        darker = ImageChops.subtract(ImageChops.darker(above, below), area)
        lighter = ImageChops.subtract(area, ImageChops.lighter(above, below))
        for channel in (*darker.split(), *lighter.split()):
            part = channel.point(high)
            # What lies outside of the area is not known, and is no side of a line.
            part.paste(0, (0, 0, area.width, min(reach, area.height)))
            part.paste(0, (0, max(area.height - reach, 0), area.width, area.height))
            found = ImageChops.lighter(found, part)
    return found


def runs(mask, length):
    """The parts of a mask that are at least so long from left to right."""
    kept, covered = mask, 1
    while covered < length:
        step = min(covered, length - covered)
        kept = ImageChops.darker(kept, moved(kept, -step, 0))
        covered += step
    spread, covered = kept, 1
    while covered < length:
        step = min(covered, length - covered)
        spread = ImageChops.lighter(spread, moved(spread, step, 0))
        covered += step
    return spread


def lines_only_in(area, other, length, known, without):
    """The lines from left to right of an area that the other one lacks and that are not known
    yet, as a mask."""
    missing = Image.new("L", area.size, 0)
    for contrast, other_contrast in LINE_CONTRASTS:
        lines = line_parts(area, LINE_REACHES, contrast)
        if without:
            lines.paste(0, without)
        lines = runs(lines, length)
        if not lines.getbbox():
            continue
        cover = runs(line_parts(other, COVER_REACHES, other_contrast), min(PIECE_LENGTH, length))
        cover = cover.filter(ImageFilter.MaxFilter(2 * LINE_PLAY + 1))
        bare = ImageChops.subtract(ImageChops.subtract(lines, cover), known)
        missing = ImageChops.lighter(missing, runs(bare, math.ceil(GAP_SHARE * length)))
    return missing


def missing_lines(area, other, lengths, known, without=None):
    """The lines of an area that the other one lacks, from left to right and from top to bottom.
    Without those of the mask `known`, and without the box `without`."""
    turn = Image.Transpose.TRANSPOSE
    turned = without and (without[1], without[0], without[3], without[2])
    across = lines_only_in(area, other, lengths[0], known, without)
    down = lines_only_in(
        area.transpose(turn), other.transpose(turn), lengths[1], known.transpose(turn), turned
    )
    return across, down.transpose(turn)


def is_between(colour, one, other):
    return all(min(a, b) <= channel <= max(a, b) for channel, a, b in zip(colour, one, other))


def cores_of(pixels, x, top, bottom, height):
    """The lines that lie on each other from the row `top` up to `bottom` in one column, as pairs
    of a row and a colour. A pixel between its neighbours in colour is the soft edge of a line."""
    rows = range(max(top - 1, 0), min(bottom + 1, height))
    steps = [next(same) for _colour, same in itertools.groupby(rows, lambda y: pixels[x, y])]
    cores = [
        (y, pixels[x, y]) for above, y, below in zip(steps, steps[1:], steps[2:])
        if not is_between(pixels[x, y], pixels[x, above], pixels[x, below])
    ]
    if cores:
        return cores
    above, below = pixels[x, rows[0]], pixels[x, rows[-1]]
    return [max(
        ((y, pixels[x, y]) for y in range(top, bottom)),
        key=lambda core: min(apart(core[1], above), apart(core[1], below)),
    )]


def rows_of(marks, x, first, last):
    """The marked rows of one column, as pairs of the first and the one behind the last."""
    start = None
    for y in range(first, last + 1):
        is_marked = y < last and marks[x, y]
        if is_marked and start is None:
            start = y
        elif not is_marked and start is not None:
            yield start, y
            start = None


def ground_beside(pixels, x, row, step, height):
    """The rows from a line on one side of it up to its ground, and the colour of that ground.
    None when there is no even ground."""
    core, y, rows = pixels[x, row], row, []
    for _ in range(EDGE_REACH):
        y += step
        if not 0 <= y + step < height:
            return None
        rows.append(y)
        colour, beyond = pixels[x, y], pixels[x, y + step]
        if apart(colour, core) <= FLAT:
            continue
        if apart(colour, beyond) <= FLAT or not is_between(colour, core, beyond):
            return rows, colour
    return None


def thickness_of(sections):
    """How thick the same line is in each picture, in pixels, and the grounds beside it. A section
    is the pixels of a column, a row of the line in it and the height. The soft edges count with
    their share of the colour, so a line that lies between two pixels is as thick as one that does
    not."""
    sides, strongest, amounts = [], [0, 0], []
    for pixels, x, row, height in sections:
        beside = [ground_beside(pixels, x, row, step, height) for step in (-1, 1)]
        if None in beside:
            return None
        sides.append((pixels, x, row, beside))
        for at, (_rows, ground) in enumerate(beside):
            strongest[at] = max(strongest[at], apart(pixels[x, row], ground))
    for pixels, x, row, beside in sides:
        shares = [apart(pixels[x, row], ground) / most
                  for (_rows, ground), most in zip(beside, strongest)]
        amounts.append(sum(shares) / 2 + sum(
            apart(pixels[x, y], ground) / most
            for (rows, ground), most in zip(beside, strongest) for y in rows
        ))
    return tuple(amounts), [ground for *_section, beside in sides for _rows, ground in beside]


def even_stretch(found, length):
    """The longest stretch of a line along which the ground beside it stays the same. None when that
    is neither most of the line nor long, as on a photo, whose own lines and edges would count as a
    part of the line."""
    best, stretch = [], []
    for section in found:
        if stretch and not (section[2] and all(
            apart(ground, its) <= FLAT for ground, its in zip(section[2][1], stretch[0][2][1])
        )):
            stretch = []
        if section[2]:
            stretch.append(section)
        if len(stretch) > len(best):
            best = list(stretch)
    is_enough = len(best) >= min(EVEN_SHARE * len(found), EVEN_LENGTH)
    return best if is_enough and len(best) >= GAP_SHARE * length else None


def thicker_by(pixels, others, columns, colour, height):
    """How much thicker a line is in the first picture than in the other, in pixels, where both have
    the same photo under it. The photo is no part of the difference of the pictures, so the ground
    needs not be even. A column is its place, the first row of the line and the one behind the last.
    None when the pictures are not the same beside most of the line, or have its colour there."""
    amounts = []
    for x, top, bottom in columns:
        first, last = top - LINE_BESIDE, bottom + LINE_BESIDE - 1
        if first < 0 or last >= height or any(
                apart(pixels[x, y], others[x, y]) > FLAT for y in (first, last)):
            continue
        beside = [picture[x, y] for picture in (pixels, others) for y in (first, last)]
        ink = [its - sum(channel) / 4 for its, channel in zip(colour, zip(*beside))]
        if max(map(abs, ink)) < LEAST_CONTRAST:
            continue
        amounts.append(sum(
            (one - other) * its for y in range(first, last + 1)
            for one, other, its in zip(pixels[x, y], others[x, y], ink)
        ) / sum(its * its for its in ink))
    return statistics.median(amounts) if len(amounts) >= GAP_SHARE * len(columns) else None


def colours_across(area, other, length, without):
    """The lines from left to right that both areas have, each as (box, colour, other colour,
    thicknesses, how much thicker the first is). The thicknesses are None for a line on uneven
    ground, and only there the last is looked for."""
    contrast, other_contrast = LINE_CONTRASTS[0]
    lines = line_parts(area, LINE_REACHES, contrast)
    if without:
        lines.paste(0, without)
    lines = runs(lines, length)
    bounds = lines.getbbox()
    if not bounds:
        return []
    cover = runs(line_parts(other, COVER_REACHES, other_contrast), min(PIECE_LENGTH, length))
    marks, covered, pixels, others = (it.load() for it in (lines, cover, area, other))
    height = area.height
    pieces, open_pieces = [], []
    for x in range(bounds[0], bounds[2]):
        going = []
        for top, bottom in rows_of(marks, x, bounds[1], bounds[3]):
            near = [
                core for rows in rows_of(covered, x, max(top - LINE_PLAY, 0),
                                         min(bottom + LINE_PLAY, height))
                for core in cores_of(others, x, *rows, height)
            ]
            # The rows covered there may reach further, and the line that stands out the most from
            # their ends may be another one than in these rows.
            if near:
                near += cores_of(others, x, top, bottom, height)
            for row, colour in cores_of(pixels, x, top, bottom, height):
                piece = min((it for it in open_pieces if abs(it["row"] - row) <= 1),
                            key=lambda it: abs(it["row"] - row), default=None)
                if piece is None:
                    piece = {"left": x, "high": top, "low": bottom, "found": [],
                             "columns": []}
                    pieces.append(piece)
                else:
                    open_pieces.remove(piece)
                piece.update(row=row, right=x + 1,
                             high=min(piece["high"], top), low=max(piece["low"], bottom))
                going.append(piece)
                if near:
                    beside, its_colour = min(
                        near, key=lambda core: (apart(core[1], colour), abs(core[0] - row)),
                    )
                    piece["found"].append((colour, its_colour, thickness_of(
                        [(pixels, x, row, height), (others, x, beside, height)]
                    )))
                    piece["columns"].append((x, min(top, beside), max(bottom, beside + 1)))
        open_pieces = going
    told = []
    for piece in pieces:
        if len(piece["found"]) < GAP_SHARE * length:
            continue
        even = even_stretch(piece["found"], length)
        *colours, thick = zip(*(even or piece["found"]))
        colours = [tuple(round(statistics.median(channel)) for channel in zip(*side))
                   for side in colours]
        told.append((
            (piece["left"], piece["high"], piece["right"], piece["low"]), *colours,
            even and tuple(statistics.median(side) for side in zip(*(it[0] for it in thick))),
            None if even else thicker_by(pixels, others, piece["columns"], colours[0], height),
        ))
    return told


def line_colours(area, other, lengths, without=None):
    """The lines that both areas have, those from left to right and those from top to bottom, each
    as (box, colour, other colour, thicknesses, how much thicker the first is)."""
    turn = Image.Transpose.TRANSPOSE
    turned = without and (without[1], without[0], without[3], without[2])
    down = colours_across(area.transpose(turn), other.transpose(turn), lengths[1], turned)
    return colours_across(area, other, lengths[0], without), [
        ((box[1], box[0], box[3], box[2]), *rest) for box, *rest in down
    ]


def coverage(area, ground, holes):
    """How far each pixel is from the ground, as a grey picture that is black in the holes. The
    mean of the three channels is the same for coloured and for grey edges of a letter."""
    off = ImageChops.difference(area, Image.new("RGB", area.size, ground))
    grey = off.convert("L", (1 / 3, 1 / 3, 1 / 3, 0))
    for hole in holes:
        grey.paste(0, hole)
    return grey


def amount(grey):
    return sum(value * count for value, count in enumerate(grey.histogram()))


def letters_of(grey):
    """White where a grey picture of a text has its letters, without their softest edges."""
    strongest = grey.getextrema()[1]
    return grey.point([255 if value > LETTER_EDGE * strongest else 0 for value in range(256)])


def ink_elsewhere(pictures):
    """The share of the ink of two grey pictures that lies elsewhere. It allows for a pixel of
    play, and for letters that are lighter as a whole."""
    amounts = [amount(grey) for grey in pictures]
    if not min(amounts):
        return 1.0 if max(amounts) else 0.0
    evened = []
    for grey, own in zip(pictures, amounts):
        room = Image.new("L", (grey.width + 2 * LETTER_PLAY, grey.height + 2 * LETTER_PLAY))
        scale = min(amounts) / own
        room.paste(grey.point([round(value * scale) for value in range(256)]),
                   (LETTER_PLAY, LETTER_PLAY))
        evened.append(room)
    play = range(-LETTER_PLAY, LETTER_PLAY + 1)
    elsewhere = min(
        amount(ImageChops.difference(evened[0], ImageChops.offset(evened[1], right, down)))
        for right in play for down in play
    )
    return round(elsewhere / sum(map(amount, evened)), 4)


def ink_width(grey):
    """How wide a grey picture of letters is, by the strongest pixel of each column. A column that
    is inked in part counts as that part, so that it is measured in fractions of a pixel."""
    strongest = grey.getextrema()[1]
    columns = (grey.crop((x, 0, x + 1, grey.height)) for x in range(grey.width))
    return sum(column.getextrema()[1] for column in columns) / strongest


def letters_apart(pictures, tolerance):
    """How many pixels the edges of the letters in two grey pictures lie apart, and the share of
    their ink that lies elsewhere. None when one of them has no letters."""
    if min(grey.getextrema()[1] for grey in pictures) <= tolerance:
        return None
    boxes = [letters_of(grey).getbbox() for grey in pictures]
    return {
        "off": max(abs(one - other) for one, other in zip(*boxes)),
        "elsewhere": ink_elsewhere(pictures),
    }


def stretches(is_inked, gap):
    """The inked stretches of a row of flags, as pairs of the first and the one behind the last.
    Stretches with no more than `gap` between them are one."""
    found = []
    for at, inked in enumerate(is_inked):
        if inked and found and at - found[-1][1] <= gap:
            found[-1][1] = at + 1
        elif inked:
            found.append([at, at + 1])
    return found


def words_of(pictures):
    """The boxes of the words in two grey pictures of a text. A word that only one of them has
    counts too. A word that is too narrow to be judged is taken together with its neighbour, and
    a sliver at the edge of the pictures belongs to a text next to them."""
    letters = ImageChops.lighter(*map(letters_of, pictures))
    width, height = letters.size
    rows = [bool(letters.crop((0, y, width, y + 1)).getbbox()) for y in range(height)]
    for top, bottom in stretches(rows, LINE_GAP):
        if bottom - top <= SLIVER and (top == 0 or bottom == height):
            continue
        columns = [bool(letters.crop((x, top, x + 1, bottom)).getbbox()) for x in range(width)]
        words = []
        for left, right in stretches(columns, max(WORD_GAP, WORD_GAP_SHARE * (bottom - top))):
            if right - left <= SLIVER and (left == 0 or right == width):
                continue
            if words and min(words[-1][1] - words[-1][0], right - left) < WORD_WIDTH:
                words[-1][1] = right
            else:
                words.append([left, right])
        for left, right in words:
            yield (max(left - WORD_MARGIN, 0), max(top - WORD_MARGIN, 0),
                   min(right + WORD_MARGIN, width), min(bottom + WORD_MARGIN, height))
