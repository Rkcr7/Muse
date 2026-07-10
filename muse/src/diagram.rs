//! A tiny vector-diagram language for replies. The model emits a ```draw fenced
//! block, one command per line, in a logical box (default 0..400 x 0..300); we
//! map it into a box on the page and render with the surface's brush/stamp/fill,
//! in color. Deliberately small and forgiving — unknown/short commands are
//! skipped, never a hard error.
//!
//! Commands:
//!   canvas W H            logical size (sets aspect; default 400x300)
//!   color NAME            black white gray blue violet cyan magenta red green
//!                         (+ yellow/orange, which only read as fills — used on a
//!                         stroke or label they fall back to rose), or #rrggbb
//!   width N               stroke width (logical)
//!   dash N / solid        dashed strokes (hidden edges, guides, gridlines)
//!   textsize N            label height (0/absent = automatic)
//!   line x1 y1 x2 y2
//!   arrow x1 y1 x2 y2     line + a solid head, sized from the current width
//!   poly x1 y1 x2 y2 ...  open polyline (great for single-line art)
//!   polygon x1 y1 ...     closed polygon
//!   fillpoly x1 y1 ...    solid filled polygon (straight edges)
//!   fillcurve x1 y1 ...   solid shape with a SMOOTH closed outline (leaf, apple)
//!   curve x1 y1 cx cy x2 y2   quadratic bezier (or 4 points -> cubic)
//!   circle cx cy r        outline
//!   disc cx cy r          filled circle
//!   ellipse cx cy rx ry   outline
//!   fillellipse cx cy rx ry   solid ellipse (cast shadows, eyes, glints, leaves)
//!   rect x y w h          outline
//!   rrect x y w h r       rounded outline
//!   box x y w h           filled rectangle
//!   arc cx cy r a0 a1     arc from angle a0 to a1 (degrees)
//!   wedge cx cy r a0 a1   FILLED pie slice (pie/donut charts)
//!   dot x y
//!   text x y "label"      centred, ringed by a contrasting halo, and always
//!                         painted after every shape — so a label survives a line
//!                         drawn through it AND a line drawn after it, whatever
//!                         order the model emitted them in

use crate::panel;
use crate::script;
use crate::surface::{PixFmt, Surface, BLACK, WHITE};
use crate::theme;
use ab_glyph::FontRef;

const DEF_CW: f32 = 400.0;
const DEF_CH: f32 = 300.0;

enum Cmd {
    Color(u16),
    Width(f32),
    /// Label height in logical units; 0 restores the automatic size.
    TextSize(f32),
    /// Dash length in logical units; 0 = solid. Applies to lines/arrows/polys/rects.
    Dash(f32),
    Line(f32, f32, f32, f32),
    Arrow(f32, f32, f32, f32),
    Poly(Vec<(f32, f32)>, bool), // closed?
    FillPoly(Vec<(f32, f32)>),   // solid filled polygon
    FillCurve(Vec<(f32, f32)>),  // solid shape with a smooth closed outline
    Curve(Vec<(f32, f32)>),      // 3 points = quadratic, 4 = cubic
    Circle(f32, f32, f32),
    Disc(f32, f32, f32),
    Ellipse(f32, f32, f32, f32),
    FillEllipse(f32, f32, f32, f32),
    Rect(f32, f32, f32, f32),
    Box(f32, f32, f32, f32),
    RRect(f32, f32, f32, f32, f32), // x, y, w, h, corner radius (outline)
    Arc(f32, f32, f32, f32, f32),   // cx, cy, r, a0, a1 (degrees)
    Wedge(f32, f32, f32, f32, f32), // cx, cy, r, a0, a1 — a FILLED pie slice
    Dot(f32, f32),
    Text(f32, f32, String),
}

pub struct Diagram {
    cw: f32,
    ch: f32,
    cmds: Vec<Cmd>,
}

/// Pack 8-bit RGB into the panel's RGB565 word.
const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Parse `#rgb` or `#rrggbb` into RGB565 (so the model can name any color).
fn hex565(s: &str) -> Option<u16> {
    let h = s.strip_prefix('#')?;
    let b = h.as_bytes();
    let (r, g, b) = match h.len() {
        3 => {
            let d = |c: u8| (c as char).to_digit(16).map(|x| (x as u8) * 17);
            (d(b[0])?, d(b[1])?, d(b[2])?)
        }
        6 => (
            u8::from_str_radix(&h[0..2], 16).ok()?,
            u8::from_str_radix(&h[2..4], 16).ok()?,
            u8::from_str_radix(&h[4..6], 16).ok()?,
        ),
        _ => return None,
    };
    Some(rgb565(r, g, b))
}

/// The drawing palette: 27 natural colours, each the value a FILL should take.
///
/// An earlier version folded these together — `brown` became orange, `navy`
/// became blue, `maroon` became rose — because measured through the ICC profile
/// their *undithered* proofs collapse to within dE 12 of one another. That
/// reasoning holds for a stroke, which cannot dither. It is wrong for a fill:
/// a filled shape is an AREA, and dithering over an area is exactly how Gallery 3
/// reaches its ~20,000 colours. Folding cost every drawing its realism — a brown
/// trunk came out orange, and a red apple came out pink.
///
/// So a colour has two lives. Here is what it means as a fill; `stroke_ink` says
/// what it must become when there is no area to dither.
///
/// Each value is the most colourful one the PANEL can actually show for that hue,
/// found by proofing the whole RGB cube through the ICC profile and taking the
/// maximum chroma within a tight band of the intended hue and lightness. Asking for
/// a more saturated sRGB does not help — photographs of the tablet show a fill lands
/// close to its single-pixel proof, because the display's gamut really is this
/// small. Two traps, both hit while deriving these:
///   * hue is undefined at low chroma, so the search must be constrained in DEVICE
///     space, not proof space — otherwise "the most colourful brown" is a blue.
///   * some colours *are* their mutedness. Drive tan or olive to the gamut edge and
///     you get pure orange and grey. Their saturation is capped instead.
const INKS: &[(&str, u16)] = &[
    // structural
    ("black", rgb565(0x00, 0x00, 0x00)),
    ("white", rgb565(0xFF, 0xFF, 0xFF)),
    ("gray", rgb565(0x80, 0x80, 0x80)),
    // blues
    ("blue", rgb565(0x00, 0x00, 0xFF)),
    ("navy", rgb565(0x10, 0x30, 0xA8)),
    ("skyblue", rgb565(0x58, 0x78, 0xE8)),
    ("cyan", rgb565(0x40, 0x98, 0xB8)),
    ("teal", rgb565(0x20, 0x80, 0x80)),
    // purples
    ("violet", rgb565(0x40, 0x30, 0xF8)),
    ("magenta", rgb565(0xB0, 0x68, 0xF8)),
    ("purple", rgb565(0x78, 0x28, 0xB0)),
    // warms
    ("red", rgb565(0xE0, 0x00, 0x00)),
    ("crimson", rgb565(0xC8, 0x00, 0x38)),
    ("maroon", rgb565(0x68, 0x10, 0x20)),
    ("rose", rgb565(0xFF, 0x00, 0x87)),
    ("pink", rgb565(0xF8, 0x78, 0xB0)),
    ("orange", rgb565(0xF8, 0x78, 0x00)),
    ("amber", rgb565(0xF0, 0xA8, 0x20)),
    ("yellow", rgb565(0xF8, 0xE0, 0x20)),
    ("gold", rgb565(0xF8, 0xA8, 0x10)),
    // earth — deliberately NOT driven to the gamut edge: these colours ARE their
    // mutedness. Maxing tan's chroma turns it into pure orange, olive into grey.
    ("brown", rgb565(0x58, 0x48, 0x38)),
    ("tan", rgb565(0xD0, 0xA8, 0x58)),
    ("sienna", rgb565(0xC0, 0x50, 0x30)),
    // greens — the panel is weakest here; these are the most colourful greens it has
    ("green", rgb565(0x00, 0x90, 0x20)),
    ("forest", rgb565(0x00, 0x60, 0x28)),
    ("olive", rgb565(0x60, 0x60, 0x50)),
    ("lime", rgb565(0x88, 0xD8, 0x00)),
];

/// Spellings that mean one of the [`INKS`] rather than a colour of their own.
const ALIASES: &[(&str, &str)] = &[
    ("grey", "gray"),
    ("darkgray", "gray"),
    ("darkgrey", "gray"),
    ("silver", "gray"),
    ("lightgray", "gray"),
    ("lightgrey", "gray"),
    ("darkblue", "navy"),
    ("lightblue", "skyblue"),
    ("azure", "skyblue"),
    ("indigo", "violet"),
    ("darkgreen", "forest"),
    ("beige", "tan"),
    ("sepia", "sienna"),
    ("chocolate", "brown"),
];

pub(crate) fn color_of(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if n.starts_with('#') {
        return hex565(&n);
    }
    let n = ALIASES
        .iter()
        .find(|(from, _)| *from == n)
        .map_or(n.as_str(), |(_, to)| to);
    INKS.iter().find(|(k, _)| *k == n).map(|(_, c)| *c)
}

/// Split RGB565 back into 8-bit channels.
fn unpack565(c: u16) -> (u8, u8, u8) {
    let r = ((c >> 11) & 0x1F) as u32;
    let g = ((c >> 5) & 0x3F) as u32;
    let b = (c & 0x1F) as u32;
    (
        ((r * 255) / 31) as u8,
        ((g * 255) / 63) as u8,
        ((b * 255) / 31) as u8,
    )
}

/// What a colour must become when it is drawn as a STROKE — a line, an outline,
/// an arrowhead, a leader or a label.
///
/// Gallery 3 reaches its gamut by dithering ink over an area. A one-pixel-wide
/// stroke has no area, so it lands on the panel's raw response to that ink, which
/// [`panel::lightness`] reads straight out of reMarkable's ICC profile. Orange
/// measures L 83 there and yellow L 94: on white paper they are barely there.
///
/// Rather than swap the hue out, we walk the colour down its own ramp until the
/// panel can hold it. An orange line comes back a deep burnt orange, not a pink
/// one, and the rule needs no table — so it covers `#rrggbb` hex too.
///
/// Black and white are exempt. White is how a label rides on a dark fill, and how
/// a highlight sits on a coloured shape; darkening it would ruin both.
pub(crate) fn stroke_ink(c: u16) -> u16 {
    if c == WHITE || c == BLACK {
        return c;
    }
    let (mut r, mut g, mut b) = unpack565(c);
    // Scaling all three channels together holds the hue while dropping the value.
    // Black reads L 33, so this always terminates.
    for _ in 0..16 {
        if panel::lightness(r, g, b) <= panel::STROKE_MAX_L {
            break;
        }
        r = (r as u16 * 84 / 100) as u8;
        g = (g as u16 * 84 / 100) as u8;
        b = (b as u16 * 84 / 100) as u8;
    }
    rgb565(r, g, b)
}

const LABEL_TTF: &[u8] = include_bytes!("../fonts/AtkinsonHyperlegible-Regular.ttf");

/// The diagram/table label font — a high-legibility sans (clear minus sign and
/// degree glyph, unambiguous O/0/C) that reads far better at small sizes than
/// the cursive reply font. Built once, on first use.
fn label_font() -> &'static FontRef<'static> {
    static F: std::sync::OnceLock<FontRef<'static>> = std::sync::OnceLock::new();
    F.get_or_init(|| FontRef::try_from_slice(LABEL_TTF).expect("label font"))
}

fn nums(parts: &[&str]) -> Vec<f32> {
    parts.iter().filter_map(|p| p.trim_end_matches(',').parse::<f32>().ok()).collect()
}

fn pairs(n: &[f32]) -> Vec<(f32, f32)> {
    (0..n.len() / 2).map(|i| (n[2 * i], n[2 * i + 1])).collect()
}

fn label_of(ln: &str) -> String {
    if let (Some(a), Some(b)) = (ln.find('"'), ln.rfind('"')) {
        if b > a {
            return ln[a + 1..b].to_string();
        }
    }
    // No quotes: take everything after "text x y ".
    ln.split_whitespace().skip(3).collect::<Vec<_>>().join(" ")
}

impl Diagram {
    pub fn parse(lines: &[String]) -> Self {
        let (mut cw, mut ch) = (DEF_CW, DEF_CH);
        let mut cmds = Vec::new();
        for raw in lines {
            let ln = raw.trim();
            if ln.is_empty() || ln.starts_with('#') || ln.starts_with("```") {
                continue;
            }
            let parts: Vec<&str> = ln.split_whitespace().collect();
            let cmd = parts[0].to_ascii_lowercase();
            let a = &parts[1..];
            let n = nums(a);
            match cmd.as_str() {
                "canvas" if n.len() >= 2 => {
                    cw = n[0].max(1.0);
                    ch = n[1].max(1.0);
                }
                "color" | "colour" if !a.is_empty() => {
                    if let Some(c) = color_of(a[0]) {
                        cmds.push(Cmd::Color(c));
                    }
                }
                "width" | "stroke" if !n.is_empty() => cmds.push(Cmd::Width(n[0].max(0.5))),
                "textsize" | "fontsize" if !n.is_empty() => cmds.push(Cmd::TextSize(n[0].max(0.0))),
                "dash" | "dashed" if !n.is_empty() => cmds.push(Cmd::Dash(n[0].max(0.0))),
                "solid" => cmds.push(Cmd::Dash(0.0)),
                "line" if n.len() >= 4 => cmds.push(Cmd::Line(n[0], n[1], n[2], n[3])),
                "arrow" if n.len() >= 4 => cmds.push(Cmd::Arrow(n[0], n[1], n[2], n[3])),
                "poly" | "polyline" if n.len() >= 4 => cmds.push(Cmd::Poly(pairs(&n), false)),
                "polygon" if n.len() >= 6 => cmds.push(Cmd::Poly(pairs(&n), true)),
                "fillpoly" | "fill" if n.len() >= 6 => cmds.push(Cmd::FillPoly(pairs(&n))),
                "fillcurve" | "blob" | "smoothfill" if n.len() >= 6 => {
                    cmds.push(Cmd::FillCurve(pairs(&n)))
                }
                "curve" | "bezier" if n.len() >= 6 => cmds.push(Cmd::Curve(pairs(&n))),
                "circle" if n.len() >= 3 => cmds.push(Cmd::Circle(n[0], n[1], n[2])),
                "disc" | "fillcircle" | "dot_big" if n.len() >= 3 => {
                    cmds.push(Cmd::Disc(n[0], n[1], n[2]))
                }
                "ellipse" | "oval" if n.len() >= 4 => {
                    cmds.push(Cmd::Ellipse(n[0], n[1], n[2], n[3]))
                }
                "fillellipse" | "filloval" | "ellipsefill" if n.len() >= 4 => {
                    cmds.push(Cmd::FillEllipse(n[0], n[1], n[2], n[3]))
                }
                "rect" if n.len() >= 4 => cmds.push(Cmd::Rect(n[0], n[1], n[2], n[3])),
                "box" | "fillrect" if n.len() >= 4 => cmds.push(Cmd::Box(n[0], n[1], n[2], n[3])),
                "rrect" | "roundrect" if n.len() >= 5 => {
                    cmds.push(Cmd::RRect(n[0], n[1], n[2], n[3], n[4]))
                }
                "arc" if n.len() >= 5 => cmds.push(Cmd::Arc(n[0], n[1], n[2], n[3], n[4])),
                "wedge" | "slice" | "pie" if n.len() >= 5 => {
                    cmds.push(Cmd::Wedge(n[0], n[1], n[2], n[3], n[4]))
                }
                "dot" | "point" if n.len() >= 2 => cmds.push(Cmd::Dot(n[0], n[1])),
                "text" | "label" if n.len() >= 2 => cmds.push(Cmd::Text(n[0], n[1], label_of(ln))),
                _ => {}
            }
        }
        Diagram { cw, ch, cmds }
    }

    /// Tight bounding box (x0, y0, x1, y1) over every drawable command, padded a
    /// little so strokes and edge labels aren't clipped. This is what we actually
    /// map onto the page — NOT the declared canvas — so any dead margin the model
    /// left around its figure (a common source of a big gap above the drawing) is
    /// cropped away. Falls back to the full canvas if nothing measurable exists.
    fn bounds(&self) -> (f32, f32, f32, f32) {
        self.bounds_at(AUTO_TEXT_LOGICAL)
    }

    /// `bounds`, but told how tall an automatically-sized label really is in logical
    /// units. `render` applies a floor of `AUTO_TEXT_FLOOR_PX` *pixels* to that size,
    /// so on a large canvas (small `sc`) the glyphs come out bigger than the nominal
    /// `AUTO_TEXT_LOGICAL` and would spill past a crop measured at the nominal size.
    fn bounds_at(&self, auto_tsize: f32) -> (f32, f32, f32, f32) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        // Logical label height. Mirrors render()'s automatic size; `textsize` overrides.
        let mut tsize = auto_tsize;
        let mut acc = |x: f32, y: f32| {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        };
        for c in &self.cmds {
            match c {
                Cmd::Line(a, b, c2, d) | Cmd::Arrow(a, b, c2, d) => {
                    acc(*a, *b);
                    acc(*c2, *d);
                }
                // A Catmull-Rom spline passes through each control point and may bow
                // a little past one between them; the 5% pad below absorbs that.
                Cmd::Poly(pts, _) | Cmd::FillPoly(pts) | Cmd::Curve(pts) | Cmd::FillCurve(pts) => {
                    for (x, y) in pts {
                        acc(*x, *y);
                    }
                }
                Cmd::Circle(cx, cy, r)
                | Cmd::Disc(cx, cy, r)
                | Cmd::Arc(cx, cy, r, _, _)
                | Cmd::Wedge(cx, cy, r, _, _) => {
                    acc(*cx - *r, *cy - *r);
                    acc(*cx + *r, *cy + *r);
                }
                Cmd::Ellipse(cx, cy, rx, ry) | Cmd::FillEllipse(cx, cy, rx, ry) => {
                    acc(*cx - *rx, *cy - *ry);
                    acc(*cx + *rx, *cy + *ry);
                }
                Cmd::Rect(x, y, ww, hh) | Cmd::Box(x, y, ww, hh) | Cmd::RRect(x, y, ww, hh, _) => {
                    acc(*x, *y);
                    acc(*x + *ww, *y + *hh);
                }
                Cmd::Dot(x, y) => acc(*x, *y),
                // A label is centred on its point and spreads sideways, often much
                // further than any shape. Measured only as a point, a long name near
                // the edge (`Superior Vena Cava`) got shaved off by the crop. Measure
                // the real string at a reference size and scale — glyph advances are
                // linear in size, so this needs no knowledge of the final `sc`.
                Cmd::Text(x, y, s) => {
                    let half_w = text_w(s, TEXT_REF_PX) as f32 * tsize / (2.0 * TEXT_REF_PX);
                    let half_h = tsize * 0.6;
                    acc(*x - half_w, *y - half_h);
                    acc(*x + half_w, *y + half_h);
                }
                // `textsize 0` restores the automatic size, exactly as in render().
                Cmd::TextSize(n) => tsize = if *n > 0.0 { *n } else { auto_tsize },
                Cmd::Color(_) | Cmd::Width(_) | Cmd::Dash(_) => {}
            }
        }
        if x1 <= x0 || y1 <= y0 {
            return (0.0, 0.0, self.cw, self.ch);
        }
        // Pad ~5% of the larger side so a stroke or centered label sitting on an
        // edge keeps a little breathing room and isn't shaved off.
        let pad = (x1 - x0).max(y1 - y0) * 0.05;
        (x0 - pad, y0 - pad, x1 + pad, y1 + pad)
    }

    /// Height/width ratio of the drawn content (used to size the tile so the box
    /// hugs the figure — not the declared canvas).
    pub fn aspect(&self) -> f32 {
        let (x0, y0, x1, y1) = self.bounds();
        (y1 - y0) / (x1 - x0)
    }

    /// True if it carries nothing drawable (so the caller can skip an empty tile).
    /// State-setting commands alone (colour, width, dash, text size) draw nothing.
    pub fn is_empty(&self) -> bool {
        self.cmds.iter().all(|c| {
            matches!(c, Cmd::Color(_) | Cmd::Width(_) | Cmd::Dash(_) | Cmd::TextSize(_))
                // An empty label paints nothing, so a figure of nothing but empty
                // labels is an empty figure — not a blank full-canvas tile.
                || matches!(c, Cmd::Text(_, _, s) if s.is_empty())
        })
    }

    /// Render into the page box (x0, y0, w, h). The drawn content (not the raw
    /// canvas) is uniform-scaled to fit and centered, so circles stay round and
    /// no dead canvas margin bloats the figure.
    pub fn render(&self, surf: &mut Surface, _prose: &FontRef, x0: i32, y0: i32, w: i32, h: i32) {
        let t = theme::theme();
        let fit = |(bx0, by0, bx1, by1): (f32, f32, f32, f32)| {
            (w as f32 / (bx1 - bx0)).min(h as f32 / (by1 - by0))
        };
        let mut b = self.bounds();
        let mut sc = fit(b);
        // The automatic label size never goes below AUTO_TEXT_FLOOR_PX pixels. On a
        // large canvas that floor makes labels physically taller than the nominal
        // AUTO_TEXT_LOGICAL units `bounds` assumed, and an edge label would spill out
        // of the crop. Re-measure once at the height the glyphs will actually have.
        // The floor only ever enlarges text, so a single pass settles it.
        if sc > 0.0 && sc < AUTO_TEXT_FLOOR_PX / AUTO_TEXT_LOGICAL {
            b = self.bounds_at(AUTO_TEXT_FLOOR_PX / sc);
            sc = fit(b);
        }
        let (bx0, by0, bx1, by1) = b;
        let (bw, bh) = (bx1 - bx0, by1 - by0);
        // Center the scaled content within the box (one axis has slack).
        let ox = x0 as f32 + (w as f32 - bw * sc) / 2.0;
        let oy = y0 as f32 + (h as f32 - bh * sc) / 2.0;
        let px = |lx: f32| (ox + (lx - bx0) * sc).round() as i32;
        let py = |ly: f32| (oy + (ly - by0) * sc).round() as i32;
        let rs = |r: f32| (r * sc).round().max(1.0) as i32;
        let mut color = BLACK;
        let mut wid = (2.5 * sc).round().max(2.0) as i32;
        // 0 = solid. Set by `dash N`, in scaled pixels.
        let mut dash = 0i32;
        // 0 = automatic. Set by `textsize N`, in scaled pixels.
        let mut text_px = 0f32;
        // Labels are collected here and painted after every shape, so a line the
        // model happened to emit *after* its label can never bury it. Text sets no
        // state, so deferring it changes nothing but the z-order.
        let mut labels: Vec<(i32, i32, f32, &str, u16)> = Vec::new();
        for cmd in &self.cmds {
            let col = if t.colors_on { color } else { t.text };
            // Strokes, outlines and labels have no area to dither over, so a colour
            // too pale for the panel to hold in a line is walked down its own ramp
            // until it reads. Fills below keep the colour exactly as asked.
            let sc_col = stroke_ink(col);
            match cmd {
                Cmd::Color(c) => color = *c,
                Cmd::Width(x) => wid = (x * sc).round().max(1.0) as i32,
                Cmd::TextSize(x) => text_px = x * sc,
                Cmd::Dash(x) => dash = (x * sc).round().max(0.0) as i32,
                Cmd::Line(a, b, c, d) => {
                    stroke_line(surf, px(*a), py(*b), px(*c), py(*d), wid, sc_col, dash)
                }
                Cmd::Arrow(a, b, c, d) => {
                    let (x1, y1, x2, y2) = (px(*a), py(*b), px(*c), py(*d));
                    stroke_line(surf, x1, y1, x2, y2, wid, sc_col, dash);
                    arrowhead(surf, x1, y1, x2, y2, wid, sc_col, sc);
                }
                Cmd::Poly(pts, closed) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    draw_poly(surf, &sp, *closed, wid, sc_col, dash);
                }
                Cmd::FillPoly(pts) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    fill_poly(surf, &sp, col);
                }
                Cmd::FillCurve(pts) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    fill_smooth(surf, &sp, col);
                }
                Cmd::Curve(pts) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    draw_curve(surf, &sp, wid, sc_col);
                }
                Cmd::Circle(cx, cy, r) => draw_ellipse(surf, px(*cx), py(*cy), rs(*r), rs(*r), wid, sc_col),
                Cmd::Disc(cx, cy, r) => surf.stamp(px(*cx), py(*cy), rs(*r), col),
                Cmd::Ellipse(cx, cy, rx, ry) => draw_ellipse(surf, px(*cx), py(*cy), rs(*rx), rs(*ry), wid, sc_col),
                // A fill: keeps its colour, like disc/box/fillpoly/wedge.
                Cmd::FillEllipse(cx, cy, rx, ry) => {
                    fill_ellipse(surf, px(*cx), py(*cy), rs(*rx), rs(*ry), col)
                }
                Cmd::Rect(x, y, ww, hh) => {
                    draw_rect(surf, px(*x), py(*y), rs(*ww), rs(*hh), wid, sc_col, dash)
                }
                Cmd::Box(x, y, ww, hh) => surf.fill_rect(
                    px(*x).max(0) as usize,
                    py(*y).max(0) as usize,
                    rs(*ww).max(0) as usize,
                    rs(*hh).max(0) as usize,
                    col,
                ),
                Cmd::RRect(x, y, ww, hh, r) => {
                    draw_rrect(surf, px(*x), py(*y), rs(*ww), rs(*hh), rs(*r), wid, sc_col)
                }
                Cmd::Arc(cx, cy, r, a0, a1) => draw_arc(surf, px(*cx), py(*cy), rs(*r), *a0, *a1, wid, sc_col),
                Cmd::Wedge(cx, cy, r, a0, a1) => {
                    fill_wedge(surf, px(*cx), py(*cy), rs(*r), *a0, *a1, col)
                }
                // A dot is a filled disc, just a small one. It keeps its colour for
                // the same reason `disc` does: the two are routinely used as the
                // swatch in a legend, and recolouring one would leave it disagreeing
                // with the wedge or bar it stands for.
                Cmd::Dot(x, y) => surf.stamp(px(*x), py(*y), (wid + 1).max(3), col),
                Cmd::Text(x, y, s) => {
                    let size = if text_px > 0.0 {
                        text_px.max(11.0)
                    } else {
                        (AUTO_TEXT_LOGICAL * sc).max(AUTO_TEXT_FLOOR_PX)
                    };
                    labels.push((px(*x), py(*y), size, s, sc_col));
                }
            }
        }
        // Labels last, each ringed by a contrasting halo: together these mean a
        // label survives both a line drawn after it and a line drawn through it.
        for (x, y, size, s, col) in labels {
            draw_text_halo(surf, x, y, size, s, col);
        }
    }
}

/// A data table (from a ```table fenced block). Each input line is one row of
/// `|`-separated cells; the first row is the header. Cells keep their full text
/// — nothing is shrunk to fit. At layout time the text is WRAPPED to the column
/// width at a fixed legible size and rows GROW to hold however many lines that
/// takes, so a cell with a paragraph stays just as readable as a one-word cell.
pub struct Table {
    rows: Vec<Vec<String>>,
    ncols: usize,
}

/// Strip inline Markdown that would otherwise show as literal characters in a
/// cell (`**bold**`, `` `code` ``, `[text](url)` → `text`).
fn strip_md(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        // [text](url) -> text
        if chars[i] == '[' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == ']') {
                let close = i + 1 + rel;
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(prel) = chars[close + 2..].iter().position(|&c| c == ')') {
                        out.extend(&chars[i + 1..close]);
                        i = close + 2 + prel + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .replace('*', "")
        .trim()
        .to_string()
}

impl Table {
    pub fn parse(lines: &[String]) -> Self {
        let mut rows: Vec<Vec<String>> = Vec::new();
        for raw in lines {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let cells: Vec<String> = line
                .trim_matches('|')
                .split('|')
                .map(|c| strip_md(c.trim()))
                .collect();
            // Drop a Markdown separator row like |---|:--:|.
            if cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
            {
                continue;
            }
            rows.push(cells);
        }
        let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        Table { rows, ncols }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() || self.ncols == 0
    }

    /// Lay the table out for an available width at a fixed legible font size:
    /// choose column widths, wrap every cell, and size each row to its tallest
    /// cell. The result carries its own final width/height (never shrinks text).
    pub fn layout(&self, avail_w: i32, fs: f32) -> TableLayout {
        let ncols = self.ncols.max(1);
        let pad = (fs * 0.55) as i32;
        // Ideal (single-line) width per column, capped so one long column can't
        // hog the width — capped columns wrap instead.
        let mut ideal = vec![(fs * 2.0) as i32; ncols];
        // A column can never be narrower than its longest UNBREAKABLE word:
        // `wrap_text` will not split one, so the word would be centre-drawn straight
        // across the cell border ("Suspension", "Strombolian").
        let mut floor = vec![(fs * 3.0) as i32; ncols];
        for r in &self.rows {
            for (i, c) in r.iter().enumerate() {
                ideal[i] = ideal[i].max(text_w(c, fs) + 2 * pad);
                floor[i] = floor[i].max(longest_word_w(c, fs) + 2 * pad);
            }
        }
        let cap = (avail_w as f32 * 0.48) as i32;
        for (i, w) in ideal.iter_mut().enumerate() {
            *w = (*w).min(cap).max(floor[i]);
        }
        let total: i32 = ideal.iter().sum();
        // If the natural table fits, use it (compact). Otherwise scale columns
        // to the available width (cells then wrap into the narrower columns).
        let cols: Vec<i32> = if total <= avail_w {
            ideal
        } else {
            let scale = avail_w as f32 / total as f32;
            let mut c: Vec<i32> = ideal
                .iter()
                .enumerate()
                .map(|(i, w)| ((*w as f32 * scale) as i32).max(floor[i]))
                .collect();
            // Hand any slack to the widest column (the prose one), never to a column
            // already pinned at its word floor.
            let s: i32 = c.iter().sum();
            if s < avail_w {
                if let Some(widest) = (0..ncols).max_by_key(|&i| c[i]) {
                    c[widest] += avail_w - s;
                }
            }
            c
        };
        let table_w: i32 = cols.iter().sum();
        let line_h = (fs * 1.34) as i32;
        let vpad = (fs * 0.5) as i32;
        let mut wrapped: Vec<Vec<Vec<String>>> = Vec::new();
        let mut rowh: Vec<i32> = Vec::new();
        for r in &self.rows {
            let mut cells = Vec::with_capacity(ncols);
            let mut maxlines = 1;
            for i in 0..ncols {
                let s = r.get(i).map(String::as_str).unwrap_or("");
                let inner = (cols[i] - 2 * pad).max(10);
                let lines = wrap_text(s, fs, inner);
                maxlines = maxlines.max(lines.len());
                cells.push(lines);
            }
            wrapped.push(cells);
            rowh.push(maxlines as i32 * line_h + 2 * vpad);
        }
        let h: i32 = rowh.iter().sum();
        TableLayout { cols, rows: wrapped, rowh, w: table_w, h, fs, line_h }
    }
}

/// A table laid out to concrete geometry — column widths, per-cell wrapped
/// lines, and row heights — ready to draw. Produced by [`Table::layout`].
pub struct TableLayout {
    cols: Vec<i32>,
    rows: Vec<Vec<Vec<String>>>,
    rowh: Vec<i32>,
    pub w: i32,
    pub h: i32,
    fs: f32,
    line_h: i32,
}

impl TableLayout {
    pub fn render(&self, surf: &mut Surface, x0: i32, y0: i32) {
        if self.rows.is_empty() {
            return;
        }
        let t = theme::theme();
        let grid = if t.colors_on { rgb565(120, 120, 120) } else { t.text };
        // Shaded header row (colors on).
        if t.colors_on {
            surf.fill_rect(
                x0.max(0) as usize,
                y0.max(0) as usize,
                self.w.max(0) as usize,
                self.rowh[0].max(0) as usize,
                rgb565(226, 231, 240),
            );
        }
        // Horizontal rules.
        let mut ly = y0;
        surf.brush_line(x0, ly, x0 + self.w, ly, 2, grid);
        for &rh in &self.rowh {
            ly += rh;
            surf.brush_line(x0, ly, x0 + self.w, ly, 2, grid);
        }
        // Vertical rules.
        let mut lx = x0;
        surf.brush_line(lx, y0, lx, y0 + self.h, 2, grid);
        for &cw in &self.cols {
            lx += cw;
            surf.brush_line(lx, y0, lx, y0 + self.h, 2, grid);
        }
        // Cell text: solid, emboldened (dark on e-ink), wrapped lines centered.
        let mut ry = y0;
        for (ri, row) in self.rows.iter().enumerate() {
            let rh = self.rowh[ri];
            let mut cx = x0;
            for (ci, lines) in row.iter().enumerate() {
                let cw = self.cols[ci];
                let block = lines.len() as i32 * self.line_h;
                let mut ty = ry + (rh - block) / 2 + self.line_h / 2;
                for ln in lines {
                    if !ln.is_empty() {
                        draw_text_ex(surf, cx + cw / 2, ty, self.fs, ln, t.text, true);
                    }
                    ty += self.line_h;
                }
                cx += cw;
            }
            ry += rh;
        }
    }
}

/// Label height in logical canvas units when the model gives no `textsize`.
/// Matches the `AUTO_TEXT_LOGICAL * sc` automatic size in `Figure::render`.
const AUTO_TEXT_LOGICAL: f32 = 13.0;

/// An automatic label never renders smaller than this many pixels, however far the
/// figure is scaled down — below it the handwriting face stops being readable.
const AUTO_TEXT_FLOOR_PX: f32 = 18.0;

/// Size at which `bounds` measures a label before scaling the result. Big enough
/// that hinting noise is negligible; the advance itself is linear in the size.
const TEXT_REF_PX: f32 = 32.0;

/// Pixel width of a string in the label font at size `fs` (for wrapping).
fn text_w(s: &str, fs: f32) -> i32 {
    script::rasterize_line(label_font(), s, fs).width as i32
}

/// Width of the widest single word in `s` — the narrowest a column can be before
/// `wrap_text` is forced to overflow, since it never splits a word.
fn longest_word_w(s: &str, fs: f32) -> i32 {
    s.split_whitespace().map(|w| text_w(w, fs)).max().unwrap_or(0)
}

/// Greedy word-wrap `s` to `maxw` pixels; a single over-long word gets its own
/// (slightly overflowing) line rather than being dropped.
fn wrap_text(s: &str, fs: f32, maxw: i32) -> Vec<String> {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for w in words {
        let cand = if cur.is_empty() {
            w.to_string()
        } else {
            format!("{cur} {w}")
        };
        if cur.is_empty() || text_w(&cand, fs) <= maxw {
            cur = cand;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = w.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// One stroked segment. `dash` = 0 draws it solid; otherwise the segment is cut
/// into `dash`-long marks with equal gaps (a dashed rule, hidden edge, gridline…).
fn stroke_line(surf: &mut Surface, x0: i32, y0: i32, x1: i32, y1: i32, wid: i32, col: u16, dash: i32) {
    if dash <= 1 {
        surf.brush_line(x0, y0, x1, y1, wid, col);
        return;
    }
    let len = (((x1 - x0) as f32).hypot((y1 - y0) as f32)).max(1.0);
    let step = dash as f32 / len; // fraction of the line per mark
    let mut t = 0.0f32;
    let mut on = true;
    let lerp = |a: i32, b: i32, t: f32| (a as f32 + (b - a) as f32 * t).round() as i32;
    while t < 1.0 {
        let e = (t + step).min(1.0);
        if on {
            surf.brush_line(lerp(x0, x1, t), lerp(y0, y1, t), lerp(x0, x1, e), lerp(y0, y1, e), wid, col);
        }
        on = !on;
        t = e;
    }
}

fn draw_poly(surf: &mut Surface, p: &[(i32, i32)], closed: bool, wid: i32, col: u16, dash: i32) {
    for i in 1..p.len() {
        stroke_line(surf, p[i - 1].0, p[i - 1].1, p[i].0, p[i].1, wid, col, dash);
    }
    if closed && p.len() > 2 {
        let (a, b) = (p[0], p[p.len() - 1]);
        stroke_line(surf, b.0, b.1, a.0, a.1, wid, col, dash);
    }
}

/// A filled pie slice: the centre plus a sampled arc, scanline-filled. The model
/// used to fake this with `fillpoly`, which drifted off the circle.
fn fill_wedge(surf: &mut Surface, cx: i32, cy: i32, r: i32, a0: f32, a1: f32, col: u16) {
    let steps = ((a1 - a0).abs() / 4.0).clamp(3.0, 180.0) as i32;
    let d2r = std::f32::consts::PI / 180.0;
    let mut pts = Vec::with_capacity(steps as usize + 2);
    pts.push((cx, cy));
    for i in 0..=steps {
        let a = (a0 + (a1 - a0) * i as f32 / steps as f32) * d2r;
        pts.push((cx + (r as f32 * a.cos()) as i32, cy + (r as f32 * a.sin()) as i32));
    }
    fill_poly(surf, &pts, col);
}

/// Rounded-rectangle outline: four straight sides plus four corner arcs.
fn draw_rrect(surf: &mut Surface, x: i32, y: i32, w: i32, h: i32, r: i32, wid: i32, col: u16) {
    let r = r.min(w / 2).min(h / 2).max(0);
    if r == 0 {
        draw_rect(surf, x, y, w, h, wid, col, 0);
        return;
    }
    let (x1, y1) = (x + w, y + h);
    surf.brush_line(x + r, y, x1 - r, y, wid, col); // top
    surf.brush_line(x + r, y1, x1 - r, y1, wid, col); // bottom
    surf.brush_line(x, y + r, x, y1 - r, wid, col); // left
    surf.brush_line(x1, y + r, x1, y1 - r, wid, col); // right
    draw_arc(surf, x + r, y + r, r, 180.0, 270.0, wid, col);
    draw_arc(surf, x1 - r, y + r, r, 270.0, 360.0, wid, col);
    draw_arc(surf, x1 - r, y1 - r, r, 0.0, 90.0, wid, col);
    draw_arc(surf, x + r, y1 - r, r, 90.0, 180.0, wid, col);
}

/// Scanline-fill a polygon (even-odd rule). Clamped to the surface.
fn fill_poly(surf: &mut Surface, p: &[(i32, i32)], col: u16) {
    if p.len() < 3 {
        return;
    }
    let (mut ymin, mut ymax) = (i32::MAX, i32::MIN);
    for &(_, y) in p {
        ymin = ymin.min(y);
        ymax = ymax.max(y);
    }
    ymin = ymin.max(0);
    ymax = ymax.min(surf.h as i32 - 1);
    let n = p.len();
    let mut xs: Vec<i32> = Vec::new();
    for y in ymin..=ymax {
        xs.clear();
        for i in 0..n {
            let (x1, y1) = p[i];
            let (x2, y2) = p[(i + 1) % n];
            if (y1 <= y && y2 > y) || (y2 <= y && y1 > y) {
                let x = x1 as f32 + (y - y1) as f32 * (x2 - x1) as f32 / (y2 - y1) as f32;
                xs.push(x.round() as i32);
            }
        }
        xs.sort_unstable();
        let mut i = 0;
        while i + 1 < xs.len() {
            for x in xs[i]..=xs[i + 1] {
                surf.put_px(x, y, col);
            }
            i += 2;
        }
    }
}

fn draw_curve(surf: &mut Surface, p: &[(i32, i32)], wid: i32, col: u16) {
    let n = 44;
    let mut prev = (p[0].0 as f32, p[0].1 as f32);
    let f = |c: (i32, i32)| (c.0 as f32, c.1 as f32);
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let pt = if p.len() >= 4 {
            bezier3(f(p[0]), f(p[1]), f(p[2]), f(p[3]), t)
        } else {
            bezier2(f(p[0]), f(p[1]), f(p[2]), t)
        };
        surf.brush_line(prev.0 as i32, prev.1 as i32, pt.0 as i32, pt.1 as i32, wid, col);
        prev = pt;
    }
}

fn bezier2(a: (f32, f32), b: (f32, f32), c: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    (
        u * u * a.0 + 2.0 * u * t * b.0 + t * t * c.0,
        u * u * a.1 + 2.0 * u * t * b.1 + t * t * c.1,
    )
}

fn bezier3(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let (u2, t2) = (u * u, t * t);
    (
        u2 * u * a.0 + 3.0 * u2 * t * b.0 + 3.0 * u * t2 * c.0 + t2 * t * d.0,
        u2 * u * a.1 + 3.0 * u2 * t * b.1 + 3.0 * u * t2 * c.1 + t2 * t * d.1,
    )
}

/// A solid shape whose outline is a SMOOTH closed curve through the given points.
///
/// `fillpoly` joins its points with straight lines, which is right for a roof, a
/// crystal or a faceted highlight, and wrong for anything organic. Without this a
/// leaf, an apple or a cloud had to be approximated by overlapping circles, and
/// the seams showed. Here a closed Catmull-Rom spline is sampled into a dense
/// polygon and handed to `fill_poly`, so the silhouette curves.
///
/// The spline passes exactly through every control point, which is what makes it
/// predictable for a model emitting coordinates.
fn fill_smooth(surf: &mut Surface, p: &[(i32, i32)], col: u16) {
    if p.len() < 3 {
        fill_poly(surf, p, col);
        return;
    }
    let dense = smooth_closed_path(p);
    fill_poly(surf, &dense, col);
}

/// Sample a closed **centripetal** Catmull-Rom spline through `p`.
///
/// The uniform form of this spline (the textbook `tension 0.5` basis) overshoots
/// badly when its control points are unevenly spaced — which is precisely what a
/// hand-specified outline looks like. A coffee cup came back with pointed petal
/// lobes bulging out of its rim. Centripetal parameterisation (alpha = 0.5) is
/// provably free of cusps and self-intersections and hugs the control polygon, so
/// the curve goes where the coordinates say it should.
fn smooth_closed_path(p: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let n = p.len();
    let at = |i: usize| -> (f32, f32) {
        let q = p[i % n];
        (q.0 as f32, q.1 as f32)
    };
    let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
    for &(x, y) in p {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    let span = (hi.0 - lo.0).max(hi.1 - lo.1).max(1);
    let steps = ((span as f32 / n as f32) * 0.5).clamp(6.0, 24.0) as usize;

    // Knot spacing t_{i+1} = t_i + |P_{i+1} - P_i|^0.5 is what makes it centripetal.
    let knot = |a: (f32, f32), b: (f32, f32)| -> f32 {
        (b.0 - a.0).hypot(b.1 - a.1).sqrt().max(1e-4)
    };
    let mut out: Vec<(i32, i32)> = Vec::with_capacity(n * steps);
    for i in 0..n {
        let (p0, p1, p2, p3) = (at(i + n - 1), at(i), at(i + 1), at(i + 2));
        let t0 = 0.0;
        let t1 = t0 + knot(p0, p1);
        let t2 = t1 + knot(p1, p2);
        let t3 = t2 + knot(p2, p3);
        for s in 0..steps {
            // Barry-Goldman pyramid: nested linear interpolations between knots.
            let t = t1 + (t2 - t1) * (s as f32 / steps as f32);
            let lerp = |a: (f32, f32), b: (f32, f32), ta: f32, tb: f32| -> (f32, f32) {
                let w = (tb - t) / (tb - ta);
                (a.0 * w + b.0 * (1.0 - w), a.1 * w + b.1 * (1.0 - w))
            };
            let a1 = lerp(p0, p1, t0, t1);
            let a2 = lerp(p1, p2, t1, t2);
            let a3 = lerp(p2, p3, t2, t3);
            let b1 = lerp(a1, a2, t0, t2);
            let b2 = lerp(a2, a3, t1, t3);
            let c = lerp(b1, b2, t1, t2);
            out.push((c.0.round() as i32, c.1.round() as i32));
        }
    }
    out
}

/// A solid ellipse, scanline by scanline from the ellipse equation (so it stays
/// smooth at any size, unlike a polygon approximation).
///
/// `disc` only fills a circle, so before this existed a drawing that wanted the
/// commonest shape in illustration — a soft cast shadow under an object, an eye, a
/// leaf, a glint — had to fall back to `ellipse`, which is an OUTLINE. Banana
/// shadows came out as gray rings hanging in the air.
fn fill_ellipse(surf: &mut Surface, cx: i32, cy: i32, rx: i32, ry: i32, col: u16) {
    if rx <= 0 || ry <= 0 {
        return;
    }
    for dy in -ry..=ry {
        let t = dy as f32 / ry as f32;
        let half = (rx as f32 * (1.0 - t * t).max(0.0).sqrt()).round() as i32;
        let y = cy + dy;
        for x in (cx - half)..=(cx + half) {
            surf.put_px(x, y, col);
        }
    }
}

fn draw_ellipse(surf: &mut Surface, cx: i32, cy: i32, rx: i32, ry: i32, wid: i32, col: u16) {
    let steps = (rx.max(ry) as f32 * 0.6).clamp(16.0, 96.0) as i32;
    let mut prev = (cx + rx, cy);
    for i in 1..=steps {
        let a = std::f32::consts::TAU * i as f32 / steps as f32;
        let p = (cx + (rx as f32 * a.cos()) as i32, cy + (ry as f32 * a.sin()) as i32);
        surf.brush_line(prev.0, prev.1, p.0, p.1, wid, col);
        prev = p;
    }
}

fn draw_arc(surf: &mut Surface, cx: i32, cy: i32, r: i32, a0: f32, a1: f32, wid: i32, col: u16) {
    let steps = ((a1 - a0).abs() / 6.0).clamp(4.0, 96.0) as i32;
    let d2r = std::f32::consts::PI / 180.0;
    let mut prev = (cx + (r as f32 * (a0 * d2r).cos()) as i32, cy + (r as f32 * (a0 * d2r).sin()) as i32);
    for i in 1..=steps {
        let a = (a0 + (a1 - a0) * i as f32 / steps as f32) * d2r;
        let p = (cx + (r as f32 * a.cos()) as i32, cy + (r as f32 * a.sin()) as i32);
        surf.brush_line(prev.0, prev.1, p.0, p.1, wid, col);
        prev = p;
    }
}

fn draw_rect(surf: &mut Surface, x: i32, y: i32, w: i32, h: i32, wid: i32, col: u16, dash: i32) {
    stroke_line(surf, x, y, x + w, y, wid, col, dash);
    stroke_line(surf, x + w, y, x + w, y + h, wid, col, dash);
    stroke_line(surf, x + w, y + h, x, y + h, wid, col, dash);
    stroke_line(surf, x, y + h, x, y, wid, col, dash);
}

/// A SOLID triangular head, sized from the stroke weight rather than a constant.
/// Two stroked lines (the old way) gave a spindly V on a hairline arrow and a
/// blob on a thick one; a filled triangle stays crisp and proportionate at any
/// width, so a slim connector reads slim and a heavy flow reads heavy.
fn arrowhead(surf: &mut Surface, x1: i32, y1: i32, x2: i32, y2: i32, wid: i32, col: u16, sc: f32) {
    let ang = ((y2 - y1) as f32).atan2((x2 - x1) as f32);
    let unit = sc.max(0.35);
    let len = (wid as f32 * 3.4).clamp(8.0 * unit, 30.0 * unit);
    let half = len * 0.40;
    let (bx, by) = (x2 as f32 - len * ang.cos(), y2 as f32 - len * ang.sin());
    let (nx, ny) = (-ang.sin(), ang.cos()); // unit normal to the shaft
    let tri = [
        (x2, y2),
        ((bx + nx * half) as i32, (by + ny * half) as i32),
        ((bx - nx * half) as i32, (by - ny * half) as i32),
    ];
    fill_poly(surf, &tri, col);
}

/// Perceptual lightness of an RGB565 colour, 0..255 — decides whether a label
/// needs a light or a dark halo behind it.
fn luma565(c: u16) -> u32 {
    let r = (((c >> 11) & 0x1F) as u32 * 255) / 31;
    let g = (((c >> 5) & 0x3F) as u32 * 255) / 63;
    let b = ((c & 0x1F) as u32 * 255) / 31;
    (r * 54 + g * 183 + b * 19) >> 8
}

/// A centred label ringed by a contrasting halo, so an edge, arrow or fill that
/// runs through it can never swallow the text. Across our test sweeps this was
/// the single most common defect (labels crossed by lines), and it is a renderer
/// problem — no amount of prompting reliably keeps a model's coordinates clear.
fn draw_text_halo(surf: &mut Surface, cx: i32, cy: i32, size: f32, s: &str, col: u16) {
    if s.is_empty() {
        return;
    }
    let line = script::rasterize_line(label_font(), s, size);
    let x = cx - line.width as i32 / 2;
    let y = cy - line.height as i32 / 2;
    // Dark text gets a white halo; light text (e.g. white on a filled node) a dark one.
    let halo = if luma565(col) < 140 { WHITE } else { BLACK };
    let k = ((size / 16.0).round() as i32).clamp(1, 2);
    // At k = 1 the diagonal offsets are dropped. A full 8-neighbour ring around a
    // small glyph dilates it into a smudge (the "ghosting" on dense node labels);
    // a 4-neighbour cross still lifts the text a whole pixel clear of any line
    // crossing it, which is all the halo is for.
    let diagonals = k > 1;
    for dy in -k..=k {
        for dx in -k..=k {
            if (dx, dy) == (0, 0) || (!diagonals && dx != 0 && dy != 0) {
                continue;
            }
            crate::typeset::blit(surf, &line, x + dx, y + dy, halo, false);
        }
    }
    crate::typeset::blit(surf, &line, x, y, col, false);
}

/// Draw a label centered on (cx, cy) in the legible label font.
pub(crate) fn draw_text(surf: &mut Surface, cx: i32, cy: i32, size: f32, s: &str, col: u16) {
    draw_text_ex(surf, cx, cy, size, s, col, false);
}

/// Centered label with an optional emboldened (darker) weight — used for table
/// cells so text stays solid and readable on the e-ink panel.
fn draw_text_ex(surf: &mut Surface, cx: i32, cy: i32, size: f32, s: &str, col: u16, bold: bool) {
    if s.is_empty() {
        return;
    }
    let line = script::rasterize_line(label_font(), s, size);
    let x = cx - line.width as i32 / 2;
    let y = cy - line.height as i32 / 2;
    crate::typeset::blit(surf, &line, x, y, col, bold);
}

/// Render a draw block to a color PNG on disk — off-device testing of the DSL
/// against real model output (`muse --draw-test in.draw out.png`).
pub fn render_png(lines: &[String], prose: &FontRef, w: usize, h: usize, path: &str) -> std::io::Result<()> {
    let mut buf = vec![0xFFu8; w * h * 4]; // white RGB32 (B,G,R,0xFF)
    let ptr = buf.as_mut_ptr();
    let mut surf = Surface::new(ptr, buf.len(), w, h, w * 4, PixFmt::Rgb32);
    let m = 24i32;
    Diagram::parse(lines).render(&mut surf, prose, m, m, w as i32 - 2 * m, h as i32 - 2 * m);
    let mut rgb = vec![0u8; w * h * 3];
    for i in 0..w * h {
        rgb[i * 3] = buf[i * 4 + 2]; // R
        rgb[i * 3 + 1] = buf[i * 4 + 1]; // G
        rgb[i * 3 + 2] = buf[i * 4]; // B
    }
    let f = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(&rgb))
        .map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Diagram {
        Diagram::parse(&src.lines().map(str::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn state_only_commands_draw_nothing() {
        // colour/width/dash/textsize set state; a tile of only these is empty.
        assert!(parse("color blue\nwidth 3\ndash 4\ntextsize 12").is_empty());
        assert!(!parse("color blue\ndot 5 5").is_empty());
    }

    #[test]
    fn new_primitives_parse_and_are_drawable() {
        for src in [
            "wedge 50 50 40 0 90",
            "rrect 10 10 80 40 6",
            "dash 5\nline 0 0 10 10",
            "solid\nrect 0 0 10 10",
        ] {
            assert!(!parse(src).is_empty(), "{src:?} should draw something");
        }
    }

    #[test]
    fn wedge_and_rrect_extend_the_bounds() {
        // A wedge is bounded like its circle; an rrect like its rectangle.
        let (x0, y0, x1, y1) = parse("wedge 50 50 40 0 90").bounds();
        assert!(x0 < 11.0 && y0 < 11.0 && x1 > 89.0 && y1 > 89.0, "{x0} {y0} {x1} {y1}");
        let (x0, y0, x1, y1) = parse("rrect 10 20 80 40 6").bounds();
        assert!(x0 < 11.0 && y0 < 21.0 && x1 > 89.0 && y1 > 59.0, "{x0} {y0} {x1} {y1}");
    }

    #[test]
    fn halo_contrasts_with_the_label() {
        // Dark text -> light halo; light text -> dark halo.
        assert!(luma565(BLACK) < 140, "black is dark");
        assert!(luma565(WHITE) >= 140, "white is light");
        let yellow = color_of("yellow").unwrap();
        let blue = color_of("blue").unwrap();
        assert!(luma565(yellow) >= 140, "yellow is light — it gets a dark halo");
        assert!(luma565(blue) < 140, "blue is dark — it gets a white halo");
    }

    #[test]
    fn natural_colours_stay_distinct_as_fills() {
        // These used to fold together — brown became orange, navy became blue,
        // maroon became rose — which cost every drawing its realism. A fill is an
        // area and can dither, so each must keep its own value.
        for (a, b) in [
            ("brown", "orange"),
            ("navy", "blue"),
            ("maroon", "red"),
            ("crimson", "red"),
            ("teal", "cyan"),
            ("gold", "yellow"),
            ("purple", "violet"),
            ("pink", "magenta"),
            ("forest", "green"),
            ("rose", "red"),
        ] {
            assert_ne!(color_of(a), color_of(b), "`{a}` must not collapse onto `{b}`");
        }
        // `red` is a true red, not the magenta-leaning rose used for body text.
        let (r, g, b) = unpack565(color_of("red").unwrap());
        assert!(r > 180 && g < 60 && b < 60, "red is #{r:02x}{g:02x}{b:02x}");
        // Aliases still resolve, hex still works, nonsense is still rejected.
        assert_eq!(color_of("grey"), color_of("gray"));
        assert_eq!(color_of("darkgreen"), color_of("forest"));
        assert_eq!(color_of("#ff0000"), Some(rgb565(255, 0, 0)));
        assert_eq!(color_of("chartreuse"), None);
    }

    #[test]
    fn every_named_ink_is_legible_once_it_becomes_a_stroke() {
        for (name, fill) in INKS {
            let s = stroke_ink(*fill);
            if *name == "white" {
                assert_eq!(s, *fill, "white must survive: it labels dark fills");
                continue;
            }
            let (r, g, b) = unpack565(s);
            assert!(
                panel::lightness(r, g, b) <= panel::STROKE_MAX_L,
                "`{name}` is still too pale as a stroke (L {})",
                panel::lightness(r, g, b),
            );
        }
    }

    #[test]
    fn stroke_ink_darkens_only_what_the_panel_cannot_hold() {
        // Dark, saturated inks pass straight through, hue intact.
        for name in ["blue", "red", "green", "navy", "maroon", "brown", "black"] {
            let c = color_of(name).unwrap();
            assert_eq!(stroke_ink(c), c, "`{name}` already reads as a line");
        }
        // Pale ones are walked down their OWN ramp, so the hue survives: a yellow
        // line goes dark gold, never pink.
        let (r, g, b) = unpack565(stroke_ink(color_of("yellow").unwrap()));
        assert!(r > b && g > b, "darkened yellow stays warm: #{r:02x}{g:02x}{b:02x}");
        let (r, g, b) = unpack565(stroke_ink(color_of("orange").unwrap()));
        assert!(r > g && g >= b, "darkened orange stays orange: #{r:02x}{g:02x}{b:02x}");
        // And the rule covers hex, which the guide now encourages for fills.
        let pale = hex565("#fff0a0").unwrap();
        let (r, g, b) = unpack565(stroke_ink(pale));
        assert!(panel::lightness(r, g, b) <= panel::STROKE_MAX_L);
    }

    /// `#rrggbb` for a named ink, so tests name colours by meaning rather than by a
    /// literal that goes stale the next time the palette is re-derived.
    fn hex_of(name: &str) -> String {
        let (r, g, b) = unpack565(color_of(name).unwrap());
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// Render a source block onto a white RGB32 buffer and hand back the pixels.
    fn render_buf(src: &str) -> Vec<u8> {
        let (w, h) = (160usize, 160usize);
        let mut buf = vec![0xFFu8; w * h * 4];
        let ptr = buf.as_mut_ptr();
        let mut surf = Surface::new(ptr, buf.len(), w, h, w * 4, PixFmt::Rgb32);
        parse(src).render(&mut surf, label_font(), 0, 0, w as i32, h as i32);
        buf
    }

    #[test]
    fn labels_are_painted_after_every_shape() {
        // The label is emitted BEFORE the fill that covers the whole canvas. Drawn
        // in order it would be buried; deferred to a final pass it survives. This
        // was the last remaining way a line could swallow a label.
        let buf = render_buf("canvas 100 100\ncolor black\ntext 50 50 \"HELLO\"\ncolor green\nbox 0 0 100 100");
        // Green fill is (B,G,R) = (0, ~255, 0); any pixel with red or blue is text/halo.
        let survived = buf.chunks(4).filter(|p| p[0] != 0 || p[2] != 0).count();
        assert!(survived > 20, "label was buried by a later fill ({survived} px)");
    }

    #[test]
    fn a_pale_stroke_is_darkened_but_a_pale_fill_is_not() {
        // A yellow *line* cannot dither, so it must not render as plain yellow.
        let yellow_line = render_buf("canvas 100 100\nwidth 3\ncolor yellow\nline 10 50 90 50");
        let raw_yellow = render_buf(&format!(
            "canvas 100 100\nwidth 3\ncolor {}\nsolid\nbox 0 0 0 0",
            hex_of("yellow")
        ));
        assert_ne!(yellow_line, raw_yellow);

        // Concretely: it is drawn in the darkened yellow, not in yellow itself.
        let dark = stroke_ink(color_of("yellow").unwrap());
        let (r, g, b) = unpack565(dark);
        let hex = format!("#{r:02x}{g:02x}{b:02x}");
        assert_eq!(
            yellow_line,
            render_buf(&format!("canvas 100 100\nwidth 3\ncolor {hex}\nline 10 50 90 50")),
            "a yellow stroke renders as its darkened self",
        );

        // A yellow *fill* keeps its colour exactly — an area is where dithering works.
        assert_eq!(
            render_buf("canvas 100 100\ncolor yellow\nbox 10 10 80 80"),
            render_buf(&format!("canvas 100 100\ncolor {}\nbox 10 10 80 80", hex_of("yellow"))),
            "a yellow fill must stay yellow",
        );
        assert_ne!(
            render_buf("canvas 100 100\ncolor yellow\nbox 10 10 80 80"),
            render_buf(&format!("canvas 100 100\ncolor {hex}\nbox 10 10 80 80")),
            "a fill must not be darkened",
        );
    }

    #[test]
    fn a_column_never_narrows_below_its_longest_unbreakable_word() {
        // A long one-word label in column 0 beside a wordy prose column. Squeezed to
        // a narrow page the scaler used to crush column 0 below the width of
        // "Strombolian", and wrap_text — which never splits a word — let it spill
        // across the cell border.
        let t = Table::parse(&[
            "| Type | Description |".to_string(),
            "| Strombolian | Frequent mild bursts of incandescent cinder, lava bombs \
             and glowing ash rising from a persistently open vent |"
                .to_string(),
            "| Suspension | A deck hung from cables strung between two tall towers, \
             carrying the load in tension along the main cable |"
                .to_string(),
        ]);
        let fs = 20.0;
        let pad = (fs * 0.55) as i32;
        for avail in [300, 460, 900, 1600] {
            let lay = t.layout(avail, fs);
            let inner0 = lay.cols[0] - 2 * pad;
            for word in ["Strombolian", "Suspension", "Type"] {
                assert!(
                    text_w(word, fs) <= inner0,
                    "at page width {avail} the first column ({}px inner) is too \
                     narrow for `{word}` ({}px) — it will cross the border",
                    inner0,
                    text_w(word, fs),
                );
            }
        }
    }

    #[test]
    fn a_smooth_outline_hugs_its_control_points_instead_of_ballooning() {
        // Unevenly spaced points — a cup rim: a couple of close points, then a long
        // run down the side. Uniform Catmull-Rom overshoots here and blows the
        // silhouette out into pointed petal lobes. Centripetal must stay close.
        let cup = [(40, 30), (52, 30), (60, 32), (66, 80), (34, 80), (28, 32)];
        let path = smooth_closed_path(&cup);
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for &(x, y) in &cup {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        let (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
        // Allow a small, honest bow outside the control hull — but nothing like the
        // 30%+ excursions the uniform spline produced.
        let (mx, my) = (w / 10, h / 10);
        for &(x, y) in &path {
            assert!(
                x >= lo.0 - mx && x <= hi.0 + mx && y >= lo.1 - my && y <= hi.1 + my,
                "point ({x},{y}) balloons outside the control hull \
                 [{}..{}]x[{}..{}]",
                lo.0, hi.0, lo.1, hi.1,
            );
        }
        // And it really does pass through the control points it was given.
        for c in cup {
            assert!(
                path.iter().any(|&q| (q.0 - c.0).abs() <= 1 && (q.1 - c.1).abs() <= 1),
                "the curve must pass through {c:?}",
            );
        }
    }

    #[test]
    fn fillcurve_bows_outward_where_fillpoly_cuts_the_corner() {
        // Four points on a circle. `fillpoly` connects them as a diamond; `fillcurve`
        // rounds them into a disc. So the midpoint of an edge — inside the circle but
        // OUTSIDE the diamond — is painted by one and not the other. That is the whole
        // difference between a faceted silhouette and an organic one.
        let pts = "20 50 50 20 80 50 50 80";
        let poly = render_buf(&format!("canvas 100 100\ncolor black\nfillpoly {pts}"));
        let curve = render_buf(&format!("canvas 100 100\ncolor black\nfillcurve {pts}"));
        assert_ne!(poly, curve, "a smooth fill must differ from a straight one");

        let painted = |b: &[u8]| b.chunks(4).filter(|p| p[0] < 40 && p[2] < 40).count();
        assert!(
            painted(&curve) > painted(&poly),
            "the curve bows outside the diamond, so it covers more: {} vs {}",
            painted(&curve),
            painted(&poly),
        );
        // It is a FILL: a pale colour is not darkened.
        assert_eq!(
            render_buf(&format!("canvas 100 100\ncolor yellow\nfillcurve {pts}")),
            render_buf(&format!("canvas 100 100\ncolor {}\nfillcurve {pts}", hex_of("yellow"))),
        );
        // Degenerate input falls back to a polygon rather than panicking.
        let _ = render_buf("canvas 100 100\nfillcurve 10 10 20 20");
    }

    #[test]
    fn fillellipse_is_solid_bounded_like_its_outline_and_keeps_its_colour() {
        // Solid, not an outline: the centre pixel must be painted.
        let buf = render_buf("canvas 100 100\ncolor black\nfillellipse 50 50 40 20");
        let (w, mid) = (160usize, 80usize);
        let c = (mid * w + mid) * 4;
        assert!(buf[c] < 40 && buf[c + 1] < 40 && buf[c + 2] < 40, "centre must be filled");
        // Wider than tall, as asked — and it is an ellipse, not a circle.
        let top = ((mid - 60) * w + mid) * 4;
        assert!(buf[top] > 200, "well above the ellipse stays white");

        // Bounded exactly like the outline form.
        assert_eq!(
            parse("fillellipse 50 40 30 20").bounds(),
            parse("ellipse 50 40 30 20").bounds(),
        );
        // It is a FILL, so a pale colour is not darkened.
        assert_eq!(
            render_buf("canvas 100 100\ncolor yellow\nfillellipse 50 50 40 20"),
            render_buf(&format!(
                "canvas 100 100\ncolor {}\nfillellipse 50 50 40 20",
                hex_of("yellow")
            )),
        );
    }

    #[test]
    fn a_big_canvas_still_reserves_room_for_a_floored_label() {
        // render() never draws an automatic label below AUTO_TEXT_FLOOR_PX pixels. On
        // a large canvas the scale is small, so those glyphs occupy far more logical
        // units than AUTO_TEXT_LOGICAL — measure at the nominal size and a long edge
        // label spills back out of the crop. bounds_at() is what render() re-measures
        // with, and it must reserve strictly more room as the label grows.
        let d = parse("canvas 1600 1200\ntext 40 60 \"Superior Vena Cava\"\ncircle 800 600 400");
        let (nx0, _, nx1, _) = d.bounds_at(AUTO_TEXT_LOGICAL);
        let (fx0, _, fx1, _) = d.bounds_at(AUTO_TEXT_LOGICAL * 3.0); // as if sc ≈ 0.33
        assert!(fx1 - fx0 > nx1 - nx0, "a floored label must claim more width");
        assert!(fx0 < nx0, "and it must extend further past the left edge");
        // bounds() is exactly bounds_at() at the nominal size.
        assert_eq!(d.bounds(), d.bounds_at(AUTO_TEXT_LOGICAL));
    }

    #[test]
    fn textsize_zero_restores_the_automatic_size_in_bounds_too() {
        // render() treats `textsize 0` as "back to automatic"; bounds() used to keep
        // the previous explicit size and over-reserve.
        let reset = parse("textsize 40\ntextsize 0\ntext 50 50 \"Vena Cava\"").bounds();
        let auto = parse("text 50 50 \"Vena Cava\"").bounds();
        assert_eq!(reset, auto, "`textsize 0` must measure at the automatic size");
    }

    #[test]
    fn a_figure_of_nothing_but_empty_labels_is_empty() {
        // Otherwise it renders as a blank tile the size of the whole declared canvas.
        assert!(parse("canvas 400 300\ncolor blue\ntext 50 50 \"\"").is_empty());
        assert!(!parse("canvas 400 300\ntext 50 50 \"hi\"").is_empty());
    }

    #[test]
    fn a_legend_swatch_keeps_the_colour_of_the_wedge_it_names() {
        // `dot` and `disc` are both filled circles and both get used as the swatch
        // beside a legend entry. If one were rerouted to rose it would disagree with
        // the orange wedge it labels — a wrong legend is worse than a faint one.
        let dot = render_buf("canvas 100 100\ncolor orange\ndot 50 50");
        let red = render_buf("canvas 100 100\ncolor red\ndot 50 50");
        assert_ne!(dot, red, "an orange dot must stay orange, like the wedge it names");
        let disc = render_buf("canvas 100 100\ncolor orange\ndisc 50 50 20");
        let disc_red = render_buf("canvas 100 100\ncolor red\ndisc 50 50 20");
        assert_ne!(disc, disc_red, "an orange disc must stay orange");
    }

    #[test]
    fn bounds_measure_a_label_by_its_width_not_as_a_point() {
        // `Superior Vena Cava` sitting near the edge used to be shaved off the crop.
        let (x0, _, x1, _) = parse("text 50 50 \"Superior Vena Cava\"").bounds();
        let (sx0, _, sx1, _) = parse("text 50 50 \"A\"").bounds();
        assert!(x1 - x0 > (sx1 - sx0) * 3.0, "long label must claim more width");
        // A label spans sideways, so its own box is far wider than it is tall.
        let (_, y0, _, y1) = parse("text 50 50 \"Superior Vena Cava\"").bounds();
        assert!(x1 - x0 > (y1 - y0) * 2.0, "a label is wider than it is tall");
        // `textsize` scales that claim.
        let (bx0, _, bx1, _) = parse("textsize 40\ntext 50 50 \"Superior Vena Cava\"").bounds();
        assert!(bx1 - bx0 > x1 - x0, "a bigger textsize claims more width");
    }
}
