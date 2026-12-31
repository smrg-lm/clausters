//! **What a MIDI port is called**, a device's above all, so that one is named
//! in a file and found again, and whose message is heard by whoever chose one
//! input or every one of them.
//!
//! Nothing here opens a port: that is a platform's (`live::Ports`, or a
//! page's Web MIDI), and both name their devices through this.

/// **Whether who listens to `only`, or to every input for none, hears a
/// message that came in at `from`**; one of no input in particular is heard by
/// who listens to every one.
#[must_use]
pub fn hears(only: Option<&str>, from: Option<&str>) -> bool {
    only.is_none_or(|only| from == Some(only))
}

/// **What the devices a system lists as `listed` are called**, each in its
/// place, or none for one that is no device to offer; `taken` are the names
/// that are somebody else's already.
///
/// ALSA writes the client, the port and their numbers of the day (`Keys:Keys
/// MIDI 1 20:0`), and the numbers change from one day to the next: what is
/// left is the client's name where it has one port and the port's beside it
/// where it has several. Another system's name is taken as it is. Two alike
/// are told apart by a number, from the second one on. ALSA's own loop from an
/// output back to an input is no device.
#[must_use]
pub fn names(listed: &[String], taken: &[String]) -> Vec<Option<String>> {
    let read: Vec<(&str, Option<&str>, Option<&str>)> =
        listed.iter().map(|raw| as_alsa_writes(raw)).collect();
    let mut taken: Vec<String> = taken.to_vec();
    (read.iter())
        .map(|&(client, port, number)| {
            if client.is_empty() || client.starts_with("Midi Through") {
                return None;
            }
            let ports = (read.iter()).filter(|(c, _, n)| *c == client && *n == number);
            let base = match port.filter(|_| number.is_some() && ports.count() > 1) {
                Some(port) => format!("{client}: {port}"),
                None => client.to_string(),
            };
            let name = (1..)
                .map(|n| match n {
                    1 => base.clone(),
                    n => format!("{base} {n}"),
                })
                .find(|name| !taken.contains(name))?;
            taken.push(name.clone());
            Some(name)
        })
        .collect()
}

/// A listed device's client, its port where that says more than the client, and
/// the client's number, both of ALSA's alone.
fn as_alsa_writes(raw: &str) -> (&str, Option<&str>, Option<&str>) {
    let raw = raw.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let numbered = (raw.rsplit_once(' '))
        .and_then(|(name, at)| Some((name, at.split_once(':')?)))
        .filter(|(_, (client, port))| digits(client) && digits(port));
    let Some((name, (number, _))) = numbered else {
        return (raw, None, None);
    };
    let (client, port) = name.split_once(':').unwrap_or((name, ""));
    let client = client.trim();
    let port = port.trim();
    let port = port.strip_prefix(client).unwrap_or(port).trim();
    (client, Some(port).filter(|p| !p.is_empty()), Some(number))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(listed: &[&str]) -> Vec<Option<String>> {
        names(
            &listed.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
            &[],
        )
    }

    #[test]
    fn an_input_is_called_as_its_device_is_whatever_its_number() {
        let some = |s: &str| Some(s.to_string());
        let keys = "Arturia MicroLab:Arturia MicroLab Arturia MicroL 20:0";
        let again = "Arturia MicroLab:Arturia MicroLab Arturia MicroL 24:0";
        assert_eq!(named(&[keys]), [some("Arturia MicroLab")]);
        assert_eq!(named(&[again]), named(&[keys]));
        assert_eq!(
            named(&["Midi Through:Midi Through Port-0 14:0", keys, again]),
            [None, some("Arturia MicroLab"), some("Arturia MicroLab 2")]
        );
        // a device of several ports says which
        assert_eq!(
            named(&["Pads:Pads MIDI 1 28:0", "Pads:Pads MIDI 2 28:1"]),
            [some("Pads: MIDI 1"), some("Pads: MIDI 2")]
        );
        // a port of the program's own keeps its name
        assert_eq!(
            names(&[keys.to_string()], &["Arturia MicroLab".to_string()]),
            [some("Arturia MicroLab 2")]
        );
        // and a system that writes no numbers is taken as it says
        assert_eq!(named(&["Keys: left ", ""]), [some("Keys: left"), None]);
    }

    #[test]
    fn who_chose_an_input_hears_that_one_alone() {
        assert!(hears(None, None));
        assert!(hears(None, Some("Keys")));
        assert!(hears(Some("Keys"), Some("Keys")));
        assert!(!hears(Some("Keys"), Some("Pads")));
        assert!(!hears(Some("Keys"), None));
    }
}
