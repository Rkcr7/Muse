//! The conversation notebook: the on-screen realization of the pure layout
//! core in `transcript`. It keeps the rendered pixels of each turn-part
//! (your ink, Muse's reply) as full-width horizontal strips ("leaves"),
//! flowed into fixed-height pages, and renders any page by compositing the
//! visible slices back onto the Surface. Navigation is page-flip: each page is
//! a clean full-refresh (e-reader-native, no ghosting).
//!
//! Pixel capture/paste can't be unit-tested (needs a live Surface), but all the
//! paging math lives in `transcript` and is tested there; the small amount of
//! paging state here (current page, flip clamping) is tested below with empty
//! leaves.

use crate::surface::{Surface, WHITE};
use crate::transcript::{self, Block, Kind};

/// One rendered turn-part: its layout `block` plus the raw surface bytes of a
/// full-width strip `height` rows tall (top-to-bottom, the Surface's pixel
/// format). `row_len` bytes per row = surface width × bytes-per-pixel.
struct Leaf {
    block: Block,
    bytes: Vec<u8>,
}

pub struct Notebook {
    leaves: Vec<Leaf>,
    /// Current page shown (0 = top of the conversation).
    page: i32,
    /// Physical page height in px (the usable writing viewport).
    screen_h: i32,
    /// Full-width row length in bytes (surface width × bpp).
    row_len: usize,
}

impl Notebook {
    pub fn new(screen_h: i32, row_len: usize) -> Self {
        Self { leaves: Vec::new(), page: 0, screen_h, row_len }
    }

    fn blocks(&self) -> Vec<Block> {
        self.leaves.iter().map(|l| l.block).collect()
    }

    pub fn total_height(&self) -> i32 {
        self.leaves.iter().map(|l| l.block.height).sum()
    }

    pub fn page_count(&self) -> i32 {
        transcript::page_count(self.total_height(), self.screen_h)
    }

    pub fn last_page(&self) -> i32 {
        transcript::last_page(self.total_height(), self.screen_h)
    }

    pub fn page(&self) -> i32 {
        self.page
    }

    /// How many pages have been saved to the notebook (for turn page-tracking).
    pub fn leaf_count(&self) -> usize {
        self.leaves.len()
    }

    /// Jump to a specific page (clamped to the valid range).
    pub fn set_page(&mut self, p: i32) {
        self.page = transcript::clamp_page(p, self.page_count());
    }

    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    /// Append a rendered strip captured from the Surface (full width, `height`
    /// rows). `bytes` must be `height * row_len` long — as returned by
    /// `Surface::copy_rect(0, y, width, height)`.
    pub fn push(&mut self, kind: Kind, height: i32, bytes: Vec<u8>) {
        debug_assert_eq!(bytes.len(), height as usize * self.row_len);
        // Store RLE-compressed. A notebook page is ~95% white, so runs of
        // identical pixel bytes collapse a ~14 MB full-page strip to a few KB —
        // this is what keeps a long conversation from exhausting tablet RAM.
        self.leaves.push(Leaf { block: Block { kind, height }, bytes: rle_compress(&bytes) });
    }

    /// Drop every leaf past the first `n` (undo a turn's saved pages), clamping
    /// the current page into the shrunken range.
    pub fn truncate_leaves(&mut self, n: usize) {
        if n < self.leaves.len() {
            self.leaves.truncate(n);
            self.page = transcript::clamp_page(self.page, self.page_count());
        }
    }

    /// Jump to the live (last) page — where new writing happens.
    pub fn go_to_last(&mut self) {
        self.page = self.last_page();
    }

    /// Flip by `delta` pages (clamped). Returns true if the page changed.
    pub fn flip(&mut self, delta: i32) -> bool {
        let np = transcript::clamp_page(self.page + delta, self.page_count());
        if np != self.page {
            self.page = np;
            true
        } else {
            false
        }
    }

    /// The canvas y-offset at which fresh content should be appended: the
    /// bottom of the last leaf, expressed within the current (last) page's
    /// viewport. Returns the row on-screen where the live input/reply begins.
    pub fn live_y_in_page(&self) -> i32 {
        let total = self.total_height();
        let page_top = transcript::offset_for_page(self.last_page(), self.screen_h);
        (total - page_top).max(0)
    }

    /// Render page `self.page` onto the Surface: clear to white, then paste the
    /// visible slice of every intersecting leaf. Caller does the panel refresh.
    pub fn render_current(&self, surf: &mut Surface) {
        self.render_page(surf, self.page);
    }

    fn render_page(&self, surf: &mut Surface, page: i32) {
        surf.fill_rect(0, 0, surf.w, self.screen_h as usize, WHITE);
        let offset = transcript::offset_for_page(page, self.screen_h);
        let width = surf.w;
        for span in transcript::compose(&self.blocks(), offset, self.screen_h) {
            let leaf = &self.leaves[span.block];
            // Leaves are stored RLE-compressed; expand the one we're pasting.
            let raw = rle_decompress(&leaf.bytes, leaf.block.height as usize * self.row_len);
            let s = span.src_y as usize * self.row_len;
            let e = s + span.h as usize * self.row_len;
            if e <= raw.len() {
                surf.paste_rect(0, span.dst_y as usize, width, span.h as usize, &raw[s..e]);
            }
        }
    }
}

/// Run-length encode raw pixel bytes. A notebook page is dominated by long runs
/// of identical bytes (white background, solid ink), so this collapses a ~14 MB
/// full-page strip to a few KB. Format: repeated `[varint run-length][byte]`.
fn rle_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut run = 1usize;
        while i + run < data.len() && data[i + run] == b {
            run += 1;
        }
        write_varint(&mut out, run as u64);
        out.push(b);
        i += run;
    }
    out
}

/// Inverse of `rle_compress`. `raw_len` is the known decompressed size.
fn rle_decompress(data: &[u8], raw_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw_len);
    let mut i = 0;
    while i < data.len() {
        let (run, adv) = read_varint(&data[i..]);
        i += adv;
        if i >= data.len() {
            break;
        }
        let b = data[i];
        i += 1;
        out.resize(out.len().saturating_add(run as usize), b);
    }
    out
}

/// LEB128-style unsigned varint.
fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

/// Read a varint; returns (value, bytes consumed).
fn read_varint(data: &[u8]) -> (u64, usize) {
    let mut v = 0u64;
    let mut shift = 0u32;
    let mut n = 0;
    for &byte in data {
        v |= ((byte & 0x7f) as u64) << shift;
        n += 1;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    (v, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_dummy(nb: &mut Notebook, kind: Kind, h: i32) {
        // Empty-content leaf: we only exercise paging math here, never render.
        nb.leaves.push(Leaf { block: Block { kind, height: h }, bytes: Vec::new() });
    }

    #[test]
    fn empty_notebook_is_one_page_at_zero() {
        let nb = Notebook::new(1000, 4);
        assert!(nb.is_empty());
        assert_eq!(nb.page_count(), 1);
        assert_eq!(nb.last_page(), 0);
    }

    #[test]
    fn pages_grow_and_go_to_last_tracks_the_live_edge() {
        let mut nb = Notebook::new(1000, 4);
        push_dummy(&mut nb, Kind::User, 600);
        push_dummy(&mut nb, Kind::Reply, 900); // total 1500 -> 2 pages
        assert_eq!(nb.page_count(), 2);
        nb.go_to_last();
        assert_eq!(nb.page(), 1);
    }

    #[test]
    fn flip_clamps_at_both_ends() {
        let mut nb = Notebook::new(1000, 4);
        push_dummy(&mut nb, Kind::User, 2500); // 3 pages
        nb.go_to_last();
        assert_eq!(nb.page(), 2);
        assert!(!nb.flip(1)); // already at last: no change
        assert!(nb.flip(-1)); // -> page 1
        assert_eq!(nb.page(), 1);
        assert!(nb.flip(-5)); // clamps to 0
        assert_eq!(nb.page(), 0);
        assert!(!nb.flip(-1)); // already at 0
    }

    #[test]
    fn live_y_is_content_bottom_within_last_page() {
        let mut nb = Notebook::new(1000, 4);
        push_dummy(&mut nb, Kind::User, 600); // total 600, last page 0, live_y 600
        assert_eq!(nb.live_y_in_page(), 600);
        push_dummy(&mut nb, Kind::Reply, 900); // total 1500, last page 1 (top 1000), live_y 500
        assert_eq!(nb.live_y_in_page(), 500);
    }
}
