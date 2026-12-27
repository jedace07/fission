// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Design tokens shared by every component: spacing, sizes, radii, text, and motion.

use eframe::egui::Margin;

/// Gaps between and inside components, in points.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Inner margins of panels and floating surfaces.
pub mod margin {
    use super::Margin;

    pub const TOOLBAR: Margin = Margin::symmetric(14, 9);
    pub const STATUS_BAR: Margin = Margin::symmetric(16, 4);
    pub const SIDEBAR: Margin = Margin::same(10);
    pub const LIST: Margin = Margin::symmetric(10, 12);
    pub const SECTION: Margin = Margin::symmetric(14, 12);
    pub const CONTENT: Margin = Margin::same(16);
    pub const NOTICE: Margin = Margin::symmetric(12, 6);
    pub const OVERLAY: Margin = Margin::same(4);
    pub const DIALOG: Margin = Margin::same(20);
}

/// Corner radii, in points.
pub mod radius {
    /// Buttons, inputs, rows, and thumbnails.
    pub const CONTROL: u8 = 7;
    pub const BADGE: u8 = 6;
    /// Sections and notices.
    pub const CARD: u8 = 10;
    pub const WINDOW: u8 = 12;
}

/// Fixed component sizes, in points.
pub mod size {
    pub const CONTROL: f32 = 32.0;
    pub const ICON: f32 = 18.0;
    pub const SMALL_ICON: f32 = 15.0;
    pub const TOOLBAR: f32 = 52.0;
    pub const STATUS_BAR: f32 = 28.0;
    pub const SIDEBAR: f32 = 208.0;
    pub const LIST: f32 = 264.0;
    pub const INSPECTOR: f32 = 288.0;
    pub const ROW: f32 = 30.0;
    pub const BADGE: f32 = 20.0;
}

/// Font sizes, in points.
pub mod text {
    /// Uppercase labels above values and sections.
    pub const CAPTION: f32 = 11.0;
    pub const SMALL: f32 = 12.0;
    pub const LABEL: f32 = 13.0;
    pub const BUTTON: f32 = 13.5;
    pub const BODY: f32 = 14.0;
    pub const TITLE: f32 = 17.0;
    pub const HEADING: f32 = 22.0;
    pub const MONO: f32 = 12.5;
}

/// Animation and notification timing.
pub mod motion {
    use std::time::Duration;

    /// Fade-in of menus and tooltips, in seconds.
    pub const FADE_IN: f32 = 0.16;
    /// Closing is quicker than opening so dismissed elements get out of the way.
    pub const FADE_OUT: f32 = 0.1;
    pub const NOTICE: Duration = Duration::from_millis(2500);
    pub const ERROR_NOTICE: Duration = Duration::from_secs(6);
}
