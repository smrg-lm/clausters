//! **What each verb does to each property of a region**: the behaviour table,
//! written down where the properties are.
//!
//! A region is its facets (identity and presentation, placement, content,
//! level and image, edges, curves, state), and every verb that changes
//! regions (a move, a copy, a trim, a split, a join, a glue, a stretch, a
//! reverse) does something to each property of each facet. Left unstated,
//! what it does is whatever the verb's code happened to do, which is how a
//! copy came to keep where a box was and drop everything else it was.
//!
//! So each property has a row here, and [`REGION`] is checked against the
//! type: a test serializes a region with every field set and fails for a key
//! with no row, and for a row with no key. **A field cannot be added to
//! [`super::Region`] without deciding what the verbs do to it.** Each verb's
//! own tests are the proof that it does what its column says.
//!
//! The decisions behind three of the rules were taken with the user:
//!
//! - **a region's curves under a trim are kept past the edge**, hidden, as
//!   the window keeps the source past it: a trim changes what is shown, never
//!   the curve, and pulling the edge back shows the points again;
//! - **a join of regions that disagree keeps the first's** value of every
//!   property, and renders only a box whose reading its parts cannot say
//!   (read backwards, at another speed, around a loop), as that box read its
//!   window: a glue is the verb that renders what is heard;
//! - **a region's curves scale in time when the region is stretched**.

/// **Which part of a region a property belongs to**, the unit the verbs that
/// act on "everything" (copy, paste attributes, propagate, inspect) act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facet {
    /// Identity and presentation: id, name, color.
    Identity,
    /// Where it is: position, length, layer.
    Placement,
    /// What it reads: its content.
    Content,
    /// Its level and image: level, pan.
    Level,
    /// Its edges: the fades.
    Edges,
    /// Its own curves.
    Curves,
    /// Its state: mute, its lock, and what a newer writer added.
    State,
    /// What it is related to: its region group and its linked copies.
    Relations,
    /// Its effects: the chain its clip inserts, and the MIDI output that
    /// takes its place.
    Effects,
}

/// **One property's rule under each verb**, in words: what a reader of the
/// table and a verb's test both read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The property's key, as a region is written.
    pub field: &'static str,
    /// The facet it belongs to.
    pub facet: Facet,
    /// A move, to another instant, take lane or track.
    pub moved: &'static str,
    /// A copy and its paste.
    pub copied: &'static str,
    /// A trim of either edge.
    pub trimmed: &'static str,
    /// A split at an instant inside the region.
    pub split: &'static str,
    /// A join of regions of one take lane.
    pub joined: &'static str,
    /// A time stretch of the region.
    pub stretched: &'static str,
    /// A reverse: the region read the other way.
    pub reversed: &'static str,
}

const KEEPS: &str = "keeps";
const COPIED: &str = "copied";
const BOTH: &str = "both halves keep it";
const FIRST: &str = "the first's";

/// **The region's rows**, one per property, in the order a region is written.
pub const REGION: &[Row] = &[
    Row {
        field: "id",
        facet: Facet::Identity,
        moved: KEEPS,
        copied: "a new one",
        trimmed: KEEPS,
        split: "both halves get the ids the split names",
        joined: "the one the join names",
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "name",
        facet: Facet::Identity,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "color",
        facet: Facet::Identity,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "position",
        facet: Facet::Placement,
        moved: "the destination",
        copied: "the paste's instant plus its place in the block",
        trimmed: "moves with the left edge",
        split: "the left half keeps it, the right one starts at the cut",
        joined: "the earliest's",
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "length",
        facet: Facet::Placement,
        moved: KEEPS,
        copied: COPIED,
        trimmed: "the edge's",
        split: "divided at the cut",
        joined: "spans them all",
        stretched: "the stretch's",
        reversed: KEEPS,
    },
    Row {
        field: "layer",
        facet: Facet::Placement,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "fade_in",
        facet: Facet::Edges,
        moved: "keeps, or the crossfade the move makes",
        copied: "copied, or the crossfade the paste makes",
        trimmed: "keeps; the edge clamps it to the length",
        split: "the left half keeps it, up to its length; the right one gets a butt edge, or the default where the cut is inside a fade",
        joined: FIRST,
        stretched: "scales",
        reversed: "becomes its fade out",
    },
    Row {
        field: "fade_out",
        facet: Facet::Edges,
        moved: "keeps, or the crossfade the move makes",
        copied: "copied, or the crossfade the paste makes",
        trimmed: "keeps; the edge clamps it to the length",
        split: "the right half keeps it, up to its length; the left one gets a butt edge, or the default where the cut is inside a fade",
        joined: "the last's",
        stretched: "scales",
        reversed: "becomes its fade in",
    },
    Row {
        field: "muted",
        facet: Facet::State,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "level",
        facet: Facet::Level,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "pan",
        facet: Facet::Level,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "snap",
        facet: Facet::Placement,
        moved: KEEPS,
        copied: COPIED,
        trimmed: "stays over its material: a left trim moves it with the edge",
        split: "each half keeps it over its material",
        joined: FIRST,
        stretched: "scaled",
        reversed: "mirrored",
    },
    Row {
        field: "lock",
        facet: Facet::State,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "timebase",
        facet: Facet::Placement,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "reverse",
        facet: Facet::Content,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: "the first's over one run; forwards over the source the join mints",
        stretched: KEEPS,
        reversed: "turned over",
    },
    Row {
        field: "keep_pitch",
        facet: Facet::Content,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: "on: a stretch changes how long, not how high",
        reversed: KEEPS,
    },
    Row {
        field: "pitch",
        facet: Facet::Content,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "formants",
        facet: Facet::Content,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "matrix",
        facet: Facet::Content,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "group",
        facet: Facet::Relations,
        moved: "keeps, and its group moves with it",
        copied: "the copies of a group are a group of their own",
        trimmed: KEEPS,
        split: "both halves are in it",
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "link",
        facet: Facet::Relations,
        moved: KEEPS,
        copied: "none: a copy is independent unless linking is asked for",
        trimmed: "keeps: a trim is this copy's alone",
        split: "both halves stay linked",
        joined: FIRST,
        stretched: KEEPS,
        reversed: "keeps, and its linked copies are reversed with it",
    },
    Row {
        field: "automation",
        facet: Facet::Curves,
        moved: KEEPS,
        copied: "copied, each curve with a new id",
        trimmed: "kept past the edge, hidden: a left trim moves the points with the material",
        split: "cut at the seam, each half its side, the right half's curves with new ids",
        joined: "concatenated, each one's last value held until the next's first point",
        stretched: "scaled in time",
        reversed: "mirrored",
    },
    Row {
        field: "effects",
        facet: Facet::Effects,
        moved: KEEPS,
        copied: "copied, with the ids they had: an effect's id is its chain's",
        trimmed: KEEPS,
        split: "both halves keep the chain, its ids included, so each half's curves still name their effect",
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "processed",
        facet: Facet::Content,
        moved: KEEPS,
        copied: "copied: the copy reads the same render over the same original",
        trimmed: "kept: it is stated against the window, which slides with the trim",
        split: "both halves keep it, each over its own side of the render",
        joined: "dropped: the joined source is what plays, with nothing under it",
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "midi_output",
        facet: Facet::Effects,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
    Row {
        field: "content",
        facet: Facet::Content,
        moved: KEEPS,
        copied: COPIED,
        trimmed: "a left trim slides the window over the source",
        split: "each half reads its side of the window",
        joined: "the first's, or the source the join mints, a box read backwards, at another speed or around a loop rendered into it as it played",
        stretched: "its playrate changes",
        reversed: "its window opens at the other end of what it shows",
    },
    Row {
        field: "extra",
        facet: Facet::State,
        moved: KEEPS,
        copied: COPIED,
        trimmed: KEEPS,
        split: BOTH,
        joined: FIRST,
        stretched: KEEPS,
        reversed: KEEPS,
    },
];

/// The row of `field`, if the table has one.
pub fn row(field: &str) -> Option<&'static Row> {
    REGION.iter().find(|row| row.field == field)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::multitrack::{Automation, Content, Fade, Region, Second, SourceRef, Window};
    use crate::{Lifetime, NodeId, Opaque, SourceId};

    /// A region with every field set away from its default, so every key is
    /// written.
    pub(crate) fn every_field() -> Region {
        let window = Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.5,
            duration: 4.0,
        };
        let mut region = Region::new(
            NodeId(10),
            Second(1.0),
            Second(2.0),
            Content::window(window),
        )
        .named("take");
        region.layer = 1;
        region.fade_in = Some(Fade::of(Second(0.1)));
        region.fade_out = Some(Fade::of(Second(0.2)));
        region.muted = true;
        region.level = 0.5;
        region.pan = -0.25;
        region.color = Some("#336699".into());
        region.snap = Second(0.5);
        region.lock = crate::multitrack::Lock::ALL;
        region.timebase = Some(crate::multitrack::Timebase::Beats);
        region.reverse = true;
        region.keep_pitch = true;
        region.pitch = 3.0;
        region.formants = true;
        region.matrix = Some(crate::multitrack::Matrix::Routing(vec![1, 0]));
        region.group = Some(1);
        region.link = Some(2);
        region.automation = vec![Automation::new(
            NodeId(11),
            Opaque(serde_json::json!({"port": "gain"})),
        )];
        region.effects = vec![crate::multitrack::Effect::new(1, "verb")];
        region.processed = Some(crate::multitrack::render::Processed {
            source: SourceRef {
                source: SourceId(2),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            duration: 2.0,
            at: 0.5,
            processes: vec![crate::multitrack::Effect::new(1, "eq")],
        });
        region.midi_output = Some("Out".into());
        region
            .extra
            .insert("written_later".into(), serde_json::json!(true));
        region
    }

    /// **The table is the type's**: every key a region is written with has a
    /// row, and every row is a key, so a new field fails here until its
    /// rule under each verb is decided.
    #[test]
    fn every_field_of_a_region_has_a_rule_under_each_verb() {
        let written = serde_json::to_value(every_field()).expect("a region writes");
        let keys: Vec<String> = written
            .as_object()
            .expect("an object")
            .keys()
            .map(|key| {
                if key == "written_later" {
                    "extra".into()
                } else {
                    key.clone()
                }
            })
            .collect();
        for key in &keys {
            assert!(
                row(key).is_some(),
                "the region's `{key}` has no row in the behaviour table"
            );
        }
        for row in REGION {
            assert!(
                keys.iter().any(|key| key == row.field),
                "the table's `{}` is not a field a region is written with",
                row.field
            );
        }
    }
}

#[cfg(test)]
mod verbs {
    use super::tests::every_field;
    use crate::NodeId;
    use crate::intent::{Against, Rules};
    use crate::multitrack::edit::{MultitrackIntent, apply};
    use crate::multitrack::{Multitrack, Second, Track};

    fn holding() -> Multitrack {
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut region = every_field();
        // unlocked and unlinked, so the verbs reach it
        region.lock = crate::multitrack::Lock::OPEN;
        region.reverse = false;
        region.snap = Second(0.0);
        let point = |at: f64, value: f64| crate::Point {
            at: Second(at),
            value,
            data: crate::Opaque::none(),
        };
        region.automation[0].points = vec![point(0.0, 0.0), point(1.0, 1.0)];
        track.take_lanes[0].regions.push(region);
        let mut multitrack = Multitrack::default();
        multitrack.tracks.push(track);
        multitrack
    }

    fn after(intent: MultitrackIntent) -> Multitrack {
        let mut multitrack = holding();
        apply(
            &mut multitrack,
            &intent,
            &Against::unstated(),
            &Rules::none(),
        );
        multitrack
    }

    /// **A left trim moves the curves with the material, and pulling the
    /// edge back shows them again**: the points behind the edge are kept.
    #[test]
    fn a_trim_keeps_a_region_s_curves_past_its_edge() {
        let trim = |position: f64, length: f64| MultitrackIntent::TrimRegion {
            region: NodeId(10),
            position: Second(position),
            length: Second(length),
            content: None,
        };
        let trimmed = after(trim(1.5, 1.5));
        let points = &trimmed.tracks[0].take_lanes[0].regions[0].automation[0].points;
        assert_eq!(points[0].at, Second(-0.5), "the hidden point is kept");
        assert_eq!(
            points[1].at,
            Second(0.5),
            "the point stays over its material"
        );
        let mut back = trimmed.clone();
        apply(
            &mut back,
            &trim(1.0, 2.0),
            &Against::unstated(),
            &Rules::none(),
        );
        assert_eq!(
            back.tracks,
            holding().tracks,
            "pulled back, it is as it was"
        );
    }

    /// **A stretch scales the region's curves in time**, with its fades
    /// and its snap point, and keeps its pitch: the third rule decided with
    /// the user.
    #[test]
    fn a_stretch_scales_a_region_s_curves_and_keeps_its_pitch() {
        let mut multitrack = holding();
        multitrack.tracks[0].take_lanes[0].regions[0].snap = Second(0.5);
        let edits = crate::multitrack::regions::stretch(
            &multitrack,
            &[NodeId(10)],
            2.0,
            &Default::default(),
        )
        .unwrap();
        for edit in &edits {
            apply(&mut multitrack, edit, &Against::unstated(), &Rules::none());
        }
        let region = &multitrack.tracks[0].take_lanes[0].regions[0];
        let before = every_field();
        assert_eq!(region.length, Second(before.length.get() * 2.0));
        let at: Vec<f64> = region.automation[0]
            .points
            .iter()
            .map(|p| p.at.get())
            .collect();
        assert_eq!(at, vec![0.0, 2.0], "the points twice as far from the start");
        assert_eq!(region.snap, Second(1.0));
        assert_eq!(
            region.fade_in.as_ref().map(|f| f.length),
            before
                .fade_in
                .as_ref()
                .map(|f| Second(f.length.get() * 2.0))
        );
        assert!(region.keep_pitch);
        let crate::multitrack::Content::Window { playrate, .. } = &region.content else {
            panic!("a window");
        };
        assert_eq!(*playrate, 0.5);
    }

    /// **A split gives both halves the region's level, pan, color, mute and
    /// what a newer writer added; a join keeps the first's.**
    #[test]
    fn a_split_keeps_the_state_on_both_halves_and_a_join_the_first_s() {
        let split = after(MultitrackIntent::SplitRegion {
            region: NodeId(10),
            at: Second(2.0),
            left: NodeId(20),
            right: NodeId(21),
            left_content: None,
            right_content: None,
        });
        let original = every_field();
        for half in &split.tracks[0].take_lanes[0].regions {
            assert_eq!(half.level, original.level);
            assert_eq!(half.pan, original.pan);
            assert_eq!(half.color, original.color);
            assert_eq!(half.muted, original.muted);
            assert_eq!(half.extra, original.extra);
        }
        let mut multitrack = split.clone();
        multitrack.tracks[0].take_lanes[0].regions[1].level = 2.0;
        apply(
            &mut multitrack,
            &MultitrackIntent::JoinRegions {
                regions: vec![NodeId(20), NodeId(21)],
                into: NodeId(30),
                content: None,
                source: None,
            },
            &Against::unstated(),
            &Rules::none(),
        );
        assert_eq!(
            multitrack.tracks[0].take_lanes[0].regions[0].level,
            original.level
        );
    }
}
