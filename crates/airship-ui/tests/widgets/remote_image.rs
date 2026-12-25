use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use airship_ui::{ImageLoader, ImageState, LoadedImage, RemoteImage, RemoteImageEvent};
use futures::{FutureExt, channel::oneshot};
use gpui::{
    AppContext, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, Size, Styled,
    TestAppContext, VisualTestContext, div, px, size,
};

use crate::{Stage, stage};

const PNG: &[u8] = include_bytes!("../fixtures/red.png");
const JPEG: &[u8] = include_bytes!("../fixtures/red.jpg");
const WEBP: &[u8] = include_bytes!("../fixtures/red.webp");
/// Two frames, shown for 200 ms and 50 ms.
const GIF: &[u8] = include_bytes!("../fixtures/blink.gif");
const SVG: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="#f00"/></svg>"##;

type Reply = oneshot::Sender<gpui::Result<Vec<u8>>>;

/// Requests that wait for the test to answer them.
#[derive(Clone, Default)]
struct Server(Arc<Mutex<Vec<(String, Reply)>>>);

impl Server {
    fn loader(&self) -> ImageLoader {
        let requests = self.0.clone();
        Arc::new(move |url| {
            let (reply, response) = oneshot::channel();
            requests
                .lock()
                .expect("no test panicked")
                .push((url, reply));
            async move { response.await? }.boxed()
        })
    }

    fn take(&self) -> (String, Reply) {
        self.0
            .lock()
            .expect("no test panicked")
            .pop()
            .expect("a request")
    }

    fn answer(&self, bytes: &[u8], cx: &mut VisualTestContext) {
        self.take().1.send(Ok(bytes.to_vec())).ok();
        cx.run_until_parked();
    }
}

fn show<'a>(
    server: &Server,
    cx: &'a mut TestAppContext,
) -> (Entity<RemoteImage>, &'a mut VisualTestContext) {
    let loader = server.loader();
    let (stage, cx) = stage(
        cx,
        move |_, cx| cx.new(|cx| RemoteImage::new("https://example.com/a", loader, cx)),
        |image: &mut Entity<RemoteImage>, _, _| {
            let framed = div().debug_selector(|| "image".into()).child(image.clone());
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(framed)
                .into_any_element()
        },
    );
    let image = stage.read_with(cx, |stage: &Stage<_>, _| stage.state.clone());
    (image, cx)
}

fn drawn(cx: &mut VisualTestContext) -> Size<Pixels> {
    cx.debug_bounds("image").expect("the image is drawn").size
}

#[gpui::test]
fn every_format_loads_at_its_natural_size(cx: &mut TestAppContext) {
    for bytes in [PNG, JPEG, WEBP, GIF, SVG] {
        let server = Server::default();
        let (image, cx) = show(&server, cx);
        assert_eq!(
            image.read_with(cx, |image, _| image.state()),
            ImageState::Loading
        );
        server.answer(bytes, cx);
        assert_eq!(
            image.read_with(cx, |image, _| image.state()),
            ImageState::Ready
        );
        assert_eq!(drawn(cx), size(px(8.), px(4.)));
    }
}

#[gpui::test]
fn the_height_follows_the_width(cx: &mut TestAppContext) {
    let server = Server::default();
    let (image, cx) = show(&server, cx);
    server.answer(PNG, cx);
    image.update(cx, |image, cx| {
        image.set_style(|style| style.w(px(100.)), cx)
    });
    cx.run_until_parked();
    assert_eq!(drawn(cx), size(px(100.), px(50.)));
}

#[gpui::test]
fn placeholders_show_while_loading_and_after_a_failure(cx: &mut TestAppContext) {
    let server = Server::default();
    let (image, cx) = show(&server, cx);
    let mut events = cx.events(&image);
    let placeholder = |name: &'static str| {
        move |_: &mut gpui::Window, _: &mut gpui::App| {
            div()
                .debug_selector(move || name.into())
                .size(px(10.))
                .into_any_element()
        }
    };
    image.update(cx, |image, cx| {
        image.set_loading(placeholder("loading"), cx);
        image.set_fallback(placeholder("fallback"), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("loading").is_some());

    server.answer(b"<html>not found</html>", cx);
    assert_eq!(
        image.read_with(cx, |image, _| image.state()),
        ImageState::Failed
    );
    assert!(cx.debug_bounds("fallback").is_some());
    assert!(cx.debug_bounds("loading").is_none());
    assert!(matches!(events.try_recv(), Ok(RemoteImageEvent::Failed(_))));

    image.update(cx, |image, cx| image.reload(cx));
    server.answer(PNG, cx);
    assert!(cx.debug_bounds("fallback").is_none());
    assert_eq!(events.try_recv().ok(), Some(RemoteImageEvent::Loaded));
}

#[gpui::test]
fn only_a_new_url_loads_again(cx: &mut TestAppContext) {
    let server = Server::default();
    let (image, cx) = show(&server, cx);
    server.answer(PNG, cx);
    image.update(cx, |image, cx| image.set_url("https://example.com/a", cx));
    cx.run_until_parked();
    assert!(server.0.lock().expect("no test panicked").is_empty());

    image.update(cx, |image, cx| image.set_url("https://example.com/b", cx));
    let (_, stale) = server.take();
    image.update(cx, |image, cx| image.set_url("https://example.com/c", cx));
    let (url, reply) = server.take();
    assert_eq!(url, "https://example.com/c");
    cx.run_until_parked();
    assert!(stale.is_canceled(), "the old request is dropped");
    reply.send(Ok(SVG.to_vec())).ok();
    cx.run_until_parked();
    assert_eq!(
        image.read_with(cx, |image, _| image.state()),
        ImageState::Ready
    );
}

#[gpui::test]
fn animations_advance_by_the_delay_of_each_frame(cx: &mut TestAppContext) {
    let server = Server::default();
    let (image, cx) = show(&server, cx);
    server.answer(GIF, cx);
    let frames = Arc::new(Mutex::new(0));
    let _counting = cx.update(|_, cx| {
        let frames = frames.clone();
        cx.observe(&image, move |_, _| {
            *frames.lock().expect("no test panicked") += 1
        })
    });
    let shown_after = |ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        *frames.lock().expect("no test panicked")
    };
    assert_eq!(shown_after(190), 0);
    assert_eq!(shown_after(10), 1);
    assert_eq!(shown_after(50), 2);
    assert_eq!(shown_after(190), 2);
    assert_eq!(shown_after(10), 3);
}

#[gpui::test]
fn a_loaded_image_is_there_in_the_first_frame(cx: &mut TestAppContext) {
    let server = Server::default();
    let loader = server.loader();
    let loaded = LoadedImage::decode(PNG.to_vec()).unwrap();
    let expected = {
        let (image, cx) = show(&server, cx);
        server.answer(PNG, cx);
        image.read_with(cx, |image, _| image.natural_size())
    };
    let (stage, cx) = stage(
        cx,
        move |_, cx| {
            [(); 2].map(|()| {
                let (loaded, loader) = (loaded.clone(), loader.clone());
                cx.new(|cx| RemoteImage::loaded("https://example.com/a", loaded, loader, cx))
            })
        },
        |images: &mut [Entity<RemoteImage>; 2], _, _| {
            div().children(images.clone()).into_any_element()
        },
    );
    let images = stage.read_with(cx, |stage: &Stage<_>, _| stage.state.clone());
    for image in &images {
        let (state, size) = image.read_with(cx, |image, _| (image.state(), image.natural_size()));
        assert_eq!((state, size), (ImageState::Ready, expected));
    }
    assert!(server.0.lock().unwrap().is_empty(), "nothing is asked for");

    images[0].update(cx, |image, cx| image.set_url("https://example.com/b", cx));
    assert_eq!(server.take().0, "https://example.com/b");
    assert_eq!(
        images[1].read_with(cx, |image, _| image.state()),
        ImageState::Ready
    );
}
