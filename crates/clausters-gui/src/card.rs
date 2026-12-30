//! **What a window holds on the card, let go when it is dropped.**
//!
//! A texture or a buffer dropped is freed by wgpu itself everywhere but over
//! the browser's WebGPU, where a drop does nothing: the memory waits for the
//! page's garbage collector, which sees a small object and is in no hurry. A
//! pane dragged by its edge makes textures of its size at every step, and the
//! card ran out before the collector did. So whatever is made again as a
//! window lives is held as an [`OnCard`], whose drop frees it there too.
//!
//! **Not at once, but after the frame**: a pass recorded and not submitted may
//! still read what was dropped, and a submission that names a freed texture is
//! refused whole. What is dropped is listed, and [`free_dropped`] frees the
//! list where no pass is open: once a frame was presented, and as a window
//! takes another size.

use std::cell::RefCell;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether this process draws over a backend whose drop frees nothing.
static DROP_KEEPS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// What was dropped and is still on the card, each as what frees it.
    static DROPPED: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Notes the backend a device came up on ([`OnCard`]).
pub(crate) fn drawn_on(backend: wgpu::Backend) {
    if backend == wgpu::Backend::BrowserWebGpu {
        DROP_KEEPS.store(true, Ordering::Relaxed);
    }
}

/// **Frees what was dropped** since the last call; called where no pass is
/// recorded and not submitted.
pub(crate) fn free_dropped() {
    let dropped = DROPPED.with(|d| std::mem::take(&mut *d.borrow_mut()));
    for free in dropped {
        free();
    }
}

/// What the card holds and can be told to free.
pub(crate) trait Resource: Clone + 'static {
    fn free(&self);
}

impl Resource for wgpu::Texture {
    fn free(&self) {
        self.destroy();
    }
}

/// The whole texture it is a view of.
impl Resource for wgpu::TextureView {
    fn free(&self) {
        self.texture().destroy();
    }
}

impl Resource for wgpu::Buffer {
    fn free(&self) {
        self.destroy();
    }
}

/// **A texture, a view of one or a buffer that this alone owns**: dropped, it
/// is freed after the frame. A clone of what is inside is for a pass to read,
/// and does not keep it.
pub(crate) struct OnCard<T: Resource>(T);

impl<T: Resource> OnCard<T> {
    pub(crate) fn new(resource: T) -> Self {
        Self(resource)
    }
}

impl<T: Resource> Deref for OnCard<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Resource> Drop for OnCard<T> {
    fn drop(&mut self) {
        if DROP_KEEPS.load(Ordering::Relaxed) {
            drop_later(&self.0);
        }
    }
}

/// Lists `resource` to be freed after the frame. A thread on its way out has
/// no list any more, and no page to draw either.
fn drop_later<T: Resource>(resource: &T) {
    let resource = resource.clone();
    let _ = DROPPED.try_with(|d| d.borrow_mut().push(Box::new(move || resource.free())));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Counted(Rc<Cell<u32>>);

    impl Resource for Counted {
        fn free(&self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// **What is dropped is freed after the frame, once**: not while a pass
    /// may still read it.
    #[test]
    fn what_is_dropped_is_freed_when_no_pass_is_open() {
        let freed = Rc::new(Cell::new(0));
        drop_later(&Counted(freed.clone()));
        assert_eq!(freed.get(), 0);
        free_dropped();
        free_dropped();
        assert_eq!(freed.get(), 1);
    }
}
