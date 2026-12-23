//! **The overview**: a `field` that shows everything on the time axis of the
//! view it names, with the window on it.
//!
//! A view on a time axis shows a stretch of it and says nothing of how much
//! there is on either side. An application stands one of these beside it
//! (`axes: {x: {overviews: <id>}}`): the view, or a pane's every body, draws
//! all it holds into this rectangle
//! ([`Element::draw_whole`](crate::host::widget::Element::draw_whole)), and the
//! window its group shares is the rectangle over it. Held by its middle it
//! scrolls the group, by an edge it zooms it, and a press off it goes there
//! ([`graphics::overview`](crate::host::graphics::overview)). It is no member
//! of the group: it holds no data and no axis of its own.

use serde_json::{Map, Value};

use crate::host::widget::element::{Ctx, Element};
use crate::host::widget::size::Natural;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;

/// How many of a ruler's rows it is tall when nothing says.
const ROWS: f32 = 2.0;

/// The overview of one view.
#[derive(Debug, Clone)]
pub struct TimeOverview {
    /// The widget id of the view it shows whole.
    pub overviews: i32,
}

pub(crate) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    let overviews = props
        .get("overviews")
        .and_then(Value::as_i64)
        .ok_or("an overview names the view it shows (`overviews`)")?;
    Ok(Box::new(TimeOverview {
        overviews: overviews as i32,
    }))
}

impl Element for TimeOverview {
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "overviews" => v.as_i64().map(|id| self.overviews = id as i32).is_some(),
            _ => false,
        }
    }

    /// Nothing of its own: the frame draws the view it names into it.
    fn draw(&self, _d: &mut Draw, _ctx: &Ctx) {}

    /// Two rows of a ruler tall, elastic along the axis.
    fn natural(&self, m: &Metrics, _scale: f32) -> Natural {
        (None, Some(m.ruler_h * ROWS))
    }

    fn overviews(&self) -> Option<i32> {
        Some(self.overviews)
    }

    fn info(&self) -> Vec<(String, Value)> {
        vec![("overviews".into(), Value::from(self.overviews))]
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}
