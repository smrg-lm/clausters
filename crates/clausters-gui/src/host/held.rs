//! **What a hand holds of a list, held by what it is.**
//!
//! The boxes of a multitrack, the notes of a roll, the points of a curve and
//! the markers of a ruler are lists their owner may state again at any moment,
//! a hand in the middle of them or not: an answer to the gesture before, an
//! edit another window made, a script's. A place in the list says nothing
//! after that, so a gesture keeps the things themselves ([`Hold`]) and looks
//! their place up as it needs it.
//!
//! - **What an owner states is always adopted**, under the hand: a thing held is
//!   drawn where the hand has it, and everything else as stated. One the hand
//!   has not moved yet is as stated too.
//! - **One that is gone ends the gesture**, which says why ([`Hold::lost`]).
//! - **After the release the hand's picture stands until the answer**
//!   ([`Hold::answered`]): a list stated before it is adopted the same way.
//! - **A thing a hand made has no name of its owner's** until a list that has it
//!   is stated; it is found by where it stands, and takes its name from there.
//!
//! What is only marked across a list stated again (a selection, the card open
//! over a marker) is found the same way ([`carried`]).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// **A thing of a list an owner states.**
pub trait Thing: Clone + PartialEq {
    /// What its owner calls it.
    type Name<'a>: Eq + Hash
    where
        Self: 'a;

    /// Its name; `None` for one that has none: a marker, a point, a note a hand
    /// has just made.
    fn name(&self) -> Option<Self::Name<'_>>;

    /// Whether `other` stands where it does, which is what says they are the
    /// same one where no name does.
    fn stands_with(&self, other: &Self) -> bool;

    /// **As its owner states it, put as `hand` has it**: what a gesture changes of
    /// it is the hand's, and the rest the owner's.
    fn put_as(&mut self, hand: &Self);

    /// A thing the hand made put into a list that has none of it.
    fn add(self, list: &mut Vec<Self>) {
        list.push(self);
    }
}

/// **Where each of the things at `held` in `was` is in `now`**, the list stated
/// over it: by name, then by where it stands. `None` for one that is gone; no
/// two are the same one.
pub fn carried<T: Thing>(was: &[T], held: &[usize], now: &[T]) -> Vec<Option<usize>> {
    let things: Vec<(usize, &T)> = held
        .iter()
        .filter_map(|&i| Some((i, was.get(i)?)))
        .collect();
    let mut found = found(&things, now).into_iter();
    held.iter()
        .map(|&i| was.get(i).and_then(|_| found.next().flatten()))
        .collect()
}

/// Where each of `things` is in `now`, each with the place it had before, which
/// is the first one asked.
fn found<T: Thing>(things: &[(usize, &T)], now: &[T]) -> Vec<Option<usize>> {
    if things.is_empty() {
        return Vec::new();
    }
    let names = named(now);
    let mut taken = HashSet::new();
    let mut found: Vec<Option<usize>> = things
        .iter()
        .map(|(_, thing)| {
            let at = *names.get(&thing.name()?)?;
            taken.insert(at).then_some(at)
        })
        .collect();
    for ((seat, thing), at) in things.iter().zip(&mut found) {
        if at.is_none() {
            *at = std::iter::once(*seat)
                .chain(0..now.len())
                .find(|i| *i < now.len() && !taken.contains(i) && thing.stands_with(&now[*i]));
            taken.extend(*at);
        }
    }
    found
}

/// The places of the named things of `list`, by name.
fn named<T: Thing>(list: &[T]) -> HashMap<T::Name<'_>, usize> {
    list.iter()
        .enumerate()
        .rev()
        .filter_map(|(i, thing)| Some((thing.name()?, i)))
        .collect()
}

/// One thing held.
#[derive(Debug, Clone, PartialEq)]
struct Item<T> {
    /// As the gesture found it: what it is measured from.
    from: T,
    /// As its owner last had it, by its last list or by what it was told.
    stated: T,
    /// Whether a hand made it and no list has had it yet.
    made: bool,
    /// As the hand has it; `None` once it took it away.
    hand: Option<T>,
    /// Where it was last seen, asked first and believed only where it is there:
    /// what tells it from one equal to it.
    seat: usize,
}

impl<T: Thing> Item<T> {
    /// Whether `thing` is this one as the hand has it.
    fn is(&self, thing: &T) -> bool {
        let Some(hand) = &self.hand else {
            return false;
        };
        match hand.name() {
            Some(name) => thing.name() == Some(name),
            None => thing == hand,
        }
    }
}

/// **The things one gesture holds**, and the ones the gestures before it left,
/// which stand as the hand left them until they are answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Hold<T> {
    items: Vec<Item<T>>,
    left: Vec<Item<T>>,
    lost: bool,
}

impl<T> Default for Hold<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            left: Vec::new(),
            lost: false,
        }
    }
}

impl<T: Thing> Hold<T> {
    /// **A gesture takes the things at `places` of `list`**, in that order.
    pub fn take(&mut self, list: &[T], places: &[usize]) {
        self.items.clear();
        self.lost = false;
        for &at in places {
            self.hold(list, at);
        }
    }

    /// The gesture takes the thing at `at` of `list` too, once.
    pub fn also(&mut self, list: &[T], at: usize) {
        if !self.items.iter().any(|item| item.seat == at) {
            self.hold(list, at);
        }
    }

    fn hold(&mut self, list: &[T], at: usize) {
        let Some(thing) = list.get(at) else {
            return;
        };
        // one the gesture before left is as its owner last had it still
        let left = self
            .left
            .iter()
            .position(|item| item.seat == at && item.is(thing))
            .map(|i| self.left.remove(i));
        let (stated, made) = match left {
            Some(left) => (left.stated, left.made),
            None => (thing.clone(), false),
        };
        self.items.push(Item {
            from: thing.clone(),
            stated,
            made,
            hand: Some(thing.clone()),
            seat: at,
        });
    }

    /// The gesture made the thing at `at` of `list`, which no list its owner
    /// stated has yet.
    pub fn make(&mut self, list: &[T], at: usize) {
        self.hold(list, at);
        if let Some(item) = self.items.last_mut() {
            item.made = true;
        }
    }

    /// The gesture took `thing` away.
    pub fn took_away(&mut self, thing: T) {
        self.items.push(Item {
            from: thing.clone(),
            stated: thing,
            made: false,
            hand: None,
            seat: usize::MAX,
        });
    }

    /// **What was held is told to its owner as the hand has it**: a thing it
    /// moves no further is no edit more.
    pub fn told(&mut self) {
        for item in &mut self.items {
            if let Some(hand) = &item.hand {
                item.stated = hand.clone();
            }
        }
    }

    /// Whether a gesture holds anything.
    pub fn is_held(&self) -> bool {
        !self.items.is_empty()
    }

    /// Whether the hand has anything other than its owner does.
    pub fn moved(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.hand.as_ref() != Some(&item.stated))
    }

    /// Whether the hand made something it holds, which no list has had yet.
    pub fn made(&self) -> bool {
        self.items.iter().any(|item| item.made)
    }

    /// **Where the things held are in `list` now**, each with how the gesture
    /// found it, in the order it took them. `None` where it holds nothing, or
    /// something it held is no longer there.
    pub fn at(&self, list: &[T]) -> Option<Vec<(usize, &T)>> {
        if self.lost || self.items.is_empty() {
            return None;
        }
        self.items
            .iter()
            .filter(|item| item.hand.is_some())
            .map(|item| {
                let there = list.get(item.seat).is_some_and(|thing| item.is(thing));
                let place = if there {
                    Some(item.seat)
                } else {
                    list.iter().position(|thing| item.is(thing))
                };
                place.map(|i| (i, &item.from))
            })
            .collect()
    }

    /// **The things held are as `list` has them**, at `places`, the ones
    /// [`Self::at`] gave before a step moved them.
    pub fn follow(&mut self, list: &[T], places: &[usize]) {
        let held = self.items.iter_mut().filter(|item| item.hand.is_some());
        for (item, &at) in held.zip(places) {
            if let Some(thing) = list.get(at) {
                item.hand = Some(thing.clone());
                item.seat = at;
            }
        }
    }

    /// **`list`, just stated by the owner, with what the hand has of it**: see the
    /// module.
    pub fn adopt(&mut self, list: &mut Vec<T>) {
        if self.items.is_empty() && self.left.is_empty() {
            return;
        }
        let mut items = std::mem::take(&mut self.items);
        let held = items.len();
        items.append(&mut self.left);
        let places = {
            let stated: Vec<(usize, &T)> =
                items.iter().map(|item| (item.seat, &item.stated)).collect();
            let mut places = found(&stated, list);
            // one the owner took where the hand has it
            let mut taken: HashSet<usize> = places.iter().copied().flatten().collect();
            for (item, at) in items.iter().zip(&mut places) {
                if at.is_none()
                    && let Some(hand) = &item.hand
                {
                    *at =
                        (0..list.len()).find(|i| !taken.contains(i) && hand.stands_with(&list[*i]));
                    taken.extend(*at);
                }
            }
            places
        };
        let mut away = Vec::new();
        for (item, place) in items.iter_mut().zip(&places) {
            let Some(at) = *place else {
                continue;
            };
            let pushed = list[at].clone();
            match &item.hand {
                None => away.push(at),
                // not moved yet: it is where its owner puts it
                Some(hand) if *hand == item.stated => {
                    item.from = pushed.clone();
                    item.hand = Some(pushed.clone());
                }
                Some(hand) => {
                    list[at].put_as(hand);
                    item.hand = Some(list[at].clone());
                }
            }
            item.made = false;
            item.stated = pushed;
            item.seat = at;
        }
        away.sort_unstable();
        for &at in away.iter().rev() {
            list.remove(at);
        }
        for (n, (mut item, place)) in items.into_iter().zip(places).enumerate() {
            match (place, &item.hand) {
                (Some(_), _) => item.seat -= away.iter().filter(|at| **at < item.seat).count(),
                (None, Some(hand)) if item.made => {
                    item.seat = list.len();
                    hand.clone().add(list);
                }
                (None, hand) => {
                    self.lost |= n < held && hand.is_some();
                    continue;
                }
            }
            if n < held {
                self.items.push(item);
            } else {
                self.left.push(item);
            }
        }
    }

    /// **Whether something the gesture held is gone**, said once: the gesture is
    /// over.
    pub fn lost(&mut self) -> bool {
        let lost = std::mem::take(&mut self.lost);
        if lost {
            self.items.clear();
        }
        lost
    }

    /// **The hand lets go.** What it `told` its owner stands as the hand left it
    /// until it is answered.
    pub fn let_go(&mut self, told: bool) {
        let items = std::mem::take(&mut self.items);
        self.lost = false;
        if told {
            self.left.extend(items);
        }
    }

    /// What `other` holds and left is this one's to keep until it is answered.
    pub fn keep(&mut self, other: Self) {
        self.left.extend(other.left);
        self.left.extend(other.items);
    }

    /// **The owner answered everything it was told**: what it states from here on
    /// is how things are.
    pub fn answered(&mut self) {
        self.left.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thing at a place, named or not.
    #[derive(Debug, Clone, PartialEq)]
    struct Box_ {
        name: u64,
        at: i64,
        ink: i64,
    }

    impl Thing for Box_ {
        type Name<'a> = u64;
        fn name(&self) -> Option<u64> {
            (self.name != 0).then_some(self.name)
        }
        fn stands_with(&self, other: &Self) -> bool {
            self.at == other.at
        }
        fn put_as(&mut self, hand: &Self) {
            self.at = hand.at;
        }
    }

    fn of(name: u64, at: i64, ink: i64) -> Box_ {
        Box_ { name, at, ink }
    }

    /// Moves what is held by `dt` from where the gesture found it.
    fn step(hold: &mut Hold<Box_>, list: &mut [Box_], dt: i64) {
        let at: Vec<(usize, i64)> = hold
            .at(list)
            .expect("held")
            .into_iter()
            .map(|(i, from)| (i, from.at))
            .collect();
        for (i, from) in &at {
            list[*i].at = from + dt;
        }
        hold.follow(list, &at.iter().map(|a| a.0).collect::<Vec<_>>());
    }

    /// **A list stated under a hand**: reordered, with one more and one fewer,
    /// what is held is where the hand has it and the rest as stated.
    #[test]
    fn a_list_stated_under_a_hand_keeps_what_the_hand_holds() {
        let mut list = vec![of(1, 10, 0), of(2, 20, 0), of(3, 30, 0)];
        let mut hold = Hold::default();
        hold.take(&list, &[1]);
        step(&mut hold, &mut list, 5);
        list = vec![of(4, 0, 0), of(3, 33, 0), of(2, 20, 7)];
        hold.adopt(&mut list);
        assert_eq!(list, [of(4, 0, 0), of(3, 33, 0), of(2, 25, 7)]);
        step(&mut hold, &mut list, 6);
        assert_eq!(list[2], of(2, 26, 7), "and goes on from where it began");
        assert!(hold.moved());
    }

    /// One held and not yet moved is where its owner puts it, and the gesture
    /// counts from there.
    #[test]
    fn one_not_moved_yet_is_as_stated() {
        let mut list = vec![of(1, 10, 0)];
        let mut hold = Hold::default();
        hold.take(&list, &[0]);
        list = vec![of(1, 50, 0)];
        hold.adopt(&mut list);
        assert_eq!(list, [of(1, 50, 0)]);
        assert!(!hold.moved());
        step(&mut hold, &mut list, 1);
        assert_eq!(list, [of(1, 51, 0)]);
    }

    /// **One that is gone ends the gesture**, said once.
    #[test]
    fn one_that_is_gone_ends_the_gesture() {
        let mut list = vec![of(1, 10, 0), of(2, 20, 0)];
        let mut hold = Hold::default();
        hold.take(&list, &[0, 1]);
        step(&mut hold, &mut list, 1);
        list = vec![of(2, 20, 0)];
        hold.adopt(&mut list);
        assert!(hold.at(&list).is_none());
        assert!(hold.lost() && !hold.lost());
    }

    /// **One the hand made stays in a list that has none of it**, and takes its
    /// name from the first that does.
    #[test]
    fn one_the_hand_made_takes_its_name_when_it_is_stated() {
        let mut list = vec![of(1, 10, 0), of(0, 15, 0)];
        let mut hold = Hold::default();
        hold.make(&list, 1);
        list = vec![of(1, 11, 0)];
        hold.adopt(&mut list);
        assert_eq!(list, [of(1, 11, 0), of(0, 15, 0)]);
        step(&mut hold, &mut list, 2);
        list = vec![of(9, 15, 3), of(1, 11, 0)];
        hold.adopt(&mut list);
        assert_eq!(list, [of(9, 17, 3), of(1, 11, 0)], "named, and in the hand");
        step(&mut hold, &mut list, 3);
        assert_eq!(list[0], of(9, 18, 3));
    }

    /// **What is let go stands until it is answered**, and what was taken away
    /// stays away.
    #[test]
    fn what_is_let_go_stands_until_the_answer() {
        let before = vec![of(1, 10, 0), of(2, 20, 0)];
        let mut list = before.clone();
        let mut hold = Hold::default();
        hold.take(&list, &[0]);
        step(&mut hold, &mut list, 5);
        hold.took_away(list.remove(1));
        hold.let_go(true);
        // a list stated before the owner read the edit
        list = before.clone();
        hold.adopt(&mut list);
        assert_eq!(list, [of(1, 15, 0)]);
        hold.answered();
        list = before.clone();
        hold.adopt(&mut list);
        assert_eq!(list, before, "what it says after it is how it is");
    }

    /// Things nothing tells apart are each itself.
    #[test]
    fn two_equal_things_are_two() {
        let mut list = vec![of(0, 10, 0), of(0, 10, 0)];
        let mut hold = Hold::default();
        hold.take(&list, &[1]);
        step(&mut hold, &mut list, 5);
        assert_eq!(list, [of(0, 10, 0), of(0, 15, 0)]);
    }

    /// **A selection is found again**: by name, then by place, each once.
    #[test]
    fn what_is_marked_is_found_in_the_list_stated_over_it() {
        let was = [of(1, 10, 0), of(7, 20, 0), of(3, 30, 0)];
        let now = [of(3, 31, 0), of(2, 20, 0), of(1, 20, 0)];
        assert_eq!(
            carried(&was, &[0, 1, 2, 9], &now),
            [Some(2), Some(1), Some(0), None]
        );
    }
}
