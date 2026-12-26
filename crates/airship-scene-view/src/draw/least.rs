//! How low a view gets in a column that is too low for its items.
//!
//! The Web SDK keeps the room down to the last control or box of fixed height in a view. A text
//! gives way to nothing, unless such a control is below it.

use airship_layout::model::{
    ButtonContent, Dimension, Direction, LinearLayout, Margin, Size, TextInputType, View, ViewKind,
};

use super::button_content;
use crate::scene_view::SceneView;

/// The padding of a label button, which stays.
const BUTTON: f64 = 24.;
/// The padding of a field.
const FIELD: f64 = 10.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Least {
    Nothing,
    Points(f64),
    /// What the views need down to the last that keeps its room, which only the layout knows.
    Content,
}

impl Least {
    fn plus(self, more: f64) -> Self {
        match self {
            Self::Points(height) => Self::Points(height + more),
            other => other,
        }
    }

    /// The least height of views beside or over each other.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Points(one), Self::Points(other)) => Self::Points(one.max(other)),
            (Self::Content, _) | (_, Self::Content) => Self::Content,
            (Self::Nothing, it) | (it, Self::Nothing) => it,
        }
    }
}

impl SceneView {
    /// The least height of a view of automatic height.
    pub(super) fn least(&self, view: &View, is_width_auto: bool) -> Least {
        let inside = match &view.kind {
            ViewKind::Button(button) => match &button.content {
                ButtonContent::Label { .. } => Least::Points(BUTTON),
                ButtonContent::Layout { view, .. } => self.least(view, false),
                ButtonContent::Image { .. } | ButtonContent::Stack { .. } => Least::Nothing,
            },
            ViewKind::TextInput(_) => Least::Content,
            ViewKind::Container(it) => {
                let items = it.items.iter();
                self.least_beside(items.map(|it| (&*it.view, it.size, it.margin)), false)
            }
            ViewKind::LinearLayout(it) if it.direction == Direction::Vertical => {
                self.least_of_column(view, it, is_width_auto)
            }
            ViewKind::LinearLayout(it) => {
                let items = it.items.iter();
                self.least_beside(items.map(|it| (&*it.view, it.size, it.margin)), true)
            }
            ViewKind::FormController(it) => self.least(&it.view, is_width_auto),
            ViewKind::StateController(it) => self.least(&it.view, is_width_auto),
            ViewKind::VideoController(it) => self.least(&it.view, is_width_auto),
            _ => Least::Nothing,
        };
        inside.plus(self.borders(view))
    }

    /// The least height of an item of a column that itself is too low. A field of one row keeps
    /// no more than its padding there.
    pub(super) fn least_at_top(&self, view: &View, is_width_auto: bool) -> Least {
        match &view.kind {
            ViewKind::TextInput(it) if it.input_type != TextInputType::TextMultiline => {
                Least::Points(FIELD).plus(self.borders(view))
            }
            _ => self.least(view, is_width_auto),
        }
    }

    /// The height of what `view` has as a border above and below.
    pub(super) fn borders(&self, view: &View) -> f64 {
        let border = self.line(view).and_then(|border| border.stroke_width);
        2. * border.unwrap_or(0.)
    }

    fn least_beside<'a>(
        &self,
        items: impl Iterator<Item = (&'a View, Size, Margin)>,
        is_row: bool,
    ) -> Least {
        items
            .filter(|(view, ..)| self.state.is_visible(view.id))
            .map(|(view, size, margin)| {
                self.least_of_item(view, size, margin, is_row && size.width == Dimension::Auto)
            })
            .fold(Least::Nothing, Least::or)
    }

    pub(super) fn least_of_item(
        &self,
        view: &View,
        size: Size,
        margin: Margin,
        is_width_auto: bool,
    ) -> Least {
        let least = match size.height {
            Dimension::Points(height) => Least::Points(height.max(0.)),
            Dimension::Auto => self.least(view, is_width_auto),
            Dimension::Percent(_) => Least::Nothing,
        };
        least.plus(margin.top + margin.bottom)
    }

    fn least_of_column(&self, view: &View, column: &LinearLayout, is_width_auto: bool) -> Least {
        let order = self.state.item_order(view.id).into_iter();
        let items = order.filter_map(|index| column.items.get(index));
        let items: Vec<_> = items
            .filter(|item| self.state.is_visible(item.view.id))
            .collect();
        if let [only] = items[..]
            && is_width_auto
            && matches!(only.size.height, Dimension::Points(_))
        {
            return Least::Nothing;
        }
        let mut sum = 0.;
        let mut has_content = false;
        let mut least = Least::Nothing;
        for (place, item) in items.iter().enumerate() {
            if place > 0 {
                sum += column.spacing.max(0.);
            }
            let is_auto = item.size.width == Dimension::Auto;
            match self.least_of_item(&item.view, item.size, item.margin, is_auto) {
                Least::Points(height) => sum += height,
                Least::Content => has_content = true,
                Least::Nothing => {
                    has_content |= counts(&item.view, item.size);
                    continue;
                }
            }
            least = if has_content {
                Least::Content
            } else {
                Least::Points(sum)
            };
        }
        least
    }
}

/// Whether the content of a view keeps its height above a control. What can scroll or can be of
/// any size does not.
pub(super) fn counts(view: &View, size: Size) -> bool {
    use ButtonContent::{Image, Stack};
    let is_free = matches!(
        view.kind,
        ViewKind::ScrollLayout(_) | ViewKind::Media(_) | ViewKind::IconView(_) | ViewKind::Empty
    ) || matches!(button_content(view), Some(Image { .. } | Stack { .. }));
    size.height == Dimension::Auto && !is_free
}
