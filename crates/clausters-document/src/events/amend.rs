//! **What an edit changed of a sequence**, named: the events and the curves
//! that stand otherwise, those that went, and the sections beside them that
//! say something else.
//!
//! An [`Amendment`] is what every edit comes to ([`super::Change`]) and what
//! puts it back, so both halves of a history's entry hold the note that moved
//! and not the sequence it moved in. It says what the sequence **is**, never
//! what to do to it: applied twice it is applied once, and applied over what
//! the edit left it leaves exactly what the edit found, the order of the notes
//! that start together included.
//!
//! It is also what an edit is read by: the notes it names are the ones a window
//! draws again and a player places again.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use clausters_core::timing::tempomap::TempoMap;

use super::{Event, EventSequence, EventsIntent, MidiSpec, Part};
use crate::multitrack::{Automation, Extra};
use crate::timebase::Beat;

/// Something of a list as it is now, and where in it it stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Standing<T> {
    /// Its index in the list, once everything the amendment names is in place.
    pub index: usize,
    /// What it is.
    pub is: T,
}

/// **What changed of one list** whose things have ids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>"))]
pub struct Listed<T> {
    /// What the list holds no more, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<u64>,
    /// What stands otherwise, by its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standing: Vec<Standing<T>>,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Self {
            gone: Vec::new(),
            standing: Vec::new(),
        }
    }
}

/// What a list holds under an id of its own.
pub trait Identified: Clone + PartialEq {
    /// The id, 0 for one it has not been given.
    fn id(&self) -> u64;
}

impl Identified for Event {
    fn id(&self) -> u64 {
        self.id
    }
}

impl Identified for Automation<Beat> {
    fn id(&self) -> u64 {
        self.id.0
    }
}

impl<T: Identified> Listed<T> {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.gone.is_empty() && self.standing.is_empty()
    }

    /// Every id it names.
    pub fn named(&self) -> impl Iterator<Item = u64> + '_ {
        let standing = self.standing.iter().map(|s| s.is.id());
        self.gone.iter().copied().chain(standing)
    }

    /// **`list` as this says it is**, answering what puts it back.
    fn onto(self, list: &mut Vec<T>) -> Self {
        // what stands where it stood is written over, and no other moves
        let in_place = self.gone.is_empty()
            && self
                .standing
                .iter()
                .all(|s| list.get(s.index).is_some_and(|held| held.id() == s.is.id()));
        if in_place {
            let standing = self
                .standing
                .into_iter()
                .map(|Standing { index, is }| Standing {
                    index,
                    is: std::mem::replace(&mut list[index], is),
                })
                .collect();
            return Self {
                gone: Vec::new(),
                standing,
            };
        }
        let named: HashSet<u64> = self.named().collect();
        let mut back = Self::default();
        let mut kept = Vec::with_capacity(list.len() + self.standing.len());
        for (index, is) in std::mem::take(list).into_iter().enumerate() {
            if named.contains(&is.id()) {
                back.standing.push(Standing { index, is });
            } else {
                kept.push(is);
            }
        }
        let was: HashSet<u64> = back.standing.iter().map(|s| s.is.id()).collect();
        let mut standing = self.standing;
        standing.sort_by_key(|s| s.index);
        back.gone = standing
            .iter()
            .map(|s| s.is.id())
            .filter(|id| !was.contains(id))
            .collect();
        let mut standing = standing.into_iter().peekable();
        for is in kept {
            while let Some(next) = standing.next_if(|s| s.index <= list.len()) {
                list.push(next.is);
            }
            list.push(is);
        }
        // one past the end of what is here stands at the end
        list.extend(standing.map(|s| s.is));
        back
    }

    /// **What tells `before` from `after`**, and the way back; `None` where
    /// the ids cannot say it, one missing or said twice.
    fn between(before: &[T], after: &[T]) -> Option<(Self, Self)> {
        // a list differs in a stretch of it, which is all that is looked at
        let head = before.iter().zip(after).take_while(|(a, b)| a == b).count();
        let tail = before[head..]
            .iter()
            .rev()
            .zip(after[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (was, is) = (
            &before[head..before.len() - tail],
            &after[head..after.len() - tail],
        );
        let by_id = |list: &[T]| -> Option<BTreeMap<u64, usize>> {
            let ids: BTreeMap<u64, usize> =
                list.iter().enumerate().map(|(i, t)| (t.id(), i)).collect();
            (ids.len() == list.len() && !ids.contains_key(&0)).then_some(ids)
        };
        let (was_at, is_at) = (by_id(was)?, by_id(is)?);
        let same = |id: &u64| match (was_at.get(id), is_at.get(id)) {
            (Some(a), Some(b)) => was[*a] == is[*b],
            _ => false,
        };
        // what is the same in both is named only where it changed places
        // with another that is
        let unmoved = |list: &[T]| -> Vec<u64> { list.iter().map(T::id).filter(same).collect() };
        let passed: BTreeSet<u64> = unmoved(was)
            .into_iter()
            .zip(unmoved(is))
            .filter(|(a, b)| a != b)
            .flat_map(|(a, b)| [a, b])
            .collect();
        let half = |list: &[T], other: &BTreeMap<u64, usize>, others: &[T]| Self {
            gone: others
                .iter()
                .map(T::id)
                .filter(|id| !other.contains_key(id))
                .collect(),
            standing: list
                .iter()
                .enumerate()
                .filter(|(_, t)| !same(&t.id()) || passed.contains(&t.id()))
                .map(|(i, t)| Standing {
                    index: head + i,
                    is: t.clone(),
                })
                .collect(),
        };
        Some((half(is, &is_at, was), half(was, &was_at, is)))
    }
}

/// A field that says `null` where it says a section is none, and is left out
/// where it says nothing of it.
fn said<'de, D, T>(from: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(from).map(Some)
}

/// **The parts of a sequence an edit changed, as they are now** (see the
/// module). What it leaves out is as it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Amendment {
    /// The events.
    #[serde(default, skip_serializing_if = "Listed::is_empty")]
    pub events: Listed<Event>,
    /// The sequence's curves.
    #[serde(default, skip_serializing_if = "Listed::is_empty")]
    pub automation: Listed<Automation<Beat>>,
    /// Whether it is written as a page ([`EventSequence::page`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<bool>,
    /// The tempo map, `null` for none.
    #[serde(
        default,
        deserialize_with = "said",
        skip_serializing_if = "Option::is_none"
    )]
    pub tempo_map: Option<Option<TempoMap>>,
    /// The MIDI specification, `null` for none.
    #[serde(
        default,
        deserialize_with = "said",
        skip_serializing_if = "Option::is_none"
    )]
    pub midi: Option<Option<MidiSpec>>,
    /// The parts, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<Part>>,
    /// The markers, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers: Option<Vec<crate::marker::Marker<Beat>>>,
    /// **The parts of the `notation` section**, by their names: a join writes
    /// its slurs and leaves the items, as many as the notes, as they are.
    /// `null` for one it has no more.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub notation: Map<String, Value>,
    /// The `notation` section whole, `null` for none, where its parts cannot
    /// say what changed.
    #[serde(
        default,
        deserialize_with = "said",
        skip_serializing_if = "Option::is_none"
    )]
    pub section: Option<Option<Value>>,
    /// The fields a newer writer wrote, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Extra>,
}

impl Amendment {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.automation.is_empty() && self.is_of_lists()
    }

    /// Whether it says nothing but of the events and the curves.
    fn is_of_lists(&self) -> bool {
        self.page.is_none()
            && self.tempo_map.is_none()
            && self.midi.is_none()
            && self.parts.is_none()
            && self.markers.is_none()
            && self.notation.is_empty()
            && self.section.is_none()
            && self.extra.is_none()
    }

    /// One event that stands at `index` as `is`.
    pub(super) fn of_event(index: usize, is: Event) -> Self {
        Self {
            events: Listed {
                gone: Vec::new(),
                standing: vec![Standing { index, is }],
            },
            ..Self::default()
        }
    }

    /// **What tells `before` from `after` beside their events**, and the way
    /// back; `None` where the curves' ids cannot say it.
    fn beside(before: &EventSequence, after: &EventSequence) -> Option<(Self, Self)> {
        let (automation, automation_back) = Listed::between(&before.automation, &after.automation)?;
        let half = |automation, from: &EventSequence, to: &EventSequence| Self {
            automation,
            page: (from.page != to.page).then_some(to.page),
            tempo_map: (from.tempo_map != to.tempo_map).then(|| to.tempo_map.clone()),
            midi: (from.midi != to.midi).then_some(to.midi),
            parts: (from.parts != to.parts).then(|| to.parts.clone()),
            markers: (from.markers != to.markers).then(|| to.markers.clone()),
            extra: (from.extra != to.extra).then(|| to.extra.clone()),
            ..Self::default()
        };
        let mut forward = half(automation, before, after);
        let mut backward = half(automation_back, after, before);
        if before.notation != after.notation {
            match (parted(&before.notation), parted(&after.notation)) {
                (Some(was), Some(is)) => {
                    forward.notation = parts_moved(was, is);
                    backward.notation = parts_moved(is, was);
                }
                _ => {
                    forward.section = Some(after.notation.clone());
                    backward.section = Some(before.notation.clone());
                }
            }
        }
        Some((forward, backward))
    }
}

/// **The section's parts**, empty for a sequence with none; `None` where it is
/// not an object, is an empty one or holds a `null`, which its parts cannot say.
fn parted(section: &Option<Value>) -> Option<&Map<String, Value>> {
    static NONE: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);
    match section {
        None => Some(&NONE),
        Some(Value::Object(map)) if !map.is_empty() && !map.values().any(Value::is_null) => {
            Some(map)
        }
        Some(_) => None,
    }
}

/// The parts of `to` that `from` does not say so, `null` for one it has not.
fn parts_moved(from: &Map<String, Value>, to: &Map<String, Value>) -> Map<String, Value> {
    let gone = from.keys().filter(|key| !to.contains_key(*key));
    let gone = gone.map(|key| (key.clone(), Value::Null));
    to.iter()
        .filter(|(key, value)| from.get(*key) != Some(value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .chain(gone)
        .collect()
}

/// **What tells `before` from `after`**, as the edit that makes one of the
/// other and the edit that puts it back.
pub fn between(before: &EventSequence, after: &EventSequence) -> (EventsIntent, EventsIntent) {
    let events = Listed::between(&before.events, &after.events);
    match events.zip(Amendment::beside(before, after)) {
        Some(((events, events_back), (forward, backward))) => (
            EventsIntent::amend(Amendment { events, ..forward }),
            EventsIntent::amend(Amendment {
                events: events_back,
                ..backward
            }),
        ),
        None => (after.state(), before.state()),
    }
}

impl EventsIntent {
    /// The edit that makes `amendment` of a sequence.
    pub fn amend(amendment: Amendment) -> Self {
        Self::Amend(Box::new(amendment))
    }

    /// Whether it is known to change nothing of any sequence.
    pub fn changes_nothing(&self) -> bool {
        matches!(self, Self::Amend(amendment) if amendment.is_empty())
    }
}

impl EventSequence {
    /// The sequence with no events: everything an edit that names none may
    /// change.
    pub(super) fn beside_events(&mut self) -> Self {
        let events = std::mem::take(&mut self.events);
        let beside = self.clone();
        self.events = events;
        beside
    }

    /// What tells this sequence from `before`, the one
    /// [`beside_events`](Self::beside_events) answered, whose events are the
    /// same.
    pub(super) fn moved_beside(&self, before: &Self) -> Option<(Amendment, Amendment)> {
        Amendment::beside(before, self)
    }

    /// **What `amendment` says, applied**: the sequence as it says it is, and
    /// the amendment that puts it back.
    pub(super) fn amended(&mut self, amendment: Amendment) -> Amendment {
        // an id it brings back is free, since the counter only climbs; one of
        // another hand's is checked against what is here
        let brought: u64 = amendment
            .events
            .named()
            .chain(amendment.automation.named())
            .chain(
                amendment
                    .events
                    .standing
                    .iter()
                    .flat_map(|s| s.is.automation.iter().map(|c| c.id.0)),
            )
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(brought);
        let mut back = Amendment {
            events: amendment.events.onto(&mut self.events),
            automation: amendment.automation.onto(&mut self.automation),
            ..Amendment::default()
        };
        if let Some(page) = amendment.page {
            back.page = Some(std::mem::replace(&mut self.page, page));
        }
        if let Some(map) = amendment.tempo_map {
            back.tempo_map = Some(std::mem::replace(&mut self.tempo_map, map));
        }
        if let Some(spec) = amendment.midi {
            back.midi = Some(std::mem::replace(&mut self.midi, spec));
        }
        if let Some(parts) = amendment.parts {
            back.parts = Some(std::mem::replace(&mut self.parts, parts));
        }
        if let Some(markers) = amendment.markers {
            back.markers = Some(std::mem::replace(&mut self.markers, markers));
        }
        if let Some(extra) = amendment.extra {
            back.extra = Some(std::mem::replace(&mut self.extra, extra));
        }
        if let Some(section) = amendment.section {
            back.section = Some(std::mem::replace(&mut self.notation, section));
        } else if !amendment.notation.is_empty() {
            if parted(&self.notation).is_none() {
                back.section = Some(self.notation.clone());
            }
            let mut section = match self.notation.take() {
                Some(Value::Object(map)) => map,
                _ => Map::new(),
            };
            for (key, value) in amendment.notation {
                let was = if value.is_null() {
                    section.remove(&key)
                } else {
                    section.insert(key.clone(), value)
                };
                if back.section.is_none() {
                    back.notation.insert(key, was.unwrap_or(Value::Null));
                }
            }
            self.notation = (!section.is_empty()).then_some(Value::Object(section));
        }
        back
    }

    /// **Where the events `written` go and those `without` leave**, as an
    /// amendment: one whose beat is the one it had stays where it stands, and
    /// one that moved, or is new, goes after every event at its beat. Every one
    /// of `written` has its id.
    pub(super) fn placing(&self, written: Vec<Event>, without: &[u64]) -> Amendment {
        let few = written.len() + without.len() <= 8;
        let index: std::collections::HashMap<u64, usize> = if few {
            let named = written.iter().map(|e| e.id).chain(without.iter().copied());
            named.filter_map(|id| Some((id, self.index(id)?))).collect()
        } else {
            self.events
                .iter()
                .enumerate()
                .map(|(i, e)| (e.id, i))
                .collect()
        };
        let mut gone: Vec<u64> = without
            .iter()
            .copied()
            .filter(|id| index.contains_key(id))
            .collect();
        gone.sort_unstable();
        gone.dedup();
        let (mut stays, mut moves) = (Vec::new(), Vec::new());
        for event in written {
            match index.get(&event.id).map(|i| (*i, &self.events[*i])) {
                Some((_, held)) if *held == event => {}
                Some((i, held)) if held.at == event.at => stays.push((i, event)),
                _ => moves.push(event),
            }
        }
        if moves.is_empty() && gone.is_empty() {
            let mut out = Amendment::default();
            out.events.standing = stays
                .into_iter()
                .map(|(index, is)| Standing { index, is })
                .collect();
            return out;
        }
        moves.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
        // what leaves its place, by index, and the beats of what does not
        let mut left: Vec<usize> = moves
            .iter()
            .map(|e| e.id)
            .chain(gone.iter().copied())
            .filter_map(|id| index.get(&id).copied())
            .collect();
        left.sort_unstable();
        left.dedup();
        let before = |sorted: &[usize], i: usize| sorted.partition_point(|l| *l < i);
        let mut standing: Vec<Standing<Event>> = stays
            .into_iter()
            .map(|(i, is)| {
                let arrive = moves.partition_point(|m| m.at.0 < is.at.0);
                Standing {
                    index: i - before(&left, i) + arrive,
                    is,
                }
            })
            .collect();
        standing.extend(moves.into_iter().enumerate().map(|(k, is)| {
            let upto = self.events.partition_point(|e| e.at.0 <= is.at.0);
            Standing {
                index: upto - before(&left, upto) + k,
                is,
            }
        }));
        standing.sort_by_key(|s| s.index);
        Amendment {
            events: Listed { gone, standing },
            ..Amendment::default()
        }
    }
}

/// **What makes two amendments the same thing done the same way**: that they
/// name the same parts of the sequence. The second then says all of what the
/// first left, so an entry may hold the last one forward and the first one back.
pub(super) fn touched(amendment: &Amendment) -> String {
    let ids = |named: &mut dyn Iterator<Item = u64>| -> String {
        let named: BTreeSet<u64> = named.collect();
        let named: Vec<String> = named.iter().map(u64::to_string).collect();
        named.join(",")
    };
    let sections = [
        ("page", amendment.page.is_some()),
        ("tempo_map", amendment.tempo_map.is_some()),
        ("midi", amendment.midi.is_some()),
        ("parts", amendment.parts.is_some()),
        ("markers", amendment.markers.is_some()),
        ("section", amendment.section.is_some()),
        ("extra", amendment.extra.is_some()),
    ];
    let sections = sections.iter().filter(|(_, on)| *on).map(|(name, _)| *name);
    let notation = amendment.notation.keys().map(String::as_str);
    let names: Vec<&str> = sections.chain(notation).collect();
    format!(
        "{}:{}:{}",
        ids(&mut amendment.events.named()),
        ids(&mut amendment.automation.named()),
        names.join(",")
    )
}
