//! The contact this installation belongs to and the operations still to be applied to it.
//!
//! Every queued edit names the contact it was made for. A contact that the server has not
//! confirmed yet has a local id, and its edits follow it once the server answers with the real
//! one. That is the only way an edit changes hands. What became of a local id is remembered,
//! because others may have kept it, such as analytics for events that wait to be sent.

use std::time::Duration;

use airship_core::{ContactId, NamedUserId, seams::ContactInfo};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    contact_channels::ChannelPlatform,
    edits::{AudienceEdits, RecentEdits},
    engine::Queued,
};

/// A token closer to its expiry than this is refreshed instead of handed out.
const TOKEN_MARGIN_MS: i64 = 30_000;
const SHORTEST_NAMED_USER_TTL: Duration = Duration::from_secs(60 * 60);
/// How many ids of past contacts are remembered. A login usually takes two of them, the local id
/// and the one from the server.
const MOST_ALIASES: usize = 100;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NamedUser {
    pub id: NamedUserId,
    pub since_ms: i64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Token {
    pub value: String,
    #[serde(default)]
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
}

impl Token {
    pub fn is_fresh(&self, now_ms: i64) -> bool {
        // A token from the future was issued before the clock was set back.
        self.issued_at_ms <= now_ms && self.expires_at_ms - TOKEN_MARGIN_MS > now_ms
    }
}

/// A channel this installation added to its contact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssociatedChannel {
    pub platform: ChannelPlatform,
    pub channel_id: String,
}

/// What is known locally about a contact that this installation just stopped using.
///
/// Emitted so the app can carry over what matters to the contact now in use.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactConflict {
    pub named_user_id: Option<NamedUserId>,
    pub edits: AudienceEdits,
    pub associated_channels: Vec<AssociatedChannel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub(crate) enum ContactOp {
    Edit {
        contact: ContactId,
        edits: AudienceEdits,
    },
    /// `contact` stands in for the resulting contact until the server names it.
    Identify {
        contact: ContactId,
        named_user: NamedUserId,
    },
    Reset {
        contact: ContactId,
    },
}

/// An operation that changes which contact is in use.
struct IdentityOp<'a> {
    seq: u64,
    contact: &'a ContactId,
    named_user: Option<&'a NamedUserId>,
}

impl<'a> IdentityOp<'a> {
    fn of(queued: &'a Queued<ContactOp>) -> Option<Self> {
        let seq = queued.seq;
        match &queued.op {
            ContactOp::Edit { .. } => None,
            ContactOp::Identify {
                contact,
                named_user,
            } => Some(Self {
                seq,
                contact,
                named_user: Some(named_user),
            }),
            ContactOp::Reset { contact } => Some(Self {
                seq,
                contact,
                named_user: None,
            }),
        }
    }
}

/// What became of an id that was handed out as the current contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fate {
    /// The server knows the contact by this id.
    Known(ContactId),
    /// The server has yet to answer.
    Pending,
    /// The contact was given up.
    Gone,
}

/// Remembers which contact an id that is no longer in use stood for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Alias {
    from: ContactId,
    /// The same id if it came from the server, `None` if the contact was given up.
    to: Option<ContactId>,
}

/// The server's answer to identify, resolve and reset.
pub(crate) struct ServerContact {
    pub id: ContactId,
    pub is_anonymous: bool,
    pub token: Token,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ContactRecord {
    pub id: ContactId,
    /// The server knows this contact. Until then `id` is a local invention.
    pub confirmed: bool,
    pub is_anonymous: bool,
    pub named_user: Option<NamedUser>,
    pub token: Option<Token>,
    /// Edits the server accepted for this contact.
    pub delivered: AudienceEdits,
    pub recent: RecentEdits,
    pub associated_channels: Vec<AssociatedChannel>,
    pub ops: Vec<Queued<ContactOp>>,
    /// The server was asked to tie the channel to a contact, and its answer never arrived.
    #[serde(default)]
    asked: bool,
    /// The feature is off, and a reset leads or has led to a contact that nobody has used yet.
    #[serde(default)]
    given_up: bool,
    #[serde(default)]
    aliases: Vec<Alias>,
}

fn local_id() -> ContactId {
    ContactId::new(Uuid::new_v4().to_string())
}

impl ContactRecord {
    pub fn provisional() -> Self {
        Self::with_id(local_id())
    }

    fn with_id(id: ContactId) -> Self {
        Self {
            id,
            confirmed: false,
            is_anonymous: true,
            named_user: None,
            token: None,
            delivered: AudienceEdits::default(),
            recent: RecentEdits::default(),
            associated_channels: Vec::new(),
            ops: Vec::new(),
            asked: false,
            given_up: false,
            aliases: Vec::new(),
        }
    }

    /// Whether nothing has happened to this contact since it was made up locally.
    fn is_untouched(&self) -> bool {
        !self.confirmed && !self.asked && self.ops.is_empty() && self.associated_channels.is_empty()
    }

    /// An identify, resolve or reset is about to be sent.
    pub fn note_request(&mut self) {
        self.asked |= !self.confirmed;
    }

    /// What became of `id`, which was the latest contact at some time. An id that was forgotten
    /// counts as given up, because it may be one that the server never heard of.
    pub fn fate_of(&self, id: &ContactId) -> Fate {
        let mut id = id;
        // One alias may lead to another, but never through more than there are.
        for _ in 0..self.aliases.len() {
            match self.aliases.iter().find(|alias| alias.from == *id) {
                Some(Alias { to: Some(to), .. }) if to == id => return Fate::Known(id.clone()),
                Some(Alias { to: Some(to), .. }) => id = to,
                Some(Alias { to: None, .. }) => return Fate::Gone,
                None => break,
            }
        }
        let is_pending = |op: IdentityOp<'_>| op.contact == id;
        match *id == self.id {
            true if self.confirmed => Fate::Known(id.clone()),
            true => Fate::Pending,
            false if self.ops.iter().filter_map(IdentityOp::of).any(is_pending) => Fate::Pending,
            false => Fate::Gone,
        }
    }

    /// The first answer counts, so what was given up stays given up.
    fn remember(&mut self, from: ContactId, to: Option<ContactId>) {
        if self.aliases.iter().any(|alias| alias.from == from) {
            return;
        }
        if self.aliases.len() == MOST_ALIASES {
            self.aliases.remove(0);
        }
        self.aliases.push(Alias { from, to });
    }

    fn remember_known(&mut self) {
        self.remember(self.id.clone(), Some(self.id.clone()));
    }

    /// Forgets the contact and everything queued for it, as the server need not hear of it.
    pub fn start_over(&mut self) {
        let old = std::mem::replace(self, Self::provisional());
        self.aliases = old.aliases;
        self.remember(old.id, None);
        for op in old.ops.iter().filter_map(IdentityOp::of) {
            self.remember(op.contact.clone(), None);
        }
    }

    /// Gives up the contact because the feature was turned off. All that may be left to do is one
    /// reset, which unties the channel from the user on the server. The contact it leads to is
    /// there when the feature comes back.
    pub fn turn_off(&mut self, has_channel: bool, seq: u64) {
        for alias in &mut self.aliases {
            alias.to = None;
        }
        if self.given_up {
            return;
        }
        if has_channel && (self.confirmed || self.asked) {
            self.given_up = true;
            self.remember(self.id.clone(), None);
            self.leave();
            self.token = None;
            if self.confirmed {
                self.id = local_id();
                self.confirmed = false;
                // The server ties the channel to the contact until the reset arrives.
                self.asked = true;
            }
            if matches!(&self.ops[..], [only] if matches!(only.op, ContactOp::Reset { .. })) {
                return;
            }
            let given_up = std::mem::take(&mut self.ops);
            for op in given_up.iter().filter_map(IdentityOp::of) {
                self.remember(op.contact.clone(), None);
            }
            self.queue_reset(seq);
        } else if !self.is_untouched() {
            self.start_over();
        }
    }

    /// From now on the contact is in use, so turning the feature off gives it up.
    pub fn turn_on(&mut self) {
        self.given_up = false;
    }

    /// Forgets which contacts were in use. Reports that name one must be gone by then.
    pub fn forget_earlier(&mut self) {
        self.aliases.clear();
    }

    /// The named user, unless it was set longer than `ttl` ago. A time just as far in the future
    /// comes from a clock that has been set back since.
    pub fn named_user(&self, now_ms: i64, ttl: Duration) -> Option<&NamedUserId> {
        let ttl_ms = ttl.max(SHORTEST_NAMED_USER_TTL).as_millis();
        self.named_user
            .as_ref()
            .filter(|user| u128::from(user.since_ms.abs_diff(now_ms)) < ttl_ms)
            .map(|user| &user.id)
    }

    pub fn info(&self, now_ms: i64, ttl: Duration) -> ContactInfo {
        ContactInfo {
            contact_id: self.id.clone(),
            named_user_id: self.named_user(now_ms, ttl).cloned(),
            is_anonymous: self.is_anonymous,
        }
    }

    fn last_identity_op(&self) -> Option<IdentityOp<'_>> {
        self.ops.iter().rev().find_map(IdentityOp::of)
    }

    /// The last queued identify or reset.
    pub fn pending_identity(&self) -> Option<u64> {
        self.last_identity_op().map(|op| op.seq)
    }

    /// The server confirmed this contact and no identify or reset is about to replace it.
    pub fn is_settled(&self) -> bool {
        self.confirmed && self.last_identity_op().is_none()
    }

    /// The contact that edits made now belong to.
    pub fn latest_id(&self) -> &ContactId {
        self.last_identity_op().map_or(&self.id, |op| op.contact)
    }

    /// The contact whose stored content the user may see. That is the current one also while
    /// queued identifies only name its user again.
    pub fn reader_id(&self) -> &ContactId {
        let user = self.named_user.as_ref().map(|user| &user.id);
        let mut ops = self.ops.iter().filter_map(IdentityOp::of);
        if ops.all(|op| op.named_user.is_some() && op.named_user == user) {
            &self.id
        } else {
            self.latest_id()
        }
    }

    /// Returns false if the contact is already, or is about to be, `named_user`.
    pub fn queue_identify(
        &mut self,
        named_user: NamedUserId,
        seq: u64,
        now_ms: i64,
        ttl: Duration,
    ) -> bool {
        let latest = match self.last_identity_op() {
            Some(op) => op.named_user,
            None => self.named_user(now_ms, ttl),
        };
        if latest == Some(&named_user) {
            return false;
        }
        self.ops.push(Queued {
            seq,
            op: ContactOp::Identify {
                contact: local_id(),
                named_user,
            },
        });
        true
    }

    /// Does nothing if the last thing queued is already a reset.
    pub fn queue_reset(&mut self, seq: u64) {
        if matches!(self.ops.last(), Some(last) if matches!(last.op, ContactOp::Reset { .. })) {
            return;
        }
        self.ops.push(Queued {
            seq,
            op: ContactOp::Reset {
                contact: local_id(),
            },
        });
    }

    pub fn queue_edits(&mut self, edits: AudienceEdits, seq: u64, in_flight: Option<u64>) {
        let contact = self.latest_id().clone();
        if let Some(Queued {
            seq: last_seq,
            op:
                ContactOp::Edit {
                    contact: last_contact,
                    edits: last,
                },
        }) = self.ops.last_mut()
            && *last_contact == contact
            && Some(*last_seq) != in_flight
        {
            last.merge(edits);
            return;
        }
        self.ops.push(Queued {
            seq,
            op: ContactOp::Edit { contact, edits },
        });
    }

    pub fn forget_edits(&mut self) {
        self.ops
            .retain(|queued| !matches!(queued.op, ContactOp::Edit { .. }));
        self.delivered = AudienceEdits::default();
        self.recent = RecentEdits::default();
    }

    pub fn remove_op(&mut self, seq: u64) {
        self.ops.retain(|queued| queued.seq != seq);
    }

    /// Edits still queued for `contact`.
    pub fn pending_edits(&self, contact: &ContactId) -> AudienceEdits {
        let mut pending = AudienceEdits::default();
        for queued in &self.ops {
            if let ContactOp::Edit { contact: to, edits } = &queued.op
                && to == contact
            {
                pending.merge(edits.clone());
            }
        }
        pending
    }

    pub fn record_delivery(&mut self, contact: &ContactId, edits: AudienceEdits, now_ms: i64) {
        if *contact == self.id {
            self.recent.accept(edits.clone(), now_ms);
            self.delivered.merge(edits);
        }
    }

    pub fn record_association(&mut self, contact: &ContactId, channel: AssociatedChannel) {
        if *contact == self.id && !self.associated_channels.contains(&channel) {
            self.associated_channels.push(channel);
        }
    }

    pub fn forget_association(
        &mut self,
        contact: &ContactId,
        platform: ChannelPlatform,
        channel_id: &str,
    ) {
        if *contact == self.id {
            self.associated_channels
                .retain(|known| known.platform != platform || known.channel_id != channel_id);
        }
    }

    /// Applies the answer to a resolve that was sent for `asked`.
    pub fn resolved(
        &mut self,
        asked: &ContactId,
        answer: ServerContact,
    ) -> Option<ContactConflict> {
        if self.id != *asked {
            return None;
        }
        let moved = answer.id != self.id;
        let lost_name = answer.is_anonymous && self.named_user.is_some();
        if moved && !self.confirmed {
            self.rebind(asked, &answer.id);
        }
        let conflict = if moved || lost_name {
            self.conflict(self.named_user.as_ref().map(|user| user.id.clone()))
        } else {
            None
        };
        if moved {
            self.leave();
        }
        if answer.is_anonymous {
            self.named_user = None;
        }
        self.enter(answer);
        conflict
    }

    /// The contact id to send with an identify, given the stand-in from the operation.
    ///
    /// An anonymous contact may take the name itself. A named one stays as it is, and the name
    /// goes to a new contact.
    pub fn identify_as<'a>(
        &'a self,
        stand_in: &'a ContactId,
        now_ms: i64,
        ttl: Duration,
    ) -> &'a ContactId {
        match self.named_user(now_ms, ttl) {
            Some(_) => stand_in,
            None => &self.id,
        }
    }

    pub fn identified(
        &mut self,
        asked: &ContactId,
        stand_in: &ContactId,
        named_user: NamedUserId,
        answer: ServerContact,
        now_ms: i64,
    ) -> Option<ContactConflict> {
        let moved = answer.id != self.id;
        // Moving on from another named user is what the app asked for, not a conflict.
        let conflict = if moved && *asked == self.id {
            // The name may be older than its lifetime, and says whose data this is all the same.
            let last_name = self.named_user.as_ref().map(|user| user.id.clone());
            self.conflict(None).map(|known| ContactConflict {
                named_user_id: last_name,
                ..known
            })
        } else {
            None
        };
        if moved {
            if *asked == self.id {
                // The server learned of it with this request at the latest.
                self.remember_known();
            }
            self.leave();
        }
        self.rebind(stand_in, &answer.id);
        self.named_user = Some(NamedUser {
            id: named_user,
            since_ms: now_ms,
        });
        self.enter(answer);
        conflict
    }

    pub fn was_reset(
        &mut self,
        stand_in: &ContactId,
        answer: ServerContact,
    ) -> Option<ContactConflict> {
        let conflict = if answer.id != self.id {
            self.conflict(self.named_user.as_ref().map(|user| user.id.clone()))
        } else {
            None
        };
        if !self.confirmed {
            // The server never heard of this contact.
            self.remember(self.id.clone(), None);
        }
        self.leave();
        self.rebind(stand_in, &answer.id);
        self.enter(answer);
        conflict
    }

    /// Starts over with a contact the server has not seen, keeping queued operations.
    pub fn become_provisional(&mut self) {
        let old = std::mem::replace(self, Self::provisional());
        self.ops = old.ops;
        self.aliases = old.aliases;
    }

    /// Drops a refused identify or reset together with the edits meant for its contact.
    pub fn abandon(&mut self, seq: u64, stand_in: &ContactId) {
        self.remove_op(seq);
        self.ops.retain(
            |queued| !matches!(&queued.op, ContactOp::Edit { contact, .. } if contact == stand_in),
        );
        // The contact that would have been left stays in use.
        self.remember(stand_in.clone(), Some(self.id.clone()));
    }

    fn leave(&mut self) {
        if self.confirmed {
            self.remember_known();
        }
        self.named_user = None;
        self.delivered = AudienceEdits::default();
        self.recent = RecentEdits::default();
        self.associated_channels.clear();
    }

    fn enter(&mut self, contact: ServerContact) {
        // The server may lead back to a contact that was given up.
        self.aliases.retain(|alias| alias.from != contact.id);
        self.id = contact.id;
        self.confirmed = true;
        self.asked = false;
        self.is_anonymous = contact.is_anonymous;
        self.token = Some(contact.token);
    }

    fn rebind(&mut self, from: &ContactId, to: &ContactId) {
        self.remember(from.clone(), Some(to.clone()));
        for queued in &mut self.ops {
            if let ContactOp::Edit { contact, .. } = &mut queued.op
                && contact == from
            {
                *contact = to.clone();
            }
        }
    }

    fn conflict(&self, named_user_id: Option<NamedUserId>) -> Option<ContactConflict> {
        let mut edits = self.delivered.clone();
        edits.merge(self.pending_edits(&self.id));
        let known =
            named_user_id.is_some() || !edits.is_empty() || !self.associated_channels.is_empty();
        known.then(|| ContactConflict {
            named_user_id,
            edits,
            associated_channels: self.associated_channels.clone(),
        })
    }
}
