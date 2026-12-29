//! **An offline process of the take**: a list of effects rendered over the
//! selection, which is what says where, into a file the list then names
//! -- through the module a multitrack's region is processed by
//! ([`clausters_document::multitrack::render::processing`], made a score by
//! [`clausters_editing::render`]), so the take sounds through the effects
//! as a box with that list of processes sounds.

use std::collections::HashMap;

use clausters_core::wire::osc::OscMessage;
use clausters_document::multitrack::nodes::EffectDef;
use clausters_document::multitrack::render::{self, Job, Processing, Replaces};
use clausters_document::multitrack::{Defaults, Effect, Window};
use clausters_document::{Lifetime, NodeId, SourceRef};

use super::gestures::Edited;
use super::*;

/// Why a plugin's editor does not open over an effect that is not heard.
const UNHEARD: &str = "a plugin's editor opens over the effect as it sounds: turn Hear on";

/// Why a list with every effect bypassed is not applied.
pub(super) const ALL_BYPASSED: &str = "every process is bypassed, so there is nothing to apply";

/// The region a take's process renders, and the track it is alone on.
const REGION: NodeId = NodeId(2);
const TRACK: NodeId = NodeId(1);

/// **A process asked of the take**: its list of effects, what each def an
/// effect names is, and the `/def_send`s of the defs the engine's store
/// keeps -- what an offline render has no store to read itself.
#[derive(Debug, Clone, Default)]
pub struct Process {
    pub processes: Vec<Effect>,
    pub defs: HashMap<String, EffectDef>,
    pub sends: Vec<OscMessage>,
}

impl Process {
    /// Whether any of its effects is not bypassed.
    pub(super) fn heard(&self) -> bool {
        self.processes.iter().any(|e| !e.bypass)
    }
}

impl AudioEditor {
    /// **`process` rendered over the selection**, in place of what it read;
    /// with nothing selected it is refused, as every process is.
    pub(super) fn process(&mut self, process: &Process) -> Result<Edited, String> {
        if process.processes.is_empty() {
            return Err("a process names its effects".into());
        }
        if !process.heard() {
            return Err(ALL_BYPASSED.into());
        }
        if let Some(why) = self.banded("apply") {
            return Err(why.into());
        }
        let (start, end) = match self.file.presentation.selection {
            Some((a, b)) if b > a => (a, b),
            _ => return Err("select the span to process".into()),
        };
        let end = end.min(self.length());
        if end <= start {
            return Ok(None);
        }
        let list = self.edited_list(start, end)?;
        let frames = end - start;
        let seconds = frames as f64 / list.rate;
        let channels = list.channels.max(1) as usize;
        let multitrack = render::processing(
            &Processing {
                window: Window {
                    source: SourceRef {
                        source: SourceId(1),
                        lifetime: Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: seconds,
                },
                seconds,
                processes: &process.processes,
                matrix: None,
                channels,
            },
            TRACK,
            REGION,
            &Defaults::default(),
        );
        let job = Job {
            multitrack,
            from: 0.0,
            to: seconds,
            channels,
            name: "process".into(),
            replaces: Replaces::Nothing,
        };
        // each plugin in the state its effect keeps, as it was heard
        let (job, defs, sends) =
            clausters_editing::render::with_plugin_states(&job, &process.defs, &process.sends);
        let out = self.render_output("processed", "process")?;
        let step = clausters_editing::render::render(
            &job,
            list.rate,
            vec![clausters_editing::render::Take {
                reader: REGION,
                list: clausters_editing::render::TakeList::Parts(list.parts.clone()),
                channels,
            }],
            // a take has no notes
            Default::default(),
            defs,
            sends,
            &clausters_editing::render::Output {
                path: out.path.clone(),
                peaks: out.peaks.clone(),
                format: out.format.clone(),
                label: out.label.clone(),
            },
        )?;
        let id = self.rendered_as(&out, frames, list.rate, list.channels);
        let made = self.tree_of(&[part(id, 0, frames)]);
        let mut steps = vec![step];
        let replaced = self.put_over(start, frames, made, "process", &mut steps)?;
        let heard = process.processes.iter().filter(|e| !e.bypass);
        let names: Vec<&str> = heard.map(Effect::called).collect();
        Ok(Some((
            format!("apply {}", names.join(", ")),
            replaced,
            steps,
        )))
    }

    /// **The processes' panel shown or put away**: when shown, the
    /// catalog it browses is read for it ([`Self::wants_catalog`]), and the
    /// gain curve of the file in focus is put away, one process being in
    /// hand at a time.
    pub(super) fn set_processes_shown(&mut self, shown: bool) {
        if shown {
            if !self.processes_panel() {
                self.window_state.hearing = true;
                self.window_state.applied_over = None;
            }
            if self.envelope_panel() {
                self.put_away_envelope();
            }
        }
        self.window_state.processes_visible = shown;
        self.window_state.wants_catalog = shown;
    }

    /// Whether the processes' panel stands beside the take: shown, and not
    /// over a file that has its gain curve in hand.
    #[must_use]
    pub fn processes_panel(&self) -> bool {
        self.window_state.processes_visible && !self.envelope_panel()
    }

    /// **The list of effects** the processes' panel edits, which *Apply*
    /// renders while it is the process in hand.
    #[must_use]
    pub fn processes(&self) -> &[Effect] {
        &self.window_state.processes
    }

    /// **The list a script sets** (`{"processes": [...]}`), as the panel's
    /// browser would leave it: rendered by nothing until it is applied.
    pub(super) fn set_processes(&mut self, request: &Value, out: &mut Outcome) -> Option<String> {
        match serde_json::from_value(request["processes"].clone()) {
            Ok(processes) => {
                self.window_state.processes = processes;
                out.restructure |= self.processes_panel();
                None
            }
            Err(why) => Some(format!("processes are a list of effects: {why}")),
        }
    }

    /// **Whether the panel waits for the catalog it browses**, which only
    /// the context holding the engine reads: asked once, as the panel opens.
    pub(crate) fn wants_catalog(&mut self) -> bool {
        std::mem::take(&mut self.window_state.wants_catalog)
    }

    /// **The catalog the processes' panel browses**, as the engine read its
    /// def store: each row a def's entry with its `controls`.
    pub fn set_catalog(&mut self, catalog: Vec<serde_json::Value>) {
        self.window_state.fx.catalog = catalog;
    }

    /// **The presets the processes' panel lists**, by def, as the data
    /// folder keeps them.
    pub fn set_presets(&mut self, presets: clausters_document::multitrack::presets::ByDef) {
        self.window_state.fx.presets = presets;
    }

    /// **Whether widget `widget` said with `tag`, or the verb `tag`, reads
    /// or gives an effect's settings whole**
    /// ([`crate::effects::asks_settings`]).
    pub(crate) fn asks_settings(&self, widget: i64, tag: &str) -> bool {
        crate::effects::asks_settings(self.window_state.dialogs.name(widget), tag)
    }

    /// **Each effect in hand in the state its node is in**, by its id.
    pub(crate) fn set_heard_states(&mut self, processes: Vec<Effect>) {
        self.window_state.processes = processes;
    }

    /// The effects whose plugin's state a hand gave since it was last asked:
    /// a preset, settings pasted.
    pub(crate) fn take_states_given(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.window_state.states_given)
    }

    /// **The list in hand is `effects` now**, as its panel or a script left
    /// it.
    fn processes_edited(&mut self, effects: Vec<Effect>, out: &mut Outcome) {
        // a list of other rows is a panel drawn again; a value set is
        // corrected in place
        out.restructure |= crate::effects::reshapes(&self.window_state.processes, &effects)
            && self.processes_panel();
        let given = crate::effects::states_given(&self.window_state.processes, &effects);
        let given = given.into_iter().map(|(effect, _)| effect);
        self.window_state.states_given.extend(given);
        self.window_state.processes = effects;
    }

    /// **A verb over the presets of an effect in hand**
    /// (`{"effect", "preset"}`; the effect chosen in the panel with none).
    pub(super) fn preset_act(
        &mut self,
        verb: &str,
        request: &Value,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let state = &self.window_state;
        let at = match request["effect"].as_u64() {
            Some(id) => state.processes.iter().position(|e| e.id == id),
            None => Some(state.fx.place(&state.processes)),
        };
        let Some(at) = at else {
            let why = format!("the list holds no effect {}", request["effect"]);
            return (Some(why), Vec::new());
        };
        let name = request["preset"].as_str().unwrap_or_default();
        if verb == "save_preset" {
            return match state.fx.kept(&state.processes, at, name) {
                Ok(preset) => {
                    out.preset = Some(Box::new(preset));
                    (None, Vec::new())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        match state.fx.loaded(&state.processes, at, name) {
            Ok(effects) => {
                self.processes_edited(effects, out);
                (None, self.processes_corrections())
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **What the processes' panel shows**, when it is shown and the window
    /// numbered its widgets: the effects' browser and chain the multitrack's
    /// panel shows ([`crate::effects`]), over the list in hand.
    pub(super) fn processes_contents(&self) -> Option<Vec<serde_json::Value>> {
        let ids = &self.window_state.dialogs.ids;
        if self.in_hand() != Some(InHand::Effects)
            || !ids.contains_key(crate::effects::names()[0].as_str())
        {
            return None;
        }
        let parts = self.window_state.fx.sections(
            ids,
            "Processes",
            &self.window_state.processes,
            &[],
            &|effect, control| self.view_of(effect, control),
        );
        let head = ("", self.in_hand_head());
        let parts = parts
            .iter()
            .map(|(title, widgets)| (title.as_str(), widgets.clone()));
        crate::panels::parted(std::iter::once(head).chain(parts).collect())
    }

    /// **A widget of the processes' panel spoke**: the list in hand edited,
    /// or what the panel shows moved; `None` for a widget not its own. The
    /// list is the window's and enters no history: what a render of it
    /// leaves does.
    pub(super) fn processes_event(
        &mut self,
        name: &str,
        tag: &str,
        values: &[serde_json::Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let said =
            self.window_state
                .fx
                .said(name, tag, values, &self.window_state.processes, &[])?;
        match said {
            crate::effects::Said::Shown { restructure } => out.restructure |= restructure,
            crate::effects::Said::Chain(effects, _) => self.processes_edited(effects, out),
            crate::effects::Said::Keep(preset) => out.preset = Some(preset),
            crate::effects::Said::Refused(why) => return Some((Some(why), Vec::new())),
            // a take has no bus to listen to, so the panel offers none
            crate::effects::Said::Sidechain { .. } => {}
            // over the node the effect is heard as
            crate::effects::Said::Editor { effect } => {
                if !self.hearing() {
                    return Some((Some(UNHEARD.into()), Vec::new()));
                }
                out.plugin_editor = Some(effect);
            }
        }
        Some((None, self.processes_corrections()))
    }

    /// **A plugin's own editor moved a parameter** of an effect heard, as
    /// the engine told it: the list in hand holds the value, and the panel
    /// shows it. What it modulates on its own is the plugin's.
    pub(super) fn plugin_moved(&mut self, moved: &Value) -> Vec<Correction> {
        let at = self
            .window_state
            .processes
            .iter()
            .position(|effect| moved["effect"] == effect.id);
        let (Some(at), "parameter", Some(control), Some(value)) = (
            at,
            moved["action"].as_str().unwrap_or_default(),
            moved["control"].as_str(),
            moved["value"].as_f64(),
        ) else {
            return Vec::new();
        };
        self.window_state.processes =
            crate::effects::set(&self.window_state.processes, at, control, value);
        self.processes_corrections()
    }

    /// The nodes the effects in hand are heard as, by effect.
    pub(crate) fn set_heard_nodes(&mut self, nodes: Vec<(u64, i32)>) {
        self.window_state.heard_nodes = nodes;
    }

    /// The nodes the effects in hand are heard as, by effect.
    pub(crate) fn heard_nodes(&self) -> &[(u64, i32)] {
        &self.window_state.heard_nodes
    }

    /// **What the effects in hand say of their gain**, while they are heard:
    /// what the panel is corrected with where that changed.
    pub(crate) fn set_heard_readings(
        &mut self,
        readings: Vec<clausters_editing::playback::EffectReading>,
    ) -> Vec<Correction> {
        if readings == self.window_state.heard_readings {
            return Vec::new();
        }
        self.window_state.heard_readings = readings;
        self.processes_corrections()
    }

    /// What `control` of effect `effect` in hand shows: its own value, and
    /// for what the effect says or is given, the bus of it while it is heard.
    fn view_of(&self, effect: u64, control: &str) -> crate::effects::View {
        let mut readings = self.window_state.heard_readings.iter();
        let said = readings.find(|said| said.id == effect);
        crate::effects::View {
            reads: said.and_then(|said| crate::effects::read_of(said, control)),
            ..Default::default()
        }
    }

    /// **What the processes' panel is corrected with**, when what it shows
    /// moved.
    fn processes_corrections(&self) -> Vec<Correction> {
        if !self.processes_panel() {
            return Vec::new();
        }
        self.window_state
            .fx
            .corrections(
                &self.window_state.dialogs.ids,
                &self.window_state.processes,
                &[],
                &|effect, control| self.view_of(effect, control),
            )
            .into_iter()
            .map(|(id, props)| Correction {
                widget: i64::from(id),
                props: serde_json::Value::Object(props),
            })
            .collect()
    }

    /// **The list rendered is the one in hand**, so the panel shows it and
    /// a second Apply renders it again elsewhere; and it is heard no more,
    /// being in the take now.
    pub(super) fn processed(&mut self, processes: Vec<Effect>) {
        self.window_state.processes = processes;
        self.heard_until_selected();
    }

    /// **A process asked, landed** as an edit of the take is.
    pub(crate) fn process_event(
        &mut self,
        process: &Process,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let edited = self.process(process);
        if matches!(edited, Ok(Some(_))) {
            out.processed = Some(process.processes.clone());
            out.restructure |= self.processes_panel();
        }
        self.land_edited("process", &[], edited, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::{Editing, Member};
    use clausters_document::multitrack::nodes::EffectDef;

    fn editor() -> AudioEditor {
        let mut e =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":48000}"#).unwrap();
        call_json(&mut e, r#"{"verb":"window","widget":10}"#);
        e
    }

    fn halving() -> Process {
        Process {
            processes: vec![Effect::new(1, "mono_halve")],
            defs: HashMap::from([(
                "mono_halve".to_string(),
                EffectDef {
                    inputs: 1,
                    outputs: 1,
                    controls: vec!["in".into(), "out".into(), "by".into()],
                    ..Default::default()
                },
            )]),
            sends: Vec::new(),
        }
    }

    /// **The selection is rendered through the list into a file the take
    /// then reads there**, by the score a region's process is.
    #[test]
    fn a_process_renders_the_selection_into_a_file_the_take_reads() {
        let mut e = editor();
        e.file.presentation.selection = Some((12_000, 24_000));
        let (label, list, steps) = e.process(&halving()).unwrap().unwrap();
        assert_eq!(label, "apply mono_halve");
        assert_eq!(list.frames(), 48_000, "the take keeps its length");
        let wire = clausters_editing::apply::steps_json(&steps).to_string();
        assert!(wire.contains("processed.w64"), "{wire}");
        assert!(
            wire.contains(r#""start":12000"#),
            "the job reads the selection"
        );
        let flat = list.to_vec();
        assert_eq!(flat.len(), 3, "before, the render, after");
        assert_eq!(flat[1].source.range.map(|r| r.end - r.start), Some(12_000));
    }

    /// **No process acts on what is not selected**: with no selection Reverse
    /// and Apply are offered as neither, and asked for all the same
    /// they say why.
    #[test]
    fn a_process_with_nothing_selected_is_refused() {
        let mut e = editor();
        e.window_state.processes = halving().processes;
        let states =
            |e: &AudioEditor| e.actions(0, ServerInstance::default(), false, false, false, false);
        e.window_state.processes_visible = true;
        for verb in ["reverse", "apply"] {
            let state = &states(&e)[verb];
            assert!(!state.enabled && state.unselected, "{verb}: {state:?}");
        }
        assert_eq!(
            e.process(&halving()).unwrap_err(),
            "select the span to process"
        );
        assert_eq!(e.reverse(&[]).unwrap_err(), "select the span to reverse");
        e.file.presentation.selection = Some((0, 48_000));
        for verb in ["reverse", "apply"] {
            assert!(states(&e)[verb].enabled, "{verb}");
        }
    }

    /// **An effect bypassed is not applied**: a list of them alone changes
    /// nothing, so Apply is not offered and refused; and one among others
    /// is not in the history's words.
    #[test]
    fn a_process_bypassed_is_not_applied() {
        let mut e = editor();
        e.file.presentation.selection = Some((0, 48_000));
        let mut process = halving();
        let mut off = process.processes[0].clone();
        off.id = 2;
        off.name = Some("off".into());
        off.bypass = true;
        process.processes.push(off);
        let (label, ..) = e.process(&process).unwrap().unwrap();
        assert_eq!(label, "apply mono_halve");
        process.processes.remove(0);
        assert_eq!(e.process(&process).unwrap_err(), ALL_BYPASSED);
        e.window_state.processes = process.processes;
        e.window_state.processes_visible = true;
        e.file.presentation.selection = Some((0, 48_000));
        let states = e.actions(0, ServerInstance::default(), false, false, false, false);
        assert!(!states["apply"].enabled, "{:?}", states["apply"]);
    }

    /// **A def nobody knows is refused**, and nothing is rendered; with no
    /// engine, an editing context knows none.
    #[test]
    fn a_process_over_a_def_nobody_knows_is_refused() {
        let mut e = editor();
        e.file.presentation.selection = Some((0, 48_000));
        let mut process = halving();
        process.defs.clear();
        let why = e.process(&process).unwrap_err();
        assert!(why.contains("no def of that name"), "{why}");
        let mut editing = Editing::default();
        let id = editing.join("take", Member::Audio(Box::new(editor())));
        let asked = editing.act(
            id,
            &serde_json::json!({"verb": "process", "processes": [{"id": 1, "def": "mono_halve"}]}),
        );
        let Some(turned) = asked else {
            return;
        };
        let crate::editing::Outcome::Audio(out) = turned.outcome else {
            panic!("audio");
        };
        assert!(!out.changed, "nothing was rendered");
    }
}

#[cfg(test)]
mod panel_tests {
    use super::*;

    fn numbered() -> AudioEditor {
        let mut e =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":48000}"#).unwrap();
        let names: Value =
            serde_json::from_str(&call_json(&mut e, r#"{"verb":"dialogs"}"#)).unwrap();
        let ids: serde_json::Map<String, Value> = names["dialogs"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str().unwrap().to_string(), json!(100 + i)))
            .collect();
        call_json(
            &mut e,
            &json!({"verb": "window", "widget": 10, "dialogs": ids}).to_string(),
        );
        e
    }

    fn has_title(tree: &Value, title: &str) -> bool {
        (tree["title"] == title && tree["shown"] != false)
            || tree["children"]
                .as_array()
                .is_some_and(|c| c.iter().any(|c| has_title(c, title)))
    }

    /// **The panel stands beside the take while shown**, the effects'
    /// browser over the list in hand, and a script's list is what it shows.
    #[test]
    fn the_processes_panel_shows_the_list_in_hand() {
        let mut e = numbered();
        let tree: Value =
            serde_json::from_str(&call_json(&mut e, r#"{"verb":"window","widget":10}"#)).unwrap();
        assert!(!has_title(&tree, "Processes"));
        let out = e
            .turn_verb(&json!({"verb": "show_panel:processes"}), 1)
            .unwrap()
            .unwrap();
        assert!(out.restructure);
        assert!(e.processes_panel());
        assert!(e.wants_catalog(), "the catalog is asked once, as it opens");
        assert!(!e.wants_catalog());
        e.window_state.processes = vec![Effect::new(1, "mono_halve")];
        let tree: Value =
            serde_json::from_str(&call_json(&mut e, r#"{"verb":"window","widget":10}"#)).unwrap();
        assert!(has_title(&tree, "Processes"));
        assert!(
            tree.to_string().contains("mono_halve"),
            "the chain lists it"
        );
        e.turn_verb(&json!({"verb": "hide_panel:processes"}), 2)
            .unwrap()
            .unwrap();
        assert!(!e.processes_panel());
    }

    /// **A control dragged is corrected under the hand**: a value set does
    /// not draw the window again, which would let go of the slider being
    /// dragged; a bypass changes a row of the chain, and does.
    #[test]
    fn a_control_moved_keeps_the_panel_it_is_in() {
        let mut e = numbered();
        e.set_catalog(vec![
            json!({"name": "darken", "family": "synth", "kind": "effect",
            "tags": [], "channels": "stereo", "inputs": 2, "outputs": 2,
            "controls": [{"name": "in", "default": 0}, {"name": "out", "default": 0},
                         {"name": "freq", "default": 1000, "min": 20, "max": 20000}]}),
        ]);
        e.turn_verb(&json!({"verb": "show_panel:processes"}), 1)
            .unwrap()
            .unwrap();
        e.window_state.processes = vec![Effect::new(1, "darken")];
        let id = |e: &AudioEditor, name: &str| e.window_state.dialogs.ids[name];
        let said = |e: &mut AudioEditor, name: &str, value: Value| {
            let widget = id(e, name);
            e.event(
                &Event {
                    addr: "/gui_event".into(),
                    args: vec![json!(widget), json!(1), json!(1), value],
                },
                1,
            )
        };
        let out = said(&mut e, "fx:ctl:0", json!(5969.0));
        assert!(!out.restructure, "the slider stays under the hand");
        assert_eq!(e.processes()[0].values["freq"], 5969.0);
        let out = said(&mut e, "fx:bypass", json!(1));
        assert!(out.restructure, "a row of the chain changed");
        assert!(e.processes()[0].bypass);
    }
}
