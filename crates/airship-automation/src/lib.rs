//! In-app automation: decides which message to show, when, and to whom.
//!
//! Nothing here draws. A [`Renderer`] puts messages on screen and tells their
//! [`InAppReporter`] what the user does. Embedded views watch
//! [`InAppAutomation::embedded_messages`].

mod automation;
mod delay;
mod display;
mod embedded;
mod engine;
mod experiments;
mod history;
mod ledger;
mod limits;
mod message;
mod prepare;
mod reporter;
mod schedule;
mod state;
mod time_span;
mod trigger;
mod window;

pub use automation::InAppAutomation;
pub use display::{
    CustomMessageDelegate, DisplayDelegate, DisplayOutcome, MessageDetails, PreparedMessage,
    Renderer,
};
pub use embedded::EmbeddedMessage;
pub use engine::ScheduleStatus;
pub use message::{DisplayType, InAppMessage, resolve_actions};
pub use reporter::{Form, FormAnswer, FormAnswers, InAppReporter, PageSwipe, PageView, Resolution};
pub use state::ScheduleState;
