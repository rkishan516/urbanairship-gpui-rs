//! Sees what an element tells assistive technology. GPUI's debug tree leaves the
//! states out.

use std::{cell::RefCell, panic::Location, rc::Rc};

use gpui::{
    A11ySubtreeBuilder, AnyElement, App, Bounds, Context, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Render, TestAppContext, Window,
    accesskit::{Node, Role},
};

/// Where [`probe`] puts a copy of the node.
#[derive(Clone, Default)]
pub(crate) struct Seen(Rc<RefCell<Option<Node>>>);

struct Probe<E> {
    inner: E,
    seen: Seen,
}

/// The same element, whose node ends up in `seen` when it is drawn.
pub(crate) fn probe(element: impl IntoElement, seen: &Seen) -> AnyElement {
    let probe = Probe {
        inner: element.into_element(),
        seen: seen.clone(),
    };
    probe.into_any_element()
}

/// Draws a window, and returns the node of the element that `draw` gave to [`probe`].
pub(crate) fn node_of(
    cx: &mut TestAppContext,
    draw: impl Fn(&Seen, &mut Window, &mut App) -> AnyElement + 'static,
) -> Node {
    let seen = Seen::default();
    let shown = seen.clone();
    let (_, cx) =
        cx.add_window_view(move |_, _| Host(Box::new(move |window, cx| draw(&shown, window, cx))));
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    seen.0.take().expect("the element has a node")
}

type Draw = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

struct Host(Draw);

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

impl<E: Element> Element for Probe<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        self.inner.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut Node) {
        self.inner.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
        self.seen.0.replace(Some(builder.parent_node().clone()));
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}

mod states {
    use gpui::{AppContext, RenderOnce, accesskit::Live};

    use super::*;
    use crate::{Button, RichText, Select, SelectOption, SpanStyle, TextInput, TextSpan, Toggle};

    #[gpui::test]
    fn a_disabled_button_says_so(cx: &mut TestAppContext) {
        for disabled in [false, true] {
            let node = node_of(cx, move |seen, window, cx| {
                probe(
                    Button::new("send").disabled(disabled).render(window, cx),
                    seen,
                )
            });
            assert_eq!(node.is_disabled(), disabled);
        }
    }

    #[gpui::test]
    fn a_disabled_toggle_says_so(cx: &mut TestAppContext) {
        for disabled in [false, true] {
            for make in [Toggle::checkbox, Toggle::radio, Toggle::switch] {
                let node = node_of(cx, move |seen, window, cx| {
                    probe(
                        make("news", true).disabled(disabled).render(window, cx),
                        seen,
                    )
                });
                assert_eq!(node.is_disabled(), disabled);
            }
        }
    }

    #[gpui::test]
    fn a_text_input_says_that_it_is_disabled_or_required(cx: &mut TestAppContext) {
        for (disabled, required) in [(false, false), (false, true), (true, false)] {
            let node = node_of(cx, move |seen, window, cx| {
                let input = cx.new(|cx| TextInput::single_line(window, cx));
                input.update(cx, |input, cx| {
                    input.set_disabled(disabled, cx);
                    input.set_required(required, cx);
                    probe(input.render(window, cx), seen)
                })
            });
            assert_eq!(
                (node.is_disabled(), node.is_required()),
                (disabled, required)
            );
        }
    }

    #[gpui::test]
    fn a_select_says_that_it_is_disabled_or_required(cx: &mut TestAppContext) {
        for (disabled, required) in [(false, false), (false, true), (true, false)] {
            let node = node_of(cx, move |seen, window, cx| {
                let options = vec![SelectOption::new("a", "A")];
                let select = cx.new(|cx| Select::new(options, window, cx));
                select.update(cx, |select, cx| {
                    select.set_disabled(disabled, cx);
                    select.set_required(required, cx);
                    probe(select.render(window, cx), seen)
                })
            });
            assert_eq!(
                (node.is_disabled(), node.is_required()),
                (disabled, required)
            );
        }
    }

    #[gpui::test]
    fn only_a_text_that_is_an_alert_is_said_at_once(cx: &mut TestAppContext) {
        for is_alert in [false, true] {
            let node = node_of(cx, move |seen, window, cx| {
                let spans = [TextSpan::new("Enter a name", SpanStyle::default())];
                let text = RichText::new("complaint", spans);
                let text = if is_alert {
                    text.alert("No name")
                } else {
                    text
                };
                probe(text.render(window, cx), seen)
            });
            let said = is_alert.then_some((Role::Alert, Live::Assertive, "No name"));
            let is_said = node.live().zip(node.label());
            assert_eq!(is_said.map(|(live, name)| (node.role(), live, name)), said);
        }
    }
}
