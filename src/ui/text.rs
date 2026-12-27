use super::theme;
use eframe::egui::{
    Align2, Context, FontId, Label, RichText, ScrollArea, TextStyle, TextWrapMode, Ui, vec2,
};
use glimpsee::loader::text::{BinDoc, TextDoc};
use std::sync::{Arc, mpsc};

pub struct TextView {
    pub doc: Arc<TextDoc>,
    pub size: f32,
    pub hits: Vec<usize>,
    pub hit: usize,
    results: Option<mpsc::Receiver<Vec<usize>>>,
    jump: Option<usize>,
    nudge: f32,
    offset: f32,
    height: f32,
}

impl TextView {
    pub fn new(doc: TextDoc) -> Self {
        Self {
            doc: Arc::new(doc),
            size: 13.0,
            hits: Vec::new(),
            hit: 0,
            results: None,
            jump: None,
            nudge: 0.0,
            offset: 0.0,
            height: 0.0,
        }
    }

    pub fn searching(&self) -> bool {
        self.results.is_some()
    }

    pub fn search(&mut self, ctx: &Context, query: &str) {
        self.hits.clear();
        self.hit = 0;
        self.results = None;
        if query.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.results = Some(rx);
        let (doc, query, ctx) = (self.doc.clone(), query.to_owned(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(doc.find(&query));
            ctx.request_repaint();
        });
    }

    pub fn step_hit(&mut self, forward: bool) {
        let n = self.hits.len();
        if n > 0 {
            self.hit = (self.hit + if forward { 1 } else { n - 1 }) % n;
            self.jump = Some(self.hits[self.hit]);
        }
    }

    pub fn scroll(&mut self, views: f32) {
        self.nudge += views * self.height;
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        if let Some(hits) = self.results.as_ref().and_then(|r| r.try_recv().ok()) {
            self.results = None;
            self.hits = hits;
            self.jump = self.hits.first().copied();
        }
        let font = FontId::monospace(self.size);
        let row = ui.fonts_mut(|f| f.row_height(&font)).ceil() + 2.0;
        let lines = self.doc.line_count();
        let digits = lines.max(1).ilog10() as usize + 1;
        let gutter = self.size * 0.62 * digits as f32 + 22.0;
        ui.spacing_mut().item_spacing.y = 0.0;

        let mut area = ScrollArea::both().id_salt("text").auto_shrink(false);
        if let Some(line) = self.jump.take() {
            area = area.vertical_scroll_offset((line as f32 * row - self.height / 3.0).max(0.0));
        } else if self.nudge != 0.0 {
            let max = (lines as f32 * row - self.height).max(0.0);
            area = area.vertical_scroll_offset((self.offset + self.nudge).clamp(0.0, max));
        }
        self.nudge = 0.0;
        let output = area.show_rows(ui, row, lines, |ui, range| {
            for i in range {
                ui.horizontal(|ui| {
                    ui.set_height(row);
                    let (number, _) =
                        ui.allocate_exact_size(vec2(gutter, row), eframe::egui::Sense::hover());
                    if self.hits.binary_search(&i).is_ok() {
                        let strong = self.hits.get(self.hit) == Some(&i);
                        let mark = number.with_max_x(ui.clip_rect().right());
                        let fill = theme::AMBER.gamma_multiply(if strong { 0.45 } else { 0.18 });
                        ui.painter().rect_filled(mark, 0.0, fill);
                    }
                    ui.painter().text(
                        number.right_center() - vec2(12.0, 0.0),
                        Align2::RIGHT_CENTER,
                        i + 1,
                        font.clone(),
                        ui.visuals().weak_text_color(),
                    );
                    let text = RichText::new(self.doc.line(i)).font(font.clone());
                    ui.add(Label::new(text).wrap_mode(TextWrapMode::Extend));
                });
            }
        });
        self.offset = output.state.clamped_offset().y;
        self.height = output.inner_rect.height();
    }
}

pub fn bytes_ui(doc: &BinDoc, ui: &mut Ui) {
    use std::fmt::Write;
    let row = ui.text_style_height(&TextStyle::Monospace) + 3.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::both().id_salt("bytes").auto_shrink(false).show_rows(
        ui,
        row,
        doc.len().div_ceil(16),
        |ui, range| {
            for i in range {
                let bytes = doc.row(i);
                let mut line = format!("  {:08x}  ", i * 16);
                for b in bytes {
                    let _ = write!(line, "{b:02x} ");
                }
                line.push_str(&"   ".repeat(16 - bytes.len()));
                line.push(' ');
                line.extend(bytes.iter().map(|b| match b {
                    0x20..=0x7e => *b as char,
                    _ => '.',
                }));
                ui.horizontal(|ui| {
                    ui.set_height(row);
                    let text = RichText::new(line).monospace();
                    ui.add(Label::new(text).wrap_mode(TextWrapMode::Extend));
                });
            }
        },
    );
}
