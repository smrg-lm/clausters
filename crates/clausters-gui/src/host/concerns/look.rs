//! The host's methods over the look and the themes the reader chose
//! ([`crate::host::look`], [`crate::host::themes`]).

use crate::host::Host;
use crate::host::look::{Look, Pref};
use crate::host::menu::{Entry, EntryKind};
use crate::host::protocol::{GUI_STYLE, int_arg, string_arg};
use crate::host::remember::Remembered;
use crate::host::style::{Layer, Styles};
use crate::host::themes::{self, Shelf};
use crate::host::widget::{self, WidgetKind};
use crate::host::{ClientId, HostEffect, diag, menubar};
use clausters_core::formats::theme::Theme as ThemeFile;
use clausters_core::wire::osc::OscType;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::theme::{LOOK, Theme, to_hex};
use serde_json::{Map, Value, json};

/// What the host keeps the choice under, among what it remembers.
const KEPT: &str = "look";

/// And what it keeps the themes chosen under.
const KEPT_THEMES: &str = "themes";

impl Host {
    /// **The memory the host keeps what windows were left as in**, and the
    /// look the reader chose there, laid on at once: a shell hands it its
    /// memory as it starts.
    pub fn keep_memory(&mut self, remembered: Remembered) {
        self.remembered = remembered;
        self.memory_read();
    }

    /// **What the reader chose, laid on as the memory and the themes' folder
    /// hold it now**: answers the windows to draw again. A page reads both
    /// after its host has started, and says here that one has landed.
    pub fn memory_read(&mut self) -> Vec<i32> {
        fn read<T: serde::de::DeserializeOwned>(kept: Option<Value>) -> Option<T> {
            serde_json::from_value(kept?).ok()
        }
        self.remembered.read_in();
        self.themes.read();
        // a theme the run was started with says its own look
        let started = self.themes.launched.as_ref();
        if started.is_none_or(|theme| theme.look.is_none()) {
            self.look.pref = read::<Pref>(self.remembered.host(KEPT)).or(self.look.pref);
        }
        if let Some(chosen) = read(self.remembered.host(KEPT_THEMES)) {
            self.themes.chosen = chosen;
        }
        if !self.look.scripted {
            self.lay_look();
        }
        let mut scopes: Vec<Option<String>> = vec![None];
        scopes.extend(self.themes.chosen.own.keys().cloned().map(Some));
        for scope in scopes {
            if !self.themes.scripted.contains(&scope) {
                self.lay_reader_s(scope.as_deref());
            }
        }
        self.restyle()
    }

    /// **The themes listed beside the looks are `shelf`'s**, and the ones the
    /// reader chose among them are laid on.
    pub fn keep_themes(&mut self, shelf: Box<dyn Shelf>) {
        self.themes.keep(shelf);
        self.memory_read();
    }

    /// **The theme this run starts in**, over the one the reader chose for
    /// every window until another is chosen; in the look it names, if it names
    /// one. Answers what of it could not be read.
    pub fn launch_theme(&mut self, theme: ThemeFile) -> Vec<String> {
        self.themes.launched = Some(theme);
        self.look.pref = self.look.pref.filter(|_| {
            let started = self.themes.launched.as_ref();
            started.is_some_and(|theme| theme.look.is_none())
        });
        let warnings = self.lay_reader_s(None);
        self.restyle();
        warnings
    }

    /// The reader's theme for `scope` put in force, or none where there is
    /// none, with nothing drawn again yet.
    fn lay_reader_s(&mut self, scope: Option<&str>) -> Vec<String> {
        let theme = self.themes.reader_s(scope).cloned();
        // the look the reader chose last stands over a theme chosen before it
        let look = scope.is_none() && self.look.dark().is_none();
        self.put_theme(scope, theme.as_ref(), look)
    }

    /// `theme` put in force for `scope` or for every window, `look` for one
    /// that names its look to choose it too.
    fn put_theme(
        &mut self,
        scope: Option<&str>,
        theme: Option<&ThemeFile>,
        look: bool,
    ) -> Vec<String> {
        let key = scope.map(str::to_string);
        self.themes.scripted.remove(&key);
        self.themes.laid.remove(&key);
        if let Some(theme) = theme {
            let name = theme.name.clone().unwrap_or_default();
            self.themes.laid.insert(key, name);
            if let Some(named) = theme.look.as_deref().filter(|_| look) {
                self.styles.choose(named == "dark");
            }
        }
        let warnings = self.styles.put_theme(scope, theme);
        self.metrics = self.styles.metrics(&[]);
        for id in self.window_def_ids() {
            self.settle_sizes(id);
        }
        warnings
    }

    /// The application window `id` is of, or the one whose menu its bar
    /// shows: the first name of its `keys`.
    fn application_of(&self, id: i32) -> Option<String> {
        let window = menubar::owner_of(self.window_def(id), id);
        self.window_keys(window).into_iter().next()
    }

    /// **The themes, after the looks in a list window `id` opens.**
    pub(crate) fn fill_themes(&mut self, id: i32, entries: &mut Vec<Entry>) {
        if lists_looks(entries) {
            self.themes.read();
            let scope = self.application_of(id);
            themes::fill(entries, &self.themes, scope.as_deref());
        }
    }

    /// The look the reader chose, if one is.
    pub fn look_pref(&self) -> Option<Pref> {
        self.look.pref
    }

    /// **Verb `verb` chooses the look or a theme**, performed in window `id`
    /// and kept at once: answers the windows to draw again, none for a verb
    /// that is neither's, or why it cannot be.
    pub fn choose_look(&mut self, id: i32, verb: &str) -> Result<Vec<i32>, String> {
        if let Some((here, name)) = themes::chosen(verb) {
            let scope = match here {
                true => Some(
                    self.application_of(id)
                        .ok_or("the window names no application")?,
                ),
                false => None,
            };
            return self.choose_theme(scope.as_deref(), name);
        }
        let Some(pref) = Look::chosen(verb, self.styles.dark()) else {
            return Ok(Vec::new());
        };
        self.prefer(pref);
        self.remembered.save();
        Ok(self.lay_look())
    }

    /// The reader's look from now on, kept with the memory's next save.
    fn prefer(&mut self, pref: Pref) {
        self.look.pref = Some(pref);
        self.look.scripted = false;
        self.remembered.keep_host(KEPT, json!(pref));
    }

    /// **Theme `name` chosen for `scope`, or for every window**, none for
    /// none, and kept.
    fn choose_theme(
        &mut self,
        scope: Option<&str>,
        name: Option<&str>,
    ) -> Result<Vec<i32>, String> {
        let theme = match name {
            Some(name) => Some(self.theme_named(name)?),
            None => None,
        };
        if scope.is_none() {
            self.themes.launched = None;
            match theme.as_ref().and_then(|theme| theme.look.as_deref()) {
                Some("dark") => self.prefer(Pref::Dark),
                Some(_) => self.prefer(Pref::Light),
                None => {}
            }
        }
        self.themes.chosen.choose(scope, name);
        self.remembered
            .keep_host(KEPT_THEMES, json!(self.themes.chosen));
        self.remembered.save();
        self.put_theme(scope, theme.as_ref(), scope.is_none());
        Ok(self.restyle())
    }

    /// The theme of the reader's called `name`, or why there is none.
    fn theme_named(&mut self, name: &str) -> Result<ThemeFile, String> {
        self.themes.read();
        let theme = self.themes.named(name).cloned();
        theme.ok_or_else(|| format!("no theme is called {name:?}"))
    }

    /// `/gui_style <seq> [json]` ([`GUI_STYLE`]).
    pub(crate) fn on_style(
        &mut self,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        let Some(seq) = int_arg(args, 0) else {
            return diag::warn!("{from}: {GUI_STYLE} needs a seq");
        };
        let request = match string_arg(args, 1).map(serde_json::from_str::<Value>) {
            None => Ok(Value::Null),
            Some(Ok(request)) => Ok(request),
            Some(Err(e)) => Err(format!("the request is no JSON: {e}")),
        };
        let answer = request.and_then(|request| {
            let scope = request["scope"].as_str().filter(|scope| !scope.is_empty());
            let warnings = match request.get("lay") {
                Some(theme) => {
                    let warnings = self.lay_script_s(scope, theme)?;
                    effects.extend(self.restyle().into_iter().map(HostEffect::Redraw));
                    warnings
                }
                None => Vec::new(),
            };
            Ok(self.style_in_force(scope, &warnings))
        });
        let answer = answer.map_err(|why| ("value".to_string(), why));
        effects.push(HostEffect::Reply(crate::host::apps::app_reply(seq, answer)));
    }

    /// A script's theme put in force for `scope`, or for every window: one of
    /// the reader's by its name, or the theme itself; null goes back to the
    /// reader's.
    fn lay_script_s(&mut self, scope: Option<&str>, theme: &Value) -> Result<Vec<String>, String> {
        let theme = match theme {
            Value::Null => {
                if scope.is_none() {
                    let back = Map::from_iter([(LOOK.to_string(), Value::Null)]);
                    self.lay_theme(Layer::Script, &back);
                }
                return Ok(self.lay_reader_s(scope));
            }
            Value::String(name) => self.theme_named(name)?,
            theme => ThemeFile::from_json(theme)?,
        };
        let warnings = self.put_theme(scope, Some(&theme), scope.is_none());
        self.look.scripted |= scope.is_none() && theme.look.is_some();
        self.themes.scripted.insert(scope.map(str::to_string));
        Ok(warnings)
    }

    /// **The tables a window of `scope` is drawn from**, whole: every role
    /// with its color and its size in logical pixels, the look, the theme in
    /// force and the ones there are.
    fn style_in_force(&mut self, scope: Option<&str>, warnings: &[String]) -> Value {
        self.themes.read();
        let scopes: Vec<String> = scope.iter().map(|s| s.to_string()).collect();
        let (colors, sizes) = (self.styles.theme(&scopes), self.styles.metrics(&scopes));
        let colors: Map<String, Value> = Theme::NAMES
            .iter()
            .filter_map(|&role| Some((role.to_string(), json!(to_hex(colors.get(role)?)))))
            .collect();
        // as the table writes them, not as the nearest double
        let short = |size: f32| size.to_string().parse::<f64>().unwrap_or(f64::from(size));
        let sizes: Map<String, Value> = Metrics::NAMES
            .iter()
            .filter_map(|&role| Some((role.to_string(), json!(short(sizes.get(role)?)))))
            .collect();
        json!({
            "look": if self.styles.dark_in(&scopes) { "dark" } else { "light" },
            "theme": colors,
            "metrics": sizes,
            "name": self.themes.laid.get(&scope.map(str::to_string)),
            "themes": self.themes.names(),
            "warnings": warnings,
        })
    }

    /// **The platform prefers dark** (`dark`), as its front says: answers
    /// the windows to draw again where the look followed it.
    pub fn set_system_dark(&mut self, dark: bool) -> Vec<i32> {
        if self.look.set_system(dark) {
            self.lay_look()
        } else {
            Vec::new()
        }
    }

    /// **The look chosen, put under what was laid over the host's colors**
    /// where it is not the one drawn ([`crate::host::style`]): every window's
    /// theme groups resolved again over it. Answers the windows to draw
    /// again.
    fn lay_look(&mut self) -> Vec<i32> {
        match self.look.dark() {
            Some(dark) if self.styles.choose(dark) => self.restyle(),
            _ => Vec::new(),
        }
    }

    /// **A table of colors laid on `layer`** ([`crate::host::style`]), every
    /// window resolved again from what results. Answers what of it could not
    /// be read.
    pub fn lay_theme(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let warnings = self.styles.lay_theme(layer, table);
        if layer == Layer::Script
            && let Some(look) = table.get(LOOK)
        {
            self.look.scripted = !look.is_null();
        }
        // a script that gives its look up gives it back to the reader's
        if table.get(LOOK) == Some(&Value::Null)
            && let Some(dark) = self.look.dark()
        {
            self.styles.choose(dark);
        }
        self.restyle();
        warnings
    }

    /// **A table of sizes laid on `layer`**, every window's read again at the
    /// scale it is on. Answers what of it could not be read.
    pub fn lay_metrics(&mut self, layer: Layer, table: &Map<String, Value>) -> Vec<String> {
        let warnings = self.styles.lay_metrics(layer, table);
        self.metrics = self.styles.metrics(&[]);
        for id in self.window_def_ids() {
            self.settle_sizes(id);
        }
        warnings
    }

    /// The colors read from the layers again, in every window: the windows to
    /// draw again.
    fn restyle(&mut self) -> Vec<i32> {
        self.theme = self.styles.theme(&[]);
        let ids = self.window_def_ids();
        for &id in &ids {
            self.style_window(id);
        }
        ids
    }

    /// Window `id`'s theme groups resolved again over its scopes' colors.
    pub(crate) fn style_window(&mut self, id: i32) {
        let colors = self.window_def(id).map(|tree| self.styles.theme_of(tree));
        if let (Some(colors), Some(tree)) = (colors, self.window_def_mut(id)) {
            widget::resolve_style(tree, &colors);
        }
    }

    /// The logical sizes of window `id`: its scopes' ([`crate::host::style`]),
    /// its own `metrics` over them.
    pub(crate) fn sizes_of(&self, id: i32) -> Metrics {
        let own = self.window_def(id).and_then(|tree| match &tree.kind {
            WidgetKind::Window { metrics, .. } => metrics.as_ref(),
            _ => None,
        });
        if let Some(own) = own {
            self.styles.metrics_under(&self.window_keys(id), own)
        } else if self.styles.any_scoped() {
            self.styles.metrics(&self.window_keys(id))
        } else {
            self.metrics
        }
    }

    /// **Window `id`'s sizes read again** at the scale it is on, after its
    /// scopes or the tables changed.
    pub(crate) fn settle_sizes(&mut self, id: i32) {
        let scale = self.ui_scale(id);
        if let Some(WidgetKind::Window {
            metrics: Some(own), ..
        }) = self.window_def(id).map(|tree| &tree.kind)
        {
            for _why in Styles::unread_sizes(own) {
                diag::warn!("window {id}: {_why}");
            }
        }
        let sizes = self.sizes_of(id).resolved(scale);
        self.resolved_metrics.insert(id, sizes);
    }
}

/// Whether a list, or one it opens, offers the looks.
fn lists_looks(entries: &[Entry]) -> bool {
    entries.iter().any(|entry| match &entry.kind {
        EntryKind::Submenu(sub) => lists_looks(sub),
        _ => entry
            .verb
            .as_deref()
            .is_some_and(crate::host::look::chooses),
    })
}
