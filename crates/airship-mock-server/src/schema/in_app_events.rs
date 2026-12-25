//! Analytics events reported by in-app messages and scenes.

use super::{
    Fields, Report, any_object, anything, array, boolean, count, dictionary, epoch_seconds,
    filled_array, literal_true, number, object, one_of, text,
};
use serde_json::Value;

const PERMISSIONS: &[&str] = &[
    "display_notifications",
    "location",
    "app_tracking_transparency",
    "camera",
    "microphone",
    "bluetooth",
    "photo_library",
    "contacts",
];
const PERMISSION_STATUSES: &[&str] = &["granted", "denied", "not_determined", "not_supported"];

/// Checks the members specific to `kind`. False when it is not an in-app event at all.
pub fn in_app_event(kind: &str, f: &mut Fields) -> bool {
    match kind {
        "in_app_display" => {}
        "in_app_resolution" => f.required("resolution", resolution),
        "in_app_button_tap" => {
            f.required("button_identifier", text);
            f.optional("reporting_metadata", anything);
        }
        "in_app_form_display" => {
            f.required("form_identifier", text);
            // The layout's own word, passed on as it stands. A layout may leave it out.
            f.optional("form_response_type", text);
            f.required("form_type", one_of(&["form", "nps"]));
        }
        "in_app_form_result" => f.required("forms", |value, report| {
            dictionary(|_, _| {}, submitted_form)(value, report);
            if value.as_object().is_some_and(|forms| forms.len() != 1) {
                report.fail("must hold exactly one form");
            }
        }),
        "in_app_page_view" => {
            page(f);
            f.required("page_count", page_count);
            f.required("viewed_count", count);
            f.required("completed", boolean);
            f.required("page_history", array(viewed_page));
        }
        "in_app_page_swipe" => {
            f.required("pager_identifier", text);
            page_members(f, "to_page_identifier", "to_page_index");
            page_members(f, "from_page_identifier", "from_page_index");
        }
        "in_app_pager_completed" => {
            page(f);
            f.required("page_count", page_count);
        }
        "in_app_pager_summary" => {
            f.required("pager_identifier", text);
            f.required("viewed_pages", filled_array(viewed_page));
        }
        "in_app_permission_result" => {
            f.required("permission", one_of(PERMISSIONS));
            f.required("starting_permission_status", one_of(PERMISSION_STATUSES));
            f.required("ending_permission_status", one_of(PERMISSION_STATUSES));
        }
        "in_app_gesture" => {
            f.required("gesture_identifier", text);
            f.optional("reporting_metadata", anything);
        }
        "in_app_page_action" => {
            f.required("action_identifier", text);
            f.optional("reporting_metadata", anything);
        }
        _ => return false,
    }
    f.required("id", |value, report| {
        object(value, report, |f| {
            f.required("message_id", text);
            f.optional("campaigns", any_object);
        });
    });
    f.required("context", context);
    true
}

/// Where in the experience the event happened.
fn context(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.optional("reporting_context", any_object);
        f.optional("experiments", filled_array(any_object));
        f.optional("display", |value, report| {
            object(value, report, |f| {
                f.required("is_first_display", boolean);
                f.required("is_first_display_trigger_session", boolean);
                f.required("trigger_session_id", text);
            });
        });
        f.optional("form", |value, report| {
            object(value, report, |f| {
                f.required("identifier", text);
                f.required("type", one_of(&["form", "nps"]));
                f.optional("response_type", text);
                f.required("submitted", boolean);
            });
        });
        f.optional("pager", |value, report| {
            object(value, report, |f| {
                f.required("identifier", text);
                page_members(f, "page_identifier", "page_index");
                f.required("count", count);
                f.required("completed", boolean);
                f.required("page_history", array(viewed_page));
            });
        });
    });
}

fn resolution(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required(
            "type",
            one_of(&[
                "button_click",
                "message_click",
                "user_dismissed",
                "timed_out",
                "interrupted",
                "control",
                "variant_control",
                "variant_miss",
            ]),
        );
        f.required("display_time", epoch_seconds);
        if f.str("type") == Some("button_click") {
            f.required("button_id", text);
        }
    });
}

/// How many pages a pager has. A pager whose pages branch cannot know, and the Web SDK reports
/// -1 for it.
fn page_count(value: &Value, report: &mut Report) {
    if !value.as_i64().is_some_and(|pages| pages >= -1) {
        report.expected("a count of pages, or -1 for a pager that branches", value);
    }
}

fn page(f: &mut Fields) {
    f.required("pager_identifier", text);
    page_members(f, "page_identifier", "page_index");
}

fn page_members(f: &mut Fields, identifier: &'static str, index: &'static str) {
    f.required(identifier, text);
    f.required(index, count);
}

fn viewed_page(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        page_members(f, "page_identifier", "page_index");
        f.required("display_time", epoch_seconds);
    });
}

fn submitted_form(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("type", one_of(&["form", "nps"]));
        form_members(f);
    });
}

/// A form is an ordinary survey or a net promoter score, which also names its score input.
/// The result of an ordinary form says `user_feedback` whatever its layout says.
fn form_members(f: &mut Fields) {
    if f.str("type") == Some("nps") {
        f.required("response_type", one_of(&["nps"]));
        f.required("score_id", text);
    } else {
        f.required("response_type", one_of(&["user_feedback"]));
        f.forbidden("score_id", "belongs only in an nps form");
    }
    f.required("children", dictionary(|_, _| {}, form_input));
}

fn form_input(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("type", text);
        match f.str("type") {
            Some("form" | "nps") => form_members(f),
            Some("toggle") => f.required("value", boolean),
            Some("score") => f.required("value", number),
            Some("multiple_choice") => f.required("value", array(anything)),
            Some("single_choice") => f.required("value", anything),
            Some("text_input") => {
                f.optional("is_redacted", literal_true);
                if f.has("is_redacted") {
                    f.required("value", one_of(&["REDACTED"]));
                } else {
                    f.required("value", super::any_text);
                }
            }
            Some("email_input" | "sms_input") => {
                f.required("value", super::any_text);
                f.optional("registration", any_object);
            }
            Some(other) => f.fail(format!("unknown form input type \"{other}\"")),
            None => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::validate;
    use serde_json::json;

    fn problems(kind: &'static str, members: Value) -> Vec<String> {
        let mut data = json!({ "id": { "message_id": "m" }, "context": {} });
        for (name, value) in members.as_object().unwrap() {
            data[name] = value.clone();
        }
        validate(&data, |value, report| {
            object(value, report, |f| assert!(in_app_event(kind, f)));
        })
    }

    #[test]
    fn a_nested_nps_form_is_checked_all_the_way_down() {
        let forms = |children: Value| {
            json!({ "forms": { "survey": {
                "type": "form", "response_type": "user_feedback", "children": children
            }}})
        };
        let valid = forms(json!({
            "name": { "type": "text_input", "value": "Ada" },
            "secret": { "type": "text_input", "value": "REDACTED", "is_redacted": true },
            "rating": { "type": "nps", "response_type": "nps", "score_id": "s",
                        "children": { "s": { "type": "score", "value": 9 } } }
        }));
        assert_eq!(problems("in_app_form_result", valid), [""; 0]);

        let leaked = forms(json!({
            "secret": { "type": "text_input", "value": "hunter2", "is_redacted": true }
        }));
        assert_eq!(
            problems("in_app_form_result", leaked),
            [
                "forms[\"survey\"].children[\"secret\"].value: expected \"REDACTED\", got \"hunter2\""
            ]
        );
    }

    #[test]
    fn a_button_click_names_its_button() {
        let click = |resolution: Value| json!({ "resolution": resolution });
        let valid = json!({ "type": "button_click", "button_id": "ok", "display_time": "1.250" });
        assert_eq!(problems("in_app_resolution", click(valid)), [""; 0]);
        let anonymous = json!({ "type": "button_click", "display_time": "1.250" });
        assert_eq!(
            problems("in_app_resolution", click(anonymous)),
            ["resolution: missing required member \"button_id\""]
        );
    }
}
