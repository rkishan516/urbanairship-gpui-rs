//! How views look in the current state, overrides applied.

use super::SceneState;
use crate::markdown::{self, Run};
use crate::model::{
    BackgroundMedia, Border, ButtonContent, ButtonImage, FloatingIcon, GridConfig, Icon, ImageUrl,
    ItemConfig, Label, LayoutColor, LocalizedText, MarkdownOptions, Media, NodeId, Override, Rgba,
    Shadow, StackItem, TextAppearance, UrlOverrides, UrlSelector, ViewKind, resolve_url,
};
use crate::name;
use crate::predicate::applies;
use crate::shuffle;

/// A label in its current state.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelContent<'a> {
    /// Shown when the host has no translation for any of `refs`.
    pub text: &'a str,
    /// Localisation keys, the preferred one first.
    pub refs: Vec<&'a str>,
    pub appearance: &'a TextAppearance,
    pub icon_start: Option<&'a FloatingIcon>,
    pub icon_end: Option<&'a FloatingIcon>,
    pub markdown: &'a MarkdownOptions,
}

impl LabelContent<'_> {
    /// `text`, or a translation of it, split by style as the label asks.
    pub fn runs(&self, text: &str) -> Vec<Run> {
        if self.markdown.disabled {
            markdown::plain(text)
        } else {
            markdown::parse(text)
        }
    }
}

/// Text for assistive technology.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description<'a> {
    pub text: &'a str,
    /// Localisation keys, the preferred one first.
    pub refs: Vec<&'a str>,
}

impl<'a> Description<'a> {
    fn plain(text: &'a String) -> Self {
        let refs = Vec::new();
        Self { text, refs }
    }

    fn translated(text: &'a LocalizedText) -> Self {
        Self {
            text: &text.fallback,
            refs: keys(&text.refs, text.r#ref.as_ref()),
        }
    }
}

impl SceneState {
    /// The value of a property with overrides, for the view `node`. The first
    /// override that matches wins. One without a value stands for the default.
    pub fn overridden<'a, T>(
        &self,
        node: NodeId,
        overrides: &'a [Override<T>],
        default: Option<&'a T>,
    ) -> Option<&'a T> {
        let state = self.context(node);
        overrides
            .iter()
            .find(|it| applies(it.when_state_matches.as_ref(), state))
            .and_then(|it| it.value.as_ref())
            .or(default)
    }

    pub fn color(&self, color: &LayoutColor) -> Rgba {
        self.palette.resolve(color, &self.environment)
    }

    /// A colour from the `references` of the layout, by name.
    pub fn named_color(&self, name: &str) -> Option<Rgba> {
        self.palette.named(name, &self.environment)
    }

    pub fn border(&self, node: NodeId) -> Option<&Border> {
        let common = &self.view(node)?.common;
        self.overridden(node, &common.overrides.border, common.border.as_ref())
    }

    pub fn background_color(&self, node: NodeId) -> Option<Rgba> {
        let common = &self.view(node)?.common;
        let overrides = &common.overrides.background_color;
        self.overridden(node, overrides, common.background_color.as_ref())
            .map(|it| self.color(it))
    }

    pub fn shadow(&self, node: NodeId) -> Option<&Shadow> {
        let common = &self.view(node)?.common;
        self.overridden(node, &common.overrides.shadow, common.shadow.as_ref())
    }

    /// What can name a view for assistive technology, the preferred one first.
    /// The first that has any words counts. As on the web, a translated
    /// description goes before a plain one, except on a score.
    ///
    /// Overrides go before both. The Web SDK applies them only to a
    /// `stack_image_button` and the image of a stack, so other views keep a
    /// name there that no longer fits what they show.
    pub fn descriptions(&self, node: NodeId) -> Vec<Description<'_>> {
        let Some(view) = self.view(node) else {
            return Vec::new();
        };
        let common = &view.common;
        let overrides = &common.overrides;
        let changed = [
            self.overridden(node, &overrides.localized_content_description, None)
                .map(Description::translated),
            self.overridden(node, &overrides.content_description, None)
                .map(Description::plain),
        ];
        let own = [
            (common.localized_content_description.as_ref()).map(Description::translated),
            (common.content_description.as_ref()).map(Description::plain),
        ];
        let mut sources = [changed, own];
        if matches!(view.kind, ViewKind::Score(_)) {
            sources.iter_mut().for_each(|it| it.reverse());
        }
        sources.into_iter().flatten().flatten().collect()
    }

    /// `label` as part of the view `node`.
    pub fn label<'a>(&self, node: NodeId, label: &'a Label) -> LabelContent<'a> {
        let overrides = &label.overrides;
        let refs = self.overridden(node, &overrides.refs, Some(&label.refs));
        let r#ref = self.overridden(node, &overrides.r#ref, label.r#ref.as_ref());
        LabelContent {
            text: self
                .overridden(node, &overrides.text, Some(&label.text))
                .unwrap_or(&label.text),
            refs: keys(refs.unwrap_or(&label.refs), r#ref),
            appearance: self
                .overridden(
                    node,
                    &overrides.text_appearance,
                    Some(&label.text_appearance),
                )
                .unwrap_or(&label.text_appearance),
            icon_start: self.overridden(node, &overrides.icon_start, label.icon_start.as_ref()),
            icon_end: self.overridden(node, &overrides.icon_end, label.icon_end.as_ref()),
            markdown: &label.markdown,
        }
    }

    pub fn media_url<'a>(&'a self, node: NodeId, media: &'a Media) -> &'a str {
        self.url(node, &media.url, &media.url_selectors, &media.overrides)
    }

    /// The address of a background of the view `node`.
    pub fn background_url<'a>(&'a self, node: NodeId, media: &'a BackgroundMedia) -> &'a str {
        self.url(
            node,
            &media.url,
            &media.url_selectors,
            &media.view_overrides,
        )
    }

    fn url<'a>(
        &'a self,
        node: NodeId,
        url: &'a String,
        selectors: &'a Vec<UrlSelector>,
        overrides: &'a UrlOverrides,
    ) -> &'a str {
        let url = self
            .overridden(node, &overrides.url, Some(url))
            .unwrap_or(url);
        let selectors = self
            .overridden(node, &overrides.url_selectors, Some(selectors))
            .unwrap_or(selectors);
        resolve_url(url, selectors, &self.environment)
    }

    pub fn image_url<'a>(&self, image: &'a ImageUrl) -> &'a str {
        resolve_url(&image.url, &image.url_selectors, &self.environment)
    }

    /// The image of an `image_button`.
    pub fn button_image(&self, node: NodeId) -> Option<&ButtonImage> {
        let ViewKind::Button(button) = &self.view(node)?.kind else {
            return None;
        };
        let ButtonContent::Image { image, overrides } = &button.content else {
            return None;
        };
        self.overridden(node, &overrides.image, Some(image))
    }

    /// The layers of a `stack_image_view` or `stack_image_button`, the lowest
    /// one first.
    pub fn stack_items(&self, node: NodeId) -> &[StackItem] {
        let (items, overrides) = match self.view(node).map(|it| &it.kind) {
            Some(ViewKind::StackImageView(it)) => (&it.items, &it.overrides),
            Some(ViewKind::Button(it)) => match &it.content {
                ButtonContent::Stack { items, overrides } => (items, overrides),
                _ => return &[],
            },
            _ => return &[],
        };
        self.overridden(node, &overrides.items, Some(items))
            .map_or(&[], Vec::as_slice)
    }

    /// The icon of an `icon_view`, or the one at the end of a text input.
    pub fn icon(&self, node: NodeId) -> Option<&Icon> {
        match &self.view(node)?.kind {
            ViewKind::IconView(it) => self.overridden(node, &it.overrides.icon, Some(&it.icon)),
            ViewKind::TextInput(it) => {
                let own = it.icon_end.as_ref();
                let shown = self.overridden(node, &it.overrides.icon_end, own)?;
                Some(&shown.icon)
            }
            _ => None,
        }
    }

    pub fn grid_config(&self, node: NodeId) -> Option<&GridConfig> {
        let ViewKind::Grid(grid) = &self.view(node)?.kind else {
            return None;
        };
        self.overridden(node, &grid.overrides.config, Some(&grid.config))
    }

    /// The place and span of an item of a linear layout or grid.
    pub fn item_config(&self, node: NodeId, item: usize) -> ItemConfig {
        let item = match self.view(node).map(|it| &it.kind) {
            Some(ViewKind::LinearLayout(it)) => {
                it.items.get(item).map(|it| (&it.config, &it.overrides))
            }
            Some(ViewKind::Grid(it)) => it.items.get(item).map(|it| (&it.config, &it.overrides)),
            _ => None,
        };
        item.and_then(|(config, overrides)| {
            self.overridden(node, &overrides.config, Some(config))
                .copied()
        })
        .unwrap_or_default()
    }

    /// The order in which to draw the items of a linear layout or grid, or the
    /// options of a dropdown, as positions in the model's list.
    pub fn item_order(&self, node: NodeId) -> Vec<usize> {
        let (count, identifier, is_random) = match self.view(node).map(|it| &it.kind) {
            Some(ViewKind::LinearLayout(it)) => (
                it.items.len(),
                it.identifier.as_deref(),
                it.randomize_children,
            ),
            Some(ViewKind::Grid(it)) => (
                it.items.len(),
                Some(it.identifier.as_str()),
                it.randomize_children,
            ),
            Some(ViewKind::Dropdown(it)) => (
                it.options.len(),
                Some(it.identifier.as_str()).filter(|it| name::is_given(it)),
                it.randomize_options,
            ),
            _ => return Vec::new(),
        };
        let mut order = if is_random {
            shuffle::order(count, &self.seed, identifier)
        } else {
            (0..count).collect()
        };
        let place = |item: usize| match self.view(node).map(|it| &it.kind) {
            Some(ViewKind::Dropdown(it)) => it.options[item].order,
            _ => self.item_config(node, item).order,
        };
        order.sort_by(|left, right| {
            let (left, right) = (place(*left), place(*right));
            left.unwrap_or(0.0).total_cmp(&right.unwrap_or(0.0))
        });
        order
    }
}

fn keys<'a>(refs: &'a [String], r#ref: Option<&'a String>) -> Vec<&'a str> {
    refs.iter().chain(r#ref).map(String::as_str).collect()
}
