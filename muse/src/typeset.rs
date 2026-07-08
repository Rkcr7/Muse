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

use crate::markdown::Block;
use crate::script::{self, Line};
use crate::surface::{Surface, BLACK};
use ab_glyph::FontRef;

/// A rendered line ready to place: its pixel mask, x offset, and the vertical
/// space to leave ABOVE it (block separation). The caller advances y by
/// `top_gap` then `line.height` (plus a little leading) per line.
pub struct TLine {
    pub line: Line,
    pub x: i32,
    pub top_gap: i32,
    /// Code line — gets a black left-rule bar so code reads as a distinct block.
    pub code: bool,
    /// Heading line — drawn bold.
    pub heading: bool,
}

/// Extra leading between consecutive lines, as a fraction of text size.
const LEADING: f32 = 0.30;
/// Blank space between blocks.
const BLOCK_GAP: i32 = 22;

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
    let mut out = Vec::new();
    let code_px = base_px * 0.72;
    for (bi, block) in blocks.iter().enumerate() {
        let gap = if bi == 0 { 0 } else { BLOCK_GAP };
        match block {
            Block::Heading { level, spans } => {
                let px = base_px * if *level <= 1 { 1.35 } else { 1.15 };
                let text = spans_text(spans);
                push_wrapped(&mut out, prose, &text, px, left, max_w, gap, /*heading*/ true);
            }
            Block::Paragraph { spans } => {
                let text = spans_text(spans);
                push_wrapped(&mut out, prose, &text, base_px, left, max_w, gap, false);
            }
            Block::ListItem { ordered, spans } => {
                let marker = match ordered {
                    Some(n) => format!("{n}. "),
                    None => "• ".to_string(),
                };
                let indent = script::measure(prose, &marker, base_px).ceil() as i32;
                let text = spans_text(spans);
                // First visual line carries the marker; wrap the body to a
                // hanging indent.
                let lines = script::wrap(prose, &text, base_px, (max_w - indent).max(60) as f32);
                for (i, l) in lines.iter().enumerate() {
                    let (rendered, x) = if i == 0 {
                        (script::rasterize_line(prose, &format!("{marker}{l}"), base_px), left)
                    } else {
                        (script::rasterize_line(prose, l, base_px), left + indent)
                    };
                    out.push(TLine {
                        line: rendered,
                        x,
                        top_gap: if i == 0 { gap } else { 0 },
                        code: false,
                        heading: false,
                    });
                }
            }
            Block::Code { lines } => {
                // Verbatim, monospace, char-wrapped. A tinted left rule could be
                // added by the caller; here we just indent slightly.
                let cx = left + 8;
                let avail = (max_w - 8).max(60) as f32;
                let mut first = true;
                for raw in lines {
                    for seg in char_wrap(mono, raw, code_px, avail) {
                        out.push(TLine {
                            line: script::rasterize_line(mono, &seg, code_px),
                            x: cx,
                            top_gap: if first { gap } else { 0 },
                            code: true,
                            heading: false,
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
                        });
                        first = false;
                    }
                }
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

/// Draw a laid-out line with its styling: a black left-rule bar for code lines
/// (so code reads as a distinct block on the mono panel), and bold for
/// headings. The reply text is always black.
pub fn draw_line(surf: &mut Surface, tl: &TLine, y: i32) {
    if tl.code {
        // A crisp black left-rule beside the code column.
        let bar_x = (tl.x - 12).max(0) as usize;
        surf.fill_rect(bar_x, y.max(0) as usize, 3, tl.line.height, BLACK);
    }
    blit(surf, &tl.line, tl.x, y, BLACK, tl.heading);
}

/// Stamp a rendered line's inked pixels onto the surface at (x, y). `embolden`
/// double-strikes 1px right for a heavier weight (synthetic bold).
pub fn blit(surf: &mut Surface, line: &Line, x: i32, y: i32, color: u16, embolden: bool) {
    for row in 0..line.height {
        for col in 0..line.width {
            if line.mask[row * line.width + col] {
                surf.put_px(x + col as i32, y + row as i32, color);
                if embolden {
                    surf.put_px(x + col as i32 + 1, y + row as i32, color);
                }
            }
        }
    }
}

fn spans_text(spans: &[crate::markdown::Span]) -> String {
    // v1: inline bold/italic/code are flattened to text (distinct inline faces
    // are a later refinement); block-level code already renders monospace.
    spans.iter().map(|s| s.text.as_str()).collect()
}

fn push_wrapped(
    out: &mut Vec<TLine>,
    font: &FontRef,
    text: &str,
    px: f32,
    left: i32,
    max_w: i32,
    gap: i32,
    heading: bool,
) {
    let lines = script::wrap(font, text, px, max_w as f32);
    for (i, l) in lines.iter().enumerate() {
        out.push(TLine {
            line: script::rasterize_line(font, l, px),
            x: left,
            top_gap: if i == 0 { gap } else { 0 },
            code: false,
            heading,
        });
    }
}

/// Break one code line into segments that each fit `max_w`, splitting between
/// characters (monospace, so any break is safe). Never drops content.
fn char_wrap(font: &FontRef, text: &str, px: f32, max_w: f32) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut segs = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        let trial = format!("{cur}{c}");
        if !cur.is_empty() && script::measure(font, &trial, px) > max_w {
            segs.push(std::mem::take(&mut cur));
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        segs.push(cur);
    }
    segs
}
