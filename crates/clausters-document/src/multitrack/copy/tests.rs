use super::*;
use crate::intent::{Against, Rules};
use crate::multitrack::area::{self, Policies};
use crate::multitrack::behaviour;
use crate::multitrack::edit::apply;
use crate::multitrack::{Defaults, Track};

const HERE: &str = "here";

/// Where the regions' one source is: the file a paste into another
/// multitrack finds.
fn located(source: SourceId) -> Option<String> {
    (source == SourceId(1)).then(|| "/takes/one.wav".to_string())
}

/// A multitrack holding no file.
fn holds_none(_: &str) -> Option<SourceId> {
    None
}

/// Two tracks; the first holds a region with every property set (the
/// behaviour table's), the second is empty.
fn multitrack() -> Multitrack {
    let mut first = Track::new(NodeId(1), NodeId(2));
    first.take_lanes[0]
        .regions
        .push(behaviour::tests::every_field());
    let second = Track::new(NodeId(3), NodeId(4));
    let mut multitrack = Multitrack::default();
    multitrack.tracks.extend([first, second]);
    multitrack.defaults = Defaults {
        crossfade: false,
        ..Defaults::default()
    };
    multitrack
}

fn applied(mut multitrack: Multitrack, intents: &[MultitrackIntent]) -> Multitrack {
    for intent in intents {
        apply(
            &mut multitrack,
            intent,
            &Against::unstated(),
            &Rules::none(),
        );
    }
    multitrack
}

/// **A copy and its paste keep every property and give new ids**: the
/// region's and its curves'.
#[test]
fn a_pasted_region_is_the_region_whole_with_new_ids() {
    let multitrack = multitrack();
    let copied = copy(&multitrack, &[NodeId(10)], HERE, &located, false).expect("copied");
    let landing = Landing {
        at: Second(5.0),
        onto: Some(1),
    };
    let intents = paste(
        &multitrack,
        &copied,
        landing,
        HERE,
        &holds_none,
        &Policies::default(),
    )
    .map(|p| p.intents)
    .expect("pasted");
    let after = applied(multitrack.clone(), &intents);
    let pasted = &after.tracks[1].take_lanes[0].regions[0];
    let original = &multitrack.tracks[0].take_lanes[0].regions[0];
    assert_ne!(pasted.id, original.id);
    assert_ne!(pasted.automation[0].id, original.automation[0].id);
    assert_ne!(pasted.automation[0].id, pasted.id);
    assert_eq!(pasted.position, Second(5.0));
    // a copy of a grouped region is in a group of the copies', and a copy
    // is linked to nothing
    assert!(pasted.group.is_some() && pasted.group != original.group);
    assert_eq!(pasted.link, None);
    let mut same = pasted.clone();
    same.id = original.id;
    same.position = original.position;
    same.automation[0].id = original.automation[0].id;
    same.group = original.group;
    same.link = original.link;
    assert_eq!(&same, original, "every property travels");
}

/// **A block keeps its shape**: its times from the earliest region and its
/// tracks from the topmost; with no track chosen it lands where it came from.
#[test]
fn a_block_keeps_its_shape_and_lands_where_it_came_from() {
    let mut multitrack = multitrack();
    let mut later = behaviour::tests::every_field();
    later.id = NodeId(20);
    later.automation.clear();
    later.position = Second(4.0);
    multitrack.tracks[1].take_lanes[0].regions.push(later);
    let copied = copy(
        &multitrack,
        &[NodeId(20), NodeId(10)],
        HERE,
        &located,
        false,
    )
    .expect("copied");
    let Content::Regions { rows, from, .. } = &copied else {
        panic!("a copy of regions");
    };
    assert_eq!(*from, 0);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].regions[0].position, Second(3.0));
    let landing = Landing {
        at: Second(10.0),
        onto: None,
    };
    let after = applied(
        multitrack.clone(),
        &paste(
            &multitrack,
            &copied,
            landing,
            HERE,
            &holds_none,
            &Policies::default(),
        )
        .map(|p| p.intents)
        .expect("pasted"),
    );
    assert_eq!(
        after.tracks[0].take_lanes[0].regions[1].position,
        Second(10.0)
    );
    assert_eq!(
        after.tracks[1].take_lanes[0].regions[1].position,
        Second(13.0)
    );
}

/// **A block that does not fit, or that reads another multitrack's sources,
/// is refused**, and says why.
#[test]
fn a_paste_that_cannot_be_made_is_refused_with_its_reason() {
    let multitrack = multitrack();
    let copied = copy(&multitrack, &[NodeId(10)], HERE, &located, false).expect("copied");
    let landing = Landing {
        at: Second(0.0),
        onto: Some(2),
    };
    let why = paste(
        &multitrack,
        &copied,
        landing,
        HERE,
        &holds_none,
        &Policies::default(),
    )
    .map(|p| p.intents)
    .expect_err("does not fit");
    assert!(why.contains("1 track(s) tall"), "{why}");
    let landing = Landing {
        at: Second(0.0),
        onto: None,
    };
    let why = paste(
        &multitrack,
        &copied,
        landing,
        "elsewhere",
        &holds_none,
        &Policies::default(),
    )
    .map(|p| p.intents)
    .expect_err("another multitrack");
    assert_eq!(
        why,
        "these boxes read /takes/one.wav, which this multitrack does not hold"
    );
}

/// **Into another multitrack a region reads the same file there**: the
/// source is the one its table holds for that file, whatever its id.
#[test]
fn a_paste_into_another_multitrack_reads_the_same_file_there() {
    let multitrack = multitrack();
    let copied = copy(&multitrack, &[NodeId(10)], HERE, &located, false).expect("copied");
    let landing = Landing {
        at: Second(0.0),
        onto: Some(1),
    };
    let holds = |path: &str| (path == "/takes/one.wav").then_some(SourceId(7));
    let intents = paste(
        &multitrack,
        &copied,
        landing,
        "elsewhere",
        &holds,
        &Policies::default(),
    )
    .map(|p| p.intents)
    .expect("pasted");
    let after = applied(multitrack, &intents);
    let pasted = &after.tracks[1].take_lanes[0].regions[0];
    assert_eq!(pasted.content.source(), Some(SourceId(7)));
    assert_eq!(pasted.level, behaviour::tests::every_field().level);
}

/// **A cut takes the regions out of their take lanes**, and nothing else.
#[test]
fn a_cut_states_the_take_lanes_without_the_regions() {
    let mut multitrack = multitrack();
    // a region locked whole is not cut
    assert!(
        area::remove(&multitrack, &[NodeId(10)], &Policies::default())
            .iter()
            .any(|i| crate::multitrack::lock::check(&multitrack, i).is_err())
    );
    multitrack.tracks[0].take_lanes[0].regions[0].lock = crate::multitrack::Lock::OPEN;
    let after = applied(
        multitrack.clone(),
        &area::remove(&multitrack, &[NodeId(10)], &Policies::default()),
    );
    assert!(after.tracks[0].take_lanes[0].regions.is_empty());
    assert_eq!(after.tracks[1], multitrack.tracks[1]);
}
