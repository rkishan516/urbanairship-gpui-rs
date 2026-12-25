//! What only shows with a real browser in a real window: who has the keyboard and the mouse, what
//! of a page shows, and what happens when the browser is gone.

use std::{
    env, fs, mem,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use airship_webview::WebContent;
use gpui::{
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point, px, size,
};
use serde_json::{Value, json};
use winsafe::{self as w, co};

use crate::{
    Outcome, Run, Server, Services, TITLE,
    apart::{self, Hands},
    check, color, scene, web, web_views,
};

pub async fn a_page_never_measures_another_size(run: &mut Run<'_>, ours: &Server) -> Outcome {
    let page = ours.page("sizes", "say(`first ${innerWidth} ${innerHeight}`)");
    run.open(json!({ "html": html(&page) }))?;
    // The message leaves the window while its page is still being made.
    run.stage(|_, window, cx| {
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |stage, _, cx| {
                stage.is_painted = false;
                cx.notify();
            });
        });
    })?;
    run.until("the page is made", |_| !web_views().is_empty())
        .await?;
    run.wait(Duration::from_secs(2)).await;
    check("it waits for its place", !ours.heard("first%20"))?;
    run.paint(true)?;
    run.until_loaded("the page measured itself", |_| ours.heard("first%20"))
        .await?;
    check("it has its size already", ours.heard("first%20300%20300"))
}

pub async fn the_keyboard_comes_to_a_page_and_back(run: &mut Run<'_>, ours: &Server) -> Outcome {
    let script = "document.body.insertAdjacentHTML('beforeend', '<button id=one>One</button>'); \
                  document.addEventListener('focusin', (event) => say('on ' + event.target.id)); \
                  say('buttons');";
    run.open(scene(web(&ours.page("keys", script))))?;
    run.until_loaded("the page loaded", |_| ours.heard("buttons"))
        .await?;
    run.stage(|_, window, cx| {
        window.activate_window();
        window.focus_next(cx);
    })?;
    run.until("tab came to the first element of the page", |_| {
        ours.heard("on%20one")
    })
    .await?;
    check("the page has the keyboard", has_keyboard() == Some(false))?;

    run.click(20., 20.)?;
    check(
        "a click beside it takes it back",
        has_keyboard() == Some(true),
    )?;

    give_keyboard_again(run).await?;
    run.paint(false)?;
    run.until("the page hides", |_| {
        web_views().iter().all(|view| !view.IsWindowVisible())
    })
    .await?;
    check("the window has the keyboard", has_keyboard() == Some(true))?;

    run.paint(true)?;
    give_keyboard_again(run).await?;
    run.close()?;
    run.until("the page is gone", |_| web_views().is_empty())
        .await?;
    check(
        "the window has it after a message too",
        has_keyboard() == Some(true),
    )
}

async fn give_keyboard_again(run: &mut Run<'_>) -> Outcome {
    run.stage(|_, window, cx| window.blur(cx))?;
    // GPUI tells of a change of focus only from one frame to the next.
    run.wait(Duration::from_millis(200)).await;
    run.stage(|_, window, cx| window.focus_next(cx))?;
    run.until("the page has the keyboard again", |_| {
        has_keyboard() == Some(false)
    })
    .await
}

/// Whether the window itself has the keyboard, and not a web view in it.
fn has_keyboard() -> Option<bool> {
    let focus = w::HWND::GetFocus()?;
    Some(focus.GetWindowText().is_ok_and(|title| title == TITLE))
}

pub async fn a_video_stands_still_with_its_story(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    let clip = json!({
        "type": "media", "media_type": "video", "media_fit": "center_inside",
        "url": format!("{}/long.wav", ours.address),
        "video": { "show_controls": false, "autoplay": true, "muted": true, "loop": false },
    });
    let button = |name: &str, does: &str| {
        json!({ "size": { "width": "100%", "height": 50 }, "view": {
            "type": "label_button", "identifier": name, "button_click": [does],
            "label": { "type": "label", "text": name, "text_appearance": {
                "font_size": 14, "color": color("#000000"), "alignment": "center",
            } },
        } })
    };
    let page = json!({ "type": "linear_layout", "direction": "vertical", "items": [
        { "size": { "width": "100%", "height": 200 }, "view": {
            "type": "video_controller", "identifier": "videos", "view": clip,
        } },
        button("halt", "pager_pause"),
        button("resume", "pager_resume"),
    ] });
    let mut story = scene(json!({
        "type": "pager_controller", "identifier": "story",
        "view": { "type": "pager", "items": [{ "identifier": "one", "view": page }] },
    }));
    story["layout"]["presentation"]["default_placement"]["background_color"] = color("#00C000");
    run.open(story)?;
    run.until_loaded("the video has a place", |_| {
        web_views().iter().any(|view| view.IsWindowVisible())
    })
    .await?;
    // Pressed at once, so that the clip of two seconds has not ended.
    run.click(210., 285.)?;
    check(
        "a video without controls leaves the mouse to the scene",
        web_views().iter().all(|view| !view.IsWindowEnabled()),
    )?;
    run.wait(Duration::from_secs(4)).await;
    check("the video waits with its story", run.is_playing())?;

    let (x, y) = run.pixels(80., 80.)?;
    let beside = hands.color(x, y).await?;
    check(
        &format!("the scene shows beside a video, not {beside:?}"),
        is_near(beside, [0, 0xC0, 0]),
    )?;

    run.click(210., 335.)?;
    run.until("the video went on to its end", |run| !run.is_playing())
        .await
}

pub async fn a_page_has_the_corners_of_its_place(run: &mut Run<'_>, ours: &Server) -> Outcome {
    let mut view = web(&ours.page("round", "say('round')"));
    view["border"] = json!({ "radius": 60 });
    run.open(scene(view))?;
    run.until_loaded("the page loaded", |_| ours.heard("round"))
        .await?;
    run.until("its corners do not show and its edges do", |run| {
        !run.is_page_at(64., 64.) && run.is_page_at(210., 62.) && run.is_page_at(62., 210.)
    })
    .await
}

pub async fn a_layer_of_the_app_is_over_a_page(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    let script = "document.addEventListener('mousedown', () => say('page pressed'));\
                  say('below');";
    run.open(json!({ "html": html(&ours.page("below", script)) }))?;
    run.until_loaded("the page loaded", |_| ours.heard("below"))
        .await?;
    run.until("the page and its close button show", |run| {
        run.is_page_at(210., 210.) && run.is_page_at(336., 84.)
    })
    .await?;
    run.stage(|stage, _, cx| {
        stage.has_layer = true;
        cx.notify();
    })?;
    run.until("neither lies over the layer", |run| {
        !run.is_page_at(210., 210.) && !run.is_page_at(336., 84.) && run.is_page_at(80., 300.)
    })
    .await?;
    let (x, y) = run.pixels(210., 210.)?;
    hands.press(x, y).await?;
    run.until("the layer is pressed", |run| run.told("layer pressed"))
        .await?;
    run.stage(|stage, _, cx| {
        stage.has_layer = false;
        cx.notify();
    })?;
    run.until("the page is whole again", |run| {
        run.is_page_at(210., 210.) && run.is_page_at(336., 84.)
    })
    .await?;
    check("the page was not pressed", !ours.heard("page%20pressed"))
}

pub async fn a_page_shows_through_faint_colours_that_take_the_mouse(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    // Each of them lies at a side of the page, with a part of its width and an alpha.
    for (name, veils) in [
        ("whole", vec![("center", "100%", 0.5)]),
        ("halves", vec![("start", "50%", 0.5), ("end", "50%", 0.5)]),
        ("mixed", vec![("start", "50%", 1.), ("end", "50%", 0.5)]),
    ] {
        a_page_below_veils_takes_no_press(run, hands, ours, name, veils)
            .await
            .map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

async fn a_page_below_veils_takes_no_press(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
    name: &str,
    veils: Vec<(&str, &str, f32)>,
) -> Outcome {
    // The rules of the page forbid every style in its text, and a dialog is above all else in it.
    let script = format!(
        "const rules = document.createElement('meta'); \
         rules.httpEquiv = 'Content-Security-Policy'; rules.content = \"style-src 'none'\"; \
         document.head.append(rules); \
         const dialog = document.createElement('dialog'); \
         dialog.style.cssText = 'width: 100vw; height: 100vh; max-width: none; \
           max-height: none; margin: 0; padding: 0; border: 0; background: #00ff00'; \
         document.body.append(dialog); dialog.showModal(); \
         document.addEventListener('mousedown', () => say('{name} pressed')); \
         say('{name} veiled');"
    );
    let page = json!({
        "position": { "horizontal": "center", "vertical": "center" },
        "size": { "width": "100%", "height": "100%" },
        "view": web(&ours.page(name, &script)),
    });
    let veils = veils.into_iter().map(|(side, width, alpha)| {
        let mut red = color("#FF0000");
        red["default"]["alpha"] = json!(alpha);
        let lift = json!({ "type": "set", "key": "lifted", "value": true });
        json!({
            "position": { "horizontal": side, "vertical": "center" },
            "size": { "width": width, "height": "100%" },
            "view": {
                "type": "container", "items": [], "background_color": red,
                "event_handlers": [{ "type": "tap", "state_actions": [lift] }],
                "visibility": { "default": true, "invert_when_state_matches": {
                    "scope": ["lifted"], "value": { "equals": true },
                } },
            },
        })
    });
    let items: Vec<_> = [page].into_iter().chain(veils).collect();
    run.open(scene(json!({ "type": "state_controller", "view": {
        "type": "container", "items": items,
    } })))?;
    run.until_loaded("the page loaded", |_| {
        ours.heard(&format!("{name}%20veiled"))
    })
    .await?;
    let (x, y) = run.pixels(280., 210.)?;
    until_color(run, hands, (x, y), [128, 128, 0]).await?;
    hands.press(x, y).await?;
    until_color(run, hands, (x, y), [0, 255, 0]).await?;
    let pressed = format!("{name}%20pressed");
    check("the page was not pressed", !ours.heard(&pressed))?;
    hands.press(x, y).await?;
    run.until("the page is pressed again", |_| ours.heard(&pressed))
        .await
}

/// A page that says when it is pressed, and that opens a window as soon as it may.
fn page_that_feels(ours: &Server, name: &str) -> Value {
    web(&ours.page(
        name,
        &format!(
            "document.documentElement.style.background = '#00ff00'; \
             document.addEventListener('mousedown', () => say('{name} pressed')); \
             setInterval(() => window.open('https://example.com/{name}'), 100); \
             say('{name} up');"
        ),
    ))
}

/// Red that lets through what is under it. A tap on it shows the flag of [`with_flag`].
fn veil(kind: &str, alpha: f32) -> Value {
    let mut red = color("#FF0000");
    red["default"]["alpha"] = json!(alpha);
    let raise = json!({ "type": "set", "key": "raised", "value": true });
    let mut veil = json!({
        "type": kind, "background_color": red,
        "event_handlers": [{ "type": "tap", "state_actions": [raise] }],
    });
    match kind {
        "container" => veil["items"] = json!([]),
        "button_layout" => {
            veil["identifier"] = json!("veil");
            veil["view"] = json!({ "type": "empty_view" });
        }
        _ => {}
    }
    veil
}

fn at(horizontal: &str, width: &str, view: Value) -> Value {
    json!({
        "position": { "horizontal": horizontal, "vertical": "center" },
        "size": { "width": width, "height": "100%" },
        "view": view,
    })
}

/// A blue square at the top left of the scene, once something under a veil was tapped.
fn with_flag(view: Value) -> Value {
    json!({ "type": "state_controller", "view": { "type": "container", "items": [
        at("center", "100%", view),
        {
            "position": { "horizontal": "start", "vertical": "top" },
            "size": { "width": 20, "height": 20 },
            "view": {
                "type": "empty_view", "background_color": color("#0000FF"),
                "visibility": { "default": false, "invert_when_state_matches": {
                    "scope": ["raised"], "value": { "equals": true },
                } },
            },
        },
    ] } })
}

const FLAG: (f32, f32) = (70., 70.);
const BLUE: [u8; 3] = [0, 0, 255];

/// Presses the scene over a page, where the page is to hear nothing of it, and then `free`,
/// where nothing lies over the page.
async fn only_the_scene_is_pressed(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
    name: &str,
    veiled: (f32, f32),
    free: Option<(f32, f32)>,
) -> Outcome {
    let (x, y) = run.pixels(veiled.0, veiled.1)?;
    hands.press(x, y).await?;
    until_shows(run, hands, FLAG, BLUE)
        .await
        .map_err(|error| format!("the scene heard no tap: {error}"))?;
    run.wait(Duration::from_millis(200)).await;
    let pressed = format!("{name}%20pressed");
    let window = format!("https://example.com/{name}");
    check("the page was not pressed", !ours.heard(&pressed))?;
    check("the page may open no window", !run.told(&window))?;
    let Some((x, y)) = free else {
        return Ok(());
    };
    let (x, y) = run.pixels(x, y)?;
    hands.press(x, y).await?;
    run.until("the free part of the page is pressed", |run| {
        ours.heard(&pressed) && run.told(&window)
    })
    .await
}

pub async fn a_faint_layer_takes_the_mouse_where_it_lies(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    let half = |kind, alpha| vec![at("end", "50%", veil(kind, alpha))];
    let plain = |alpha| {
        let mut plain = veil("container", alpha);
        plain["event_handlers"].take();
        plain
    };
    let cases = [
        ("clear", half("container", 0.), true),
        ("faint", half("container", 0.5), true),
        ("solid", half("container", 1.), true),
        ("clearbutton", half("button_layout", 0.), true),
        ("faintbutton", half("button_layout", 0.5), true),
        (
            "several",
            vec![
                at("end", "75%", plain(0.5)),
                at("end", "50%", veil("container", 0.)),
            ],
            true,
        ),
        (
            "clearwhole",
            vec![at("center", "100%", veil("container", 0.))],
            false,
        ),
    ];
    for (name, veils, has_free_part) in cases {
        let page = at("center", "100%", page_that_feels(ours, name));
        let items: Vec<_> = [page].into_iter().chain(veils).collect();
        run.open(scene(with_flag(
            json!({ "type": "container", "items": items }),
        )))?;
        run.until_loaded("the page loaded", |_| ours.heard(&format!("{name}%20up")))
            .await?;
        let free = has_free_part.then_some((100., 210.));
        only_the_scene_is_pressed(run, hands, ours, name, (280., 210.), free)
            .await
            .map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

pub async fn a_faint_layer_takes_the_mouse_where_it_moved(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    // The veil lies 200 to 300 below the top of a page of 500, in a scene of 300.
    let below = json!({
        "position": { "horizontal": "center", "vertical": "top" },
        "margin": { "top": 200 },
        "size": { "width": "100%", "height": 100 },
        "view": veil("container", 0.5),
    });
    let page = at("center", "100%", page_that_feels(ours, "moved"));
    let content = json!({ "type": "linear_layout", "direction": "vertical", "items": [{
        "size": { "width": "100%", "height": 500 },
        "view": { "type": "container", "items": [page, below] },
    }] });
    run.open(scene(with_flag(json!({
        "type": "scroll_layout", "direction": "vertical", "view": content,
    }))))?;
    run.until_loaded("the page loaded", |_| ours.heard("moved%20up"))
        .await?;
    let green = [0, 255, 0];
    let veiled = [128, 128, 0];
    until_shows(run, hands, (280., 170.), green).await?;
    until_shows(run, hands, (280., 310.), veiled).await?;
    let (x, y) = run.pixels(280., 310.)?;
    hands.turn((x, y), co::WM::MOUSEWHEEL, -120, 1).await?;
    until_shows(run, hands, (280., 170.), veiled).await?;
    run.stage(|_, window, _| window.resize(size(px(520.), px(420.))))?;
    // The scene is in the middle of the window, so it went 50 to the right.
    until_shows(run, hands, (120., 170.), veiled).await?;
    let flag = (FLAG.0 + 50., FLAG.1);
    let outcome = async {
        let (x, y) = run.pixels(120., 170.)?;
        hands.press(x, y).await?;
        until_shows(run, hands, (flag.0, flag.1), BLUE).await?;
        check("the page was not pressed", !ours.heard("moved%20pressed"))?;
        let (x, y) = run.pixels(120., 300.)?;
        hands.press(x, y).await?;
        run.until("the page is pressed where the layer was", |_| {
            ours.heard("moved%20pressed")
        })
        .await
    }
    .await;
    run.stage(|_, window, _| window.resize(size(px(420.), px(420.))))?;
    outcome
}

/// Each turn moves the scene, and with it the page and what takes the mouse from it.
pub async fn a_faint_layer_loses_no_turn_of_the_wheel(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    const TIMES: usize = 40;
    let turns = [
        ("down", co::WM::MOUSEWHEEL, -120),
        ("up", co::WM::MOUSEWHEEL, 120),
        ("a bit down", co::WM::MOUSEWHEEL, -7),
        ("right", co::WM::MOUSEHWHEEL, 120),
        ("a bit left", co::WM::MOUSEHWHEEL, -7),
    ];
    let mut heard = Vec::new();
    // Where no page is under the layer, GPUI hears the mouse from Windows.
    for (name, width) in [("beside", "50%"), ("over", "100%")] {
        let items = [
            at("start", width, page_that_feels(ours, name)),
            at("end", "50%", veil("container", 0.5)),
        ];
        run.open(scene(json!({
            "type": "scroll_layout", "direction": "vertical", "view": {
                "type": "linear_layout", "direction": "vertical", "items": [{
                    "size": { "width": "100%", "height": 6000 },
                    "view": { "type": "container", "items": items },
                }],
            },
        })))?;
        run.until_loaded("the page loaded", |_| ours.heard(&format!("{name}%20up")))
            .await?;
        run.wait(Duration::from_millis(500)).await;
        let place = run.pixels(280., 210.)?;
        for (way, message, by) in turns {
            run.stage(|stage, _, _| stage.mouse.clear())?;
            hands.turn(place, message, by, TIMES).await?;
            run.wait(Duration::from_secs(1)).await;
            let mouse = run.stage(|stage, _, _| mem::take(&mut stage.mouse))?;
            eprintln!("{name}, {way}: {} of {TIMES}", mouse.len());
            heard.push((name, way, mouse));
        }
    }
    let (beside, over) = heard.split_at(turns.len());
    for ((_, way, beside), (_, _, over)) in beside.iter().zip(over) {
        check(
            &format!("{way}: all {TIMES} are heard beside a page"),
            beside.len() == TIMES,
        )?;
        check(
            &format!("{way}: over a page {over:?} is {beside:?}"),
            over == beside,
        )?;
    }
    Ok(())
}

/// Windows tells of a move also when only what lies under the mouse has changed.
pub async fn a_mouse_at_rest_on_a_faint_layer_leaves_the_keyboard_in_use(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    for (name, width) in [("near", "50%"), ("under", "100%")] {
        let items = [
            at("start", width, page_that_feels(ours, name)),
            at("end", "50%", veil("container", 0.5)),
        ];
        run.open(scene(json!({ "type": "container", "items": items })))?;
        run.until_loaded("the page loaded", |_| ours.heard(&format!("{name}%20up")))
            .await?;
        run.wait(Duration::from_millis(500)).await;
        let place = run.pixels(280., 210.)?;
        let elsewhere = run.pixels(290., 210.)?;
        hands.move_to(place).await?;
        let there = point(px(280.), px(210.));
        run.until("the mouse is there", |run| {
            run.stage(|_, window, _| window.mouse_position() == there)
                .unwrap_or(false)
        })
        .await?;
        run.stage(|_, window, cx| {
            window.defer(cx, |window, cx| {
                window.dispatch_keystroke(Keystroke::parse("tab").expect("a key"), cx);
            });
        })?;
        run.until("the keyboard is in use", Run::is_keyboard_in_use)
            .await?;
        hands.move_to(place).await?;
        run.wait(Duration::from_millis(500)).await;
        check(
            &format!("{name}: the keyboard is still in use"),
            run.is_keyboard_in_use(),
        )?;
        hands.move_to(elsewhere).await?;
        run.until("a real move is heard", |run| !run.is_keyboard_in_use())
            .await?;
    }
    Ok(())
}

pub async fn a_faint_layer_hears_all_buttons(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    const TIMES: usize = 3;
    let mut heard = Vec::new();
    for (name, width) in [("aside", "50%"), ("above", "100%")] {
        let items = [
            at("start", width, page_that_feels(ours, name)),
            at("end", "50%", veil("container", 0.5)),
        ];
        run.open(scene(json!({ "type": "container", "items": items })))?;
        run.until_loaded("the page loaded", |_| ours.heard(&format!("{name}%20up")))
            .await?;
        run.wait(Duration::from_millis(500)).await;
        let place = run.pixels(280., 210.)?;
        run.stage(|stage, _, _| stage.mouse.clear())?;
        for button in 0..5 {
            hands.press_often(place, button, TIMES).await?;
        }
        // No longer a press that follows on the last one.
        run.wait(Duration::from_secs(1)).await;
        hands.press_often(place, 4, 1).await?;
        run.wait(Duration::from_millis(500)).await;
        heard.push(run.stage(|stage, _, _| mem::take(&mut stage.mouse))?);
    }
    let [beside, over] = &heard[..] else {
        unreachable!();
    };
    eprintln!("{beside:#?}");
    let all = beside.len() == (5 * TIMES + 1) * 3;
    check("all buttons are heard beside a page", all)?;
    check(
        &format!("{over:#?} is what is heard beside a page"),
        over == beside,
    )
}

pub async fn the_disc_of_a_close_button_shows_once_over_its_page(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    let script = "document.documentElement.style.background = '#00ff00'; say('green');";
    run.open(json!({ "html": html(&ours.page("green", script)) }))?;
    run.until_loaded("the page loaded", |_| ours.heard("green"))
        .await?;
    // On the white disc of 70 %, above the cross.
    let at = run.pixels(336., 74.)?;
    until_color(run, hands, at, [179, 255, 179]).await
}

/// The same with a place in the coordinates of the window.
async fn until_shows(run: &mut Run<'_>, hands: &Hands, at: (f32, f32), wanted: [u8; 3]) -> Outcome {
    let at = run.pixels(at.0, at.1)?;
    until_color(run, hands, at, wanted).await
}

async fn until_color(run: &Run<'_>, hands: &Hands, (x, y): (i32, i32), wanted: [u8; 3]) -> Outcome {
    let mut found = [0; 3];
    for _ in 0..50 {
        found = hands.color(x, y).await?;
        if is_near(found, wanted) {
            return Ok(());
        }
        run.wait(Duration::from_millis(200)).await;
    }
    Err(format!("the page is {found:?} and not {wanted:?}"))
}

pub async fn a_page_opens_the_browser_for_the_user_only(
    run: &mut Run<'_>,
    hands: &Hands,
    ours: &Server,
) -> Outcome {
    let inner = ours.page(
        "inner",
        "document.body.innerHTML = '<a target=_blank href=\"https://example.com/link\" \
         style=\"position: fixed; inset: 0\">Go</a>'; say('inner ready');",
    );
    // The page keeps what the frame says to it, says it again, and says things of its own.
    let script = format!(
        "document.body.insertAdjacentHTML('beforeend', '<iframe src=\"{inner}\" style=\"position: \
         fixed; left: 0; top: 0; width: 100px; height: 100px\"></iframe>'); \
         const kept = []; \
         addEventListener('message', (event) => {{ if (event.data?.airship) \
           kept.push(event.data.airship); }}, true); \
         let tries = 0; \
         const again = setInterval(() => {{ \
           for (const said of kept) ipc.postMessage(said); \
           ipc.postMessage(JSON.stringify({{ kind: 'gesture' }})); \
           window.open('https://example.com/forced'); \
           if (++tries === 5) {{ clearInterval(again); say('tried'); }} \
         }}, 200);"
    );
    run.open(scene(web(&ours.page("outer", &script))))?;
    run.until_loaded("the page tried by itself", |_| {
        ours.heard("tried") && ours.heard("inner%20ready")
    })
    .await?;
    // A click also lets through what a page asked for just before it.
    run.wait(Duration::from_secs(1)).await;
    check("nothing opened", !run.told("OpenUrl"))?;
    let (x, y) = run.pixels(100., 100.)?;
    hands.press(x, y).await?;
    run.until("the link that the user pressed opened", |run| {
        run.told("https://example.com/link")
    })
    .await?;
    check("and only that", !run.told("forced"))
}

pub async fn an_html_message_ends_with_its_browser(run: &mut Run<'_>, ours: &Server) -> Outcome {
    run.open(json!({ "html": html(&ours.page("last", "say('last words')")) }))?;
    run.until_loaded("the page loaded", |_| ours.heard("last%20words"))
        .await?;
    apart::stop_browsers();
    run.until("the message closed", |run| run.told("Dismissed"))
        .await?;
    run.open(scene(web(&ours.page("next", "say('next words')"))))?;
    run.until_loaded("the next message shows", |_| ours.heard("next%20words"))
        .await
}

pub async fn a_page_needs_no_directory_that_the_browser_does_not_use(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    let unusable = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    shows_a_page_with(run, ours, &unusable).await
}

/// The directory that WebView2 takes when nobody names one.
fn beside_the_program() -> Result<PathBuf, String> {
    let mut program = env::current_exe().map_err(|error| error.to_string())?;
    program.as_mut_os_string().push(".WebView2");
    Ok(program)
}

pub async fn a_message_closes_without_the_directory_beside_the_program(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    let beside = beside_the_program()?;
    fs::create_dir_all(&beside).map_err(|error| error.to_string())?;
    rights(&beside, &["/deny", "*S-1-1-0:(OI)(CI)(W)"])?;
    let usable = Path::new(env!("CARGO_TARGET_TMPDIR")).join("webview-desktop");
    let outcome = closes_without_a_browser(run, ours, &usable, SHORT, false).await;
    all_browsers_end(run).await?;
    rights(&beside, &["/remove:d", "*S-1-1-0"])?;
    let _ = fs::remove_dir_all(beside);
    outcome
}

pub async fn a_page_shows_with_the_directory_beside_the_program(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    let beside = beside_the_program()?;
    let unusable = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let outcome = shows_a_page_with(run, ours, &unusable).await;
    let is_used = beside.join("EBWebView").is_dir();
    run.close()?;
    all_browsers_end(run).await?;
    // A program that looks for viruses may still hold a file of it.
    let _ = fs::remove_dir_all(beside);
    outcome?;
    check("the browser keeps its data beside the program", is_used)
}

pub async fn a_page_shows_where_nothing_may_be_deleted(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    let kept = Path::new(env!("CARGO_TARGET_TMPDIR")).join("webview-kept");
    fs::create_dir_all(&kept).map_err(|error| error.to_string())?;
    rights(&kept, &["/deny", "*S-1-1-0:(OI)(CI)(DE,DC)"])?;
    let outcome = shows_a_page_with(run, ours, &kept).await;
    run.close()?;
    all_browsers_end(run).await?;
    rights(&kept, &["/remove:d", "*S-1-1-0"])?;
    // A program that looks for viruses may still hold a file of it.
    let _ = fs::remove_dir_all(kept);
    outcome
}

async fn shows_a_page_with(run: &mut Run<'_>, ours: &Server, directory: &Path) -> Outcome {
    let page = html(&ours.page("data", "say('data')"));
    run.stage(|stage, window, cx| {
        let content = WebContent::new(cx).data_directory(directory);
        let before = mem::replace(&mut stage.services, Rc::new(Services(content)));
        stage.open(json!({ "html": page }), window, cx);
        stage.services = before;
    })?;
    run.until_loaded("the page loaded", |_| ours.heard("say?data"))
        .await
}

async fn all_browsers_end(run: &mut Run<'_>) -> Outcome {
    apart::stop_browsers();
    run.until("the browsers of before ended", |_| {
        apart::browsers().is_empty()
    })
    .await
}

/// Changes who may do what with a directory.
fn rights(directory: &Path, change: &[&str]) -> Outcome {
    let is_changed = Command::new("icacls.exe")
        .arg(directory)
        .args(change)
        .creation_flags(co::CREATE::NO_WINDOW.raw())
        .output()
        .is_ok_and(|output| output.status.success());
    check(
        &format!("{change:?} of {}", directory.display()),
        is_changed,
    )
}

/// A browser that cannot use its directory asks the user about it, and WebView2 waits a minute
/// for an answer.
pub async fn an_html_message_without_a_browser_closes(run: &mut Run<'_>, ours: &Server) -> Outcome {
    let nowhere = Path::new(env!("CARGO_TARGET_TMPDIR")).join("webview-nowhere");
    let closed = nowhere.join("closed");
    fs::create_dir_all(&closed).map_err(|error| error.to_string())?;
    rights(&closed, &["/deny", "*S-1-1-0:(OI)(CI)(W)"])?;
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");

    // A browser that starts holds the app until it gives up. Only the one that finds out about the
    // long path by itself has to.
    for (what, directory, limit, may_start) in [
        ("a file", file.clone(), SHORT, false),
        ("below a file", file.join("inner"), SHORT, false),
        ("closed", closed, SHORT, false),
        (
            "too long",
            too_long(&nowhere),
            Duration::from_secs(15),
            true,
        ),
    ] {
        closes_without_a_browser(run, ours, &directory, limit, may_start)
            .await
            .map_err(|error| format!("{what}: {error}"))?;
    }
    Ok(())
}

/// How long a message may take to close when no browser had to find out that it cannot start.
const SHORT: Duration = Duration::from_secs(5);

async fn closes_without_a_browser(
    run: &mut Run<'_>,
    ours: &Server,
    directory: &Path,
    limit: Duration,
    may_start: bool,
) -> Outcome {
    all_browsers_end(run).await?;
    run.stage(|stage, _, cx| {
        let content = WebContent::new(cx).data_directory(directory);
        stage.services = Rc::new(Services(content));
    })?;
    let started = apart::watch_for_a_browser();
    run.open(json!({ "html": html(&ours.page("never", "")) }))?;
    let began = Instant::now();
    run.until("the message closed", |run| run.told("Dismissed"))
        .await?;
    let took = began.elapsed();
    eprintln!("closed after {took:?}");
    check(&format!("closed after {took:?}"), took < limit)?;
    let has_started = started.load(Ordering::Relaxed);
    check(
        &format!("a browser starts: {has_started}"),
        has_started == may_start,
    )?;
    let left = apart::browsers();
    check(&format!("{left:?} stay"), left.is_empty())
}

/// The app can use a browser of its own for something else, which asks the user something while the
/// one of a page starts.
pub async fn the_browser_of_somebody_else_may_ask_the_user(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    all_browsers_end(run).await?;
    let place = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let beside = place.join("webview-other");
    let other = apart::start_another_browser(&beside);
    let other = other.map_err(|error| error.to_string())?;
    // The browser of the page asks the user too, so that the app looks at all the boxes.
    let unusable = too_long(&place.join("webview-nowhere"));
    run.stage(|stage, _, cx| {
        let content = WebContent::new(cx).data_directory(unusable);
        stage.services = Rc::new(Services(content));
    })?;
    run.open(json!({ "html": html(&ours.page("never", "")) }))?;
    let outcome = run
        .until("the message closed", |run| run.told("Dismissed"))
        .await;
    let other = other.join().expect("no panic");
    let mut other = other.map_err(|error| error.to_string())?;
    let still_runs = matches!(other.try_wait(), Ok(None));
    let _ = other.kill().and_then(|()| other.wait());
    let _ = fs::remove_dir_all(beside);
    outcome?;
    check("the other browser still asks the user", still_runs)
}

/// Longer than a path of the browser may be.
fn too_long(directory: &Path) -> PathBuf {
    directory.join("a".repeat(120)).join("b".repeat(120))
}

fn html(url: &str) -> Value {
    json!({
        "url": url, "width": 300, "height": 300, "border_radius": 0,
        "background_color": "#ffffffff", "dismiss_button_color": "#ff000000",
    })
}

/// The browser gives a colour back with small differences.
fn is_near(found: [u8; 3], wanted: [u8; 3]) -> bool {
    found.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 6)
}

impl Run<'_> {
    /// A click on what GPUI draws, in the coordinates of the window.
    fn click(&mut self, x: f32, y: f32) -> Outcome {
        self.stage(|_, window, cx| {
            let position = point(px(x), px(y));
            let button = MouseButton::Left;
            let modifiers = Modifiers::default();
            let down = MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                };
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            });
        })
    }

    fn is_keyboard_in_use(&mut self) -> bool {
        self.stage(|_, window, _| window.last_input_was_keyboard())
            .unwrap_or(false)
    }

    /// The pixel of the window's inside at this place.
    fn pixels(&mut self, x: f32, y: f32) -> Result<(i32, i32), String> {
        let scale = self.stage(|_, window, _| window.scale_factor())?;
        #[expect(clippy::cast_possible_truncation, reason = "a small window")]
        let to_pixel = |at: f32| (at * scale) as i32;
        Ok((to_pixel(x), to_pixel(y)))
    }

    /// Whether a web view shows at this place.
    fn is_page_at(&mut self, x: f32, y: f32) -> bool {
        let Ok((x, y)) = self.pixels(x, y) else {
            return false;
        };
        web_views()
            .iter()
            .any(|view| view.IsWindowVisible() && shows_at(view, x, y).unwrap_or(false))
    }

    async fn wait(&self, time: Duration) {
        self.cx.background_executor().timer(time).await;
    }
}

/// `x` and `y` are pixels of the inside of the window around `view`.
fn shows_at(view: &w::HWND, x: i32, y: i32) -> w::SysResult<bool> {
    let at = view.GetParent()?.ClientToScreen(w::POINT { x, y })?;
    let place = view.GetWindowRect()?;
    let is_inside =
        (place.left..place.right).contains(&at.x) && (place.top..place.bottom).contains(&at.y);
    let region = w::HRGN::CreateRectRgn(w::RECT::default())?;
    // Windows says that there is no region with an error.
    let is_cut_off = view.GetWindowRgn(&region).is_ok()
        && !region.PtInRegion(at.x - place.left, at.y - place.top);
    Ok(is_inside && !is_cut_off)
}
