//! **A dock inside a window** ([`Leaves::Subtrees`]): its leaves are the
//! subtrees of a `dock` container, the first its work and the others its
//! panels, each standing at first on the side of the work it names. What is
//! here is only what such a dock adds to the one dock: how it is built from
//! its children, a panel hidden and shown again where it stood, how it
//! carries its arrangement across a definition of its window, the size a
//! panel asks for the first time it is laid out, and what the window's tree
//! asks of it ([`Docked`]).

use std::any::Any;
use std::collections::{HashMap, HashSet};

use clausters_apps::dock_layout;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use serde_json::{Value, json};

use super::{DividerPlace, Dock, Group, GroupPlace, Leaves, Node, PaneLook, PaneRect, Path, Side};
use crate::host::widget::Length;
use crate::host::widget::docked::Docked;

/// **What a dock inside a window is told of one of its leaves** as its
/// window is built: its key, the name it keeps under, what its bar shows,
/// whether it is shown (`shown`), its kind, the side of the work it stands
/// on at first and how long it would be across that side, in logical
/// pixels: the length it asks for, and for a band the length of what it
/// shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub key: i32,
    pub name: Option<String>,
    pub look: PaneLook,
    pub shown: bool,
    pub kind: Kind,
    pub side: Side,
    pub length: Option<Length>,
    pub content: Option<f32>,
    /// Whether it fills itself with what it shows and does not scroll it.
    pub fills: bool,
    /// Whether it starts folded to its bar (`dock_folded`).
    pub folded: bool,
}

/// **The two kinds of panel**, the same panel otherwise: both have the bar,
/// the tabs and the fold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// It takes its place in the layout, and what stands next to it gives
    /// up the room.
    #[default]
    Beside,
    /// It takes no room: hidden, or shown over the work from an edge, the
    /// work keeping its size under it.
    Band,
}

impl Kind {
    /// The kind a word names: `beside` or `band`.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "beside" => Some(Self::Beside),
            "band" => Some(Self::Band),
            _ => None,
        }
    }
}

/// **A band**: the panels shown over the work from one edge, as tabs of one
/// group, and how long across that edge a hand left it, in device pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Band {
    pub side: Side,
    pub group: Group,
    pub length: Option<u32>,
}

/// The paths of the bands' groups start past every split's parts: a band is
/// no part of the layout.
const BAND: usize = usize::MAX / 2;

/// The band a group's path names, when it names one.
pub(crate) fn band_index(path: &[usize]) -> Option<usize> {
    match path {
        [first] if *first >= BAND => Some(first - BAND),
        _ => None,
    }
}

/// **Where a hidden panel stood**, to stand there again: among the tabs of
/// `with`, before those of `then` that are there, or on a side of `beside`, with the share it had there. `across` is
/// every panel of the part it stood beside, which may be a column of them: it
/// stands beside them all again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stood {
    with: Option<i32>,
    then: Vec<i32>,
    beside: Option<(i32, Side)>,
    across: Vec<i32>,
    share: f32,
}

/// **The panels standing one after another on a side of the work**, those
/// hidden among them, in the order they stand: where a panel shown again goes
/// among the ones there now, whichever were hidden first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    panels: Vec<i32>,
    /// Whether they stand one below another, or else side by side.
    down: bool,
}

/// Where `key` stands among `tabs`: one of the others, and those after it.
fn among(tabs: &[i32], key: i32) -> (Option<i32>, Vec<i32>) {
    let with = tabs.iter().copied().find(|&p| p != key);
    let after = tabs.iter().skip_while(|&&p| p != key).skip(1);
    (with, after.copied().collect())
}

/// The place in `tabs` before the first of `then` there, `None` for the end.
fn place_before(tabs: &[i32], then: &[i32]) -> Option<usize> {
    tabs.iter().position(|p| then.contains(p))
}

/// What a dock inside a window keeps of its leaves beside the layout.
#[derive(Clone, Debug, Default)]
pub(crate) struct Within {
    /// Each leaf's name, where it has one: what the arrangement is carried
    /// by when a window composed again numbers a leaf anew.
    pub names: HashMap<i32, String>,
    /// The side of the work each panel stands on at first.
    pub sides: HashMap<i32, Side>,
    /// How long each panel would be across its side, in logical pixels.
    pub lengths: HashMap<i32, Length>,
    /// The panels not laid out at a size yet: the first time the dock has
    /// one, the split each opened takes the length it asks for.
    pub to_size: HashSet<i32>,
    /// The panels hidden (`shown` off), out of the layout.
    pub hidden: HashSet<i32>,
    /// Where each hidden panel stood.
    pub stood: HashMap<i32, Stood>,
    /// The columns a panel was hidden from.
    pub columns: Vec<Column>,
    /// The panels that are bands ([`Kind::Band`]).
    pub bands_of: HashSet<i32>,
    /// The bands, one per edge that has one.
    pub bands: Vec<Band>,
    /// How long what each band panel shows is across its edge, in logical
    /// pixels: the band's length until a hand sizes it.
    pub contents: HashMap<i32, f32>,
    /// The panels that fill themselves with what they show: such a band
    /// covers half the work at most until a hand sizes it.
    pub fills: HashSet<i32>,
    /// Whether the last open panel of a column folds too
    /// (`dock_fold_last`), the room under the bars left empty.
    pub fold_last: bool,
    /// The panels a hand folded that are open because the one that had their
    /// room was hidden: folded again as soon as another is shown.
    pub to_fold: HashSet<i32>,
}

/// **Part `own` made `share` long**, the difference going to part `with`, or
/// to every other in proportion with none: each keeps a tenth at least.
fn exchange(shares: &mut [f32], own: usize, with: Option<usize>, share: f32) {
    let other = |i: usize| with.map_or(i != own, |w| i == w);
    let theirs: f32 = (0..shares.len())
        .filter(|&i| other(i))
        .map(|i| shares[i])
        .sum();
    let pair = theirs + shares[own];
    if theirs <= 0.0 {
        return;
    }
    let share = share.min(pair * 0.9);
    let scale = (pair - share) / theirs;
    for i in (0..shares.len()).filter(|&i| other(i)) {
        shares[i] *= scale;
    }
    shares[own] = share;
}

impl Within {
    /// Panel `key` was put elsewhere by a hand: it is of no column until one
    /// is seen again.
    pub(crate) fn leave_column(&mut self, key: i32) {
        for column in &mut self.columns {
            column.panels.retain(|&p| p != key);
        }
        self.columns.retain(|c| !c.panels.is_empty());
    }

    /// **`seen`, the panels standing together now, taken into the column any
    /// of them is of**: in the order they stand, each hidden one where it was
    /// among them, and with none that is shown somewhere else.
    fn see_column(&mut self, seen: Column) {
        let of =
            (self.columns.iter()).position(|c| c.panels.iter().any(|p| seen.panels.contains(p)));
        let known = of.map(|at| self.columns.remove(at));
        for &p in &seen.panels {
            self.leave_column(p);
        }
        let down = match &known {
            Some(known) if seen.panels.len() == 1 => known.down,
            _ => seen.down,
        };
        let mut panels = Vec::new();
        let mut now = seen.panels.iter().copied();
        for p in known.map(|c| c.panels).unwrap_or_default() {
            if seen.panels.contains(&p) {
                panels.extend(now.next());
            } else if self.hidden.contains(&p) {
                panels.push(p);
            }
        }
        panels.extend(now);
        self.columns.push(Column { panels, down });
    }

    /// The column panel `key` is of, and its place there.
    fn column_of(&self, key: i32) -> Option<(&Column, usize)> {
        (self.columns.iter()).find_map(|c| Some((c, c.panels.iter().position(|&p| p == key)?)))
    }
}

impl Dock {
    /// **The dock built from its `leaves`**, the first its work: each panel
    /// on the side of the work it names, after the last one there, and out
    /// of the layout when it is not shown.
    pub fn seed(&mut self, leaves: Vec<Leaf>) {
        let Some((work, panels)) = leaves.split_first() else {
            return;
        };
        self.add(work.key);
        self.set_bare(work.key, true);
        self.take_leaf(work);
        for leaf in panels {
            self.take_leaf(leaf);
            if leaf.kind == Kind::Band {
                self.members.push(leaf.key);
                self.put_in_band(leaf.key);
                continue;
            }
            self.add(leaf.key);
            self.put_by_side(leaf.key);
            self.within.to_size.insert(leaf.key);
        }
        self.arrange();
        for leaf in panels.iter().filter(|l| l.folded) {
            if let Some(path) = self.group_path(leaf.key)
                && self.foldable_at(&path)
            {
                self.fold_at(&path, true);
            }
        }
        for leaf in panels.iter().filter(|l| !l.shown) {
            self.hide_leaf(leaf.key);
        }
        self.focus = None;
        self.arrange();
        self.take_dirty();
    }

    /// What the dock keeps of `leaf` beside the layout.
    fn take_leaf(&mut self, leaf: &Leaf) {
        self.describe(leaf.key, leaf.look.clone());
        if let Some(name) = &leaf.name {
            self.within.names.insert(leaf.key, name.clone());
        }
        self.within.sides.insert(leaf.key, leaf.side);
        if let Some(length) = leaf.length {
            self.within.lengths.insert(leaf.key, length);
        }
        if let Some(content) = leaf.content {
            self.within.contents.insert(leaf.key, content);
        }
        if leaf.fills {
            self.within.fills.insert(leaf.key);
        }
        if leaf.kind == Kind::Band {
            self.within.bands_of.insert(leaf.key);
        }
    }

    /// **Puts band panel `key` among the tabs of the band on its edge**, a
    /// band of its own where that edge has none.
    fn put_in_band(&mut self, key: i32) {
        let side = self.within.sides.get(&key).copied().unwrap_or(Side::Bottom);
        match self.within.bands.iter_mut().find(|b| b.side == side) {
            Some(band) => {
                band.group.panes.push(key);
                band.group.active = band.group.panes.len() - 1;
            }
            None => self.within.bands.push(Band {
                side,
                group: Group {
                    panes: vec![key],
                    ..Group::default()
                },
                length: None,
            }),
        }
    }

    /// Takes `key` out of whichever band holds it. Answers whether one did.
    pub(crate) fn drop_from_bands(&mut self, key: i32) -> bool {
        let mut found = false;
        for band in &mut self.within.bands {
            if let Some(at) = band.group.panes.iter().position(|&p| p == key) {
                band.group.panes.remove(at);
                if at < band.group.active || band.group.active >= band.group.panes.len() {
                    band.group.active = band.group.active.saturating_sub(1);
                }
                found = true;
            }
        }
        found
    }

    /// **Whether the last open panel of a column folds too**
    /// (`dock_fold_last`), the room under the bars left empty.
    pub fn set_fold_last(&mut self, fold_last: bool) {
        self.within.fold_last = fold_last;
    }

    /// Whether leaf `key` is a band panel.
    pub fn is_band(&self, key: i32) -> bool {
        self.within.bands_of.contains(&key)
    }

    /// The work: the leaf with no bar.
    fn work(&self) -> Option<i32> {
        self.members.iter().copied().find(|p| self.bare.contains(p))
    }

    /// **Puts panel `key`, already in the layout, on its side of the work**:
    /// after the last panel standing there, across the side from it, or
    /// beside the work when it is the first.
    fn put_by_side(&mut self, key: i32) {
        let side = self.within.sides.get(&key).copied().unwrap_or(Side::Right);
        let Some(work) = self.work() else {
            return;
        };
        let last = self
            .tree
            .panes()
            .into_iter()
            .rev()
            .find(|p| *p != key && *p != work && self.within.sides.get(p) == Some(&side));
        let (of, side) = match last {
            // panels on one side stand one after another across it
            Some(last) if side.row() => (last, Side::Bottom),
            Some(last) => (last, Side::Right),
            None => (work, side),
        };
        if self.tree.split(key, side, of).is_ok() && last.is_some() {
            self.share_alike(key, side);
        }
    }

    /// **The part holding `key`, just put on side `at` of another among the
    /// panels of a side, has the mean of what they have**, each giving in proportion: every panel of a
    /// column made one after another is as long as the others, where halving
    /// the last one's room each time leaves the later ones with none. Not in
    /// a split the work is in, whose panels have their own lengths.
    fn share_alike(&mut self, key: i32, at: Side) {
        let Some((parent, own, None)) = self.part_of(key) else {
            return;
        };
        let Some(mut shares) = self.tree.shares(&parent) else {
            return;
        };
        let of = if at.after() {
            own.checked_sub(1)
        } else {
            Some(own + 1).filter(|&i| i < shares.len())
        };
        let Some(of) = of else {
            return;
        };
        shares[of] += std::mem::take(&mut shares[own]);
        let mean = shares.iter().sum::<f32>() / shares.len() as f32;
        exchange(&mut shares, own, None, mean);
        self.tree.set_shares(&parent, &shares);
    }

    /// **Hides panel `key`**: it leaves the layout, and where it stood is
    /// kept for it to stand there again ([`show_leaf`](Self::show_leaf)).
    /// The work is never hidden. Answers whether it was shown.
    pub fn hide_leaf(&mut self, key: i32) -> bool {
        if self.is_bare(key) || !self.within.hidden.insert(key) {
            return false;
        }
        if self.is_band(key) {
            let tabs = self.band_holding(key).map(|b| b.group.panes.clone());
            let (with, then) = among(&tabs.unwrap_or_default(), key);
            self.within.stood.insert(
                key,
                Stood {
                    with,
                    then,
                    beside: None,
                    across: Vec::new(),
                    share: 1.0,
                },
            );
            self.drop_from_bands(key);
            self.arrange();
            return true;
        }
        if let Some(stood) = self.stood_of(key) {
            self.within.stood.insert(key, stood);
        }
        if let Some(column) = self.standing_with(key) {
            self.within.see_column(column);
        }
        self.give_share(key);
        let folded = self.folded_panels();
        if self.tree.remove(key) {
            let now = self.folded_panels();
            let opened = folded.into_iter().filter(|p| !now.contains(p));
            self.within.to_fold.extend(opened);
            self.arrange();
        }
        true
    }

    /// The panels each folded group shows.
    fn folded_panels(&self) -> Vec<i32> {
        let mut out = Vec::new();
        self.tree.walk(&mut |_, group| {
            if group.folded {
                out.extend(group.shown());
            }
        });
        out
    }

    /// **The panels hiding another opened are folded again**, now that one is
    /// shown that takes their room.
    fn fold_again(&mut self) {
        for pane in std::mem::take(&mut self.within.to_fold) {
            match self.group_path(pane).filter(|_| !self.is_hidden(pane)) {
                Some(path) if self.foldable_at(&path) => {
                    self.fold_at(&path, true);
                }
                _ => {
                    self.within.to_fold.insert(pane);
                }
            }
        }
    }

    /// The band holding `key`.
    fn band_holding(&self, key: i32) -> Option<&Band> {
        self.within
            .bands
            .iter()
            .find(|b| b.group.panes.contains(&key))
    }

    /// Where panel `key` stands in the layout now.
    fn stood_of(&self, key: i32) -> Option<Stood> {
        let path = self.tree.group_of(key)?;
        let group = self.tree.group(&path)?;
        let (with, then) = among(&group.panes, key);
        let alone = Stood {
            with,
            then: then.clone(),
            beside: None,
            across: Vec::new(),
            share: 1.0,
        };
        let Some((&own, parent)) = path.split_last() else {
            return Some(alone);
        };
        let Some(Node::Split { row, parts }) = self.tree.at(parent) else {
            return Some(alone);
        };
        let share = parts.get(own).map_or(0.5, |(s, _)| *s);
        let (before, after) = if *row {
            (Side::Left, Side::Right)
        } else {
            (Side::Top, Side::Bottom)
        };
        let prev = own.checked_sub(1).and_then(|i| parts.get(i));
        let (beside, across) = match (parts.get(own + 1), prev) {
            (Some((_, next)), _) => {
                let panes = next.panes();
                (panes.first().map(|&p| (p, before)), panes)
            }
            (None, Some((_, prev))) => {
                let panes = prev.panes();
                (panes.last().map(|&p| (p, after)), panes)
            }
            _ => (None, Vec::new()),
        };
        Some(Stood {
            with,
            then,
            beside,
            across,
            share,
        })
    }

    /// **The panels standing one after another where `key` is**: every part of
    /// its split, or its own group's where the work is in that split.
    fn standing_with(&self, key: i32) -> Option<Column> {
        let path = self.tree.group_of(key)?;
        let work = self.work();
        let split = path.split_last().and_then(|(_, up)| self.tree.at(up));
        if let Some(Node::Split { row, parts }) = split {
            let panels: Vec<i32> = parts.iter().flat_map(|(_, p)| p.panes()).collect();
            if !panels.iter().any(|&p| Some(p) == work) {
                return Some(Column { panels, down: !row });
            }
        }
        let side = self.within.sides.get(&key).copied().unwrap_or(Side::Right);
        Some(Column {
            panels: self.tree.group(&path)?.panes.clone(),
            down: side.row(),
        })
    }

    /// **The panel shown nearest to `key` in its column**, and the side of it
    /// `key` stands on: the one after it, else the one before it.
    fn next_in_column(&self, key: i32) -> Option<(i32, Side)> {
        let (column, at) = self.within.column_of(key)?;
        let here = |p: &&i32| !self.within.hidden.contains(p) && self.tree.group_of(**p).is_some();
        let (before, after) = if column.down {
            (Side::Top, Side::Bottom)
        } else {
            (Side::Left, Side::Right)
        };
        let next = column.panels[at + 1..].iter().find(here);
        let last = column.panels[..at].iter().rev().find(here);
        next.map(|&p| (p, before)).or(last.map(|&p| (p, after)))
    }

    /// **Shows panel `key` again where it stood**: among the tabs it was
    /// among, or in its column in the order the panels stood there, or beside
    /// what it stood beside, with the share it had; or, when none is there, on
    /// its side of the work. Answers whether it was
    /// hidden.
    pub fn show_leaf(&mut self, key: i32) -> bool {
        if !self.within.hidden.remove(&key) {
            return false;
        }
        let stood = self.within.stood.remove(&key);
        if self.is_band(key) {
            let then = stood.as_ref().map_or(Vec::new(), |s| s.then.clone());
            match stood.and_then(|s| s.with).and_then(|w| {
                let at = self
                    .within
                    .bands
                    .iter()
                    .position(|b| b.group.panes.contains(&w))?;
                Some(at)
            }) {
                Some(at) => {
                    let g = &mut self.within.bands[at].group;
                    let i = place_before(&g.panes, &then).unwrap_or(g.panes.len());
                    g.panes.insert(i, key);
                    g.active = i;
                }
                None => self.put_in_band(key),
            }
            self.arrange();
            return true;
        }
        let here = self.tree.panes();
        // a tab mate hidden too comes back among this one's tabs: hidden one
        // after the other, the last of a group has none left to name
        let mate = stood
            .as_ref()
            .and_then(|s| s.with)
            .filter(|w| self.within.hidden.contains(w));
        // a panel that stood beside the work, on its own side, stands on
        // that side again after the panels standing there now, as it would
        // have been put had they been there when it was hidden; with none
        // there it stands where it stood, as wide as it was
        let side = self.within.sides.get(&key).copied();
        let accompanied = here
            .iter()
            .any(|p| Some(*p) != self.work() && self.within.sides.get(p).copied() == side);
        let next = self.next_in_column(key);
        let stood = match next {
            // the last hidden of the column is the one that stood beside what
            // is there still: the first shown again takes its place
            None => stood
                .filter(|s| s.with.is_some_and(|w| here.contains(&w)) || self.finds(s))
                .or_else(|| self.last_of_column(key)),
            Some(_) => stood,
        };
        let stood = stood.filter(|s| {
            !matches!(s.beside, Some((of, at)) if Some(of) == self.work()
                && s.with.is_none_or(|w| !here.contains(&w))
                && accompanied
                && side == Some(at))
        });
        self.tree.add(key);
        let placed = match stood {
            Some(Stood {
                with: Some(with),
                then,
                ..
            }) if here.contains(&with) => {
                let tabs = self.tree.group_of(with).and_then(|g| self.tree.group(&g));
                let at = tabs.and_then(|g| place_before(&g.panes, &then));
                self.tree.join(key, with, at).is_ok()
            }
            Some(Stood {
                beside: Some((of, side)),
                across,
                share,
                ..
            }) if next.is_none_or(|(p, at)| at == side && self.together(p, of)) => {
                let ok = self.tree.split_across(key, side, &across).is_ok();
                if ok {
                    self.take_share(key, &across, share);
                }
                ok
            }
            _ => match next {
                Some((p, side)) => {
                    let ok = self.tree.split(key, side, p).is_ok();
                    if ok {
                        self.share_alike(key, side);
                    }
                    ok
                }
                None => false,
            },
        };
        if !placed {
            self.put_by_side(key);
        }
        if let Some(mate) = mate {
            let hidden = &self.within.hidden;
            let stood = self.within.stood.entry(mate).or_insert(Stood {
                with: None,
                then: Vec::new(),
                beside: None,
                across: Vec::new(),
                share: 1.0,
            });
            if stood.with.is_none_or(|w| hidden.contains(&w)) {
                stood.with = Some(key);
            }
        }
        self.within.to_fold.remove(&key);
        self.fold_again();
        self.arrange();
        true
    }

    /// Whether what `stood` stood beside is in the layout.
    fn finds(&self, stood: &Stood) -> bool {
        (stood.beside.iter()).any(|(p, _)| self.tree.group_of(*p).is_some())
    }

    /// Whether panels `a` and `b` are tabs of one group.
    fn together(&self, a: i32, b: i32) -> bool {
        self.tree.group_of(a) == self.tree.group_of(b)
    }

    /// Where the last panel hidden of `key`'s column stood, all of them
    /// hidden: beside what is there still.
    fn last_of_column(&self, key: i32) -> Option<Stood> {
        let (column, _) = self.within.column_of(key)?;
        let mut stood = (column.panels.iter()).filter_map(|p| self.within.stood.get(p));
        stood.find(|s| self.finds(s)).cloned()
    }

    /// The split holding `key` alone in a part of it: its path, the part's
    /// place and the part the work is in, where that is another.
    fn part_of(&self, key: i32) -> Option<(super::Path, usize, Option<usize>)> {
        let path = self.tree.group_of(key)?;
        if self.tree.group(&path)?.panes.len() != 1 {
            return None;
        }
        let (&own, parent) = path.split_last()?;
        let work = self
            .work()
            .and_then(|w| self.tree.group_of(w))
            .filter(|w| w.starts_with(parent))
            .and_then(|w| w.get(parent.len()).copied())
            .filter(|&w| w != own);
        Some((parent.to_vec(), own, work))
    }

    /// **The share the part holding `key` alone has, given up** before it
    /// goes: to the work where the work is in the same split, so that the
    /// other panels stay as long as they are, else to the other parts in
    /// proportion. [`take_share`](Self::take_share) takes it back.
    fn give_share(&mut self, key: i32) {
        let Some((parent, own, work)) = self.part_of(key) else {
            return;
        };
        if let Some(mut shares) = self.tree.shares(&parent) {
            exchange(&mut shares, own, work, 0.0);
            self.tree.set_shares(&parent, &shares);
        }
    }

    /// The part holding `key`, just split off the one holding `of`, takes
    /// `share` of its split again, from who [`give_share`](Self::give_share)
    /// gave it to.
    fn take_share(&mut self, key: i32, of: &[i32], share: f32) {
        let (Some((parent, own, work)), Some(from)) = (
            self.part_of(key),
            of.iter().find_map(|&p| self.tree.group_of(p)),
        ) else {
            return;
        };
        let Some(mut shares) = self.tree.shares(&parent) else {
            return;
        };
        // what the split took from the part beside it is that part's
        if let Some(beside) = from
            .starts_with(&parent)
            .then(|| from[parent.len()])
            .filter(|&at| at != own)
        {
            shares[beside] += std::mem::take(&mut shares[own]);
        }
        exchange(&mut shares, own, work, share);
        self.tree.set_shares(&parent, &shares);
    }

    /// **The leaves as the window's tree says they are now**: each shown or
    /// hidden as its `shown` says, and its bar's title. Answers whether the
    /// layout changed.
    pub fn sync(&mut self, leaves: &[(i32, bool, Option<String>)]) -> bool {
        let known: Vec<_> = (leaves.iter())
            .filter(|(key, ..)| self.members.contains(key))
            .collect();
        let shown: Vec<(i32, bool)> = known.iter().map(|(key, shown, _)| (*key, *shown)).collect();
        let changed = self.turn(&shown);
        for (key, _, title) in known {
            if let Some(title) = title {
                self.set_title(*key, title.clone());
            }
        }
        changed
    }

    /// **Each panel shown or hidden as `shown` says**: those that go first,
    /// so that one shown in another's place finds its room free, and no length
    /// is kept of a moment both stood there. Answers whether any changed.
    fn turn(&mut self, shown: &[(i32, bool)]) -> bool {
        let mut changed = false;
        for (key, _) in shown.iter().filter(|(_, shown)| !shown) {
            changed |= self.hide_leaf(*key);
        }
        for (key, _) in shown.iter().filter(|(_, shown)| *shown) {
            changed |= self.show_leaf(*key);
        }
        changed
    }

    /// **This dock's arrangement carried over from `was`**, the dock its
    /// window held before it was composed again: the layout and where the
    /// hand left it, a leaf known by its name or else by its key. A leaf
    /// `was` did not have stands where this one put it; one it had and this
    /// one has not goes; each is shown or hidden as this one says.
    pub fn carry(&mut self, was: &Dock) {
        let now: Vec<i32> = self.members.clone();
        let by_name: HashMap<&str, i32> = self
            .within
            .names
            .iter()
            .map(|(k, n)| (n.as_str(), *k))
            .collect();
        // each leaf of `was` as it is known now
        let to = |old: i32| -> Option<i32> {
            match was.within.names.get(&old) {
                Some(name) => by_name.get(name.as_str()).copied(),
                None => now.contains(&old).then_some(old),
            }
        };
        let renamed = dock_layout::rename(&was.tree.to_json(), &|pane| {
            to(i32::try_from(pane.as_i64()?).ok()?).map(Value::from)
        });
        let Some(tree) = renamed.and_then(|layout| Node::read(&layout, &now).ok()) else {
            return;
        };
        let work = self.work();
        if work.is_none_or(|w| !tree.panes().contains(&w)) {
            return;
        }
        let hidden_now = std::mem::take(&mut self.within.hidden);
        let mut stood = std::mem::take(&mut self.within.stood);
        self.tree = tree;
        // where each panel `was` hid stood
        for &old in &was.within.hidden {
            if let Some(key) = to(old) {
                self.within.hidden.insert(key);
                if let Some(s) = was.within.stood.get(&old) {
                    let with = s.with.and_then(to);
                    let beside = s.beside.and_then(|(p, side)| to(p).map(|p| (p, side)));
                    stood.insert(
                        key,
                        Stood {
                            with,
                            then: s.then.iter().filter_map(|&p| to(p)).collect(),
                            beside,
                            across: s.across.iter().filter_map(|&p| to(p)).collect(),
                            share: s.share,
                        },
                    );
                }
            }
        }
        self.within.stood = stood;
        let fresh = std::mem::take(&mut self.within.columns);
        let named = |c: &Column| Column {
            panels: c.panels.iter().filter_map(|&p| to(p)).collect(),
            down: c.down,
        };
        self.within.columns = was.within.columns.iter().map(named).collect();
        for column in fresh {
            if !column
                .panels
                .iter()
                .any(|&p| self.within.column_of(p).is_some())
            {
                self.within.columns.push(column);
            }
        }
        self.within.to_size = was.within.to_size.iter().filter_map(|&p| to(p)).collect();
        self.within.to_fold = was.within.to_fold.iter().filter_map(|&p| to(p)).collect();
        // the bands as a hand left them: their tabs, their fold, their length
        let mut bands: Vec<Band> = was
            .within
            .bands
            .iter()
            .map(|b| {
                let shown = b.group.shown().and_then(to);
                let panes: Vec<i32> = b
                    .group
                    .panes
                    .iter()
                    .filter_map(|&p| to(p))
                    .filter(|p| self.within.bands_of.contains(p))
                    .collect();
                let active = shown
                    .and_then(|s| panes.iter().position(|&p| p == s))
                    .unwrap_or(0);
                Band {
                    side: b.side,
                    group: Group {
                        panes,
                        active,
                        folded: b.group.folded,
                    },
                    length: b.length,
                }
            })
            // an empty one with a length a hand gave keeps it for the panel
            // shown there next
            .filter(|b| !b.group.panes.is_empty() || b.length.is_some())
            .collect();
        std::mem::swap(&mut self.within.bands, &mut bands);
        let banded: Vec<i32> = self
            .within
            .bands
            .iter()
            .flat_map(|b| b.group.panes.clone())
            .collect();
        for p in bands.iter().flat_map(|b| b.group.panes.clone()) {
            if !banded.contains(&p) && !self.within.hidden.contains(&p) {
                self.put_in_band(p);
            }
        }
        // a leaf `was` did not have stands where this one put it
        let known = self.tree.panes();
        let fresh: Vec<i32> = now
            .iter()
            .copied()
            .filter(|p| !known.contains(p) && !self.within.hidden.contains(p) && !self.is_band(*p))
            .collect();
        for p in fresh {
            self.tree.add(p);
            self.put_by_side(p);
            self.within.to_size.insert(p);
        }
        // each shown or hidden as this one says
        let shown: Vec<(i32, bool)> = now.iter().map(|&p| (p, !hidden_now.contains(&p))).collect();
        self.turn(&shown);
        self.origin = was.origin;
        self.size = was.size;
        self.metrics = was.metrics;
        self.arrange();
        self.fit_lengths();
        self.take_dirty();
    }

    /// **The panels' layout by their names**, what is kept of it with the
    /// project: the splits and groups of the panels shown (the work named
    /// `""`, since it has no name), each band with its edge, its tabs, the
    /// one in view, its fold and its length in logical pixels. A hidden
    /// panel is in neither.
    pub fn kept(&self) -> Value {
        let work = self.work();
        let name = |pane: &Value| {
            let key = i32::try_from(pane.as_i64()?).ok()?;
            if Some(key) == work {
                return Some(json!(""));
            }
            self.within.names.get(&key).map(|n| json!(n))
        };
        let scale = self.metrics.ui_scale.max(0.01);
        let bands: Vec<Value> = self
            .within
            .bands
            .iter()
            .filter_map(|b| {
                let tabs: Vec<Value> = b
                    .group
                    .panes
                    .iter()
                    .filter_map(|&p| name(&json!(p)))
                    .collect();
                let active = b.group.shown().and_then(|p| name(&json!(p)));
                let mut band = json!({"side": b.side.word(), "tabs": tabs, "active": active});
                if b.group.folded {
                    band["folded"] = json!(true);
                }
                if let Some(length) = b.length {
                    band["length"] = json!(length as f32 / scale);
                }
                (!tabs_empty(&band) || b.length.is_some()).then_some(band)
            })
            .collect();
        json!({"layout": dock_layout::rename(&self.tree.to_json(), &name), "bands": bands})
    }

    /// **The panels laid out as `kept` says** ([`kept`](Self::kept)), by
    /// their names: where each stood, its group and its tab, folded or not,
    /// its share, and the bands as they were left. A panel `kept` names that
    /// the window does not have is left out; one it does not name takes its
    /// place as a new one does; one hidden now stands where it was kept,
    /// to be shown there. It is the arrangement carried over from the dock
    /// as it was kept, the way a window composed again carries it.
    pub fn lay(&mut self, kept: &Value) {
        let work = self.work();
        let by_name: HashMap<&str, i32> = self
            .within
            .names
            .iter()
            .map(|(k, n)| (n.as_str(), *k))
            .collect();
        let key = |name: &Value| -> Option<i32> {
            match name.as_str()? {
                "" => work,
                name => by_name.get(name).copied(),
            }
        };
        let layout = kept
            .get("layout")
            .and_then(|layout| dock_layout::rename(layout, &|name| key(name).map(Value::from)));
        let Some(tree) = layout.and_then(|l| Node::read(&l, &self.members).ok()) else {
            return;
        };
        let scale = self.metrics.ui_scale.max(0.01);
        let bands = kept
            .get("bands")
            .and_then(Value::as_array)
            .map(|bands| {
                bands
                    .iter()
                    .filter_map(|b| {
                        let panes: Vec<i32> = b["tabs"]
                            .as_array()?
                            .iter()
                            .filter_map(key)
                            .filter(|p| self.within.bands_of.contains(p))
                            .collect();
                        let active = key(&b["active"])
                            .and_then(|a| panes.iter().position(|&p| p == a))
                            .unwrap_or(0);
                        let length = b["length"]
                            .as_f64()
                            .map(|l| (l as f32 * scale).round() as u32);
                        (!panes.is_empty() || length.is_some()).then(|| Band {
                            side: b["side"]
                                .as_str()
                                .and_then(Side::named)
                                .unwrap_or(Side::Bottom),
                            group: Group {
                                panes,
                                active,
                                folded: b["folded"].as_bool() == Some(true),
                            },
                            length,
                        })
                    })
                    .collect()
            })
            .unwrap_or_else(|| self.within.bands.clone());
        let mut was = self.clone();
        let mut named = tree.panes();
        named.extend(bands.iter().flat_map(|b: &Band| b.group.panes.clone()));
        // a panel kept has its length, and only a new one asks for one
        was.within.to_size.retain(|p| !named.contains(p));
        // a panel kept stands where it was kept, hidden or not; one hidden
        // that it does not name stays as it is, out of the way of the others
        was.within.hidden.retain(|p| !named.contains(p));
        let hidden = was.within.hidden.clone();
        was.within.stood.retain(|p, _| hidden.contains(p));
        was.tree = tree;
        was.within.bands = bands;
        self.carry(&was);
    }

    /// Whether a panel on the screen is not laid out at a size yet. One that is
    /// hidden waits until it is shown.
    pub(super) fn sizes_owed(&self) -> bool {
        let owed = &self.within.to_size;
        owed.iter().any(|p| !self.within.hidden.contains(p))
    }

    /// **The panels not laid out at a size yet take their length**: the part
    /// of each split that holds one, and not the work, as long across the
    /// split as the longest such panel asks, the other parts sharing the
    /// rest as they did, or the work alone giving the room where it stands in
    /// the split, so that the other panels stay as long as they are. A part
    /// with a panel laid out already keeps the
    /// length it has, a hand's perhaps, and the new one takes it. Outer splits first, since an inner one's length is
    /// what the outer gave it.
    pub(crate) fn fit_lengths(&mut self) {
        if !self.sizes_owed() || self.size.0 == 0 || self.size.1 == 0 {
            return;
        }
        let scale = self.metrics.ui_scale.max(0.01);
        let work: Vec<i32> = self.bare.iter().copied().collect();
        let deepest = self.dividers.iter().map(|d| d.split.len()).max();
        for depth in 0..=deepest.unwrap_or(0) {
            let mut seen: Vec<super::Path> = Vec::new();
            let splits: Vec<super::DividerPlace> = self
                .dividers
                .iter()
                .filter(|d| d.split.len() == depth)
                .filter(|d| {
                    let new = !seen.contains(&d.split);
                    seen.push(d.split.clone());
                    new
                })
                .cloned()
                .collect();
            for d in splits {
                let Some(Node::Split { parts, .. }) = self.tree.at(&d.split) else {
                    continue;
                };
                let total: f32 = d.lengths.iter().sum();
                if total <= 0.0 {
                    continue;
                }
                let wants: Vec<Option<f32>> = parts
                    .iter()
                    .map(|(_, p)| {
                        let panes = p.panes();
                        if panes.iter().any(|q| work.contains(q))
                            || !panes.iter().all(|q| self.within.to_size.contains(q))
                        {
                            return None;
                        }
                        panes
                            .iter()
                            .filter_map(|q| self.within.lengths.get(q))
                            .map(|l| l.px(&self.metrics, scale))
                            .reduce(f32::max)
                            .map(|l| l.min(total * 0.5))
                    })
                    .collect();
                if wants.iter().all(Option::is_none) {
                    continue;
                }
                // what each has is its share, and not how long it is drawn: a
                // folded one is as long as its bar
                let has: Vec<f32> = parts.iter().map(|(s, _)| *s).collect();
                let at_work = parts
                    .iter()
                    .position(|(_, p)| p.panes().iter().any(|q| work.contains(q)));
                let fixed: f32 = wants.iter().flatten().sum::<f32>() / total;
                let room = (1.0 - fixed).max(0.0);
                let given = |i: usize| wants[i].is_none();
                let others: f32 = (0..has.len())
                    .filter(|&i| given(i) && Some(i) != at_work)
                    .map(|i| has[i])
                    .sum();
                let rest = others + at_work.map_or(0.0, |i| has[i]);
                // the work gives the room while it is left a tenth of it
                let gives = at_work.filter(|_| room - others >= 0.1);
                let shares: Vec<f32> = (wants.iter().enumerate())
                    .map(|(i, want)| match want {
                        Some(want) => *want / total,
                        None if gives == Some(i) => room - others,
                        None if gives.is_some() => has[i],
                        None if rest > 0.0 => has[i] * room / rest,
                        None => 0.0,
                    })
                    .collect();
                self.tree.set_shares(&d.split, &shares);
            }
            self.arrange();
        }
        // a hidden one stands nowhere: it takes its length when it is shown
        let hidden = &self.within.hidden;
        self.within.to_size.retain(|p| hidden.contains(p));
    }

    /// **The dock laid out in `area`** with `metrics`, sized as its panels
    /// ask: what a window places its leaves by and draws its chrome with.
    /// Answers whether the layout moved.
    pub(crate) fn fit(&mut self, area: PaneRect, metrics: Metrics) -> bool {
        let mut changed = false;
        if self.metrics != metrics {
            self.metrics = metrics;
            changed = true;
        }
        changed |= self.set_area(area);
        if changed {
            self.arrange();
        }
        if self.sizes_owed() {
            self.fit_lengths();
            changed = true;
        }
        changed
    }

    /// The name leaf `key` keeps under, or its key as text.
    pub fn leaf_name(&self, key: i32) -> String {
        self.within
            .names
            .get(&key)
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    /// Whether panel `key` is hidden.
    pub fn is_hidden(&self, key: i32) -> bool {
        self.within.hidden.contains(&key)
    }
}

/// **The dock's moves over a group, wherever it stands**: in the layout, or
/// a band over the work. For a dock with no band (every dock of the host's)
/// each is the layout's own.
impl Dock {
    /// The path of the group holding leaf `key`.
    pub(crate) fn group_path(&self, key: i32) -> Option<Path> {
        self.tree.group_of(key).or_else(|| {
            self.within
                .bands
                .iter()
                .position(|b| b.group.panes.contains(&key))
                .map(|i| vec![BAND + i])
        })
    }

    /// The group at `path`.
    pub(crate) fn group_at(&self, path: &[usize]) -> Option<&Group> {
        match band_index(path) {
            Some(i) => self.within.bands.get(i).map(|b| &b.group),
            None => self.tree.group(path),
        }
    }

    /// **Whether the group at `path` may fold, or is folded**: a band
    /// always, and with `dock_fold_last` the last open panel of a column
    /// too.
    pub(crate) fn foldable_at(&self, path: &[usize]) -> bool {
        match band_index(path) {
            Some(_) => true,
            None => {
                self.tree.foldable(path) || (self.within.fold_last && self.tree.in_column(path))
            }
        }
    }

    /// Whether the group at `path` shows the fold mark where its panel may
    /// fold: in a column, or a band.
    pub(crate) fn in_column_at(&self, path: &[usize]) -> bool {
        band_index(path).is_some() || self.tree.in_column(path)
    }

    /// **Folds the group at `path`, or opens it.** Answers whether that
    /// changed anything.
    pub(crate) fn fold_at(&mut self, path: &[usize], folded: bool) -> bool {
        let panes = self.group_at(path).map(|g| g.panes.clone());
        for pane in panes.unwrap_or_default() {
            self.within.to_fold.remove(&pane);
        }
        if let Some(i) = band_index(path) {
            return self.within.bands.get_mut(i).is_some_and(|b| {
                let changed = b.group.folded != folded;
                b.group.folded = folded;
                changed
            });
        }
        if folded && self.within.fold_last && self.tree.in_column(path) {
            return self.tree.set_folded(path, true);
        }
        self.tree.fold(path, folded)
    }

    /// The panel called `name`, where it is shown as a tab another stands in
    /// front of.
    pub(crate) fn behind(&self, name: &str) -> Option<i32> {
        let (&key, _) = self.within.names.iter().find(|(_, n)| *n == name)?;
        let group = self.group_at(&self.group_path(key)?)?;
        (!self.is_hidden(key) && group.shown() != Some(key)).then_some(key)
    }

    /// **Shows leaf `key`** in its group. Answers whether that changed what
    /// is shown.
    pub(crate) fn select_leaf(&mut self, key: i32) -> bool {
        if let Some(band) = self
            .within
            .bands
            .iter_mut()
            .find(|b| b.group.panes.contains(&key))
        {
            let at = band.group.panes.iter().position(|&p| p == key).unwrap_or(0);
            let changed = band.group.active != at || band.group.folded;
            band.group.active = at;
            band.group.folded = false;
            return changed;
        }
        self.tree.select(key)
    }

    /// **Puts leaf `key` among the tabs of the group holding `of`**: a band's
    /// among a band's, the layout's among the layout's.
    pub(crate) fn join_leaf(&mut self, key: i32, of: i32, at: Option<usize>) -> Result<(), String> {
        let to = self
            .within
            .bands
            .iter()
            .position(|b| b.group.panes.contains(&of));
        if self.is_band(key) != to.is_some() {
            return Err("a panel moves only among the places of its kind".into());
        }
        let Some(to) = to else {
            return self.tree.join(key, of, at);
        };
        self.drop_from_bands(key);
        let g = &mut self.within.bands[to].group;
        let i = at.unwrap_or(g.panes.len()).min(g.panes.len());
        g.panes.insert(i, key);
        g.active = i;
        self.within
            .bands
            .retain(|b| !b.group.panes.is_empty() || b.length.is_some());
        Ok(())
    }

    /// **The bands measured over the work**: each band's group as tall (or
    /// as wide) as what its tab in view shows, or as a hand left it, never
    /// more than the work, nor than half of it for one that fills itself with
    /// what it shows and no hand has sized; from its edge of the work, its bar
    /// on its inner side; and the divider along that side. A folded band is
    /// its bar.
    pub(crate) fn measure_bands(
        &self,
        groups: &mut Vec<GroupPlace>,
        dividers: &mut Vec<DividerPlace>,
    ) {
        let Some(work) = groups
            .iter()
            .find(|g| g.panes.iter().any(|p| self.bare.contains(p)))
            .map(|g| g.body)
        else {
            return;
        };
        let divider = (self.metrics.divider_w.round() as u32).max(1);
        let strip = self.strip_h();
        let scale = self.metrics.ui_scale.max(0.01);
        for (i, band) in self.within.bands.iter().enumerate() {
            if band.group.panes.is_empty() {
                continue;
            }
            let row = band.side.row();
            let across = if row { work.w } else { work.h };
            // as tall as what the tab in view shows
            let tab = band.group.shown();
            let content = tab
                .and_then(|p| self.within.contents.get(&p))
                .copied()
                .unwrap_or(0.0);
            let most = if tab.is_some_and(|p| self.within.fills.contains(&p)) {
                across / 2
            } else {
                across
            };
            let want = band
                .length
                .unwrap_or_else(|| (strip + (content * scale).round() as u32).min(most));
            let length = if band.group.folded {
                strip
            } else {
                want.max(strip)
            }
            .min(across.saturating_sub(divider));
            let total = length + divider;
            let whole = match band.side {
                Side::Bottom => PaneRect {
                    y: work.y + work.h - total,
                    h: total,
                    ..work
                },
                Side::Top => PaneRect { h: total, ..work },
                Side::Right => PaneRect {
                    x: work.x + work.w - total,
                    w: total,
                    ..work
                },
                Side::Left => PaneRect { w: total, ..work },
            };
            // the divider along its inner side, then the bar, then the body
            let (line, panel) = match band.side {
                Side::Bottom => (
                    clausters_gui_draw::rect::Rect::new(
                        whole.x as f32,
                        whole.y as f32,
                        whole.w as f32,
                        divider as f32,
                    ),
                    PaneRect {
                        y: whole.y + divider,
                        h: length,
                        ..whole
                    },
                ),
                Side::Top => (
                    clausters_gui_draw::rect::Rect::new(
                        whole.x as f32,
                        (whole.y + length) as f32,
                        whole.w as f32,
                        divider as f32,
                    ),
                    PaneRect { h: length, ..whole },
                ),
                Side::Right => (
                    clausters_gui_draw::rect::Rect::new(
                        whole.x as f32,
                        whole.y as f32,
                        divider as f32,
                        whole.h as f32,
                    ),
                    PaneRect {
                        x: whole.x + divider,
                        w: length,
                        ..whole
                    },
                ),
                Side::Left => (
                    clausters_gui_draw::rect::Rect::new(
                        (whole.x + length) as f32,
                        whole.y as f32,
                        divider as f32,
                        whole.h as f32,
                    ),
                    PaneRect { w: length, ..whole },
                ),
            };
            let bar = strip.min(panel.h);
            groups.push(GroupPlace {
                path: vec![BAND + i],
                strip: clausters_gui_draw::rect::Rect::new(
                    panel.x as f32,
                    panel.y as f32,
                    panel.w as f32,
                    bar as f32,
                ),
                body: PaneRect {
                    y: panel.y + bar,
                    h: (panel.h - bar).max(1),
                    ..panel
                },
                whole: panel,
                panes: band.group.panes.clone(),
                active: band.group.active,
                folded: band.group.folded,
            });
            if !band.group.folded {
                let work_len = across.saturating_sub(total) as f32;
                let lengths = match band.side {
                    Side::Bottom | Side::Right => vec![work_len, length as f32],
                    Side::Top | Side::Left => vec![length as f32, work_len],
                };
                dividers.push(DividerPlace {
                    split: vec![BAND + i],
                    before: 0,
                    rect: line,
                    row,
                    lengths,
                });
            }
        }
    }

    /// **A band's inner edge dragged `travel` pixels**: the band is as long
    /// as the hand leaves it, from its bar to the whole work. Answers whether
    /// the divider was a band's.
    pub(crate) fn drag_band(&mut self, place: &DividerPlace, travel: f64) -> bool {
        let Some(i) = band_index(&place.split) else {
            return false;
        };
        let strip = self.strip_h() as f32;
        let total: f32 = place.lengths.iter().sum();
        let Some(band) = self.within.bands.get_mut(i) else {
            return true;
        };
        let (was, grows) = match band.side {
            Side::Bottom | Side::Right => (place.lengths[1], -1.0),
            Side::Top | Side::Left => (place.lengths[0], 1.0),
        };
        let length = (was + grows * travel as f32).clamp(strip, total.max(strip));
        band.length = Some(length.round() as u32);
        self.arrange();
        true
    }

    /// **The panels' shown leaves with what each is clipped to**: a band's
    /// panels last, so they stand over the work, and the work clipped to
    /// what no band covers.
    pub(crate) fn placed_clipped(
        &self,
    ) -> Vec<(i32, PaneRect, Option<clausters_gui_draw::rect::Rect>)> {
        let covered: Vec<PaneRect> = self
            .groups
            .iter()
            .filter(|g| band_index(&g.path).is_some())
            .map(|g| g.whole)
            .chain(
                self.dividers
                    .iter()
                    .filter(|d| band_index(&d.split).is_some())
                    .map(|d| super::within::pane_rect(d.rect)),
            )
            .collect();
        let mut out: Vec<(i32, PaneRect, Option<clausters_gui_draw::rect::Rect>)> = Vec::new();
        let (mut main, mut bands): (Vec<_>, Vec<_>) =
            self.placed().partition(|(p, _)| !self.is_band(*p));
        for (p, r) in main.drain(..) {
            let clip = (self.bare.contains(&p) && !covered.is_empty())
                .then(|| uncovered(r, &covered).rect());
            out.push((p, r, clip));
        }
        for (p, r) in bands.drain(..) {
            out.push((p, r, None));
        }
        out
    }

    /// **Where a band panel `pane` dragged to `(x, y)` would land**: among
    /// the tabs of a band under it; anywhere else, nowhere.
    pub(crate) fn band_landing(
        &self,
        pane: i32,
        group: bool,
        x: f64,
        y: f64,
    ) -> Option<(super::Landing, clausters_gui_draw::rect::Rect)> {
        let source = self.groups.iter().find(|g| g.panes.contains(&pane))?;
        let alone = group || source.panes.len() == 1;
        let target = self
            .groups
            .iter()
            .filter(|g| band_index(&g.path).is_some())
            .find(|g| g.whole.contains(x, y))?;
        if target.path == source.path && alone {
            return None;
        }
        let of = target.panes[target.active];
        Some((super::Landing::Join { of, at: None }, target.whole.rect()))
    }
}

/// **What of `r` no band covers**: `r` less each band along one of its
/// edges.
fn uncovered(r: PaneRect, covered: &[PaneRect]) -> PaneRect {
    let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    for c in covered {
        let (cx0, cy0, cx1, cy1) = (c.x, c.y, c.x + c.w, c.y + c.h);
        if cx0 <= x0 && cx1 >= x1 {
            // across the whole width: from the top or from the bottom
            if cy0 <= y0 {
                y0 = y0.max(cy1);
            } else {
                y1 = y1.min(cy0);
            }
        } else if cy0 <= y0 && cy1 >= y1 {
            if cx0 <= x0 {
                x0 = x0.max(cx1);
            } else {
                x1 = x1.min(cx0);
            }
        }
    }
    PaneRect {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0),
        h: y1.saturating_sub(y0),
    }
}

/// A rectangle of the layout as the dock measures one: whole pixels.
pub fn pane_rect(r: Rect) -> PaneRect {
    let x = r.x.max(0.0).round();
    let y = r.y.max(0.0).round();
    PaneRect {
        x: x as u32,
        y: y as u32,
        w: ((r.x + r.w).round() - x).max(0.0) as u32,
        h: ((r.y + r.h).round() - y).max(0.0) as u32,
    }
}

impl Docked for Dock {
    fn carry(&mut self, was: &dyn Docked) {
        if let Some(was) = of(was) {
            Dock::carry(self, was);
        }
    }

    fn placed_in(&self, area: Rect, metrics: &Metrics) -> Vec<(i32, Rect, Option<Rect>)> {
        self.at_area(pane_rect(area), *metrics)
            .placed_clipped()
            .into_iter()
            .map(|(k, r, clip)| (k, r.rect(), clip))
            .collect()
    }

    fn clone_box(&self) -> Box<dyn Docked> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The dock a window's tree holds as `docked`.
pub fn of(docked: &dyn Docked) -> Option<&Dock> {
    docked
        .as_any()
        .downcast_ref::<Dock>()
        .filter(|d| d.leaves() == Leaves::Subtrees)
}

/// The dock a window's tree holds as `docked`, mutably.
pub fn of_mut(docked: &mut dyn Docked) -> Option<&mut Dock> {
    docked
        .as_any_mut()
        .downcast_mut::<Dock>()
        .filter(|d| d.leaves() == Leaves::Subtrees)
}

/// Whether a kept band lists no tab.
fn tabs_empty(band: &Value) -> bool {
    band["tabs"].as_array().is_none_or(Vec::is_empty)
}
