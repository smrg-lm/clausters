//! The server: processing engine, audio backend, NRT thread and offline
//! renderer.

#[cfg(feature = "realtime")]
pub mod backend;
pub mod clock_axis;
pub mod defstore;
pub mod device_epoch;
pub mod device_rate;
pub mod engine;
pub mod ipc;
pub mod latency;
pub mod meters;
pub mod nrt;
pub mod nrtsession;
pub mod render;
pub mod render_log;
#[cfg(feature = "rtprio")]
pub mod rt;
pub mod workers;

/// **A worker's job run so that it always answers**: one that panics is a
/// job that failed, with what it said, and the thread goes on to the next.
/// Without it the thread ends in silence, and every client waits for ever at
/// its next `/server_sync`.
pub(crate) fn answered<T>(job: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).unwrap_or_else(|panic| {
        let said = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("no reason given");
        Err(format!("a fault of the server ended the job: {said}"))
    })
}
