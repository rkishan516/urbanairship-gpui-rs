//! Decides what a flag is for the current user.

use airship_audience::{Audience, AudienceEvaluator};
use airship_core::{
    ChannelId, CoreContext, Error, Result,
    seams::{ContactInfo, RemoteDataInfo},
};
use serde_json::Value;

use super::{
    deferred::{Answer, DeferredFlags},
    model::{Control, ControlEffect, Resolution, Row, Variables},
};
use crate::wait::within_limit;

/// Who the flag is evaluated for. Captured once so every rule sees the same contact.
pub(super) struct Asker {
    pub channel_id: Option<ChannelId>,
    pub contact: Result<ContactInfo>,
}

#[derive(Debug)]
pub(super) enum Halt {
    /// The server wants a newer listing before it answers.
    OutOfDate(RemoteDataInfo),
    Failed(Error),
}

impl From<Error> for Halt {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

pub(super) struct Decision {
    pub eligible: bool,
    pub data: Option<Value>,
    pub reporting: Value,
    /// Metadata that `reporting` replaced, latest first.
    pub superseded: Vec<Value>,
}

impl Decision {
    fn supersede(&mut self, reporting: Value) {
        let previous = std::mem::replace(&mut self.reporting, reporting);
        self.superseded.insert(0, previous);
    }
}

pub(super) struct Evaluator {
    pub core: CoreContext,
    pub audiences: AudienceEvaluator,
    pub deferred: DeferredFlags,
}

impl Evaluator {
    /// The first eligible row decides, otherwise the last one that applies.
    /// `None` when no row applies, which is the same as a flag that does not exist.
    pub async fn evaluate(&self, rows: &[Row], asker: &Asker) -> Result<Option<Decision>, Halt> {
        let now_ms = self.core.clock.now_ms();
        let mut decision = None;
        for row in rows {
            let is_active = row
                .flag
                .time_criteria
                .as_ref()
                .is_none_or(|time| time.includes(now_ms));
            if !is_active {
                continue;
            }
            if let Some(next) = self.evaluate_row(row, asker).await? {
                let eligible = next.eligible;
                decision = Some(next);
                if eligible {
                    break;
                }
            }
        }
        Ok(decision)
    }

    async fn evaluate_row(&self, row: &Row, asker: &Asker) -> Result<Option<Decision>, Halt> {
        let flag = &row.flag;
        let mut decision = Decision {
            eligible: self
                .includes(
                    row,
                    asker,
                    flag.audience_selector.clone(),
                    flag.compound_audience.clone(),
                )
                .await?,
            data: None,
            reporting: flag.reporting_metadata.clone(),
            superseded: Vec::new(),
        };
        let mut variables = flag.variables.clone();

        if let Resolution::Deferred { deferred } = &flag.resolution
            && decision.eligible
        {
            match self.deferred.answer(row, &deferred.url, asker).await? {
                Answer::Missing => return Ok(None),
                Answer::Found(found) => {
                    decision.eligible = found.is_eligible;
                    decision.reporting = found.reporting_metadata.unwrap_or(decision.reporting);
                    variables = found.variables.or(variables);
                }
            }
        }
        if !decision.eligible {
            return Ok(Some(decision));
        }

        let control = match &flag.control {
            Some(control) if self.holds_out(row, asker, control).await? => Some(control),
            _ => None,
        };
        if let Some(Control {
            effect: ControlEffect::Flag,
            reporting_metadata,
            ..
        }) = control
        {
            decision.eligible = false;
            decision.supersede(reporting_metadata.clone());
            return Ok(Some(decision));
        }

        match variables {
            None => {}
            Some(Variables::Fixed { data }) => decision.data = data,
            Some(Variables::Variant { variants }) => {
                for variant in variants {
                    if self
                        .includes(
                            row,
                            asker,
                            variant.audience_selector,
                            variant.compound_audience,
                        )
                        .await?
                    {
                        decision.data = variant.data;
                        decision.reporting = variant.reporting_metadata;
                        break;
                    }
                }
            }
        }

        if let Some(Control {
            effect: ControlEffect::Variables { data },
            reporting_metadata,
            ..
        }) = control
        {
            decision.data = data.clone();
            decision.supersede(reporting_metadata.clone());
        }
        Ok(Some(decision))
    }

    async fn holds_out(&self, row: &Row, asker: &Asker, control: &Control) -> Result<bool> {
        self.includes(row, asker, None, control.audience.clone())
            .await
    }

    async fn includes(
        &self,
        row: &Row,
        asker: &Asker,
        device: Option<Audience>,
        compound: Option<Audience>,
    ) -> Result<bool> {
        let audience = Audience::combine(device, compound);
        let contact = asker.contact.as_ref().ok();
        let check = self
            .audiences
            .evaluate(audience.as_ref(), row.created_ms, contact);
        Ok(within_limit(&*self.core.clock, check).await?.is_match)
    }
}
