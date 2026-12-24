//! What it takes to draw an SVG, found without drawing it.
//!
//! This walks the document the way `resvg` does. It allocates a layer for each
//! group with an effect, a tile for each use of a pattern and one image for each
//! step of a filter, all of a size that the file decides.

use resvg::{
    tiny_skia::{PathSegment, Point, Rect, Transform},
    usvg::{ClipPath, Group, ImageKind, Mask, Node, Paint, Path, filter},
};

/// Pixels that may be in memory at once besides the picture: 256 MB.
const MAX_LIVE: f64 = 64. * 1024. * 1024.;
/// One step is about one pixel of plain colour. This many take a few seconds.
const MAX_STEPS: f64 = 2e9;

/// `resvg` cuts layers off at this many times each side of the picture.
const LAYER_SIDE: f64 = 5.;
/// Lines of a shape that are sampled for each line of pixels.
const SAMPLES: f64 = 4.;
/// `tiny_skia` draws no stroke with more dashes.
const MAX_DASHES: f64 = 1e6;

/// Whether `root` can be drawn at this scale on a picture of `width` by `height`.
pub(super) fn is_affordable(root: &Group, scale: f32, width: f64, height: f64) -> bool {
    let mut walk = Walk {
        steps: 0.,
        largest_layer: width * height * LAYER_SIDE * LAYER_SIDE,
        longest_line: (width + height) * LAYER_SIDE,
    };
    let transform = Transform::from_scale(scale, scale);
    let live = walk.group(root, transform, width * height);
    live <= MAX_LIVE && walk.steps <= MAX_STEPS
}

struct Walk {
    steps: f64,
    largest_layer: f64,
    longest_line: f64,
}

impl Walk {
    /// Counts the steps for a group that is drawn on a layer of `target` pixels.
    /// Returns the most pixels that are in memory meanwhile.
    fn group(&mut self, group: &Group, transform: Transform, target: f64) -> f64 {
        self.steps += 1.;
        let transform = transform.pre_concat(group.transform());
        if !group.should_isolate() {
            return self.children(group, transform, target);
        }
        let layer = area(group.layer_bounding_box().to_rect(), transform).min(self.largest_layer);
        self.steps += layer * 4.;
        let mut live = self.children(group, transform, layer);
        for filter in group.filters() {
            live = live.max(self.filter(filter, transform, layer));
        }
        if let Some(clip) = group.clip_path() {
            live = live.max(self.clip(clip, transform, layer));
        }
        if let Some(mask) = group.mask() {
            live = live.max(self.mask(mask, transform, layer));
        }
        layer + live
    }

    fn children(&mut self, group: &Group, transform: Transform, target: f64) -> f64 {
        let mut most = 0f64;
        for node in group.children() {
            // The file is refused already. What is left could take forever.
            if self.steps > MAX_STEPS {
                break;
            }
            most = most.max(match node {
                Node::Group(group) => self.group(group, transform, target),
                Node::Path(path) => self.path(path, transform, target),
                Node::Text(text) => self.group(text.flattened(), transform, target),
                Node::Image(image) => {
                    if let ImageKind::SVG(_) = image.kind() {
                        // The resolver lets none through.
                        self.steps = f64::INFINITY;
                    }
                    let size = image.size();
                    let pixels = f64::from(size.width()) * f64::from(size.height());
                    let shown = size.to_rect(0., 0.).map_or(0., |it| area(it, transform));
                    // It is decoded again each time that it is drawn.
                    self.steps += pixels * 16. + shown.min(target) * 4.;
                    pixels * 2.
                }
            });
        }
        most
    }

    fn clip(&mut self, clip: &ClipPath, transform: Transform, layer: f64) -> f64 {
        self.steps += layer * 4.;
        let inside = self.group(clip.root(), transform.pre_concat(clip.transform()), layer);
        let outer = clip.clip_path();
        let outer = outer.map_or(0., |clip| self.clip(clip, transform, layer));
        layer * 2. + inside.max(outer)
    }

    fn mask(&mut self, mask: &Mask, transform: Transform, layer: f64) -> f64 {
        self.steps += layer * 4.;
        let inside = self.children(mask.root(), transform, layer);
        let outer = mask.mask();
        let outer = outer.map_or(0., |mask| self.mask(mask, transform, layer));
        layer * 2. + inside.max(outer)
    }

    fn path(&mut self, path: &Path, transform: Transform, target: f64) -> f64 {
        self.steps += 1.;
        if !path.is_visible() {
            return 0.;
        }
        let (across, down) = transform.get_scale();
        let zoom = f64::from(across.max(down));
        let points = path.data().points().len() as f64;
        let length = self.length(path, zoom);
        let mut live = 0f64;
        if let Some(fill) = path.fill() {
            let shown = area(path.bounding_box(), transform).min(target);
            self.steps += points * 16. + length * SAMPLES + shown;
            live = self.paint(fill.paint(), transform, shown);
        }
        if let Some(stroke) = path.stroke() {
            let shown = area(path.stroke_bounding_box(), transform).min(target);
            let width = f64::from(stroke.width().get()) * zoom;
            let dashes = stroke.dasharray().map_or(0., |dashes| {
                let interval = f64::from(dashes.iter().sum::<f32>()) * zoom;
                (length * dashes.len() as f64 / interval).min(MAX_DASHES)
            });
            // Each point and each dash adds a few edges as long as the stroke is wide.
            let edges = (points + dashes) * 4. * width.min(self.longest_line);
            self.steps += (points + dashes) * 64. + (length * 2. + edges) * SAMPLES + shown;
            live = live.max(self.paint(stroke.paint(), transform, shown));
        }
        live
    }

    /// How long the edges of a path are on screen.
    fn length(&self, path: &Path, zoom: f64) -> f64 {
        let mut length = 0.;
        let mut last = Point::zero();
        let mut start = last;
        let mut to = |last: &mut Point, next: Point| {
            let line = f64::from((next.x - last.x).hypot(next.y - last.y)) * zoom;
            length += line.min(self.longest_line);
            *last = next;
        };
        for segment in path.data().segments() {
            match segment {
                PathSegment::MoveTo(point) => (last, start) = (point, point),
                PathSegment::LineTo(point) => to(&mut last, point),
                PathSegment::QuadTo(control, point) => {
                    to(&mut last, control);
                    to(&mut last, point);
                }
                PathSegment::CubicTo(first, second, point) => {
                    to(&mut last, first);
                    to(&mut last, second);
                    to(&mut last, point);
                }
                PathSegment::Close => to(&mut last, start),
            }
        }
        length
    }

    fn paint(&mut self, paint: &Paint, transform: Transform, shown: f64) -> f64 {
        let pattern = match paint {
            Paint::Color(_) => return 0.,
            Paint::LinearGradient(_) | Paint::RadialGradient(_) => {
                self.steps += shown * 4.;
                return 0.;
            }
            Paint::Pattern(pattern) => pattern,
        };
        let (across, down) = transform.pre_concat(pattern.transform()).get_scale();
        let tile = Transform::from_scale(across, down);
        let pixels = area(pattern.rect().to_rect(), tile);
        self.steps += pixels * 2. + shown * 8.;
        pixels + self.group(pattern.root(), tile, pixels)
    }

    fn filter(&mut self, filter: &filter::Filter, transform: Transform, layer: f64) -> f64 {
        use filter::Kind;

        let (across, down) = transform.get_scale();
        let mut inside = 0f64;
        for primitive in filter.primitives() {
            let steps_per_pixel = match primitive.kind() {
                Kind::ConvolveMatrix(it) => {
                    f64::from(it.matrix().columns()) * f64::from(it.matrix().rows()) * 4.
                }
                Kind::Morphology(it) => {
                    let side = |radius: f32, scale: f32| f64::from(radius * scale) * 2. + 1.;
                    let across = side(it.radius_x().get(), across).min(self.longest_line);
                    let down = side(it.radius_y().get(), down).min(self.longest_line);
                    (across * down).min(layer) * 2.
                }
                Kind::Turbulence(it) => f64::from(it.num_octaves()) * 128.,
                Kind::GaussianBlur(_)
                | Kind::DropShadow(_)
                | Kind::DiffuseLighting(_)
                | Kind::SpecularLighting(_) => 64.,
                Kind::Merge(it) => it.inputs().len() as f64 * 8.,
                Kind::Image(it) => {
                    inside = inside.max(self.group(it.root(), transform, layer));
                    8.
                }
                _ => 8.,
            };
            // The colours are converted on the way in and out.
            self.steps += layer * (steps_per_pixel + 16.);
        }
        // Every result is kept until the end, as a later step can ask for it.
        layer * (filter.primitives().len() as f64 + 3.) + inside
    }
}

/// How many pixels the box around `rect` covers on screen.
fn area(rect: Rect, transform: Transform) -> f64 {
    let Some(rect) = rect.transform(transform) else {
        return f64::INFINITY;
    };
    (f64::from(rect.width()) + 1.) * (f64::from(rect.height()) + 1.)
}
