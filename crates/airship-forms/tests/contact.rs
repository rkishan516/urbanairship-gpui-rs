//! `airship_channel::Contact` serves the forms as it is.

use airship_channel::AirshipIdentity;
use airship_core::testing::{harness, json_body, json_response};
use airship_forms::SubscriptionServices;
use serde_json::json;

#[tokio::test]
async fn a_contact_registers_addresses() {
    let harness = harness();
    harness.transport.set_handler(|_| {
        json_response(
            200,
            json!({ "ok": true, "channel_id": "sms-1", "contact_id": "ann" }),
        )
    });
    let identity = AirshipIdentity::start(harness.context.clone()).unwrap();
    let services: &dyn SubscriptionServices = &identity.contact;
    let id = services.register_sms("15035550142", "15035550100").await;
    assert_eq!(id.unwrap(), "sms-1");
    let sent = harness
        .transport
        .requests_to("/api/channels/restricted/sms");
    assert_eq!(json_body(&sent[0])["msisdn"], "15035550142");
}
