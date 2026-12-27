// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Decodes images in the background and keeps the recently used ones as textures.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;

use eframe::egui::{
    self, ColorImage, Pos2, Rect, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode,
    Vec2,
};
use fission_core::Project;

const WORKERS: usize = 3;
/// Textures that are no longer visible are dropped once all of them take more than this.
const TEXTURE_BUDGET: usize = 512 * 1024 * 1024;
/// Caps the work of one frame, so a frame full of large images doesn't freeze the window.
const UPLOAD_BUDGET: usize = 32 * 1024 * 1024;

/// Repeats, so patterned backdrops can tile without extra geometry.
const TEXTURE_OPTIONS: TextureOptions = TextureOptions {
    magnification: TextureFilter::Nearest,
    minification: TextureFilter::Linear,
    wrap_mode: TextureWrapMode::Repeat,
    mipmap_mode: None,
};

/// A decoded image on the GPU.
#[derive(Clone)]
pub struct Sprite {
    texture: TextureHandle,
    /// Size in image pixels, which differs from the texture's when it was too large to upload.
    pub size: Vec2,
    pub hotspot: Vec2,
    pub action_point: Vec2,
}

impl Sprite {
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, tint: egui::Color32) {
        let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        painter.image(self.texture.id(), rect, uv, tint);
    }

    /// Fills `rect` with copies of the image, each drawn at `scale`.
    pub fn paint_tiled(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        scale: f32,
        tint: egui::Color32,
    ) {
        let repeats = rect.size() / (self.size * scale);
        let uv = Rect::from_min_size(Pos2::ZERO, repeats);
        painter.image(self.texture.id(), rect, uv, tint);
    }
}

enum Slot {
    Pending,
    Ready { sprite: Sprite, last_used: u64 },
    Failed,
}

struct Decoded {
    pixels: ColorImage,
    size: Vec2,
    hotspot: Vec2,
    action_point: Vec2,
}

/// Images waiting to be decoded. The latest request is served first, because it is the one most
/// likely to still be on screen.
#[derive(Default)]
struct Queue {
    state: Mutex<QueueState>,
    ready: Condvar,
}

#[derive(Default)]
struct QueueState {
    requests: Vec<usize>,
    closed: bool,
}

impl Queue {
    fn push(&self, index: usize) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.requests.push(index);
        self.ready.notify_one();
    }

    fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.closed = true;
        self.ready.notify_all();
    }

    fn pop(&self) -> Option<usize> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if state.closed {
                return None;
            }
            if let Some(index) = state.requests.pop() {
                return Some(index);
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

pub struct ImageStore {
    ctx: egui::Context,
    queue: Arc<Queue>,
    results: Receiver<(usize, Option<Decoded>)>,
    slots: HashMap<usize, Slot>,
    /// Decoded images that did not fit in the last frame's upload budget.
    waiting: Vec<(usize, Decoded)>,
    pending: usize,
    pass: u64,
}

impl ImageStore {
    pub fn new(ctx: &egui::Context, project: &Arc<Project>) -> Self {
        let queue = Arc::new(Queue::default());
        let (sender, results) = channel();
        let max_side = ctx.input(|i| i.max_texture_side);
        for _ in 0..WORKERS {
            let (project, queue, sender, ctx) = (
                Arc::clone(project),
                Arc::clone(&queue),
                sender.clone(),
                ctx.clone(),
            );
            thread::spawn(move || work(&project, &queue, &sender, &ctx, max_side));
        }
        Self {
            ctx: ctx.clone(),
            queue,
            results,
            slots: HashMap::new(),
            waiting: Vec::new(),
            pending: 0,
            pass: 0,
        }
    }

    /// Uploads finished images and drops unused ones. Call once per frame, before drawing.
    pub fn poll(&mut self) {
        self.pass += 1;
        while let Ok((index, decoded)) = self.results.try_recv() {
            self.pending -= 1;
            match decoded {
                Some(decoded) => self.waiting.push((index, decoded)),
                None => {
                    self.slots.insert(index, Slot::Failed);
                }
            }
        }

        let mut uploaded = 0;
        while uploaded < UPLOAD_BUDGET
            && let Some((index, decoded)) = self.waiting.pop()
        {
            uploaded += decoded.pixels.pixels().len() * 4;
            let sprite = Sprite {
                texture: self.ctx.load_texture(
                    format!("image:{index}"),
                    decoded.pixels,
                    TEXTURE_OPTIONS,
                ),
                size: decoded.size,
                hotspot: decoded.hotspot,
                action_point: decoded.action_point,
            };
            let last_used = self.pass;
            self.slots.insert(index, Slot::Ready { sprite, last_used });
        }
        if !self.waiting.is_empty() {
            self.ctx.request_repaint();
        }
        if uploaded > 0 {
            self.evict();
        }
    }

    fn evict(&mut self) {
        let mut idle: Vec<(u64, usize, usize)> = Vec::new();
        let mut total = 0;
        for (index, slot) in &self.slots {
            if let Slot::Ready { sprite, last_used } = slot {
                let bytes = sprite.texture.byte_size();
                total += bytes;
                if last_used + 1 < self.pass {
                    idle.push((*last_used, *index, bytes));
                }
            }
        }
        idle.sort_unstable();
        for (_, index, bytes) in idle {
            if total <= TEXTURE_BUDGET {
                break;
            }
            self.slots.remove(&index);
            total -= bytes;
        }
    }

    /// The image at `index` in the bank, or `None` while it loads.
    pub fn get(&mut self, index: usize) -> Option<&Sprite> {
        let slot = self.slots.entry(index).or_insert_with(|| {
            self.queue.push(index);
            self.pending += 1;
            Slot::Pending
        });
        match slot {
            Slot::Ready { sprite, last_used } => {
                *last_used = self.pass;
                Some(sprite)
            }
            Slot::Pending | Slot::Failed => None,
        }
    }

    /// Like [`get`](Self::get), without requesting the image.
    pub fn peek(&self, index: usize) -> Option<&Sprite> {
        match self.slots.get(&index) {
            Some(Slot::Ready { sprite, .. }) => Some(sprite),
            _ => None,
        }
    }

    pub fn has_failed(&self, index: usize) -> bool {
        matches!(self.slots.get(&index), Some(Slot::Failed))
    }

    /// Whether any requested image is still on its way.
    #[cfg(test)]
    pub const fn is_busy(&self) -> bool {
        self.pending > 0 || !self.waiting.is_empty()
    }
}

impl Drop for ImageStore {
    fn drop(&mut self) {
        self.queue.close();
    }
}

fn work(
    project: &Project,
    queue: &Queue,
    results: &Sender<(usize, Option<Decoded>)>,
    ctx: &egui::Context,
    max_side: usize,
) {
    while let Some(index) = queue.pop() {
        if results
            .send((index, decode(project, index, max_side)))
            .is_err()
        {
            return;
        }
        ctx.request_repaint();
    }
}

fn decode(project: &Project, index: usize, max_side: usize) -> Option<Decoded> {
    let image = project.decode_image_by_index(index).ok()?;
    let (width, height) = (image.width as usize, image.height as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let mut pixels = ColorImage::from_rgba_unmultiplied([width, height], &image.rgba);
    let step = width.max(height).div_ceil(max_side.max(1));
    if step > 1 {
        pixels = shrink(&pixels, step);
    }
    Some(Decoded {
        pixels,
        size: egui::vec2(width as f32, height as f32),
        hotspot: egui::vec2(f32::from(image.hotspot_x), f32::from(image.hotspot_y)),
        action_point: egui::vec2(f32::from(image.action_x), f32::from(image.action_y)),
    })
}

/// Keeps every `step`th pixel in both directions.
fn shrink(image: &ColorImage, step: usize) -> ColorImage {
    let [width, height] = image.resolution();
    let size = [width.div_ceil(step), height.div_ceil(step)];
    let pixels = (0..height)
        .step_by(step)
        .flat_map(|y| (0..width).step_by(step).map(move |x| (x, y)))
        .map(|(x, y)| image.pixels()[y * width + x])
        .collect();
    ColorImage::new(size, pixels)
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Color32, ColorImage};

    use super::shrink;

    #[test]
    fn shrinking_keeps_the_grid_aligned() {
        let pixels = (0..15).map(Color32::from_gray).collect();
        let small = shrink(&ColorImage::new([5, 3], pixels), 2);
        assert_eq!(small.resolution(), [3, 2]);
        let grays: Vec<u8> = small.pixels().iter().map(Color32::r).collect();
        assert_eq!(grays, [0, 2, 4, 10, 12, 14]);
    }
}
