//! Icons for buttons and the tool navigation, from the Phosphor icon font
//! (assets/fonts/Phosphor.ttf, MIT licensed).
//!
//! The font is added as a fallback after the text font, so an icon can sit in any label.
//! Buttons made here show the icon but give screen readers the plain label only: the
//! icon's private-use character would otherwise be read out as part of the name.

use eframe::egui::{self, RichText, Widget, WidgetInfo};

pub const ARROW_CLOCKWISE: &str = "\u{E036}";
pub const ARROW_LEFT: &str = "\u{E058}";
pub const ARROW_RIGHT: &str = "\u{E06C}";
pub const ARROW_SQUARE_OUT: &str = "\u{E5DE}";
pub const ARROW_U_UP_LEFT: &str = "\u{E08A}";
pub const BROOM: &str = "\u{EC54}";
pub const BROWSER: &str = "\u{E0F4}";
pub const CARET_DOWN: &str = "\u{E136}";
pub const CHECK: &str = "\u{E182}";
pub const CLOCK: &str = "\u{E19A}";
pub const CLOCK_COUNTER_CLOCKWISE: &str = "\u{E1A0}";
pub const CODE: &str = "\u{E1BC}";
pub const COPY: &str = "\u{E1CA}";
pub const CROSSHAIR: &str = "\u{E1D6}";
pub const ERASER: &str = "\u{E21E}";
pub const FILE: &str = "\u{E230}";
pub const FILE_PDF: &str = "\u{E702}";
pub const FILE_XLS: &str = "\u{EB22}";
pub const FLOPPY_DISK: &str = "\u{E248}";
pub const FOLDER_OPEN: &str = "\u{E256}";
pub const LINK: &str = "\u{E2E2}";
pub const LINK_BREAK: &str = "\u{E2E4}";
pub const LIST_BULLETS: &str = "\u{E2F2}";
pub const LIST_CHECKS: &str = "\u{EADC}";
pub const MAGNIFYING_GLASS: &str = "\u{E30C}";
pub const PLUS_CIRCLE: &str = "\u{E3D6}";
pub const PERSON_ARMS_SPREAD: &str = "\u{ECFE}";
pub const STOP: &str = "\u{E46C}";
pub const TABLE: &str = "\u{E476}";
pub const TRASH: &str = "\u{E4A6}";
pub const X: &str = "\u{E4F6}";

const FONT_NAME: &str = "phosphor";

/// Adds the icon font as a fallback for proportional text.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(FONT_NAME.into(), egui::FontData::from_static(include_bytes!("../assets/fonts/Phosphor.ttf")).into());
    let proportional = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    // Second: after the text font, so ordinary letters still come from it.
    let at = proportional.len().min(1);
    proportional.insert(at, FONT_NAME.into());
    ctx.set_fonts(fonts);
}

/// A button (or selectable tab) with an icon before its label.
pub struct IconButton<'a> {
    icon: &'a str,
    label: &'a str,
    strong: bool,
    small: bool,
    selected: Option<bool>,
    min_height: f32,
    /// Show only the icon; the label is still the accessible name and the tooltip.
    icon_only: bool,
}

/// A button with an icon.
pub fn button<'a>(icon: &'a str, label: &'a str) -> IconButton<'a> {
    IconButton { icon, label, strong: false, small: false, selected: None, min_height: 0.0, icon_only: false }
}

/// A selectable tab with an icon, like `ui.selectable_label`.
pub fn tab<'a>(selected: bool, icon: &'a str, label: &'a str) -> IconButton<'a> {
    IconButton { selected: Some(selected), strong: true, ..button(icon, label) }
}

impl IconButton<'_> {
    /// Bold label, for a main action.
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    /// Small, like `ui.small_button`.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Only the icon is shown; the label becomes the tooltip (and stays the accessible name).
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }

    pub fn min_height(mut self, height: f32) -> Self {
        self.min_height = height;
        self
    }
}

impl Widget for IconButton<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let mut text = RichText::new(if self.icon_only { self.icon.to_string() } else { format!("{} {}", self.icon, self.label) });
        if self.strong {
            text = text.strong();
        }
        let mut btn = match self.selected {
            Some(selected) => egui::Button::selectable(selected, text),
            None => egui::Button::new(text),
        };
        if self.small {
            btn = btn.small();
        }
        if self.min_height > 0.0 {
            btn = btn.min_size(egui::vec2(0.0, self.min_height));
        }
        let mut response = btn.ui(ui);
        if self.icon_only {
            response = response.on_hover_text(self.label);
        }
        let (enabled, label) = (ui.is_enabled(), self.label.to_string());
        match self.selected {
            Some(selected) => response.widget_info(|| WidgetInfo::selected(egui::Role::Button, enabled, selected, &label)),
            None => response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, &label)),
        }
        response
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_font_has_every_icon() {
        // Each constant must be a glyph in the bundled font; check the font's cmap covers it.
        let font = include_bytes!("../assets/fonts/Phosphor.ttf");
        let source = include_str!("icons.rs");
        let codes: Vec<u32> = source
            .lines()
            .filter(|l| l.starts_with("pub const ") && l.contains("\\u{"))
            .map(|l| u32::from_str_radix(l.split("\\u{").nth(1).unwrap().split('}').next().unwrap(), 16).unwrap())
            .collect();
        assert!(codes.len() > 20);
        let face = ttf_cmap(font);
        for c in codes {
            assert!(face.contains(&c), "U+{c:X} is not in Phosphor.ttf");
        }
    }

    /// The code points a TrueType font's format-4 cmap maps to glyphs.
    fn ttf_cmap(d: &[u8]) -> std::collections::HashSet<u32> {
        let u16_at = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]) as usize;
        let u32_at = |o: usize| u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize;
        let tables = u16_at(4);
        let cmap = (0..tables).map(|i| 12 + 16 * i).find(|&r| &d[r..r + 4] == b"cmap").map(|r| u32_at(r + 8)).expect("cmap");
        let sub = (0..u16_at(cmap + 2))
            .map(|i| cmap + 4 + 8 * i)
            .find(|&r| u16_at(r) == 3 && u16_at(r + 2) == 1)
            .map(|r| cmap + u32_at(r + 4))
            .expect("unicode cmap");
        assert_eq!(u16_at(sub), 4);
        let segs = u16_at(sub + 6) / 2;
        let mut out = std::collections::HashSet::new();
        for k in 0..segs {
            let end = u16_at(sub + 14 + 2 * k);
            let start = u16_at(sub + 16 + 2 * segs + 2 * k);
            if start != 0xFFFF {
                out.extend(start as u32..=end as u32);
            }
        }
        out
    }
}
