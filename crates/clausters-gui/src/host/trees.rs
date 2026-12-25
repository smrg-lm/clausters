//! **The trees of the windows, and what is known of them while they stand**.
//!
//! A window is laid out for its frame and again for every question of where
//! something is, several of them for each step of the pointer. What a layout
//! spends its time on is measuring, and the sizes are the same until the tree
//! changes, so each root keeps them from one layout to the next
//! ([`Measured`](super::widget::size::Measured)). They are safe to keep
//! because **no tree is reached mutably but through here**: every door
//! forgets the sizes, and [`Trees::unmarked`] and [`Trees::each_unmarked`]
//! alone, for what moves no size, leave them.

use std::collections::HashMap;
use std::ops::Deref;

use super::widget::Widget;

/// The typed widget tree of each window, by def id.
#[derive(Default)]
pub(crate) struct Trees(HashMap<i32, Widget>);

/// Reading a tree is reading the map.
impl Deref for Trees {
    type Target = HashMap<i32, Widget>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Trees {
    pub(crate) fn insert(&mut self, id: i32, mut tree: Widget) {
        tree.measured.keep();
        self.0.insert(id, tree);
    }

    pub(crate) fn remove(&mut self, id: &i32) -> Option<Widget> {
        self.0.remove(id)
    }

    /// Window `id`'s tree, to change.
    pub(crate) fn get_mut(&mut self, id: &i32) -> Option<&mut Widget> {
        let tree = self.0.get_mut(id)?;
        tree.measured.forget();
        Some(tree)
    }

    /// Every window's tree, to change.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&i32, &mut Widget)> {
        self.0
            .iter_mut()
            .inspect(|(_, tree)| tree.measured.forget())
    }

    /// Window `id`'s tree, for **what changes the size of nothing in it**: a
    /// tick, a report or an ask taken out of an element. A size never reads
    /// a widget's data, so a value fed to one is among them.
    pub(crate) fn unmarked(&mut self, id: i32) -> Option<&mut Widget> {
        self.0.get_mut(&id)
    }

    /// [`unmarked`](Self::unmarked) over every window.
    pub(crate) fn each_unmarked(&mut self) -> impl Iterator<Item = (&i32, &mut Widget)> {
        self.0.iter_mut()
    }
}
