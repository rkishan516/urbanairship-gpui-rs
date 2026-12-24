//! What the last thing the user tried came to.

use std::{fmt::Display, future::Future};

use airship_gpui::Result;
use gpui::{App, AppContext, Entity, Global, SharedString};

#[derive(Default)]
pub struct Journal {
    pub latest: Option<Entry>,
}

pub struct Entry {
    pub text: SharedString,
    pub is_error: bool,
}

struct Shared(Entity<Journal>);

impl Global for Shared {}

impl Journal {
    pub fn install(cx: &mut App) {
        let journal = cx.new(|_| Self::default());
        cx.set_global(Shared(journal));
    }

    pub fn shared(cx: &App) -> Entity<Self> {
        cx.global::<Shared>().0.clone()
    }
}

pub fn say(text: impl Into<SharedString>, cx: &mut App) {
    write(text.into(), false, cx);
}

pub fn tell<T>(done: &str, result: Result<T>, cx: &mut App) {
    match result {
        Ok(_) => write(done.to_owned().into(), false, cx),
        Err(error) => complain(error, cx),
    }
}

pub fn complain(error: impl Display, cx: &mut App) {
    write(error.to_string().into(), true, cx);
}

/// Says `done` when the work succeeds, or else what went wrong.
pub fn attempt<T: 'static>(
    done: impl Into<SharedString>,
    work: impl Future<Output = Result<T>> + 'static,
    cx: &mut App,
) {
    let done = done.into();
    cx.spawn(async move |cx| {
        let result = work.await;
        cx.update(|cx| tell(&done, result, cx));
    })
    .detach();
}

fn write(text: SharedString, is_error: bool, cx: &mut App) {
    Journal::shared(cx).update(cx, |journal, cx| {
        journal.latest = Some(Entry { text, is_error });
        cx.notify();
    });
}
