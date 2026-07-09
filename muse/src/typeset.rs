//! Typeset rendering for replies: turn parsed Markdown blocks into a flat list
//! of rendered lines the caller flows down the page (and across pages). Prose
//! uses the reply font; code blocks use a monospace font, verbatim, with
//! char-wrapping so long lines never run off-screen; headings are larger; list
//! items get a bullet/number and a hanging indent.
//!
//! Rasterization reuses `script::rasterize_line` (text → 1-bit mask); `blit`
//! stamps a mask onto the Surface. Rendering isn't unit-tested (needs a live
//! font + Surface); the upstream parsing/layout math is tested in `markdown`
//! and `transcript`.

use crate::markdown::{Block, Span};
use crate::script::{self, Line};
use crate::surface::Surface;
use crate::theme;
use ab_glyph::FontRef;

/// A rendered line ready to place: its pixel mask, x offset, and the vertical
/// space to leave ABOVE it (block separation). The caller advances y by
/// `top_gap` then `line.height` (plus a little leading) per line.
pub struct TLine {
    pub line: Line,
    pub x: i32,
    pub top_gap: i32,
    /// Code line — gets a teal left-rule bar so code reads as a distinct block.
    pub code: bool,
    /// Heading line — drawn bold (and blue at the color commit).
    pub heading: bool,
    /// Color for the single `line` mask when `tokens` is empty (headings by
    /// level, plain prose = black).
    pub color: u16,
    /// Colored pieces for a line with mixed colors — code syntax, colored list
    /// markers, or inline `code`/**bold**: (mask, dx from `x`, color). When
    /// non-empty these are drawn instead of the single `line` mask.
    pub tokens: Vec<(Line, i32, u16)>,
    /// A vector diagram occupying a `w`×`h` box at (`x`, y). When set, this line
    /// IS the diagram (drawn instead of any text) and its height is the tile's.
    pub tile: Option<Tile>,
}

/// The drawable content of a tile — a vector diagram or a data table.
pub enum TileKind {
    Diagram(crate::diagram::Diagram),
    Table(crate::diagram::Table),
}

/// A parsed figure/table plus the box it renders into on the page.
pub struct Tile {
    pub kind: TileKind,
    pub w: i32,
    pub h: i32,
}

impl TLine {
    /// Effective height of this line (the tile's box when it's a diagram).
    pub fn height(&self) -> i32 {
        match &self.tile {
            Some(t) => t.h,
            None => self.line.height as i32,
        }
    }

    /// Effective width (tile box when a diagram, else the text width).
    pub fn width(&self) -> i32 {
        match &self.tile {
            Some(t) => t.w,
            None => self.line.width as i32,
        }
    }

    /// Vertical advance after placing this line (adds the block gap for a tile).
    pub fn step(&self) -> i32 {
        match &self.tile {
            Some(t) => t.h + BLOCK_GAP,
            None => advance(&self.line),
        }
    }
}

/// Tallest a diagram tile may be (keeps a figure within a single page).
const MAX_TILE_H: i32 = 1500;

/// Extra leading between consecutive lines, as a fraction of text size.
const LEADING: f32 = 0.30;
/// Blank space between blocks.
const BLOCK_GAP: i32 = 22;
/// Gap directly above a diagram tile — tighter than a normal block gap so the
/// figure sits close under the text that introduces it (the tile is already
/// cropped to its content, so it needs little extra breathing room on top).
const DIAGRAM_TOP_GAP: i32 = 12;

/// Lay a reply's blocks into rendered lines. `base_px` is prose size; code is
/// slightly smaller for density. `left`/`max_w` frame the text column.
pub fn layout(
    blocks: &[Block],
    prose: &FontRef,
    mono: &FontRef,
    base_px: f32,
    left: i32,
    max_w: i32,
) -> Vec<TLine> {
    let t = theme::theme();
    let mut out = Vec::new();
    let code_px = base_px * 0.72;
    for (bi, block) in blocks.iter().enumerate() {
        let gap = if bi == 0 { 0 } else { BLOCK_GAP };
        match block {
            Block::Heading { level, spans } => {
                let px = base_px * if *level <= 1 { 1.35 } else { 1.15 };
                push_spans(&mut out, prose, mono, spans, px, left, max_w, gap, true, heading_color(*level));
            }
            Block::Paragraph { spans } => {
                push_spans(&mut out, prose, mono, spans, base_px, left, max_w, gap, false, t.text);
            }
            Block::ListItem { ordered, spans } => {
                let marker = match ordered {
                    Some(n) => format!("{n}. "),
                    None => "• ".to_string(),
                };
                let indent = script::measure(prose, &marker, base_px).ceil() as i32;
                let text = spans_text(spans);
                // First visual line carries the (colored) marker; wrap the body
                // to a hanging indent.
                let lines = script::wrap(prose, &text, base_px, (max_w - indent).max(60) as f32);
                for (i, l) in lines.iter().enumerate() {
                    if i == 0 {
                        // Marker in the bullet accent, body in the text color.
                        let mw = script::measure(prose, &marker, base_px).round() as i32;
                        let tokens = vec![
                            (script::rasterize_line(prose, &marker, base_px), 0, t.on(t.bullet)),
                            (script::rasterize_line(prose, l, base_px), mw, t.text),
                        ];
                        out.push(TLine {
                            line: script::rasterize_line(prose, &format!("{marker}{l}"), base_px),
                            x: left,
                            top_gap: gap,
                            code: false,
                            heading: false,
                            color: t.text,
                            tokens,
                            tile: None,
                        });
                    } else {
                        out.push(TLine {
                            line: script::rasterize_line(prose, l, base_px),
                            x: left + indent,
                            top_gap: 0,
                            code: false,
                            heading: false,
                            color: t.text,
                            tokens: Vec::new(), tile: None,
                        });
                    }
                }
            }
            Block::Code { lang: _, lines } => {
                // Verbatim, monospace, char-wrapped, with a teal left rule (drawn
                // by draw_line). Each wrapped segment is syntax-highlighted into
                // colored tokens placed by measured x-offset (monospace → exact).
                let cx = left + 8;
                let avail = (max_w - 8).max(60) as f32;
                let mut first = true;
                for raw in lines {
                    for seg in char_wrap(mono, raw, code_px, avail) {
                        let tokens = code_tokens(mono, &seg, code_px);
                        out.push(TLine {
                            line: script::rasterize_line(mono, &seg, code_px),
                            x: cx,
                            top_gap: if first { gap } else { 0 },
                            code: true,
                            heading: false,
                            color: t.text,
                            tokens,
                            tile: None,
                        });
                        first = false;
                    }
                    if raw.is_empty() {
                        // Preserve blank lines inside code.
                        out.push(TLine {
                            line: script::rasterize_line(mono, " ", code_px),
                            x: cx,
                            top_gap: 0,
                            code: true,
                            heading: false,
                            color: t.text,
                            tokens: Vec::new(), tile: None,
                        });
                        first = false;
                    }
                }
            }
            Block::Diagram { src } => {
                // A vector figure: parse the draw commands, size the tile to the
                // text column (aspect-preserved, capped to a page), center it.
                let d = crate::diagram::Diagram::parse(src);
                if d.is_empty() {
                    continue;
                }
                let mut w = max_w;
                let mut h = (w as f32 * d.aspect()).round() as i32;
                if h > MAX_TILE_H {
                    h = MAX_TILE_H;
                    w = (h as f32 / d.aspect().max(0.01)).round() as i32;
                }
                out.push(TLine {
                    line: script::rasterize_line(prose, " ", base_px),
                    x: left + (max_w - w).max(0) / 2,
                    top_gap: DIAGRAM_TOP_GAP,
                    code: false,
                    heading: false,
                    color: t.text,
                    tokens: Vec::new(),
                    tile: Some(Tile { kind: TileKind::Diagram(d), w, h }),
                });
            }
            Block::Table { src } => {
                // A data grid: size a compact box from the content (each row a
                // fixed height, width from the columns' longest cells) and center
                // it, capping height so a big table stays on one page.
                let table = crate::diagram::Table::parse(src);
                if table.is_empty() {
                    continue;
                }
                let natural = (table.width_chars() as i32) * 22;
                let w = natural.clamp(320, max_w);
                let rowh = 84;
                let h = (table.nrows() as i32 * rowh).min(MAX_TILE_H);
                out.push(TLine {
                    line: script::rasterize_line(prose, " ", base_px),
                    x: left + (max_w - w).max(0) / 2,
                    top_gap: DIAGRAM_TOP_GAP,
                    code: false,
                    heading: false,
                    color: t.text,
                    tokens: Vec::new(),
                    tile: Some(Tile { kind: TileKind::Table(table), w, h }),
                });
            }
        }
    }
    out
}

/// Total height a laid-out set of lines occupies (for page-fit decisions).
pub fn height_of(lines: &[TLine]) -> i32 {
    lines.iter().map(|t| t.top_gap + t.line.height as i32 + leading(&t.line)).sum()
}

fn leading(line: &Line) -> i32 {
    (line.height as f32 * LEADING) as i32
}

/// Vertical advance for a line (its height + leading). Caller adds `top_gap`.
pub fn advance(line: &Line) -> i32 {
    line.height as i32 + leading(line)
}

/// Draw a laid-out line with its styling: a colored left-rule bar for code
/// lines, and per-token colors for mixed lines. Weight follows the theme:
/// headings are always bold; body prose and code obey the two weight toggles.
pub fn draw_line(surf: &mut Surface, tl: &TLine, y: i32, prose: &FontRef) {
    if let Some(tile) = &tl.tile {
        match &tile.kind {
            TileKind::Diagram(d) => d.render(surf, prose, tl.x, y, tile.w, tile.h),
            TileKind::Table(tb) => tb.render(surf, tl.x, y, tile.w, tile.h),
        }
        return;
    }
    let t = theme::theme();
    if tl.code {
        // The left-rule beside the code column.
        let bar_x = (tl.x - 12).max(0) as usize;
        surf.fill_rect(bar_x, y.max(0) as usize, 4, tl.line.height, t.on(t.code_rule));
    }
    // Heading → always bold; code → the code weight; everything else → the body
    // weight. (Colors only develop after the color-commit refresh; on the fast
    // mono path they read as gray/black.)
    let embolden = if tl.heading {
        true
    } else if tl.code {
        t.bold_tokens
    } else {
        t.bold_text
    };
    // Multi-colored line (code syntax, colored marker, inline code/bold): draw
    // each piece at its own x-offset and color.
    if !tl.tokens.is_empty() {
        for (mask, dx, color) in &tl.tokens {
            blit(surf, mask, tl.x + *dx, y, *color, embolden);
        }
        return;
    }
    // Single-color line: its base color (heading hue, or text), themed weight.
    blit(surf, &tl.line, tl.x, y, tl.color, embolden);
}

/// Split one code segment into syntax-highlighted, positioned tokens:
/// (rendered mask, x-offset from the line's left, color). Whitespace advances
/// the offset but draws nothing; concatenating the runs reproduces the segment,
/// so offsets from `measure` stay exact on the monospace font.
fn code_tokens(mono: &FontRef, seg: &str, px: f32) -> Vec<(Line, i32, u16)> {
    let mut tokens = Vec::new();
    // Advance x incrementally (monospace → exact) instead of re-measuring the
    // whole growing prefix per token, which was O(n^2).
    let mut x = 0.0f32;
    for (txt, color) in highlight(seg) {
        let w = script::measure(mono, &txt, px);
        if !txt.trim().is_empty() {
            tokens.push((script::rasterize_line(mono, &txt, px), x.round() as i32, color));
        }
        x += w; // whitespace advances the offset but draws nothing
    }
    tokens
}

/// A tiny language-agnostic highlighter for one code segment. Emits ordered
/// (text, color) runs whose concatenation equals the input. Colors comments,
/// strings, numbers, and a common keyword set; other text stays black.
fn highlight(seg: &str) -> Vec<(String, u16)> {
    let t = theme::theme();
    let chars: Vec<char> = seg.chars().collect();
    let mut out: Vec<(String, u16)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // Line comment: `#…` (Python/shell) or `//…` (C/JS/Rust) to end of seg.
        if c == '#' || (c == '/' && chars.get(i + 1) == Some(&'/')) {
            out.push((chars[i..].iter().collect(), t.on(t.comment)));
            break;
        }
        // String literal in single or double quotes (with escapes).
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < chars.len() {
                if chars[j] == '\\' {
                    j += 2;
                    continue;
                }
                let end = chars[j] == c;
                j += 1;
                if end {
                    break;
                }
            }
            let j = j.min(chars.len());
            out.push((chars[i..j].iter().collect(), t.on(t.string)));
            i = j;
            continue;
        }
        // Number literal (with a hex/decimal tail).
        if c.is_ascii_digit() {
            let mut j = i;
            while j < chars.len()
                && (chars[j].is_ascii_alphanumeric() || chars[j] == '.' || chars[j] == '_')
            {
                j += 1;
            }
            out.push((chars[i..j].iter().collect(), t.on(t.number)));
            i = j;
            continue;
        }
        // Identifier / keyword.
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            // A name immediately followed by '(' is a function call/definition.
            let color = if is_keyword(&word) {
                t.on(t.keyword)
            } else if chars.get(j) == Some(&'(') {
                t.on(t.function)
            } else {
                t.text
            };
            out.push((word, color));
            i = j;
            continue;
        }
        // Run of whitespace/punctuation → default color.
        let mut j = i;
        while j < chars.len() {
            let d = chars[j];
            if d == '#' || d == '"' || d == '\'' || d.is_alphanumeric() || d == '_' {
                break;
            }
            if d == '/' && chars.get(j + 1) == Some(&'/') {
                break;
            }
            j += 1;
        }
        out.push((chars[i..j].iter().collect(), t.text));
        i = j;
    }
    out
}

/// Common keywords across Python, JS/TS, Rust, C/C++, Java — colored as a set
/// rather than per-language (we don't track the fence's language tag yet).
fn is_keyword(w: &str) -> bool {
    matches!(
        w,
        "def" | "class" | "return" | "if" | "else" | "elif" | "for" | "while"
            | "import" | "from" | "fn" | "let" | "const" | "var" | "function"
            | "struct" | "enum" | "impl" | "pub" | "use" | "match" | "in" | "and"
            | "or" | "not" | "true" | "false" | "None" | "null" | "new" | "this"
            | "self" | "public" | "private" | "protected" | "static" | "void"
            | "int" | "char" | "float" | "double" | "bool" | "string" | "await"
            | "async" | "try" | "except" | "catch" | "throw" | "finally" | "break"
            | "continue" | "do" | "switch" | "case" | "default" | "typedef"
            | "extern" | "unsigned" | "long" | "short" | "with" | "as" | "yield"
            | "lambda" | "where" | "mut" | "type" | "interface" | "extends"
            | "implements" | "package" | "namespace" | "print" | "println"
    )
}

/// Stamp a rendered line's inked pixels onto the surface at (x, y). `embolden`
/// double-strikes 1px right for a heavier weight (synthetic bold).
pub fn blit(surf: &mut Surface, line: &Line, x: i32, y: i32, color: u16, embolden: bool) {
    surf.blit_mask(&line.mask, line.width, line.height, x, y, color, embolden);
}

fn spans_text(spans: &[crate::markdown::Span]) -> String {
    // v1: inline bold/italic/code are flattened to text (distinct inline faces
    // are a later refinement); block-level code already renders monospace.
    spans.iter().map(|s| s.text.as_str()).collect()
}

#[allow(clippy::too_many_arguments)]
fn push_wrapped(
    out: &mut Vec<TLine>,
    font: &FontRef,
    text: &str,
    px: f32,
    left: i32,
    max_w: i32,
    gap: i32,
    heading: bool,
    color: u16,
) {
    let lines = script::wrap(font, text, px, max_w as f32);
    for (i, l) in lines.iter().enumerate() {
        out.push(TLine {
            line: script::rasterize_line(font, l, px),
            x: left,
            top_gap: if i == 0 { gap } else { 0 },
            code: false,
            heading,
            color,
            tokens: Vec::new(), tile: None,
        });
    }
}

/// Lay out the reader's own question for the history view: heading-sized and
/// bold, in the theme's distinct "you" ink color. The caller draws a pencil
/// marker in the left gutter beside it. Falls back to text color when colors
/// are off.
pub fn speaker_line(
    prose: &FontRef,
    text: &str,
    base_px: f32,
    left: i32,
    max_w: i32,
    gap: i32,
) -> Vec<TLine> {
    let t = theme::theme();
    let mut out = Vec::new();
    push_wrapped(&mut out, prose, text, base_px * 1.15, left, max_w, gap, true, t.on(t.you));
    out
}

/// Heading color by level, from the theme (default blue → violet → teal), a
/// clear visual hierarchy on the color panel. Resolves to text when colors off.
fn heading_color(level: u8) -> u16 {
    let t = theme::theme();
    t.on(match level {
        1 => t.heading1,
        2 => t.heading2,
        _ => t.heading3,
    })
}

/// A wrap atom: one word (or a single space) tagged with its render color and
/// whether it is inline code (monospace font).
struct Atom {
    text: String,
    color: u16,
    code: bool,
}

/// Lay out inline spans (with **bold** / `code` coloring) into wrapped lines.
/// Fast path: when nothing is styled, fall back to the single-color wrap so
/// plain prose stays exactly as before.
#[allow(clippy::too_many_arguments)]
fn push_spans(
    out: &mut Vec<TLine>,
    prose: &FontRef,
    mono: &FontRef,
    spans: &[Span],
    px: f32,
    left: i32,
    max_w: i32,
    gap: i32,
    heading: bool,
    base_color: u16,
) {
    if spans.iter().all(|s| !s.code && !s.bold) {
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        push_wrapped(out, prose, &text, px, left, max_w, gap, heading, base_color);
        return;
    }
    // Break spans into styled word/space atoms.
    let t = theme::theme();
    let mut atoms: Vec<Atom> = Vec::new();
    for s in spans {
        let (color, code) = if s.code {
            (t.on(t.inline_code), true)
        } else if s.bold {
            (t.on(t.bold), false)
        } else {
            (base_color, false)
        };
        let mut cur = String::new();
        for ch in s.text.chars() {
            if ch == ' ' {
                if !cur.is_empty() {
                    atoms.push(Atom { text: std::mem::take(&mut cur), color, code });
                }
                atoms.push(Atom { text: " ".into(), color: base_color, code: false });
            } else {
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            atoms.push(Atom { text: cur, color, code });
        }
    }
    // Greedy word-wrap, measuring each atom in its own font.
    let mut line: Vec<&Atom> = Vec::new();
    let mut line_w = 0.0f32;
    let mut first = true;
    for a in &atoms {
        let f = if a.code { mono } else { prose };
        let w = script::measure(f, &a.text, px);
        let is_space = a.text == " ";
        if !is_space && !line.is_empty() && line_w + w > max_w as f32 {
            emit_line(out, &line, prose, mono, px, left, if first { gap } else { 0 }, heading);
            first = false;
            line.clear();
            line_w = 0.0;
        }
        if is_space && line.is_empty() {
            continue; // drop leading spaces on a wrapped line
        }
        line.push(a);
        line_w += w;
    }
    if !line.is_empty() {
        emit_line(out, &line, prose, mono, px, left, if first { gap } else { 0 }, heading);
    }
}

/// Emit one wrapped line of styled atoms as a TLine of colored tokens.
#[allow(clippy::too_many_arguments)]
fn emit_line(
    out: &mut Vec<TLine>,
    atoms: &[&Atom],
    prose: &FontRef,
    mono: &FontRef,
    px: f32,
    left: i32,
    gap: i32,
    heading: bool,
) {
    let mut x = 0i32;
    let mut tokens = Vec::new();
    let mut joined = String::new();
    for a in atoms {
        let f = if a.code { mono } else { prose };
        let w = script::measure(f, &a.text, px).round() as i32;
        joined.push_str(&a.text);
        if !a.text.trim().is_empty() {
            tokens.push((script::rasterize_line(f, &a.text, px), x, a.color));
        }
        x += w;
    }
    out.push(TLine {
        line: script::rasterize_line(prose, joined.trim_end(), px),
        x: left,
        top_gap: gap,
        code: false,
        heading,
        color: theme::theme().text,
        tokens,
        tile: None,
    });
}

/// Break one code line into segments that each fit `max_w`, splitting between
/// characters (monospace, so any break is safe). Never drops content.
fn char_wrap(font: &FontRef, text: &str, px: f32, max_w: f32) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut segs = Vec::new();
    let mut cur = String::new();
    // Accumulate width per character instead of re-measuring the whole prefix
    // each step (was O(n^2) + a heap alloc per char). On the monospace code
    // font per-char advance is exact.
    let mut cur_w = 0.0f32;
    let mut buf = [0u8; 4];
    for c in text.chars() {
        let cw = script::measure(font, c.encode_utf8(&mut buf), px);
        if !cur.is_empty() && cur_w + cw > max_w {
            segs.push(std::mem::take(&mut cur));
            cur_w = 0.0;
        }
        cur.push(c);
        cur_w += cw;
    }
    if !cur.is_empty() {
        segs.push(cur);
    }
    segs
}
