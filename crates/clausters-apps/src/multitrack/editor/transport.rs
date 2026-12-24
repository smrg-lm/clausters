//! **The position cursor and the transport row**: where the cursor is, and
//! what a button, the space bar and a rewind ask of the playback, which is
//! the caller's.

use super::*;

/// **What a turn asks the transport to do.** The editor decides what a button,
/// the space bar and a rewind mean; the caller sends the steps its playback
/// answers for the verb.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "verb", rename_all = "camelCase")]
pub enum TransportVerb {
    /// Play, or pause where it stands -- whichever the transport is not doing.
    /// A play is the space bar's pass.
    Toggle {
        /// Whether the loop switch is on.
        looping: bool,
    },
    /// **The space bar**: play, or -- when it is rolling -- stop and go back
    /// to the mark, so the play cursor lands on the position cursor again. A
    /// play is the audio editor's pass: from the time range a sweep left to its
    /// end, or from the mark, and with the loop switch over the range or the
    /// whole multitrack.
    PlayStop {
        /// The mark, in seconds.
        mark: f64,
        /// The time range a sweep left, `[start, end]` in seconds.
        range: Option<(f64, f64)>,
        /// Whether the loop switch is on.
        looping: bool,
    },
    /// **The loop switch changed** (`L`): a pass in progress now loops over
    /// the time range a sweep left or the whole multitrack, or goes on to its
    /// end -- from where it stands. Stopped, nothing: the next play reads it.
    Loop {
        /// The time range a sweep left, `[start, end]` in seconds.
        range: Option<(f64, f64)>,
        /// Whether the loop switch is on.
        looping: bool,
    },
    /// Halt and go back to the mark: the position cursor, not the top.
    Stop {
        /// The mark, in seconds.
        mark: f64,
    },
    /// **The end switch changed** (the window's `stop_at_end`): a pass that
    /// rolled on past the contents now stops where they end, and one that
    /// stopped there rolls on. The caller flips its playback's end -- open,
    /// or the contents -- which is where the switch is kept; the editor holds
    /// no copy of it.
    StopAtEnd,
    /// **The metronome's switch turned** (the window's `metronome`), kept in
    /// the caller's playback as the end switch is.
    Metronome,
    /// **Record** on the armed tracks: a pass as the space bar's, or from
    /// where it plays while it rolls. While one records, that recording ends
    /// and the transport rolls on.
    Record {
        /// Whether the loop switch is on.
        looping: bool,
    },
    /// **The bars counted before a recording**: over so many, none turning
    /// the count off, and with nothing said the switch turned.
    CountIn {
        /// How many.
        bars: Option<u32>,
    },
    /// **The bars played before a recording**, said as the count's are.
    PreRoll {
        /// How many.
        bars: Option<u32>,
    },
    /// Cue a stopped transport at `secs`, and leave a rolling one alone.
    Cue {
        /// Where, in seconds.
        secs: f64,
    },
}

impl MultitrackEditor {
    /// The transport row's ids, learned after the window opened -- what a client
    /// that numbers id-less widgets on the way out hands back, or a host that
    /// numbered them for the window it draws again: a row that was drawn
    /// unnumbered is drawn with them from then on.
    pub fn set_controls(&mut self, ids: Option<TransportIds>) {
        self.controls = ids;
        if let (Some(ids), Transport::Unnumbered) = (ids, self.transport) {
            self.transport = Transport::Numbered(ids);
        }
    }

    /// The transport row's ids, once they are known.
    pub fn controls(&self) -> Option<TransportIds> {
        self.controls
    }

    /// The position cursor, in seconds.
    pub fn cursor(&self) -> f64 {
        self.cursor
    }

    /// Places the position cursor, in seconds -- a caller's own verb, like a
    /// rewind.
    pub fn set_cursor(&mut self, secs: f64) {
        self.cursor = secs.max(0.0);
    }

    /// **Rewind**: the position cursor back at the top, and a stopped
    /// transport cued there. The cursor's own verb, not the transport's -- it is
    /// where the next play starts, and stop goes back to it rather than to the
    /// top.
    pub fn rewind(&mut self, version: i64) -> Outcome {
        let mut out = Outcome {
            turn: Kind::Route,
            version,
            ..Outcome::default()
        };
        let corrections = self.rewound(&mut out);
        out.answer = Some(conversation::answer(0, version, None, corrections));
        out
    }

    /// **Play, or pause where it stands.**
    pub fn toggle(&self, version: i64) -> Outcome {
        Outcome {
            turn: Kind::Route,
            version,
            transport: Some(TransportVerb::Toggle {
                looping: self.looping,
            }),
            ..Outcome::default()
        }
    }

    /// **Halt and go back to the mark.**
    pub fn stop(&self, version: i64) -> Outcome {
        Outcome {
            turn: Kind::Route,
            version,
            transport: Some(self.stopped()),
            ..Outcome::default()
        }
    }

    /// The cursor put back at the top and the transport cued there; answers the
    /// correction that tells the host where the cursor now is.
    pub(super) fn rewound(&mut self, out: &mut Outcome) -> Vec<Correction> {
        self.cursor = 0.0;
        out.cursor = Some(0.0);
        out.transport = Some(TransportVerb::Cue { secs: 0.0 });
        self.cursor_corrections()
    }

    /// The correction that tells the host where the position cursor now is.
    pub(super) fn cursor_corrections(&self) -> Vec<Correction> {
        let Some(widget) = self.widget else {
            return Vec::new();
        };
        // The host owns where the cursor *is*, so it is told rather than left
        // to find out on the next redraw.
        let units = self.composed(widget, self.ruler.unwrap_or(i32::MIN), None, |w| {
            w.cursor_units()
        });
        vec![Correction {
            widget: i64::from(widget),
            props: json!({ "cursor": units }),
        }]
    }

    /// A stop, back to the mark the position cursor is on.
    pub(super) fn stopped(&self) -> TransportVerb {
        TransportVerb::Stop { mark: self.cursor }
    }
}
