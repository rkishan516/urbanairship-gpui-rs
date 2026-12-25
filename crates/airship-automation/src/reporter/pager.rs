use std::collections::BTreeMap;

use serde::Deserialize;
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
    /// The last visit began with the report that it completed the pager, which can come before
    /// the report of the view.
    awaits_view: bool,
    is_completion_reported: bool,
    is_summarized: bool,
}

/// What the reports of a scene about a page have in common.
#[derive(Deserialize)]
struct Page {
    pager_identifier: String,
    page_identifier: String,
    page_index: usize,
    #[serde(default)]
    completed: bool,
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

    /// Corrects what one of several views of a message reports about its pages. Each view knows
    /// only its own, and a message has one history. `None` for what another view has reported.
    pub fn merge(&mut self, event_type: &str, mut body: Value, now_ms: i64) -> Option<Value> {
        match event_type {
            "in_app_page_view" => {
                let Ok(page) = Page::deserialize(&body) else {
                    return Some(body);
                };
                let pager = self.pager(&page.pager_identifier);
                if !std::mem::take(&mut pager.awaits_view) {
                    pager.visit(&page, now_ms);
                }
                pager.is_completed |= page.completed;
                body["viewed_count"] = pager.views_of(&page.page_identifier).into();
                body["completed"] = pager.is_completed.into();
                body["page_history"] = pager.pages_before(now_ms).into();
            }
            "in_app_pager_completed" => {
                let Ok(page) = Page::deserialize(&body) else {
                    return Some(body);
                };
                let pager = self.pager(&page.pager_identifier);
                if std::mem::replace(&mut pager.is_completion_reported, true) {
                    return None;
                }
                pager.is_completed = true;
                let current = pager.visits.last();
                if current.is_none_or(|visit| visit.page_identifier != page.page_identifier) {
                    pager.visit(&page, now_ms);
                    pager.awaits_view = true;
                }
            }
            "in_app_pager_summary" => {
                let identifier = body["pager_identifier"].as_str()?.to_owned();
                if let Some(pager) = self.by_id.get_mut(&identifier) {
                    if std::mem::replace(&mut pager.is_summarized, true) {
                        return None;
                    }
                    body["viewed_pages"] = pager.history(now_ms).into();
                }
            }
            _ => {}
        }
        Some(body)
    }

    fn pager(&mut self, identifier: &str) -> &mut Pager {
        self.latest = Some(identifier.to_owned());
        self.by_id.entry(identifier.to_owned()).or_default()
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
        Some(json!({
            "identifier": identifier,
            "completed": pager.is_completed,
            "count": pager.views_of(&current.page_identifier),
            "page_identifier": current.page_identifier,
            "page_index": current.page_index,
            "page_history": pager.pages_before(now_ms),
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

    fn visit(&mut self, page: &Page, now_ms: i64) {
        self.visits.push(Visit {
            page_identifier: page.page_identifier.clone(),
            page_index: page.page_index,
            since_ms: now_ms,
        });
    }

    /// The history without the page on screen.
    fn pages_before(&self, now_ms: i64) -> Vec<Value> {
        let mut history = self.history(now_ms);
        history.pop();
        history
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
