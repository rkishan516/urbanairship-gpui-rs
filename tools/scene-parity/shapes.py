"""The shape of the icons of two pictures, and the frames and lines around their controls and
texts. compare.py uses it for what a count of differing pixels does not tell."""

import math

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
# The pieces between such gaps. The bars of letters are shorter.
PIECE_LENGTH = 8
GAP_SHARE = 0.6
# A focus ring lies this far around its control.
RING_REACH = 5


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


def distance_from(area, ground):
    red, green, blue = ImageChops.difference(area, Image.new("RGB", area.size, ground)).split()
    return ImageChops.lighter(ImageChops.lighter(red, green), blue)


def from_strength(ink, share):
    return ink.point([255 if value > share * 255 else 0 for value in range(256)])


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
