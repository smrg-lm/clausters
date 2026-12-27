//! **Where an import lands**: files brought into a multitrack, each a
//! source of its own, placed as regions on its tracks in one edit.
//!
//! The rule is the one every multitrack keeps, so it is the document's and
//! not a window's: every file starts at one instant (the window's mark, a
//! script's `at`); the first goes on the track named, when one is, on its
//! active take lane and on top of what it overlaps there; each further file
//! goes on a new track of its own right below it, so a stack of stems lines
//! up as it was recorded. With no track named every file goes on a new
//! track at the end. A new track is named after what it holds and is as
//! wide as its file.
//!
//! **One intent, whatever it added** ([`MultitrackIntent::SetTracks`]): the
//! tracks, whole, as the import leaves them. One entry of a history, so one
//! undo takes the whole import back; the sources it names are the caller's
//! to have put in its table, since a multitrack names a source and never
//! says where it is.

use super::edit::MultitrackIntent;
use super::{Content, Multitrack, Region, Second, Track, Window};
use crate::{Lifetime, NodeId, SourceId, SourceRef};

/// **One file an import places**: the source it is, how much of it a window
/// reaches and how long its region is on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    /// The source the region windows, already in the caller's table.
    pub source: SourceId,
    /// Where in the source the window starts, in seconds: 0 for a file placed
    /// whole.
    pub start: f64,
    /// **How much of the source the window reaches**, in seconds.
    pub duration: f64,
    /// How long the region is, in seconds of the timeline.
    pub length: Second,
    /// What the region, and a track made for it, is called: the file's
    /// stem, a MIDI track's own name.
    pub name: Option<String>,
    /// How wide a track made for it is, in channels: its file's width.
    /// `None` leaves a new track at its default.
    pub channels: Option<usize>,
}

/// **The tracks as an import of `imported` at `at` leaves them**: the first
/// file on `track` when one is named, every other on a new track below it
/// (or at the end), all starting at `at`. Ids are minted past what the
/// multitrack names.
///
/// Refused, with the reason, for nothing to import and for a `track` the
/// multitrack does not hold.
pub fn place(
    multitrack: &Multitrack,
    at: Second,
    track: Option<NodeId>,
    imported: &[Imported],
) -> Result<MultitrackIntent, &'static str> {
    if imported.is_empty() {
        return Err("there is nothing to import");
    }
    let mut next = super::picture::fresh_id(multitrack);
    let mut mint = || {
        let id = NodeId(next);
        next += 1;
        id
    };
    let at = Second(at.get().max(0.0));
    let region = |id: NodeId, file: &Imported| {
        let window = Window {
            source: SourceRef {
                source: file.source,
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: file.start,
            duration: file.duration,
        };
        let mut region = Region::new(id, at, file.length, Content::window(window));
        region.name = file.name.clone();
        region
    };
    let mut tracks = multitrack.tracks.clone();
    let (mut after, rest) = match track {
        Some(id) => {
            let index = tracks
                .iter()
                .position(|t| t.id == id)
                .ok_or("there is no such track")?;
            let lane = tracks[index]
                .active_take_lane_mut()
                .ok_or("the track plays no take lane")?;
            let mut placed = region(mint(), &imported[0]);
            // on top of whatever it overlaps on the lane it lands on
            let end = at.get() + placed.length.get();
            placed.layer = lane
                .regions
                .iter()
                .filter(|r| r.position.get() < end && r.position.get() + r.length.get() > at.get())
                .map(|r| r.layer + 1)
                .max()
                .unwrap_or(0);
            lane.regions.push(placed);
            lane.regions
                .sort_by(|a, b| a.position.get().total_cmp(&b.position.get()));
            (index + 1, &imported[1..])
        }
        None => (tracks.len(), imported),
    };
    for file in rest {
        let (id, lane) = (mint(), mint());
        let mut made = Track::new(id, lane);
        made.name = file.name.clone();
        if let Some(channels) = file.channels.filter(|c| *c > 0) {
            made.channels = channels;
        }
        if let Some(lane) = made.active_take_lane_mut() {
            lane.regions.push(region(mint(), file));
        }
        tracks.insert(after, made);
        after += 1;
    }
    Ok(MultitrackIntent::SetTracks { tracks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::{Against, Outcome, Rules};
    use crate::multitrack::edit;

    fn apply(multitrack: &mut Multitrack, intent: &MultitrackIntent) -> Outcome<MultitrackIntent> {
        edit::apply(multitrack, intent, &Against::unstated(), &Rules::none())
    }

    fn file(source: u64, seconds: f64, name: &str) -> Imported {
        Imported {
            source: SourceId(source),
            start: 0.0,
            duration: seconds,
            length: Second(seconds),
            name: Some(name.into()),
            channels: Some(1),
        }
    }

    fn one_track() -> Multitrack {
        let mut multitrack = Multitrack::new();
        let mut track = Track::new(NodeId(1), NodeId(2)).named("drums");
        let window = Window {
            source: SourceRef {
                source: SourceId(9),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 4.0,
        };
        track.take_lanes[0].regions.push(Region::new(
            NodeId(3),
            Second(0.0),
            Second(4.0),
            Content::window(window),
        ));
        multitrack.tracks.push(track);
        multitrack
            .tracks
            .push(Track::new(NodeId(4), NodeId(5)).named("bass"));
        multitrack
    }

    /// With no track named every file is a new track at the end, each
    /// named after its file, as wide as it, its region at the mark.
    #[test]
    fn files_with_no_track_named_go_on_new_tracks_at_the_end() {
        let mut multitrack = one_track();
        let intent = place(
            &multitrack,
            Second(2.0),
            None,
            &[file(10, 3.0, "a"), file(11, 5.0, "b")],
        )
        .unwrap();
        assert!(apply(&mut multitrack, &intent).applied);
        let names: Vec<_> = multitrack
            .tracks
            .iter()
            .map(|t| t.name.clone().unwrap())
            .collect();
        assert_eq!(names, ["drums", "bass", "a", "b"]);
        let b = &multitrack.tracks[3];
        assert_eq!(b.channels, 1);
        let region = &b.take_lanes[0].regions[0];
        assert_eq!((region.position, region.length), (Second(2.0), Second(5.0)));
        assert_eq!(region.content.source(), Some(SourceId(11)));
        assert_eq!(region.name.as_deref(), Some("b"));
    }

    /// The first file lands on the track named, over what it overlaps there;
    /// the others go on new tracks right below it, not at the end.
    #[test]
    fn the_first_file_lands_on_the_track_named_and_the_rest_below_it() {
        let mut multitrack = one_track();
        let intent = place(
            &multitrack,
            Second(1.0),
            Some(NodeId(1)),
            &[file(10, 3.0, "a"), file(11, 5.0, "b")],
        )
        .unwrap();
        assert!(apply(&mut multitrack, &intent).applied);
        let names: Vec<_> = multitrack
            .tracks
            .iter()
            .map(|t| t.name.clone().unwrap())
            .collect();
        assert_eq!(names, ["drums", "b", "bass"]);
        let lane = &multitrack.tracks[0].take_lanes[0];
        assert_eq!(lane.regions.len(), 2);
        let landed = lane
            .regions
            .iter()
            .find(|r| r.content.source() == Some(SourceId(10)))
            .unwrap();
        assert_eq!(landed.layer, 1, "on top of the region it overlaps");
        // the track it landed on keeps its width
        assert_eq!(multitrack.tracks[0].channels, 2);
    }

    /// Ids are minted past everything the multitrack names, and the intent
    /// is one: what an undo takes back whole.
    #[test]
    fn an_import_is_one_intent_with_fresh_ids() {
        let multitrack = one_track();
        let MultitrackIntent::SetTracks { tracks } =
            place(&multitrack, Second(0.0), None, &[file(10, 1.0, "a")]).unwrap()
        else {
            panic!("an import states the tracks whole");
        };
        let made = &tracks[2];
        assert!(made.id.0 > 5 && made.take_lanes[0].id.0 > 5);
        assert!(made.take_lanes[0].regions[0].id.0 > 5);
    }

    #[test]
    fn nothing_to_import_and_an_unknown_track_are_refused() {
        let multitrack = one_track();
        assert!(place(&multitrack, Second(0.0), None, &[]).is_err());
        assert!(
            place(
                &multitrack,
                Second(0.0),
                Some(NodeId(77)),
                &[file(10, 1.0, "a")]
            )
            .is_err()
        );
    }
}
