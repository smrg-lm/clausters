//! **The verbs**: what the multitrack can be asked to do, and what it reports back.
//!
//! A verb acts on what the hand is holding and answers with the multitrack as it now
//! stands -- or with a refusal, in the words the reader needs ("these boxes are
//! already on the grid"). The box arithmetic under them is
//! `structures::boxes`, which a roll's verbs call too; what is here is what a
//! *clip* is: the name a new one is minted with, the track a join is confined
//! to, the source window a trim moves.

use super::*;

impl Multitrack {
    /// **The edit-back: the clips as they now are.** One payload for every
    /// gesture there is -- a move, a trim, a track crossed, a block -- because
    /// what is reported is the multitrack and not what the hand did to it.
    pub(super) fn clips_event(&self) -> Events {
        let mut args = vec![OscType::String("clips".into())];
        if let Value::Array(flat) = model::clips_json(&self.clips) {
            args.extend(flat.into_iter().map(json_arg));
        }
        Events::message(args)
    }

    /// **The edit-back for the mixer: the tracks as they now are.** The second
    /// of the two payloads, and separate from the clips for the reason they are
    /// two structures -- a fader moved must not resend every clip.
    pub(super) fn tracks_event(&self) -> Events {
        let mut args = vec![OscType::String("tracks".into())];
        if let Value::Array(flat) = model::tracks_json(&self.tracks) {
            args.extend(flat.into_iter().map(json_arg));
        }
        Events::message(args)
    }

    /// **The track at `at` let go of there by a hand**: `"track_moved"`, its
    /// name, the name of the row it is right above (none of what it holds,
    /// and `""` after every one), and whether it was let go in the empty
    /// space `under` the stack. Which folder that puts it in is the owner's.
    pub(super) fn track_moved_event(&self, at: usize, under: bool) -> Events {
        let name = &self.tracks[at].name;
        let held = self.held_by(name);
        let before = self.tracks[at + 1..]
            .iter()
            .find(|row| !held.contains(&row.name))
            .map_or_else(String::new, |row| row.name.clone());
        Events::message(vec![
            OscType::String("track_moved".into()),
            OscType::String(name.clone()),
            OscType::String(before),
            OscType::Int(i32::from(under)),
        ])
    }

    /// **Adds a track at `at`**, reported as the rows now stand.
    ///
    /// The name is minted here, the way a split's is: it is a name the client
    /// never said, and what makes it a *new* track to whoever reads the report
    /// is precisely that it names no track they know -- the same rule a new box
    /// travels under. The client mints the id; the host mints the word.
    pub(super) fn add_track(&mut self, at: usize) -> Claim {
        let at = at.min(self.tracks.len());
        let height = self.tracks.first().map_or(LANE_H, |l| l.height);
        let mut made = TrackRow::new(self.fresh_lane_name(), height);
        // **A track a hand makes asks for no automation** *(found 2026-09-12 by
        // the user: "todas las pistas agregadas aparecen con automatizacion de
        // gain visible")*. A track is shown-by-default because a row a *multitrack*
        // drew is a row it meant to be seen -- and a row nobody has drawn yet
        // has nothing to show, so the default said "show me this track's
        // automation" and the owner, reading that as the verb it is, made one.
        // Adding a track and adding a curve are two gestures, and the second
        // one is the `A` beside it.
        made.curves = false;
        let name = made.name.clone();
        // as tall as the others stand, which the owner's answer states
        // otherwise where a reader zoomed them
        if self
            .tracks
            .first()
            .is_some_and(|t| self.zoom.contains_key(&t.name))
        {
            self.zoom.insert(name.clone(), height);
        }
        self.tracks.insert(at, made);
        // The hand keeps hold of what it asked for, and the boxes it was
        // holding are on rows that may have moved under them.
        self.track = Some(at);
        self.held_tracks = vec![name];
        self.selected.clear();
        self.reveal_tracks(&self.held_tracks.clone());
        Claim::Take(Take {
            events: self.tracks_event(),
            ..Take::default()
        })
    }

    /// **Removes the selected track**, and everything on it, reported as the
    /// rows now stand.
    ///
    /// The boxes go with it and nothing says so: the rows report is the multitrack's
    /// tracks, and a track that is not in it is gone with its contents. So this
    /// sends one payload where a removal per box would send two and undo in
    /// two steps.
    ///
    /// **The tracks held by their headers go together, and none is held
    /// after**: the next one is not in the hand, so another Delete takes
    /// nothing until a track is held.
    pub(super) fn remove_track(&mut self) -> Option<Events> {
        let mut names = self.held_track_names();
        if names.is_empty() {
            return None;
        }
        // **a group goes with what it holds**, which is drawn held with it
        let within: Vec<String> = names.iter().flat_map(|name| self.held_by(name)).collect();
        names.extend(within);
        self.tracks.retain(|t| !names.contains(&t.name));
        self.clips.retain(|c| !names.contains(&c.track));
        self.selected.clear();
        self.let_go_tracks();
        Some(self.tracks_event())
    }

    /// **What the samples behind box `n` allow an edge to do**: how many frames
    /// there are, and whether the window may run off them.
    ///
    /// A box is a **window** onto a source, so pulling an edge past what the
    /// source holds has to answer for what is there. Three cases and one rule:
    /// a box that **loops** may be pulled anywhere (past the end is the
    /// beginning again); one that does not **stops at the last frame**, because
    /// past it there is nothing to show and nothing to play; and a box over
    /// samples nobody loaded stops at nothing, since there is no length to stop
    /// at -- which is the silence the edge used to leave in every case.
    ///
    /// **A join's length is its list's**: a join is a take drawn from the
    /// parts of the takes it reads, and its list says how long it is the
    /// moment it is named, before any of its summary arrives.
    pub(super) fn contents_of(&self, n: usize) -> Contents {
        let Some(clip) = self.clips.get(n) else {
            return Contents::default();
        };
        let total = self.takes.get(&clip.source).and_then(take_frames);
        Contents {
            total,
            looping: self.wraps(&clip.name),
            rate: self.rate_of(&clip.name),
            // every box is a window onto something that begins: a take, or a
            // sequence of notes, whose end is the only one left open
            begins: true,
            snap: self.snaps.get(&clip.name).copied().unwrap_or(0.0),
        }
    }

    /// **Box `name`'s two fades and its level**, read off its `fade:` layer:
    /// the trapezoid's sloped sides, each a length in the box's own frames
    /// and the shape of the segment it is, and the height of its top, from 0
    /// to 1. `None` for a box with no fade layer, or one that is hidden --
    /// what is not drawn is not veiled either.
    pub(super) fn fade_edges(&self, name: &str) -> Option<(track::FadeEdge, track::FadeEdge, f32)> {
        let layer = format!("fade:{name}");
        if self.hidden.contains(&layer) {
            return None;
        }
        let [p0, p1, p2, p3] = self.bodies.get(&layer)?.points() else {
            return None;
        };
        let edge = |from: &crate::host::structures::points::BpfPoint, to: f64| track::FadeEdge {
            length: (to - from.time).max(0.0),
            shape: from.shape,
            curve: from.curve,
        };
        let top = p1.value.max(p2.value).clamp(0.0, 1.0);
        Some((edge(p0, p1.time), edge(p2, p3.time), top))
    }

    /// **How many frames of its source one sample of box `name` is** -- what
    /// the `rates` prop says, or one frame per sample for a box it does not
    /// name, which is every box over a source written at this multitrack's own
    /// rate.
    pub(super) fn rate_of(&self, name: &str) -> f64 {
        self.rates.get(name).copied().unwrap_or(1.0)
    }

    /// **The boxes held, by name**, in the order they are drawn.
    pub(super) fn held_names(&self) -> Vec<String> {
        let mut held = self.selected.clone();
        held.sort_unstable();
        held.iter()
            .filter_map(|&i| self.clips.get(i))
            .map(|clip| clip.name.clone())
            .collect()
    }

    /// **The tracks held by their headers**, in the stack's order, and only
    /// those still in it.
    pub(super) fn held_track_names(&self) -> Vec<String> {
        self.tracks
            .iter()
            .filter(|t| self.held_tracks.contains(&t.name))
            .map(|t| t.name.clone())
            .collect()
    }

    /// **The tracks held, when they changed since they were last told**, as
    /// `"tracks_marked"` and their names, for an owner that follows them.
    /// Told at the press that changed them as well as at a gesture's end, so
    /// the owner knows the hold before any edit the same gesture makes.
    fn take_track_marks(&mut self) -> Option<Vec<OscType>> {
        if !self.tell_marks {
            return None;
        }
        let tracks = self.held_track_names();
        if self.told_tracks.as_ref() == Some(&tracks) {
            return None;
        }
        let mut args = vec![OscType::String("tracks_marked".into())];
        args.extend(tracks.iter().cloned().map(OscType::String));
        self.told_tracks = Some(tracks);
        Some(args)
    }

    /// **What is held by its header, when it changed since it was last
    /// told**: the tracks ([`take_track_marks`](Self::take_track_marks)) and
    /// the curves, as `"curves_marked"` and their names.
    pub(super) fn take_header_marks(&mut self) -> Vec<Vec<OscType>> {
        let mut said: Vec<_> = self.take_track_marks().into_iter().collect();
        let curves = self.held_curve_names();
        // an owner that was never told of one is told of none
        let told = self.told_curves.get_or_insert_default();
        if self.tell_marks && *told != curves {
            told.clone_from(&curves);
            let mut args = vec![OscType::String("curves_marked".into())];
            args.extend(curves.into_iter().map(OscType::String));
            said.push(args);
        }
        said
    }

    /// **The curves held by their rows' headers**, in the rows' order, and
    /// only those still there.
    pub(super) fn held_curve_names(&self) -> Vec<String> {
        self.curves
            .iter()
            .filter(|c| self.held_curves.contains(&c.name))
            .map(|c| c.name.clone())
            .collect()
    }

    /// **Whether a folder over `track` is held**, however far up: what is
    /// done to the folder reaches it, so it is drawn with it.
    pub(super) fn under_held(&self, track: &str) -> bool {
        let mut at = track;
        for _ in 0..self.tracks.len() {
            let Some(holder) = self.folders.get(at) else {
                return false;
            };
            if self.held_tracks.contains(holder) {
                return true;
            }
            at = holder;
        }
        false
    }

    /// **Whether box `name`'s window wraps** -- what the `loops` prop names.
    pub(super) fn wraps(&self, name: &str) -> bool {
        self.loops.iter().any(|n| n == name)
    }

    /// A name no track here has yet -- a word, since the client's own names are
    /// ids and a word can never be mistaken for one.
    pub(super) fn fresh_lane_name(&self) -> String {
        let mut n = 1;
        loop {
            let name = format!("track {n}");
            if !self.tracks.iter().any(|l| l.name == name) {
                return name;
            }
            n += 1;
        }
    }

    /// A name no clip here has yet, derived from `base` -- what a **split** needs
    /// and what a **paste** needs.
    ///
    /// The identity is the client's word, and a split makes one the client never
    /// said. So the host mints it the way it mints a marker's number, from the
    /// name that was there, and it comes back in the report as any other name
    /// does: the script learns it by being told, not by guessing a rule.
    pub(super) fn fresh_name(&self, base: &str) -> String {
        let mut n = 2;
        loop {
            let name = format!("{base} {n}");
            if self.clip(&name).is_none() {
                return name;
            }
            n += 1;
        }
    }

    /// The clip of this name, if it is here.
    pub(super) fn clip(&self, name: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.name == name)
    }

    /// **Cut every held clip at `at`**, keeping the halves in the hand.
    ///
    /// The window over the contents moves with the cut -- `boxes::split_at`
    /// is the arithmetic, the same one a note's split uses -- so the second half
    /// reads on from where the first stopped rather than from the source's
    /// start.
    pub(super) fn split_held(&mut self, at: f64) -> bool {
        let held = self.selected.clone();
        let cut = boxes::split(self, &held, at);
        if cut.is_empty() {
            return false;
        }
        // The heads were already in hand; what the cut adds is the tails.
        self.selected
            .extend(cut.into_iter().filter(|i| !held.contains(i)));
        true
    }

    /// **Ask for the held boxes to be joined.**
    ///
    /// A join is the one verb here that is *asked for* rather than performed.
    /// Every other one edits the picture and reports it, and what it meant is
    /// read back out of the difference -- but a join and a "delete one, lengthen
    /// the other" leave a track holding exactly the same thing, and a box in a
    /// `clips` report names **one** source and one start, so fragments joined
    /// into one box have no report that describes them.
    ///
    /// What is missing when they do not read on from each other is the
    /// **source** they would be a window onto, and making one is the document's
    /// (`clausters_document::multitrack::picture::read_join`): it knows what
    /// each box reads, this only knows what each box is called. So the widget
    /// says which boxes, and the answer comes back as the picture that now
    /// holds -- including the refusals, which are about the material rather than
    /// about the picture and which this could not have made.
    pub(super) fn join_event(&self) -> Events {
        let mut args = vec![OscType::String("join".into())];
        args.extend(
            self.selected
                .iter()
                .filter_map(|i| self.clips.get(*i))
                .map(|clip| OscType::String(clip.name.clone())),
        );
        Events::message(args)
    }

    /// **The edit-back for the curves: every break-point of every one of
    /// them.** The third of the payloads, and the whole list for the same
    /// reason the other two are whole: applying what came back is the identity,
    /// and its own inverse is the list that was there.
    pub(super) fn points_event(&self) -> Events {
        Events::message(self.points_args())
    }

    /// The `"points"` payload's arguments, so a press that both moves the layer
    /// and edits it reports two messages rather than choosing one.
    pub(super) fn points_args(&self) -> Vec<OscType> {
        let mut args = vec![OscType::String("points".into())];
        for curve in self.curves.iter().chain(&self.layers) {
            let Some(body) = self.bodies.get(&curve.name) else {
                continue;
            };
            for p in body.points() {
                args.push(OscType::String(curve.name.clone()));
                args.push(OscType::Double(p.time));
                args.push(OscType::Float(p.value));
                args.push(OscType::Int(p.shape));
                args.push(OscType::Float(p.curve));
            }
        }
        args
    }

    /// The `points` prop as a `/gui_set` would take it: every break-point of
    /// every curve, each naming the curve it is on.
    pub(super) fn points_json(&self) -> Value {
        let mut out = Vec::new();
        for curve in self.curves.iter().chain(&self.layers) {
            let Some(body) = self.bodies.get(&curve.name) else {
                continue;
            };
            for p in body.points() {
                out.push(Value::from(curve.name.clone()));
                out.push(Value::from(p.time));
                out.push(Value::from(p.value));
                out.push(Value::from(p.shape));
                out.push(Value::from(p.curve));
            }
        }
        Value::Array(out)
    }

    /// **The layer the hand is on**, reported when a press moved it.
    pub(super) fn layer_args(&self) -> Vec<OscType> {
        vec![
            OscType::String("layer".into()),
            OscType::String(
                self.layer
                    .clone()
                    .unwrap_or_else(|| "placement".to_string()),
            ),
        ]
    }

    /// The break-points of a curve as one comparable value -- what says on
    /// release whether the gesture changed anything, since a drag that came
    /// back to where it began is not an edit.
    pub(super) fn points_of(&self, name: &str) -> Value {
        self.bodies
            .get(name)
            .map(|b| crate::host::structures::points::points_json(b.points()))
            .unwrap_or(Value::Null)
    }

    /// The bodies a new list of curves gets: **the elements that survive keep
    /// their points**, so renaming a track or adding a curve does not flatten
    /// the ones that were already drawn.
    pub(super) fn rebuilt(
        &self,
        rows: &[model::Curve],
        layers: &[model::Curve],
    ) -> HashMap<String, crate::host::elements::curve::Curve> {
        let kept = rows
            .iter()
            .chain(layers)
            .filter_map(|c| {
                let flat = self
                    .bodies
                    .get(&c.name)?
                    .points()
                    .iter()
                    .flat_map(|p| {
                        [
                            p.time,
                            f64::from(p.value),
                            f64::from(p.shape),
                            f64::from(p.curve),
                        ]
                    })
                    .collect();
                Some((c.name.clone(), flat))
            })
            .collect();
        let mut bodies = curve_bodies(rows, layers, &kept);
        for (name, body) in &mut bodies {
            if let Some(was) = self.bodies.get(name) {
                body.keeps_hand(was);
            }
        }
        bodies
    }
}
