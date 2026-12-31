//! **One gesture onto the multitrack**: which verb, or which edit, a message
//! of the window, the tracks or the ruler is.
//!
//! What each does is its subject's module; an edit is read by the projection
//! (`clausters_editing::multitrack::intake`) and lands by
//! [`MultitrackEditor::landed`].

use super::*;

impl MultitrackEditor {
    /// One gesture onto the multitrack: screen state, the editor's own, or an edit.
    /// Answers the reason and the corrections the acknowledgement carries.
    pub(super) fn gesture(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // **The space bar is the window's**, and it is play/stop: a stop goes
        // back to the position cursor, so the play cursor is where the reader
        // left the mark rather than wherever the pass got to. A multitrack's
        // readers are resident and follow the transport, so there is nothing
        // under the pointer to aim it at.
        if self.window.map(i64::from) == Some(widget) && tag == PLAY_KEY {
            out.transport = Some(TransportVerb::PlayStop {
                mark: self.cursor(),
                range: self.range,
                looping: values.first().is_some_and(|v| number(v) != 0.0),
            });
            return (None, Vec::new());
        }
        if self.window.map(i64::from) == Some(widget) && tag == LOOP_KEY {
            self.looping = values.first().is_some_and(|v| number(v) != 0.0);
            out.transport = Some(TransportVerb::Loop {
                range: self.range,
                looping: self.looping,
            });
            return (None, Vec::new());
        }
        // **The window's Save and Save as** (Ctrl+S, Ctrl+Shift+S, File)
        if self.window.map(i64::from) == Some(widget) && tag == SAVE_VERB {
            return self.save_from_window(out);
        }
        if self.window.map(i64::from) == Some(widget) && tag == SAVE_AS_VERB {
            return self.open_save_as();
        }
        // **File > Import**: from the tracks, which say the track the hand
        // holds, or from the window when nothing there took the verb
        if matches!(tag, IMPORT_AUDIO_VERB | IMPORT_MIDI_VERB)
            && (self.window.map(i64::from) == Some(widget)
                || self.widget.map(i64::from) == Some(widget))
        {
            let kind = if tag == IMPORT_AUDIO_VERB {
                crate::multitrack::import::Kind::Audio
            } else {
                crate::multitrack::import::Kind::Midi
            };
            let track = values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse::<u64>().ok());
            return self.ask_import(kind, track);
        }
        // **A box of notes made from nothing**, on the track the hand holds
        if tag == ADD_NOTES_VERB
            && (self.window.map(i64::from) == Some(widget)
                || self.widget.map(i64::from) == Some(widget))
        {
            if !self.has_document() {
                return (Some("no file is open".into()), Vec::new());
            }
            out.import = Some(crate::multitrack::import::Request {
                kind: crate::multitrack::import::Kind::Notes,
                paths: Vec::new(),
                at: None,
                end: None,
                track: values
                    .first()
                    .map(crate::turn::text)
                    .and_then(|t| t.parse::<u64>().ok()),
                copy: false,
                split: false,
                tempo: None,
                place: true,
            });
            return (None, Vec::new());
        }
        // **The menu's pause and stop**, the transport row's two buttons by
        // their verbs
        if self.window.map(i64::from) == Some(widget) && tag == PAUSE_VERB {
            out.transport = Some(TransportVerb::Toggle {
                looping: self.looping,
            });
            return (None, Vec::new());
        }
        if self.window.map(i64::from) == Some(widget) && tag == STOP_VERB {
            out.transport = Some(self.stopped());
            return (None, Vec::new());
        }
        if self.window.map(i64::from) == Some(widget) && tag == arrange_panel::PLAY_CHAIN_VERB {
            return (self.turn_chain(out), Vec::new());
        }
        // **Whether a pass stops where the contents end**: the transport's
        // own switch, flipped by the key, the menu's entry and the tool
        if self.window.map(i64::from) == Some(widget) && tag == STOP_AT_END_VERB {
            out.transport = Some(TransportVerb::StopAtEnd);
            return (None, Vec::new());
        }
        if self.window.map(i64::from) == Some(widget) && tag == crate::transport::METRONOME {
            out.transport = Some(TransportVerb::Metronome);
            return (None, Vec::new());
        }
        // **What an overlap does**: a crossfade or layers is the multitrack's
        // own default, so an edit (recorded and undone, and saved with it);
        // a replace is the window's. It moves no fade: it decides what the
        // edits that follow write.
        if self.window.map(i64::from) == Some(widget)
            && let Some(overlap) = policy::overlap_of(tag)
        {
            use clausters_document::multitrack::area::Overlap;
            if overlap == Overlap::Replace {
                self.policies.overlap = Some(Overlap::Replace);
                return (None, Vec::new());
            }
            self.policies.overlap = None;
            let mut defaults = self.multitrack().defaults.clone();
            let crossfade = overlap == Overlap::Crossfade;
            if defaults.crossfade == crossfade {
                return (None, Vec::new());
            }
            defaults.crossfade = crossfade;
            let payload = serde_json::to_value(MultitrackIntent::SetDefaults { defaults })
                .unwrap_or_default();
            let label = if crossfade {
                "crossfade overlaps"
            } else {
                "layer overlaps"
            };
            return self.edited(vec![payload], label.into(), out);
        }
        // **Whether a box fades with no fade of its own**: the multitrack's
        // default, an edit as the crossfade's is
        if self.window.map(i64::from) == Some(widget) && tag == policy::AUTO_FADES {
            let mut defaults = self.multitrack().defaults.clone();
            let on = defaults.fade.is_none();
            defaults.turn_fades(on, self.new_fade.as_ref());
            let label = if on {
                "turn automatic fades on"
            } else {
                "turn automatic fades off"
            };
            let payload = serde_json::to_value(MultitrackIntent::SetDefaults { defaults })
                .unwrap_or_default();
            return self.edited(vec![payload], label.into(), out);
        }
        // **How a box kept at its pitch is read while it plays**: the
        // multitrack's default, so an edit, recorded and saved with it
        if self.window.map(i64::from) == Some(widget)
            && let Some(chosen) = region_verbs::real_time_stretch_of(tag)
        {
            let mut defaults = self.multitrack().defaults.clone();
            if defaults.real_time_stretch == chosen {
                return (None, Vec::new());
            }
            defaults.real_time_stretch = chosen;
            let payload = serde_json::to_value(MultitrackIntent::SetDefaults { defaults })
                .unwrap_or_default();
            let label = match chosen {
                clausters_document::multitrack::RealTimeStretch::Vocoder => {
                    "stretch with the phase vocoder while playing"
                }
                clausters_document::multitrack::RealTimeStretch::Wsola => {
                    "stretch with WSOLA while playing"
                }
            };
            return self.edited(vec![payload], label.into(), out);
        }
        // **The other policies**: the window's own, so nothing is recorded
        if self.window.map(i64::from) == Some(widget) && policy::set(&mut self.policies, tag) {
            return (None, Vec::new());
        }
        // **The effects' verbs** (`effects_panel`), from the window's menu
        // or a script naming the chain, the effect and its values
        if self.window.map(i64::from) == Some(widget) && EFFECTS_VERBS.contains(&tag) {
            return self.effects_verb(tag, values, out);
        }
        // **A plugin's own editor moved a parameter**, as the engine told
        // it: one more view of the parameter ([`parameters`])
        if self.window.map(i64::from) == Some(widget) && tag == parameters::PLUGIN_MOVED {
            return self.plugin_moved(values, out);
        }
        // **The mixer's verbs** (`mixer_panel`): the panel, the routing and
        // the solo's mode, from the window's menu or a script
        // **Recording's verbs**, the menu's, a script's and the headers' two
        // switches
        if (self.window.map(i64::from) == Some(widget) && recording::RECORDING_VERBS.contains(&tag))
            || (self.widget.map(i64::from) == Some(widget)
                && matches!(tag, crate::transport::ARM | recording::MONITOR))
        {
            return self.recording_verb(tag, values, out);
        }
        if self.window.map(i64::from) == Some(widget) && MIXER_VERBS.contains(&tag) {
            return self.mixer_verb(tag, values, out);
        }
        // **The sources' verbs** (`source_verbs`), from the list's menus,
        // File > Sources or a script
        if self.window.map(i64::from) == Some(widget) && SOURCE_VERBS.contains(&tag) {
            return self.source_verb(tag, values, out);
        }
        // **The renders' verbs** (`renders`): a form over the axes, or a
        // render of what the hand holds, which the holder carries out
        if self.window.map(i64::from) == Some(widget) && RENDER_VERBS.contains(&tag) {
            return self.render_verb(tag, out);
        }
        // **The timeline's verbs** (`timeline_verbs`): a track's timebase,
        // inputs and automation mode, templates, snapshots, sections, trims,
        // curve regions and comping
        if self.window.map(i64::from) == Some(widget) && TIMELINE_VERBS.contains(&tag) {
            return self.timeline_verb(tag, values, out);
        }
        // **A hand on the ruler's changes** of them (`tempo`)
        if let Some(done) = self.change_event(widget, tag, values, out) {
            return done;
        }
        // **The tempo's and the meters'** (`tempo`)
        if self.window.map(i64::from) == Some(widget) && crate::tempo_panel::VERBS.contains(&tag) {
            return self.tempo_verb(tag, values, out);
        }
        // **The links' verbs** (`links_panel`)
        if self.window.map(i64::from) == Some(widget) && LINK_VERBS.contains(&tag) {
            if !self.has_document() {
                return (Some("no file is open".into()), Vec::new());
            }
            return self.link_verb(tag, values, out);
        }
        // **The verbs over the boxes held** (`region_verbs`), from the
        // window's menu or keys, or a script naming its regions and numbers;
        // a repeat and a strip of silence from the window ask theirs first.
        // A quantize comes from the multitrack too, which hands its key (Q)
        // to the owner of the rule
        if self.window.map(i64::from) == Some(widget)
            || (tag == "quantize" && self.widget.map(i64::from) == Some(widget))
        {
            let mut args: Option<RegionArgs> = verb_args(values);
            // a pick of the outputs' list is a name alone
            if tag == recording::REGION_MIDI_OUTPUT && args.is_none() {
                args = Some(RegionArgs {
                    output: crate::transport::midi_port_of(values, "output"),
                    ..RegionArgs::default()
                });
            }
            if args.is_none()
                && let Some(form) = region_verbs::asks(tag)
            {
                return self.ask_region(form);
            }
            if let Some(done) = self.region_verb(widget, tag, &args.unwrap_or_default(), out) {
                return done;
            }
        }
        // **The area's verbs**: over the time range and the rows a sweep left
        if (self.window.map(i64::from) == Some(widget) && policy::AREA_VERBS.contains(&tag))
            || (tag == "delete" && values.is_empty() && self.widget.map(i64::from) == Some(widget))
        {
            return self.area_verb(widget, tag, out);
        }
        // **The snap-to-grid switch** (G, the View menu), the grid it snaps
        // to, the relative grid and what the headers show: the window's own state, so nothing is
        // recorded and the picture is corrected
        if self.window.map(i64::from) == Some(widget)
            && (matches!(
                tag,
                crate::notes::editor::SNAP_VERB | GRID_RELATIVE_VERB | crate::grid::LINES
            ) || crate::grid::of_verb(tag).is_some()
                || crate::track_headers::is_verb(tag))
        {
            if let Some(grid) = crate::grid::of_verb(tag) {
                self.grid = grid;
            } else if self.headers.turn(tag) {
                // the control its verb names
            } else if tag == GRID_RELATIVE_VERB {
                self.grid_relative = !self.grid_relative;
            } else if tag == crate::grid::LINES {
                self.grid_lines = !self.grid_lines;
            } else {
                self.snap = !self.snap;
            }
            let corrections = self
                .widget
                .map(|id| {
                    vec![Correction {
                        widget: i64::from(id),
                        props: Value::Object(self.picture(id)),
                    }]
                })
                .unwrap_or_default();
            return (None, corrections);
        }
        // **The View menu's two ways to draw a box of samples**, the audio
        // editor's two views of a take: the window's own state, so nothing
        // is recorded and the picture is corrected
        if self.window.map(i64::from) == Some(widget)
            && matches!(tag, VIEW_WAVE_VERB | VIEW_SPECTROGRAM_VERB)
        {
            self.samples_view = if tag == VIEW_SPECTROGRAM_VERB {
                SPECTROGRAM
            } else {
                WAVE
            };
            let corrections = self
                .widget
                .map(|id| {
                    vec![Correction {
                        widget: i64::from(id),
                        props: Value::Object(self.picture(id)),
                    }]
                })
                .unwrap_or_default();
            return (None, corrections);
        }
        // **The overview shown, or hidden**: the window's own, drawn again
        if self.window.map(i64::from) == Some(widget) && tag == crate::overview::VERB {
            self.overview = !self.overview;
            out.restructure = true;
            return (None, Vec::new());
        }
        // **How the views follow the playing cursor**: the window's own as
        // well, stated on the strip the host moves the views by
        if self.window.map(i64::from) == Some(widget)
            && let Some(follow) = crate::follow::Follow::of_verb(tag)
        {
            self.follow = follow;
            let corrections = self
                .ruler
                .into_iter()
                .map(|id| Correction {
                    widget: i64::from(id),
                    props: Value::Object(self.picture(id)),
                })
                .collect();
            return (None, corrections);
        }
        // **What the window's time ruler counts in**: the window's own, so
        // nothing is recorded, and the strip and the multitrack are corrected
        if self.window.map(i64::from) == Some(widget)
            && let Some(unit) = crate::ruler::Unit::of_verb(tag)
        {
            self.ruler_unit = unit;
            let corrections = [self.widget, self.ruler]
                .into_iter()
                .flatten()
                .map(|id| Correction {
                    widget: i64::from(id),
                    props: Value::Object(self.picture(id)),
                })
                .collect();
            return (None, corrections);
        }
        if tag == "click"
            && let Some(controls) = self.controls
        {
            let id = i32::try_from(widget).unwrap_or(i32::MIN);
            if id == controls.rewind {
                return (None, self.rewound(out));
            }
            if id == controls.play {
                out.transport = Some(TransportVerb::Toggle {
                    looping: self.looping,
                });
                return (None, Vec::new());
            }
            if id == controls.stop {
                out.transport = Some(self.stopped());
                return (None, Vec::new());
            }
        }
        // **A double click on a box of notes asks for its roll**. Nothing is edited here: the caller opens an editor over the
        // sequence the box reads, and what that editor does is what reaches
        // a history.
        if tag == "open" {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            out.open = self.roll_source(&named).map(|source| {
                Box::new(super::RollAsked {
                    source,
                    region: Some(named),
                })
            });
            return (None, Vec::new());
        }
        // **A track's menu's Freeze or Unfreeze**: the tracks named (or what
        // a group of them holds) rendered and played from the render, or from
        // their regions again -- the holder's render
        if matches!(tag, "freeze" | "unfreeze")
            && !values.is_empty()
            && self.widget.map(i64::from) == Some(widget)
        {
            let named: Vec<String> = values.iter().map(crate::turn::text).collect();
            return match self.freeze_asked(&named, tag == "freeze") {
                Ok(asked) => {
                    out.render = Some(Box::new(asked));
                    (None, Vec::new())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        // **A curve's row or a box's menu turned a curve on or off, or
        // removed it**: the verbs a script calls, over the curve named
        if matches!(tag, "curve_enable" | "curve_remove")
            && self.widget.map(i64::from) == Some(widget)
        {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            let Ok(curve) = named.parse::<u64>() else {
                return (Some("no such curve".into()), Vec::new());
            };
            // a Delete names every curve held
            let args = if tag == "curve_enable" {
                json!({"curve": curve,
                       "enabled": values.get(1).is_none_or(|v| number(v) != 0.0)})
            } else {
                let every = values
                    .iter()
                    .filter_map(|v| crate::turn::text(v).parse().ok());
                json!({"targets": every.collect::<Vec<u64>>()})
            };
            return self.timeline_verb(tag, &[args], out);
        }
        // **A curve's row armed or let go**
        if tag == ARM_CURVE && self.widget.map(i64::from) == Some(widget) {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match named.parse::<u64>() {
                Ok(curve) => self.timeline_verb(tag, &[json!({"curve": curve})], out),
                Err(_) => (Some("no such curve".into()), Vec::new()),
            };
        }
        // **The effects of a track or of a box, by its name**: its chain shown
        // in the panel, or bypassed whole and heard again
        if matches!(
            tag,
            effects_panel::SHOW_EFFECTS | effects_panel::BYPASS_EFFECTS
        ) && self.widget.map(i64::from) == Some(widget)
        {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            let id = named.parse().ok().map(clausters_document::NodeId);
            let Some(id) = id else {
                return (Some("no such chain".into()), Vec::new());
            };
            let owner = if self.multitrack().track(id).is_some() {
                clausters_document::multitrack::effects::ChainOwner::Track(id)
            } else {
                clausters_document::multitrack::effects::ChainOwner::Region(id)
            };
            return self.effects_verb(tag, &[json!({"owner": owner})], out);
        }
        // **A track's take lanes' toggle**: the window's state, as a fold
        // is
        if tag == timeline_verbs::SHOW_LANES_VERB && self.widget.map(i64::from) == Some(widget) {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match named.parse::<u64>() {
                Ok(id) => self.show_lanes(Some(clausters_document::NodeId(id)), None),
                Err(_) => (Some("no such track".into()), Vec::new()),
            };
        }
        // **A span swept over a take lane**, promoted into its track's
        // comp: the verb a script calls, in the axis' samples
        if tag == "promote" && self.widget.map(i64::from) == Some(widget) {
            let lane = values.first().map(crate::turn::text).unwrap_or_default();
            let at = |i: usize| values.get(i).map_or(0.0, |v| self.secs_at(number(v)));
            let Ok(lane) = lane.parse::<u64>() else {
                return (Some("no such take lane".into()), Vec::new());
            };
            let args = json!({"lane": lane, "start": at(1), "end": at(2)});
            return self.timeline_verb("promote", &[args], out);
        }
        // **A folder's fold toggle**: the window's state, so nothing is
        // recorded and the picture is corrected
        if tag == mixer_panel::FOLD_VERB && self.widget.map(i64::from) == Some(widget) {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match named.parse::<u64>() {
                Ok(id) => self.fold(Some(clausters_document::NodeId(id)), None),
                Err(_) => (Some("no such folder".into()), Vec::new()),
            };
        }
        // **A track put in a folder or taken out, from the header's menu**:
        // the track the menu was opened over, or every track held when it
        // is one of them; the folder named, or none
        if tag == mixer_panel::SET_FOLDER_VERB && self.widget.map(i64::from) == Some(widget) {
            let id = |i: usize| {
                values
                    .get(i)
                    .map(crate::turn::text)
                    .and_then(|t| t.parse::<u64>().ok())
            };
            let Some(track) = id(0) else {
                return (Some("no such track".into()), Vec::new());
            };
            let held = self.held_tracks();
            let tracks: Vec<u64> = if held.iter().any(|h| h.0 == track) {
                held.iter().map(|h| h.0).collect()
            } else {
                vec![track]
            };
            let args = json!({"tracks": tracks, "folder": id(1)});
            return self.mixer_verb(tag, &[args], out);
        }
        // **A track, a group or a folder made beside a track, from its
        // header's menu**: `<verb> <track> <0|1>`, below when 1, empty
        if matches!(
            tag,
            mixer_panel::ADD_TRACK_VERB
                | mixer_panel::ADD_NOTES_TRACK_VERB
                | mixer_panel::MAKE_GROUP_VERB
                | mixer_panel::MAKE_FOLDER_VERB
        ) && self.widget.map(i64::from) == Some(widget)
        {
            let beside = values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse::<u64>().ok());
            // only a track of notes is made with none named, under them all
            if beside.is_none() && tag != mixer_panel::ADD_NOTES_TRACK_VERB {
                return (Some("no such track".into()), Vec::new());
            }
            let below = values.get(1).is_some_and(|v| number(v) != 0.0);
            let args = json!({"tracks": [], "beside": beside, "below": below});
            return self.mixer_verb(tag, &[args], out);
        }
        // **A header's name typed over**: `rename_track <track> <name>`
        if tag == mixer_panel::RENAME_TRACK_VERB && self.widget.map(i64::from) == Some(widget) {
            let Some(track) = values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse::<u64>().ok())
            else {
                return (Some("no such track".into()), Vec::new());
            };
            let name = values.get(1).map(crate::turn::text).unwrap_or_default();
            let args = json!({"track": track, "name": name});
            return self.mixer_verb(tag, &[args], out);
        }
        // **A folder's sum turned on or off, what its row shows and its sum
        // measured**, from the header's menu, which names the folder
        if matches!(
            tag,
            mixer_panel::FOLDER_SUM_VERB | sums::FOLDER_VIEW_VERB | sums::MEASURE_SUM_VERB
        ) && self.widget.map(i64::from) == Some(widget)
        {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            let Ok(track) = named.parse::<u64>() else {
                return (Some("no such folder".into()), Vec::new());
            };
            return self.mixer_verb(tag, &[json!({"track": track})], out);
        }
        if matches!(tag, "copy" | "cut" | "delete" | "paste")
            && self.widget.map(i64::from) == Some(widget)
        {
            return self.clipboard_verb(widget, tag, values, out);
        }
        // the tracks the hand holds by their headers
        if tag == "tracks_marked" && self.widget.map(i64::from) == Some(widget) {
            self.held_by_header = values
                .iter()
                .filter_map(|v| turn::text(v).parse::<u64>().ok())
                .map(clausters_document::NodeId)
                .collect();
            let mut corrections = self.comment_follows();
            corrections.extend(self.tracks_choice());
            corrections.extend(self.lanes_corrections());
            return (None, corrections);
        }
        // and the curves, by the headers of their rows
        if tag == "curves_marked" && self.widget.map(i64::from) == Some(widget) {
            self.curves_held = values
                .iter()
                .filter_map(|v| turn::text(v).parse::<u64>().ok())
                .map(clausters_document::NodeId)
                .collect();
            return (None, Vec::new());
        }
        // what the hand holds: the panels that show it follow, by corrections
        // alone, since a window composed again would close the menu this press
        // opens and state the tracks held as they were before it
        if tag == "marked" && self.widget.map(i64::from) == Some(widget) {
            return self.marked(values);
        }
        if NOT_AN_EDIT.contains(&tag) {
            self.observe(tag, values, out);
            // a selection let go moved the position cursor to its start, and
            // the window draws it there with the play cursor
            if out.follow == Some(true) && self.range.is_some() {
                return (None, self.cursor_corrections());
            }
            return (None, Vec::new());
        }
        // **A join that renders first**: a box no part of a join can say
        // (read backwards, at another speed, around a loop) is rendered as
        // it reads, and the join lands over its render once it is written.
        // Refused for any other reason, the join is read as every report is
        // and says why.
        if tag == "join" && self.widget.map(i64::from) == Some(widget) {
            let names: Vec<String> = values.iter().map(turn::text).collect();
            let rendered = {
                use projection::Buffers as _;
                let table = self.sources_table();
                clausters_document::multitrack::picture::join_renders(
                    &self.multitrack(),
                    &names,
                    self.rate,
                    &table.taken(),
                    &clausters_document::multitrack::picture::Takes {
                        parts: &|source| table.parts(source),
                        frames: &|source| table.frames(source),
                        sequence: &|source| table.holds_sequence(source),
                    },
                )
            };
            if let Ok(rendered) = rendered
                && !rendered.is_empty()
            {
                let regions = names
                    .iter()
                    .filter_map(|n| n.parse::<u64>().ok())
                    .map(clausters_document::NodeId)
                    .collect();
                out.render = Some(Box::new(crate::multitrack::rendering::Asked::Join {
                    regions,
                    rendered,
                }));
                return (None, Vec::new());
            }
        }
        // a curve asked for over an effect's control is told what the
        // catalog knows of it: its def's value, its range and its name
        let start = match (tag, values) {
            ("curve", [owner, port]) => crate::turn::text(owner)
                .parse()
                .ok()
                .and_then(|owner| {
                    self.control_facts(clausters_document::NodeId(owner), &crate::turn::text(port))
                })
                .map(|facts| [owner.clone(), port.clone(), json!(facts)]),
            _ => None,
        };
        let values = start.as_ref().map_or(values, |named| &named[..]);
        let taken = {
            let table = self.sources_table();
            let look = Look {
                rate: self.rate,
                sources: &table,
                policies: self.policies,
            };
            projection::intake(&self.multitrack(), tag, values, &look)
        };
        if taken.payloads.is_empty() {
            // Nothing, or a refusal. A refusal says why and hands the widget back
            // what it should be drawing, so the picture stops agreeing with the
            // hand instead of with the multitrack.
            return match taken.refusal {
                Some(why) => (Some(why), self.resync(widget)),
                None => (None, Vec::new()),
            };
        }
        let label = if taken.label.is_empty() {
            "edit".to_string()
        } else {
            taken.label
        };
        // a solo from a header keeps the window's mode
        let mut payloads = taken.payloads;
        self.exclusive_solo(&mut payloads);
        // and the quick link's mix
        self.quick_mix(&mut payloads);
        let stood: Vec<_> = self.multitrack().tracks.iter().map(|t| t.id).collect();
        let (why, mut corrections) = self.landed(payloads, label, Drawn::Hand, out);
        // **a track a hand added is what it holds**: the window drew it held
        // under a name of its own, and composed again it is told what is held
        if tag == "tracks" && why.is_none() {
            let made: Vec<_> = (self.multitrack().tracks.iter().map(|t| t.id))
                .filter(|id| !stood.contains(id))
                .collect();
            if !made.is_empty() {
                corrections.extend(self.hold_tracks(made));
            }
        }
        // **The boxes the owner put elsewhere than the hand drew them**: the
        // others of a group moved by one of its members, a box cut away
        // behind another, one carried past another and over it. The window reports every box it draws, so one it
        // was not told of would go back with the next edit.
        if tag == "clips" && why.is_none() && !self.draws_as_reported(values) {
            self.restate_boxes(&mut corrections);
        }
        (why, corrections)
    }

    /// Whether the multitrack holds its boxes as a report of `clips` says:
    /// the report read again changes nothing, and they are in its order,
    /// which is what puts one of two that overlap over the other.
    fn draws_as_reported(&self, values: &[Value]) -> bool {
        let table = self.sources_table();
        let look = Look {
            rate: self.rate,
            sources: &table,
            policies: Default::default(),
        };
        let said = self.boxes_said();
        let held = said["clips"].as_array().map_or(&[][..], Vec::as_slice);
        let names = |list: &[Value]| {
            let rows = list.as_chunks::<{ projection::SEPTUPLE }>().0;
            rows.iter().map(|row| row[0].clone()).collect::<Vec<_>>()
        };
        names(held) == names(values)
            && projection::intake(&self.multitrack(), "clips", values, &look)
                .payloads
                .is_empty()
    }
}
