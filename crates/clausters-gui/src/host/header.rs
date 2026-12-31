//! **A window's header**: the one strip along a window's top that holds its
//! tools, which in a dock is its panel's bar.
//!
//! A panel of one window has one header and never two: an editor's panel is
//! its tabs, a tool's panel its tools, on one strip with the grip at its start and
//! the panel's buttons at its end. An element that carries a strip of tools
//! of its own (the documentation's way back and where the page is, the post
//! window's clear and autoscroll: [`Element::strip`]) draws it along its own
//! top -- unless its window names it as its **header** (`header`), and then
//! the strip is drawn in a band along the window's top instead, the element
//! laid out under it. Outside a dock the band is the window's own, the panel
//! header's height, and the element has all of it.
//!
//! A dock says where the band of each pane is ([`Docked`], from
//! [`crate::host::dock::Dock::docked`]). It is the panel's bar: the dock draws
//! the grip and its buttons and leaves the middle -- the **slot** -- to the
//! element. **A bar showing tabs has no middle to give**, the tabs being the
//! choice of several windows and the strip the tools of one: the band is then
//! a row under the bar, all of it the slot, its tools at the end.
//!
//! [`Element::strip`]: crate::host::widget::Element::strip

use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use super::menu::Entry;
use super::strip::{self, Slot};
use super::widget::{Widget, WidgetKind};

/// **Where a dock has the header of one of its panes.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Docked {
    /// In its panel's bar.
    Bar(Band),
    /// In a row under its panel's tabs.
    UnderTabs,
}

/// **A pane's header band in its panel's bar**: its height, and the room the
/// bar keeps at each end of it, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub h: f32,
    pub left: f32,
    pub right: f32,
}

/// Where a window's header stands, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The element whose strip it is.
    pub id: i32,
    /// The whole band along the window's top.
    pub band: Rect,
    /// The band's middle, which the element draws its strip in.
    pub slot: Rect,
    /// Whether the band is the window's own rather than under a dock's bar,
    /// which draws the line under it.
    pub own: bool,
    /// Whether it is a row under a panel's tabs.
    pub under_tabs: bool,
}

impl Place {
    /// **The room element `id` draws its strip in**, when it is the one whose
    /// strip this is.
    pub fn given(&self, id: Option<i32>) -> Option<Slot> {
        (id == Some(self.id)).then_some(Slot {
            rect: self.slot,
            row: self.under_tabs,
        })
    }
}

/// **What the header of window `tree` does, as the entries of a menu**: the
/// tools of the element it names, and that element, which performs them.
pub fn entries(tree: &Widget) -> Option<(i32, Vec<Entry>)> {
    let id = element(tree)?;
    let el = tree.find(id)?.kind.as_element()?;
    Some((id, strip::entries(&el.strip_tools())))
}

/// **The element window `tree` names as its header**, when it names one
/// that carries a strip.
pub fn element(tree: &Widget) -> Option<i32> {
    let WidgetKind::Window {
        header: Some(id), ..
    } = tree.kind
    else {
        return None;
    };
    tree.find(id)?
        .kind
        .as_element()
        .is_some_and(|el| el.strip())
        .then_some(id)
}

/// **Where window `tree`'s header goes in `area`** (its framebuffer): along
/// the top, `docked` as its dock says or its own outside one. A band of the
/// panel's bar is as tall as the bar, its slot between the room kept at each
/// end; any other is the panel header's height, all of it the slot.
pub fn place(tree: &Widget, docked: Option<Docked>, area: Rect, m: &Metrics) -> Option<Place> {
    let id = element(tree)?;
    let (band, own) = match docked {
        Some(Docked::Bar(band)) => (band, false),
        Some(Docked::UnderTabs) | None => {
            let (left, right) = (0.0, 0.0);
            let h = m.panel_h;
            (Band { h, left, right }, true)
        }
    };
    let h = band.h.min(area.h).max(0.0);
    let left = band.left.clamp(0.0, area.w);
    let right = band.right.clamp(0.0, area.w - left);
    Some(Place {
        id,
        band: Rect::new(area.x, area.y, area.w, h),
        slot: Rect::new(area.x + left, area.y, area.w - left - right, h),
        own,
        under_tabs: docked == Some(Docked::UnderTabs),
    })
}

/// `area` with the header's band taken off its top.
pub fn content(place: Option<&Place>, area: Rect) -> Rect {
    match place {
        Some(p) => Rect::new(
            area.x,
            area.y + p.band.h,
            area.w,
            (area.h - p.band.h).max(0.0),
        ),
        None => area,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::guidef::GuiNode;

    fn window(json: &str) -> Widget {
        let node = GuiNode::parse(json.as_bytes()).expect("a def");
        Widget::from_node(1, &node, &[]).expect("a tree")
    }

    /// **A window names an element whose strip is its header**: the band is
    /// the panel header's height along its top, all of it the slot outside a
    /// dock, and the slot between the room a dock's bar keeps inside one; a
    /// window naming nothing, or an element with no strip, has none.
    #[test]
    fn a_header_is_a_band_along_the_top_with_a_slot() {
        let m = Metrics::default();
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        let tree = window(
            r#"{"type":"window","header":5,"children":[
                {"id":5,"type":"post","tools":1}]}"#,
        );
        let own = place(&tree, None, area, &m).expect("a header");
        assert_eq!(own.id, 5);
        assert_eq!(own.band, Rect::new(0.0, 0.0, 400.0, m.panel_h));
        assert_eq!(own.slot, own.band);
        assert_eq!(
            content(Some(&own), area),
            Rect::new(0.0, m.panel_h, 400.0, 300.0 - m.panel_h)
        );
        let docked = Band {
            h: 30.0,
            left: 20.0,
            right: 50.0,
        };
        let in_dock = place(&tree, Some(Docked::Bar(docked)), area, &m).expect("a header");
        assert_eq!(in_dock.slot, Rect::new(20.0, 0.0, 330.0, 30.0));
        assert!(!in_dock.own, "the dock draws its bar");
        let row = place(&tree, Some(Docked::UnderTabs), area, &m).expect("a header");
        assert_eq!((row.slot, row.own), (own.slot, true));
        let in_a_row = |p: &Place| p.given(Some(5)).expect("its strip").row;
        assert!(in_a_row(&row) && !in_a_row(&own) && !in_a_row(&in_dock));
        assert_eq!(row.given(Some(6)), None, "no other element's");
        let plain = window(r#"{"type":"window","header":5,"children":[{"id":5,"type":"post"}]}"#);
        assert!(
            place(&plain, None, area, &m).is_none(),
            "a post with no tools"
        );
        let none = window(r#"{"type":"window","children":[{"id":5,"type":"post"}]}"#);
        assert!(place(&none, None, area, &m).is_none());
    }
}
