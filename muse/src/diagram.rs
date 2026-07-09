//! A tiny vector-diagram language for replies. The model emits a ```draw fenced
//! block, one command per line, in a logical box (default 0..400 x 0..300); we
//! map it into a box on the page and render with the surface's brush/stamp/fill,
//! in color. Deliberately small and forgiving — unknown/short commands are
//! skipped, never a hard error.
//!
//! Commands:
//!   canvas W H            logical size (sets aspect; default 400x300)
//!   color NAME            black|blue|red|green|teal|violet|orange|gray|magenta
//!   width N               stroke width (logical)
//!   line x1 y1 x2 y2
//!   arrow x1 y1 x2 y2     line with an arrowhead at (x2,y2)
//!   poly x1 y1 x2 y2 ...  open polyline (great for single-line art)
//!   polygon x1 y1 ...     closed polygon
//!   curve x1 y1 cx cy x2 y2   quadratic bezier (or 4 points -> cubic)
//!   circle cx cy r        outline
//!   disc cx cy r          filled circle
//!   ellipse cx cy rx ry
//!   rect x y w h          outline
//!   box x y w h           filled rectangle
//!   arc cx cy r a0 a1     arc from angle a0 to a1 (degrees)
//!   dot x y
//!   text x y "label"

use crate::script;
use crate::surface::{PixFmt, Surface, BLACK, BLUE, CRIMSON, FADED, GREEN, INDIGO, ORANGE, PURPLE, RED, TEAL};
use crate::theme;
use ab_glyph::FontRef;

const DEF_CW: f32 = 400.0;
const DEF_CH: f32 = 300.0;

enum Cmd {
    Color(u16),
    Width(f32),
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
    Arc(f32, f32, f32, f32, f32), // cx, cy, r, a0, a1 (degrees)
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

fn color_of(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if n.starts_with('#') {
        return hex565(&n);
    }
    Some(match n.as_str() {
        "black" => BLACK,
        "white" => rgb565(255, 255, 255),
        "blue" => BLUE,
        "navy" | "darkblue" => rgb565(20, 40, 130),
        "skyblue" | "lightblue" => rgb565(120, 180, 235),
        "red" => RED,
        "crimson" | "maroon" => CRIMSON,
        "green" => GREEN,
        "darkgreen" | "forest" => rgb565(0, 110, 45),
        "lime" => rgb565(130, 210, 40),
        "teal" => rgb565(0, 150, 160),
        "cyan" => rgb565(0, 200, 210),
        "violet" | "purple" | "indigo" => INDIGO,
        "magenta" => PURPLE,
        "pink" => rgb565(255, 120, 175),
        "orange" | "amber" => ORANGE,
        "yellow" => rgb565(245, 205, 0),
        "gold" => rgb565(235, 175, 0),
        "brown" => rgb565(140, 80, 25),
        "tan" | "beige" => rgb565(210, 180, 140),
        "gray" | "grey" => FADED,
        "lightgray" | "lightgrey" | "silver" => rgb565(200, 200, 200),
        "darkgray" | "darkgrey" => rgb565(90, 90, 90),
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
                "arc" if n.len() >= 5 => cmds.push(Cmd::Arc(n[0], n[1], n[2], n[3], n[4])),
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
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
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
                Cmd::Circle(cx, cy, r) | Cmd::Disc(cx, cy, r) | Cmd::Arc(cx, cy, r, _, _) => {
                    acc(*cx - *r, *cy - *r);
                    acc(*cx + *r, *cy + *r);
                }
                Cmd::Ellipse(cx, cy, rx, ry) => {
                    acc(*cx - *rx, *cy - *ry);
                    acc(*cx + *rx, *cy + *ry);
                }
                Cmd::Rect(x, y, ww, hh) | Cmd::Box(x, y, ww, hh) => {
                    acc(*x, *y);
                    acc(*x + *ww, *y + *hh);
                }
                Cmd::Dot(x, y) | Cmd::Text(x, y, _) => acc(*x, *y),
                Cmd::Color(_) | Cmd::Width(_) => {}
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
    pub fn is_empty(&self) -> bool {
        self.cmds.iter().all(|c| matches!(c, Cmd::Color(_) | Cmd::Width(_)))
    }

    /// Render into the page box (x0, y0, w, h). The drawn content (not the raw
    /// canvas) is uniform-scaled to fit and centered, so circles stay round and
    /// no dead canvas margin bloats the figure.
    pub fn render(&self, surf: &mut Surface, _prose: &FontRef, x0: i32, y0: i32, w: i32, h: i32) {
        let t = theme::theme();
        let (bx0, by0, bx1, by1) = self.bounds();
        let (bw, bh) = (bx1 - bx0, by1 - by0);
        let sc = (w as f32 / bw).min(h as f32 / bh);
        // Center the scaled content within the box (one axis has slack).
        let ox = x0 as f32 + (w as f32 - bw * sc) / 2.0;
        let oy = y0 as f32 + (h as f32 - bh * sc) / 2.0;
        let px = |lx: f32| (ox + (lx - bx0) * sc).round() as i32;
        let py = |ly: f32| (oy + (ly - by0) * sc).round() as i32;
        let rs = |r: f32| (r * sc).round().max(1.0) as i32;
        let mut color = BLACK;
        let mut wid = (2.5 * sc).round().max(2.0) as i32;
        for cmd in &self.cmds {
            let col = if t.colors_on { color } else { t.text };
            match cmd {
                Cmd::Color(c) => color = *c,
                Cmd::Width(x) => wid = (x * sc).round().max(1.0) as i32,
                Cmd::Line(a, b, c, d) => surf.brush_line(px(*a), py(*b), px(*c), py(*d), wid, col),
                Cmd::Arrow(a, b, c, d) => {
                    let (x1, y1, x2, y2) = (px(*a), py(*b), px(*c), py(*d));
                    surf.brush_line(x1, y1, x2, y2, wid, col);
                    arrowhead(surf, x1, y1, x2, y2, wid, col, sc);
                }
                Cmd::Poly(pts, closed) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    draw_poly(surf, &sp, *closed, wid, col);
                }
                Cmd::FillPoly(pts) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    fill_poly(surf, &sp, col);
                }
                Cmd::Curve(pts) => {
                    let sp: Vec<(i32, i32)> = pts.iter().map(|(x, y)| (px(*x), py(*y))).collect();
                    draw_curve(surf, &sp, wid, col);
                }
                Cmd::Circle(cx, cy, r) => draw_ellipse(surf, px(*cx), py(*cy), rs(*r), rs(*r), wid, col),
                Cmd::Disc(cx, cy, r) => surf.stamp(px(*cx), py(*cy), rs(*r), col),
                Cmd::Ellipse(cx, cy, rx, ry) => draw_ellipse(surf, px(*cx), py(*cy), rs(*rx), rs(*ry), wid, col),
                Cmd::Rect(x, y, ww, hh) => draw_rect(surf, px(*x), py(*y), rs(*ww), rs(*hh), wid, col),
                Cmd::Box(x, y, ww, hh) => surf.fill_rect(
                    px(*x).max(0) as usize,
                    py(*y).max(0) as usize,
                    rs(*ww).max(0) as usize,
                    rs(*hh).max(0) as usize,
                    col,
                ),
                Cmd::Arc(cx, cy, r, a0, a1) => draw_arc(surf, px(*cx), py(*cy), rs(*r), *a0, *a1, wid, col),
                Cmd::Dot(x, y) => surf.stamp(px(*x), py(*y), (wid + 1).max(3), col),
                Cmd::Text(x, y, s) => draw_text(surf, px(*x), py(*y), (13.0 * sc).max(18.0), s, col),
            }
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

fn draw_poly(surf: &mut Surface, p: &[(i32, i32)], closed: bool, wid: i32, col: u16) {
    for i in 1..p.len() {
        surf.brush_line(p[i - 1].0, p[i - 1].1, p[i].0, p[i].1, wid, col);
    }
    if closed && p.len() > 2 {
        let (a, b) = (p[0], p[p.len() - 1]);
        surf.brush_line(b.0, b.1, a.0, a.1, wid, col);
    }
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

fn draw_rect(surf: &mut Surface, x: i32, y: i32, w: i32, h: i32, wid: i32, col: u16) {
    surf.brush_line(x, y, x + w, y, wid, col);
    surf.brush_line(x + w, y, x + w, y + h, wid, col);
    surf.brush_line(x + w, y + h, x, y + h, wid, col);
    surf.brush_line(x, y + h, x, y, wid, col);
}

fn arrowhead(surf: &mut Surface, x1: i32, y1: i32, x2: i32, y2: i32, wid: i32, col: u16, sc: f32) {
    let ang = ((y2 - y1) as f32).atan2((x2 - x1) as f32);
    let l = (14.0 * sc).max(9.0);
    for &s in &[0.42f32, -0.42] {
        let hx = x2 as f32 - l * (ang + s).cos();
        let hy = y2 as f32 - l * (ang + s).sin();
        surf.brush_line(x2, y2, hx as i32, hy as i32, wid, col);
    }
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
