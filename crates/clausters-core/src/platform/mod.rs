//! **Where a program runs**: its files, folders, records and threads, natively
//! and in a page.
//!
//! - [`dates`] -- the calendar, the local time, and the stamp a file made now
//!   is named by.
//! - [`files`] -- a file by its path: the disk natively, the origin's storage
//!   (OPFS) in a page.
//! - [`folders`] -- the platform's folders: home, configuration, data and
//!   cache.
//! - [`memory`] -- whether there is memory for something before it is made.
//! - [`mirror`] -- a few folders of a page's storage held in memory, for a
//!   thread that cannot wait for it: the audio engine's.
//! - [`records`] -- a named record kept as a file: its name, its atomic write,
//!   its directory read back.
//! - [`threads`] -- an application's own thread: `std::thread` natively, a
//!   worker in a page.

pub mod dates;
pub mod files;
pub mod folders;
pub mod memory;
pub mod mirror;
pub mod records;
pub mod threads;

/// **Unix seconds now**, where what is played and what is heard are kept
/// against the clock. `web_time` reads the page's on wasm32, where
/// `std::time::SystemTime` panics.
#[must_use]
pub fn unix_now() -> f64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

/// **What work let go of before its end answers**, whatever it was doing: it
/// failed at nothing, so a window says it as what was asked.
pub const CALLED_OFF: &str = "called off";

/// **The end of a refusal that holds only while work is under way**, whatever
/// the work is of: once it ends, a window that still says it says what is no
/// longer so.
pub const PENDING_WORK: &str = "has pending work";
