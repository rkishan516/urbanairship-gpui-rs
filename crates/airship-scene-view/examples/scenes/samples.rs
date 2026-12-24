//! Invented messages, written the way the server sends them.

use airship_layout::legacy::DisplayContent;
use airship_layout::model::AirshipLayout;
use serde_json::{Value, json};

pub struct Sample {
    pub name: &'static str,
    display_type: &'static str,
    display: fn() -> Value,
}

impl Sample {
    pub fn layout(&self) -> Option<AirshipLayout> {
        let content = DisplayContent::parse(self.display_type, (self.display)());
        content.ok()?.into_layout()
    }
}

const fn scene(name: &'static str, display: fn() -> Value) -> Sample {
    Sample {
        name,
        display_type: "layout",
        display,
    }
}

const fn older(name: &'static str, display_type: &'static str, display: fn() -> Value) -> Sample {
    Sample {
        name,
        display_type,
        display,
    }
}

pub const SAMPLES: &[Sample] = &[
    scene("Card", card),
    scene("Survey", survey),
    scene("Story", story),
    scene("Top banner", banner),
    scene("Feed (embedded)", feed),
    scene("Host view (embedded)", host_view),
    scene("Loads later", later),
    scene("Page and video", outside),
    older("Older banner", "banner", older_banner),
    older("Older modal", "modal", older_modal),
    older("Older full screen", "fullscreen", older_modal),
    older("HTML (refused)", "html", html),
];

fn merged(mut base: Value, extra: Value) -> Value {
    if let (Value::Object(base), Value::Object(extra)) = (&mut base, extra) {
        base.extend(extra);
    }
    base
}

fn color(light: &str, dark: &str) -> Value {
    json!({
        "default": { "type": "hex", "hex": light, "alpha": 1 },
        "selectors": [{ "dark_mode": true, "color": { "type": "hex", "hex": dark, "alpha": 1 } }],
    })
}

fn ink() -> Value {
    color("#0F172A", "#F1F5F9")
}

fn paper() -> Value {
    color("#FFFFFF", "#1E293B")
}

fn accent() -> Value {
    color("#1D4ED8", "#93C5FD")
}

fn shade() -> Value {
    json!({ "default": { "type": "hex", "hex": "#000000", "alpha": 0.5 } })
}

fn text(words: &str, size: u32, extra: Value) -> Value {
    let look = json!({
        "font_size": size, "color": ink(), "alignment": "start",
        "font_families": ["sans-serif"],
    });
    json!({ "type": "label", "text": words, "text_appearance": merged(look, extra) })
}

fn title(words: &str) -> Value {
    let bold = text(words, 22, json!({ "styles": ["bold"] }));
    merged(
        bold,
        json!({ "accessibility_role": { "type": "heading", "level": 1 } }),
    )
}

fn button(identifier: &str, words: &str, click: &str) -> Value {
    let words = json!({
        "type": "label", "text": words, "text_appearance": {
            "font_size": 15, "color": color("#FFFFFF", "#0F172A"), "alignment": "center",
            "styles": ["bold"],
        },
    });
    json!({
        "type": "label_button", "identifier": identifier, "label": words,
        "button_click": [click], "background_color": accent(), "border": { "radius": 10 },
    })
}

fn icon_button(identifier: &str, icon: &str, words: &str, click: &str) -> Value {
    json!({
        "type": "image_button", "identifier": identifier, "content_description": words,
        "button_click": [click],
        "image": { "type": "icon", "icon": icon, "color": ink(), "scale": 0.4 },
    })
}

fn item(width: Value, height: Value, view: Value) -> Value {
    json!({
        "size": { "width": width, "height": height }, "view": view,
        "margin": { "top": 6, "bottom": 6, "start": 20, "end": 20 },
    })
}

fn wide(view: Value) -> Value {
    item(json!("100%"), json!("auto"), view)
}

fn list(direction: &str, items: Vec<Value>) -> Value {
    json!({ "type": "linear_layout", "direction": direction, "items": items })
}

fn picture(url: &str, words: &str) -> Value {
    json!({
        "type": "media", "media_type": "image", "media_fit": "center_crop", "url": url,
        "content_description": words,
    })
}

fn document(presentation: Value, view: Value) -> Value {
    json!({ "layout": { "version": 1, "presentation": presentation, "view": view } })
}

fn modal(width: u32, height: Value, view: Value) -> Value {
    document(
        json!({
            "type": "modal", "dismiss_on_touch_outside": true,
            "default_placement": {
                "size": { "width": width, "height": height, "max_width": "90%", "max_height": "90%" },
                "shade_color": shade(), "background_color": paper(), "border": { "radius": 20 },
                "shadow": { "default": { "box_shadow": {
                    "color": shade(), "blur_radius": 30, "offset_y": 10,
                } } },
            },
        }),
        view,
    )
}

fn embedded(height: Value, view: Value) -> Value {
    document(
        json!({
            "type": "embedded", "embedded_id": "home", "default_placement": {
                "size": { "width": "100%", "height": height }, "background_color": paper(),
                "border": { "radius": 16 },
            },
        }),
        view,
    )
}

fn card() -> Value {
    let photo = picture("sample:hills", "Hills in the morning");
    let close = json!({
        "position": { "horizontal": "end", "vertical": "top" },
        "size": { "width": 48, "height": 48 },
        "view": icon_button("close", "close", "Close", "cancel"),
    });
    let words = "Walk the **ridge path** before the crowds. ==Free== for members, \
        ~~12~~ 8 for guests. [What to bring](https://example.com/bring)";
    let content = list(
        "vertical",
        vec![
            json!({ "size": { "width": "100%", "height": 170 }, "view": photo }),
            wide(title("Early hikes are back")),
            wide(text(words, 15, json!({}))),
            item(
                json!("100%"),
                json!(46),
                button("book", "Book a place", "dismiss"),
            ),
        ],
    );
    let content = json!({
        "position": { "horizontal": "center", "vertical": "center" },
        "size": { "width": "100%", "height": "auto" }, "view": content,
    });
    modal(
        420,
        json!("auto"),
        json!({ "type": "container", "items": [content, close] }),
    )
}

fn field(identifier: &str, kind: &str, words: &str, extra: Value) -> Value {
    let input = json!({
        "type": "text_input", "identifier": identifier, "input_type": kind,
        "place_holder": words, "content_description": words, "border": {
            "radius": 8, "stroke_width": 1, "stroke_color": color("#94A3B8", "#64748B"),
        },
        "text_appearance": { "font_size": 15, "color": ink(), "alignment": "start" },
    });
    merged(input, extra)
}

fn check() -> Value {
    let shape = |fill: Value| {
        json!({
            "type": "rectangle", "color": fill, "aspect_ratio": 1, "scale": 0.8,
            "border": { "radius": 5, "stroke_width": 2, "stroke_color": accent() },
        })
    };
    json!({
        "type": "checkbox", "bindings": {
            "selected": {
                "shapes": [shape(accent())],
                "icon": { "icon": "checkmark", "color": paper(), "scale": 0.5 },
            },
            "unselected": { "shapes": [shape(paper())] },
        },
    })
}

fn choice(width: u32, control: Value, words: &str) -> Value {
    let control = json!({ "size": { "width": width, "height": 28 }, "view": control });
    let words = json!({
        "size": { "width": "100%", "height": "auto" }, "margin": { "start": 10 },
        "view": text(words, 15, json!({})),
    });
    list("horizontal", vec![control, words])
}

fn survey() -> Value {
    let days = ["Saturday", "Sunday", "Any weekday"]
        .into_iter()
        .map(|day| {
            let control = json!({
                "type": "checkbox", "reporting_value": day, "style": check(),
                "content_description": day,
            });
            wide(choice(28, control, day))
        });
    let days = json!({
        "type": "checkbox_controller", "identifier": "days", "content_description": "Days",
        "required": true, "min_selection": 1, "view": list("vertical", days.collect()),
    });
    let number = |fill: Value, ink: Value| {
        json!({
            "shapes": [{
                "type": "ellipse", "color": fill, "aspect_ratio": 1,
                "border": { "stroke_width": 1, "stroke_color": accent() },
            }],
            "text_appearance": { "font_size": 13, "color": ink, "alignment": "center" },
        })
    };
    let score = json!({
        "type": "score", "identifier": "score", "required": true,
        "content_description": "How likely are you to come back?",
        "style": {
            "type": "number_range", "start": 0, "end": 10, "spacing": 4, "bindings": {
                "selected": number(accent(), paper()), "unselected": number(paper(), ink()),
            },
        },
    });
    let news = json!({
        "type": "toggle", "identifier": "news", "content_description": "Send me news",
        "style": { "type": "switch", "toggle_colors": {
            "on": accent(), "off": color("#94A3B8", "#475569"),
        } },
    });
    let phone = json!({ "locales": [
        { "country_code": "US", "prefix": "+1" }, { "country_code": "FR", "prefix": "+33" },
        { "country_code": "IN", "prefix": "+91" },
    ] });
    let small = |words: &str| wide(text(words, 13, json!({ "styles": ["bold"] })));
    let send = merged(
        button("send", "Send", "form_submit"),
        json!({ "button_click": ["form_submit", "dismiss"], "enabled": ["form_validation"] }),
    );
    let fields = list(
        "vertical",
        vec![
            wide(title("Tell us about your visit")),
            wide(field(
                "name",
                "text",
                "Your name",
                json!({ "required": true }),
            )),
            wide(field("mail", "email", "Email", json!({}))),
            wide(field("phone", "sms", "Phone", phone)),
            wide(field(
                "words",
                "text_multiline",
                "Anything else?",
                json!({}),
            )),
            small("Which days suit you?"),
            json!({ "size": { "width": "100%", "height": "auto" }, "view": days }),
            small("How likely are you to come back?"),
            item(json!("100%"), json!(40), score),
            wide(choice(52, news, "Send me news")),
        ],
    );
    let view = list(
        "vertical",
        vec![
            json!({
                "size": { "width": "100%", "height": "100%" },
                "view": { "type": "scroll_layout", "direction": "vertical", "view": fields },
            }),
            item(json!("100%"), json!(46), send),
        ],
    );
    let form = json!({
        "type": "form_controller", "identifier": "visit", "submit": "submit_event", "view": view,
    });
    modal(480, json!(600), form)
}

fn page(name: &str, photo: &str, words: &str) -> Value {
    let photo = json!({
        "position": { "horizontal": "center", "vertical": "center" },
        "size": { "width": "100%", "height": "100%" }, "view": picture(photo, words),
    });
    let words = json!({
        "position": { "horizontal": "center", "vertical": "bottom" },
        "size": { "width": "100%", "height": "auto" }, "margin": { "bottom": 40, "start": 20, "end": 20 },
        "view": text(words, 22, json!({ "color": color("#FFFFFF", "#FFFFFF"), "styles": ["bold"] })),
    });
    json!({
        "identifier": name, "view": { "type": "container", "items": [photo, words] },
    })
}

fn pages() -> Vec<Value> {
    vec![
        page("hills", "sample:hills", "The ridge at six"),
        page("sea", "sample:sea", "The bay at noon"),
        page("night", "sample:night", "The hut at night"),
    ]
}

fn story() -> Value {
    let timed = pages().into_iter().map(|page| {
        let next = json!([{
            "identifier": "next", "delay": 4, "behaviors": ["pager_next_or_dismiss"],
        }]);
        merged(page, json!({ "automated_actions": next }))
    });
    let tap = |place: &str, behavior: &str| {
        json!({
            "type": "tap", "identifier": place, "location": place,
            "behavior": { "behaviors": [behavior] },
        })
    };
    let pager = json!({
        "type": "pager", "disable_swipe": true, "items": timed.collect::<Vec<_>>(),
        "gestures": [
            tap("start", "pager_previous"), tap("end", "pager_next"),
            {
                "type": "hold", "identifier": "hold",
                "press_behavior": { "behaviors": ["pager_pause"] },
                "release_behavior": { "behaviors": ["pager_resume"] },
            },
            {
                "type": "swipe", "identifier": "down", "direction": "down",
                "behavior": { "behaviors": ["dismiss"] },
            },
        ],
    });
    let progress = json!({
        "type": "story_indicator", "source": { "type": "pager" }, "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal", "spacing": 6,
            "progress_color": paper(), "track_color": shade(),
        },
    });
    let over = |place: &str, height: Value, view: Value| {
        json!({
            "position": { "horizontal": "center", "vertical": place },
            "size": { "width": "100%", "height": height }, "view": view,
        })
    };
    let progress = merged(
        over("top", json!(4), progress),
        json!({ "margin": { "top": 14, "start": 16, "end": 16 } }),
    );
    let close = json!({
        "position": { "horizontal": "end", "vertical": "top" }, "margin": { "top": 20 },
        "size": { "width": 48, "height": 48 },
        "view": icon_button("close", "close", "Close", "cancel"),
    });
    let items = json!([over("center", json!("100%"), pager), progress, close]);
    let view = json!({
        "type": "pager_controller", "identifier": "story",
        "view": { "type": "container", "items": items },
    });
    modal(380, json!(620), view)
}

fn banner() -> Value {
    let heart = json!({ "type": "icon", "icon": "heart_fill", "color": accent(), "scale": 0.8 });
    let heart = json!({
        "size": { "width": 28, "height": 28 }, "margin": { "start": 20 },
        "view": {
            "type": "image_button", "identifier": "heart", "image": heart,
            "content_description": "Favourite", "button_click": ["dismiss"],
        },
    });
    let words = wide(text("The bus leaves in **ten minutes**.", 15, json!({})));
    let close = json!({
        "size": { "width": 48, "height": 48 },
        "view": icon_button("close", "close", "Close", "cancel"),
    });
    document(
        json!({
            "type": "banner", "duration_seconds": 8, "default_placement": {
                "size": { "width": 440, "height": "auto", "max_width": "95%" },
                "position": { "horizontal": "center", "vertical": "top" },
                "margin": { "top": 16 }, "background_color": paper(), "border": { "radius": 14 },
                "shadow": { "default": { "box_shadow": { "color": shade(), "blur_radius": 20 } } },
            },
        }),
        list("horizontal", vec![heart, words, close]),
    )
}

fn feed() -> Value {
    let pager = json!({ "type": "pager", "items": pages() });
    let dot =
        |fill: Value| json!({ "shapes": [{ "type": "ellipse", "color": fill, "scale": 0.8 }] });
    let dots = json!({
        "type": "pager_indicator", "spacing": 6, "bindings": {
            "selected": dot(accent()), "unselected": dot(color("#CBD5E1", "#475569")),
        },
    });
    let turn = |identifier: &str, icon: &str, words: &str, behavior: &str| {
        merged(
            icon_button(identifier, icon, words, behavior),
            json!({ "enabled": [behavior] }),
        )
    };
    let part = |width: Value, view: Value| json!({ "size": { "width": width, "height": 36 }, "view": view });
    let controls = list(
        "horizontal",
        vec![
            part(
                json!(48),
                turn("back", "chevron_backward", "Back", "pager_previous"),
            ),
            part(json!("100%"), dots),
            part(
                json!(48),
                turn("next", "chevron_forward", "Next", "pager_next"),
            ),
        ],
    );
    let view = list(
        "vertical",
        vec![
            json!({ "size": { "width": "100%", "height": "100%" }, "view": pager }),
            json!({ "size": { "width": "100%", "height": 40 }, "view": controls }),
        ],
    );
    embedded(
        json!("100%"),
        json!({ "type": "pager_controller", "identifier": "feed", "view": view }),
    )
}

fn host_view() -> Value {
    let gauge = json!({ "type": "custom_view", "name": "gauge", "properties": { "percent": 65 } });
    let view = list(
        "vertical",
        vec![
            wide(title("Your week")),
            item(json!("100%"), json!(60), gauge),
            wide(text("The bar above is drawn by the app.", 14, json!({}))),
        ],
    );
    embedded(json!("auto"), view)
}

fn later() -> Value {
    let status = |is: &str| {
        json!({ "visibility": { "default": false, "invert_when_state_matches": {
            "scope": ["$asyncView", "current"], "key": "status", "value": { "equals": is },
        } } })
    };
    let placeholder = list(
        "vertical",
        vec![
            wide(merged(
                text("One moment...", 16, json!({})),
                status("loading"),
            )),
            wide(merged(
                text("That did not work.", 16, json!({})),
                status("error"),
            )),
            merged(
                item(
                    json!("100%"),
                    json!(46),
                    button("again", "Try again", "async_view_retry"),
                ),
                json!({}),
            ),
        ],
    );
    let view = json!({
        "type": "async_view_controller", "identifier": "later", "placeholder": placeholder,
        "request": { "type": "content", "url": "sample:later" }, "retry": { "max_retries": 0 },
    });
    modal(380, json!(180), view)
}

/// What the example's host answers for `sample:later`, the second time.
pub fn loaded() -> Value {
    list(
        "vertical",
        vec![
            wide(title("Here it is")),
            wide(text("This part came after the rest.", 15, json!({}))),
            item(json!("100%"), json!(46), button("fine", "Fine", "dismiss")),
        ],
    )
}

fn outside() -> Value {
    let video = json!({
        "type": "media", "media_type": "youtube", "media_fit": "center_inside",
        "url": "https://www.youtube.com/embed/sample", "content_description": "The trail in a minute",
    });
    let page = json!({ "type": "web_view", "url": "https://example.com/map" });
    let view = list(
        "vertical",
        vec![
            wide(title("More about the trail")),
            item(json!("100%"), json!(180), video),
            item(json!("100%"), json!(120), page),
            item(json!("100%"), json!(46), button("done", "Done", "dismiss")),
        ],
    );
    modal(460, json!("auto"), view)
}

fn older_banner() -> Value {
    json!({
        "heading": { "text": "Boots are half price", "style": ["bold"], "size": 17 },
        "body": { "text": "Until Sunday, in every shop." },
        "media": { "url": "sample:sea", "type": "image", "description": "The bay" },
        "placement": "bottom", "border_radius": 12, "duration": 30,
        "actions": { "open_external_url_action": "https://example.com/boots" },
    })
}

fn older_modal() -> Value {
    json!({
        "heading": { "text": "A new season", "style": ["bold"], "size": 22, "alignment": "center" },
        "body": { "text": "Winter routes open on Monday.", "alignment": "center" },
        "media": { "url": "sample:night", "type": "image", "description": "The hut" },
        "border_radius": 16, "button_layout": "separate",
        "buttons": [
            {
                "id": "no", "label": { "text": "Not now" }, "behavior": "cancel",
                "border_color": "#1D4ED8", "border_radius": 8,
            },
            {
                "id": "yes", "label": { "text": "See routes", "color": "#FFFFFF" },
                "background_color": "#1D4ED8", "border_radius": 8,
            },
        ],
        "footer": { "id": "terms", "label": { "text": "Terms", "style": ["underline"] } },
    })
}

fn html() -> Value {
    json!({ "url": "https://example.com/message" })
}
