//! **The sound file selected, heard before it is opened**: the row under the
//! chooser of a dialog that opens sound files, which says how long it is and
//! what it is made of, plays and stops it, and holds the level it is heard
//! at.
//!
//! It is played by the applications' engine
//! ([`Host::listen`](crate::host::Host)), whichever window the dialog stands
//! in and whoever declared it, on a transport of its own: what an application
//! plays goes on, and no history hears of it. Only what is selected plays, so
//! another selection stops it, and so does the dialog closing.

use clausters_apps::file_list::Shape;
use clausters_apps::kinds::AUDIO;
use clausters_apps::takes::{Header, Heard, Listen};
use clausters_core::graphs::mixer::GAIN;
use clausters_core::graphs::mixer::ports::strip_port;
use clausters_core::wire::osc::OscType;
use serde_json::{Value, json};

use super::{Answer, Mode, Request};
use crate::host::files::of_kinds;

/// The chord that plays the file selected, and stops it.
pub const PLAY_CHORD: &str = "Ctrl+Space";
/// How wide the level's groove is, in logical pixels.
const LEVEL_W: f64 = 120.0;
/// What the row says with no sound file selected.
const NONE: &str = "Select a sound file to hear it";

/// Whether this build holds the engine that plays one: a page's host without
/// the applications has none.
const PLAYS: bool = cfg!(any(not(target_arch = "wasm32"), feature = "apps"));

/// Whether `path` is a sound file's, by its extension.
fn is_sound(path: &str) -> bool {
    let sounds: Vec<String> = AUDIO
        .iter()
        .flat_map(|kind| kind.extensions.iter().map(|e| (*e).to_string()))
        .collect();
    of_kinds(path, &sounds)
}

/// **Whether a dialog has the row**: one that opens sound files, or any file.
pub fn in_dialog(request: &Request) -> bool {
    let mut extensions = request.kinds.iter().flat_map(|k| &k.extensions).peekable();
    PLAYS
        && request.mode == Mode::Open
        && (extensions.peek().is_none() || extensions.any(|e| is_sound(&format!("a.{e}"))))
}

/// **What the row stands for**: the sound file selected, and how it is heard.
/// The level is every dialog's ([`Recent::level`](crate::host::recent::Recent::level)).
#[derive(Debug)]
pub struct Sound {
    recent: super::Recent,
    path: Option<String>,
    /// What the file is, once it is known.
    header: Option<Result<Header, String>>,
    playing: bool,
}

/// The ids of the row's widgets.
#[derive(Clone, Copy, Debug)]
pub struct Ids {
    pub play: i32,
    pub says: i32,
    pub level: i32,
}

impl Sound {
    /// No file yet, in a dialog whose files are `recent`'s.
    pub fn new(recent: super::Recent) -> Sound {
        Sound {
            recent,
            path: None,
            header: None,
            playing: false,
        }
    }

    fn level(&self) -> f64 {
        self.recent.lock().map_or(1.0, |recent| recent.level())
    }

    /// The dialog opened: the level is where the last one left it.
    pub fn open(&self, ids: Ids, answer: &mut Answer) {
        answer.push(ids.level, json!({"value": self.level()}));
    }

    /// Whether there is one to play: a file whose header was read.
    fn plays(&self) -> bool {
        matches!(self.header, Some(Ok(_)))
    }

    /// The play button's props.
    fn button(&self) -> Value {
        let (icon, tip) = if self.playing {
            ("square", "Stop")
        } else {
            ("play", "Play the file selected")
        };
        json!({"icon": icon, "tip": tip, "enabled": self.plays()})
    }

    /// What the row says of the file.
    fn says(&self) -> String {
        match (&self.path, &self.header) {
            (None, _) => NONE.into(),
            (Some(_), None) => String::new(),
            (_, Some(Err(_))) => "Not a sound file this program reads".into(),
            (_, Some(Ok(header))) => Shape {
                rate: header.rate,
                format: header.sample_format.clone(),
                channels: header.channels,
                frames: header.frames,
            }
            .info(),
        }
    }

    /// The row's props that change, set.
    fn shown(&self, ids: Ids, answer: &mut Answer) {
        answer.push(ids.play, self.button());
        answer.push(ids.says, json!({"text": self.says()}));
    }

    /// **The row**, as it stands.
    pub fn row(&self, ids: Ids, gap: &str) -> Value {
        let mut play = json!({"type": "button", "id": ids.play, "variant": "ghost",
            "size": "sm", "chord": PLAY_CHORD});
        if let (Some(node), Value::Object(props)) = (play.as_object_mut(), self.button()) {
            node.extend(props);
        }
        let (min, max) = strip_port(GAIN).map_or((0.0, 1.0), |p| (p.min, p.max));
        json!({"type": "layout", "flow": "row", "pack": 1, "hug": 1, "margin": 0, "gap": gap,
            "children": [
            play,
            {"type": "label", "id": ids.says, "text": self.says(), "variant": "help",
                "align": "left", "weight": 1},
            {"type": "slider", "id": ids.level, "w": LEVEL_W, "readout": 0, "tip": "Level",
                "min": min, "max": max, "warp": "fader", "value": self.level()},
        ]})
    }

    /// **`selected` is the file selected now**: another one is asked about,
    /// and what sounded stops.
    pub fn select(&mut self, selected: Option<&str>, ids: Ids, answer: &mut Answer) {
        let selected = selected.filter(|path| is_sound(path));
        if self.path.as_deref() == selected {
            return;
        }
        if std::mem::take(&mut self.playing) {
            answer.listen.push(Listen::Stop);
        }
        self.path = selected.map(str::to_string);
        self.header = None;
        if let Some(path) = &self.path {
            answer.listen.push(Listen::About(path.clone()));
        }
        self.shown(ids, answer);
    }

    /// **Played, or stopped.**
    pub fn press(&mut self, ids: Ids, answer: &mut Answer) {
        if self.playing {
            self.playing = false;
            answer.listen.push(Listen::Stop);
        } else if self.plays()
            && let Some(path) = self.path.clone()
        {
            self.playing = true;
            let level = self.level();
            answer.listen.push(Listen::Play { path, level });
        }
        answer.push(ids.play, self.button());
    }

    /// The level moved by the hand.
    pub fn turn(&mut self, args: &[OscType], answer: &mut Answer) {
        let level = match args.first() {
            Some(OscType::Float(v)) => f64::from(*v),
            Some(OscType::Double(v)) => *v,
            Some(OscType::Int(v)) => f64::from(*v),
            _ => return,
        };
        if let Ok(mut recent) = self.recent.lock() {
            recent.set_level(level);
        }
        answer.listen.push(Listen::Level(level));
    }

    /// **What the engine said**; a word about a file no longer selected is
    /// none of the row's. Answers why the file did not sound, if it did not.
    pub fn heard(&mut self, heard: &Heard, ids: Ids, answer: &mut Answer) -> Option<String> {
        let mut why = None;
        match heard {
            Heard::About { path, header } if self.path.as_ref() == Some(path) => {
                self.header = Some(header.clone());
            }
            Heard::Playing(path) if self.path.as_ref() == Some(path) => self.playing = true,
            Heard::Stopped(said) => {
                self.playing = false;
                why.clone_from(said);
            }
            _ => return None,
        }
        self.shown(ids, answer);
        why
    }

    /// The dialog closed: nothing is selected, and nothing sounds, which the
    /// `row` says where the dialog has it.
    pub fn close(&mut self, row: Option<Ids>, answer: &mut Answer) {
        *self = Sound::new(self.recent.clone());
        if let Some(ids) = row {
            self.shown(ids, answer);
        }
    }
}
