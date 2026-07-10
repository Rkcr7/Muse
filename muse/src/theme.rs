//! The reply theme: every text/syntax color and the text weight, configurable
//! from the WebUI (written to oracle.env, read here once at startup). Every
//! value falls back to the built-in palette, so an unconfigured install looks
//! exactly as it does today.
//!
//! Colors are entered as CSS-style hex ("#RRGGBB", "#RGB", or bare "RRGGBB")
//! and converted to the panel's RGB565. Two independent weight toggles let the
//! writer make body prose and/or code heavier (darker-reading on the color
//! panel), and a master switch turns all color off (everything black).

use crate::surface::{BLACK, BLUE, CYAN, FADED, GREEN, MAGENTA, ROSE, VIOLET};
use std::sync::OnceLock;

/// The resolved theme. `u16`s are RGB565, ready to hand to the surface.
pub struct Theme {
    pub text: u16,
    pub heading1: u16,
    pub heading2: u16,
    pub heading3: u16,
    pub keyword: u16,
    pub string: u16,
    pub number: u16,
    pub function: u16,
    pub comment: u16,
    pub bullet: u16,
    pub inline_code: u16,
    pub bold: u16,
    pub code_rule: u16,
    /// The reader's own question in the history view (distinct "ink" color).
    pub you: u16,
    /// Embolden body prose (double-strike → heavier, darker-reading text).
    pub bold_text: bool,
    /// Embolden syntax-colored code tokens.
    pub bold_tokens: bool,
    /// Master color switch. Off → every color resolves to `text` (mono look).
    pub colors_on: bool,
}

static THEME: OnceLock<Theme> = OnceLock::new();

/// The active theme, resolved from the environment on first use.
pub fn theme() -> &'static Theme {
    THEME.get_or_init(Theme::from_env)
}

impl Theme {
    fn from_env() -> Self {
        // Every role here paints glyphs or hairlines, never an area — so it cannot
        // dither, and a colour the panel can't hold in a stroke would come out as
        // near-white text. The config form only offers colours that read, but a
        // hand-edited oracle.env can say anything, so run the same guard the
        // diagram renderer uses on its strokes.
        let c = |key: &str, default: u16| -> u16 {
            std::env::var(key)
                .ok()
                .and_then(|v| parse_color(&v).or_else(|| crate::diagram::color_of(&v)))
                .map(crate::diagram::stroke_ink)
                .unwrap_or(default)
        };
        let colors_on = !matches!(
            std::env::var("MUSE_COLORS").ok().as_deref(),
            Some("off") | Some("0") | Some("no") | Some("false")
        );
        Theme {
            text: c("MUSE_COLOR_TEXT", BLACK),
            heading1: c("MUSE_COLOR_HEADING", BLUE),
            heading2: c("MUSE_COLOR_HEADING2", VIOLET),
            heading3: c("MUSE_COLOR_HEADING3", CYAN),
            keyword: c("MUSE_COLOR_KEYWORD", ROSE),
            string: c("MUSE_COLOR_STRING", GREEN),
            number: c("MUSE_COLOR_NUMBER", CYAN),
            function: c("MUSE_COLOR_FUNCTION", MAGENTA),
            comment: c("MUSE_COLOR_COMMENT", FADED),
            bullet: c("MUSE_COLOR_BULLET", BLUE),
            inline_code: c("MUSE_COLOR_INLINE_CODE", MAGENTA),
            bold: c("MUSE_COLOR_BOLD", ROSE),
            code_rule: c("MUSE_COLOR_CODE_RULE", VIOLET),
            you: c("MUSE_COLOR_YOU", ROSE),
            bold_text: env_flag_on("MUSE_BOLD_TEXT"),
            bold_tokens: env_flag_on("MUSE_BOLD_TOKENS"),
            colors_on,
        }
    }

    /// A hue resolved through the master switch: the real color when colors are
    /// on, else the plain text color (mono fallback).
    pub fn on(&self, color: u16) -> u16 {
        if self.colors_on {
            color
        } else {
            self.text
        }
    }
}

/// True when the env var is set to an affirmative value.
#[allow(dead_code)]
fn env_flag(key: &str) -> bool {
    matches!(
        std::env::var(key).ok().as_deref(),
        Some("1") | Some("on") | Some("true") | Some("yes")
    )
}

/// True UNLESS the env var is explicitly set to a negative value — i.e. the
/// feature is ON by default and only an explicit off/0/false/no disables it.
fn env_flag_on(key: &str) -> bool {
    !matches!(
        std::env::var(key).ok().as_deref(),
        Some("0") | Some("off") | Some("false") | Some("no")
    )
}

/// Parse "#RRGGBB" / "RRGGBB" / "#RGB" into RGB565. Returns None on garbage.
fn parse_color(s: &str) -> Option<u16> {
    let h = s.trim().trim_start_matches('#');
    let (r, g, b) = match h.len() {
        6 => (
            u8::from_str_radix(&h[0..2], 16).ok()?,
            u8::from_str_radix(&h[2..4], 16).ok()?,
            u8::from_str_radix(&h[4..6], 16).ok()?,
        ),
        3 => {
            let x = |c: &str| u8::from_str_radix(c, 16).ok().map(|v| v * 17);
            (x(&h[0..1])?, x(&h[1..2])?, x(&h[2..3])?)
        }
        _ => return None,
    };
    Some(rgb_to_565(r, g, b))
}

/// 8-bit RGB → RGB565.
fn rgb_to_565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) >> 3) << 11) | (((g as u16) >> 2) << 5) | ((b as u16) >> 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_forms() {
        assert_eq!(parse_color("#000000"), Some(0x0000));
        assert_eq!(parse_color("#FFFFFF"), Some(0xFFFF));
        assert_eq!(parse_color("0000FF"), Some(0x001F)); // pure blue
        assert_eq!(parse_color("#F00"), Some(0xF800)); // pure red (short form)
        assert_eq!(parse_color("nope"), None);
        assert_eq!(parse_color(""), None);
    }
}
