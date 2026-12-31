//! **A gesture onto the take**, and the edits it comes to: a stroke, a copy,
//! a cut, a paste, a mix and a reverse, each a list of parts and the renders
//! that make the files it reads; and what a hand does that is not an edit.

use super::region::Region;
use super::*;
use crate::audio::shift::Shift;
use clausters_core::dsp::channel_matrix::ChannelMatrix;

/// What a paste or a mix carries in: the parts it puts in, and the steps
/// that make the file they read when the clipboard held samples.
type Carried = (parts::Tree, Vec<Step>);

/// What a gesture made: its label, the list after it and the steps that make
/// its new takes -- or nothing at all.
pub(super) type Edited = Option<(String, parts::Tree, Vec<Step>)>;

/// The end of what a paste put in, where it is not the frames the take grew
/// by: a paste onto chosen channels goes over what they held.
type Landing = Option<u64>;

/// **A history entry's half**: the take kept under `take`
/// ([`shared::Shared::keep_take`]), which is the file's content revision `revision`.
/// The entry holds the take's number as it holds the files the take reads,
/// so the take is let go of when the entry is ([`AudioEditor::release`]).
fn take_payload(take: u64, revision: u64) -> Value {
    json!({"intent": parts::PARTS, "take": take, "contentRevision": revision})
}

/// **How each way of an entry moves the take's time**, and the stretch
/// `selected` as the edit was made, which taking it back selects again where
/// nothing is. An edit that moves none says nothing, and a step over it
/// leaves the cursor and the selection where they are.
fn moves(record: &mut Record, moved: Shift, selected: Option<(u64, u64)>) {
    for leg in &mut record.legs {
        let ways = [
            (&mut leg.backward, moved.back(), selected),
            (&mut leg.forward, moved, None),
        ];
        for (half, moved, selected) in ways {
            let half = match half.get_mut("edit") {
                Some(inner) => inner,
                None => half,
            };
            if let Some(fields) = half.as_object_mut() {
                fields.insert("moved".into(), moved.said());
                if let Some((start, end)) = selected {
                    fields.insert("selection".into(), json!([start, end]));
                }
            }
        }
    }
}

/// **What the history calls the edit `verb` is**: the menu's words.
pub(super) fn said(verb: &str) -> String {
    let label = clausters_editing::verbs::label(clausters_editing::verbs::AUDIO, verb);
    let mut letters = label.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

impl AudioEditor {
    /// One gesture onto the take. Answers the reason and the corrections the
    /// acknowledgement carries.
    pub(super) fn gesture(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if tag == "show_envelope" {
            return self.show_envelope(true, out);
        }
        if matches!(tag, "swap_channels" | "to_mono" | "channel_matrix") {
            return self.remix(tag, values, out);
        }
        if matches!(tag, "resample" | "convert_bit_depth") {
            return self.reformat(tag, values, out);
        }
        if tag == "markers" {
            return self.markers_event(values, out);
        }
        if let Some(taken) = self.take_tool(tag, out) {
            return taken;
        }
        if let Some(why) = self.banded(tag) {
            return (Some(why.into()), Vec::new());
        }
        let channel = values.first().and_then(Value::as_u64);
        match tag {
            "unfold" => return self.unfold_channel(channel),
            "fold_channel" => return self.fold_channel(channel),
            "solo_channel" => return self.solo_channel(channel),
            "show_all_channels" => return self.show_all_channels(),
            "edit_channel" => {
                let beside = values.get(1).is_some_and(|v| number(v) != 0.0);
                return self.edit_channel(channel, beside);
            }
            "edit_all_channels" => return self.edit_channels(&Value::Null),
            _ => {}
        }
        if tag == "points" && self.window_state.envelope_widget.map(i64::from) == Some(widget) {
            return self.set_envelope_event(values, out);
        }
        if tag == "layer" {
            return match values
                .first()
                .and_then(Value::as_str)
                .map(|name| self.edit_layer(name))
            {
                Some(Ok(corrections)) => (None, corrections),
                Some(Err(reason)) => (Some(reason), Vec::new()),
                None => (Some("layer needs a body name".into()), Vec::new()),
            };
        }
        if matches!(
            tag,
            "view_wave" | "view_spectrogram" | "view_both" | "next_view" | "view_rms"
        ) {
            return match self.layer_verb(tag, &Value::Null) {
                Ok(view) => {
                    out.layers = view.layers;
                    out.restructure = view.restructure;
                    (None, self.layer_corrections())
                }
                Err(reason) => (Some(reason), Vec::new()),
            };
        }
        if NOT_AN_EDIT.contains(&tag) {
            self.observe(widget, tag, values, out);
            // a selection let go moved the position cursor to its start, and
            // the window draws it there with the play cursor
            let released =
                tag == "selection" && values.last().and_then(Value::as_bool) == Some(true);
            if released && self.file.presentation.selection.is_some() {
                return (None, self.band_corrections());
            }
            return (None, Vec::new());
        }
        if matches!(tag, "copy" | "copy_cut") {
            if tag == "copy_cut" {
                match self.cut("cut", values) {
                    Ok(Some(_)) => {}
                    Ok(None) => return (None, Vec::new()),
                    Err(reason) => return (Some(reason), Vec::new()),
                }
            }
            return match self.copy_span(values, out) {
                Ok(()) => {
                    if tag == "copy_cut" && out.clipboard.is_some() {
                        out.continued = Some(Continued {
                            file: self.focused_file(),
                            before_revision: self.file.revision,
                            gesture: "cut".into(),
                            values: values.to_vec(),
                            seq: 0,
                        });
                    }
                    (None, Vec::new())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        let mut landing = None;
        let none = Value::Null;
        // **a cut over a region takes it out of the sound**, and no time
        if tag == "cut"
            && let Some(region) = self.region_cut(values)
        {
            let edited = self.cut_region(&region);
            return self.land_edited("spectral_cut", values, edited, out);
        }
        let edited = match tag {
            "draw" | "sample" => self.stroke(tag, values),
            // **Delete over a region erases it**: no time is taken out
            "delete" if self.region().is_some() => {
                let edited = self.edit_region("spectral_erase", None, &none);
                return self.land_edited("spectral_erase", values, edited, out);
            }
            "paint" => {
                let at = |i: usize| values.get(i).map_or(0.0, number).round().max(0.0) as u64;
                let span = (at(0), at(0) + at(1));
                let painted = values.get(2..).and_then(|said| Region::said(span, said));
                match painted {
                    Some(painted) => {
                        let verb = self.window_state.spectral.painted();
                        self.edit_region(&verb, Some(painted), &none)
                    }
                    None => Err("a brush paints over a spectrogram".into()),
                }
            }
            verb if verb.starts_with("spectral_") => {
                self.edit_region(verb, None, values.first().unwrap_or(&none))
            }
            "cut" | "delete" => self.cut(tag, values),
            "paste" => self.paste(values, &mut landing),
            "mix" => self.mix(values, &mut landing),
            "reverse" => self.reverse(values),
            "gain" => self.level(values),
            _ => return (None, Vec::new()),
        };
        let landed = self.land_edited(tag, values, edited, out);
        self.landed_over(landing, landed, out)
    }

    /// **A paste over chosen channels ends where its block does**: the take
    /// grew by nothing or by less, so the cursor [`Self::land_edited`] put
    /// where the take grew to is put there.
    fn landed_over(
        &mut self,
        landing: Landing,
        (reason, mut corrections): (Option<String>, Vec<Correction>),
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if let Some(end) = landing.filter(|_| reason.is_none() && out.changed) {
            corrections.extend(self.land_at(end, out));
        }
        (reason, corrections)
    }

    /// **What an edit left, landed**: the take's list replaced, its entry,
    /// the steps that make its files, and the window corrected -- the cursor
    /// and the view where a cut or a paste leaves them. What every gesture
    /// that renders lands through, and an offline process.
    pub(super) fn land_edited(
        &mut self,
        tag: &str,
        values: &[Value],
        edited: Result<Edited, String>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        match edited {
            Ok(Some((label, list, steps))) => {
                let label = label + &self.on_channels();
                let before = self.file.contents.clone();
                let selected = self.file.presentation.selection;
                self.file.contents.parts = list;
                // **the markers follow the time that moved under them**: what
                // a cut took out goes with it and what is after it comes
                // earlier, and what a paste put in pushes the rest later
                let (was, now) = (before.parts.frames(), self.length());
                let at = values.first().map_or(0.0, number).round().max(0.0) as u64;
                let moved = match tag {
                    "cut" | "delete" if now < was => {
                        self.markers_closed(at, at + (was - now));
                        self.curve_spliced(at, at + (was - now), 0);
                        let lead = &mut self.file.contents.lead;
                        *lead = lead.and_then(|l| l.spliced(at, at + (was - now), 0));
                        Some(Shift {
                            at,
                            out: was - now,
                            put: 0,
                        })
                    }
                    // a paste over chosen channels moves no time
                    "paste" if now > was && self.chosen().is_none() => {
                        self.markers_opened(at.min(was), now - was);
                        self.curve_spliced(at.min(was), at.min(was), now - was);
                        self.lead_pasted(at.min(was), now - was, values);
                        Some(Shift {
                            at: at.min(was),
                            out: 0,
                            put: now - was,
                        })
                    }
                    // a mix, or a paste over chosen channels, that ran past the
                    // end: the take is longer from there on, and the time in
                    // it stands
                    "paste" | "mix" if now > was => Some(Shift {
                        at: was,
                        out: 0,
                        put: now - was,
                    }),
                    _ => None,
                };
                out.record = Some(self.record(&label, &before));
                out.planned_steps = steps.clone();
                out.steps = Some(steps_json(&steps));
                out.changed = true;
                out.version += 1;
                // **The picture is read again**: the list it draws is replaced
                // whole, and only the answer can say so. A caller sends the
                // answer once the steps have landed.
                let mut corrections = self.reread();
                // **A cut or a paste leaves nothing selected**: the frames a
                // selection named have moved, so it would stand over other
                // samples. The position cursor stays where a cut landed, and
                // goes to the end of what a paste put in -- shown whole, the
                // view opened out to it where it ran past what is seen.
                if matches!(tag, "cut" | "delete" | "paste") {
                    let at = values.first().map_or(0.0, number).round().max(0.0) as u64;
                    if tag == "paste" {
                        let was = before.parts.frames();
                        let pasted = self.length().saturating_sub(was);
                        // a paste past the end went in at the end
                        let at = at.min(was);
                        corrections.extend(self.land_at(at + pasted, out));
                        corrections.extend(self.show_span(at, at + pasted, was));
                    } else {
                        corrections.extend(self.land_at(at, out));
                    }
                }
                if let (Some(moved), Some(record)) = (moved, out.record.as_mut()) {
                    moves(record, moved, selected);
                }
                if moved.is_some() {
                    corrections.extend(self.marker_corrections());
                    corrections.extend(self.envelope_corrections());
                }
                (None, corrections)
            }
            Ok(None) => (None, Vec::new()),
            Err(why) => (Some(why), self.reread()),
        }
    }

    /// The entry a turn leaves: the list after, the list before, and the takes
    /// each reads.
    pub(super) fn record(&mut self, label: &str, before: &parts::Take) -> Record {
        let previous = self.file.revision;
        self.file.next_revision += 1;
        self.file.revision = self.file.next_revision;
        self.file.dirty = self.file.revision != self.file.saved_revision;
        let after = self.window_state.shared.keep_take(&self.file.contents);
        let was = self.window_state.shared.keep_take(before);
        let forward = take_payload(after, self.file.revision);
        let backward = take_payload(was, previous);
        let ids = |list: &parts::Tree, take: u64| {
            let mut ids: Vec<u64> = list.sources().iter().map(|s| s.0).collect();
            ids.push(take);
            ids
        };
        Record {
            label: label.into(),
            legs: vec![Leg {
                forward: json!({ "edit": forward }),
                backward,
                key: String::new(),
                holds_forward: ids(&self.file.contents.parts, after),
                holds_backward: ids(&before.parts, was),
            }],
        }
    }

    /// **A pencil stroke is a new take the size of the stroke**: a render of
    /// the frames it was drawn over, the drawn channel written in and the
    /// others what the list holds there, spliced over those frames.
    pub(super) fn stroke(&mut self, tag: &str, values: &[Value]) -> Result<Edited, String> {
        let taken = samples::intake(tag, values);
        let Some(payload) = taken.payloads.first() else {
            return match taken.refusal {
                Some(why) => Err(why),
                None => Ok(None),
            };
        };
        let start = number(payload.get("start").unwrap_or(&Value::Null)).max(0.0) as u64;
        let channel = number(payload.get("channel").unwrap_or(&Value::Null)).max(0.0) as u32;
        let mut drawn: Vec<f32> = payload
            .get("values")
            .and_then(Value::as_array)
            .map(|v| v.iter().map(|x| number(x) as f32).collect())
            .unwrap_or_default();
        let total = self.length();
        if start >= total || channel >= self.file.channels {
            return Err("the stroke is outside the take".into());
        }
        // **what a hand writes lands under it**, so over a channel left out
        // of the edit it writes nothing
        if self
            .chosen()
            .is_some_and(|chosen| !chosen.contains(&channel))
        {
            return Err(format!(
                "channel {} is left out of the edits: choose it to draw on it",
                channel + 1
            ));
        }
        drawn.truncate((total - start) as usize);
        let frames = drawn.len() as u64;
        if frames == 0 {
            return Ok(None);
        }
        let over = self.render_list(start, start + frames)?;
        let out = self.render_output("stroke", "draw")?;
        let step = renders::stroke(&over, channel, &drawn, &out);
        let id = self.rendered(&out, frames, self.file.rate);
        let list = self.file.contents.parts.replace(
            start,
            start + frames,
            &self.tree_of(&[part(id, 0, frames)]),
            &self.rates_of(),
        )?;
        Ok(Some((taken.label, list, vec![step])))
    }

    /// **A copy is the span's parts, by location**: a clipboard of segments,
    /// each naming its file, so a copy of an hour is a few parts and moves no
    /// samples, into this window or any other.
    pub(super) fn copy_span(&mut self, values: &[Value], out: &mut Outcome) -> Result<(), String> {
        let at = |i: usize| values.get(i).map_or(0.0, number).round().max(0.0) as u64;
        let (start, len) = (at(0), at(1).min(self.length().saturating_sub(at(0))));
        if len == 0 {
            return Ok(());
        }
        let span = self
            .file
            .contents
            .parts
            .span(start, start + len, &self.rates_of())?;
        let span = self.of_chosen(span);
        let mut list = self.file_list(&span);
        list.channels = self.edited_width();
        let files = list.files.values().map(|f| f.path.to_string()).collect();
        let clip = Clipboard::held_segments(
            self.edited_width(),
            span.frames(),
            self.file.rate,
            HeldCopy {
                id: self.window_state.shared.keep_copy(list),
                files,
            },
        );
        // from the first frame of a block that leads, the copy leads too
        let lead = self.file.contents.lead;
        let lead = lead.filter(|lead| lead.at == start && lead.frames < len);
        let clip = clip.leading(lead.map_or(0, |lead| lead.frames));
        out.clipboard = Some(clip.to_json());
        Ok(())
    }

    /// **A cut takes the span out of the list**, and moves no samples. A
    /// delete is the same removal with nothing put on the clipboard: what
    /// reaches here as a cut was copied first (`copy_cut`), so the two differ
    /// only in the history's label (`tag`).
    ///
    /// Of chosen channels it silences the span in them, and the take keeps
    /// its length: the others go on under it, and channels do not come apart
    /// in time.
    pub(super) fn cut(&mut self, tag: &str, values: &[Value]) -> Result<Edited, String> {
        let at = |i: usize| values.get(i).map_or(0.0, number).round().max(0.0) as u64;
        let (start, len) = (at(0), at(1));
        if len == 0 {
            return Ok(None);
        }
        if let Some(chosen) = self.chosen() {
            let end = (start + len).min(self.length());
            if end <= start {
                return Ok(None);
            }
            let kept: Vec<i32> = (0..self.file.channels)
                .map(|c| if chosen.contains(&c) { -1 } else { c as i32 })
                .collect();
            let rates = self.rates_of();
            let span = self.file.contents.parts.span(start, end, &rates)?;
            let silenced = self.routed(&span, self.file.channels, &kept);
            let list = self
                .file
                .contents
                .parts
                .replace(start, end, &silenced, &rates)?;
            return Ok(Some((tag.into(), list, Vec::new())));
        }
        let list = self
            .file
            .contents
            .parts
            .remove(start, start + len, &self.rates_of())?;
        // a take may be cut down to nothing: an empty file is a header
        Ok(Some((tag.into(), list, Vec::new())))
    }

    /// **What a paste or a mix carries**, as parts of a list this editor can
    /// read: a clipboard of segments by its files, which nothing has to read
    /// to put in; a block the host carried, rendered into a file of its own.
    /// A block in a server's buffer is refused: the editor's engine does not
    /// reach that server. The steps make what has to be made, and the frames
    /// are the block's at the take's rate.
    pub(super) fn carried(&mut self, values: &[Value]) -> Result<Option<Carried>, String> {
        let doc = values.get(2).map(text).unwrap_or_default();
        let Ok(clip) = serde_json::from_str::<Clipboard>(&doc) else {
            return Err("the clipboard did not travel with the paste".into());
        };
        match clip.content {
            Content::Segments {
                channels,
                held: Some(held),
                ..
            } => {
                let copy = self
                    .window_state
                    .shared
                    .copy(held.id)
                    .ok_or("the copy is no longer held: copy it again")?;
                for (id, file) in copy.files.iter() {
                    let peaks = match &file.peaks {
                        Some(peaks) => peaks.to_string(),
                        None => sources::peaks_beside(&file.path),
                    };
                    let source = FileSource {
                        path: file.path.to_string(),
                        peaks,
                        frames: file.frames,
                        channels: file.channels,
                        rate: file.rate,
                        // a file another editor wrote is that editor's to delete
                        render: false,
                        version: 0,
                    };
                    self.add_source_as(*id, source);
                }
                // **The copy's parts are shared** where they are counted as
                // this take counts them, which is at the same rate: a copy
                // pasted any number of times is then the same nodes.
                let tree = if copy.rate == self.file.rate {
                    copy.tree
                } else {
                    self.tree_of(&copy.tree.to_vec())
                };
                self.fit_width(tree, channels)
            }
            Content::Segments {
                channels, parts, ..
            } => {
                let mut list = Vec::with_capacity(parts.len());
                for segment in parts {
                    let peaks = self
                        .file
                        .sources
                        .get(&self.window_state.shared.id_of(&segment.path))
                        .map(|s| s.peaks.clone())
                        .unwrap_or_else(|| sources::peaks_beside(&segment.path));
                    let id = self.add_source(FileSource {
                        path: segment.path.clone(),
                        peaks,
                        frames: segment.source_frames,
                        channels: segment.source_channels,
                        rate: segment.source_rate,
                        // a file another editor wrote is that editor's to delete
                        render: false,
                        version: 0,
                    });
                    let mut piece = part(id, segment.start, segment.start + segment.frames);
                    piece.fade_in = segment.fade_in;
                    piece.fade_out = segment.fade_out;
                    piece.fade_in_shape = segment.fade_in_shape;
                    piece.fade_out_shape = segment.fade_out_shape;
                    piece.channels = segment.channels.clone();
                    list.push(piece);
                }
                let tree = self.tree_of(&list);
                self.fit_width(tree, channels)
            }
            Content::Buffer { .. } => Err(
                "a block in a server's buffer does not paste into a file: copy it from a file"
                    .into(),
            ),
            Content::Samples { .. } => {
                let (_, samples, rate) = self.block(values)?;
                let width = self.edited_width();
                let frames = samples.len() as u64 / u64::from(width);
                if frames == 0 {
                    return Ok(None);
                }
                let out = self.render_output("pasted", "paste")?;
                let step = renders::block_file(&samples, width, rate, &out);
                let id = self.rendered_as(&out, frames, rate, width);
                Ok(Some((self.tree_of(&[part(id, 0, frames)]), vec![step])))
            }
            other => Err(format!(
                "a take takes samples, and the clipboard holds {}",
                other.kind()
            )),
        }
    }

    /// **Parts `channels` wide made as wide as what the edit acts on**
    /// ([`Self::edited_width`]: the take, or its chosen channels), by the
    /// paste's rule
    /// ([`ChannelMatrix::fit`]): a routing is written into each part's map,
    /// over the map it had, so nothing is read; a mix is rendered into a
    /// file of the take's width, since a part's picture is composed one
    /// channel of its file's peaks at a time.
    fn fit_width(&mut self, tree: parts::Tree, channels: u32) -> Result<Option<Carried>, String> {
        let ours = self.edited_width();
        if tree.is_empty() {
            return Ok(None);
        }
        if channels == ours {
            return Ok(Some((tree, Vec::new())));
        }
        let matrix = ChannelMatrix::fit(channels as usize, ours as usize, None);
        let parts = tree.to_vec();
        let Some(route) = matrix.as_routing() else {
            let frames = tree.frames();
            let list = sources::list(&parts, &self.file.sources, channels, self.file.rate);
            let out = self.render_output("fitted", "paste")?;
            let step = renders::convert(&list, &matrix, &out);
            let id = self.rendered_as(&out, frames, self.file.rate, ours);
            return Ok(Some((self.tree_of(&[part(id, 0, frames)]), vec![step])));
        };
        Ok(Some((self.routed(&tree, channels, &route), Vec::new())))
    }

    /// **`tree`, `channels` wide, read through `route`**: channel `i` of what
    /// comes back is channel `route[i]` of the tree, or silence where that is
    /// negative. Written into each part's map over the map it had, so nothing
    /// is read.
    pub(super) fn routed(&self, tree: &parts::Tree, channels: u32, route: &[i32]) -> parts::Tree {
        let mapped: Vec<Part> = tree
            .to_vec()
            .into_iter()
            .map(|mut piece| {
                let file = self
                    .file
                    .sources
                    .get(&piece.source.source)
                    .map_or(1, |s| s.channels as usize);
                let theirs = clausters_core::takes::segments::channel_map(
                    piece.channels.as_deref(),
                    file,
                    channels as usize,
                );
                piece.channels = Some(
                    route
                        .iter()
                        .map(|&c| {
                            usize::try_from(c)
                                .ok()
                                .and_then(|c| theirs.get(c).copied())
                                .unwrap_or(-1)
                        })
                        .collect(),
                );
                piece
            })
            .collect();
        self.tree_of(&mapped)
    }

    /// **A paste puts what the clipboard carries in at the position**: a
    /// copy of segments as its parts, and a block as a file of its own, at
    /// its own rate -- the list reads it at the ratio, so nothing is
    /// converted on the way in.
    ///
    /// **Onto chosen channels it goes over what they held**: the others keep
    /// theirs, so nothing is moved later to make room, and `landing` says
    /// where the block ends. One that runs past the take makes it longer,
    /// silent in the others.
    pub(super) fn paste(
        &mut self,
        values: &[Value],
        landing: &mut Landing,
    ) -> Result<Edited, String> {
        let position = values.first().map_or(0.0, number).round().max(0.0) as u64;
        let Some((carried, mut steps)) = self.carried(values)? else {
            return Ok(None);
        };
        if self.chosen().is_some() {
            let start = position.min(self.length());
            let frames = carried.frames();
            let list = self.put_over(start, frames, carried, "paste", &mut steps)?;
            *landing = Some(start + frames);
            return Ok(Some(("paste".into(), list, steps)));
        }
        let list = self
            .file
            .contents
            .parts
            .insert(position, &carried, &self.rates_of())?;
        Ok(Some(("paste".into(), list, steps)))
    }

    /// **A paste of a copy that leads is remembered**: where it was put in,
    /// and how much of it comes before what was copied, at this take's rate.
    /// A paste of any other moves the one there is, as the markers.
    fn lead_pasted(&mut self, at: u64, frames: u64, values: &[Value]) {
        let doc = values.get(2).map(text).unwrap_or_default();
        let clip = serde_json::from_str::<Clipboard>(&doc).ok();
        let lead = clip.filter(|clip| clip.lead() > 0).map(|clip| {
            let rate = clip.sample_rate().unwrap_or(self.file.rate);
            let frames = clip.lead() as f64 * self.file.rate / rate;
            parts::Lead {
                at,
                frames: frames.round() as u64,
            }
        });
        let held = self.file.contents.lead;
        self.file.contents.lead = lead.or_else(|| held?.spliced(at, at, frames));
    }

    /// **A mix adds what the clipboard carries onto the frames it lands
    /// on**: a render of those frames plus it, spliced over them. What runs
    /// past the take has nothing under it and makes the take longer, as a
    /// paste over chosen channels does, and `landing` says where the block
    /// ends. A sum is taken sample for sample, so the block has to be at the
    /// take's rate.
    ///
    /// **A copy that leads** (a region of a spectrum's, which sounds before
    /// its own start) puts that start at the position.
    pub(super) fn mix(
        &mut self,
        values: &[Value],
        landing: &mut Landing,
    ) -> Result<Edited, String> {
        let total = self.length();
        let position = values.first().map_or(0.0, number).round().max(0.0) as u64;
        let position = position.min(total);
        let doc = values.get(2).map(text).unwrap_or_default();
        let clip = serde_json::from_str::<Clipboard>(&doc)
            .map_err(|_| "the clipboard did not travel with the mix".to_string())?;
        if let Some(rate) = clip.sample_rate()
            && rate != self.file.rate
        {
            return Err(format!(
                "a block at {rate} Hz does not mix into a take at {} Hz",
                self.file.rate
            ));
        }
        let lead = clip.lead();
        let skipped = lead.saturating_sub(position);
        let position = position.saturating_sub(lead);
        let out = self.render_output("mixed", "mix")?;
        let held = match clip.content {
            Content::Samples { frames, .. } => frames <= total - position,
            _ => false,
        };
        let (mut made, mixed) = if held {
            let (_, block, _) = self.block(values)?;
            let frames = block.len() as u64 / u64::from(self.edited_width());
            if frames == 0 {
                return Ok(None);
            }
            let onto = self.edited_list(position, position + frames)?;
            let made = vec![renders::mix_block(&onto, &block, &out)];
            let id = self.rendered_as(&out, frames, self.file.rate, self.edited_width());
            (made, self.tree_of(&[part(id, 0, frames)]))
        } else {
            let Some((carried, mut made)) = self.carried(values)? else {
                return Ok(None);
            };
            let rates = self.rates_of();
            let carried = carried.span(skipped, carried.frames().max(skipped), &rates)?;
            let frames = carried.frames();
            if frames == 0 {
                return Ok(None);
            }
            let under = frames.min(total - position);
            // what is past the end, as it is
            let past = carried.span(under, frames, &rates)?;
            if under == 0 {
                (made, past)
            } else {
                let added = sources::list(
                    &carried.span(0, under, &rates)?.to_vec(),
                    &self.file.sources,
                    self.edited_width(),
                    self.file.rate,
                );
                let onto = self.edited_list(position, position + under)?;
                // what the block needed made goes first
                made.push(renders::mix_lists(&onto, &added, &out));
                let id = self.rendered_as(&out, under, self.file.rate, self.edited_width());
                let mixed = self.tree_of(&[part(id, 0, under)]);
                (made, mixed.insert(under, &past, &self.rates_of())?)
            }
        };
        let frames = mixed.frames();
        let list = self.put_over(position, frames, mixed, "mix", &mut made)?;
        *landing = Some(position + frames);
        Ok(Some((said("mix"), list, made)))
    }

    /// **A span reversed**: a render of the frames played backwards, over
    /// them.
    pub(super) fn reverse(&mut self, values: &[Value]) -> Result<Edited, String> {
        let at = |i: usize| values.get(i).map_or(0.0, number).round().max(0.0) as u64;
        // From the menu it names nothing, and is the selection's.
        let (start, len) = match (values.is_empty(), self.file.presentation.selection) {
            (true, Some((a, b))) => (a, b - a),
            (true, None) => return Err("select the span to reverse".into()),
            _ => (at(0), at(1)),
        };
        let len = len.min(self.length().saturating_sub(start));
        if len == 0 {
            return Ok(None);
        }
        // **In pieces, from the end**: each piece of the span reversed into a
        // file of its own, and the pieces in the reverse order of the span's.
        // The pieces date from a render that read what it reversed into
        // memory, where the whole span of a take of hours ran the machine out
        // of it; the reading streams now (`renders::reverse`), and a piece is
        // a file of its own.
        let (mut steps, mut pieces) = (Vec::new(), Vec::new());
        let mut end = start + len;
        while end > start {
            let from = end.saturating_sub(REVERSE_PIECE).max(start);
            let span = self.edited_list(from, end)?;
            let out = self.render_output(&format!("reversed-{}", pieces.len()), "reverse")?;
            steps.push(renders::reverse(&span, &out));
            let id = self.rendered_as(&out, end - from, self.file.rate, self.edited_width());
            pieces.push(part(id, 0, end - from));
            end = from;
        }
        let list = self.put_over(start, len, self.tree_of(&pieces), "reverse", &mut steps)?;
        Ok(Some(("reverse".into(), list, steps)))
    }

    /// **The block a paste or a mix carries**: where it goes, its samples
    /// interleaved as wide as what the edit acts on and at the rate they were
    /// taken at; or why it does not fit this take.
    pub(super) fn block(&self, values: &[Value]) -> Result<(u64, Vec<f32>, f64), String> {
        let position = values.first().map_or(0.0, number).round().max(0.0) as u64;
        let doc = values.get(2).map(text).unwrap_or_default();
        let Ok(clip) = serde_json::from_str::<Clipboard>(&doc) else {
            return Err("the clipboard did not travel with the paste".into());
        };
        let Content::Samples {
            channels,
            frames,
            sample_rate,
            blob,
        } = clip.content
        else {
            return Err(format!(
                "a take takes samples, and the clipboard holds {}",
                clip.content.kind()
            ));
        };
        if channels == 0 {
            return Err("the clipboard's block has no channels".into());
        }
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err("the clipboard sample rate must be finite and positive".into());
        }
        let rate = sample_rate;
        let samples: Vec<f32> = match values.get(3 + blob) {
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| {
                    v.as_f64()
                        .filter(|v| v.is_finite() && (*v as f32).is_finite())
                        .map(|v| v as f32)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or("the clipboard contains invalid samples")?,
            _ => return Err("the clipboard's samples did not travel with it".into()),
        };
        let width = u64::from(channels);
        if frames.checked_mul(width) != Some(samples.len() as u64) {
            return Err("the clipboard sample payload does not match its shape".into());
        }
        let ours = self.edited_width();
        if channels == ours {
            return Ok((position, samples, rate));
        }
        // **A block of another width goes by the paste's rule**, which in
        // memory is exact whether it routes or mixes.
        let matrix = ChannelMatrix::fit(channels as usize, ours as usize, None);
        let mut fitted = vec![0.0; frames as usize * matrix.outputs()];
        for (from, to) in samples
            .chunks_exact(matrix.inputs())
            .zip(fitted.chunks_exact_mut(matrix.outputs()))
        {
            matrix.apply(from, to);
        }
        Ok((position, fitted, rate))
    }

    /// **Frames `from..to` shown whole**: where they run past what the view
    /// shows (the take's `was` frames when it has said nothing of its view),
    /// it opens out until they are inside; a span already seen moves nothing.
    pub(super) fn show_span(&mut self, from: u64, to: u64, was: u64) -> Vec<Correction> {
        let Some(widget) = self.window_state.widget else {
            return Vec::new();
        };
        let (start, len) = self
            .file
            .presentation
            .viewport
            .unwrap_or((0.0, was.max(1) as f64));
        let (from, to) = (from as f64, to as f64);
        if from >= start && to <= start + len {
            return Vec::new();
        }
        let begin = start.min(from);
        let len = (start + len).max(to) - begin;
        self.file.presentation.viewport = Some((begin, len));
        vec![Correction {
            widget: i64::from(widget),
            props: json!({"view_start": begin, "view_len": len}),
        }]
    }

    /// A tag that says what the view is looking at rather than what changed.
    pub(super) fn observe(&mut self, widget: i64, tag: &str, values: &[Value], out: &mut Outcome) {
        match tag {
            "view" if values.len() >= 2 => {
                let start = number(&values[0]);
                let len = number(&values[1]);
                if start.is_finite() && len.is_finite() && len > 0.0 {
                    self.file.presentation.viewport = Some((start.max(0.0), len));
                }
            }
            "view_y" if values.len() >= 2 => {
                let start = number(&values[0]);
                let len = number(&values[1]);
                if start.is_finite() && len.is_finite() && len > 0.0 {
                    let measure = self.vertical_measure(widget).to_owned();
                    self.file
                        .presentation
                        .vertical
                        .insert(measure, (start, len));
                }
            }
            "locate" if !values.is_empty() => {
                let frame = number(&values[0]);
                let cursor = frame.max(0.0).round() as u64;
                self.file.presentation.cursor = cursor;
                // a click selects nothing and is let go of with this
                self.window_state.sweeping = false;
                out.cue = Some(cursor);
                out.locate = Some(self.secs_at(frame));
            }
            "selection" => {
                let frame = |i: usize| values.get(i).map_or(0.0, number).max(0.0);
                let (from, len) = (frame(0), frame(1));
                self.file.presentation.selection =
                    (len > 0.0).then(|| (from.round() as u64, (from + len).round() as u64));
                let presentation = &mut self.file.presentation;
                presentation.region = presentation
                    .selection
                    .and_then(|span| Region::said(span, values.get(2..)?));
                let at = |i: usize| values.get(i).map_or(0.0, |v| self.secs_at(number(v)));
                out.selection = Some(json!({ "start": at(0), "len": at(1) }));
                let released = values.last().and_then(Value::as_bool).unwrap_or(false);
                self.window_state.sweeping = !released;
                // **A selection let go puts the cursor at its start**, and the
                // music with it, whether it plays or not; a loop in progress
                // repeats over the new span.
                if released && let Some((start, _)) = self.file.presentation.selection {
                    self.file.presentation.cursor = start;
                    out.cue = Some(start);
                    out.locate = Some(self.secs_at(start as f64));
                }
                out.follow = self.follow(released);
            }
            _ => {}
        }
    }

    /// **What a script asks of the take that a hand does with a gesture**,
    /// as the event the take's own picture reports for that gesture, so the
    /// two are one edit, prepared and landed by one path
    /// ([`Self::command_for`]'s): `draw` through `points` (each a frame and
    /// a value, in the order drawn, rendered as a hand's stroke is by
    /// [`samples::stroke`]); `sample`, one frame set to a value; `insert`, a
    /// span of a file (`part`, as the list names one) put in at frame `at`,
    /// as a paste of a copy of it. Each carries no samples a script made: a
    /// stroke is its points, and samples computed elsewhere come in as a
    /// file. `None` for a request that is none of these.
    pub(crate) fn script_gesture(
        &self,
        request: &Value,
        against: i64,
    ) -> Option<Result<Event, String>> {
        let verb = request.get("verb").and_then(Value::as_str)?;
        let regional = verb.starts_with("spectral_");
        if !regional && !matches!(verb, "draw" | "sample" | "insert") {
            return None;
        }
        let Some(widget) = self.window_state.widget else {
            return Some(Err("the take is in no window".into()));
        };
        let channel = request.get("channel").map_or(0.0, number).round().max(0.0);
        let frame = |v: &Value| number(v).round().max(0.0) as u64;
        let values = match verb {
            // how it is made, of what the settings say otherwise
            _ if regional => {
                let said = ["db", "window"]
                    .into_iter()
                    .filter_map(|key| Some((key.into(), request.get(key)?.clone())))
                    .filter(|(_, value)| !value.is_null());
                vec![Value::Object(said.collect())]
            }
            "draw" => {
                let points: Vec<(u64, f32)> = request
                    .get("points")
                    .and_then(Value::as_array)
                    .map(|points| {
                        points
                            .iter()
                            .filter_map(|p| Some((frame(p.get(0)?), number(p.get(1)?) as f32)))
                            .collect()
                    })
                    .unwrap_or_default();
                let Some((start, run)) = samples::stroke(&points) else {
                    return Some(Err("a stroke is drawn through points".into()));
                };
                vec![json!(channel), json!(start), json!(run), Value::Null]
            }
            "sample" => {
                let at = frame(request.get("frame").unwrap_or(&Value::Null));
                let value = request.get("value").map_or(0.0, number);
                vec![json!(channel), json!(at), json!(value), Value::Null]
            }
            _ => {
                let part: SegmentPart = match serde_json::from_value(
                    request.get("part").cloned().unwrap_or_default(),
                ) {
                    Ok(part) => part,
                    Err(e) => return Some(Err(format!("a part names its file and its span: {e}"))),
                };
                if part.start + part.frames > part.source_frames {
                    return Some(Err(format!("the span runs past the end of {}", part.path)));
                }
                let channels = part
                    .channels
                    .as_ref()
                    .map_or(part.source_channels, |c| c.len() as u32);
                let copy = Clipboard::segments(channels, part.source_rate, vec![part]);
                let at = frame(request.get("at").unwrap_or(&Value::Null));
                vec![json!(at), json!(0), json!(copy.to_json())]
            }
        };
        let tag = if verb == "insert" { "paste" } else { verb };
        let mut args = vec![json!(widget), json!(0), json!(against), json!(tag)];
        args.extend(values);
        Some(Ok(Event {
            addr: "/gui_event".into(),
            args,
        }))
    }
}
