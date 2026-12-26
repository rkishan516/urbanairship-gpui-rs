//! `tree-<name>.json`: where the parts of the scene are, in pixels of the viewport.
//!
//! Three sources are joined here. The accessibility tree of the window gives the nodes, their
//! text and their rectangles. What the window painted gives backgrounds, corner radii and the
//! colour of the text. The scene file gives the text styles it declares, which are kept apart
//! from what was measured.
//!
//! What counts as a node follows the tree that the web reference tool writes, so that the two
//! can be compared: the label of a button is part of the button, and a node that only holds
//! others is in the tree when it paints something.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::args::Viewport;
use crate::scene_file::ToldButton;

/// The colour of a text of which nothing was painted.
const NOTHING: [u8; 4] = [0, 0, 0, 0];

/// The name of the node that marks the viewport in the accessibility tree.
pub const ANCHOR: &str = "scene_shot viewport";

/// What `tools/scene-parity/uia_tree.ps1` prints.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UiaDump {
    pub ready: bool,
    /// Nodes that left the tree while it was read.
    pub unreadable: u32,
    pub nodes: Vec<UiaNode>,
}

/// One node, with its rectangle in pixels of the screen.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct UiaNode {
    pub depth: usize,
    #[serde(rename = "type")]
    pub control: String,
    pub name: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    #[serde(default)]
    pub enabled: bool,
    pub value: Option<String>,
    /// What an empty field shows.
    #[serde(default)]
    pub placeholder: Option<String>,
    /// Whether it is a button that paints nothing but the shapes of its picture.
    #[serde(skip)]
    pub is_picture_only: bool,
    pub toggle: Option<String>,
    pub selected: Option<bool>,
}

impl UiaDump {
    /// UI Automation tells the placeholder of a text field only. That of a dropdown is one of
    /// these, which the scene file declares: the only one, or the one that is also its name.
    pub fn tell_placeholders(&mut self, declared: &[String]) {
        for node in &mut self.nodes {
            if kind_of(node) == Kind::Dropdown {
                node.placeholder = match declared {
                    [only] => Some(only.clone()),
                    _ => node.name.clone().filter(|name| declared.contains(name)),
                };
            }
        }
    }

    /// Marks the buttons that paint nothing but the shapes of their picture, which the scene file
    /// knows. Buttons of one name follow each other as in the file. If some of them are not here,
    /// only a name that all of them share says enough.
    pub fn tell_buttons(&mut self, declared: &[ToldButton]) {
        let mut found: HashMap<String, Vec<&mut UiaNode>> = HashMap::new();
        for node in &mut self.nodes {
            node.is_picture_only = false;
            if let (Kind::Button, Some(name)) = (kind_of(node), node.name.clone()) {
                found.entry(name).or_default().push(node);
            }
        }
        for (name, nodes) in found {
            let told: Vec<_> = declared.iter().filter(|it| it.name == name).collect();
            let is_each = told.len() == nodes.len();
            let is_all = !told.is_empty() && told.iter().all(|it| it.is_picture_only);
            for (index, node) in nodes.into_iter().enumerate() {
                node.is_picture_only = is_all || is_each && told[index].is_picture_only;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn center(self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn is_about(self, other: Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
        near(self.x, other.x)
            && near(self.y, other.y)
            && near(self.x + self.w, other.x + other.w)
            && near(self.y + self.h, other.y + other.h)
    }

    fn overlaps(self, other: Self) -> bool {
        self.common(other).is_some()
    }

    /// What both cover.
    pub fn common(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        (w > 0.0 && h > 0.0).then_some(Self { x, y, w, h })
    }

    /// Whether both cover some of the same pixels. Parts that only touch may overlap by a
    /// rounding error.
    fn covers_some_of(self, other: Self) -> bool {
        self.common(other)
            .is_some_and(|both| both.w > 0.01 && both.h > 0.01)
    }

    /// Whether the middle of `other` lies in it.
    fn holds(self, other: Self) -> bool {
        let (x, y) = other.center();
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    pub fn area(self) -> f64 {
        self.w * self.h
    }

    /// Whether it lies in `other` with no more than `room` beside it on any side.
    fn is_in(self, other: Self, room: f64) -> bool {
        let is_room = |gap: f64| (0.0..=room).contains(&gap);
        is_room(self.x - other.x)
            && is_room(self.y - other.y)
            && is_room(other.x + other.w - self.x - self.w)
            && is_room(other.y + other.h - self.y - self.h)
    }

    /// Whether it lies around the middle of `other` and is not much larger, as a shape with a scale
    /// is in its control.
    fn is_scaled_from(self, other: Self) -> bool {
        const MOST: f64 = 1.5;
        let ((x, y), (across, down)) = (self.center(), other.center());
        (x - across).abs() <= 1.0
            && (y - down).abs() <= 1.0
            && self.w <= other.w * MOST
            && self.h <= other.h * MOST
    }

    /// Whether it lies around `other`, with something between the two on every side.
    fn is_around(self, other: Self) -> bool {
        [
            other.x - self.x,
            other.y - self.y,
            self.x + self.w - other.x - other.w,
            self.y + self.h - other.y - other.h,
        ]
        .iter()
        .all(|gap| *gap > 0.5)
    }

    pub fn scaled(self, by: f64) -> Self {
        Self {
            x: self.x * by,
            y: self.y * by,
            w: self.w * by,
            h: self.h * by,
        }
    }

    fn turned(self) -> Self {
        Self {
            x: self.y,
            y: self.x,
            w: self.h,
            h: self.w,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Container,
    Label,
    Button,
    Image,
    Input,
    Toggle,
    Checkbox,
    Radio,
    Dropdown,
    Shade,
    Scrollbar,
    Other,
}

impl Kind {
    /// Whether a click on it does something by itself.
    fn is_control(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Input
                | Self::Toggle
                | Self::Checkbox
                | Self::Radio
                | Self::Dropdown
        )
    }
}

/// A node of the accessibility tree, placed in the viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    /// The position among the children of each node above it, from the window down.
    pub path: String,
    pub kind: Kind,
    pub text: String,
    /// Whether the name could be read. An empty one is read too.
    pub is_name_known: bool,
    pub rect: Option<Rect>,
    /// Whether the middle of the rectangle lies in the viewport.
    pub is_inside: bool,
    pub enabled: bool,
    /// What a text input holds, which is its placeholder while it is empty.
    pub value: Option<String>,
    /// Whether it is on, spelled as `aria-checked` is.
    pub checked: Option<&'static str>,
    /// Whether it is a button that paints nothing but the shapes of its picture.
    pub is_picture_only: bool,
}

/// The radius of each corner: top left, top right, bottom right, bottom left.
pub type Corners = [f64; 4];

/// The larger radius of the two at each corner.
fn rounder(one: Corners, other: Corners) -> Corners {
    std::array::from_fn(|at| one[at].max(other[at]))
}

fn is_as_round(one: Corners, other: Corners) -> bool {
    one.iter().zip(other).all(|(a, b)| (a - b).abs() < 0.01)
}

/// A rectangle as the renderer got it, in pixels of the viewport. GPUI hands over a rectangle
/// that has a border or round corners in parts: its middle and four strips around it. Each part
/// has the bounds of the whole and may paint in its own corner of them only. A box that lies
/// between two pixels has one part for its fill and one for its line.
#[derive(Debug, Clone, PartialEq)]
pub struct QuadPart {
    pub rect: Rect,
    /// Red, green, blue, alpha. `None` when it is not one flat colour.
    pub background: Option<[u8; 4]>,
    pub radius: Corners,
    /// How wide the border is where it is widest. 0 when none can be seen.
    pub line: f64,
    /// Whether it lies between two pixels, so that it was painted as a path.
    pub is_path: bool,
    /// Where it may paint.
    pub mask: Rect,
    pub order: u32,
}

/// A rectangle the window painted, in pixels of the viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct PaintedQuad {
    pub rect: Rect,
    /// The flat colour that fills it. `None` when a gradient fills it, and when it is a border
    /// around nothing.
    pub background: Option<[u8; 4]>,
    pub radius: Corners,
    pub bordered: bool,
    /// Whether some of it was painted as a path.
    pub is_path: bool,
    /// Of two things that overlap, the one with the larger order was painted later. Of the same
    /// order, GPUI paints the rectangles before the letters and pictures.
    pub order: u32,
}

impl PaintedQuad {
    /// Puts the parts of each rectangle together again, and a border onto the rectangle it
    /// runs around.
    pub fn from_parts(parts: &[QuadPart]) -> Vec<Self> {
        let mut gathered: Vec<Gathered> = Vec::new();
        for part in parts {
            let Some(shown) = part.rect.common(part.mask) else {
                continue;
            };
            // The parts of one rectangle lie side by side. What lies on top of a part is
            // another rectangle of the same place and colour.
            let same = gathered.iter_mut().find(|it| {
                it.rect == part.rect
                    && it.background == part.background
                    && !it.shown.iter().any(|other| other.covers_some_of(shown))
            });
            match same {
                Some(it) => {
                    it.radius = rounder(it.radius, part.radius);
                    it.line = it.line.max(part.line);
                    it.shown.push(shown);
                }
                None => gathered.push(Gathered {
                    rect: part.rect,
                    background: part.background,
                    radius: part.radius,
                    line: part.line,
                    is_path: part.is_path,
                    order: part.order,
                    shown: vec![shown],
                }),
            }
        }

        let is_box = |it: &Gathered| it.is_filled() && !it.is_ring();
        let rings: Vec<(Rect, Corners)> = gathered
            .iter()
            .filter(|it| !is_box(it))
            .map(|it| (it.rect, it.radius))
            .collect();
        // A line of a focus ring can lie at the same place, but it is rounder than the border.
        let has_own_border = |quad: &Self| {
            rings
                .iter()
                .any(|(rect, radius)| *rect == quad.rect && is_as_round(*radius, quad.radius))
        };
        let mut painted: Vec<Self> = Vec::new();
        for (index, it) in gathered.iter().enumerate() {
            if is_box(it) {
                painted.push(Self {
                    rect: it.rect,
                    background: it.background,
                    radius: it.radius,
                    bordered: it.line > 0.0,
                    is_path: it.is_path,
                    order: it.order,
                });
                continue;
            }
            let is_of_a_ring = index > 0 && gathered[index - 1].is_outer_line_of(it);
            let around = painted.iter_mut().rev().find(|quad| {
                let is_at_border = quad.rect == it.rect
                    && (is_as_round(it.radius, quad.radius) || !has_own_border(quad));
                !quad.bordered && (is_at_border || !is_of_a_ring && it.runs_along_edge_of(quad))
            });
            match around {
                Some(quad) => {
                    quad.rect = it.rect;
                    quad.radius = rounder(quad.radius, it.radius);
                    quad.bordered = true;
                    quad.is_path |= it.is_path;
                }
                None => painted.push(Self {
                    rect: it.rect,
                    background: None,
                    radius: it.radius,
                    bordered: true,
                    is_path: it.is_path,
                    order: it.order,
                }),
            }
        }
        painted
    }
}

/// The parts of one rectangle, as far as they have come.
struct Gathered {
    rect: Rect,
    background: Option<[u8; 4]>,
    radius: Corners,
    line: f64,
    is_path: bool,
    order: u32,
    /// Where each part painted.
    shown: Vec<Rect>,
}

impl Gathered {
    fn is_filled(&self) -> bool {
        self.background.is_none_or(|[.., alpha]| alpha > 0)
    }

    /// Whether these are the two lines of a focus ring: the same line twice, the outer one first
    /// and one pixel larger.
    fn is_outer_line_of(&self, inner: &Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 0.1;
        !self.is_filled()
            && self.line > 0.0
            && near(self.line, inner.line)
            && is_as_round(self.radius, inner.radius)
            && near(inner.rect.x - self.rect.x, 1.0)
            && near(inner.rect.y - self.rect.y, 1.0)
            && near(self.rect.w - inner.rect.w, 2.0)
            && near(self.rect.h - inner.rect.h, 2.0)
    }

    /// Whether the edge of a box is the middle of this line, as in an SVG.
    fn runs_along_edge_of(&self, PaintedQuad { rect, radius, .. }: &PaintedQuad) -> bool {
        let half = self.width_of_line() / 2.0;
        let near = |a: f64, b: f64| (a - b).abs() < 0.1;
        let corners = radius.map(|it| if it > 0.0 { it + half } else { 0.0 });
        near(rect.x - self.rect.x, half)
            && near(rect.y - self.rect.y, half)
            && near(self.rect.w - rect.w, 2.0 * half)
            && near(self.rect.h - rect.h, 2.0 * half)
            && self.radius.iter().zip(corners).all(|(&a, b)| near(a, b))
    }

    fn width_of_line(&self) -> f64 {
        if self.is_ring() {
            let thin = self.shown.iter().map(|strip| strip.w.min(strip.h));
            thin.fold(f64::INFINITY, f64::min)
        } else {
            self.line
        }
    }

    /// Whether these are the four strips of a border without round corners. GPUI paints them
    /// as rectangles of the colour of the border, so only the hole in their middle tells them
    /// from a filled rectangle.
    fn is_ring(&self) -> bool {
        let [first, rest @ ..] = self.shown.as_slice() else {
            return false;
        };
        let around = rest.iter().fold(*first, |around, part| {
            let x = around.x.min(part.x);
            let y = around.y.min(part.y);
            Rect {
                x,
                y,
                w: (around.x + around.w).max(part.x + part.w) - x,
                h: (around.y + around.h).max(part.y + part.h) - y,
            }
        });
        let covered: f64 = self.shown.iter().map(|part| part.area()).sum();
        self.line == 0.0 && !rest.is_empty() && covered < around.area() - 0.5
    }
}

/// A letter the window painted, in pixels of the viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub rect: Rect,
    /// Red, green, blue, alpha. `None` for a picture letter, which brings its own colours.
    pub color: Option<[u8; 4]>,
    /// Where it may paint.
    pub mask: Rect,
    /// The corners of a picture. A letter has none.
    pub radius: Corners,
    /// As in `PaintedQuad`.
    pub order: u32,
}

/// The radius that `picture` was painted with at each corner of its image, which lies at `rect`.
/// `None` for a corner that the picture does not reach, and for one that is no rounder than what
/// the round corner of a box around the image leaves of it.
fn corners_of_image(rect: Rect, picture: &Glyph, boxes: &[PaintedQuad]) -> [Option<f64>; 4] {
    let corner = |rect: Rect, at: usize| {
        let is_right = matches!(at, 1 | 2);
        let is_low = at >= 2;
        (
            rect.x + if is_right { rect.w } else { 0.0 },
            rect.y + if is_low { rect.h } else { 0.0 },
        )
    };
    let away = |one: Rect, other: Rect, at| {
        let (one, other) = (corner(one, at), corner(other, at));
        ((one.0 - other.0).abs(), (one.1 - other.1).abs())
    };
    std::array::from_fn(|at| {
        let (across, down) = away(rect, picture.rect, at);
        if across > 1.0 || down > 1.0 {
            return None;
        }
        let radius = picture.radius[at];
        let cut = boxes
            .iter()
            .filter(|it| {
                it.rect
                    .common(picture.rect)
                    .is_some_and(|both| both.is_about(picture.rect))
            })
            .map(|it| {
                let (across, down) = away(it.rect, picture.rect, at);
                it.radius[at] - across.max(down)
            })
            .fold(0.0, f64::max);
        (radius == 0.0 || radius > cut + 0.5).then(|| round(radius))
    })
}

/// The colour that most of `glyphs` have, the first of equally many.
fn main_color<'a>(glyphs: impl Iterator<Item = &'a Glyph>) -> Option<[u8; 4]> {
    let mut counted: Vec<([u8; 4], usize)> = Vec::new();
    for color in glyphs.filter_map(|glyph| glyph.color) {
        match counted.iter_mut().find(|(known, _)| *known == color) {
            Some((_, count)) => *count += 1,
            None => counted.push((color, 1)),
        }
    }
    let most = counted.iter().map(|(_, count)| *count).max()?;
    counted
        .into_iter()
        .find_map(|(color, count)| (count == most).then_some(color))
}

/// `glyphs` line by line. A comma and an apostrophe of one line share no height with each other,
/// but both do with the letters around them.
fn lines_of(mut glyphs: Vec<&Glyph>) -> Vec<Vec<&Glyph>> {
    glyphs.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
    let mut lines: Vec<(f64, Vec<&Glyph>)> = Vec::new();
    for glyph in glyphs {
        let end = glyph.rect.y + glyph.rect.h;
        match lines.last_mut() {
            Some((bottom, line)) if glyph.rect.y < *bottom => {
                *bottom = bottom.max(end);
                line.push(glyph);
            }
            _ => lines.push((end, vec![glyph])),
        }
    }
    lines
        .into_iter()
        .map(|(_, mut line)| {
            line.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
            line
        })
        .collect()
}

fn is_written(letter: &char) -> bool {
    !letter.is_whitespace()
}

/// Whether each letter of `line` is to the right of the one before it. Two lines taken for one
/// have letters above each other.
fn is_row(line: &[&Glyph]) -> bool {
    line.windows(2)
        .all(|pair| pair[0].rect.center().0 + 0.5 < pair[1].rect.center().0)
}

/// The baseline that more than half of the letters of a line stand on.
fn baseline_of<'a>(line: impl Iterator<Item = (&'a Glyph, char)>, rows: &Rows) -> Option<f64> {
    let mut counted: BTreeMap<i64, usize> = BTreeMap::new();
    let mut all = 0;
    for (glyph, letter) in line {
        all += 1;
        if let Some(below) = rows.below.get(&letter) {
            let baseline = (glyph.rect.y + glyph.rect.h - below).round() as i64;
            *counted.entry(baseline).or_default() += 1;
        }
    }
    let (baseline, count) = counted.into_iter().max_by_key(|(_, count)| *count)?;
    (count * 2 > all).then_some(baseline as f64)
}

/// The part of `rect` that the lines of a label take, measured from its painted letters. `rect`
/// is the box the label fills, which may be higher. `None` when the lines cannot be told, and
/// when the box is no higher than they are.
fn place_of_lines(rect: Rect, text: &str, lines: &[Vec<&Glyph>], rows: &Rows) -> Option<Rect> {
    let mut letters = text.chars().filter(is_written);
    let written = letters.clone().count();
    if written != lines.iter().flatten().count() || !lines.iter().all(|it| is_row(it)) {
        return None;
    }
    let baselines: Vec<f64> = lines
        .iter()
        .map(|line| baseline_of(line.iter().copied().zip(letters.by_ref()), rows))
        .collect::<Option<_>>()?;
    let is_a_row_apart = |pair: &[f64]| (pair[1] - pair[0] - rows.height).abs() <= 1.0;
    let (first, last) = (*baselines.first()?, *baselines.last()?);
    let place = Rect {
        y: round(first - rows.baseline),
        h: round(last - first + rows.height),
        ..rect
    };
    let is_higher = rect.h > place.h + 1.0;
    let is_inside = place.y >= rect.y - 1.0 && place.y + place.h <= rect.y + rect.h + 1.0;
    (is_higher && is_inside && baselines.windows(2).all(is_a_row_apart)).then_some(place)
}

/// The letters of `link`, a part of the label that `lines` hold. The rectangle of a link over
/// several lines holds other words too, so its letters are found by their place in the text.
/// `None` when the letters on show are not one for each of the text, as with a ligature.
fn letters_of_link<'a>(
    text: &str,
    lines: &[Vec<&'a Glyph>],
    link: &str,
    rect: Rect,
) -> Option<Vec<&'a Glyph>> {
    let inside = |glyph: &&&Glyph| rect.holds(glyph.rect);
    let mut touched = lines
        .iter()
        .filter(|line| line.iter().any(|it| inside(&it)));
    if let (Some(line), None) = (touched.next(), touched.next()) {
        return Some(line.iter().filter(inside).copied().collect());
    }
    let text: Vec<char> = text.chars().filter(is_written).collect();
    let link: Vec<char> = link.chars().filter(is_written).collect();
    let read: Vec<&Glyph> = lines.iter().flatten().copied().collect();
    if link.is_empty() || read.len() != text.len() || !lines.iter().all(|it| is_row(it)) {
        return None;
    }
    let mut places = (0..=text.len().checked_sub(link.len())?)
        .filter(|&start| text[start..].starts_with(&link))
        .map(|start| &read[start..start + link.len()])
        .filter(|letters| letters.iter().all(|it| inside(&it)));
    match (places.next(), places.next()) {
        (Some(letters), None) => Some(letters.to_vec()),
        _ => None,
    }
}

/// What the scene file says about one piece of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextStyle {
    pub text: String,
    pub color: Option<[u8; 4]>,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub font_weight: Option<u32>,
    pub is_italic: bool,
    /// How high the file asks a row to be. `None` when a row is as high as the font wants it.
    pub line_height: Option<f64>,
    /// `None` when it is not known which font the text is written in.
    pub rows: Option<Rows>,
}

/// What a text without a line height of its own is written with.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rows {
    pub height: f64,
    /// How far below the top of a row the baseline is.
    pub baseline: f64,
    /// How far each letter reaches below the baseline.
    pub below: BTreeMap<char, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tree {
    pub viewport: Viewport,
    /// Where each member comes from, for the reader of a difference.
    pub sources: Sources,
    /// Kinds that the accessibility tree does not tell from another one, each with the kind that
    /// stands here instead. `treediff.py` reads this and `left_out` to pair the nodes.
    pub written_as: BTreeMap<&'static str, Kind>,
    /// Kinds that the window can show without a node here.
    pub left_out: [&'static str; 3],
    /// Whether the window looked the same before and after the nodes were read. If not, they may
    /// be of a later moment than the picture.
    pub same_moment: bool,
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sources {
    pub nodes: &'static str,
    pub background_and_radius: &'static str,
    pub color: &'static str,
    pub font: &'static str,
    pub declared: &'static str,
    pub opacity: &'static str,
    pub visible: &'static str,
    pub checked_and_loaded: &'static str,
    pub order: &'static str,
    /// Nodes that left the accessibility tree while it was read.
    pub unreadable_nodes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    pub path: String,
    pub kind: Kind,
    pub text: Option<String>,
    /// What a text input or a dropdown is called. `Some(None)` when that could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Option<String>>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub color: Option<String>,
    pub background: Option<String>,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub font_weight: Option<u32>,
    pub radius: Option<[Option<f64>; 4]>,
    pub opacity: Option<f64>,
    pub visible: bool,
    /// The part of a text that shows, when a parent cuts it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<Rect>,
    /// Whether a checkbox, a radio button or a toggle is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<&'static str>,
    /// Whether the picture of an image was painted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loaded: Option<bool>,
    /// What the scene file asks for, whatever was painted.
    pub declared: Option<Declared>,
}

impl Node {
    /// A shade is no scene yet, and neither is a box without a fill, which may be a focus ring.
    pub fn shows_the_scene(&self) -> bool {
        self.visible
            && match self.kind {
                Kind::Shade => false,
                Kind::Container => self
                    .background
                    .as_deref()
                    .is_some_and(|fill| !fill.ends_with("00")),
                _ => true,
            }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Declared {
    pub color: Option<String>,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub font_weight: Option<u32>,
}

impl From<&TextStyle> for Declared {
    fn from(style: &TextStyle) -> Self {
        Self {
            color: style.color.map(hex),
            font_family: style.font_family.clone(),
            font_size: style.font_size,
            font_weight: style.font_weight,
        }
    }
}

/// Places the nodes of `dump` in the viewport. The window itself and the anchor are left out.
pub fn locate(dump: &UiaDump, viewport: Viewport) -> Result<Vec<Located>, String> {
    if !dump.ready {
        return Err(format!(
            "the accessibility tree was not ready: no node named \"{ANCHOR}\" appeared in time"
        ));
    }
    let is_anchor = |node: &UiaNode| node.name.as_deref() == Some(ANCHOR);
    let anchor = dump
        .nodes
        .iter()
        .find(|node| is_anchor(node))
        .and_then(screen_rect)
        .filter(|rect| rect.w > 0.0 && rect.h > 0.0)
        .ok_or_else(|| {
            format!("the accessibility tree has no node named \"{ANCHOR}\" with a rectangle")
        })?;
    let scale = f64::from(viewport.w) / anchor.w;
    let inside = |rect: Rect| {
        let (x, y) = rect.center();
        (0.0..f64::from(viewport.w)).contains(&x) && (0.0..f64::from(viewport.h)).contains(&y)
    };

    let mut located = Vec::new();
    let mut path: Vec<usize> = Vec::new();
    // For each depth above the current node, how many children were seen there.
    let mut seen = vec![0];
    for node in &dump.nodes {
        if node.depth == 0 {
            path.clear();
            seen = vec![0];
            continue;
        }
        seen.resize(node.depth, 0);
        path.resize(node.depth - 1, 0);
        path.push(seen[node.depth - 1]);
        seen[node.depth - 1] += 1;
        seen.push(0);
        if is_anchor(node) {
            continue;
        }
        let rect = screen_rect(node).map(|rect| Rect {
            x: round((rect.x - anchor.x) * scale),
            y: round((rect.y - anchor.y) * scale),
            w: round(rect.w * scale),
            h: round(rect.h * scale),
        });
        located.push(Located {
            path: path
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join("/"),
            kind: kind_of(node),
            text: node.name.clone().unwrap_or_default(),
            is_name_known: node.name.is_some(),
            rect,
            is_inside: rect.is_some_and(inside),
            enabled: node.enabled,
            value: held(node),
            checked: checked(node),
            is_picture_only: node.is_picture_only,
        });
    }
    Ok(located)
}

fn held(node: &UiaNode) -> Option<String> {
    let is_empty = |text: &String| text.trim().is_empty();
    let value = node.value.as_ref().filter(|value| !is_empty(value));
    value.or(node.placeholder.as_ref()).cloned()
}

fn screen_rect(node: &UiaNode) -> Option<Rect> {
    Some(Rect {
        x: node.x?,
        y: node.y?,
        w: node.w?,
        h: node.h?,
    })
}

fn round(pixels: f64) -> f64 {
    (pixels * 100.0).round() / 100.0
}

fn kind_of(node: &UiaNode) -> Kind {
    match node.control.as_str() {
        "Text" => Kind::Label,
        "Button" | "SplitButton" if node.toggle.is_some() => Kind::Toggle,
        "Button" | "SplitButton" | "Hyperlink" => Kind::Button,
        "Edit" => Kind::Input,
        "CheckBox" => Kind::Checkbox,
        "RadioButton" => Kind::Radio,
        "ComboBox" => Kind::Dropdown,
        "Image" => Kind::Image,
        "Window" | "Group" | "Pane" | "List" | "ListItem" | "Document" | "Tab" | "TabItem" => {
            Kind::Container
        }
        _ => Kind::Other,
    }
}

fn checked(node: &UiaNode) -> Option<&'static str> {
    match (node.toggle.as_deref(), node.selected) {
        (Some("On"), _) | (None, Some(true)) => Some("true"),
        (Some("Off"), _) | (None, Some(false)) => Some("false"),
        (Some(_), _) => Some("mixed"),
        (None, None) => None,
    }
}

/// The node a `click` with this text goes to. Controls come before plain text, and plain text
/// before the containers that are only named after it. `index` counts within the first of
/// these groups that has the text, and only what lies inside the window.
pub fn click_target<'a>(
    nodes: &'a [Located],
    text: &str,
    index: usize,
) -> Result<&'a Located, String> {
    let wanted = text.trim();
    let lower = wanted.to_lowercase();
    let whole: Vec<&Located> = nodes
        .iter()
        .filter(|node| node.text.trim() == wanted)
        .collect();
    let matching = if whole.is_empty() {
        nodes
            .iter()
            .filter(|node| !lower.is_empty() && node.text.to_lowercase().contains(&lower))
            .collect()
    } else {
        whole
    };
    if matching.is_empty() {
        return Err(format!(
            "nothing has the text \"{wanted}\"; there is: {}",
            texts(nodes.iter().filter(|node| node.kind != Kind::Container))
        ));
    }
    let groups: [&dyn Fn(&Located) -> bool; 3] = [
        &|node| node.kind.is_control(),
        &|node| node.kind != Kind::Container,
        &|_| true,
    ];
    let group: Vec<&Located> = groups
        .iter()
        .map(|belongs| {
            matching
                .iter()
                .copied()
                .filter(|node| belongs(node))
                .collect::<Vec<_>>()
        })
        .find(|group| !group.is_empty())
        .unwrap_or_default();
    let inside: Vec<&Located> = group
        .iter()
        .copied()
        .filter(|node| node.is_inside)
        .collect();
    if inside.is_empty() {
        return Err(format!(
            "\"{wanted}\" is in the tree, but has no rectangle inside the window"
        ));
    }
    inside.get(index).copied().ok_or_else(|| {
        format!(
            "\"{wanted}\" is there {} time(s), so there is no index {index}",
            inside.len()
        )
    })
}

/// The text input a `type` with this label goes to: the one with that name or placeholder, or
/// the only one there is.
pub fn input_target<'a>(nodes: &'a [Located], label: &str) -> Result<&'a Located, String> {
    let wanted = label.trim();
    let inputs: Vec<&Located> = nodes
        .iter()
        .filter(|node| node.kind == Kind::Input && node.is_inside)
        .collect();
    let named = inputs.iter().copied().find(|node| {
        node.text.trim() == wanted || node.value.as_deref().map(str::trim) == Some(wanted)
    });
    match (named, inputs.as_slice()) {
        (Some(input), _) => Ok(input),
        (None, [only]) => Ok(only),
        (None, []) => Err(format!(
            "there is no text input inside the window to type \"{wanted}\" into"
        )),
        (None, _) => Err(format!(
            "no text input is named \"{wanted}\"; there is: {}",
            texts(inputs.iter().copied())
        )),
    }
}

fn texts<'a>(nodes: impl Iterator<Item = &'a Located>) -> String {
    let mut texts: Vec<String> = Vec::new();
    for node in nodes {
        let text = match (node.text.trim(), node.value.as_deref()) {
            ("", Some(value)) => value.trim(),
            (text, _) => text,
        };
        let short: String = text.chars().take(40).collect();
        if !short.is_empty() && !texts.contains(&short) {
            texts.push(short);
        }
    }
    if texts.is_empty() {
        "nothing with a text".into()
    } else {
        format!("\"{}\"", texts.join("\", \""))
    }
}

/// The width of a scroll bar and of its thumb. `scene_shot` leaves the width at its default.
const SCROLLBAR: [f64; 2] = [15.0, 9.0];

/// Whether the two rectangles are the track and the thumb of one scroll bar.
fn are_scrollbar(track: Rect, thumb: Rect) -> bool {
    let [bar, inner] = SCROLLBAR;
    let is_upright = |track: Rect, thumb: Rect| {
        track.w == bar
            && thumb.w == inner
            && thumb.x - track.x == (bar - inner) / 2.0
            && thumb.y >= track.y
            && thumb.y + thumb.h <= track.y + track.h
    };
    is_upright(track, thumb) || is_upright(track.turned(), thumb.turned())
}

/// How far the box of a dropdown reaches beyond what UI Automation calls the dropdown.
const DROPDOWN_ROOM: f64 = 24.0;

fn hex(color: [u8; 4]) -> String {
    let [red, green, blue, alpha] = color;
    format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
}

impl Tree {
    /// `stage` is the colour behind the scene. The rectangle that paints it is not a node.
    pub fn build(
        viewport: Viewport,
        dump: &UiaDump,
        quads: &[PaintedQuad],
        glyphs: &[Glyph],
        styles: &[TextStyle],
        stage: [u8; 3],
        same_moment: bool,
    ) -> Result<Self, String> {
        let located = locate(dump, viewport)?;
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: f64::from(viewport.w),
            h: f64::from(viewport.h),
        };
        let [red, green, blue] = stage;
        let mut taken = vec![false; quads.len()];
        if let Some(stage) = quads.iter().position(|quad| {
            quad.rect.is_about(whole) && quad.background == Some([red, green, blue, 255])
        }) {
            taken[stage] = true;
        }
        let mut style_taken = vec![false; styles.len()];
        let kind_when_painted = |quad: &PaintedQuad| {
            let is_translucent = quad.background.is_some_and(|[.., alpha]| alpha < 255);
            if quad.rect.is_about(whole) && is_translucent {
                Kind::Shade
            } else {
                Kind::Container
            }
        };
        let buttons: Vec<&str> = located
            .iter()
            .filter(|node| node.kind == Kind::Button)
            .map(|node| node.path.as_str())
            .collect();
        let is_in_button = |path: &str| {
            path.match_indices('/')
                .any(|(end, _)| buttons.contains(&&path[..end]))
        };

        let labelled: Vec<&str> = located
            .iter()
            .filter(|node| node.kind == Kind::Label && !node.text.trim().is_empty())
            .map(|node| node.path.as_str())
            .collect();
        let holds_label = |path: &str| {
            labelled.iter().any(|label| {
                label
                    .strip_prefix(path)
                    .is_some_and(|it| it.starts_with('/'))
            })
        };

        let is_part_of = |path: &str, label: &str| {
            path.strip_prefix(label)
                .is_some_and(|it| it.starts_with('/'))
        };
        let is_around_its_text = |node: &Located| {
            node.kind == Kind::Label
                && (node.text.trim().is_empty()
                    || located.iter().any(|it| {
                        it.kind == Kind::Label
                            && it.text == node.text
                            && is_part_of(&it.path, &node.path)
                    }))
        };
        // The letters of each link in a label, by the path of the link, and those of each label
        // without its links.
        let mut own_letters: BTreeMap<&str, Option<Vec<&Glyph>>> = BTreeMap::new();
        for label in located.iter().filter(|node| node.kind == Kind::Label) {
            let Some(rect) = label.rect else { continue };
            let lines = lines_of(glyphs.iter().filter(|it| rect.holds(it.rect)).collect());
            let mut rest: Option<Vec<&Glyph>> = Some(lines.iter().flatten().copied().collect());
            for link in located
                .iter()
                .filter(|node| node.kind == Kind::Button && is_part_of(&node.path, &label.path))
            {
                let letters = link
                    .rect
                    .and_then(|rect| letters_of_link(&label.text, &lines, &link.text, rect));
                rest = rest.zip(letters.as_ref()).map(|(mut rest, letters)| {
                    rest.retain(|it| !letters.iter().any(|other| std::ptr::eq(*it, *other)));
                    rest
                });
                own_letters.insert(&link.path, letters);
            }
            own_letters.insert(&label.path, rest);
        }

        let box_around = |node: &Located, taken: &[bool]| {
            let rect = node.rect.filter(|_| node.kind == Kind::Dropdown)?;
            (0..quads.len())
                .filter(|&index| !taken[index] && rect.is_in(quads[index].rect, DROPDOWN_ROOM))
                .min_by(|&a, &b| quads[a].rect.area().total_cmp(&quads[b].rect.area()))
        };

        // How many rectangles are painted under a picture.
        let below = |rect: Rect| {
            let picture = glyphs
                .iter()
                .filter(|it| it.color.is_none() && rect.holds(it.rect))
                .map(|it| it.order)
                .min();
            quads.iter().rposition(|quad| match picture {
                Some(order) => quad.order <= order && quad.rect.overlaps(rect),
                None => quad.rect.is_about(rect),
            })
        };

        let mut is_thumb = vec![false; quads.len()];
        for index in 1..quads.len() {
            is_thumb[index] = are_scrollbar(quads[index - 1].rect, quads[index].rect);
        }

        // The line of a focus ring may lie one pixel around its button. The border of a field does
        // too, because the node of a field is what the border holds.
        let is_box_of = |quad: &PaintedQuad, kind: Kind, rect: Rect| {
            let is_line = quad.background.is_none() && quad.bordered;
            let is_ring = kind == Kind::Button && is_line && quad.rect.is_around(rect);
            quad.rect.is_about(rect) && !is_ring
        };

        // A control without other nodes in it is a drawing. One that holds some is made of a layout,
        // and its shapes are nodes as in any layout.
        let is_drawing = |node: &Located| {
            let is_drawn = matches!(node.kind, Kind::Checkbox | Kind::Radio | Kind::Toggle);
            (is_drawn || node.is_picture_only)
                && !located.iter().any(|it| is_part_of(&it.path, &node.path))
        };

        // The place in the order of painting, then the node.
        let mut placed: Vec<(usize, Node)> = Vec::new();
        let mut place = 0;
        for node in &located {
            if node.kind == Kind::Label && is_in_button(&node.path) {
                continue;
            }
            // GPUI paints no rectangle for a picture, so one at its place is another box.
            let is_picture = node.kind == Kind::Image;
            if let Some(quad) = node.rect.filter(|_| is_picture).and_then(below) {
                // A rectangle comes after the nodes of the same place.
                place = place.max(quad + 2);
            }
            let quad = node
                .rect
                .filter(|_| !is_picture && !node.is_picture_only)
                .and_then(|rect| {
                    let is_free =
                        |&index: &usize| !taken[index] && is_box_of(&quads[index], node.kind, rect);
                    // The box around a drawing can be as large as the drawing.
                    let is_shape = |index: &usize| {
                        let quad = &quads[*index];
                        is_drawing(node) && quad.is_path && quad.background.is_some()
                    };
                    let mut free = (0..quads.len()).filter(is_free);
                    let first = free.clone().find(is_shape);
                    first.or_else(|| free.next())
                })
                .or_else(|| box_around(node, &taken));
            if let Some(quad) = quad {
                taken[quad] = true;
                place = quad + 1;
            }
            // The line of a field with the focus is painted by itself, around the filled part.
            let is_field = matches!(node.kind, Kind::Dropdown | Kind::Input);
            let line = quad.filter(|_| is_field).and_then(|fill| {
                let fill = &quads[fill];
                (0..quads.len()).find(|&index| {
                    let line = &quads[index];
                    let is_line = line.background.is_none() && line.bordered;
                    let is_around = line.rect.is_about(fill.rect) && line.rect.is_around(fill.rect);
                    !taken[index] && is_line && is_around
                })
            });
            if let Some(line) = line {
                taken[line] = true;
                place = place.max(line + 1);
            }
            let quad = quad.map(|index| PaintedQuad {
                background: quads[index].background,
                ..quads[line.unwrap_or(index)].clone()
            });
            let quad = quad.as_ref();
            let own_kind = if is_around_its_text(node) {
                Kind::Container
            } else {
                node.kind
            };
            let kind = match (own_kind, quad) {
                (Kind::Container, None) => continue,
                (Kind::Container, Some(quad)) => kind_when_painted(quad),
                (kind, _) => kind,
            };
            let style = (0..styles.len())
                .filter(|_| matches!(kind, Kind::Label | Kind::Button))
                .find(|&index| {
                    !style_taken[index] && styles[index].text.trim() == node.text.trim()
                });
            if let Some(style) = style {
                style_taken[style] = true;
            }
            let style = style.map(|index| &styles[index]);
            let lines_in = |rect: Rect| {
                let rows = style?.rows.as_ref()?;
                let lines = lines_of(glyphs.iter().filter(|it| rect.holds(it.rect)).collect());
                place_of_lines(rect, &node.text, &lines, rows)
            };
            let rect = match quad {
                Some(quad) if kind == Kind::Dropdown => Some(quad.rect),
                None if kind == Kind::Label => node.rect.map(|rect| lines_in(rect).unwrap_or(rect)),
                _ => node.rect,
            };
            let name = node.is_name_known.then_some(&node.text);
            let is_in_viewport = node.rect.is_some_and(|rect| rect.overlaps(whole));
            let letters = || {
                glyphs
                    .iter()
                    .filter(|glyph| node.rect.is_some_and(|rect| rect.holds(glyph.rect)))
            };
            let is_field = matches!(kind, Kind::Dropdown | Kind::Input);
            let text = match kind {
                Kind::Container | Kind::Shade => None,
                _ if is_field && is_in_viewport && letters().next().is_none() => {
                    Some(String::new())
                }
                _ if is_field => node.value.clone(),
                _ => name.cloned(),
            };
            let must_have_letters = match kind {
                Kind::Label => !node.text.is_empty(),
                Kind::Button => holds_label(&node.path),
                _ => false,
            };
            let is_unwritten = must_have_letters && letters().next().is_none();
            let color = if !matches!(kind, Kind::Label | Kind::Button) {
                None
            } else if is_unwritten && quad.is_some() && is_in_viewport {
                Some(NOTHING)
            } else {
                match own_letters.get(node.path.as_str()) {
                    Some(own) => main_color(own.iter().flatten().copied()),
                    None => main_color(letters()),
                }
            };
            // Letters of what lies behind the cut part may be in the rectangle too. Theirs is the
            // wider mask, because a parent that cuts lies in what holds both.
            let shown = rect
                .filter(|_| matches!(kind, Kind::Label | Kind::Button))
                .zip(
                    letters()
                        .map(|glyph| glyph.mask)
                        .min_by(|a, b| a.area().total_cmp(&b.area())),
                )
                .and_then(|(rect, mask)| rect.common(mask).filter(|shown| *shown != rect));
            placed.push((
                place,
                Node {
                    path: node.path.clone(),
                    kind,
                    text,
                    name: is_field.then(|| name.cloned()),
                    x: rect.map(|rect| rect.x),
                    y: rect.map(|rect| rect.y),
                    w: rect.map(|rect| rect.w),
                    h: rect.map(|rect| rect.h),
                    color: color.map(hex),
                    background: quad.and_then(|quad| quad.background).map(hex),
                    font_family: None,
                    font_size: None,
                    font_weight: None,
                    radius: match quad {
                        Some(quad) => Some(quad.radius.map(|it| Some(round(it)))),
                        None => node.rect.filter(|_| is_picture).and_then(|rect| {
                            letters()
                                .filter(|glyph| glyph.color.is_none())
                                .max_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
                                .map(|picture| corners_of_image(rect, picture, quads))
                        }),
                    },
                    opacity: None,
                    visible: is_in_viewport && (!is_unwritten || quad.is_some()),
                    checked: node
                        .checked
                        .filter(|_| matches!(kind, Kind::Checkbox | Kind::Radio | Kind::Toggle)),
                    loaded: (kind == Kind::Image && is_in_viewport)
                        .then(|| letters().any(|glyph| glyph.color.is_none())),
                    declared: style.map(Declared::from),
                    shown,
                },
            ));
        }
        // The shapes of a drawing are no more nodes than the mark on it. They are inside of it or lie
        // around its middle.
        let mut is_of_drawing = vec![false; quads.len()];
        for node in located.iter().filter(|node| is_drawing(node)) {
            let Some(rect) = node.rect else { continue };
            let mut is_found = false;
            for (index, quad) in quads.iter().enumerate() {
                let is_inside = !quad.rect.is_about(rect)
                    && quad
                        .rect
                        .common(rect)
                        .is_some_and(|it| it.is_about(quad.rect));
                // What is painted over the shape fades a control that is off.
                let is_veil = is_found && !quad.bordered && quad.rect.is_about(rect);
                if is_inside || is_veil || quad.is_path && quad.rect.is_scaled_from(rect) {
                    is_of_drawing[index] = true;
                    is_found = true;
                }
            }
            // A shape on whole pixels is as large as the button, and lies on the boxes that are.
            if node.is_picture_only && !is_found {
                let shape = quads.iter().rposition(|quad| quad.rect.is_about(rect));
                shape.into_iter().for_each(|it| is_of_drawing[it] = true);
            }
        }
        for (index, quad) in quads.iter().enumerate() {
            let is_seen = quad.bordered || quad.background.is_none_or(|[.., alpha]| alpha > 0);
            if taken[index] || is_thumb[index] || !is_seen || is_of_drawing[index] {
                continue;
            }
            let is_track = is_thumb.get(index + 1) == Some(&true);
            placed.push((
                index + 1,
                Node {
                    path: format!("q{index}"),
                    kind: if is_track {
                        Kind::Scrollbar
                    } else {
                        kind_when_painted(quad)
                    },
                    text: None,
                    name: None,
                    x: Some(round(quad.rect.x)),
                    y: Some(round(quad.rect.y)),
                    w: Some(round(quad.rect.w)),
                    h: Some(round(quad.rect.h)),
                    color: None,
                    background: quad.background.filter(|_| !is_track).map(hex),
                    font_family: None,
                    font_size: None,
                    font_weight: None,
                    radius: (!is_track).then(|| quad.radius.map(|it| Some(round(it)))),
                    opacity: None,
                    visible: quad.rect.overlaps(whole),
                    checked: None,
                    loaded: None,
                    declared: None,
                    shown: None,
                },
            ));
        }
        placed.sort_by_key(|(place, _)| *place);

        Ok(Self {
            viewport,
            sources: Sources {
                nodes: "the accessibility tree of the window, read through UI Automation: kind, \
                        text and rectangle as measured. The label of a button is left out, and so \
                        is a node that only holds others and paints nothing. A dropdown is as \
                        large as the box painted around it. A label that fills a higher box is \
                        where its painted lines are, when the font of the scene file tells that. \
                        The text of a dropdown or a text input is what is in it, \
                        empty when no letter was painted there and null when letters were painted \
                        that nothing names. Its name stands apart. A scroll bar is one node, \
                        without its colours. What is painted inside a checkbox, a radio button \
                        or a toggle is part of it and no node, unless the control holds a text or \
                        another node of that tree. Path q<n> is the n-th painted rectangle, which has no node in that tree",
                background_and_radius: "the rectangle the window painted at the place of the \
                                        node, as measured; null when it painted none there. \
                                        A rectangle at the place of an image is a node of \
                                        its own, and its radii are those its picture was \
                                        painted with. One is null where the picture does not \
                                        reach the corner or a box around it cuts the corner. \
                                        The four radii are those of the top left, top right, \
                                        bottom right and bottom left corner",
                color: "the colour that most letters inside the rectangle were painted in, as \
                        measured, with the opacity of the parents in its alpha; #00000000 for a \
                        painted rectangle whose text has no letter. A label counts without the \
                        letters of its links. Null when the letters of a link over several \
                        lines cannot be told from the words around it",
                font: "font_family, font_size and font_weight cannot be read, always null. The \
                       rectangle of a label changes with all three",
                declared: "what the scene file asks for in the label with this text, not what \
                           was painted. Where the file says nothing it is what the scene view \
                           draws then: black, 16 pixels, weight 400, and no font_family. Null \
                           when the file has no label of this text",
                opacity: "cannot be read, always null",
                visible: "whether the rectangle reaches into the viewport and, for a text, \
                          whether a letter of it was painted. What a parent cuts off, as a \
                          scrolling one does, still counts as visible when it is no text. \
                          shown is the part of a text that its parents leave, when they cut it",
                checked_and_loaded: "checked is what a checkbox, a radio button or a toggle \
                                     tells UI Automation. loaded says whether a picture was \
                                     painted in the rectangle of an image",
                order: "painted rectangles in the order of painting; a node without one comes \
                        after the last node before it that has one",
                unreadable_nodes: dump.unreadable,
            },
            written_as: BTreeMap::from([("icon", Kind::Image)]),
            left_out: ["pager", "icon", "indicator"],
            same_moment,
            nodes: placed.into_iter().map(|(_, node)| node).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const VIEWPORT: Viewport = Viewport { w: 480, h: 640 };
    const STAGE: [u8; 3] = [0x1f, 0x23, 0x29];

    fn node(depth: usize, control: &str, name: &str, rect: [f64; 4]) -> UiaNode {
        UiaNode {
            depth,
            control: control.into(),
            name: Some(name.into()),
            x: Some(rect[0]),
            y: Some(rect[1]),
            w: Some(rect[2]),
            h: Some(rect[3]),
            enabled: true,
            ..UiaNode::default()
        }
    }

    /// The modal of the layout tests as the helper reports it on a display of scale 2, with
    /// the window at the bottom right of the screen.
    fn modal() -> UiaDump {
        UiaDump {
            ready: true,
            unreadable: 0,
            nodes: vec![
                node(0, "Window", "", [2451., 820., 986., 1293.]),
                node(1, "Group", ANCHOR, [2464., 820., 480., 640.]),
                node(1, "Window", "World Wide Web", [2524., 948., 360., 384.]),
                node(2, "Text", "World Wide Web", [2535., 959., 182., 30.]),
                node(
                    2,
                    "Text",
                    "The World Wide Web (WWW)",
                    [2535., 997., 338., 300.],
                ),
                node(2, "Button", "Dial Modem", [2527., 1287., 354., 42.]),
                node(3, "Text", "Dial Modem", [2527., 1299., 76., 18.]),
            ],
        }
    }

    fn quad(rect: [f64; 4], background: [u8; 4], radius: f64) -> PaintedQuad {
        PaintedQuad {
            rect: Rect {
                x: rect[0],
                y: rect[1],
                w: rect[2],
                h: rect[3],
            },
            background: Some(background),
            radius: [radius; 4],
            bordered: false,
            is_path: false,
            order: 0,
        }
    }

    const WHOLE: [f64; 4] = [0., 0., 480., 640.];

    fn part(rect: [f64; 4], background: [u8; 4], radius: f64, mask: [f64; 4]) -> QuadPart {
        let rect_of = |[x, y, w, h]: [f64; 4]| Rect { x, y, w, h };
        QuadPart {
            rect: rect_of(rect),
            background: Some(background),
            radius: [radius; 4],
            line: 0.,
            is_path: false,
            mask: rect_of(mask),
            order: 0,
        }
    }

    /// The four strips GPUI cuts a border of this width into.
    fn strips(rect: [f64; 4], width: f64) -> [[f64; 4]; 4] {
        let [x, y, w, h] = rect;
        [
            [x, y, w, width],
            [x, y + h - width, w, width],
            [x, y + width, width, h - 2. * width],
            [x + w - width, y + width, width, h - 2. * width],
        ]
    }

    fn glyph([x, y]: [f64; 2], color: [u8; 4]) -> Glyph {
        Glyph {
            rect: Rect {
                x,
                y,
                w: 8.,
                h: 10.,
            },
            color: Some(color),
            mask: quad([0., 0., 480., 640.], [0; 4], 0.).rect,
            radius: [0.; 4],
            order: 0,
        }
    }

    fn build(dump: &UiaDump, quads: &[PaintedQuad], styles: &[TextStyle]) -> Value {
        build_with(dump, quads, &[], styles)
    }

    fn build_with(
        dump: &UiaDump,
        quads: &[PaintedQuad],
        glyphs: &[Glyph],
        styles: &[TextStyle],
    ) -> Value {
        let tree = Tree::build(VIEWPORT, dump, quads, glyphs, styles, STAGE, true).unwrap();
        serde_json::to_value(tree).unwrap()
    }

    fn by_path<'a>(tree: &'a Value, path: &str) -> &'a Value {
        tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["path"] == path)
            .unwrap_or_else(|| panic!("no node {path} in {tree}"))
    }

    #[test]
    fn an_empty_name_is_a_text_and_an_unread_one_is_null() {
        let mut dump = modal();
        dump.nodes[5].name = Some(String::new());
        assert_eq!(by_path(&build(&dump, &[], &[]), "1/2")["text"], "");

        dump.nodes[5].name = None;
        assert_eq!(by_path(&build(&dump, &[], &[]), "1/2")["text"], Value::Null);
    }

    #[test]
    fn rectangles_are_measured_from_the_top_left_of_the_viewport() {
        let tree = build(&modal(), &[], &[]);

        assert_eq!(tree["viewport"], json!({"w": 480, "h": 640}));
        assert_eq!(
            *by_path(&tree, "1/0"),
            json!({
                "path": "1/0", "kind": "label", "text": "World Wide Web",
                "x": 71.0, "y": 139.0, "w": 182.0, "h": 30.0,
                "color": null, "background": null, "font_family": null, "font_size": null,
                "font_weight": null, "radius": null, "opacity": null, "visible": false,
                "declared": null
            })
        );
        let paths: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["1/0", "1/1", "1/2"], "no window, no anchor");
    }

    #[test]
    fn a_window_drawn_larger_than_the_viewport_is_scaled_back() {
        let dump = UiaDump {
            ready: true,
            unreadable: 0,
            nodes: vec![
                node(0, "Window", "", [90., 100., 980., 1290.]),
                node(1, "Group", ANCHOR, [100., 100., 960., 1280.]),
                node(1, "Text", "Hello", [300., 500., 200., 101.]),
            ],
        };
        let tree = build(&dump, &[], &[]);

        let label = by_path(&tree, "1");
        assert_eq!(
            [&label["x"], &label["y"], &label["w"], &label["h"]],
            [&json!(100.0), &json!(200.0), &json!(100.0), &json!(50.5)]
        );
    }

    #[test]
    fn the_kind_follows_the_control() {
        let mut dump = modal();
        dump.nodes.truncate(2);
        for control in [
            "Text",
            "Button",
            "Edit",
            "CheckBox",
            "RadioButton",
            "ComboBox",
            "Image",
            "Group",
            "Slider",
        ] {
            dump.nodes
                .push(node(1, control, control, [2464., 820., 10., 10.]));
        }
        let mut switch = node(1, "Button", "Switch", [2464., 820., 10., 10.]);
        switch.toggle = Some("On".into());
        dump.nodes.push(switch);
        let tree = build(&dump, &[], &[]);

        let kinds: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["kind"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            [
                "label", "button", "input", "checkbox", "radio", "dropdown", "image", "other",
                "toggle"
            ],
            "the group painted nothing, so it is no node"
        );
    }

    #[test]
    fn a_painted_rectangle_gives_its_node_background_and_radius() {
        let quads = [
            quad([0., 0., 480., 640.], [0x1f, 0x23, 0x29, 255], 0.),
            quad([60.4, 128., 359.6, 384.], [255, 255, 255, 255], 12.),
            quad([63., 467., 354., 42.], [0, 128, 0, 255], 0.),
        ];
        let tree = build(&modal(), &quads, &[]);

        let dialog = by_path(&tree, "1");
        assert_eq!(dialog["kind"], "container");
        assert_eq!(
            dialog["text"],
            Value::Null,
            "what only holds others has no text"
        );
        assert_eq!(dialog["background"], "#ffffffff");
        assert_eq!(dialog["radius"], json!([12.0, 12.0, 12.0, 12.0]));
        let button = by_path(&tree, "1/2");
        assert_eq!(button["background"], "#008000ff");
        assert_eq!(button["radius"], json!([0.0, 0.0, 0.0, 0.0]));
        assert_eq!(by_path(&tree, "1/0")["background"], Value::Null);
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 4, "{tree}");
    }

    #[test]
    fn painted_rectangles_without_a_node_are_the_shade_and_containers() {
        let quads = [
            quad([0., 0., 480., 640.], [0x1f, 0x23, 0x29, 255], 0.),
            quad([0., 0., 480., 640.], [0, 0, 0, 153], 0.),
            quad([60., 128., 360., 384.], [255, 255, 255, 255], 12.),
            quad([70., 300., 100., 2.], [200, 200, 200, 255], 1.),
            quad([70., 310., 100., 2.], [0, 0, 0, 0], 0.),
        ];
        let tree = build(&modal(), &quads, &[]);

        let shade = by_path(&tree, "q1");
        assert_eq!(shade["kind"], "shade");
        assert_eq!(shade["background"], "#00000099");
        assert_eq!(
            [&shade["x"], &shade["y"], &shade["w"], &shade["h"]],
            [&json!(0.0), &json!(0.0), &json!(480.0), &json!(640.0)]
        );
        let line = by_path(&tree, "q3");
        assert_eq!(line["kind"], "container");
        assert_eq!(line["text"], Value::Null);
        assert_eq!(line["radius"], json!([1.0, 1.0, 1.0, 1.0]));

        let paths: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            paths,
            ["q1", "1", "1/0", "1/1", "1/2", "q3"],
            "painted rectangles in their order, each node after the last rectangle of a node above it; \
             the colour behind the scene and what cannot be seen are left out"
        );
    }

    #[test]
    fn the_styles_of_the_scene_file_are_kept_apart_from_what_was_painted() {
        let mut dump = modal();
        dump.nodes
            .push(node(2, "Text", "World Wide Web", [2535., 1340., 100., 20.]));
        let styles = [
            TextStyle {
                text: "World Wide Web".into(),
                color: Some([0, 0, 0, 255]),
                font_family: Some("Arial".into()),
                font_size: Some(24.),
                font_weight: Some(700),
                ..TextStyle::default()
            },
            TextStyle {
                text: "Dial Modem".into(),
                color: Some([255, 255, 255, 128]),
                font_size: Some(14.),
                font_weight: Some(400),
                ..TextStyle::default()
            },
            TextStyle {
                text: "World Wide Web".into(),
                font_size: Some(10.),
                ..TextStyle::default()
            },
        ];
        let tree = build(&dump, &[], &styles);

        let title = by_path(&tree, "1/0");
        assert_eq!(title["declared"]["color"], "#000000ff");
        assert_eq!(title["declared"]["font_family"], "Arial");
        assert_eq!(title["declared"]["font_size"], 24.0);
        assert_eq!(title["declared"]["font_weight"], 700);
        let again = by_path(&tree, "1/3");
        assert_eq!(
            again["declared"]["font_size"], 10.0,
            "the second of two equal texts takes the second style"
        );
        assert_eq!(again["declared"]["color"], Value::Null);
        let button = by_path(&tree, "1/2");
        assert_eq!(
            button["declared"]["color"], "#ffffff80",
            "a button has the style of its label"
        );
        assert_eq!(button["declared"]["font_size"], 14.0);
        assert_eq!(button["declared"]["font_weight"], 400);
        assert_eq!(button["declared"]["font_family"], Value::Null);
        assert_eq!(
            by_path(&tree, "1/1")["declared"],
            Value::Null,
            "no style for this text"
        );
        for member in ["font_family", "font_size", "font_weight"] {
            assert_eq!(title[member], Value::Null, "{member} was not measured");
        }
        assert_eq!(title["color"], Value::Null, "nothing was painted");
    }

    #[test]
    fn a_text_has_the_colour_its_letters_were_painted_in() {
        let black = TextStyle {
            text: "World Wide Web".into(),
            color: Some([0, 0, 0, 255]),
            ..TextStyle::default()
        };
        let red = [255, 0, 0, 255];
        let glyphs = [
            glyph([72., 145.], [0, 0, 255, 255]),
            glyph([90., 145.], red),
            glyph([110., 145.], red),
            glyph([80., 480.], [255, 255, 255, 128]),
        ];
        let tree = build_with(&modal(), &[], &glyphs, &[black]);

        assert_eq!(by_path(&tree, "1/0")["color"], "#ff0000ff");
        assert_eq!(by_path(&tree, "1/2")["color"], "#ffffff80", "the button");
    }

    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    /// The letters of `lines`, 10 pixels apart, in the colour that `is_link` gives each word.
    /// They come in no order of reading, as the renderer lists them.
    fn written(lines: &[&str], is_link: impl Fn(&str) -> bool) -> Vec<Glyph> {
        let mut glyphs = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            let mut column = 0;
            for word in line.split(' ') {
                let color = if is_link(word) { BLUE } else { BLACK };
                for letter in word.chars() {
                    let mut glyph =
                        glyph([70. + 10. * column as f64, 180. + 20. * row as f64], color);
                    if letter == ',' {
                        glyph.rect.y += 8.;
                        glyph.rect.h = 4.;
                    }
                    glyphs.push(glyph);
                    column += 1;
                }
                column += 1;
            }
        }
        glyphs.reverse();
        glyphs
    }

    /// A label of two lines, and a link in it that begins on the first and ends on the second.
    fn label_with_link(link: &str, rect: [f64; 4]) -> UiaDump {
        UiaDump {
            ready: true,
            unreadable: 0,
            nodes: vec![
                node(0, "Window", "", [0., 0., 480., 640.]),
                node(1, "Group", ANCHOR, [0., 0., 480., 640.]),
                node(
                    1,
                    "Text",
                    "See, we wrote it all in\nour rules for you",
                    [60., 175., 300., 45.],
                ),
                node(2, "Button", link, rect),
            ],
        }
    }

    #[test]
    fn a_link_over_two_lines_has_the_colour_of_its_own_letters() {
        let dump = label_with_link("in our", [60., 175., 300., 45.]);
        let glyphs = written(&["See, we wrote it all in", "our rules for you"], |word| {
            ["in", "our"].contains(&word)
        });
        let tree = build_with(&dump, &[], &glyphs, &[]);

        assert_eq!(by_path(&tree, "1/0")["color"], "#0000ffff");
        assert_eq!(by_path(&tree, "1")["color"], "#000000ff");
    }

    #[test]
    fn a_label_does_not_take_the_colour_of_a_link_that_is_longer_than_the_rest() {
        let link = "we wrote it all in our rules";
        let dump = label_with_link(link, [60., 175., 300., 45.]);
        let glyphs = written(&["See, we wrote it all in", "our rules for you"], |word| {
            link.contains(word)
        });
        let tree = build_with(&dump, &[], &glyphs, &[]);

        assert_eq!(by_path(&tree, "1/0")["color"], "#0000ffff");
        assert_eq!(by_path(&tree, "1")["color"], "#000000ff");
    }

    #[test]
    fn letters_that_cannot_be_told_apart_give_no_colour() {
        let dump = label_with_link("in our", [60., 175., 300., 45.]);
        let mut glyphs = written(&["See, we wrote it all in", "our rules for you"], |word| {
            ["in", "our"].contains(&word)
        });
        // Two letters of the text drawn as one, as a ligature is.
        glyphs.pop();
        let tree = build_with(&dump, &[], &glyphs, &[]);

        assert_eq!(by_path(&tree, "1/0")["color"], Value::Null);
        assert_eq!(by_path(&tree, "1")["color"], Value::Null);
        assert_eq!(by_path(&tree, "1")["visible"], true);

        let on_one_line = label_with_link("our", [65., 196., 35., 20.]);
        let tree = build_with(&on_one_line, &[], &glyphs, &[]);
        assert_eq!(by_path(&tree, "1/0")["color"], "#0000ffff");
        assert_eq!(by_path(&tree, "1")["color"], "#000000ff");
    }

    /// Letters of 9 pixels on a baseline, of which only the p goes below it.
    fn on_baselines(lines: &[(&str, f64)]) -> Vec<Glyph> {
        let mut glyphs = Vec::new();
        for (line, baseline) in lines {
            for (column, letter) in line.chars().enumerate().filter(|(_, it)| *it != ' ') {
                let mut glyph = glyph([70. + 10. * column as f64, baseline - 9.], BLACK);
                glyph.rect.h = if letter == 'p' { 12. } else { 9. };
                glyphs.push(glyph);
            }
        }
        glyphs
    }

    fn in_rows(text: &str) -> TextStyle {
        TextStyle {
            text: text.into(),
            rows: Some(Rows {
                height: 19.2,
                baseline: 15.,
                below: [('n', 0.), ('o', 0.2), ('p', 3.2)].into(),
            }),
            ..TextStyle::default()
        }
    }

    /// One node in a window whose corner is that of the screen.
    fn alone(control: &str, name: &str, rect: [f64; 4]) -> UiaDump {
        UiaDump {
            ready: true,
            unreadable: 0,
            nodes: vec![
                node(0, "Window", "", WHOLE),
                node(1, "Group", ANCHOR, WHOLE),
                node(1, control, name, rect),
            ],
        }
    }

    fn across_and_down(tree: &Value, path: &str) -> [f64; 4] {
        ["x", "y", "w", "h"].map(|member| by_path(tree, path)[member].as_f64().unwrap())
    }

    #[test]
    fn a_label_in_a_higher_box_is_where_its_lines_are() {
        const BOX: [f64; 4] = [60., 169., 300., 60.];
        for (text, lines, y, h) in [
            ("no pon", vec![("no pon", 205.)], 190., 19.2),
            ("no pon", vec![("no pon", 210.)], 195., 19.2),
            (
                "no pon on",
                vec![("no pon", 195.), ("on", 214.)],
                180.,
                38.2,
            ),
        ] {
            let glyphs = on_baselines(&lines);
            let tree = build_with(&alone("Text", text, BOX), &[], &glyphs, &[in_rows(text)]);

            let found = across_and_down(&tree, "1");
            assert_eq!([found[0], found[2]], [60., 300.]);
            assert!((found[1] - y).abs() < 0.01, "{lines:?}: {found:?}");
            assert!((found[3] - h).abs() < 0.01, "{lines:?}: {found:?}");
        }
    }

    #[test]
    fn a_label_keeps_its_box_when_its_lines_cannot_be_told() {
        const BOX: [f64; 4] = [60., 169., 300., 60.];
        let text = "no pon";
        let one_line = on_baselines(&[(text, 205.)]);
        let unknown_font = TextStyle {
            rows: None,
            ..in_rows(text)
        };
        let mut uneven = one_line.clone();
        for (index, glyph) in uneven.iter_mut().enumerate() {
            glyph.rect.y += index as f64;
        }
        for (what, glyphs, style) in [
            ("the font is not known", &one_line, unknown_font),
            (
                "a letter is missing",
                &one_line[1..].to_vec(),
                in_rows(text),
            ),
            ("no letter is painted", &Vec::new(), in_rows(text)),
            ("the letters stand on no line", &uneven, in_rows(text)),
            (
                "the lines are further apart than the rows of the font",
                &on_baselines(&[("no", 190.), ("pon", 220.)]),
                in_rows(text),
            ),
        ] {
            let tree = build_with(&alone("Text", text, BOX), &[], glyphs, &[style]);
            assert_eq!(across_and_down(&tree, "1"), BOX, "{what}");
        }
    }

    #[test]
    fn a_label_as_high_as_its_lines_or_with_a_box_of_its_own_keeps_its_place() {
        let text = "no pon";
        let glyphs = on_baselines(&[(text, 205.)]);

        // One pixel too high is a difference to tell, not a box around the lines.
        const LOW: [f64; 4] = [60., 189., 300., 19.];
        let tree = build_with(&alone("Text", text, LOW), &[], &glyphs, &[in_rows(text)]);
        assert_eq!(across_and_down(&tree, "1"), LOW);

        const BOX: [f64; 4] = [60., 169., 300., 60.];
        let filled = quad(BOX, BLUE, 0.);
        let dump = alone("Text", text, BOX);
        let tree = build_with(&dump, &[filled], &glyphs, &[in_rows(text)]);
        assert_eq!(across_and_down(&tree, "1"), BOX);
    }

    #[test]
    fn a_ring_around_a_button_is_not_its_box() {
        const BUTTON: [f64; 4] = [100., 200., 48., 48.];
        let ring = |[x, y, w, h]: [f64; 4], beyond: f64| PaintedQuad {
            background: None,
            bordered: true,
            ..quad(
                [x - beyond, y - beyond, w + 2. * beyond, h + 2. * beyond],
                [0; 4],
                4.,
            )
        };
        let dump = alone("Button", "Close", BUTTON);
        let lines = [ring(BUTTON, 2.), ring(BUTTON, 1.)];

        let tree = build(&dump, &lines, &[]);
        assert_eq!(by_path(&tree, "1")["radius"], Value::Null);
        assert_eq!(by_path(&tree, "q0")["kind"], "container");
        assert_eq!(by_path(&tree, "q1")["kind"], "container");

        // A button with a border has it at its edge, and a fill makes a box of any place.
        let own = ring(BUTTON, 0.);
        let filled = PaintedQuad {
            background: Some(BLUE),
            ..ring(BUTTON, 1.)
        };
        for its_box in [own, filled] {
            let quads = [lines.to_vec(), vec![its_box]].concat();
            let tree = build(&dump, &quads, &[]);
            assert_eq!(by_path(&tree, "1")["radius"], json!([4., 4., 4., 4.]));
            assert_eq!(by_path(&tree, "q1")["kind"], "container");
        }
    }

    #[test]
    fn a_border_around_a_field_is_its_box() {
        // The node of a field lies inside of the border.
        const FIELD: [f64; 4] = [45., 196., 390., 138.];
        let border = PaintedQuad {
            background: None,
            bordered: true,
            ..quad([44., 195., 392., 140.], [0; 4], 8.)
        };
        let tree = build(&alone("Edit", "Your words", FIELD), &[border], &[]);
        assert_eq!(by_path(&tree, "1")["radius"], json!([8., 8., 8., 8.]));
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_focused_field_is_as_large_as_its_line() {
        const FIELD: [f64; 4] = [40., 203., 400., 46.];
        let fill = quad(FIELD, [249, 249, 249, 255], 7.);
        let line = PaintedQuad {
            background: None,
            bordered: true,
            ..quad([39., 202., 402., 48.], [0; 4], 8.)
        };
        let tree = build(&alone("ComboBox", "Green", FIELD), &[fill, line], &[]);
        let field = by_path(&tree, "1");
        assert_eq!(field["kind"], "dropdown");
        assert_eq!(field["radius"], json!([8., 8., 8., 8.]));
        assert_eq!(field["background"], "#f9f9f9ff");
        assert_eq!((&field["x"], &field["w"]), (&json!(39.), &json!(402.)));
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_text_without_a_painted_letter_does_not_pass_for_one_on_show() {
        let button = quad([63., 467., 354., 42.], [0, 128, 0, 255], 0.);
        let glyphs = [glyph([72., 145.], [0, 0, 0, 0])];
        let tree = build_with(&modal(), &[button], &glyphs, &[]);

        let clear = by_path(&tree, "1/0");
        assert_eq!(clear["color"], "#00000000", "painted, but transparent");
        let lost = by_path(&tree, "1/1");
        assert_eq!(lost["visible"], false);
        assert_eq!(lost["color"], Value::Null);
        let button = by_path(&tree, "1/2");
        assert_eq!(button["visible"], true, "its rectangle was painted");
        assert_eq!(button["color"], "#00000000", "its label was not");
    }

    #[test]
    fn a_text_that_a_parent_cuts_says_which_part_of_it_shows() {
        let dump = dump_of([
            node(1, "Text", "Whole", [2504., 920., 100., 20.]),
            node(1, "Text", "Cut", [2504., 950., 100., 60.]),
        ]);
        let area = quad([40., 90., 200., 60.], [255; 4], 0.).rect;
        let inside = |at| Glyph {
            mask: area,
            ..glyph(at, BLACK)
        };
        let below = glyph([60., 170.], BLACK);
        let glyphs = [inside([42., 105.]), inside([42., 135.]), below];
        let tree = build_with(&dump, &[], &glyphs, &[]);

        assert_eq!(by_path(&tree, "1").get("shown"), None);
        assert_eq!(
            by_path(&tree, "2")["shown"],
            json!({"x": 40., "y": 130., "w": 100., "h": 20.})
        );
    }

    #[test]
    fn a_text_of_picture_letters_is_on_show_without_a_colour() {
        let picture = Glyph {
            color: None,
            ..glyph([72., 145.], [0; 4])
        };
        let tree = build_with(&modal(), &[], &[picture], &[]);

        let label = by_path(&tree, "1/0");
        assert_eq!(label["visible"], true);
        assert_eq!(label["color"], Value::Null);
    }

    #[test]
    fn a_shape_inside_a_control_is_part_of_the_control() {
        let mut dump = modal();
        dump.nodes.truncate(2);
        let mut switch = node(1, "Button", "Mornings", [2664., 1096., 48., 28.]);
        switch.toggle = Some("On".into());
        dump.nodes
            .push(node(1, "CheckBox", "Evenings", [2512., 1096., 28., 28.]));
        dump.nodes.push(switch);
        let fill = [0xee, 0xf2, 0xf6, 255];
        let quads = [
            quad([40., 268., 300., 44.], [255, 255, 255, 255], 4.),
            quad([51., 279., 22., 22.], fill, 4.),
            quad([70., 279., 22., 22.], fill, 4.),
            quad([200., 276., 48., 28.], [0, 128, 0, 255], 14.),
            quad([222., 278., 24., 24.], [255, 255, 255, 255], 12.),
        ];
        let tree = build(&dump, &quads, &[]);

        assert_eq!(by_path(&tree, "1")["background"], Value::Null);
        assert_eq!(by_path(&tree, "1")["radius"], Value::Null);
        assert_eq!(by_path(&tree, "2")["background"], "#008000ff");
        let mut painted: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|node| node["path"].as_str())
            .filter(|path| path.starts_with('q'))
            .collect();
        painted.sort_unstable();
        assert_eq!(
            painted,
            ["q0", "q2"],
            "the box around the control and the one beside it are nodes"
        );
    }

    /// The paths that are only of what was painted.
    fn loose(tree: &Value) -> Vec<&str> {
        let nodes = tree["nodes"].as_array().unwrap().iter();
        nodes
            .filter_map(|node| node["path"].as_str())
            .filter(|path| path.starts_with('q'))
            .collect()
    }

    /// Lines and scaled shapes are as large as the control or larger.
    #[test]
    fn a_shape_around_the_middle_of_a_control_is_part_of_it() {
        const GREEN: [u8; 4] = [0x22, 0xaa, 0x66, 255];
        let mut dump = modal();
        dump.nodes.truncate(2);
        dump.nodes
            .push(node(1, "CheckBox", "Evenings", [2512., 1096., 28., 28.]));
        let path = |by: f64, color: [u8; 4]| PaintedQuad {
            is_path: true,
            ..quad(
                [48. - by, 276. - by, 28. + 2. * by, 28. + 2. * by],
                color,
                4.,
            )
        };
        let line = PaintedQuad {
            background: None,
            bordered: true,
            ..path(2.8, GREEN)
        };
        let card = quad([48., 276., 28., 28.], [255; 4], 0.);
        let tree = build(&dump, &[card, path(0., GREEN), line], &[]);

        assert_eq!(by_path(&tree, "1")["background"], "#22aa66ff");
        assert_eq!(loose(&tree), ["q0"], "only the card is a node");

        let tree = build(&dump, &[path(10., GREEN)], &[]);
        assert_eq!(loose(&tree), ["q0"], "it is much larger than the control");
    }

    #[test]
    fn a_button_that_is_only_a_picture_has_no_box() {
        const AT: [f64; 4] = [48., 276., 28., 28.];
        const GREEN: [u8; 4] = [0x22, 0xaa, 0x66, 255];
        let mut dump = modal();
        dump.nodes.truncate(2);
        dump.nodes
            .push(node(1, "Button", "Like", [2512., 1096., 28., 28.]));
        let card = quad(AT, [255; 4], 0.);
        let shape = quad(AT, GREEN, 4.);
        let path = PaintedQuad {
            is_path: true,
            ..shape.clone()
        };
        assert_eq!(
            by_path(&build(&dump, std::slice::from_ref(&path), &[]), "1")["background"],
            "#22aa66ff",
            "nothing says that it is a picture"
        );

        dump.tell_buttons(&[told("Like", true)]);
        let veil = quad(AT, [255, 255, 255, 0x9e], 0.);
        let tree = build(&dump, &[card.clone(), path.clone(), veil], &[]);
        assert_eq!(loose(&tree), ["q0"], "the veil of a button that is off");
        for shape in [shape, path] {
            let tree = build(&dump, &[card.clone(), shape], &[]);

            assert_eq!(by_path(&tree, "1")["background"], Value::Null);
            assert_eq!(by_path(&tree, "1")["radius"], Value::Null);
            assert_eq!(loose(&tree), ["q0"], "only the card is a node");
        }
    }

    fn told(name: &str, is_picture_only: bool) -> ToldButton {
        ToldButton {
            name: name.into(),
            is_picture_only,
        }
    }

    #[test]
    fn a_button_with_the_name_of_a_picture_keeps_its_box() {
        let mut dump = modal();
        dump.nodes.truncate(2);
        for x in [2512., 2572.] {
            let like = node(1, "Button", "Like", [x, 1096., 40., 40.]);
            dump.nodes.push(like);
        }
        let mut pictures = |declared: &[ToldButton]| {
            dump.tell_buttons(declared);
            let buttons = &dump.nodes[2..];
            [buttons[0].is_picture_only, buttons[1].is_picture_only]
        };
        let (picture, box_) = (told("Like", true), told("Like", false));

        assert_eq!(pictures(&[picture.clone(), box_.clone()]), [true, false]);
        assert_eq!(pictures(&[box_.clone(), picture.clone()]), [false, true]);
        let one_is_hidden = [picture.clone(), box_, picture.clone()];
        assert_eq!(pictures(&one_is_hidden), [false; 2], "nobody knows which");
        assert_eq!(
            pictures(&[picture.clone(), picture.clone(), picture]),
            [true; 2]
        );
        assert_eq!(pictures(&[told("Share", true)]), [false; 2]);
    }

    #[test]
    fn a_shape_in_a_control_made_of_a_layout_is_a_node() {
        let mut dump = modal();
        dump.nodes.truncate(2);
        dump.nodes.extend([
            node(1, "RadioButton", "Pier 1", [2512., 1096., 200., 60.]),
            node(2, "Text", "Pier 1", [2522., 1106., 50., 20.]),
        ]);
        let quads = [
            quad([48., 276., 200., 60.], [0xee, 0xf2, 0xf6, 255], 8.),
            quad([220., 290., 12., 12.], [0x22, 0xaa, 0x66, 255], 6.),
        ];
        let tree = build(&dump, &quads, &[]);

        assert_eq!(by_path(&tree, "1")["background"], "#eef2f6ff");
        assert_eq!(by_path(&tree, "1/0")["text"], "Pier 1");
        assert_eq!(by_path(&tree, "q1")["background"], "#22aa66ff");
    }

    #[test]
    fn a_control_says_whether_it_is_on() {
        let mut dump = modal();
        dump.nodes.truncate(2);
        let place = [2464., 820., 10., 10.];
        for (control, toggle, selected) in [
            ("CheckBox", Some("On"), None),
            ("CheckBox", Some("Off"), None),
            ("Button", Some("Off"), None),
            ("RadioButton", None, Some(true)),
            ("RadioButton", None, Some(false)),
            ("Text", None, Some(true)),
        ] {
            dump.nodes.push(UiaNode {
                toggle: toggle.map(str::to_owned),
                selected,
                ..node(1, control, "Mornings", place)
            });
        }
        let tree = build(&dump, &[], &[]);

        let checked: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["checked"].as_str())
            .collect();
        assert_eq!(
            checked,
            [
                Some("true"),
                Some("false"),
                Some("false"),
                Some("true"),
                Some("false"),
                None
            ]
        );
    }

    #[test]
    fn a_rectangle_at_the_place_of_a_picture_is_a_box_of_its_own() {
        const AT: [f64; 4] = [40., 100., 400., 300.];
        let dump = dump_of([
            node(1, "Image", "A boat", [2504., 920., 400., 300.]),
            node(1, "Text", "Tide table", [2520., 940., 100., 20.]),
        ]);
        let boxed = |background, order| PaintedQuad {
            order,
            ..quad(AT, background, 0.)
        };
        let picture = Glyph {
            rect: boxed([0; 4], 0).rect,
            color: None,
            mask: boxed([0; 4], 0).rect,
            radius: [0.; 4],
            order: 2,
        };
        let quads = [boxed([255; 4], 2), boxed([0, 0, 0, 0x66], 3)];
        let letter = glyph([60., 125.], BLACK);
        let tree = build_with(&dump, &quads, &[letter, picture], &[]);

        let said: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| json!([node["path"], node["kind"], node["background"]]))
            .collect();
        assert_eq!(
            said,
            [
                json!(["q0", "container", "#ffffffff"]),
                json!(["1", "image", null]),
                json!(["2", "label", null]),
                json!(["q1", "container", "#00000066"]),
            ]
        );
    }

    #[test]
    fn an_image_has_the_corners_its_picture_was_painted_with() {
        let dump = dump_of([node(1, "Image", "A boat", [2504., 920., 400., 300.])]);
        let radius_of = |rect: [f64; 4], radius: Corners, around: &[PaintedQuad]| {
            let picture = Glyph {
                rect: quad(rect, [0; 4], 0.).rect,
                color: None,
                radius,
                ..glyph([0., 0.], [0; 4])
            };
            let small = Glyph {
                color: None,
                ..glyph([60., 125.], [0; 4])
            };
            let tree = build_with(&dump, around, &[small, picture], &[]);
            by_path(&tree, "1")["radius"].clone()
        };
        const AT: [f64; 4] = [40., 100., 400., 300.];
        let one_round = [12., 0., 0., 4.5];

        assert_eq!(radius_of(AT, one_round, &[]), json!(one_round));
        assert_eq!(radius_of(AT, [0.; 4], &[]), json!([0., 0., 0., 0.]));
        assert_eq!(
            radius_of([40., 150., 400., 250.], one_round, &[]),
            json!([null, null, 0., 4.5]),
            "the picture does not reach the upper corners"
        );

        let card = |radius| [quad([40., 100., 400., 500.], [255; 4], radius)];
        assert_eq!(
            radius_of(AT, [12., 12., 0., 0.], &card(12.)),
            json!([null, null, 0., 0.]),
            "the card cuts the picture"
        );
        assert_eq!(
            radius_of(AT, [24., 0., 0., 0.], &card(12.)),
            json!([24., 0., 0., 0.])
        );
        let framed = [quad([39., 99., 402., 302.], [255; 4], 16.)];
        assert_eq!(
            radius_of(AT, [15.; 4], &framed),
            json!([null, null, null, null]),
            "the card cuts the picture inside its line"
        );
    }

    #[test]
    fn an_image_says_whether_its_picture_was_painted() {
        let mut dump = modal();
        dump.nodes.truncate(2);
        for x in [2474., 2574., 3074.] {
            dump.nodes
                .push(node(1, "Image", "A boat", [x, 840., 50., 50.]));
        }
        let picture = |x| Glyph {
            rect: Rect {
                x,
                y: 20.,
                w: 50.,
                h: 50.,
            },
            color: None,
            ..glyph([x, 20.], BLACK)
        };
        let tree = build_with(&dump, &[], &[picture(10.), glyph([130., 40.], BLACK)], &[]);

        let nodes = tree["nodes"].as_array().unwrap();
        assert_eq!(nodes[0]["loaded"], true);
        assert_eq!(nodes[1]["loaded"], false, "a letter is no picture");
        assert_eq!(nodes[2]["loaded"], Value::Null, "outside the window");
    }

    fn nodes(tree: &Value) -> Vec<Value> {
        let nodes = tree["nodes"].as_array().unwrap().iter();
        nodes
            .map(|it| json!([it["kind"], it["text"], it["x"], it["y"], it["w"], it["h"]]))
            .collect()
    }

    fn dump_of(shown: impl IntoIterator<Item = UiaNode>) -> UiaDump {
        let mut dump = modal();
        dump.nodes.truncate(2);
        dump.nodes.extend(shown);
        dump
    }

    #[test]
    fn the_box_around_the_text_of_a_label_is_no_second_label() {
        let heading = dump_of([
            node(1, "Text", "Tide table", [2480., 868., 448., 29.]),
            node(2, "Text", "Tide table", [2480., 868., 113., 29.]),
        ]);
        let label = json!(["label", "Tide table", 16.0, 48.0, 113.0, 29.0]);
        assert_eq!(
            nodes(&build(&heading, &[], &[])),
            std::slice::from_ref(&label)
        );

        let filled = [quad([16., 48., 448., 29.], [9, 9, 9, 255], 0.)];
        assert_eq!(
            nodes(&build(&heading, &filled, &[])),
            [
                json!(["container", null, 16.0, 48.0, 448.0, 29.0]),
                label.clone()
            ],
            "what it paints stays"
        );

        let unnamed = dump_of([
            node(1, "Text", "", [2480., 868., 448., 29.]),
            node(1, "Text", "Tide table", [2480., 868., 113., 29.]),
        ]);
        assert_eq!(nodes(&build(&unnamed, &[], &[])), [label]);
    }

    #[test]
    fn a_dropdown_is_as_large_as_the_box_painted_around_it() {
        let dump = dump_of([
            node(1, "ComboBox", "Harbour", [2504., 1032., 400., 28.]),
            node(1, "ComboBox", "Pier", [2504., 1126., 400., 28.]),
        ]);
        let fill = [0xf9, 0xf9, 0xf9, 255];
        let around_both = quad([30., 190., 420., 200.], [255; 4], 0.);
        let harbour = quad([39., 202., 402., 48.], fill, 8.);
        let tree = build(&dump, &[around_both.clone(), harbour], &[]);

        assert_eq!(
            nodes(&tree),
            [
                json!(["container", null, 30.0, 190.0, 420.0, 200.0]),
                json!(["dropdown", "", 39.0, 202.0, 402.0, 48.0]),
                json!(["dropdown", "", 40.0, 306.0, 400.0, 28.0]),
            ]
        );
        let dropdown = by_path(&tree, "1");
        assert_eq!(dropdown["background"], "#f9f9f9ff");
        assert_eq!(dropdown["radius"], json!([8.0, 8.0, 8.0, 8.0]));
    }

    #[test]
    fn a_dropdown_and_a_field_say_what_is_in_them_and_what_they_are_called() {
        let holding = |control: &str, value: Option<&str>| {
            let mut node = node(1, control, "Harbour", [2504., 1032., 400., 28.]);
            node.value = value.map(Into::into);
            node
        };
        let waiting = |node| UiaNode {
            placeholder: Some("Any pier".into()),
            ..node
        };
        let tree = build_with(
            &dump_of([
                holding("ComboBox", Some("North pier")),
                holding("ComboBox", None),
                holding("Edit", Some("South pier")),
                holding("Edit", Some("")),
                holding("CheckBox", Some("on")),
                UiaNode {
                    name: None,
                    ..holding("Edit", Some("South pier"))
                },
                waiting(holding("ComboBox", None)),
                waiting(holding("Edit", Some(""))),
                waiting(holding("Edit", Some("South pier"))),
            ]),
            &[],
            &[glyph([48., 220.], [0, 0, 0, 255])],
            &[],
        );

        let said: Vec<_> = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| {
                [
                    node["text"].clone(),
                    node.get("name").into_iter().cloned().collect(),
                ]
            })
            .collect();
        assert_eq!(
            said,
            [
                [json!("North pier"), json!(["Harbour"])],
                [json!(null), json!(["Harbour"])],
                [json!("South pier"), json!(["Harbour"])],
                [json!(null), json!(["Harbour"])],
                [json!("Harbour"), json!([])],
                [json!("South pier"), json!([null])],
                [json!("Any pier"), json!(["Harbour"])],
                [json!("Any pier"), json!(["Harbour"])],
                [json!("South pier"), json!(["Harbour"])],
            ]
        );
    }

    #[test]
    fn a_dropdown_and_a_field_without_a_painted_letter_say_that_nothing_is_written() {
        let holding = |control: &str, value: Option<&str>, y: f64| {
            let mut node = node(1, control, "Harbour", [2504., 820. + y, 400., 28.]);
            node.value = value.map(Into::into);
            node
        };
        let texts = |glyphs: &[Glyph]| {
            let tree = build_with(
                &dump_of([
                    holding("ComboBox", Some("North pier"), 212.),
                    holding("ComboBox", None, 212.),
                    holding("Edit", Some("South pier"), 212.),
                    holding("Edit", Some("South pier"), 700.),
                ]),
                &[quad([39., 202., 402., 48.], [255; 4], 0.)],
                glyphs,
                &[],
            );
            nodes(&tree)
                .iter()
                .map(|node| node[1].clone())
                .collect::<Vec<_>>()
        };

        let [north, south] = [json!("North pier"), json!("South pier")];
        let black = [0, 0, 0, 255];
        for elsewhere in [&[][..], &[glyph([48., 260.], black)]] {
            assert_eq!(
                texts(elsewhere),
                [json!(""), json!(""), json!(""), south.clone()],
                "below the viewport nothing is painted"
            );
        }
        assert_eq!(
            texts(&[glyph([48., 220.], black)]),
            [north, json!(null), south.clone(), south]
        );
    }

    #[test]
    fn a_dropdown_in_which_nothing_is_chosen_says_the_placeholder_of_the_scene_file() {
        let texts = |placeholders: &[&str]| {
            let empty = |name| node(1, "ComboBox", name, [2504., 1032., 400., 28.]);
            let mut chosen = empty("Pick a pier");
            chosen.value = Some("North pier".into());
            let mut dump = dump_of([empty("Pick a pier"), empty("Your harbour"), chosen]);
            // Windows reports an empty help text for them.
            for node in &mut dump.nodes {
                node.placeholder = Some(String::new());
            }
            dump.tell_placeholders(
                &placeholders
                    .iter()
                    .map(|it| it.to_string())
                    .collect::<Vec<_>>(),
            );
            let tree = build_with(&dump, &[], &[glyph([48., 220.], [0, 0, 0, 255])], &[]);
            nodes(&tree)
                .iter()
                .map(|node| node[1].clone())
                .collect::<Vec<_>>()
        };

        let known = json!("Pick a pier");
        let chosen = json!("North pier");
        assert_eq!(
            texts(&["Pick a pier"]),
            [known.clone(), known.clone(), chosen.clone()]
        );
        assert_eq!(
            texts(&["Pick a pier", "Any"]),
            [known, json!(null), chosen.clone()]
        );
        assert_eq!(texts(&[]), [json!(null), json!(null), chosen]);
    }

    #[test]
    fn a_scroll_bar_is_one_node_without_its_colours() {
        let [track, thumb] = [[252, 252, 252, 255], [139, 139, 139, 255]];
        let tree = build(
            &dump_of([]),
            &[
                quad([402., 131., 15., 335.], track, 0.),
                quad([405., 149., 9., 173.], thumb, 4.5),
                quad([40., 500., 300., 15.], track, 0.),
                quad([58., 503., 90., 9.], thumb, 4.5),
                quad([20., 20., 15., 100.], track, 0.),
                quad([20., 30., 9., 20.], thumb, 4.5),
            ],
            &[],
        );

        assert_eq!(
            nodes(&tree),
            [
                json!(["scrollbar", null, 402.0, 131.0, 15.0, 335.0]),
                json!(["scrollbar", null, 40.0, 500.0, 300.0, 15.0]),
                json!(["container", null, 20.0, 20.0, 15.0, 100.0]),
                json!(["container", null, 20.0, 30.0, 9.0, 20.0]),
            ],
            "a box beside the middle is no thumb"
        );
        let bar = by_path(&tree, "q0");
        assert_eq!([&bar["background"], &bar["radius"]], [&Value::Null; 2]);
    }

    #[test]
    fn the_label_of_a_button_is_part_of_the_button() {
        let tree = build(&modal(), &[], &[]);

        let nodes = tree["nodes"].as_array().unwrap();
        assert!(nodes.iter().all(|node| node["path"] != "1/2/0"), "{tree}");
        let button = by_path(&tree, "1/2");
        assert_eq!(button["kind"], "button");
        assert_eq!(button["text"], "Dial Modem");
    }

    #[test]
    fn what_lies_outside_the_window_is_not_visible() {
        let mut dump = modal();
        dump.nodes
            .push(node(2, "Text", "Below", [2535., 1500., 100., 20.]));
        dump.nodes
            .push(node(2, "Text", "Half in", [2400., 900., 100., 20.]));
        dump.nodes.push(UiaNode {
            depth: 2,
            control: "Text".into(),
            name: Some("Nowhere".into()),
            ..UiaNode::default()
        });
        let quads = [
            quad([0., 0., 480., 640.], [0x1f, 0x23, 0x29, 255], 0.),
            quad([500., 10., 20., 20.], [9, 9, 9, 255], 0.),
        ];
        let black = [0, 0, 0, 255];
        let glyphs = [[72., 145.], [2., 85.]].map(|at| glyph(at, black));
        let tree = build_with(&dump, &quads, &glyphs, &[]);

        assert_eq!(by_path(&tree, "1/0")["visible"], true);
        assert_eq!(by_path(&tree, "1/3")["visible"], false, "below the window");
        assert_eq!(by_path(&tree, "1/4")["visible"], true, "partly inside");
        assert_eq!(by_path(&tree, "1/5")["visible"], false, "no rectangle");
        assert_eq!(
            by_path(&tree, "q1")["visible"],
            false,
            "painted beside the window"
        );
    }

    #[test]
    fn a_rectangle_with_round_corners_comes_in_parts_and_is_one_rectangle() {
        const CARD: [f64; 4] = [60., 128., 360., 384.];
        const WHITE: [u8; 4] = [255, 255, 255, 255];
        let mut parts = vec![part(CARD, WHITE, 0., [72., 140., 336., 360.])];
        parts.extend(strips(CARD, 12.).map(|strip| part(CARD, WHITE, 12., strip)));

        let painted = PaintedQuad::from_parts(&parts);

        assert_eq!(painted, [quad(CARD, WHITE, 12.)]);
    }

    #[test]
    fn every_corner_of_a_painted_rectangle_is_kept() {
        const CARD: [f64; 4] = [60., 128., 360., 384.];
        const WHITE: [u8; 4] = [255, 255, 255, 255];
        let corners = [12., 8., 0., 4.];
        let mut parts = vec![part(CARD, WHITE, 0., [72., 140., 336., 360.])];
        parts.extend(strips(CARD, 12.).map(|strip| QuadPart {
            radius: corners,
            ..part(CARD, WHITE, 0., strip)
        }));

        let painted = PaintedQuad::from_parts(&parts);

        assert_eq!(painted[0].radius, corners);
        let tree = build(&dump_of([]), &painted, &[]);
        assert_eq!(by_path(&tree, "q0")["radius"], json!(corners));
    }

    #[test]
    fn a_border_belongs_to_the_rectangle_it_runs_around() {
        const CARD: [f64; 4] = [60., 128., 360., 384.];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        let mut parts = vec![
            part(WHOLE, [0x1f, 0x23, 0x29, 255], 0., WHOLE),
            part(CARD, [0, 0, 0, 255], 0., WHOLE),
            part([63., 467., 354., 42.], GREEN, 0., WHOLE),
        ];
        // GPUI paints a border without round corners as four rectangles of its colour.
        parts.extend(strips(CARD, 3.).map(|strip| part(CARD, GREEN, 0., strip)));

        let painted = PaintedQuad::from_parts(&parts);

        let mut card = quad(CARD, [0, 0, 0, 255], 0.);
        card.bordered = true;
        assert_eq!(
            painted,
            [
                quad(WHOLE, [0x1f, 0x23, 0x29, 255], 0.),
                card,
                quad([63., 467., 354., 42.], GREEN, 0.),
            ]
        );
    }

    /// The inner line of the focus ring of an element with a border lies right on the element.
    #[test]
    fn a_focus_ring_at_the_place_of_a_rectangle_is_not_its_border() {
        const CARD: [f64; 4] = [40., 110., 400., 420.];
        const WHITE: [u8; 4] = [255, 255, 255, 255];
        const RED: [u8; 4] = [224, 64, 32, 255];
        let line = |color: [u8; 4], radius: f64| {
            strips(CARD, 14.).map(|strip| QuadPart {
                line: 3.,
                ..part(CARD, [color[0], color[1], color[2], 0], radius, strip)
            })
        };
        let square: Vec<QuadPart> = strips(CARD, 3.)
            .map(|strip| part(CARD, RED, 0., strip))
            .into();
        for (radius, border, ring) in [(40., line(RED, 40.).into(), 41.), (0., square, 4.)] {
            let fill = part(CARD, WHITE, radius, WHOLE);
            for is_ring_first in [true, false] {
                let ring = line([0; 4], ring).to_vec();
                let mut parts = vec![fill.clone()];
                parts.extend(if is_ring_first {
                    [ring, border.clone()].concat()
                } else {
                    [border.clone(), ring].concat()
                });

                let painted = PaintedQuad::from_parts(&parts);

                let found: Vec<_> = painted
                    .iter()
                    .map(|it| (it.radius[0], it.bordered))
                    .collect();
                let expected = [(radius, true), (if radius > 0. { 41. } else { 4. }, true)];
                assert_eq!(found, expected, "ring first: {is_ring_first}");
                assert_eq!(painted[0].background, Some(WHITE));
            }
        }
    }

    /// The fill of a shape ends in the middle of its line.
    #[test]
    fn a_line_along_the_edge_of_a_fill_is_its_border() {
        const FILL: [f64; 4] = [20.25, 30.5, 27.5, 27.5];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        const RED: [u8; 4] = [224, 64, 32, 255];
        let around = |by: f64| {
            let [x, y, w, h] = FILL;
            [x - by, y - by, w + 2. * by, h + 2. * by]
        };
        let fill = part(FILL, GREEN, 4., WHOLE);
        let path = QuadPart {
            line: 1.5,
            ..part(around(0.75), [0; 4], 4.75, WHOLE)
        };
        let square = strips(around(0.75), 1.5);
        let square: Vec<_> = square
            .map(|strip| part(around(0.75), RED, 4.75, strip))
            .into();
        for line in [vec![path.clone()], square] {
            let painted = PaintedQuad::from_parts(&[vec![fill.clone()], line].concat());

            let shape = PaintedQuad {
                bordered: true,
                ..quad(around(0.75), GREEN, 4.75)
            };
            assert_eq!(painted, [shape]);
        }

        let further_out = QuadPart {
            rect: part(around(1.5), GREEN, 0., WHOLE).rect,
            ..path.clone()
        };
        let of_a_focus_ring = QuadPart {
            radius: [4.; 4],
            ..path
        };
        for line in [further_out, of_a_focus_ring] {
            assert_eq!(PaintedQuad::from_parts(&[fill.clone(), line]).len(), 2);
        }
    }

    /// The ring lies 1 px outside of the button, so the middle of its inner line is on the edge.
    #[test]
    fn a_focus_ring_around_a_button_without_a_border_is_not_its_border() {
        const BLUE: [u8; 4] = [24, 80, 192, 255];
        let fill = part([110., 220., 100., 30.], BLUE, 6., WHOLE);
        let line = |by: f64| QuadPart {
            line: 2.,
            ..part(
                [110. - by, 220. - by, 100. + 2. * by, 30. + 2. * by],
                [0; 4],
                7.,
                WHOLE,
            )
        };
        let painted = PaintedQuad::from_parts(&[fill.clone(), line(2.), line(1.)]);
        assert_eq!(painted[0], quad([110., 220., 100., 30.], BLUE, 6.));
        assert_eq!(painted.len(), 3);

        let painted = PaintedQuad::from_parts(&[fill, line(1.)]);
        assert_eq!(painted.len(), 1, "a single line there is a border");
    }

    #[test]
    fn a_border_around_nothing_is_a_rectangle_without_a_fill() {
        const RING: [f64; 4] = [100., 100., 80., 40.];
        let plain: Vec<QuadPart> = strips(RING, 2.)
            .map(|strip| part(RING, [200, 0, 0, 255], 0., strip))
            .into();
        let round: Vec<QuadPart> = strips(RING, 8.)
            .map(|strip| {
                let mut part = part(RING, [200, 0, 0, 0], 8., strip);
                part.line = 2.;
                part
            })
            .into();

        for (parts, radius) in [(plain, 0.), (round, 8.)] {
            let painted = PaintedQuad::from_parts(&parts);

            let ring = PaintedQuad {
                background: None,
                bordered: true,
                ..quad(RING, [0; 4], radius)
            };
            assert_eq!(painted, [ring]);
        }
    }

    #[test]
    fn two_rectangles_at_one_place_stay_two() {
        const PLACE: [f64; 4] = [10., 10., 100., 50.];
        let parts = [
            part(PLACE, [255, 255, 255, 255], 0., WHOLE),
            part(PLACE, [0, 0, 255, 128], 0., WHOLE),
        ];

        let painted = PaintedQuad::from_parts(&parts);

        assert_eq!(
            painted,
            [
                quad(PLACE, [255, 255, 255, 255], 0.),
                quad(PLACE, [0, 0, 255, 128], 0.)
            ]
        );
    }

    #[test]
    fn a_rectangle_that_its_parent_cuts_in_half_is_still_a_filled_one() {
        const ROW: [f64; 4] = [60., 400., 360., 200.];
        let parts = [
            part(ROW, [9, 9, 9, 255], 0., [60., 128., 360., 384.]),
            part(
                [60., 600., 360., 30.],
                [7, 7, 7, 255],
                0.,
                [60., 128., 360., 384.],
            ),
        ];

        let painted = PaintedQuad::from_parts(&parts);

        assert_eq!(
            painted,
            [quad(ROW, [9, 9, 9, 255], 0.)],
            "what is cut off whole painted nothing"
        );
    }

    #[test]
    fn two_rectangles_of_one_colour_at_one_place_stay_two() {
        const CARD: [f64; 4] = [60., 128., 360., 384.];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        let mut parts = vec![part(CARD, GREEN, 0., WHOLE), part(CARD, GREEN, 0., WHOLE)];
        parts.extend(strips(CARD, 3.).map(|strip| part(CARD, GREEN, 0., strip)));

        let painted = PaintedQuad::from_parts(&parts);

        let mut second = quad(CARD, GREEN, 0.);
        second.bordered = true;
        assert_eq!(
            painted,
            [quad(CARD, GREEN, 0.), second],
            "the border is on the later one"
        );
    }

    #[test]
    fn the_tree_says_where_its_members_come_from() {
        let mut dump = modal();
        dump.unreadable = 2;
        let tree = build(&dump, &[], &[]);

        assert_eq!(tree["sources"]["unreadable_nodes"], 2);
        for member in [
            "nodes",
            "background_and_radius",
            "color",
            "font",
            "declared",
            "opacity",
            "visible",
            "order",
        ] {
            assert!(tree["sources"][member].is_string(), "{member}");
        }
    }

    #[test]
    fn without_the_anchor_there_is_no_tree() {
        let mut dump = modal();
        dump.nodes.remove(1);
        let error = Tree::build(VIEWPORT, &dump, &[], &[], &[], STAGE, true).unwrap_err();
        assert!(error.contains(ANCHOR), "{error}");

        let mut dump = modal();
        dump.ready = false;
        let error = Tree::build(VIEWPORT, &dump, &[], &[], &[], STAGE, true).unwrap_err();
        assert!(error.contains("not ready"), "{error}");
    }

    #[test]
    fn a_node_without_a_rectangle_has_none() {
        let mut dump = modal();
        dump.nodes[3] = UiaNode {
            depth: 2,
            control: "Text".into(),
            name: Some("Hidden".into()),
            ..UiaNode::default()
        };
        let tree = build(&dump, &[], &[]);

        let hidden = by_path(&tree, "1/0");
        assert_eq!(hidden["text"], "Hidden");
        assert_eq!([&hidden["x"], &hidden["w"]], [&Value::Null, &Value::Null]);
    }

    #[test]
    fn a_click_goes_to_the_control_and_not_to_its_label() {
        let nodes = locate(&modal(), VIEWPORT).unwrap();

        let target = click_target(&nodes, "Dial Modem", 0).unwrap();
        assert_eq!(target.kind, Kind::Button);
        assert_eq!(target.rect.unwrap().center(), (240.0, 488.0));

        let error = click_target(&nodes, "Dial Modem", 1).unwrap_err();
        assert!(error.contains("index 1"), "{error}");
    }

    #[test]
    fn a_click_on_text_that_is_no_control_goes_to_the_text() {
        let nodes = locate(&modal(), VIEWPORT).unwrap();

        let target = click_target(&nodes, "World Wide Web", 0).unwrap();
        assert_eq!(
            target.path, "1/0",
            "the text, not the dialog that is named after it"
        );
    }

    #[test]
    fn index_picks_among_controls_with_the_same_text() {
        let mut dump = modal();
        dump.nodes
            .push(node(2, "Button", "Dial Modem", [2527., 1400., 354., 42.]));
        let nodes = locate(&dump, VIEWPORT).unwrap();

        assert_eq!(click_target(&nodes, "Dial Modem", 0).unwrap().path, "1/2");
        assert_eq!(click_target(&nodes, "Dial Modem", 1).unwrap().path, "1/3");
    }

    #[test]
    fn part_of_the_text_is_enough_when_nothing_has_all_of_it() {
        let nodes = locate(&modal(), VIEWPORT).unwrap();

        assert_eq!(click_target(&nodes, "dial", 0).unwrap().path, "1/2");
        assert_eq!(click_target(&nodes, " Dial Modem ", 0).unwrap().path, "1/2");
    }

    #[test]
    fn a_text_that_is_not_there_names_what_is() {
        let nodes = locate(&modal(), VIEWPORT).unwrap();

        let error = click_target(&nodes, "Hang up", 0).unwrap_err();
        assert!(
            error.contains("Hang up") && error.contains("Dial Modem"),
            "{error}"
        );
    }

    #[test]
    fn a_control_without_a_rectangle_cannot_be_clicked() {
        let mut dump = modal();
        dump.nodes[5].x = None;
        let nodes = locate(&dump, VIEWPORT).unwrap();

        let error = click_target(&nodes, "Dial Modem", 0).unwrap_err();
        assert!(error.contains("rectangle"), "{error}");
    }

    #[test]
    fn text_goes_to_the_input_with_the_label_or_the_placeholder() {
        let mut dump = modal();
        dump.nodes
            .push(node(2, "Edit", "Email", [2535., 1200., 300., 40.]));
        let mut placeholder = node(2, "Edit", "", [2535., 1250., 300., 40.]);
        placeholder.value = Some(String::new());
        placeholder.placeholder = Some("Your name".into());
        dump.nodes.push(placeholder);
        let nodes = locate(&dump, VIEWPORT).unwrap();

        assert_eq!(input_target(&nodes, "Email").unwrap().path, "1/3");
        assert_eq!(input_target(&nodes, "Your name").unwrap().path, "1/4");
        let error = input_target(&nodes, "Phone").unwrap_err();
        assert!(
            error.contains("Phone") && error.contains("Email"),
            "{error}"
        );
    }

    #[test]
    fn the_only_input_takes_text_for_any_label() {
        let mut dump = modal();
        dump.nodes
            .push(node(2, "Edit", "", [2535., 1200., 300., 40.]));
        let nodes = locate(&dump, VIEWPORT).unwrap();

        assert_eq!(input_target(&nodes, "Email").unwrap().path, "1/3");
    }

    #[test]
    fn the_output_of_the_helper_is_read() {
        let text = r#"{"ready":true,"unreadable":0,"nodes":[{"depth":0,"type":"Window","name":"","x":2451.0,"y":820.0,"w":986.0,"h":1293.0,"enabled":true,"offscreen":false,"focused":false,"value":null,"toggle":null,"selected":null},{"depth":1,"type":"Group","name":"scene_shot viewport","x":2464.0,"y":820.0,"w":480.0,"h":640.0,"enabled":true,"offscreen":false,"focused":false,"value":null,"toggle":null,"selected":null}]}"#;
        let dump: UiaDump = serde_json::from_str(text).unwrap();

        assert_eq!(
            dump.nodes[1],
            node(1, "Group", ANCHOR, [2464., 820., 480., 640.])
        );
        assert!(locate(&dump, VIEWPORT).unwrap().is_empty());
    }
}
