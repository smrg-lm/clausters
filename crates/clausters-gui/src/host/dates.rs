//! **When a file was changed, as a reader reads it**: the date a file
//! chooser's column writes, in the local time of the machine that draws it.
//!
//! The words follow what desktop file dialogs write, shortest first: the
//! time for today (`14:03`), `Yesterday`, the day of the week within the
//! week (`Mon`), the day and the month within the year (`27 Nov`), and the
//! year after that (`27 Nov 2024`). A date to come is written whole.
//!
//! The local time is the platform's: the C library's on a Unix, the
//! system's time zone on Windows, the page's own in a tab, each asked for the offset of the instant written, so a date
//! across a change of summer time reads as the clock read then. The
//! calendar itself is arithmetic on days (the proleptic Gregorian one), here
//! and nowhere else.

/// A day's seconds.
const DAY: i64 = 86_400;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// 1970-01-01 was a Thursday; the week starts on Monday here.
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// **The longest a date is written**, for a column as wide as any it holds.
pub const WIDEST: [&str; 3] = ["00 May 0000", "Yesterday", "00:00"];

/// A civil date: its year, its month from 1 and its day from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Civil {
    year: i64,
    month: u32,
    day: u32,
}

/// The civil date of day `days` since 1970-01-01.
fn civil(days: i64) -> Civil {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    Civil { year, month, day }
}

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

/// **The seconds east of UTC that local time was at `secs`** since the
/// epoch: what the C library says on a Unix, what the system's time zone
/// says on Windows, what the page's clock says in a tab. Where none
/// answers, UTC.
#[must_use]
pub fn local_offset(secs: i64) -> i64 {
    local_offset_at(secs)
}

#[cfg(unix)]
fn local_offset_at(secs: i64) -> i64 {
    // `time_t` is the platform's: as wide as `secs` on a 64-bit one, and
    // a 32-bit one has no instant past 2038 to ask about
    let t = secs as libc::time_t;
    // SAFETY: `localtime_r` writes the broken-down time into the `tm` it is
    // given and reads only `t`; a zeroed `tm` is a valid value of it.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        // `c_long`: an `i64` here, an `i32` on a 32-bit target
        #[allow(clippy::useless_conversion)]
        i64::from(tm.tm_gmtoff)
    }
}

#[cfg(target_arch = "wasm32")]
fn local_offset_at(secs: i64) -> i64 {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(secs as f64 * 1000.0));
    // minutes west of UTC
    -(date.get_timezone_offset() as i64) * 60
}

#[cfg(windows)]
fn local_offset_at(secs: i64) -> i64 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };
    /// The seconds from 1601-01-01, where a `FILETIME` counts from, to 1970.
    const FROM_1601: i64 = 11_644_473_600;
    /// A `FILETIME` counts tenths of a microsecond.
    const TICKS: i64 = 10_000_000;
    let Some(ticks) = secs
        .checked_add(FROM_1601)
        .and_then(|s| s.checked_mul(TICKS))
        .filter(|t| *t >= 0)
    else {
        return 0;
    };
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: each call reads the value it is given and writes the one it
    // is pointed at, both live locals; a zeroed `SYSTEMTIME`/`FILETIME` is
    // a valid value of it, and a null time zone asks for the current one.
    unsafe {
        let mut civil_utc: SYSTEMTIME = std::mem::zeroed();
        let mut civil_local: SYSTEMTIME = std::mem::zeroed();
        let mut local: FILETIME = std::mem::zeroed();
        if FileTimeToSystemTime(&utc, &mut civil_utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &civil_utc, &mut civil_local) == 0
            || SystemTimeToFileTime(&civil_local, &mut local) == 0
        {
            return 0;
        }
        let local = (i64::from(local.dwHighDateTime) << 32) | i64::from(local.dwLowDateTime);
        (local - ticks).div_euclid(TICKS)
    }
}

#[cfg(not(any(unix, windows, target_arch = "wasm32")))]
fn local_offset_at(_secs: i64) -> i64 {
    0
}

/// The seconds since the epoch now.
#[must_use]
pub fn now() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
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
    fn the_calendar_is_the_civil_one() {
        assert_eq!(
            civil(0),
            Civil {
                year: 1970,
                month: 1,
                day: 1
            }
        );
        assert_eq!(
            civil(NOW / DAY),
            Civil {
                year: 2026,
                month: 11,
                day: 27
            }
        );
        assert_eq!(
            civil(11_016),
            Civil {
                year: 2000,
                month: 2,
                day: 29
            }
        );
        assert_eq!(
            civil(-1),
            Civil {
                year: 1969,
                month: 12,
                day: 31
            }
        );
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
