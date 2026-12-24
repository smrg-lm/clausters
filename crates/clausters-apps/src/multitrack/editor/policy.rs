//! **The window's policies, as its verbs name them**: the ripple, the
//! overlap, whether automation follows and the paste mode, each a verb of the
//! table (`clausters_editing::verbs::MULTITRACK`) that a menu, a key and a
//! client's member call, and the verbs over the area a sweep left.
//!
//! What a policy *does* is the document's (`clausters_document::multitrack::area`);
//! this is only which verb sets which, and which one a menu shows checked.

use clausters_document::multitrack::area::{Overlap, PasteMode, Policies, Ripple};

/// The verbs over the area: delete time, insert time and crop.
pub const AREA_VERBS: [&str; 3] = ["delete_time", "insert_time", "crop"];

/// The ripple's verbs, each with the ripple it chooses.
const RIPPLES: [(&str, Ripple); 3] = [
    ("ripple_off", Ripple::Off),
    ("ripple_track", Ripple::Track),
    ("ripple_all", Ripple::All),
];

/// The overlap's verbs.
const OVERLAPS: [(&str, Overlap); 3] = [
    ("overlap_layer", Overlap::Layer),
    ("overlap_replace", Overlap::Replace),
    ("overlap_crossfade", Overlap::Crossfade),
];

/// The paste mode's verbs.
const PASTES: [(&str, PasteMode); 3] = [
    ("paste_merge", PasteMode::Merge),
    ("paste_overwrite", PasteMode::Overwrite),
    ("paste_insert", PasteMode::Insert),
];

/// Whether automation follows the edits, on or off.
pub const FOLLOWS: &str = "follows";

/// Whether a box that states no fade takes the multitrack's default: the
/// verb that turns it on and off.
pub const AUTO_FADES: &str = "auto_fades";

/// The overlap `tag` chooses, if it is one of its verbs.
pub fn overlap_of(tag: &str) -> Option<Overlap> {
    OVERLAPS.iter().find(|(v, _)| *v == tag).map(|(_, o)| *o)
}

/// **Sets the policy `tag` names**, other than the overlap: answers whether
/// it was one.
pub fn set(policies: &mut Policies, tag: &str) -> bool {
    if let Some((_, ripple)) = RIPPLES.iter().find(|(v, _)| *v == tag) {
        policies.ripple = *ripple;
    } else if let Some((_, paste)) = PASTES.iter().find(|(v, _)| *v == tag) {
        policies.paste = *paste;
    } else if tag == FOLLOWS {
        policies.follows = !policies.follows;
    } else {
        return false;
    }
    true
}

/// **Whether `verb`'s entry is checked** under `policies` (their overlap
/// read already), or `None` for a verb that is no policy's.
pub fn chosen(policies: &Policies, verb: &str) -> Option<bool> {
    if let Some((_, ripple)) = RIPPLES.iter().find(|(v, _)| *v == verb) {
        return Some(policies.ripple == *ripple);
    }
    if let Some((_, paste)) = PASTES.iter().find(|(v, _)| *v == verb) {
        return Some(policies.paste == *paste);
    }
    if let Some(overlap) = overlap_of(verb) {
        return Some(policies.overlap == Some(overlap));
    }
    (verb == FOLLOWS).then_some(policies.follows)
}

/// Whether `tag` is a verb this module answers.
pub fn is_verb(tag: &str) -> bool {
    AREA_VERBS.contains(&tag)
        || matches!(tag, FOLLOWS | AUTO_FADES)
        || RIPPLES.iter().any(|(v, _)| *v == tag)
        || OVERLAPS.iter().any(|(v, _)| *v == tag)
        || PASTES.iter().any(|(v, _)| *v == tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_verb_sets_its_policy_and_reads_back_checked() {
        let mut policies = Policies::default();
        assert!(set(&mut policies, "ripple_all"));
        assert!(set(&mut policies, "paste_insert"));
        assert!(set(&mut policies, FOLLOWS));
        assert_eq!(chosen(&policies, "ripple_all"), Some(true));
        assert_eq!(chosen(&policies, "ripple_off"), Some(false));
        assert_eq!(chosen(&policies, "paste_insert"), Some(true));
        assert_eq!(chosen(&policies, FOLLOWS), Some(true));
        assert!(
            !set(&mut policies, "overlap_replace"),
            "the overlap is the editor's"
        );
        assert_eq!(chosen(&policies, "view_wave"), None);
        assert!(is_verb("crop") && is_verb("overlap_layer") && !is_verb("crossfade"));
    }
}
