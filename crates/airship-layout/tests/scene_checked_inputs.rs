//! Email and SMS inputs, which the host checks.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::{
    AttributeName, AttributeValue, EmailOptIn, EmailRegistration, SmsRegistration,
};
use airship_layout::report::Cause;
use airship_layout::scene::{
    AttributeChange, ChannelRegistration, FieldStatus, FormStatus, InputToValidate, InputVerdict,
    SceneEffect, SceneEvent,
};
use serde_json::{Value, json};
use support::form::{form, sms, submit, text, toggle};
use support::stage::Stage;

#[test]
fn an_email_is_checked_by_the_host_after_a_typing_pause() {
    let mut email = text("email", "email", true);
    email["email_registration"] = json!({ "type": "commercial", "commercial_opted_in": true });
    email["attribute_name"] = json!({ "contact": "mail" });
    let mut stage = Stage::new(form("immediate", vec![email, submit()]));
    stage.type_text("email", "a@b");
    stage.wait(0.9);
    stage.type_text("email", "a@b.co ");
    stage.wait(0.9);
    assert_eq!(stage.take(), [], "still typing");
    stage.wait(0.1);
    assert_eq!(
        stage.scene.form_status(stage.id("send")),
        Some(FormStatus::Validating)
    );
    let asked = stage.answer_check(InputVerdict::Valid("a@b.co".into()));
    assert_eq!(asked, InputToValidate::Email("a@b.co".into()));
    assert_eq!(
        stage.scene.form_status(stage.id("send")),
        Some(FormStatus::Valid)
    );

    stage.tap_and_validate("send");
    let effects = stage.take();
    assert!(
        effects.contains(&SceneEffect::RegisterChannels(vec![
            ChannelRegistration::Email {
                address: "a@b.co".into(),
                options: EmailRegistration {
                    opt_in: EmailOptIn::Commercial,
                    commercial_opted_in: Some(true),
                    open_tracking_opted_in: None,
                    click_tracking_opted_in: None,
                    properties: None,
                },
            }
        ])),
        "{effects:?}"
    );
    assert!(
        effects.contains(&SceneEffect::SetAttributes(vec![AttributeChange {
            name: AttributeName {
                channel: None,
                contact: Some("mail".into())
            },
            value: AttributeValue::Text("a@b.co".into()),
        }]))
    );
}

#[test]
fn a_verdict_on_older_text_is_dropped() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("email", "email", true), submit()],
    ));
    stage.type_text("email", "old@example.com");
    stage.wait(1.0);
    let old = stage.take();
    stage.type_text("email", "new@");
    let SceneEffect::ValidateInput { request, .. } = old[0] else {
        panic!("{old:?}");
    };
    stage.send(SceneEvent::InputValidated {
        request,
        verdict: InputVerdict::Valid("old@example.com".into()),
    });
    assert_eq!(
        stage.scene.field_status(stage.id("email")),
        Some(FieldStatus::Validating)
    );
}

#[test]
fn a_rejected_address_makes_the_form_invalid() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("email", "email", true), submit()],
    ));
    stage.type_text("email", "nonsense");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Invalid);
    assert_eq!(
        stage.scene.form_status(stage.id("send")),
        Some(FormStatus::Invalid)
    );
    assert!(!stage.is_enabled("send"));
}

#[test]
fn a_check_that_fails_is_repeated_with_growing_pauses() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("email", "email", true), submit()],
    ));
    stage.type_text("email", "a@b.co");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Unavailable);
    assert_eq!(
        stage.scene.form_status(stage.id("send")),
        Some(FormStatus::Error)
    );
    stage.wait(2.9);
    assert_eq!(stage.take(), []);
    stage.wait(0.1);
    stage.answer_check(InputVerdict::Unavailable);
    stage.wait(5.9);
    assert_eq!(stage.take(), []);
    stage.wait(0.1);
    stage.answer_check(InputVerdict::Valid("a@b.co".into()));
    stage.wait(1.0);
    assert_eq!(
        stage.scene.form_status(stage.id("send")),
        Some(FormStatus::Valid)
    );
}

#[test]
fn a_button_waits_for_the_host_and_then_goes_on() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![text("email", "email", true), submit()],
    ));
    stage.type_text("email", "a@b.co");
    assert_eq!(stage.take(), []);
    stage.tap_and_validate("send");
    assert!(!stage.is_enabled("send"), "one tap is enough");
    stage.wait(1.0);
    assert_eq!(stage.effects.len(), 2, "{:?}", stage.effects);
    stage.answer_check(InputVerdict::Valid("a@b.co".into()));
    stage.wait(1.0);
    let causes = stage.effects.iter().filter_map(|it| match it {
        SceneEffect::Report { context, .. } => Some(context.cause),
        _ => None,
    });
    let causes: Vec<_> = causes.collect();
    assert_eq!(causes, [Cause::User; 2], "the tap, not the verdict");
    assert_eq!(
        stage.take_report_types(),
        ["in_app_form_result", "in_app_button_tap"]
    );
}

#[test]
fn an_sms_number_is_checked_for_its_country() {
    let mut stage = Stage::new(form("immediate", vec![sms(true), submit()]));
    let phone = stage.id("phone");
    // The Web SDK asks about a number of any length, whatever the hints say.
    stage.type_text("phone", "555 123");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Invalid);
    stage.type_text("phone", "(555) 123-4567");
    stage.wait(1.0);
    let asked = stage.answer_check(InputVerdict::Valid("15551234567".into()));
    assert_eq!(
        asked,
        InputToValidate::Sms {
            number: "(555) 123-4567".into(),
            country_code: "US".into(),
            prefix: "+1".into(),
            sender_id: Some("1234".into()),
        }
    );
    stage.send(SceneEvent::SmsLocaleSelected {
        input: phone,
        index: 1,
    });
    assert_eq!(stage.scene.sms_locale(phone), 1);
    assert_eq!(
        stage.scene.field_status(phone),
        Some(FieldStatus::Validating),
        "another country, another check"
    );
    stage.send(SceneEvent::SmsLocaleSelected {
        input: phone,
        index: 0,
    });
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Valid("15551234567".into()));
    stage.tap_and_validate("send");
    let effects = stage.take();
    assert!(effects.contains(&SceneEffect::RegisterChannels(vec![
        ChannelRegistration::Sms {
            address: "15551234567".into(),
            options: SmsRegistration::OptIn {
                sender_id: "1234".into()
            },
        }
    ])));
}

#[test]
fn email_options_can_depend_on_the_state() {
    let mut email = text("email", "email", true);
    email["email_registration"] = json!({ "type": "double_opt_in", "properties": { "a": 1 } });
    let mut controller = form("on_demand", vec![email, toggle("ads", false), submit()]);
    controller["registration_overrides"] = json!({ "email": [{
        "input_id": "email",
        "when_state_matches": {
            "scope": ["$forms", "current", "data", "children", "ads"],
            "key": "value", "value": { "equals": true },
        },
        "registration": {
            "type": "commercial",
            "commercial_opted_in": { "type": "value", "value": true },
            "properties": { "set": { "b": { "type": "value", "value": 2 } }, "remove": ["a"] },
        },
    }] });
    let mut stage = Stage::new(controller);
    stage.type_text("email", "a@b.co");
    stage.tap("ads");
    stage.tap_and_validate("send");
    stage.answer_check(InputVerdict::Valid("a@b.co".into()));
    stage.wait(1.0);
    let registered = stage.take().into_iter().find_map(|it| match it {
        SceneEffect::RegisterChannels(channels) => Some(channels),
        _ => None,
    });
    let Some([ChannelRegistration::Email { options, .. }]) = registered.as_deref() else {
        panic!("{registered:?}");
    };
    assert_eq!(options.opt_in, EmailOptIn::Commercial);
    assert_eq!(options.commercial_opted_in, Some(true));
    assert_eq!(
        options.properties.clone().map(Value::Object),
        Some(json!({ "b": 2 }))
    );
}

#[test]
fn a_phone_number_can_be_typed_in_the_digits_of_any_script() {
    for number in ["٢٠١٥٥٥٠١٢٣", "२०१५५५०१२३"] {
        let mut stage = Stage::new(form("on_demand", vec![sms(true), submit()]));
        stage.type_text("phone", number);
        stage.wait(1.0);
        let asked = stage.answer_check(InputVerdict::Valid(number.into()));
        assert!(
            matches!(&asked, InputToValidate::Sms { number: it, .. } if it == number),
            "{asked:?}"
        );
    }
}
