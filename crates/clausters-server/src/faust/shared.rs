//! A compiled Faust module linked into an engine **whose memory is shared**:
//! one instance of the engine's module per thread, over one memory.
//!
//! A page's own engine is one instance, and the page links a def into it and
//! hands over where its entry points landed (`compiler_web`). The engine of the
//! editing applications is two at least: the application's thread makes a node,
//! which calls the def's `init`, and the AudioWorklet calls its `compute`. They
//! share the memory and **not the function table**, so a module linked by one
//! is in no slot of the other.
//!
//! So what was linked is kept here, in order, in the memory they share, and
//! each thread links what it has not before it calls a def ([`catch_up`]). A
//! thread that links in that order fills the same slots, since every instance
//! starts with the same table and nothing else grows it, and the number a def
//! holds is right in all of them. The order is settled before a node of the def
//! exists, so the thread that calls one always finds it here.
//!
//! The instance itself is the page's to make ([`set_linker`]), as its threads
//! and its files are. An engine that is one instance registers nothing, and
//! [`catch_up`] is then one read of an empty list.

use std::cell::Cell;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use super::synth::FaustDef;
use super::wasm_module::share_memory;

/// Where a module's two entry points are in the function table: `compute`,
/// then `init`.
pub type Slots = [u32; 2];

/// **What links a module into the calling thread's instance** and answers where
/// its entry points landed, or why it could not.
pub type Linker = fn(&[u8]) -> Result<Slots, String>;

static LINKER: OnceLock<Linker> = OnceLock::new();

/// One module linked, and the one linked after it. Never freed: a table's slot
/// is for the life of the page.
struct Linked {
    module: Vec<u8>,
    slots: Slots,
    next: AtomicPtr<Linked>,
}

/// The first module linked.
static FIRST: AtomicPtr<Linked> = AtomicPtr::new(std::ptr::null_mut());

/// How many there are, which is what [`catch_up`] reads to have nothing to do.
static COUNT: AtomicU32 = AtomicU32::new(0);

/// One module is linked for the first time at a time, so the order is one.
static ORDER: Mutex<()> = Mutex::new(());

thread_local! {
    /// How many of them this thread's instance has, and the last.
    static HERE: Cell<(u32, *const Linked)> = const { Cell::new((0, std::ptr::null())) };
}

/// **How a thread of this program links a module**, from now on. The first one
/// stays.
pub fn set_linker(linker: Linker) {
    let _ = LINKER.set(linker);
}

/// **Links into this thread's instance every module it has not**, in the order
/// they were linked first. Called before a def's entry points are, on whichever
/// thread calls them: one atomic read when there is nothing new, and it waits
/// for nobody.
#[inline]
pub fn catch_up() {
    let (here, last) = HERE.get();
    if COUNT.load(Ordering::Acquire) != here {
        link_the_rest(here, last);
    }
}

#[cold]
fn link_the_rest(mut here: u32, mut last: *const Linked) {
    let Some(linker) = LINKER.get() else { return };
    loop {
        // SAFETY: a module linked is never freed, so a pointer to one is good
        // for the life of the program.
        let next = match unsafe { last.as_ref() } {
            Some(linked) => linked.next.load(Ordering::Acquire),
            None => FIRST.load(Ordering::Acquire),
        };
        let Some(linked) = (unsafe { next.as_ref() }) else {
            break;
        };
        // A module another instance of this program took is one this takes, in
        // the same place. Anything else would call a function of another def.
        match linker(&linked.module) {
            Ok(slots) if slots == linked.slots => {}
            Ok(slots) => panic!(
                "a Faust module landed at {slots:?} of this thread's table, not {:?}",
                linked.slots
            ),
            Err(why) => panic!("a Faust module linked before does not link here: {why}"),
        }
        here += 1;
        last = next;
        HERE.set((here, last));
    }
}

/// **The def a compiled module is**, linked into this thread's instance and
/// kept for the others: `module` is what the page's compiler answered, with no
/// data section, and `json` the compiler's own description of it.
pub fn link(module: &[u8], json: &str) -> Result<FaustDef, String> {
    let linker = LINKER.get().ok_or("this program links no Faust module")?;
    let module = share_memory(module)?;
    let _order = ORDER.lock().unwrap_or_else(|e| e.into_inner());
    catch_up();
    let slots = linker(&module)?;
    let (here, last) = HERE.get();
    let linked = Box::into_raw(Box::new(Linked {
        module,
        slots,
        next: AtomicPtr::new(std::ptr::null_mut()),
    }));
    // SAFETY: as in `link_the_rest`.
    match unsafe { last.as_ref() } {
        Some(last) => last.next.store(linked, Ordering::Release),
        None => FIRST.store(linked, Ordering::Release),
    }
    HERE.set((here + 1, linked));
    COUNT.store(here + 1, Ordering::Release);
    // SAFETY: the module was linked into this instance just now, at these
    // slots, and `catch_up` puts it there in every other.
    unsafe { super::compiler::link(slots[0], slots[1], json) }
}
