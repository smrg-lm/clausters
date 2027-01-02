//! **When a file was changed, as a reader reads it**: the date a file
//! chooser's column writes, in the local time of the machine that draws it.
//!
//! The words follow what desktop file dialogs write, shortest first: the
//! time for today (`14:03`), `Yesterday`, the day of the week within the
//! week (`Mon`), the day and the month within the year (`27 Nov`), and the
//! year after that (`27 Nov 2024`). A date to come is written whole.
//!
//! The calendar and the local time are the core's
//! (`clausters_core::platform::dates`).

use clausters_core::platform::dates::{DAY, civil};
pub use clausters_core::platform::dates::{local_offset, now};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// 1970-01-01 was a Thursday; the week starts on Monday here.
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// **The longest a date is written**, for a column as wide as any it holds.
pub const WIDEST: [&str; 3] = ["00 May 0000", "Yesterday", "00:00"];

/// **`secs` since the epoch written as a date**, seen at `now` (seconds
/// since the epoch too), each moved to local time by `offset`, the seconds
/// east of UTC at an instant.
pub fn text(secs: i64, now: i64, offset: impl Fn(i64) -> i64) -> String {
    let local = secs + offset(secs);
    let here = now + offset(now);
    let (day, today) = (local.div_euclid(DAY), here.div_euclid(DAY));
    let date = civil(day);
    let month = MONTHS[(date.month - 1) as usize];
    match today - day {
        0 => {
            let s = local.rem_euclid(DAY);
            format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
        }
        1 => "Yesterday".into(),
        2..=6 => WEEKDAYS[(day + 3).rem_euclid(7) as usize].into(),
        ago if ago > 0 && date.year == civil(today).year => format!("{} {month}", date.day),
        _ => format!("{} {month} {}", date.day, date.year),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-27 (a Friday) at 14:03:20 UTC.
    const NOW: i64 = 1_795_788_200;

    fn utc(secs: i64) -> String {
        text(secs, NOW, |_| 0)
    }

    #[test]
    fn a_date_is_written_shorter_the_nearer_it_is() {
        assert_eq!(utc(NOW - 60), "14:02");
        assert_eq!(utc(NOW - DAY), "Yesterday");
        assert_eq!(utc(NOW - 2 * DAY), "Wed");
        assert_eq!(utc(NOW - 6 * DAY), "Sat");
        assert_eq!(utc(NOW - 7 * DAY), "20 Nov");
        assert_eq!(utc(NOW - 400 * DAY), "23 Oct 2025");
        assert_eq!(utc(NOW + 3 * DAY), "30 Nov 2026", "a date to come, whole");
    }

    #[test]
    fn a_date_reads_in_local_time() {
        // three hours west: a quarter past midnight UTC is still yesterday
        let midnight = NOW - NOW.rem_euclid(DAY) + 900;
        assert_eq!(text(midnight, NOW, |_| -3 * 3600), "Yesterday");
        assert_eq!(text(midnight, NOW, |_| 3600), "01:15");
    }

    #[test]
    fn the_widest_date_is_wider_than_one_written() {
        let size = 12.0;
        let widest = WIDEST
            .iter()
            .map(|s| clausters_gui_draw::font::width(s, size))
            .fold(0.0, f32::max);
        for secs in [NOW - 60, NOW - DAY, NOW - 3 * DAY, NOW - 30 * DAY, 0] {
            assert!(clausters_gui_draw::font::width(&utc(secs), size) <= widest);
        }
    }
}
