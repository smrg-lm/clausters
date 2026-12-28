//! **Sections**: named spans of the timeline, and the chain that plays
//! them in an order.
//!
//! A section ([`Section`]) is a span with a name (an intro, a verse, a
//! chorus): a structure of the timeline, as a marker is, and not of any
//! track. What it is for is rearranging: a section **copied** takes
//! everything it covers with it ([`copy()`]): the regions of every track cut
//! at its edges, in the lane each plays and in every other, so the copy has
//! its alternates to comp from, the curves, the markers inside it, opened as
//! new time where it lands, every lane and the markers after it moved on; a
//! section
//! **deleted with what it covers** closes the gap ([`delete`]).
//!
//! **The chain** ([`Multitrack::chain`]) lists sections by id, in the order
//! they play, a section as many times as it is listed. A transport plays it
//! over the timeline as it is, going from one of its **spans** to the next
//! ([`spans`]). **Flattening it** ([`flatten`]) makes the timeline the chain,
//! each section's contents one after another from the start, as one edit, so
//! a render and a file have it too.
//!
//! The sections and the chain are set whole by `SetSections`; a span edit
//! over every lane (an insert or a delete of time with every track
//! rippling) moves them as it moves the markers.

use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::area::{self, Area, Policies, Ripple};
use super::copy::{self, Landing};
use super::edit::{self, MultitrackIntent};
use super::{Extra, Marker, Multitrack, Span};
use crate::NodeId;
use crate::intent::{Against, Rules};
use crate::timebase::Second;

/// **A section**: a named span of the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// Its identity, which the chain names.
    pub id: NodeId,
    /// What it is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The span it covers.
    pub span: Span,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl Section {
    /// A section over `span`, named `name`.
    pub fn new(id: NodeId, span: Span, name: Option<String>) -> Self {
        Self {
            id,
            name,
            span,
            extra: Extra::new(),
        }
    }
}

/// **The spans the chain plays**, in its order: each section's, two that
/// follow each other on the timeline as one, since nothing is jumped over
/// between them.
pub fn spans(multitrack: &Multitrack) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for id in &multitrack.chain {
        let Some(section) = multitrack.sections.iter().find(|s| s.id == *id) else {
            continue;
        };
        if section.span.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.end == section.span.start => last.end = section.span.end,
            _ => out.push(section.span),
        }
    }
    out
}

/// The multitrack `intents` leave, from `multitrack`.
fn applied(multitrack: &Multitrack, intents: &[MultitrackIntent]) -> Result<Multitrack, String> {
    let mut out = multitrack.clone();
    for intent in intents {
        let done = edit::apply(&mut out, intent, &Against::unstated(), &Rules::none());
        if !done.applied {
            return Err(done.reason.unwrap_or_else(|| "an edit was refused".into()));
        }
    }
    Ok(out)
}

/// **The sections and the chain moved by time opened at `at`**, `by`
/// seconds long: what starts at or after it moves on, and a section across
/// it grows.
pub(super) fn opened(multitrack: &mut Multitrack, at: Second, by: Second) {
    for section in &mut multitrack.sections {
        if section.span.start >= at {
            section.span.start += by;
            section.span.end += by;
        } else if section.span.end > at {
            section.span.end += by;
        }
    }
}

/// **The sections moved by time closed from `start` to `end`**: one inside
/// it goes (and leaves the chain), one after it moves back, and one across
/// an edge loses what was inside.
pub(super) fn closed(multitrack: &mut Multitrack, start: Second, end: Second) {
    let by = end - start;
    let gone: Vec<NodeId> = multitrack
        .sections
        .iter()
        .filter(|s| s.span.start >= start && s.span.end <= end)
        .map(|s| s.id)
        .collect();
    multitrack.sections.retain(|s| !gone.contains(&s.id));
    multitrack.chain.retain(|id| !gone.contains(id));
    let shift = |t: Second| {
        if t >= end {
            t - by
        } else if t > start {
            start
        } else {
            t
        }
    };
    for section in &mut multitrack.sections {
        section.span = Span::new(shift(section.span.start), shift(section.span.end));
    }
}

/// **A copy of section `id` at `to`**, with everything it covers: time as
/// long as it opened at `to` on every lane (the markers and the sections
/// after it moved on), and the regions of every take lane, the curves and
/// the markers of its span written there, with a new section over them
/// named as it is.
///
/// # Errors
/// For a section that is not here, or an edit the multitrack refuses.
pub fn copy(
    multitrack: &Multitrack,
    id: NodeId,
    to: Second,
) -> Result<Vec<MultitrackIntent>, String> {
    let section = multitrack
        .sections
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("no section {}", id.0))?
        .clone();
    let length = section.span.length();
    if length <= Second::ZERO {
        return Err("the section covers no time".into());
    }
    // what it covers, taken before anything moves
    let whole = Area::range(multitrack, section.span, &[]);
    let taken = copy::copy_area(multitrack, &whole, "", &|_| None);
    // the time it lands in, opened on every lane
    let opening = Area::range(multitrack, Span::new(to, to + length), &[]);
    let rippled = Policies {
        ripple: Ripple::All,
        ..Policies::default()
    };
    let mut intents = area::insert(multitrack, &opening, &rippled)?;
    let mut after = applied(multitrack, &intents)?;
    if let Ok(content) = taken {
        let landing = Landing {
            at: to,
            onto: Some(0),
        };
        let pasted = copy::paste(
            &after,
            &content,
            landing,
            "",
            &|_| None,
            &Policies::default(),
        )?;
        after = applied(&after, &pasted.intents)?;
        intents.extend(pasted.intents);
    }
    // **and the lanes the tracks do not play**, each written in its own
    // lane, so the copy has the alternates to comp from
    intents.extend(alternates(multitrack, &mut after, section.span, to)?);
    // the markers inside it, and the section itself, new
    let mut mint = super::ids::fresh(&after);
    let mut next = || {
        let id = NodeId(mint);
        mint += 1;
        id
    };
    let by = to - section.span.start;
    for marker in multitrack
        .markers
        .iter()
        .filter(|m| m.at >= section.span.start && m.at < section.span.end)
    {
        let mut copied = Marker::new(next(), marker.at + by);
        copied.name.clone_from(&marker.name);
        intents.push(MultitrackIntent::SetMarker {
            marker: copied.id,
            at: copied.at,
            name: copied.name,
            color: copied.color,
        });
    }
    let mut sections = after.sections.clone();
    sections.push(Section::new(
        next(),
        Span::new(to, to + length),
        section.name.clone(),
    ));
    sections.sort_by(|a, b| a.span.start.0.total_cmp(&b.span.start.0));
    intents.push(MultitrackIntent::SetSections {
        sections,
        chain: after.chain.clone(),
    });
    Ok(intents)
}

/// **The take lanes the tracks do not play**, over `span` of `multitrack`,
/// written at `to` in the same lanes of `after`, one place of the lanes at a
/// time ([`alternates_at`]). Answers the edits, applied to `after`.
fn alternates(
    multitrack: &Multitrack,
    after: &mut Multitrack,
    span: Span,
    to: Second,
) -> Result<Vec<MultitrackIntent>, String> {
    let lanes = multitrack.tracks.iter().map(|t| t.take_lanes.len()).max();
    let mut out = Vec::new();
    for lane in 0..lanes.unwrap_or(0) {
        let pasted = alternates_at(multitrack, after, lane, span, to)?;
        *after = applied(after, &pasted)?;
        out.extend(pasted);
    }
    Ok(out)
}

/// **The take lanes at place `lane` that their tracks do not play**, over
/// `span` of `multitrack`, written at `to` in the same lanes of `after`:
/// the copy and the paste of the comp, read as though each of those lanes
/// were the one its track plays. The edits name the lanes, so they land in
/// them whichever one plays.
fn alternates_at(
    multitrack: &Multitrack,
    after: &Multitrack,
    lane: usize,
    span: Span,
    to: Second,
) -> Result<Vec<MultitrackIntent>, String> {
    let playing = |m: &Multitrack| -> Multitrack {
        let mut m = m.clone();
        for track in &mut m.tracks {
            if lane < track.take_lanes.len() {
                track.active = lane;
            }
        }
        m
    };
    let rects: Vec<area::Rect> = multitrack
        .tracks
        .iter()
        .filter(|t| t.active != lane && lane < t.take_lanes.len())
        .map(|t| area::Rect {
            track: t.id,
            curve: None,
            start: span.start,
            end: span.end,
        })
        .collect();
    if rects.is_empty() {
        return Ok(Vec::new());
    }
    let Ok(taken) = copy::copy_area(&playing(multitrack), &Area { rects }, "", &|_| None) else {
        return Ok(Vec::new());
    };
    let landing = Landing { at: to, onto: None };
    let pasted = copy::paste(
        &playing(after),
        &taken,
        landing,
        "",
        &|_| None,
        &Policies::default(),
    )?;
    Ok(pasted.intents)
}

/// **Section `id` deleted with everything it covers**: its span taken out
/// of every lane and the gap closed, the markers and the sections after it
/// moved back.
///
/// # Errors
/// For a section that is not here, or an edit the multitrack refuses.
pub fn delete(multitrack: &Multitrack, id: NodeId) -> Result<Vec<MultitrackIntent>, String> {
    let section = multitrack
        .sections
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("no section {}", id.0))?;
    let whole = Area::range(multitrack, section.span, &[]);
    let rippled = Policies {
        ripple: Ripple::All,
        ..Policies::default()
    };
    area::delete(multitrack, &whole, &rippled)
}

/// **The chain made the timeline**: each section it lists, in its order,
/// with everything it covers, one after another from the start; what no
/// section of the chain covers goes. One edit; the sections become the
/// chain's, one per entry, and the chain is cleared, since the timeline is
/// now its order.
///
/// # Errors
/// For an empty chain, one that names a section that is not here, or an
/// edit the multitrack refuses.
pub fn flatten(multitrack: &Multitrack) -> Result<Vec<MultitrackIntent>, String> {
    if multitrack.chain.is_empty() {
        return Err("the chain lists no section".into());
    }
    let listed: Vec<Section> = multitrack
        .chain
        .iter()
        .map(|id| {
            multitrack
                .sections
                .iter()
                .find(|s| s.id == *id)
                .cloned()
                .ok_or_else(|| format!("the chain names no section {}", id.0))
        })
        .collect::<Result<_, _>>()?;
    // every block taken from the multitrack as it is
    let blocks: Vec<_> = listed
        .iter()
        .map(|s| {
            let area = Area::range(multitrack, s.span, &[]);
            copy::copy_area(multitrack, &area, "", &|_| None).ok()
        })
        .collect();
    // the timeline emptied: every lane's regions and every curve's points
    let mut empty = multitrack.clone();
    for track in &mut empty.tracks {
        for lane in &mut track.take_lanes {
            lane.regions.clear();
        }
        for curve in &mut track.automation {
            curve.points.clear();
        }
    }
    empty.markers.clear();
    let mut after = empty.clone();
    let mut at = Second::ZERO;
    let mut pasted_all = Vec::new();
    let mut spans = Vec::new();
    let mut markers = Vec::new();
    for (section, block) in listed.iter().zip(blocks) {
        if let Some(content) = block {
            let landing = Landing { at, onto: Some(0) };
            let pasted = copy::paste(
                &after,
                &content,
                landing,
                "",
                &|_| None,
                &Policies::default(),
            )?;
            after = applied(&after, &pasted.intents)?;
            pasted_all.extend(pasted.intents);
        }
        pasted_all.extend(alternates(multitrack, &mut after, section.span, at)?);
        let by = at - section.span.start;
        markers.extend(
            multitrack
                .markers
                .iter()
                .filter(|m| m.at >= section.span.start && m.at < section.span.end)
                .map(|m| (m.at + by, m.name.clone(), m.color.clone())),
        );
        spans.push((
            Span::new(at, at + section.span.length()),
            section.name.clone(),
        ));
        at += section.span.length();
    }
    // ids past everything the pastes made
    let mut mint = super::ids::fresh(&after);
    let mut next = || {
        let id = NodeId(mint);
        mint += 1;
        id
    };
    let mut out = area::stated(multitrack, &empty);
    out.extend(pasted_all);
    for (at, name, color) in markers {
        out.push(MultitrackIntent::SetMarker {
            marker: next(),
            at,
            name,
            color,
        });
    }
    let sections = spans
        .into_iter()
        .map(|(span, name)| Section::new(next(), span, name))
        .collect();
    out.push(MultitrackIntent::SetSections {
        sections,
        chain: Vec::new(),
    });
    Ok(out)
}

#[cfg(test)]
mod tests;
