//! **The project a page is in** -- the pure half of
//! `clausters_core::formats::project` for the page: which files to look at,
//! what a new one says and what is wrong with one that was read. A page's own
//! thread cannot wait for its storage, so the client reads the files.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// JS face: the `clausters-project.json` of `start` and of every folder above
/// it, the nearest first: the paths a project is looked for at.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn project_candidates(start: &str) -> Vec<String> {
    use clausters_core::formats::project;
    project::candidates(std::path::Path::new(start), project::FILE)
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// JS face: the text of a new `clausters-project.json`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn project_text() -> String {
    clausters_core::formats::project::text()
}

/// JS face: what is wrong with a `clausters-project.json`'s bytes, or
/// `undefined`. The folder is a project either way.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn project_problem(bytes: &[u8]) -> Option<String> {
    clausters_core::formats::project::problem(bytes)
}
