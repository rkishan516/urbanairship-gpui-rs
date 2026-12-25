//! What a web page would decide with its stylesheet.

use gpui::TestAppContext;

use crate::sample::{column, label};
use crate::support::{Scene, full};

#[gpui::test]
fn the_app_is_asked_for_its_style_once_per_draw(cx: &mut TestAppContext) {
    let view = column(vec![label("One"), label("Two")]);
    let scene = Scene::settled(cx, full(view));
    scene.host.style_questions.take();
    scene.view.update(scene.cx, |_, cx| cx.notify());
    scene.cx.run_until_parked();
    assert_eq!(scene.host.style_questions.take(), 1);
}
