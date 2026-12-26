//! **The layers a window's look is made of**, kept as they were laid and
//! never as their sum.
//!
//! A host draws from two tables, its colors ([`Theme`]) and its sizes
//! ([`Metrics`]). What fills them comes from several hands, each over the one
//! before: the look in force, a theme's file, the configuration, and what a
//! script sent ([`Layer`]). Keeping them apart is what lets one move without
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
//! Within a layer a scope's table goes over the host's; a later layer goes
//! over both. Containers' own `theme` and `color` props come after all of it,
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
    /// A theme's file: a look as a whole.
    File,
    /// The reader's configuration (`[gui.theme]`, `[gui.metrics]`).
    Config,
    /// What a script sent (`/gui_theme`, `/gui_metrics`).
    Script,
}

/// How many layers there are.
const LAYERS: usize = 3;

/// The entries of one table: the host's own under `None`, and each scope's.
type Entries<V> = BTreeMap<Option<String>, BTreeMap<String, V>>;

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
        lay(
            &mut self.colors[layer as usize],
            &rest,
            &mut warnings,
            theme::canonical,
            &|role, value| {
                let hex = value.as_str().unwrap_or_default();
                match Theme::default().overlay([(role, hex)]).pop() {
                    Some(warning) => Err(warning),
                    None => Ok(hex.to_string()),
                }
            },
        );
        warnings
    }

    /// **Lays a table of sizes on `layer`**, by the same rules.
    pub fn lay_metrics(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let mut warnings = Vec::new();
        lay(
            &mut self.sizes[layer as usize],
            table,
            &mut warnings,
            |role| role,
            &|role, value| {
                let Some(size) = value.as_f64() else {
                    return Err(format!("metrics: '{role}' needs a number"));
                };
                match Metrics::default().overlay([(role, size)]).pop() {
                    Some(warning) => Err(warning),
                    None => Ok(size),
                }
            },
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
        self.look_in(&[]) == "dark"
    }

    /// The look a window in `scopes` is drawn in: the one its last scope that
    /// names one does, else the host's.
    fn look_in(&self, scopes: &[String]) -> &str {
        let named = |scope: Option<String>| {
            self.colors
                .iter()
                .rev()
                .find_map(|layer| layer.get(&scope)?.get(LOOK))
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
        self.colors.iter().any(|l| l.keys().any(Option::is_some))
            || self.sizes.iter().any(|l| l.keys().any(Option::is_some))
    }

    /// **The colors of a window in `scopes`**, the host's own for none.
    pub fn theme(&self, scopes: &[String]) -> Theme {
        let mut colors = Theme::look(self.look_in(scopes)).unwrap_or_default();
        let roles = in_order(&self.colors, scopes).filter(|(role, _)| *role != LOOK);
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
        let density = in_order(&self.sizes, scopes)
            .filter(|(role, _)| *role == SCALE)
            .last();
        let mut sizes = Metrics::default();
        if let Some((role, &scale)) = density {
            sizes.overlay([(role, scale)]);
        }
        let roles = in_order(&self.sizes, scopes).filter(|(role, _)| *role != SCALE);
        sizes.overlay(roles.map(|(role, &size)| (role, size)));
        sizes
    }
}

/// Every entry a window in `scopes` reads, from the first laid to the last:
/// layer by layer, the host's own and then each scope's.
fn in_order<'a, V>(
    layers: &'a [Entries<V>; LAYERS],
    scopes: &'a [String],
) -> impl Iterator<Item = (&'a str, &'a V)> {
    layers.iter().flat_map(move |layer| {
        std::iter::once(None)
            .chain(scopes.iter().cloned().map(Some))
            .filter_map(|scope| layer.get(&scope))
            .flatten()
            .map(|(role, value)| (role.as_str(), value))
    })
}

/// Lays `table` on one layer's entries, `name` answering the name a role is
/// kept under and `read` its value, or why it is none.
fn lay<V>(
    entries: &mut Entries<V>,
    table: &Map<String, Value>,
    warnings: &mut Vec<String>,
    name: fn(&str) -> &str,
    read: &dyn Fn(&str, &Value) -> Result<V, String>,
) {
    let mut into = |scope: Option<&str>, table: &Map<String, Value>| {
        let key = scope.map(str::to_string);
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
        entries.remove(&Some(scope.clone()));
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
