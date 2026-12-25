//! Delivers contact operations in the order they were queued.

use std::time::Duration;

use airship_core::{ApiRequest, ChannelId, ContactId, Error, Feature, NamedUserId, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    contact_state::{ContactOp, ContactRecord, ServerContact, Token},
    edits::AudienceEdits,
    engine::{ContactWait, Engine, Queued, State},
    lanes::{Lane, Step, gathering, is_refusal},
};

const IDENTIFY_PATH: &str = "/api/contacts/identify/v2_web";
pub(crate) const CONTACTS_PATH: &str = "/api/contacts";
const CHANNEL_HEADER: &str = "X-UA-Channel-ID";

enum Action {
    Resolve,
    Identify {
        seq: u64,
        stand_in: ContactId,
        named_user: NamedUserId,
    },
    Reset {
        seq: u64,
        stand_in: ContactId,
    },
}

struct IdentityRequest {
    channel: ChannelId,
    /// The contact id sent along. A reset sends none.
    contact: ContactId,
    action: Action,
}

struct EditRequest {
    seq: u64,
    contact: ContactId,
    edits: AudienceEdits,
}

enum Plan {
    Idle(Option<Duration>),
    Identity(IdentityRequest),
    Edit(EditRequest),
}

#[derive(Deserialize)]
struct IdentityAnswer {
    contact: AnsweredContact,
    token: String,
    /// Milliseconds.
    token_expires_in: i64,
}

#[derive(Deserialize)]
struct AnsweredContact {
    contact_id: ContactId,
    #[serde(default)]
    is_anonymous: bool,
}

impl IdentityRequest {
    fn body(&self) -> Value {
        let action = match &self.action {
            Action::Resolve => json!({ "type": "resolve", "contact_id": self.contact }),
            Action::Identify { named_user, .. } => json!({
                "type": "identify", "contact_id": self.contact, "named_user_id": named_user,
            }),
            Action::Reset { .. } => json!({ "type": "reset" }),
        };
        json!({ "device_info": { "device_type": "web" }, "action": action })
    }
}

impl Engine {
    /// `hurry` sends edits without waiting for others to join them.
    pub(crate) async fn contact_step(&self, hurry: bool) -> Step {
        match self.plan_contact(hurry) {
            Plan::Idle(wake_in) => Step::Idle(wake_in),
            Plan::Identity(request) => self.settle_identity(request).await,
            Plan::Edit(request) => self.send_contact_edits(request).await,
        }
    }

    fn plan_contact(&self, hurry: bool) -> Plan {
        let now_ms = self.now_ms();
        let mut state = self.state();
        state.contact_failure = None;
        let contacts_enabled = self.core.privacy.is_enabled(Feature::Contacts);
        if !contacts_enabled {
            let refused = Err(Error::FeatureDisabled(Feature::Contacts));
            state.answer_contact_waiters(|_| true, &refused);
        }
        let Some(channel) = state.channel.id.clone() else {
            return Plan::Idle(None);
        };
        let plan = self.next_contact_request(&mut state, channel, contacts_enabled, now_ms, hurry);
        if matches!(plan, Plan::Identity(_)) {
            state.contact.settle(ContactRecord::note_request);
        }
        plan
    }

    fn next_contact_request(
        &self,
        state: &mut State,
        channel: ChannelId,
        contacts_enabled: bool,
        now_ms: i64,
        hurry: bool,
    ) -> Plan {
        let contact = &*state.contact;
        let head = contact.ops.first().cloned();
        // Giving up the feature ends with a reset, which is sent although it is off. While Airship
        // alone holds the feature back, a reset waits like everything else.
        let is_given_up = !self.core.privacy.chosen().contains(&Feature::Contacts);
        if let Some(Queued {
            seq,
            op: ContactOp::Reset { contact: stand_in },
        }) = &head
            && (contacts_enabled || is_given_up)
        {
            let (seq, stand_in) = (*seq, stand_in.clone());
            return Plan::Identity(IdentityRequest {
                channel,
                contact: stand_in.clone(),
                action: Action::Reset { seq, stand_in },
            });
        }
        if !contacts_enabled {
            return Plan::Idle(None);
        }

        let resolve = |contact: &ContactRecord| {
            Plan::Identity(IdentityRequest {
                channel: channel.clone(),
                contact: contact.id.clone(),
                action: Action::Resolve,
            })
        };
        if contact.pending_identity().is_none() {
            if !contact.confirmed {
                return resolve(contact);
            }
            let has_token = contact.token.as_ref().is_some_and(|t| t.is_fresh(now_ms));
            if state.token_wanted && !has_token {
                return resolve(contact);
            }
            state.token_wanted = false;
            state.answer_contact_waiters(|wait| wait == ContactWait::Settled, &Ok(()));
        }

        match head {
            Some(Queued {
                seq,
                op:
                    ContactOp::Identify {
                        contact: stand_in,
                        named_user,
                    },
            }) => {
                let ttl = self.core.config.named_user_ttl;
                let contact = state.contact.identify_as(&stand_in, now_ms, ttl).clone();
                Plan::Identity(IdentityRequest {
                    channel,
                    contact,
                    action: Action::Identify {
                        seq,
                        stand_in,
                        named_user,
                    },
                })
            }
            Some(_) if !state.contact.confirmed => resolve(&state.contact),
            Some(Queued {
                seq,
                op: ContactOp::Edit { contact, edits },
            }) if self.core.privacy.is_enabled(Feature::TagsAndAttributes) => {
                let queued = state.contact.ops.len();
                if !hurry && let Some(rest) = gathering(queued, state.last_edit_ms, now_ms) {
                    return Plan::Idle(Some(rest));
                }
                state.contact_edits_in_flight = Some(seq);
                Plan::Edit(EditRequest {
                    seq,
                    contact,
                    edits,
                })
            }
            _ => Plan::Idle(None),
        }
    }

    async fn settle_identity(&self, request: IdentityRequest) -> Step {
        let sent_ms = self.now_ms();
        let outcome = self.ask_identity(&request).await;

        let mut state = self.state();
        let (step, conflict) = match outcome {
            Ok(answer) => {
                let contact = ServerContact {
                    id: answer.contact.contact_id,
                    is_anonymous: answer.contact.is_anonymous,
                    token: Token {
                        value: answer.token,
                        issued_at_ms: sent_ms,
                        expires_at_ms: sent_ms.saturating_add(answer.token_expires_in),
                    },
                };
                let conflict = accept(&mut state, &request, contact, sent_ms);
                if state.channel.id.as_ref() != Some(&request.channel) {
                    // The answer is about a channel that was replaced meanwhile.
                    state.renew_contact_token();
                }
                (Step::Worked, conflict)
            }
            Err(error) if is_refusal(&error) => {
                tracing::warn!(%error, "the contact request was refused");
                let is_given_up = !(self.core.privacy.chosen()).contains(&Feature::Contacts);
                (refuse(&mut state, &request, is_given_up, error), None)
            }
            Err(error) => {
                state.fail_contact(error.clone());
                (Step::Failed(error), None)
            }
        };
        drop(state);
        self.notify();
        if let Some(conflict) = conflict
            && self.core.privacy.is_enabled(Feature::Contacts)
        {
            self.conflicts.emit(conflict);
        }
        step
    }

    async fn ask_identity(&self, request: &IdentityRequest) -> Result<IdentityAnswer> {
        let http = ApiRequest::post(IDENTIFY_PATH)
            .header(CHANNEL_HEADER, &request.channel)
            .json(&request.body())?;
        let answer: IdentityAnswer = self.send(Lane::Contact, http).await?.json()?;
        if answer.contact.contact_id.as_str().is_empty() {
            return Err(Error::InvalidResponse("no contact was named".into()));
        }
        Ok(answer)
    }

    async fn send_contact_edits(&self, request: EditRequest) -> Step {
        let EditRequest {
            seq,
            contact,
            edits,
        } = request;
        let outcome = async {
            let http =
                ApiRequest::post(format!("{CONTACTS_PATH}/{contact}")).json(&edits.to_json())?;
            self.send(Lane::Contact, http).await
        }
        .await;

        let now_ms = self.now_ms();
        let mut state = self.state();
        state.contact_edits_in_flight = None;
        let delivered = match outcome {
            Err(error) if !is_refusal(&error) => {
                state.fail_contact(error.clone());
                drop(state);
                self.notify();
                return Step::Failed(error);
            }
            Err(error) => {
                tracing::warn!(%error, "contact edits were refused and dropped");
                false
            }
            Ok(_) => true,
        };
        // Turning the feature off meanwhile has forgotten the edits, and they stay forgotten.
        let known = state.contact.ops.iter().any(|queued| queued.seq == seq);
        if delivered && known && state.contact.id == contact {
            state.subscriptions.settle(|cache| {
                cache
                    .contact
                    .delivered(contact.as_str(), &edits.subscriptions, now_ms);
            });
        }
        state.contact.settle(|record| {
            record.remove_op(seq);
            if delivered && known {
                record.record_delivery(&contact, edits, now_ms);
            }
        });
        Step::Worked
    }
}

fn accept(
    state: &mut State,
    request: &IdentityRequest,
    answer: ServerContact,
    now_ms: i64,
) -> Option<crate::ContactConflict> {
    let (seq, conflict) = match &request.action {
        Action::Resolve => {
            state.token_wanted = false;
            return state
                .contact
                .settle(|contact| contact.resolved(&request.contact, answer));
        }
        Action::Identify { seq, .. } | Action::Reset { seq, .. }
            if !state.contact.ops.iter().any(|queued| queued.seq == *seq) =>
        {
            // Turning contacts off replaced the queue, and its reset undoes this.
            return None;
        }
        Action::Identify {
            seq,
            stand_in,
            named_user,
        } => {
            let conflict = state.contact.settle(|contact| {
                contact.remove_op(*seq);
                contact.identified(
                    &request.contact,
                    stand_in,
                    named_user.clone(),
                    answer,
                    now_ms,
                )
            });
            (*seq, conflict)
        }
        Action::Reset { seq, stand_in } => {
            let conflict = state.contact.settle(|contact| {
                contact.remove_op(*seq);
                contact.was_reset(stand_in, answer)
            });
            (*seq, conflict)
        }
    };
    state.token_wanted = false;
    state.answer_contact_waiters(|wait| wait == ContactWait::Operation(seq), &Ok(()));
    conflict
}

fn refuse(state: &mut State, request: &IdentityRequest, is_given_up: bool, error: Error) -> Step {
    let (seq, stand_in) = match &request.action {
        Action::Resolve => {
            if !state.contact.confirmed {
                state.fail_contact(error.clone());
                return Step::Refused(error);
            }
            state.answer_contact_waiters(|_| true, &Err(error));
            // The contact is still usable without a token.
            state.token_wanted = false;
            return Step::Worked;
        }
        Action::Identify { seq, stand_in, .. } | Action::Reset { seq, stand_in } => {
            (*seq, stand_in)
        }
    };
    state.contact.settle(|contact| {
        contact.abandon(seq, stand_in);
        if is_given_up {
            contact.become_provisional();
        }
    });
    state.answer_contact_waiters(|wait| wait == ContactWait::Operation(seq), &Err(error));
    Step::Worked
}
