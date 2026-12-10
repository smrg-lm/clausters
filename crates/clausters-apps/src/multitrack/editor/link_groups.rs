//! **The groups of the multitrack, in its mixer**: the list of its link sets
//! (edit groups, mix groups and VCAs) with what each shares, the groups made
//! from the boxes held, the window's quick link, and the verbs a script and
//! the Track menu call over them.
//!
//! A link set is the document's ([`clausters_document::multitrack::links`]),
//! so making one, changing what it shares and removing it are each one edit
//! (`SetLinks`), and what a mix group carries is carried by the edit that
//! moves a member (`SetTracks`), whoever made it. The **quick link** is the
//! window's: a set of every attribute over the tracks of the boxes held when
//! it was turned on, never stored, its mix carried by the window before an
//! edit of the tracks is applied and its edits by the selection.

use super::mixer_panel::{Shown, props};
use super::*;
use clausters_document::NodeId;
use clausters_document::multitrack::links::{self, EditLink, LinkSet, MixLink};
use clausters_document::multitrack::{Track, picture};

/// The groups' verbs, by name.
pub const LINK_VERBS: &[&str] = &[
    "make_group",
    "set_group",
    "remove_group",
    "make_vca",
    QUICK_LINK_VERB,
];

/// The verb that turns the window's quick link on and off.
pub const QUICK_LINK_VERB: &str = "quick_link";

/// The groups the list shows.
pub const GROUPS: usize = 8;

const GROUP: &str = "mx:group";
const VCA: &str = "mx:vca";
const QUICK: &str = "mx:quick";

/// What a group shares, by the name its toggle ends in, and its label.
const SHARED: [(&str, &str); 11] = [
    ("edit", "Edit"),
    ("height", "Height"),
    ("lanes", "Lanes"),
    ("gain", "Gain"),
    ("pan", "Pan"),
    ("mute", "Mute"),
    ("solo", "Solo"),
    ("sends", "Sends"),
    ("inserts", "Inserts"),
    ("relative", "Rel"),
    ("active", "On"),
];

fn group_name(n: usize, part: &str) -> String {
    format!("mx:g{n}:{part}")
}

/// The widgets of the groups' list, by name.
pub(super) fn names() -> Vec<String> {
    let mut names = vec![GROUP.to_string(), VCA.to_string(), QUICK.to_string()];
    for n in 0..GROUPS {
        names.push(group_name(n, "name"));
        names.push(group_name(n, "remove"));
        names.extend(SHARED.iter().map(|(part, _)| group_name(n, part)));
    }
    names
}

/// A mix attribute, by the name its toggle ends in.
fn mix_of(part: &str) -> Option<MixLink> {
    Some(match part {
        "gain" => MixLink::Gain,
        "pan" => MixLink::Pan,
        "mute" => MixLink::Mute,
        "solo" => MixLink::Solo,
        "sends" => MixLink::Sends,
        "inserts" => MixLink::Inserts,
        _ => return None,
    })
}

/// An edit attribute, by the name its toggle ends in.
fn edit_of(part: &str) -> Option<EditLink> {
    Some(match part {
        "edit" => EditLink::Selection,
        "height" => EditLink::Height,
        "lanes" => EditLink::Lanes,
        _ => return None,
    })
}

/// `edit` with `link` shared or not, in the order a panel lists them.
fn edit_with(edit: &mut Vec<EditLink>, link: EditLink, on: bool) {
    edit.retain(|e| *e != link);
    if on {
        edit.push(link);
    }
    edit.sort_by_key(|e| *e as u8);
}

/// **What a groups' verb is handed by a script**, beside its name.
#[derive(Debug, Clone, Default, serde::Deserialize)]
struct Args {
    /// The group, by id.
    #[serde(default)]
    group: Option<u64>,
    /// The tracks a new group or VCA holds, or a group's new members; the
    /// tracks of the boxes held when none are named.
    #[serde(default)]
    tracks: Option<Vec<u64>>,
    /// Its name.
    #[serde(default)]
    name: Option<String>,
    /// Whether it shares the selection.
    #[serde(default)]
    edit: Option<bool>,
    /// Whether it shares its rows' height.
    #[serde(default)]
    height: Option<bool>,
    /// Whether it shares its take lanes shown.
    #[serde(default)]
    lanes: Option<bool>,
    /// The mix attributes it shares.
    #[serde(default)]
    mix: Option<Vec<MixLink>>,
    /// Whether its mix keeps offsets.
    #[serde(default)]
    relative: Option<bool>,
    /// Whether it acts.
    #[serde(default)]
    active: Option<bool>,
}

impl MultitrackEditor {
    /// **The window's quick link**, when it is on.
    #[must_use]
    pub fn quick_link(&self) -> Option<&LinkSet> {
        self.quick.as_ref()
    }

    /// What a group is called in the list.
    fn group_label(
        multitrack: &clausters_document::multitrack::Multitrack,
        set: &LinkSet,
    ) -> String {
        let name = set.name.clone().filter(|n| !n.is_empty());
        match (name, set.vca) {
            (Some(name), _) => name,
            (None, Some(vca)) => multitrack
                .track(vca)
                .map_or_else(|| "VCA".to_string(), picture::label),
            // a group of a file that named none: its rank in the list
            (None, None) => format!(
                "Group {}",
                multitrack
                    .links
                    .iter()
                    .position(|l| l.id == set.id)
                    .map_or(0, |at| at + 1)
            ),
        }
    }

    /// **The groups' widgets with what they show.**
    pub(super) fn groups_shown(&self) -> Vec<Shown> {
        let multitrack = self.multitrack().clone();
        let mut out: Vec<Shown> = vec![
            (
                GROUP.into(),
                "button",
                props(&[("label", json!("Group the held tracks"))]),
            ),
            (
                VCA.into(),
                "button",
                props(&[("label", json!("VCA over the held tracks"))]),
            ),
            (
                QUICK.into(),
                "toggle",
                props(&[
                    ("label", json!("Quick link")),
                    ("value", json!(u8::from(self.quick.is_some()))),
                ]),
            ),
        ];
        for (n, set) in multitrack.links.iter().take(GROUPS).enumerate() {
            let members = set.members.len();
            out.push((
                group_name(n, "name"),
                "label",
                props(&[(
                    "text",
                    json!(format!(
                        "{} ({members})",
                        Self::group_label(&multitrack, set)
                    )),
                )]),
            ));
            for (part, _) in SHARED {
                let on = match part {
                    "edit" | "height" | "lanes" => {
                        edit_of(part).is_some_and(|e| set.edit.contains(&e))
                    }
                    "relative" => set.relative,
                    "active" => set.active,
                    part => mix_of(part).is_some_and(|m| set.mix.contains(&m)),
                };
                // unlabelled: its column's heading names it
                out.push((
                    group_name(n, part),
                    "toggle",
                    props(&[("value", json!(u8::from(on)))]),
                ));
            }
            out.push((
                group_name(n, "remove"),
                "button",
                props(&[("label", json!("Remove"))]),
            ));
        }
        out
    }

    /// **The groups' part of the mixer**: what makes one, the quick link,
    /// and a table of the groups, what each shares named over its column.
    pub(super) fn groups_part(&self, widget: &dyn Fn(&str) -> Option<Value>) -> Vec<Value> {
        // **packed**: each button as wide as what it says, never an equal
        // share of the row that cuts the longer caption
        let row = |widgets: Vec<Option<Value>>| -> Value {
            json!({"type": "layout", "flow": "row", "margin": 0, "gap": 4, "hug": true,
                "pack": true, "children": (widgets.into_iter().flatten().collect::<Vec<_>>())})
        };
        let mut part = vec![row(vec![widget(GROUP), widget(VCA), widget(QUICK)])];
        let count = self.multitrack().links.len().min(GROUPS);
        if count == 0 {
            part.push(json!({"type": "label", "muted": 1,
                "text": "No groups: hold the tracks by their headers (Ctrl adds one), then group them"}));
            return part;
        }
        // **a table**: what a group shares named once over its column, and
        // each group a row of switches under those names
        let head = |text: &str| json!({"type": "label", "text": text, "muted": 1});
        let mut table = vec![head("Group")];
        table.extend(SHARED.iter().map(|(_, label)| head(label)));
        table.push(head(""));
        for n in 0..count {
            table.extend(widget(&group_name(n, "name")));
            table.extend(SHARED.iter().filter_map(|(p, _)| widget(&group_name(n, p))));
            table.extend(widget(&group_name(n, "remove")));
        }
        part.push(crate::panels::unstretched(
            json!({"type": "layout", "flow": "grid",
                "cols": SHARED.len() + 2, "margin": 0, "gap": 4, "hug": true,
                "children": table}),
        ));
        part.push(json!({"type": "label", "muted": 1,
            "text": "A switch on: what is done to one track of the group is done to the others"}));
        part
    }

    /// **A widget of the groups' list spoke**: `None` for one that is not
    /// the list's.
    pub(super) fn groups_event(
        &mut self,
        name: &str,
        tag: &str,
        value: Option<f64>,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let pressed = || crate::panels::clicked(tag);
        match name {
            GROUP | VCA if !pressed() => return Some((None, Vec::new())),
            GROUP => return Some(self.link_verb("make_group", &[], out)),
            VCA => return Some(self.link_verb("make_vca", &[], out)),
            QUICK => {
                let on = value.is_none_or(|v| v != 0.0);
                if on == self.quick.is_some() {
                    return Some((None, Vec::new()));
                }
                return Some(self.link_verb(QUICK_LINK_VERB, &[], out));
            }
            _ => {}
        }
        let rest = name.strip_prefix("mx:g")?;
        let (n, part) = rest.split_once(':')?;
        let n: usize = n.parse().ok()?;
        let set = self.multitrack().links.get(n)?.clone();
        let group = json!(set.id.0);
        if part == "remove" {
            if !pressed() {
                return Some((None, Vec::new()));
            }
            return Some(self.link_verb("remove_group", &[json!({"group": group})], out));
        }
        let on = value? != 0.0;
        let args = match part {
            "edit" => json!({"group": group, "edit": on}),
            "height" => json!({"group": group, "height": on}),
            "lanes" => json!({"group": group, "lanes": on}),
            "relative" => json!({"group": group, "relative": on}),
            "active" => json!({"group": group, "active": on}),
            part => {
                let attr = mix_of(part)?;
                let mut mix: Vec<MixLink> =
                    set.mix.iter().copied().filter(|m| *m != attr).collect();
                if on {
                    mix.push(attr);
                }
                mix.sort_by_key(|m| MixLink::ALL.iter().position(|a| a == m));
                json!({"group": group, "mix": mix})
            }
        };
        Some(self.link_verb("set_group", &[args], out))
    }

    /// **The tracks' edits a gesture or a verb states, with the quick
    /// link's mix carried**: what the document does for a stored group, the
    /// window does for its own.
    pub(super) fn quick_mix(&self, payloads: &mut [Value]) {
        let Some(quick) = &self.quick else {
            return;
        };
        let before = self.multitrack().clone();
        for payload in payloads {
            let Ok(intent) = serde_json::from_value::<MultitrackIntent>(payload.clone()) else {
                continue;
            };
            // a chain set on a quick-linked track is the tracks
            let intent = links::restated_quick(&before, &intent, quick).unwrap_or(intent);
            let MultitrackIntent::SetTracks { tracks } = intent else {
                continue;
            };
            let tracks = links::propagate_quick(&before, tracks, quick);
            if let Ok(value) = serde_json::to_value(MultitrackIntent::SetTracks { tracks }) {
                *payload = value;
            }
        }
    }

    /// The tracks a groups' verb names, or those of the boxes held.
    fn named_tracks(&self, tracks: Option<&Vec<u64>>) -> Vec<NodeId> {
        match tracks {
            Some(ids) => ids.iter().copied().map(NodeId).collect(),
            None => self.held_tracks(),
        }
    }

    /// **A groups' verb**, from the window or a script.
    pub(super) fn link_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let args: Args = verb_args(values).unwrap_or_default();
        let (mut tracks, mut sets, fresh) = {
            let multitrack = self.multitrack();
            (
                multitrack.tracks.clone(),
                multitrack.links.clone(),
                clausters_document::multitrack::ids::fresh(&multitrack),
            )
        };
        let known = |ids: &[NodeId]| ids.iter().all(|id| tracks.iter().any(|t| t.id == *id));
        if tag == QUICK_LINK_VERB {
            if self.quick.take().is_none() {
                let members = self.named_tracks(args.tracks.as_ref());
                if members.len() < 2 || !known(&members) {
                    return (
                        Some("a quick link holds two tracks or more: hold boxes on them".into()),
                        self.mixer_corrections(),
                    );
                }
                self.quick = Some(LinkSet::linked(NodeId(0), members));
            }
            return (None, self.mixer_corrections());
        }
        let label = match tag {
            "make_group" | "make_vca" => {
                let members = self.named_tracks(args.tracks.as_ref());
                if members.is_empty() || !known(&members) {
                    return (
                        Some("a group names its tracks: hold boxes on them".into()),
                        Vec::new(),
                    );
                }
                let mut set = if tag == "make_vca" {
                    LinkSet::new(NodeId(fresh + 2), members)
                } else {
                    LinkSet::linked(NodeId(fresh + 2), members)
                };
                // **a group is named as a track a hand adds is**: the
                // first number no group is called by
                set.name = args.name.clone().or_else(|| {
                    (tag == "make_group").then(|| {
                        (1..)
                            .map(|n| format!("Group {n}"))
                            .find(|n| !sets.iter().any(|s| s.name.as_deref() == Some(n)))
                            .expect("a number no group is called by")
                    })
                });
                if let Some(edit) = args.edit {
                    edit_with(&mut set.edit, EditLink::Selection, edit);
                }
                if let Some(height) = args.height {
                    edit_with(&mut set.edit, EditLink::Height, height);
                }
                if let Some(lanes) = args.lanes {
                    edit_with(&mut set.edit, EditLink::Lanes, lanes);
                }
                if let Some(mix) = &args.mix {
                    set.mix = mix.clone();
                }
                if let Some(relative) = args.relative {
                    set.relative = relative;
                }
                if tag == "make_vca" {
                    // **a VCA is a track of its own**, with no audio: its
                    // fader, its mute, its solo and its curve's row
                    let mut vca = Track::new(NodeId(fresh), NodeId(fresh + 1));
                    vca.name = Some(args.name.clone().unwrap_or_else(|| {
                        (1..)
                            .map(|n| format!("VCA {n}"))
                            .find(|n| !tracks.iter().any(|t| t.name.as_deref() == Some(n)))
                            .expect("a number no track is called by")
                    }));
                    set.name = None;
                    set.vca = Some(vca.id);
                    tracks.push(vca);
                }
                sets.push(set);
                if tag == "make_vca" {
                    "make a VCA"
                } else {
                    "make a group"
                }
            }
            "set_group" | "remove_group" => {
                let Some(at) = args
                    .group
                    .and_then(|g| sets.iter().position(|s| s.id == NodeId(g)))
                else {
                    return (Some("no such group".into()), Vec::new());
                };
                if tag == "remove_group" {
                    // **a VCA goes with its track**, which has no audio and
                    // is nothing without the set it scales
                    if let Some(vca) = sets.remove(at).vca {
                        tracks.retain(|t| t.id != vca);
                        for set in &mut sets {
                            set.members.retain(|m| *m != vca);
                        }
                    }
                    "remove a group"
                } else {
                    let set = &mut sets[at];
                    if let Some(name) = &args.name {
                        set.name = Some(name.clone()).filter(|n| !n.is_empty());
                    }
                    if let Some(ids) = &args.tracks {
                        let members: Vec<NodeId> = ids.iter().copied().map(NodeId).collect();
                        if !known(&members) {
                            return (Some("a member is no track".into()), Vec::new());
                        }
                        set.members = members;
                    }
                    if let Some(edit) = args.edit {
                        edit_with(&mut set.edit, EditLink::Selection, edit);
                    }
                    if let Some(height) = args.height {
                        edit_with(&mut set.edit, EditLink::Height, height);
                    }
                    if let Some(lanes) = args.lanes {
                        edit_with(&mut set.edit, EditLink::Lanes, lanes);
                    }
                    if let Some(mix) = &args.mix {
                        set.mix = mix.clone();
                    }
                    if let Some(relative) = args.relative {
                        set.relative = relative;
                    }
                    if let Some(active) = args.active {
                        set.active = active;
                    }
                    "set a group"
                }
            }
            _ => return (None, Vec::new()),
        };
        let mut payloads = Vec::new();
        if tracks != self.multitrack().tracks {
            payloads.extend(serde_json::to_value(MultitrackIntent::SetTracks { tracks }).ok());
        }
        payloads.extend(serde_json::to_value(MultitrackIntent::SetLinks { links: sets }).ok());
        self.mixed(payloads, label, out)
    }
}
