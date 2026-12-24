//! What an SVG grows to. `usvg` copies whatever an element refers to into its
//! place, so ten lines that refer to each other can ask for a billion elements.
//! This finds that number without making the copies.

use std::{cell::Cell, collections::HashMap, rc::Rc};

use resvg::usvg::roxmltree::{Document, Node, NodeId};
use simplecss::{AttributeOperator, DeclarationTokenizer, PseudoClass, StyleSheet};

use super::shape::{Lengths, Shape};

/// About as many bytes as `usvg` would read, had the file no references.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// What an element costs besides its attributes, in the same unit.
const ELEMENT_BYTES: u64 = 256;
/// How many characters, selectors and references this may look at.
const MAX_STEPS: u64 = 8 * 1024 * 1024;
/// How deep elements may be in each other. `usvg` calls itself for each.
const MAX_DEPTH: usize = 200;
/// What entities may add to the text.
const MAX_ENTITY_BYTES: usize = 32 * 1024 * 1024;
/// How often the parser may compare one name with another.
const MAX_COMPARISONS: usize = 200_000_000;

/// Whether the parser gets through this text with few steps and little memory.
///
/// It limits how deep entities are in each other but not how many there are, and
/// it looks for every name in a list.
pub(super) fn is_quick_to_parse(text: &str) -> bool {
    let Some(entities) = Entities::find(text) else {
        return false;
    };
    // The parser stops at 255 entities within one.
    let within = if entities.are_nested { 256 } else { 1 };
    let references = text.matches('&').count().saturating_mul(within);
    let added = references.saturating_mul(entities.longest);

    let elements = match entities.have_elements {
        true => super::MAX_NODES as usize,
        false => text.matches('<').count(),
    };
    let mut attributes = added / 4;
    let mut most_in_a_tag = 0;
    for tag in text.split('<') {
        let count = tag.matches('=').count();
        attributes = attributes.saturating_add(count);
        most_in_a_tag = most_in_a_tag.max(count);
    }
    added <= MAX_ENTITY_BYTES
        && references.saturating_mul(entities.count) <= MAX_COMPARISONS
        && attributes.saturating_mul(most_in_a_tag) <= MAX_COMPARISONS
        && elements.saturating_mul(text.matches("xmlns").count()) <= MAX_COMPARISONS
}

/// The entities that a text declares.
#[derive(Default)]
struct Entities {
    count: usize,
    longest: usize,
    /// Whether one has others within it.
    are_nested: bool,
    have_elements: bool,
}

impl Entities {
    /// Follows the parser through the document type. `None` if it is malformed.
    fn find(text: &str) -> Option<Self> {
        let mut found = Self::default();
        let Some((_, mut rest)) = text.split_once("<!DOCTYPE") else {
            return Some(found);
        };
        // One of them would be in a comment, and this cannot tell which.
        if rest.contains("<!DOCTYPE") {
            return None;
        }
        let mut is_in_entity = false;
        loop {
            let token = &rest[rest.find(['<', '>', ']', '"', '\''])?..];
            let skip = |from: usize, end| token[from..].split_once(end);
            let (value, after) = match token.as_bytes()[0] {
                b'<' if token.starts_with("<!--") => skip(4, "-->")?,
                b'<' if token.starts_with("<?") => skip(2, "?>")?,
                b'<' if token.starts_with("<!ENTITY") => {
                    is_in_entity = true;
                    found.count += 1;
                    token.split_at(8)
                }
                b'<' => skip(1, ">")?,
                b'>' if is_in_entity => {
                    is_in_entity = false;
                    token.split_at(1)
                }
                b'>' | b']' => return Some(found),
                b'"' => skip(1, "\"")?,
                _ => skip(1, "'")?,
            };
            if token.starts_with(['"', '\'']) {
                found.longest = found.longest.max(value.len());
                found.are_nested |= value.contains('&');
                found.have_elements |= value.contains('<');
            }
            rest = after;
        }
    }
}

/// Whether `usvg` can convert the document in reasonable time and memory.
pub(super) fn is_small(document: &Document) -> bool {
    let steps = Cell::new(0);
    let mut sheet = StyleSheet::new();
    let mut ids: HashMap<&str, Vec<Node>> = HashMap::new();
    for node in document.descendants() {
        if let Some(id) = node.attribute("id") {
            ids.entry(id).or_default().push(node);
        }
        if node.has_tag_name("style") {
            let css = node.text().unwrap_or_default();
            // It sorts all rules each time.
            let steps_needed = css_steps(css) + sheet.rules.len();
            if count(&steps, steps_needed).is_none() {
                return false;
            }
            sheet.parse_more(css);
        }
    }
    let mut scan = Scan {
        sheet,
        ids,
        steps,
        own: HashMap::new(),
        lengths: Lengths::default(),
        sizes: HashMap::new(),
        targets: HashMap::new(),
    };
    let mut elements = document.descendants().filter(Node::is_element);
    elements.all(|node| scan.own(node).is_some()) && scan.size(document.root_element(), 0).is_some()
}

/// What the CSS parser does besides reading the text once. Wherever a name could
/// be but is not, as after a number, it finds the line by going back to the start.
fn css_steps(css: &str) -> usize {
    let stops = |text: &str| {
        let bytes = text.bytes();
        bytes
            .filter(|it| !it.is_ascii_alphabetic() && !it.is_ascii_whitespace())
            .count()
    };
    let is_base64 = |it: char| it.is_ascii_alphanumeric() || matches!(it, '+' | '/' | '=');
    // It never stops within an embedded font, which can be long.
    let mut parts = css.split(";base64,");
    let first = stops(parts.next().unwrap_or_default());
    let others = parts.map(|part| stops(part.trim_start_matches(is_base64)));
    let stops = others.fold(first, |sum, more| sum + more);
    // This takes about a thousandth of the time of other steps.
    stops.saturating_mul(css.len()) / 1000
}

/// `None` after far too many steps, which ends the search.
fn count(steps: &Cell<u64>, more: usize) -> Option<()> {
    steps.set(steps.get() + more as u64);
    (steps.get() <= MAX_STEPS).then_some(())
}

/// `usvg` does not follow the `href` of these.
const NOT_FOLLOWED: [&str; 6] = [
    "a",
    "animate",
    "animateMotion",
    "animateTransform",
    "mpath",
    "set",
];

/// How an element uses what it refers to.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Once for every element below, as it is inherited.
    Paint,
    /// For every point of the paths below.
    Marker,
    /// In place of the element, which is what `use` does.
    Copy,
    Once,
}

/// An element with everything below it and all that this refers to.
#[derive(Clone, Copy, Default)]
struct Size {
    bytes: u64,
    elements: u64,
    /// Of all paths together.
    points: u64,
    depth: usize,
}

/// What an element says itself.
struct Own<'a, 'input> {
    bytes: u64,
    shape: Shape,
    references: Vec<(Use, Node<'a, 'input>)>,
}

struct Scan<'a, 'input> {
    sheet: StyleSheet<'a>,
    /// More than one element can have the same id. All of them count.
    ids: HashMap<&'a str, Vec<Node<'a, 'input>>>,
    steps: Cell<u64>,
    own: HashMap<NodeId, Rc<Own<'a, 'input>>>,
    /// Of the elements in `own`.
    lengths: Lengths,
    sizes: HashMap<NodeId, Size>,
    targets: HashMap<NodeId, Size>,
}

impl<'a, 'input> Scan<'a, 'input> {
    /// `None` if it is too large, or refers to itself.
    fn size(&mut self, node: Node<'a, 'input>, depth: usize) -> Option<Size> {
        if let Some(size) = self.sizes.get(&node.id()) {
            return (depth + size.depth <= MAX_DEPTH).then_some(*size);
        }
        if depth > MAX_DEPTH {
            return None;
        }
        let own = self.own(node)?;
        let (points, more_bytes) = own.shape.points_and_bytes(&self.lengths);
        let mut size = Size {
            bytes: own.bytes.saturating_add(more_bytes) + ELEMENT_BYTES,
            elements: 1,
            points,
            depth: 0,
        };
        for child in node.children().filter(Node::is_element) {
            let child = self.size(child, depth + 1)?;
            size = size.with(child, 1);
            size.elements = size.elements.saturating_add(child.elements);
            size.points = size.points.saturating_add(child.points);
        }
        // Copies come first, as they inherit the paint of the element.
        for copies in [true, false] {
            for (kind, target) in &own.references {
                if (*kind == Use::Copy) != copies {
                    continue;
                }
                let target = self.target(*target, depth + 1)?;
                match kind {
                    Use::Copy => {
                        size = size.with(target, 1);
                        size.elements = size.elements.saturating_add(target.elements);
                        size.points = size.points.saturating_add(target.points);
                    }
                    Use::Paint => size = size.with(target, size.elements),
                    Use::Marker => size = size.with(target, size.points),
                    Use::Once => size = size.with(target, 1),
                }
            }
        }
        if size.bytes > MAX_BYTES {
            return None;
        }
        self.sizes.insert(node.id(), size);
        Some(size)
    }

    /// The size of an element that something refers to. It still inherits from
    /// the elements around it.
    fn target(&mut self, node: Node<'a, 'input>, depth: usize) -> Option<Size> {
        if let Some(size) = self.targets.get(&node.id()) {
            return (depth + size.depth <= MAX_DEPTH).then_some(*size);
        }
        let mut size = self.size(node, depth)?;
        if !node.tag_name().name().ends_with("Gradient") {
            for around in node.ancestors().skip(1).filter(Node::is_element) {
                let own = self.own(around)?;
                count(&self.steps, own.references.len() + 1)?;
                for (kind, target) in &own.references {
                    let times = match kind {
                        Use::Paint => size.elements,
                        Use::Marker => size.points,
                        Use::Copy | Use::Once => continue,
                    };
                    size = size.with(self.target(*target, depth + 1)?, times);
                }
            }
        }
        if size.bytes > MAX_BYTES {
            return None;
        }
        self.targets.insert(node.id(), size);
        Some(size)
    }

    fn own(&mut self, node: Node<'a, 'input>) -> Option<Rc<Own<'a, 'input>>> {
        if let Some(own) = self.own.get(&node.id()) {
            return Some(own.clone());
        }
        let before = self.steps.get();
        // Text refers to nothing. In a style it does so by its rules, see below.
        count(&self.steps, node.text().unwrap_or_default().len())?;
        let element = node.tag_name().name();
        let is_followed = !NOT_FOLLOWED.contains(&element);
        let mut shape = Shape::of(element);
        let mut lengths = self.lengths;
        let mut references = Vec::new();
        let mut read = |name: &str, value: &str| {
            count(&self.steps, name.len() + value.len())?;
            shape.read(element, name, value);
            lengths.read(name, value);
            if name == "href" && !is_followed {
                return Some(());
            }
            self.find_references(name, value, &mut references)
        };
        for attribute in node.attributes() {
            if attribute.name() == "style" {
                count(&self.steps, css_steps(attribute.value()))?;
                for it in DeclarationTokenizer::from(attribute.value()) {
                    read(it.name, it.value)?;
                }
            }
            read(attribute.name(), attribute.value())?;
        }
        let element = Element {
            node,
            steps: &self.steps,
        };
        for rule in &self.sheet.rules {
            count(&self.steps, 1)?;
            if rule.selector.matches(&element) {
                for it in &rule.declarations {
                    read(it.name, it.value)?;
                }
            }
        }
        let own = Rc::new(Own {
            bytes: self.steps.get() - before,
            shape,
            references,
        });
        self.lengths = lengths;
        self.own.insert(node.id(), own.clone());
        Some(own)
    }

    fn find_references(
        &self,
        name: &str,
        value: &str,
        found: &mut Vec<(Use, Node<'a, 'input>)>,
    ) -> Option<()> {
        let kind = match name {
            "href" => Use::Copy,
            "fill" | "stroke" => Use::Paint,
            _ if name.starts_with("marker") => Use::Marker,
            _ => Use::Once,
        };
        for (at, _) in value.match_indices('#') {
            let rest = &value[at + 1..];
            count(&self.steps, rest.len())?;
            // Colours look the same, and there is seldom an element of that name.
            let link = rest.split(')').next().unwrap_or(rest);
            let word = link.split([' ', '\t', '\n', '\r', '\'', '"']).next();
            let names = [Some(rest), Some(link), Some(link.trim_end()), word];
            for (index, id) in names.iter().enumerate() {
                if let Some(id) = id
                    && !names[..index].contains(&Some(id))
                    && let Some(nodes) = self.ids.get(id)
                {
                    count(&self.steps, nodes.len())?;
                    found.extend(nodes.iter().map(|node| (kind, *node)));
                }
            }
        }
        Some(())
    }
}

impl Size {
    /// Adds what `times` copies of `other` take.
    fn with(self, other: Self, times: u64) -> Self {
        Self {
            bytes: self.bytes.saturating_add(other.bytes.saturating_mul(times)),
            depth: self.depth.max(other.depth + 1),
            ..self
        }
    }
}

/// Selectors match here as they do in `usvg`, and are counted.
#[derive(Clone, Copy)]
struct Element<'s, 'a, 'input> {
    node: Node<'a, 'input>,
    steps: &'s Cell<u64>,
}

impl Element<'_, '_, '_> {
    fn at(&self, node: Option<Self>) -> Option<Self> {
        count(self.steps, 1).and(node)
    }
}

impl simplecss::Element for Element<'_, '_, '_> {
    fn parent_element(&self) -> Option<Self> {
        let node = self.node.parent_element();
        self.at(node.map(|node| Self { node, ..*self }))
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        let node = self.node.prev_sibling_element();
        self.at(node.map(|node| Self { node, ..*self }))
    }

    fn has_local_name(&self, name: &str) -> bool {
        count(self.steps, 1).is_some() && self.node.tag_name().name() == name
    }

    fn attribute_matches(&self, name: &str, operator: AttributeOperator) -> bool {
        count(self.steps, 1).is_some()
            && self
                .node
                .attribute(name)
                .is_some_and(|value| operator.matches(value))
    }

    fn pseudo_class_matches(&self, class: PseudoClass) -> bool {
        matches!(class, PseudoClass::FirstChild) && self.node.prev_sibling_element().is_none()
    }
}
