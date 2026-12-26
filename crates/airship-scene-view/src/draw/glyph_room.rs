//! The room that an icon takes where its layout leaves the width or the height open.

use std::panic::Location;

use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Size, Style, Window, px, relative, size,
};

use super::hugs;
use crate::style::Slot;

/// The width that a browser gives to a drawing without a size.
const WIDTH: Pixels = px(300.);

/// An empty box as large as the Web SDK makes the icon in `slot`. A width that is open follows a
/// stated height, and is what a browser takes for a drawing otherwise. A height that is open
/// follows the width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GlyphRoom {
    has_width: bool,
    has_height: bool,
    scale: f32,
}

impl GlyphRoom {
    pub fn new(slot: Slot, scale: f32) -> Self {
        Self {
            has_width: !hugs(slot.width),
            has_height: !hugs(slot.height),
            scale,
        }
    }

    fn measure(&self, known: Size<Option<Pixels>>, room: Size<AvailableSpace>) -> Size<Pixels> {
        let mut width = known.width.unwrap_or_else(|| match room.width {
            AvailableSpace::Definite(room) => room.max(px(0.)),
            AvailableSpace::MinContent => px(0.),
            AvailableSpace::MaxContent => WIDTH,
        });
        if !self.has_width {
            // Taffy also asks with the whole room as the width, before it knows the width.
            width = match known.height {
                Some(height) if self.has_height => height * self.scale,
                _ => width.min(WIDTH),
            };
        }
        size(width, known.height.unwrap_or(width * self.scale.min(1.)))
    }
}

impl Element for GlyphRoom {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        if self.has_width {
            style.size.width = relative(1.).into();
        }
        if self.has_height {
            style.size.height = relative(1.).into();
        }
        style.min_size = size(px(0.).into(), px(0.).into());
        let room = *self;
        let id = window.request_keyed_measured_layout(style, room, move |known, space, _, _| {
            room.measure(known, space)
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
