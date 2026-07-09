//! The on-screen chrome: a slim persistent top bar with the Muse wordmark, a
//! page indicator, and tappable "New" and settings controls. Drawn on the
//! takeover framebuffer; the writing/reply area lives below `BAR_H`.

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
