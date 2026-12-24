//! Hours and days during which a schedule may run.
//!
//! Which time each rule covers follows the Airship Android SDK (Apache-2.0).

use std::time::Duration;

use airship_core::{Error, Result};
use chrono::{
    DateTime, Datelike, Days as DayCount, FixedOffset, Local, MappedLocalTime, NaiveDate,
    NaiveDateTime, Offset, TimeDelta, TimeZone,
};
use chrono_tz::Tz;
use serde::Deserialize;

const SEARCH_DAYS: u64 = 366;
const SHORTEST_WAIT_MS: i64 = 1000;

/// `include` empty means always. `exclude` wins over `include`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct ExecutionWindow {
    #[serde(default)]
    include: Vec<Rule>,
    #[serde(default)]
    exclude: Vec<Rule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Now,
    /// Ask again after this long.
    After(Duration),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "RuleWire")]
struct Rule {
    days: Days,
    /// `None` covers the whole day.
    time: Option<TimeRange>,
    zone: ZoneRule,
}

#[derive(Debug, Clone, PartialEq)]
enum Days {
    Every,
    /// 1 is Sunday.
    OfWeek(Vec<u32>),
    /// An empty list allows all of its kind.
    OfMonth {
        months: Vec<u32>,
        days: Vec<u32>,
    },
}

/// Minutes since midnight. A range that ends before it starts runs past midnight, and one that
/// ends where it starts lasts a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "TimeRangeWire")]
struct TimeRange {
    start: i64,
    end: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ZoneRule {
    Utc,
    #[default]
    Local,
    Identifiers {
        identifiers: Vec<String>,
        fallback_seconds_from_utc: Option<i32>,
        #[serde(default)]
        on_failure: OnFailure,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OnFailure {
    /// Keeps the whole window shut.
    #[default]
    Error,
    /// Ignores the rule.
    Skip,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum RuleWire {
    Daily {
        time_range: TimeRange,
        time_zone: Option<ZoneRule>,
    },
    Weekly {
        days_of_week: Vec<u32>,
        time_range: Option<TimeRange>,
        time_zone: Option<ZoneRule>,
    },
    Monthly {
        #[serde(default)]
        months: Vec<u32>,
        #[serde(default)]
        days_of_month: Vec<u32>,
        time_range: Option<TimeRange>,
        time_zone: Option<ZoneRule>,
    },
}

#[derive(Deserialize)]
struct TimeRangeWire {
    start_hour: u32,
    #[serde(default)]
    start_minute: u32,
    end_hour: u32,
    #[serde(default)]
    end_minute: u32,
}

impl TryFrom<TimeRangeWire> for TimeRange {
    type Error = String;

    fn try_from(wire: TimeRangeWire) -> Result<Self, String> {
        let minutes = |hour: u32, minute: u32| {
            (hour < 24 && minute < 60)
                .then(|| i64::from(hour * 60 + minute))
                .ok_or_else(|| format!("{hour}:{minute} is not a time"))
        };
        Ok(Self {
            start: minutes(wire.start_hour, wire.start_minute)?,
            end: minutes(wire.end_hour, wire.end_minute)?,
        })
    }
}

impl TryFrom<RuleWire> for Rule {
    type Error = String;

    fn try_from(wire: RuleWire) -> Result<Self, String> {
        let (days, time, zone) = match wire {
            RuleWire::Daily {
                time_range,
                time_zone,
            } => (Days::Every, Some(time_range), time_zone),
            RuleWire::Weekly {
                days_of_week,
                time_range,
                time_zone,
            } => (Days::OfWeek(days_of_week), time_range, time_zone),
            RuleWire::Monthly {
                months,
                days_of_month,
                time_range,
                time_zone,
            } => {
                let days = Days::OfMonth {
                    months,
                    days: days_of_month,
                };
                (days, time_range, time_zone)
            }
        };
        let is_valid = match &days {
            Days::Every => true,
            Days::OfWeek(days) => !days.is_empty() && days.iter().all(|day| (1..=7).contains(day)),
            Days::OfMonth { months, days } => {
                !(months.is_empty() && days.is_empty())
                    && months.iter().all(|month| (1..=12).contains(month))
                    && days.iter().all(|day| (1..=31).contains(day))
            }
        };
        if !is_valid {
            return Err(format!("no such days: {days:?}"));
        }
        Ok(Self {
            days,
            time,
            zone: zone.unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Zone {
    Local,
    Fixed(FixedOffset),
    Named(Tz),
}

/// Epoch milliseconds, the end excluded.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: i64,
    end: i64,
}

impl ExecutionWindow {
    pub fn availability(&self, now_ms: i64) -> Result<Availability> {
        let spans = |rules: &[Rule]| {
            rules
                .iter()
                .filter_map(|rule| rule.current_or_next(now_ms).transpose())
                .collect::<Result<Vec<_>>>()
        };
        let until = |ms: i64| {
            let wait = (ms - now_ms).max(SHORTEST_WAIT_MS);
            Availability::After(Duration::from_millis(wait as u64))
        };
        let excluded = spans(&self.exclude)?
            .into_iter()
            .filter(|span| span.start <= now_ms)
            .map(|span| span.end)
            .min();
        if let Some(end) = excluded {
            return Ok(until(end));
        }
        let next = spans(&self.include)?
            .into_iter()
            .map(|span| span.start)
            .min();
        Ok(match next {
            Some(start) if start > now_ms => until(start),
            _ => Availability::Now,
        })
    }
}

impl Rule {
    /// The span around `now_ms`, or else the next one. `None` when the rule is to be ignored.
    fn current_or_next(&self, now_ms: i64) -> Result<Option<Span>> {
        let Some(zone) = self.zone.resolve()? else {
            return Ok(None);
        };
        let today = zone.local(now_ms)?.date();
        // Yesterday's span may run past midnight.
        let first = today.pred_opt().unwrap_or(today);
        let span = (0..=SEARCH_DAYS)
            .filter_map(|offset| first.checked_add_days(DayCount::new(offset)))
            .filter(|day| self.days.contain(*day))
            .flat_map(|day| self.spans_of(day))
            .map(|(start, end)| Span {
                start: zone.epoch_ms(start),
                end: zone.epoch_ms(end),
            })
            .find(|span| span.start < span.end && span.end > now_ms);
        // A date that does not come within a year is looked for again then.
        let next_year = now_ms + SEARCH_DAYS as i64 * 24 * 60 * 60 * 1000;
        Ok(Some(span.unwrap_or(Span {
            start: next_year,
            end: next_year,
        })))
    }

    fn spans_of(&self, day: NaiveDate) -> Vec<(NaiveDateTime, NaiveDateTime)> {
        let at = |minutes: i64| day.and_time(Default::default()) + TimeDelta::minutes(minutes);
        let day_end = at(24 * 60);
        match (self.time, &self.days) {
            (None, _) => vec![(at(0), day_end)],
            (Some(TimeRange { start, end }), _) if start == end => {
                vec![(at(start), at(start) + TimeDelta::seconds(1))]
            }
            (Some(TimeRange { start, end }), _) if start < end => vec![(at(start), at(end))],
            (Some(TimeRange { start, end }), Days::Every) => {
                vec![(at(start), at(end + 24 * 60))]
            }
            // On chosen days only, a range past midnight covers both ends of each day.
            (Some(TimeRange { start, end }), _) => {
                vec![(at(0), at(end)), (at(start), day_end)]
            }
        }
    }
}

impl Days {
    fn contain(&self, day: NaiveDate) -> bool {
        let allows = |list: &[u32], value| list.is_empty() || list.contains(&value);
        match self {
            Self::Every => true,
            Self::OfWeek(days) => days.contains(&day.weekday().number_from_sunday()),
            Self::OfMonth { months, days } => {
                allows(months, day.month()) && allows(days, day.day())
            }
        }
    }
}

impl ZoneRule {
    fn resolve(&self) -> Result<Option<Zone>> {
        let (identifiers, fallback, on_failure) = match self {
            Self::Utc => return Ok(Some(Zone::Named(Tz::UTC))),
            Self::Local => return Ok(Some(Zone::Local)),
            Self::Identifiers {
                identifiers,
                fallback_seconds_from_utc,
                on_failure,
            } => (identifiers, fallback_seconds_from_utc, on_failure),
        };
        let named = identifiers.iter().find_map(|id| id.parse().ok());
        let zone = named
            .map(Zone::Named)
            .or_else(|| fallback.and_then(FixedOffset::east_opt).map(Zone::Fixed));
        match (zone, on_failure) {
            (Some(zone), _) => Ok(Some(zone)),
            (None, OnFailure::Skip) => Ok(None),
            (None, OnFailure::Error) => Err(Error::InvalidValue(format!(
                "no known time zone among {identifiers:?}"
            ))),
        }
    }
}

impl Zone {
    fn local(self, ms: i64) -> Result<NaiveDateTime> {
        let utc = DateTime::from_timestamp_millis(ms)
            .ok_or_else(|| Error::InvalidValue(format!("{ms} is not a date")))?;
        Ok(match self {
            Self::Local => utc.with_timezone(&Local).naive_local(),
            Self::Fixed(offset) => utc.with_timezone(&offset).naive_local(),
            Self::Named(tz) => utc.with_timezone(&tz).naive_local(),
        })
    }

    /// The first instant with this local time. One that a clock change skips moves on by as much
    /// as the clock did.
    fn epoch_ms(self, local: NaiveDateTime) -> i64 {
        let offset = self
            .offset(local)
            .or_else(|| self.offset(local - TimeDelta::hours(3)));
        let seconds = offset.map_or(0, |offset| offset.local_minus_utc());
        local.and_utc().timestamp_millis() - i64::from(seconds) * 1000
    }

    fn offset(self, local: NaiveDateTime) -> Option<FixedOffset> {
        fn earliest<O: Offset>(offset: MappedLocalTime<O>) -> Option<FixedOffset> {
            offset.earliest().map(|offset| offset.fix())
        }
        match self {
            Self::Local => earliest(Local.offset_from_local_datetime(&local)),
            Self::Fixed(offset) => Some(offset),
            Self::Named(tz) => earliest(tz.offset_from_local_datetime(&local)),
        }
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
