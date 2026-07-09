//! The on-screen chrome: a slim persistent top bar with the Muse wordmark, a
//! page indicator, and tappable "New" and settings controls. Drawn on the
//! takeover framebuffer; the writing/reply area lives below `BAR_H`.

use crate::fb::SCREEN_H;
use crate::memory::SessionInfo;
use crate::script;
use crate::surface::{Surface, BLACK, WHITE};
use crate::typeset;
use ab_glyph::FontRef;

/// Height of the top bar in px. Content (writing + replies) starts below this.
pub const BAR_H: i32 = 96;
/// Top margin for content on a fresh page (just below the bar).
pub const CONTENT_TOP: i32 = BAR_H + 14;
/// Height of the bottom page-scrubber strip (shown only while browsing pages).
pub const SCRUBBER_H: i32 = 52;

/// Draw the bottom page scrubber (only while browsing saved pages): a track with
/// a marker at the current page and a "cur / total" label. Tapping anywhere on
/// the strip jumps to that page proportionally (handled by the caller).
pub fn draw_scrubber(surf: &mut Surface, font: &FontRef, cur: i32, total: i32) {
    let w = surf.w as i32;
    let sh = SCREEN_H as i32;
    let y0 = sh - SCRUBBER_H;
    surf.fill_rect(0, y0 as usize, surf.w, SCRUBBER_H as usize, WHITE);
    surf.fill_rect(0, y0 as usize, surf.w, 2, BLACK); // top rule
    let track_y = y0 + SCRUBBER_H / 2;
    surf.fill_rect(40, track_y as usize, (w - 200) as usize, 3, BLACK);
    if total > 1 {
        let frac = ((cur - 1).max(0) as f32) / ((total - 1) as f32);
        let mx = 40 + (frac * (w - 200) as f32) as i32;
        surf.fill_rect((mx - 6).max(0) as usize, (track_y - 16) as usize, 12, 32, BLACK);
    }
    let lbl = script::rasterize_line(font, &format!("{cur} / {total}"), 30.0);
    typeset::blit(surf, &lbl, w - 150, y0 + 10, BLACK, false);
}

/// A small pencil drawn with primitives (the handwriting fonts here have no
/// reliable pencil glyph, so a drawn shape can't turn into a tofu box). Used to
/// mark the reader's OWN words in the history view. Fits inside a `size`-tall
/// box whose top-left is (x, y).
pub fn draw_pencil(surf: &mut Surface, x: i32, y: i32, size: i32, color: u16) {
    let s = size.max(12);
    let r = (s / 8).max(2);
    // Diagonal wooden body: writing tip (lower-left) → back (upper-right).
    let (tx, ty) = (x + s / 6, y + s - s / 6);
    let (bx, by) = (x + s - s / 6, y + s / 6);
    surf.brush_line(tx, ty, bx, by, r, color);
    // Graphite point: a small solid cap at the tip.
    surf.stamp(tx, ty, r, color);
}

/// Tap-target regions the bar exposes, in screen pixels.
pub struct BarHit {
    pub undo: (i32, i32), // (x0, x1) of the "Undo" control
    pub new: (i32, i32),  // (x0, x1) of the "New" control
    pub menu: (i32, i32), // (x0, x1) of the settings control
}

impl BarHit {
    /// Is (x, y) a tap on the "Undo" control?
    pub fn hit_undo(&self, x: i32, y: i32) -> bool {
        y >= 0 && y < BAR_H && x >= self.undo.0 && x <= self.undo.1
    }
    /// Is (x, y) a tap on the "New conversation" control?
    pub fn hit_new(&self, x: i32, y: i32) -> bool {
        y >= 0 && y < BAR_H && x >= self.new.0 && x <= self.new.1
    }
    /// Is (x, y) a tap on the settings control?
    pub fn hit_menu(&self, x: i32, y: i32) -> bool {
        y >= 0 && y < BAR_H && x >= self.menu.0 && x <= self.menu.1
    }
}

/// Draw the top bar. `page_label` (e.g. "2 / 5") is shown centered when the
/// reader is browsing pages; pass None on the live page. Returns the tap regions.
pub fn draw_bar(surf: &mut Surface, font: &FontRef, page_label: Option<&str>) -> BarHit {
    let screen_w = surf.w;
    let w = screen_w as i32;
    // Bar background + a hairline rule beneath it.
    surf.fill_rect(0, 0, screen_w, BAR_H as usize, WHITE);
    surf.fill_rect(0, (BAR_H - 3) as usize, screen_w, 3, BLACK);

    // Wordmark, left — larger, bold.
    let mark = script::rasterize_line(font, "Muse", 58.0);
    typeset::blit(surf, &mark, 40, 16, BLACK, true);

    // Page indicator, centered.
    if let Some(label) = page_label {
        let pl = script::rasterize_line(font, label, 42.0);
        let cx = (w - pl.width as i32) / 2;
        typeset::blit(surf, &pl, cx, 24, BLACK, false);
    }

    // Rightmost: a drawn "menu" icon (three bars) — the Chats/menu button.
    // Drawn with rectangles so it never depends on a font glyph (no tofu).
    let menu_r = w - 40;
    let menu_w = 46usize;
    let menu_x0 = menu_r - menu_w as i32;
    for k in 0..3 {
        surf.fill_rect(menu_x0 as usize, (30 + k * 16) as usize, menu_w, 5, BLACK);
    }

    // "+ New" to the left of the menu icon.
    let new = script::rasterize_line(font, "+ New", 44.0);
    let new_r = menu_x0 - 44;
    let new_x0 = new_r - new.width as i32;
    typeset::blit(surf, &new, new_x0, 20, BLACK, false);

    // "Undo" to the left of "+ New".
    let undo = script::rasterize_line(font, "Undo", 44.0);
    let undo_r = new_x0 - 40;
    let undo_x0 = undo_r - undo.width as i32;
    typeset::blit(surf, &undo, undo_x0, 20, BLACK, false);

    BarHit {
        undo: (undo_x0 - 16, undo_r + 12),
        new: (new_x0 - 16, new_r + 10),
        menu: (menu_x0 - 18, menu_r + 18),
    }
}

/// Tap regions returned by the Chats drawer.
pub struct DrawerHits {
    /// (session id, y0, y1) for each visible chat row.
    pub rows: Vec<(u64, i32, i32)>,
    /// Left edge (x) of the right-hand "Delete" hit zone: a tap on a row at or
    /// past this x deletes that chat; to its left, the tap opens the chat.
    pub del_x: i32,
    /// Tap region (y0, y1) of the "▴ Newer" control, when not on the first page.
    pub prev: Option<(i32, i32)>,
    /// Tap region (y0, y1) of the "▾ More" control, when more chats exist.
    pub next: Option<(i32, i32)>,
}

/// Draw the Chats drawer — a panel over the page listing saved conversations
/// newest first, paginated by `page`. Returns tap regions. The caller snapshots
/// the page first and restores it when the drawer closes.
pub fn draw_drawer(
    surf: &mut Surface,
    font: &FontRef,
    sessions: &[SessionInfo],
    page: usize,
) -> DrawerHits {
    let w = surf.w as i32;
    let sh = SCREEN_H as i32;
    let panel_w = (w * 3 / 4).min(1160);
    let top = BAR_H;
    let hpanel = (sh - top) as usize;
    surf.fill_rect(0, top as usize, panel_w as usize, hpanel, WHITE);
    surf.fill_rect((panel_w - 4) as usize, top as usize, 4, hpanel, BLACK);

    let head = script::rasterize_line(font, "Chats", 52.0);
    typeset::blit(surf, &head, 44, top + 16, BLACK, true);
    let hint = script::rasterize_line(font, "tap to open  ·  Delete to remove  ·  tap right to close", 26.0);
    typeset::blit(surf, &hint, 46, top + 74, BLACK, false);
    surf.fill_rect(44, (top + 108) as usize, (panel_w - 88) as usize, 2, BLACK);

    let list_top = top + 124;
    let row_h = 88;
    let nav_h = 84; // reserve space at the bottom for the pager controls
    let per_page = (((sh - list_top - 20 - nav_h) / row_h).max(1)) as usize;

    // Right-hand "Delete" affordance, right-aligned on every row. Its left edge
    // (widened a little for an easy target) splits each row: tap right = delete,
    // tap left = open.
    let del = script::rasterize_line(font, "Delete", 30.0);
    let del_left = panel_w - 40 - del.width as i32;
    let del_x = del_left - 24;
    // Keep long titles from colliding with the Delete label.
    let title_max = (del_x - 56 - 16).max(120);

    let start = page * per_page;
    let mut y = list_top;
    let mut rows = Vec::new();
    for s in sessions.iter().skip(start).take(per_page) {
        let title = if s.title.trim().is_empty() { "(untitled)".to_string() } else { s.title.clone() };
        let t = script::rasterize_line(font, &clip_to(font, &title, 40.0, title_max), 40.0);
        typeset::blit(surf, &t, 56, y + 18, BLACK, false);
        // The tappable "Delete", right-aligned.
        typeset::blit(surf, &del, del_left, y + 26, BLACK, false);
        surf.fill_rect(44, (y + row_h - 1) as usize, (panel_w - 88) as usize, 1, BLACK);
        rows.push((s.id, y, y + row_h));
        y += row_h;
    }
    if sessions.is_empty() {
        let empty = script::rasterize_line(font, "No past chats yet.", 38.0);
        typeset::blit(surf, &empty, 56, y + 16, BLACK, false);
    }

    // Pager controls at the bottom: "▴ Newer" (left) and "▾ More" (right).
    let mut prev = None;
    let mut next = None;
    let nav_y = sh - nav_h + 12;
    let has_prev = page > 0;
    let has_next = sessions.len() > start + per_page;
    if has_prev || has_next {
        surf.fill_rect(44, (nav_y - 12) as usize, (panel_w - 88) as usize, 2, BLACK);
        // page counter
        let pages = (sessions.len() + per_page - 1) / per_page;
        let counter = script::rasterize_line(font, &format!("page {} / {}", page + 1, pages.max(1)), 30.0);
        let cx = (panel_w - counter.width as i32) / 2;
        typeset::blit(surf, &counter, cx, nav_y + 10, BLACK, false);
        if has_prev {
            let t = script::rasterize_line(font, "^ Newer", 34.0);
            typeset::blit(surf, &t, 56, nav_y + 8, BLACK, true);
            prev = Some((nav_y, nav_y + nav_h));
        }
        if has_next {
            let t = script::rasterize_line(font, "v More", 34.0);
            let x = panel_w - 56 - t.width as i32;
            typeset::blit(surf, &t, x, nav_y + 8, BLACK, true);
            next = Some((nav_y, nav_y + nav_h));
        }
    }

    DrawerHits { rows, del_x, prev, next }
}

/// Truncate `text` (with a trailing ellipsis) so it renders within `max_w` px at
/// size `px`. Used to keep long chat titles clear of the Delete label.
fn clip_to(font: &FontRef, text: &str, px: f32, max_w: i32) -> String {
    if script::measure(font, text, px) <= max_w as f32 {
        return text.to_string();
    }
    let mut s = String::new();
    for c in text.chars() {
        if script::measure(font, &format!("{s}{c}…"), px) > max_w as f32 {
            break;
        }
        s.push(c);
    }
    format!("{s}…")
}
