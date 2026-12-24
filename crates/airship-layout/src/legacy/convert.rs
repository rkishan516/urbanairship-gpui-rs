//! Builds the scenes. The measures follow the default themes of the Airship
//! Android SDK (Apache-2.0).

use serde_json::{Map, Value, json};

use super::content::{
    Alignment, Banner, BannerEdge, BannerTemplate, ButtonBehavior, ButtonInfo, ButtonLayout, Card,
    CardTemplate, DisplayContent, Fullscreen, Html, MediaInfo, Modal, TextInfo,
};
use crate::model::{AirshipLayout, LegacyBehavior, MediaType, Rgba, TextAppearance, TextStyle};

const BANNER_MAX_WIDTH: f64 = 480.0;
const BANNER_SPACING: f64 = 16.0;
const BANNER_MEDIA_WIDTH: f64 = 120.0;
const NUB_OPACITY: f32 = 0.42;

const CARD_MAX_WIDTH: f64 = 420.0;
const CARD_MAX_HEIGHT: f64 = 720.0;
const CARD_SPACING: f64 = 24.0;
const CARD_SIDE: f64 = 24.0;
/// Also leaves room for the close button.
const CARD_TOP: f64 = 48.0;
const CARD_BOTTOM: f64 = 48.0;
const SHADE_OPACITY: f32 = 0.33;

const BUTTON_GAP: f64 = 16.0;
const BUTTON_PADDING: f64 = 12.0;
const BUTTON_BORDER: f64 = 2.0;

const CLOSE_BUTTON_SIZE: f64 = 48.0;
const CLOSE_ICON_SCALE: f64 = 0.25;
const CLOSE_PLATE_SIZE: f64 = 28.0;
const CLOSE_PLATE_OPACITY: f32 = 0.7;

const VIDEO_SHAPE: f64 = 16.0 / 9.0;

impl DisplayContent {
    /// The scene that looks like the message. `None` for a custom one.
    pub fn into_layout(self) -> Option<AirshipLayout> {
        let mut legacy = LegacyBehavior::default();
        let document = match self {
            Self::Layout(layout) => return Some(layout),
            Self::Custom(_) => return None,
            Self::Banner(it) => {
                let document = banner(&it);
                legacy.tap_actions = Some(it.actions).filter(|it| !it.is_empty());
                document
            }
            Self::Modal(it) => modal(&it),
            Self::Fullscreen(it) => fullscreen(&it),
            Self::Html(it) => html(&it),
        };
        let layout = AirshipLayout::from_value(document).ok()?;
        Some(AirshipLayout {
            legacy: Some(legacy),
            ..layout
        })
    }
}

fn banner(it: &Banner) -> Value {
    let background = it.background_color.unwrap_or(Rgba::WHITE);
    let nub_color = it
        .dismiss_button_color
        .unwrap_or(Rgba::BLACK.with_opacity(NUB_OPACITY));

    let texts = texts(it.heading.as_ref(), it.body.as_ref())
        .into_iter()
        .map(|view| json!({ "size": size("100%", "auto"), "view": view }))
        .collect();
    let texts = json!({
        "size": size("100%", "auto"),
        "view": linear("vertical", BANNER_SPACING, texts),
    });
    let media = it.media.as_ref().map(|media| {
        json!({
            "size": media_size(json!(BANNER_MEDIA_WIDTH), media),
            "view": media_view(media),
        })
    });
    let columns: Vec<Value> = match it.template {
        BannerTemplate::MediaLeft => media.into_iter().chain([texts]).collect(),
        BannerTemplate::MediaRight => [texts].into_iter().chain(media).collect(),
    };

    let mut message = vec![json!({
        "size": size("100%", "auto"),
        "margin": sides(BANNER_SPACING),
        "view": linear("horizontal", BANNER_SPACING, columns),
    })];
    message.extend(buttons(&it.buttons, it.button_layout).map(|view| {
        json!({
            "size": size("100%", "auto"),
            "margin": { "top": BANNER_SPACING, "start": BANNER_SPACING, "end": BANNER_SPACING },
            "view": view,
        })
    }));
    let nub = json!({
        "size": { "width": 36, "height": 4 },
        "margin": { "top": BANNER_SPACING, "bottom": BANNER_SPACING },
        "position": { "horizontal": "center", "vertical": "center" },
        "view": {
            "type": "empty_view",
            "background_color": color(nub_color),
            "border": { "radius": 2 },
        },
    });
    let space = json!({
        "size": { "width": "100%", "height": BANNER_SPACING },
        "view": { "type": "empty_view" },
    });
    // The nub is on the side that faces the rest of the window.
    let (vertical, first, last) = match it.placement {
        BannerEdge::Top => ("top", space, nub),
        BannerEdge::Bottom => ("bottom", nub, space),
    };
    message.insert(0, first);
    message.push(last);

    json!({
        "version": 1,
        "presentation": {
            "type": "banner",
            "duration_seconds": it.duration.unwrap_or(Banner::DEFAULT_DURATION),
            "default_placement": {
                "size": { "width": "100%", "max_width": BANNER_MAX_WIDTH, "height": "auto" },
                "position": { "horizontal": "center", "vertical": vertical },
                "margin": sides(CARD_SIDE),
                "background_color": color(background),
                "border": { "radius": it.border_radius },
                "shadow": { "selectors": [{ "shadow": { "box_shadow": {
                    "color": color(Rgba::BLACK.with_opacity(SHADE_OPACITY)),
                    "blur_radius": 5,
                } } }] },
            },
        },
        "view": linear("vertical", 0.0, message),
    })
}

fn modal(it: &Modal) -> Value {
    let card = &it.card;
    let mut parts = vec![json!({
        "size": size("100%", "auto"),
        "view": scroll(card_content(card)),
    })];
    parts.extend(card_buttons(card));
    let view = with_close_button(
        linear("vertical", CARD_SPACING, parts),
        size("100%", "auto"),
        CARD_BOTTOM,
        close_button(card.dismiss_button_color, card.media.is_some()),
    );
    let background = card.background_color.unwrap_or(Rgba::WHITE);
    let placement = card_placement(size("100%", "auto"), background, it.border_radius);
    modal_document(
        placement,
        it.allow_fullscreen_display.then_some(background),
        view,
    )
}

fn fullscreen(Fullscreen { card }: &Fullscreen) -> Value {
    let mut parts = card_content(card);
    parts.extend(card_buttons(card));
    if let Some(last) = parts.last_mut() {
        last["margin"]["bottom"] = CARD_BOTTOM.into();
    }
    let view = with_close_button(
        scroll(parts),
        size("100%", "100%"),
        0.0,
        close_button(card.dismiss_button_color, card.media.is_some()),
    );
    let background = card.background_color.unwrap_or(Rgba::WHITE);
    modal_document(filling_placement(background), None, view)
}

fn html(it: &Html) -> Value {
    let view = with_close_button(
        json!({ "type": "web_view", "url": it.url }),
        size("100%", "100%"),
        0.0,
        close_button(it.dismiss_button_color, true),
    );
    let background = it.background_color.unwrap_or(Rgba::WHITE);
    if it.force_fullscreen_display {
        return modal_document(filling_placement(background), None, view);
    }
    let positive = |length: Option<f64>| length.filter(|it| *it > 0.0);
    let (width, height) = (positive(it.width), positive(it.height));
    let box_size = match (width, height) {
        (Some(width), Some(height)) if it.aspect_lock => json!({
            "width": "100%",
            "max_width": width.min(CARD_MAX_WIDTH),
            "height": "auto",
            "max_height": height.min(CARD_MAX_HEIGHT),
            "aspect_ratio": width / height,
        }),
        _ => json!({
            "width": "100%",
            "max_width": width.unwrap_or(CARD_MAX_WIDTH).min(CARD_MAX_WIDTH),
            "height": "100%",
            "max_height": height.unwrap_or(CARD_MAX_HEIGHT).min(CARD_MAX_HEIGHT),
        }),
    };
    modal_document(
        card_placement(box_size, background, it.border_radius),
        it.allow_fullscreen_display.then_some(background),
        view,
    )
}

/// A modal that fills a small window when `filling` gives it a colour.
fn modal_document(placement: Value, filling: Option<Rgba>, view: Value) -> Value {
    let selectors: Vec<Value> = filling
        .into_iter()
        .map(|it| json!({ "window_size": "small", "placement": filling_placement(it) }))
        .collect();
    json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": placement,
            "placement_selectors": selectors,
        },
        "view": view,
    })
}

fn card_placement(mut size: Value, background: Rgba, border_radius: f64) -> Value {
    for (limit, value) in [
        ("max_width", CARD_MAX_WIDTH),
        ("max_height", CARD_MAX_HEIGHT),
    ] {
        if size.get(limit).is_none() {
            size[limit] = value.into();
        }
    }
    json!({
        "size": size,
        "margin": { "top": 48, "bottom": 48, "start": CARD_SIDE, "end": CARD_SIDE },
        "shade_color": color(Rgba::BLACK.with_opacity(SHADE_OPACITY)),
        "background_color": color(background),
        "border": { "radius": border_radius },
    })
}

fn filling_placement(background: Rgba) -> Value {
    json!({
        "size": size("100%", "100%"),
        "background_color": color(background),
    })
}

/// Heading, media and body as items of a vertical layout.
fn card_content(card: &Card) -> Vec<Value> {
    let text = |info: Option<&TextInfo>, is_heading| {
        info.map(|it| {
            json!({
                "size": size("100%", "auto"),
                "margin": sides(CARD_SIDE),
                "view": text_view(it, is_heading),
            })
        })
    };
    let heading = text(card.heading.as_ref(), true);
    let body = text(card.body.as_ref(), false);
    let media = card.media.as_ref().map(|it| {
        json!({
            "size": media_size(json!("100%"), it),
            "margin": {},
            "view": media_view(it),
        })
    });
    let has_media = media.is_some();
    let order = match card.template {
        CardTemplate::HeaderMediaBody => [heading, media, body],
        CardTemplate::MediaHeaderBody => [media, heading, body],
        CardTemplate::HeaderBodyMedia => [heading, body, media],
    };
    let mut items: Vec<Value> = order.into_iter().flatten().collect();
    let starts_with_media = has_media
        && items
            .first()
            .is_some_and(|it| it["view"]["type"] == "media");
    if let Some(first) = items.first_mut().filter(|_| !starts_with_media) {
        first["margin"]["top"] = CARD_TOP.into();
    }
    items
}

fn card_buttons(card: &Card) -> impl Iterator<Item = Value> {
    let footer = card.footer.as_ref().map(|it| button(it, Corners::All));
    buttons(&card.buttons, card.button_layout)
        .into_iter()
        .chain(footer)
        .map(|view| {
            json!({
                "size": size("100%", "auto"),
                "margin": sides(CARD_SIDE),
                "view": view,
            })
        })
}

fn with_close_button(view: Value, size: Value, bottom: f64, close_button: Vec<Value>) -> Value {
    let mut items = vec![json!({
        "size": size,
        "position": { "horizontal": "center", "vertical": "top" },
        "margin": { "bottom": bottom },
        "view": view,
    })];
    items.extend(close_button);
    json!({ "type": "container", "items": items })
}

/// Over a picture or a web page the icon gets a plate, because it can have the
/// colour of what is behind it.
fn close_button(icon: Option<Rgba>, is_over_picture: bool) -> Vec<Value> {
    let icon = icon.unwrap_or(Rgba::BLACK);
    let corner = json!({ "horizontal": "end", "vertical": "top" });
    // Not a button, because the report has to say that the user closed the
    // message, not which button did.
    let button = json!({
        "size": { "width": CLOSE_BUTTON_SIZE, "height": CLOSE_BUTTON_SIZE },
        "position": corner,
        "view": {
            "type": "icon_view",
            "event_handlers": [{ "type": "tap", "outcomes": [{ "type": "dismiss" }] }],
            "localized_content_description": { "ref": "ua_dismiss", "fallback": "Dismiss" },
            "icon": {
                "type": "icon",
                "icon": "close",
                "scale": CLOSE_ICON_SCALE,
                "color": color(icon),
            },
        },
    });
    if !is_over_picture {
        return vec![button];
    }
    let plate = if is_light(icon) {
        Rgba::BLACK
    } else {
        Rgba::WHITE
    };
    let inset = (CLOSE_BUTTON_SIZE - CLOSE_PLATE_SIZE) / 2.0;
    let plate = json!({
        "size": { "width": CLOSE_PLATE_SIZE, "height": CLOSE_PLATE_SIZE },
        "position": corner,
        "margin": { "top": inset, "end": inset },
        "view": {
            "type": "empty_view",
            "background_color": color(plate.with_opacity(CLOSE_PLATE_OPACITY)),
            "border": { "radius": CLOSE_PLATE_SIZE / 2.0 },
        },
    });
    vec![plate, button]
}

fn is_light(color: Rgba) -> bool {
    let [red, green, blue] = [color.red, color.green, color.blue].map(f32::from);
    0.299 * red + 0.587 * green + 0.114 * blue > 127.5
}

#[derive(Clone, Copy)]
enum Corners {
    All,
    Leading,
    Trailing,
    None,
}

fn buttons(buttons: &[ButtonInfo], layout: ButtonLayout) -> Option<Value> {
    if buttons.is_empty() {
        return None;
    }
    let last = buttons.len() - 1;
    let items = buttons
        .iter()
        .enumerate()
        .map(|(index, it)| {
            let corners = match layout {
                ButtonLayout::Joined if last > 0 => match index {
                    0 => Corners::Leading,
                    _ if index == last => Corners::Trailing,
                    _ => Corners::None,
                },
                _ => Corners::All,
            };
            json!({ "size": size("100%", "auto"), "view": button(it, corners) })
        })
        .collect();
    Some(match layout {
        ButtonLayout::Stacked => linear("vertical", CARD_SPACING, items),
        ButtonLayout::Joined => linear("horizontal", 0.0, items),
        ButtonLayout::Separate => linear("horizontal", BUTTON_GAP, items),
    })
}

fn button(it: &ButtonInfo, corners: Corners) -> Value {
    let on = |is_round| if is_round { it.border_radius } else { 0.0 };
    let leading = on(matches!(corners, Corners::All | Corners::Leading));
    let trailing = on(matches!(corners, Corners::All | Corners::Trailing));
    let mut border = json!({ "corner_radius": {
        "top_left": leading,
        "bottom_left": leading,
        "top_right": trailing,
        "bottom_right": trailing,
    } });
    if let Some(stroke) = it.border_color {
        border["stroke_width"] = BUTTON_BORDER.into();
        border["stroke_color"] = color(stroke);
    }
    let mut label = it.label.clone();
    label.alignment.get_or_insert(Alignment::Center);
    let mut view = json!({
        "type": "button_layout",
        "identifier": it.identifier,
        "button_click": [match it.behavior {
            ButtonBehavior::Dismiss => "dismiss",
            ButtonBehavior::Cancel => "cancel",
        }],
        "actions": it.actions,
        "accessibility_role": { "type": "button" },
        "content_description": it.label.text,
        "border": border,
        "view": {
            "type": "container",
            "items": [{
                "size": size("100%", "auto"),
                "position": { "horizontal": "center", "vertical": "center" },
                "margin": {
                    "top": BUTTON_PADDING,
                    "bottom": BUTTON_PADDING,
                    "start": BUTTON_PADDING,
                    "end": BUTTON_PADDING,
                },
                "view": text_view(&label, false),
            }],
        },
    });
    if let Some(background) = it.background_color {
        view["background_color"] = color(background);
    }
    view
}

fn texts(heading: Option<&TextInfo>, body: Option<&TextInfo>) -> Vec<Value> {
    let heading = heading.map(|it| text_view(it, true));
    heading
        .into_iter()
        .chain(body.map(|it| text_view(it, false)))
        .collect()
}

fn text_view(it: &TextInfo, is_heading: bool) -> Value {
    let styles: Vec<&str> = it
        .styles
        .iter()
        .map(|style| match style {
            TextStyle::Bold => "bold",
            TextStyle::Italic => "italic",
            TextStyle::Underlined => "underlined",
        })
        .collect();
    let alignment = match it.alignment {
        Some(Alignment::Center) => "center",
        Some(Alignment::Right) => "end",
        Some(Alignment::Left) | None => "start",
    };
    let mut view = json!({
        "type": "label",
        "text": it.text,
        "text_appearance": {
            "color": color(it.color.unwrap_or(Rgba::BLACK)),
            "font_size": it.size.unwrap_or(TextAppearance::DEFAULT_FONT_SIZE),
            "alignment": alignment,
            "styles": styles,
            "font_families": it.font_families,
        },
        // Older than markdown support, so an asterisk is an asterisk.
        "markdown": { "disabled": true },
    });
    if is_heading {
        view["accessibility_role"] = json!({ "type": "heading", "level": 1 });
    }
    view
}

fn media_view(it: &MediaInfo) -> Value {
    let kind = match it.media_type {
        MediaType::Image => "image",
        MediaType::Video => "video",
        MediaType::Youtube => "youtube",
        MediaType::Vimeo => "vimeo",
    };
    json!({
        "type": "media",
        "url": it.url,
        "media_type": kind,
        "media_fit": "center_inside",
        "content_description": it.description,
        "video": { "show_controls": true, "autoplay": false, "muted": false, "loop": false },
    })
}

/// An image has its own height, a video gets the usual shape.
fn media_size(width: Value, it: &MediaInfo) -> Value {
    let mut size = json!({ "width": width, "height": "auto" });
    if it.media_type != MediaType::Image {
        size["aspect_ratio"] = VIDEO_SHAPE.into();
    }
    size
}

fn linear(direction: &str, spacing: f64, items: Vec<Value>) -> Value {
    json!({
        "type": "linear_layout",
        "direction": direction,
        "spacing": spacing,
        "items": items,
    })
}

fn scroll(items: Vec<Value>) -> Value {
    json!({
        "type": "scroll_layout",
        "direction": "vertical",
        "view": linear("vertical", CARD_SPACING, items),
    })
}

fn size(width: &str, height: &str) -> Value {
    json!({ "width": width, "height": height })
}

fn sides(margin: f64) -> Map<String, Value> {
    ["start", "end"]
        .into_iter()
        .map(|side| (side.to_owned(), margin.into()))
        .collect()
}

fn color(it: Rgba) -> Value {
    json!({ "default": {
        "type": "hex",
        "hex": format!("#{:02X}{:02X}{:02X}", it.red, it.green, it.blue),
        "alpha": it.alpha,
    } })
}
