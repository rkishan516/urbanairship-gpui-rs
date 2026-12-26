//! How much of the stack deeply nested views take.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::panic::Location;
use std::rc::Rc;
use std::thread;

use airship_layout::model::View;
use airship_scene_view::HostView;
use gpui::{
    AnyView, App, Bounds, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Style, TestAppContext, Window, prelude::*, px, size,
};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full};

/// Where on the stack something is.
#[inline(never)]
fn here() -> usize {
    let marker = 0_u8;
    std::hint::black_box(&raw const marker) as usize
}

/// The deepest places on the stack that were reached while the leaf was drawn.
#[derive(Default)]
struct Reached {
    building: Cell<usize>,
    requesting: Cell<usize>,
    measuring: Cell<usize>,
    prepainting: Cell<usize>,
    painting: Cell<usize>,
}

fn note(place: &Cell<usize>) {
    let deepest = Some(place.get()).filter(|it| *it > 0).unwrap_or(usize::MAX);
    place.set(deepest.min(here()));
}

struct Leaf(Rc<Reached>);

impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Probe(self.0.clone())
    }
}

struct Probe(Rc<Reached>);

impl Element for Probe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        note(&self.0.requesting);
        let reached = self.0.clone();
        let measure = move |_, _, _: &mut Window, _: &mut App| {
            note(&reached.measuring);
            size(px(10.), px(10.))
        };
        (
            window.request_measured_layout(Style::default(), measure),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        note(&self.0.prepainting);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        note(&self.0.painting);
    }
}

/// The bytes of stack that each step of the drawing takes for `view`, which has the custom view
/// `leaf` in it.
fn stack_for(view: Value) -> BTreeMap<&'static str, usize> {
    let run = move || {
        let start = here();
        let reached = Rc::new(Reached::default());
        let leaf = reached.clone();
        let named = reached.clone();
        let host = Host {
            on_translate: Some(Box::new(move || note(&named.building))),
            custom_view: Some("leaf"),
            host_view: Some(Box::new(move |wanted, _, cx| {
                assert!(matches!(wanted, HostView::Custom { .. }));
                let leaf = leaf.clone();
                Some(AnyView::from(cx.new(|_| Leaf(leaf))))
            })),
            ..Host::default()
        };
        let mut cx = TestAppContext::single();
        // A grid draws its items once it knows how wide it is.
        Scene::with(&mut cx, full(view), host, |_| {}).wait(3.5);
        cx.update(|cx| cx.shutdown());
        let taken = |place: &Cell<usize>| {
            // A step with a size that is known needs no measuring.
            Some(place.get())
                .filter(|it| *it > 0)
                .map_or(0, |it| start - it)
        };
        assert_ne!(reached.painting.get(), 0, "the leaf is not drawn");
        BTreeMap::from([
            ("building", taken(&reached.building)),
            ("requesting", taken(&reached.requesting)),
            ("measuring", taken(&reached.measuring)),
            ("prepainting", taken(&reached.prepainting)),
            ("painting", taken(&reached.painting)),
        ])
    };
    let thread = thread::Builder::new().stack_size(64 << 20).spawn(run);
    thread.unwrap().join().unwrap()
}

/// A leaf inside of as many views as `wrap` puts around it, down to `depth`. Each time it puts
/// this many.
fn nested(depth: usize, views: usize, wrap: impl Fn(Value) -> Value) -> Value {
    let leaf = json!({
        "type": "custom_view", "name": "leaf", "properties": {},
        "localized_content_description": { "ref": "leaf", "fallback": "Leaf" },
    });
    (0..(depth - 1) / views).fold(leaf, |view, _| wrap(view))
}

type Wrap = Box<dyn Fn(Value) -> Value>;

/// In an item that has a margin, so that the item needs an element of its own.
fn item(view: Value) -> Value {
    let margin = json!({ "margin": { "top": 1, "bottom": 1, "start": 1, "end": 1 } });
    merged(sized(json!("100%"), json!("100%"), view), margin)
}

#[test]
fn the_deepest_scene_leaves_most_of_a_small_stack_to_the_app() {
    let look = || json!({ "background_color": hex("#EEEEEE"), "border": { "radius": 4 } });
    let kinds: [(&str, usize, Wrap); 7] = [
        (
            "container",
            1,
            Box::new(move |view| {
                merged(
                    json!({ "type": "container", "items": [centered(item(view))] }),
                    look(),
                )
            }),
        ),
        (
            "linear layout",
            1,
            Box::new(move |view| merged(list("vertical", vec![item(view)]), look())),
        ),
        (
            "scroll layout",
            1,
            Box::new(
                |view| json!({ "type": "scroll_layout", "direction": "vertical", "view": view }),
            ),
        ),
        (
            "button layout",
            1,
            Box::new(|view| {
                json!({
                    "type": "button_layout", "identifier": "around",
                    "reporting_metadata": {}, "view": view,
                })
            }),
        ),
        (
            "grid",
            1,
            Box::new(|view| {
                json!({
                    "type": "grid_layout", "identifier": "around",
                    "config": { "columns": { "type": "fixed", "count": 1 } },
                    "items": [item(view)],
                })
            }),
        ),
        (
            "pager",
            2,
            Box::new(|view| {
                json!({
                    "type": "pager_controller", "identifier": "around",
                    "view": { "type": "pager", "items": [{ "identifier": "first", "view": view }] },
                })
            }),
        ),
        ("controller", 1, Box::new(with_state)),
    ];
    let mut deep = Vec::new();
    for (name, views, wrap) in kinds {
        for (step, bytes) in stack_for(nested(View::MAX_DEPTH, views, &wrap)) {
            let taken = bytes >> 10;
            eprintln!("{name:14} {step:12} {taken:5} KB");
            // What is left is for the app's own elements. This is a debug build.
            if taken >= 896 {
                deep.push(format!("{step} a {name}: {taken} KB"));
            }
        }
    }
    assert!(
        deep.is_empty(),
        "of the 1024 KB that a main thread has: {deep:#?}"
    );
}

/// Each column asks those in it how low they get. This does not end if one asks twice.
#[gpui::test]
fn columns_in_columns_take_no_time_to_lay_out(cx: &mut TestAppContext) {
    let auto = |view| sized(json!("auto"), json!("auto"), view);
    let around = |view, _| list("vertical", vec![auto(view), auto(label("Below"))]);
    let deep = (0..View::MAX_DEPTH - 4).fold(button("deepest", json!({})), around);
    let mut scene = Scene::settled(cx, full(deep));
    assert!(scene.at("deepest").size.height > px(0.));
}
