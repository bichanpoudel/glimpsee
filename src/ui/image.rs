use super::{Fit, paint, theme};
use eframe::egui::{
    self, ColorImage, Context, Rect, Sense, TextureFilter, TextureHandle, TextureOptions, Ui, Vec2,
    vec2,
};
use glimpsee::loader::image::{Frame, ImageDoc};
use std::time::Duration;

pub struct ImageView {
    texture: TextureHandle,
    /// Empty for still images: their pixels live only in the texture.
    frames: Vec<Frame>,
    frame: usize,
    next_at: f64,
    pub original: [u32; 2],
    pub downscaled: bool,
    pub fit: Fit,
    /// Screen pixels per image pixel.
    pub zoom: f32,
    pub turns: u8,
    pan: Vec2,
}

fn pixels(frame: &Frame) -> ColorImage {
    let b = &frame.bitmap;
    ColorImage::from_rgba_unmultiplied([b.width as usize, b.height as usize], &b.rgba)
}

impl ImageView {
    pub fn new(ctx: &Context, doc: ImageDoc) -> Option<Self> {
        let ImageDoc { mut frames, original, downscaled } = doc;
        let options = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
        let texture = ctx.load_texture("image", pixels(frames.first()?), options);
        if frames.len() == 1 {
            frames.clear();
        }
        let next_at =
            ctx.input(|i| i.time) + frames.first().map_or(0.0, |f| f.delay_ms as f64 / 1000.0);
        Some(Self {
            texture,
            frames,
            frame: 0,
            next_at,
            original,
            downscaled,
            fit: Fit::Page,
            zoom: 1.0,
            turns: 0,
            pan: Vec2::ZERO,
        })
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.fit = Fit::Custom;
        self.set_zoom(self.zoom * factor, Vec2::ZERO);
    }

    /// `focus` is the point to keep still, relative to the view center.
    fn set_zoom(&mut self, zoom: f32, focus: Vec2) {
        let zoom = zoom.clamp(0.02, 40.0);
        self.pan = focus - (focus - self.pan) * (zoom / self.zoom);
        self.zoom = zoom;
    }

    fn animate(&mut self, ctx: &Context) {
        if self.frames.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now >= self.next_at {
            self.frame = (self.frame + 1) % self.frames.len();
            let frame = &self.frames[self.frame];
            self.texture.set(pixels(frame), TextureOptions::LINEAR);
            self.next_at = now + frame.delay_ms.max(20) as f64 / 1000.0;
        }
        ctx.request_repaint_after(Duration::from_secs_f64((self.next_at - now).max(0.0)));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.animate(ui.ctx());
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let full = vec2(self.original[0] as f32, self.original[1] as f32) / ppp;
        let turned = paint::turned(full, self.turns);

        if response.hovered() {
            let (scroll, pinch, pointer) =
                ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta(), i.pointer.hover_pos()));
            let factor = pinch * (scroll / 300.0).exp();
            if factor != 1.0 {
                self.fit = Fit::Custom;
                let focus = pointer.map_or(Vec2::ZERO, |p| p - rect.center());
                self.set_zoom(self.zoom * factor, focus);
            }
        }
        if response.double_clicked() {
            self.fit = if self.fit == Fit::Custom { Fit::Page } else { Fit::Custom };
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
        match self.fit {
            Fit::Page => {
                let room = rect.size() - Vec2::splat(16.0);
                // Small images are shown at their real size, not blown up.
                self.zoom = (room.x / turned.x).min(room.y / turned.y).clamp(0.02, 1.0);
            }
            Fit::Width => self.zoom = (rect.width() / turned.x).clamp(0.02, 40.0),
            Fit::Custom => {}
        }
        let size = turned * self.zoom;
        if self.fit == Fit::Custom || self.fit == Fit::Width {
            self.pan += response.drag_delta();
        } else {
            self.pan = Vec2::ZERO;
        }
        let slack = ((size - rect.size()) / 2.0).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-slack, slack);
        if slack != Vec2::ZERO && response.hovered() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }

        let target = Rect::from_center_size(rect.center() + self.pan, size);
        let painter = ui.painter_at(rect);
        painter.rect_filled(target, 0.0, theme::colors(ui.visuals().dark_mode).border);
        paint::texture(&painter, self.texture.id(), target, self.turns);
    }
}
