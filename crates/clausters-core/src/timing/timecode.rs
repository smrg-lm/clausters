//! **Timecode**: a time counted in hours, minutes, seconds and frames of a
//! frame rate, `HH:MM:SS:FF`, as film and video count it.
//!
//! A frame rate is a whole number of frames a second (24, 25, 30, 50, 60) or
//! one of the rates color television slowed by 1000/1001 (23.976, 29.97,
//! 59.94). A slowed rate still counts its frames by the whole number it was
//! slowed from, so its timecode drifts behind the clock -- 3.6 seconds an
//! hour -- unless it is counted **drop frame**: at 29.97 the labels `;00` and
//! `;01` are skipped at the start of every minute but each tenth (at 59.94,
//! four), which keeps the count within a frame of the clock. No frame of the
//! picture is dropped; only labels are. A drop-frame timecode is written with
//! a semicolon before its frames, `HH:MM:SS;FF`, as the field writes it
//! (SMPTE ST 12-1).
//!
//! The hours are not wrapped at 24: a time on a timeline counts on. A time
//! before zero is written with a minus sign.
//!
//! This is one rule for every caller: the GUI host's time ruler, and both
//! clients, through the C ABI and the wasm surface.

/// **A frame rate**: the whole number of frames a second its frames are
/// counted by, whether it is that number slowed by 1000/1001, and whether
/// its count drops labels to stay with the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameRate {
    nominal: u32,
    slowed: bool,
    drop: bool,
}

/// How far a rate may be from 1000/1001 of a whole number to be read as one,
/// in frames a second: 23.976 names 24000/1001 (23.97602...).
const SLOWED_SLACK: f64 = 1e-3;

impl FrameRate {
    /// **The standard rates**, in the order a menu lists them: film, PAL,
    /// NTSC with and without drop frame, and their doubles.
    pub const STANDARD: [FrameRate; 10] = [
        FrameRate::whole(24).slowed_by_ntsc(),
        FrameRate::whole(24),
        FrameRate::whole(25),
        FrameRate::whole(30).slowed_by_ntsc(),
        FrameRate::whole(30).slowed_by_ntsc().dropping(),
        FrameRate::whole(30),
        FrameRate::whole(50),
        FrameRate::whole(60).slowed_by_ntsc(),
        FrameRate::whole(60).slowed_by_ntsc().dropping(),
        FrameRate::whole(60),
    ];

    const fn whole(nominal: u32) -> FrameRate {
        FrameRate {
            nominal,
            slowed: false,
            drop: false,
        }
    }

    const fn slowed_by_ntsc(self) -> FrameRate {
        FrameRate {
            slowed: true,
            ..self
        }
    }

    const fn dropping(self) -> FrameRate {
        FrameRate { drop: true, ..self }
    }

    /// **The rate of `fps` frames a second**, counted drop frame where `drop`
    /// says so: a whole number, or within a thousandth of 1000/1001 of one
    /// (23.976, 29.97, 59.94). `None` for a rate that is neither, at or below
    /// zero, and for drop frame at any rate but a slowed multiple of 30,
    /// where the field defines none.
    #[must_use]
    pub fn new(fps: f64, drop: bool) -> Option<FrameRate> {
        if !fps.is_finite() || fps <= 0.0 {
            return None;
        }
        let whole = fps.round();
        let up = (fps * 1001.0 / 1000.0).round();
        let rate = if (fps - whole).abs() < SLOWED_SLACK && whole >= 1.0 {
            FrameRate::whole(whole as u32)
        } else if (fps - up * 1000.0 / 1001.0).abs() < SLOWED_SLACK && up >= 1.0 {
            FrameRate::whole(up as u32).slowed_by_ntsc()
        } else {
            return None;
        };
        if !drop {
            return Some(rate);
        }
        (rate.slowed && rate.nominal % 30 == 0).then_some(rate.dropping())
    }

    /// The whole number of frames a second its frames are counted by: 30
    /// for 29.97.
    #[must_use]
    pub fn nominal(self) -> u32 {
        self.nominal
    }

    /// Whether its count drops labels to stay with the clock.
    #[must_use]
    pub fn drop(self) -> bool {
        self.drop
    }

    /// **Its frames a second**, as the clock counts them: 30000/1001 for
    /// 29.97.
    #[must_use]
    pub fn fps(self) -> f64 {
        let n = f64::from(self.nominal);
        if self.slowed { n * 1000.0 / 1001.0 } else { n }
    }

    /// **How it is named**: `25`, `29.97`, `29.97 drop`.
    #[must_use]
    pub fn name(self) -> String {
        let fps = if self.slowed {
            let text = format!("{:.3}", self.fps());
            text.trim_end_matches('0').to_string()
        } else {
            self.nominal.to_string()
        };
        if self.drop {
            format!("{fps} drop")
        } else {
            fps
        }
    }

    /// **The word it is named by** where a name has no room for a point or a
    /// space, a verb's or a prop's: `25`, `29_97`, `29_97_drop`.
    #[must_use]
    pub fn key(self) -> String {
        self.name().replace(['.', ' '], "_")
    }

    /// The standard rate whose [`key`](FrameRate::key) is `key`.
    #[must_use]
    pub fn keyed(key: &str) -> Option<FrameRate> {
        FrameRate::STANDARD.into_iter().find(|r| r.key() == key)
    }

    /// The labels skipped at the start of a minute: 2 at 29.97, 4 at 59.94,
    /// none without drop frame.
    fn dropped(self) -> i64 {
        if self.drop {
            i64::from(self.nominal / 15)
        } else {
            0
        }
    }
}

/// **A timecode**: its fields as a label reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timecode {
    /// Whether it is before zero.
    pub negative: bool,
    /// The hours, not wrapped at 24.
    pub hours: u64,
    /// The minutes of the hour.
    pub minutes: u32,
    /// The seconds of the minute.
    pub seconds: u32,
    /// The frames of the second.
    pub frames: u32,
}

/// **The frame the clock is in at `secs`**, counted from zero: the frame a
/// timecode labels. An instant on a frame's edge is in that frame, within a
/// microsecond, so a time computed from a frame reads back as it.
#[must_use]
pub fn frames_at(secs: f64, rate: FrameRate) -> i64 {
    (secs * rate.fps() + 1e-6 * rate.fps()).floor() as i64
}

/// **The second frame `frame` starts at**: the inverse of [`frames_at`].
#[must_use]
pub fn secs_at(frame: i64, rate: FrameRate) -> f64 {
    frame as f64 / rate.fps()
}

/// **The label of frame `frame`**, its count by the rate's own rule: frames
/// of `nominal` a second, the dropped labels skipped.
#[must_use]
pub fn of_frames(frame: i64, rate: FrameRate) -> Timecode {
    let negative = frame < 0;
    let mut n = frame.unsigned_abs() as i64;
    let drop = rate.dropped();
    if drop > 0 {
        let nominal = i64::from(rate.nominal);
        let per_minute = nominal * 60 - drop;
        let per_ten = per_minute * 10 + drop;
        let tens = n / per_ten;
        let into = n % per_ten;
        n += drop * 9 * tens;
        if into > drop {
            n += drop * ((into - drop) / per_minute);
        }
    }
    of_count(n, rate, negative)
}

/// The fields of a label count `n` (frames of `nominal` a second, no label
/// skipped).
fn of_count(n: i64, rate: FrameRate, negative: bool) -> Timecode {
    let nominal = i64::from(rate.nominal);
    Timecode {
        negative: negative && n != 0,
        hours: (n / (nominal * 3600)) as u64,
        minutes: ((n / (nominal * 60)) % 60) as u32,
        seconds: ((n / nominal) % 60) as u32,
        frames: (n % nominal) as u32,
    }
}

/// **The label count of `tc`**: frames of `nominal` a second from zero, with
/// no label skipped. The axis a ruler steps along in whole seconds of labels.
#[must_use]
pub fn label_count(tc: Timecode, rate: FrameRate) -> i64 {
    let nominal = i64::from(rate.nominal);
    let n = ((tc.hours as i64 * 60 + i64::from(tc.minutes)) * 60 + i64::from(tc.seconds)) * nominal
        + i64::from(tc.frames);
    if tc.negative { -n } else { n }
}

/// **The label of label count `n`** ([`label_count`]), moved past the labels
/// a drop-frame count skips: the start of a minute that drops its first
/// labels reads as the first one it keeps.
#[must_use]
pub fn of_label_count(n: i64, rate: FrameRate) -> Timecode {
    let mut tc = of_count(n.abs(), rate, n < 0);
    if skipped(tc, rate) {
        tc.frames = rate.dropped() as u32;
    }
    tc
}

/// Whether a drop-frame count skips `tc`'s label.
fn skipped(tc: Timecode, rate: FrameRate) -> bool {
    i64::from(tc.frames) < rate.dropped() && tc.seconds == 0 && !tc.minutes.is_multiple_of(10)
}

/// **The frame `tc` labels**: the inverse of [`of_frames`]. A label a drop
/// count skips is read as the first one it keeps after it.
#[must_use]
pub fn frames_of(tc: Timecode, rate: FrameRate) -> i64 {
    let mut tc = tc;
    if skipped(tc, rate) {
        tc.frames = rate.dropped() as u32;
    }
    let n = label_count(
        Timecode {
            negative: false,
            ..tc
        },
        rate,
    );
    let minutes = tc.hours as i64 * 60 + i64::from(tc.minutes);
    let frame = n - rate.dropped() * (minutes - minutes / 10);
    if tc.negative { -frame } else { frame }
}

/// **`tc` written**: `HH:MM:SS:FF`, the hours at least two digits, and a
/// semicolon before the frames of a drop-frame count.
#[must_use]
pub fn write(tc: Timecode, rate: FrameRate) -> String {
    let sign = if tc.negative { "-" } else { "" };
    let sep = if rate.drop { ';' } else { ':' };
    let width = if rate.nominal > 100 { 3 } else { 2 };
    format!(
        "{sign}{:02}:{:02}:{:02}{sep}{:0width$}",
        tc.hours, tc.minutes, tc.seconds, tc.frames
    )
}

/// **The timecode of the instant `secs`** at `rate`, written: the label of
/// the frame the clock is in ([`frames_at`], [`of_frames`], [`write()`]).
#[must_use]
pub fn timecode(secs: f64, rate: FrameRate) -> String {
    write(of_frames(frames_at(secs, rate), rate), rate)
}

/// **The second a written timecode starts at** at `rate`: `HH:MM:SS:FF`, or
/// fewer fields counted from the frames (`SS:FF`, `MM:SS:FF`), each
/// separated by `:`, `;` or `.`, a minus sign before a time before zero.
/// `None` for text that is not one, or a field past its range (a frame past
/// the rate, a minute or a second past 59). A label a drop-frame count skips
/// reads as the first one it keeps.
#[must_use]
pub fn parse(text: &str, rate: FrameRate) -> Option<f64> {
    let text = text.trim();
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, text),
    };
    let fields: Vec<u64> = body
        .split([':', ';', '.'])
        .map(|f| f.trim().parse::<u64>().ok())
        .collect::<Option<_>>()?;
    if fields.is_empty() || fields.len() > 4 {
        return None;
    }
    let mut padded = [0u64; 4];
    padded[4 - fields.len()..].copy_from_slice(&fields);
    let [hours, minutes, seconds, frames] = padded;
    if minutes > 59 || seconds > 59 || frames >= u64::from(rate.nominal) {
        return None;
    }
    let tc = Timecode {
        negative,
        hours,
        minutes: minutes as u32,
        seconds: seconds as u32,
        frames: frames as u32,
    };
    Some(secs_at(frames_of(tc, rate), rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(fps: f64, drop: bool) -> FrameRate {
        FrameRate::new(fps, drop).unwrap()
    }

    #[test]
    fn a_rate_is_a_whole_number_or_one_slowed_by_ntsc() {
        assert_eq!(rate(25.0, false).fps(), 25.0);
        assert_eq!(rate(29.97, false).fps(), 30000.0 / 1001.0);
        assert_eq!(rate(23.976, false).nominal(), 24);
        assert_eq!(rate(30000.0 / 1001.0, true).name(), "29.97 drop");
        assert_eq!(rate(59.94, false).name(), "59.94");
        assert_eq!(rate(23.976, false).name(), "23.976");
        assert_eq!(FrameRate::new(29.5, false), None);
        assert_eq!(FrameRate::new(0.0, false), None);
        // drop frame is a slowed multiple of 30's alone
        assert_eq!(FrameRate::new(30.0, true), None);
        assert_eq!(FrameRate::new(25.0, true), None);
        assert_eq!(FrameRate::new(23.976, true), None);
        assert!(FrameRate::new(59.94, true).unwrap().drop());
        for standard in FrameRate::STANDARD {
            assert_eq!(
                FrameRate::new(standard.fps(), standard.drop()),
                Some(standard)
            );
        }
    }

    #[test]
    fn a_whole_rate_counts_its_frames_by_the_clock() {
        let r = rate(25.0, false);
        assert_eq!(timecode(0.0, r), "00:00:00:00");
        assert_eq!(timecode(1.0, r), "00:00:01:00");
        assert_eq!(timecode(1.0 + 12.0 / 25.0, r), "00:00:01:12");
        assert_eq!(timecode(3723.0 + 0.2, r), "01:02:03:05");
        assert_eq!(timecode(-1.0, r), "-00:00:01:00");
        // the hours count on past a day
        assert_eq!(timecode(25.0 * 3600.0, r), "25:00:00:00");
    }

    /// The field's reference values for 29.97 drop frame: the first frame
    /// of a minute is `;02`, but every tenth minute's is `;00`, and an hour
    /// of labels is 107892 frames.
    #[test]
    fn a_drop_frame_count_skips_two_labels_a_minute_but_each_tenth() {
        let r = rate(29.97, true);
        let label = |frame| write(of_frames(frame, r), r);
        assert_eq!(label(0), "00:00:00;00");
        assert_eq!(label(1799), "00:00:59;29");
        assert_eq!(label(1800), "00:01:00;02");
        assert_eq!(label(17982), "00:10:00;00");
        assert_eq!(label(17981), "00:09:59;29");
        assert_eq!(label(107_892), "01:00:00;00");
        for frame in [0, 1, 1799, 1800, 1801, 3598, 17981, 17982, 107_891, 107_892] {
            assert_eq!(frames_of(of_frames(frame, r), r), frame, "{frame}");
        }
        // a skipped label reads as the first one kept after it
        let skipped = Timecode {
            minutes: 1,
            ..Timecode::default()
        };
        assert_eq!(frames_of(skipped, r), 1800);
        assert_eq!(write(of_label_count(30 * 60, r), r), "00:01:00;02");
        // the count stays with the clock: an hour of 29.97 is within a
        // frame of 01:00:00;00
        assert_eq!(timecode(3600.0, r), "01:00:00;00");
        let r = rate(59.94, true);
        assert_eq!(write(of_frames(3600, r), r), "00:01:00;04");
    }

    #[test]
    fn a_slowed_rate_without_drop_falls_behind_the_clock() {
        let r = rate(29.97, false);
        // an hour of the clock is 107892 frames, labelled by 30 a second
        assert_eq!(timecode(3600.0, r), "00:59:56:12");
    }

    #[test]
    fn a_written_timecode_reads_back() {
        for r in FrameRate::STANDARD {
            for frame in [0, 7, 1799, 1800, 17_982, 107_892, 1_000_003] {
                let secs = secs_at(frame, r);
                let text = timecode(secs, r);
                assert_eq!(parse(&text, r), Some(secs), "{} {text}", r.name());
                assert_eq!(frames_at(secs, r), frame);
            }
        }
        let r = rate(25.0, false);
        assert_eq!(parse("01:00", r), Some(1.0), "seconds and frames");
        assert_eq!(parse("1:12", r), Some(1.0 + 12.0 / 25.0));
        assert_eq!(parse("2:01:00", r), Some(121.0));
        assert_eq!(parse(" - 00:00:01.00 ", r), Some(-1.0));
        assert_eq!(parse("00:00:00:25", r), None, "a frame past the rate");
        assert_eq!(parse("00:60:00:00", r), None);
        assert_eq!(parse("1:2:3:4:5", r), None);
        assert_eq!(parse("", r), None);
        assert_eq!(parse("ab:00", r), None);
    }
}
