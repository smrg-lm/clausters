//! **The look, as the reader chose it**: light, dark or the system's, the
//! host's preference and kept by it, the same in every window and every
//! application.
//!
//! The two looks are the host's own (`clausters_gui_draw::theme`, picked by
//! the reserved `look` key of a theme table); what is chosen here is which
//! of them is in force. Four verbs choose it, in every window alike and
//! whichever application holds the window ([`VERBS`]): one per choice and a
//! switch between light and dark, which a status bar's button names. The
//! host performs them itself and no owner hears them, as it performs its
//! key sheet; a menu that lists the three choices shows the one in force,
//! written by the host as the list opens ([`fill`]).
//!
//! **The system's** follows what the platform the host runs on prefers,
//! told by its front as it changes ([`Look::set_system`]). Until it is told,
//! or where the platform says nothing, the system's choice leaves the look
//! as it is: what the configuration set, or the host's default.
//!
//! **Nothing is chosen until a reader chooses**: a host with no kept choice
//! draws the look its configuration names, so a host that has never been
//! asked keeps the look it always had.

use serde::{Deserialize, Serialize};

use super::menu::{Entry, EntryKind};

/// What a reader may choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pref {
    /// The platform's preference, as its front says it.
    System,
    Light,
    Dark,
}

/// The verb of each choice, in the order a menu lists them.
pub const CHOICES: [(&str, Pref); 3] = [
    ("theme_light", Pref::Light),
    ("theme_dark", Pref::Dark),
    ("theme_system", Pref::System),
];

/// **The switch between light and dark**: the look not in force now, chosen.
pub const TOGGLE: &str = "theme_toggle";

/// Every verb of the look.
pub const VERBS: [&str; 4] = ["theme_light", "theme_dark", "theme_system", TOGGLE];

/// Whether `verb` is one of the look's or puts a theme in force
/// ([`super::themes`]), which the host performs itself.
pub fn chooses(verb: &str) -> bool {
    VERBS.contains(&verb) || super::themes::chosen(verb).is_some()
}

/// **The host's look**: what the reader chose, if anything, and what the
/// platform prefers, if it said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub pref: Option<Pref>,
    /// Whether the look in force is one a script asked for, which what the
    /// reader chose before does not replace as it is read.
    pub scripted: bool,
    pub system_dark: Option<bool>,
}

impl Look {
    /// **Whether the look in force is dark**, as far as the choice says:
    /// `None` leaves whatever is drawn now.
    pub fn dark(&self) -> Option<bool> {
        match self.pref? {
            Pref::Light => Some(false),
            Pref::Dark => Some(true),
            Pref::System => self.system_dark,
        }
    }

    /// **The choice verb `verb` makes**, with `drawn_dark` saying what is
    /// drawn now (what the switch turns from). `None` for a verb not the
    /// look's.
    pub fn chosen(verb: &str, drawn_dark: bool) -> Option<Pref> {
        if verb == TOGGLE {
            return Some(if drawn_dark { Pref::Light } else { Pref::Dark });
        }
        CHOICES.iter().find(|(v, _)| *v == verb).map(|(_, p)| *p)
    }

    /// The platform now prefers dark (`dark`). Answers whether the look in
    /// force moved.
    pub fn set_system(&mut self, dark: bool) -> bool {
        let before = self.dark();
        self.system_dark = Some(dark);
        self.dark() != before
    }
}

/// **The choice in force, shown on a menu's entries**: an entry naming one
/// of the three choices is one of a group, on when it is the one chosen --
/// written by the host as a list opens, so every application's menu says
/// the same without keeping the choice itself.
pub fn fill(entries: &mut [Entry], pref: Option<Pref>) {
    for entry in entries {
        if let EntryKind::Submenu(sub) = &mut entry.kind {
            fill(sub, pref);
            continue;
        }
        let Some(choice) = entry
            .verb
            .as_deref()
            .and_then(|v| CHOICES.iter().find(|(c, _)| *c == v))
        else {
            continue;
        };
        entry.kind = EntryKind::Radio {
            group: "theme".into(),
            on: pref == Some(choice.1),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_chosen_leaves_the_look_and_the_system_s_follows_the_platform() {
        let mut look = Look::default();
        assert_eq!(look.dark(), None, "nothing chosen: the look stays");
        look.pref = Some(Pref::System);
        assert_eq!(look.dark(), None, "the platform has said nothing yet");
        assert!(look.set_system(true));
        assert_eq!(look.dark(), Some(true));
        assert!(!look.set_system(true), "the same answer moves nothing");
        look.pref = Some(Pref::Light);
        assert!(
            !look.set_system(false),
            "a choice of light is not the system's"
        );
    }

    #[test]
    fn the_switch_turns_from_what_is_drawn() {
        assert_eq!(Look::chosen(TOGGLE, true), Some(Pref::Light));
        assert_eq!(Look::chosen(TOGGLE, false), Some(Pref::Dark));
        assert_eq!(Look::chosen("theme_system", true), Some(Pref::System));
        assert_eq!(Look::chosen("undo", true), None);
    }

    #[test]
    fn a_menu_shows_the_choice_in_force() {
        let mut entries = vec![Entry::opens(
            "Theme",
            vec![
                Entry::action("Light", "theme_light"),
                Entry::action("Dark", "theme_dark"),
                Entry::action("System", "theme_system"),
            ],
        )];
        fill(&mut entries, Some(Pref::Dark));
        let EntryKind::Submenu(sub) = &entries[0].kind else {
            panic!("a submenu");
        };
        let on: Vec<bool> = sub
            .iter()
            .map(|e| matches!(e.kind, EntryKind::Radio { on: true, .. }))
            .collect();
        assert_eq!(on, [false, true, false]);
    }
}
