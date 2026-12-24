//! Whether a view is on the page. A view that the app keeps but does not draw is not.

use gpui::{Context, EntityId, IntoElement, Styled, Window, canvas};

/// The places that the view is drawn in, each an unbroken run of frames.
#[derive(Default)]
pub(crate) struct Presence(Vec<EntityId>);

pub(crate) trait Present: Sized + 'static {
    fn presence(&mut self) -> &mut Presence;

    /// The view came on the page, or left it.
    fn presence_changed(&mut self, is_on_page: bool, window: &mut Window, cx: &mut Context<Self>);
}

/// Exists for as long as one frame after the other paints the view.
struct Stay;

/// Render it in the view, where it takes no room. GPUI tells nobody when a view is no longer
/// drawn, but drops what an element kept for its next frame.
pub(crate) fn presence_marker<V: Present>(cx: &Context<V>) -> impl IntoElement {
    let view = cx.weak_entity();
    canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            window.use_keyed_state("airship-presence", cx, |window, cx| {
                let stay = cx.entity_id();
                window.defer(cx, {
                    let view = view.clone();
                    move |window, cx| {
                        view.update(cx, |view, cx| begin(view, stay, window, cx))
                            .ok();
                    }
                });
                cx.on_release_in(window, move |_, window, cx| {
                    view.update(cx, |view, cx| end(view, stay, window, cx)).ok();
                })
                .detach();
                Stay
            });
        },
    )
    .absolute()
    .size_0()
}

fn begin<V: Present>(view: &mut V, stay: EntityId, window: &mut Window, cx: &mut Context<V>) {
    let Presence(stays) = view.presence();
    stays.push(stay);
    if stays.len() == 1 {
        view.presence_changed(true, window, cx);
    }
}

/// A view that moved to another place in the window began a new stay before this one ended.
fn end<V: Present>(view: &mut V, stay: EntityId, window: &mut Window, cx: &mut Context<V>) {
    let Presence(stays) = view.presence();
    let Some(ended) = stays.iter().position(|it| *it == stay) else {
        return;
    };
    stays.remove(ended);
    if stays.is_empty() {
        view.presence_changed(false, window, cx);
    }
}
