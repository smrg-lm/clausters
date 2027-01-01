//! **Effects in an application**: the browser over what a hand may insert,
//! the chain of what holds one, and the panel of one effect's controls --
//! one component every application with a chain composes, the multitrack's
//! tracks, regions and master and the audio editor's take alike.
//!
//! **The browser** lists the catalog the engine reads its def store into
//! (`clausters_core::graphs::plugin_catalog`): to the server a def is a
//! plugin, so a SynthDef, a FaustDef, a GraphDef and a plugin are rows of one
//! list, chosen among by what each is (an effect, an instrument, an
//! analyzer), then by what it does (its tags), with the family a filter
//! rather than the first division.
//!
//! **The chain** is the holder's effects in the order they process it, the
//! one chosen among them the one the panel shows; insert, remove, move,
//! bypass, an effect pasted and its settings are edits of the chain
//! ([`inserted`], [`removed`], [`moved`], [`bypassed`], [`set`],
//! [`pasted`]), which the application states as one edit of its document.
//!
//! **The panel of an effect** is its def's controls, each the widget the
//! generic node editor makes of it (`clausters_core::graphs::node_editor`):
//! a slider over its range, a toggle, a list, a number with arrows, a page
//! of them at a time. A widget reports to the owner, which writes the value
//! into the effect, so a setting is saved, undone and followed by a curve
//! as every other value of the document.
//!
//! **A control is one view of a parameter**, where its holder declares one
//! ([`View`]): it names the parameter and states no value, and a hand on it is
//! the parameter's, so the panel's control, a header's dial and a strip's
//! fader over one parameter are one value. Where the holder declares none, the
//! control shows the chain's value and says what a hand does ([`Said`]).
//!
//! **An effect whose def has a sidechain says what feeds it**, out of what its
//! holder offers ([`Sources`]): a bus, or a track the holder sends to one.
//!
//! **An equalizer has its bands** ([`clausters_core::graphs::bands`]) over what
//! it is given while it sounds: a point of the curve is its controls' values,
//! as their sliders are.
//!
//! **An effect's presets are its def's**, kept by name in the data folder
//! ([`clausters_document::multitrack::presets`]): the one it is set to is
//! read off its values, never remembered, and a plugin's own programs are
//! listed after them, since choosing one is setting a control of it.
//!
//! **A track's instrument is the row over its effects** ([`INSTRUMENT`] is its
//! id): the browser at its instruments sets it rather than insert one, removing
//! it gives the track the default back, and nothing is moved over it.
//!
//! The widgets are named here ([`names`]) and numbered by the caller, as
//! the dialogs' are; this module holds what the panel shows and reads what
//! a widget says, and knows nothing of what holds the chain.

use clausters_core::graphs::bands;
use clausters_core::graphs::node_editor::{self, Control, PAGE};
use clausters_core::graphs::plugin_catalog;
use clausters_document::NodeId;
use clausters_document::multitrack::Effect;
use clausters_document::multitrack::effects::{INSTRUMENT, NOTE_CONTROLS, mint};
use clausters_document::multitrack::presets::{ByDef, Preset};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What its widgets' names start with.
const PREFIX: &str = "fx";

/// **The kinds the browser chooses among**, as it shows them, and the kind
/// each is in the catalog; the last is every kind.
pub const KINDS: [(&str, Option<&str>); 5] = [
    ("Effects", Some("effect")),
    ("Instruments", Some("instrument")),
    ("Note effects", Some("note_effect")),
    ("Analyzers", Some("analyzer")),
    ("All kinds", None),
];

/// The kind of [`KINDS`] an effect is chosen among, the one shown at first.
pub const EFFECTS: usize = 0;

/// The kind of [`KINDS`] an instrument is chosen among.
pub const INSTRUMENTS: usize = 1;

/// **The families it filters by**, as it shows them, and each one's name in
/// the catalog; the first is every family.
pub const FAMILIES: [(&str, Option<&str>); 5] = [
    ("All families", None),
    ("SynthDef", Some("synth")),
    ("FaustDef", Some("faust")),
    ("GraphDef", Some("graph")),
    ("Plugin", Some("plugin")),
];

/// The browser's widgets, the chain's and the panel's, by what each is.
const KIND: &str = "fx:kind";
const FAMILY: &str = "fx:family";
const TAG: &str = "fx:tag";
const SEARCH: &str = "fx:search";
const CATALOG: &str = "fx:catalog";
const INSERT: &str = "fx:insert";
const CHAIN: &str = "fx:chain";
const BYPASS: &str = "fx:bypass";
const REMOVE: &str = "fx:remove";
const UP: &str = "fx:up";
const DOWN: &str = "fx:down";
const COPY: &str = "fx:copy";
const PASTE: &str = "fx:paste";
const PASTE_EFFECT: &str = "fx:paste_effect";
const REPLACE: &str = "fx:replace";
const SIDE: &str = "fx:sidechain";
const PRESET: &str = "fx:preset";
const PRESET_NAME: &str = "fx:preset:name";
const KEEP: &str = "fx:preset:keep";
const EDITOR: &str = "fx:editor";
const PAGE_CHOICE: &str = "fx:page";
const REDUCTION: &str = "fx:reduction";
const BANDS: &str = "fx:bands";

/// **What a [`View`] is asked for by this name is what the effect is given**:
/// the audio buses it reads, which an equalizer's bands are drawn over. No
/// control has it.
pub const GIVEN: &str = "fx:given";

/// The least an equalizer's gains are ruled to each way, in decibels.
const GAINS: f64 = 12.0;

/// The most a gain reduction's meter shows taken away, in decibels.
const DEEPEST: f64 = -24.0;

/// The control widget of row `n` of a page.
fn control_name(n: usize) -> String {
    format!("fx:ctl:{n}")
}

/// The text beside it.
fn text_name(n: usize) -> String {
    format!("fx:val:{n}")
}

/// **The widest text `control`'s value has**: the longest of its range, whose
/// room its label is given, so none is cut and the slider does not move as it
/// changes. A range is read at values a hand lands on, whose decimals its ends
/// have not, and in its own scale, where a decade has as many as another.
fn widest(control: &Control) -> String {
    let (min, max, _) = control.range();
    const READ: u32 = 61;
    let within = (0..=READ).flat_map(|n| {
        let at = f64::from(n) / f64::from(READ);
        let even = min + (max - min) * at;
        let log = (min > 0.0).then(|| min * (max / min).powf(at));
        [Some(even), log].into_iter().flatten()
    });
    let step = control.step();
    let longest = within
        .map(|value| match step > 0.0 {
            true => min + ((value - min) / step).round() * step,
            false => value,
        })
        .map(|value| node_editor::text(control, value))
        .chain(control.labels.iter().cloned())
        .chain([DRIVEN.to_string()])
        .max_by_key(|text| text.chars().count());
    longest.unwrap_or_default()
}

/// What a control a curve drives says in place of its value.
const DRIVEN: &str = "Curve";

/// How many rows the browser's list shows.
const ROWS: usize = 8;

/// **Every widget of the effects' panel, by name**, for the holder to
/// number with its dialogs'.
#[must_use]
pub fn names() -> Vec<String> {
    let mut names: Vec<String> = [
        KIND,
        FAMILY,
        TAG,
        SEARCH,
        CATALOG,
        INSERT,
        CHAIN,
        BYPASS,
        REMOVE,
        UP,
        DOWN,
        COPY,
        PASTE,
        PASTE_EFFECT,
        REPLACE,
        SIDE,
        PRESET,
        PRESET_NAME,
        KEEP,
        EDITOR,
        PAGE_CHOICE,
        REDUCTION,
        BANDS,
    ]
    .map(str::to_string)
    .to_vec();
    for n in 0..PAGE {
        names.push(control_name(n));
        names.push(text_name(n));
    }
    names
}

/// **What a widget of the panel said**, for the holder to carry out.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// What the panel shows moved and nothing else: a filter, the effect
    /// chosen, the page. The panel is corrected, or drawn again when
    /// `restructure`.
    Shown {
        /// Whether the panel is drawn again (another effect's controls).
        restructure: bool,
    },
    /// The chain is now this.
    Chain(Vec<Effect>, Option<&'static str>),
    /// What was asked is not done, and why.
    Refused(String),
    /// **What an effect is set to, kept by name**, in the holder's data
    /// folder.
    Keep(Box<Preset>),
    /// **What feeds effect `effect`'s sidechain**: one of the holder's
    /// sources, or none of them.
    Sidechain {
        /// The effect, by its id in its chain.
        effect: u64,
        /// What feeds it now.
        source: Option<Source>,
    },
    /// **The plugin's own editor of effect `effect` asked for**: the
    /// caller opens it over the node the effect sounds as.
    Editor {
        /// The effect, by its id in its chain.
        effect: u64,
    },
}

/// **The verbs over an effect's presets**, which a script names with the
/// effect (`effect`, by its id) and the preset (`preset`, by its name).
pub const PRESET_VERBS: [&str; 2] = ["save_preset", "load_preset"];

/// The verb that holds a copy of an effect, which a paste puts in a chain.
pub const COPY_EFFECT: &str = "copy_effect";

/// The verb that puts the effect copied in a chain.
pub const PASTE_EFFECT_VERB: &str = "paste_effect";

/// The verb that puts an effect in the place of another.
pub const REPLACE_EFFECT: &str = "replace_effect";

/// **Whether widget `name`, or the verb `tag`, reads or gives an effect's
/// settings whole**: what is told the presets as they are kept now, and each
/// plugin's state as its node is in it, before it is answered.
#[must_use]
pub fn asks_settings(name: Option<&str>, tag: &str) -> bool {
    matches!(name, Some(COPY | PASTE | PRESET | KEEP)) && tag != "focus"
        || PRESET_VERBS.contains(&tag)
        || tag == "copy_effects"
        || tag == COPY_EFFECT
}

/// **The states an edit of a chain gave its plugins**, from `before` to
/// `after`: each effect whose state it changed, with the one it had and the
/// one it has. A value set changes none.
#[must_use]
pub fn states_given(before: &[Effect], after: &[Effect]) -> Vec<(u64, [Option<Value>; 2])> {
    let was = |id: u64| before.iter().find(|effect| effect.id == id);
    after
        .iter()
        .filter_map(|effect| {
            let had = was(effect.id).filter(|had| had.def == effect.def)?;
            (had.state != effect.state)
                .then(|| (effect.id, [had.state.clone(), effect.state.clone()]))
        })
        .collect()
}

/// **The presets each def has, by name**, as a script lists them: the ones
/// kept, then a plugin's own programs.
#[must_use]
pub fn preset_names(catalog: Vec<Value>, presets: ByDef) -> BTreeMap<String, Vec<String>> {
    let effects = Effects {
        catalog,
        presets,
        ..Effects::default()
    };
    let rows = effects.catalog.iter();
    let defs: BTreeSet<&str> = rows
        .filter_map(|row| row["name"].as_str())
        .chain(effects.presets.keys().map(String::as_str))
        .collect();
    defs.into_iter()
        .map(|def| (def.to_string(), effects.preset_names_of(def)))
        .filter(|(_, names)| !names.is_empty())
        .collect()
}

/// **The tag a plugin's own editor's move reaches the window by**, with the
/// effect, the control, what the hand did and the value: the holder's, never
/// a hand's or a script's.
pub const PLUGIN_MOVED: &str = "plugin_moved";

/// **How a control of the chain is shown**, as whoever holds the chain says,
/// by the effect's id and the control's name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    /// The parameter the control shows, as its value's prop names it: a hand
    /// on it is then the parameter's and never the panel's. `None` for a
    /// control that shows the chain's value itself, and says what a hand does.
    pub shows: Option<Value>,
    /// Whether a curve drives it.
    pub driven: bool,
    /// Whether a hand on it would be heard nowhere while the curve does: it
    /// follows the curve and is disabled.
    pub follows: bool,
    /// The first bus it is read from and how many channels, for what the
    /// effect says or is given rather than takes
    /// ([`plugin_catalog::REDUCTION`], [`GIVEN`]), while it sounds.
    pub reads: Option<(i32, usize)>,
}

/// What `reading` says `control` is read from: the effect's gain reduction, what
/// it is given, and nothing for a control of its own.
pub(crate) fn read_of(
    reading: &clausters_editing::playback::EffectReading,
    control: &str,
) -> Option<(i32, usize)> {
    match control {
        plugin_catalog::REDUCTION => reading.reduction,
        GIVEN => reading.given,
        _ => None,
    }
}

/// The controls of a def, as `row` of the catalog describes them.
fn controls_of_row(row: &Value) -> Vec<Control> {
    serde_json::from_value(row["controls"].clone()).unwrap_or_default()
}

/// **The bands of the def `row` of the catalog is**, for one that is an
/// equalizer, and the controls they are made of.
pub(crate) fn bands_of_row(row: &Value) -> (Vec<Control>, Vec<bands::Controls>) {
    let tags = row["tags"].as_array();
    let eq = tags.is_some_and(|tags| tags.iter().any(|tag| tag == "eq"));
    let controls = controls_of_row(row);
    let bands = bands::of_controls(&controls, eq);
    (controls, bands)
}

/// **Whether a hand holds a control's widget** and says when it lets go of
/// it: a slider or a number. A list and a toggle are switched by a click,
/// which has no let-go.
pub fn holds(control: &Control) -> bool {
    matches!(
        node_editor::widget(control, control.default)["type"].as_str(),
        Some("slider" | "number")
    )
}

/// **What a control's widget and text are, shown as `view` says**: a widget that
/// shows a parameter names it and states no value, and over a curve the text
/// says so rather than show a value the curve no longer has, a slider with its
/// own readout.
fn drawn(control: &Control, value: f64, view: &View) -> (Value, String) {
    let mut widget = node_editor::widget(control, value);
    let mut text = node_editor::text(control, value);
    if let Some(shows) = &view.shows {
        let key = if widget.get("index").is_some() {
            "index"
        } else {
            "value"
        };
        widget[key] = shows.clone();
    }
    if view.driven {
        if widget["type"] == "slider" {
            widget["readout"] = json!(true);
        }
        text = DRIVEN.to_string();
    }
    widget["enabled"] = json!(!view.follows);
    (widget, text)
}

/// **The panel's state**: the catalog it browses, what the browser shows,
/// which effect of the chain is chosen and which page of its controls, and
/// the settings copied. The window's: it enters no history.
#[derive(Debug, Clone, Default)]
pub struct Effects {
    /// The catalog, as the engine read it: each row a def's entry with its
    /// `controls`.
    pub catalog: Vec<Value>,
    /// The presets kept, by def, read with the catalog.
    pub presets: ByDef,
    /// The name a preset is to be kept by, as it is typed: of the effect
    /// chosen, and gone with it ([`Self::choose`]).
    pub preset_name: String,
    /// The kind shown, an index into [`KINDS`].
    pub kind: usize,
    /// The family shown, an index into [`FAMILIES`].
    pub family: usize,
    /// The tag shown: `0` every tag, else one of [`Effects::tags`] after it.
    pub tag: usize,
    /// What the name holds.
    pub text: String,
    /// The row of the browser chosen.
    pub chosen: Option<usize>,
    /// The effect of the chain chosen, by its id: it goes on being the one
    /// chosen wherever a move, or the undo of one, leaves it. One the chain
    /// does not hold stands for its last ([`Self::place`]).
    pub selected: Option<u64>,
    /// The page of its controls shown.
    pub page: usize,
    /// **The effect copied**, whole: what [`Self::pasting`] puts in a chain
    /// and [`pasted`] takes the settings of, onto an effect of the same def.
    pub copied: Option<Effect>,
    /// **Whether its holder opens a plugin's own editor**: one whose chain
    /// sounds live, not one rendered into a take.
    pub editors: bool,
}

impl Effects {
    /// **Whether def `def` is a plugin's**, as the catalog says: one whose
    /// own editor can be opened.
    #[must_use]
    pub fn is_plugin(&self, def: &str) -> bool {
        self.catalog
            .iter()
            .any(|row| row["name"] == def && row["family"] == "plugin")
    }

    /// **The tags the rows of the kind and family shown have**, each once,
    /// in the order of the catalog.
    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        let rows = plugin_catalog::browse(
            &self.catalog,
            KINDS[self.kind.min(KINDS.len() - 1)].1,
            None,
            FAMILIES[self.family.min(FAMILIES.len() - 1)].1,
            "",
        );
        let mut tags: Vec<String> = Vec::new();
        for row in &rows {
            for tag in row["tags"].as_array().into_iter().flatten() {
                if let Some(tag) = tag.as_str()
                    && !tags.iter().any(|t| t == tag)
                {
                    tags.push(tag.to_string());
                }
            }
        }
        tags
    }

    /// **The rows the browser shows**: the catalog's of the kind, the
    /// family and the tag shown whose name holds the text.
    #[must_use]
    pub fn shown(&self) -> Vec<Value> {
        let tags = self.tags();
        let tag = self
            .tag
            .checked_sub(1)
            .and_then(|i| tags.get(i))
            .map(String::as_str);
        plugin_catalog::browse(
            &self.catalog,
            KINDS[self.kind.min(KINDS.len() - 1)].1,
            tag,
            FAMILIES[self.family.min(FAMILIES.len() - 1)].1,
            &self.text,
        )
    }

    /// **`chain` with an effect of `def` at its end**, as [`inserted`] makes
    /// it, carrying what makes the def again where the catalog says it is a
    /// plugin's ([`Effect::plugin`]).
    #[must_use]
    pub fn inserted(&self, chain: &[Effect], def: &str) -> Vec<Effect> {
        let mut out = inserted(chain, def);
        if let Some(last) = out.last_mut() {
            last.plugin = self.reference_of(def);
        }
        out
    }

    /// **The effect copied, for a chain to take**; why there is none
    /// otherwise, an instrument being no effect of a chain.
    pub fn copied_effect(&self) -> Result<&Effect, String> {
        match &self.copied {
            Some(effect) if effect.id != INSTRUMENT => Ok(effect),
            Some(_) => Err("what was copied is an instrument".into()),
            None => Err("no effect was copied".into()),
        }
    }

    /// **`chain` with the effect copied at place `to`**, past a track's
    /// instrument and no further than its end.
    pub fn pasting(&self, chain: &[Effect], to: usize) -> Result<Vec<Effect>, String> {
        let mut out = chain.to_vec();
        let effect = Effect {
            id: mint(chain),
            ..self.copied_effect()?.clone()
        };
        out.insert(to.clamp(first_effect(chain), chain.len()), effect);
        Ok(out)
    }

    /// **`chain` with its effect `at` replaced**: by one of `def` at its
    /// defaults, or by the one copied with none named. It stands where the
    /// other did and is bypassed if that one was; what named the other, a curve
    /// or a snapshot, does not name it.
    pub fn replacing(
        &self,
        chain: &[Effect],
        at: usize,
        def: Option<&str>,
    ) -> Result<Vec<Effect>, String> {
        let mut out = chain.to_vec();
        let Some(held) = out.get_mut(at).filter(|effect| effect.id != INSTRUMENT) else {
            return Err("a track's instrument is not replaced by an effect".into());
        };
        let with = match def {
            Some(def) => {
                if let Some(why) = self.refuses(def) {
                    return Err(why);
                }
                Effect {
                    plugin: self.reference_of(def),
                    ..Effect::new(0, def)
                }
            }
            None => self.copied_effect()?.clone(),
        };
        *held = Effect {
            id: mint(chain),
            bypass: held.bypass,
            ..with
        };
        Ok(out)
    }

    /// What makes the def `def` again, where the catalog says it is a
    /// plugin's.
    fn reference_of(&self, def: &str) -> Option<plugin_catalog::PluginReference> {
        let row = self.catalog.iter().find(|row| row["name"] == def)?;
        serde_json::from_value(row["reference"].clone()).ok()
    }

    /// **An instrument of `def`**, at its defaults, carrying what makes the
    /// def again as an effect does.
    #[must_use]
    pub fn instrument(&self, def: &str) -> Effect {
        Effect {
            plugin: self.reference_of(def),
            ..Effect::new(INSTRUMENT, def)
        }
    }

    /// **The browser at kind `kind`** of [`KINDS`], as it is where it shows
    /// that one already.
    pub fn browse(&mut self, kind: usize) {
        if self.kind != kind {
            self.kind = kind;
            self.tag = 0;
            self.chosen = None;
        }
    }

    /// Whether the catalog says the def `def` is an instrument.
    fn is_instrument(&self, def: &str) -> bool {
        let named = self.catalog.iter().find(|row| row["name"] == def);
        named.is_some_and(|row| row["kind"].as_str() == KINDS[INSTRUMENTS].1)
    }

    /// **Why the def `def` is not inserted as an effect**: an instrument is
    /// given notes and no signal, so a chain would hold it and not play it.
    #[must_use]
    pub fn refuses(&self, def: &str) -> Option<String> {
        self.is_instrument(def).then(|| {
            format!("{def} is an instrument, which plays the notes of a track and no effect")
        })
    }

    /// **The effect at `at` of `chain` chosen**, from the first page of its
    /// controls. A name typed for a preset was of the one before.
    pub fn choose(&mut self, chain: &[Effect], at: usize) {
        self.selected = chain.get(at).map(|effect| effect.id);
        self.page = 0;
        self.preset_name.clear();
    }

    /// Where the effect chosen stands in `chain`: its first while none was.
    #[must_use]
    pub fn place(&self, chain: &[Effect]) -> usize {
        let Some(id) = self.selected else {
            return 0;
        };
        let at = chain.iter().position(|effect| effect.id == id);
        at.unwrap_or(chain.len().saturating_sub(1))
    }

    /// **`def` chosen in the browser**: an instrument is the chain's where it
    /// has one, whatever the browser filters by, and refused where it has
    /// not; anything else is one more effect.
    fn chosen_def(&mut self, chain: &[Effect], def: &str) -> Said {
        if self.is_instrument(def) && first_effect(chain) == 1 {
            let mut out = chain.to_vec();
            out[0] = self.instrument(def);
            self.choose(&out, 0);
            return Said::Chain(out, Some("set an instrument"));
        }
        if let Some(why) = self.refuses(def) {
            return Said::Refused(why);
        }
        let out = self.inserted(chain, def);
        self.choose(&out, chain.len());
        Said::Chain(out, None)
    }

    /// **The controls of the def `def`**, as the catalog describes them;
    /// none for a def it does not hold.
    #[must_use]
    pub fn controls_of(&self, def: &str) -> Vec<Control> {
        self.catalog
            .iter()
            .find(|row| row["name"] == def)
            .map(controls_of_row)
            .unwrap_or_default()
    }

    /// **What a person reads for `effect`'s control `name`**, where its def
    /// says it: a plugin's parameter is named by a number of its own.
    #[must_use]
    pub fn control_name(&self, effect: &Effect, name: &str) -> Option<String> {
        self.controls_of(&effect.def)
            .into_iter()
            .find(|c| c.name == name)?
            .label
    }

    /// **What the history calls a chain that was `was` and is `now`**: the
    /// effect and what was done to it, by the names the panel shows them by.
    #[must_use]
    pub fn done(&self, was: &[Effect], now: &[Effect]) -> String {
        done_named(was, now, &|effect, control| {
            self.control_name(effect, control)
        })
    }

    /// **The control that chooses among a plugin's own programs**, where the
    /// def is a plugin's that has one with named steps.
    fn programs(&self, def: &str) -> Option<Control> {
        self.controls_of(def)
            .into_iter()
            .find(|c| c.flags & plugin_catalog::Parameter::PROGRAM != 0 && c.labels.len() > 1)
    }

    /// **The sidechain of the def `def`**: whether, with nothing to feed it,
    /// it listens to what the effect is given, or as a plugin does to
    /// nothing. `None` for a def with no sidechain.
    pub fn sidechain(&self, def: &str) -> Option<bool> {
        let row = self.catalog.iter().find(|row| row["name"] == def)?;
        row["sidechain"]
            .is_object()
            .then(|| row["family"] != "plugin")
    }

    /// **How many channels of gain reduction the def `def` says**; `0` for
    /// one that says none.
    fn reduction(&self, def: &str) -> u64 {
        let row = self.catalog.iter().find(|row| row["name"] == def);
        row.and_then(|row| row["reduction"].as_u64()).unwrap_or(0)
    }

    /// The sidechain's choice of `effect` among `sources`: what it offers and
    /// which it is at; `None` where the def has none or its holder no source.
    fn sidechain_listed(&self, effect: &Effect, sources: &Sources) -> Option<(Vec<String>, usize)> {
        let own = self.sidechain(&effect.def)?;
        if sources.is_empty() {
            return None;
        }
        let mut options = vec![if own { "Own input" } else { "None" }.to_string()];
        options.extend(sources.iter().map(|(name, _)| name.clone()));
        let at = effect.sidechain.and_then(|bus| {
            sources
                .iter()
                .position(|(_, source)| *source == Source::Bus(bus))
        });
        Some((options, at.map_or(0, |at| at + 1)))
    }

    /// The names of the presets of `def`: the ones kept, then its programs.
    fn preset_names_of(&self, def: &str) -> Vec<String> {
        let kept = self.presets.get(def).into_iter().flatten();
        let programs = self.programs(def).map(|c| c.labels).unwrap_or_default();
        kept.map(|preset| preset.name.clone())
            .chain(programs)
            .collect()
    }

    /// **Which of its def's presets `effect` is set to**, as its values say:
    /// a kept one whose every value it has, else the program its plugin is
    /// at; `None` for settings of no name. A plugin's own state is not
    /// compared: what its controls do not say may have moved since.
    fn preset_at(&self, effect: &Effect) -> Option<usize> {
        let controls = self.controls_of(&effect.def);
        let kept = self.presets.get(&effect.def).map_or(&[][..], Vec::as_slice);
        let same = |preset: &Preset| {
            controls
                .iter()
                .filter(|c| c.editable())
                .filter_map(|c| Some((preset.values.get(&c.name)?, c)))
                .all(|(value, c)| (value - value_of(effect, c)).abs() < 1e-9)
        };
        kept.iter().position(same).or_else(|| {
            let programs = self.programs(&effect.def)?;
            // the one it is at by default was chosen by nobody
            let at = effect.values.get(&programs.name)?;
            Some(kept.len() + (at * (programs.labels.len() - 1) as f64).round() as usize)
        })
    }

    /// **`chain` with its effect `at` set to its def's preset `name`**: one
    /// kept, or a program of its plugin, chosen as its control is set.
    ///
    /// # Errors
    ///
    /// The def has no preset of that name, or the chain no such effect.
    pub fn loaded(&self, chain: &[Effect], at: usize, name: &str) -> Result<Vec<Effect>, String> {
        let effect = chain.get(at).ok_or("the chain is empty")?;
        let names = self.preset_names_of(&effect.def);
        let index = names
            .iter()
            .position(|kept| kept == name)
            .ok_or_else(|| format!("{:?} has no preset {name:?}", effect.def))?;
        Ok(self.loaded_at(chain, at, index))
    }

    /// [`Self::loaded`], the preset by its place in the list.
    fn loaded_at(&self, chain: &[Effect], at: usize, index: usize) -> Vec<Effect> {
        let mut out = chain.to_vec();
        let Some(effect) = out.get_mut(at) else {
            return out;
        };
        let kept = self.presets.get(&effect.def).map_or(&[][..], Vec::as_slice);
        if let Some(preset) = kept.get(index) {
            preset.onto(effect);
        } else if let Some(programs) = self.programs(&effect.def) {
            let last = programs.labels.len() - 1;
            let program = (index - kept.len()).min(last);
            let value = program as f64 / last as f64;
            effect.values.insert(programs.name, value);
        }
        out
    }

    /// **What effect `at` of `chain` is set to, called `name`**, to be kept.
    ///
    /// # Errors
    ///
    /// The name is empty, or there is no effect of a def to keep it of.
    pub fn kept(&self, chain: &[Effect], at: usize, name: &str) -> Result<Preset, String> {
        let effect = chain
            .get(at)
            .filter(|effect| !effect.def.is_empty())
            .ok_or("the chain is empty")?;
        let name = name.trim();
        if name.is_empty() {
            return Err("a preset is kept by its name: type one".into());
        }
        let controls = self.controls_of(&effect.def).into_iter();
        let defaults = controls
            .filter(|c| sets(effect, c))
            .map(|c| (c.name, c.default));
        Ok(Preset::of(name, effect, defaults))
    }

    /// Whether the name typed is one of `def`'s presets already.
    fn name_is_kept(&self, def: &str) -> bool {
        let kept = self.presets.get(def).into_iter().flatten();
        kept.into_iter()
            .any(|preset| preset.name == self.preset_name.trim())
    }

    /// What the presets' list shows of `effect`: the settings of no name
    /// first, and which is the one it is set to.
    fn presets_listed(&self, effect: Option<&Effect>) -> (Vec<String>, usize) {
        let mut options = vec!["No preset".to_string()];
        let Some(effect) = effect else {
            return (options, 0);
        };
        options.extend(self.preset_names_of(&effect.def));
        (options, self.preset_at(effect).map_or(0, |at| at + 1))
    }

    /// **The controls a page of `effect` shows**: the editable ones, a page
    /// of [`PAGE`] at a time.
    fn page_of(&self, effect: &Effect) -> (Vec<Control>, usize) {
        let editable: Vec<Control> = self
            .controls_of(&effect.def)
            .into_iter()
            .filter(|c| sets(effect, c))
            .collect();
        let pages = editable.len().div_ceil(PAGE).max(1);
        let page = self.page.min(pages - 1);
        (
            editable.into_iter().skip(page * PAGE).take(PAGE).collect(),
            pages,
        )
    }

    /// **The controls the panel shows of `chain`**, by the effect they are of.
    #[must_use]
    pub fn controls_shown(&self, chain: &[Effect]) -> Option<(u64, Vec<Control>)> {
        let effect = self.chosen_effect(chain)?;
        let mut shown = self.page_of(effect).0;
        let (controls, bands) = self.bands_of(&effect.def);
        for (_, at) in bands.iter().flat_map(bands::Controls::parts) {
            if shown.iter().all(|c| c.name != controls[at].name) {
                shown.push(controls[at].clone());
            }
        }
        Some((effect.id, shown))
    }

    /// **The bands of the def `def`**, for one that is an equalizer, and the
    /// controls they are made of.
    fn bands_of(&self, def: &str) -> (Vec<Control>, Vec<bands::Controls>) {
        let row = self.catalog.iter().find(|row| row["name"] == def);
        row.map(bands_of_row).unwrap_or_default()
    }

    /// **What the bands' view shows of `effect`**, as `view` says: each band as
    /// it stands with the parameters its parts show, what the effect is given
    /// behind them and how far their gains go. `None` for a def with none.
    fn bands_shown(
        &self,
        effect: &Effect,
        view: &dyn Fn(u64, &str) -> View,
    ) -> Option<Map<String, Value>> {
        let (controls, bands) = self.bands_of(&effect.def);
        if bands.is_empty() {
            return None;
        }
        let mut range = GAINS;
        let shown: Vec<Value> = bands
            .iter()
            .map(|of| {
                let band = of.band(&controls, &|c| value_of(effect, c));
                if band.gain.is_some() {
                    range = band.gain_range.iter().fold(range, |r, g| r.max(g.abs()));
                }
                let params: Map<String, Value> = of
                    .parts()
                    .filter_map(|(part, at)| {
                        let shows = view(effect.id, &controls[at].name).shows?;
                        Some((part.to_string(), shows.get("param")?.clone()))
                    })
                    .collect();
                let mut band = serde_json::to_value(band).unwrap_or_default();
                if !params.is_empty() {
                    band["params"] = Value::Object(params);
                }
                band
            })
            .collect();
        let (bus, channels) = view(effect.id, GIVEN).reads.unwrap_or((-1, 1));
        let props = [
            ("bands", json!(shown)),
            ("band_range", json!(range)),
            ("bus", json!(bus)),
            ("channels", json!(channels)),
        ];
        Some(
            props
                .map(|(key, v)| (key.to_string(), v))
                .into_iter()
                .collect(),
        )
    }

    /// The chosen effect of `chain`, if it has one.
    fn chosen_effect<'a>(&self, chain: &'a [Effect]) -> Option<&'a Effect> {
        chain.get(self.place(chain))
    }

    /// **The panel's sections**, its widgets numbered by `ids`: the
    /// browser, the chain of `holder` (what the chain's section is titled
    /// by), and the controls of the effect chosen.
    #[must_use]
    pub fn sections(
        &self,
        ids: &crate::forms::Ids,
        holder: &str,
        chain: &[Effect],
        sources: &Sources,
        view: &dyn Fn(u64, &str) -> View,
    ) -> Vec<(String, Vec<Value>)> {
        let id = |name: &str| ids.get(name).copied();
        let tags = self.tags();
        let mut tag_options = vec!["All tags".to_string()];
        tag_options.extend(tags.iter().cloned());
        let shown = self.shown();
        let catalog_rows: Vec<Value> = shown
            .iter()
            .map(|row| json!([row["name"], family_name(&row["family"]), row["channels"]]))
            .collect();
        // what the def chosen would be; with none, what the browser lists
        let instrument = match self.chosen.and_then(|c| shown.get(c)) {
            Some(row) => row["kind"].as_str() == KINDS[INSTRUMENTS].1,
            None => self.kind == INSTRUMENTS,
        };
        let sets = instrument && first_effect(chain) == 1;
        let browser = vec![
            json!({"type": "choice", "id": id(KIND), "options": KINDS.map(|k| k.0),
                   "index": self.kind}),
            json!({"type": "layout", "flow": "row", "hug": true, "margin": 0,
                   "gap": crate::panels::MARGIN, "children": [
                {"type": "choice", "id": id(FAMILY), "options": FAMILIES.map(|f| f.0),
                 "index": self.family, "weight": 1},
                {"type": "choice", "id": id(TAG), "options": tag_options,
                 "index": self.tag.min(tags.len()), "weight": 1},
            ]}),
            json!({"type": "text", "id": id(SEARCH), "value": self.text,
                   "placeholder": "Name"}),
            json!({"type": "table", "id": id(CATALOG), "name": "effects catalog",
                   "columns": ["Name", {"title": "Family", "w": "fit"},
                               {"title": "Width", "w": "fit"}],
                   "rows": catalog_rows, "selected": self.chosen.into_iter().collect::<Vec<_>>(),
                   "lines": ROWS}),
            crate::forms::buttons(&[
                json!({"type": "button", "id": id(INSERT),
                       "label": if sets { "Set instrument" } else { "Insert" },
                       "enabled": self.chosen.is_some_and(|c| c < shown.len())}),
                json!({"type": "button", "id": id(REPLACE), "label": "Replace",
                       "tip": "Replace the effect chosen in the chain",
                       "enabled": !instrument && self.chosen.is_some_and(|c| c < shown.len())
                           && self.chosen_effect(chain).is_some()
                           && self.place(chain) >= first_effect(chain)}),
            ]),
        ];
        let chain_rows: Vec<Value> = chain
            .iter()
            .map(|e| json!([if e.bypass { "-" } else { "" }, called(e)]))
            .collect();
        let chosen = self.chosen_effect(chain);
        let has = chosen.is_some();
        let at = self.place(chain);
        let first = first_effect(chain);
        let mut chain_widgets = vec![
            json!({"type": "table", "id": id(CHAIN), "name": "effects chain",
                   "columns": [{"title": "", "w": "fit"}, "Effect"],
                   "rows": chain_rows,
                   "selected": if has { vec![at] } else { Vec::new() },
                   "fit": true, "lines": 2}),
            json!({"type": "toggle", "id": id(BYPASS), "label": "Bypass",
                   "value": chosen.is_some_and(|e| e.bypass),
                   "enabled": has && at >= first}),
        ];
        chain_widgets.push(crate::forms::buttons(&[
            json!({"type": "button", "id": id(UP), "label": "Up", "enabled": has && at > first}),
            json!({"type": "button", "id": id(DOWN), "label": "Down",
                   "enabled": has && at >= first && at + 1 < chain.len()}),
            json!({"type": "button", "id": id(REMOVE), "label": "Remove",
                   "enabled": chosen.is_some_and(|e| !e.def.is_empty())}),
        ]));
        chain_widgets.push(crate::forms::buttons(&[
            json!({"type": "button", "id": id(COPY), "label": "Copy", "enabled": has}),
            json!({"type": "button", "id": id(PASTE_EFFECT), "label": "Paste",
                   "tip": "Paste the effect copied after this one",
                   "enabled": self.copied_effect().is_ok()}),
            json!({"type": "button", "id": id(PASTE), "label": "Paste settings",
                   "tip": "Paste the settings of the effect copied",
                   "enabled": has && self.copied.as_ref().zip(chosen).is_some_and(|(c, e)| c.def == e.def)}),
        ]));
        let (presets, preset) = self.presets_listed(chosen);
        let named = chosen.is_some_and(|e| !e.def.is_empty());
        chain_widgets.push(
            json!({"type": "choice", "id": id(PRESET), "options": presets, "index": preset,
                   "enabled": presets.len() > 1}),
        );
        chain_widgets.push(json!({"type": "text", "id": id(PRESET_NAME),
            "value": self.preset_name, "placeholder": "Preset name", "enabled": named}));
        chain_widgets.push(crate::forms::buttons(&[
            json!({"type": "button", "id": id(KEEP),
                   "label": if chosen.is_some_and(|e| self.name_is_kept(&e.def)) {
                       "Replace preset"
                   } else {
                       "Save preset"
                   },
                   "enabled": named && !self.preset_name.trim().is_empty()}),
        ]));
        if self.editors {
            chain_widgets.push(crate::forms::buttons(&[
                json!({"type": "button", "id": id(EDITOR), "label": "Plugin editor",
                       "tip": "Open the plugin's own editor",
                       "enabled": chosen.is_some_and(|e| self.is_plugin(&e.def))}),
            ]));
        }
        let mut controls = Vec::new();
        if let Some(effect) = chosen {
            if let Some((options, index)) = self.sidechain_listed(effect, sources) {
                controls.push(
                    json!({"type": "choice", "id": id(SIDE), "label": "Sidechain",
                           "options": options, "index": index,
                           "tip": "What the effect listens to beside what it processes"}),
                );
            }
            let channels = self.reduction(&effect.def);
            if channels > 0 {
                let bus = view(effect.id, plugin_catalog::REDUCTION).reads;
                controls.push(
                    json!({"type": "layout", "flow": "row", "hug": true, "children": [
                        {"type": "label", "text": "Gain reduction", "weight": 1},
                        {"type": "meter", "id": id(REDUCTION), "bus": bus.map_or(-1, |b| b.0),
                         "channels": channels, "rate": "control", "min": DEEPEST, "max": 0.0,
                         "origin": "top", "ruler": "right", "reading": true, "h": "fader_h",
                         "tip": "What the effect takes away, in dB"},
                    ]}),
                );
            }
            if let Some(mut props) = self.bands_shown(effect, view) {
                let looks = json!({"type": "signal", "view": "spectrum", "id": id(BANDS),
                    "name": "equalizer", "rate": "audio", "freq_scale": "log", "ruler": true,
                    "ruler_y": "value", "h": "view_h"});
                props.extend(looks.as_object().cloned().unwrap_or_default());
                controls.push(Value::Object(props));
            }
            let (page, pages) = self.page_of(effect);
            if pages > 1 {
                let options: Vec<String> = (0..pages).map(|p| format!("Page {}", p + 1)).collect();
                controls.push(json!({"type": "choice", "id": id(PAGE_CHOICE),
                    "options": options, "index": self.page.min(pages - 1)}));
            }
            for (n, control) in page.iter().enumerate() {
                let value = value_of(effect, control);
                let (mut widget, text) = drawn(control, value, &view(effect.id, &control.name));
                widget["id"] = json!(id(&control_name(n)));
                // its name whole, and what the status line says it moved by
                widget["tip"] = json!(control.label());
                let text = json!({"type": "label", "id": id(&text_name(n)),
                                  "text": text, "widest": widest(control)});
                // **its name has a line to itself**, with its value: beside
                // its control the panel has no room for a plugin's names,
                // which begin alike. A switch has its name on it.
                let switch = widget["type"] == "toggle";
                let named = match switch {
                    true => {
                        widget["label"] = json!(control.label());
                        widget["weight"] = json!(3);
                        widget.take()
                    }
                    false => json!({"type": "label", "text": control.label(), "weight": 3}),
                };
                // as tall as what it holds: a row that said no height would
                // leave the panel with none, and nothing to scroll
                // Packed, so its value has the width of the widest it may show
                // and its name what is left.
                controls.push(json!({"type": "layout", "flow": "row", "hug": true,
                                     "pack": true, "children": [named, text]}));
                if let Some(props) = widget.as_object_mut() {
                    props.remove("weight");
                    controls.push(widget);
                }
            }
            if page.is_empty() {
                controls.push(json!({"type": "label", "text": "No control to set."}));
            }
        }
        let effect_title = chosen.map_or_else(|| "Effect".to_string(), called);
        vec![
            ("Browser".into(), browser),
            (format!("Chain: {holder}"), chain_widgets),
            (effect_title, controls),
        ]
    }

    /// **What the panel's widgets show**, as corrections by id, for a chain
    /// whose values moved: each control's widget and text.
    #[must_use]
    pub fn corrections(
        &self,
        ids: &crate::forms::Ids,
        chain: &[Effect],
        sources: &Sources,
        view: &dyn Fn(u64, &str) -> View,
    ) -> Vec<(i32, Map<String, Value>)> {
        let mut out = Vec::new();
        let Some(effect) = self.chosen_effect(chain) else {
            return out;
        };
        if let Some(id) = ids.get(BYPASS) {
            let mut props = Map::new();
            props.insert("value".into(), json!(effect.bypass));
            out.push((*id, props));
        }
        if let Some(id) = ids.get(PRESET) {
            let mut props = Map::new();
            props.insert("index".into(), json!(self.presets_listed(Some(effect)).1));
            out.push((*id, props));
        }
        if let (Some(id), Some((_, index))) =
            (ids.get(SIDE), self.sidechain_listed(effect, sources))
        {
            let mut props = Map::new();
            props.insert("index".into(), json!(index));
            out.push((*id, props));
        }
        if let Some(id) = ids.get(REDUCTION)
            && self.reduction(&effect.def) > 0
        {
            let bus = view(effect.id, plugin_catalog::REDUCTION).reads;
            let mut props = Map::new();
            props.insert("bus".into(), json!(bus.map_or(-1, |b| b.0)));
            out.push((*id, props));
        }
        if let (Some(id), Some(props)) = (ids.get(BANDS), self.bands_shown(effect, view)) {
            out.push((*id, props));
        }
        let (page, _) = self.page_of(effect);
        for (n, control) in page.iter().enumerate() {
            let value = value_of(effect, control);
            let (widget, text) = drawn(control, value, &view(effect.id, &control.name));
            if let Some(id) = ids.get(&control_name(n)) {
                let mut props = Map::new();
                for key in ["value", "index", "readout", "enabled"] {
                    if let Some(v) = widget.get(key) {
                        props.insert(key.into(), v.clone());
                    }
                }
                out.push((*id, props));
            }
            if let Some(id) = ids.get(&text_name(n)) {
                let mut props = Map::new();
                props.insert("text".into(), json!(text));
                out.push((*id, props));
            }
        }
        out
    }

    /// **What widget `name` said with `tag` and `values`**, over `chain`:
    /// `None` for a widget that is not the panel's.
    pub fn said(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        chain: &[Effect],
        sources: &Sources,
    ) -> Option<Said> {
        if !name.starts_with(PREFIX) || !name[PREFIX.len()..].starts_with(':') {
            return None;
        }
        if crate::turn::of_focus(tag, values) {
            return Some(Said::Shown { restructure: false });
        }
        let number = values
            .first()
            .and_then(Value::as_f64)
            .or_else(|| tag.parse::<f64>().ok());
        let index = || number.map(|n| n.round().max(0.0) as usize);
        let at = self.place(chain);
        let first = first_effect(chain);
        let rows = |values: &[Value]| -> Option<usize> {
            values
                .iter()
                .flat_map(|v| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]))
                .find_map(|v| v.as_u64())
                .map(|i| i as usize)
        };
        let said = match name {
            KIND => {
                self.kind = index()?.min(KINDS.len() - 1);
                self.tag = 0;
                self.chosen = None;
                Said::Shown { restructure: true }
            }
            FAMILY => {
                self.family = index()?.min(FAMILIES.len() - 1);
                self.chosen = None;
                Said::Shown { restructure: true }
            }
            TAG => {
                self.tag = index()?;
                self.chosen = None;
                Said::Shown { restructure: true }
            }
            SEARCH => {
                self.text = crate::turn::typed(tag, values)?.to_string();
                self.chosen = None;
                Said::Shown { restructure: true }
            }
            CATALOG => match tag {
                "activate" => {
                    let row = rows(values).or(self.chosen)?;
                    let def = self.shown().get(row)?["name"].as_str()?.to_string();
                    self.chosen_def(chain, &def)
                }
                _ => {
                    self.chosen = rows(values);
                    Said::Shown { restructure: true }
                }
            },
            INSERT => {
                if !crate::panels::clicked(tag) {
                    return Some(Said::Shown { restructure: false });
                }
                let def = self.shown().get(self.chosen?)?["name"]
                    .as_str()?
                    .to_string();
                self.chosen_def(chain, &def)
            }
            CHAIN => {
                self.choose(chain, rows(values)?);
                Said::Shown { restructure: true }
            }
            BYPASS if at < first => Said::Shown { restructure: false },
            BYPASS => Said::Chain(bypassed(chain, at, number? != 0.0), None),
            REMOVE | UP | DOWN | COPY | PASTE | PASTE_EFFECT | REPLACE | KEEP | EDITOR
                if !crate::panels::clicked(tag) =>
            {
                Said::Shown { restructure: false }
            }
            EDITOR => Said::Editor {
                effect: chain.get(at)?.id,
            },
            REMOVE => {
                if chain.is_empty() {
                    return Some(Said::Shown { restructure: false });
                }
                let left = removed(chain, at);
                self.choose(&left, at.min(left.len().saturating_sub(1)));
                let label = (at < first).then_some("set an instrument");
                Said::Chain(left, label)
            }
            UP | DOWN => {
                let by: isize = if name == UP { -1 } else { 1 };
                let to = at as isize + by;
                if at < first || to < first as isize || to as usize >= chain.len() {
                    return Some(Said::Shown { restructure: false });
                }
                self.selected = chain.get(at).map(|effect| effect.id);
                Said::Chain(moved(chain, at, to as usize), None)
            }
            COPY => {
                self.copied = chain.get(at).cloned();
                Said::Shown { restructure: true }
            }
            PASTE => {
                let from = self.copied.clone()?;
                Said::Chain(pasted(chain, at, &from), Some("paste an effect's settings"))
            }
            PASTE_EFFECT => {
                let to = if chain.is_empty() { 0 } else { at + 1 };
                match self.pasting(chain, to) {
                    Ok(out) => {
                        self.choose(&out, to.clamp(first, out.len() - 1));
                        Said::Chain(out, Some("paste an effect"))
                    }
                    Err(why) => Said::Refused(why),
                }
            }
            REPLACE => {
                let row = self.shown().get(self.chosen?)?.clone();
                match self.replacing(chain, at, row["name"].as_str()) {
                    Ok(out) => {
                        self.choose(&out, at);
                        Said::Chain(out, None)
                    }
                    Err(why) => Said::Refused(why),
                }
            }
            PRESET => {
                // the settings of no name are chosen by setting something
                let Some(index) = index()?.checked_sub(1) else {
                    return Some(Said::Shown { restructure: true });
                };
                Said::Chain(self.loaded_at(chain, at, index), Some("load a preset"))
            }
            PRESET_NAME => {
                let def = chain.get(at)?.def.clone();
                let was = (self.preset_name.trim().is_empty(), self.name_is_kept(&def));
                self.preset_name = crate::turn::typed(tag, values)?.to_string();
                // the button says what it would do of the name
                let is = (self.preset_name.trim().is_empty(), self.name_is_kept(&def));
                Said::Shown {
                    restructure: was != is,
                }
            }
            KEEP => Said::Keep(Box::new(self.kept(chain, at, &self.preset_name).ok()?)),
            SIDE => Said::Sidechain {
                effect: chain.get(at)?.id,
                source: match index()? {
                    0 => None,
                    n => Some(sources.get(n - 1)?.1),
                },
            },
            BANDS => {
                // the band's name, and each part that moved with its value
                let (band, moved) = values.split_first().filter(|_| tag == "band")?;
                let (controls, bands) = self.bands_of(&chain.get(at)?.def);
                let band = bands.iter().find(|b| *band == b.name)?;
                let mut effects = chain.to_vec();
                for [part, value] in moved.as_chunks().0 {
                    let control = &controls[band.control(part.as_str()?)?];
                    effects = set(&effects, at, &control.name, value.as_f64()?);
                }
                Said::Chain(effects, Some("move a band"))
            }
            PAGE_CHOICE => {
                self.page = index()?;
                Said::Shown { restructure: true }
            }
            _ => {
                let n: usize = name.strip_prefix("fx:ctl:")?.parse().ok()?;
                let effect = chain.get(at)?;
                let (page, _) = self.page_of(effect);
                let control = page.get(n)?;
                Said::Chain(set(chain, at, &control.name, number?), None)
            }
        };
        Some(said)
    }
}

/// A family as the browser names it.
fn family_name(family: &Value) -> &'static str {
    FAMILIES
        .iter()
        .find(|(_, f)| f.is_some_and(|f| family == f))
        .map_or("", |(name, _)| name)
}

/// **Whether `control` is a setting of `effect`**: one a hand may move, and
/// neither a bus, which is its holder's to say, nor a note's of an
/// instrument.
pub fn sets(effect: &Effect, control: &Control) -> bool {
    control.editable()
        && !is_bus(&control.name)
        && (effect.id != INSTRUMENT || !NOTE_CONTROLS.contains(&control.name.as_str()))
}

/// Whether control `name` of a def says a bus: what it reads and writes, by
/// the names every family has, or a plugin's port.
fn is_bus(name: &str) -> bool {
    matches!(
        name,
        "in" | "out" | plugin_catalog::SIDECHAIN | plugin_catalog::REDUCTION
    ) || ["in:", "out:", "notes:"]
        .iter()
        .any(|port| name.starts_with(port))
}

/// **What may feed an effect's sidechain**, as its holder has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A bus of the multitrack.
    Bus(NodeId),
    /// A track, by a send to a bus.
    Track(NodeId),
}

/// The sources a holder offers, by what each is called.
pub type Sources = [(String, Source)];

/// **The value `effect` sets `control` to**: its own, or the def's default.
fn value_of(effect: &Effect, control: &Control) -> f64 {
    effect
        .values
        .get(&control.name)
        .copied()
        .unwrap_or(control.default)
}

/// **`chain` with an effect of `def` at its end**, at its defaults, with an
/// id the chain has not.
#[must_use]
pub fn inserted(chain: &[Effect], def: &str) -> Vec<Effect> {
    let mut out = chain.to_vec();
    out.push(Effect::new(mint(chain), def));
    out
}

/// **Where `chain`'s effects start**: past its instrument, when it is a
/// track's with that row over them.
#[must_use]
pub fn first_effect(chain: &[Effect]) -> usize {
    usize::from(chain.first().is_some_and(|e| e.id == INSTRUMENT))
}

/// **What `effect` is called**: its own name, or its def's; an instrument
/// says it is one, and one of no def is the default.
#[must_use]
pub fn called(effect: &Effect) -> String {
    let name = effect.name.clone().unwrap_or_else(|| effect.def.clone());
    match effect.id {
        INSTRUMENT if name.is_empty() => "Instrument: default".into(),
        INSTRUMENT => format!("Instrument: {name}"),
        _ => name,
    }
}

/// **`chain` without its effect `at`**: with the default instrument, where it
/// is the instrument.
#[must_use]
pub fn removed(chain: &[Effect], at: usize) -> Vec<Effect> {
    let mut out = chain.to_vec();
    if at < first_effect(chain) {
        out[at] = Effect::new(INSTRUMENT, "");
    } else if at < out.len() {
        out.remove(at);
    }
    out
}

/// **`chain` with its effect `from` moved to `to`.**
#[must_use]
pub fn moved(chain: &[Effect], from: usize, to: usize) -> Vec<Effect> {
    let mut out = chain.to_vec();
    if from < out.len() {
        let effect = out.remove(from);
        out.insert(to.min(out.len()), effect);
    }
    out
}

/// **Whether the chain going from `before` to `after` changes the panel's
/// rows**: an effect inserted, removed, moved, renamed or bypassed, which
/// the panel is drawn again for. A value set, or settings pasted, is not:
/// the panel corrects its controls in place ([`Effects::corrections`]), and
/// a slider drawn again under the hand that drags it is let go of.
#[must_use]
pub fn reshapes(before: &[Effect], after: &[Effect]) -> bool {
    !before.iter().map(row_of).eq(after.iter().map(row_of))
}

/// **What makes `effect`'s row of the panel**, and what it is made of: a chain
/// with one of these moved is a panel composed again, whoever moved it.
#[must_use]
pub fn row_of(
    effect: &Effect,
) -> (
    u64,
    &str,
    Option<&str>,
    bool,
    Option<&plugin_catalog::PluginReference>,
) {
    (
        effect.id,
        &effect.def,
        effect.name.as_deref(),
        effect.bypass,
        effect.plugin.as_ref(),
    )
}

/// **`chain` with its effect `at` bypassed, or not.**
#[must_use]
pub fn bypassed(chain: &[Effect], at: usize, bypass: bool) -> Vec<Effect> {
    let mut out = chain.to_vec();
    if let Some(effect) = out.get_mut(at) {
        effect.bypass = bypass;
    }
    out
}

/// **`chain` with every effect from `first` on bypassed, or heard again**:
/// heard, only those `kept` names, by id, where some of them are still there,
/// so one bypassed by itself before the whole chain was stays so; every one
/// where none is.
#[must_use]
pub fn all_bypassed(chain: &[Effect], first: usize, bypass: bool, kept: &[u64]) -> Vec<Effect> {
    let mut out = chain.to_vec();
    let effects = out.get_mut(first..).unwrap_or_default();
    let remembered = effects.iter().any(|e| kept.contains(&e.id));
    for effect in effects {
        effect.bypass = bypass || (remembered && !kept.contains(&effect.id));
    }
    out
}

/// [`Effects::done`], `named` being what a def calls a control for a person.
fn done_named(
    was: &[Effect],
    now: &[Effect],
    named: &dyn Fn(&Effect, &str) -> Option<String>,
) -> String {
    let held = |chain: &[Effect], id: u64| chain.iter().any(|e| e.id == id);
    let new: Vec<&Effect> = now.iter().filter(|e| !held(was, e.id)).collect();
    let gone: Vec<&Effect> = was.iter().filter(|e| !held(now, e.id)).collect();
    match (&new[..], &gone[..]) {
        ([one], []) => return format!("insert {}", one.called()),
        ([], [one]) => return format!("remove {}", one.called()),
        ([new], [gone]) => return format!("replace {} with {}", gone.called(), new.called()),
        ([], []) => {}
        _ => return "edit the effects".into(),
    }
    let ids = |chain: &[Effect]| -> Vec<u64> { chain.iter().map(|e| e.id).collect() };
    let (before, after) = (ids(was), ids(now));
    if before != after {
        let others = |ids: &[u64], one: u64| -> Vec<u64> {
            ids.iter().copied().filter(|id| *id != one).collect()
        };
        return (now.iter())
            .find(|e| others(&before, e.id) == others(&after, e.id))
            .map_or_else(
                || "move the effects".into(),
                |e| format!("move {}", e.called()),
            );
    }
    let Some((before, after)) = was.iter().zip(now).find(|(a, b)| a != b) else {
        return "edit the effects".into();
    };
    let name = after.called();
    if before.bypass != after.bypass {
        let done = if after.bypass { "bypass" } else { "turn on" };
        return format!("{done} {name}");
    }
    let mut set = (after.values.iter()).filter(|(k, v)| before.values.get(*k) != Some(*v));
    match (set.next(), set.next()) {
        (Some((control, _)), None) => {
            clausters_editing::multitrack::control_set(after, control, named(after, control))
        }
        _ => format!("set {name}"),
    }
}

/// **`chain` with control `name` of its effect `at` set to `value`.**
#[must_use]
pub fn set(chain: &[Effect], at: usize, name: &str, value: f64) -> Vec<Effect> {
    let mut out = chain.to_vec();
    if let Some(effect) = out.get_mut(at) {
        effect.values.insert(name.to_string(), value);
    }
    out
}

/// **`chain` with `from`'s settings on its effect `at`**: its values and its
/// state, when the two are of one def; the chain as it is otherwise.
#[must_use]
pub fn pasted(chain: &[Effect], at: usize, from: &Effect) -> Vec<Effect> {
    let mut out = chain.to_vec();
    if let Some(effect) = out.get_mut(at)
        && effect.def == from.def
    {
        effect.values.clone_from(&from.values);
        effect.state.clone_from(&from.state);
    }
    out
}

/// **`from`'s chain as `to` takes it**: every effect and no instrument, ids its chain had
/// not, after what `to` holds.
#[must_use]
pub fn appended(to: &[Effect], from: &[Effect]) -> Vec<Effect> {
    let mut out = to.to_vec();
    for effect in &from[first_effect(from)..] {
        let mut copy = effect.clone();
        copy.id = mint(&out);
        out.push(copy);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<Value> {
        vec![
            json!({"name": "verb", "family": "synth", "kind": "effect", "tags": ["reverb"],
                   "channels": "stereo", "inputs": 2, "outputs": 2,
                   "controls": [{"name": "in", "default": 0}, {"name": "out", "default": 0},
                                {"name": "room", "default": 0.5, "min": 0.0, "max": 1.0}]}),
            json!({"name": "eq", "family": "faust", "kind": "effect", "tags": ["eq"],
                   "channels": "stereo", "inputs": 2, "outputs": 2, "controls": []}),
            json!({"name": "lead", "family": "synth", "kind": "instrument", "tags": [],
                   "channels": "stereo", "inputs": 0, "outputs": 2, "controls": []}),
        ]
    }

    fn effects() -> Effects {
        Effects {
            catalog: catalog(),
            ..Effects::default()
        }
    }

    /// **A value has room for the longest its control writes**, and a control
    /// is named by its tip.
    #[test]
    fn a_value_has_room_for_the_longest_of_its_range() {
        let control: Control = serde_json::from_value(json!({
            "name": "freq", "default": 440.0, "min": 20.0, "max": 20000.0, "warp": "exp", "unit": "Hz",
        }))
        .unwrap();
        let room = widest(&control).chars().count();
        for value in [20.0, 2792.0, 12345.0, 20000.0] {
            let text = node_editor::text(&control, value);
            assert!(text.chars().count() <= room, "{text}");
        }
        // a range in decibels ends in whole numbers and is not read in them
        let gain: Control = serde_json::from_value(json!({
            "name": "gain", "default": 0.0, "min": -18.0, "max": 18.0, "unit": "dB",
        }))
        .unwrap();
        let room = widest(&gain).chars().count();
        for text in [
            node_editor::text(&gain, -6.7134),
            node_editor::text(&gain, -17.44),
            DRIVEN.into(),
        ] {
            assert!(text.chars().count() <= room, "{text}");
        }
    }

    /// **The browser shows effects first, then by tag, family and name.**
    /// **A value set keeps the panel, a row changed draws it again**: a
    /// slider dragged is corrected under the hand, never drawn anew.
    #[test]
    fn only_a_change_of_rows_draws_the_panel_again() {
        let chain = vec![Effect::new(1, "darken"), Effect::new(2, "eq")];
        assert!(!reshapes(&chain, &set(&chain, 0, "freq", 5000.0)));
        assert!(reshapes(&chain, &bypassed(&chain, 0, true)));
        assert!(reshapes(&chain, &moved(&chain, 0, 1)));
        assert!(reshapes(&chain, &chain[..1]));
    }

    #[test]
    fn the_browser_filters_by_kind_tag_family_and_name() {
        let mut fx = effects();
        let names = |fx: &Effects| -> Vec<String> {
            fx.shown()
                .iter()
                .map(|r| r["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(&fx), ["verb", "eq"]);
        assert_eq!(fx.tags(), ["reverb", "eq"]);
        fx.tag = 2;
        assert_eq!(names(&fx), ["eq"]);
        fx.tag = 0;
        fx.family = 2;
        assert_eq!(names(&fx), ["eq"]);
        fx.family = 0;
        fx.text = "VE".into();
        assert_eq!(names(&fx), ["verb"]);
        fx.kind = 1;
        fx.text.clear();
        assert_eq!(names(&fx), ["lead"]);
    }

    /// **What the def chosen is decides what is done with it**, and not the
    /// kind the browser filters by: an instrument is a track of notes' and is
    /// refused by any other chain.
    #[test]
    fn an_instrument_is_set_or_refused_and_never_inserted() {
        let mut fx = effects();
        fx.kind = KINDS.len() - 1;
        let row = fx.shown().iter().position(|r| r["name"] == "lead");
        let row = json!([row.unwrap()]);
        let choose = |fx: &mut Effects, chain: &[Effect]| {
            fx.said(
                "fx:catalog",
                "activate",
                std::slice::from_ref(&row),
                chain,
                &[],
            )
        };
        let of_notes = [Effect::new(INSTRUMENT, "default")];
        let Some(Said::Chain(set, _)) = choose(&mut fx, &of_notes) else {
            panic!("set");
        };
        assert_eq!((set.len(), set[0].def.as_str()), (1, "lead"));
        let Some(Said::Refused(why)) = choose(&mut fx, &[]) else {
            panic!("refused");
        };
        assert!(why.starts_with("lead is an instrument"), "{why}");
    }

    /// **The chain's edits**: an insert at the end with a new id, a move, a
    /// bypass, a value, and settings pasted only onto the same def.
    #[test]
    fn a_chain_is_edited_by_what_the_panel_says() {
        let mut fx = effects();
        let chain = inserted(&[], "verb");
        let chain = inserted(&chain, "eq");
        assert_eq!(chain.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 2]);
        let chain = moved(&chain, 1, 0);
        assert_eq!(chain[0].def, "eq");
        fx.choose(&chain, 1);
        let Some(Said::Chain(chain, _)) = fx.said("fx:ctl:0", "0.75", &[json!(0.75)], &chain, &[])
        else {
            panic!("a control sets the effect");
        };
        assert_eq!(chain[1].values["room"], 0.75);
        let Some(Said::Chain(chain, _)) = fx.said("fx:bypass", "1", &[json!(1)], &chain, &[])
        else {
            panic!("bypassed");
        };
        assert!(chain[1].bypass);
        // a button acts on its click alone
        fx.said("fx:copy", "1", &[json!(1)], &chain, &[]);
        assert!(fx.copied.is_none(), "its value up asks nothing");
        fx.said("fx:copy", "click", &[], &chain, &[]);
        let pasted_eq = pasted(&chain, 0, fx.copied.as_ref().unwrap());
        assert_eq!(
            pasted_eq[0].values, chain[0].values,
            "another def takes nothing"
        );
        let copied = appended(&chain, &chain);
        assert_eq!(
            copied.iter().map(|e| e.id).collect::<Vec<_>>(),
            [2, 1, 3, 4]
        );
    }

    /// **An effect copied is put in a chain or in the place of another**, with
    /// its values and an id the chain has not; one put in the place of another
    /// keeps its place and its bypass, and an instrument is neither pasted nor
    /// replaced.
    #[test]
    fn an_effect_copied_is_pasted_and_replaces_another() {
        let mut fx = effects();
        assert!(fx.copied_effect().is_err() && fx.pasting(&[], 0).is_err());
        let chain = fx.inserted(&fx.inserted(&[], "verb"), "eq");
        let chain = set(&bypassed(&chain, 1, true), 0, "room", 0.75);
        fx.choose(&chain, 0);
        fx.said("fx:copy", "click", &[], &chain, &[]);

        let Some(Said::Chain(out, _)) = fx.said("fx:paste_effect", "click", &[], &chain, &[])
        else {
            panic!("pasted");
        };
        let said = |chain: &[Effect]| -> Vec<(u64, String, bool)> {
            (chain.iter())
                .map(|e| (e.id, e.def.clone(), e.bypass))
                .collect()
        };
        let row = |id, def: &str, bypass| (id, def.to_string(), bypass);
        assert_eq!(
            said(&out),
            [
                row(1, "verb", false),
                row(3, "verb", false),
                row(2, "eq", true)
            ]
        );
        assert_eq!(out[1].values["room"], 0.75);
        assert_eq!(fx.place(&out), 1, "the one pasted is the one chosen");

        let out = fx.replacing(&chain, 1, None).unwrap();
        assert_eq!(said(&out), [row(1, "verb", false), row(3, "verb", true)]);
        assert_eq!(out[1].values["room"], 0.75);
        let out = fx.replacing(&chain, 0, Some("eq")).unwrap();
        assert_eq!(said(&out), [row(3, "eq", false), row(2, "eq", true)]);
        assert!(out[0].values.is_empty(), "at its defaults");
        assert_eq!(fx.done(&chain, &out), "replace verb with eq");

        let track = [vec![Effect::new(INSTRUMENT, "pluck")], chain.clone()].concat();
        assert!(fx.replacing(&track, 0, Some("eq")).is_err());
        assert_eq!(fx.pasting(&track, 0).unwrap()[0].id, INSTRUMENT);
        fx.copied = Some(track[0].clone());
        assert!(fx.pasting(&chain, 0).is_err(), "no effect was copied");
    }

    /// **The browser's name is a text typed**: what the field holds, as it
    /// says it, whatever its letters spell, and none of it every def.
    #[test]
    fn the_browser_lists_what_the_name_typed_holds() {
        let mut fx = Effects {
            catalog: vec![
                json!({"name": "comp", "kind": "effect"}),
                json!({"name": "verb", "kind": "effect"}),
            ],
            ..Effects::default()
        };
        for (typed, listed) in [("comp", 1), ("focus", 0), ("12", 0), ("", 2)] {
            assert!(fx.said(SEARCH, typed, &[], &[], &[]).is_some());
            assert_eq!((fx.text.as_str(), fx.shown().len()), (typed, listed));
        }
        fx.said(SEARCH, "verb", &[], &[], &[]);
        fx.said(SEARCH, "focus", &[json!(0)], &[], &[]);
        assert_eq!(fx.text, "verb", "the focus gone is no text");
    }

    /// **An effect's presets are its def's**: kept with every control stated,
    /// listed before a plugin's own programs, the one it is set to read off
    /// its values, and loaded whole, the plugin's state with them.
    #[test]
    fn a_preset_is_kept_listed_and_loaded_by_its_name() {
        let program = plugin_catalog::Parameter::PROGRAM;
        let mut fx = Effects {
            catalog: vec![json!({"name": "verb", "family": "plugin", "controls": [
                {"name": "in", "default": 0}, {"name": "in:0", "default": -1},
                {"name": "room", "default": 0.5},
                {"name": "damp", "default": 0.1},
                {"name": "param:9", "default": 0.0, "flags": program,
                 "labels": ["Hall", "Plate", "Spring"]}]})],
            ..Effects::default()
        };
        let mut chain = set(&inserted(&[], "verb"), 0, "room", 0.9);
        chain[0].state = Some(json!([1]));
        assert!(fx.said(PRESET_NAME, "Big", &[], &chain, &[]).is_some());
        let Some(Said::Keep(big)) = fx.said(KEEP, "click", &[], &chain, &[]) else {
            panic!("kept");
        };
        assert_eq!((big.def.as_str(), big.name.as_str()), ("verb", "Big"));
        assert_eq!((big.values["room"], big.values["damp"]), (0.9, 0.1));
        assert!(
            !big.values.contains_key("in") && !big.values.contains_key("in:0"),
            "where it reads is no setting"
        );
        assert!(fx.kept(&chain, 0, "  ").is_err());

        fx.presets.insert("verb".into(), vec![*big]);
        assert!(fx.name_is_kept("verb"));
        let names = fx.presets_listed(Some(&chain[0]));
        assert_eq!(names.0, ["No preset", "Big", "Hall", "Plate", "Spring"]);
        assert_eq!(names.1, 1);
        let moved = set(&chain, 0, "damp", 0.7);
        assert_eq!(fx.presets_listed(Some(&moved[0])).1, 0, "of no name now");

        let Some(Said::Chain(plate, _)) = fx.said(PRESET, "3", &[], &moved, &[]) else {
            panic!("a program is a control's value");
        };
        assert_eq!(plate[0].values["param:9"], 0.5);
        assert_eq!(plate[0].values["damp"], 0.7);
        assert_eq!(fx.presets_listed(Some(&plate[0])).1, 3);
        assert_eq!(fx.loaded(&moved, 0, "Plate").unwrap(), plate);

        let mut other = plate.clone();
        other[0].state = Some(json!([2]));
        let big = fx.loaded(&other, 0, "Big").unwrap();
        assert_eq!(big[0].values["damp"], 0.1);
        assert_eq!(
            states_given(&other, &big),
            [(1, [Some(json!([2])), Some(json!([1]))])]
        );
        assert!(
            states_given(&chain, &moved).is_empty(),
            "a value is no state"
        );
        assert!(fx.loaded(&chain, 0, "Small").is_err());
        let named = preset_names(fx.catalog.clone(), fx.presets.clone());
        assert_eq!(named["verb"], ["Big", "Hall", "Plate", "Spring"]);
    }

    /// **The panel of an effect is its def's controls**, its `in` and `out`
    /// left out, each showing the effect's value or the default.
    #[test]
    fn the_panel_shows_the_effect_s_controls() {
        let fx = effects();
        let mut verb = Effect::new(1, "verb");
        verb.values.insert("room".into(), 0.25);
        let ids: crate::forms::Ids = names()
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n, i as i32 + 100))
            .collect();
        let sections = fx.sections(&ids, "Track 1", &[verb.clone()], &[], &|_, _| {
            View::default()
        });
        assert_eq!(sections[2].0, "verb");
        let [named, control] = &sections[2].1[..] else {
            panic!("room alone: {:?}", sections[2].1)
        };
        assert_eq!(named["children"][0]["text"], "room");
        // its value keeps the width of its widest, which only a packed row gives
        assert_eq!(named["pack"], true);
        assert!(named["children"][1]["widest"].is_string());
        assert_eq!(control["type"], "slider");
        let shown = fx.corrections(&ids, &[verb], &[], &|_, _| View::default());
        let ctl = ids["fx:ctl:0"];
        assert!(
            shown
                .iter()
                .any(|(id, props)| *id == ctl && props["value"] == json!(0.25))
        );
    }

    /// **A def that says its gain reduction has its meter**, over the bus it
    /// is said on while the effect sounds and over none while it does not.
    #[test]
    fn a_def_that_says_its_reduction_has_a_meter() {
        let mut fx = effects();
        fx.catalog[0]["reduction"] = json!(2);
        let ids: crate::forms::Ids = names().into_iter().zip(100..).collect();
        let sounding = |_: u64, control: &str| View {
            reads: (control == "reduction").then_some((40, 2)),
            ..View::default()
        };
        let chain = [Effect::new(1, "verb")];
        let shown = |view: &dyn Fn(u64, &str) -> View| {
            let sections = fx.sections(&ids, "Track 1", &chain, &[], view);
            let meter = sections[2].1[0]["children"][1].clone();
            assert_eq!(
                (&meter["type"], &meter["channels"], &meter["origin"]),
                (&json!("meter"), &json!(2), &json!("top"))
            );
            let told = fx.corrections(&ids, &chain, &[], view);
            let (_, props) = told.iter().find(|(id, _)| *id == ids[REDUCTION]).unwrap();
            assert_eq!(props["bus"], meter["bus"]);
            meter["bus"].clone()
        };
        assert_eq!(shown(&sounding), json!(40));
        assert_eq!(shown(&|_, _| View::default()), json!(-1));
        let plain = [Effect::new(1, "eq")];
        let told = fx.corrections(&ids, &plain, &[], &sounding);
        assert!(told.iter().all(|(id, _)| *id != ids[REDUCTION]));
    }

    /// **An entry says which effect and what was done to it.**
    #[test]
    fn a_chain_edited_is_named_by_what_changed() {
        let mut echo = Effect::new(1, "echo");
        echo.name = Some("Tape".into());
        let was = vec![echo, Effect::new(2, "verb"), Effect::new(3, "eq")];
        let mut fx = effects();
        let done = |was: &[Effect], now: &[Effect]| fx.done(was, now);
        assert_eq!(done(&was, &removed(&was, 1)), "remove verb");
        assert_eq!(done(&removed(&was, 1), &was), "insert verb");
        assert_eq!(done(&was, &moved(&was, 0, 2)), "move Tape");
        let off = bypassed(&was, 1, true);
        assert_eq!(done(&was, &off), "bypass verb");
        assert_eq!(done(&off, &was), "turn on verb");
        assert_eq!(
            done(&was, &set(&was, 0, "delay_time", 0.2)),
            "set Tape delay time"
        );
        // a plugin's parameter by the name the panel shows, never its number
        let ahead = set(&was, 1, "param:1541051435", 0.2);
        assert_eq!(done(&was, &ahead), "set verb");
        fx.catalog[0]["controls"] = json!([
            {"name": "param:1541051435", "default": 0.0, "label": "Lookahead"},
        ]);
        assert_eq!(fx.done(&was, &ahead), "set verb Lookahead");
    }

    /// **An equalizer has its bands over what it is given**, each part under
    /// the parameter its control shows, whatever page that is on; where none
    /// does, a hand's move of a point is one edit of the chain.
    #[test]
    fn an_equalizer_has_its_bands() {
        let mut fx = effects();
        let control = |name: &str, (lo, hi, at): (f64, f64, f64), band: &str| json!({"name": name, "min": lo, "max": hi, "default": at, "band": band});
        fx.catalog[1]["controls"] = json!([
            control("f1", (20.0, 20_000.0, 1000.0), "body freq"),
            control("g1", (-18.0, 18.0, 0.0), "body gain"),
        ]);
        let ids: crate::forms::Ids = names().into_iter().zip(100..).collect();
        let mut effect = Effect::new(1, "eq");
        effect.values.insert("g1".into(), 6.0);
        let chain = [effect];
        let shown = |view: &dyn Fn(u64, &str) -> View| {
            let sections = fx.sections(&ids, "Track 1", &chain, &[], view);
            let bands = sections[2].1[0].clone();
            assert_eq!(bands["view"], "spectrum");
            let told = fx.corrections(&ids, &chain, &[], view);
            let (_, props) = told.iter().find(|(id, _)| *id == ids[BANDS]).unwrap();
            for (key, v) in props {
                assert_eq!(&bands[key], v);
            }
            bands
        };
        let alone = shown(&|_, _| View::default());
        assert_eq!(
            (&alone["bus"], &alone["band_range"]),
            (&json!(-1), &json!(18.0))
        );
        assert_eq!(alone["bands"][0]["gain"], 6.0);
        assert_eq!(alone["bands"][0].get("params"), None);
        let sounding = shown(&|_, control| View {
            shows: (control != GIVEN).then(|| json!({"param": control.len()})),
            reads: (control == GIVEN).then_some((8, 2)),
            ..View::default()
        });
        assert_eq!(
            (&sounding["bus"], &sounding["channels"]),
            (&json!(8), &json!(2))
        );
        assert_eq!(
            sounding["bands"][0]["params"],
            json!({"freq": 2, "gain": 2})
        );

        let moved = [
            json!("body"),
            json!("freq"),
            json!(500.0),
            json!("gain"),
            json!(-3.0),
        ];
        let Some(Said::Chain(left, _)) = fx.said(BANDS, "band", &moved, &chain, &[]) else {
            panic!("an edit of the chain");
        };
        assert_eq!((left[0].values["f1"], left[0].values["g1"]), (500.0, -3.0));
        let plain = fx.corrections(&ids, &[Effect::new(1, "verb")], &[], &|_, _| {
            View::default()
        });
        assert!(plain.iter().all(|(id, _)| *id != ids[BANDS]));
    }
}
