//! What the server calls a contact that was current earlier, for reports that are sent late.
#![allow(clippy::unwrap_used)]

mod support;

use airship_core::{ContactId, Error, Feature, Result, seams::Identity};
use futures::FutureExt;
use serde_json::json;
use support::*;

fn current(session: &Session) -> ContactId {
    session.identity.current_contact_id().unwrap()
}

async fn settled(session: &Session, id: &ContactId) -> Result<Option<String>> {
    let settled = session.identity.settled_contact_id(id).await?;
    Ok(settled.map(|id| id.as_str().to_owned()))
}

fn named(id: &str) -> Result<Option<String>> {
    Ok(Some(id.to_owned()))
}

#[tokio::test]
async fn each_queued_user_has_an_own_id_that_the_server_replaces() {
    let session = Session::new();
    let contact = &session.identity.contact;
    let first = current(&session);
    assert_eq!(contact.id(), Some(first.clone()));
    contact.identify("ann").await.unwrap();
    let ann = current(&session);
    contact.identify("bob").await.unwrap();
    let bob = current(&session);
    contact.reset().await.unwrap();
    let fresh = current(&session);
    assert!(ann != first && ann != bob && bob != fresh);
    let waiting = session.identity.settled_contact_id(&ann).now_or_never();
    assert!(waiting.is_none());

    let session = session.restart().await;
    assert_eq!(current(&session), fresh);
    session.identity.channel.create().await.unwrap();
    assert_eq!(settled(&session, &ann).await, named("contact-ann"));
    assert_eq!(settled(&session, &bob).await, named("contact-bob"));
    assert_eq!(settled(&session, &fresh).await, named("fresh"));
    // The server learned of the first contact when ann took it over.
    assert_eq!(settled(&session, &first).await, named(first.as_str()));

    let session = session.restart().await;
    assert_eq!(settled(&session, &ann).await, named("contact-ann"));
}

#[tokio::test]
async fn a_user_is_known_before_the_next_one_is() {
    let session = Session::with_channel().await;
    session.answer_with(IDENTIFY, |request| {
        let body = airship_core::testing::json_body(request);
        if body["action"]["named_user_id"] == "bob" {
            return Err(Error::Network("offline".into()));
        }
        airship_core::testing::json_response(200, contact("contact-ann", false))
    });
    let ann = session.identity.contact.identify("ann");
    let (ann, bob) = tokio::join!(
        async { tokio::join!(ann, async { current(&session) }) },
        session.identity.contact.identify("bob"),
    );
    assert!(ann.0.is_ok() && bob.is_err());
    assert_eq!(settled(&session, &ann.1).await, named("contact-ann"));
    let bob = current(&session);
    let offline = Err(Error::Network("offline".into()));
    assert_eq!(settled(&session, &bob).await, offline);

    session.recover();
    session.pass(600).await;
    assert_eq!(settled(&session, &bob).await, named("contact-bob"));
}

#[tokio::test]
async fn the_first_contact_is_called_what_the_server_names_it() {
    let session = Session::new();
    let first = current(&session);
    session.identity.channel.create().await.unwrap();
    assert_eq!(settled(&session, &first).await, named("anon"));
    assert_eq!(settled(&session, &"anon".into()).await, named("anon"));
}

#[tokio::test]
async fn what_a_refused_user_did_stays_with_the_contact_in_use() {
    let session = Session::with_channel().await;
    session.answer(IDENTIFY, 400, json!({}));
    let (identified, ann) = tokio::join!(session.identity.contact.identify("ann"), async {
        current(&session)
    });
    identified.unwrap_err();
    assert_eq!(current(&session).as_str(), "anon");
    assert_eq!(settled(&session, &ann).await, named("anon"));
}

#[tokio::test]
async fn contacts_that_were_given_up_stay_unknown() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    session.answer_with(IDENTIFY, |_| Err(Error::Network("offline".into())));
    let ann = current(&session);
    session.identity.contact.identify("bob").await.unwrap_err();
    let bob = current(&session);

    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    assert_eq!(session.identity.current_contact_id(), None);
    assert_eq!(settled(&session, &ann).await, Ok(None));
    session.recover();
    session.pass(600).await;
    privacy.enable([Feature::Contacts]).unwrap();
    settle().await;
    for id in [&ann, &bob] {
        assert_eq!(settled(&session, id).await, Ok(None));
    }

    session.identity.contact.identify("ann").await.unwrap();
    let again = current(&session);
    assert_eq!(settled(&session, &again).await, named("contact-ann"));
}

#[tokio::test]
async fn a_contact_that_the_server_never_saw_is_unknown_after_a_reset() {
    let session = Session::new();
    let first = current(&session);
    session.identity.contact.reset().await.unwrap();
    let second = current(&session);
    session.identity.channel.create().await.unwrap();
    assert_eq!(settled(&session, &first).await, Ok(None));
    assert_eq!(settled(&session, &second).await, named("anon"));
}

#[tokio::test]
async fn an_id_that_was_forgotten_is_not_taken_for_one_of_the_server() {
    let session = Session::new();
    let contact = &session.identity.contact;
    contact.identify("ann").await.unwrap();
    contact.reset().await.unwrap();
    // Known only here: the reset that made it was never sent on its own.
    let stand_in = current(&session);
    for n in 0..120 {
        contact.identify(&format!("user-{n}")).await.unwrap();
        contact.reset().await.unwrap();
    }
    session.identity.channel.create().await.unwrap();
    contact.settled().await.unwrap();
    assert_eq!(settled(&session, &stand_in).await, Ok(None));
}

#[tokio::test]
async fn a_contact_that_was_left_keeps_the_id_the_server_gave_it() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    session.identity.contact.reset().await.unwrap();
    let session = session.restart().await;
    for id in ["anon", "contact-ann", "fresh"] {
        assert_eq!(settled(&session, &id.into()).await, named(id));
    }
}
