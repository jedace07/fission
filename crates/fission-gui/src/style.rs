//! Shared design tokens for `fission-gui` (spacing, margins, radii, typography).

use eframe::egui::Margin;

pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
}

pub mod margin {
    use super::Margin;

    pub const TOOLBAR: Margin = Margin::symmetric(14, 9);
    pub const STATUS_BAR: Margin = Margin::symmetric(14, 5);
    pub const SIDEBAR: Margin = Margin::same(12);
    pub const SECTION: Margin = Margin::symmetric(14, 12);
    pub const CONTENT: Margin = Margin::same(16);
}

pub mod radius {
    pub const CONTROL: u8 = 7;
    pub const CARD: u8 = 10;
    pub const WINDOW: u8 = 12;
}

pub mod size {
    pub const CONTROL: f32 = 30.0;
    pub const SIDEBAR_WIDTH: f32 = 224.0;
}

pub mod text {
    pub const CAPTION: f32 = 11.0;
    pub const SMALL: f32 = 12.0;
    pub const LABEL: f32 = 13.0;
    pub const BUTTON: f32 = 13.5;
    pub const BODY: f32 = 14.0;
    pub const HEADING: f32 = 20.0;
    pub const MONO: f32 = 12.5;
}
