//! What takes up the space: the disk at the top, the map, and the list beside it.

use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Frame, Key, Margin, Painter, PointerButton, Rect,
    Response, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, epaint::RectShape, pos2,
    text::LayoutJob, vec2,
};

use std::{borrow::Cow, ops::Range, rc::Rc};

use crate::{
    advice::{Step, how_to_delete, what_it_is},
    gallery::{self, Act, Gallery},
    list::List,
    map::{Layout, Look, Motion, Tile},
    menu::{self, Choice, Mark, Menu, Offer, Outside, Question, mark_button},
    phone::Doomed,
    pictures::{Album, Picture, Wanted},
    theme::{Palette, strong, text},
    tree::{Id, Kind, Phone, ROOT, Source, Tree, date_text, percent_text, size_text},
    widgets::{self, describe, elided},
    words::{say, t},
};

const MOVE_SECONDS: f64 = 0.32;
const ROW: f32 = 42.0;
/// How tall is the picture in the card.
const PICTURE: f32 = 170.0;
const COPIED_SECONDS: f64 = 1.6;
/// The folders that the card shows, when something is in many.
const PLACES: usize = 3;

/// How everything is shown.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Grid,
    List,
    Gallery,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Contents,
    Biggest,
}

pub struct Viewer {
    pub phone: Phone,
    album: Rc<Album>,
    mode: Mode,
    /// The one before the gallery.
    before: Mode,
    gallery: Gallery,
    folders: List,
    /// The folder that the grid is in.
    here: Id,
    /// What the card is about: in the grid only a file, because folders are entered. Without one,
    /// it is about `here`.
    chosen: Option<Id>,
    /// When the path was copied, to say so for a moment.
    copied: Option<f64>,
    /// How tall is what the card has inside. A panel cannot know it before drawing it.
    card_height: f32,
    /// Frames left for keeping the row of the chosen file in sight, while the card changes its height.
    reveal: u8,
    /// The part of the list that was in sight.
    seen: Range<f32>,
    view: View,
    /// What the pointer is on, to light it up in the other places too.
    over_map: Option<Id>,
    over_list: Option<Id>,
    /// The rows of the list, and what they were made for.
    rows: Vec<Id>,
    rows_for: Option<(Id, View)>,
    layout: Option<Layout>,
    motion: Option<(f64, Motion)>,
    menu: Option<Menu>,
    question: Option<Question>,
    /// The button for the full report, on the block that only it can open.
    pub inside: Option<Response>,
}

impl Viewer {
    /// It opens the way it was being used `before`, and in the same place if it is the same phone.
    pub fn new(phone: Phone, album: Rc<Album>, before: Option<&Self>) -> Self {
        let mut me = Self {
            phone,
            album,
            mode: before.map_or(Mode::Grid, |b| b.mode),
            before: before.map_or(Mode::Grid, |b| b.before),
            gallery: Gallery::new(before.map(|b| &b.gallery)),
            folders: List::new(before.map(|b| &b.folders)),
            here: ROOT,
            chosen: None,
            copied: None,
            card_height: 0.0,
            reveal: 0,
            seen: 0.0..0.0,
            view: View::Contents,
            over_map: None,
            over_list: None,
            rows: vec![],
            rows_for: None,
            layout: None,
            motion: None,
            menu: None,
            question: None,
            inside: None,
        };
        if let Some(before) = before.filter(|b| b.phone.name == me.phone.name) {
            let (old, new) = (&before.phone.tree, &me.phone.tree);
            me.here = old.closest_in(before.here, new);
            if new[me.here].children.is_empty() {
                me.here = new[me.here].parent;
            }
            me.chosen = before.chosen.and_then(|id| old.same_in(id, new));
            me.view = before.view;
            me.folders.follow(&before.folders, old, new);
            me.reveal = 4;
        }
        me
    }

    /// Takes away what is not on the iPhone any more. False if it was not from here.
    pub fn forget(&mut self, gone: &Doomed) -> bool {
        // What it leaves behind keeps its number, only without a way to get there.
        if !self.phone.forget(gone) {
            return false;
        }
        let tree = &self.phone.tree;
        self.here = tree.closest_in(self.here, tree);
        self.chosen = self.chosen.and_then(|id| tree.same_in(id, tree));
        self.folders.refresh();
        self.gallery.refresh();
        (self.over_map, self.over_list) = (None, None);
        // The list keeps its place: in it there is only one less.
        self.rows.retain(|&id| tree.same_in(id, tree).is_some());
        if !self.rows_for.is_some_and(|(at, _)| at == self.here) {
            self.rows_for = None;
        }
        (self.layout, self.motion) = (None, None);
        (self.menu, self.question) = (None, None);
        true
    }

    /// A click with the right button: chooses it, and opens its menu.
    fn options(&mut self, ui: &Ui, id: Id) {
        let Some(at) = ui.ctx().pointer_interact_pos().filter(|_| id != ROOT) else {
            return;
        };
        let itself = self.mode == Mode::Grid && id == self.here;
        self.chosen = (!itself).then_some(id);
        self.copied = None;
        self.reveal = 4;
        self.menu = Some(Menu::new(id, at));
        ui.ctx().request_repaint();
    }

    fn menu(&mut self, ui: &Ui, outside: &Outside, p: &Palette) {
        let Some(mut menu) = self.menu.take() else {
            return;
        };
        let (id, tree) = (menu.id, &self.phone.tree);
        let doomed = menu::deletable(&self.phone, id, outside);
        let itself = self.mode == Mode::Grid && id == self.here;
        let offer = Offer {
            open: !tree[id].children.is_empty() && !itself,
            copy: !tree.places(id).is_empty(),
            other: match self.mode {
                Mode::Grid => ("Show in list", Mark::List),
                _ => ("Show in grid", Mark::Grid),
            },
            gallery: self.mode != Mode::Gallery && gallery::has_some(tree, id),
            delete: match &doomed {
                Ok((id, doomed)) => Ok((*id, &doomed.name)),
                Err(why) => Err(why),
            },
        };
        let (choice, open) = menu.show(ui, &self.phone, &offer, p);
        match choice {
            Some(Choice::Open) => self.enter(id),
            Some(Choice::Copy) => {
                ui.ctx().copy_text(tree.places(id).join("\n"));
                self.copied = Some(ui.input(|i| i.time));
            }
            Some(Choice::Switch) => self.change(match self.mode {
                Mode::Grid => Mode::List,
                _ => Mode::Grid,
            }),
            Some(Choice::Gallery) => {
                self.chosen = Some(id);
                self.change(Mode::Gallery);
            }
            Some(Choice::Delete) => {
                let now = ui.input(|i| i.time);
                self.question = doomed.ok().map(|(id, _)| Question::new(id, now));
            }
            None if open => self.menu = Some(menu),
            None => {}
        }
        if self.menu.is_none() {
            ui.ctx().request_repaint();
        }
    }

    fn enter(&mut self, id: Id) {
        if self.mode == Mode::List {
            self.folders.open(id);
            self.folders.reveal(&self.phone.tree, id);
            self.chosen = Some(id);
            self.copied = None;
        } else if !self.phone.tree[id].children.is_empty() {
            self.here = id;
            self.chosen = None;
            self.copied = None;
        }
    }

    /// Changes how everything is shown, without losing the place.
    fn change(&mut self, mode: Mode) {
        let before = std::mem::replace(&mut self.mode, mode);
        let tree = &self.phone.tree;
        if before == Mode::Gallery {
            self.gallery.stop();
        }
        match mode {
            Mode::Gallery => {
                self.before = before;
                let folder = self.chosen.filter(|&id| !tree[id].children.is_empty());
                let from = match before {
                    Mode::List => ROOT,
                    _ => self.here,
                };
                let places = [folder.unwrap_or(from), ROOT];
                let place = places.into_iter().find(|&id| gallery::has_some(tree, id));
                self.here = place.unwrap_or(ROOT);
            }
            // The place is still the same one, if it is inside.
            Mode::Grid
                if before == Mode::Gallery
                    && let Some(id) = self.chosen
                    && tree.step_towards(self.here, id).is_some() =>
            {
                self.reveal = 4;
            }
            Mode::List => {
                let id = self.chosen.unwrap_or(self.here);
                if id != ROOT {
                    self.enter(id);
                }
            }
            Mode::Grid => {
                let Some(id) = self.chosen else { return };
                if tree[id].children.is_empty() {
                    self.here = tree[id].parent;
                } else {
                    self.enter(id);
                }
            }
        }
    }

    /// A click on something: goes into a folder, and chooses a file or leaves it.
    fn pick(&mut self, id: Id) {
        // This click only closes the menu.
        if self.menu.is_some() {
            return;
        }
        if self.phone.tree[id].children.is_empty() {
            self.chosen = (self.chosen != Some(id)).then_some(id);
            self.copied = None;
            self.reveal = 4;
        } else {
            self.enter(id);
        }
    }

    /// One bar for the whole disk.
    fn disk(&mut self, ui: &mut Ui, p: &Palette) {
        let tree = &self.phone.tree;
        let used = self.phone.used;
        let total = self.phone.total.max(used);
        let free = total - used;
        ui.horizontal(|ui| {
            ui.label(RichText::new(size_text(used)).font(strong(14.0)));
            ui.label(
                RichText::new(say("of {}", &[&size_text(total)]))
                    .font(text(14.0))
                    .color(p.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(t("free")).font(text(14.0)).color(p.muted));
                ui.label(RichText::new(size_text(free)).font(strong(14.0)));
            });
        });

        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        ui.painter().rect_filled(bar, 5, p.panel);
        let mut enter = None;
        let mut x = bar.left();
        let parts = tree[ROOT].children.clone();
        for (i, &id) in parts.iter().enumerate() {
            let wide = (tree[id].size as f64 / total.max(1) as f64) as f32 * bar.width();
            let rect = Rect::from_min_size(
                pos2(x, bar.top()),
                vec2((wide - 2.0).max(2.0), bar.height()),
            );
            x += wide;
            let r = ui.interact(rect, ui.scope_id().with(("disk", id)), Sense::click());
            describe(&r, Role::Button, &tree.full_name(id));
            let end = |yes| if yes { 5 } else { 2 };
            let round = CornerRadius {
                nw: end(i == 0),
                sw: end(i == 0),
                ne: 2,
                se: 2,
            };
            let on = self
                .over_map
                .or(self.over_list)
                .is_some_and(|h| h == id || tree.step_towards(ROOT, h) == Some(id));
            let color = p.item(tree, id);
            let color = if r.hovered() || on { lit(color) } else { color };
            ui.painter().rect_filled(rect, round, color);
            if r.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_ui_at_pointer(|ui| about(ui, &self.phone, &self.album, id, p))
                .clicked()
            {
                enter = Some(id);
            }
        }

        if let Some(id) = enter {
            self.enter(id);
        }
    }

    fn crumbs(&mut self, ui: &mut Ui, p: &Palette) {
        let here = match self.mode {
            Mode::List => ROOT,
            _ => self.here,
        };
        let path = self.phone.tree.path(here);
        let mut change = None;
        ui.horizontal(|ui| {
            // The words line up with the map, not the edge of the button.
            ui.add_space(-7.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, &id) in path.iter().enumerate() {
                let last = i + 1 == path.len();
                if i > 0 {
                    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 28.0), Sense::hover());
                    let c = rect.center();
                    let points = vec![
                        c + vec2(-2.0, -4.0),
                        c + vec2(2.0, 0.0),
                        c + vec2(-2.0, 4.0),
                    ];
                    ui.painter().line(points, Stroke::new(1.5, p.muted));
                }
                let name = if i == 0 {
                    t("Everything").into()
                } else {
                    self.phone.tree.full_name(id)
                };
                let (font, color) = if last {
                    (strong(14.0), p.ink)
                } else {
                    (text(14.0), p.muted)
                };
                let label = elided(ui.painter(), &name, font, 260.0);
                let (rect, r) =
                    ui.allocate_exact_size(label.size() + vec2(14.0, 10.0), Sense::click());
                describe(&r, Role::Button, &name);
                if !last && (r.hovered() || r.has_focus()) {
                    ui.painter().rect_filled(rect, 7, p.panel);
                }
                ui.painter()
                    .galley(rect.center() - label.size() / 2.0, label, color);
                if !last && r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.enter(id);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let names = ["Grid", "List", "Gallery"];
                change = widgets::tabs(ui, vec2(196.0, 30.0), names, self.mode as usize, p);
            });
        });
        if let Some(tab) = change {
            self.change([Mode::Grid, Mode::List, Mode::Gallery][tab]);
        }
    }

    fn list(&mut self, ui: &mut Ui, p: &Palette) {
        let size = vec2(ui.available_width() - 8.0, 34.0);
        let names = ["Contents", "Biggest files"];
        let on = usize::from(self.view == View::Biggest);
        if let Some(tab) = widgets::tabs(ui, size, names, on, p) {
            self.view = [View::Contents, View::Biggest][tab];
        }
        ui.add_space(4.0);

        let fresh = self.rows_for != Some((self.here, self.view));
        if fresh {
            self.rows = match self.view {
                View::Contents => self.phone.tree[self.here].children.clone(),
                View::Biggest => self.phone.tree.biggest(self.here, 200),
            };
            self.rows_for = Some((self.here, self.view));
        }
        let most = self
            .rows
            .first()
            .map_or(1, |&id| self.phone.tree[id].size.max(1));
        let (mut clicked, mut over, mut menu) = (None, None, None);
        let mut area = ScrollArea::vertical().id_salt("list").auto_shrink(false);
        if fresh {
            area = area.vertical_scroll_offset(0.0);
        } else if self.reveal > 0
            && let Some(at) = self.rows.iter().position(|&id| self.chosen == Some(id))
            && let Some(offset) = widgets::scroll_to(&self.seen, at, ROW)
        {
            area = area.vertical_scroll_offset(offset);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut row = |ui: &mut Ui, id: Id| {
            let r = self.row(ui, id, most, p);
            if r.hovered() {
                over = Some(id);
            }
            if r.clicked() {
                clicked = Some(id);
            }
            if r.secondary_clicked() {
                menu = Some(id);
            }
        };
        let shown = area.show_rows(ui, ROW, self.rows.len(), |ui, range| {
            self.rows[range].iter().for_each(|&id| row(ui, id));
        });
        let top = shown.state.clamped_offset().y;
        self.seen = top..top + shown.inner_rect.height();
        self.over_list = over;
        if self.reveal > 0 {
            self.reveal -= 1;
            ui.ctx().request_repaint();
        }
        if let Some(id) = clicked {
            self.pick(id);
        }
        if let Some(id) = menu {
            self.options(ui, id);
        }
    }

    fn row(&self, ui: &mut Ui, id: Id, most: u64, p: &Palette) -> Response {
        let tree = &self.phone.tree;
        let n = &tree[id];
        let folder = !n.children.is_empty();
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width() - 8.0, ROW), Sense::click());
        describe(&r, Role::Button, &tree.full_name(id));
        // In the list light up the row that holds what the map is pointing at.
        let on = self
            .over_map
            .is_some_and(|h| h == id || tree.step_towards(self.here, h) == Some(id));
        if r.hovered() || on || r.has_focus() {
            ui.painter().rect_filled(rect, 8, p.panel);
        }
        if self.chosen == Some(id) {
            let line = Stroke::new(2.0, p.ink);
            ui.painter().rect_stroke(rect, 8, line, StrokeKind::Inside);
        }
        let color = p.item(tree, id);
        let inside = rect.shrink2(vec2(9.0, 0.0));
        let size = ui
            .painter()
            .layout_no_wrap(size_text(n.size), strong(13.0), p.ink);
        let top = rect.top() + 8.0;
        let name_font = if folder { strong(13.0) } else { text(13.0) };
        let name = elided(
            ui.painter(),
            &tree.name(id),
            name_font,
            inside.width() - size.size().x - 30.0,
        );
        let dot = Rect::from_min_size(pos2(inside.left(), top + 3.0), vec2(11.0, 11.0));
        ui.painter().rect_filled(dot, 3, color);
        let name_at = pos2(inside.left() + 19.0, top);
        let after = name_at.x + name.size().x + 7.0;
        ui.painter().galley(name_at, name, p.ink);
        let room = inside.right() - size.size().x - 10.0 - after;
        if self.view == View::Biggest && room > 40.0 {
            let owner = elided(ui.painter(), &owner(tree, id), text(12.0), room);
            ui.painter().galley(pos2(after, top + 1.0), owner, p.muted);
        }
        ui.painter()
            .galley(pos2(inside.right() - size.size().x, top), size, p.ink);

        let y = rect.bottom() - 11.0;
        let track = Rect::from_min_max(
            pos2(inside.left() + 19.0, y - 2.0),
            pos2(inside.right(), y + 2.0),
        );
        ui.painter()
            .rect_filled(track, 2, if r.hovered() || on { p.line } else { p.panel });
        let wide = ((n.size as f64 / most as f64) as f32 * track.width()).max(3.0);
        ui.painter()
            .rect_filled(Rect::from_min_size(track.min, vec2(wide, 4.0)), 2, color);
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        if folder {
            r
        } else {
            r.on_hover_ui_at_pointer(|ui| about(ui, &self.phone, &self.album, id, p))
        }
    }

    fn map(&mut self, ui: &mut Ui, left: f32, p: &Palette) {
        let area = ui.available_rect_before_wrap().with_min_x(left);
        let response = ui.allocate_rect(area, Sense::click());
        describe(&response, Role::Image, t("Map of the used space"));
        let now = ui.input(|i| i.time);
        let progress = |start: f64| ((now - start) / MOVE_SECONDS).clamp(0.0, 1.0) as f32;

        // A new layout when the place or the window changed.
        if self
            .layout
            .as_ref()
            .is_none_or(|l| l.root != self.here || l.area != area)
        {
            let next = Layout::new(&self.phone.tree, self.here, area);
            let last = self.motion.take();
            if let Some(old) = self.layout.take().filter(|l| l.root != self.here) {
                let last = last.as_ref().map(|(start, m)| (m, progress(*start)));
                let motion = Motion::new(&self.phone.tree, &old, &next, last);
                self.motion = Some((now, motion));
            }
            self.layout = Some(next);
        }
        let Some(layout) = &self.layout else { return };
        let tree = &self.phone.tree;
        let painter = ui.painter_at(area);

        let mut over = None;
        let moving = self.motion.as_ref().map(|(start, m)| (m, progress(*start)));
        if let Some((motion, t)) = moving.filter(|(_, t)| *t < 1.0) {
            let (window, solid) = motion.window(t);
            for tile in motion.outer(t) {
                square(&painter, tree, tile, 1.0, p);
            }
            let back = match motion.inner_root {
                ROOT => p.surface,
                id => p.behind(tree, id),
            };
            let back = back.lerp_to_gamma(p.surface, motion.zoom(t));
            painter.rect_filled(window, 4, back.gamma_multiply(solid));
            for tile in motion.inner(t) {
                square(&painter, tree, tile, solid, p);
            }
            ui.ctx().request_repaint();
        } else {
            self.motion = None;
            for &tile in &layout.tiles {
                square(&painter, tree, tile, 1.0, p);
            }
            over = response.hover_pos().and_then(|pos| layout.at(pos));
            let marked = over.map(|t| t.id).or(self.over_list);
            let marked = [marked, self.chosen].into_iter().flatten();
            for tile in marked.filter_map(|id| layout.closest(tree, id)) {
                let line = Stroke::new(2.0, p.ink);
                painter.rect_stroke(tile.rect, round(tile.rect), line, StrokeKind::Inside);
            }
            let hidden = layout.tiles.iter().find(|t| {
                let size = t.rect.size();
                tree[t.id].kind == Kind::Rest && size.x > 170.0 && size.y > 96.0
            });
            if let Some(tile) = hidden.filter(|_| self.phone.source == Source::Cable) {
                let room = tile
                    .rect
                    .with_min_y(tile.rect.top() + 54.0)
                    .shrink2(vec2(10.0, 0.0));
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room));
                self.inside = Some(widgets::button(&mut ui, "See what is inside", false, p));
            }
        }
        let over_id = over.map(|t| t.id);
        if self.over_map != over_id {
            // The list was drawn before the map: it needs one more frame to follow it.
            self.over_map = over_id;
            ui.ctx().request_repaint();
        }

        let mut pick = None;
        let menu = over.filter(|_| response.secondary_clicked()).map(|t| t.id);
        if let Some(tile) = over {
            // On the title of a folder it goes straight there; anywhere else, one level down.
            let title = tile.look == Look::Group;
            let step = self.phone.tree.step_towards(self.here, tile.id);
            let to = if title { Some(tile.id) } else { step };
            if response.clicked() {
                pick = to;
            }
            let r = if to.is_some() {
                response.on_hover_cursor(CursorIcon::PointingHand)
            } else {
                response
            };
            if tile.id != self.here {
                r.on_hover_ui_at_pointer(|ui| about(ui, &self.phone, &self.album, tile.id, p));
            }
        }
        if let Some(id) = pick {
            self.pick(id);
        }
        if let Some(id) = menu {
            self.options(ui, id);
        }
    }

    /// The card, as tall as what it has inside but not more than `most`.
    fn framed(&mut self, ui: &mut Ui, most: f32, p: &Palette) {
        let frame = Frame::new().fill(p.panel).corner_radius(10);
        let all = frame
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                let shown = ScrollArea::vertical()
                    .id_salt("card")
                    .min_scrolled_height(self.card_height.min(most))
                    .max_height(most)
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.card(ui, p));
                if self.card_height != shown.content_size.y {
                    self.card_height = shown.content_size.y;
                    self.reveal = 4;
                    ui.ctx().request_repaint();
                }
            });
        if all.response.container_secondary_clicked() {
            self.options(ui, self.chosen.unwrap_or(self.here));
        }
    }

    /// Where the chosen thing is, and how to delete it.
    fn card(&mut self, ui: &mut Ui, p: &Palette) {
        let id = self.chosen.unwrap_or(self.here);
        let n = &self.phone.tree[id];
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            let size = ui
                .painter()
                .layout_no_wrap(size_text(n.size), strong(13.5), p.ink);
            let room = ui.available_width() - size.size().x - 30.0;
            let name = elided(ui.painter(), &self.phone.tree.name(id), strong(13.5), room);
            let (rect, r) =
                ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            describe(
                &r,
                Role::Label,
                &say("About {}", &[&self.phone.tree.full_name(id)]),
            );
            let y = rect.center().y;
            let dot = Rect::from_center_size(pos2(rect.left() + 5.5, y), vec2(11.0, 11.0));
            ui.painter()
                .rect_filled(dot, 3, p.item(&self.phone.tree, id));
            let at = pos2(rect.left() + 19.0, y - name.size().y / 2.0);
            ui.painter().galley(at, name, p.ink);
            let at = pos2(rect.right() - size.size().x, y - size.size().y / 2.0);
            ui.painter().galley(at, size, p.ink);
        });

        if let Some(wanted) = Wanted::new(&self.phone.tree, id) {
            let picture = self.album.get(&wanted);
            ui.add_space(4.0);
            let tall = match picture {
                Picture::Nothing(_) => 44.0,
                _ => PICTURE,
            };
            let room = vec2(ui.available_width(), tall);
            let r = widgets::picture_of(ui, &picture, &n.name, room, p);
            if matches!(picture, Picture::Ready(_))
                && r.on_hover_cursor(CursorIcon::PointingHand).clicked()
            {
                self.change(Mode::Gallery);
                ui.ctx().request_repaint();
                return;
            }
            ui.add_space(4.0);
        }
        if n.modified > 0 && n.files == 1 {
            let date = date_text(n.modified, "%-d %b %Y, %H:%M");
            ui.label(RichText::new(date).font(text(12.0)).color(p.muted));
        }

        let places = self.phone.tree.places(id);
        if !places.is_empty() {
            self.places(ui, &places, p);
        }
        for step in how_to_delete(&self.phone, id) {
            ui.add_space(2.0);
            way(ui, &step, p);
        }
    }

    /// The folders it is in, and a button that copies them.
    fn places(&mut self, ui: &mut Ui, places: &[String], p: &Palette) {
        let now = ui.input(|i| i.time);
        let fresh = self.copied.is_some_and(|at| now - at < COPIED_SECONDS);
        if fresh {
            let wait = std::time::Duration::from_secs_f64(COPIED_SECONDS);
            ui.ctx().request_repaint_after(wait);
        }
        let all = places.join("\n");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 24.0);
                let rows = if places.len() == 1 { 3 } else { 1 };
                for place in places.iter().take(PLACES) {
                    let mut job =
                        LayoutJob::simple(place.clone(), text(12.0), p.muted, ui.available_width());
                    job.wrap.break_anywhere = true;
                    job.wrap.max_rows = rows;
                    ui.label(job).on_hover_text(&all);
                }
                if let Some(more) = places.len().checked_sub(PLACES).filter(|&n| n > 0) {
                    let more = RichText::new(format!("+{more}"));
                    ui.label(more.font(text(12.0)).color(p.muted));
                }
            });
            let (mark, name) = if fresh {
                (Mark::Done, "Copied")
            } else {
                (Mark::Copy, "Copy path")
            };
            if mark_button(ui, mark, name, 20.0, p).clicked() {
                ui.ctx().copy_text(all.clone());
                self.copied = Some(now);
            }
        });
    }
}

/// One place of the phone where it can be deleted, or why there is none.
fn way(ui: &mut Ui, step: &Step, p: &Palette) {
    if step.route.is_empty() {
        ui.label(RichText::new(t(step.words)).font(text(12.5)).color(p.muted));
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, r) = ui.allocate_exact_size(vec2(14.0, 17.0), Sense::hover());
        describe(&r, Role::Label, t("Delete it on the phone"));
        Mark::Bin.draw(ui.painter(), rect.center(), p.muted);
        let route = step.route.split(" › ").map(t).collect::<Vec<_>>();
        let route = route.join(" › ");
        let r = ui.add(egui::Label::new(RichText::new(route).font(text(12.5))).wrap());
        if !step.words.is_empty() {
            r.on_hover_text(t(step.words));
        }
    });
}

impl Viewer {
    /// Draws everything. Returns what has to be deleted.
    pub fn show(&mut self, ui: &mut Ui, outside: &Outside, p: &Palette) -> Option<Doomed> {
        self.inside = None;
        let back = !egui::Popup::is_any_open(ui.ctx())
            && self.question.is_none()
            && ui.input(|i| {
                i.key_pressed(Key::Escape)
                    || i.key_pressed(Key::Backspace)
                    || i.pointer.button_clicked(PointerButton::Extra1)
            });
        if back && self.mode == Mode::Gallery {
            self.change(self.before);
        } else if back && self.mode == Mode::List {
            self.chosen = None;
        } else if back {
            // At the top there is nowhere to go back to, but a file can be left.
            self.enter(self.phone.tree[self.here].parent);
        }
        if self.mode == Mode::Gallery {
            return self.in_gallery(ui, outside, p);
        }
        let frame = widgets::margin(p, 22, 22, 0, 6);
        widgets::top("disk", frame, ui, |ui| self.disk(ui, p));
        // In the list everything is already there: beside it there is only the card.
        let beside = self.mode == Mode::Grid || self.chosen.is_some();
        if beside {
            egui::Panel::right("list")
                .frame(widgets::margin(p, 14, 14, 4, 18))
                .show_separator_line(false)
                .default_size(340.0)
                .size_range(260.0..=520.0)
                .show(ui, |ui| self.side(ui, p));
        }
        egui::CentralPanel::default()
            .frame(widgets::margin(p, 22, if beside { 6 } else { 22 }, 4, 20))
            .show(ui, |ui| {
                let left = ui.max_rect().left();
                self.crumbs(ui, p);
                ui.add_space(2.0);
                match self.mode {
                    Mode::Grid => self.map(ui, left, p),
                    Mode::List => {
                        let before = self.chosen;
                        self.over_map = None;
                        let area = ui.available_rect_before_wrap().with_min_x(left);
                        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
                        let (phone, chosen) = (&self.phone, &mut self.chosen);
                        let (over, menu) = self.folders.show(&mut inside, phone, chosen, p);
                        self.over_list = over;
                        if let Some(id) = menu {
                            self.options(ui, id);
                        }
                        if self.chosen != before {
                            self.copied = None;
                            // The card was drawn before the list.
                            ui.ctx().request_repaint();
                        }
                    }
                    Mode::Gallery => {}
                }
            });
        self.over_it(ui, outside, p)
    }

    /// The photos and the videos, over all the room that there is.
    fn in_gallery(&mut self, ui: &mut Ui, outside: &Outside, p: &Palette) -> Option<Doomed> {
        let free = !egui::Popup::is_any_open(ui.ctx()) && self.question.is_none();
        egui::CentralPanel::default()
            .frame(widgets::margin(p, 22, 22, 4, 12))
            .show(ui, |ui| {
                let left = ui.max_rect().left();
                self.crumbs(ui, p);
                if self.mode != Mode::Gallery {
                    ui.ctx().request_repaint();
                    return;
                }
                let area = ui.available_rect_before_wrap().with_min_x(left);
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
                let phone = &self.phone;
                let cannot = |id| menu::deletable(phone, id, outside).err();
                let place = (self.here, self.chosen);
                let (seen, act) =
                    self.gallery
                        .show(ui, &phone.tree, place, &self.album, cannot, free, p);
                if seen != self.chosen {
                    self.chosen = seen;
                    ui.ctx().request_repaint();
                }
                match act {
                    Some(Act::Leave) => {
                        self.change(self.before);
                        ui.ctx().request_repaint();
                    }
                    Some(Act::Delete(id)) => {
                        let now = ui.input(|i| i.time);
                        self.question = Some(Question::new(id, now));
                    }
                    Some(Act::Options(id)) => self.options(ui, id),
                    None => {}
                }
            });
        self.over_it(ui, outside, p)
    }

    /// The menu, and the question. Returns what has to be deleted.
    fn over_it(&mut self, ui: &Ui, outside: &Outside, p: &Palette) -> Option<Doomed> {
        self.menu(ui, outside, p);
        let mut doomed = None;
        if let Some(question) = &mut self.question {
            let (sure, open) = question.show(ui, &self.phone, &self.album, outside, p);
            doomed = sure;
            if !open {
                self.question = None;
                ui.ctx().request_repaint();
            }
        }
        doomed
    }

    /// What is inside, and the card.
    fn side(&mut self, ui: &mut Ui, p: &Palette) {
        let around = |top: i8| {
            Frame::new().inner_margin(Margin {
                right: 8,
                top,
                ..Default::default()
            })
        };
        if self.mode == Mode::List {
            let most = ui.available_height() - 24.0;
            around(0).show(ui, |ui| self.framed(ui, most, p));
            return;
        }
        if self.here != ROOT || self.chosen.is_some() {
            // The list has to have room too. A picture is worth more of it.
            let camera = self.chosen.and_then(|id| Wanted::new(&self.phone.tree, id));
            let part = if camera.is_some() { 0.64 } else { 0.55 };
            let most = ui.available_height() * part;
            widgets::bottom("card", around(8), ui, |ui| self.framed(ui, most, p));
        }
        self.list(ui, p);
    }
}

/// What a file belongs to, for people: the app, or else the big group.
fn owner(tree: &Tree, id: Id) -> Cow<'_, str> {
    let path = tree.path(tree[id].parent);
    let step = if tree[id].kind == Kind::Apps { 2 } else { 1 };
    path.get(step).map_or("".into(), |&i| tree.name(i))
}

fn lit(c: Color32) -> Color32 {
    c.lerp_to_gamma(Color32::WHITE, 0.18)
}

fn round(r: Rect) -> CornerRadius {
    CornerRadius::same((r.width().min(r.height()) / 4.0).min(5.0) as u8)
}

fn square(painter: &Painter, tree: &Tree, tile: Tile, solid: f32, p: &Palette) {
    let Tile { id, rect, look } = tile;
    if !rect.intersects(painter.clip_rect()) || solid <= 0.0 {
        return;
    }
    let kind = tree[id].kind;
    let color = match look {
        Look::Group => p.behind(tree, id),
        Look::Single => p.item(tree, id),
        Look::Dust => p.item(tree, id).lerp_to_gamma(p.behind(tree, id), 0.35),
    };
    // Snapping the small ones to the pixels would make stripes, some thicker than others.
    let shape = RectShape::filled(rect, round(rect), color.gamma_multiply(solid));
    let small = rect.width().min(rect.height()) < 12.0;
    painter.add(shape.with_round_to_pixels(!small));
    if look == Look::Dust {
        return;
    }
    if kind == Kind::Rest {
        stripes(painter, rect, p.surface.gamma_multiply(0.1 * solid));
    }
    if rect.width() < 40.0 || rect.height() < 19.0 {
        return;
    }

    let group = look == Look::Group;
    let ink = if group { p.ink } else { Palette::ink_on(color) }.gamma_multiply(solid);
    let soft = ink.gamma_multiply(if group { 0.72 } else { 0.86 });
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let large = !group && rect.width() > 150.0 && rect.height() > 74.0;
    let (big, normal) = if large { (15.0, 13.5) } else { (12.0, 11.5) };
    let size = painter.layout_no_wrap(size_text(tree[id].size), text(normal), Color32::PLACEHOLDER);
    let room = rect.width() - 14.0;
    let at = rect.min
        + if large {
            vec2(10.0, 9.0)
        } else {
            vec2(7.0, 4.0)
        };
    let beside = group && room > size.size().x + 60.0;
    let name_room = if beside {
        room - size.size().x - 10.0
    } else {
        room
    };
    let name = elided(&painter, &tree.name(id), strong(big), name_room);
    // Just one letter and the dots says nothing.
    if name.elided && name.size().x < 32.0 {
        return;
    }
    let below = at.y + name.size().y;
    painter.galley(at, name, ink);
    if beside {
        painter.galley(
            pos2(rect.right() - 7.0 - size.size().x, at.y + 0.5),
            size,
            soft,
        );
    } else if !group && size.size().x <= room && below + size.size().y + 3.0 < rect.bottom() {
        painter.galley(
            pos2(at.x, below + if large { 2.0 } else { 1.0 }),
            size,
            soft,
        );
    }
}

fn stripes(painter: &Painter, rect: Rect, color: Color32) {
    let painter = painter.with_clip_rect(rect.shrink(1.0).intersect(painter.clip_rect()));
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            Stroke::new(3.0, color),
        );
        x += 12.0;
    }
}

/// The card beside the pointer.
fn about(ui: &mut Ui, phone: &Phone, album: &Album, id: Id, p: &Palette) {
    let tree = &phone.tree;
    let n = &tree[id];
    ui.set_max_width(320.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    // Without the phone it is enough to say it in the card.
    if let Some(wanted) = Wanted::new(tree, id)
        && let picture @ (Picture::Ready(_) | Picture::Waiting) = album.get(&wanted)
    {
        widgets::picture_of(ui, &picture, &n.name, vec2(240.0, 200.0), p);
        ui.add_space(4.0);
    }
    ui.label(RichText::new(tree.full_name(id)).font(strong(14.0)));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.label(RichText::new(size_text(n.size)).font(strong(13.0)));
        let part = format!("· {}", percent_text(n.size, phone.used));
        ui.label(RichText::new(part).font(text(13.0)));
    });
    let muted = |t: String| RichText::new(t).font(text(12.0)).color(p.muted);
    let path = tree.path(n.parent);
    if path.len() > 1 {
        let names: Vec<_> = path[1..].iter().map(|&i| tree.name(i)).collect();
        ui.label(muted(names.join(" › ")));
    }
    if n.files > 1 {
        ui.label(muted(phone.files_text(n.files)));
    }
    if let Some(words) = what_it_is(phone, id) {
        ui.label(muted(t(words).into()));
    }
}
