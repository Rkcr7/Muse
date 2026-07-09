//! Tom Riddle's hand: rasterize reply text in Dancing Script, thin it to
//! single-pixel pen paths (Zhang-Suen), trace them into ordered strokes, and
//! yield them for stroke-by-stroke animation.

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont};
use std::cell::RefCell;
use std::collections::HashMap;

pub struct Line {
    pub width: usize,
    pub height: usize,
    /// Bit mask of inked pixels, row-major.
    pub mask: Vec<bool>,
}

// ---------------------------------------------------------------------------
// Per-process caches. During live streaming the same glyphs — and often whole
// finished lines — are measured and rasterized every frame. Rasterization runs
// only on the main render loop, so a `thread_local!` `RefCell` is the simplest
// safe home for these; no locking, no `Send`/`Sync` bounds.
//
// We deliberately cache what is provably pixel-identical rather than per-glyph
// coverage. ab_glyph rasterizes each glyph at its sub-pixel caret x (the caret
// carries fractional advance/kern), so the same glyph draws a slightly
// different coverage pattern at different positions in a line — a bare
// (font, glyph, px) coverage cache would shift pixels. Instead we memoize the
// position-independent pieces (per-glyph advance + kerning) and cache whole
// lines, both of which reproduce the current renderer bit-for-bit.

/// Stable discriminator for a face. `FontRef` isn't `Hash`, so we fold the
/// glyph count and vertical metrics (at a fixed reference scale) into one key.
/// Muse renders at most two faces at once (prose + mono) and these differ, so
/// the key never collides in practice.
fn font_key(font: &FontRef) -> u64 {
    let m = font.as_scaled(PxScale::from(1000.0));
    let mut h = 1469598103934665603u64; // FNV-1a offset basis
    for v in [
        font.glyph_count() as u64,
        m.ascent().to_bits() as u64,
        m.descent().to_bits() as u64,
        m.height().to_bits() as u64,
    ] {
        h ^= v;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

thread_local! {
    /// Per-(font, glyph, px) horizontal advance.
    static ADVANCE_CACHE: RefCell<HashMap<(u64, u16, u32), f32>> = RefCell::new(HashMap::new());
    /// Per-(font, left, right, px) kerning adjustment.
    static KERN_CACHE: RefCell<HashMap<(u64, u16, u16, u32), f32>> = RefCell::new(HashMap::new());
    /// Whole-line rasterization cache, keyed by (font, text, px).
    static LINE_CACHE: RefCell<HashMap<(u64, String, u32), Line>> = RefCell::new(HashMap::new());
}

/// Cap on cached lines; cleared wholesale when exceeded so a long session can't
/// grow the map without bound.
const LINE_CACHE_CAP: usize = 512;

/// Memoized `h_advance` for one glyph; `compute` runs only on a miss.
fn cached_advance(fkey: u64, id: ab_glyph::GlyphId, px_bits: u32, compute: impl FnOnce() -> f32) -> f32 {
    ADVANCE_CACHE.with(|c| *c.borrow_mut().entry((fkey, id.0, px_bits)).or_insert_with(compute))
}

/// Memoized `kern` between two glyphs; `compute` runs only on a miss.
fn cached_kern(fkey: u64, l: ab_glyph::GlyphId, r: ab_glyph::GlyphId, px_bits: u32, compute: impl FnOnce() -> f32) -> f32 {
    KERN_CACHE.with(|c| *c.borrow_mut().entry((fkey, l.0, r.0, px_bits)).or_insert_with(compute))
}

fn clone_line(l: &Line) -> Line {
    Line { width: l.width, height: l.height, mask: l.mask.clone() }
}

/// Rasterize one line of text at `px` height into a boolean mask.
pub fn rasterize_line(font: &FontRef, text: &str, px: f32) -> Line {
    let fkey = font_key(font);
    let px_bits = px.to_bits();
    let key = (fkey, text.to_string(), px_bits);
    if let Some(cached) = LINE_CACHE.with(|c| c.borrow().get(&key).map(clone_line)) {
        return cached;
    }
    let scaled = font.as_scaled(PxScale::from(px));
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut caret = 0.0f32;
    let mut prev: Option<ab_glyph::GlyphId> = None;
    for c in text.chars() {
        let id = scaled.glyph_id(c);
        if let Some(p) = prev {
            caret += cached_kern(fkey, p, id, px_bits, || scaled.kern(p, id));
        }
        let mut g = id.with_scale(PxScale::from(px));
        g.position = ab_glyph::point(caret, scaled.ascent());
        caret += cached_advance(fkey, id, px_bits, || scaled.h_advance(id));
        glyphs.push(g);
        prev = Some(id);
    }
    let width = (caret.ceil() as usize + 4).max(1);
    let height = (scaled.height().ceil() as usize + 4).max(1);
    let mut mask = vec![false; width * height];
    for g in glyphs {
        if let Some(outline) = font.outline_glyph(g) {
            let bounds = outline.px_bounds();
            outline.draw(|x, y, cov| {
                if cov > 0.5 {
                    let px_x = bounds.min.x as i32 + x as i32;
                    let px_y = bounds.min.y as i32 + y as i32;
                    if px_x >= 0 && px_y >= 0 && (px_x as usize) < width && (px_y as usize) < height {
                        mask[px_y as usize * width + px_x as usize] = true;
                    }
                }
            });
        }
    }
    let line = Line { width, height, mask };
    LINE_CACHE.with(|c| {
        let mut m = c.borrow_mut();
        if m.len() >= LINE_CACHE_CAP {
            m.clear();
        }
        m.insert(key, clone_line(&line));
    });
    line
}

/// Measure the advance width of text at `px` without rasterizing.
pub fn measure(font: &FontRef, text: &str, px: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px));
    let fkey = font_key(font);
    let px_bits = px.to_bits();
    let mut caret = 0.0f32;
    let mut prev: Option<ab_glyph::GlyphId> = None;
    for c in text.chars() {
        let id = scaled.glyph_id(c);
        if let Some(p) = prev {
            caret += cached_kern(fkey, p, id, px_bits, || scaled.kern(p, id));
        }
        caret += cached_advance(fkey, id, px_bits, || scaled.h_advance(id));
        prev = Some(id);
    }
    caret
}

/// Zhang-Suen thinning: reduce the mask to 1px-wide skeleton lines.
pub fn thin(line: &mut Line) {
    let (w, h) = (line.width, line.height);
    let idx = |x: usize, y: usize| y * w + x;
    loop {
        let mut changed = false;
        for phase in 0..2 {
            let mut to_clear = Vec::new();
            for y in 1..h.saturating_sub(1) {
                for x in 1..w.saturating_sub(1) {
                    if !line.mask[idx(x, y)] {
                        continue;
                    }
                    let p = [
                        line.mask[idx(x, y - 1)],     // p2 N
                        line.mask[idx(x + 1, y - 1)], // p3 NE
                        line.mask[idx(x + 1, y)],     // p4 E
                        line.mask[idx(x + 1, y + 1)], // p5 SE
                        line.mask[idx(x, y + 1)],     // p6 S
                        line.mask[idx(x - 1, y + 1)], // p7 SW
                        line.mask[idx(x - 1, y)],     // p8 W
                        line.mask[idx(x - 1, y - 1)], // p9 NW
                    ];
                    let b: u32 = p.iter().map(|&v| v as u32).sum();
                    if !(2..=6).contains(&b) {
                        continue;
                    }
                    let mut a = 0;
                    for i in 0..8 {
                        if !p[i] && p[(i + 1) % 8] {
                            a += 1;
                        }
                    }
                    if a != 1 {
                        continue;
                    }
                    let (c1, c2) = if phase == 0 {
                        (!(p[0] && p[2] && p[4]), !(p[2] && p[4] && p[6]))
                    } else {
                        (!(p[0] && p[2] && p[6]), !(p[0] && p[4] && p[6]))
                    };
                    if c1 && c2 {
                        to_clear.push(idx(x, y));
                    }
                }
            }
            if !to_clear.is_empty() {
                changed = true;
                for i in to_clear {
                    line.mask[i] = false;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Trace the skeleton into polyline strokes, ordered left-to-right so the
/// animation writes like a hand.
pub fn trace(line: &Line) -> Vec<Vec<(i32, i32)>> {
    let (w, h) = (line.width, line.height);
    let at = |x: i32, y: i32| -> bool {
        x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && line.mask[y as usize * w + x as usize]
    };
    let neighbors = |x: i32, y: i32| -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for dy in -1..=1i32 {
            for dx in -1..=1i32 {
                if (dx != 0 || dy != 0) && at(x + dx, y + dy) {
                    out.push((x + dx, y + dy));
                }
            }
        }
        out
    };

    let mut visited = vec![false; w * h];
    let vis = |v: &mut Vec<bool>, x: i32, y: i32| {
        v[y as usize * w + x as usize] = true;
    };
    let seen = |v: &Vec<bool>, x: i32, y: i32| -> bool { v[y as usize * w + x as usize] };

    // Endpoints first (degree 1), then any remaining pixels (loops).
    let mut starts: Vec<(i32, i32)> = Vec::new();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if at(x, y) && neighbors(x, y).len() == 1 {
                starts.push((x, y));
            }
        }
    }
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if at(x, y) {
                starts.push((x, y));
            }
        }
    }

    let mut strokes: Vec<Vec<(i32, i32)>> = Vec::new();
    for (sx, sy) in starts {
        if seen(&visited, sx, sy) {
            continue;
        }
        let mut path = vec![(sx, sy)];
        vis(&mut visited, sx, sy);
        let (mut cx, mut cy) = (sx, sy);
        loop {
            let next = neighbors(cx, cy)
                .into_iter()
                .find(|&(nx, ny)| !seen(&visited, nx, ny));
            match next {
                Some((nx, ny)) => {
                    vis(&mut visited, nx, ny);
                    path.push((nx, ny));
                    cx = nx;
                    cy = ny;
                }
                None => break,
            }
        }
        if path.len() >= 3 {
            strokes.push(path);
        }
    }
    strokes.sort_by_key(|s| s.iter().map(|&(x, _)| x).min().unwrap_or(0));
    strokes
}

/// Word-wrap `text` to lines that fit `max_px` at scale `px`.
pub fn wrap(font: &FontRef, text: &str, px: f32, max_px: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if measure(font, &cand, px) <= max_px {
                cur = cand;
                continue;
            }
            // `word` won't fit on the current line. Flush what we have.
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            if measure(font, word, px) <= max_px {
                // Fits on a line of its own — start one with it.
                cur = word.to_string();
            } else {
                // Wider than the whole column: hard-break it between characters
                // so it never runs off the right edge. Full segments become
                // their own lines; the trailing fragment carries on as `cur`.
                let mut seg = String::new();
                for c in word.chars() {
                    let trial = format!("{seg}{c}");
                    if !seg.is_empty() && measure(font, &trial, px) > max_px {
                        lines.push(std::mem::take(&mut seg));
                    }
                    seg.push(c);
                }
                cur = seg;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_produces_strokes() {
        let font = FontRef::try_from_slice(include_bytes!("../fonts/DancingScript.ttf")).unwrap();
        let mut line = rasterize_line(&font, "Yes, Harry?", 96.0);
        assert!(line.width > 100 && line.height > 50);
        let inked_before: usize = line.mask.iter().filter(|&&v| v).count();
        thin(&mut line);
        let inked_after: usize = line.mask.iter().filter(|&&v| v).count();
        assert!(inked_after * 3 < inked_before, "thinning should slim the glyphs: {inked_before} -> {inked_after}");
        let strokes = trace(&line);
        assert!(!strokes.is_empty());
        let total: usize = strokes.iter().map(|s| s.len()).sum();
        println!("strokes={} total_points={} ({}x{})", strokes.len(), total, line.width, line.height);
        assert!(total > 200, "expected a decent path length, got {total}");
        // Wrap sanity.
        let lines = wrap(&font, "Do you know anything about the Chamber of Secrets?", 96.0, 1380.0);
        assert!(lines.len() >= 2);
    }

    #[test]
    fn wrap_hard_breaks_overlong_word() {
        let font = FontRef::try_from_slice(include_bytes!("../fonts/DancingScript.ttf")).unwrap();
        // A single space-free token far wider than the column.
        let word = "supercalifragilisticexpialidocious-and-then-some-more-to-overflow";
        let max = 300.0;
        let lines = wrap(&font, word, 96.0, max);
        assert!(lines.len() >= 2, "an over-long word must be split across lines, got {lines:?}");
        // Every fragment stays within the column.
        for l in &lines {
            let w = measure(&font, l, 96.0);
            assert!(w <= max, "wrapped fragment overflows the column: {l:?} = {w}");
        }
        // Hard-breaking loses no characters and inserts no spaces.
        assert_eq!(lines.concat(), word);
    }
}
