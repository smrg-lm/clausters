//! **How an edit lands, and what the window is answered with**: the one door
//! every edit of the editor goes through, a hand's, a verb's, a script's and
//! a step of the history's.
//!
//! What an edit reaches is asked first ([`Reach`]), so only that is made
//! before it and after it, and only what differs is corrected. A hand drew
//! what it moved and is told what the owner worked out from it; an edit the
//! window did not draw is told whole ([`Drawn`]).

use super::*;
use clausters_document::NodeId;
use clausters_document::multitrack::reach;
use std::collections::BTreeSet;

/// What a multitrack editor is put back to when a step it took part in is
/// refused elsewhere ([`MultitrackEditor::before_step`]).
pub(crate) struct Kept(
    clausters_document::multitrack::Multitrack,
    HashMap<SourceId, Vec<clausters_document::file::Part>>,
);

/// What one payload of a history step did to the multitrack.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Applied {
    /// Whether anything moved.
    pub applied: bool,
    /// The source it minted, if it minted one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minted: Option<Value>,
}

/// **Who drew an edit before the owner applied it**, which says what the
/// answer corrects ([`MultitrackEditor::landed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    /// A hand on the multitrack, whose picture already shows what it moved:
    /// only what the owner works out from that is corrected.
    Hand,
    /// The owner, for a verb, a panel's field or a policy: the window drew
    /// nothing, so whatever the edit changed in its picture is corrected.
    Owner,
}

/// **What a window shows before an edit** that it will not draw by itself
/// ([`MultitrackEditor::moved_since`]).
#[derive(Debug)]
struct Shown {
    /// The multitrack's props the edit reaches, where its widget is drawn.
    picture: Option<Pictured>,
    /// The ruler's marks, where it reaches them.
    marks: Option<Map<String, Value>>,
    /// What every parameter it reaches is worth.
    worths: Vec<crate::parameters::Worth>,
}

/// **What is kept of the multitrack's picture**, to say what an edit moved of it.
#[derive(Debug)]
enum Pictured {
    /// All of what the window does not draw by itself.
    Whole(Map<String, Value>),
    /// The props the edit may move, as they are read of the tracks it reaches
    /// and of no other (`clausters_editing::multitrack::traces`).
    Reached {
        tracks: BTreeSet<NodeId>,
        traces: Vec<(&'static str, Value)>,
    },
}

/// **A step of the history as it landed** ([`MultitrackEditor::apply_step`]),
/// until every structure it goes through took it.
#[derive(Debug)]
pub(crate) struct Walked {
    /// What it reaches.
    pub(crate) reach: Reach,
    /// What the window showed before it, where that is not its whole picture.
    shown: Option<Shown>,
}

impl MultitrackEditor {
    /// **What a history step is put back to** when another structure of the
    /// same step refuses it: the multitrack and the joins this editor knows.
    pub(crate) fn before_step(&self) -> Kept {
        Kept(self.multitrack().clone(), self.doc.segments.clone())
    }

    /// Puts back what [`before_step`](Self::before_step) kept.
    pub(crate) fn put_back(&mut self, kept: Kept) {
        *self.multitrack() = kept.0;
        self.doc.segments = kept.1;
    }

    /// **One payload of a history step**, applied to the multitrack -- the inverse
    /// of an edit this editor recorded, or the edit again.
    pub fn apply(&mut self, payload: &Value) -> Applied {
        self.gestures.interrupted();
        let mut out = Applied {
            minted: minted(payload),
            ..Applied::default()
        };
        if let Some(source) = &out.minted {
            self.learn(source);
        }
        if let Some((true, _)) = self.edit(payload) {
            out.applied = true;
        }
        out
    }

    /// **The payloads of one history step, as one**: all of them or none,
    /// through the same door a gesture lands by (`domain::land_multitrack`), so
    /// an undo never leaves a multitrack half of the way back. One [`Applied`]
    /// per payload that moved anything; none when the step was refused. With
    /// them what it reaches, for [`walked`](Self::walked) to say.
    pub(crate) fn apply_step(&mut self, payloads: &[Value]) -> (Vec<Applied>, Walked) {
        self.gestures.interrupted();
        let loads: Vec<Opaque> = payloads.iter().cloned().map(Opaque).collect();
        let reach = self.reach_of(loads.iter());
        let shown =
            (!reach.picture).then(|| self.shown(Drawn::Owner, reach, self.tracks_of(loads.iter())));
        let gesture = domain::land_multitrack(&mut self.multitrack(), &loads);
        // what a snap made of it is only known once it landed
        let reach = reach.with(self.reach_of(gesture.pairs.iter().map(|pair| &pair.forward)));
        let applied = gesture
            .pairs
            .iter()
            .map(|pair| {
                let minted = minted(&pair.forward.0);
                if let Some(source) = &minted {
                    self.learn(source);
                }
                Applied {
                    applied: true,
                    minted,
                }
            })
            .collect();
        (applied, Walked { reach, shown })
    }

    /// **What the window is corrected with after a step**, as
    /// [`apply_step`](Self::apply_step) left it: the few props that moved, or
    /// the whole of it ([`resync_all`](Self::resync_all)) where the step
    /// reached its picture.
    pub(crate) fn walked(&mut self, walked: Walked, version: i64) -> Answer {
        match walked.shown {
            Some(shown) if !walked.reach.picture => {
                let corrections = self.moved_since(shown, Drawn::Owner, walked.reach);
                conversation::answer(0, version, None, corrections)
            }
            _ => self.resync_all(version),
        }
    }

    /// **Applies `payloads` as one edit labelled `label`**, which the
    /// window did not draw -- a verb, a panel's field, a policy -- so the
    /// window is corrected with its whole picture when the edit moved it
    /// ([`landed`](Self::landed)).
    pub(crate) fn edited(
        &mut self,
        payloads: Vec<Value>,
        label: String,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.landed(payloads, label, Drawn::Owner, out)
    }

    /// **Applies `payloads` as one edit labelled `label`**: recorded with the
    /// payloads that put it back, the version moved, and answered with what
    /// the window is not drawing yet: after a hand's gesture, what the owner
    /// works out from what the hand moved; after an edit the window did not
    /// draw, everything the edit changed.
    pub(super) fn landed(
        &mut self,
        payloads: Vec<Value>,
        label: String,
        drawn: Drawn,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // **What it reaches**, which is all that is drawn, and made, again
        let loads: Vec<Opaque> = payloads.into_iter().map(Opaque).collect();
        let reach = self.reach_of(loads.iter());
        let shown = self.shown(drawn, reach, self.tracks_of(loads.iter()));
        // **The gesture lands whole or not at all**
        // (`domain::land_multitrack`): an edit of it refused leaves the
        // multitrack as it was, and the window is handed back what it should
        // be drawing, with the reason.
        let gesture = domain::land_multitrack(&mut self.multitrack(), &loads);
        if let Some(why) = gesture.reason {
            return (Some(why), self.standing());
        }
        let moved = gesture.applied;
        // **An edit that moved nothing is answered with what stands**, since
        // an answer that says no value took the one reported: the panels,
        // and what a hand drew over of the multitrack
        if !moved {
            let mut corrections: Vec<Correction> = self.declared_correction().into_iter().collect();
            if let (Drawn::Hand, Some(id)) = (drawn, self.widget) {
                let props = match shown.picture {
                    Some(Pictured::Whole(stands)) => stands,
                    _ => self.over_sources(|multitrack, look, lanes| {
                        projection::said(multitrack, look, lanes, &narrow(drawn, reach))
                    }),
                };
                corrections.push(Correction {
                    widget: i64::from(id),
                    props: Value::Object(props),
                });
            }
            corrections.extend(self.panels_reached(reach));
            return (None, corrections);
        }
        // what a snap made of it is only known once it landed
        let reach = reach.with(self.reach_of(gesture.pairs.iter().map(|pair| &pair.forward)));
        out.reach = reach;
        // what a join minted is learned only once the join stands, and
        // before its legs name what they hold
        for pair in &gesture.pairs {
            if let Some(source) = minted(&pair.forward.0) {
                self.learn(&source);
                out.minted.push(source);
            }
        }
        // a lone edit with no inverse moves the version and leaves no
        // entry; `edit_all` has refused one among several
        let legs: Vec<Leg> = gesture
            .pairs
            .into_iter()
            .filter_map(|pair| Some((pair.forward.0, pair.backward?.0)))
            .map(|(forward, backward)| Leg {
                holds_forward: self.joins_named(&forward),
                holds_backward: self.joins_named(&backward),
                key: domain::coalesce_key(MULTITRACK, &Opaque(forward.clone())).unwrap_or_default(),
                forward: json!({ "edit": forward }),
                backward,
            })
            .collect();
        if !legs.is_empty() {
            self.gestures.interrupted();
            out.record = Some(Record { label, legs });
        }
        out.version += 1;
        out.changed = true;
        (None, self.moved_since(shown, drawn, reach))
    }

    /// **A script's edit of the multitrack**, by the function the script's own
    /// copy took it by ([`handle::apply`]), with what it reaches and what the
    /// window is not drawing of it. Of an edit that reaches the whole picture
    /// nothing is said: its window is drawn again.
    ///
    /// [`handle::apply`]: clausters_document::multitrack::handle::apply
    pub(crate) fn apply_by_script(
        &mut self,
        intent: &MultitrackIntent,
        inverse: bool,
    ) -> (
        clausters_document::multitrack::handle::Applied,
        Reach,
        Vec<Correction>,
    ) {
        let reach = Reach::of(intent, &self.multitrack());
        let tracks = reach::tracks(intent, &self.multitrack());
        let shown = (!reach.picture).then(|| self.shown(Drawn::Owner, reach, tracks));
        let applied =
            clausters_document::multitrack::handle::apply(&mut self.multitrack(), intent, inverse);
        let corrections = match shown {
            Some(shown) if applied.applied => self.moved_since(shown, Drawn::Owner, reach),
            _ => Vec::new(),
        };
        (applied, reach, corrections)
    }

    /// **What the window will not draw by itself** of what `reach` reaches, as
    /// it is before an edit of `tracks`: [`Self::moved_since`] says what moved.
    fn shown(&self, drawn: Drawn, reach: Reach, tracks: BTreeSet<NodeId>) -> Shown {
        let picture = self.widget.map(|id| {
            if reach.picture {
                return Pictured::Whole(self.undrawn(id, drawn));
            }
            let traces = self.traces(&narrow(drawn, reach), &tracks);
            Pictured::Reached { tracks, traces }
        });
        Shown {
            picture,
            marks: reach.timeline.then(|| self.ruler_marks()),
            worths: self.worths(reach),
        }
    }

    /// **What an edit that reaches `reach` moved and the window is not
    /// drawing**, against what it was [`Self::shown`] before it.
    fn moved_since(&mut self, shown: Shown, drawn: Drawn, reach: Reach) -> Vec<Correction> {
        let Shown {
            picture: before,
            marks,
            worths,
        } = shown;
        // **What the hand did not draw is told**: a gesture that applies
        // cleanly is acknowledged and the window keeps its own picture, which
        // is right for what the hand moved and wrong for what the owner works
        // out from it -- a box's fade envelope, which the edit wrote a
        // crossfade into because of the box it was dragged over. Those are corrected whenever the edit
        // moved them.
        // When the names the host was last told no longer match, `settle`
        // sends the whole picture after this turn, these props with it, and a
        // second push here would only repeat them.
        let resent = reach.picture && self.told.as_ref().is_some_and(|told| *told != self.names());
        let mut corrections = self.parameters_moved(&worths, reach);
        let picture = match (before, self.widget) {
            (Some(before), Some(id)) if !resent => {
                let props = match before {
                    // of a narrow edit, the props that moved and no other
                    Pictured::Reached { tracks, traces } if !reach.picture => {
                        let after = self.traces(&narrow(drawn, reach), &tracks);
                        self.over_sources(|multitrack, look, lanes| {
                            projection::moved(multitrack, look, lanes, &traces, &after)
                        })
                    }
                    before => {
                        let after = self.undrawn(id, drawn);
                        match before {
                            Pictured::Whole(before) if before == after => Map::new(),
                            _ => after,
                        }
                    }
                };
                (!props.is_empty()).then(|| Correction {
                    widget: i64::from(id),
                    props: Value::Object(props),
                })
            }
            _ => None,
        };
        corrections.extend(picture);
        // the markers, the sections and the punch the ruler draws, when the edit moved
        // them: by a verb as much as by a hand on the strip
        if marks.is_some_and(|marks| marks != self.ruler_marks()) {
            corrections.extend(self.marks_corrections());
        }
        corrections.extend(self.cursor_moved());
        corrections.extend(self.sums_corrections());
        corrections.extend(self.panels_reached(reach));
        corrections
    }

    /// What edits written as `payloads` reach.
    fn reach_of<'a>(&self, payloads: impl Iterator<Item = &'a Opaque>) -> Reach {
        let multitrack = self.multitrack();
        payloads
            .map(
                |payload| match clausters_document::multitrack::edit::intent_of(payload) {
                    Some(intent) => Reach::of(&intent, &multitrack),
                    None => Reach::ALL,
                },
            )
            .fold(Reach::NONE, Reach::with)
    }

    /// The tracks edits written as `payloads` reach ([`reach::tracks`]).
    fn tracks_of<'a>(&self, payloads: impl Iterator<Item = &'a Opaque>) -> BTreeSet<NodeId> {
        let multitrack = self.multitrack();
        payloads
            .filter_map(clausters_document::multitrack::edit::intent_of)
            .flat_map(|intent| reach::tracks(&intent, &multitrack))
            .collect()
    }

    /// **The whole of what the window does not draw by itself** of the
    /// multitrack's widget.
    fn undrawn(&self, widget: i32, drawn: Drawn) -> Map<String, Value> {
        match drawn {
            Drawn::Hand => self.derived(widget),
            Drawn::Owner => self.picture(widget),
        }
    }

    /// `corrections` with every box where the multitrack holds it, unless the
    /// whole picture is said after this turn (see
    /// [`moved_since`](Self::moved_since)).
    pub(super) fn restate_boxes(&self, corrections: &mut Vec<Correction>) {
        let Some(id) = self.widget.map(i64::from) else {
            return;
        };
        if self.told.as_ref().is_some_and(|told| *told != self.names()) {
            return;
        }
        let boxes = self.boxes_said();
        match corrections.iter_mut().find(|c| c.widget == id) {
            Some(Correction {
                props: Value::Object(props),
                ..
            }) => props.extend(boxes),
            _ => corrections.push(Correction {
                widget: id,
                props: Value::Object(boxes),
            }),
        }
    }

    /// Every box where the multitrack holds it, as the window is told them.
    pub(super) fn boxes_said(&self) -> Map<String, Value> {
        self.over_sources(|multitrack, look, lanes| {
            projection::said(multitrack, look, lanes, &["clips"])
        })
    }

    /// What the props `names` say of `tracks`.
    fn traces(
        &self,
        names: &[&'static str],
        tracks: &BTreeSet<NodeId>,
    ) -> Vec<(&'static str, Value)> {
        self.over_sources(|multitrack, look, lanes| {
            projection::traces(multitrack, look, lanes, names, tracks)
        })
    }

    /// The multitrack, how it is looked at and the tracks whose take lanes
    /// are shown, handed to `f`.
    pub(super) fn over_sources<T>(
        &self,
        f: impl FnOnce(&Multitrack, &Look<'_>, &[NodeId]) -> T,
    ) -> T {
        self.stated.set(self.stated.get() + 1);
        // read before the multitrack is held, since it reads it too
        let lanes = self.lanes_shown();
        let table = self.sources_table();
        let look = Look {
            rate: self.rate,
            sources: &table,
            policies: Default::default(),
        };
        f(&self.multitrack(), &look, &lanes)
    }

    /// [`Self::panels_corrections`], of the panels `reach` reaches: a value is
    /// its parameter's to say, and what a panel says beside it is an effect's
    /// readout or a box's field.
    fn panels_reached(&self, reach: Reach) -> Vec<Correction> {
        if reach.picture {
            return self.panels_corrections();
        }
        let mut corrections = Vec::new();
        if reach.properties {
            corrections.extend(self.inspector_corrections());
            corrections.extend(self.crossfade_corrections());
        }
        if reach.effects {
            corrections.extend(self.effects_corrections());
        }
        // a box trimmed onto another source
        if reach.boxes {
            corrections.extend(self.sources_followed());
        }
        corrections
    }

    /// What the panels beside the multitrack show: the tracks, the
    /// inspector, the effects, the mixer and the tempo.
    pub(super) fn panels_corrections(&self) -> Vec<Correction> {
        let mut corrections = self.inspector_corrections();
        corrections.extend(self.tracks_corrections());
        corrections.extend(self.effects_corrections());
        corrections.extend(self.lanes_corrections());
        corrections.extend(self.sources_followed());
        corrections.extend(self.mixer_corrections());
        corrections.extend(self.crossfade_corrections());
        corrections.extend(self.tempo_corrections());
        corrections
    }

    /// **The window as the multitrack stands**, its panels included.
    fn standing(&mut self) -> Vec<Correction> {
        let mut corrections: Vec<Correction> = self.declared_correction().into_iter().collect();
        if let Some(id) = self.widget {
            corrections.extend(self.resync(i64::from(id)));
        }
        corrections.extend(self.panels_corrections());
        corrections
    }

    /// **The props of the multitrack the owner works out rather than the hand
    /// draws**: the curve layers and every curve's points, a box's fade
    /// envelope among them -- whose crossfade the edit writes from where the
    /// boxes beside it are, which no gesture on the box draws -- and the
    /// curve regions, which a verb makes and no hand draws.
    fn derived(&self, widget: i32) -> Map<String, Value> {
        let picture = self.picture(widget);
        DERIVED
            .iter()
            .filter_map(|key| Some((key.to_string(), picture.get(*key)?.clone())))
            .collect()
    }

    /// Applies one payload, answering whether it moved anything and the payload
    /// that puts it back. `None` for a payload the multitrack cannot read.
    fn edit(&mut self, payload: &Value) -> Option<(bool, Option<Value>)> {
        let state = Opaque(serde_json::to_value(&*self.multitrack()).ok()?);
        let edited = domain::edit(MULTITRACK, &state, &Opaque(payload.clone()))?;
        let current = edited.current.map(|c| c.0);
        if !edited.applied {
            return Some((false, current));
        }
        *self.multitrack() = serde_json::from_value(edited.state.0).ok()?;
        Some((true, current))
    }
}

/// The edits as the payloads a history records.
pub(super) fn to_payloads(intents: &[MultitrackIntent]) -> Vec<Value> {
    intents
        .iter()
        .map(|intent| serde_json::to_value(intent).unwrap_or_default())
        .collect()
}

/// The source a payload minted, when it names one.
pub(super) fn minted(payload: &Value) -> Option<Value> {
    payload
        .get("source")
        .filter(|s| s.get("id").is_some_and(|id| !id.is_null()))
        .cloned()
}

/// **The props a hand does not draw of what it moves**. `tracks`: the rows,
/// with whether each one's curves are shown; `params`: the parameter each
/// header's control shows; `silent`: what a solo or a mute elsewhere leaves
/// unheard; `folders`, `folder_sums`, `reaching`, `tracks_hidden` and
/// `boxless`: what holds which track and what reaches its sum, which are out of
/// sight and which plays no regions, which a header dragged into a group or out
/// of one changes by where it lands (`routing::drop_row`).
const DERIVED: [&str; 13] = [
    "tracks",
    "folders",
    "folder_sums",
    "reaching",
    "tracks_hidden",
    "boxless",
    "params",
    "silent",
    "layers",
    "points",
    "curve_regions",
    "lanes",
    "lane_clips",
];

/// **The props an edit that reaches `reach` may move**, where that is not the
/// whole picture: of what a hand moved of the boxes, what the owner works out.
fn narrow(drawn: Drawn, reach: Reach) -> Vec<&'static str> {
    let mut names = projection::reached(reach);
    if drawn == Drawn::Hand && reach.boxes {
        names.retain(|name| {
            DERIVED.contains(name) || (["levels", "pans"].contains(name) && reach.levels)
        });
    }
    names
}
