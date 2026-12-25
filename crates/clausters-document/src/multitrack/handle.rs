//! **One verb of a multitrack, as JSON** -- the door a client's handle speaks
//! through, the same over the C ABI and wasm.
//!
//! A script holds the multitrack an editor edits, not a copy of it, so what
//! crosses here is a question about one structure or one edit of it: a track,
//! a region, a curve read by its id, the ids a container holds in order, and an
//! edit in the multitrack's vocabulary ([`super::edit`]) applied with the
//! payload that puts it back. Nothing here is a second vocabulary: every write
//! is a [`MultitrackIntent`], so a change made through a handle is the same
//! edit a gesture makes, and can be recorded and undone the same way.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Multitrack;
use super::edit::{self, MultitrackIntent};
use crate::NodeId;
use crate::intent::{Against, Rules};

/// **One verb of a multitrack.** `request` is `{"verb": ...}`:
///
/// - `"state"`: the multitrack, whole.
/// - `"ids"` with `of`: `{"ids": [id]}`, in the order shown --
///   `"tracks"`; `"takeLanes"` with `track`; `"regions"` with `takeLane`, in
///   position order; `"automation"` with `track` or `region`; `"markers"`. A
///   container that is not there answers `{"ids": null}`.
/// - `"track"` with `id`: the track, or `null`.
/// - `"takeLane"` with `id`: `{"track", "takeLane"}` -- the track's id and the
///   take lane -- or `null`.
/// - `"region"` with `id`: `{"track", "takeLane", "region"}`, or `null`.
/// - `"automation"` with `id`: `{"track"?, "region"?, "automation"}` -- which
///   holds it, and the curve -- or `null`.
/// - `"marker"` with `id`: the marker, or `null`.
/// - `"curve"` with `owner` (a track or a region) and `port`: `{"intent"}`,
///   the edit that gives the owner a curve over that port of its strip, or
///   shows the one it has ([`super::target::add_curve`]); `null` when there
///   is nothing to do. Read only: the caller applies the edit, as a hand's
///   menu does.
/// - `"area"` with `op` (`"delete"`, `"insert"`, `"crop"`), `area` and
///   `policies`: `{"intents"}`, the edits that do it in one transaction
///   ([`super::area`]), or `{"error"}` with why it cannot be done. The area
///   is `{"rects"}`, `{"span": [start, end], "tracks"?}` or `{"regions"}`
///   ([`super::area::Named`]); the policies are `{"ripple", "overlap",
///   "follows", "paste"}`, each defaulted. Read only, as `"curve"` is.
/// - `"copy"` with `area` and `follows`: `{"copied"}`, what a clipboard
///   holds ([`crate::clipboard::Content`]). An area named by `regions` is a
///   copy of those regions whole ([`super::copy::copy`]), any other a copy
///   of the area ([`super::copy::copy_area`]).
/// - `"paste"` with `copied`, `at` (seconds), `onto` (a track's index, or
///   the one it came from) and `policies`: `{"intents", "dropped"}`, the
///   edits and the curve rows that found no curve of their port. Read only.
/// - `"relate"` with `op` (`"group"`, `"ungroup"`, `"link"`, `"unique"`) and
///   `regions`: `{"intents"}`, the edits that make those regions one region
///   group, undo their groups, make them linked copies of one another or
///   each read on its own ([`super::regions`]), or `{"error"}`. Read only.
/// - `"retempo"` with `tempo` and `policies`: `{"intents"}`, the edits that
///   make `tempo` the tempo map, each region fixed on beats moved with them
///   and settled by the policies ([`super::beats::retempo`]). Read only.
/// - `"mint"` with `count`: `{"ids": [id]}`, ids nothing in the multitrack
///   names, in order. Minted from what is there: an id an undo took away may
///   come back, which is safe because recording any edit drops the redo that
///   could have brought the old one back.
/// - `"apply"` with `intent`: the edit applied against what the multitrack says
///   now, answering `{"applied", "current"?, "reason"?, "version"}` -- `current` the edit
///   that puts it back, read before this one landed, unless `"inverse": false`
///   -- or `{"error"}` for an intent that does not read.
///
/// Any request may say `"whole": true`, and what it answers is then written
/// **whole** ([`crate::value`]): every field whose default is a value written
/// out, so a client reading a field defaults nothing.
///
/// A request that does not read answers `{"error": ...}`. [`mutates`] says
/// which requests change the multitrack.
pub fn call_json(multitrack: &mut Multitrack, request: &str) -> String {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return json!({"error": "the request is not JSON"}).to_string();
    };
    call_value(multitrack, &request).to_string()
}

/// A handle request decoded at the boundary, shared by every caller.
#[derive(Debug, Deserialize)]
#[serde(tag = "verb", rename_all = "camelCase")]
pub enum Request {
    State,
    Ids {
        #[serde(flatten)]
        container: Container,
    },
    Track {
        id: Option<NodeId>,
    },
    TakeLane {
        id: Option<NodeId>,
    },
    Region {
        id: Option<NodeId>,
    },
    Automation {
        id: Option<NodeId>,
    },
    Marker {
        id: Option<NodeId>,
    },
    Curve {
        owner: Option<NodeId>,
        port: Option<String>,
    },
    Area {
        op: String,
        area: Box<super::area::Named>,
        #[serde(default)]
        policies: super::area::Policies,
    },
    Copy {
        area: Box<super::area::Named>,
        #[serde(default)]
        follows: bool,
    },
    Paste {
        copied: Box<crate::clipboard::Content>,
        at: crate::timebase::Second,
        #[serde(default)]
        onto: Option<usize>,
        #[serde(default)]
        policies: super::area::Policies,
    },
    Relate {
        op: String,
        regions: Vec<NodeId>,
    },
    Retempo {
        tempo: Vec<super::Tempo>,
        #[serde(default)]
        policies: super::area::Policies,
    },
    Mint {
        #[serde(default = "one")]
        count: u64,
    },
    Apply {
        intent: Box<MultitrackIntent>,
        #[serde(default = "yes")]
        inverse: bool,
    },
    #[serde(other)]
    Unknown,
}

/// The container whose ordered ids a handle reads.
#[derive(Debug, Deserialize)]
#[serde(tag = "of", rename_all = "camelCase")]
pub enum Container {
    Tracks,
    TakeLanes {
        track: Option<NodeId>,
    },
    Regions {
        #[serde(rename = "takeLane")]
        take_lane: Option<NodeId>,
    },
    Automation {
        track: Option<NodeId>,
        region: Option<NodeId>,
    },
    Markers,
    #[serde(other)]
    Unknown,
}

fn one() -> u64 {
    1
}
fn yes() -> bool {
    true
}

/// The result of an edit, including its inverse when requested and applied.
#[derive(Debug, Serialize)]
pub struct Applied {
    pub applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<MultitrackIntent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// **The version the multitrack is at after it**: two copies equal before
    /// an edit are equal after it where they say the same.
    pub version: u64,
}

/// Apply a typed intent, reading its inverse before changing the multitrack.
pub fn apply(multitrack: &mut Multitrack, intent: &MultitrackIntent, inverse: bool) -> Applied {
    let current = inverse.then(|| edit::current(multitrack, intent)).flatten();
    let outcome = edit::apply(multitrack, intent, &Against::unstated(), &Rules::none());
    Applied {
        applied: outcome.applied,
        current: current.filter(|_| outcome.applied),
        reason: outcome.reason,
        version: multitrack.version,
    }
}

impl Request {
    /// Execute a decoded request. Mutating callers may use [`apply`] directly
    /// to retain its typed result for history recording.
    pub fn execute(&self, multitrack: &mut Multitrack) -> Value {
        match self {
            Self::State => serde_json::to_value(&*multitrack).unwrap_or(Value::Null),
            Self::Ids { container } => json!({ "ids": container.ids(multitrack) }),
            Self::Track { id } => id.and_then(|id| multitrack.track(id))
                .map_or(Value::Null, |t| serde_json::to_value(t).unwrap_or(Value::Null)),
            Self::TakeLane { id } => id.and_then(|id| multitrack.take_lane(id))
                .map_or(Value::Null, |(track, lane)| json!({"track": track.id, "takeLane": lane})),
            Self::Region { id } => id.and_then(|id| multitrack.locate(id))
                .map_or(Value::Null, |(track, lane, region)| {
                    json!({"track": track.id, "takeLane": lane.id, "region": region})
                }),
            Self::Automation { id } => id.map_or(Value::Null, |id| automation(multitrack, id)),
            Self::Marker { id } => id.and_then(|id| multitrack.markers.iter().find(|m| m.id == id))
                .map_or(Value::Null, |m| serde_json::to_value(m).unwrap_or(Value::Null)),
            Self::Curve { owner, port } => {
                let intent = owner.zip(port.as_deref()).and_then(|(owner, port)| {
                    super::target::add_curve(multitrack, owner, port, None)
                });
                json!({ "intent": intent })
            }
            Self::Area { op, area, policies } => {
                let area = area.area(multitrack);
                let done = match op.as_str() {
                    "delete" => super::area::delete(multitrack, &area, policies),
                    "insert" => super::area::insert(multitrack, &area, policies),
                    "crop" => super::area::crop(multitrack, &area),
                    _ => Err(format!("no area verb {op}")),
                };
                match done {
                    Ok(intents) => json!({ "intents": intents }),
                    Err(error) => json!({ "error": error }),
                }
            }
            Self::Copy { area, follows } => {
                let none = |_| None;
                let copied = match &**area {
                    super::area::Named::Regions { regions } => {
                        super::copy::copy(multitrack, regions, SCRIPT, &none, *follows)
                            .ok_or_else(|| "no region named is here".to_string())
                    }
                    named => super::copy::copy_area(multitrack, &named.area(multitrack), SCRIPT, &none),
                };
                match copied {
                    Ok(copied) => json!({ "copied": copied }),
                    Err(error) => json!({ "error": error }),
                }
            }
            Self::Paste {
                copied,
                at,
                onto,
                policies,
            } => {
                let landing = super::copy::Landing { at: *at, onto: *onto };
                match super::copy::paste(multitrack, copied, landing, SCRIPT, &|_| None, policies) {
                    Ok(pasted) => json!({ "intents": pasted.intents, "dropped": pasted.dropped }),
                    Err(error) => json!({ "error": error }),
                }
            }
            Self::Relate { op, regions } => {
                let done = match op.as_str() {
                    "group" => super::regions::group(multitrack, regions).map(|(intents, _)| intents),
                    "ungroup" => super::regions::ungroup(multitrack, regions),
                    "link" => super::regions::link(multitrack, regions),
                    "unique" => super::regions::unique(multitrack, regions),
                    _ => Err(format!("no relation verb {op}")),
                };
                match done {
                    Ok(intents) => json!({ "intents": intents }),
                    Err(error) => json!({ "error": error }),
                }
            }
            Self::Retempo { tempo, policies } => {
                json!({ "intents": super::beats::retempo(multitrack, tempo, policies) })
            }
            Self::Mint { count } => {
                let first = fresh(multitrack);
                json!({ "ids": (first..first + count).collect::<Vec<_>>() })
            }
            Self::Apply { intent, inverse } => serde_json::to_value(apply(multitrack, intent, *inverse))
                .unwrap_or(Value::Null),
            Self::Unknown => json!({"error": "no such verb"}),
        }
    }
}

/// **What a copy made through this door says it is of**: a script's
/// multitrack names no file behind its sources, so its copies are pasted by
/// the same ids, into the multitrack they name.
const SCRIPT: &str = "script";

/// Execute one decoded handle request, following [`call_json`]'s contract.
pub fn call_value(multitrack: &mut Multitrack, request: &Value) -> Value {
    let whole = request.get("whole").and_then(Value::as_bool) == Some(true);
    match serde_json::from_value::<Request>(request.clone()) {
        Ok(request) if whole => crate::value::wholly(|| request.execute(multitrack)),
        Ok(request) => request.execute(multitrack),
        Err(error) => json!({"error": error.to_string()}),
    }
}

/// Whether `request` changes the multitrack -- for a door that answers a
/// sizing pass and has to leave nothing behind.
pub fn mutates(request: &str) -> bool {
    serde_json::from_str::<Value>(request).is_ok_and(|request| mutates_value(&request))
}

/// Whether a decoded handle request changes the multitrack.
pub fn mutates_value(request: &Value) -> bool {
    request.get("verb").and_then(Value::as_str) == Some("apply")
}

/// An id past everything the multitrack names ([`super::ids::fresh`]).
fn fresh(multitrack: &Multitrack) -> u64 {
    super::ids::fresh(multitrack)
}

/// The ids a container holds, in the order shown, or `None` when it is not
/// there.
impl Container {
    fn ids(&self, multitrack: &Multitrack) -> Option<Vec<u64>> {
        match self {
            Self::Tracks => Some(multitrack.tracks.iter().map(|t| t.id.0).collect()),
            Self::TakeLanes { track } => multitrack
                .track((*track)?)
                .map(|t| t.take_lanes.iter().map(|l| l.id.0).collect()),
            Self::Regions { take_lane } => multitrack
                .take_lane((*take_lane)?)
                .map(|(_, l)| l.regions.iter().map(|r| r.id.0).collect()),
            Self::Automation {
                track: Some(track), ..
            } => multitrack
                .track(*track)
                .map(|t| t.automation.iter().map(|a| a.id.0).collect()),
            Self::Automation { region, .. } => multitrack
                .locate((*region)?)
                .map(|(_, _, r)| r.automation.iter().map(|a| a.id.0).collect()),
            Self::Markers => Some(multitrack.markers.iter().map(|m| m.id.0).collect()),
            Self::Unknown => None,
        }
    }
}

/// The curve with this id and what holds it: `{"track", "automation"}` for a
/// track's, `{"region", "automation"}` for a region's.
fn automation(multitrack: &Multitrack, id: NodeId) -> Value {
    for track in &multitrack.tracks {
        if let Some(curve) = track.automation.iter().find(|a| a.id == id) {
            return json!({"track": track.id, "automation": curve});
        }
        for region in track.take_lanes.iter().flat_map(|l| l.regions.iter()) {
            if let Some(curve) = region.automation.iter().find(|a| a.id == id) {
                return json!({"region": region.id, "automation": curve});
            }
        }
    }
    Value::Null
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::Window;
    use crate::multitrack::{Content, Marker, Region, TakeLane, Track};
    use crate::timebase::Second;
    use crate::{Lifetime, SourceId, SourceRef};

    fn multitrack() -> Multitrack {
        let mut lane = TakeLane::new(NodeId(2));
        lane.place(Region::new(
            NodeId(3),
            Second(1.0),
            Second(2.0),
            Content::window(Window {
                source: SourceRef {
                    source: SourceId(9),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 2.0,
            }),
        ));
        let mut track = Track::new(NodeId(1), NodeId(2)).named("drums");
        track.take_lanes = vec![lane];
        let mut mt = Multitrack::new();
        mt.tracks.push(track);
        mt.add_marker(Marker::new(NodeId(40), Second(0.5)));
        mt
    }

    /// A lookup asked whole writes every default a value; asked plainly, it
    /// leaves them out, as the multitrack is written.
    #[test]
    fn a_lookup_asked_whole_writes_every_default() {
        let mut mt: Multitrack = serde_json::from_value(json!({"tracks": [{"id": 1}]})).unwrap();
        let plain = call(&mut mt, json!({"verb": "track", "id": 1}));
        assert!(plain.get("muted").is_none());
        let whole = call(&mut mt, json!({"verb": "track", "id": 1, "whole": true}));
        assert_eq!(whole["muted"], json!(false));
        assert_eq!(whole["level"], json!(1.0));
        assert_eq!(whole["channels"], json!(2));
        let state = call(&mut mt, json!({"verb": "state", "whole": true}));
        assert_eq!(state["version"], json!(crate::FIRST_VERSION));
        assert_eq!(state["defaults"]["crossfade"], json!(true));
        assert_eq!(
            state["defaults"]["fade"]["length"],
            json!(super::super::DEFAULT_FADE)
        );
        assert_eq!(
            call(&mut mt, json!({"verb": "state"})),
            json!({"tracks": [{"id": 1}]})
        );
    }

    /// **The area's verbs answer their edits**, read only: a delete over a
    /// range, a copy of it and its paste.
    #[test]
    fn the_area_verbs_answer_their_edits() {
        let mut mt = multitrack();
        let deleted = call(
            &mut mt,
            json!({"verb": "area", "op": "delete", "area": {"span": [1.5, 2.0]},
                   "policies": {"ripple": "all"}}),
        );
        let intents = deleted["intents"].as_array().expect("edits");
        assert!(intents.iter().any(|i| i["intent"] == json!("settakelane")));
        assert_eq!(
            mt.tracks[0].take_lanes[0].regions.len(),
            1,
            "nothing applied"
        );
        let copied = call(
            &mut mt,
            json!({"verb": "copy", "area": {"span": [1.0, 2.0], "tracks": [1]}}),
        );
        assert_eq!(copied["copied"]["kind"], json!("regions"));
        assert_eq!(copied["copied"]["span"], json!(1.0));
        let pasted = call(
            &mut mt,
            json!({"verb": "paste", "copied": copied["copied"], "at": 4.0,
                   "policies": {"paste": "insert"}}),
        );
        assert!(pasted["intents"].as_array().is_some_and(|i| !i.is_empty()));
        assert_eq!(pasted["dropped"], json!([]));
        let refused = call(
            &mut mt,
            json!({"verb": "area", "op": "crop", "area": {"span": [2.0, 2.0]}}),
        );
        assert!(refused["error"].is_string());
    }

    /// **A curve asked for by its owner and port** answers the edit that
    /// makes it, and applying that edit is the caller's.
    #[test]
    fn a_curve_is_asked_for_by_its_owner_and_port() {
        let mut mt = multitrack();
        let asked = call(&mut mt, json!({"verb": "curve", "owner": 1, "port": "pan"}));
        assert_eq!(asked["intent"]["intent"], json!("settracks"));
        assert!(mt.tracks[0].automation.is_empty(), "nothing applied");
        let none = call(
            &mut mt,
            json!({"verb": "curve", "owner": 1, "port": "nope"}),
        );
        assert_eq!(none, json!({"intent": null}));
        let whole = call(&mut mt, json!({"verb": "track", "id": 1, "whole": true}));
        assert_eq!(
            (whole["pan"].clone(), whole["width"].clone()),
            (json!(0.0), json!(1.0))
        );
    }

    fn call(mt: &mut Multitrack, request: Value) -> Value {
        serde_json::from_str(&call_json(mt, &request.to_string())).unwrap()
    }

    /// **A structure is read by its id**, with the ids of what holds it, and a
    /// container lists what it holds in the order shown.
    #[test]
    fn a_region_is_read_with_where_it_is() {
        let mut mt = multitrack();
        let found = call(&mut mt, json!({"verb": "region", "id": 3}));
        assert_eq!(found["track"], 1);
        assert_eq!(found["takeLane"], 2);
        assert_eq!(found["region"]["position"], 1.0);
        assert_eq!(
            call(
                &mut mt,
                json!({"verb": "ids", "of": "regions", "takeLane": 2})
            )["ids"],
            json!([3])
        );
        assert_eq!(
            call(
                &mut mt,
                json!({"verb": "ids", "of": "takeLanes", "track": 7})
            )["ids"],
            Value::Null,
            "no such track"
        );
        assert_eq!(
            call(&mut mt, json!({"verb": "track", "id": 99})),
            Value::Null
        );
    }

    /// **An edit answers the edit that puts it back**, read before it landed.
    #[test]
    fn an_edit_answers_its_inverse() {
        let mut mt = multitrack();
        let moved = call(
            &mut mt,
            json!({"verb": "apply", "intent": {
                "intent": "placeregion", "region": 3, "track": 1, "take_lane": 2,
                "position": 4.0}}),
        );
        assert_eq!(moved["applied"], true);
        assert_eq!(moved["current"]["position"], 1.0);
        assert_eq!(mt.locate(NodeId(3)).unwrap().2.position, Second(4.0));
        let back = call(
            &mut mt,
            json!({"verb": "apply", "intent": moved["current"]}),
        );
        assert_eq!(back["applied"], true);
        assert_eq!(mt.locate(NodeId(3)).unwrap().2.position, Second(1.0));
        assert!(mutates(r#"{"verb": "apply"}"#) && !mutates(r#"{"verb": "state"}"#));
    }

    /// **A minted id is one nothing names** -- past the markers as well.
    #[test]
    fn minted_ids_are_past_everything_named() {
        let mut mt = multitrack();
        assert_eq!(
            call(&mut mt, json!({"verb": "mint", "count": 2}))["ids"],
            json!([41, 42])
        );
    }
}
