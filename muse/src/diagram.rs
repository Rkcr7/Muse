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
//!   fillpoly x1 y1 ...    solid filled polygon
//!   curve x1 y1 cx cy x2 y2   quadratic bezier (or 4 points -> cubic)
//!   circle cx cy r        outline
//!   disc cx cy r          filled circle
//!   ellipse cx cy rx ry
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

use crate::script;
use crate::surface::{
    PixFmt, Surface, BLACK, BLUE, CYAN, FADED, GREEN, ORANGE, PURPLE, RED, VIOLET, WHITE, YELLOW,
};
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
    Curve(Vec<(f32, f32)>),      // 3 points = quadratic, 4 = cubic
    Circle(f32, f32, f32),
    Disc(f32, f32, f32),
    Ellipse(f32, f32, f32, f32),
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

pub(crate) fn color_of(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if n.starts_with('#') {
        return hex565(&n);
    }
    // Every name maps onto one of the ~10 colours the Paper Pro's Gallery 3 panel
    // can actually resolve. The display is CMY+white subtractive, so most nominal
    // hues soft-proof onto each other: measured against reMarkable's ICC profile,
    // cyan~teal collapse at dE 0.9, brown~sepia at 1.4, red~crimson at 5.5,
    // yellow~gold at 7.0, and navy~black at 8.9 (dE < 12 reads as "the same
    // colour"). Rather than hand the model a palette full of duplicates, the
    // aliases below fold onto colours that are pairwise >= dE 12 apart.
    // See the rmpp-color-profile note for the full measurements.
    Some(match n.as_str() {
        // --- the nine native colours: safe for strokes, text and fills ---
        "black" => BLACK,
        "white" => WHITE,
        "gray" | "grey" | "darkgray" | "darkgrey" | "lightgray" | "lightgrey" | "silver" => FADED,
        "blue" | "navy" | "darkblue" | "skyblue" | "lightblue" => BLUE,
        "cyan" | "teal" | "azure" => CYAN,
        "red" | "rose" | "crimson" | "maroon" => RED,
        "green" | "lime" => GREEN,
        "yellow" | "gold" | "amber" => YELLOW,
        "magenta" | "pink" => PURPLE,
        // --- extended: verified >= dE 12, but pale/light — best as FILLS ---
        "orange" | "brown" | "tan" | "beige" => ORANGE,
        "violet" | "purple" | "indigo" => VIOLET,
        "darkgreen" | "forest" => GREEN,
        _ => return None,
    })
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
                "curve" | "bezier" if n.len() >= 6 => cmds.push(Cmd::Curve(pairs(&n))),
                "circle" if n.len() >= 3 => cmds.push(Cmd::Circle(n[0], n[1], n[2])),
                "disc" | "fillcircle" | "dot_big" if n.len() >= 3 => {
                    cmds.push(Cmd::Disc(n[0], n[1], n[2]))
                }
                "ellipse" | "oval" if n.len() >= 4 => {
                    cmds.push(Cmd::Ellipse(n[0], n[1], n[2], n[3]))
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
                Cmd::Poly(pts, _) | Cmd::FillPoly(pts) | Cmd::Curve(pts) => {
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
                Cmd::Ellipse(cx, cy, rx, ry) => {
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
            // Strokes, outlines, dots and labels cannot dither, so a fill-only
            // colour is swapped for the nearest one the panel can hold in a line.
            let sc_col = stroke_safe(col);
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
                Cmd::Curve(pts) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    draw_curve(surf, &sp, wid, sc_col);
                }
                Cmd::Circle(cx, cy, r) => draw_ellipse(surf, px(*cx), py(*cy), rs(*r), rs(*r), wid, sc_col),
                Cmd::Disc(cx, cy, r) => surf.stamp(px(*cx), py(*cy), rs(*r), col),
                Cmd::Ellipse(cx, cy, rx, ry) => draw_ellipse(surf, px(*cx), py(*cy), rs(*rx), rs(*ry), wid, sc_col),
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
        for r in &self.rows {
            for (i, c) in r.iter().enumerate() {
                ideal[i] = ideal[i].max(text_w(c, fs) + 2 * pad);
            }
        }
        let cap = (avail_w as f32 * 0.48) as i32;
        for w in ideal.iter_mut() {
            *w = (*w).min(cap);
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
                .map(|w| ((*w as f32 * scale) as i32).max((fs * 3.0) as i32))
                .collect();
            let s: i32 = c.iter().sum();
            if let Some(last) = c.last_mut() {
                *last += avail_w - s;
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

/// Yellow and orange are FILL-ONLY on this panel. Gallery 3 reaches its colours by
/// dithering cyan/magenta/yellow ink over an AREA; a thin stroke or glyph cannot
/// dither, so it lands on the ink's own lightness — soft-proofed through
/// reMarkable's ICC profile, orange sits at L 81 and yellow at L 94, i.e. all but
/// invisible on white paper.
///
/// Nor can the panel offer a darker substitute: scanning the whole warm quadrant
/// through the profile, the most colourful warm it can render at usable contrast
/// is plain red (chroma 19) — darken further and the hue actually inverts to a
/// cool slate. So the best warm STROKE this display has is our rose, and that is
/// what a yellow or orange line, arc, outline or label becomes here. Fills keep
/// their colour: an area is exactly where the panel *can* dither, and a legend
/// swatch must go on agreeing with the wedge it names.
///
/// The guide tells the model this rule, but a prompt cannot enforce physics —
/// across a 50-figure sweep three drawings still outlined clouds and rings in
/// orange, and they vanished.
fn stroke_safe(c: u16) -> u16 {
    if c == YELLOW || c == ORANGE {
        RED // = ROSE
    } else {
        c
    }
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
        assert!(luma565(YELLOW) >= 140, "yellow is light — it gets a dark halo");
        assert!(luma565(BLUE) < 140, "blue is dark — it gets a white halo");
    }

    #[test]
    fn palette_folds_aliases_onto_resolvable_colours() {
        // Names the panel cannot separate must land on the same value.
        assert_eq!(color_of("teal"), color_of("cyan"));
        assert_eq!(color_of("gold"), color_of("yellow"));
        assert_eq!(color_of("crimson"), color_of("red"));
        assert_eq!(color_of("brown"), color_of("orange"));
        assert_eq!(color_of("purple"), color_of("violet"));
        // Hex still works, and nonsense is rejected.
        assert_eq!(color_of("#ff0000"), Some(rgb565(255, 0, 0)));
        assert_eq!(color_of("chartreuse"), None);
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
    fn fill_only_colours_fall_back_to_rose_on_a_stroke_but_not_a_fill() {
        assert_eq!(stroke_safe(YELLOW), RED);
        assert_eq!(stroke_safe(ORANGE), RED);
        assert_eq!(stroke_safe(BLUE), BLUE, "a stroke-safe colour is untouched");
        assert_eq!(stroke_safe(BLACK), BLACK);

        // A yellow *line* must render exactly as a rose line — it cannot dither.
        let geom = "canvas 100 100\nwidth 3\nline 10 50 90 50";
        assert_eq!(
            render_buf(&format!("{geom}\ncolor yellow\nline 10 50 90 50")),
            render_buf(&format!("{geom}\ncolor red\nline 10 50 90 50")),
            "a yellow stroke should fall back to rose",
        );
        // A yellow *fill* must keep its colour — an area is where dithering works.
        assert_ne!(
            render_buf("canvas 100 100\ncolor yellow\nbox 10 10 80 80"),
            render_buf("canvas 100 100\ncolor red\nbox 10 10 80 80"),
            "a yellow fill must stay yellow",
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
