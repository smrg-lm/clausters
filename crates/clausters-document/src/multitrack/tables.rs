//! **The tables curves are heard through**, each kept with what it was made
//! of, so a plan makes again only the ones whose curve moved.
//!
//! A curve plays as a table, a value every few frames over its whole span, and
//! a plan is a pure function of the multitrack: made whole after every edit,
//! it made every table again to find that a fader had moved. [`Tables`] is the
//! argument that avoids it: the tables of the plan before, by what each is of.
//! One is given again when it would be made of the same things, and that is
//! what decides it, **the inputs themselves and never a hash of them**; one a
//! plan does not ask for is let go.
//!
//! A [`Table`] is shared: a plan, what plays it and a track's reader hold the
//! same samples, and two are compared by what they were made of.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{NodeId, Point, Second};

/// A curve sampled on the frame axis, and what it was sampled from.
#[derive(Debug, Clone)]
pub struct Table(Arc<Made>);

#[derive(Debug)]
struct Made {
    of: Of,
    samples: Arc<[f32]>,
}

/// What a table is made of.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Of {
    /// Nothing that is known: samples read back, which are compared as they
    /// are.
    Samples,
    /// Break-points on an axis that starts at `origin` seconds.
    Points {
        points: Vec<Point<Second>>,
        origin: f64,
        rate: f64,
        step: f64,
    },
    /// The product of curves' tables and a level, over the span they cover:
    /// what the VCAs over a track scale it by.
    Product { level: f64, of: Vec<Placed> },
    /// A gain, silent where a mute is on.
    Gated { gain: Option<Placed>, mute: Placed },
}

/// A table where it sits: its first sample's frame and how far apart they are.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Placed {
    pub at: f64,
    pub step: f64,
    pub table: Table,
}

impl Table {
    /// The samples, shared.
    pub fn samples(&self) -> Arc<[f32]> {
        Arc::clone(&self.0.samples)
    }

    /// Whether both are the one table, held twice.
    pub fn is(&self, other: &Table) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for Table {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        &self.0.samples
    }
}

impl From<Vec<f32>> for Table {
    fn from(samples: Vec<f32>) -> Self {
        Self(Arc::new(Made {
            of: Of::Samples,
            samples: samples.into(),
        }))
    }
}

/// **By what they were made of**, and never sample by sample where both say
/// it: a table is as long as its curve lasts.
impl PartialEq for Table {
    fn eq(&self, other: &Self) -> bool {
        if self.is(other) {
            return true;
        }
        match (&self.0.of, &other.0.of) {
            (Of::Samples, _) | (_, Of::Samples) => self.0.samples == other.0.samples,
            (mine, theirs) => mine == theirs,
        }
    }
}

impl Serialize for Table {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.0.samples.serialize(to)
    }
}

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Vec::<f32>::deserialize(from).map(Self::from)
    }
}

/// **The tables of the plan before**, by the curve, the track or the region
/// each is of, handed to the plan that follows.
#[derive(Debug, Clone, Default)]
pub struct Tables {
    kept: HashMap<NodeId, Table>,
    before: HashMap<NodeId, Table>,
    made: usize,
}

impl Tables {
    /// How many the last plan had to make.
    pub fn made(&self) -> usize {
        self.made
    }

    /// How many are kept.
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// A plan begins: what it does not ask for is let go at its
    /// [`end`](Self::end).
    pub(super) fn begin(&mut self) {
        self.before = std::mem::take(&mut self.kept);
        self.made = 0;
    }

    pub(super) fn end(&mut self) {
        self.before.clear();
    }

    /// **The table of `id`**: the one there is, where `same` says it was made
    /// of what this one would be, else one made anew.
    pub(super) fn table(
        &mut self,
        id: NodeId,
        same: impl Fn(&Of) -> bool,
        make: impl FnOnce() -> (Of, Vec<f32>),
    ) -> Table {
        let held = self.kept.get(&id).or_else(|| self.before.get(&id));
        if let Some(table) = held.filter(|table| same(&table.0.of)) {
            let table = table.clone();
            self.kept.insert(id, table.clone());
            return table;
        }
        let (of, samples) = make();
        self.made += 1;
        let table = Table(Arc::new(Made {
            of,
            samples: samples.into(),
        }));
        self.kept.insert(id, table.clone());
        table
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A table is made once for what it is made of**, and let go once a plan
    /// does not ask for it.
    #[test]
    fn a_table_is_kept_while_what_it_is_made_of_stands() {
        let mut tables = Tables::default();
        let of = |level: f64| Of::Product {
            level,
            of: Vec::new(),
        };
        let ask = |tables: &mut Tables, id: u64, level: f64| {
            tables.table(
                NodeId(id),
                |made| *made == of(level),
                || (of(level), vec![level as f32]),
            )
        };
        tables.begin();
        let first = ask(&mut tables, 1, 0.5);
        ask(&mut tables, 2, 0.5);
        tables.end();
        assert_eq!((tables.made(), tables.len()), (2, 2));

        tables.begin();
        assert!(ask(&mut tables, 1, 0.5).is(&first), "the same one");
        tables.end();
        assert_eq!((tables.made(), tables.len()), (0, 1), "the other let go");

        tables.begin();
        let moved = ask(&mut tables, 1, 0.25);
        tables.end();
        assert_eq!(tables.made(), 1);
        assert_ne!(moved, first);
        assert_eq!(Table::from(vec![0.25]), moved, "read back, by its samples");
    }
}
