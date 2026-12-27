// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! How an object appears before any event has run.

use eframe::egui::{
    self, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, epaint,
    pos2, vec2,
};
use fission_core::Project;
use fission_core::ast::{BackdropFill, BackdropShape, CounterDisplay, ObjectInfo, ObjectVisual};

use crate::cx::object_icon;
use crate::icons::{self, Icon};
use crate::images::ImageStore;
use crate::style::{radius, size, text};
use crate::theme::Colors;
use crate::viewport::Viewport;

/// Side of the box standing in for objects without a known appearance.
const PLACEHOLDER: f32 = 32.0;

pub enum Look {
    /// An image drawn around its hotspot. Holds the position in the image bank.
    Sprite(usize),
    Backdrop {
        image: usize,
        size: Vec2,
    },
    Shape {
        size: Vec2,
        shape: BackdropShape,
        border: Stroke,
        fill: Fill,
    },
    Text {
        text: String,
        font_size: f32,
        color: Color32,
        size: Vec2,
    },
    /// A number drawn with one image per character, ending at the object's position.
    Digits(Vec<usize>),
    Placeholder {
        icon: Icon,
        label: String,
        size: Vec2,
    },
}

pub enum Fill {
    None,
    Solid(Color32),
    Gradient {
        from: Color32,
        to: Color32,
        vertical: bool,
    },
    Tiled(usize),
}

impl Look {
    pub fn of(project: &Project, object: &ObjectInfo) -> Self {
        Self::known(project, object).unwrap_or_else(|| Self::Placeholder {
            icon: object_icon(object),
            label: object.name.clone(),
            size: Vec2::splat(PLACEHOLDER),
        })
    }

    /// The look of objects whose appearance is understood.
    pub fn known(project: &Project, object: &ObjectInfo) -> Option<Self> {
        let image = |handle: u16| project.image_index(u32::from(handle));
        let visual = object.visual.as_ref()?;
        Some(match visual {
            ObjectVisual::Active { .. } => Self::Sprite(image(visual.first_image()?)?),
            ObjectVisual::Backdrop {
                width,
                height,
                image: handle,
            } => Self::Backdrop {
                image: image(*handle)?,
                size: vec2(*width as f32, *height as f32),
            },
            ObjectVisual::QuickBackdrop {
                width,
                height,
                border_size,
                border_color,
                shape,
                fill,
            } => Self::Shape {
                size: vec2(*width as f32, *height as f32),
                shape: *shape,
                border: Stroke::new(f32::from(*border_size), color(*border_color)),
                fill: match *fill {
                    BackdropFill::None => Fill::None,
                    BackdropFill::Solid { color: c } => Fill::Solid(color(c)),
                    BackdropFill::Gradient { from, to, vertical } => Fill::Gradient {
                        from: color(from),
                        to: color(to),
                        vertical,
                    },
                    BackdropFill::Image { image: handle } => Fill::Tiled(image(handle)?),
                },
            },
            ObjectVisual::Text {
                width,
                height,
                font,
                color: c,
            } => Self::Text {
                text: object
                    .initial_paragraphs
                    .first()
                    .cloned()
                    .unwrap_or_default(),
                font_size: project
                    .font_by_handle(*font)
                    .map_or(16.0, |f| f.height as f32),
                color: color(*c),
                size: vec2(*width as f32, *height as f32),
            },
            ObjectVisual::Counter {
                display: CounterDisplay::Numbers,
                images,
                ..
            } => {
                let digits: Vec<usize> = object
                    .counter_initial
                    .unwrap_or(0)
                    .to_string()
                    .chars()
                    .filter_map(|c| images.get("0123456789-".find(c)?).copied())
                    .filter_map(image)
                    .collect();
                if digits.is_empty() {
                    return None;
                }
                Self::Digits(digits)
            }
            ObjectVisual::Counter {
                display: CounterDisplay::Animation,
                images,
                ..
            } => Self::Sprite(image(*images.first()?)?),
            ObjectVisual::Counter { width, height, .. } => Self::Placeholder {
                icon: Icon::Counter,
                label: object.name.clone(),
                size: vec2(*width as f32, *height as f32).max(Vec2::splat(8.0)),
            },
        })
    }

    pub const fn is_backdrop(&self) -> bool {
        matches!(self, Self::Backdrop { .. } | Self::Shape { .. })
    }

    /// Positions in the image bank of the images needed to draw this.
    pub fn images(&self) -> &[usize] {
        match self {
            Self::Sprite(image)
            | Self::Backdrop { image, .. }
            | Self::Shape {
                fill: Fill::Tiled(image),
                ..
            } => std::slice::from_ref(image),
            Self::Digits(images) => images,
            _ => &[],
        }
    }

    /// Area covered when placed at `at`. A guess until the images have loaded.
    pub fn bounds(&self, at: Pos2, project: &Project, images: &ImageStore) -> Rect {
        let image_size = |index: usize| {
            images.peek(index).map(|s| s.size).or_else(|| {
                let entry = &project.image_entries()[index];
                Some(vec2(f32::from(entry.width?), f32::from(entry.height?)))
            })
        };
        match self {
            Self::Sprite(image) => {
                let hotspot = images.peek(*image).map_or(Vec2::ZERO, |s| s.hotspot);
                let size = image_size(*image).unwrap_or(Vec2::splat(PLACEHOLDER));
                Rect::from_min_size(at - hotspot, size)
            }
            Self::Backdrop { image, size } => {
                Rect::from_min_size(at, image_size(*image).unwrap_or(*size))
            }
            Self::Shape { size, .. } | Self::Text { size, .. } | Self::Placeholder { size, .. } => {
                Rect::from_min_size(at, *size)
            }
            Self::Digits(digits) => {
                let size = digits
                    .iter()
                    .filter_map(|i| image_size(*i))
                    .fold(Vec2::ZERO, |sum, s| vec2(sum.x + s.x, sum.y.max(s.y)));
                Rect::from_min_size(at - size, size)
            }
        }
    }

    /// Draws this over `bounds`, given in content coordinates.
    pub fn paint(
        &self,
        painter: &Painter,
        view: &Viewport,
        bounds: Rect,
        images: &mut ImageStore,
        opacity: f32,
        colors: Colors,
    ) {
        let rect = view.to_screen(bounds);
        let tint = Color32::WHITE.gamma_multiply(opacity);
        match self {
            Self::Sprite(image) | Self::Backdrop { image, .. } => {
                if let Some(sprite) = images.get(*image) {
                    sprite.paint(painter, rect, tint);
                }
            }
            Self::Digits(digits) => {
                let mut left = bounds.left();
                for digit in digits {
                    let Some(sprite) = images.get(*digit) else {
                        continue;
                    };
                    let min = pos2(left, bounds.bottom() - sprite.size.y);
                    let digit = Rect::from_min_size(min, sprite.size);
                    sprite.paint(painter, view.to_screen(digit), tint);
                    left += sprite.size.x;
                }
            }
            Self::Shape {
                shape,
                border,
                fill,
                ..
            } => {
                paint_shape(painter, rect, *shape, fill, view.zoom, images, opacity);
                let border = Stroke::new(
                    border.width * view.zoom,
                    border.color.gamma_multiply(opacity),
                );
                paint_border(painter, rect, *shape, border);
            }
            Self::Text {
                text,
                font_size,
                color,
                ..
            } => paint_text(
                painter,
                rect,
                text,
                font_size * view.zoom,
                color.gamma_multiply(opacity),
            ),
            Self::Placeholder { icon, label, .. } => {
                paint_placeholder(painter, rect, *icon, label, opacity, colors);
            }
        }
    }
}

/// Converts a Windows `COLORREF`.
pub const fn color(value: u32) -> Color32 {
    let [r, g, b, _] = value.to_le_bytes();
    Color32::from_rgb(r, g, b)
}

fn paint_shape(
    painter: &Painter,
    rect: Rect,
    shape: BackdropShape,
    fill: &Fill,
    scale: f32,
    images: &mut ImageStore,
    opacity: f32,
) {
    if shape == BackdropShape::Line {
        return;
    }
    let ellipse = shape == BackdropShape::Ellipse;
    match fill {
        Fill::None => {}
        Fill::Solid(color) => {
            let color = color.gamma_multiply(opacity);
            if ellipse {
                painter.add(epaint::EllipseShape::filled(
                    rect.center(),
                    rect.size() / 2.0,
                    color,
                ));
            } else {
                painter.rect_filled(rect, 0.0, color);
            }
        }
        Fill::Gradient { from, to, vertical } => {
            if !rect.is_positive() {
                return;
            }
            let span = if *vertical {
                rect.height()
            } else {
                rect.width()
            };
            let blend = |p: Pos2| {
                let t = if *vertical {
                    (p.y - rect.top()) / span
                } else {
                    (p.x - rect.left()) / span
                };
                from.lerp_to_gamma(*to, t.clamp(0.0, 1.0))
                    .gamma_multiply(opacity)
            };
            painter.add(gradient(rect, ellipse, blend));
        }
        Fill::Tiled(image) => {
            if let Some(sprite) = images.get(*image) {
                let tint = Color32::WHITE.gamma_multiply(opacity);
                sprite.paint_tiled(painter, rect, scale, tint);
            }
        }
    }
}

/// A fan of triangles whose corners take their color from their position.
fn gradient(rect: Rect, ellipse: bool, color: impl Fn(Pos2) -> Color32) -> Shape {
    const SEGMENTS: u32 = 48;
    let outline: Vec<Pos2> = if ellipse {
        (0..SEGMENTS)
            .map(|i| {
                let angle = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
                rect.center() + rect.size() / 2.0 * Vec2::angled(angle)
            })
            .collect()
    } else {
        vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), color(rect.center()));
    for point in &outline {
        mesh.colored_vertex(*point, color(*point));
    }
    let count = outline.len() as u32;
    for i in 0..count {
        mesh.add_triangle(0, i + 1, (i + 1) % count + 1);
    }
    mesh.into()
}

fn paint_border(painter: &Painter, rect: Rect, shape: BackdropShape, border: Stroke) {
    if border.width <= 0.0 {
        return;
    }
    match shape {
        BackdropShape::Line => {
            painter.line_segment([rect.min, rect.max], border);
        }
        BackdropShape::Rectangle => {
            painter.rect_stroke(rect, 0.0, border, StrokeKind::Inside);
        }
        BackdropShape::Ellipse => {
            painter.add(epaint::EllipseShape::stroke(
                rect.center(),
                rect.size() / 2.0,
                border,
            ));
        }
    }
}

/// Draws text in the interface's font at the height of the original one.
fn paint_text(painter: &Painter, rect: Rect, text: &str, height: f32, color: Color32) {
    /// Smaller text is unreadable, and larger text would fill the glyph atlas.
    const SIZES: std::ops::Range<f32> = 4.0..220.0;
    /// A font's height includes the space above and below its letters.
    const LETTERS: f32 = 0.82;
    let size = (height * LETTERS).round();
    if text.is_empty() || !SIZES.contains(&size) {
        return;
    }
    let galley = painter.layout(
        text.to_owned(),
        FontId::proportional(size),
        color,
        rect.width().max(size),
    );
    painter
        .with_clip_rect(painter.clip_rect().intersect(rect.expand(size)))
        .galley(rect.min, galley, color);
}

fn paint_placeholder(
    painter: &Painter,
    rect: Rect,
    icon: Icon,
    label: &str,
    opacity: f32,
    colors: Colors,
) {
    /// Smaller boxes only show their outline.
    const ICON_ROOM: f32 = 22.0;
    const LABEL_ROOM: f32 = 40.0;
    let accent = colors.accent.gamma_multiply(opacity);
    painter.rect_filled(rect, radius::CONTROL, accent.gamma_multiply(0.14));
    painter.rect_stroke(
        rect,
        radius::CONTROL,
        Stroke::new(1.0, accent.gamma_multiply(0.7)),
        StrokeKind::Inside,
    );
    if rect.size().min_elem() >= ICON_ROOM {
        icons::paint(painter, icon, rect.center(), size::SMALL_ICON, accent);
    }
    if rect.size().min_elem() >= LABEL_ROOM {
        painter.text(
            rect.center_bottom() + vec2(0.0, 3.0),
            egui::Align2::CENTER_TOP,
            label,
            FontId::proportional(text::CAPTION),
            accent,
        );
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::Color32;

    #[test]
    fn colors_store_red_first() {
        assert_eq!(super::color(0x0030_20FF), Color32::from_rgb(255, 32, 48));
    }
}
