//! **A strip of tools**, as an element that carries one declares it: its
//! tools, and where it is among what it shows (the trail).
//!
//! An element says what its tools are ([`Element::strip_tools`]) and performs
//! the verb of the one pressed. The rest is here, once for every element that
//! has a strip: where each part stands in the room the strip is given
//! ([`Slot`]), how it is drawn, which one a press is on, and the same tools as
//! the entries of a menu ([`entries`]), which is how a panel's menu says what
//! the tab it is about does.
//!
//! **The room decides the arrangement, and the element is not asked.** The
//! tools stand where they were declared, at the start or at the end, the trail
//! between them. In a row under a panel's tabs the trail is at the start and
//! every tool at the end.
//!
//! [`Element::strip_tools`]: crate::host::widget::Element::strip_tools

use std::borrow::Cow;

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::graphics::controls::{self, ButtonLook, ToggleView};
use super::menu::Entry;
use super::widget::size::control_box;

/// **The room a strip is drawn in.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub rect: Rect,
    /// Whether it is a row under a panel's tabs.
    pub row: bool,
}

/// **One tool**: the verb it performs, which its element answers as a command
/// of its own, and how it is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tool<'a> {
    pub verb: &'a str,
    /// What it is called in a menu.
    pub label: &'a str,
    /// Its icon, and what stands for it in a face with none.
    icon: (&'static str, char),
    /// The state it switches, for one that does.
    on: Option<bool>,
    /// Whether it can be used now.
    live: bool,
    /// Whether it stands at the end wherever the strip is.
    end: bool,
}

impl<'a> Tool<'a> {
    pub fn new(verb: &'a str, label: &'a str, icon: &'static str, fallback: char) -> Self {
        Tool {
            verb,
            label,
            icon: (icon, fallback),
            on: None,
            live: true,
            end: false,
        }
    }

    /// One that switches a state, which is `on` now.
    pub fn switch(self, on: bool) -> Self {
        Tool {
            on: Some(on),
            ..self
        }
    }

    /// One that can be used only while `live`.
    pub fn live(self, live: bool) -> Self {
        Tool { live, ..self }
    }

    /// One that stands at the end wherever the strip is.
    pub fn at_end(self) -> Self {
        Tool { end: true, ..self }
    }
}

/// **`tools` as the entries of a menu**, in their order.
pub fn entries(tools: &[Tool]) -> Vec<Entry> {
    tools
        .iter()
        .map(|tool| {
            let entry = match tool.on {
                Some(on) => Entry::check(tool.label, tool.verb, on),
                None => Entry::action(tool.label, tool.verb),
            };
            if tool.live { entry } else { entry.disabled() }
        })
        .collect()
}

/// **A step of the trail**: its text, and the verb a press on it performs.
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb<'a> {
    pub text: Cow<'a, str>,
    pub verb: Option<&'a str>,
}

/// What stands between two steps of the trail.
const STEP: &str = "\u{203A}";

/// What a press on a strip is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The tool, by its place among the ones declared: what is drawn held
    /// until the release. `None` for a step of the trail.
    pub tool: Option<usize>,
    pub verb: String,
}

/// **A strip where it stands**: what [`place`] answers, drawn and hit.
#[derive(Clone, Debug)]
pub struct Placed<'a> {
    pub slot: Slot,
    tools: Vec<(Tool<'a>, Rect)>,
    /// Each step of the trail, and where a press finds it.
    trail: Vec<(Crumb<'a>, Rect)>,
    /// Where the trail ends.
    trail_end: f32,
    /// The host's text size, which the strip is drawn at.
    size: f32,
}

/// **Where a strip of `tools` and `trail` stands in `slot`.**
pub fn place<'a>(
    tools: Vec<Tool<'a>>,
    trail: Vec<Crumb<'a>>,
    slot: Slot,
    m: &Metrics,
) -> Placed<'a> {
    let size = m.text_scale;
    let side = control_box(size, m);
    let r = slot.rect;
    let y = r.y + ((r.h - side) * 0.5).max(0.0);
    let last = |tool: &Tool| slot.row || tool.end;
    let at_end = tools.iter().filter(|tool| last(tool)).count() as f32;
    let mut start = r.x;
    let first_at_end = r.x + r.w - at_end * side;
    let mut end = first_at_end;
    let tools = tools
        .into_iter()
        .map(|tool| {
            let x = if last(&tool) { &mut end } else { &mut start };
            let at = Rect::new(*x, y, side, side);
            *x += side;
            (tool, at)
        })
        .collect();
    let trail_end = first_at_end - m.pad;
    let mut x = start + m.pad;
    let trail = trail
        .into_iter()
        .filter(|crumb| !crumb.text.is_empty())
        .map(|crumb| {
            let w = font::width(&crumb.text, size) + 2.0 * m.pad;
            let at = Rect::new(x, y, w.min(first_at_end - x).max(0.0), side);
            x += w + font::width(STEP, size);
            (crumb, at)
        })
        .collect();
    Placed {
        slot,
        tools,
        trail,
        trail_end,
        size,
    }
}

impl Placed<'_> {
    /// Where the tool that performs `verb` is.
    pub fn tool(&self, verb: &str) -> Option<Rect> {
        let found = self.tools.iter().find(|(tool, _)| tool.verb == verb);
        found.map(|(_, r)| *r)
    }

    /// What a press at `at` is on: a tool that can be used, or a step of the
    /// trail that leads somewhere.
    pub fn hit(&self, at: (f64, f64)) -> Option<Hit> {
        let tool = (self.tools.iter()).position(|(tool, r)| tool.live && r.contains(at.0, at.1));
        if let Some(i) = tool {
            return Some(Hit {
                tool: Some(i),
                verb: self.tools[i].0.verb.to_string(),
            });
        }
        let on = self.trail.iter().find(|(_, r)| r.contains(at.0, at.1))?;
        Some(Hit {
            tool: None,
            verb: on.0.verb?.to_string(),
        })
    }

    /// **Draws it**, the tool `held` drawn held; with its own `ground` where
    /// no header draws one under it.
    pub fn draw(&self, d: &mut Draw, held: Option<usize>, ground: bool) {
        let kept = d.mesh.clip();
        let r = self.slot.rect;
        d.mesh.set_clip(Some(kept.map_or(r, |k| k.intersect(r))));
        {
            let (mesh, m, theme) = d.parts();
            if ground {
                mesh.rect(r, theme.status_bar);
                let line = Rect::new(r.x, r.y + r.h - m.divider_w, r.w, m.divider_w);
                mesh.rect(line, theme.separator);
            }
            for (i, (crumb, at)) in self.trail.iter().enumerate() {
                let y = at.y + (at.h - font::height(self.size)) * 0.5;
                if i > 0 {
                    let x = at.x - font::width(STEP, self.size);
                    font::text(mesh, STEP, x, y, self.size, theme.text_dim);
                }
                let x = at.x + m.pad;
                let room = (self.trail_end - x).max(0.0);
                font::text_ellipsis(mesh, &crumb.text, x, y, room, self.size, theme.text);
            }
        }
        let inset = (d.m.pad * 0.5).round();
        for (i, (tool, at)) in self.tools.iter().enumerate() {
            let icon = controls::icon(tool.icon.0, tool.icon.1);
            let at = at.inset(inset);
            match tool.on {
                Some(on) => controls::toggle(
                    d,
                    on,
                    None,
                    Some(icon),
                    at,
                    ToggleView::Button,
                    false,
                    self.size,
                ),
                None if tool.live => {
                    let look = ButtonLook {
                        flat: true,
                        held: held == Some(i),
                        ..ButtonLook::default()
                    };
                    controls::button(d, None, Some(icon), at, look, self.size);
                }
                None => {
                    let (mesh, _, theme) = d.parts();
                    let ink = theme.text_disabled;
                    font::text_centered(mesh, icon.encode_utf8(&mut [0; 4]), at, self.size, ink);
                }
            }
        }
        d.mesh.set_clip(kept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<Tool<'static>> {
        vec![
            Tool::new("back", "Back", "arrow-left", '<').live(false),
            Tool::new("follow", "Follow", "arrow-down", 'v').switch(true),
            Tool::new("find", "Find", "search", '?').at_end(),
        ]
    }

    fn trail() -> Vec<Crumb<'static>> {
        vec![
            Crumb {
                text: "Book".into(),
                verb: Some("contents"),
            },
            Crumb {
                text: "Chapter".into(),
                verb: None,
            },
        ]
    }

    /// **The room decides where the parts stand**: the tools are at the end
    /// each was declared at, the trail between them; in a row under tabs the
    /// trail is first and every tool at the end, in their order.
    #[test]
    fn a_row_under_tabs_has_its_tools_at_the_end() {
        let m = Metrics::default();
        let rect = Rect::new(20.0, 0.0, 400.0, 30.0);
        let placed = |row| place(tools(), trail(), Slot { rect, row }, &m);
        let x = |p: &Placed, verb: &str| p.tool(verb).expect("a tool").x;
        let bar = placed(false);
        let side = bar.tool("back").unwrap().w;
        assert_eq!(x(&bar, "back"), 20.0);
        assert_eq!(x(&bar, "follow"), 20.0 + side);
        assert_eq!(x(&bar, "find"), 420.0 - side);
        assert_eq!(bar.trail[0].1.x, 20.0 + 2.0 * side + m.pad);
        let row = placed(true);
        assert_eq!(x(&row, "back"), 420.0 - 3.0 * side);
        assert_eq!(x(&row, "follow"), 420.0 - 2.0 * side);
        assert_eq!(x(&row, "find"), 420.0 - side);
        assert_eq!(row.trail[0].1.x, 20.0 + m.pad);
    }

    /// **A press is on a tool that can be used or on a step that leads
    /// somewhere**, and on nothing else of the strip.
    #[test]
    fn a_press_finds_what_can_be_used() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 30.0);
        let p = place(tools(), trail(), Slot { rect, row: true }, &m);
        let on = |r: Rect| p.hit((f64::from(r.x + 3.0), f64::from(r.y + 3.0)));
        assert_eq!(on(p.tool("back").unwrap()), None, "nothing to go back to");
        let find = on(p.tool("find").unwrap()).expect("find");
        assert_eq!((find.tool, &*find.verb), (Some(2), "find"));
        let book = on(p.trail[0].1).expect("the book");
        assert_eq!((book.tool, &*book.verb), (None, "contents"));
        assert_eq!(on(p.trail[1].1), None, "where the page is");
    }

    /// **Where a strip is changes nothing of what it costs**: a row under tabs
    /// draws what a bar does, each part once, and the ground only where no
    /// header draws one.
    #[test]
    fn a_strip_draws_as_much_wherever_it_is() {
        let (m, theme) = (
            Metrics::default(),
            clausters_gui_draw::theme::Theme::default(),
        );
        let rect = Rect::new(0.0, 0.0, 400.0, 30.0);
        let drawn = |row, ground| {
            let mut mesh = clausters_gui_draw::paint::Mesh::new();
            place(tools(), trail(), Slot { rect, row }, &m).draw(
                &mut Draw::new(&mut mesh, &m, &theme),
                None,
                ground,
            );
            mesh.vertex_count()
        };
        assert!(drawn(false, false) > 0);
        assert_eq!(drawn(true, false), drawn(false, false));
        assert!(drawn(true, true) > drawn(true, false));
    }

    /// **The tools are a menu's entries too**: a switch checked as it stands,
    /// one that cannot be used now disabled.
    #[test]
    fn the_tools_are_entries_of_a_menu() {
        let listed = entries(&tools());
        let labels: Vec<&str> = listed.iter().map(|e| &*e.label).collect();
        assert_eq!(labels, ["Back", "Follow", "Find"]);
        assert!(!listed[0].enabled && listed[2].enabled);
        assert_eq!(listed[1], Entry::check("Follow", "follow", true));
    }
}
