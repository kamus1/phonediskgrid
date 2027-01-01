//! The menu of each thing, and the question before deleting something.

use eframe::egui::{
    self, Align, Color32, CursorIcon, Frame, Id as Name, Key, Layout, Modal, Painter, Pos2,
    RectAlign, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::{
    camera,
    phone::{Doomed, What},
    pictures::{self, Album, Picture, Wanted},
    sort::LIVE,
    theme::{Palette, strong, text},
    tree::{Id, Kind, Phone, Source, short, size_text},
    widgets::{button, describe, elided, picture_of},
};

const WIDE: f32 = 250.0;
/// How tall is the picture of what would be deleted.
const PICTURE: f32 = 240.0;
/// The red button does not listen at once: it can appear under a double click.
const CALM_SECONDS: f64 = 0.5;

/// What the program can count on now.
#[derive(Default)]
pub struct Outside {
    /// If the iPhone has a report.
    pub reports: bool,
    /// The phone that is plugged in and ready.
    pub udid: Option<String>,
    pub busy: bool,
}

/// What would be deleted with `id`, that can be the app around it, or why it cannot be from here.
pub fn deletable(phone: &Phone, id: Id, outside: &Outside) -> Result<(Id, Doomed), &'static str> {
    if phone.source == Source::Android {
        return on_android(phone, id, outside);
    }
    let tree = &phone.tree;
    let app = tree.app(id);
    let photo = Wanted::new(tree, id);
    if app.is_none() {
        match tree[id].kind {
            Kind::Photos | Kind::Video if !camera::AVAILABLE => {
                return Err("This is deleted on the iPhone, in Photos.");
            }
            Kind::Photos | Kind::Video if tree[tree[id].parent].name == LIVE => {
                return Err(
                    "It is the part of a Live Photo that moves. It goes away with the photo.",
                );
            }
            Kind::Photos | Kind::Video if photo.is_some() => {}
            Kind::Photos | Kind::Video => return Err("Choose one photo or one video."),
            Kind::Cloud => return Err("This is deleted on the iPhone, in Files."),
            Kind::Ios | Kind::System => return Err("iOS does not let anybody delete it."),
            Kind::Apps => return Err("Choose one of the apps."),
            Kind::Other | Kind::Rest => {
                return Err("This program only deletes apps, photos and videos.");
            }
        }
    }
    if phone.source == Source::Example {
        return Err("This is made-up data.");
    }
    let Some(installed) = &phone.installed else {
        return Err("This report came from a file. Scan the iPhone to delete something from it.");
    };
    let (id, doomed) = match (app, photo) {
        (Some(app), _) => (app, installed.app(&tree[app].name)?),
        (None, Some(photo)) => (id, installed.photo(short(&tree[id]), photo)),
        (None, None) => return Err("This program only deletes apps, photos and videos."),
    };
    match &outside.udid {
        None => Err("Plug the iPhone in to delete it."),
        Some(udid) if *udid != doomed.udid => Err("This is not the iPhone that is plugged in."),
        Some(_) if outside.busy => Err("Wait until the iPhone has been read."),
        Some(_) => Ok((id, doomed)),
    }
}

/// Only one file each time, of any kind.
fn on_android(phone: &Phone, id: Id, outside: &Outside) -> Result<(Id, Doomed), &'static str> {
    let tree = &phone.tree;
    let Some(file) = pictures::file(tree, id) else {
        return Err(match tree[id].kind {
            Kind::Rest => "Android does not let a computer see what is inside, nor delete it.",
            _ if tree.app(id) == Some(id) => {
                "An app is uninstalled on the phone. From here, only its files can be deleted, one by one."
            }
            _ if tree[id].children.is_empty() && tree.places(id).len() > 1 => {
                "There is more than one file with this name. The card says where they are."
            }
            _ => "Choose one file. A folder cannot be deleted from here.",
        });
    };
    let Some(read) = &phone.installed else {
        return Err("Scan the phone to delete something from it.");
    };
    let doomed = read.file(short(&tree[id]), file);
    match &outside.udid {
        None => Err("Plug the phone in to delete it."),
        Some(udid) if *udid != doomed.udid => Err("This is not the phone that is plugged in."),
        Some(_) if outside.busy => Err("Wait until the phone has been read."),
        Some(_) => Ok((id, doomed)),
    }
}

pub enum Choice {
    Open,
    Copy,
    Switch,
    Delete,
}

/// What can be done with one thing.
pub struct Menu {
    pub id: Id,
    at: Pos2,
    fresh: bool,
}

/// What the menu of a thing offers.
pub struct Offer<'a> {
    pub open: bool,
    pub copy: bool,
    /// The name of the other view, and its picture.
    pub other: (&'a str, Mark),
    /// What would be deleted and its name, or why it cannot be.
    pub delete: Result<(Id, &'a str), &'a str>,
}

impl Menu {
    pub fn new(id: Id, at: Pos2) -> Self {
        Self {
            id,
            at,
            fresh: true,
        }
    }

    /// Returns what was chosen, and if it is still open.
    pub fn show(
        &mut self,
        ui: &Ui,
        phone: &Phone,
        offer: &Offer,
        p: &Palette,
    ) -> (Option<Choice>, bool) {
        let name = Name::unique("options");
        let opening = std::mem::take(&mut self.fresh);
        let mut choice = None;
        egui::Popup::new(name, ui.ctx().clone(), self.at, ui.layer_id())
            .kind(egui::PopupKind::Menu)
            .align(RectAlign::BOTTOM_START)
            .open_memory(opening.then_some(egui::SetOpenCommand::Bool(true)))
            .show(|ui| {
                ui.set_width(WIDE);
                ui.spacing_mut().item_spacing.y = 2.0;
                let n = &phone.tree[self.id];
                title(ui, short(n), &size_text(n.size), p);
                if offer.open && row(ui, "Open", Mark::Open, p.ink, p).clicked() {
                    choice = Some(Choice::Open);
                }
                if offer.copy && row(ui, "Copy the path", Mark::Copy, p.ink, p).clicked() {
                    choice = Some(Choice::Copy);
                }
                if row(ui, offer.other.0, offer.other.1, p.ink, p).clicked() {
                    choice = Some(Choice::Switch);
                }
                line(ui, p);
                match offer.delete {
                    Ok((id, name)) => {
                        let words = if id == self.id {
                            format!("Delete {name}…")
                        } else {
                            // It is something inside of the app, and this is much more than it.
                            format!("Delete all of {name}…")
                        };
                        if row(ui, &words, Mark::Bin, p.wrong, p).clicked() {
                            choice = Some(Choice::Delete);
                        }
                    }
                    Err(why) => cannot(ui, why, p),
                }
            });
        (choice, egui::Popup::is_id_open(ui.ctx(), name))
    }
}

fn title(ui: &mut Ui, name: &str, size: &str, p: &Palette) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    describe(&r, Role::Label, &format!("Options of {name}"));
    let size = ui
        .painter()
        .layout_no_wrap(size.into(), text(12.5), p.muted);
    let room = rect.width() - size.size().x - 30.0;
    let name = elided(ui.painter(), name, strong(13.0), room);
    let y = rect.center().y;
    let at = pos2(rect.left() + 10.0, y - name.size().y / 2.0);
    ui.painter().galley(at, name, p.ink);
    let at = pos2(rect.right() - 10.0 - size.size().x, y - size.size().y / 2.0);
    ui.painter().galley(at, size, p.muted);
    line(ui, p);
}

fn line(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    let line = Stroke::new(1.0, p.line);
    ui.painter().hline(rect.x_range(), rect.center().y, line);
}

fn row(ui: &mut Ui, name: &str, mark: Mark, color: Color32, p: &Palette) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    describe(&r, Role::Button, name);
    if r.hovered() || r.has_focus() {
        let back = if color == p.ink {
            p.panel
        } else {
            color.gamma_multiply(0.14)
        };
        ui.painter().rect_filled(rect, 7, back);
    }
    let y = rect.center().y;
    mark.draw(ui.painter(), pos2(rect.left() + 18.0, y), color);
    let words = elided(ui.painter(), name, text(13.5), rect.width() - 46.0);
    let at = pos2(rect.left() + 36.0, y - words.size().y / 2.0);
    ui.painter().galley(at, words, color);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn cannot(ui: &mut Ui, why: &str, p: &Palette) {
    let grey = p.muted.gamma_multiply(0.7);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    describe(&r, Role::Label, "Delete, not available");
    let y = rect.center().y;
    Mark::Bin.draw(ui.painter(), pos2(rect.left() + 18.0, y), grey);
    let words = ui
        .painter()
        .layout_no_wrap("Delete".into(), text(13.5), grey);
    let at = pos2(rect.left() + 36.0, y - words.size().y / 2.0);
    ui.painter().galley(at, words, grey);
    ui.horizontal(|ui| {
        ui.add_space(36.0);
        ui.vertical(|ui| {
            ui.set_width(WIDE - 46.0);
            ui.label(RichText::new(why).font(text(12.5)).color(p.muted));
            ui.add_space(6.0);
        });
    });
}

/// The small picture beside a name.
#[derive(Clone, Copy)]
pub enum Mark {
    Open,
    Copy,
    Grid,
    List,
    Bin,
}

impl Mark {
    fn draw(self, painter: &Painter, c: Pos2, color: Color32) {
        let pen = Stroke::new(1.4, color);
        let rect = |x: f32, y: f32, wide: f32, tall: f32| {
            egui::Rect::from_min_size(c + vec2(x, y), vec2(wide, tall))
        };
        let middle = StrokeKind::Middle;
        let path = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| c + vec2(x, y)).collect();
            painter.line(points, pen);
        };
        match self {
            Self::Open => {
                path(&[(-6.0, -4.5), (-1.8, -4.5), (0.0, -2.5), (6.0, -2.5)]);
                path(&[(6.0, -2.5), (6.0, 5.0), (-6.0, 5.0), (-6.0, -4.5)]);
            }
            Self::Copy => {
                painter.rect_stroke(rect(-2.5, -2.5, 8.0, 8.0), 1.5, pen, middle);
                path(&[
                    (-4.5, 2.5),
                    (-5.5, 2.5),
                    (-5.5, -5.5),
                    (2.5, -5.5),
                    (2.5, -4.5),
                ]);
            }
            Self::Grid => {
                painter.rect_stroke(rect(-5.5, -5.5, 5.0, 11.0), 1, pen, middle);
                painter.rect_stroke(rect(-0.5, -5.5, 6.0, 5.0), 1, pen, middle);
                painter.rect_stroke(rect(-0.5, -0.5, 6.0, 6.0), 1, pen, middle);
            }
            Self::List => {
                for y in [-4.0, 0.0, 4.0] {
                    path(&[(-2.5, y), (6.0, y)]);
                    painter.circle_filled(c + vec2(-5.2, y), 1.1, color);
                }
            }
            Self::Bin => {
                path(&[(-6.0, -4.0), (6.0, -4.0)]);
                path(&[(-2.2, -4.2), (-2.2, -6.2), (2.2, -6.2), (2.2, -4.2)]);
                path(&[(-4.6, -4.0), (-3.9, 6.2), (3.9, 6.2), (4.6, -4.0)]);
                path(&[(-1.6, -1.2), (-1.4, 3.6)]);
                path(&[(1.6, -1.2), (1.4, 3.6)]);
            }
        }
    }
}

/// Before deleting something.
pub struct Question {
    pub id: Id,
    since: f64,
    fresh: bool,
}

impl Question {
    pub fn new(id: Id, now: f64) -> Self {
        Self {
            id,
            since: now,
            fresh: true,
        }
    }

    /// Returns what to delete when it is confirmed, and if the question is still open.
    pub fn show(
        &mut self,
        ui: &Ui,
        phone: &Phone,
        album: &Album,
        outside: &Outside,
        p: &Palette,
    ) -> (Option<Doomed>, bool) {
        let n = &phone.tree[self.id];
        // The phone can be unplugged while the question is there.
        let doomed = deletable(phone, self.id, outside);
        let opening = std::mem::take(&mut self.fresh);
        let frame = Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(14)
            .inner_margin(22.0);
        let modal = Modal::new(Name::unique("question")).frame(frame);
        let shown = modal.show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(format!("Delete {}?", short(n))).font(strong(18.0)));
            if let Some(photo) = Wanted::new(&phone.tree, self.id) {
                let picture = album.get(&photo);
                let tall = match picture {
                    Picture::Nothing(_) => 44.0,
                    _ => PICTURE,
                };
                let room = vec2(ui.available_width(), tall);
                picture_of(ui, &picture, &n.name, room, p);
            }
            let size = size_text(n.size);
            let words = match doomed.as_ref().map(|(_, d)| &d.what) {
                Ok(What::App(_)) => format!(
                    "It takes {size} on {}. The app is deleted with all its data, and it cannot be \
                     recovered.",
                    phone.name
                ),
                Ok(What::Photo(_)) => format!(
                    "It takes {size} on {}. It is deleted at once from the Photos app, and it cannot be \
                     recovered. With iCloud Photos, it goes away from your other devices too.",
                    phone.name
                ),
                Ok(What::File(file)) => {
                    let app = phone.tree.app(self.id).map(|app| &phone.tree[app].name);
                    let app = app.map_or(String::new(), |app| {
                        format!(" It is a file of {app}, that could miss it.")
                    });
                    let folder = file.path.rsplit_once('/').map_or("", |(folder, _)| folder);
                    format!(
                        "It takes {size} on {}, in {folder}. It is deleted at once, without going to any \
                         bin, and it cannot be recovered.{app}",
                        phone.name
                    )
                }
                Err(why) => (*why).to_owned(),
            };
            ui.label(RichText::new(words).font(text(14.0)).color(p.muted));
            ui.add_space(8.0);
            let row = Layout::right_to_left(Align::Center);
            ui.with_layout(row, |ui| {
                let sure = doomed.is_ok() && red_button(ui, "Delete", p).clicked();
                let cancel = button(ui, "Cancel", false, p);
                // So that Enter does not delete.
                if opening {
                    cancel.request_focus();
                }
                (sure, cancel.clicked())
            })
            .inner
        });
        let (sure, cancel) = shown.inner;
        let calm = ui.input(|i| i.time) - self.since >= CALM_SECONDS;
        if sure && calm {
            return (doomed.ok().map(|(_, doomed)| doomed), false);
        }
        let leave = cancel || shown.should_close() || ui.input(|i| i.key_pressed(Key::Escape));
        (None, !leave)
    }
}

fn red_button(ui: &mut Ui, name: &str, p: &Palette) -> Response {
    let ink = Palette::ink_on(p.wrong);
    let words = ui.painter().layout_no_wrap(name.into(), strong(13.0), ink);
    let (rect, r) = ui.allocate_exact_size(words.size() + vec2(50.0, 15.0), Sense::click());
    describe(&r, Role::Button, name);
    let over = r.hovered() || r.has_focus();
    let fill = if over {
        p.wrong.lerp_to_gamma(p.ink, 0.15)
    } else {
        p.wrong
    };
    ui.painter().rect_filled(rect, 8, fill);
    let y = rect.center().y;
    Mark::Bin.draw(ui.painter(), pos2(rect.left() + 21.0, y), ink);
    let at = pos2(rect.left() + 36.0, y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    r.on_hover_cursor(CursorIcon::PointingHand)
}
