//! **The Faust compiler of a page's applications**: the one the page's own
//! engine and its offline render compile with, asked from the application's
//! thread (the applications' build only).
//!
//! The compiler is a worker that answers when it has (`clausters::faust`), so
//! nothing waits here: the application's thread posts what its engine queued to
//! the page, the page hands it to the worker (`clients/web/src/engine/faust-compiler.ts`)
//! and brings the answer back on the main thread ([`apps_faust_compiled`]),
//! which wakes the application to link it.
//!
//! **Each thread links for itself.** The engine's `init` is called on the
//! application's thread and its `compute` in the AudioWorklet, and a function
//! table belongs to one instance: `clausters::faust::shared` keeps the modules
//! in the shared memory and the two threads' realms each make the instance
//! (`clients/web/src/gui/apps-faust.ts`).

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};

use clausters_app_engine::{Compiled, PageCompiler};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// The page's door to its compiler, from the application's thread: posts
    /// the def, answered through [`apps_faust_compiled`] under `ticket`.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = compileFaust)]
    fn page_compile(ticket: f64, name: &str, kind: &str, def: &str, cached: bool);

    /// The calling thread's door to its own instance: links `module` into it,
    /// writes where its two entry points landed at `slots`, and answers why not
    /// when it could not.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = linkFaust)]
    fn page_link(module: &[u8], slots: *mut u32) -> Option<String>;
}

/// Where the page's answers go, and the thread that takes them in.
static ANSWERS: OnceLock<(Sender<Compiled>, std::thread::Thread)> = OnceLock::new();

/// **The page's compiler for the engine opened on this thread**, and how a
/// thread links what it compiles. A page holds one engine.
pub(super) fn compiler() -> Box<dyn PageCompiler> {
    clausters_app_engine::set_faust_linker(link);
    let (tx, rx) = channel();
    let _ = ANSWERS.set((tx, std::thread::current()));
    Box::new(Compiler { rx })
}

struct Compiler {
    rx: Receiver<Compiled>,
}

impl PageCompiler for Compiler {
    fn ask(&mut self, job: clausters_app_engine::CompileJob) {
        page_compile(job.ticket as f64, &job.name, job.kind, &job.def, job.cached);
    }

    fn answered(&mut self) -> Vec<Compiled> {
        self.rx.try_iter().collect()
    }
}

fn link(module: &[u8]) -> Result<[u32; 2], String> {
    let mut slots = [0u32; 2];
    match page_link(module, slots.as_mut_ptr()) {
        None => Ok(slots),
        Some(why) => Err(why),
    }
}

/// **One def compiled, or not**, said by the page on its main thread: the
/// module's bytes and the compiler's JSON, or its error in `failed`.
#[wasm_bindgen]
pub fn apps_faust_compiled(ticket: f64, module: &[u8], json: String, failed: Option<String>) {
    let Some((answers, application)) = ANSWERS.get() else {
        return;
    };
    let outcome = match failed {
        Some(why) => Err(why),
        None => Ok((module.to_vec(), json)),
    };
    let ticket = ticket as u64;
    if answers.send(Compiled { ticket, outcome }).is_ok() {
        application.unpark();
    }
}
