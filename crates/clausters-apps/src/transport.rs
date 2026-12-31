//! **The transport every application has**, written once: its tools, its
//! menu, what its buttons ask of a playback and how its play tool reads.
//!
//! | Verb | What it does |
//! |---|---|
//! | `play` | the space bar: play, or stop and go back to the position cursor |
//! | `pause` | the play tool: play, or pause where it stands, a play after it going on from there |
//! | `stop` | stop, and go back to the position cursor |
//! | `to_start`, `to_end` | the position cursor to either end |
//! | `loop` | the loop switch, the window's own |
//! | `stop_at_end` | the end switch: a pass stops where the contents end, or rolls on |
//! | `metronome` | the metronome's switch: a click on every beat while it rolls |
//! | `record` | record on the armed tracks, or into the roll, or end the recording under way |
//! | `arm` | the roll armed: what comes in is heard, and a recording writes it |
//! | `count_in`, `pre_roll` | bars counted, or played, before a recording |
//! | `punch` | the span a recording is kept to |
//!
//! The play tool is the `pause` verb, and **it shows what a press does**:
//! the play icon while the transport stands, the pause icon while it rolls
//! ([`show`], the reading's `icon`). Every application's playback carries
//! the two buttons out the same way ([`Asked`]): the multitrack's, the
//! roll's and the score's (one playback of notes) and the audio editor's.
//!
//! **The end switch** is the transport's where a pass can roll on past the
//! contents (the multitrack's, the roll's and the score's, whose scopes
//! name it): beside the loop switch, its reading the playback's end
//! ([`show_end`]). A take always ends with its last frame, so the audio
//! editor has none.
//!
//! **The metronome** ([`clausters_editing::metronome`]) is the playback's
//! too, and its switch reads it ([`show_metronome`]). It is in every
//! application that counts beats, which a take does not.
//!
//! **Recording's** are where a scope names them: the dot in the multitrack's
//! and the roll's, and the bars and the span of one in the multitrack's. Their
//! readings are the playback's and the run's ([`show_recording`]).

use serde_json::{Value, json};

use clausters_editing::verbs::{self, Verb};

/// **What a transport button asks of the playback.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Play, or pause where it stands -- and a play after a pause goes on
    /// from there.
    Toggle,
    /// Stop, and go back to the position cursor.
    Stop,
    /// The end switch: a pass that is not looped stops where the contents
    /// end, or rolls on past them.
    StopAtEnd,
    /// The metronome's switch: the beats sound, or do not.
    Metronome,
    /// Record what is played into the contents, or end the recording under
    /// way.
    Record,
}

impl Asked {
    /// Whether it turns a switch of the playback's, and so neither plays nor
    /// stops: one a take's playback has none of.
    #[must_use]
    pub fn is_switch(self) -> bool {
        matches!(self, Asked::StopAtEnd | Asked::Metronome)
    }
}

/// **Whether `verb` moves the transport and names no data**: one said over a
/// picture the data has moved on from is carried out all the same.
#[must_use]
pub fn moves(verb: &str) -> bool {
    matches!(
        verb,
        "play" | PAUSE | STOP | "to_start" | "to_end" | STOP_AT_END | METRONOME | RECORD
    )
}

/// The transport button a window verb names, if it names one.
#[must_use]
pub fn asked(verb: &str) -> Option<Asked> {
    match verb {
        PAUSE => Some(Asked::Toggle),
        STOP => Some(Asked::Stop),
        STOP_AT_END => Some(Asked::StopAtEnd),
        METRONOME => Some(Asked::Metronome),
        _ => None,
    }
}

/// The play tool's verb: play, or pause.
pub const PAUSE: &str = "pause";
/// The stop tool's verb.
pub const STOP: &str = "stop";
/// The end switch's verb.
pub const STOP_AT_END: &str = "stop_at_end";
/// The metronome's verb.
pub const METRONOME: &str = "metronome";
/// The verb that records, or ends a recording.
pub const RECORD: &str = "record";
/// The verb that arms what is recorded into.
pub const ARM: &str = "arm";
/// The verb of the bars counted before a recording.
pub const COUNT_IN: &str = "count_in";
/// The verb of the MIDI input heard and recorded, by its name, or `""` for
/// every one: a track's in a multitrack, a roll's own.
pub const MIDI_INPUT: &str = "midi_input";
/// The verb that chooses the MIDI output the notes go out of, by its name.
pub const MIDI_OUTPUT: &str = "midi_output";
/// The verb that shows the program's MIDI ports, in the preferences.
pub const MIDI_PORTS: &str = "midi_ports";
/// The verb of the bars played before a recording.
pub const PRE_ROLL: &str = "pre_roll";
/// The verb of the span a recording is kept to.
pub const PUNCH: &str = "punch";

/// The icons the tools are drawn with, by the name the host carries them
/// under.
const TO_START: &str = "skip-back";
const PLAY: &str = "play";
const PAUSED: &str = "pause";
const HALT: &str = "square";
const TO_END: &str = "skip-forward";
const LOOP: &str = "repeat";
const END: &str = "arrow-right-to-line";
const CLICKS: &str = "metronome";
const DOT: &str = "circle-dot";
const ARMS: &str = "circle";
const COUNT: &str = "timer";
const BEFORE: &str = "rewind";
const SPAN: &str = "brackets";

/// **The switches `scope` has of its own**, each with its icon: where a pass
/// ends, the metronome and what a recording starts and is kept by, in the
/// applications that have them.
fn switches(scope: &[Verb]) -> impl Iterator<Item = (&'static str, &'static str)> {
    of(
        scope,
        &[
            (STOP_AT_END, END),
            (METRONOME, CLICKS),
            (COUNT_IN, COUNT),
            (PRE_ROLL, BEFORE),
            (PUNCH, SPAN),
        ],
    )
}

/// **The record tool and, where the window is what is armed, its arm
/// switch**: a multitrack arms tracks, whose headers and whose menu have it.
fn recording(scope: &[Verb]) -> impl Iterator<Item = (&'static str, &'static str)> {
    let whole = verbs::find(scope, ARM).is_some_and(|v| v.kind == verbs::ActionKind::Toggle);
    of(scope, &[(RECORD, DOT)]).chain(whole.then_some((ARM, ARMS)))
}

/// Those of `tools` that `scope` has.
fn of(
    scope: &[Verb],
    tools: &'static [(&'static str, &'static str)],
) -> impl Iterator<Item = (&'static str, &'static str)> {
    tools
        .iter()
        .copied()
        .filter(|(verb, _)| verbs::find(scope, verb).is_some())
}

/// **The transport's tools**, in the order every application shows them:
/// back to the start, play or pause, stop, on to the end, the loop switch,
/// and the end switch and the metronome where `scope` has them. Their tips are the verbs' words
/// in `scope` (or the window's).
#[must_use]
pub fn tools(scope: &[Verb]) -> Vec<Value> {
    [("to_start", TO_START), (PAUSE, PLAY), (STOP, HALT)]
        .into_iter()
        .chain(recording(scope))
        .chain([("to_end", TO_END), ("loop", LOOP)])
        .chain(switches(scope))
        .map(|(verb, icon)| {
            json!({"type": "button", "flat": true, "verb": verb, "icon": icon,
            "tip": verbs::label(scope, verb)})
        })
        .collect()
}

/// **The Transport menu's entries**, every application's: play, pause and
/// stop, the cursor to either end, the loop switch and, where `scope` has
/// them, the end switch and the metronome -- in the words of `scope` (or the window's).
#[must_use]
pub fn entries(scope: &[Verb]) -> Vec<Value> {
    let word = |verb: &str| crate::chrome::word(scope, verb);
    let mut entries = vec![word("play"), word(PAUSE), word(STOP)];
    entries.extend(recording(scope).map(|(verb, _)| word(verb)));
    if verbs::find(scope, ARM).is_some_and(|v| v.kind == verbs::ActionKind::Toggle) {
        entries.push(midi_inputs(scope));
        entries.extend(midi_outputs(scope));
    }
    entries.extend([
        json!("-"),
        word("to_start"),
        word("to_end"),
        json!("-"),
        word("loop"),
    ]);
    entries.extend(switches(scope).map(|(verb, _)| word(verb)));
    entries
}

/// **The entry that lists the MIDI inputs**, which the host fills as it opens
/// with those connected: a pick reports [`MIDI_INPUT`] and the input's name.
#[must_use]
pub fn midi_inputs(scope: &[Verb]) -> Value {
    let mut entry = crate::chrome::word(scope, MIDI_INPUT);
    entry["midi_inputs"] = json!(true);
    entry
}

/// **The entries of the MIDI outputs**: their list, which the host fills as
/// it does the inputs' ([`midi_inputs`]), and the program's own ports, made
/// and closed in the preferences. A page has the browser's and none of its
/// own.
pub fn midi_outputs(scope: &[Verb]) -> impl Iterator<Item = Value> {
    let ports = (!cfg!(target_arch = "wasm32")).then(|| crate::chrome::word(scope, MIDI_PORTS));
    [midi_output(scope, MIDI_OUTPUT, "The Instrument")]
        .into_iter()
        .chain(ports)
}

/// The list of the MIDI outputs for `verb`, `none` the entry that names none.
#[must_use]
pub fn midi_output(scope: &[Verb], verb: &str, none: &str) -> Value {
    let mut entry = crate::chrome::word(scope, verb);
    entry["midi_outputs"] = json!(none);
    entry
}

/// **The port a MIDI verb of `values` chooses**: the name a menu's pick or a
/// script's `{"input"}` or `{"output"}` gives, by `key`, and none for every
/// input, or for no output.
pub(crate) fn midi_port_of(values: &[Value], key: &str) -> Option<String> {
    let named = match crate::turn::verb_args::<Value>(values) {
        Some(args) => args[key].as_str().map(str::to_string),
        None => values.first().map(crate::turn::text),
    };
    named.filter(|name| !name.is_empty())
}

/// **The play tool shows what a press does**: the pause icon on the
/// window's `pause` reading while its transport rolls, the play icon while
/// it stands. `states` is a window's action readings, as an object.
pub fn show(states: &mut Value, rolling: bool) {
    if let Some(state) = states.get_mut(PAUSE).filter(|s| s.is_object()) {
        state["icon"] = json!(if rolling { PAUSED } else { PLAY });
    }
}

/// **The end switch reads where a pass ends**: on while a pass that is
/// not looped stops where the contents end, off while it rolls on. `ends`
/// is the playback's, `None` where there is none yet; a window with no
/// `stop_at_end` reading is left alone.
pub fn show_end(states: &mut Value, ends: Option<bool>) {
    if let Some(state) = states.get_mut(STOP_AT_END).filter(|s| s.is_object()) {
        state["checked"] = json!(ends.unwrap_or(false));
    }
}

/// **The metronome's switch reads the playback's**: on while the beats
/// sound; a window with no `metronome` reading is left alone.
pub fn show_metronome(states: &mut Value, on: bool) {
    if let Some(state) = states.get_mut(METRONOME).filter(|s| s.is_object()) {
        state["checked"] = json!(on);
    }
}

/// **Recording's readings**: `record` on while one is under way, and the
/// two switches on while bars are counted or played before one.
pub fn show_recording(states: &mut Value, recording: bool, count_in: bool, pre_roll: bool) {
    for (verb, on) in [
        (RECORD, recording),
        (COUNT_IN, count_in),
        (PRE_ROLL, pre_roll),
    ] {
        if let Some(state) = states.get_mut(verb).filter(|s| s.is_object()) {
            state["checked"] = json!(on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The play tool reads pause while the transport rolls and play while
    /// it stands; a window with no `pause` reading is left alone.
    #[test]
    fn the_play_tool_shows_what_a_press_does() {
        let mut states = json!({"pause": {"kind": "command"}, "play": {}});
        show(&mut states, true);
        assert_eq!(states["pause"]["icon"], "pause");
        show(&mut states, false);
        assert_eq!(states["pause"]["icon"], "play");
        assert!(states["play"].get("icon").is_none());
        let mut none = json!({});
        show(&mut none, true);
        assert_eq!(none, json!({}));
    }

    /// The two buttons are named by their verbs, and every tool has one.
    #[test]
    fn the_buttons_are_their_verbs() {
        assert_eq!(asked("pause"), Some(Asked::Toggle));
        assert_eq!(asked("stop"), Some(Asked::Stop));
        assert_eq!(asked("stop_at_end"), Some(Asked::StopAtEnd));
        assert_eq!(asked("play"), None);
        let tools = tools(&[]);
        let named: Vec<&str> = tools.iter().filter_map(|t| t["verb"].as_str()).collect();
        assert_eq!(named, ["to_start", "pause", "stop", "to_end", "loop"]);
        assert_eq!(tools[1]["tip"], "Play or pause");
    }

    /// **The end switch is the transport's where a pass can roll on**: a
    /// tool beside the loop and an entry after it, in the multitrack, the
    /// roll and the score, and nowhere in the audio editor; its reading is
    /// the playback's end.
    #[test]
    fn the_end_switch_stands_beside_the_loop_where_a_pass_can_roll_on() {
        let verbs_of = |values: Vec<Value>| -> Vec<String> {
            values
                .iter()
                .filter_map(|v| v["verb"].as_str().map(str::to_string))
                .collect()
        };
        for scope in [verbs::MULTITRACK, verbs::NOTES, verbs::SCORE] {
            let tools = verbs_of(tools(scope));
            let switches = ["loop", "stop_at_end", "metronome"];
            let at = tools.iter().position(|t| t == "loop").unwrap();
            assert_eq!(tools[at..at + 3], switches);
            let entries = verbs_of(entries(scope));
            let at = entries.iter().position(|t| t == "loop").unwrap();
            assert_eq!(entries[at..at + 3], switches);
            // a dot beside the stop where something is recorded, and what a
            // recording starts and is kept by after the switches, the
            // multitrack's
            assert_eq!(tools[3] == "record", scope != verbs::SCORE);
            assert_eq!(tools.last().unwrap() == "punch", scope == verbs::MULTITRACK);
        }
        assert!(!verbs_of(tools(verbs::AUDIO)).contains(&"stop_at_end".into()));
        assert!(!verbs_of(entries(verbs::AUDIO)).contains(&"stop_at_end".into()));
        let mut states = json!({"stop_at_end": {"kind": "toggle"}});
        show_end(&mut states, Some(true));
        assert_eq!(states["stop_at_end"]["checked"], true);
        show_end(&mut states, None);
        assert_eq!(states["stop_at_end"]["checked"], false);
        let mut none = json!({});
        show_end(&mut none, Some(true));
        assert_eq!(none, json!({}));
    }
}
