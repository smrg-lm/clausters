//! **The effects of the multitrack, in its window**: the panel of the shared
//! component ([`crate::effects`]) right of the tracks (View > Effects), over
//! the chain of the master, of a track or of the box held, and the verbs a
//! script and the Effects menu call over any chain.
//!
//! Every change of a chain is one edit, `SetEffects` stating it whole, so a
//! hand's insert, a script's value and a paste of settings are each one
//! entry of the history and are saved with the multitrack. What the panel
//! shows (the browser's filters, the chain chosen, the effect chosen, its
//! page) is the window's and enters no history.

use super::*;
use crate::effects::{COPY_EFFECT, PASTE_EFFECT_VERB, REPLACE_EFFECT, Said, Source, View};
use clausters_core::graphs::plugin_catalog;
use clausters_document::NodeId;
use clausters_document::multitrack::effects::INSTRUMENT;
use clausters_document::multitrack::nodes::LeftOut;
use clausters_document::multitrack::parameters::Parameter;
use clausters_document::multitrack::routing::mint_send;
use clausters_document::multitrack::target::ControlFacts;
use clausters_document::multitrack::{Bus, ChainOwner, Effect, Send, Tap};
use clausters_editing::playback::EffectReading;

/// The effects' panel, View > Effects.
pub const EFFECTS_PANEL: &str = "effects";

/// What the chain of a frozen track says of itself.
const FROZEN: &str = "The track is frozen: it plays its render, and what changes here is \
                      heard once it is unfrozen.";

/// **The effects' verbs**, by name: the chain the panel shows, each edit
/// of a chain and a track's instrument, which a script names with its numbers
/// in one object (`owner`, `track`, `def`, `effect`, `to`, `control`, `value`,
/// `bypass`, `into`, `bus`, `preset`).
pub const EFFECTS_VERBS: &[&str] = &[
    SHOW_EFFECTS,
    "insert_effect",
    "remove_effect",
    "move_effect",
    "bypass_effect",
    BYPASS_EFFECTS,
    "set_effect",
    SIDECHAIN_VERB,
    "copy_effects",
    COPY_EFFECT,
    PASTE_EFFECT_VERB,
    REPLACE_EFFECT,
    "open_effect_editor",
    "set_instrument",
    "save_preset",
    "load_preset",
];

/// The verb that shows a chain in the effects' panel: the button of a track's
/// header, of a box's name line and of a strip.
pub const SHOW_EFFECTS: &str = "show_effects";

/// The verb that bypasses a whole chain, or lets it be heard again: an entry
/// of a track's menu and of a box's.
pub const BYPASS_EFFECTS: &str = "bypass_effects";

/// The verb that says what feeds an effect's sidechain.
pub const SIDECHAIN_VERB: &str = "set_sidechain";

/// The choice of whose chain the panel shows.
const OWNER: &str = "fx:owner";

/// **Every widget of the effects' panel, by name**, for the holder to
/// number with its dialogs.
#[must_use]
pub fn effects_names() -> Vec<String> {
    let mut names = crate::effects::names();
    names.push(OWNER.to_string());
    names
}

/// **What an effects' verb is handed by a script**, beside its name.
#[derive(Debug, Clone, Default, serde::Deserialize)]
struct Args {
    /// The chain: `"master"`, `{"track": id}` or `{"region": id}`; the one
    /// the panel shows when none is named.
    #[serde(default)]
    owner: Option<ChainOwner>,
    /// The track whose instrument is set, or that feeds a sidechain.
    #[serde(default)]
    track: Option<u64>,
    /// The bus that feeds a sidechain.
    #[serde(default)]
    bus: Option<u64>,
    /// The def an insert adds.
    #[serde(default)]
    def: Option<String>,
    /// What an insert's effect is called, when not its def's name.
    #[serde(default)]
    name: Option<String>,
    /// The effect, by its id in its chain.
    #[serde(default)]
    effect: Option<u64>,
    /// Where a move puts it, or where an insert does: its place in the
    /// chain, from the first.
    #[serde(default)]
    to: Option<usize>,
    /// The control a set writes.
    #[serde(default)]
    control: Option<String>,
    /// The value it writes.
    #[serde(default)]
    value: Option<f64>,
    /// A bypass's state; the other one when none is given.
    #[serde(default)]
    bypass: Option<bool>,
    /// The chain a copy appends to.
    #[serde(default)]
    into: Option<ChainOwner>,
    /// The preset an effect's settings are kept as, or taken from.
    #[serde(default)]
    preset: Option<String>,
}

impl MultitrackEditor {
    /// Whether the effects' panel is shown.
    #[must_use]
    pub fn effects_panel(&self) -> bool {
        self.effects_panel
    }

    /// **The catalog the effects' panel browses**, as the engine read its
    /// def store: each row a def's entry with its `controls`.
    pub fn set_catalog(&mut self, catalog: Vec<Value>) {
        self.fx.catalog = catalog;
    }

    /// **The presets the effects' panel lists**, by def, as the data folder
    /// keeps them.
    pub fn set_presets(&mut self, presets: clausters_document::multitrack::presets::ByDef) {
        self.fx.presets = presets;
    }

    /// **Whether `event` reads or gives an effect's settings whole**
    /// ([`crate::effects::asks_settings`]).
    pub(crate) fn asks_settings(&self, event: &Event) -> bool {
        let widget = event.args.first().map_or(0, crate::turn::int);
        let said = |at: usize| event.args.get(at).and_then(Value::as_str).unwrap_or("");
        // an entry of a menu is the verb it names
        let tag = match said(3) {
            "menu" => said(4),
            tag => tag,
        };
        event.addr == "/gui_event" && crate::effects::asks_settings(self.dialogs.name(widget), tag)
    }

    /// **The effects the last sound left out**, each with why: what the chain
    /// shows as not heard.
    pub fn set_unplayed(&mut self, unplayed: Vec<LeftOut>) {
        self.fx_unplayed = unplayed;
    }

    /// **What each sounding effect says of its gain**, by the chain that
    /// holds it. Whether it changed what a view reads, as
    /// [`Self::set_curve_buses`] answers: the panel's, while it is shown.
    pub fn set_effect_readings(&mut self, readings: Vec<(ChainOwner, EffectReading)>) -> bool {
        let changed = self.effects_panel && readings != self.effect_readings;
        self.effect_readings = readings;
        changed
    }

    /// **The controls of the tracks' and the boxes' effects a curve may
    /// drive**, as flat `owner port label` triples (`port` is
    /// `fx/<id>/<control>`): what the menu over a track or a box offers a
    /// curve over beside its strip's ports. The catalog says what controls a
    /// def has, so a def it does not hold offers none. What each is worth is
    /// not said, so a value that moves leaves the menu as it is.
    pub(super) fn fx_ports(&self) -> Value {
        let multitrack = self.multitrack();
        let mut rows = Vec::new();
        let mut add = |owner: NodeId, chain: &[Effect]| {
            for effect in chain {
                let name = effect.name.clone().unwrap_or_else(|| effect.def.clone());
                for control in self.fx.controls_of(&effect.def) {
                    if !crate::effects::sets(effect, &control) {
                        continue;
                    }
                    rows.extend([
                        json!(owner.0.to_string()),
                        json!(format!("fx/{}/{}", effect.id, control.name)),
                        json!(curve_name(control.label(), &name)),
                    ]);
                }
            }
        };
        for track in &multitrack.tracks {
            add(track.id, track.instrument.as_slice());
            add(track.id, &track.effects);
            for region in track.take_lanes.iter().flat_map(|lane| &lane.regions) {
                add(region.id, &region.effects);
            }
        }
        Value::Array(rows)
    }

    /// **What the catalog says of the control `port` of `owner`**, for a curve
    /// over it: the value its def leaves it at, the range it is drawn over
    /// and its name, as the menu that offers the curve calls it; `None` for a
    /// port of no effect's.
    pub(super) fn control_facts(&self, owner: NodeId, port: &str) -> Option<ControlFacts> {
        let (effect, control) = port.strip_prefix("fx/")?.split_once('/')?;
        let effect: u64 = effect.parse().ok()?;
        let multitrack = self.multitrack();
        let effect = multitrack
            .effect(ChainOwner::Track(owner), effect)
            .or_else(|| multitrack.effect(ChainOwner::Region(owner), effect))?;
        let controls = self.fx.controls_of(&effect.def);
        let control = controls.iter().find(|c| c.name == control)?;
        let (min, max, exp) = control.range();
        let name = effect.name.as_deref().unwrap_or(&effect.def);
        Some(ControlFacts {
            value: control.default,
            range: Some((min, max)),
            exp,
            step: control.stepped().then(|| control.step()),
            name: Some(curve_name(control.label(), name)),
        })
    }

    /// **Whose chain the panel shows**, and what it is called: the master,
    /// each track with a strip for it to work on (a folder that does not sum
    /// and a VCA have none), and the box held first.
    pub(super) fn chain_owners(&self) -> Vec<(String, ChainOwner)> {
        let multitrack = self.multitrack();
        let mut owners = vec![("Master".to_string(), ChainOwner::Master)];
        for (i, track) in multitrack.tracks.iter().enumerate() {
            if !track.has_strip()
                || clausters_document::multitrack::links::is_vca(&multitrack, track.id)
            {
                continue;
            }
            let name = track
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Track {}", i + 1));
            owners.push((name, ChainOwner::Track(track.id)));
        }
        let mut regions: Vec<NodeId> = self.held.first().copied().into_iter().collect();
        if let Some(ChainOwner::Region(id) | ChainOwner::Processes(id)) = self.fx_owner
            && !regions.contains(&id)
        {
            regions.push(id);
        }
        for id in regions {
            if let Some((_, _, region)) = multitrack.locate(id) {
                let name = region.name.clone().unwrap_or_else(|| format!("{}", id.0));
                owners.push((format!("Box {name}"), ChainOwner::Region(id)));
                // what an offline process applied, rendered over its source
                if region.content.source().is_some() {
                    owners.push((format!("Box {name}: processes"), ChainOwner::Processes(id)));
                }
            }
        }
        owners
    }

    /// **The chain the panel shows**: the one it was asked for. With none
    /// asked for, or its owner gone, the track in hand's, else the first
    /// track's; the master's only where there is no track, since what goes
    /// into it is heard over every one.
    fn shown_chain(&self) -> (ChainOwner, String, Vec<Effect>) {
        let owners = self.chain_owners();
        let of = |owner: ChainOwner| owners.iter().find(|(_, o)| *o == owner);
        let track = || {
            let mut tracks = owners.iter();
            tracks.find(|(_, o)| matches!(o, ChainOwner::Track(_)))
        };
        let (name, owner) = (self.fx_owner.and_then(of))
            .or_else(|| of(self.track_in_hand()?))
            .or_else(track)
            .unwrap_or(&owners[0])
            .clone();
        let chain = self.rows_of(owner).unwrap_or_default();
        (owner, name, chain)
    }

    /// The chain of the first track the hand holds that has one, by its header
    /// or by a box of it.
    fn track_in_hand(&self) -> Option<ChainOwner> {
        let held = self.held_tracks();
        let owners = self.chain_owners().into_iter().map(|(_, owner)| owner);
        owners
            .filter(|owner| matches!(owner, ChainOwner::Track(id) if held.contains(id)))
            .min_by_key(|owner| held.iter().position(|id| *owner == ChainOwner::Track(*id)))
    }

    /// **The panel opens over the track in hand**: with none, over the chain
    /// it showed last.
    pub(super) fn chain_of_the_hand(&mut self) {
        if let Some(owner) = self.track_in_hand() {
            self.chain_chosen(owner);
        }
    }

    /// Track `track` of `multitrack`'s instrument as a row over its effects,
    /// where it plays notes. The multitrack is the caller's, who holds its
    /// guard already.
    pub(super) fn instrument_row(&self, multitrack: &Multitrack, track: NodeId) -> Option<Effect> {
        multitrack.instrument_row(track, |source| self.sequence(source).is_some())
    }

    /// **The rows of `owner`'s chain**: its effects, under a track's
    /// instrument where it plays notes. `None` for a chain nothing holds.
    pub(super) fn rows_of(&self, owner: ChainOwner) -> Option<Vec<Effect>> {
        let multitrack = self.multitrack();
        let chain = multitrack.chain(owner)?;
        let instrument = match owner {
            ChainOwner::Track(id) => self.instrument_row(&multitrack, id),
            _ => None,
        };
        Some(
            instrument
                .into_iter()
                .chain(chain.iter().cloned())
                .collect(),
        )
    }

    /// **The panel is to show `owner`'s chain**, its first effect chosen, or
    /// its instrument where it has none.
    pub(super) fn chain_chosen(&mut self, owner: ChainOwner) {
        let rows = self.rows_of(owner).unwrap_or_default();
        self.fx_owner = Some(owner);
        let first = crate::effects::first_effect(&rows);
        self.fx
            .choose(&rows, first.min(rows.len().saturating_sub(1)));
    }

    /// Whether `owner` is a track that is played from a render of itself, its
    /// chain in the render.
    fn plays_a_render(&self, owner: ChainOwner) -> bool {
        let ChainOwner::Track(track) = owner else {
            return false;
        };
        let multitrack = self.multitrack();
        multitrack.track(track).is_some_and(|t| t.frozen.is_some())
    }

    /// **What the effects' panel's composition depends on**, while it is
    /// shown: the chain it shows, its effects (a row each) and the ones that
    /// are not heard. A value is a correction, and so are the chains it offers
    /// ([`Self::chains_choice`]); a row is a widget, so a chain an undo changed
    /// is a panel composed again ([`Self::panels_layout`]).
    pub(super) fn effects_layout(&self) -> Option<String> {
        if !self.effects_panel || !self.has_document() {
            return None;
        }
        let (owner, _, chain) = self.shown_chain();
        let rows: Vec<_> = chain.iter().map(crate::effects::row_of).collect();
        let frozen = self.plays_a_render(owner);
        let sources = self.sidechain_sources(owner);
        Some(format!(
            "{owner:?} {rows:?} {frozen} {:?} {sources:?}",
            self.fx_unplayed
        ))
    }

    /// The chains the panel offers, as its choice's props.
    fn chains_offered(&self) -> Value {
        let (owner, _, _) = self.shown_chain();
        let owners = self.chain_owners();
        let index = owners.iter().position(|(_, o)| *o == owner).unwrap_or(0);
        let names: Vec<String> = owners.into_iter().map(|(name, _)| name).collect();
        json!({"options": names, "index": index})
    }

    /// **The panel's choice told the chains there are**, while it is shown:
    /// the box held is one of them, so it follows the hand, and the window is
    /// not composed again for what the hand holds.
    pub(super) fn chains_choice(&self) -> Option<Correction> {
        if !self.effects_panel || !self.has_document() {
            return None;
        }
        Some(Correction {
            widget: i64::from(*self.dialogs.ids.get(OWNER)?),
            props: self.chains_offered(),
        })
    }

    /// **The effects' panel's section**, or `None` when it is hidden or
    /// the holder numbered none of its widgets.
    pub(super) fn effects_contents(&self) -> Option<Vec<Value>> {
        if !self.effects_panel || !self.has_document() || !self.dialogs.ids.contains_key(OWNER) {
            return None;
        }
        let (owner, name, chain) = self.shown_chain();
        let mut choice = self.chains_offered();
        choice["type"] = json!("choice");
        choice["id"] = json!(self.dialogs.ids.get(OWNER));
        let unheard: Vec<String> = (self.fx_unplayed.iter())
            .filter(|left| left.holder == owner)
            .filter_map(|left| {
                let effect = chain.iter().find(|e| e.id == left.effect)?;
                Some(format!("{}: {}", crate::effects::called(effect), left.why))
            })
            .collect();
        let view = |effect: u64, control: &str| self.view_of(owner, effect, control);
        let mut parts = self.fx.sections(
            &self.dialogs.ids,
            &name,
            &chain,
            &self.sidechain_sources(owner),
            &view,
        );
        if !unheard.is_empty() {
            let said = format!("Not heard. {}.", unheard.join("; "));
            parts[1].1.push(crate::forms::help(&said));
        }
        if self.plays_a_render(owner) {
            parts[1].1.insert(0, crate::forms::help(FROZEN));
        }
        let mut all: Vec<(&str, Vec<Value>)> = vec![("", vec![choice])];
        all.extend(parts.iter().map(|(t, w)| (t.as_str(), w.clone())));
        crate::panels::parted(all)
    }

    /// **What the effects' panel is corrected with**, when the chain it
    /// shows moved.
    #[must_use]
    pub fn effects_corrections(&self) -> Vec<Correction> {
        if !self.effects_panel || !self.has_document() {
            return Vec::new();
        }
        let (owner, _, chain) = self.shown_chain();
        let view = |effect: u64, control: &str| self.view_of(owner, effect, control);
        let sources = self.sidechain_sources(owner);
        let shown = self
            .fx
            .corrections(&self.dialogs.ids, &chain, &sources, &view);
        let mut corrections = crate::parameters::stated_apart(shown);
        corrections.extend(self.chains_choice());
        corrections
    }

    /// **The parameters the effects' panel shows**, while it is: the controls
    /// of the effect chosen. A region's processes have none, since a value of
    /// theirs is a render.
    pub(super) fn effects_parameters(&self) -> Vec<Parameter> {
        if !self.effects_panel {
            return Vec::new();
        }
        let (owner, _, chain) = self.shown_chain();
        if matches!(owner, ChainOwner::Processes(_)) {
            return Vec::new();
        }
        let Some((effect, controls)) = self.fx.controls_shown(&chain) else {
            return Vec::new();
        };
        controls
            .iter()
            .map(|control| Parameter::effect(owner, effect, &control.name))
            .collect()
    }

    /// **A widget of the effects' panel spoke**: `None` for a widget that
    /// is not the panel's.
    pub(super) fn effects_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.dialogs.name(widget)?.to_string();
        if name == OWNER {
            let index = crate::turn::spoken_number(tag, values)?;
            let owners = self.chain_owners();
            let at = (index.round().max(0.0) as usize).min(owners.len() - 1);
            self.chain_chosen(owners[at].1);
            out.restructure = true;
            return Some((None, Vec::new()));
        }
        let (owner, _, chain) = self.shown_chain();
        // the panel's state is told what it said while the window is read
        let mut fx = std::mem::take(&mut self.fx);
        let said = fx.said(&name, tag, values, &chain, &self.sidechain_sources(owner));
        self.fx = fx;
        let said = said?;
        Some(match said {
            Said::Shown { restructure } => {
                out.restructure |= restructure;
                (None, Vec::new())
            }
            Said::Chain(effects, label) => {
                let reshapes = crate::effects::reshapes(&chain, &effects);
                self.chain_edited(owner, effects, label, reshapes, out)
            }
            Said::Refused(why) => (Some(why), Vec::new()),
            Said::Sidechain { effect, source } => self.sidechain_fed(owner, effect, source, out),
            Said::Editor { effect } => {
                out.plugin_editor = Some((owner, effect));
                (None, Vec::new())
            }
            Said::Keep(preset) => {
                out.preset = Some(preset);
                out.restructure = true;
                (None, Vec::new())
            }
        })
    }

    /// **What control `control` of effect `effect` in `owner`'s chain shows**: its
    /// parameter, as every other view of it does ([`super::parameters`]); the
    /// chain's own value over a region's processes, which a render applies.
    fn view_of(&self, owner: ChainOwner, effect: u64, control: &str) -> View {
        if matches!(owner, ChainOwner::Processes(_)) {
            return View::default();
        }
        if [plugin_catalog::REDUCTION, crate::effects::GIVEN].contains(&control) {
            let mut readings = self.effect_readings.iter();
            let said = readings.find(|(o, said)| *o == owner && said.id == effect);
            return View {
                reads: said.and_then(|(_, said)| crate::effects::read_of(said, control)),
                ..View::default()
            };
        }
        let parameter = Parameter::effect(owner, effect, control);
        View {
            reads: None,
            driven: self.driven(&parameter),
            follows: self.in_every_note(&parameter),
            shows: Some(self.shows_port(parameter)),
        }
    }

    /// **Chain `owner` is `effects` now**: one edit, labelled `label`, or by
    /// what it changed ([`crate::effects::done`]).
    fn chain_edited(
        &mut self,
        owner: ChainOwner,
        effects: Vec<Effect>,
        label: Option<&str>,
        reshapes: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // an id a snapshot or a curve still names is not given again, and
        // the effect chosen is the same one by the id it takes
        let fresh = self
            .multitrack()
            .with_ids_of_its_own(owner, effects.clone());
        if self.shown_chain().0 == owner
            && let Some(at) = self.fx.selected.and_then(|id| {
                let mut chain = effects.iter();
                chain.position(|e| e.id == id)
            })
        {
            self.fx.selected = Some(fresh[at].id);
        }
        let mut effects = fresh;
        // **what an effect listens to is of where it is**: one brought from
        // elsewhere keeps its sidechain only where that bus is there to hear
        let alone = matches!(owner, ChainOwner::Processes(_));
        let buses: Vec<NodeId> = self.multitrack().buses.iter().map(|b| b.id).collect();
        for effect in &mut effects {
            effect.sidechain = (effect.sidechain).filter(|bus| !alone && buses.contains(bus));
        }
        // **a region's processes are a render** over what it read before
        // the first of them, which lands as its own entry
        if let ChainOwner::Processes(region) = owner {
            out.render = Some(Box::new(crate::multitrack::rendering::Asked::Process {
                region,
                processes: effects,
            }));
            return (None, Vec::new());
        }
        let held = self.rows_of(owner).unwrap_or_default();
        let label = label.map_or_else(|| self.fx.done(&held, &effects), str::to_string);
        out.states_given = crate::effects::states_given(&held, &effects)
            .into_iter()
            .flat_map(|(_, states)| states)
            .flatten()
            .collect();
        let mut payloads = Vec::new();
        if let ChainOwner::Track(track) = owner
            && crate::effects::first_effect(&effects) == 1
        {
            let chosen = Some(effects.remove(0)).filter(|i| !i.def.is_empty());
            let held = self
                .multitrack()
                .track(track)
                .and_then(|t| t.instrument.clone());
            if chosen != held {
                payloads.extend(self.tracks_with(track, |t| t.instrument = chosen));
            }
        }
        if payloads.is_empty() || self.multitrack().chain(owner) != Some(&effects) {
            let set = MultitrackIntent::SetEffects { owner, effects };
            payloads.push(serde_json::to_value(set).unwrap_or_default());
        }
        // a quick link sharing inserts carries the chain, as a stored set does
        self.quick_mix(&mut payloads);
        self.leave_unheard(&mut payloads);
        let (reason, mut corrections) = self.edited(payloads, label, out);
        // a chain of other rows is a panel drawn again; a value set is
        // corrected in place
        out.restructure |= reshapes;
        corrections.extend(self.effects_corrections());
        (reason, corrections)
    }

    /// **What `payloads` leave with nothing listening to it goes with them**
    /// ([`routing::leave_unheard`]): the bus an effect listened to, and the
    /// send made for it.
    fn leave_unheard(&self, payloads: &mut Vec<serde_json::Value>) {
        use clausters_document::multitrack::{edit, routing};
        let before = self.multitrack().clone();
        let mut after = before.clone();
        for payload in payloads.iter() {
            let Ok(intent) = serde_json::from_value::<MultitrackIntent>(payload.clone()) else {
                return;
            };
            edit::apply(
                &mut after,
                &intent,
                &clausters_document::Against::unstated(),
                &clausters_document::Rules::none(),
            );
        }
        let (tracks, buses) = (after.tracks.clone(), after.buses.clone());
        routing::leave_unheard(&before, &mut after);
        if after.buses == buses {
            return;
        }
        let buses = MultitrackIntent::SetBuses { buses: after.buses };
        payloads.extend(serde_json::to_value(buses));
        if after.tracks != tracks {
            let tracks = after.tracks;
            payloads.extend(serde_json::to_value(MultitrackIntent::SetTracks { tracks }));
        }
    }

    /// **What may feed the sidechain of an effect of `owner`'s chain**: the
    /// buses, then the tracks, each by a send of its own. None for a region's
    /// processes, whose render is of that region alone.
    fn sidechain_sources(&self, owner: ChainOwner) -> Vec<(String, Source)> {
        if matches!(owner, ChainOwner::Processes(_)) {
            return Vec::new();
        }
        // the multitrack let go before the chains' owners read it again
        let buses: Vec<(String, Source)> = {
            let multitrack = self.multitrack();
            let names = super::mixer_panel::bus_labels(&multitrack.buses);
            let fed: std::collections::BTreeSet<_> = (multitrack.tracks.iter())
                .flat_map(|t| clausters_document::multitrack::routing::writes(&multitrack, t))
                .collect();
            let said = names.into_iter().zip(&multitrack.buses).map(|(name, bus)| {
                let name = match fed.contains(&bus.id) {
                    true => name,
                    false => format!("{name} (nothing feeds it)"),
                };
                (name, Source::Bus(bus.id))
            });
            said.collect()
        };
        let tracks = self.chain_owners().into_iter().filter_map(|(name, of)| {
            let ChainOwner::Track(id) = of else {
                return None;
            };
            (of != owner).then(|| (format!("Track: {name}"), Source::Track(id)))
        });
        buses.into_iter().chain(tracks).collect()
    }

    /// **Effect `effect` of `owner`'s chain listens to `source`**, or to what
    /// it is given with none. One edit.
    ///
    /// A track feeds it by a send: one it has already to a bus no track is
    /// fed by, else a new one, before its fader so that neither its fader,
    /// its mute nor a solo elsewhere silences what the effect listens to, to a
    /// new bus as wide as it is.
    fn sidechain_fed(
        &mut self,
        owner: ChainOwner,
        effect: u64,
        source: Option<Source>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let refused = |why: &str| (Some(why.to_string()), Vec::new());
        if matches!(owner, ChainOwner::Processes(_)) {
            return refused("a region's processes listen to the region alone");
        }
        let (mut tracks, mut buses, fresh, effects) = {
            let multitrack = self.multitrack();
            (
                multitrack.tracks.clone(),
                multitrack.buses.clone(),
                clausters_document::multitrack::ids::fresh(&multitrack),
                multitrack.chain(owner).cloned(),
            )
        };
        let Some(mut effects) = effects else {
            return refused("no such chain");
        };
        let Some(held) = effects.iter_mut().find(|e| e.id == effect) else {
            return (
                Some(format!("the chain holds no effect {effect}")),
                Vec::new(),
            );
        };
        if self.fx.sidechain(&held.def).is_none() {
            return (Some(format!("{:?} has no sidechain", held.def)), Vec::new());
        }
        let mut payloads = Vec::new();
        held.sidechain = match source {
            None => None,
            Some(Source::Bus(id)) if buses.iter().any(|bus| bus.id == id) => Some(id),
            Some(Source::Bus(_)) => return refused("no such bus"),
            Some(Source::Track(id)) => {
                if owner == ChainOwner::Track(id) {
                    return refused("a track does not feed a sidechain of its own effects");
                }
                let sends = |(_, of): &(String, ChainOwner)| *of == ChainOwner::Track(id);
                let Some((name, _)) = self.chain_owners().into_iter().find(sends) else {
                    return refused("no such track, or one with no strip to send from");
                };
                let feeds: Vec<NodeId> = tracks.iter().filter_map(|t| t.feed.bus()).collect();
                let track = tracks.iter_mut().find(|t| t.id == id).expect("found above");
                let sent = track.sends.iter().map(|send| send.to);
                let there = sent
                    .filter(|to| !feeds.contains(to))
                    .find(|to| buses.iter().any(|bus| bus.id == *to));
                if there.is_none() {
                    let bus = NodeId(fresh);
                    let width = track
                        .channels
                        .clamp(1, clausters_document::multitrack::MAX_BUS_CHANNELS);
                    let mut send = Send::new(mint_send(&track.sends), bus);
                    send.tap = Tap::PreFader;
                    track.sends.push(send);
                    buses.push(Bus::new(bus, width).named(format!("Sidechain {name}")));
                    let made = [
                        MultitrackIntent::SetBuses { buses },
                        MultitrackIntent::SetTracks { tracks },
                    ];
                    let made = made.iter().map(serde_json::to_value);
                    payloads.extend(made.filter_map(Result::ok));
                }
                there.or(Some(NodeId(fresh)))
            }
        };
        let set = MultitrackIntent::SetEffects { owner, effects };
        payloads.push(serde_json::to_value(set).unwrap_or_default());
        self.quick_mix(&mut payloads);
        self.leave_unheard(&mut payloads);
        let (reason, mut corrections) = self.edited(payloads, "feed a sidechain".into(), out);
        out.restructure = true;
        corrections.extend(self.effects_corrections());
        (reason, corrections)
    }

    /// **What plays track `track`'s notes is `def` now**, called `name`; the
    /// default where none is named. A track fed by a bus plays no note.
    fn set_instrument(
        &mut self,
        track: NodeId,
        def: Option<&str>,
        name: Option<String>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(feed) = self.multitrack().track(track).map(|t| t.feed) else {
            return (Some("no such track".into()), Vec::new());
        };
        if feed != clausters_document::multitrack::Feed::Regions {
            let why = "the track is fed by a bus and plays no notes";
            return (Some(why.into()), Vec::new());
        }
        let owner = ChainOwner::Track(track);
        let effects = self.multitrack().chain(owner).cloned().unwrap_or_default();
        let mut rows = vec![match def.filter(|def| !def.is_empty()) {
            Some(def) => Effect {
                name,
                ..self.fx.instrument(def)
            },
            None => Effect::new(INSTRUMENT, ""),
        }];
        rows.extend(effects);
        self.chain_edited(owner, rows, Some("set an instrument"), true, out)
    }

    /// **An effects' verb**, from the window or a script.
    pub(super) fn effects_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let args: Args = verb_args(values).unwrap_or_default();
        let owner = args.owner.unwrap_or_else(|| self.shown_chain().0);
        if tag == SHOW_EFFECTS {
            if self.multitrack().chain(owner).is_none() {
                return (Some("no such chain".into()), Vec::new());
            }
            return self.show_chain(owner, crate::effects::EFFECTS, out);
        }
        if tag == "set_instrument" {
            let named = args.track.map(NodeId).or(match owner {
                ChainOwner::Track(id) => Some(id),
                _ => None,
            });
            let Some(track) = named else {
                return (Some("an instrument names its track".into()), Vec::new());
            };
            return self.set_instrument(track, args.def.as_deref(), args.name, out);
        }
        let Some(chain) = self.rows_of(owner) else {
            return (Some("no such chain".into()), Vec::new());
        };
        // where the chain's effects start, past a track's instrument
        let first = crate::effects::first_effect(&chain);
        let shown = self.effects_panel && self.shown_chain().0 == owner;
        let at = |chain: &[Effect]| -> Result<usize, String> {
            match args.effect {
                Some(id) => chain
                    .iter()
                    .position(|e| e.id == id)
                    .ok_or_else(|| format!("the chain holds no effect {id}")),
                None => {
                    // the row chosen in the panel, else an effect
                    let row = self.fx.place(chain);
                    let row = if shown { row } else { row.max(first) };
                    match chain.get(row) {
                        Some(effect) if !effect.def.is_empty() => Ok(row),
                        _ => Err("the chain is empty".into()),
                    }
                }
            }
        };
        let effect_at = |chain: &[Effect]| {
            at(chain).and_then(|i| {
                if i < first {
                    Err("a track's instrument is not moved, bypassed nor replaced".into())
                } else {
                    Ok(i)
                }
            })
        };
        // **the plugin's own editor of an effect**, which the holder opens
        // over the node the effect sounds as
        if tag == "open_effect_editor" {
            return match at(&chain) {
                Ok(i) => {
                    out.plugin_editor = Some((owner, chain[i].id));
                    (None, Vec::new())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        // **an effect's settings, kept by name**: a file of the data folder
        // and no edit
        if tag == "save_preset" {
            let name = args.preset.unwrap_or_default();
            return match at(&chain).and_then(|i| self.fx.kept(&chain, i, &name)) {
                Ok(preset) => {
                    out.preset = Some(Box::new(preset));
                    out.restructure |= self.effects_panel;
                    (None, Vec::new())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        // **an effect copied is the window's**, as the settings are: no edit,
        // and what may be pasted now is said by the menus and the panel
        if tag == COPY_EFFECT {
            return match at(&chain) {
                Ok(i) => {
                    self.fx.copied = Some(chain[i].clone());
                    out.restructure |= self.effects_panel;
                    (None, self.mixer_corrections())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        if tag == SIDECHAIN_VERB {
            let source = match (args.bus, args.track) {
                (Some(bus), _) => Some(Source::Bus(NodeId(bus))),
                (None, track) => track.map(|track| Source::Track(NodeId(track))),
            };
            return match effect_at(&chain) {
                Ok(i) => self.sidechain_fed(owner, chain[i].id, source, out),
                Err(why) => (Some(why), Vec::new()),
            };
        }
        let edited = match tag {
            "load_preset" => at(&chain).and_then(|i| {
                let name = args.preset.as_deref().unwrap_or_default();
                Ok((self.fx.loaded(&chain, i, name)?, Some("load a preset")))
            }),
            "insert_effect" => {
                let Some(def) = args.def.as_deref() else {
                    return (Some("an insert names its def".into()), Vec::new());
                };
                if let Some(why) = self.fx.refuses(def) {
                    return (Some(why), Vec::new());
                }
                let mut effects = self.fx.inserted(&chain, def);
                if let Some(name) = &args.name
                    && let Some(last) = effects.last_mut()
                {
                    last.name = Some(name.clone());
                }
                if let Some(to) = args.to {
                    let last = effects.len() - 1;
                    effects = crate::effects::moved(&effects, last, first + to);
                }
                Ok((effects, None))
            }
            PASTE_EFFECT_VERB => {
                // after the effect named, at a place, or at the end
                let to = match (args.to, args.effect) {
                    (Some(to), _) => Ok(first + to),
                    (None, Some(_)) => at(&chain).map(|i| i + 1),
                    (None, None) => Ok(chain.len()),
                };
                to.and_then(|to| Ok((self.fx.pasting(&chain, to)?, Some("paste an effect"))))
            }
            REPLACE_EFFECT => effect_at(&chain).and_then(|i| {
                let mut effects = self.fx.replacing(&chain, i, args.def.as_deref())?;
                if args.name.is_some() {
                    effects[i].name.clone_from(&args.name);
                }
                Ok((effects, None))
            }),
            "remove_effect" => at(&chain).map(|i| (crate::effects::removed(&chain, i), None)),
            "move_effect" => effect_at(&chain).map(|i| {
                let to = args.to.map_or(i, |to| first + to);
                (crate::effects::moved(&chain, i, to), None)
            }),
            "bypass_effect" => effect_at(&chain).map(|i| {
                let bypass = args.bypass.unwrap_or(!chain[i].bypass);
                (crate::effects::bypassed(&chain, i, bypass), None)
            }),
            BYPASS_EFFECTS if chain.len() <= first => Err("the chain has no effects".into()),
            BYPASS_EFFECTS => {
                let heard: Vec<u64> = (chain[first..].iter())
                    .filter(|e| !e.bypass)
                    .map(|e| e.id)
                    .collect();
                let bypass = args.bypass.unwrap_or(!heard.is_empty());
                // as it is said to be already
                if bypass == heard.is_empty() {
                    return (None, Vec::new());
                }
                let (label, kept) = if bypass {
                    self.chains_bypassed.insert(owner, heard);
                    ("bypass the effects", Vec::new())
                } else {
                    let kept = self.chains_bypassed.remove(&owner);
                    ("hear the effects", kept.unwrap_or_default())
                };
                let effects = crate::effects::all_bypassed(&chain, first, bypass, &kept);
                Ok((effects, Some(label)))
            }
            "set_effect" => match (args.control.as_deref(), args.value) {
                (Some(control), Some(value)) => {
                    at(&chain).map(|i| (crate::effects::set(&chain, i, control, value), None))
                }
                _ => Err("a set names its control and its value".into()),
            },
            "copy_effects" => {
                let Some(into) = args.into else {
                    return (
                        Some("a copy names the chain it goes into".into()),
                        Vec::new(),
                    );
                };
                let Some(to) = self.rows_of(into) else {
                    return (Some("no such chain".into()), Vec::new());
                };
                let effects = crate::effects::appended(&to, &chain);
                return self.chain_edited(into, effects, Some("copy the effects"), true, out);
            }
            _ => return (None, Vec::new()),
        };
        match edited {
            Ok((effects, label)) => self.chain_edited(owner, effects, label, true, out),
            Err(why) => (Some(why), Vec::new()),
        }
    }
}

/// **What a curve over the control `label` of the effect `name` is called**:
/// the control first, since a row too short for it cuts the end, and the
/// effect is what several of its curves share.
fn curve_name(label: &str, name: &str) -> String {
    format!("{label} ({name})")
}
