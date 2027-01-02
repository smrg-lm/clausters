//! **The date and the time a person reads on this machine**: the calendar and
//! the platform's local time.
//!
//! The local time is the platform's: the C library's on a Unix, the system's
//! time zone on Windows, the page's own in a tab, each asked for the offset of
//! the instant read, so a date across a change of summer time reads as the
//! clock read then. The calendar itself is arithmetic on days (the proleptic
//! Gregorian one), here and nowhere else. How a date is worded is whoever
//! shows it; what names a file is [`file_stamp`].

/// A day's seconds.
pub const DAY: i64 = 86_400;

/// A civil date: its year, its month from 1 and its day from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

/// The civil date of day `days` since 1970-01-01.
#[must_use]
pub fn civil(days: i64) -> Civil {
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
    let date = js_sys::Date::new(&js_sys::wasm_bindgen::JsValue::from_f64(
        secs as f64 * 1000.0,
    ));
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
    super::unix_now() as i64
}

/// **Now, as a file made now is named by**: the local date and time in the
/// order names sort in (`20270101-153012`), with nothing a path cannot hold.
#[must_use]
pub fn file_stamp() -> String {
    stamp_at(now(), local_offset)
}

/// [`file_stamp`] of the instant `secs`, moved to local time by `offset`.
fn stamp_at(secs: i64, offset: impl Fn(i64) -> i64) -> String {
    let local = secs + offset(secs);
    let Civil { year, month, day } = civil(local.div_euclid(DAY));
    let s = local.rem_euclid(DAY);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-27 (a Friday) at 14:03:20 UTC.
    const NOW: i64 = 1_795_788_200;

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
    fn a_stamp_is_the_local_date_and_time() {
        assert_eq!(stamp_at(NOW, |_| 0), "20261127-140320");
        assert_eq!(stamp_at(NOW, |_| -15 * 3600), "20261126-230320");
        assert_eq!(file_stamp().len(), 15);
    }
}
