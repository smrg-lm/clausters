//! **What a frame asks once**: a question a drawing asks of more than the
//! part of it a picture shows (a trace's level over its whole visible span,
//! the boxes a multitrack has on screen), answered once while a frame is
//! drawn and read by every picture of that frame after the first.
//!
//! A frame of rects draws the window once a rect, each with every clip
//! narrowed to it (`frame::rects`), and a whole frame asks one element the
//! same question from several of its passes: what is drawn changes with
//! the rect, and the answer to such a question does not, since nothing a
//! drawing reads changes while a frame is drawn. So the frame draws within
//! [`answering_once`], and a drawing that asks such a question asks it
//! through [`once`], under a key of everything the answer depends on.
//!
//! An answer whose key names the samples it was read from, and not only
//! where they are, holds past the frame, and the drawing that asks it may
//! keep it across frames itself (a trace's level over a summary, by the
//! summary's stamp).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    /// The answers kept while [`answering_once`] runs, `None` outside it.
    static ANSWERS: RefCell<Option<Vec<Box<dyn Any>>>> = const { RefCell::new(None) };
}

/// **`draw` run as one frame**: within it each question asked through
/// [`once`] is answered once. Inside another, it is part of that frame.
pub fn answering_once<R>(draw: impl FnOnce() -> R) -> R {
    if ANSWERS.with_borrow(Option::is_some) {
        return draw();
    }
    /// The frame's answers go with it, however it ends.
    struct Frame;
    impl Drop for Frame {
        fn drop(&mut self) {
            ANSWERS.set(None);
        }
    }
    ANSWERS.set(Some(Vec::new()));
    let _frame = Frame;
    draw()
}

/// **The answer to `key`**: the one kept when the frame asked it before,
/// else `answer`'s, kept for the rest of the frame. Outside a frame it is
/// `answer`'s alone. The key names everything the answer depends on that
/// may differ between two asks of one frame, whose question it is
/// included.
pub fn once<K: PartialEq + 'static, V: 'static>(key: K, answer: impl FnOnce() -> V) -> Rc<V> {
    let kept = ANSWERS.with_borrow(|answers| {
        answers.as_ref()?.iter().find_map(|kept| {
            kept.downcast_ref::<(K, Rc<V>)>()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| Rc::clone(v))
        })
    });
    if let Some(kept) = kept {
        return kept;
    }
    let answered = Rc::new(answer());
    ANSWERS.with_borrow_mut(|answers| {
        if let Some(answers) = answers {
            answers.push(Box::new((key, Rc::clone(&answered))));
        }
    });
    answered
}

/// How many answers the frame being drawn keeps, `None` outside one.
#[cfg(test)]
pub(crate) fn kept() -> Option<usize> {
    ANSWERS.with_borrow(|answers| answers.as_ref().map(Vec::len))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A frame answers a question once**: asked twice under one key it is
    /// answered once, under another key again; a frame inside another is
    /// part of it; and the answers go with the frame.
    #[test]
    fn a_frame_answers_a_question_once() {
        let asked = std::cell::Cell::new(0);
        let ask = |key: u32| {
            *once(key, || {
                asked.set(asked.get() + 1);
                key * 2
            })
        };
        assert_eq!((ask(1), ask(1)), (2, 2));
        assert_eq!(asked.get(), 2, "outside a frame, every ask is answered");
        asked.set(0);
        let inner = answering_once(|| {
            assert_eq!((ask(1), ask(1), ask(2)), (2, 2, 4));
            answering_once(|| ask(2));
            kept()
        });
        assert_eq!(asked.get(), 2, "once a key");
        assert_eq!(inner, Some(2));
        assert_eq!(kept(), None, "gone with the frame");
    }
}
