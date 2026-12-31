//! **What the window draws**: its GuiDef, the props of the tracks and of the
//! ruler, and the correction that hands a widget its picture back.

use super::*;

impl MultitrackEditor {
    /// **The window's actions as they read now**, by verb: `undo` and `redo`
    /// as the context's history reads, the snap switch, the automatic
    /// crossfade, how a box of samples is drawn, and where a pass ends
    /// (`stops_at_end`, the transport's, which its holder reads).
    #[must_use]
    pub fn actions(
        &self,
        undo: bool,
        redo: bool,
        stops_at_end: Option<bool>,
    ) -> std::collections::BTreeMap<&'static str, clausters_editing::verbs::ActionState> {
        // with no multitrack, what refuses a verb is that nothing is open, not
        // what the history reads: the first reason given is the one kept
        let open = self.has_document();
        let held = self.held_readings();
        let mut actions = crate::chrome::grid_actions(
            crate::chrome::App::Multitrack,
            true,
            self.saves,
            undo || !open,
            redo || !open,
            &|verb| match verb {
                crate::notes::editor::SNAP_VERB => Some(self.snap),
                GRID_RELATIVE_VERB => Some(self.grid_relative),
                crate::grid::LINES => Some(self.grid_lines),
                policy::AUTO_FADES => Some(self.multitrack().defaults.fade.is_some()),
                STOP_AT_END_VERB => stops_at_end,
                LOOP_KEY => Some(self.looping),
                arrange_panel::PLAY_CHAIN_VERB => Some(self.plays_chain),
                crate::transport::PUNCH => Some(self.multitrack().punch.is_some()),
                crate::overview::VERB => Some(self.overview),
                VIEW_WAVE_VERB => Some(self.samples_view == WAVE),
                VIEW_SPECTROGRAM_VERB => Some(self.samples_view == SPECTROGRAM),
                _ if crate::panels::entry_of(verb).is_some() => crate::panels::checked(self, verb),
                _ if let Some((rise, shape)) = projection::fade_shape_of(verb) => {
                    Some(self.held_fade_shape(rise) == Some(shape))
                }
                mixer_panel::SOLO_EXCLUSIVE_VERB => Some(self.solo_exclusive),
                links_panel::QUICK_LINK_VERB => Some(self.quick.is_some()),
                _ if let Some(on) = held.reads(verb) => Some(on),
                _ => policy::chosen(&self.policies(), verb)
                    .or_else(|| self.ruler_unit.chosen_by(verb))
                    .or_else(|| self.follow.chosen_by(verb))
                    .or_else(|| crate::grid::chosen_by(self.grid, verb))
                    .or_else(|| self.headers.chosen_by(verb))
                    .or_else(|| {
                        region_verbs::real_time_stretch_of(verb)
                            .map(|s| self.multitrack().defaults.real_time_stretch == s)
                    }),
            },
        );
        // before anything else refuses them: the first reason is the one kept
        if !open {
            for (verb, state) in &mut actions {
                if !crate::chrome::NEEDS_NO_FILE.contains(verb) {
                    state.refuse("no file is open");
                }
            }
        }
        // **A track's own menu names the track**: what it offers is that
        // track's to do, whatever the hand holds
        for (verb, named) in [
            ("freeze", "freeze:"),
            ("unfreeze", "unfreeze:"),
            (mixer_panel::SET_FOLDER_VERB, "set_folder:"),
            (mixer_panel::FOLDER_SUM_VERB, "folder_sum:"),
            (sums::FOLDER_VIEW_VERB, "folder_view:"),
            (sums::MEASURE_SUM_VERB, "measure_sum:"),
        ] {
            if let Some(state) = actions.get(verb).cloned() {
                actions.insert(named, state);
            }
        }
        // **A render of what the hand holds needs a box held**, and a
        // freeze tracks with one that is not frozen, an unfreeze with one
        // that is
        for verb in ["freeze", "unfreeze"] {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            let tracks = self.held_tracks();
            if tracks.is_empty() {
                state.refuse_unheld("no track is held");
            } else if let Err(why) = self.freeze_of(tracks, verb == "freeze") {
                state.refuse(&why);
            }
        }
        let processed = self.held.first().is_some_and(|id| {
            self.multitrack()
                .locate(*id)
                .is_some_and(|(_, _, r)| r.processed.is_some())
        });
        for verb in ["glue", "render_in_place", "clear_processes"] {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            if self.held.is_empty() {
                state.refuse_unheld("no box is held");
            } else if verb == "clear_processes" && !processed {
                state.refuse("the box has no processes");
            }
        }
        // **A recording needs a track armed to begin**, and none to be ended
        if let Some(state) = actions.get_mut(crate::transport::RECORD)
            && self.armed().is_empty()
            && !matches!(self.under_way(), Some(recording::UnderWay::Rolling { .. }))
        {
            state.refuse("no track is armed");
        }
        // **The MIDI input and output are a held track's**, and a box of
        // notes has an output of its own
        use crate::transport::{MIDI_INPUT, MIDI_OUTPUT};
        for verb in [MIDI_INPUT, MIDI_OUTPUT, recording::REGION_MIDI_OUTPUT] {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            if verb == recording::REGION_MIDI_OUTPUT {
                if self.held.is_empty() {
                    state.refuse_unheld("no box is held");
                } else if !self.held.iter().all(|id| self.is_notes(*id)) {
                    state.refuse("a box of audio plays no notes");
                }
            } else if self.held_tracks().is_empty() {
                state.refuse("no track is held");
            }
            state.value = self.held_midi_port(verb);
        }
        // **Showing take lanes needs a track that holds more than one**
        if let Some(state) = actions.get_mut(timeline_verbs::SHOW_LANES_VERB)
            && !self
                .multitrack()
                .tracks
                .iter()
                .any(|t| t.take_lanes.len() > 1)
        {
            state.refuse("no track holds more than one take lane");
        }
        // **A fold needs a folder**
        if let Some(state) = actions.get_mut(mixer_panel::FOLD_VERB)
            && !self.multitrack().tracks.iter().any(|t| t.is_folder())
        {
            state.refuse("the multitrack has no folder");
        }
        // **Hiding needs a track held**, and showing every one a hidden one
        if let Some(state) = actions.get_mut(tracks_panel::HIDE_TRACKS_VERB)
            && self.held_tracks().is_empty()
        {
            state.refuse("no track is held");
        }
        if let Some(state) = actions.get_mut(tracks_panel::SHOW_EVERY_TRACK_VERB)
            && !self.any_track_hidden()
        {
            state.refuse("no track is hidden");
        }
        // **The sources nothing reads need one**
        if self.unused_sources().is_empty() {
            for verb in [
                source_verbs::SELECT_UNUSED_SOURCES_VERB,
                source_verbs::REMOVE_UNUSED_SOURCES_VERB,
            ] {
                if let Some(state) = actions.get_mut(verb) {
                    state.refuse(source_verbs::EVERY_ONE_USED);
                }
            }
        }
        // **Taking out of a folder needs a held track a folder holds**, and
        // a folder's sum a folder held
        if let Some(state) = actions.get_mut(mixer_panel::SET_FOLDER_VERB) {
            // held first: the multitrack's guard is not taken twice
            let held = self.held_tracks();
            let multitrack = self.multitrack();
            if held.is_empty() {
                state.refuse("no track is held");
            } else if !held.iter().any(|id| {
                clausters_document::multitrack::routing::folder_of(&multitrack, *id).is_some()
            }) {
                state.refuse("no track held is in a folder");
            }
        }
        for verb in [
            mixer_panel::FOLDER_SUM_VERB,
            sums::FOLDER_VIEW_VERB,
            sums::MEASURE_SUM_VERB,
        ] {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            let held = self.held_tracks();
            let multitrack = self.multitrack();
            if !held
                .iter()
                .any(|id| multitrack.track(*id).is_some_and(|t| t.is_folder()))
            {
                state.refuse("no folder is held");
            }
        }
        // **The verbs over regions need a box held** (a regroup, a group
        // undone), and a fill and a trim to the range a time range too
        for verb in REGION_VERBS {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            if *verb == "regroup" {
                if self.ungrouped.is_empty() {
                    state.refuse("no group was undone to make again");
                }
            } else if matches!(*verb, "fill" | "trim_to_range") && self.range.is_none() {
                state.refuse("no time range is selected");
            } else if self.held.is_empty() {
                state.refuse_unheld("no box is held");
            }
        }
        // **A quantize needs a box held and a grid**
        if let Some(state) = actions.get_mut("quantize") {
            if self.grid <= 0.0 {
                state.refuse(region_verbs::NO_GRID);
            } else if self.held.is_empty() {
                state.refuse_unheld("no box is held");
            }
        }
        // **A split and a join need a box held**; a copy, a cut and a delete
        // that or the area of a time range, and a delete a track held too
        for verb in ["split", "join", "copy", "cut", "delete"] {
            let area = matches!(verb, "copy" | "cut" | "delete") && self.range.is_some();
            let track = verb == "delete"
                && !(self.held_by_header.is_empty() && self.curves_held.is_empty());
            if let Some(state) = actions.get_mut(verb)
                && self.held.is_empty()
                && !area
                && !track
            {
                state.refuse_unheld("no box is held");
            }
        }
        // **The area's verbs need a time range**
        if self.range.is_none() {
            for verb in policy::AREA_VERBS {
                if let Some(state) = actions.get_mut(verb) {
                    state.refuse("no time range is selected");
                }
            }
        }
        actions
    }

    /// **What the window's status bar says of the multitrack**: the rate it
    /// runs at, and the bit depth of the files it writes of its own (a
    /// decoded import, a render in place), which is the depth its sources
    /// are processed in.
    pub fn status_items(&self) -> Value {
        let mut items = vec![crate::chrome::rate_fact(self.rate)];
        items.extend(crate::chrome::depth_fact(crate::kinds::FLOAT));
        Value::Array(items)
    }

    /// **The window**, composed around the multitrack's widget and ruler ids, which
    /// are the ones a hand's gestures come back on.
    pub fn window(&mut self, widget: i32, ruler: i32) -> Value {
        self.widget = Some(widget);
        self.ruler = Some(ruler);
        self.dialogs.ruler = Some(ruler);
        let held = self.dialogs.dialogs(dialogs::forms());
        let mut def = self.composed(widget, ruler, held.as_deref(), crate::multitrack::window);
        def["params"] = Value::Array(self.declared());
        for (key, value) in self.own_props() {
            set_on(&mut def, widget, &key, &value);
        }
        self.compose_panels(&mut def, widget, ruler);
        self.remember_names();
        // what the file kept of the window, handed back to it
        if !self.file().handed.is_empty()
            && let Some(root) = def.as_object_mut()
        {
            root.insert("kept".into(), Value::Object(self.file().handed.clone()));
        }
        def
    }

    /// **Everything `widget` should be drawing**, for a correction: the
    /// [`picture`](Self::picture), and the names it tells the host the rows,
    /// the boxes and the curves are called, kept as told.
    pub fn props(&mut self, widget: i32) -> Map<String, Value> {
        let props = self.picture(widget);
        if self.ruler != Some(widget) {
            self.remember_names();
        }
        props
    }

    /// **Everything `widget` should be drawing**, with nothing kept of having
    /// said it: what a holder that redraws the window itself reads, while the
    /// names it tells stay this editor's to settle ([`settle`](Self::settle)).
    pub fn picture(&self, widget: i32) -> Map<String, Value> {
        let (multitrack, ruler) = (
            self.widget.unwrap_or(widget),
            self.ruler.unwrap_or(i32::MIN),
        );
        let mut props = self.composed(multitrack, ruler, None, |w| {
            crate::multitrack::props(w, widget)
        });
        if widget == multitrack && !props.is_empty() {
            props.extend(self.own_props());
        }
        props
    }

    /// **What the multitrack widget draws that is this window's own** and
    /// not the projection's: one list for the window defined and for every
    /// correction, so a window defined again (a panel shown) draws what the
    /// corrections said.
    pub(super) fn own_props(&self) -> Map<String, Value> {
        let mut props = Map::new();
        // how a box of samples is drawn: its take's waveform or spectrogram
        props.insert("view".into(), json!(self.samples_view));
        // and what that spectrogram analyzes, kept beside the take's peaks
        props.insert("keep_analysis".into(), json!(1));
        // The time range is drawn where the hand sweeps one, so a span set
        // from the client shows as the band a sweep leaves.
        let (start, len) = self
            .range
            .map_or((0.0, 0.0), |(a, b)| (a * self.rate, (b - a) * self.rate));
        props.insert("sel_start".into(), json!(start));
        props.insert("sel_len".into(), json!(len));
        if let Some(lists) = self.lists() {
            props.insert("lists".into(), lists);
        }
        // the effects' controls a curve may drive, which only the
        // catalog knows
        props.insert("fx_ports".into(), self.fx_ports());
        // the folders this window folds, which offers every folder the
        // toggle
        props.insert("folded".into(), json!(self.folded_names()));
        // which of them show their sum, and the sums that are measured
        props.insert("summed".into(), json!(self.summed_names()));
        props.insert("sums".into(), self.sums_said());
        props
    }

    /// **Every widget of the window, corrected**, with nothing to retire -- what
    /// a history step leaves behind, and what a second window over the multitrack
    /// is told when this one edited it.
    pub fn resync_all(&mut self, version: i64) -> Answer {
        if self.has_document() && !self.observes_document() {
            return Answer::Silent;
        }
        self.sources_told.replace(None);
        // the parameters first: the views after them name them
        let mut corrections: Vec<Correction> = self.declared_correction().into_iter().collect();
        for widget in [self.widget, self.ruler].into_iter().flatten() {
            corrections.extend(self.resync(i64::from(widget)));
        }
        corrections.extend(self.cursor_moved());
        corrections.extend(self.panels_corrections());
        conversation::answer(0, version, None, corrections)
    }

    /// Whether a source of the multitrack is `sequence`.
    pub(crate) fn has_sequence(&self, sequence: &crate::notes::Shared) -> bool {
        let mut held = self.doc.sequences.values();
        held.any(|held| std::sync::Arc::ptr_eq(held, sequence))
    }

    /// **What the window is told of an edit of `sequence`** made in a roll or a
    /// page: the notes its boxes draw and the measured sums that still hold,
    /// or `None` where no source of the multitrack is that sequence.
    pub(crate) fn sequence_moved(
        &self,
        sequence: &crate::notes::Shared,
        version: i64,
    ) -> Option<Answer> {
        let widget = self.widget.filter(|_| self.has_sequence(sequence))?;
        if self.has_document() && !self.observes_document() {
            return Some(Answer::Silent);
        }
        let props = self.over_sources(|multitrack, look, lanes| {
            projection::said(multitrack, look, lanes, &["notes"])
        });
        let notes = Correction {
            widget: i64::from(widget),
            props: Value::Object(props),
        };
        let mut corrections = vec![notes];
        // a measured sum was rendered from what the boxes played before
        corrections.extend(self.sums_corrections());
        // and the list of the sources says how long the sequence is
        corrections.extend(self.sources_followed());
        Some(conversation::answer(0, version, None, corrections))
    }

    /// **A name the host minted is answered with the one the multitrack kept.**
    ///
    /// A gesture is normally answered with an acknowledgement alone, because the
    /// report described the result. Where the host **makes** something -- a
    /// track from a double click, a box from a split -- the host mints the word
    /// and the document mints the id, and a name the multitrack does not know is
    /// read as something new on the next report. So when what the host was last
    /// told differs from what the multitrack now holds, the multitrack goes back whole.
    ///
    /// Called once a changed turn has been carried out -- after a minted source
    /// has a buffer, so the box that windows it draws. **What is said of the things
    /// an edit made goes with it** (`of_made`), since the window had none by
    /// their names before.
    pub fn settle(&mut self, version: i64) -> Answer {
        let of_made = std::mem::take(&mut self.of_made);
        let (Some(_), Some(widget), Some(told)) = (self.window, self.widget, self.told.as_ref())
        else {
            return Answer::Silent;
        };
        let mut corrections = Vec::new();
        if *told != self.names() {
            corrections = self.resync(i64::from(widget));
        }
        corrections.extend(of_made);
        if corrections.is_empty() {
            return Answer::Silent;
        }
        conversation::answer(0, version, None, corrections)
    }

    /// The window over the editor's state, handed to `f`.
    pub(super) fn composed<T>(
        &self,
        widget: i32,
        ruler: i32,
        dialogs: Option<&[Value]>,
        f: impl FnOnce(&Window<'_>) -> T,
    ) -> T {
        self.stated.set(self.stated.get() + 1);
        // read before the multitrack is held, since it reads it too
        let lanes = self.lanes_shown();
        let params = self.header_params();
        let recording = self.recording_props();
        let multitrack = self.multitrack();
        let tempo = projection::tempo_map(&multitrack);
        let table = self.sources_table();
        let look = Look {
            rate: self.rate,
            sources: &table,
            policies: Default::default(),
        };
        f(&Window {
            multitrack: &multitrack,
            look: &look,
            tempo: &tempo,
            widget,
            ruler,
            unit: self.ruler_unit,
            follow: self.follow,
            overview: self.overview_of(widget),
            link: self.link,
            cursor: self.cursor_in(&tempo),
            meters: &self.meters,
            params: &params,
            transport: self.transport,
            title: &self.title,
            size: self.size,
            close_form: self.close_form,
            asks: self.asks,
            saves: self.saves,
            dialogs,
            bare: self.bare,
            empty: !self.has_document(),
            grid: self.grid,
            snap: self.snap,
            grid_relative: self.grid_relative,
            grid_lines: self.grid_lines,
            headers: &self.headers,
            recording: &recording,
            lanes: &lanes,
        })
    }

    /// **The window's overview**, over `widget`: none while it is hidden,
    /// with no file open, or in a window with no chrome.
    pub(super) fn overview_of(&self, widget: i32) -> Option<crate::overview::Overview> {
        (self.overview && !self.bare && self.has_document())
            .then(|| crate::overview::Overview::of(&self.dialogs.ids, widget))?
    }

    /// What the multitrack calls its rows, its boxes and its curves.
    pub(super) fn names(&self) -> [HashSet<String>; 3] {
        let named = projection::names(&self.multitrack());
        let set = |key: &str| -> HashSet<String> {
            named[key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        [set("rows"), set("boxes"), set("curves")]
    }

    fn remember_names(&mut self) {
        self.told = Some(self.names());
    }

    /// What `widget` should be drawing, as the one correction it needs.
    pub(super) fn resync(&mut self, widget: i64) -> Vec<Correction> {
        let Ok(id) = i32::try_from(widget) else {
            return Vec::new();
        };
        if let Some(named) = self.named(widget) {
            return self.stands(&named);
        }
        let props = self.props(id);
        if props.is_empty() {
            return Vec::new();
        }
        vec![Correction {
            widget,
            props: Value::Object(props),
        }]
    }

    /// **What the ruler draws of the timeline**: its markers, its spans (the
    /// sections), its punch, and the tempo and the bars it counts by, with their changes.
    pub(super) fn ruler_marks(&self) -> Map<String, Value> {
        let Some(ruler) = self.ruler else {
            return Map::new();
        };
        let picture = self.picture(ruler);
        let keys = [
            "markers",
            "spans",
            "punch",
            "changes",
            "tempo_map",
            "bars",
            "meter_map",
        ];
        keys.into_iter()
            .filter_map(|key| Some((key.to_string(), picture.get(key)?.clone())))
            .collect()
    }

    /// The corrections that tell the ruler its marks, and the multitrack the
    /// markers a box's edge snaps to.
    pub(super) fn marks_corrections(&self) -> Vec<Correction> {
        let mut out = Vec::new();
        let marks = self.ruler_marks();
        if let Some(ruler) = self.ruler {
            out.push(Correction {
                widget: i64::from(ruler),
                props: Value::Object(marks.clone()),
            });
        }
        if let (Some(widget), Some(markers)) = (self.widget, marks.get("markers")) {
            out.push(Correction {
                widget: i64::from(widget),
                props: json!({ "markers": markers }),
            });
        }
        out
    }
}

/// Sets `key` on the node of `def` whose id is `widget`.
fn set_on(def: &mut Value, widget: i32, key: &str, value: &Value) -> bool {
    if def["id"].as_i64() == Some(i64::from(widget))
        && let Some(map) = def.as_object_mut()
    {
        map.insert(key.into(), value.clone());
        return true;
    }
    let children = def.get_mut("children").and_then(Value::as_array_mut);
    for child in children.into_iter().flatten() {
        if set_on(child, widget, key, value) {
            return true;
        }
    }
    false
}
