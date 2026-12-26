//! **The layers a window's look is made of**, kept as they were laid and
//! never as their sum.
//!
//! A host draws from two tables, its colors ([`Theme`]) and its sizes
//! ([`Metrics`]). What fills them comes from several hands, each over the one
//! before: the look in force, the theme in force and an application's own, the
//! configuration, and what a script sent ([`Layer`]). Keeping them apart is what lets one move without
//! the others: another look puts other colors under what was laid over it, and
//! a role given up (`null`) goes back to what the layer under it says.
//!
//! **A theme is scoped by application as the keys are** ([`super::keymap`]):
//! in a table, a value that is itself a table is a *scope's*, and it holds in
//! the windows that name the scope in their `keys` prop -- the same names, so
//! there is one namespace of applications. A window that names several reads
//! them in its order, the last over the others. A scope may name a look of its
//! own, and keeps it whatever look the host is in.
//!
//! **A color may differ by look**: the tables named `dark` and `light` are no
//! scope's, and hold what is laid while that look is the one drawn, scopes
//! among it, over what the table around them says of the same scope.
//!
//! Within a layer a scope's table goes over the host's; a later layer goes
//! over both. A window's own `metrics` go over every layer. Containers' own `theme` and `color` props come after all of it,
//! as the tree is resolved ([`super::widget::resolve_style`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::theme::{self, LOOK, Theme};
use serde_json::{Map, Value};

use super::widget::{Widget, WidgetKind};

/// The reserved key of a sizes' table: the density the whole set is generated
/// at before any role is laid over it.
const SCALE: &str = "scale";

/// Whose hand laid a table, from the first laid to the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// The theme in force in every window ([`Styles::put_theme`]).
    Theme,
    /// The themes in force in one application each, over it.
    Application,
    /// The reader's configuration (`[gui.theme]`, `[gui.metrics]`).
    Config,
    /// What a script sent (`/gui_theme`, `/gui_metrics`).
    Script,
}

/// How many layers there are.
const LAYERS: usize = 4;

/// The two looks a table of colors may differ by, and whether each is dark.
const LOOKS: [(&str, bool); 2] = [("dark", true), ("light", false)];

/// Where an entry holds: in the windows of a scope, or in every one, and in
/// one look, or in both.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    scope: Option<String>,
    dark: Option<bool>,
}

/// The entries of one layer, by where they hold.
type Entries<V> = BTreeMap<Place, BTreeMap<String, V>>;

/// The layers: see the module.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Styles {
    /// The look last chosen, by a reader or by a script, over the one the
    /// layers name.
    look: Option<String>,
    colors: [Entries<String>; LAYERS],
    sizes: [Entries<f64>; LAYERS],
}

impl Styles {
    /// **Lays a table of colors on `layer`**: a role's color, a scope's table,
    /// or `null` to give a role or a scope up. What cannot be read is skipped,
    /// and reported.
    ///
    /// The reserved `look` a script sends is the look in force from then on,
    /// as a reader's choice is: whichever of the two came last.
    pub fn lay_theme(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut rest = table.clone();
        if layer == Layer::Script
            && let Some(look) = rest.remove(LOOK)
        {
            match look.as_str() {
                Some(name) if Theme::look(name).is_some() => self.look = Some(name.to_string()),
                _ if look.is_null() => self.look = None,
                _ => warnings.push(format!("theme: unknown look {look}")),
            }
        }
        let entries = &mut self.colors[layer as usize];
        let read = |role: &str, value: &Value| {
            let hex = value.as_str().unwrap_or_default();
            match Theme::default().overlay([(role, hex)]).pop() {
                Some(warning) => Err(warning),
                None => Ok(hex.to_string()),
            }
        };
        for (look, dark) in LOOKS {
            match rest.remove(look) {
                Some(Value::Object(table)) => {
                    let read = |role: &str, value: &Value| match role {
                        LOOK => Err(format!("theme: the {look} colors name no look")),
                        role => read(role, value),
                    };
                    let mut told = Vec::new();
                    lay(
                        entries,
                        Some(dark),
                        &table,
                        &mut told,
                        theme::canonical,
                        &read,
                    );
                    warnings.extend(told.into_iter().map(|w| format!("{look}: {w}")));
                }
                Some(Value::Null) => entries.retain(|place, _| place.dark != Some(dark)),
                Some(_) => warnings.push(format!("theme: '{look}' is a table of colors")),
                None => {}
            }
        }
        lay(entries, None, &rest, &mut warnings, theme::canonical, &read);
        warnings
    }

    /// **Puts a theme in force**, in every window or in `scope`'s alone, in
    /// place of the one that was: whole, so nothing of the last one stays.
    /// `None` leaves none.
    pub fn put_theme(
        &mut self,
        scope: Option<&str>,
        theme: Option<&clausters_core::formats::theme::Theme>,
    ) -> Vec<String> {
        let layer = match scope {
            None => Layer::Theme,
            Some(_) => Layer::Application,
        };
        let stays = |place: &Place| scope.is_some() && place.scope.as_deref() != scope;
        self.colors[layer as usize].retain(|place, _| stays(place));
        self.sizes[layer as usize].retain(|place, _| stays(place));
        let Some(theme) = theme else {
            return Vec::new();
        };
        let (colors, sizes) = theme.tables(scope);
        let mut warnings = self.lay_theme(layer, &colors);
        warnings.extend(self.lay_metrics(layer, &sizes));
        warnings
    }

    /// **Lays a table of sizes on `layer`**, by the same rules.
    pub fn lay_metrics(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let mut warnings = Vec::new();
        lay(
            &mut self.sizes[layer as usize],
            None,
            table,
            &mut warnings,
            |role| role,
            &size_of,
        );
        warnings
    }

    /// **The host's look from now on**, dark or light. Answers whether it
    /// moved.
    pub fn choose(&mut self, dark: bool) -> bool {
        let was = self.dark();
        self.look = Some(if dark { "dark" } else { "light" }.to_string());
        was != dark
    }

    /// Whether the look in force is the dark one.
    pub fn dark(&self) -> bool {
        self.dark_in(&[])
    }

    /// Whether a window in `scopes` is drawn dark.
    pub fn dark_in(&self, scopes: &[String]) -> bool {
        self.look_in(scopes) == "dark"
    }

    /// The look a window in `scopes` is drawn in: the one its last scope that
    /// names one does, else the host's.
    fn look_in(&self, scopes: &[String]) -> &str {
        let named = |scope: Option<String>| {
            self.colors.iter().rev().find_map(|layer| {
                let place = Place {
                    scope: scope.clone(),
                    dark: None,
                };
                layer.get(&place)?.get(LOOK)
            })
        };
        scopes
            .iter()
            .rev()
            .find_map(|scope| named(Some(scope.clone())))
            .or(self.look.as_ref())
            .or_else(|| named(None))
            .map_or("dark", String::as_str)
    }

    /// Whether anything was laid on any scope, so a window may be drawn in
    /// other tables than the host's.
    pub fn any_scoped(&self) -> bool {
        let scoped = |place: &Place| place.scope.is_some();
        self.colors.iter().any(|l| l.keys().any(scoped))
            || self.sizes.iter().any(|l| l.keys().any(scoped))
    }

    /// **The colors of a window in `scopes`**, the host's own for none.
    pub fn theme(&self, scopes: &[String]) -> Theme {
        let mut colors = Theme::look(self.look_in(scopes)).unwrap_or_default();
        let dark = Some(self.dark_in(scopes));
        let roles = in_order(&self.colors, scopes, dark).filter(|(role, _)| *role != LOOK);
        // one overlay of them all: whether any layer names a color of the
        // code's decides whether the code follows the ground
        colors.overlay(roles.map(|(role, hex)| (role, hex.as_str())));
        colors
    }

    /// **The colors window `tree` is resolved from**
    /// ([`super::widget::resolve_style`]): its scopes', or the host's for a
    /// tree that is no window yet, a subtree about to be put in one.
    pub fn theme_of(&self, tree: &Widget) -> Arc<Theme> {
        let scopes = match &tree.kind {
            WidgetKind::Window { keys, .. } => keys.as_slice(),
            _ => &[],
        };
        Arc::new(self.theme(scopes))
    }

    /// **The sizes of a window in `scopes`**, in logical pixels.
    ///
    /// The density is the last one named, and every role laid stands over
    /// what it generates.
    pub fn metrics(&self, scopes: &[String]) -> Metrics {
        self.metrics_under(scopes, &Map::new())
    }

    /// **The sizes of a window in `scopes` with a table `own`**, its
    /// `metrics` prop, over every layer. What of it cannot be read is
    /// skipped, as [`Styles::unread_sizes`] says.
    pub fn metrics_under(&self, scopes: &[String], own: &Map<String, Value>) -> Metrics {
        let own = own
            .iter()
            .filter_map(|(role, value)| Some((role.as_str(), size_of(role, value).ok()?)));
        let all: Vec<(&str, f64)> = in_order(&self.sizes, scopes, None)
            .map(|(role, &size)| (role, size))
            .chain(own)
            .collect();
        let mut sizes = Metrics::default();
        let density = all.iter().rfind(|(role, _)| *role == SCALE);
        sizes.overlay(density.copied());
        sizes.overlay(all.into_iter().filter(|(role, _)| *role != SCALE));
        sizes
    }

    /// What of a window's `metrics` prop cannot be read.
    pub fn unread_sizes(own: &Map<String, Value>) -> Vec<String> {
        own.iter()
            .filter_map(|(role, value)| size_of(role, value).err())
            .collect()
    }
}

/// A size a table names, or why it is none.
fn size_of(role: &str, value: &Value) -> Result<f64, String> {
    let Some(size) = value.as_f64() else {
        return Err(format!("metrics: '{role}' needs a number"));
    };
    match Metrics::default().overlay([(role, size)]).pop() {
        Some(warning) => Err(warning),
        None => Ok(size),
    }
}

/// Every entry a window in `scopes` reads, from the first laid to the last:
/// layer by layer, the host's own and then each scope's, each with what it
/// says of the look `dark` alone over it.
fn in_order<'a, V>(
    layers: &'a [Entries<V>; LAYERS],
    scopes: &'a [String],
    dark: Option<bool>,
) -> impl Iterator<Item = (&'a str, &'a V)> {
    layers.iter().flat_map(move |layer| {
        std::iter::once(None)
            .chain(scopes.iter().cloned().map(Some))
            .flat_map(move |scope| {
                let place = |dark| Place {
                    scope: scope.clone(),
                    dark,
                };
                let (both, one) = (place(None), dark.map(|dark| place(Some(dark))));
                std::iter::once(both).chain(one)
            })
            .filter_map(|place| layer.get(&place))
            .flatten()
            .map(|(role, value)| (role.as_str(), value))
    })
}

/// Lays `table` on one layer's entries, those of one look for a `dark`, `name`
/// answering the name a role is
/// kept under and `read` its value, or why it is none.
fn lay<V>(
    entries: &mut Entries<V>,
    dark: Option<bool>,
    table: &Map<String, Value>,
    warnings: &mut Vec<String>,
    name: fn(&str) -> &str,
    read: &dyn Fn(&str, &Value) -> Result<V, String>,
) {
    let mut into = |scope: Option<&str>, table: &Map<String, Value>| {
        let key = Place {
            scope: scope.map(str::to_string),
            dark,
        };
        let held = entries.entry(key.clone()).or_default();
        for (role, value) in table {
            let name = name(role);
            if value.is_null() {
                held.remove(name);
                continue;
            }
            if value.is_object() {
                continue;
            }
            match read(role, value) {
                Ok(value) => drop(held.insert(name.to_string(), value)),
                Err(why) => warnings.push(match scope {
                    Some(scope) => format!("{scope}: {why}"),
                    None => why,
                }),
            }
        }
        if held.is_empty() {
            entries.remove(&key);
        }
    };
    into(None, table);
    for (scope, inner) in table {
        if let Value::Object(inner) = inner {
            into(Some(scope), inner);
        }
    }
    // a scope given up: a name the host's own table has no such role by
    for (scope, _) in table.iter().filter(|(_, v)| v.is_null()) {
        entries.remove(&Place {
            scope: Some(scope.clone()),
            dark,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn scopes(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// **Another look leaves what was laid over it**, and a role given up
    /// goes back to the layer under it.
    #[test]
    fn a_look_changes_under_what_was_laid_over_it() {
        let mut s = Styles::default();
        assert_eq!(s.theme(&[]), Theme::dark());
        s.lay_theme(
            Layer::Config,
            &table(json!({"accent": "#ff0000", "ring": "#00ff00"})),
        );
        s.lay_theme(Layer::Script, &table(json!({"accent": "#0000ff"})));
        assert!(s.choose(false));
        let light = s.theme(&[]);
        assert_eq!(light.background, Theme::light().background);
        assert_eq!(light.accent, [0.0, 0.0, 1.0, 1.0], "the script's");
        assert_eq!(light.focus, [0.0, 1.0, 0.0, 1.0], "the configuration's");

        s.lay_theme(
            Layer::Script,
            &table(json!({"accent": null, "look": "dark"})),
        );
        assert_eq!(s.theme(&[]).accent, [1.0, 0.0, 0.0, 1.0]);
        assert!(s.dark(), "the look last sent");
        s.lay_theme(Layer::Config, &table(json!({"look": "light"})));
        assert!(s.dark(), "a layer's look is under a chosen one");
        s.lay_theme(Layer::Script, &table(json!({"look": null})));
        assert!(!s.dark());
    }

    /// **A scope's table holds in the windows that name it**, over the host's
    /// of its layer and under a later layer's, and its own look stands
    /// whatever the host's is.
    #[test]
    fn a_scope_s_table_holds_where_it_is_named() {
        let mut s = Styles::default();
        let editor = scopes(&["editor"]);
        assert!(!s.any_scoped());
        s.lay_theme(
            Layer::Config,
            &table(json!({"accent": "#ff0000",
                "editor": {"accent": "#00ff00", "look": "light"}})),
        );
        assert!(s.any_scoped());
        assert_eq!(s.theme(&scopes(&["audio"])), s.theme(&[]));
        assert_eq!(s.theme(&editor).accent, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(s.theme(&editor).background, Theme::light().background);
        assert_eq!(s.theme(&[]).accent, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s.theme(&[]).background, Theme::dark().background);
        s.choose(true);
        assert_eq!(s.theme(&editor).background, Theme::light().background);

        // the window's last scope reads over the others
        s.lay_theme(
            Layer::Config,
            &table(json!({"entry": {"accent": "#0000ff"}})),
        );
        let both = scopes(&["editor", "entry"]);
        assert_eq!(s.theme(&both).accent, [0.0, 0.0, 1.0, 1.0]);

        let up = table(json!({"editor": null, "entry": null}));
        s.lay_theme(Layer::Script, &up);
        assert!(s.any_scoped(), "each layer gives up its own");
        s.lay_theme(Layer::Config, &up);
        assert!(!s.any_scoped());
    }

    /// The sizes read by the same rules, a density under every role laid.
    #[test]
    fn a_density_is_laid_under_every_role() {
        let mut s = Styles::default();
        s.lay_metrics(Layer::Config, &table(json!({"pad": 10, "scale": 2.0})));
        s.lay_metrics(
            Layer::Script,
            &table(json!({"scale": 1.0, "audio": {"scale": 1.5, "gap": -1}})),
        );
        let host = s.metrics(&[]);
        assert_eq!(host.pad, 10.0, "the role stands");
        assert_eq!(host.control_h, Metrics::default().control_h);
        let audio = s.metrics(&scopes(&["audio"]));
        assert_eq!(audio.control_h, Metrics::generated(1.5).control_h);
        assert_eq!(audio.gap, Metrics::generated(1.5).gap, "no gap of nothing");
    }

    /// **A color named for one look holds in that look alone**, a scope's
    /// over the host's.
    #[test]
    fn a_color_may_differ_by_look() {
        let mut s = Styles::default();
        s.lay_theme(
            Layer::Config,
            &table(json!({"accent": "#ff0000",
                "dark": {"accent": "#00ff00", "audio": {"ring": "#00ffff"}},
                "light": {"accent": "#0000ff"},
                "audio": {"accent": "#ffffff"}})),
        );
        let audio = scopes(&["audio"]);
        assert_eq!(s.theme(&[]).accent, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(s.theme(&audio).accent, [1.0; 4], "the scope's over it");
        assert_eq!(s.theme(&audio).focus, [0.0, 1.0, 1.0, 1.0]);
        s.choose(false);
        assert_eq!(s.theme(&[]).accent, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(s.theme(&audio).focus, Theme::light().focus);
        s.lay_theme(Layer::Config, &table(json!({"light": null})));
        assert_eq!(s.theme(&[]).accent, [1.0, 0.0, 0.0, 1.0]);
        let told = s.lay_theme(Layer::Config, &table(json!({"dark": {"look": "dark"}})));
        assert_eq!(told.len(), 1, "{told:?}");
    }

    /// **A theme goes in place of the last one**, whole, and an application's
    /// own over it, whatever becomes of the other.
    #[test]
    fn a_theme_replaces_the_one_in_force() {
        use clausters_core::formats::theme::Theme as File;
        let read = |text: &str| File::parse(text).unwrap();
        let first = read("[theme]\naccent = \"#ff0000\"\nring = \"#ff0000\"\n[metrics]\npad = 9");
        let second = read("[theme]\naccent = \"#00ff00\"");
        let mut s = Styles::default();
        let audio = scopes(&["audio"]);
        s.put_theme(None, Some(&first));
        s.put_theme(Some("audio"), Some(&second));
        assert_eq!(s.theme(&[]).accent, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s.theme(&audio).accent, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(s.metrics(&audio).pad, 9.0, "the host's theme is under it");
        s.put_theme(None, Some(&second));
        assert_eq!(
            s.theme(&[]).focus,
            Theme::dark().focus,
            "nothing of the first"
        );
        assert_eq!(s.metrics(&[]).pad, Metrics::default().pad);
        s.put_theme(Some("audio"), None);
        assert!(!s.any_scoped());
        let own = table(json!({"pad": 3, "gap": "wide"}));
        assert_eq!(s.metrics_under(&[], &own).pad, 3.0);
        assert_eq!(Styles::unread_sizes(&own).len(), 1);
    }

    /// What cannot be read is told with its scope, and leaves what was there.
    #[test]
    fn an_entry_that_cannot_be_read_is_told_and_skipped() {
        let mut s = Styles::default();
        s.lay_theme(Layer::Script, &table(json!({"accent": "#ff0000"})));
        let told = s.lay_theme(
            Layer::Script,
            &table(json!({"accent": "red", "nonsense": "#ffffff",
                "look": "dusk", "audio": {"accent": 3}})),
        );
        assert_eq!(told.len(), 4, "{told:?}");
        assert!(told.iter().any(|w| w.starts_with("audio: ")), "{told:?}");
        assert_eq!(s.theme(&[]).accent, [1.0, 0.0, 0.0, 1.0]);
        let told = s.lay_metrics(Layer::Script, &table(json!({"pad": "wide"})));
        assert_eq!(told.len(), 1, "{told:?}");
    }
}
