//! **A name typed over a list finds the entry it starts with**: the search
//! an open menu, a choice's list, a table and a file chooser answer letters
//! with, written once.
//!
//! Letters typed within a second of each other are one search, so a word
//! goes on finding the entry it already found; one letter typed again steps
//! through the entries that start with it. The case is ignored. What a list
//! does with the entry found (a hover moved, a row selected) is the list's.

/// How long letters typed to find an entry keep adding to one search, in
/// milliseconds.
pub const TYPED_MS: f64 = 1000.0;

/// **The search a list's letters make**: what has been typed, and when the
/// last letter came.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeAhead {
    typed: String,
    at: f64,
}

impl Default for TypeAhead {
    fn default() -> Self {
        TypeAhead {
            typed: String::new(),
            at: f64::NEG_INFINITY,
        }
    }
}

impl TypeAhead {
    /// **Letter `c` typed at `now_ms`, over a list of `n` entries** whose
    /// current one is `current`: the entry the search finds, among those
    /// `name` gives a name (an entry it names nothing cannot be found). A
    /// new letter starts after the current entry; a word goes on from it,
    /// so the entry it already found stays found.
    pub fn find<'a>(
        &mut self,
        c: char,
        now_ms: f64,
        current: Option<usize>,
        n: usize,
        name: impl Fn(usize) -> Option<&'a str>,
    ) -> Option<usize> {
        if now_ms - self.at > TYPED_MS {
            self.typed.clear();
        }
        self.at = now_ms;
        self.typed.extend(c.to_lowercase());
        let first = self.typed.chars().next().unwrap_or(c);
        let same = self.typed.chars().all(|x| x == first);
        let needle = if same {
            first.to_string()
        } else {
            self.typed.clone()
        };
        if n == 0 {
            return None;
        }
        let start = match current {
            Some(h) if same => h + 1,
            Some(h) => h,
            None => 0,
        };
        (0..n)
            .map(|k| (start + k) % n)
            .find(|&i| name(i).is_some_and(|s| s.to_lowercase().starts_with(&needle)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 4] = ["Save", "Select all", "Settings", "Open"];

    fn find(t: &mut TypeAhead, c: char, ms: f64, current: Option<usize>) -> Option<usize> {
        t.find(c, ms, current, NAMES.len(), |i| Some(NAMES[i]))
    }

    #[test]
    fn a_word_finds_its_entry_and_one_letter_steps_through_its_own() {
        let mut t = TypeAhead::default();
        assert_eq!(find(&mut t, 's', 0.0, None), Some(0));
        assert_eq!(find(&mut t, 's', 100.0, Some(0)), Some(1), "s again steps");
        // a second later it is a new search, from the entry after
        assert_eq!(find(&mut t, 'S', 2000.0, Some(1)), Some(2));
        assert_eq!(find(&mut t, 'e', 2100.0, Some(2)), Some(2), "se stays");
        assert_eq!(find(&mut t, 'l', 2200.0, Some(2)), Some(1), "sel");
        assert_eq!(find(&mut t, 'x', 5000.0, Some(1)), None);
    }

    #[test]
    fn an_entry_with_no_name_is_never_found() {
        let mut t = TypeAhead::default();
        let found = t.find('o', 0.0, None, NAMES.len(), |i| (i != 3).then(|| NAMES[i]));
        assert_eq!(found, None);
    }
}
