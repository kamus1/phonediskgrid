//! The window: the phone and what is being done with it, and what takes up its space.

use std::{path::PathBuf, rc::Rc, sync::mpsc};

use eframe::egui::{
    self, Align, Context, CursorIcon, Layout, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, ViewportCommand, pos2, vec2,
};

use crate::{
    menu::Outside,
    mtp,
    phone::{Cable, Doomed, Found, Job, Link, Order, Plugged, What, Which},
    pictures::Album,
    theme::{Palette, strong, text},
    tree::{Kind, Source, count_text, example, size_text},
    viewer::{Viewer, Want},
    widgets::{self, button, describe, menu_row, progress},
};

const APPLE_DEVICES: &str = "https://apps.microsoft.com/detail/9np83lwlpz9k";

pub struct App {
    pub link: Link,
    album: Rc<Album>,
    viewer: Option<Viewer>,
    /// The phone that was already scanned by itself since it was plugged in.
    welcomed: Option<Option<Which>>,
    /// The instructions to make a report.
    steps: bool,
    /// The window of the system to choose a file, while it is open.
    choosing: Option<mpsc::Receiver<Option<PathBuf>>>,
    /// A file that waits for the current work to end.
    pub waiting: Option<PathBuf>,
    /// If the window was already looked at, to see that all of it is in the screen.
    placed: bool,
}

/// What was clicked.
enum Ask {
    Scan,
    Report(Found),
    Choose,
    Steps,
    Example,
    /// After confirming it.
    Delete(Doomed),
    /// Another phone.
    Phone(Which),
}

impl App {
    pub fn new(link: Link) -> Self {
        Self {
            album: Rc::new(Album::new(link.desk.clone())),
            link,
            viewer: None,
            welcomed: None,
            steps: false,
            choosing: None,
            waiting: None,
            placed: !cfg!(windows),
        }
    }

    #[cfg(test)]
    pub fn show(&mut self, phone: crate::tree::Phone) {
        self.viewer = Some(Viewer::new(phone, self.album.clone(), self.viewer.as_ref()));
    }

    /// What does not need a click.
    fn advance(&mut self, ctx: &Context) {
        if let Some(phone) = self.link.result() {
            self.viewer = Some(Viewer::new(phone, self.album.clone(), self.viewer.as_ref()));
        }
        let gone = self.link.status().deleted.take();
        // An app takes more than its own size, and that is only known by asking again.
        if let (Some(gone), Some(viewer)) = (gone, &mut self.viewer)
            && viewer.forget(&gone)
            && matches!(gone.what, What::App(_))
            && viewer.phone.source == Source::Cable
        {
            self.link.order(Order::Scan);
        }
        let (ready, busy) = {
            let s = self.link.status();
            let ready = (s.cable == Cable::Ready).then(|| s.shown.clone());
            (ready, s.job.is_some())
        };
        if self.welcomed != ready {
            self.welcomed = None;
        }
        if ready.is_some() && !busy && self.welcomed.is_none() && self.waiting.is_none() {
            self.welcomed = ready;
            // It does not take away what somebody is looking at.
            let real = |v: &Viewer| v.phone.source != Source::Example;
            if !self.viewer.as_ref().is_some_and(real) {
                self.link.order(Order::Scan);
            }
            self.link.order(Order::Look);
        }

        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.waiting = Some(path);
        }
        match self.choosing.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(path)) => {
                self.waiting = path.or(self.waiting.take());
                self.choosing = None;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.choosing = None,
            _ => {}
        }
        if !busy && let Some(path) = self.waiting.take() {
            let ctx = ctx.clone();
            self.link.open_file(path, move || ctx.request_repaint());
        }
    }

    /// Windows puts the window in the middle of the screen, and its bar can cover the end of it.
    fn place(&mut self, ctx: &Context) {
        let (outer, inner, screen) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.monitor_size)
        });
        if let (Some(outer), Some(inner), Some(screen)) = (outer, inner, screen) {
            self.placed = true;
            if let Some(better) = above_the_bar(outer, screen) {
                let edges = outer.size() - inner.size();
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(better.size() - edges));
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(better.min));
            }
        }
    }

    fn answer(&mut self, ask: Ask, ctx: &Context) {
        self.link.status().error = None;
        match ask {
            Ask::Scan => {
                self.link.order(Order::Scan);
                self.link.order(Order::Look);
            }
            Ask::Report(found) => self.link.order(Order::Open(found)),
            Ask::Steps => self.steps = true,
            Ask::Delete(this) => self.link.order(Order::Delete(this)),
            Ask::Phone(this) => {
                let same = self.link.status().shown.as_ref() == Some(&this);
                let source = self.viewer.as_ref().map(|v| v.phone.source);
                if !self.link.choose(this) {
                } else if !same {
                    self.viewer = None;
                } else if matches!(source, Some(Source::Report | Source::Example)) {
                    self.link.order(Order::Scan);
                }
            }
            Ask::Example => self.viewer = Some(Viewer::new(example(1), self.album.clone(), None)),
            Ask::Choose if self.choosing.is_none() => {
                let (send, receive) = mpsc::channel();
                self.choosing = Some(receive);
                let ctx = ctx.clone();
                let choose = move || {
                    let dialog = rfd::FileDialog::new().set_title("Open Apple's full report");
                    let _ = send.send(dialog.pick_file());
                    ctx.request_repaint();
                };
                // macOS only opens it from the main thread; the others would freeze the window.
                if cfg!(target_os = "macos") {
                    choose();
                } else {
                    std::thread::spawn(choose);
                }
            }
            Ask::Choose => {}
        }
    }

    fn header(&self, ui: &mut Ui, now: &Now, p: &Palette) -> Option<Ask> {
        let mut ask = None;
        let size = vec2(ui.available_width(), 32.0);
        let row = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, row, |ui| {
            let muted = |t: &str| RichText::new(t).font(text(14.0)).color(p.muted);
            match &self.viewer {
                None => {
                    ui.label(RichText::new("PhoneDiskGrid").font(strong(20.0)));
                }
                Some(v) => {
                    ui.label(RichText::new(&v.phone.name).font(strong(20.0)));
                    ui.add_space(2.0);
                    ui.label(muted(&v.phone.about));
                    ui.add_space(4.0);
                    let words = match v.phone.source {
                        Source::Cable | Source::Android => "Over the cable",
                        Source::Report => "Full report",
                        Source::Example => "Made-up data",
                    };
                    let painter = ui.painter();
                    let tag = painter.layout_no_wrap(words.into(), text(12.0), p.muted);
                    let size = tag.size() + vec2(16.0, 7.0);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_filled(rect, 20, p.panel);
                    let at = rect.center() - tag.size() / 2.0;
                    ui.painter().galley(at, tag, p.muted);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = widgets::settings_button(ui, p);
                let panel = egui::Popup::menu(&r)
                    .gap(6.0)
                    .align(egui::RectAlign::BOTTOM_END);
                panel.show(|ui| ask = settings(ui, now, p));
                r.on_hover_text("Settings");
                widgets::theme_button(ui, p);
                if self.viewer.is_none() {
                    return;
                }
                if let Some(job) = &now.job {
                    let (words, done) = told(job);
                    progress(ui, 120.0, done, p);
                    ui.label(muted(&words));
                    return;
                }
                // Only iPhones have one.
                if (self.viewer.as_ref()).is_none_or(|v| v.phone.source != Source::Android) {
                    let r = button(ui, "Full report", false, p);
                    let menu = egui::Popup::menu(&r)
                        .gap(6.0)
                        .align(egui::RectAlign::BOTTOM_END);
                    menu.show(|ui| ask = self.report_menu(ui, now, p));
                }
                if now.cable == Cable::Ready && button(ui, "Scan again", false, p).clicked() {
                    ask = Some(Ask::Scan);
                }
            });
        });
        ask
    }

    fn report_menu(&self, ui: &mut Ui, now: &Now, p: &Palette) -> Option<Ask> {
        let mut ask = None;
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.set_width(300.0);
        for found in now.reports.iter().take(5) {
            let name = format!("On the iPhone, {}", found.date.format("%-d %b %Y, %H:%M"));
            if menu_row(ui, &name, &size_text(found.size), p).clicked() {
                ask = Some(Ask::Report(found.clone()));
            }
        }
        if menu_row(ui, "Choose a file…", "", p).clicked() {
            ask = Some(Ask::Choose);
        }
        if menu_row(ui, "How to make one", "", p).clicked() {
            ask = Some(Ask::Steps);
        }
        ask
    }

    fn error(&self, ui: &mut Ui, words: &str, p: &Palette) {
        ui.add_space(8.0);
        let frame = egui::Frame::new().fill(p.panel).corner_radius(8);
        let shown = frame
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let room = ui.available_width() - 34.0;
                    let words = RichText::new(words).font(text(13.5));
                    ui.add_sized(
                        vec2(room, 0.0),
                        egui::Label::new(words).wrap().halign(Align::LEFT),
                    );
                    let (rect, r) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                    describe(&r, Role::Button, "Close");
                    let c = rect.center();
                    for d in [vec2(4.5, 4.5), vec2(4.5, -4.5)] {
                        let line = Stroke::new(1.6, if r.hovered() { p.ink } else { p.muted });
                        ui.painter().line_segment([c - d, c + d], line);
                    }
                    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.link.status().error = None;
                    }
                });
            });
        let rect = shown.response.rect;
        let edge = Rect::from_min_size(rect.min, vec2(4.0, rect.height()));
        ui.painter().rect_filled(edge, 2, p.wrong);
    }

    /// Before there is something to show.
    fn start(&self, ui: &mut Ui, now: &Now, p: &Palette) -> Option<Ask> {
        let mut ask = None;
        let tall = 400.0;
        ui.add_space(((ui.available_height() - tall) / 2.4).max(8.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(520.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            picture(ui, now, p);
            ui.add_space(14.0);
            let (title, words) = match &now.job {
                Some(job) => {
                    let name = match job {
                        Job::Apps | Job::Files { .. } => "Reading your phone…",
                        _ => "Opening the report…",
                    };
                    (name, told(job).0)
                }
                None => state(&now.cable),
            };
            ui.label(RichText::new(title).font(strong(22.0)));
            ui.label(RichText::new(words).font(text(15.0)).color(p.muted));
            if let Some(job) = &now.job {
                ui.add_space(8.0);
                progress(ui, 260.0, told(job).1, p);
                return;
            }
            if now.cable == Cable::Ready {
                ui.add_space(6.0);
                if button(ui, "Scan", true, p).clicked() {
                    ask = Some(Ask::Scan);
                }
            }
            if cfg!(windows) && now.cable == Cable::NoService {
                ui.add_space(6.0);
                if button(ui, "Get Apple Devices", true, p).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(APPLE_DEVICES));
                }
            }

            ui.add_space(26.0);
            let (line, _) = ui.allocate_exact_size(vec2(320.0, 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0, p.line);
            ui.add_space(18.0);
            let drop = if cfg!(target_os = "linux") {
                "Already have Apple's full report?"
            } else {
                "Already have Apple's full report? Drop it here, or choose it."
            };
            ui.label(RichText::new(drop).font(text(14.0)).color(p.muted));
            ui.add_space(4.0);
            ui.allocate_ui(vec2(312.0, 34.0), |ui| {
                ui.horizontal(|ui| {
                    if button(ui, "Choose file", false, p).clicked() {
                        ask = Some(Ask::Choose);
                    }
                    if button(ui, "How to make it", false, p).clicked() {
                        ask = Some(Ask::Steps);
                    }
                    if button(ui, "Example", false, p).clicked() {
                        ask = Some(Ask::Example);
                    }
                });
            });
        });
        ask
    }

    fn steps(&mut self, ctx: &Context, p: &Palette) {
        let window = egui::Modal::new(egui::Id::unique("steps")).frame(
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(14)
                .inner_margin(24.0),
        );
        let shown = window.show(ctx, |ui| {
            ui.set_width(470.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(RichText::new("How to make the full report").font(strong(18.0)));
            let words = "Apple makes it on the iPhone itself, with every file in it. It takes about \
                         20 minutes and needs around 2 GB of free space.";
            ui.label(RichText::new(words).font(text(13.5)).color(p.muted));
            ui.add_space(4.0);
            for (i, step) in [
                "In Safari, on the iPhone, open developer.apple.com/feedback-assistant/profiles-and-logs \
                 and sign in with your Apple account.",
                "Find \"Disk Space Diagnostics (FSMetadata)\" for iOS and tap Profile.",
                "Open Settings, tap Profile Downloaded and install it.",
                "Unplug the cable and turn on airplane mode, as Apple asks.",
                "In Settings › Privacy & Security › Analytics & Improvements, tap \"Snapshot \
                 filesystem metadata\" and wait.",
                "Plug the cable in again: the report shows up in \"Full report\".",
            ]
            .into_iter()
            .enumerate()
            {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (dot, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 11.0, p.panel);
                    let middle = egui::Align2::CENTER_CENTER;
                    let number = (i + 1).to_string();
                    ui.painter().text(dot.center(), middle, number, strong(12.0), p.ink);
                    ui.add(egui::Label::new(RichText::new(step).font(text(13.5))).wrap());
                });
            }
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                button(ui, "Got it", true, p).clicked()
            })
            .inner
        });
        if shown.inner || shown.should_close() {
            self.steps = false;
        }
    }
}

/// A picture of what the thread of the phone is doing, for one frame.
struct Now {
    cable: Cable,
    /// Looking for reports is not told: nobody waits for it.
    job: Option<Job>,
    error: Option<String>,
    reports: Vec<Found>,
    udid: String,
    phones: Vec<Plugged>,
    shown: Option<Which>,
    /// If another phone can be chosen.
    free: bool,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.advance(&ctx);
        if !self.placed {
            self.place(&ctx);
        }
        let p = Palette::of(ui.theme());
        let now = {
            let s = self.link.status();
            Now {
                cable: s.cable.clone(),
                job: s.job.clone().filter(|j| *j != Job::Looking),
                error: s.error.clone(),
                reports: s.reports.clone().unwrap_or_default(),
                udid: s.udid.clone(),
                phones: s.phones.clone(),
                shown: s.shown.clone(),
                free: s.free(),
            }
        };
        self.album.receive(&ctx, now.cable == Cable::Ready);
        let mut ask = None;
        let frame = widgets::margin(p, 22, 22, 14, 8);
        widgets::top("header", frame, ui, |ui| {
            ask = self.header(ui, &now, p);
            if let Some(words) = &now.error {
                self.error(ui, words, p);
            }
        });
        if let Some(viewer) = &mut self.viewer {
            let outside = Outside {
                reports: !now.reports.is_empty(),
                udid: (now.cable == Cable::Ready).then(|| now.udid.clone()),
                busy: now.job.is_some(),
            };
            match viewer.show(ui, &outside, p) {
                Some(Want::Delete(this)) => ask = Some(Ask::Delete(this)),
                Some(Want::Report) => {
                    ask = Some(match now.reports.first() {
                        Some(newest) => Ask::Report(newest.clone()),
                        None => Ask::Steps,
                    });
                }
                None => {}
            }
        } else {
            egui::CentralPanel::default()
                .frame(widgets::margin(p, 22, 22, 0, 20))
                .show(ui, |ui| ask = ask.take().or(self.start(ui, &now, p)));
        }
        if self.steps {
            self.steps(&ctx, p);
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            drop_here(&ctx, p);
        }
        self.album.ask();
        // Two clicks on the same thing would do the work twice.
        if let Some(ask) = ask
            && (now.job.is_none() || matches!(ask, Ask::Steps | Ask::Phone(_)))
        {
            self.answer(ask, &ctx);
        }
    }
}

/// Where a window fits, if the bar at the bottom of the screen covers a part of it.
fn above_the_bar(window: Rect, screen: Vec2) -> Option<Rect> {
    const BAR: f32 = 48.0;
    let room = screen.y - BAR;
    if window.bottom() <= room || window.top() > screen.y {
        return None;
    }
    let tall = window.height().min(room);
    let at = pos2(window.left(), (room - tall) / 2.0);
    Some(Rect::from_min_size(at, vec2(window.width(), tall)))
}

/// What can be chosen for the whole program.
fn settings(ui: &mut Ui, now: &Now, p: &Palette) -> Option<Ask> {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.set_width(300.0);
    let muted = |words: &str| RichText::new(words).font(text(12.5)).color(p.muted);
    let inside = egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6));
    inside.show(ui, |ui| {
        ui.label(RichText::new("Settings").font(strong(15.0)));
        ui.add_space(6.0);
        ui.label(muted(match now.phones.len() {
            0 => "No phone is plugged in.",
            _ if !now.free => "Another phone can be chosen when this ends.",
            _ => "Phone",
        }));
    });
    let mut ask = None;
    for phone in &now.phones {
        let on = now.shown.as_ref() == Some(&phone.which);
        let note = match phone.which {
            Which::Iphone(_) => "iPhone",
            Which::Android(_) => "Android",
        };
        if widgets::choice(ui, &phone.name, note, on, now.free, p).clicked() {
            ask = Some(Ask::Phone(phone.which.clone()));
        }
    }
    ask
}

fn state(cable: &Cable) -> (&'static str, String) {
    let (title, words) = match cable {
        Cable::Searching | Cable::Connecting => ("Connecting…", ""),
        Cable::NoService => (
            "An iPhone needs Apple's USB service",
            if cfg!(windows) {
                "Install \"Apple Devices\" from the Microsoft Store. If you already have it, open it."
            } else if cfg!(target_os = "linux") {
                "Install usbmuxd with your package manager and plug the iPhone in again."
            } else {
                "Restart the computer and plug the iPhone in again."
            },
        ),
        Cable::Unplugged => (
            "Plug the phone in with the cable",
            "Unlock it so that the computer can see it.",
        ),
        Cable::Transfer => (
            "Choose \"File transfer\" on the phone",
            "Unlock it, pull down the notifications, tap the one about USB and choose \"File transfer\". If it \
             asks to allow access to its data, tap \"Allow\".",
        ),
        Cable::Trust => (
            "Tap \"Trust\" on the iPhone",
            "It will ask for its passcode.",
        ),
        Cable::Locked => (
            "Unlock the iPhone",
            "It is plugged in, but its screen is locked.",
        ),
        Cable::Denied => (
            "The iPhone did not give permission",
            "Unplug it, plug it in again and tap \"Trust\".",
        ),
        Cable::Ready => ("The phone is ready", ""),
        Cable::Failed(e) => return ("Could not connect to the phone", e.clone()),
    };
    let mut words = words.to_owned();
    if mtp::AVAILABLE && matches!(cable, Cable::NoService | Cable::Unplugged) {
        words += "\nOn an Android phone, also choose \"File transfer\" in its USB notification.";
    }
    (title, words)
}

/// The words for a job, and how far it is when that is known.
fn told(job: &Job) -> (String, Option<f32>) {
    let part = |done: u64, total: u64| (total > 0).then_some(done as f32 / total as f32);
    match *job {
        Job::Looking => (String::new(), None),
        Job::Deleting(ref name) => (format!("Deleting {name}"), None),
        Job::Apps => ("Adding up the size of the apps".into(), None),
        Job::Files { files, bytes } => {
            let words = format!("{} files · {}", count_text(files as u32), size_text(bytes));
            (words, None)
        }
        Job::Copying { done, total } => (
            format!("Copying {} of {}", size_text(done), size_text(total)),
            part(done, total).map(|x| x * 0.5),
        ),
        Job::Reading { done, total } => (
            "Reading the report".into(),
            part(done, total).map(|x| 0.5 + x * 0.5),
        ),
    }
}

/// A phone whose blocks light up while it is being read.
fn picture(ui: &mut Ui, now: &Now, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(84.0, 150.0), Sense::hover());
    let busy = now.job.is_some();
    let painter = ui.painter();
    painter.rect(
        rect,
        17,
        p.panel,
        Stroke::new(2.0, p.line),
        StrokeKind::Inside,
    );
    let inside = rect.shrink(9.0);
    let time = ui.input(|i| i.time) as f32;
    // Left, top, right and bottom of each block, in parts of the screen.
    let blocks = [
        (0.0, 0.0, 1.0, 0.38, Kind::Apps),
        (0.0, 0.38, 0.62, 0.72, Kind::Video),
        (0.62, 0.38, 1.0, 0.72, Kind::Photos),
        (0.0, 0.72, 0.45, 1.0, Kind::System),
        (0.45, 0.72, 1.0, 1.0, Kind::Ios),
    ];
    for (i, (left, top, right, bottom, kind)) in blocks.into_iter().enumerate() {
        let at = |x: f32, y: f32| inside.min + vec2(x, y) * inside.size();
        let block = Rect::from_min_max(at(left, top), at(right, bottom)).shrink(1.5);
        let strong = if busy {
            0.25 + 0.75 * ((time * 3.0 - i as f32 * 0.9).sin() * 0.5 + 0.5)
        } else {
            0.0
        };
        let color = p.line.lerp_to_gamma(p.kind(kind), strong);
        painter.rect_filled(block, 5, color);
    }
    if busy {
        ui.ctx().request_repaint();
    } else if now.cable == Cable::Unplugged {
        let c = pos2(rect.center().x, rect.bottom());
        let line = Stroke::new(2.0, p.line);
        ui.painter().line_segment([c, c + vec2(0.0, 12.0)], line);
    }
}

/// Over the whole window, while a file is held above it.
fn drop_here(ctx: &Context, p: &Palette) {
    let id = egui::Id::unique("drop");
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id));
    let all = ctx.content_rect();
    painter.rect_filled(all, 0, p.surface.gamma_multiply(0.9));
    let line = Stroke::new(2.0, p.kind(Kind::Video));
    painter.rect_stroke(all.shrink(18.0), 14, line, StrokeKind::Inside);
    let middle = egui::Align2::CENTER_CENTER;
    painter.text(
        all.center(),
        middle,
        "Drop Apple's report here",
        strong(22.0),
        p.ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_stays_above_the_bar() {
        let window = |top: f32, tall: f32| Rect::from_min_size(pos2(60.0, top), vec2(1160.0, tall));
        // In a big screen it stays where it was.
        assert_eq!(
            above_the_bar(window(170.0, 711.0), vec2(1920.0, 1080.0)),
            None
        );
        // It fits a little higher.
        let better = above_the_bar(window(61.0, 711.0), vec2(1280.0, 800.0));
        assert_eq!(better, Some(window(20.5, 711.0)));
        // It only fits if it is smaller.
        let better = above_the_bar(window(10.0, 711.0), vec2(1280.0, 720.0));
        assert_eq!(better, Some(window(0.0, 672.0)));
    }
}
