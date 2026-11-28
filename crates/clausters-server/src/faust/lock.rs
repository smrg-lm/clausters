//! **libfaust's one lock, and what waits for it.**
//!
//! libfaust keeps every factory, and the list of each factory's instances,
//! in one global table, and guards it with nothing a host does not turn on.
//! A compile writes it (a source compiled again is handed the factory it
//! already made, and probing it adds an instance to that factory's list);
//! so does an instance made or freed, and a factory freed. Two threads at it
//! at once corrupt it -- a SIGSEGV in `llvm_dsp::~llvm_dsp`, or a `free()`
//! of a pointer that is not one. So every call that touches the table runs
//! under [`ffi_lock`], the one lock every compile holds.
//!
//! A compile holds it for as long as it takes, which can be seconds, and the
//! network thread makes and frees instances between OSC commands, so it
//! never waits for one. It takes the lock only when it is free
//! ([`try_ffi_lock`]); an instance it needs comes from the def's idle ones
//! (`faust::synth`), which touch no table; and what it would free is left
//! for the next holder ([`later`]), which does it as it takes the lock
//! and as it lets it go, in the order it was left.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, TryLockError};

/// libfaust keeps global compiler state: concurrent compilations in one
/// process SIGSEGV (verified empirically -- parallel test runs crashed). One
/// server has one compiler thread, but tests and embedders may hold several,
/// so the actual FFI call is serialized process-wide.
static LOCK: Mutex<()> = Mutex::new(());

/// What could not wait for [`LOCK`], in the order it was left: each runs
/// under the lock and answers what is dropped once the lock is let go.
static LATER: Mutex<VecDeque<Work>> = Mutex::new(VecDeque::new());

/// A piece of libfaust work left for the lock's next holder.
type Work = Box<dyn FnOnce() -> Leftover + Send>;

/// What a piece of work leaves to drop once the lock is let go: dropping a
/// def frees its factory, which takes the lock again.
pub type Leftover = Option<Box<dyn Send>>;

/// **libfaust, held**: the one lock, with the work left for it done before
/// the holder's own and again as it is let go.
pub struct FfiGuard {
    guard: Option<MutexGuard<'static, ()>>,
    /// What the work done at the start left, dropped once the lock is let go.
    leftovers: Vec<Box<dyn Send>>,
}

impl FfiGuard {
    fn held(guard: MutexGuard<'static, ()>) -> FfiGuard {
        // what was left first goes first: an instance left to be freed
        // before the factory a holder is about to free
        let leftovers = run_later();
        FfiGuard {
            guard: Some(guard),
            leftovers,
        }
    }
}

impl Drop for FfiGuard {
    fn drop(&mut self) {
        let mut leftovers = std::mem::take(&mut self.leftovers);
        leftovers.extend(run_later());
        self.guard.take();
        drop(leftovers);
        settle();
    }
}

/// The work left for the lock, run until none is left, and what it leaves
/// to drop. The caller holds [`LOCK`].
fn run_later() -> Vec<Box<dyn Send>> {
    let mut leftovers = Vec::new();
    loop {
        let work = LATER.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        match work {
            Some(work) => leftovers.extend(work()),
            None => return leftovers,
        }
    }
}

/// **The lock, waited for**: the compiler thread's, and any caller for
/// which a compile's wait is no cost (the offline renderer, a test).
///
/// Serializes any direct libfaust FFI use (box construction, factory
/// creation, an instance made or freed) against in-flight compilations.
/// Hold it for the whole `createLibContext`..`destroyLibContext` bracket.
pub fn ffi_lock() -> FfiGuard {
    FfiGuard::held(LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}

/// **The lock, if nobody holds it**: the network thread's, which never
/// waits for a compile.
pub fn try_ffi_lock() -> Option<FfiGuard> {
    match LOCK.try_lock() {
        Ok(guard) => Some(FfiGuard::held(guard)),
        Err(TryLockError::Poisoned(e)) => Some(FfiGuard::held(e.into_inner())),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// **`work` under the lock, now if it is free and else by its next
/// holder**, after whatever was left before it. For what nobody waits on: a
/// libfaust object freed.
pub fn later(work: impl FnOnce() -> Leftover + Send + 'static) {
    match try_ffi_lock() {
        Some(guard) => {
            let leftover = work();
            drop(guard);
            drop(leftover);
        }
        None => {
            LATER
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(Box::new(work));
            // the holder may have let go between the try and the push
            settle();
        }
    }
}

/// How many pieces of work wait for the lock (a diagnostic, and a test's).
pub fn waiting() -> usize {
    LATER.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// **No work is left behind a lock nobody holds**: whoever left work or let
/// the lock go takes it again while work waits and it is free. A holder
/// that keeps it runs the work itself as it lets go.
fn settle() {
    while waiting() > 0 {
        let guard = match LOCK.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        let leftovers = run_later();
        drop(guard);
        drop(leftovers);
    }
}
