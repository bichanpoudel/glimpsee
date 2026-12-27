use super::{Fit, paint, theme};
use eframe::egui::{
    self, Align2, Color32, ColorImage, FontId, Rect, ScrollArea, Sense, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use glimpsee::loader::pdf::{Hit, PdfEvent, PdfHandle, RenderKey};
use std::collections::{HashMap, HashSet};

const GAP: f32 = 12.0;
/// Interface points per PDF point at 100%.
const ACTUAL: f32 = 96.0 / 72.0;
const CACHE_BYTES: usize = 48 << 20;
const THUMB: Vec2 = vec2(112.0, 140.0);
const THUMB_ROW: f32 = 172.0;

struct Cached {
    texture: TextureHandle,
    bytes: usize,
    used: u64,
}

pub struct PdfView {
    handle: PdfHandle,
    pub pages: Vec<[f32; 2]>,
    pub needs_password: bool,
    pub password: String,
    pub error: Option<String>,
    pub fit: Fit,
    pub zoom: f32,
    pub turns: u8,
    pub current: usize,
    /// Top of each page, plus the total height as the last entry.
    tops: Vec<f32>,
    layout: (f32, u8),
    /// Page and fraction of it at the top of the view; kept when the layout changes.
    anchor: (usize, f32),
    jump: Option<(usize, f32)>,
    nudge: f32,
    offset: f32,
    view_height: f32,
    cache: HashMap<RenderKey, Cached>,
    failed: HashSet<RenderKey>,
    wanted: Vec<RenderKey>,
    wanted_thumbs: Vec<RenderKey>,
    sent: Vec<RenderKey>,
    stamp: u64,
    pub hits: Vec<Hit>,
    pub hit: usize,
    pub searching: bool,
    /// A new search waits for a match at or after this page before it jumps.
    seek: Option<u32>,
    /// The page last asked for, which stays current until the view scrolls away.
    hold: Option<usize>,
    hold_offset: f32,
}

impl PdfView {
    pub fn new(handle: PdfHandle) -> Self {
        Self {
            handle,
            pages: Vec::new(),
            needs_password: false,
            password: String::new(),
            error: None,
            fit: Fit::Width,
            zoom: 1.0,
            turns: 0,
            current: 0,
            tops: Vec::new(),
            layout: (0.0, 0),
            anchor: (0, 0.0),
            jump: None,
            nudge: 0.0,
            offset: 0.0,
            view_height: 0.0,
            cache: HashMap::new(),
            failed: HashSet::new(),
            wanted: Vec::new(),
            wanted_thumbs: Vec::new(),
            sent: Vec::new(),
            stamp: 0,
            hits: Vec::new(),
            hit: 0,
            searching: false,
            seek: None,
            hold: None,
            hold_offset: 0.0,
        }
    }

    /// Takes finished work from the PDF thread. Call once at the start of each frame.
    pub fn begin(&mut self, ctx: &egui::Context) {
        self.stamp += 1;
        self.wanted.clear();
        self.wanted_thumbs.clear();
        while let Some(event) = self.handle.poll() {
            match event {
                PdfEvent::Opened { pages } => self.pages = pages,
                PdfEvent::NeedsPassword => self.needs_password = true,
                PdfEvent::Failed(e) => self.error = Some(e),
                PdfEvent::Page { key, bitmap } => {
                    let size = [bitmap.width as usize, bitmap.height as usize];
                    let image = ColorImage::from_rgba_unmultiplied(size, &bitmap.rgba);
                    let texture = ctx.load_texture("page", image, TextureOptions::LINEAR);
                    let entry = Cached { texture, bytes: bitmap.rgba.len(), used: self.stamp };
                    self.cache.insert(key, entry);
                }
                PdfEvent::PageFailed { key } => {
                    self.failed.insert(key);
                }
                PdfEvent::Hits { hits, done, .. } => {
                    self.hits.extend(hits);
                    self.searching = !done;
                    if let Some(from) = self.seek {
                        let next = self.hits.iter().position(|h| h.page >= from);
                        if next.is_some() || done {
                            self.seek = None;
                            self.hit = next.unwrap_or(0);
                            self.show_hit();
                        }
                    }
                }
                PdfEvent::PageText { text, .. } => ctx.copy_text(text),
            }
        }
    }

    /// Sends the pages this frame needs and frees textures it does not.
    pub fn end(&mut self) {
        self.wanted.append(&mut self.wanted_thumbs);
        if self.wanted != self.sent {
            self.sent.clone_from(&self.wanted);
            self.handle.set_wanted(self.wanted.clone());
        }
        let mut total: usize = self.cache.values().map(|c| c.bytes).sum();
        if total > CACHE_BYTES {
            let mut old: Vec<_> = self
                .cache
                .iter()
                .filter(|(_, c)| c.used < self.stamp)
                .map(|(k, c)| (c.used, *k, c.bytes))
                .collect();
            old.sort_unstable_by_key(|(used, ..)| *used);
            for (_, key, bytes) in old {
                if total <= CACHE_BYTES {
                    break;
                }
                self.cache.remove(&key);
                total -= bytes;
            }
        }
    }

    pub fn search(&mut self, query: &str) {
        self.hits.clear();
        self.hit = 0;
        self.searching = !query.is_empty();
        self.seek = Some(self.current as u32);
        self.handle.search(query.to_owned());
    }

    pub fn step_hit(&mut self, forward: bool) {
        let n = self.hits.len();
        if n > 0 {
            self.seek = None;
            self.hit = (self.hit + if forward { 1 } else { n - 1 }) % n;
            self.show_hit();
        }
    }

    fn show_hit(&mut self) {
        if let Some(hit) = self.hits.get(self.hit) {
            let y = hit.rects.first().map_or(0.0, |r| {
                let a = paint::turn_point(r[0], r[1], self.turns).y;
                a.min(paint::turn_point(r[2], r[3], self.turns).y)
            });
            self.jump = Some((hit.page as usize, (y - 0.15).max(0.0)));
            self.hold = Some(hit.page as usize);
        }
    }

    pub fn copy_page(&self) {
        self.handle.page_text(self.current as u32);
    }

    pub fn go(&mut self, page: usize) {
        if !self.pages.is_empty() {
            let page = page.min(self.pages.len() - 1);
            self.jump = Some((page, 0.0));
            self.hold = Some(page);
        }
    }

    pub fn scroll(&mut self, views: f32) {
        self.nudge += views * self.view_height;
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.fit = Fit::Custom;
        self.zoom = (self.zoom * factor).clamp(0.1, 8.0);
    }

    fn page_size(&self, page: usize) -> Vec2 {
        let [w, h] = self.pages[page];
        paint::turned(vec2(w.max(1.0), h.max(1.0)), self.turns)
    }

    /// Keeps both sides of the bitmap within what the graphics card accepts.
    fn key(&self, ui: &Ui, page: usize, width: f32) -> RenderKey {
        let limit = ui.input(|i| i.max_texture_side) as f32;
        let [w, h] = self.pages[page].map(|side| side.max(1.0));
        let width = width.round().min(limit).min((limit * w / h).floor()).max(1.0);
        RenderKey { page: page as u32, width: width as u32 }
    }

    /// Draws a page from the cache, or a blurry stand-in while the right size renders.
    fn draw(&mut self, ui: &Ui, page: usize, rect: Rect, thumb: bool) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        let across = if self.turns % 2 == 1 { rect.height() } else { rect.width() };
        let key = self.key(ui, page, across * ui.ctx().pixels_per_point());
        let found = if self.cache.contains_key(&key) {
            Some(key)
        } else {
            if !self.failed.contains(&key) {
                if thumb { &mut self.wanted_thumbs } else { &mut self.wanted }.push(key);
            }
            self.cache
                .keys()
                .filter(|k| k.page == key.page)
                .min_by_key(|k| k.width.abs_diff(key.width))
                .copied()
        };
        if let Some(cached) = found.and_then(|k| self.cache.get_mut(&k)) {
            cached.used = self.stamp;
            paint::texture(painter, cached.texture.id(), rect, self.turns);
        } else if self.failed.contains(&key) {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "This page could not be drawn",
                FontId::proportional(13.0),
                Color32::DARK_GRAY,
            );
        }
    }

    fn draw_hits(&self, ui: &Ui, page: usize, rect: Rect) {
        let from = self.hits.partition_point(|h| (h.page as usize) < page);
        for (i, hit) in self.hits.iter().enumerate().skip(from) {
            if hit.page as usize != page {
                break;
            }
            let alpha = if i == self.hit { 150 } else { 70 };
            let [r, g, b, _] = theme::AMBER.to_array();
            for q in &hit.rects {
                let a = paint::turn_point(q[0], q[1], self.turns);
                let z = paint::turn_point(q[2], q[3], self.turns);
                let mark = Rect::from_two_pos(
                    rect.min + a.to_vec2() * rect.size(),
                    rect.min + z.to_vec2() * rect.size(),
                );
                ui.painter().rect_filled(
                    mark.expand(1.5),
                    2.0,
                    Color32::from_rgba_unmultiplied(r, g, b, alpha),
                );
            }
        }
    }

    pub fn thumbnails(&mut self, ui: &mut Ui) {
        let n = self.pages.len();
        ScrollArea::vertical().id_salt("thumbs").auto_shrink(false).show_viewport(
            ui,
            |ui, view| {
                let origin = ui.max_rect().min;
                let width = ui.available_width();
                ui.set_min_size(vec2(width, n as f32 * THUMB_ROW));
                let first = (view.top() / THUMB_ROW).max(0.0) as usize;
                let last = ((view.bottom() / THUMB_ROW).ceil() as usize).min(n);
                for page in first..last {
                    let row = Rect::from_min_size(
                        origin + vec2(0.0, page as f32 * THUMB_ROW),
                        vec2(width, THUMB_ROW),
                    );
                    let response = ui.interact(row, ui.scope_id().with(page), Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("Page {}", page + 1),
                        )
                    });
                    let visuals = ui.visuals();
                    let c = theme::colors(visuals.dark_mode);
                    let selected = page == self.current;
                    if selected {
                        ui.painter().rect_filled(row.shrink(2.0), 5.0, visuals.selection.bg_fill);
                    } else if response.hovered() {
                        let fill = visuals.widgets.hovered.weak_bg_fill;
                        ui.painter().rect_filled(row.shrink(2.0), 5.0, fill);
                    }
                    let size = self.page_size(page);
                    let size = size * (THUMB.x / size.x).min(THUMB.y / size.y);
                    let center = pos2(row.center().x, row.top() + 8.0 + THUMB.y / 2.0);
                    let sheet = Rect::from_center_size(center, size);
                    self.draw(ui, page, sheet, true);
                    ui.painter().rect_stroke(
                        sheet,
                        0.0,
                        egui::Stroke::new(1.0, if selected { c.accent } else { c.border }),
                        egui::StrokeKind::Outside,
                    );
                    ui.painter().text(
                        pos2(row.center().x, row.bottom() - 5.0),
                        Align2::CENTER_BOTTOM,
                        page + 1,
                        FontId::proportional(12.0),
                        ui.visuals().text_color(),
                    );
                    if response.clicked() {
                        self.go(page);
                    }
                }
            },
        );
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let n = self.pages.len();
        if n == 0 {
            return;
        }
        let room = ui.available_size() - vec2(2.0 * GAP + 10.0, 2.0 * GAP);
        let largest = (0..n).map(|p| self.page_size(p)).fold(Vec2::splat(1.0), Vec2::max);
        let widest = largest.x;
        let pinch = ui.input(|i| i.zoom_delta());
        if pinch != 1.0 && ui.rect_contains_pointer(ui.max_rect()) {
            self.zoom_by(pinch);
        }
        match self.fit {
            Fit::Width => self.zoom = room.x / widest / ACTUAL,
            Fit::Page => {
                self.zoom = (room.x / largest.x).min(room.y / largest.y) / ACTUAL;
            }
            Fit::Custom => {}
        }
        self.zoom = self.zoom.clamp(0.1, 8.0);
        let scale = self.zoom * ACTUAL;

        if self.layout != (scale, self.turns) || self.tops.len() != n + 1 {
            self.layout = (scale, self.turns);
            self.tops.clear();
            let mut y = GAP;
            for page in 0..n {
                self.tops.push(y);
                y += self.page_size(page).y * scale + GAP;
            }
            self.tops.push(y);
            self.jump = self.jump.or(Some(self.anchor));
        }

        let mut area = ScrollArea::both()
            .id_salt("pages")
            .auto_shrink(false)
            .scroll_source(egui::scroll_area::ScrollSource::ALL);
        let jumped = self.jump.is_some();
        if let Some((page, frac)) = self.jump.take() {
            let y = self.tops[page] + self.page_size(page).y * scale * frac;
            area = area.vertical_scroll_offset(if frac == 0.0 { y - GAP } else { y });
        } else if self.nudge != 0.0 {
            let max = (self.tops[n] - self.view_height).max(0.0);
            area = area.vertical_scroll_offset((self.offset + self.nudge).clamp(0.0, max));
        }
        self.nudge = 0.0;

        let output = area.show_viewport(ui, |ui, view| {
            let origin = ui.max_rect().min;
            let width = (widest * scale + 2.0 * GAP).max(view.width());
            ui.set_min_size(vec2(width, self.tops[n]));

            let at = |y: f32| self.tops[..n].partition_point(|t| *t <= y).saturating_sub(1);
            let (first, last) = (at(view.top()), at(view.bottom()));
            let here = at(view.top() + view.height() * 0.4);
            let height = self.page_size(first).y * scale;
            self.anchor = (first, ((view.top() - self.tops[first]) / height).clamp(0.0, 1.0));
            self.current = here;

            for page in first..=last {
                let size = self.page_size(page) * scale;
                let sheet = Rect::from_min_size(
                    origin + vec2((width - size.x) / 2.0, self.tops[page]),
                    size,
                );
                self.draw(ui, page, sheet, false);
                self.draw_hits(ui, page, sheet);
            }
            // Have the next page ready before it scrolls into view.
            if last + 1 < n {
                let ppp = ui.ctx().pixels_per_point();
                let key = self.key(ui, last + 1, self.pages[last + 1][0].max(1.0) * scale * ppp);
                if let Some(cached) = self.cache.get_mut(&key) {
                    cached.used = self.stamp;
                } else if !self.failed.contains(&key) {
                    self.wanted.push(key);
                }
            }
        });
        self.offset = output.state.clamped_offset().y;
        self.view_height = output.inner_rect.height();
        if jumped {
            self.hold_offset = self.offset;
        } else if (self.offset - self.hold_offset).abs() > 0.5 {
            self.hold = None;
        }
        if let Some(page) = self.hold {
            self.current = page;
        }
    }
}
