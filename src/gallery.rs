//! The photos and the videos, big and one at a time.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::Duration,
};

use eframe::egui::{
    self, Color32, Context, CursorIcon, Key, Mesh, Modifiers, PointerButton, Pos2, Rect, Response,
    RichText, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions,
    Ui, Vec2, pos2, vec2,
};

use crate::{
    film::{Still, Turn, UPRIGHT, photo},
    menu::{Mark, mark_button},
    pictures::{Album, Picture, Wanted},
    player::{Now, Player},
    reader::Reader,
    sort::{LIVE, is_photo, is_video},
    theme::{Palette, strong, text},
    tree::{Id, Tree, date_text, short, size_text},
    widgets::{self, describe, elided},
    words::{say, t},
};

/// The longest side that is worth having of a photo, and of a video.
const PHOTO: u32 = 2560;
const VIDEO: u32 = 1600;
/// Passing quickly, nothing is brought.
const CALM_SECONDS: f64 = 0.12;
/// The row of small pictures.
const SMALL: f32 = 60.0;
const STEP: f32 = SMALL + 6.0;
/// Where a video is stopped and moved.
const CONTROLS: f32 = 44.0;

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Newest,
    Biggest,
}

pub enum Act {
    Leave,
    Delete(Id),
    Options(Id),
}

/// With all its detail.
struct Full {
    texture: TextureHandle,
    turn: Turn,
}

impl Full {
    fn new(ctx: &Context, still: Still) -> Self {
        Self {
            texture: ctx.load_texture("full", still.image, TextureOptions::LINEAR),
            turn: still.turn,
        }
    }
}

enum Load {
    Coming(Receiver<Option<Still>>, #[expect(dead_code)] Over),
    Here(Full),
    Not,
}

/// Tells who was reading that nobody needs it any more.
struct Over(Arc<AtomicBool>);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

struct Video {
    file: Wanted,
    player: Player,
    picture: Option<Full>,
}

pub struct Gallery {
    order: Order,
    items: Vec<Id>,
    /// What the items were looked for.
    made_for: Option<(Id, Order)>,
    at: usize,
    /// The one that was there was deleted: the next one takes its place.
    gone: bool,
    /// Since when this one is being seen.
    since: f64,
    /// The row of small pictures has to go to this one.
    reveal: bool,
    photos: Vec<(Wanted, Load)>,
    video: Option<Video>,
    muted: bool,
    plugged: bool,
}

impl Gallery {
    pub fn new(before: Option<&Self>) -> Self {
        Self {
            order: before.map_or(Order::Newest, |b| b.order),
            items: vec![],
            made_for: None,
            at: 0,
            gone: false,
            since: 0.0,
            reveal: true,
            photos: vec![],
            video: None,
            muted: before.is_some_and(|b| b.muted),
            plugged: false,
        }
    }

    /// Something was deleted.
    pub fn refresh(&mut self) {
        self.made_for = None;
        self.gone = true;
    }

    /// Nothing is read or heard any more.
    pub fn stop(&mut self) {
        self.photos.clear();
        self.video = None;
        self.reveal = true;
    }

    /// The ones that are inside of `here`, and which one is seen.
    fn find(&mut self, tree: &Tree, here: Id, chosen: Option<Id>, now: f64) -> Option<Id> {
        let fresh = self.made_for != Some((here, self.order));
        if fresh {
            self.made_for = Some((here, self.order));
            self.items = inside(tree, here);
            match self.order {
                Order::Newest => self.items.sort_by_key(|&id| {
                    let n = &tree[id];
                    (std::cmp::Reverse(n.modified), std::cmp::Reverse(&n.name))
                }),
                Order::Biggest => self
                    .items
                    .sort_by_key(|&id| std::cmp::Reverse(tree[id].size)),
            }
            self.reveal = true;
        }
        let same = self
            .items
            .get(self.at)
            .is_some_and(|&id| chosen == Some(id));
        if fresh || !same {
            let place = chosen.and_then(|id| self.items.iter().position(|&i| i == id));
            let gone = std::mem::take(&mut self.gone);
            self.at = place.unwrap_or(if gone { self.at } else { 0 });
            self.at = self.at.min(self.items.len().saturating_sub(1));
            (self.since, self.reveal) = (now, true);
        }
        self.items.get(self.at).copied()
    }

    /// Brings this one, and then the ones beside it.
    fn bring(&mut self, ctx: &Context, tree: &Tree, album: &Album, calm: bool) {
        let near = [self.at, self.at + 1, self.at.wrapping_sub(1)];
        let near = near.iter().filter_map(|&i| self.items.get(i));
        let near: Vec<_> = near
            .filter(|&&id| !is_video(&tree[id].name))
            .filter_map(|&id| Wanted::new(tree, id))
            .collect();
        self.photos.retain(|(file, _)| near.contains(file));
        for (_, load) in &mut self.photos {
            let Load::Coming(hear, _) = load else {
                continue;
            };
            match hear.try_recv() {
                Ok(Some(still)) => *load = Load::Here(Full::new(ctx, still)),
                Ok(None) | Err(TryRecvError::Disconnected) => *load = Load::Not,
                Err(TryRecvError::Empty) => {}
            }
        }
        if !calm || !album.is_plugged() {
            return;
        }
        for file in near {
            match self.photos.iter().find(|p| p.0 == file) {
                Some((_, Load::Coming(..))) => return,
                Some(_) => {}
                None => {
                    let over = Arc::new(AtomicBool::new(false));
                    let reader = Reader::new(album.parts(), file.clone(), over.clone());
                    let (tell, hear) = channel();
                    let (ctx, name) = (ctx.clone(), file.path.clone());
                    std::thread::spawn(move || {
                        let _ = tell.send(photo(Box::new(reader), &name, PHOTO));
                        ctx.request_repaint();
                    });
                    self.photos.push((file, Load::Coming(hear, Over(over))));
                    return;
                }
            }
        }
    }

    /// The video of now, stopped in its first picture until it is played.
    fn roll(
        &mut self,
        ctx: &Context,
        file: Option<&Wanted>,
        album: &Album,
        calm: bool,
    ) -> Option<Now> {
        if self.video.as_ref().map(|v| &v.file) != file {
            self.video = None;
        }
        let file = file?;
        if self.video.is_none() && calm && album.is_plugged() {
            let (parts, again) = (album.parts(), ctx.clone());
            let player = Player::new(
                |over| Box::new(Reader::new(parts, file.clone(), over)),
                &file.path,
                VIDEO,
                self.muted,
                move || again.request_repaint(),
            );
            self.video = Some(Video {
                file: file.clone(),
                player,
                picture: None,
            });
        }
        let video = self.video.as_mut()?;
        let (still, now) = video.player.show();
        if let Some(still) = still {
            match &mut video.picture {
                Some(full) => {
                    full.texture.set(still.image, TextureOptions::LINEAR);
                    full.turn = still.turn;
                }
                none => *none = Some(Full::new(ctx, still)),
            }
        }
        if let Some(wait) = now.wait {
            ctx.request_repaint_after(wait);
        }
        Some(now)
    }

    fn go(&mut self, to: usize, now: f64) {
        let to = to.min(self.items.len().saturating_sub(1));
        if to != self.at {
            (self.at, self.since, self.reveal) = (to, now, true);
        }
    }

    /// Draws everything. `active` is if the keys are for it, and `cannot` says why this one cannot be deleted.
    /// Returns the one that is seen.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        tree: &Tree,
        (here, chosen): (Id, Option<Id>),
        album: &Album,
        cannot: impl Fn(Id) -> Option<&'static str>,
        active: bool,
        p: &Palette,
    ) -> (Option<Id>, Option<Act>) {
        let time = ui.input(|i| i.time);
        if album.is_plugged() != self.plugged {
            // What could not be read is tried again.
            self.plugged = album.is_plugged();
            self.photos.retain(|(_, load)| !matches!(load, Load::Not));
            self.video = None;
        }
        if self.find(tree, here, chosen, time).is_none() {
            let middle = egui::Align2::CENTER_CENTER;
            let area = ui.available_rect_before_wrap();
            let words = t("No photos or videos");
            ui.painter()
                .text(area.center(), middle, words, text(14.0), p.muted);
            return (None, None);
        }
        let mut act = None;
        if active {
            let key = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            let (at, last) = (self.at, self.items.len() - 1);
            if key(Key::ArrowRight) {
                self.go(at + 1, time);
            }
            if key(Key::ArrowLeft) {
                self.go(at.saturating_sub(1), time);
            }
            if key(Key::Home) {
                self.go(0, time);
            }
            if key(Key::End) {
                self.go(last, time);
            }
            if key(Key::Space)
                && let Some(video) = &self.video
            {
                video.player.toggle();
            }
            if key(Key::Delete) && cannot(self.items[self.at]).is_none() {
                act = Some(Act::Delete(self.items[self.at]));
            }
        } else if let Some(video) = &self.video {
            video.player.pause();
        }

        let id = self.items[self.at];
        ui.spacing_mut().item_spacing.y = 8.0;
        if let Some(other) = self.about(ui, tree, id, cannot(id), p) {
            act = Some(other);
        }
        let area = ui.available_rect_before_wrap();
        let below = area.bottom() - SMALL - 14.0;
        let stage = area.with_max_y(below - 8.0);
        if self.stage(ui, stage, tree, album, time, p) {
            act = Some(Act::Options(id));
        }
        self.row(ui, area.with_min_y(below), tree, album, time, p);
        (self.items.get(self.at).copied(), act)
    }

    /// Its name, the order, the bin and the cross.
    fn about(
        &mut self,
        ui: &mut Ui,
        tree: &Tree,
        id: Id,
        cannot: Option<&str>,
        p: &Palette,
    ) -> Option<Act> {
        let n = &tree[id];
        let mut act = None;
        let size = vec2(ui.available_width(), 32.0);
        let row = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(size, row, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let room = (ui.available_width() - 440.0).max(60.0);
            let name = elided(ui.painter(), &tree.name(id), strong(13.5), room);
            ui.add(egui::Label::new(name).selectable(false));
            ui.label(RichText::new(size_text(n.size)).font(text(13.0)));
            if n.modified > 0 {
                let date = date_text(n.modified, "%-d %b %Y, %H:%M");
                ui.label(RichText::new(date).font(text(13.0)).color(p.muted));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if mark_button(ui, Mark::Cross, "Close", 30.0, p).clicked() {
                    act = Some(Act::Leave);
                }
                match cannot {
                    None if mark_button(ui, Mark::Bin, "Delete…", 30.0, p).clicked() => {
                        act = Some(Act::Delete(id));
                    }
                    None => {}
                    Some(why) => {
                        let (rect, r) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        describe(&r, Role::Label, t("Delete, not available"));
                        let grey = p.muted.gamma_multiply(0.6);
                        Mark::Bin.draw(ui.painter(), rect.center(), grey);
                        r.on_hover_text(t(why));
                    }
                }
                ui.add_space(6.0);
                let on = usize::from(self.order == Order::Biggest);
                let names = ["Newest", "Biggest"];
                if let Some(tab) = widgets::tabs(ui, vec2(164.0, 30.0), names, on, p) {
                    self.order = [Order::Newest, Order::Biggest][tab];
                }
            });
        });
        act
    }

    /// The big one. Returns if its options are wanted.
    fn stage(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        tree: &Tree,
        album: &Album,
        time: f64,
        p: &Palette,
    ) -> bool {
        let id = self.items[self.at];
        let n = &tree[id];
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(area, 10, p.panel);
        let calm = time - self.since >= CALM_SECONDS;
        if !calm {
            ctx.request_repaint_after(Duration::from_secs_f64(CALM_SECONDS));
        }
        self.bring(&ctx, tree, album, calm);
        let wanted = Wanted::new(tree, id);
        let video = is_video(&n.name);
        let now = self.roll(&ctx, wanted.as_ref().filter(|_| video), album, calm);

        let r = ui.interact(area, ui.scope_id().with("stage"), Sense::click());
        let room = if video {
            area.with_max_y(area.bottom() - CONTROLS)
        } else {
            area
        };
        let (full, failed) = if video {
            let full = self.video.as_ref().and_then(|v| v.picture.as_ref());
            (full, now.is_some_and(|n| n.failed))
        } else {
            let load = self.photos.iter().find(|(f, _)| wanted.as_ref() == Some(f));
            match load.map(|l| &l.1) {
                Some(Load::Here(full)) => (Some(full), false),
                Some(Load::Not) => (None, true),
                _ => (None, false),
            }
        };
        let words = if full.is_some() {
            "Big picture of {}"
        } else {
            "Small picture of {}"
        };
        describe(&r, Role::Image, &say(words, &[&n.name]));
        // The small one is asked for first, and it stays below until the big one comes.
        let small = wanted.as_ref().map(|w| album.get(w));
        let mut why = match &small {
            Some(Picture::Nothing(why)) if !album.is_plugged() => Some(*why),
            _ if failed && video => Some("It cannot be played"),
            _ if failed => Some("It cannot be opened"),
            _ => None,
        };
        if let Some(full) = full {
            paint(ui, &full.texture, full.turn, room, f32::MAX);
            why = why.filter(|_| failed);
        } else if let Some(Picture::Ready(small)) = &small {
            paint(ui, small, UPRIGHT, room, f32::MAX);
        } else if why.is_none() {
            ui.put(
                Rect::from_center_size(room.center(), Vec2::splat(28.0)),
                egui::Spinner::new().size(28.0).color(p.muted),
            );
        }
        if let Some(why) = why.map(t) {
            let words = ui.painter().layout_no_wrap(why.into(), text(13.5), p.ink);
            let at = Rect::from_center_size(room.center(), words.size() + vec2(28.0, 16.0));
            ui.painter().rect_filled(at, 9, p.surface);
            ui.painter().galley(at.min + vec2(14.0, 8.0), words, p.ink);
            describe(
                &ui.interact(at, r.id.with("why"), Sense::hover()),
                Role::Label,
                why,
            );
        }

        let plays = now.filter(|n| !n.failed && full.is_some());
        if let Some(now) = plays {
            if !now.playing {
                play_mark(ui, room.center());
            }
            let bar = area.with_min_y(room.bottom());
            self.controls(ui, bar, now, p);
        }
        for (at, mark, name, to) in [
            (
                area.left() + 30.0,
                Mark::Back,
                "Previous",
                self.at.checked_sub(1),
            ),
            (area.right() - 30.0, Mark::Next, "Next", Some(self.at + 1)),
        ] {
            let Some(to) = to.filter(|&to| to < self.items.len()) else {
                continue;
            };
            let c = pos2(at, room.center().y);
            let rect = Rect::from_center_size(c, Vec2::splat(40.0));
            let side = ui.interact(rect, r.id.with(name), Sense::click());
            describe(&side, Role::Button, t(name));
            let fill = if side.hovered() { 1.0 } else { 0.7 };
            ui.painter()
                .circle_filled(c, 20.0, p.surface.gamma_multiply(fill));
            mark.draw(ui.painter(), c, p.ink);
            if side.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.go(to, time);
            }
        }
        let r = if plays.is_some() {
            r.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            r
        };
        if plays.is_some()
            && r.clicked_by(PointerButton::Primary)
            && let Some(video) = &self.video
        {
            video.player.toggle();
            ctx.request_repaint();
        }
        r.secondary_clicked()
    }

    /// Stops it, moves it, and takes its sound away.
    fn controls(&mut self, ui: &Ui, area: Rect, now: Now, p: &Palette) {
        let Some(video) = &self.video else { return };
        let y = area.center().y;
        let button = |x: f32, mark: Mark, name: &str| -> Response {
            let rect = Rect::from_center_size(pos2(x, y), Vec2::splat(32.0));
            let r = ui.interact(
                rect,
                ui.scope_id().with(("control", x as i32)),
                Sense::click(),
            );
            describe(&r, Role::Button, t(name));
            if r.hovered() {
                ui.painter().rect_filled(rect, 8, p.raised);
            }
            mark.draw(ui.painter(), rect.center(), p.ink);
            r.on_hover_cursor(CursorIcon::PointingHand)
        };
        let (mark, name) = if now.playing {
            (Mark::Pause, "Pause")
        } else {
            (Mark::Play, "Play")
        };
        if button(area.left() + 26.0, mark, name).clicked() {
            video.player.toggle();
            ui.ctx().request_repaint();
        }
        let mut right = area.right() - 12.0;
        if now.sound {
            let (mark, name) = if self.muted {
                (Mark::Silent, "Sound on")
            } else {
                (Mark::Sound, "Sound off")
            };
            if button(area.right() - 26.0, mark, name).clicked() {
                self.muted = !self.muted;
                video.player.mute(self.muted);
            }
            right -= 36.0;
        }
        let words = format!("{} / {}", clock(now.at), clock(now.seconds));
        let words = ui.painter().layout_no_wrap(words, text(12.5), p.muted);
        right -= words.size().x;
        ui.painter()
            .galley(pos2(right, y - words.size().y / 2.0), words, p.muted);

        let bar = Rect::from_min_max(
            pos2(area.left() + 56.0, y - 2.0),
            pos2(right - 16.0, y + 2.0),
        );
        if now.seconds <= 0.0 || bar.width() < 20.0 {
            return;
        }
        let r = ui.interact(
            bar.expand2(vec2(6.0, 12.0)),
            ui.scope_id().with("moment"),
            Sense::click_and_drag(),
        );
        describe(&r, Role::Slider, t("Moment"));
        let part = (now.at / now.seconds).clamp(0.0, 1.0) as f32;
        let x = bar.left() + bar.width() * part;
        ui.painter().rect_filled(bar, 2, p.line);
        ui.painter().rect_filled(bar.with_max_x(x), 2, p.ink);
        let wide = if r.hovered() || r.dragged() { 7.0 } else { 5.0 };
        ui.painter().circle_filled(pos2(x, y), wide, p.ink);
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        if (r.clicked() || r.dragged())
            && let Some(at) = r.interact_pointer_pos()
        {
            let part = ((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            video.player.go(f64::from(part) * now.seconds);
            ui.ctx().request_repaint();
        }
    }

    fn row(&mut self, ui: &mut Ui, area: Rect, tree: &Tree, album: &Album, time: f64, p: &Palette) {
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let ui = &mut inside;
        ui.style_mut().always_scroll_the_only_direction = true;
        let total = self.items.len() as f32 * STEP;
        let mut scroll = ScrollArea::horizontal()
            .id_salt("row")
            .auto_shrink(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if std::mem::take(&mut self.reveal) {
            let to = (self.at as f32 + 0.5) * STEP - area.width() / 2.0;
            scroll =
                scroll.horizontal_scroll_offset(to.clamp(0.0, (total - area.width()).max(0.0)));
        }
        let mut to = None;
        scroll.show_viewport(ui, |ui, seen| {
            ui.set_width(total);
            ui.set_height(SMALL + 6.0);
            let start = ui.max_rect().min;
            let first = (seen.left() / STEP).max(0.0) as usize;
            let last = ((seen.right() / STEP) as usize + 1).min(self.items.len());
            for i in first..last {
                let id = self.items[i];
                let at = start + vec2(i as f32 * STEP + 3.0, 3.0);
                let rect = Rect::from_min_size(at, Vec2::splat(SMALL));
                let r = ui.interact(rect, ui.scope_id().with(("small", id)), Sense::click());
                describe(&r, Role::Button, short(&tree[id]));
                match Wanted::new(tree, id).map(|w| album.get(&w)) {
                    Some(Picture::Ready(small)) => {
                        // The middle of it, as a square.
                        let [w, h] = small.resolution().map(|v| v as f32);
                        let part = vec2(w.min(h) / w, w.min(h) / h);
                        let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
                        egui::Image::new(&small)
                            .uv(uv)
                            .corner_radius(6)
                            .paint_at(ui, rect);
                    }
                    _ => {
                        ui.painter().rect_filled(rect, 6, p.panel);
                    }
                }
                if is_video(&tree[id].name) {
                    let c = rect.right_bottom() - vec2(13.0, 13.0);
                    ui.painter()
                        .circle_filled(c, 9.0, Color32::from_black_alpha(150));
                    triangle(ui, c, 0.5);
                }
                if i == self.at {
                    let line = Stroke::new(2.5, p.ink);
                    ui.painter()
                        .rect_stroke(rect.expand(1.0), 7, line, StrokeKind::Middle);
                }
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    to = Some(i);
                }
            }
        });
        if let Some(to) = to {
            self.go(to, time);
            self.reveal = false;
        }
    }
}

/// The photos and the videos that are inside, without the part of the Live Photos that moves.
fn inside(tree: &Tree, here: Id) -> Vec<Id> {
    let (mut all, mut pending) = (vec![], vec![here]);
    while let Some(id) = pending.pop() {
        if tree[id].name == LIVE {
            continue;
        }
        pending.extend(&tree[id].children);
        let name = &tree[id].name;
        if (is_photo(name) || is_video(name)) && Wanted::new(tree, id).is_some() {
            all.push(id);
        }
    }
    all
}

/// If there is something to see inside.
pub fn has_some(tree: &Tree, here: Id) -> bool {
    !inside(tree, here).is_empty()
}

fn clock(seconds: f64) -> String {
    let all = seconds as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// In the middle of `room`, as big as it fits, and turned as it has to be.
fn paint(ui: &Ui, texture: &TextureHandle, [a, b, c, d]: Turn, room: Rect, most: f32) {
    let size = texture.resolution_vec2();
    let size = if a == 0 { vec2(size.y, size.x) } else { size };
    let scale = (room.size() / size).min_elem().min(most);
    let at = Rect::from_center_size(room.center(), size * scale);
    let mut mesh = Mesh::with_texture(texture.id());
    for (x, y) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
        let part = |v: i32| (v + 1) as f32 / 2.0;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: pos2(
                at.left() + at.width() * part(x),
                at.top() + at.height() * part(y),
            ),
            // Where this corner comes from.
            uv: pos2(part(a * x + b * y), part(c * x + d * y)),
            color: Color32::WHITE,
        });
    }
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    ui.painter().add(Shape::mesh(mesh));
}

fn triangle(ui: &Ui, c: Pos2, scale: f32) {
    let points = [vec2(-5.0, -8.0), vec2(9.0, 0.0), vec2(-5.0, 8.0)];
    let points = points.map(|v| c + v * scale).to_vec();
    let shape = Shape::convex_polygon(points, Color32::WHITE, Stroke::NONE);
    ui.painter().add(shape);
}

fn play_mark(ui: &Ui, c: Pos2) {
    ui.painter()
        .circle_filled(c, 30.0, Color32::from_black_alpha(140));
    triangle(ui, c, 1.6);
}
