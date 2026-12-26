//! Selecting the text of a scene with the mouse, and copying it.

mod rules;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use airship_layout::model::NodeId;
use airship_ui::{DrawnText, ScrollState, TextSelection};
use gpui::{
    Along, AnyElement, AnyWindowHandle, Axis, Bounds, ClipboardItem, Context, DispatchPhase, Hsla,
    KeystrokeEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, SharedString, Window, canvas, prelude::*, px, rgb,
};

use super::SceneView;
use rules::{Part, PartKind, Place, Selection, Spot, Unit, pull};

/// What browsers on Windows put behind selected text, in the light and in the dark scheme.
pub(crate) const BEHIND: u32 = 0x0041c6;
pub(crate) const BEHIND_OPACITY: f32 = 0.8;
/// A press inside the selection that moves this far is no click.
const DRAG_DISTANCE: Pixels = px(3.);

/// The texts of the scene and what is selected of them.
#[derive(Default)]
pub(crate) struct Texts {
    shown: Vec<Shown>,
    /// The parts of the frame that is being drawn. Drawing the words only borrows the scene.
    drawing: RefCell<Vec<Shown>>,
    areas: Vec<(Axis, ScrollState)>,
    /// The scroll areas of the frame that is being drawn.
    drawing_areas: Vec<(Axis, ScrollState)>,
    selection: Option<Selection>,
    /// The window that the user selects in. Keys are heard from every window of the app.
    window: Option<AnyWindowHandle>,
    drag: Option<Drag>,
    /// Whether the next frame scrolls on for the drag.
    scrolls_on: bool,
    pub(crate) press: PressOn,
    /// Whether the view that is being drawn is inside something that takes clicks.
    pub(crate) is_in_control: bool,
}

/// What the press that is under way hit first.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PressOn {
    #[default]
    Nothing,
    Control,
    Field,
    /// A pager that turns its page when it is dragged.
    Pager,
}

enum Drag {
    /// The end of the selection follows the pointer.
    Extends {
        start: Point<Pixels>,
        pointer: Point<Pixels>,
        /// The scroll areas that the drag began in.
        areas: Vec<(Axis, ScrollState)>,
    },
    /// The press was inside the selection. Without a drag it ends the selection.
    Inside { start: Point<Pixels> },
}

struct Shown {
    part: Part,
    area: Area,
}

enum Area {
    Words(DrawnText),
    Box(Rc<Cell<Bounds<Pixels>>>),
    /// The part has no place of its own.
    Nowhere,
}

impl Area {
    fn bounds(&self) -> Option<Bounds<Pixels>> {
        match self {
            Self::Words(words) => words.visible_bounds(),
            Self::Box(area) => Some(area.get()),
            Self::Nowhere => None,
        }
    }
}

impl Texts {
    fn parts(&self) -> Vec<Part> {
        self.shown.iter().map(|it| it.part.clone()).collect()
    }

    fn selected_text(&self) -> String {
        let text = self.selection.as_ref().map(|it| it.text(&self.parts()));
        text.unwrap_or_default()
    }

    fn is_selected(&self, spot: Spot) -> bool {
        let selection = self.selection.as_ref();
        selection.is_some_and(|it| it.covers(spot, &self.parts()))
    }

    /// The part at `position`, the last drawn if there are several.
    fn hit(&self, position: Point<Pixels>) -> Option<usize> {
        self.shown.iter().rposition(|it| {
            let bounds = it.area.bounds();
            bounds.is_some_and(|bounds| bounds.contains(&position))
        })
    }

    /// Where a selection begins or ends that is dragged to `position`.
    fn spot_at(&self, position: Point<Pixels>) -> Option<Spot> {
        let is_words = |it: &Shown| it.part.is_words();
        let part = self.hit(position).or_else(|| self.nearest(position))?;
        let start_of = |part| Spot::from(Place { part, offset: 0 });
        match &self.shown[part].area {
            Area::Words(words) => {
                let place = words.place_at(position)?;
                Some(Spot {
                    place: Place {
                        part,
                        offset: place.edge,
                    },
                    under: place.under,
                    ends_row: place.ends_row,
                })
            }
            _ if self.shown[part].part.kind == PartKind::Blank => Some(start_of(part)),
            _ => {
                // Up to the next text, as nothing of a button's label can be selected.
                let next = self.shown[part..].iter().position(is_words);
                if let Some(next) = next {
                    return Some(start_of(part + next));
                }
                let previous = self.shown[..part].iter().rposition(is_words)?;
                let PartKind::Words(text) = &self.shown[previous].part.kind else {
                    return None;
                };
                Some(Spot::from(Place {
                    part: previous,
                    offset: text.len(),
                }))
            }
        }
    }

    /// The text that is nearest: first by its height in the window, then to the side.
    fn nearest(&self, position: Point<Pixels>) -> Option<usize> {
        let words = self.shown.iter().enumerate();
        let words = words.filter(|(_, it)| it.part.is_words());
        let away = words.filter_map(|(ix, it)| {
            let bounds = it.area.bounds().filter(|it| !it.is_empty())?;
            let beyond =
                |at: Pixels, from: Pixels, to: Pixels| (from - at).max(at - to).max(px(0.));
            let down = beyond(position.y, bounds.top(), bounds.bottom());
            let across = beyond(position.x, bounds.left(), bounds.right());
            Some((ix, (f32::from(down), f32::from(across))))
        });
        let nearest = away.min_by(|a, b| a.1.0.total_cmp(&b.1.0).then(a.1.1.total_cmp(&b.1.1)));
        nearest.map(|it| it.0)
    }

    fn is_on_link(&self, position: Point<Pixels>) -> bool {
        let hit = self.hit(position).map(|part| &self.shown[part].area);
        matches!(hit, Some(Area::Words(words)) if words.is_on_link(position))
    }

    fn end(&mut self) -> bool {
        self.drag = None;
        self.selection.take().is_some()
    }
}

impl SceneView {
    /// Adds the text of a label, which says in `drawn` where it is, to what can be selected.
    /// Returns what of it is selected.
    pub(crate) fn add_words(
        &self,
        node: NodeId,
        text: SharedString,
        drawn: &DrawnText,
    ) -> Option<TextSelection> {
        if !self.host_style.selectable_text {
            return None;
        }
        let part = Part {
            node,
            kind: PartKind::Words(text),
        };
        let selection = self.texts.selection.as_ref().and_then(|selection| {
            let parts = self.texts.parts();
            let ix = parts.iter().position(|it| *it == part)?;
            let range = selection.in_part(ix, &parts)?;
            Some(TextSelection {
                range,
                background: Hsla::from(rgb(BEHIND)).opacity(BEHIND_OPACITY),
                color: gpui::white(),
            })
        });
        let area = Area::Words(drawn.clone());
        self.texts.drawing.borrow_mut().push(Shown { part, area });
        selection
    }

    /// Adds the label of a button, which cannot be selected. The element goes into the button.
    pub(crate) fn add_aside(&self, node: NodeId) -> Option<AnyElement> {
        self.add_box(node, PartKind::Aside)
    }

    /// Adds something that is an empty line in copied text. The element goes into it.
    pub(crate) fn add_blank(&self, node: NodeId) -> Option<AnyElement> {
        self.add_box(node, PartKind::Blank)
    }

    /// Adds an empty line in copied text before the content of a button.
    pub(crate) fn add_line_break(&self, node: NodeId) {
        let kind = PartKind::Blank;
        self.add_part(Part { node, kind }, Area::Nowhere);
    }

    fn add_box(&self, node: NodeId, kind: PartKind) -> Option<AnyElement> {
        let area = Rc::new(Cell::new(Bounds::default()));
        if !self.add_part(Part { node, kind }, Area::Box(area.clone())) {
            return None;
        }
        let keep = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
            area.set(bounds.intersect(&window.content_mask().bounds));
        };
        let element = canvas(keep, |_, _, _, _| {}).absolute().inset_0();
        Some(element.into_any_element())
    }

    fn add_part(&self, part: Part, area: Area) -> bool {
        let can_select = self.host_style.selectable_text;
        if can_select {
            self.texts.drawing.borrow_mut().push(Shown { part, area });
        }
        can_select
    }

    /// Adds an area that scrolls when a drag which began in it is held near its edge.
    pub(crate) fn add_scroll_area(&mut self, axis: Axis, area: &ScrollState) {
        self.texts.drawing_areas.push((axis, area.clone()));
    }

    /// Takes over the texts of the frame that was just drawn. A selection ends with its text.
    pub(super) fn keep_texts(&mut self, cx: &mut Context<Self>) {
        let old = self.texts.parts();
        self.texts.shown = self.texts.drawing.take();
        self.texts.areas = std::mem::take(&mut self.texts.drawing_areas);
        let Some(selection) = &self.texts.selection else {
            return;
        };
        let new = self.texts.parts();
        if old == new {
            return;
        }
        self.texts.selection = selection.moved(&old, &new);
        if self.texts.selection.is_none() {
            self.texts.drag = None;
        }
        // This frame shows what was selected in the one before.
        let scene = cx.weak_entity();
        cx.defer(move |cx| {
            scene.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    /// Whether the pointer shows that the words of a label can be selected.
    pub(crate) fn has_text_cursor(&self) -> bool {
        self.host_style.selectable_text && !self.is_in_what_is_tapped()
    }

    /// Whether what is drawn now is a part of something that takes taps as a whole.
    pub(crate) fn is_in_what_is_tapped(&self) -> bool {
        self.texts.is_in_control || (self.is_banner() && self.state.is_message_tappable())
    }

    /// Notes what a press hit. Something around it hears of the press later.
    pub(crate) fn note_press(&mut self, on: PressOn) {
        if self.texts.press == PressOn::Nothing {
            self.texts.press = on;
        }
    }

    /// A press on the panel, after everything in it has heard of the press.
    pub(crate) fn press_text(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_banner = self.is_banner();
        let texts = &mut self.texts;
        let position = event.position;
        texts.drag = None;
        match texts.press {
            PressOn::Control => return,
            PressOn::Field => {
                if texts.end() {
                    cx.notify();
                }
                return;
            }
            PressOn::Nothing | PressOn::Pager => {}
        }
        let hit = texts.hit(position).map(|part| &texts.shown[part].part.kind);
        if hit == Some(&PartKind::Aside) || texts.is_on_link(position) {
            return;
        }
        let is_on_words = matches!(hit, Some(PartKind::Words(_)));
        let Some(spot) = texts.spot_at(position) else {
            return;
        };
        cx.notify();
        // A pager follows the pointer, and so does a banner beside its words.
        let can_drag = texts.press != PressOn::Pager && (is_on_words || !is_banner);
        let start = position;
        let is_single = event.click_count <= 1;
        texts.window = Some(window.window_handle());
        if is_single && event.modifiers.shift && texts.selection.is_some() {
            if let Some(selection) = &mut texts.selection {
                selection.extend_to(spot);
            }
        } else if is_single && can_drag && texts.is_selected(spot) {
            texts.drag = Some(Drag::Inside { start });
            return;
        } else {
            let unit = Unit::of_clicks(event.click_count);
            texts.selection = Some(Selection::new(unit, spot));
        }
        let mut areas = texts.areas.clone();
        areas.retain(|(_, area)| area.handle().bounds().contains(&start));
        texts.drag = can_drag.then_some(Drag::Extends {
            start,
            pointer: start,
            areas,
        });
    }

    /// Whether the pointer selects text, so that nothing else follows it.
    pub(crate) fn is_selecting(&self) -> bool {
        self.texts.drag.is_some()
    }

    fn drag_text(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let position = event.position;
        match &mut self.texts.drag {
            Some(_) if event.pressed_button != Some(MouseButton::Left) => self.texts.drag = None,
            Some(Drag::Extends { start, pointer, .. }) if position != *start => {
                *pointer = position;
                self.extend_text_to(position, cx);
                self.scroll_on(window, cx);
            }
            _ => {}
        }
    }

    fn extend_text_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let spot = self.texts.spot_at(position);
        let parts = self.texts.parts();
        if let (Some(selection), Some(spot)) = (&mut self.texts.selection, spot) {
            let area = &self.texts.shown[spot.place.part].area;
            selection.drag_to(spot, &parts, |anchor, head| match area {
                Area::Words(words) => words.dragged(anchor, head),
                Area::Box(_) | Area::Nowhere => (anchor, head),
            });
            cx.notify();
        }
    }

    /// Scrolls with every frame while a drag is held near an edge, as a browser does.
    fn scroll_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.texts.scrolls_on {
            return;
        }
        self.texts.scrolls_on = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.texts.scrolls_on = false;
            let Some(Drag::Extends { pointer, areas, .. }) = &this.texts.drag else {
                return;
            };
            let pointer = *pointer;
            let mut has_moved = false;
            for (axis, area) in areas {
                let bounds = area.handle().bounds();
                let along = |at: Point<Pixels>| f32::from(at.along(*axis));
                let ends = along(bounds.origin)..along(bounds.bottom_right());
                has_moved |= area.scroll_by(*axis, pull(along(pointer), ends), window);
            }
            // What the last frame scrolled is on screen now.
            this.extend_text_to(pointer, cx);
            if has_moved {
                this.scroll_on(window, cx);
            }
        });
    }

    fn release_text(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(Drag::Inside { start }) = self.texts.drag.take() {
            let moved = event.position - start;
            if moved.x.abs().max(moved.y.abs()) < DRAG_DISTANCE {
                self.texts.end();
                cx.notify();
            }
        }
    }

    /// Follows the pointer all over the window. It listens all the time, because a press and
    /// its end can come in one frame.
    pub(crate) fn follow_selection(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scene = cx.weak_entity();
        let paint = move |panel: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
            let pressed = scene.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                let is_outside = !panel.contains(&event.position);
                if phase == DispatchPhase::Capture
                    && event.button == MouseButton::Left
                    && is_outside
                {
                    let end = |this: &mut Self, cx: &mut Context<Self>| {
                        if this.texts.end() {
                            cx.notify();
                        }
                    };
                    pressed.update(cx, end).ok();
                }
            });
            let moved = scene.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    let drag = |this: &mut Self, cx: &mut Context<Self>| {
                        this.drag_text(event, window, cx);
                    };
                    moved.update(cx, drag).ok();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let release = |this: &mut Self, cx: &mut Context<Self>| {
                        this.release_text(event, cx);
                    };
                    scene.update(cx, release).ok();
                }
            });
        };
        canvas(|_, _, _| (), paint).absolute().inset_0()
    }

    pub(crate) fn select_all(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.texts.drag = None;
        self.texts.selection = Selection::all(&self.texts.parts());
        self.texts.window = Some(window.window_handle());
        cx.notify();
    }

    /// Copies what is selected, wherever the focus is: a banner does not take it when it opens. A
    /// key that something else used, such as a text field, is not for the scene.
    pub(super) fn copy_on_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_copy = event.keystroke.key == "c"
            && event.keystroke.modifiers == Modifiers::secondary_key(cx)
            && event.action.is_none()
            && self.texts.window == Some(window.window_handle());
        if !is_copy {
            return;
        }
        let text = self.texts.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}
