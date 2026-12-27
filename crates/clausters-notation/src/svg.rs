//! The verovio-SVG -> display-list walk.
//!
//! verovio lays a score out into an SVG of SMuFL glyph outlines and engraving
//! strokes; this walks that SVG into the flat, resolution-independent display
//! list the host tessellates -- a glyph-outline table keyed by SMuFL codepoint
//! plus placed glyphs, staff lines, stems, fills and text in verovio page
//! units, each carrying the MEI `xml:id` it was engraved from. The host draws
//! it knowing nothing about MEI or verovio, so any client that produces this
//! list (native libverovio or wasm verovio, both emitting the same SVG) reuses
//! one host renderer.
//!
//! Each primitive carries the id of the element it belongs to, and a **sounding
//! element owns everything drawn inside it**: verovio identifies a note's stem
//! and flag separately, and collapsing them onto the note's id is what makes one
//! note one thing to select and drag. A chord keeps its notes distinct, so one
//! of them can still be transposed alone.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;
use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

const XLINK: &str = "http://www.w3.org/1999/xlink";

/// A `score` display list: what the host draws. `vb` is the `[w, h]` page-unit
/// viewBox, `glyphs` maps a SMuFL codepoint (uppercase hex) to its outline path
/// `d`, `prims` are the placed primitives, and `step` is page units per
/// diatonic step (the quantum a pitch drag on the page counts in).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DisplayList {
    pub vb: [f64; 2],
    pub glyphs: BTreeMap<String, String>,
    pub prims: Vec<Prim>,
    pub step: f64,
    /// Which of the ids on `prims` name a **sounding element** -- a note, a
    /// chord's note, a rest -- as against the furniture that also carries one: a
    /// staff's lines take the staff's id, a layer's take the layer's.
    ///
    /// The walk already knows which is which (`is_element_class`, private: a
    /// link there resolves only in a build documenting private items -- it is
    /// what decides that a note's parts stop having ids of their own), and this
    /// is that knowledge written down instead of thrown away. A host cannot
    /// re-derive it: to a renderer an id is an id, and telling a notehead from a
    /// staff line by the shape of its box is a guess that fails on the first
    /// rest. It is what lets a gesture that lands on *blank paper* say which
    /// element it fell after.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<String>,
    /// The page's **systems**, each the `[y_top, y_bottom]` its staves span,
    /// top to bottom.
    ///
    /// A renderer clusters the staff lines into staves on its own -- the spacing
    /// says where one ends -- but it cannot tell a **grand staff from two
    /// systems** that way: the two staves of a piano part are further apart
    /// than the lines of one staff and closer than two systems, and any
    /// threshold between those holds for one page size and not the next. What
    /// settles it is already drawn (a barline through the brace) and is read
    /// here, once, so a host asking "which staff of the score is this?" gets
    /// the score's answer rather than a count down the page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<[f64; 2]>,
    /// **What each id on `prims` is**: the engraver's own class for the element
    /// that carries it -- `note`, `rest`, `slur`, `hairpin`, `dynam`, `clef`,
    /// `meterSig`, `barLine`, `staff` and the rest of the elements verovio
    /// engraves.
    ///
    /// The walk reads it off the SVG it walks and nothing else can: to a
    /// renderer an id is an id, so a host that has to answer a drag on a slur
    /// differently from a drag on a note was answering both the same way. What a
    /// kind admits is [`super::admits`], one table every renderer reads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kinds: BTreeMap<String, String>,
}

/// One placed primitive. The `k` discriminator names the kind; every primitive
/// carries the `id` of the element it belongs to (omitted when it belongs to no
/// element -- layer/staff furniture above the note level).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k")]
pub enum Prim {
    /// A SMuFL glyph placed by an affine `xf` = `[tx, ty, sx, sy]`, or
    /// `[tx, ty, sx, sy, kx, ky]` where it is turned (an arpeggio's wiggle is
    /// a horizontal glyph drawn upright): a font-unit point `(x, y)` lands
    /// at `(tx + sx x + kx y, ty + ky x + sy y)`. Its outline is looked up by
    /// `cp` in [`DisplayList::glyphs`].
    #[serde(rename = "glyph")]
    Glyph {
        cp: String,
        xf: Vec<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// A stroked polyline (staff line, stem, ledger line, hairpin) of page-unit
    /// points, `w` the page-unit stroke width.
    #[serde(rename = "line")]
    Line {
        pts: Vec<[f64; 2]>,
        w: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// A filled region (slur, tie, dot, notehead-free outline): the path data
    /// `d` in its own units, placed by the affine `xf`, four numbers or six
    /// as a glyph's (the host tessellates).
    #[serde(rename = "fill")]
    Fill {
        d: String,
        xf: Vec<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Verbatim text (volta numbers, tempo, lyrics, titles) at a page-mapped
    /// baseline `x, y`, `size` the em height; the host draws it in its own font.
    #[serde(rename = "text")]
    Text {
        s: String,
        x: f64,
        y: f64,
        size: f64,
        /// How the string sits against `x`: `"middle"` centres it and `"end"`
        /// puts its right edge there. Absent is the SVG default, `start`.
        ///
        /// A title is centred on the page and a composer flush to its right
        /// margin, and both say so with `text-anchor` rather than with a
        /// pre-measured x -- the width is the renderer's, and only the renderer
        /// knows it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
}

impl Prim {
    /// This primitive moved down the page by `dy` page units.
    fn lowered(mut self, dy: f64) -> Prim {
        match &mut self {
            Prim::Glyph { xf, .. } | Prim::Fill { xf, .. } => xf[1] += dy,
            Prim::Line { pts, .. } => pts.iter_mut().for_each(|p| p[1] += dy),
            Prim::Text { y, .. } => *y += dy,
        }
        self
    }

    /// The id of the element this primitive belongs to, if any.
    pub fn id(&self) -> Option<&str> {
        match self {
            Prim::Glyph { id, .. }
            | Prim::Line { id, .. }
            | Prim::Fill { id, .. }
            | Prim::Text { id, .. } => id.as_deref(),
        }
    }
}

/// **Where the engraver broke a page into systems**: the id of each system's
/// first measure, in the order the page draws them -- what it decided in a
/// layout, read off the page it drew. Empty for a malformed SVG.
pub(super) fn system_starts(svg: &str) -> Vec<String> {
    let Ok(doc) = Document::parse(svg) else {
        return Vec::new();
    };
    let has = |node: &Node, class: &str| {
        node.attribute("class")
            .is_some_and(|c| c.split_whitespace().any(|c| c == class))
    };
    doc.descendants()
        .filter(|node| node.has_tag_name("g") && has(node, "system"))
        .filter_map(|system| {
            system
                .descendants()
                .find(|node| node.has_tag_name("g") && has(node, "measure"))
                .and_then(|measure| measure.attribute("id"))
                .map(str::to_string)
        })
        .collect()
}

/// Walk a verovio SVG string into a `score` display list. Split out of the
/// engraving step so it is testable on a captured SVG without verovio; the
/// producer of the SVG (native libverovio or wasm verovio) is interchangeable.
///
/// A malformed SVG (never a verovio output, always a bug upstream) yields an
/// empty display list rather than an error, keeping the pure function total.
pub fn svg_to_display_list(svg: &str) -> DisplayList {
    let doc = match Document::parse(svg) {
        Ok(doc) => doc,
        Err(_) => return DisplayList::default(),
    };
    let root = doc.root_element();
    let glyph_defs = collect_glyph_defs(root);

    // The drawing lives inside the inner <svg class="definition-scale">.
    let inner = find_definition_scale(root);
    let (target, vb) = match inner {
        Some(inner) => (inner, viewbox(inner)),
        None => (root, viewbox(root)),
    };

    let mut glyphs = BTreeMap::new();
    let mut prims = Vec::new();
    let mut elements = Vec::new();
    let mut kinds = BTreeMap::new();
    walk(
        target,
        IDENTITY,
        None,
        false,
        &glyph_defs,
        &mut glyphs,
        &mut prims,
        &mut elements,
        &mut kinds,
    );
    // Only the ids something is drawn under: a measure or a system carries an
    // id and a class too, and nothing on the page answers to it.
    let drawn: std::collections::BTreeSet<&str> = prims.iter().filter_map(Prim::id).collect();
    kinds.retain(|id, _| drawn.contains(id.as_str()));
    let step = staff_step(&prims, &kinds);
    let systems = super::cursors::staff_systems(&prims, &kinds)
        .into_iter()
        .map(|(y0, y1)| [r(y0, 1), r(y1, 1)])
        .collect();
    DisplayList {
        vb,
        glyphs,
        prims,
        step,
        elements,
        systems,
        kinds,
    }
}

// -- the SVG walk -----------------------------------------------------------
// verovio only emits translate()/scale() transforms; an (offset, scale) pair
// composes them exactly, so we carry that instead of a full matrix.

/// An affine as (tx, ty, sx, sy) -- the only transforms verovio emits.
/// An affine map `(tx, ty, sx, sy, kx, ky)`: `(x, y)` goes to
/// `(tx + sx x + kx y, ty + ky x + sy y)`. The engraver translates, scales
/// and turns (a glyph it draws upright that the font draws lying down), and
/// every one of those is this.
type Xf = (f64, f64, f64, f64, f64, f64);
const IDENTITY: Xf = (0.0, 0.0, 1.0, 1.0, 0.0, 0.0);

/// The classes that name a *sounding element* rather than a part of one; a
/// chord is absent on purpose, since its notes nest inside it and each one has
/// to stay addressable on its own.
fn is_element_class(class: &str) -> bool {
    class
        .split_whitespace()
        .any(|c| c == "note" || c == "rest" || c == "mRest")
}

/// `parent` applied after `child`.
fn compose(parent: Xf, child: Xf) -> Xf {
    let (ptx, pty, psx, psy, pkx, pky) = parent;
    let (ctx, cty, csx, csy, ckx, cky) = child;
    (
        ptx + psx * ctx + pkx * cty,
        pty + pky * ctx + psy * cty,
        psx * csx + pkx * cky,
        pky * ckx + psy * csy,
        psx * ckx + pkx * csy,
        pky * csx + psy * cky,
    )
}

fn apply(xf: Xf, x: f64, y: f64) -> (f64, f64) {
    let (tx, ty, sx, sy, kx, ky) = xf;
    (tx + sx * x + kx * y, ty + ky * x + sy * y)
}

/// How much `xf` scales a length, whichever way it is turned.
fn scale_of(xf: Xf) -> f64 {
    let (_, _, sx, sy, kx, ky) = xf;
    (sx * sy - kx * ky).abs().sqrt()
}

fn transform_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(translate|scale|rotate|matrix)\(([^)]*)\)").unwrap())
}

/// An SVG `transform` list, each of its functions composed in order.
fn parse_transform(s: Option<&str>) -> Xf {
    let Some(s) = s else { return IDENTITY };
    let mut xf = IDENTITY;
    for cap in transform_re().captures_iter(s) {
        let n: Vec<f64> = cap[2]
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .filter_map(|t| t.parse().ok())
            .collect();
        let at = |i: usize, or: f64| n.get(i).copied().unwrap_or(or);
        let local = match &cap[1] {
            "translate" => (at(0, 0.0), at(1, 0.0), 1.0, 1.0, 0.0, 0.0),
            "scale" => (0.0, 0.0, at(0, 1.0), at(1, at(0, 1.0)), 0.0, 0.0),
            // degrees, clockwise on a page whose y grows downward, about
            // `(cx, cy)` when it is given
            "rotate" => {
                let (sin, cos) = at(0, 0.0).to_radians().sin_cos();
                let (cx, cy) = (at(1, 0.0), at(2, 0.0));
                (
                    cx - cos * cx + sin * cy,
                    cy - sin * cx - cos * cy,
                    cos,
                    cos,
                    -sin,
                    sin,
                )
            }
            // matrix(a b c d e f): (a x + c y + e, b x + d y + f)
            _ if n.len() == 6 => (n[4], n[5], n[0], n[3], n[2], n[1]),
            _ => IDENTITY,
        };
        xf = compose(xf, local);
    }
    xf
}

fn collect_glyph_defs<'a>(root: Node<'a, 'a>) -> BTreeMap<String, &'a str> {
    let mut out = BTreeMap::new();
    for g in root.descendants().filter(|n| n.has_tag_name("g")) {
        let Some(cp) = codepoint_at_start(g.attribute("id").unwrap_or("")) else {
            continue;
        };
        // a direct child <path> with a `d`
        let path = g
            .children()
            .find(|c| c.is_element() && c.has_tag_name("path"));
        if let Some(d) = path.and_then(|p| p.attribute("d")) {
            out.entry(cp).or_insert(d);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn walk(
    node: Node,
    parent_xf: Xf,
    mei_id: Option<&str>,
    mut owned: bool,
    glyph_defs: &BTreeMap<String, &str>,
    glyphs: &mut BTreeMap<String, String>,
    prims: &mut Vec<Prim>,
    elements: &mut Vec<String>,
    kinds: &mut BTreeMap<String, String>,
) {
    // A placeholder marks where an element with nothing to draw sits in a
    // system (a change of meter or key between measures, a milestone). The
    // engraver's own style sheet hides it (`g.placeholder`), and the walk
    // reads no style sheet, so it skips what that rule hides.
    if node
        .attribute("class")
        .is_some_and(|class| class.split_whitespace().any(|c| c == "placeholder"))
    {
        return;
    }
    let xf = compose(parent_xf, parse_transform(node.attribute("transform")));
    // Which element a primitive belongs to. verovio gives a note's *parts* ids
    // of their own (notehead, a `stem` group holding the stem and its `flag`),
    // and taking the innermost would scatter one note across three ids. So a
    // sounding element claims everything drawn inside it (`owned`), dropping its
    // parts' ids; everything above it still takes its own id, or the layer and
    // staff would swallow the clefs and bar lines.
    // A line that crosses a system or a page turn is drawn in parts, and the
    // engraver names only the first by `id`: each later part is a group whose
    // classes carry `spanning` and `id-<the line's id>`. Every part is the
    // one line, so each is read under its id.
    let own = node.attribute("id").or_else(|| {
        let class = node.attribute("class")?;
        let mut tokens = class.split_whitespace();
        tokens
            .clone()
            .any(|c| c == "spanning")
            .then(|| tokens.find_map(|c| c.strip_prefix("id-")))?
    });
    // **What is written beside a note is whole under its own id**: a syllable,
    // which MEI has inside its note, and a rehearsal mark, whose text is in a
    // part the engraver gives an id. A line between notes is no such one, since
    // a tuplet has its notes inside it.
    let beside = own
        .and_then(crate::attachment_id)
        .is_some_and(|found| !matches!(found, crate::Attachment::Spanner { .. }));
    let nid: Option<&str> = match own {
        Some(own) if !owned || beside => {
            let class = node.attribute("class").unwrap_or("");
            if let Some(kind) = class.split_whitespace().next() {
                kinds.insert(own.to_string(), kind.to_string());
            }
            // Where ownership begins is exactly where a sounding element does,
            // so this is the one place that knows, and it says so here rather
            // than leaving a renderer to guess from a box.
            if !owned && is_element_class(class) {
                elements.push(own.to_string());
            }
            owned = owned || beside || is_element_class(class);
            Some(own)
        }
        _ => mei_id,
    };
    let tag = node.tag_name().name();

    match tag {
        "use" => {
            let href = node
                .attribute((XLINK, "href"))
                .or_else(|| node.attribute("href"))
                .unwrap_or("");
            if let Some(cp) = codepoint_search(href.trim_start_matches('#'))
                && let Some(d) = glyph_defs.get(&cp)
            {
                glyphs.entry(cp.clone()).or_insert_with(|| (*d).to_string());
                // fold the glyph's inner scale(1,-1) flip into a negative sy so
                // the host maps font units -> page.
                prims.push(Prim::Glyph {
                    cp,
                    xf: xf_list(compose(xf, (0.0, 0.0, 1.0, -1.0, 0.0, 0.0))),
                    id: nid.map(str::to_string),
                });
            }
        }
        "path" if node.attribute("d").is_some() => {
            let d = node.attribute("d").unwrap().trim();
            if let Some((x1, y1, x2, y2)) = parse_line(d) {
                let p1 = apply(xf, x1, y1);
                let p2 = apply(xf, x2, y2);
                prims.push(Prim::Line {
                    pts: vec![[r(p1.0, 1), r(p1.1, 1)], [r(p2.0, 1), r(p2.1, 1)]],
                    w: stroke_width(node, xf),
                    id: nid.map(str::to_string),
                });
            } else {
                // a filled outline (slur, tie): keep `d` verbatim, let the host
                // apply the transform, so coordinate separators are untouched.
                prims.push(Prim::Fill {
                    d: d.to_string(),
                    xf: xf_list(xf),
                    id: nid.map(str::to_string),
                });
            }
        }
        "polygon" if node.attribute("points").is_some() => {
            prims.push(Prim::Fill {
                d: points_to_path(node.attribute("points").unwrap()),
                xf: xf_list(xf),
                id: nid.map(str::to_string),
            });
        }
        "polyline" if node.attribute("points").is_some() => {
            // a stroked open path (hairpin, some brackets): a thick polyline,
            // not a fill -- filling its endpoints would paint a solid wedge.
            let pts = points(node.attribute("points").unwrap());
            if pts.len() >= 2 {
                prims.push(Prim::Line {
                    pts: pts
                        .iter()
                        .map(|&(x, y)| {
                            let p = apply(xf, x, y);
                            [r(p.0, 1), r(p.1, 1)]
                        })
                        .collect(),
                    w: stroke_width(node, xf),
                    id: nid.map(str::to_string),
                });
            }
        }
        // **A box that is not filled is its outline** -- a rehearsal mark's
        // enclosure -- and filling it would cover what it encloses.
        "rect" if hollow(node) => {
            let attr = |k: &str| {
                node.attribute(k)
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0)
            };
            let (x, y, w, h) = (attr("x"), attr("y"), attr("width"), attr("height"));
            prims.push(Prim::Line {
                pts: [(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]
                    .iter()
                    .map(|&(x, y)| {
                        let p = apply(xf, x, y);
                        [r(p.0, 1), r(p.1, 1)]
                    })
                    .collect(),
                w: stroke_width(node, xf),
                id: nid.map(str::to_string),
            });
        }
        "rect" => prims.push(Prim::Fill {
            d: rect_to_path(node),
            xf: xf_list(xf),
            id: nid.map(str::to_string),
        }),
        "ellipse" => prims.push(Prim::Fill {
            d: ellipse_to_path(node),
            xf: xf_list(xf),
            id: nid.map(str::to_string),
        }),
        "text" => {
            // **A block of page text is named by its own id.** The page head
            // and foot are laid out as blocks (`<tspan class="rend">`), each
            // carrying the id of the text it was written from, while the
            // `<text>` around it carries none -- so without this every title,
            // composer and footnote answered to the head they sit in, and a
            // press on one could not say which it was. Inside a mark that is
            // whole under its own id the block is a part of it.
            let block = block_id(node).filter(|_| !owned);
            if let Some(block) = block {
                kinds.insert(block.to_string(), "rend".to_string());
            }
            if let Some(prim) = text_prim(node, xf, block.or(nid)) {
                prims.push(prim);
            }
            // its tspans are consumed here, not walked as elements
        }
        _ => {
            for child in node.children().filter(Node::is_element) {
                walk(
                    child, xf, nid, owned, glyph_defs, glyphs, prims, elements, kinds,
                );
            }
        }
    }
}

fn stroke_width(node: Node, xf: Xf) -> f64 {
    match node
        .attribute("stroke-width")
        .and_then(|w| w.parse::<f64>().ok())
    {
        Some(w) => r(w * scale_of(xf), 1),
        None => 1.0,
    }
}

/// `xf` as the display list writes it: four numbers, and six where it turns.
fn xf_list(xf: Xf) -> Vec<f64> {
    let (tx, ty, sx, sy, kx, ky) = xf;
    let mut out = vec![r(tx, 2), r(ty, 2), r(sx, 4), r(sy, 4)];
    let (kx, ky) = (r(kx, 4), r(ky, 4));
    if kx != 0.0 || ky != 0.0 {
        out.extend([kx, ky]);
        // a turn leaves zeros of either sign; the list writes them as zero
        out.iter_mut().for_each(|v| *v += 0.0);
    }
    out
}

/// Parse an SVG `points` list into `[(x, y), ...]` (local coordinates), dropping
/// a trailing odd coordinate.
fn points(points: &str) -> Vec<(f64, f64)> {
    let coords: Vec<f64> = points
        .split([' ', ','])
        .filter(|v| !v.is_empty())
        .filter_map(|v| v.parse().ok())
        .collect();
    coords
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| (c[0], c[1]))
        .collect()
}

fn points_to_path(points_str: &str) -> String {
    let parts: Vec<String> = points(points_str)
        .iter()
        .enumerate()
        .map(|(i, (x, y))| format!("{}{x:.1} {y:.1}", if i == 0 { 'M' } else { 'L' }))
        .collect();
    format!("{} Z", parts.join(" "))
}

/// The id of the block of text a `<text>` draws: its first
/// `<tspan class="rend">` that carries one.
fn block_id<'a>(node: Node<'a, 'a>) -> Option<&'a str> {
    node.descendants()
        .filter(|n| n.is_element() && n.has_tag_name("tspan"))
        .filter(|n| {
            n.attribute("class")
                .is_some_and(|c| c.split_whitespace().any(|c| c == "rend"))
        })
        .find_map(|n| n.attribute("id"))
}

fn text_prim(node: Node, xf: Xf, nid: Option<&str>) -> Option<Prim> {
    // The engraver indents its nested `<tspan>`s, and that indentation is
    // text as far as XML goes: a page number written as a dash, a number and a
    // dash arrived as three words with newlines and a column of spaces between
    // them. A run of white space is one space, as a renderer shows it.
    let s = drawn_text(node)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if s.is_empty() {
        return None;
    }
    // The baseline and the anchor are on the `<text>` for the music's own
    // labels (a measure number, a volta), and on an inner `<tspan class="rend">`
    // for anything laid out as a block -- the page head's title and composer,
    // where the `<text>` carries nothing but `font-size="0px"`. Reading only
    // the outer node put every one of those at the page margin, on top of each
    // other, which is what a title and a composer overlapping looked like.
    let placed = placement(node)?;
    let (px, py) = apply(xf, placed.0, placed.1);
    let size = text_font_size(node) * scale_of(xf);
    Some(Prim::Text {
        s,
        x: r(px, 1),
        y: r(py, 1),
        size: r(size, 1),
        anchor: placed.2,
        id: nid.map(str::to_string),
    })
}

/// The text a `<text>` element actually draws.
///
/// An SVG `<title>` is a tooltip and a `<desc>` is metadata: neither is drawn,
/// and verovio writes a `<title class="labelAttr">` inside the page head naming
/// the field. Collected with the rest it put the word "title" in front of the
/// title.
fn drawn_text(node: Node) -> String {
    fn visit(node: Node, out: &mut String) {
        for child in node.children() {
            if child.is_text() {
                out.push_str(child.text().unwrap_or(""));
            } else if child.is_element() && !matches!(child.tag_name().name(), "title" | "desc") {
                visit(child, out);
            }
        }
    }
    let mut out = String::new();
    visit(node, &mut out);
    out
}

/// Where a `<text>` is placed: `(x, y, text-anchor)`, taken from the element
/// itself or from the first descendant that carries an `x`.
fn placement(node: Node) -> Option<(f64, f64, Option<String>)> {
    let at = |n: Node| {
        let x: f64 = n.attribute("x")?.parse().ok()?;
        let y: f64 = n.attribute("y").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let anchor = n
            .attribute("text-anchor")
            .filter(|a| *a != "start")
            .map(str::to_string);
        Some((x, y, anchor))
    };
    at(node).or_else(|| node.descendants().filter(Node::is_element).find_map(at))
}

fn fontsize_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([-\d.eE]+)px").unwrap())
}

/// The deepest `font-size` in `px` under `node` (verovio puts a real size on the
/// innermost tspan and `0px` on the wrapper), defaulting to a readable size.
fn text_font_size(node: Node) -> f64 {
    let mut best = 0.0f64;
    for el in node.descendants().filter(Node::is_element) {
        if let Some(fs) = el.attribute("font-size")
            && let Some(cap) = fontsize_re().captures(fs)
            && let Ok(v) = cap[1].parse::<f64>()
        {
            best = best.max(v);
        }
    }
    if best != 0.0 { best } else { 400.0 }
}

fn ellipse_to_path(node: Node) -> String {
    let attr = |k: &str| {
        node.attribute(k)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let (cx, cy, rx, ry) = (attr("cx"), attr("cy"), attr("rx"), attr("ry"));
    let k = 0.5522847498; // 4/3 * (sqrt(2)-1): control offset for a quarter arc
    let pt = |x: f64, y: f64| format!("{x:.1} {y:.1}");
    format!(
        "M{} C{} {} {} C{} {} {} C{} {} {} C{} {} {} Z",
        pt(cx + rx, cy),
        pt(cx + rx, cy + ry * k),
        pt(cx + rx * k, cy + ry),
        pt(cx, cy + ry),
        pt(cx - rx * k, cy + ry),
        pt(cx - rx, cy + ry * k),
        pt(cx - rx, cy),
        pt(cx - rx, cy - ry * k),
        pt(cx - rx * k, cy - ry),
        pt(cx, cy - ry),
        pt(cx + rx * k, cy - ry),
        pt(cx + rx, cy - ry * k),
        pt(cx + rx, cy),
    )
}

/// Whether a shape is drawn by its outline alone: no fill, or a fill that
/// cannot be seen.
fn hollow(node: Node) -> bool {
    node.attribute("fill") == Some("none")
        || node
            .attribute("fill-opacity")
            .and_then(|o| o.parse::<f64>().ok())
            .is_some_and(|o| o == 0.0)
}

fn rect_to_path(node: Node) -> String {
    let attr = |k: &str| {
        node.attribute(k)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let (x, y, w, h) = (attr("x"), attr("y"), attr("width"), attr("height"));
    let pts = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    let parts: Vec<String> = pts
        .iter()
        .enumerate()
        .map(|(i, (px, py))| format!("{}{px:.1} {py:.1}", if i == 0 { 'M' } else { 'L' }))
        .collect();
    format!("{} Z", parts.join(" "))
}

fn find_definition_scale<'a>(root: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    root.descendants()
        .find(|n| n.has_tag_name("svg") && n.attribute("class") == Some("definition-scale"))
}

fn viewbox(node: Node) -> [f64; 2] {
    let vb: Vec<f64> = node
        .attribute("viewBox")
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    if vb.len() == 4 {
        [vb[2], vb[3]]
    } else {
        [0.0, 0.0]
    }
}

// -- staff geometry ---------------------------------------------------------

/// What each id of a page is, by the engraver's class for it.
pub(super) type Kinds = BTreeMap<String, String>;

/// **The horizontal strokes that are staff lines**, each its length and its
/// page-y: the lines the engraver draws under a staff's id, where the page says
/// what its ids are, and otherwise the ones `long` says are. A line over the
/// staff is as long as one of its own (an ending's, an octave's), so length
/// alone took it for a staff. A measure's ledger lines are drawn under the
/// staff's id too, and are the ones that do not run its whole width.
fn staff_lines(prims: &[Prim], kinds: &Kinds, long: impl Fn(f64, f64) -> bool) -> Vec<f64> {
    let horizontals: Vec<(f64, f64, Option<&str>)> = prims
        .iter()
        .filter_map(|p| match p {
            Prim::Line { pts, id, .. } if pts.len() == 2 && (pts[0][1] - pts[1][1]).abs() < 1.0 => {
                let staff = id
                    .as_deref()
                    .filter(|id| kinds.get(*id).is_some_and(|kind| kind == "staff"));
                Some(((pts[0][0] - pts[1][0]).abs(), pts[0][1], staff))
            }
            _ => None,
        })
        .collect();
    let mut widest: BTreeMap<&str, f64> = BTreeMap::new();
    for (len, _, id) in &horizontals {
        if let Some(id) = id {
            let w = widest.entry(id).or_insert(0.0);
            *w = w.max(*len);
        }
    }
    let longest = horizontals.iter().fold(0.0f64, |m, (len, ..)| m.max(*len));
    let mut ys: Vec<f64> = horizontals
        .into_iter()
        .filter(|(len, _, id)| match id {
            Some(id) => *len >= widest[id] - 0.5,
            None => widest.is_empty() && long(*len, longest),
        })
        .map(|(_, y, _)| y)
        .collect();
    ys.sort_by(f64::total_cmp);
    ys
}

/// The page-y of every staff line, ascending ([`staff_lines`]): the ruler both
/// the system clustering and the diatonic step are measured against.
pub(super) fn staff_line_ys(prims: &[Prim], kinds: &Kinds) -> Vec<f64> {
    let mut ys: Vec<f64> = staff_lines(prims, kinds, |len, _| len > 500.0)
        .into_iter()
        .map(|y| r(y, 1))
        .collect();
    ys.dedup();
    ys
}

/// Page units per **diatonic step**: half the staff-line spacing (a line-to-space
/// move is one step). Measured from the drawing (the median gap within a system)
/// so any producer gets it right; falls back to verovio's default `unit` (9 x
/// the definition factor 10 = 90) when the page has no staff to measure.
fn staff_step(prims: &[Prim], kinds: &Kinds) -> f64 {
    let ys = staff_line_ys(prims, kinds);
    let mut gaps: Vec<f64> = ys
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&g| g < 500.0)
        .collect();
    gaps.sort_by(|a, b| a.total_cmp(b));
    if gaps.is_empty() {
        return 90.0;
    }
    r(gaps[gaps.len() / 2] / 2.0, 3)
}

// -- small numeric / string helpers -----------------------------------------

/// Round `x` to `n` decimal places (half away from zero), the display list's
/// coordinate quantization.
pub(super) fn r(x: f64, n: i32) -> f64 {
    let p = 10f64.powi(n);
    (x * p).round() / p
}

/// The leading SMuFL codepoint of `s`: 4..=6 hex digits at the very start,
/// uppercased. verovio glyph def ids are `<CODEPOINT>-<suffix>`.
fn codepoint_at_start(s: &str) -> Option<String> {
    let run = leading_hex(s);
    (run >= 4).then(|| s[..run.min(6)].to_uppercase())
}

/// The first SMuFL codepoint anywhere in `s` (a `use` href, `#`-stripped): the
/// leftmost run of 4..=6 hex digits, uppercased.
fn codepoint_search(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        let run = leading_hex(&s[i..]);
        if run >= 4 {
            return Some(s[i..i + run.min(6)].to_uppercase());
        }
    }
    None
}

fn leading_hex(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_hexdigit).count()
}

/// A single `M x y L x y` segment (a staff line / stem / ledger line), else
/// `None` -- mirrors the anchored `^M..L..$` match on the trimmed path data.
fn parse_line(d: &str) -> Option<(f64, f64, f64, f64)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^M\s*([-\d.eE]+)\s+([-\d.eE]+)\s+L\s*([-\d.eE]+)\s+([-\d.eE]+)\s*$").unwrap()
    });
    let cap = re.captures(d)?;
    Some((
        cap[1].parse().ok()?,
        cap[2].parse().ok()?,
        cap[3].parse().ok()?,
        cap[4].parse().ok()?,
    ))
}

/// One engraved staff: the page-y of its top and bottom lines.
///
/// Derived from the drawing rather than from the document, because a page is
/// all a reader of a display list has -- which is the same position the GUI host
/// is in, and the reason this lives here instead of in either consumer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Staff {
    pub y0: f64,
    pub y1: f64,
}

impl DisplayList {
    /// **This page is page `number` of the score**: the page number its
    /// running head writes ([`super::PAGE_NUMBER`]) says so, whatever the
    /// engraver counted -- what a score laid out in runs of pages needs, since
    /// each run's pages are counted from one.
    ///
    /// **And it stands at the page's outer corner**, as a score's page
    /// numbers do: the head writes it against the right margin, which is the
    /// outer one of an odd page, and an even page's is turned over to the
    /// left -- as far from the paper's left edge as it was from the right.
    pub fn number_page(&mut self, number: usize) {
        let width = self.vb[0];
        for prim in &mut self.prims {
            if let Prim::Text {
                s,
                x,
                anchor,
                id: Some(id),
                ..
            } = prim
                && id == super::PAGE_NUMBER
            {
                *s = number.to_string();
                if number.is_multiple_of(2) && anchor.as_deref() == Some("end") && width > 0.0 {
                    *x = width - *x;
                    *anchor = None;
                }
            }
        }
    }

    /// **Several pages as one drawing**: each under the one before, `gap` page
    /// units apart, and with `frame` each inside a hairline rectangle, so the
    /// paper is seen and where one page ends is too.
    ///
    /// The frame is drawn as four fills rather than four strokes, because a
    /// page-wide horizontal stroke is exactly what a staff line is told apart
    /// by, and the paper's edge must never be read as a staff.
    pub fn stacked(pages: Vec<DisplayList>, gap: f64, frame: bool) -> DisplayList {
        let mut out = DisplayList::default();
        let mut top = 0.0;
        for page in pages {
            let [w, h] = page.vb;
            out.step = if out.step > 0.0 { out.step } else { page.step };
            out.glyphs.extend(page.glyphs);
            if frame && w > 0.0 && h > 0.0 {
                // a hairline a fifth of a diatonic step wide
                let t = (0.2 * out.step).max(1.0);
                for (x, y, fw, fh) in [
                    (0.0, 0.0, w, t),
                    (0.0, h - t, w, t),
                    (0.0, 0.0, t, h),
                    (w - t, 0.0, t, h),
                ] {
                    out.prims.push(Prim::Fill {
                        d: format!("M0 0 L{fw:.1} 0 L{fw:.1} {fh:.1} L0 {fh:.1} Z"),
                        xf: vec![x, top + y, 1.0, 1.0],
                        id: None,
                    });
                }
            }
            out.prims
                .extend(page.prims.into_iter().map(|p| p.lowered(top)));
            out.elements.extend(page.elements);
            out.kinds.extend(page.kinds);
            out.vb[0] = out.vb[0].max(w);
            top += h + gap;
        }
        out.vb[1] = (top - gap).max(0.0);
        out.systems = super::cursors::staff_systems(&out.prims, &out.kinds)
            .into_iter()
            .map(|(y0, y1)| [r(y0, 1), r(y1, 1)])
            .collect();
        out
    }

    /// The staves on this page: its longest horizontal strokes, clustered into
    /// systems.
    ///
    /// Within a staff the lines sit one space -- two diatonic steps -- apart, so
    /// a wider gap starts the next system. Sorted top to bottom.
    ///
    /// A staff line is picked out by being **long relative to the other
    /// horizontal strokes on the page**, not relative to the page: a short
    /// phrase engraved onto a wide sheet draws a system across a fraction of
    /// it, and measuring against the viewBox would find no staff at all -- which
    /// is exactly what it did before this rule replaced it. What it has to be
    /// told apart from is ledger lines (a notehead wide) and beams (a few
    /// noteheads), both an order of magnitude shorter, so the threshold has
    /// room either way.
    pub fn staves(&self) -> Vec<Staff> {
        let mut ys = staff_lines(&self.prims, &self.kinds, |len, longest| {
            len >= 0.5 * longest && longest > 0.0
        });
        ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let gap = 2.5 * self.step;
        let mut out: Vec<Staff> = Vec::new();
        for y in ys {
            match out.last_mut() {
                Some(s) if y - s.y1 <= gap => s.y1 = y,
                _ => out.push(Staff { y0: y, y1: y }),
            }
        }
        out
    }

    /// Where an engraved element sits on its staff, in **whole diatonic steps
    /// from the staff's top line**, positive upward.
    ///
    /// This is the absolute coordinate a pitch edit names, in place of a
    /// displacement: an edit stated as a position is idempotent and needs no
    /// rebasing against a page that was re-engraved under it, which is what a
    /// gesture crossing a wire requires.
    ///
    /// The element's **first** primitive is its notehead -- verovio draws it
    /// before the stem -- and that is what the position is measured from; the
    /// stem and flag would pull the box off the pitch. The staff is the
    /// **nearest** one, since a note off the staff still belongs to it (that is
    /// what ledger lines are for). `None` when the id is not on the page or the
    /// page has no staff to measure against.
    pub fn staff_position(&self, id: &str) -> Option<i32> {
        let y = self.head_y(id)?;
        let staff = self
            .staves()
            .into_iter()
            .min_by(|a, b| staff_distance(a, y).total_cmp(&staff_distance(b, y)))?;
        Some(((staff.y0 - y) / self.step).round() as i32)
    }

    /// The page-y an element's notehead is centred on: the vertical middle of
    /// its first primitive's bounds.
    fn head_y(&self, id: &str) -> Option<f64> {
        let prim = self.prims.iter().find(|p| p.id() == Some(id))?;
        match prim {
            // A glyph's outline is placed by `xf` = [tx, ty, sx, sy]; the
            // baseline `ty` is where the notehead is centred, since a SMuFL
            // notehead is drawn about its own origin.
            Prim::Glyph { xf, .. } | Prim::Fill { xf, .. } => Some(xf[1]),
            Prim::Line { pts, .. } => {
                let (lo, hi) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                    (lo.min(p[1]), hi.max(p[1]))
                });
                (lo <= hi).then_some(0.5 * (lo + hi))
            }
            Prim::Text { y, .. } => Some(*y),
        }
    }
}

/// How far a page-y sits from a staff -- zero anywhere between its outer lines.
fn staff_distance(s: &Staff, y: f64) -> f64 {
    (s.y0 - y).max(y - s.y1).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A minimal verovio-shaped SVG: the outer <svg>, a <defs> glyph, the inner
    // definition-scale <svg> with a staff line, a placed notehead, a slur fill
    // and a text -- one of each primitive kind.
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
      <defs><g id="E0A4-abc"><path d="M0 0 C1 1 2 2 3 3Z"/></g></defs>
      <svg class="definition-scale" viewBox="0 0 1000 400">
        <g id="note-1" class="note">
          <use xlink:href="#E0A4-abc" x="0" y="0" transform="translate(500,200)scale(0.72,-0.72)"/>
          <g id="stem-1"><path d="M600 100 L600 250" stroke-width="18"/></g>
        </g>
        <path id="line-1" d="M0 100 L1000 100" stroke-width="13"/>
        <path id="slur-1" d="M10 10 C20 20 30 30 40 40Z"/>
        <text id="dyn-1" x="500" y="300"><tspan font-size="0px"><tspan font-size="80px">mf</tspan></tspan></text>
      </svg>
    </svg>"##;

    /// A box with no fill is its outline -- a rehearsal mark's enclosure --
    /// and one with a fill is a fill.
    #[test]
    fn a_hollow_box_is_its_outline() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 1000 400">
            <g id="reh-1"><rect x="10" y="20" width="100" height="50" fill-opacity="0.0" stroke-width="5"/></g>
            <g id="beam-1"><rect x="10" y="20" width="100" height="50"/></g>
          </svg></svg>"##;
        let dl = svg_to_display_list(svg);
        assert!(matches!(&dl.prims[0], Prim::Line { pts, .. } if pts.len() == 5));
        assert!(matches!(&dl.prims[1], Prim::Fill { .. }));
    }

    /// A placeholder is what the engraver's style sheet hides (a circle where
    /// a change of meter sits between two measures), so nothing of it is
    /// drawn and its id names nothing on the page.
    #[test]
    fn a_placeholder_draws_nothing() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 1000 400">
            <g id="sd-1" class="scoreDef placeholder"><ellipse cx="10" cy="20" rx="5" ry="5"/></g>
            <g id="reh-1"><rect x="10" y="20" width="100" height="50"/></g>
          </svg></svg>"##;
        let dl = svg_to_display_list(svg);
        assert_eq!(dl.prims.len(), 1);
        assert_eq!(dl.prims[0].id(), Some("reh-1"));
        assert!(!dl.kinds.contains_key("sd-1"));
    }

    /// A line drawn in parts across a turn is one line: the engraver names
    /// only its first part by `id`, and each later one by `id-<its id>` among
    /// its classes, beside `spanning`.
    #[test]
    fn every_part_of_a_spanning_line_is_read_under_its_id() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 1000 400">
            <g id="a-slur-2-9" class="slur"><path d="M10 10 C20 20 30 30 40 40Z"/></g>
            <g class="slur id-a-slur-2-9 spanning"><path d="M10 210 C20 220 30 230 40 240Z"/></g>
          </svg></svg>"##;
        let dl = svg_to_display_list(svg);
        assert_eq!(dl.prims.len(), 2);
        assert!(dl.prims.iter().all(|p| p.id() == Some("a-slur-2-9")));
        assert_eq!(dl.kinds.get("a-slur-2-9").map(String::as_str), Some("slur"));
    }

    /// Where a page breaks into systems is the first measure of each.
    #[test]
    fn a_page_s_systems_start_at_their_first_measures() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <g id="s1" class="system"><g id="m1" class="measure"/><g id="m2" class="measure"/></g>
          <g id="s2" class="system"><g id="m3" class="measure"/></g>
        </svg>"##;
        assert_eq!(system_starts(svg), vec!["m1", "m3"]);
        assert!(system_starts("not svg").is_empty());
    }

    #[test]
    fn walks_the_viewbox_and_glyph_table() {
        let dl = svg_to_display_list(SVG);
        assert_eq!(dl.vb, [1000.0, 400.0]);
        assert_eq!(
            dl.glyphs.get("E0A4").map(String::as_str),
            Some("M0 0 C1 1 2 2 3 3Z")
        );
    }

    #[test]
    fn pages_stack_under_one_another_inside_their_frames() {
        let one = svg_to_display_list(SVG);
        let prims = one.prims.len();
        let two = DisplayList::stacked(vec![one.clone(), one.clone()], 100.0, true);
        assert_eq!(two.vb, [1000.0, 900.0], "two pages of 400 and the gap");
        assert_eq!(two.prims.len(), 2 * (prims + 4), "each page and its frame");
        // the second page's notehead is the first's, a page and a gap lower
        let heads: Vec<f64> = two
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Glyph { xf, .. } => Some(xf[1]),
                _ => None,
            })
            .collect();
        assert_eq!(heads, vec![200.0, 700.0]);
        // the frame is fills, so the paper's edge is never read as a staff
        assert!(two.prims.iter().all(
            |p| !matches!(p, Prim::Line { pts, .. } if pts[0][0] == 0.0 && pts[1][0] == 1000.0 && pts[0][1] == 0.0)
        ));
        let bare = DisplayList::stacked(vec![one], 100.0, false);
        assert_eq!(bare.prims.len(), prims);
        assert_eq!(bare.vb, [1000.0, 400.0]);
    }

    #[test]
    fn a_block_of_page_text_is_named_by_its_own_id_and_read_as_one_line() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 21000 29700">
            <g id="head" class="pgHead">
              <text font-size="0px">
                <tspan id="t-title" class="rend" x="10000" y="417" text-anchor="middle">
                  <title class="labelAttr">title</title>
                  <tspan id="x1" class="text"><tspan font-size="607px">A title</tspan></tspan>
                </tspan>
              </text>
              <text font-size="0px">
                <tspan class="rend" x="10000" y="719" text-anchor="middle">
                  <tspan class="text"><tspan font-size="405px">&#8211;&#160;</tspan></tspan>
                  <tspan class="num">
                     <tspan class="text"><tspan font-size="405px">2</tspan></tspan>
                  </tspan>
                  <tspan class="text"><tspan font-size="405px">&#160;&#8211;</tspan></tspan>
                </tspan>
              </text>
            </g>
          </svg>
        </svg>"##;
        let dl = svg_to_display_list(svg);
        let texts: Vec<(&str, Option<&str>)> = dl
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text { s, id, .. } => Some((s.as_str(), id.as_deref())),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                ("A title", Some("t-title")),
                ("\u{2013} 2 \u{2013}", Some("head"))
            ]
        );
        assert_eq!(dl.kinds.get("t-title").map(String::as_str), Some("rend"));
    }

    #[test]
    fn every_drawn_id_names_its_kind() {
        let dl = svg_to_display_list(SVG);
        assert_eq!(dl.kinds.get("note-1").map(String::as_str), Some("note"));
        // a part of a note is the note's, so it names no kind of its own
        assert!(!dl.kinds.contains_key("stem-1"));
        // an id with no class names nothing
        assert!(!dl.kinds.contains_key("line-1"));
    }

    #[test]
    fn a_note_owns_its_accidental() {
        // verovio draws a note's accidental inside the note's own group, so
        // pressing the sign is pressing the note -- which is what makes its drag
        // the note's pitch drag rather than a second thing to move.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
          <defs><g id="E0A4-abc"><path d="M0 0 L1 1Z"/></g><g id="E262-abc"><path d="M0 0 L1 1Z"/></g></defs>
          <svg class="definition-scale" viewBox="0 0 1000 400">
            <g id="n1" class="note">
              <g id="nh1" class="notehead"><use xlink:href="#E0A4-abc" transform="translate(500,200)"/></g>
              <g id="a1" class="accid"><use xlink:href="#E262-abc" transform="translate(440,200)"/></g>
            </g>
          </svg>
        </svg>"##;
        let dl = svg_to_display_list(svg);
        assert_eq!(dl.prims.len(), 2);
        assert!(dl.prims.iter().all(|p| p.id() == Some("n1")));
        assert_eq!(dl.kinds.len(), 1);
    }

    #[test]
    fn a_note_owns_its_stem_under_one_id() {
        let dl = svg_to_display_list(SVG);
        // the notehead glyph and the stem line both take the note's id, not the
        // stem group's own id
        let note_parts: Vec<&Prim> = dl
            .prims
            .iter()
            .filter(|p| p.id() == Some("note-1"))
            .collect();
        assert_eq!(note_parts.len(), 2);
        assert!(matches!(note_parts[0], Prim::Glyph { cp, .. } if cp == "E0A4"));
        assert!(matches!(note_parts[1], Prim::Line { .. }));
        assert!(dl.prims.iter().all(|p| p.id() != Some("stem-1")));
    }

    /// **A turned glyph keeps its turn**: the engraver draws an arpeggio's
    /// wiggle, which the font lays down, turned upright about a point, and
    /// the glyph is placed by all six numbers of the map.
    #[test]
    fn a_turned_glyph_is_placed_by_the_whole_map() {
        let xf = parse_transform(Some("rotate(-90 100,200)"));
        let (x, y) = apply(xf, 110.0, 200.0);
        assert!(
            (x - 100.0).abs() < 1e-9 && (y - 190.0).abs() < 1e-9,
            "{x} {y}"
        );
        let svg = SVG.replace(
            r##"<use xlink:href="#E0A4-abc" x="0" y="0" transform="translate(500,200)scale(0.72,-0.72)"/>"##,
            r##"<g transform="rotate(-90 500,200)"><use xlink:href="#E0A4-abc" x="0" y="0" transform="translate(500,200)scale(0.72,-0.72)"/></g>"##,
        );
        let dl = svg_to_display_list(&svg);
        let glyph = dl.prims.iter().find_map(|p| match p {
            Prim::Glyph { xf, .. } => Some(xf.clone()),
            _ => None,
        });
        assert_eq!(glyph, Some(vec![500.0, 200.0, 0.0, 0.0, 0.72, -0.72]));
    }

    #[test]
    fn the_glyph_flip_folds_into_a_negative_sy() {
        let dl = svg_to_display_list(SVG);
        let glyph = dl.prims.iter().find_map(|p| match p {
            Prim::Glyph { xf, .. } => Some(xf.clone()),
            _ => None,
        });
        // translate(500,200) scale(0.72,-0.72), the -sy flipped back to positive
        assert_eq!(glyph, Some(vec![500.0, 200.0, 0.72, 0.72]));
    }

    #[test]
    fn a_simple_segment_is_a_line_a_curve_is_a_fill() {
        let dl = svg_to_display_list(SVG);
        let line = dl.prims.iter().find(|p| p.id() == Some("line-1")).unwrap();
        assert!(matches!(line, Prim::Line { pts, w, .. }
            if *pts == vec![[0.0, 100.0], [1000.0, 100.0]] && *w == 13.0));
        let slur = dl.prims.iter().find(|p| p.id() == Some("slur-1")).unwrap();
        assert!(matches!(slur, Prim::Fill { d, .. } if d == "M10 10 C20 20 30 30 40 40Z"));
    }

    #[test]
    fn text_takes_the_deepest_font_size() {
        let dl = svg_to_display_list(SVG);
        let text = dl.prims.iter().find(|p| p.id() == Some("dyn-1")).unwrap();
        assert!(matches!(text, Prim::Text { s, x, y, size, .. }
            if s == "mf" && *x == 500.0 && *y == 300.0 && *size == 80.0));
    }

    #[test]
    fn a_page_head_is_placed_by_its_tspan_and_never_by_its_tooltip() {
        // verovio writes the page head as a `<text font-size="0px">` carrying
        // nothing, with the position, the anchor and the string on tspans
        // inside it -- and an SVG `<title>` naming the field, which is a
        // tooltip and is not drawn. Reading only the outer element put the
        // title and the composer at the same place, on top of each other, with
        // the word "title" in front of the title.
        let head = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 21000 29700">
            <g class="page-margin" transform="translate(500, 500)">
              <g class="pgHead">
                <text font-size="0px">
                  <tspan class="rend" x="10000" y="415" text-anchor="middle">
                    <title class="labelAttr">title</title>
                    <tspan class="text"><tspan font-size="607px">Eight bars</tspan></tspan>
                  </tspan>
                </text>
                <text font-size="0px">
                  <tspan class="rend" x="20000" y="825" text-anchor="end">
                    <tspan class="text"><tspan font-size="405px">a composer</tspan></tspan>
                  </tspan>
                </text>
              </g>
            </g>
          </svg>
        </svg>"##;
        let dl = svg_to_display_list(head);
        let texts: Vec<_> = dl
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text {
                    s, x, y, anchor, ..
                } => Some((s.as_str(), *x, *y, anchor.as_deref())),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                ("Eight bars", 10500.0, 915.0, Some("middle")),
                ("a composer", 20500.0, 1325.0, Some("end")),
            ]
        );
    }

    #[test]
    fn a_label_placed_on_the_text_itself_keeps_the_default_anchor() {
        // The music's own labels -- a measure number, a volta -- carry their
        // position on the `<text>`, and nothing about an anchor: `start` is the
        // SVG default and is left out rather than written down.
        let dl = svg_to_display_list(SVG);
        let text = dl.prims.iter().find(|p| p.id() == Some("dyn-1")).unwrap();
        assert!(matches!(text, Prim::Text { anchor, .. } if anchor.is_none()));
    }

    #[test]
    fn the_step_is_measured_from_the_staff_lines() {
        // two staff lines 90 apart -> a diatonic step is half that, 45. Only one
        // pair here, so the median gap is 90.
        let two_line = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 1000 400">
            <path d="M0 100 L1000 100" stroke-width="13"/>
            <path d="M0 190 L1000 190" stroke-width="13"/>
          </svg></svg>"##;
        assert_eq!(svg_to_display_list(two_line).step, 45.0);
    }

    #[test]
    fn no_staff_falls_back_to_the_default_step() {
        let empty = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 10 10"></svg></svg>"##;
        assert_eq!(svg_to_display_list(empty).step, 90.0);
    }

    #[test]
    fn a_polygon_becomes_a_closed_fill_path() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg">
          <svg class="definition-scale" viewBox="0 0 10 10">
            <polygon id="p" points="0,0 10,0 10,10"/>
          </svg></svg>"##;
        let dl = svg_to_display_list(svg);
        let p = dl.prims.iter().find(|p| p.id() == Some("p")).unwrap();
        assert!(matches!(p, Prim::Fill { d, .. } if d == "M0.0 0.0 L10.0 0.0 L10.0 10.0 Z"));
    }

    #[test]
    fn codepoint_scanning_matches_the_python_regex() {
        assert_eq!(codepoint_at_start("E0A4-n1sc384i"), Some("E0A4".into()));
        assert_eq!(codepoint_at_start("abc"), None); // <4 hex
        assert_eq!(codepoint_search("note-E0A4x"), Some("E0A4".into()));
        assert_eq!(codepoint_search("abcdefg"), Some("ABCDEF".into())); // capped at 6
    }

    #[test]
    fn a_malformed_svg_is_an_empty_list_not_a_panic() {
        let dl = svg_to_display_list("<not xml");
        assert_eq!(dl.vb, [0.0, 0.0]);
        assert!(dl.prims.is_empty());
    }

    /// A page of two systems, five lines each one space apart, with a notehead
    /// placed at `y`. The geometry a pitch edit is measured against.
    fn page(y: f64) -> DisplayList {
        let line = |ly: f64| Prim::Line {
            pts: vec![[0.0, ly], [1000.0, ly]],
            w: 4.0,
            id: None,
        };
        let mut prims: Vec<Prim> = (0..5).map(|i| line(160.0 + 180.0 * i as f64)).collect();
        // A second system, far enough down that the gap rule starts it anew.
        prims.extend((0..5).map(|i| line(1300.0 + 180.0 * i as f64)));
        prims.push(Prim::Glyph {
            cp: "E0A4".into(),
            xf: vec![100.0, y, 1.0, -1.0],
            id: Some("n1".into()),
        });
        DisplayList {
            vb: [1000.0, 2200.0],
            glyphs: BTreeMap::new(),
            prims,
            step: 90.0,
            elements: Vec::new(),
            systems: Vec::new(),
            kinds: BTreeMap::new(),
        }
    }

    #[test]
    fn the_staff_lines_cluster_into_systems() {
        let staves = page(250.0).staves();
        assert_eq!(
            staves,
            vec![
                Staff {
                    y0: 160.0,
                    y1: 880.0
                },
                Staff {
                    y0: 1300.0,
                    y1: 2020.0
                }
            ]
        );
    }

    /// The position is measured from the staff's top line, positive upward, in
    /// whole diatonic steps -- the absolute coordinate a pitch edit names.
    #[test]
    fn a_position_is_steps_above_the_top_line() {
        assert_eq!(page(160.0).staff_position("n1"), Some(0)); // on the top line
        assert_eq!(page(250.0).staff_position("n1"), Some(-1)); // the space below it
        assert_eq!(page(70.0).staff_position("n1"), Some(1)); // a ledger above
        assert_eq!(page(1300.0).staff_position("n1"), Some(0)); // the second system
    }

    /// A note off the staff still belongs to it, which is what ledger lines are
    /// for -- so the position keeps counting rather than jumping to the nearer
    /// system once the note leaves the lines.
    #[test]
    fn a_note_off_the_staff_keeps_counting_from_its_own() {
        assert_eq!(page(-110.0).staff_position("n1"), Some(3));
    }

    #[test]
    fn an_unknown_id_and_a_staffless_page_have_no_position() {
        assert_eq!(page(250.0).staff_position("nope"), None);
        let bare = DisplayList {
            vb: [1000.0, 400.0],
            glyphs: BTreeMap::new(),
            prims: vec![Prim::Glyph {
                cp: "E0A4".into(),
                xf: vec![100.0, 200.0, 1.0, -1.0],
                id: Some("n1".into()),
            }],
            step: 90.0,
            elements: Vec::new(),
            systems: Vec::new(),
            kinds: BTreeMap::new(),
        };
        assert_eq!(bare.staff_position("n1"), None);
    }
}
