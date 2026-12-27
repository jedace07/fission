// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Refined palette system and `egui` theming (including KDE `kdeglobals` detection).

use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals};

use serde::{Deserialize, Serialize};

use crate::style::{motion, radius, size, space, text};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeKind {
    #[default]
    System,
    Charcoal,
    Midnight,
    Sweet,
    Catppuccin,
    Nord,
    Paper,
}

impl ThemeKind {
    pub const ALL: [Self; 7] = [
        Self::System,
        Self::Charcoal,
        Self::Midnight,
        Self::Sweet,
        Self::Catppuccin,
        Self::Nord,
        Self::Paper,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Charcoal => "Charcoal",
            Self::Midnight => "Midnight",
            Self::Sweet => "Sweet",
            Self::Catppuccin => "Catppuccin",
            Self::Nord => "Nord",
            Self::Paper => "Paper",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub canvas: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub accent: Color32,
    /// Conditions in event sheets.
    pub condition: Color32,
    /// Actions in event sheets.
    pub action: Color32,
    /// Event group titles and text literals.
    pub literal: Color32,
    pub number: Color32,
    pub error: Color32,
    pub dark: bool,
}

#[must_use]
pub fn mix(a: Color32, b: Color32, amount: f32) -> Color32 {
    egui::lerp(egui::Rgba::from(a)..=egui::Rgba::from(b), amount).into()
}

fn is_dark(c: Color32) -> bool {
    u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b()) < 384
}

fn make_palette(canvas: [u8; 3], panel: [u8; 3], text: [u8; 3], accent: [u8; 3]) -> Colors {
    let canvas = Color32::from_rgb(canvas[0], canvas[1], canvas[2]);
    let panel = Color32::from_rgb(panel[0], panel[1], panel[2]);
    let text = Color32::from_rgb(text[0], text[1], text[2]);
    let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
    let dark = is_dark(panel);
    let pick = |on_dark: [u8; 3], on_light: [u8; 3]| {
        let [r, g, b] = if dark { on_dark } else { on_light };
        Color32::from_rgb(r, g, b)
    };
    Colors {
        canvas,
        panel,
        raised: mix(panel, text, 0.065),
        text,
        // Mixing is linear, so dark text on a light panel fades much faster than the reverse.
        muted: mix(panel, text, if dark { 0.68 } else { 0.86 }),
        border: mix(panel, text, 0.14),
        accent,
        condition: pick([138, 198, 242], [30, 102, 180]),
        action: pick([154, 214, 152], [35, 128, 68]),
        literal: pick([233, 190, 122], [150, 88, 12]),
        number: pick([214, 165, 232], [130, 62, 158]),
        error: pick([236, 132, 132], [186, 48, 48]),
        dark,
    }
}

#[must_use]
pub fn resolve(ctx: &egui::Context, kind: ThemeKind) -> Colors {
    match kind {
        ThemeKind::System => kde_colors().unwrap_or_else(|| {
            let fallback = match ctx.system_theme() {
                Some(egui::Theme::Light) => ThemeKind::Paper,
                Some(egui::Theme::Dark) | None => ThemeKind::Charcoal,
            };
            resolve(ctx, fallback)
        }),
        ThemeKind::Charcoal => {
            make_palette([22, 23, 27], [30, 31, 36], [232, 233, 237], [150, 188, 162])
        }
        ThemeKind::Midnight => {
            make_palette([15, 20, 31], [22, 28, 42], [224, 231, 244], [136, 166, 243])
        }
        ThemeKind::Sweet => {
            make_palette([20, 23, 35], [26, 29, 44], [214, 220, 232], [197, 114, 235])
        }
        ThemeKind::Catppuccin => {
            make_palette([24, 24, 37], [30, 30, 46], [205, 214, 244], [203, 166, 247])
        }
        ThemeKind::Nord => {
            make_palette([36, 42, 53], [46, 52, 64], [236, 239, 244], [136, 192, 208])
        }
        ThemeKind::Paper => make_palette(
            [242, 243, 246],
            [252, 252, 254],
            [36, 40, 48],
            [88, 103, 173],
        ),
    }
}

pub fn apply(ctx: &egui::Context, colors: Colors) {
    let mut style = egui::Style {
        visuals: if colors.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        },
        ..Default::default()
    };

    style.text_styles = [
        (TextStyle::Small, FontId::proportional(text::SMALL)),
        (TextStyle::Body, FontId::proportional(text::BODY)),
        (TextStyle::Button, FontId::proportional(text::BUTTON)),
        (TextStyle::Heading, FontId::proportional(text::HEADING)),
        (TextStyle::Monospace, FontId::monospace(text::MONO)),
    ]
    .into();

    style.spacing.item_spacing = egui::vec2(space::SM, space::SM);
    style.spacing.button_padding = egui::vec2(space::MD, 6.0);
    style.spacing.interact_size.y = size::CONTROL;
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.slider_width = 120.0;
    style.animation_time = motion::FADE_IN;

    style.visuals.panel_fill = colors.panel;
    style.visuals.window_fill = colors.panel;
    style.visuals.extreme_bg_color = colors.canvas;
    style.visuals.faint_bg_color = colors.raised;
    style.visuals.override_text_color = Some(colors.text);
    style.visuals.window_stroke = Stroke::new(1.0, colors.border);
    style.visuals.window_corner_radius = CornerRadius::same(radius::WINDOW);
    style.visuals.menu_corner_radius = CornerRadius::same(radius::CARD);

    style.visuals.selection.bg_fill = mix(
        colors.panel,
        colors.accent,
        if colors.dark { 0.18 } else { 0.24 },
    );
    style.visuals.selection.stroke = Stroke::new(1.0, colors.accent);
    style.visuals.hyperlink_color = colors.accent;
    style.visuals.handle_shape = egui::style::HandleShape::Circle;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors.border);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, colors.text);

    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(radius::CONTROL);
        widget.fg_stroke = Stroke::new(1.2, colors.text);
        widget.bg_stroke = Stroke::NONE;
        widget.bg_fill = colors.raised;
        widget.weak_bg_fill = colors.raised;
    }

    style.visuals.widgets.hovered.bg_fill = mix(colors.panel, colors.text, 0.12);
    style.visuals.widgets.hovered.weak_bg_fill = mix(colors.panel, colors.text, 0.12);
    style.visuals.widgets.active.bg_fill = mix(
        colors.panel,
        colors.accent,
        if colors.dark { 0.20 } else { 0.26 },
    );
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, colors.accent);

    if !colors.dark {
        style.visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0, mix(colors.panel, colors.text, 0.22));
    }

    ctx.set_global_style(style);
}

fn kde_colors() -> Option<Colors> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let input = std::fs::read_to_string(base.join("kdeglobals")).ok()?;
    parse_kde_colors(&input)
}

fn parse_kde_colors(input: &str) -> Option<Colors> {
    let mut group = "";
    let (mut panel, mut text, mut canvas, mut accent) = (None, None, None, None);
    for line in input.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            group = section;
        } else if let Some((k, v)) = line.split_once('=') {
            match (group, k.trim()) {
                ("Colors:Window", "BackgroundNormal") => panel = parse_rgb(v),
                ("Colors:Window", "ForegroundNormal") => text = parse_rgb(v),
                ("Colors:View", "BackgroundNormal") => canvas = parse_rgb(v),
                ("Colors:Selection", "BackgroundNormal") => accent = parse_rgb(v),
                _ => {}
            }
        }
    }

    let panel = panel?;
    let text = text?;
    let canvas = canvas.unwrap_or(panel);
    let accent = accent.unwrap_or([136, 166, 243]);
    Some(make_palette(canvas, panel, text, accent))
}

fn parse_rgb(value: &str) -> Option<[u8; 3]> {
    let mut parts = value.split(',').map(str::trim).map(str::parse::<u8>);
    Some([
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ])
}

#[cfg(test)]
mod tests {
    use eframe::egui::Color32;

    use super::parse_kde_colors;

    #[test]
    fn parses_kdeglobals_palette() {
        let ini = "\
[Colors:Window]
BackgroundNormal=30, 31, 36
ForegroundNormal=232,233,237

[Colors:View]
BackgroundNormal=22,23,27

[Colors:Selection]
BackgroundNormal=150,188,162
";
        let colors = parse_kde_colors(ini).expect("valid palette");
        assert_eq!(colors.panel, Color32::from_rgb(30, 31, 36));
        assert_eq!(colors.text, Color32::from_rgb(232, 233, 237));
        assert_eq!(colors.canvas, Color32::from_rgb(22, 23, 27));
        assert_eq!(colors.accent, Color32::from_rgb(150, 188, 162));
        assert!(parse_kde_colors("[Colors:Window]\nBackgroundNormal=1,2\n").is_none());
    }
}
