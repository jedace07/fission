//! Refined palette system and `egui` theming (including KDE `kdeglobals` detection).

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals};

use crate::style::{radius, size, space, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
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
    pub cond_color: Color32,
    pub act_color: Color32,
    pub group_color: Color32,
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
    Colors {
        canvas,
        panel,
        raised: mix(panel, text, 0.065),
        text,
        muted: mix(panel, text, 0.62),
        border: mix(panel, text, 0.14),
        accent,
        cond_color: if dark {
            Color32::from_rgb(138, 198, 242)
        } else {
            Color32::from_rgb(30, 102, 180)
        },
        act_color: if dark {
            Color32::from_rgb(154, 214, 152)
        } else {
            Color32::from_rgb(35, 128, 68)
        },
        group_color: if dark {
            Color32::from_rgb(233, 183, 102)
        } else {
            Color32::from_rgb(168, 102, 22)
        },
        dark,
    }
}

#[must_use]
pub fn resolve(kind: ThemeKind) -> Colors {
    match kind {
        ThemeKind::System => kde_colors().unwrap_or_else(|| resolve(ThemeKind::Charcoal)),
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
    style.animation_time = 0.14;

    style.visuals.panel_fill = colors.panel;
    style.visuals.window_fill = colors.panel;
    style.visuals.extreme_bg_color = colors.canvas;
    style.visuals.faint_bg_color = colors.raised;
    style.visuals.override_text_color = Some(colors.text);
    style.visuals.window_stroke = Stroke::new(1.0, colors.border);
    style.visuals.window_corner_radius = CornerRadius::same(radius::WINDOW);
    style.visuals.menu_corner_radius = CornerRadius::same(radius::CARD);

    style.visuals.selection.bg_fill = mix(colors.panel, colors.accent, 0.28);
    style.visuals.selection.stroke = Stroke::new(1.0, colors.accent);
    style.visuals.hyperlink_color = colors.accent;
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
    style.visuals.widgets.active.bg_fill = mix(colors.panel, colors.accent, 0.26);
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

    let mut group = "";
    let mut map = HashMap::new();
    for line in input.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            group = &line[1..line.len() - 1];
        } else if let Some((k, v)) = line.split_once('=') {
            map.insert(format!("{group}/{}", k.trim()), v.trim());
        }
    }

    let get = |g: &str, k: &str| -> Option<[u8; 3]> {
        let v = map.get(&format!("{g}/{k}"))?;
        let mut p = v.split(',').map(str::trim).map(str::parse::<u8>);
        Some([p.next()?.ok()?, p.next()?.ok()?, p.next()?.ok()?])
    };

    let panel = get("Colors:Window", "BackgroundNormal")?;
    let text = get("Colors:Window", "ForegroundNormal")?;
    let canvas = get("Colors:View", "BackgroundNormal").unwrap_or(panel);
    let accent = get("Colors:Selection", "BackgroundNormal").unwrap_or([136, 166, 243]);
    Some(make_palette(canvas, panel, text, accent))
}
