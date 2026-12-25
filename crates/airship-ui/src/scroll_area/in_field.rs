//! The scroll bar of a field that lays out and draws its text itself.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, Bounds, FocusHandle, Global, Hitbox, Pixels, Window, point, px, size,
};

use super::bar::{Palette, Sizes};
use super::{Bar, BarHandler, Inner, ScrollState, listen_to_wheel};
use crate::scroll_style::{ScrollbarColors, ScrollbarWidth};

/// How the bar of a field looks and where it is.
#[derive(Clone, Copy, Default)]
pub(crate) struct FieldBar {
    pub width: ScrollbarWidth,
    pub colors: Option<ScrollbarColors>,
    pub is_rtl: bool,
}

impl FieldBar {
    /// How much narrower the text gets.
    pub fn room(self) -> Pixels {
        self.width.room()
    }
}

impl ScrollbarWidth {
    /// How much narrower a bar makes what lies beside it.
    pub fn room(self) -> Pixels {
        px(Sizes::of(self).map_or(0., |sizes| sizes.bar))
    }
}

/// The areas around what is painted now that take the wheel before a field in them.
#[derive(Default)]
struct First(Vec<(Axis, Rc<Inner>)>);

impl Global for First {}

/// Paints the content of an area that takes the wheel before the fields in it.
pub(super) fn paint_first(
    axis: Axis,
    area: &Rc<Inner>,
    content: &mut AnyElement,
    window: &mut Window,
    cx: &mut App,
) {
    cx.default_global::<First>().0.push((axis, area.clone()));
    content.paint(window, cx);
    cx.default_global::<First>().0.pop();
}

pub(crate) struct LaidBar {
    plate: AnyElement,
    bar: Bar,
    palette: Palette,
}

impl ScrollState {
    /// For a field whose scroll bar gives it the focus.
    pub(crate) fn of_field(focus: FocusHandle) -> Self {
        Self(Rc::new(Inner::new(focus)))
    }

    /// How far the text is scrolled.
    pub(crate) fn gone(&self) -> Pixels {
        px(self.0.gone(Axis::Vertical))
    }

    /// Moves the text to where it is at this time.
    pub(crate) fn advance(&self, window: &Window, cx: &App) {
        self.0.advance(Axis::Vertical, window, cx);
    }

    /// The field shows `length` pixels of its content, which goes on for `range`.
    pub(crate) fn measured(&self, length: Pixels, range: Pixels) {
        self.0.extent.set(Some((length.into(), range.into())));
        let gone = self.0.gone(Axis::Vertical);
        self.0.go_to(Axis::Vertical, gone);
    }

    /// Scrolls at once, so that the field shows its content from `start` to `end`.
    pub(crate) fn reveal(&self, start: Pixels, end: Pixels) {
        let gone = self.gone();
        let length = px(self.0.length(Axis::Vertical));
        let wanted = gone.min(start).max(end - length);
        if wanted != gone {
            self.0.stop();
            self.0.go_to(Axis::Vertical, wanted.into());
        }
    }

    /// The bar inside `frame`, if the field has more than it shows.
    pub(crate) fn lay_bar(
        &self,
        frame: Bounds<Pixels>,
        look: FieldBar,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<LaidBar> {
        let sizes = Sizes::of(look.width).filter(|_| self.0.range(Axis::Vertical) > 0.);
        let Some(sizes) = sizes else {
            self.0.forget_bar();
            return None;
        };
        let width = px(sizes.bar);
        let left = if look.is_rtl {
            px(0.)
        } else {
            frame.size.width - width
        };
        let bounds = Bounds::new(
            frame.origin + point(left, px(0.)),
            size(width, frame.size.height),
        );
        let palette = Palette::of(look.colors);
        let (plate, bar) = Bar::lay(Axis::Vertical, &self.0, bounds, sizes, palette, window, cx);
        Some(LaidBar {
            plate,
            bar,
            palette,
        })
    }

    pub(crate) fn listen_to_wheel(&self, hitbox: &Hitbox, window: &mut Window, cx: &App) {
        let first = cx.try_global::<First>().map(|first| first.0.clone());
        let first = first.unwrap_or_default();
        listen_to_wheel(Axis::Vertical, &self.0, hitbox, first, window);
    }

    pub(crate) fn paint_bar(
        &self,
        laid: &mut LaidBar,
        on_bar: Option<BarHandler>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let LaidBar {
            plate,
            bar,
            palette,
        } = laid;
        plate.paint(window, cx);
        let active = bar.active(Axis::Vertical, &self.0, window);
        bar.paint(Axis::Vertical, *palette, active, window);
        bar.listen_to_pointer(Axis::Vertical, &self.0, active, on_bar, window);
    }
}
