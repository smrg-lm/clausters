//! **What a hand selected, and the verbs over it**: the time range a sweep
//! left and the area it makes, the boxes copied, cut and pasted, and the
//! messages that say what the view is looking at rather than what changed.

use super::*;

impl MultitrackEditor {
    /// **Copy, cut, delete and paste of boxes**: the regions whole, asked of the
    /// multitrack rather than of the picture, so every property a region has
    /// travels with it (`clausters_document::multitrack::copy`). A copy, a
    /// cut and a delete name the boxes held, and what the last two leave
    /// closes as the ripple says (`area::remove`); a paste names where the block lands, the
    /// instant (a frame of the window's axis) and the track the window chose
    /// (`-1`: the one it came from), and the clipboard it read. The window keeps what is its own: where the
    /// block lands, and the refusal of one that does not fit.
    pub(super) fn clipboard_verb(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use clausters_document::NodeId;
        use clausters_document::clipboard::Clipboard;
        use clausters_document::multitrack::copy;
        if tag == "paste" {
            // the window's axis is frames at the editor's rate
            let at = self.secs_at(values.first().map_or(0.0, number)).max(0.0);
            let onto = values.get(1).map_or(-1.0, number);
            let doc = Clipboard::parse(&values.get(2).map(crate::turn::text).unwrap_or_default());
            let landing = copy::Landing {
                at: clausters_document::timebase::Second(at),
                onto: (onto >= 0.0).then_some(onto as usize),
            };
            let holding = |path: &str| self.holding(path);
            let pasted = copy::paste(
                &self.multitrack(),
                &doc.content,
                landing,
                &self.origin(),
                &holding,
                &self.policies,
            );
            return match pasted {
                Ok(pasted) => {
                    let payloads = to_payloads(&pasted.intents);
                    let (reason, corrections) =
                        self.edited(payloads, "paste the boxes".into(), out);
                    // a curve row with nowhere to land is said, never written
                    // onto another port
                    let note = (!pasted.dropped.is_empty()).then(|| pasted.dropped.join("; "));
                    (reason.or(note), corrections)
                }
                Err(why) => (Some(why), self.resync(widget)),
            };
        }
        let held: Vec<NodeId> = values
            .iter()
            .filter_map(|v| crate::turn::text(v).parse::<u64>().ok())
            .map(NodeId)
            .collect();
        let located = |source: SourceId| self.located(source);
        // **No box held: the area a sweep left**, its regions cut at its
        // edges and its curves' spans; a cut deletes it as the ripple says
        if held.is_empty() {
            let Some(area) = self.area() else {
                return (Some("no box is held".into()), Vec::new());
            };
            let multitrack = self.multitrack().clone();
            let content = match copy::copy_area(&multitrack, &area, &self.origin(), &located) {
                Ok(content) => content,
                Err(why) => return (Some(why), Vec::new()),
            };
            out.clipboard = Some(
                Clipboard {
                    content,
                    origin: None,
                }
                .to_json(),
            );
            if tag == "copy" {
                return (None, Vec::new());
            }
            return match clausters_document::multitrack::area::delete(
                &multitrack,
                &area,
                &self.policies,
            ) {
                Ok(intents) => self.edited(to_payloads(&intents), "cut the area".into(), out),
                Err(why) => (Some(why), self.resync(widget)),
            };
        }
        if tag == "delete" {
            let label = match held.len() {
                1 => "delete a box",
                _ => "delete boxes",
            };
            return self.remove_boxes(&held, label, out);
        }
        let Some(content) = copy::copy(
            &self.multitrack(),
            &held,
            &self.origin(),
            &located,
            self.policies.follows,
        ) else {
            return (Some("no box is held".into()), Vec::new());
        };
        out.clipboard = Some(
            Clipboard {
                content,
                origin: None,
            }
            .to_json(),
        );
        self.copied.clone_from(&out.clipboard);
        if tag == "copy" {
            return (None, Vec::new());
        }
        self.remove_boxes(&held, "cut the boxes", out)
    }

    /// The boxes `held` taken out, under the window's policies.
    pub(super) fn remove_boxes(
        &mut self,
        held: &[clausters_document::NodeId],
        label: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let intents =
            clausters_document::multitrack::area::remove(&self.multitrack(), held, &self.policies);
        self.edited(to_payloads(&intents), label.into(), out)
    }

    /// **A verb over the area a sweep left**: delete time (the gap closed,
    /// per track unless the window ripples over all of them), insert time,
    /// crop, and the delete a key asks for with no box held (as the ripple
    /// says). One edit, which one undo puts back.
    pub(super) fn area_verb(
        &mut self,
        widget: i64,
        tag: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use clausters_document::multitrack::area::{self, Ripple};
        let Some(area) = self.area() else {
            return (Some("no time range is selected".into()), Vec::new());
        };
        let multitrack = self.multitrack().clone();
        let (done, label) = match tag {
            "delete_time" => {
                let mut policies = self.policies;
                if policies.ripple == Ripple::Off {
                    policies.ripple = Ripple::Track;
                }
                (area::delete(&multitrack, &area, &policies), "delete time")
            }
            "insert_time" => (
                area::insert(&multitrack, &area, &self.policies),
                "insert time",
            ),
            "crop" => (area::crop(&multitrack, &area), "crop"),
            _ => (
                area::delete(&multitrack, &area, &self.policies),
                "delete the area",
            ),
        };
        match done {
            Ok(intents) if intents.is_empty() => (None, Vec::new()),
            Ok(intents) => self.edited(to_payloads(&intents), label.into(), out),
            Err(why) => (Some(why), self.resync(widget)),
        }
    }

    pub(in crate::multitrack) fn set_range(&mut self, span: Option<(f64, f64)>) {
        self.range = span;
    }

    /// **The policies the window passes**, its overlap read as the verbs
    /// will read it: the multitrack's default where the window states none.
    pub fn policies(&self) -> clausters_document::multitrack::area::Policies {
        let mut policies = self.policies;
        policies.overlap = Some(policies.overlap(&self.multitrack()));
        policies
    }

    /// **The area a verb with no box held acts on**: the time range swept
    /// on the ruler, over every lane of every track. `None` with no range.
    pub fn area(&self) -> Option<clausters_document::multitrack::area::Area> {
        use clausters_document::multitrack::{Span, area::Area};
        use clausters_document::timebase::Second;
        let (start, end) = self.range.filter(|(a, b)| b > a)?;
        let span = Span::new(Second(start), Second(end));
        Some(Area::range(&self.multitrack(), span, &[]))
    }

    /// The time range a sweep left, `[start, end]` in seconds.
    pub fn range(&self) -> Option<(f64, f64)> {
        self.range
    }

    /// The second a position on the axis falls on: the frame rounded the way
    /// every client rounds it.
    pub(super) fn secs_at(&self, units: f64) -> f64 {
        samples_to_secs(units.round() as i64, self.rate)
    }

    /// A tag that says what the view is looking at rather than what changed.
    pub(super) fn observe(&mut self, tag: &str, values: &[Value], out: &mut Outcome) {
        match tag {
            // A click on the time ruler: the reader put the position cursor
            // there. It is not a seek -- the playhead is never placed -- and
            // what it means for a transport is the caller's.
            "locate" if !values.is_empty() => {
                let secs = self.secs_at(number(&values[0]));
                self.set_cursor(secs);
                out.locate = Some(secs);
            }
            "selection" => {
                let at = |i: usize| values.get(i).map_or(0.0, |v| self.secs_at(number(v)));
                let selection = json!({ "start": at(0), "len": at(1) });
                self.range = (at(1) > 0.0).then(|| (at(0), at(0) + at(1)));
                out.selection = Some(selection);
                // **A selection let go puts the cursor at its start**, and the
                // music with it, whether it plays or not; a loop in progress
                // repeats over the new span.
                let released = values.last().and_then(Value::as_bool) == Some(true);
                if released && let Some((start, _)) = self.range {
                    self.set_cursor(start);
                    out.locate = Some(start);
                }
                out.follow = Some(released);
            }
            _ => {}
        }
    }
}
