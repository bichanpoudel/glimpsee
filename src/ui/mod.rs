mod files;
mod image;
mod paint;
mod pdf;
#[cfg(test)]
mod tests;
mod text;
mod theme;

use crate::register;
use eframe::egui::{
    self, Align, Button, CentralPanel, Context, Frame, Key, Layout, Margin, Modifiers, Panel,
    RichText, ScrollArea, TextEdit, Theme, Ui, ViewportCommand, vec2,
};
use glimpsee::loader::{
    self, Kind,
    image::ImageDoc,
    pdf::PdfHandle,
    text::{BinDoc, TextDoc},
};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
    Custom,
}

enum Loaded {
    Pdf(PdfHandle),
    Image(ImageDoc),
    Text(TextDoc),
    Bytes(BinDoc),
}

enum Doc {
    Empty,
    Loading(mpsc::Receiver<Result<Loaded, String>>),
    Pdf(Box<pdf::PdfView>),
    Image(image::ImageView),
    Text(text::TextView),
    Bytes(BinDoc),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Cmd {
    Open,
    Back,
    Forward,
    File(isize),
    Scroll(f32),
    Home,
    End,
    Zoom(f32),
    Actual,
    Fit,
    Rotate,
    Find,
    Fullscreen,
    Theme,
    Sidebar,
    Copy,
    Escape,
}

pub struct App {
    /// Opened on the first frame, when the graphics limits are known.
    start: Option<PathBuf>,
    /// Changes with every load, so scroll positions do not carry over between files.
    generation: u64,
    path: Option<PathBuf>,
    size: u64,
    doc: Doc,
    files: Vec<PathBuf>,
    index: usize,
    listing: Option<mpsc::Receiver<Vec<PathBuf>>>,
    picking: Option<mpsc::Receiver<Option<PathBuf>>>,
    sidebar: bool,
    show_files: bool,
    reveal: bool,
    fullscreen: bool,
    finding: bool,
    focus_find: bool,
    query: String,
    searched: String,
    /// A password was already tried on this file.
    retried: bool,
    loading_since: f64,
    /// Whether file managers offer this copy of Glimpsee.
    registered: bool,
    setup_error: Option<String>,
}

fn load(
    path: &Path,
    bytes: bool,
    password: Option<String>,
    ctx: Context,
    side: u32,
) -> Result<Loaded, String> {
    let kind =
        if bytes { Kind::Binary } else { loader::detect(path).map_err(|e| e.to_string())? };
    Ok(match kind {
        Kind::Pdf => {
            let waker = Arc::new(move || ctx.request_repaint());
            Loaded::Pdf(PdfHandle::open(path.to_owned(), password, waker))
        }
        Kind::Image => Loaded::Image(loader::image::load(path, side)?),
        Kind::Text => Loaded::Text(TextDoc::open(path)?),
        Kind::Binary => Loaded::Bytes(BinDoc::open(path)?),
    })
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn human_size(bytes: u64) -> String {
    let mut n = bytes as f64;
    for unit in ["bytes", "KB", "MB"] {
        if n < 1024.0 {
            return if unit == "bytes" {
                format!("{bytes} bytes")
            } else {
                format!("{n:.1} {unit}")
            };
        }
        n /= 1024.0;
    }
    format!("{n:.2} GB")
}

impl App {
    pub fn new(ctx: &Context, path: Option<PathBuf>) -> Self {
        theme::install(ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self {
            start: path.map(|p| std::path::absolute(&p).unwrap_or(p)),
            generation: 0,
            path: None,
            size: 0,
            doc: Doc::Empty,
            files: Vec::new(),
            index: 0,
            listing: None,
            picking: None,
            sidebar: true,
            show_files: false,
            reveal: false,
            fullscreen: false,
            finding: false,
            focus_find: false,
            query: String::new(),
            searched: String::new(),
            retried: false,
            loading_since: 0.0,
            registered: register::is_added(),
            setup_error: None,
        }
    }

    fn open(&mut self, ctx: &Context, path: PathBuf) {
        ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} - Glimpsee", file_name(&path))));
        self.size = std::fs::metadata(&path).map_or(0, |m| m.len());
        self.reveal = true;
        if let Some(i) = self.files.iter().position(|f| *f == path) {
            self.index = i;
        } else {
            self.files = vec![path.clone()];
            self.index = 0;
            let (tx, rx) = mpsc::channel();
            self.listing = Some(rx);
            let (ctx, path) = (ctx.clone(), path.clone());
            std::thread::spawn(move || {
                let _ = tx.send(files::siblings(&path));
                ctx.request_repaint();
            });
        }
        self.path = Some(path);
        self.reload(ctx, false, None);
    }

    fn reload(&mut self, ctx: &Context, bytes: bool, password: Option<String>) {
        let Some(path) = self.path.clone() else { return };
        self.finding = false;
        self.searched.clear();
        self.generation += 1;
        self.retried = password.is_some();
        self.loading_since = ctx.input(|i| i.time);
        let side = (ctx.input(|i| i.max_texture_side) as u32).min(8192);
        let (tx, rx) = mpsc::channel();
        // Replacing the document first frees its memory before the next one loads.
        self.doc = Doc::Loading(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                load(&path, bytes, password, ctx.clone(), side)
            }))
            .unwrap_or_else(|_| Err("The file is damaged or not supported.".into()));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn receive(&mut self, ctx: &Context) {
        if let Some(mut files) = self.listing.as_ref().and_then(|r| r.try_recv().ok())
            && let Some(path) = &self.path
        {
            self.listing = None;
            // The path may have been typed in a different letter case, or be a hidden file.
            let name = file_name(path).to_lowercase();
            let found = files.iter().position(|f| file_name(f).to_lowercase() == name);
            let i = found.unwrap_or_else(|| {
                files.insert(0, path.clone());
                0
            });
            (self.files, self.index, self.reveal) = (files, i, true);
        }
        if let Some(picked) = self.picking.as_ref().and_then(|r| r.try_recv().ok()) {
            self.picking = None;
            if let Some(path) = picked {
                self.open(ctx, path);
            }
        }
        if let Doc::Loading(rx) = &self.doc
            && let Ok(result) = rx.try_recv()
        {
            self.doc = match result {
                Ok(Loaded::Pdf(handle)) => Doc::Pdf(Box::new(pdf::PdfView::new(handle))),
                Ok(Loaded::Image(doc)) => image::ImageView::new(ctx, doc)
                    .map_or(Doc::Failed("The image has no pixels.".into()), Doc::Image),
                Ok(Loaded::Text(doc)) => Doc::Text(text::TextView::new(doc)),
                Ok(Loaded::Bytes(doc)) => Doc::Bytes(doc),
                Err(e) => Doc::Failed(e),
            };
        }
        if let Doc::Pdf(view) = &mut self.doc {
            view.begin(ctx);
            if let Some(e) = view.error.take() {
                self.doc = Doc::Failed(e);
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(ctx, path);
        }
    }

    fn pick(&mut self, ctx: &Context) {
        if self.picking.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.picking = Some(rx);
        let folder = self.path.as_ref().and_then(|p| p.parent()).map(Path::to_owned);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            let _ = tx.send(dialog.pick_file());
            ctx.request_repaint();
        });
    }

    fn keys(&self, ctx: &Context) -> Vec<Cmd> {
        let mut out = Vec::new();
        let typing = ctx.text_edit_focused();
        // Space presses the focused button, if there is one.
        let focused = ctx.memory(|m| m.focused().is_some());
        ctx.input_mut(|i| {
            let mut on = |m: Modifiers, k: Key, c: Cmd| {
                if i.consume_key(m, k) {
                    out.push(c);
                }
            };
            let (none, ctrl) = (Modifiers::NONE, Modifiers::COMMAND);
            on(ctrl, Key::O, Cmd::Open);
            on(ctrl, Key::F, Cmd::Find);
            on(ctrl, Key::Plus, Cmd::Zoom(1.2));
            on(ctrl, Key::Equals, Cmd::Zoom(1.2));
            on(ctrl, Key::Minus, Cmd::Zoom(1.0 / 1.2));
            on(ctrl, Key::Num0, Cmd::Actual);
            on(none, Key::F11, Cmd::Fullscreen);
            on(none, Key::Escape, Cmd::Escape);
            if typing {
                return;
            }
            on(ctrl, Key::ArrowLeft, Cmd::File(-1));
            on(ctrl, Key::ArrowRight, Cmd::File(1));
            if !focused {
                on(Modifiers::SHIFT, Key::Space, Cmd::Scroll(-0.9));
                on(none, Key::Space, Cmd::Scroll(0.9));
            }
            on(none, Key::ArrowLeft, Cmd::Back);
            on(none, Key::ArrowRight, Cmd::Forward);
            on(none, Key::PageUp, Cmd::Scroll(-0.9));
            on(none, Key::PageDown, Cmd::Scroll(0.9));
            on(none, Key::ArrowUp, Cmd::Scroll(-0.1));
            on(none, Key::ArrowDown, Cmd::Scroll(0.1));
            on(none, Key::Home, Cmd::Home);
            on(none, Key::End, Cmd::End);
            on(none, Key::F, Cmd::Fit);
            on(none, Key::R, Cmd::Rotate);
            on(none, Key::T, Cmd::Theme);
            on(none, Key::S, Cmd::Sidebar);
        });
        out
    }

    fn step_file(&mut self, ctx: &Context, by: isize) {
        let next = self.index.checked_add_signed(by).and_then(|i| self.files.get(i)).cloned();
        if let Some(path) = next {
            self.open(ctx, path);
        }
    }

    fn run(&mut self, ctx: &Context, cmd: Cmd) {
        match (cmd, &mut self.doc) {
            (Cmd::Open, _) => self.pick(ctx),
            (Cmd::File(by), _) => self.step_file(ctx, by),
            (Cmd::Back, Doc::Pdf(v)) => v.go(v.current.saturating_sub(1)),
            (Cmd::Forward, Doc::Pdf(v)) => v.go(v.current + 1),
            (Cmd::Back, _) => self.step_file(ctx, -1),
            (Cmd::Forward, _) => self.step_file(ctx, 1),
            (Cmd::Scroll(by), Doc::Pdf(v)) => v.scroll(by),
            (Cmd::Scroll(by), Doc::Text(v)) => v.scroll(by),
            (Cmd::Home, Doc::Pdf(v)) => v.go(0),
            (Cmd::End, Doc::Pdf(v)) => v.go(usize::MAX),
            (Cmd::Home, Doc::Text(v)) => v.scroll(-1e9),
            (Cmd::End, Doc::Text(v)) => v.scroll(1e9),
            (Cmd::Zoom(f), Doc::Pdf(v)) => v.zoom_by(f),
            (Cmd::Zoom(f), Doc::Image(v)) => v.zoom_by(f),
            (Cmd::Zoom(f), Doc::Text(v)) => v.size = (v.size * f).clamp(7.0, 48.0),
            (Cmd::Actual, Doc::Pdf(v)) => (v.fit, v.zoom) = (Fit::Custom, 1.0),
            (Cmd::Actual, Doc::Image(v)) => (v.fit, v.zoom) = (Fit::Custom, 1.0),
            (Cmd::Actual, Doc::Text(v)) => v.size = 13.0,
            (Cmd::Fit, Doc::Pdf(v)) => v.fit = next_fit(v.fit),
            (Cmd::Fit, Doc::Image(v)) => v.fit = next_fit(v.fit),
            (Cmd::Rotate, Doc::Pdf(v)) => v.turns = (v.turns + 1) % 4,
            (Cmd::Rotate, Doc::Image(v)) => v.turns = (v.turns + 1) % 4,
            (Cmd::Find, Doc::Pdf(v)) if v.pages.is_empty() => {}
            (Cmd::Find, Doc::Pdf(_) | Doc::Text(_)) => {
                (self.finding, self.focus_find) = (true, true);
            }
            (Cmd::Copy, Doc::Pdf(v)) => v.copy_page(),
            (Cmd::Fullscreen, _) => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            (Cmd::Theme, _) => ctx.set_theme(match ctx.theme() {
                Theme::Dark => Theme::Light,
                Theme::Light => Theme::Dark,
            }),
            (Cmd::Sidebar, _) => self.sidebar = !self.sidebar,
            (Cmd::Escape, _) => {
                if self.finding {
                    self.close_find(ctx);
                } else if self.fullscreen {
                    self.run(ctx, Cmd::Fullscreen);
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    fn close_find(&mut self, ctx: &Context) {
        self.finding = false;
        self.search(ctx, String::new());
    }

    fn search(&mut self, ctx: &Context, query: String) {
        match &mut self.doc {
            Doc::Pdf(v) => v.search(&query),
            Doc::Text(v) => v.search(ctx, &query),
            _ => {}
        }
        self.searched = query;
    }

    fn step_hit(&mut self, forward: bool) {
        match &mut self.doc {
            Doc::Pdf(v) => v.step_hit(forward),
            Doc::Text(v) => v.step_hit(forward),
            _ => {}
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        let mut button = |ui: &mut Ui, on: bool, text: &str, tip: &str, cmd: Cmd| {
            if ui.add_enabled(on, Button::new(text)).on_hover_text(tip).clicked() {
                cmds.push(cmd);
            }
        };
        ui.horizontal_centered(|ui| {
            button(ui, true, "Open", "Open a file (Ctrl+O)", Cmd::Open);
            if self.path.is_none() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    button(ui, true, "Theme", "Light or dark (T)", Cmd::Theme);
                });
                return;
            }
            button(ui, true, "Sidebar", "Show or hide the sidebar (S)", Cmd::Sidebar);
            ui.separator();
            let (position, zoom, rotates, finds) = match &self.doc {
                Doc::Pdf(v) if !v.pages.is_empty() => {
                    (format!("{} / {}", v.current + 1, v.pages.len()), Some(v.zoom), true, true)
                }
                Doc::Image(v) => (self.file_position(), Some(v.zoom), true, false),
                Doc::Text(v) => (self.file_position(), Some(v.size / 13.0), false, true),
                _ => (self.file_position(), None, false, false),
            };
            let paged = matches!(self.doc, Doc::Pdf(_));
            let what = if paged { "page" } else { "file" };
            button(ui, true, "‹", &format!("Previous {what} (Left)"), Cmd::Back);
            ui.label(position);
            button(ui, true, "›", &format!("Next {what} (Right)"), Cmd::Forward);
            ui.separator();
            if let Some(zoom) = zoom {
                button(ui, true, "−", "Zoom out (Ctrl+Minus)", Cmd::Zoom(1.0 / 1.2));
                button(
                    ui,
                    true,
                    &format!("{:.0}%", zoom * 100.0),
                    "Actual size (Ctrl+0)",
                    Cmd::Actual,
                );
                button(ui, true, "+", "Zoom in (Ctrl+Plus)", Cmd::Zoom(1.2));
            }
            if rotates {
                button(ui, true, "Fit", "Fit width or whole page (F)", Cmd::Fit);
                button(ui, true, "Rotate", "Turn clockwise (R)", Cmd::Rotate);
            }
            if finds {
                button(ui, true, "Find", "Find text (Ctrl+F)", Cmd::Find);
            }
            if paged {
                button(ui, true, "Copy text", "Copy all text on this page", Cmd::Copy);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                button(ui, true, "Fullscreen", "Fullscreen (F11)", Cmd::Fullscreen);
                button(ui, true, "Theme", "Light or dark (T)", Cmd::Theme);
            });
        });
    }

    fn file_position(&self) -> String {
        format!("{} / {}", self.index + 1, self.files.len())
    }

    fn find_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            let edit = ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text("Find in file")
                    .desired_width(240.0),
            );
            if std::mem::take(&mut self.focus_find) {
                edit.request_focus();
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                if self.query != self.searched {
                    self.search(ui.ctx(), self.query.clone());
                } else {
                    self.step_hit(!ui.input(|i| i.modifiers.shift));
                }
                edit.request_focus();
            }
            let (hit, total, busy) = match &self.doc {
                Doc::Pdf(v) => (v.hit, v.hits.len(), v.searching),
                Doc::Text(v) => (v.hit, v.hits.len(), v.searching()),
                _ => (0, 0, false),
            };
            if ui.add_enabled(total > 0, Button::new("Previous")).clicked() {
                self.step_hit(false);
            }
            if ui.add_enabled(total > 0, Button::new("Next")).clicked() {
                self.step_hit(true);
            }
            if total > 0 {
                let more = if busy { "+" } else { "" };
                ui.label(format!("{} of {total}{more}", hit + 1));
            } else if busy {
                ui.label("Searching…");
            } else if self.searched.is_empty() {
                ui.weak("Press Enter to search");
            } else {
                ui.label("No matches");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.close_find(ui.ctx());
                }
            });
        });
    }

    fn side(&mut self, ui: &mut Ui) {
        let mut files = true;
        if let Doc::Pdf(view) = &mut self.doc {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.show_files, false, "Pages");
                ui.selectable_value(&mut self.show_files, true, "Files");
            });
            ui.add_space(4.0);
            files = self.show_files;
            if !files {
                ui.push_id(self.generation, |ui| view.thumbnails(ui));
            }
        }
        if !files {
            return;
        }
        let row = ui.spacing().interact_size.y;
        let mut area = ScrollArea::vertical().id_salt("files").auto_shrink(false);
        if std::mem::take(&mut self.reveal) {
            let step = row + ui.spacing().item_spacing.y;
            let top = self.index as f32 * step - ui.available_height() / 2.0;
            area = area.vertical_scroll_offset(top.max(0.0));
        }
        let mut chosen = None;
        area.show_rows(ui, row, self.files.len(), |ui, range| {
            for i in range {
                let label =
                    Button::selectable(i == self.index, file_name(&self.files[i])).truncate();
                let size = vec2(ui.available_width(), row);
                let layout = Layout::left_to_right(Align::Center).with_main_justify(true);
                let layout = layout.with_main_align(Align::Min);
                if ui.allocate_ui_with_layout(size, layout, |ui| ui.add(label)).inner.clicked() {
                    chosen = Some(self.files[i].clone());
                }
            }
        });
        if let Some(path) = chosen {
            self.open(ui.ctx(), path);
        }
    }

    fn status(&self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            let Some(path) = &self.path else { return };
            let detail = match &self.doc {
                Doc::Image(v) => {
                    let note = if v.downscaled { ", shown at reduced size" } else { "" };
                    format!("{} × {} px{note}", v.original[0], v.original[1])
                }
                Doc::Text(v) => format!("{} lines", v.doc.line_count()),
                Doc::Bytes(_) => "Raw bytes".into(),
                _ => String::new(),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(human_size(self.size));
                ui.weak(detail);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(path.to_string_lossy()).weak()).truncate(),
                    );
                });
            });
        });
    }

    fn content(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        let mut reload = None;
        let waited = ui.input(|i| i.time) - self.loading_since;
        let title =
            if self.retried { "That password did not work" } else { "This PDF needs a password" };
        match &mut self.doc {
            Doc::Empty => {
                message(
                    ui,
                    "Drop a file here",
                    "PDF, images, text, code, or anything else",
                    |ui| {
                        if ui.button("Open a file").clicked() {
                            cmds.push(Cmd::Open);
                        }
                        ui.add_space(28.0);
                        let mut result = Ok(());
                        if self.registered {
                            ui.weak("Glimpsee is in the right-click menu of your file manager.");
                            if ui.button("Choose default apps").clicked() {
                                result = register::choose_defaults();
                            }
                            if ui.button("Remove from right-click menu").clicked() {
                                result = register::remove();
                            }
                        } else {
                            ui.weak("Open files from your file manager:");
                            if ui.button("Add to right-click menu").clicked() {
                                result = register::add();
                            }
                        }
                        if ui.ctx().input(|i| i.pointer.any_click()) || result.is_err() {
                            self.registered = register::is_added();
                            self.setup_error = result.err().map(|e| e.to_string());
                        }
                        if let Some(e) = &self.setup_error {
                            ui.label(format!("That did not work: {e}"));
                        }
                    },
                );
            }
            Doc::Loading(_) => opening(ui, waited),
            Doc::Failed(e) => message(ui, "This file could not be opened", e, |ui| {
                if ui.button("View raw bytes").clicked() {
                    reload = Some((true, None));
                }
            }),
            Doc::Pdf(v) if v.needs_password => {
                let retry = !v.password.is_empty();
                message(ui, title, "", |ui| {
                    let edit = ui.add(
                        TextEdit::singleline(&mut v.password).password(true).desired_width(220.0),
                    );
                    if !retry {
                        edit.request_focus();
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.button("Unlock").clicked() || enter {
                        reload = Some((false, Some(v.password.clone())));
                    }
                });
            }
            Doc::Pdf(v) if v.pages.is_empty() => opening(ui, waited),
            Doc::Pdf(v) => v.ui(ui),
            Doc::Image(v) => v.ui(ui),
            Doc::Text(v) => v.ui(ui),
            Doc::Bytes(d) => text::bytes_ui(d, ui),
        }
        if let Some((bytes, password)) = reload {
            self.reload(ui.ctx(), bytes, password);
        }
    }
}

/// Says so only when opening takes a noticeable time, so quick files do not flash.
fn opening(ui: &mut Ui, waited: f64) {
    if waited > 0.25 {
        message(ui, "Opening…", "", |_| {});
    } else {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(260));
    }
}

fn next_fit(fit: Fit) -> Fit {
    if fit == Fit::Page { Fit::Width } else { Fit::Page }
}

fn message(ui: &mut Ui, title: &str, detail: &str, extra: impl FnOnce(&mut Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.38).max(20.0));
        ui.label(RichText::new(title).size(22.0));
        ui.add_space(4.0);
        ui.weak(detail);
        ui.add_space(12.0);
        // These buttons stand alone on the canvas, so give them a visible edge.
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = visuals.selection.bg_fill;
        extra(ui);
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl App {
    fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(path) = self.start.take() {
            self.open(&ctx, path);
        }
        self.receive(&ctx);
        let mut cmds = self.keys(&ctx);
        let bar = |ui: &Ui, x: i8| {
            Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin::symmetric(x, 0))
        };
        if !self.fullscreen {
            let frame = bar(ui, 8);
            Panel::top("toolbar")
                .exact_size(42.0)
                .frame(frame)
                .show(ui, |ui| self.toolbar(ui, &mut cmds));
        }
        if self.finding {
            let frame = bar(ui, 10);
            Panel::top("find").exact_size(42.0).frame(frame).show(ui, |ui| self.find_bar(ui));
        }
        if !self.fullscreen && self.path.is_some() {
            let frame = bar(ui, 10);
            Panel::bottom("status").exact_size(26.0).frame(frame).show(ui, |ui| self.status(ui));
            if self.sidebar {
                let frame = Frame::new().fill(ui.visuals().panel_fill).inner_margin(6);
                Panel::left("side")
                    .default_size(190.0)
                    .size_range(150.0..=420.0)
                    .frame(frame)
                    .show(ui, |ui| self.side(ui));
            }
        }
        let canvas = Frame::new().fill(theme::colors(ui.visuals().dark_mode).canvas);
        CentralPanel::default().frame(canvas).show(ui, |ui| {
            ui.push_id(self.generation, |ui| self.content(ui, &mut cmds));
        });
        if let Doc::Pdf(view) = &mut self.doc {
            view.end();
        }
        if !cmds.is_empty() {
            for cmd in cmds {
                self.run(&ctx, cmd);
            }
            ctx.request_repaint();
        }
    }
}
