// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reusable building blocks that give every panel the same look.

use std::borrow::Cow;

use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
};

use crate::command::{ViewCommand, ViewInput};
use crate::icons::{self, Icon};
use crate::style::{margin, motion, radius, size, space, text};
use crate::theme::{self, Colors};

/// A small uppercase label above a value or section.
pub fn caption(ui: &mut Ui, label: &str, colors: Colors) {
    ui.label(
        RichText::new(label.to_uppercase())
            .size(text::CAPTION)
            .color(colors.muted),
    );
}

/// Secondary text explaining what is next to it.
pub fn hint(ui: &mut Ui, label: &str, colors: Colors) {
    ui.label(RichText::new(label).size(text::LABEL).color(colors.muted));
}

/// A captioned card that groups related details.
pub fn section<R>(
    ui: &mut Ui,
    title: &str,
    colors: Colors,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    caption(ui, title, colors);
    ui.add_space(space::XS);
    // Recessed toward the canvas so raised controls inside keep their contrast.
    let inner = egui::Frame::new()
        .fill(theme::mix(colors.panel, colors.canvas, 0.5))
        .stroke(Stroke::new(1.0, colors.border.gamma_multiply(0.5)))
        .corner_radius(radius::CARD)
        .inner_margin(margin::SECTION)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner;
    ui.add_space(space::LG);
    inner
}

/// A compact pill holding a short fact.
pub fn badge(ui: &mut Ui, label: &str, colors: Colors) {
    pill(ui, label, colors.raised, colors.muted);
}

/// A pill that stands out from the plain ones.
pub fn accent_badge(ui: &mut Ui, label: &str, colors: Colors) {
    let fill = theme::mix(
        colors.panel,
        colors.accent,
        if colors.dark { 0.16 } else { 0.18 },
    );
    let fg = theme::mix(
        colors.accent,
        colors.text,
        if colors.dark { 0.72 } else { 0.35 },
    );
    pill(ui, label, fill, fg);
}

fn pill(ui: &mut Ui, label: &str, fill: Color32, color: Color32) {
    // Painted directly, because a label would grow to the height of the controls beside it.
    let font = FontId::proportional(text::CAPTION);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let desired = egui::vec2(galley.size().x + 14.0, size::BADGE);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, label));
    let painter = ui.painter();
    painter.rect_filled(rect, radius::BADGE, fill);
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// A row of mutually exclusive options on one shared backdrop. Returns true when it changed.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    selected: &mut T,
    options: impl IntoIterator<Item = (T, &'static str)>,
    colors: Colors,
) -> bool {
    let mut changed = false;
    // Options read left to right even inside a bar that is filled from the right.
    let mut options: Vec<_> = options.into_iter().collect();
    if ui.layout().prefer_right_to_left() {
        options.reverse();
    }
    egui::Frame::new()
        .fill(colors.raised)
        .corner_radius(radius::CONTROL + 2)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (value, label) in options {
                    let active = *selected == value;
                    let button = egui::Button::new(label)
                        .corner_radius(radius::CONTROL)
                        .min_size(egui::vec2(0.0, size::CONTROL - 6.0));
                    // The selected option is lifted off the track; the others show on hover.
                    let button = if active {
                        button.fill(ui.visuals().selection.bg_fill)
                    } else {
                        button.frame_when_inactive(false)
                    };
                    if ui.add(button).clicked() && !active {
                        *selected = value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// A search field with an icon and a clear button. Escape clears it.
pub fn filter_field(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    input: &mut ViewInput,
    colors: Colors,
) -> Response {
    let width = ui.available_width();
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .margin(egui::Margin {
                left: 30,
                right: 28,
                top: 7,
                bottom: 7,
            })
            .desired_width(width),
    );
    let center = egui::pos2(response.rect.left() + 17.0, response.rect.center().y);
    icons::paint(
        ui.painter(),
        Icon::Search,
        center,
        size::SMALL_ICON,
        colors.muted,
    );
    if !value.is_empty() {
        let side = size::SMALL_ICON + space::SM;
        let center = egui::pos2(response.rect.right() - 16.0, response.rect.center().y);
        let rect = Rect::from_center_size(center, Vec2::splat(side));
        let mut corner = ui.new_child(egui::UiBuilder::new().id_salt("clear").max_rect(rect));
        if icons::small_button(&mut corner, Icon::Close, "Clear").clicked() {
            value.clear();
        }
    }
    if input.take(ViewCommand::Filter) {
        response.request_focus();
    }
    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        value.clear();
    }
    response
}

/// Whether a custom `Sense::click()` widget was clicked or activated via Enter/Space while focused.
pub fn activated(ui: &Ui, response: &Response) -> bool {
    response.clicked()
        || (response.has_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space)))
}

/// Centered zero-match state for filtered lists, with a one-click reset button.
pub fn no_matches(ui: &mut Ui, filter: &mut String, noun: &str, colors: Colors) {
    ui.vertical_centered(|ui| {
        ui.add_space(space::XL);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
        icons::paint(
            ui.painter(),
            Icon::Search,
            rect.center(),
            28.0,
            colors.muted.gamma_multiply(0.75),
        );
        ui.add_space(space::XS);
        ui.label(RichText::new("No matches").size(text::BODY));
        let query = filter.trim();
        let detail = if query.is_empty() {
            format!("No {noun} match this filter.")
        } else {
            format!("No {noun} match \"{query}\".")
        };
        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            hint(ui, &detail, colors);
        });
        ui.add_space(space::SM);
        if ui.button("Clear filter").clicked() {
            filter.clear();
        }
    });
}
/// Whether `text` contains `needle`, which must already be lowercase.
pub fn matches(text: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if text.is_ascii() && needle.is_ascii() {
        let pat = needle.as_bytes();
        return text
            .as_bytes()
            .windows(pat.len())
            .any(|w| w.eq_ignore_ascii_case(pat));
    }
    text.to_lowercase().contains(needle)
}

/// One line of a [`list`].
pub struct Row<'a> {
    pub icon: Option<Icon>,
    pub label: Cow<'a, str>,
    /// Shown muted at the right edge.
    pub detail: Cow<'a, str>,
    /// Drawn weaker, for things that are hidden or unused.
    pub dimmed: bool,
}

impl<'a> Row<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>, detail: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon: None,
            label: label.into(),
            detail: detail.into(),
            dimmed: false,
        }
    }

    pub const fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub const fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

/// What happened to a [`list`] this pass.
#[derive(Default)]
pub struct ListOutcome {
    /// Row chosen by a click or the arrow keys.
    pub selected: Option<usize>,
    pub double_clicked: Option<usize>,
}

/// A virtualized list with one selected row, which stays in view when it changes elsewhere.
pub fn list<'a>(
    ui: &mut Ui,
    id: &str,
    count: usize,
    selected: Option<usize>,
    input: &mut ViewInput,
    colors: Colors,
    mut row: impl FnMut(usize) -> Row<'a>,
) -> ListOutcome {
    let mut outcome = ListOutcome::default();
    let step = if input.take(ViewCommand::Next) {
        1
    } else if input.take(ViewCommand::Previous) {
        -1
    } else {
        0
    };
    if step != 0 && count > 0 {
        let target = selected.map_or(0, |s| s.saturating_add_signed(step).min(count - 1));
        outcome.selected = Some(target);
    }

    let current = outcome.selected.or(selected);
    let memory = ui.make_persistent_id((id, "revealed"));
    let revealed = ui.data(|d| d.get_temp::<Option<usize>>(memory));
    let reveal = current.filter(|_| revealed != Some(current));

    let stride = size::ROW + 2.0;
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            ui.set_height(stride * count as f32);
            let origin = ui.max_rect().min;
            let width = ui.available_width();
            let row_rect = |index: usize| {
                let min = origin + egui::vec2(0.0, stride * index as f32);
                Rect::from_min_size(min, egui::vec2(width, size::ROW))
            };
            if let Some(index) = reveal {
                ui.scroll_to_rect(row_rect(index), None);
            }

            let first = (viewport.top() / stride).floor().max(0.0) as usize;
            let last = ((viewport.bottom() / stride).ceil() as usize).min(count);
            for index in first..last {
                let response = ui.interact(
                    row_rect(index),
                    ui.scope_id().with((id, index)),
                    Sense::click(),
                );
                let content = row(index);
                paint_row(ui, &response, &content, current == Some(index), colors);
                if activated(ui, &response) {
                    outcome.selected = Some(index);
                }
                if response.double_clicked() {
                    outcome.double_clicked = Some(index);
                }
            }
        });
    ui.data_mut(|d| d.insert_temp(memory, outcome.selected.or(selected)));
    outcome
}

/// Paints a selectable row, eliding the label before it reaches the detail.
pub fn paint_row(ui: &Ui, response: &Response, row: &Row<'_>, active: bool, colors: Colors) {
    let rect = response.rect;
    response.widget_info(|| {
        WidgetInfo::selected(egui::Role::ListItem, ui.is_enabled(), active, &*row.label)
    });
    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            radius::CONTROL,
            theme::mix(
                colors.panel,
                colors.accent,
                if colors.dark { 0.18 } else { 0.24 },
            ),
        );
    } else if response.hovered() {
        painter.rect_filled(
            rect,
            radius::CONTROL,
            theme::mix(colors.panel, colors.text, 0.07),
        );
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            radius::CONTROL,
            Stroke::new(1.0, colors.accent),
            egui::StrokeKind::Inside,
        );
    }

    let color = match (active, row.dimmed) {
        (true, _) => colors.text,
        (false, false) => theme::mix(colors.muted, colors.text, 0.6),
        (false, true) if colors.dark => colors.muted.gamma_multiply(0.82),
        (false, true) => colors.muted,
    };
    let mut left = rect.left() + 10.0;
    if let Some(icon) = row.icon {
        let center = egui::pos2(left + size::SMALL_ICON / 2.0, rect.center().y);
        let tint = if active { colors.accent } else { colors.muted };
        icons::paint(painter, icon, center, size::SMALL_ICON, tint);
        left += size::SMALL_ICON + space::SM;
    }

    let mut right = rect.right() - 10.0;
    if !row.detail.is_empty() {
        let drawn = painter.text(
            egui::pos2(right, rect.center().y),
            Align2::RIGHT_CENTER,
            &*row.detail,
            FontId::proportional(text::CAPTION),
            colors.muted,
        );
        right = drawn.left() - space::SM;
    }
    elided_text(ui, &row.label, left, right, rect.center().y, color);
}

/// Paints one line between `left` and `right`, ending in an ellipsis when it doesn't fit.
fn elided_text(ui: &Ui, label: &str, left: f32, right: f32, y: f32, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        FontId::proportional(text::LABEL),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let position = egui::pos2(left, y - galley.size().y / 2.0);
    ui.painter().galley(position, galley, color);
}

/// A label and value on one line of a two-column grid.
pub fn property(ui: &mut Ui, label: &str, value: impl Into<String>, colors: Colors) {
    ui.label(RichText::new(label).size(text::LABEL).color(colors.muted));
    ui.add(egui::Label::new(RichText::new(value).size(text::LABEL)).wrap());
    ui.end_row();
}

pub fn property_grid(ui: &mut Ui, id: &str, add_rows: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([space::LG, 6.0])
        .show(ui, add_rows);
}

/// A centered icon, title, and explanation for a view with nothing to show.
pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, detail: &str, colors: Colors) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.36).max(space::XL));
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
        icons::paint(
            ui.painter(),
            icon,
            rect.center(),
            36.0,
            colors.muted.gamma_multiply(0.7),
        );
        ui.add_space(space::SM);
        ui.label(RichText::new(title).size(text::TITLE));
        hint(ui, detail, colors);
    });
}

/// Opacity of an element that appears at once and fades out briefly after it is hidden.
pub fn fade_out(ctx: &egui::Context, id: egui::Id, visible: bool) -> f32 {
    let (target, duration) = if visible {
        (1.0, 0.0)
    } else {
        (0.0, motion::FADE_OUT)
    };
    ctx.animate_value_with_time(id, target, duration)
}

pub fn file_size(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < KIB * KIB {
        format!("{:.0} KB", bytes / KIB)
    } else {
        format!("{:.1} MB", bytes / KIB / KIB)
    }
}

/// `1 event` or `12,345 events`.
pub fn counted(value: usize, noun: &str) -> String {
    let plural = if value == 1 { "" } else { "s" };
    format!("{} {noun}{plural}", count(value))
}

/// `12,345` rather than `12345`.
pub fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{count, counted, file_size, matches};

    #[test]
    fn formats_numbers() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1000), "1,000");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(counted(1, "event"), "1 event");
        assert_eq!(counted(1200, "event"), "1,200 events");
        assert_eq!(file_size(512), "512 B");
        assert_eq!(file_size(1_572_864), "1.5 MB");
    }

    #[test]
    fn matches_case_insensitively() {
        assert!(matches("PlayerSprite", ""));
        assert!(matches("PlayerSprite", "sprite"));
        assert!(!matches("Hi", "longer"));
        assert!(matches("CaféMenu", "café"));
        assert!(!matches("Player", "enemy"));
    }
}
