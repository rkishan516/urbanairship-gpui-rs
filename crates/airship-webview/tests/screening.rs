use airship_gpui::layout::scene::VideoPlayback;
use airship_webview::player::{
    Player, PlayerCommand, PlayerEvent, PlayerSettings, Screening, Step,
};

/// A scene without a switch for the video, or with switches that nothing has set yet.
const UNSET: VideoPlayback = VideoPlayback {
    is_playing: None,
    is_muted: None,
};

const PLAYS_BY_ITSELF: PlayerSettings = PlayerSettings {
    controls: true,
    autoplay: true,
    muted: false,
    loops: false,
    restarts: false,
};

const WAITS_FOR_THE_USER: PlayerSettings = PlayerSettings {
    autoplay: false,
    ..PLAYS_BY_ITSELF
};

fn switches(is_playing: bool, is_muted: bool) -> VideoPlayback {
    VideoPlayback {
        is_playing: Some(is_playing),
        is_muted: Some(is_muted),
    }
}

fn file() -> Player {
    Player::File {
        url: "https://example.com/clip.mp4".into(),
    }
}

fn youtube() -> Player {
    Player::Youtube {
        video_id: "abc123".into(),
    }
}

/// A video on the screen that got ready as its settings say.
fn ready(player: &Player, settings: PlayerSettings, wish: VideoPlayback) -> Screening {
    let mut screening = Screening::new(player, settings);
    screening.shown(true, wish);
    screening.heard(
        &PlayerEvent::Ready {
            is_playing: settings.autoplay,
            is_muted: settings.muted,
        },
        wish,
    );
    screening
}

#[test]
fn a_video_tells_the_scene_how_it_starts() {
    let settings = PlayerSettings {
        muted: true,
        ..PLAYS_BY_ITSELF
    };
    let mut screening = Screening::new(&file(), settings);

    assert_eq!(screening.shown(true, UNSET), []);
    let ready = PlayerEvent::Ready {
        is_playing: true,
        is_muted: true,
    };
    assert_eq!(
        screening.heard(&ready, UNSET),
        [
            Step::TellReady,
            Step::TellPlaying(true),
            Step::TellMuted(true)
        ]
    );
}

#[test]
fn a_video_that_waits_for_the_user_says_so() {
    let mut screening = Screening::new(&youtube(), WAITS_FOR_THE_USER);
    screening.shown(true, UNSET);

    let ready = PlayerEvent::Ready {
        is_playing: false,
        is_muted: false,
    };
    assert_eq!(
        screening.heard(&ready, UNSET),
        [
            Step::TellReady,
            Step::TellPlaying(false),
            Step::TellMuted(false)
        ]
    );
}

#[test]
fn switches_that_are_set_decide_how_a_video_starts() {
    let wish = switches(false, true);
    let mut screening = Screening::new(&file(), PLAYS_BY_ITSELF);
    screening.shown(true, wish);

    let ready = PlayerEvent::Ready {
        is_playing: true,
        is_muted: false,
    };
    assert_eq!(
        screening.heard(&ready, wish),
        [
            Step::TellReady,
            Step::Ask(PlayerCommand::Pause),
            Step::Ask(PlayerCommand::SetMuted(true))
        ]
    );
}

#[test]
fn a_video_that_did_not_start_as_its_settings_say_is_made_to() {
    let settings = PlayerSettings {
        muted: true,
        ..PLAYS_BY_ITSELF
    };
    let mut screening = Screening::new(&file(), settings);
    screening.shown(true, UNSET);

    let ready = PlayerEvent::Ready {
        is_playing: false,
        is_muted: false,
    };
    assert_eq!(
        screening.heard(&ready, UNSET),
        [
            Step::TellReady,
            Step::TellPlaying(true),
            Step::TellMuted(true),
            Step::Ask(PlayerCommand::Play),
            Step::Ask(PlayerCommand::SetMuted(true))
        ]
    );
}

#[test]
fn a_button_of_the_scene_stops_and_starts_the_video() {
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, switches(true, false));

    let stopped = switches(false, false);
    assert_eq!(screening.asked(stopped), [Step::Ask(PlayerCommand::Pause)]);
    assert_eq!(screening.heard(&PlayerEvent::Paused, stopped), []);

    let started = switches(true, false);
    assert_eq!(screening.asked(started), [Step::Ask(PlayerCommand::Play)]);
    assert_eq!(screening.heard(&PlayerEvent::Playing, started), []);
}

#[test]
fn a_button_of_the_scene_turns_the_sound_on_and_off() {
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, switches(true, false));

    let silent = switches(true, true);
    assert_eq!(
        screening.asked(silent),
        [Step::Ask(PlayerCommand::SetMuted(true))]
    );
    assert_eq!(screening.heard(&PlayerEvent::Muted(true), silent), []);

    let loud = switches(true, false);
    assert_eq!(
        screening.asked(loud),
        [Step::Ask(PlayerCommand::SetMuted(false))]
    );
}

#[test]
fn a_second_press_counts_before_the_player_has_answered_the_first() {
    let mut screening = ready(&youtube(), PLAYS_BY_ITSELF, switches(true, false));

    assert_eq!(
        screening.asked(switches(false, true)),
        [
            Step::Ask(PlayerCommand::Pause),
            Step::Ask(PlayerCommand::SetMuted(true))
        ]
    );
    assert_eq!(
        screening.asked(switches(true, false)),
        [
            Step::Ask(PlayerCommand::Play),
            Step::Ask(PlayerCommand::SetMuted(false))
        ]
    );
}

#[test]
fn nothing_is_asked_of_a_video_that_does_what_the_scene_wants() {
    let wish = switches(true, false);
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, wish);

    assert_eq!(screening.asked(wish), []);
}

#[test]
fn the_buttons_of_the_player_are_told_to_the_scene() {
    let mut screening = ready(&youtube(), PLAYS_BY_ITSELF, switches(true, false));

    assert_eq!(
        screening.heard(&PlayerEvent::Paused, switches(true, false)),
        [Step::TellPlaying(false)]
    );
    assert_eq!(
        screening.heard(&PlayerEvent::Playing, switches(false, false)),
        [Step::TellPlaying(true)]
    );
    assert_eq!(
        screening.heard(&PlayerEvent::Muted(true), switches(true, false)),
        [Step::TellMuted(true)]
    );
}

#[test]
fn a_video_without_controls_plays_on_when_something_else_stops_it() {
    let settings = PlayerSettings {
        controls: false,
        ..PLAYS_BY_ITSELF
    };
    let wish = switches(true, false);
    for player in [file(), youtube()] {
        let mut screening = ready(&player, settings, wish);

        assert_eq!(
            screening.heard(&PlayerEvent::Paused, wish),
            [Step::Ask(PlayerCommand::Play)]
        );
    }
}

#[test]
fn a_video_that_leaves_the_screen_stops_and_the_scene_is_not_told() {
    let wish = switches(true, false);
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, wish);

    assert_eq!(
        screening.shown(false, wish),
        [Step::Ask(PlayerCommand::Pause)]
    );
    assert_eq!(screening.heard(&PlayerEvent::Paused, wish), []);
}

#[test]
fn a_video_goes_on_when_it_comes_back_to_the_screen() {
    let wish = switches(true, false);
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, wish);
    screening.shown(false, wish);
    screening.heard(&PlayerEvent::Paused, wish);

    assert_eq!(
        screening.shown(true, wish),
        [Step::Ask(PlayerCommand::Play)]
    );
}

#[test]
fn a_video_that_restarts_goes_back_to_its_beginning_when_it_leaves_the_screen() {
    let settings = PlayerSettings {
        restarts: true,
        ..PLAYS_BY_ITSELF
    };
    let mut screening = ready(&file(), settings, UNSET);

    assert_eq!(
        screening.shown(false, UNSET),
        [
            Step::Ask(PlayerCommand::Restart),
            Step::Ask(PlayerCommand::Pause)
        ]
    );
}

#[test]
fn a_video_that_the_user_stopped_stays_stopped_when_it_comes_back() {
    let mut screening = ready(&youtube(), PLAYS_BY_ITSELF, UNSET);

    assert_eq!(
        screening.heard(&PlayerEvent::Paused, UNSET),
        [Step::TellPlaying(false)]
    );
    assert_eq!(screening.shown(false, UNSET), []);
    assert_eq!(screening.shown(true, UNSET), []);
}

#[test]
fn a_video_that_the_user_started_goes_on_when_it_comes_back() {
    let mut screening = ready(&youtube(), WAITS_FOR_THE_USER, UNSET);

    assert_eq!(
        screening.heard(&PlayerEvent::Playing, UNSET),
        [Step::TellPlaying(true)]
    );
    assert_eq!(
        screening.shown(false, UNSET),
        [Step::Ask(PlayerCommand::Pause)]
    );
    assert_eq!(screening.heard(&PlayerEvent::Paused, UNSET), []);
    assert_eq!(
        screening.shown(true, UNSET),
        [Step::Ask(PlayerCommand::Play)]
    );
}

#[test]
fn a_video_that_gets_ready_off_the_screen_waits_until_it_shows() {
    let mut screening = Screening::new(&file(), PLAYS_BY_ITSELF);

    let ready = PlayerEvent::Ready {
        is_playing: true,
        is_muted: false,
    };
    assert_eq!(
        screening.heard(&ready, UNSET),
        [
            Step::TellReady,
            Step::TellPlaying(true),
            Step::TellMuted(false),
            Step::Ask(PlayerCommand::Pause)
        ]
    );
    assert_eq!(screening.heard(&PlayerEvent::Paused, UNSET), []);
    assert_eq!(
        screening.shown(true, switches(true, false)),
        [Step::Ask(PlayerCommand::Play)]
    );
}

#[test]
fn a_video_that_starts_off_the_screen_is_stopped_again() {
    let wish = switches(true, false);
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, wish);
    screening.shown(false, wish);
    screening.heard(&PlayerEvent::Paused, wish);

    assert_eq!(
        screening.heard(&PlayerEvent::Playing, wish),
        [Step::Ask(PlayerCommand::Pause)]
    );
}

#[test]
fn the_end_of_a_video_is_told_to_the_scene() {
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, UNSET);

    assert_eq!(
        screening.heard(&PlayerEvent::Ended, UNSET),
        [Step::TellPlaying(false)]
    );
    assert_eq!(screening.shown(false, UNSET), []);
    assert_eq!(screening.shown(true, UNSET), []);
}

#[test]
fn a_video_that_loops_has_no_end() {
    let settings = PlayerSettings {
        loops: true,
        ..PLAYS_BY_ITSELF
    };
    let wish = switches(true, false);
    let mut screening = ready(&file(), settings, wish);

    assert_eq!(screening.heard(&PlayerEvent::Ended, wish), []);
    assert_eq!(screening.asked(wish), []);
}

#[test]
fn a_video_that_fails_does_not_keep_the_scene_waiting() {
    let mut screening = Screening::new(&file(), PLAYS_BY_ITSELF);
    screening.shown(true, UNSET);

    let failed = PlayerEvent::Failed("the video did not load".into());
    assert_eq!(screening.heard(&failed, UNSET), [Step::TellReady]);
}

#[test]
fn nothing_is_asked_of_a_player_that_is_not_ready() {
    let wish = switches(true, true);
    let mut screening = Screening::new(&file(), PLAYS_BY_ITSELF);

    assert_eq!(screening.shown(true, wish), []);
    assert_eq!(screening.asked(wish), []);
    assert_eq!(screening.heard(&PlayerEvent::Playing, wish), []);
    assert_eq!(screening.shown(false, wish), []);
}

#[test]
fn a_video_stands_still_while_its_story_is_paused_and_the_scene_is_not_told() {
    let settings = PlayerSettings {
        restarts: true,
        ..PLAYS_BY_ITSELF
    };
    for wish in [UNSET, switches(true, false)] {
        let mut screening = ready(&file(), settings, wish);

        assert_eq!(
            screening.paused(true, wish),
            [Step::Ask(PlayerCommand::Pause)]
        );
        assert_eq!(screening.heard(&PlayerEvent::Paused, wish), []);
        assert_eq!(screening.paused(true, wish), []);
        assert_eq!(
            screening.paused(false, wish),
            [Step::Ask(PlayerCommand::Play)]
        );
        assert_eq!(screening.heard(&PlayerEvent::Playing, wish), []);
    }
}

#[test]
fn a_video_that_the_user_stopped_does_not_start_with_its_story() {
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, UNSET);
    screening.heard(&PlayerEvent::Paused, UNSET);

    assert_eq!(screening.paused(true, UNSET), []);
    assert_eq!(screening.paused(false, UNSET), []);
}

#[test]
fn the_user_can_start_a_video_in_a_paused_story() {
    let wish = switches(true, false);
    let mut screening = ready(&file(), PLAYS_BY_ITSELF, wish);
    screening.paused(true, wish);

    assert_eq!(
        screening.heard(&PlayerEvent::Playing, wish),
        [Step::TellPlaying(true)]
    );
    assert_eq!(screening.asked(wish), []);
    assert_eq!(screening.paused(false, wish), []);
}
