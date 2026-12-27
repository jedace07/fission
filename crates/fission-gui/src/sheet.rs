// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! A scrollable list of formatted events that stays fast with tens of thousands of lines.

use std::collections::HashSet;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use fission_core::Project;
use fission_core::ast::{Event, FrameEvents};
use fission_core::format::{EventRowKind, Names, event_lines, event_rows, format_event};

use crate::command::{Command, ViewCommand, ViewInput};
use crate::cx::Cx;
use crate::icons::{self, Icon};
use crate::place::{Place, QueryKind};
use crate::style::{radius, size, space, text};
use crate::theme::{self, Colors};
use crate::widgets;

const LINE: f32 = 18.0;
const PADDING: f32 = 7.0;
const GAP: f32 = 4.0;
const INDENT: f32 = 18.0;
/// Room for the event number.
const GUTTER: f32 = 52.0;
/// Room for `IF`, `AND`, `OR`, and `DO`.
const KEYWORD: f32 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Condition,
    /// An `OR` between two sets of conditions.
    Separator,
    Action,
}

struct Line {
    kind: LineKind,
    text: String,
}

enum Content {
    Group(String),
    Comment(Vec<String>),
    Event {
        /// Shown above the event, where it comes from or why it is listed.
        caption: Option<String>,
        lines: Vec<Line>,
    },
}

struct Block {
    frame: usize,
    event: usize,
    depth: usize,
    content: Content,
}

impl Block {
    fn new(names: &dyn Names, frame: usize, event: &Event, caption: Option<String>) -> Self {
        let formatted = event_lines(names, event);
        let conditions = formatted.conditions.into_iter().map(|c| Line {
            kind: if c.is_separator {
                LineKind::Separator
            } else {
                LineKind::Condition
            },
            text: c.text,
        });
        let actions = formatted.actions.into_iter().map(|text| Line {
            kind: LineKind::Action,
            text,
        });
        Self {
            frame,
            event: event.index,
            depth: 0,
            content: Content::Event {
                caption,
                lines: conditions.chain(actions).collect(),
            },
        }
    }

    fn matches(&self, needle: &str) -> bool {
        match &self.content {
            Content::Group(title) => widgets::matches(title, needle),
            Content::Comment(lines) => lines.iter().any(|l| widgets::matches(l, needle)),
            Content::Event { lines, .. } => lines.iter().any(|l| widgets::matches(&l.text, needle)),
        }
    }

    fn height(&self) -> f32 {
        match &self.content {
            Content::Group(_) => size::ROW,
            Content::Comment(lines) => lines.len().max(1) as f32 * LINE + PADDING * 2.0,
            Content::Event { caption, lines } => {
                let rows = lines.len().max(1) + usize::from(caption.is_some());
                rows as f32 * LINE + PADDING * 2.0
            }
        }
    }
}

/// Position of a visible block.
struct Placed {
    block: usize,
    top: f32,
    height: f32,
}

#[derive(Default)]
pub struct Sheet {
    blocks: Vec<Block>,
    /// Blocks left after filtering and collapsing, from top to bottom.
    placed: Vec<Placed>,
    /// Groups the user closed.
    collapsed: HashSet<usize>,
    filter: String,
    /// Characters in the longest line, counting indentation.
    width: f32,
    /// Event that was last scrolled to.
    revealed: Option<(usize, usize)>,
    /// The filter was dropped to show an event it had hidden.
    filter_cleared: bool,
}

impl Sheet {
    /// Lists all events of a sheet, nested in their groups, comments, and parents.
    pub fn of_sheet(names: &dyn Names, frame: usize, events: &FrameEvents) -> Self {
        let blocks = event_rows(events)
            .into_iter()
            .filter_map(|row| {
                let caption = match row.kind {
                    EventRowKind::GroupEnd => return None,
                    EventRowKind::GroupStart(title) => {
                        return Some(Block {
                            frame,
                            event: row.event_index,
                            depth: row.depth,
                            content: Content::Group(title),
                        });
                    }
                    EventRowKind::Comment(id) => {
                        let text = names.comment(id)?;
                        let lines = if text.is_empty() {
                            vec![String::new()]
                        } else {
                            text.lines().map(str::to_owned).collect()
                        };
                        return Some(Block {
                            frame,
                            event: row.event_index,
                            depth: row.depth,
                            content: Content::Comment(lines),
                        });
                    }
                    EventRowKind::Event => None,
                    EventRowKind::AfterChildren => Some("After the child events".into()),
                };
                let event = events.events.get(row.event_index)?;
                Some(Block {
                    depth: row.depth,
                    ..Block::new(names, frame, event, caption)
                })
            })
            .collect();
        Self::with_blocks(blocks)
    }

    /// Lists all events of a frame, nested in their groups and parents.
    pub fn of_frame(project: &Project, frame: usize) -> Self {
        let Some(source) = project.frames().get(frame) else {
            return Self::default();
        };
        Self::of_sheet(project, frame, &source.events)
    }

    /// Lists single events, each with a caption.
    pub fn of_events(
        project: &Project,
        events: impl IntoIterator<Item = (usize, usize, String)>,
    ) -> Self {
        let blocks = events
            .into_iter()
            .filter_map(|(frame, event, caption)| {
                let ev = project.frames().get(frame)?.events.events.get(event)?;
                Some(Block::new(project, frame, ev, Some(caption)))
            })
            .collect();
        Self::with_blocks(blocks)
    }

    fn with_blocks(blocks: Vec<Block>) -> Self {
        let mut sheet = Self {
            blocks,
            ..Self::default()
        };
        sheet.place();
        sheet
    }

    pub const fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }

    pub fn set_filter(&mut self, filter: &str) {
        let filter = filter.trim().to_lowercase();
        if filter != self.filter {
            self.filter = filter;
            self.place();
        }
    }

    /// Whether the filter was dropped since the last call, to show an event it had hidden.
    pub const fn filter_was_cleared(&mut self) -> bool {
        std::mem::replace(&mut self.filter_cleared, false)
    }

    /// Number of listed events that aren't groups or comments.
    pub fn event_count(&self) -> usize {
        self.placed
            .iter()
            .filter(|p| matches!(self.blocks[p.block].content, Content::Event { .. }))
            .count()
    }

    fn place(&mut self) {
        let shown = self.filtered();
        self.placed.clear();
        let (mut top, mut width) = (0.0, 0);
        // Depth of the collapsed group being skipped.
        let mut skipping: Option<usize> = None;
        for (index, block) in self.blocks.iter().enumerate() {
            if skipping.is_some_and(|depth| block.depth > depth) {
                continue;
            }
            skipping = None;
            if !shown[index] {
                continue;
            }
            if self.collapsed.contains(&index) {
                skipping = Some(block.depth);
            }
            match &block.content {
                Content::Event { lines, .. } => {
                    let longest = lines.iter().map(|l| l.text.chars().count()).max();
                    width = width.max(longest.unwrap_or(0) + block.depth * 3);
                }
                Content::Comment(lines) => {
                    let longest = lines.iter().map(|l| l.chars().count() + 3).max();
                    width = width.max(longest.unwrap_or(0) + block.depth * 3);
                }
                Content::Group(_) => {}
            }
            let height = block.height();
            self.placed.push(Placed {
                block: index,
                top,
                height,
            });
            top += height + GAP;
        }
        self.width = width as f32;
    }

    /// Which blocks match the filter or contain one that does.
    fn filtered(&self) -> Vec<bool> {
        if self.filter.is_empty() {
            return vec![true; self.blocks.len()];
        }
        let mut shown = vec![false; self.blocks.len()];
        // Walking backwards, the next block with a smaller depth is the parent.
        let mut child_depth = 0;
        for (index, block) in self.blocks.iter().enumerate().rev() {
            if block.depth < child_depth || block.matches(&self.filter) {
                shown[index] = true;
                child_depth = block.depth;
            }
        }
        shown
    }

    /// Makes sure `target` is listed, opening the groups around it.
    fn uncover(&mut self, target: (usize, usize)) -> Option<usize> {
        let find = |sheet: &Self| {
            sheet
                .placed
                .iter()
                .position(|p| sheet.key(p.block) == target)
        };
        if let Some(found) = find(self) {
            return Some(found);
        }
        let block = (0..self.blocks.len()).find(|b| self.key(*b) == target)?;
        self.filter_cleared = !self.filter.is_empty();
        self.filter.clear();
        let mut depth = self.blocks[block].depth;
        for index in (0..block).rev() {
            if self.blocks[index].depth < depth {
                depth = self.blocks[index].depth;
                self.collapsed.remove(&index);
            }
        }
        self.place();
        find(self)
    }

    fn key(&self, block: usize) -> (usize, usize) {
        let block = &self.blocks[block];
        (block.frame, block.event)
    }

    /// Shows the sheet with `selected` highlighted. Returns the event chosen by the user.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_>,
        selected: Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let (project, colors, place) = (cx.project, cx.colors, &*cx.place);
        self.show_with(ui, colors, cx.input, selected, |ui, key| {
            event_menu(ui, project, place, cx.commands, key);
        })
    }

    /// Shows the sheet without requiring a compiled [`Project`], invoking `context_menu` on right-click.
    pub fn show_with(
        &mut self,
        ui: &mut Ui,
        colors: Colors,
        input: &mut ViewInput,
        selected: Option<(usize, usize)>,
        mut context_menu: impl FnMut(&mut Ui, (usize, usize)),
    ) -> Option<(usize, usize)> {
        let mut chosen = self.step(input, selected);
        let current = chosen.or(selected);
        let reveal = current
            .filter(|_| current != self.revealed)
            .and_then(|target| self.uncover(target));
        self.revealed = current;

        let glyph = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(text::MONO), 'M'));
        let height = self.placed.last().map_or(0.0, |p| p.top + p.height);
        let mut toggled = None;
        egui::ScrollArea::both()
            .id_salt("event_sheet")
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                let width =
                    (self.width * glyph + GUTTER + KEYWORD + space::LG).max(ui.available_width());
                let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let place = |p: &Placed| {
                    let indent = self.blocks[p.block].depth as f32 * INDENT;
                    Rect::from_min_max(
                        area.min + vec2(indent, p.top),
                        pos2(area.right() - 1.0, area.top() + p.top + p.height),
                    )
                };
                if let Some(index) = reveal {
                    let mut rect = place(&self.placed[index]);
                    // Only the start matters horizontally.
                    rect.set_width(1.0);
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }

                let first = self
                    .placed
                    .partition_point(|p| p.top + p.height < viewport.top());
                for placed in &self.placed[first..] {
                    if placed.top > viewport.bottom() {
                        break;
                    }
                    let block = &self.blocks[placed.block];
                    let rect = place(placed);
                    let id = ui.scope_id().with(("event", placed.block));
                    match &block.content {
                        Content::Group(title) => {
                            let response = ui.interact(rect, id, Sense::click());
                            let open = !self.collapsed.contains(&placed.block);
                            paint_group(ui, rect, title, open, response.hovered(), colors);
                            response.widget_info(|| {
                                WidgetInfo::labeled(egui::Role::Button, true, title)
                            });
                            if widgets::activated(ui, &response) {
                                toggled = Some(placed.block);
                            }
                        }
                        Content::Comment(lines) => {
                            let response = ui.interact(rect, id, Sense::hover());
                            paint_comment(ui, rect, lines, colors);
                            response.widget_info(|| {
                                WidgetInfo::labeled(egui::Role::Label, true, lines.join("\n"))
                            });
                        }
                        Content::Event { caption, lines } => {
                            let response = ui.interact(rect, id, Sense::click());
                            let key = (block.frame, block.event);
                            let active = current == Some(key);
                            paint_card(ui, rect, active, response.hovered(), colors);
                            paint_event(ui, rect, block.event, caption.as_deref(), lines, colors);
                            response.widget_info(|| {
                                let label = format!("Event {}", block.event);
                                WidgetInfo::selected(egui::Role::ListItem, true, active, label)
                            });
                            if widgets::activated(ui, &response) || response.secondary_clicked() {
                                chosen = Some(key);
                            }
                            response.context_menu(|ui| context_menu(ui, key));
                        }
                    }
                }
            });

        if let Some(group) = toggled {
            if !self.collapsed.remove(&group) {
                self.collapsed.insert(group);
            }
            self.place();
        }
        if chosen.is_some() {
            // A click never needs scrolling.
            self.revealed = chosen;
        }
        chosen
    }

    /// Moves the selection with the arrow keys.
    fn step(
        &self,
        input: &mut ViewInput,
        selected: Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let next = input.take(ViewCommand::Next);
        if !next && !input.take(ViewCommand::Previous) {
            return None;
        }
        self.step_event(selected, next)
    }

    fn step_event(&self, selected: Option<(usize, usize)>, next: bool) -> Option<(usize, usize)> {
        let mut events = self
            .placed
            .iter()
            .filter(|p| matches!(self.blocks[p.block].content, Content::Event { .. }))
            .map(|p| self.key(p.block));
        let Some(selected) = selected else {
            return events.next();
        };
        let mut first = None;
        let mut prev = None;
        while let Some(key) = events.next() {
            if first.is_none() {
                first = Some(key);
            }
            if key == selected {
                return if next {
                    events.next().or(Some(key))
                } else {
                    prev.or(Some(key))
                };
            }
            prev = Some(key);
        }
        first
    }
}

fn event_menu(
    ui: &mut Ui,
    project: &Project,
    place: &Place,
    commands: &mut Vec<Command>,
    (frame, index): (usize, usize),
) {
    /// Longer menus would run off the screen.
    const MAX_OBJECTS: usize = 12;
    let Some(event) = project
        .frames()
        .get(frame)
        .and_then(|f| f.events.events.get(index))
    else {
        return;
    };
    if ui.button("Copy event").clicked() {
        commands.push(Command::Copy {
            text: format_event(project, event),
            what: "event",
        });
        ui.close();
    }
    let objects: Vec<_> = event
        .object_handles()
        .into_iter()
        .filter_map(|handle| project.object_by_handle(handle))
        .take(MAX_OBJECTS)
        .collect();
    if objects.is_empty() {
        return;
    }
    ui.separator();
    for object in objects {
        let handle = object.handle;
        ui.menu_button(&object.name, |ui| {
            if ui.button("Open object").clicked() {
                commands.push(Command::Go(place.with_object(handle)));
                ui.close();
            }
            if ui.button("Find references").clicked() {
                commands.push(Command::Go(
                    place.with_query(QueryKind::Object, handle.to_string()),
                ));
                ui.close();
            }
        });
    }
}

fn paint_group(ui: &Ui, rect: Rect, title: &str, open: bool, hovered: bool, colors: Colors) {
    let painter = ui.painter();
    if hovered {
        let fill = theme::mix(colors.canvas, colors.text, 0.06);
        painter.rect_filled(rect, radius::CONTROL, fill);
    }
    let icon = if open { Icon::Down } else { Icon::Right };
    icons::paint(
        painter,
        icon,
        pos2(rect.left() + 13.0, rect.center().y),
        size::SMALL_ICON,
        colors.muted,
    );
    painter.text(
        pos2(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(text::LABEL),
        colors.literal,
    );
}

fn paint_comment(ui: &Ui, rect: Rect, lines: &[String], colors: Colors) {
    let painter = ui.painter();
    let fill = theme::mix(colors.canvas, colors.panel, 0.45);
    let stroke = Stroke::new(1.0, colors.border.gamma_multiply(0.5));
    painter.rect(rect, radius::CONTROL, fill, stroke, StrokeKind::Inside);

    let mut y = rect.top() + PADDING;
    let left = rect.left() + PADDING + space::SM;
    let format = TextFormat {
        font_id: FontId::proportional(text::LABEL),
        color: colors.muted,
        italics: true,
        ..Default::default()
    };
    for line in lines {
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        let text = if line.is_empty() {
            "//".to_owned()
        } else {
            format!("// {line}")
        };
        job.append(&text, 0.0, format.clone());
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let top = y + (LINE - galley.size().y) / 2.0;
        painter.galley(pos2(left, top), galley, colors.muted);
        y += LINE;
    }
}

fn paint_card(ui: &Ui, rect: Rect, active: bool, hovered: bool, colors: Colors) {
    let base = theme::mix(colors.canvas, colors.panel, 0.75);
    let (fill, stroke) = if active {
        (
            theme::mix(base, colors.accent, 0.13),
            Stroke::new(1.0, colors.accent),
        )
    } else if hovered {
        (theme::mix(base, colors.text, 0.04), Stroke::NONE)
    } else {
        (base, Stroke::NONE)
    };
    ui.painter()
        .rect(rect, radius::CONTROL, fill, stroke, StrokeKind::Inside);
}

fn paint_event(
    ui: &Ui,
    rect: Rect,
    number: usize,
    caption: Option<&str>,
    lines: &[Line],
    colors: Colors,
) {
    let painter = ui.painter();
    let mut y = rect.top() + PADDING;
    let gutter_color = if colors.dark {
        colors.muted.gamma_multiply(0.85)
    } else {
        colors.muted
    };
    painter.text(
        pos2(rect.left() + GUTTER - 14.0, y + LINE / 2.0),
        Align2::RIGHT_CENTER,
        number.to_string(),
        FontId::monospace(text::CAPTION),
        gutter_color,
    );
    let left = rect.left() + GUTTER;
    if let Some(caption) = caption {
        painter.text(
            pos2(left, y + LINE / 2.0),
            Align2::LEFT_CENTER,
            caption,
            FontId::proportional(text::SMALL),
            colors.muted,
        );
        y += LINE;
    }

    let and_color = if colors.dark {
        colors.condition.gamma_multiply(0.85)
    } else {
        colors.condition
    };
    let mut after_separator = true;
    for line in lines {
        let (keyword, color) = match line.kind {
            LineKind::Condition if after_separator => ("IF", colors.condition),
            LineKind::Condition => ("AND", and_color),
            LineKind::Separator => ("", colors.muted),
            LineKind::Action => ("DO", colors.action),
        };
        after_separator = line.kind == LineKind::Separator;
        painter.text(
            pos2(left, y + LINE / 2.0),
            Align2::LEFT_CENTER,
            keyword,
            FontId::monospace(text::CAPTION),
            color,
        );
        let job = highlight(&line.text, colors);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let top = y + (LINE - galley.size().y) / 2.0;
        painter.galley(pos2(left + KEYWORD, top), galley, colors.text);
        y += LINE;
    }
}

/// Colors text literals and numbers without intermediate allocations.
fn highlight(line: &str, colors: Colors) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let plain = theme::mix(colors.muted, colors.text, 0.8);
    for_each_token(line, |token, kind| {
        let color = match kind {
            Token::Plain => plain,
            Token::Literal => colors.literal,
            Token::Number => colors.number,
        };
        job.append(token, 0.0, format_with(color));
    });
    job
}

fn format_with(color: Color32) -> TextFormat {
    TextFormat::simple(FontId::monospace(text::MONO), color)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Plain,
    Literal,
    Number,
}

/// Visits runs of literals, numbers, and plain text in `line` with zero allocations.
fn for_each_token<'a>(line: &'a str, mut visit: impl FnMut(&'a str, Token)) {
    let bytes = line.as_bytes();
    let (mut start, mut at) = (0, 0);
    while at < bytes.len() {
        let in_word = at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let (end, kind) = match bytes[at] {
            b'"' => (literal_end(bytes, at), Token::Literal),
            b'0'..=b'9' if !in_word => {
                let length = bytes[at..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'.')
                    .count();
                (at + length, Token::Number)
            }
            _ => {
                at += 1;
                continue;
            }
        };
        if start < at {
            visit(&line[start..at], Token::Plain);
        }
        visit(&line[at..end], kind);
        (start, at) = (end, end);
    }
    if start < line.len() {
        visit(&line[start..], Token::Plain);
    }
}

/// Position after the quote that closes the literal starting at `start`.
fn literal_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::{Block, Content, Line, LineKind, Sheet, Token, for_each_token};

    fn group(event: usize, depth: usize, title: &str) -> Block {
        Block {
            frame: 0,
            event,
            depth,
            content: Content::Group(title.into()),
        }
    }

    fn event(event: usize, depth: usize, text: &str) -> Block {
        let lines = vec![Line {
            kind: LineKind::Action,
            text: text.into(),
        }];
        Block {
            frame: 0,
            event,
            depth,
            content: Content::Event {
                caption: None,
                lines,
            },
        }
    }

    fn listed(sheet: &Sheet) -> Vec<usize> {
        sheet.placed.iter().map(|p| sheet.key(p.block).1).collect()
    }

    fn sample() -> Sheet {
        Sheet::with_blocks(vec![
            event(0, 0, "Start"),
            group(1, 0, "outer"),
            event(2, 1, "Skip"),
            group(3, 1, "inner"),
            event(4, 2, "Play sample"),
            group(6, 0, "other"),
            event(7, 1, "Skip"),
        ])
    }

    #[test]
    fn filtering_keeps_the_groups_around_a_match() {
        let mut sheet = sample();
        sheet.set_filter("SAMPLE");
        assert_eq!(listed(&sheet), [1, 3, 4]);
        assert_eq!(sheet.event_count(), 1);
        sheet.set_filter("");
        assert_eq!(listed(&sheet).len(), 7);
    }

    #[test]
    fn revealing_opens_collapsed_groups() {
        let mut sheet = sample();
        sheet.collapsed.extend([1, 5]);
        sheet.place();
        assert_eq!(listed(&sheet), [0, 1, 6]);
        assert_eq!(sheet.uncover((0, 4)), Some(4));
        assert_eq!(listed(&sheet), [0, 1, 2, 3, 4, 6]);
    }

    #[test]
    fn stepping_skips_groups_and_clamps_to_ends() {
        let sheet = sample();
        assert_eq!(sheet.step_event(None, true), Some((0, 0)));
        assert_eq!(sheet.step_event(Some((0, 0)), false), Some((0, 0)));
        assert_eq!(sheet.step_event(Some((0, 0)), true), Some((0, 2)));
        assert_eq!(sheet.step_event(Some((0, 2)), true), Some((0, 4)));
        assert_eq!(sheet.step_event(Some((0, 4)), false), Some((0, 2)));
        assert_eq!(sheet.step_event(Some((0, 7)), true), Some((0, 7)));
        assert_eq!(sheet.step_event(Some((0, 99)), true), Some((0, 0)));
    }

    #[test]
    fn splits_literals_and_numbers() {
        let collect = |line| {
            let mut out = Vec::new();
            for_each_token(line, |token, kind| out.push((token, kind)));
            out
        };
        assert_eq!(
            collect(r#"X1 = "a \" 2" + 3.5"#),
            [
                ("X1 = ", Token::Plain),
                (r#""a \" 2""#, Token::Literal),
                (" + ", Token::Plain),
                ("3.5", Token::Number),
            ]
        );
        assert_eq!(collect("\"é\\"), [("\"é\\", Token::Literal)]);
    }
}
