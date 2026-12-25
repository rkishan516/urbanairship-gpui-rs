//! Runs the script of a player page in Node, with a stand-in for the video element, for YouTube's
//! player or for Vimeo's, which records what is done to it. Without Node on the path the tests say so and pass.

use std::path::PathBuf;
use std::process::Command;

use airship_gpui::layout::model::MediaFit;
use airship_webview::player::{Player, PlayerCommand, PlayerEvent, PlayerSettings, parse_event};
use serde_json::{Value, json};

const PAGE: &str = r#"
globalThis.window = globalThis;
globalThis.posted = [];
globalThis.ipc = { postMessage: (message) => posted.push(message) };
globalThis.setInterval = (tick) => { globalThis.tick = tick; };
const timers = new Map();
globalThis.setTimeout = (act) => { timers.set(timers.size + 1, act); return timers.size; };
globalThis.clearTimeout = (timer) => { if (timers.has(timer)) timers.set(timer, () => {}); };
const later = () => { for (const [timer, act] of timers) { timers.set(timer, () => {}); act(); } };
const listeners = {};
const fire = (type) => (listeners[type] || []).forEach((listener) => listener());
const video = {
  style: {}, paused: true, ended: false, muted: false, currentTime: 12, error: null,
  addEventListener(type, listener) { (listeners[type] ||= []).push(listener); },
  play() { this.paused = false; fire("play"); return Promise.resolve(); },
  pause() { this.paused = true; fire("pause"); },
};
const youtube = {
  state: 5, muted: false, calls: [],
  getPlayerState() { return this.state; },
  isMuted() { return this.muted; },
  playVideo() { this.calls.push("play"); },
  pauseVideo() { this.calls.push("pause"); },
  mute() { this.calls.push("mute"); },
  unMute() { this.calls.push("unmute"); },
  seekTo(seconds) { this.calls.push("seek " + seconds); },
};
globalThis.YT = {
  PlayerState: { ENDED: 0, PLAYING: 1, PAUSED: 2 },
  Player: function (place, options) { globalThis.asked = { place, ...options }; return youtube; },
};
const heardByVimeo = {};
const vimeo = {
  paused: true, muted: false, calls: [],
  on(type, listener) { heardByVimeo[type] = listener; },
  ready: () => Promise.resolve(),
  getPaused() { return Promise.resolve(this.paused); },
  getMuted() { return Promise.resolve(this.muted); },
  setMuted(muted) {
    this.calls.push(muted ? "mute" : "unmute");
    this.muted = muted;
    // Vimeo tells every change of the sound, also one that the page asked for.
    heardByVimeo.volumechange({ volume: 1, muted });
    return Promise.resolve(muted);
  },
};
globalThis.Vimeo = { Player: function () { return vimeo; } };
const loaded = [];
globalThis.document = {
  createElement: (name) => (name === "video" ? video : { name }),
  body: { appendChild: (element) => { globalThis.shown = element; } },
  head: { appendChild: (element) => { loaded.push(element.src); globalThis.script = element; } },
};
const report = (value) => console.log(JSON.stringify(value));
"#;

fn settings() -> PlayerSettings {
    PlayerSettings {
        controls: true,
        autoplay: true,
        muted: true,
        loops: true,
        restarts: false,
    }
}

fn file() -> Player {
    Player::File {
        url: "https://example.com/a.mp4".into(),
    }
}

fn youtube() -> Player {
    Player::Youtube {
        video_id: "l9bXcLw2u44".into(),
    }
}

fn vimeo() -> Player {
    Player::Vimeo {
        url: "https://player.vimeo.com/video/1".into(),
    }
}

/// What the page of `player` printed with `report(..)` after it ran `calls`.
fn run(name: &str, player: &Player, settings: PlayerSettings, calls: &str) -> Option<Value> {
    let page = player
        .page(settings, MediaFit::CenterInside)
        .expect("a page");
    let (_, script) = page.split_once("<script>").expect("a script");
    let (script, _) = script.split_once("</script>").expect("its end");
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.js"));
    std::fs::write(&file, format!("{PAGE}\n{script}\n{calls}\n")).expect("the script file");
    let output = match Command::new("node").arg(&file).output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("skipped, Node did not start: {error}");
            return None;
        }
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout);
    Some(serde_json::from_str(printed.trim()).expect("one line of JSON"))
}

fn events(posted: &Value) -> Vec<PlayerEvent> {
    posted
        .as_array()
        .expect("a list of messages")
        .iter()
        .map(|message| {
            let message = message.as_str().expect("text");
            parse_event(message).unwrap_or_else(|| panic!("{message} is not an event"))
        })
        .collect()
}

/// A script that runs `commands` one after the other.
fn asks(commands: &[PlayerCommand]) -> String {
    commands.iter().map(|it| it.script()).collect()
}

#[test]
fn a_video_file_is_shown_with_the_settings_of_the_scene() {
    let Some(page) = run(
        "file_settings",
        &file(),
        settings(),
        "report({ shown: shown === video, src: video.src, controls: video.controls, \
         autoplay: video.autoplay, muted: video.muted, loop: video.loop, \
         inline: video.playsInline, fit: video.style.objectFit, \
         filter: video.style.filter });",
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({
            "shown": true, "src": "https://example.com/a.mp4", "controls": true,
            "autoplay": true, "muted": true, "loop": true, "inline": true, "fit": "contain",
            "filter": "brightness(1)",
        })
    );
}

#[test]
fn a_video_file_without_settings_has_no_controls_and_waits() {
    let Some(page) = run(
        "file_defaults",
        &file(),
        PlayerSettings::default(),
        "report([video.controls, video.autoplay, video.muted, video.loop]);",
    ) else {
        return;
    };

    assert_eq!(page, json!([false, false, false, false]));
}

#[test]
fn the_page_of_a_video_file_says_what_the_video_does() {
    let Some(page) = run(
        "file_events",
        &file(),
        PlayerSettings::default(),
        r#"
        fire("canplay");
        video.play();
        video.pause();
        video.muted = true;
        fire("volumechange");
        fire("volumechange");
        video.ended = true;
        fire("pause");
        fire("ended");
        report(posted);
        "#,
    ) else {
        return;
    };

    assert_eq!(
        events(&page),
        vec![
            PlayerEvent::Ready {
                is_playing: false,
                is_muted: false
            },
            PlayerEvent::Playing,
            PlayerEvent::Paused,
            PlayerEvent::Muted(true),
            PlayerEvent::Ended,
        ]
    );
}

#[test]
fn a_video_file_that_does_not_load_fails_with_the_reason() {
    let Some(page) = run(
        "file_error",
        &file(),
        PlayerSettings::default(),
        r#"
        video.error = { message: "no such file" };
        fire("error");
        report(posted);
        "#,
    ) else {
        return;
    };

    assert_eq!(
        events(&page),
        vec![PlayerEvent::Failed("no such file".into())]
    );
}

#[test]
fn the_commands_of_the_app_reach_a_video_file() {
    let calls = format!(
        r#"
        const seen = [];
        {play}
        seen.push(video.paused);
        {pause}
        seen.push(video.paused);
        {mute}
        seen.push(video.muted);
        {unmute}
        seen.push(video.muted);
        {restart}
        seen.push(video.currentTime);
        report(seen);
        "#,
        play = PlayerCommand::Play.script(),
        pause = PlayerCommand::Pause.script(),
        mute = PlayerCommand::SetMuted(true).script(),
        unmute = PlayerCommand::SetMuted(false).script(),
        restart = PlayerCommand::Restart.script(),
    );

    let Some(page) = run("file_commands", &file(), PlayerSettings::default(), &calls) else {
        return;
    };

    assert_eq!(page, json!([false, true, true, false, 0]));
}

#[test]
fn youtube_is_asked_for_the_video_with_the_settings_of_the_scene() {
    let Some(page) = run(
        "youtube_settings",
        &youtube(),
        settings(),
        r#"
        onYouTubeIframeAPIReady();
        report({ loaded, video: asked.videoId, how: asked.playerVars });
        "#,
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({
            "loaded": ["https://www.youtube.com/iframe_api"],
            "video": "l9bXcLw2u44",
            "how": {
                "playsinline": 1, "rel": 0, "controls": 1, "autoplay": 1, "mute": 1, "loop": 1,
                "playlist": "l9bXcLw2u44",
            },
        })
    );
}

#[test]
fn a_youtube_video_without_settings_has_no_controls_and_waits() {
    let Some(page) = run(
        "youtube_defaults",
        &youtube(),
        PlayerSettings::default(),
        r#"
        onYouTubeIframeAPIReady();
        report(asked.playerVars);
        "#,
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({ "playsinline": 1, "rel": 0, "controls": 0, "autoplay": 0, "mute": 0, "loop": 0 })
    );
}

#[test]
fn the_page_of_a_youtube_video_says_what_the_video_does() {
    let Some(page) = run(
        "youtube_events",
        &youtube(),
        PlayerSettings::default(),
        r#"
        onYouTubeIframeAPIReady();
        youtube.muted = true;
        asked.events.onReady();
        asked.events.onStateChange({ data: 3 });
        asked.events.onStateChange({ data: YT.PlayerState.PLAYING });
        asked.events.onStateChange({ data: YT.PlayerState.PAUSED });
        tick();
        youtube.muted = false;
        tick();
        asked.events.onStateChange({ data: YT.PlayerState.ENDED });
        asked.events.onError({ data: 150 });
        report(posted);
        "#,
    ) else {
        return;
    };

    assert_eq!(
        events(&page),
        vec![
            PlayerEvent::Ready {
                is_playing: false,
                is_muted: true
            },
            PlayerEvent::Playing,
            PlayerEvent::Paused,
            PlayerEvent::Muted(false),
            PlayerEvent::Ended,
            PlayerEvent::Failed("YouTube error 150".into()),
        ]
    );
}

#[test]
fn the_commands_of_the_app_reach_a_youtube_video_once_it_is_ready() {
    let commands = [
        PlayerCommand::Play,
        PlayerCommand::Pause,
        PlayerCommand::SetMuted(true),
        PlayerCommand::SetMuted(false),
        PlayerCommand::Restart,
    ];
    let calls = format!(
        r#"
        onYouTubeIframeAPIReady();
        {early}
        const early = [...youtube.calls];
        asked.events.onReady();
        {ready}
        report({{ early, ready: youtube.calls }});
        "#,
        early = asks(&commands[..1]),
        ready = asks(&commands),
    );

    let Some(page) = run(
        "youtube_commands",
        &youtube(),
        PlayerSettings::default(),
        &calls,
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({ "early": [], "ready": ["play", "pause", "mute", "unmute", "seek 0"] })
    );
}

#[test]
fn vimeo_says_that_the_user_turned_the_sound_on_or_off() {
    let calls = format!(
        r#"
        script.onload();
        setImmediate(() => {{
          heardByVimeo.volumechange({{ volume: 1, muted: true }});
          heardByVimeo.volumechange({{ volume: 0.5, muted: true }});
          {unmute}
          later();
          heardByVimeo.volumechange({{ volume: 1, muted: true }});
          report(posted);
        }});
        "#,
        unmute = PlayerCommand::SetMuted(false).script(),
    );

    let Some(page) = run("vimeo_sound", &vimeo(), PlayerSettings::default(), &calls) else {
        return;
    };

    assert_eq!(
        events(&page),
        vec![
            PlayerEvent::Ready {
                is_playing: false,
                is_muted: false
            },
            PlayerEvent::Muted(true),
            PlayerEvent::Muted(true),
        ]
    );
}

#[test]
fn a_player_that_lags_behind_two_quick_presses_does_not_speak_for_the_user() {
    let calls = format!(
        r#"
        onYouTubeIframeAPIReady();
        asked.events.onReady();
        {presses}
        youtube.muted = true;
        tick();
        youtube.muted = false;
        tick();
        asked.events.onStateChange({{ data: YT.PlayerState.PLAYING }});
        asked.events.onStateChange({{ data: YT.PlayerState.PAUSED }});
        later();
        report(posted);
        "#,
        presses = asks(&[
            PlayerCommand::SetMuted(true),
            PlayerCommand::SetMuted(false),
            PlayerCommand::Play,
            PlayerCommand::Pause,
        ]),
    );

    let Some(page) = run(
        "youtube_lags",
        &youtube(),
        PlayerSettings::default(),
        &calls,
    ) else {
        return;
    };

    assert_eq!(
        events(&page),
        vec![PlayerEvent::Ready {
            is_playing: false,
            is_muted: false
        }]
    );
}

#[test]
fn a_press_in_the_player_right_after_a_command_is_told_a_moment_later() {
    let calls = format!(
        r#"
        fire("canplay");
        {play}
        video.pause();
        const early = posted.length;
        later();
        report([early, ...posted.slice(early)]);
        "#,
        play = PlayerCommand::Play.script(),
    );

    let Some(page) = run("file_late", &file(), PlayerSettings::default(), &calls) else {
        return;
    };

    assert_eq!(page, json!([1, r#"{"player":"paused"}"#]));
}
