use airship_gpui::layout::model::{MediaFit, MediaType, VideoOptions};
use airship_webview::player::{Player, PlayerEvent, PlayerSettings, parse_event};
use serde_json::{Value, json};

const YOUTUBE_SCENE: &str =
    include_str!("../../airship-layout/tests/fixtures/messages/modal-youtube-video-modal.json");

fn options(video: Value) -> VideoOptions {
    serde_json::from_value(video).expect("video options")
}

/// The first media view of a scene, wherever it is.
fn media(value: &Value) -> Option<&Value> {
    match value {
        Value::Object(fields) if fields.get("type") == Some(&json!("media")) => Some(value),
        Value::Object(fields) => fields.values().find_map(media),
        Value::Array(items) => items.iter().find_map(media),
        _ => None,
    }
}

/// The settings object of a player page.
fn config(page: &str) -> Value {
    let line = page
        .lines()
        .find_map(|line| line.trim().strip_prefix("const config = "))
        .expect("the settings of the page");
    serde_json::from_str(line.trim_end_matches(';')).expect("JSON")
}

#[test]
fn the_video_of_the_youtube_scene_plays_as_the_scene_says() {
    let scene: Value = serde_json::from_str(YOUTUBE_SCENE).expect("the scene");
    let media = media(&scene).expect("a media view");
    let url = media["url"].as_str().expect("its address");

    let settings = PlayerSettings::of(&options(media["video"].clone()));
    let player = Player::of(MediaType::Youtube, url);

    assert_eq!(
        settings,
        PlayerSettings {
            controls: true,
            autoplay: false,
            muted: true,
            loops: false,
            restarts: false,
        }
    );
    assert_eq!(
        player,
        Some(Player::Youtube {
            video_id: "l9bXcLw2u44".into()
        })
    );
}

#[test]
fn what_a_video_does_not_say_is_off() {
    assert_eq!(
        PlayerSettings::of(&options(json!({}))),
        PlayerSettings {
            controls: false,
            autoplay: false,
            muted: false,
            loops: false,
            restarts: false,
        }
    );
}

#[test]
fn each_setting_of_a_video_is_read() {
    let all = options(json!({
        "show_controls": true, "autoplay": true, "muted": true, "loop": true,
        "auto_reset_position": true,
    }));

    assert_eq!(
        PlayerSettings::of(&all),
        PlayerSettings {
            controls: true,
            autoplay: true,
            muted: true,
            loops: true,
            restarts: true,
        }
    );
}

#[test]
fn a_video_that_plays_by_itself_without_controls_restarts_unless_it_says_otherwise() {
    let silent = options(json!({ "autoplay": true }));
    let with_controls = options(json!({ "autoplay": true, "show_controls": true }));
    let told_not_to = options(json!({ "autoplay": true, "auto_reset_position": false }));

    assert!(PlayerSettings::of(&silent).restarts);
    assert!(!PlayerSettings::of(&with_controls).restarts);
    assert!(!PlayerSettings::of(&told_not_to).restarts);
}

#[test]
fn the_mouse_is_for_the_scene_behind_a_video_that_has_no_controls() {
    let bare = PlayerSettings::default();
    let controls = PlayerSettings {
        controls: true,
        ..bare
    };
    let page = Player::Page {
        url: "https://example.com/watch".into(),
    };
    for player in [
        Player::of(MediaType::Video, "https://example.com/a.mp4"),
        Player::of(MediaType::Vimeo, "https://player.vimeo.com/video/1"),
        Player::of(MediaType::Youtube, "https://www.youtube.com/embed/abc"),
    ] {
        let player = player.expect("a player");
        assert!(!player.takes_mouse(bare), "{player:?}");
        assert!(player.takes_mouse(controls), "{player:?}");
    }
    assert!(page.takes_mouse(bare));
}

#[test]
fn an_image_has_no_player() {
    assert_eq!(
        Player::of(MediaType::Image, "https://example.com/a.png"),
        None
    );
}

#[test]
fn a_video_file_is_played_from_its_address() {
    assert_eq!(
        Player::of(MediaType::Video, "https://example.com/a.mp4"),
        Some(Player::File {
            url: "https://example.com/a.mp4".into()
        })
    );
}

#[test]
fn a_youtube_address_without_a_video_is_shown_as_the_page_it_is() {
    let url = "https://www.youtube.com/watch?v=l9bXcLw2u44";

    assert_eq!(
        Player::of(MediaType::Youtube, url),
        Some(Player::Page { url: url.into() })
    );
}

#[test]
fn a_page_that_is_shown_as_it_is_has_no_player_page() {
    let player = Player::Page {
        url: "https://www.youtube.com/watch?v=l9bXcLw2u44".into(),
    };

    assert_eq!(
        player.page(PlayerSettings::default(), MediaFit::CenterInside),
        None
    );
}

#[test]
fn the_page_of_a_youtube_video_knows_the_video_and_the_settings() {
    let player = Player::Youtube {
        video_id: "l9bXcLw2u44".into(),
    };
    let settings = PlayerSettings {
        controls: true,
        muted: true,
        ..PlayerSettings::default()
    };

    let page = player
        .page(settings, MediaFit::CenterInside)
        .expect("a page");

    assert_eq!(
        config(&page),
        json!({
            "kind": "youtube", "videoId": "l9bXcLw2u44",
            "controls": true, "autoplay": false, "muted": true, "loop": false,
            "fit": "contain",
        })
    );
}

#[test]
fn the_page_of_a_video_file_knows_the_file_and_the_settings() {
    let player = Player::File {
        url: "https://example.com/a.mp4".into(),
    };
    let settings = PlayerSettings {
        autoplay: true,
        loops: true,
        restarts: true,
        ..PlayerSettings::default()
    };

    let page = player
        .page(settings, MediaFit::CenterInside)
        .expect("a page");

    assert_eq!(
        config(&page),
        json!({
            "kind": "file", "url": "https://example.com/a.mp4",
            "controls": false, "autoplay": true, "muted": false, "loop": true,
            "fit": "contain",
        })
    );
}

#[test]
fn a_background_video_fills_its_place() {
    let player = Player::File {
        url: "https://example.com/a.mp4".into(),
    };

    let page = player
        .page(PlayerSettings::default(), MediaFit::CenterCrop)
        .expect("a page");

    assert_eq!(config(&page)["fit"], json!("cover"));
}

#[test]
fn a_vimeo_address_gets_the_settings_and_keeps_what_else_it_says() {
    let player = Player::of(
        MediaType::Vimeo,
        "https://player.vimeo.com/video/123456?h=abc&autoplay=1&loop=1",
    )
    .expect("a player");
    let settings = PlayerSettings {
        controls: true,
        muted: true,
        ..PlayerSettings::default()
    };

    let page = player
        .page(settings, MediaFit::CenterInside)
        .expect("a page");

    assert_eq!(
        config(&page)["url"],
        json!(
            "https://player.vimeo.com/video/123456?h=abc&autoplay=0&loop=0&controls=1&muted=1&playsinline=1"
        )
    );
}

#[test]
fn an_address_cannot_leave_its_place_in_the_page() {
    let url = "https://example.com/a.mp4?</script><script>alert(1)</script>";
    let player = Player::File { url: url.into() };

    let page = player
        .page(PlayerSettings::default(), MediaFit::CenterInside)
        .expect("a page");

    assert!(!page.contains("</script><script>alert"));
    assert_eq!(config(&page)["url"], json!(url));
}

#[test]
fn the_messages_of_a_player_page_are_read() {
    assert_eq!(
        parse_event(r#"{"player":"ready","playing":false,"muted":true}"#),
        Some(PlayerEvent::Ready {
            is_playing: false,
            is_muted: true
        })
    );
    assert_eq!(
        parse_event(r#"{"player":"playing"}"#),
        Some(PlayerEvent::Playing)
    );
    assert_eq!(
        parse_event(r#"{"player":"paused"}"#),
        Some(PlayerEvent::Paused)
    );
    assert_eq!(
        parse_event(r#"{"player":"ended"}"#),
        Some(PlayerEvent::Ended)
    );
    assert_eq!(
        parse_event(r#"{"player":"muted","muted":true}"#),
        Some(PlayerEvent::Muted(true))
    );
    assert_eq!(
        parse_event(r#"{"player":"failed","reason":"no such file"}"#),
        Some(PlayerEvent::Failed("no such file".into()))
    );
}

#[test]
fn other_messages_are_not_from_a_player() {
    assert_eq!(parse_event("uairship://close"), None);
    assert_eq!(parse_event(r#"{"player":"dancing"}"#), None);
    assert_eq!(parse_event(r#"{"player":"ready"}"#), None);
    assert_eq!(parse_event("{}"), None);
}

#[test]
fn a_video_fills_its_place_as_the_web_sdk_does() {
    let player = Player::File {
        url: "https://example.com/clip.mp4".into(),
    };
    for (fit, style) in [
        (MediaFit::CenterInside, "contain"),
        (MediaFit::Center, "contain"),
        (MediaFit::Stretch, "contain"),
        (MediaFit::CenterCrop, "cover"),
        (MediaFit::FitCrop, "cover"),
    ] {
        let page = player.page(PlayerSettings::default(), fit);
        assert_eq!(config(&page.expect("a page"))["fit"], style);
    }
}
