use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::display_time;

/// A page that came into view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageView {
    pub pager_identifier: String,
    pub page_identifier: String,
    pub page_index: usize,
    pub page_count: usize,
    /// The user got to the last page.
    pub is_completed: bool,
}

/// A swipe from one page to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSwipe {
    pub pager_identifier: String,
    pub from_page_identifier: String,
    pub from_page_index: usize,
    pub to_page_identifier: String,
    pub to_page_index: usize,
}

struct Visit {
    page_identifier: String,
    page_index: usize,
    since_ms: i64,
}

#[derive(Default)]
struct Pager {
    visits: Vec<Visit>,
    is_completed: bool,
}

/// Every pager of one message, and the pages seen in each.
#[derive(Default)]
pub(super) struct Pagers {
    by_id: BTreeMap<String, Pager>,
    latest: Option<String>,
}

impl Pagers {
    /// True when this view completed the pager for the first time.
    pub fn view(&mut self, view: &PageView, now_ms: i64) -> bool {
        self.latest = Some(view.pager_identifier.clone());
        let pager = self.by_id.entry(view.pager_identifier.clone()).or_default();
        pager.visits.push(Visit {
            page_identifier: view.page_identifier.clone(),
            page_index: view.page_index,
            since_ms: now_ms,
        });
        let completes = view.is_completed && !pager.is_completed;
        pager.is_completed |= view.is_completed;
        completes
    }

    pub fn is_completed(&self, pager_identifier: &str) -> bool {
        self.by_id
            .get(pager_identifier)
            .is_some_and(|pager| pager.is_completed)
    }

    /// `pager` of a report context, for the pager that was used last.
    pub fn context(&self, now_ms: i64) -> Option<Value> {
        let identifier = self.latest.as_ref()?;
        let pager = self.by_id.get(identifier)?;
        let current = pager.visits.last()?;
        let mut history = pager.history(now_ms);
        history.pop();
        Some(json!({
            "identifier": identifier,
            "completed": pager.is_completed,
            "count": pager.views_of(&current.page_identifier),
            "page_identifier": current.page_identifier,
            "page_index": current.page_index,
            "page_history": history,
        }))
    }

    pub fn views_of_page(&self, page_identifier: &str) -> usize {
        self.by_id
            .values()
            .map(|pager| pager.views_of(page_identifier))
            .sum()
    }

    /// `(pager_identifier, viewed_pages)` for each pager.
    pub fn summaries(&self, now_ms: i64) -> Vec<(String, Vec<Value>)> {
        self.by_id
            .iter()
            .map(|(identifier, pager)| (identifier.clone(), pager.history(now_ms)))
            .collect()
    }
}

impl Pager {
    fn views_of(&self, page_identifier: &str) -> usize {
        self.visits
            .iter()
            .filter(|visit| visit.page_identifier == page_identifier)
            .count()
    }

    fn history(&self, now_ms: i64) -> Vec<Value> {
        let ends = self.visits.iter().skip(1).map(|next| next.since_ms);
        self.visits
            .iter()
            .zip(ends.chain([now_ms]))
            .map(|(visit, end_ms)| {
                json!({
                    "page_identifier": visit.page_identifier,
                    "page_index": visit.page_index,
                    "display_time": display_time(end_ms - visit.since_ms),
                })
            })
            .collect()
    }
}
