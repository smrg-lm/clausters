//! The take's gain curve, projected through the existing points vocabulary.

use super::*;
use clausters_document::NodeId;
use clausters_document::multitrack::{Automation, edit::MultitrackIntent, nodes::splice_points};
use clausters_document::timebase::Second;
use clausters_editing::points;

/// **The gain envelope's range**: silence to unity. An envelope shapes the
/// level the take already has; it attenuates and never boosts, so its ruler
/// reads `0..1` and a fresh curve stands at its top.
const GAIN_MAX: f64 = 1.0;

/// What the gain envelope's panel is called.
pub(super) const PANEL: &str = "Gain envelope";

/// **Whether `file`'s curve changes nothing**: unity all along, or no curve.
pub(super) fn flat(file: &AudioFileState) -> bool {
    flat_in(&file.contents)
}

/// The same of the take `take`.
fn flat_in(take: &parts::Take) -> bool {
    let curve = take.automation.first();
    curve.is_none_or(|curve| !curve.enabled || curve.points.iter().all(|p| p.value == 1.0))
}

/// What the history calls a gain curve that was `was` and is `now`.
fn curve_said(
    was: &[clausters_document::Point<Second>],
    now: &[clausters_document::Point<Second>],
) -> &'static str {
    let flat = |points: &[clausters_document::Point<Second>]| {
        points.len() == 2 && points.iter().all(|p| (p.value - 1.0).abs() < 1e-9)
    };
    let stand = |points: &[clausters_document::Point<Second>]| -> Vec<(f64, f64)> {
        points.iter().map(|p| (p.at.0, p.value)).collect()
    };
    match now.len().cmp(&was.len()) {
        _ if flat(now) => "reset the gain curve",
        std::cmp::Ordering::Greater => "add a point to the gain curve",
        std::cmp::Ordering::Less => "remove a point of the gain curve",
        std::cmp::Ordering::Equal if stand(was) == stand(now) => "bend the gain curve",
        std::cmp::Ordering::Equal => "move a point of the gain curve",
    }
}

impl AudioEditor {
    pub(super) fn ensure_envelope(&mut self) {
        if self.file.contents.automation.is_empty() {
            let mut curve = Automation::new(
                NodeId(1),
                Opaque(json!({"port":"gain", "min":0, "max":GAIN_MAX})),
            );
            curve.points = vec![
                points::point(Second(0.0), 1.0, 1.0, 0.0),
                points::point(Second(self.length() as f64 / self.file.rate), 1.0, 1.0, 0.0),
            ];
            self.file.contents.automation.push(curve);
        }
    }

    /// **The curve follows the time that moved under it**, as the markers do:
    /// the frames from `start` to `end` taken out of it and `frames` put in,
    /// the value it had there held over them. A curve still flat stays flat, as
    /// long as the take.
    pub(super) fn curve_spliced(&mut self, start: u64, end: u64, frames: u64) {
        let rate = self.file.rate.max(1.0);
        let secs = |frame: u64| frame as f64 / rate;
        let flat = flat(&self.file);
        let Some(curve) = self.file.contents.automation.first_mut() else {
            return;
        };
        if flat {
            self.file.contents.automation.clear();
            self.ensure_envelope();
            return;
        }
        let (start, end, length) = (secs(start), secs(end), secs(frames));
        curve.points = splice_points(&curve.points, start, end, &[], length);
    }

    pub(super) fn envelope_quads(&self, frames: bool) -> Vec<f64> {
        self.file
            .contents
            .automation
            .first()
            .map_or_else(Vec::new, |a| {
                a.points
                    .iter()
                    .flat_map(|p| {
                        points::quad(p.at.0 * if frames { self.file.rate } else { 1.0 }, p)
                    })
                    .collect()
            })
    }

    fn envelope_props(&self) -> Value {
        let mut props = points::props(
            &self.envelope_quads(true),
            Some((0.0, GAIN_MAX)),
            self.length() as f64,
        );
        props.insert("min".into(), json!(0));
        props.insert("max".into(), json!(GAIN_MAX));
        props.insert("editable".into(), json!(true));
        Value::Object(props)
    }

    pub(super) fn envelope_corrections(&self) -> Vec<Correction> {
        self.window_state
            .envelope_widget
            .into_iter()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: self.envelope_props(),
            })
            .collect()
    }

    pub(super) fn compose_envelope(&self, tree: &mut Value) {
        if let (Some(id), Some(pane)) = (self.window_state.envelope_widget, self.window_state.pane)
        {
            fn append(tree: &mut Value, pane: i32, body: &Value, visible: bool) {
                if tree.get("id").and_then(Value::as_i64) == Some(i64::from(pane)) {
                    tree["children"].as_array_mut().unwrap().push(body.clone());
                    tree["hidden"] = json!(if visible { "" } else { "points" });
                } else if let Some(children) =
                    tree.get_mut("children").and_then(Value::as_array_mut)
                {
                    for child in children {
                        append(child, pane, body, visible);
                    }
                }
            }
            let mut body = self.envelope_props();
            body["type"] = json!("curve");
            body["id"] = json!(id);
            // ruled beside the pane, as the take is
            if let (Some(_), Some(props)) = (self.window_state.value_rulers.0, body.as_object_mut())
            {
                crate::ruler::ValueRuler::rule(props);
            }
            append(
                tree,
                pane,
                &body,
                self.file
                    .contents
                    .automation
                    .first()
                    .is_some_and(|a| a.visible),
            );
        }
    }

    /// **Whether the gain envelope's panel stands beside the take**: while
    /// the curve of the file in focus is shown over it.
    #[must_use]
    pub fn envelope_panel(&self) -> bool {
        self.curve_shown(&self.file)
    }

    /// **The gain envelope shown or put away**: shown, the curve stands
    /// over the take for the hand to edit and its panel beside it, as the
    /// process in hand, so the processes' panel goes; put away, the hand edits the samples again and the curve, unapplied,
    /// waits for the next time it is shown.
    pub(super) fn show_envelope(
        &mut self,
        shown: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if self.window_state.envelope_widget.is_none() || self.window_state.pane.is_none() {
            return (Some("this window has no envelope body".into()), Vec::new());
        }
        out.restructure = true;
        if !shown {
            self.put_away_envelope();
            return (None, self.pane_correction().into_iter().collect());
        }
        // a process taken in hand is heard, unless the switch says otherwise
        self.window_state.hearing |= !self.envelope_panel();
        self.window_state.processes_visible = false;
        self.ensure_envelope();
        self.file.contents.automation[0].visible = true;
        let mut corrections = self.envelope_corrections();
        corrections.extend(self.edit_layer("points").unwrap());
        corrections.push(Correction {
            widget: i64::from(self.window_state.pane.unwrap()),
            props: json!({"hidden":""}),
        });
        (None, corrections)
    }

    /// **What a step of the history from `was` asks of the gain curve**: a
    /// step over the curve shows it, since an undo that changed what nobody
    /// sees would pass for one that did nothing -- one that puts a point back,
    /// takes back a Reset or a Cancel, or brings the curve back out of the
    /// take it was applied to; and an Apply done again puts it away, as it
    /// did. Any other leaves it as the hand has it.
    pub(super) fn curve_walked(&self, was: &parts::Take) -> Option<bool> {
        let now = &self.file.contents;
        let points = |take: &parts::Take| take.automation.first().map(|a| a.points.clone());
        if points(was) == points(now) {
            return None;
        }
        let same_sound = was.parts == now.parts;
        let (was_flat, now_flat) = (flat_in(was), flat_in(now));
        match (was_flat, now_flat) {
            _ if same_sound => Some(true),
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// The last step's word on the gain curve, carried out in this window;
    /// whether the window is to be drawn again.
    pub(crate) fn follow_curve(&mut self) -> bool {
        let Some(shown) = self.window_state.curve_walked.take() else {
            return false;
        };
        if shown == self.envelope_panel() {
            return false;
        }
        let mut out = Outcome::default();
        let (refused, _) = self.show_envelope(shown, &mut out);
        refused.is_none() && out.restructure
    }

    /// **What the gain envelope's panel shows**, while the curve is shown
    /// and the window numbered its widgets: the head every process has, the
    /// curve itself being over the take.
    pub(super) fn envelope_contents(&self) -> Option<Vec<Value>> {
        let numbered = self
            .window_state
            .dialogs
            .ids
            .contains_key(super::in_hand::HEAR);
        (numbered && self.in_hand() == Some(InHand::Gain))
            .then(|| crate::panels::parted(vec![("", self.in_hand_head())]))
            .flatten()
    }

    /// **The curve back to unity**, one entry of the history; `cancel` puts
    /// it away too.
    pub(super) fn reset_envelope(
        &mut self,
        cancel: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let end = self.length() as f64 / self.file.rate;
        let (reason, mut corrections) =
            self.set_envelope(&[0.0, 1.0, 1.0, 0.0, end, 1.0, 1.0, 0.0], out);
        if cancel {
            out.put_away = true;
            out.restructure = true;
            self.put_away_envelope();
            corrections.extend(self.pane_correction());
        }
        (reason, corrections)
    }

    /// Application verbs use the same turn and record as host gestures.
    pub fn act(&mut self, request: &Value, version: i64) -> Outcome {
        let mut out = Outcome {
            turn: Kind::Route,
            version,
            ..Outcome::default()
        };
        let (reason, corrections) = match request.get("verb").and_then(Value::as_str).unwrap_or("")
        {
            "finish_cut" => {
                if request.get("file").and_then(Value::as_i64) != Some(self.focused_file())
                    || request["beforeRevision"].as_u64().map_or_else(
                        || {
                            request["before"].as_str()
                                != Some(self.file.contents.payload().0.to_string().as_str())
                        },
                        |revision| revision != self.file.revision,
                    )
                {
                    (
                        Some("the cut target changed while the copy was pending".into()),
                        Vec::new(),
                    )
                } else {
                    let values = request["values"].as_array().cloned().unwrap_or_default();
                    self.gesture(
                        i64::from(self.window_state.widget.unwrap_or_default()),
                        "cut",
                        &values,
                        &mut out,
                    )
                }
            }
            "show_envelope" => self.show_envelope(true, &mut out),
            "setautomation" => {
                let flat = request
                    .get("points")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let values: Option<Vec<f64>> = flat.iter().map(Value::as_f64).collect();
                match values {
                    Some(values) => self.set_envelope(&values, &mut out),
                    None => (
                        Some("an envelope is numeric time/value/shape/curve quads".into()),
                        self.envelope_corrections(),
                    ),
                }
            }
            "apply_envelope" => self.apply_envelope_event(&mut out),
            "setmarkers" => self.markers_set(request, &mut out),
            "fold_channel" => self.fold_channel(request.get("channel").and_then(Value::as_u64)),
            "solo_channel" => self.solo_channel(request.get("channel").and_then(Value::as_u64)),
            "show_all_channels" => self.show_all_channels(),
            "edit_channels" => self.edit_channels(&request["channels"]),
            "set_spectrogram" => self.set_spectrogram(request),
            "set_spectral" => self.set_spectral(request, &mut out),
            "set_listening" => self.set_listening(request),
            "select_region" => self.select_region(request, &mut out),
            "hear_region" => self.hear_region(request.get("on").and_then(Value::as_bool)),
            "set_processes" => (self.set_processes(request, &mut out), Vec::new()),
            "save_preset" | "load_preset" => {
                self.preset_act(request["verb"].as_str().unwrap_or(""), request, &mut out)
            }
            verb => self
                .in_hand_act(verb, request.get("on").and_then(Value::as_bool), &mut out)
                .unwrap_or_else(|| (Some("unknown audio editor action".into()), Vec::new())),
        };
        out.answer = Some(if reason.is_some() && corrections.is_empty() {
            Answer::Ack {
                seq: 0,
                doc_version: out.version,
                reason,
            }
        } else {
            conversation::answer(0, out.version, reason, corrections)
        });
        if out.changed {
            self.file.dirty = self.file.revision != self.file.saved_revision;
        }
        out
    }

    pub(super) fn set_envelope_event(
        &mut self,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let mut flat: Vec<f64> = values.iter().map(number).collect();
        for quad in flat.as_chunks_mut::<4>().0 {
            quad[0] /= self.file.rate;
        }
        self.set_envelope(&flat, out)
    }

    pub(super) fn set_envelope(
        &mut self,
        flat: &[f64],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if flat.is_empty() || !flat.len().is_multiple_of(4) || flat.iter().any(|v| !v.is_finite()) {
            return (
                Some("an envelope needs complete finite time/value/shape/curve quads".into()),
                self.envelope_corrections(),
            );
        }
        let mut flat = flat.to_vec();
        crate::points::Rules {
            values: Some((0.0, GAIN_MAX)),
            time: Some((0.0, self.length() as f64 / self.file.rate)),
        }
        .keep(&mut flat);
        if flat
            .as_chunks::<4>()
            .0
            .windows(2)
            .any(|p| p[0][0] > p[1][0])
            || flat.as_chunks::<4>().0.iter().any(|p| {
                p[2].fract() != 0.0 || !(0.0..=8.0).contains(&p[2]) || !(p[3] as f32).is_finite()
            })
        {
            return (
                Some("envelope times must not decrease and shapes must be 0 through 8".into()),
                self.envelope_corrections(),
            );
        }
        let intake = points::intake("points", &flat);
        let points: Vec<clausters_document::Point<Second>> =
            serde_json::from_value(intake.payloads[0]["points"].clone()).unwrap();
        self.ensure_envelope();
        if points::same(&self.file.contents.automation[0].points, &points) {
            return (None, self.envelope_corrections());
        }
        let before = self.file.contents.clone();
        let label = curve_said(&before.automation[0].points, &points);
        self.file
            .contents
            .set_automation(&MultitrackIntent::SetAutomation {
                automation: NodeId(1),
                points,
            })
            .unwrap();
        out.record = Some(self.record(label, &before));
        out.changed = true;
        out.version += 1;
        (None, self.envelope_corrections())
    }

    pub(super) fn apply_envelope_event(
        &mut self,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.ensure_envelope();
        if flat(&self.file) || self.length() == 0 {
            return (None, Vec::new());
        }
        let curve = &self.file.contents.automation[0];
        let curve: Vec<renders::GainPoint> = curve
            .points
            .iter()
            .map(|p| {
                let q = points::quad(p.at.0, p);
                renders::GainPoint {
                    at: q[0],
                    value: q[1],
                    shape: q[2],
                    curve: q[3],
                }
            })
            .collect();
        let frames = self.length();
        // **The whole take, through the curve**: a render of the list into a
        // file of its own, which the list then is.
        let (list, output) = match self
            .edited_list(0, frames)
            .and_then(|list| Ok((list, self.render_output("gain", "apply_envelope")?)))
        {
            Ok(made) => made,
            Err(why) => return (Some(why), Vec::new()),
        };
        let mut steps = vec![renders::gain(&list, &curve, &output)];
        let before = self.file.contents.clone();
        let id = self.rendered_as(&output, frames, self.file.rate, list.channels);
        let made = self.tree_of(&[part(id, 0, frames)]);
        match self.put_over(0, frames, made, "apply_envelope", &mut steps) {
            Ok(list) => self.file.contents.parts = list,
            Err(why) => return (Some(why), Vec::new()),
        }
        self.file.contents.automation[0].points = vec![
            points::point(Second(0.0), 1.0, 1.0, 0.0),
            points::point(Second(frames as f64 / self.file.rate), 1.0, 1.0, 0.0),
        ];
        out.record = Some(self.record("apply the gain curve", &before));
        out.put_away = true;
        // the curve goes, and its panel with it
        out.restructure = true;
        self.put_away_envelope();
        out.planned_steps = steps.clone();
        out.steps = Some(steps_json(&steps));
        out.changed = true;
        out.version += 1;
        let mut corrections = self.reread();
        corrections.extend(self.envelope_corrections());
        corrections.extend(self.pane_correction());
        (None, corrections)
    }

    /// **The pane as the editor's state has it**: the body the hand edits,
    /// and whether the gain curve is shown over the take.
    pub(super) fn pane_correction(&self) -> Option<Correction> {
        let pane = self.window_state.pane?;
        let mut props = json!({"layer": self.file.presentation.edit_layer});
        if self.window_state.envelope_widget.is_some() {
            let shown = self
                .file
                .contents
                .automation
                .first()
                .is_some_and(|a| a.visible);
            props["hidden"] = json!(if shown { "" } else { "points" });
        }
        Some(Correction {
            widget: i64::from(pane),
            props,
        })
    }

    /// **The curve is in the take now**: what is left of it is unity, which
    /// shows nothing, so it is put away and the hand edits the samples
    /// again. The view's, like the curve's visibility: no history step.
    pub(super) fn put_away_envelope(&mut self) {
        if let Some(curve) = self.file.contents.automation.first_mut() {
            curve.visible = false;
        }
        self.file.presentation.edit_layer = "take".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::{Editing, Member};
    use clausters_document::history::Direction;

    fn editor() -> AudioEditor {
        let mut e =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":48000}"#).unwrap();
        call_json(
            &mut e,
            r#"{"verb":"window","widget":10,"pane":11,"envelope":12}"#,
        );
        e
    }

    #[test]
    fn curve_body_and_gestures_use_shared_points_and_the_take_rate() {
        let mut e = editor();
        let tree: Value = serde_json::from_str(&call_json(
            &mut e,
            r#"{"verb":"window","widget":10,"pane":11,"envelope":12}"#,
        ))
        .unwrap();
        fn find(tree: &Value) -> Option<&Value> {
            if tree["id"] == 11 {
                return Some(tree);
            }
            tree["children"].as_array()?.iter().find_map(find)
        }
        let pane = find(&tree).unwrap();
        assert_eq!(pane["hidden"], "points");
        assert_eq!(pane["children"][1]["type"], "curve");
        assert_eq!(pane["children"][1]["points"][4], 48000.0);
        let show = e.act(&json!({"verb":"show_envelope"}), 1);
        assert!(!show.changed);
        assert_eq!(e.file.presentation.edit_layer, "points");
        let out = e.event(
            &Event {
                addr: "/gui_event".into(),
                args: vec![
                    json!(12),
                    json!(1),
                    json!(1),
                    json!("points"),
                    json!(0),
                    json!(0.5),
                    json!(5),
                    json!(-3),
                    json!(24000),
                    json!(1),
                    json!(1),
                    json!(0),
                ],
            },
            1,
        );
        assert!(out.changed);
        assert!(out.steps.is_none(), "a curve edit writes no samples");
        assert_eq!(
            e.envelope_quads(false),
            vec![0.0, 0.5, 5.0, -3.0, 0.5, 1.0, 1.0, 0.0]
        );
        assert_eq!(
            serde_json::to_value(out.answer.unwrap()).unwrap()["corrections"][0]["widget"],
            12
        );
    }

    /// **Two points at one time are a jump**, which is where a point dragged
    /// past its neighbor stops: the curve takes them, and one before the
    /// point it follows is refused still.
    #[test]
    fn two_points_at_one_time_are_a_jump() {
        let mut e = editor();
        let jump = [
            0.0, 1.0, 1.0, 0.0, 0.5, 1.0, 1.0, 0.0, 0.5, 0.25, 1.0, 0.0, 1.0, 0.25, 1.0, 0.0,
        ];
        let mut out = Outcome::default();
        assert_eq!(e.set_envelope(&jump, &mut out).0, None);
        assert!(out.changed);
        assert_eq!(e.envelope_quads(false), jump);
        let mut back = jump;
        back[8] = 0.4;
        let mut out = Outcome::default();
        let (why, _) = e.set_envelope(&back, &mut out);
        assert!(why.unwrap().contains("must not decrease"));
        assert!(!out.changed);
        assert_eq!(e.envelope_quads(false), jump);
    }

    /// **An entry says what was done to the curve**, and an edit of some of the
    /// channels which ones.
    #[test]
    fn the_curves_entries_say_what_was_done() {
        let mut e = editor();
        let flat = [0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0];
        let named = |e: &mut AudioEditor, quads: &[f64]| {
            let mut out = Outcome::default();
            e.set_envelope(quads, &mut out);
            out.record.expect("an entry").label
        };
        let mut three = flat[..4].to_vec();
        three.extend([0.5, 0.5, 1.0, 0.0]);
        three.extend(&flat[4..]);
        assert_eq!(named(&mut e, &three), "add a point to the gain curve");
        three[5] = 0.25;
        assert_eq!(named(&mut e, &three), "move a point of the gain curve");
        three[6] = 2.0;
        assert_eq!(named(&mut e, &three), "bend the gain curve");
        let mut two = three[..8].to_vec();
        assert_eq!(named(&mut e, &two), "remove a point of the gain curve");
        two = flat.to_vec();
        assert_eq!(named(&mut e, &two), "reset the gain curve");

        assert_eq!(e.on_channels(), "");
        e.file.presentation.edited = [1].into();
        assert_eq!(e.on_channels(), " on channel 2");
        for verb in ["mix", "spectral_erase", "spectral_attenuate", "reverse"] {
            let said = super::super::gestures::said(verb);
            assert!(
                !said.contains('_') && said.starts_with(char::is_lowercase),
                "{said}"
            );
        }
    }

    #[test]
    fn edits_apply_and_undo_walk_one_order_without_samples_in_history() {
        let mut editing = Editing::default();
        let id = editing.join("take", Member::Audio(Box::new(editor())));
        let request = json!({"verb":"setautomation", "points":[0,0,1,0,1,1,1,0]});
        let first = editing.act(id, &request).unwrap();
        assert!(matches!(
            first.outcome,
            crate::editing::Outcome::Audio(ref outcome) if outcome.changed
        ));
        assert_eq!(editing.version(), 2);
        let applied = editing.act(id, &json!({"verb":"apply_envelope"})).unwrap();
        let crate::editing::Outcome::Audio(out) = applied.outcome else {
            panic!("audio");
        };
        assert!(out.changed);
        let steps = out.steps.unwrap();
        assert!(
            steps[0].get("render").is_some(),
            "the take rendered through the curve"
        );
        let wire = steps.to_string();
        assert!(!wire.contains("/buffer_gain") && !wire.contains("/buffer_setRange"));
        // the take before, named by its number, carries its curve
        let before = out.record.unwrap().legs[0].backward["take"]
            .as_u64()
            .unwrap();
        assert!(!editing.shared().take(before).unwrap().automation.is_empty());
        assert_eq!(editing.undo_label(), Some("apply the gain curve".into()));
        assert!(editing.step(Direction::Undo).stepped);
        let Some(Member::Audio(e)) = editing.member(id) else {
            panic!("audio");
        };
        assert_eq!(e.list()[0].source.source, sources::id_of("/in/take1.wav"));
        assert_eq!(e.envelope_quads(false)[1], 0.0);
        assert!(editing.step(Direction::Undo).stepped);
        let Some(Member::Audio(e)) = editing.member(id) else {
            panic!("audio");
        };
        assert_eq!(e.envelope_quads(false)[1], 1.0);
        assert!(editing.step(Direction::Redo).stepped);
        assert!(editing.step(Direction::Redo).stepped);
        let Some(Member::Audio(e)) = editing.member(id) else {
            panic!("audio");
        };
        assert_eq!(
            e.list()[0].source.source,
            sources::id_of(steps[0]["render"]["path"].as_str().unwrap()),
            "the render, again"
        );
        assert_eq!(e.envelope_quads(false)[1], 1.0);
    }

    /// **An applied curve is put away**: it is in the take now and what is
    /// left of it is unity, so the hand goes back to the samples and the
    /// pane hides the curve. An undo brings the curve's points back; the
    /// window that asked for it shows it, and the context alone does not.
    #[test]
    fn an_applied_envelope_goes_back_to_editing_the_take() {
        let mut editing = Editing::default();
        let id = editing.join("take", Member::Audio(Box::new(editor())));
        editing.act(id, &json!({"verb":"show_envelope"})).unwrap();
        editing
            .act(
                id,
                &json!({"verb":"setautomation", "points":[0,0,1,0,1,1,1,0]}),
            )
            .unwrap();
        let applied = editing.act(id, &json!({"verb":"apply_envelope"})).unwrap();
        let crate::editing::Outcome::Audio(out) = applied.outcome else {
            panic!("audio");
        };
        let answer = serde_json::to_value(out.answer.unwrap()).unwrap();
        let pane: Vec<&Value> = answer["corrections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["widget"] == 11)
            .map(|c| &c["props"])
            .collect();
        assert!(pane.iter().any(|p| p["layer"] == "take"), "{pane:?}");
        assert!(pane.iter().any(|p| p["hidden"] == "points"), "{pane:?}");
        let Some(Member::Audio(e)) = editing.member(id) else {
            panic!("audio");
        };
        assert_eq!(e.file.presentation.edit_layer, "take");
        assert!(!e.file.contents.automation[0].visible);
        assert!(editing.step(Direction::Undo).stepped);
        let Some(Member::Audio(e)) = editing.member(id) else {
            panic!("audio");
        };
        assert_eq!(e.envelope_quads(false)[1], 0.0, "the curve is back");
        assert!(!e.file.contents.automation[0].visible, "and still hidden");
    }

    /// **The Process menu's Gain envelope shows the curve and its panel**,
    /// whose Apply renders it as the menu's does; the curve put away, the
    /// panel goes with it, and the menu's check says which. One process is in
    /// hand at a time: the processes' panel shown puts the curve away.
    #[test]
    fn the_envelope_panel_stands_while_the_curve_is_shown() {
        let mut e = editor();
        let names: Value =
            serde_json::from_str(&call_json(&mut e, r#"{"verb":"dialogs"}"#)).unwrap();
        let ids: serde_json::Map<String, Value> = names["dialogs"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str().unwrap().to_string(), json!(100 + i)))
            .collect();
        let hear = ids[super::super::in_hand::HEAR].as_i64().unwrap();
        let window = json!({"verb": "window", "widget": 10, "pane": 11, "envelope": 12,
            "dialogs": ids})
        .to_string();
        // the menu names the panel too, so its switch is what says it stands
        let panel =
            |e: &mut AudioEditor| call_json(e, &window).contains(&format!(r#""id":{hear}"#));
        assert!(!panel(&mut e));
        // what the window's menu says is said by the window
        e.window_state.window = Some(900);
        let menu = |tag: &str| Event {
            addr: "/gui_event".into(),
            args: vec![json!(900), json!(1), json!(1), json!(tag)],
        };
        let out = e.event(&menu("envelope"), 1);
        assert!(out.restructure);
        assert!(e.envelope_panel());
        assert_eq!(e.file.presentation.edit_layer, "points");
        assert!(panel(&mut e));
        // the processes' panel takes the curve's place, under the same head
        e.turn_verb(&json!({"verb": "show_panel:processes"}), 1)
            .unwrap()
            .unwrap();
        assert_eq!(e.in_hand(), Some(InHand::Effects));
        assert_eq!(e.file.presentation.edit_layer, "take");
        let tree: Value = serde_json::from_str(&call_json(&mut e, &window)).unwrap();
        let shown = |name: &str| crate::panels::panel_in(&tree, name).unwrap()["shown"].clone();
        assert_eq!(
            (shown("processes"), shown("gain_envelope")),
            (json!(true), json!(false))
        );
        assert!(panel(&mut e));
        e.event(&menu("envelope"), 1);
        assert_eq!(e.in_hand(), Some(InHand::Gain));
        assert!(!e.processes_panel());
        // a flat curve has nothing to apply
        let click = Event {
            addr: "/gui_event".into(),
            args: vec![json!(900), json!(1), json!(2), json!("apply")],
        };
        assert!(e.command_for(&click).is_none());
        let said = serde_json::to_value(e.event(&click, 1).answer).unwrap();
        assert_eq!(said["reason"], "the gain envelope is flat");
        e.act(
            &json!({"verb":"setautomation","points":[0,0,1,0,1,1,1,0]}),
            1,
        );
        // **a render, as the menu's Apply is**: an operation whose render
        // runs before the take names it, never an edit answered at once
        assert!(matches!(
            e.command_for(&click),
            Some(super::super::operations::Command::ApplyGain)
        ));
        let out = e.act(&json!({"verb": "apply_envelope"}), 2);
        assert!(out.changed, "the panel's Apply rendered the curve");
        assert!(out.restructure);
        assert!(!e.envelope_panel());
        assert!(!panel(&mut e));
        // shown again and put away from the menu, the curve kept
        e.act(&json!({"verb":"setautomation","points":[0,0.5,1,0]}), 3);
        e.event(&menu("envelope"), 4);
        assert!(e.envelope_panel());
        let out = e.event(&menu("envelope"), 5);
        assert!(out.restructure);
        assert!(!e.envelope_panel());
        assert_eq!(e.file.presentation.edit_layer, "take");
        assert_eq!(
            e.envelope_quads(false)[1],
            0.5,
            "the curve waits, unapplied"
        );
    }

    #[test]
    fn unchanged_refused_and_unity_apply_render_nothing_and_record_nothing() {
        let mut e = editor();
        assert!(!e.act(&json!({"verb":"apply_envelope"}), 1).changed);
        let before = e.file.contents.clone();
        let out = e.act(&json!({"verb":"setautomation","points":[0,1,1]}), 1);
        assert!(serde_json::to_value(out.answer.unwrap()).unwrap()["reason"].is_string());
        assert_eq!(e.file.contents, before);
        let out = e.act(
            &json!({"verb":"setautomation","points":e.envelope_quads(false)}),
            1,
        );
        assert!(!out.changed);
        assert!(out.record.is_none());
        e.act(&json!({"verb":"setautomation","points":[0,0.5,1,0]}), 1);
        // with nowhere to write the render, the apply is refused
        e.window_state.workspace = None;
        let before = e.file.contents.clone();
        assert!(
            serde_json::to_value(e.act(&json!({"verb":"apply_envelope"}), 2).answer.unwrap())
                .unwrap()["reason"]
                .is_string()
        );
        assert_eq!(e.file.contents, before);
    }
}
