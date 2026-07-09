//! The on-screen chrome: a slim persistent top bar with the Muse wordmark, a
//! page indicator, and tappable "New" and settings controls. Drawn on the
//! takeover framebuffer; the writing/reply area lives below `BAR_H`.

use crate::script;
use crate::surface::{Surface, BLACK, WHITE};
use crate::typeset;
use ab_glyph::FontRef;

/// Height of the top bar in px. Content (writing + replies) starts below this.
pub const BAR_H: i32 = 84;
/// Top margin for content on a fresh page (just below the bar).
pub const CONTENT_TOP: i32 = BAR_H + 12;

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
    surf.fill_rect(0, (BAR_H - 2) as usize, screen_w, 2, BLACK);

    // Wordmark, left.
    let mark = script::rasterize_line(font, "Muse", 46.0);
    typeset::blit(surf, &mark, 36, 18, BLACK, true);

    // Page indicator, centered (only while browsing).
    if let Some(label) = page_label {
        let pl = script::rasterize_line(font, label, 30.0);
        let cx = (w - pl.width as i32) / 2;
        typeset::blit(surf, &pl, cx, 28, BLACK, false);
    }

    // Right-aligned controls: "＋ New"  then  a settings dot-menu "•••".
    let menu_r = w - 40;
    let menu = script::rasterize_line(font, "\u{2699}", 34.0); // gear ⚙ (falls to a box if absent)
    let menu_x0 = menu_r - menu.width as i32;
    typeset::blit(surf, &menu, menu_x0, 24, BLACK, false);

    let new = script::rasterize_line(font, "+ New", 34.0);
    let new_r = menu_x0 - 40;
    let new_x0 = new_r - new.width as i32;
    typeset::blit(surf, &new, new_x0, 24, BLACK, false);

    BarHit {
        new: (new_x0 - 16, new_r + 8),
        menu: (menu_x0 - 16, menu_r + 8),
    }
}
