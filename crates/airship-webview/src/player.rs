//! How a video of a scene is played: its settings, its player and the page that holds it.

use airship_gpui::layout::{
    model::{MediaFit, MediaType, VideoOptions},
    scene::VideoPlayback,
};
use serde_json::{Value, json};
use url::Url;

use crate::script;

/// What the scene says about how its video plays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerSettings {
    pub controls: bool,
    pub autoplay: bool,
    pub muted: bool,
    pub loops: bool,
    /// Whether the video starts from its beginning when the user comes back to it.
    pub restarts: bool,
}

impl PlayerSettings {
    /// What a video does not say is off. It restarts when it plays by itself without controls,
    /// unless it says otherwise.
    pub fn of(options: &VideoOptions) -> Self {
        let controls = options.show_controls.unwrap_or(false);
        let autoplay = options.autoplay.unwrap_or(false);
        Self {
            controls,
            autoplay,
            muted: options.muted.unwrap_or(false),
            loops: options.loops.unwrap_or(false),
            restarts: options.auto_reset_position.unwrap_or(autoplay && !controls),
        }
    }
}

/// What plays a video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Player {
    /// A video file, played by the browser.
    File {
        url: String,
    },
    Youtube {
        video_id: String,
    },
    /// Vimeo's player page.
    Vimeo {
        url: String,
    },
    /// An address that is shown as the page it is.
    Page {
        url: String,
    },
}

impl Player {
    /// `None` for an image.
    pub fn of(media_type: MediaType, url: &str) -> Option<Self> {
        let url = url.to_owned();
        match media_type {
            MediaType::Image => None,
            MediaType::Video => Some(Self::File { url }),
            MediaType::Vimeo => Some(Self::Vimeo { url }),
            MediaType::Youtube => Some(match youtube_id(&url) {
                Some(video_id) => Self::Youtube {
                    video_id: video_id.to_owned(),
                },
                None => Self::Page { url },
            }),
        }
    }

    /// Whether the user can do something in the player with the mouse. Otherwise the mouse is for
    /// the scene behind it, whose gestures and scrolling work over a video.
    pub fn takes_mouse(&self, settings: PlayerSettings) -> bool {
        settings.controls || matches!(self, Self::Page { .. })
    }

    /// The page that plays the video, filling its place as `fit` says. `None` for
    /// [`Player::Page`], which is loaded as it is.
    ///
    /// The page tells the app what happens with `window.ipc.postMessage`, read by
    /// [`parse_event`], and does what the scripts of [`PlayerCommand`] ask.
    pub fn page(&self, settings: PlayerSettings, fit: MediaFit) -> Option<String> {
        let (kind, source) = match self {
            Self::File { url } => ("file", json!({ "url": url })),
            Self::Youtube { video_id } => ("youtube", json!({ "videoId": video_id })),
            Self::Vimeo { url } => ("vimeo", json!({ "url": vimeo_address(url, settings) })),
            Self::Page { .. } => return None,
        };
        let mut config = json!({
            "kind": kind,
            "controls": settings.controls,
            "autoplay": settings.autoplay,
            "muted": settings.muted,
            "loop": settings.loops,
            // As the Web SDK does, which crops around the middle whatever position is asked for.
            "fit": match fit {
                MediaFit::CenterCrop | MediaFit::FitCrop => "cover",
                // A browser stretches a picture without a fit, but not a video.
                MediaFit::CenterInside | MediaFit::Center | MediaFit::Stretch => "contain",
            },
        });
        if let (Value::Object(config), Value::Object(source)) = (&mut config, source) {
            config.extend(source);
        }
        let config = script::literal(&config);
        Some(format!(
            "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<style>{STYLE}</style>\n\
             </head>\n<body>\n<script>\nconst config = {config};\n{PLAYER}\n</script>\n</body>\n\
             </html>\n"
        ))
    }
}

/// The video of an address such as `https://www.youtube.com/embed/<id>?autoplay=0`.
fn youtube_id(url: &str) -> Option<&str> {
    let (_, id) = url.split_once("embed/")?;
    let end = id
        .find(|it: char| !(it.is_ascii_alphanumeric() || it == '_' || it == '-'))
        .unwrap_or(id.len());
    (end > 0).then(|| &id[..end])
}

/// Vimeo's player reads how to play from its own address.
fn vimeo_address(url: &str, settings: PlayerSettings) -> String {
    let Ok(mut address) = Url::parse(url) else {
        return url.to_owned();
    };
    let ours = [
        ("autoplay", settings.autoplay),
        ("loop", settings.loops),
        ("controls", settings.controls),
        ("muted", settings.muted),
        ("playsinline", true),
    ];
    let others: Vec<(String, String)> = address
        .query_pairs()
        .filter(|(name, _)| ours.iter().all(|(ours, _)| name != ours))
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    address
        .query_pairs_mut()
        .clear()
        .extend_pairs(others)
        .extend_pairs(ours.map(|(name, on)| (name, if on { "1" } else { "0" })));
    address.into()
}

/// What a player page tells the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent {
    Ready { is_playing: bool, is_muted: bool },
    Playing,
    Paused,
    Ended,
    Muted(bool),
    Failed(String),
}

/// Reads a message of a player page. `None` for every other message.
pub fn parse_event(message: &str) -> Option<PlayerEvent> {
    let message: Value = serde_json::from_str(message).ok()?;
    match message.get("player")?.as_str()? {
        "ready" => Some(PlayerEvent::Ready {
            is_playing: message.get("playing")?.as_bool()?,
            is_muted: message.get("muted")?.as_bool()?,
        }),
        "playing" => Some(PlayerEvent::Playing),
        "paused" => Some(PlayerEvent::Paused),
        "ended" => Some(PlayerEvent::Ended),
        "muted" => Some(PlayerEvent::Muted(message.get("muted")?.as_bool()?)),
        "failed" => Some(PlayerEvent::Failed(
            message.get("reason")?.as_str()?.to_owned(),
        )),
        _ => None,
    }
}

/// What the app asks of a player page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerCommand {
    Play,
    Pause,
    SetMuted(bool),
    /// Go back to the beginning.
    Restart,
}

impl PlayerCommand {
    /// The script that makes a player page do it.
    pub fn script(self) -> String {
        let call = match self {
            Self::Play => "play()".to_owned(),
            Self::Pause => "pause()".to_owned(),
            Self::SetMuted(muted) => format!("setMuted({muted})"),
            Self::Restart => "restart()".to_owned(),
        };
        format!("window.airshipPlayer && window.airshipPlayer.{call};")
    }
}

const STYLE: &str = "html, body { margin: 0; width: 100%; height: 100%; overflow: hidden; \
                     background: transparent; } video, iframe, #player { display: block; \
                     width: 100%; height: 100%; border: 0; }";

const PLAYER: &str = r##"const tell = (message) => window.ipc.postMessage(JSON.stringify(message));
const fail = (reason) => tell({ player: "failed", reason: String(reason) });
const load = (address, loaded) => {
  const script = document.createElement("script");
  script.src = address;
  script.onload = loaded;
  script.onerror = () => fail(address + " did not load");
  document.head.appendChild(script);
};

const settling = 1000;
// One switch of a player. What the player says shortly after the app set the switch is no news,
// except where it ends up.
const switchOf = (say) => {
  let known = null;
  let latest = null;
  let timer = null;
  const hear = (value) => {
    latest = value;
    if (timer === null && known !== null && latest !== known) {
      known = latest;
      say(known);
    }
  };
  return {
    hear,
    note: (value) => {
      known = latest = value;
    },
    ask: (value) => {
      known = latest = value;
      clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        hear(latest);
      }, settling);
    },
  };
};
const playing = switchOf((it) => tell({ player: it ? "playing" : "paused" }));
const muted = switchOf((it) => tell({ player: "muted", muted: it }));
const ready = (isPlaying, isMuted) => {
  playing.note(isPlaying);
  muted.note(isMuted);
  tell({ player: "ready", playing: isPlaying, muted: isMuted });
};
const ended = () => {
  playing.note(false);
  tell({ player: "ended" });
};

const players = {
  file() {
    const video = document.createElement("video");
    video.playsInline = true;
    video.preload = "auto";
    video.controls = config.controls;
    video.autoplay = config.autoplay;
    video.muted = config.muted;
    video.loop = config.loop;
    video.style.objectFit = config.fit;
    // Without a filter the browser hands the playing video to Windows, with black bars beside it.
    video.style.filter = "brightness(1)";
    video.addEventListener("canplay", () => ready(!video.paused, video.muted), { once: true });
    video.addEventListener("play", () => playing.hear(true));
    video.addEventListener("pause", () => {
      if (!video.ended) {
        playing.hear(false);
      }
    });
    video.addEventListener("ended", ended);
    video.addEventListener("volumechange", () => muted.hear(video.muted));
    video.addEventListener("error", () => {
      fail(video.error && video.error.message ? video.error.message : "the video did not load");
    });
    video.src = config.url;
    document.body.appendChild(video);
    return {
      play: () => {
        Promise.resolve(video.play()).catch(() => {});
      },
      pause: () => video.pause(),
      setMuted: (value) => {
        video.muted = value;
      },
      restart: () => {
        video.currentTime = 0;
      },
    };
  },

  youtube() {
    const place = document.createElement("div");
    place.id = "player";
    document.body.appendChild(place);
    let player = null;
    const whenReady = (act) => {
      if (player !== null) {
        act(player);
      }
    };
    window.onYouTubeIframeAPIReady = () => {
      const made = new YT.Player("player", {
        width: "100%",
        height: "100%",
        videoId: config.videoId,
        playerVars: {
          playsinline: 1,
          rel: 0,
          controls: config.controls ? 1 : 0,
          autoplay: config.autoplay ? 1 : 0,
          mute: config.muted ? 1 : 0,
          loop: config.loop ? 1 : 0,
          // YouTube repeats a single video only as a list of itself.
          ...(config.loop ? { playlist: config.videoId } : {}),
        },
        events: {
          onReady: () => {
            player = made;
            ready(made.getPlayerState() === YT.PlayerState.PLAYING, made.isMuted());
          },
          onStateChange: (event) => {
            if (event.data === YT.PlayerState.PLAYING) {
              playing.hear(true);
            } else if (event.data === YT.PlayerState.PAUSED) {
              playing.hear(false);
            } else if (event.data === YT.PlayerState.ENDED) {
              ended();
            }
          },
          onError: (event) => fail("YouTube error " + event.data),
        },
      });
    };
    load("https://www.youtube.com/iframe_api", () => {});
    // YouTube's player has no event for its own mute button.
    setInterval(() => whenReady((it) => muted.hear(it.isMuted())), 500);
    return {
      play: () => whenReady((it) => it.playVideo()),
      pause: () => whenReady((it) => it.pauseVideo()),
      setMuted: (value) => whenReady((it) => (value ? it.mute() : it.unMute())),
      restart: () => whenReady((it) => it.seekTo(0, true)),
    };
  },

  vimeo() {
    const frame = document.createElement("iframe");
    frame.allow = "autoplay; fullscreen; picture-in-picture";
    frame.src = config.url;
    document.body.appendChild(frame);
    let player = null;
    const whenReady = (act) => {
      if (player !== null) {
        Promise.resolve(act(player)).catch(() => {});
      }
    };
    load("https://player.vimeo.com/api/player.js", () => {
      const made = new Vimeo.Player(frame);
      made.on("play", () => playing.hear(true));
      made.on("pause", () => playing.hear(false));
      made.on("ended", ended);
      made.on("volumechange", (volume) => muted.hear(volume.muted));
      made
        .ready()
        .then(() => Promise.all([made.getPaused(), made.getMuted()]))
        .then(([isPaused, isMuted]) => {
          player = made;
          ready(!isPaused, isMuted);
        })
        .catch(fail);
    });
    return {
      play: () => whenReady((it) => it.play()),
      pause: () => whenReady((it) => it.pause()),
      setMuted: (value) => whenReady((it) => it.setMuted(value)),
      restart: () => whenReady((it) => it.setCurrentTime(0)),
    };
  },
};

const player = players[config.kind]();
window.airshipPlayer = {
  play: () => {
    playing.ask(true);
    player.play();
  },
  pause: () => {
    playing.ask(false);
    player.pause();
  },
  setMuted: (value) => {
    muted.ask(value);
    player.setMuted(value);
  },
  restart: player.restart,
};"##;

/// One video while a scene shows it: what its player last said, and what follows from it.
///
/// A scene has switches for playing and for sound when the video is inside a video
/// controller. They say nothing until something sets them, and a video outside a controller
/// has none, so [`VideoPlayback`] is `None` there.
#[derive(Debug, Clone)]
pub struct Screening {
    settings: PlayerSettings,
    /// Whether the user can stop the video in the player itself.
    is_stoppable: bool,
    /// `None` until the player is ready.
    state: Option<State>,
    is_shown: bool,
    /// What the user last did with the player itself.
    chosen: Option<bool>,
    /// Whether the story around the video is paused.
    is_paused: bool,
    /// Whether the video stands still for that. The user can start it again in the player.
    is_held: bool,
}

/// What the player last said of itself, or was asked for since. A second press on a button of the
/// scene may come before the player has said that it did what the first one asked.
#[derive(Debug, Clone, Copy)]
struct State {
    is_playing: bool,
    is_muted: bool,
}

/// What follows when something happens to a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Ask this of the player page.
    Ask(PlayerCommand),
    /// Tell the scene that it need not wait for the video any longer.
    TellReady,
    /// Tell the scene that the video plays, or that it stopped.
    TellPlaying(bool),
    TellMuted(bool),
}

impl Screening {
    /// A video that is not on the screen yet.
    pub fn new(player: &Player, settings: PlayerSettings) -> Self {
        Self {
            settings,
            is_stoppable: player.takes_mouse(settings),
            state: None,
            is_shown: false,
            chosen: None,
            is_paused: false,
            is_held: false,
        }
    }

    /// The player page said `event`, while the scene wants `wish`.
    pub fn heard(&mut self, event: &PlayerEvent, wish: VideoPlayback) -> Vec<Step> {
        let mut steps = Vec::new();
        match *event {
            PlayerEvent::Ready {
                is_playing,
                is_muted,
            } => {
                self.state = Some(State {
                    is_playing,
                    is_muted,
                });
                steps.push(Step::TellReady);
                // The video names the state that its buttons in the scene start from.
                if wish.is_playing.is_none() {
                    steps.push(Step::TellPlaying(self.settings.autoplay));
                }
                if wish.is_muted.is_none() {
                    steps.push(Step::TellMuted(self.settings.muted));
                }
                let is_muted = wish.is_muted.or(Some(self.settings.muted));
                self.settle(VideoPlayback { is_muted, ..wish }, &mut steps);
            }
            PlayerEvent::Playing | PlayerEvent::Paused => {
                let is_playing = matches!(event, PlayerEvent::Playing);
                let Some(state) = &mut self.state else {
                    return steps;
                };
                state.is_playing = is_playing;
                if self.is_held && self.is_shown && is_playing && self.is_stoppable {
                    self.is_held = false;
                    self.chosen = Some(true);
                    steps.push(Step::TellPlaying(true));
                } else if self.is_held || !self.is_shown {
                    self.settle(wish, &mut steps);
                } else if is_playing == self.plays(wish) {
                    // The player did what it was asked.
                } else if !is_playing && !self.is_stoppable {
                    // Not the user, so the video plays on.
                    steps.push(Step::Ask(PlayerCommand::Play));
                } else {
                    self.chosen = Some(is_playing);
                    steps.push(Step::TellPlaying(is_playing));
                }
            }
            PlayerEvent::Ended => {
                let Some(state) = &mut self.state else {
                    return steps;
                };
                if !self.settings.loops {
                    state.is_playing = false;
                    self.chosen = Some(false);
                    if wish.is_playing != Some(false) {
                        steps.push(Step::TellPlaying(false));
                    }
                }
            }
            PlayerEvent::Muted(is_muted) => {
                let Some(state) = &mut self.state else {
                    return steps;
                };
                state.is_muted = is_muted;
                if wish.is_muted != Some(is_muted) {
                    steps.push(Step::TellMuted(is_muted));
                }
            }
            PlayerEvent::Failed(_) => steps.push(Step::TellReady),
        }
        steps
    }

    /// A button of the scene changed what the scene wants.
    pub fn asked(&mut self, wish: VideoPlayback) -> Vec<Step> {
        let mut steps = Vec::new();
        self.settle(wish, &mut steps);
        steps
    }

    /// The video came to the screen or left it, as when the user turns to another page.
    ///
    /// A video that left stops, and the scene is not told, because the user did not stop it.
    pub fn shown(&mut self, is_shown: bool, wish: VideoPlayback) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.is_shown != is_shown {
            self.is_shown = is_shown;
            if !is_shown && self.state.is_some() && self.settings.restarts {
                steps.push(Step::Ask(PlayerCommand::Restart));
            }
            self.settle(wish, &mut steps);
        }
        steps
    }

    /// The story around the video was paused or goes on.
    ///
    /// The scene is not told that the video stands still, because the user did not stop it.
    pub fn paused(&mut self, is_paused: bool, wish: VideoPlayback) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.is_paused != is_paused {
            self.is_paused = is_paused;
            self.is_held = is_paused;
            self.settle(wish, &mut steps);
        }
        steps
    }

    /// Whether the video is to play now.
    fn plays(&self, wish: VideoPlayback) -> bool {
        let wanted = wish.is_playing.or(self.chosen);
        self.is_shown && !self.is_held && wanted.unwrap_or(self.settings.autoplay)
    }

    /// Asks the player for what it does not do yet.
    fn settle(&mut self, wish: VideoPlayback, steps: &mut Vec<Step>) {
        let plays = self.plays(wish);
        let Some(state) = &mut self.state else {
            return;
        };
        if state.is_playing != plays {
            state.is_playing = plays;
            steps.push(Step::Ask(if plays {
                PlayerCommand::Play
            } else {
                PlayerCommand::Pause
            }));
        }
        if self.is_shown
            && let Some(is_muted) = wish.is_muted
            && state.is_muted != is_muted
        {
            state.is_muted = is_muted;
            steps.push(Step::Ask(PlayerCommand::SetMuted(is_muted)));
        }
    }
}
