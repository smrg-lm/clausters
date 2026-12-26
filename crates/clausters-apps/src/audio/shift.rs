//! **The time an edit moved**, and where a place of the take goes with it.

use serde_json::{Value, json};

/// **Frames taken out of a take and put in at one place**: `out` of them
/// from `at`, and `put` in their stead, which is what a cut, a paste and a
/// step of the history over either do to its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    /// Where, in frames.
    pub at: u64,
    /// How many went.
    pub out: u64,
    /// How many came.
    pub put: u64,
}

impl Shift {
    /// The same edit taken back.
    #[must_use]
    pub fn back(self) -> Shift {
        Shift {
            at: self.at,
            out: self.put,
            put: self.out,
        }
    }

    /// **Where a cursor at `frame` stands after it**: on the frame it was on,
    /// which is as far from the take's start as before where the edit is
    /// after it; where that frame went, at the edit.
    pub fn carried(self, frame: u64) -> u64 {
        if frame <= self.at {
            frame
        } else {
            self.shifted(frame)
        }
    }

    /// **Where the stretch `span` is after it**: over the frames it was over,
    /// the ones put in inside it taken in, or `None` where all of them went.
    pub fn carried_span(self, (from, to): (u64, u64)) -> Option<(u64, u64)> {
        let from = if from < self.at {
            from
        } else {
            self.shifted(from)
        };
        Some((from, self.carried(to))).filter(|(from, to)| to > from)
    }

    /// A frame at or after the edit.
    fn shifted(self, frame: u64) -> u64 {
        if frame >= self.at + self.out {
            frame - self.out + self.put
        } else {
            self.at
        }
    }

    /// As a half of a history entry says it.
    pub(crate) fn said(self) -> Value {
        json!([self.at, self.out, self.put])
    }

    /// What a half says.
    pub(crate) fn read(said: &Value) -> Option<Shift> {
        Some(Shift {
            at: said[0].as_u64()?,
            out: said[1].as_u64()?,
            put: said[2].as_u64()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A place stays on its frame**, whichever way the time moves.
    #[test]
    fn a_place_goes_with_the_frame_it_is_on() {
        let cut = Shift {
            at: 100,
            out: 50,
            put: 0,
        };
        assert_eq!(
            [50, 100, 120, 150, 400].map(|f| cut.carried(f)),
            [50, 100, 100, 100, 350]
        );
        let back = cut.back();
        assert_eq!(
            [50, 100, 101, 350].map(|f| back.carried(f)),
            [50, 100, 151, 400]
        );
        assert_eq!(cut.carried_span((100, 150)), None);
        assert_eq!(cut.carried_span((90, 110)), Some((90, 100)));
        assert_eq!(cut.carried_span((160, 200)), Some((110, 150)));
        assert_eq!(back.carried_span((100, 150)), Some((150, 200)));
        assert_eq!(back.carried_span((50, 100)), Some((50, 100)));
        assert_eq!(Shift::read(&cut.said()), Some(cut));
    }
}
