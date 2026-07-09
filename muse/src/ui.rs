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

/// Tap-target regions the bar exposes, in screen pixels.
pub struct BarHit {
    pub new: (i32, i32),  // (x0, x1) of the "New" control
    pub menu: (i32, i32), // (x0, x1) of the settings control
}

impl BarHit {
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

    BarHit {
        new: (new_x0 - 18, new_r + 10),
        menu: (menu_x0 - 18, menu_r + 18),
    }
}

/// Draw the Chats drawer — a panel over the page listing saved conversations,
/// newest first. Returns each row's (session id, y0, y1) for tap hit-testing.
/// The caller snapshots the page first and restores it when the drawer closes.
pub fn draw_drawer(surf: &mut Surface, font: &FontRef, sessions: &[SessionInfo]) -> Vec<(u64, i32, i32)> {
    let w = surf.w as i32;
    let sh = SCREEN_H as i32;
    let panel_w = (w * 3 / 4).min(1160);
    let top = BAR_H;
    let hpanel = (sh - top) as usize;
    // Panel background + a right border rule.
    surf.fill_rect(0, top as usize, panel_w as usize, hpanel, WHITE);
    surf.fill_rect((panel_w - 4) as usize, top as usize, 4, hpanel, BLACK);

    // Heading + a hint.
    let head = script::rasterize_line(font, "Chats", 52.0);
    typeset::blit(surf, &head, 44, top + 16, BLACK, true);
    let hint = script::rasterize_line(font, "tap a chat to open  ·  tap right to close", 26.0);
    typeset::blit(surf, &hint, 46, top + 74, BLACK, false);
    surf.fill_rect(44, (top + 108) as usize, (panel_w - 88) as usize, 2, BLACK);

    let mut y = top + 124;
    let row_h = 88;
    let mut hits = Vec::new();
    let max_rows = (((sh - y - 20) / row_h).max(1)) as usize;
    for s in sessions.iter().take(max_rows) {
        let title = if s.title.trim().is_empty() { "(untitled)".to_string() } else { s.title.clone() };
        let t = script::rasterize_line(font, &title, 40.0);
        typeset::blit(surf, &t, 56, y + 18, BLACK, false);
        surf.fill_rect(44, (y + row_h - 1) as usize, (panel_w - 88) as usize, 1, BLACK);
        hits.push((s.id, y, y + row_h));
        y += row_h;
    }
    if sessions.is_empty() {
        let empty = script::rasterize_line(font, "No past chats yet.", 38.0);
        typeset::blit(surf, &empty, 56, y + 16, BLACK, false);
    }
    hits
}
