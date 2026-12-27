// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Lucide control icons, rasterized once per physical pixel size.

use std::collections::HashMap;

use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, Response, TextureHandle, TextureOptions, Ui, Vec2,
    emath::GuiRounding,
};
use resvg::{tiny_skia, usvg};

use crate::style::{size, space};

macro_rules! icons {
    ($($name:ident => $file:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($name,)*
        }

        impl Icon {
            const fn svg(self) -> &'static str {
                match self {
                    $(Self::$name => {
                        include_str!(concat!("../assets/icons/lucide/", $file, ".svg"))
                    })*
                }
            }

            #[cfg(test)]
            pub const ALL: &[Self] = &[$(Self::$name,)*];
        }
    };
}

icons! {
    Logo => "atom",
    Open => "folder-open",
    Right => "chevron-right",
    Down => "chevron-down",
    Fit => "scan",
    Minus => "minus",
    Plus => "plus",
    Close => "x",
    Play => "play",
    Pause => "pause",
    Volume => "volume-2",
    Muted => "volume-x",
    Image => "image",
    Alert => "circle-alert",
    Sound => "audio-lines",
    Overview => "layout-dashboard",
    Frame => "panels-top-left",
    Object => "shapes",
    Variable => "variable",
    Extension => "puzzle",
    Shader => "blend",
    References => "waypoints",
    Binary => "binary",
    Back => "arrow-left",
    Forward => "arrow-right",
    Search => "search",
    Visible => "eye",
    Hidden => "eye-off",
    StepBack => "step-back",
    StepForward => "step-forward",
    Loop => "repeat",
    Save => "download",
    Copy => "copy",
    Keyboard => "keyboard",
    Theme => "palette",
    Text => "type",
    Counter => "hash",
    Window => "app-window",
    Events => "list-tree",
    Backdrop => "square",
    Origin => "crosshair",
}

/// A square icon button whose label doubles as its tooltip.
pub fn button(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let response = ui.add(
        egui::Button::new("")
            .min_size(Vec2::splat(size::CONTROL))
            .selected(selected),
    );
    let color = if ui.is_enabled() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.5)
    };
    finish(ui, response, icon, label, size::ICON, color)
}

/// A borderless icon button for secondary actions inside compact surfaces.
pub fn small_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let side = size::SMALL_ICON + space::SM;
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::ZERO;
            ui.spacing_mut().interact_size = Vec2::ZERO;
            ui.add(
                egui::Button::new("")
                    .small()
                    .min_size(Vec2::splat(side))
                    .frame_when_inactive(false),
            )
        })
        .inner;
    let color = ui.visuals().text_color();
    finish(ui, response, icon, label, size::SMALL_ICON, color)
}

fn finish(
    ui: &Ui,
    response: Response,
    icon: Icon,
    label: &str,
    size: f32,
    color: Color32,
) -> Response {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    paint(ui.painter(), icon, response.rect.center(), size, color);
    response.on_hover_text(label)
}

#[derive(Clone, Default)]
struct IconTextures(HashMap<(Icon, u32), TextureHandle>);

/// Paints `icon` centered on `center`, tinted with `color`.
pub fn paint(painter: &egui::Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let scale = painter.pixels_per_point();
    let pixels = (size * scale).round().max(1.0) as u32;
    let Some(texture) = texture(painter.ctx(), icon, pixels) else {
        return;
    };

    // Align the bitmap to device pixels so thin strokes stay crisp.
    let extent = Vec2::splat(pixels as f32 / scale);
    let min = (center - extent / 2.0).round_to_pixels(scale);
    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    painter.image(texture, Rect::from_min_size(min, extent), uv, color);
}

fn texture(ctx: &egui::Context, icon: Icon, pixels: u32) -> Option<egui::TextureId> {
    let id = egui::Id::NULL;
    let key = (icon, pixels);
    let cached = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextures>(id)
            .0
            .get(&key)
            .map(TextureHandle::id)
    });
    if cached.is_some() {
        return cached;
    }

    // Rasterize and upload outside egui's memory lock.
    let handle = ctx.load_texture(
        format!("icon:{icon:?}:{pixels}"),
        rasterize(icon, pixels)?,
        TextureOptions::LINEAR,
    );
    let texture = handle.id();
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextures>(id)
            .0
            .insert(key, handle);
    });
    Some(texture)
}

fn rasterize(icon: Icon, pixels: u32) -> Option<ColorImage> {
    let svg = icon.svg().replace("currentColor", "#ffffff");
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(pixels, pixels)?;
    let transform = tiny_skia::Transform::from_scale(
        pixels as f32 / tree.size().width(),
        pixels as f32 / tree.size().height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_premultiplied(
        [pixels as usize; 2],
        pixmap.data(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{Icon, rasterize};

    #[test]
    fn every_icon_draws_something() {
        for icon in Icon::ALL {
            let image = rasterize(*icon, 18).expect("valid SVG");
            assert!(
                image.pixels().iter().any(|p| p.a() > 0),
                "{icon:?} is empty"
            );
        }
    }
}
