//! The conversation notebook: a stack of rendered blocks (one per turn-part —
//! your ink, or Muse's reply) flowed top-to-bottom into a tall virtual canvas,
//! viewed one fixed-height page at a time. This module is the PURE layout core:
//! page counting, offsets, clamping, and viewport composition. It owns no
//! pixels and no device state — the renderer keeps the block bitmaps and uses
//! `compose()` to know which slice of which block to blit where. Kept pure so
//! the layout math (where the correctness risk lives) is fully unit-tested on
//! the host, independent of the e-ink engine.

/// Which side of the conversation a block belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The writer's own handwriting (frozen after commit).
    User,
    /// Muse's reply, rendered in the reply font(s).
    Reply,
}

/// One turn-part in the notebook. Pixels live in the renderer, keyed by the
/// block's index; here we only need its kind and rendered height in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub height: i32,
}

/// One blit instruction produced by `compose`: copy rows
/// `[src_y, src_y + h)` of block `block` to viewport rows `[dst_y, dst_y + h)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub block: usize,
    pub src_y: i32,
    pub dst_y: i32,
    pub h: i32,
}

/// Total canvas height in pixels = the sum of every block's height.
/// Summed in i64 with saturating adds and clamped to i32 so a very long
/// conversation can't overflow (debug panic / release wrap).
pub fn total_height(blocks: &[Block]) -> i32 {
    let sum = blocks.iter().fold(0i64, |acc, b| acc.saturating_add(b.height as i64));
    sum.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// How many fixed-height pages the canvas spans (always at least one).
/// The round-up add is done in i64 so `total + screen_h` can't overflow.
pub fn page_count(total: i32, screen_h: i32) -> i32 {
    debug_assert!(screen_h > 0);
    if total <= 0 {
        return 1;
    }
    let count = (total as i64 + screen_h as i64 - 1) / screen_h as i64;
    count.min(i32::MAX as i64) as i32
}

/// Pixel offset (canvas top → viewport top) for a given page index.
pub fn offset_for_page(page: i32, screen_h: i32) -> i32 {
    page.max(0) * screen_h
}

/// Clamp a page index into `[0, count - 1]`.
pub fn clamp_page(page: i32, count: i32) -> i32 {
    page.clamp(0, (count - 1).max(0))
}

/// The last (live) page index for a canvas of `total` height.
pub fn last_page(total: i32, screen_h: i32) -> i32 {
    page_count(total, screen_h) - 1
}

/// Which block slices fill the viewport `[offset, offset + screen_h)`.
/// A block straddling the viewport boundary yields a partial slice; a block
/// straddling a page boundary is handled naturally because each page is just a
/// different `offset`. Emits spans in top-to-bottom draw order.
pub fn compose(blocks: &[Block], offset: i32, screen_h: i32) -> Vec<Span> {
    let view_top = offset;
    let view_bot = offset + screen_h;
    let mut spans = Vec::new();
    let mut block_top = 0;
    for (i, b) in blocks.iter().enumerate() {
        let block_bot = block_top + b.height;
        let vis_top = block_top.max(view_top);
        let vis_bot = block_bot.min(view_bot);
        if vis_bot > vis_top {
            spans.push(Span {
                block: i,
                src_y: vis_top - block_top,
                dst_y: vis_top - view_top,
                h: vis_bot - vis_top,
            });
        }
        block_top = block_bot;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(h: i32) -> Block {
        Block { kind: Kind::User, height: h }
    }
    fn r(h: i32) -> Block {
        Block { kind: Kind::Reply, height: h }
    }

    #[test]
    fn total_height_sums_blocks() {
        assert_eq!(total_height(&[u(100), r(250), u(50)]), 400);
        assert_eq!(total_height(&[]), 0);
    }

    #[test]
    fn page_count_rounds_up_and_is_at_least_one() {
        assert_eq!(page_count(0, 1000), 1);
        assert_eq!(page_count(1000, 1000), 1);
        assert_eq!(page_count(1001, 1000), 2);
        assert_eq!(page_count(2500, 1000), 3);
    }

    #[test]
    fn clamp_and_last_page() {
        assert_eq!(clamp_page(-3, 4), 0);
        assert_eq!(clamp_page(9, 4), 3);
        assert_eq!(clamp_page(2, 4), 2);
        assert_eq!(last_page(2500, 1000), 2);
        assert_eq!(last_page(0, 1000), 0);
    }

    #[test]
    fn offset_for_page_is_page_times_screen() {
        assert_eq!(offset_for_page(0, 1000), 0);
        assert_eq!(offset_for_page(2, 1000), 2000);
        assert_eq!(offset_for_page(-1, 1000), 0);
    }

    #[test]
    fn compose_single_block_fully_visible() {
        let spans = compose(&[u(300)], 0, 1000);
        assert_eq!(spans, vec![Span { block: 0, src_y: 0, dst_y: 0, h: 300 }]);
    }

    #[test]
    fn compose_stacks_blocks_top_to_bottom() {
        // 100 + 200 within a 1000-tall page: both fully visible, stacked.
        let spans = compose(&[u(100), r(200)], 0, 1000);
        assert_eq!(
            spans,
            vec![
                Span { block: 0, src_y: 0, dst_y: 0, h: 100 },
                Span { block: 1, src_y: 0, dst_y: 100, h: 200 },
            ]
        );
    }

    #[test]
    fn compose_slices_a_block_straddling_the_page_boundary() {
        // One 1500-tall block, 1000-tall pages.
        // Page 0 (offset 0): rows [0,1000) of the block.
        let p0 = compose(&[r(1500)], 0, 1000);
        assert_eq!(p0, vec![Span { block: 0, src_y: 0, dst_y: 0, h: 1000 }]);
        // Page 1 (offset 1000): rows [1000,1500) land at the top of the view.
        let p1 = compose(&[r(1500)], 1000, 1000);
        assert_eq!(p1, vec![Span { block: 0, src_y: 1000, dst_y: 0, h: 500 }]);
    }

    #[test]
    fn compose_second_page_of_stacked_blocks() {
        // Blocks 600 + 800 = 1400 total; page 1 (offset 1000) shows the tail of
        // block 1 only: it spans canvas rows [600,1400), so rows [1000,1400)
        // are visible → src_y 400, dst_y 0, h 400.
        let spans = compose(&[u(600), r(800)], 1000, 1000);
        assert_eq!(spans, vec![Span { block: 1, src_y: 400, dst_y: 0, h: 400 }]);
    }

    #[test]
    fn compose_empty_canvas_is_empty() {
        assert_eq!(compose(&[], 0, 1000), vec![]);
    }
}
