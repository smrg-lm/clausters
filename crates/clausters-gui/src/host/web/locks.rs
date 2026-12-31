//! **The browser's locks** (the Web Locks API), as the page's hosts hold
//! them: each by its name, for as long as the tab lives or until it is let
//! go of, and the browser lets go of them however the tab goes.

use std::cell::RefCell;
use std::collections::HashMap;

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

thread_local! {
    /// What lets go of each lock held, by its name: the lock is held until
    /// the promise its request was answered with settles.
    static RELEASES: RefCell<HashMap<String, Function>> = RefCell::new(HashMap::new());
}

/// The browser's lock manager, where it has one.
fn locks() -> Option<JsValue> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok()?;
    let locks = Reflect::get(&navigator, &"locks".into()).ok()?;
    (!locks.is_undefined() && !locks.is_null()).then_some(locks)
}

/// Whether this page holds `name`.
pub(super) fn holds(name: &str) -> bool {
    RELEASES.with(|r| r.borrow().contains_key(name))
}

/// Lets go of `name`, if this page holds it.
pub(super) fn release(name: &str) {
    if let Some(resolve) = RELEASES.with(|r| r.borrow_mut().remove(name)) {
        let _ = resolve.call0(&JsValue::UNDEFINED);
    }
}

/// **Takes `name` if nobody holds it**, and tells `answered` later whether it
/// did. `false`, with nothing told, in a browser without locks.
pub(super) fn take(name: &str, answered: impl FnOnce(bool) + 'static) -> bool {
    let Some(locks) = locks() else {
        return false;
    };
    let held = name.to_string();
    let answer = Closure::once_into_js(move |lock: JsValue| -> JsValue {
        if lock.is_null() {
            answered(false);
            return JsValue::UNDEFINED;
        }
        // held until this settles, which letting go of it does
        let kept = Promise::new(&mut |resolve, _reject| {
            RELEASES.with(|r| r.borrow_mut().insert(held.clone(), resolve));
        });
        answered(true);
        kept.into()
    });
    let options = Object::new();
    let _ = Reflect::set(&options, &"ifAvailable".into(), &true.into());
    let request = Reflect::get(&locks, &"request".into())
        .ok()
        .and_then(|r| r.dyn_into::<Function>().ok());
    request.is_some_and(|r| r.call3(&locks, &name.into(), &options, &answer).is_ok())
}

/// [`take`], waited for: whether this page holds `name` now.
#[cfg(feature = "apps")]
pub(super) async fn taken(name: &str) -> bool {
    let asked = Promise::new(&mut |resolve, _reject| {
        let told = resolve.clone();
        let asked = take(name, move |got| {
            let _ = told.call1(&JsValue::UNDEFINED, &got.into());
        });
        if !asked {
            let _ = resolve.call1(&JsValue::UNDEFINED, &false.into());
        }
    });
    wasm_bindgen_futures::JsFuture::from(asked)
        .await
        .is_ok_and(|got| got == true)
}
