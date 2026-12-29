//! **The rests of a page, as a sequence keeps them.**
//!
//! A sequence holds what sounds, so a silence is only the time between two
//! notes, and how a page writes it (a half, two quarters, what is left of a
//! tuplet being filled) is said by no event. The `notation` section says it:
//! `rests` is a list of `[staff, voice, at, dur]`, in whole notes, and what is
//! hung on a rest (a tuplet's end, a fermata) names it by its place,
//! `{"rest": [staff, voice, at]}`, where it names a note by its event.
//!
//! **They are read where they still fill the silence they were written in**,
//! end to end: a gap another hand made longer, shorter or moved is written
//! anew.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use clausters_core::math::ratio::Ratio;
#[cfg(feature = "notation")]
use clausters_notation::Sheet;

/// Where a rest stands: its staff, its voice and the time it starts at.
pub(super) type Place = (usize, usize, Ratio);

/// The rests of a page, by where each stands, with how long it lasts.
#[derive(Debug, Clone, Default)]
pub(super) struct Rests(BTreeMap<Place, Ratio>);

/// What an end that is a rest is named by.
pub(super) fn name((staff, voice, at): Place) -> Value {
    json!({"rest": [staff, voice, at]})
}

/// The place an end names, where it names a rest.
pub(super) fn place_named(end: &Value) -> Option<Place> {
    serde_json::from_value(end.get("rest")?.clone()).ok()
}

/// Every rest of `sheet` by its item, with its place and its length.
#[cfg(feature = "notation")]
pub(super) fn of(sheet: &Sheet) -> Vec<(u64, Place, Ratio)> {
    let mut out = Vec::new();
    for (s, staff) in sheet.staves.iter().enumerate() {
        for (v, voice) in staff.voices.iter().enumerate() {
            let mut at = Ratio::ZERO;
            for item in &voice.items {
                if !item.sounds() {
                    out.push((item.id(), (s, v, at), item.dur()));
                }
                at = at + item.dur();
            }
        }
    }
    out
}

/// The section's `rests`, as they are written.
pub(super) fn section(rests: &[(u64, Place, Ratio)]) -> Value {
    rests
        .iter()
        .map(|(_, (staff, voice, at), dur)| json!([staff, voice, at, dur]))
        .collect()
}

impl Rests {
    /// The rests a `notation` section says.
    pub(super) fn said(section: &Map<String, Value>) -> Self {
        let list = section.get("rests").and_then(Value::as_array);
        Self(
            list.into_iter()
                .flatten()
                .filter_map(|rest| {
                    let (staff, voice, at, dur) =
                        serde_json::from_value::<(usize, usize, Ratio, Ratio)>(rest.clone())
                            .ok()?;
                    (dur > Ratio::ZERO).then_some(((staff, voice, at), dur))
                })
                .collect(),
        )
    }

    /// **The points the silence from `from` is cut at**, both ends included:
    /// to `to`, where the rests written there fill it end to end, or as far
    /// as they go after the last note of a voice. `None` where none is
    /// written so.
    #[cfg(feature = "notation")]
    pub(super) fn cuts(
        &self,
        (staff, voice, from): Place,
        to: Option<Ratio>,
    ) -> Option<Vec<Ratio>> {
        let mut out = vec![from];
        let mut at = from;
        while to.is_none_or(|to| at < to)
            && let Some(dur) = self.0.get(&(staff, voice, at))
        {
            at = at + *dur;
            out.push(at);
        }
        let fills = to.map_or(out.len() > 1, |to| at == to);
        fills.then_some(out)
    }

    /// How many voices of `staff`, whose notes last to `end`, are silent from
    /// end to end: a voice of silence alone is one no event says. One whose
    /// rests stop short is what a voice left behind as its notes went to
    /// another.
    #[cfg(feature = "notation")]
    pub(super) fn voices(&self, staff: usize, end: Ratio) -> usize {
        let of_staff = || self.0.iter().filter(|((s, ..), _)| *s == staff);
        let end = of_staff()
            .map(|((_, _, at), dur)| *at + *dur)
            .fold(end, Ratio::max);
        of_staff()
            .filter(|((_, _, at), _)| *at == Ratio::ZERO)
            .filter(|(place, _)| {
                let cuts = self.cuts(**place, None);
                cuts.is_some_and(|cuts| cuts.last() == Some(&end))
            })
            .map(|((_, voice, _), _)| voice + 1)
            .max()
            .unwrap_or(0)
    }
}

/// **The section's rests cut to one line of it**: those `keep` answers a
/// place for, there, and what is hung on them with them.
pub(super) fn moved(
    section: &mut Map<String, Value>,
    keep: &dyn Fn(usize, usize) -> Option<(usize, usize)>,
) {
    let place = |(staff, voice, at): Place| keep(staff, voice).map(|(s, v)| (s, v, at));
    if section.contains_key("rests") {
        let rests: Vec<_> = Rests::said(section)
            .0
            .into_iter()
            .filter_map(|(at, dur)| Some((0, place(at)?, dur)))
            .collect();
        section.insert("rests".into(), self::section(&rests));
    }
    for (part, ends) in [("spanners", &["from", "to"][..]), ("controls", &["on"][..])] {
        let Some(Value::Array(list)) = section.get_mut(part) else {
            continue;
        };
        list.retain_mut(|entry| {
            ends.iter().all(|end| {
                let Some(at) = entry.get(*end).and_then(place_named) else {
                    return true;
                };
                place(at).is_some_and(|at| {
                    entry[*end] = name(at);
                    true
                })
            })
        });
    }
}

#[cfg(all(test, feature = "notation"))]
mod tests {
    use clausters_notation::{Interpretation, Item, Sheet, Spanner};

    use super::*;
    use crate::events::rows::{By, separate};
    use crate::events::score::render;
    use crate::events::transcription::{Transcription, read};

    /// A staff of silence over one that has a triplet with one note written.
    fn page() -> Sheet {
        let rest = |id: u64, dur: [i64; 2]| json!({"kind": "rest", "id": id, "dur": dur});
        let mut sheet: Sheet = serde_json::from_value(json!({"staves": [
            {"voices": [{"items": [rest(1, [1, 2]), rest(2, [1, 2])]}]},
            {"voices": [{"items": [
                {"kind": "note", "id": 3, "dur": [1, 12],
                 "pitches": [{"step": "c", "alter": 0, "octave": 4}]},
                rest(4, [1, 12]), rest(5, [1, 12]), rest(6, [1, 4]), rest(7, [1, 2]),
            ]}]},
        ]}))
        .expect("a sheet");
        sheet.spanners.push(Spanner {
            kind: "tuplet".into(),
            from: 3,
            to: 5,
            join: None,
            ratio: Some((3, 2)),
        });
        sheet
    }

    fn lengths(sheet: &Sheet, staff: usize) -> Vec<Ratio> {
        let items = &sheet.staves[staff].voices[0].items;
        items.iter().map(Item::dur).collect()
    }

    #[test]
    fn a_page_s_rests_are_read_back_while_they_fill_their_silence() {
        let page = page();
        let how = Transcription::default();
        let interp = Interpretation::default();
        let mut sequence = render(&page, &interp).unwrap();
        let back = read(&sequence, &how, &interp).unwrap().sheet;
        for staff in 0..2 {
            assert_eq!(lengths(&back, staff), lengths(&page, staff));
        }
        assert_eq!(back.spanners.len(), 1, "the tuplet that ends on a rest");

        // a part of it takes its own rests and what ends on them
        let lower = separate(&sequence, By::Staff).pop().unwrap();
        let part = read(&lower, &how, &interp).unwrap().sheet;
        assert_eq!(part.staves.len(), 1);
        assert_eq!(lengths(&part, 0), lengths(&page, 1));
        assert_eq!(part.spanners.len(), 1);

        // a note moved by another hand leaves rests that fill nothing
        sequence.events[0].at.0 = 1.0;
        let moved = read(&sequence, &how, &interp).unwrap().sheet;
        assert_eq!(lengths(&moved, 1)[0], Ratio::new(1, 4), "one silence");
        assert!(moved.spanners.is_empty());
        assert_eq!(lengths(&moved, 0), lengths(&page, 0));
    }

    /// A rest left by a voice whose notes went to another is no voice: one is
    /// silent to the end of the line, or it is not there.
    #[test]
    fn a_rest_that_stops_short_makes_no_voice() {
        let half = Ratio::new(1, 2);
        let rests = |list: &[(usize, Ratio)]| {
            let places = list.iter().map(|(voice, at)| ((0, *voice, *at), half));
            Rests(places.collect())
        };
        let end = Ratio::new(1, 1);
        assert_eq!(rests(&[(1, Ratio::ZERO)]).voices(0, end), 0);
        assert_eq!(rests(&[(1, Ratio::ZERO), (1, half)]).voices(0, end), 2);
        assert_eq!(rests(&[(1, Ratio::ZERO)]).voices(1, end), 0);
    }
}
