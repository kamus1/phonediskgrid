//! The same data as a list: folders that open in place, with columns to sort by.

use std::{cmp::Reverse, collections::HashSet, ops::Range};

use eframe::egui::{
    Align2, CursorIcon, Key, Modifiers, Painter, Pos2, Rect, Role, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

use crate::{
    theme::{Palette, strong, text},
    tree::{Id, Phone, ROOT, Source, Tree, count_text, date_text, percent_text, size_text},
    widgets::{describe, elided, scroll_to},
    words::{say, t},
};

const ROW: f32 = 28.0;
const STEP: f32 = 16.0;
const ARROW: f32 = 20.0;
/// What the name keeps, before giving room to the columns that can be left out.
const NAME: f32 = 180.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Column {
    Name,
    Size,
    Share,
    Files,
    Modified,
}

impl Column {
    fn wide(self) -> f32 {
        match self {
            Self::Name => 0.0,
            Self::Size => 78.0,
            Self::Share => 112.0,
            Self::Files => 74.0,
            Self::Modified => 104.0,
        }
    }
}

pub struct List {
    open: HashSet<Id>,
    by: Column,
    /// From the biggest, or the newest, to the smallest.
    down: bool,
    /// What can be seen, in order, and how deep it is.
    rows: Vec<(Id, usize)>,
    /// If the rows have to be made again.
    stale: bool,
    /// If the chosen row has to be brought into sight.
    reveal: bool,
    /// The part of the list that was in sight.
    seen: Range<f32>,
}

impl List {
    /// The order is the one of the list that was there `before`.
    pub fn new(before: Option<&Self>) -> Self {
        Self {
            open: HashSet::new(),
            by: before.map_or(Column::Size, |b| b.by),
            down: before.is_none_or(|b| b.down),
            rows: vec![],
            stale: true,
            reveal: false,
            seen: 0.0..0.0,
        }
    }

    /// Opens the folders around `id`, and brings it into sight.
    pub fn reveal(&mut self, tree: &Tree, id: Id) {
        self.open.extend(tree.path(tree[id].parent));
        self.stale = true;
        self.reveal = true;
    }

    pub fn open(&mut self, id: Id) {
        self.open.insert(id);
        self.stale = true;
    }

    fn turn(&mut self, id: Id) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
        self.stale = true;
    }

    fn sort(&mut self, by: Column) {
        self.down = if self.by == by {
            !self.down
        } else {
            by != Column::Name
        };
        self.by = by;
        self.stale = true;
    }

    fn sorted(&self, tree: &Tree, folder: Id) -> Vec<Id> {
        // They come from the biggest to the smallest, and so stay the ones that are equal.
        let mut kids = tree[folder].children.clone();
        match (self.by, self.down) {
            (Column::Size | Column::Share, true) => {}
            (Column::Size | Column::Share, false) => kids.reverse(),
            (Column::Name, down) => {
                kids.sort_by_cached_key(|&id| tree.name(id).to_lowercase());
                if down {
                    kids.reverse();
                }
            }
            (Column::Files, true) => kids.sort_by_key(|&id| Reverse(tree[id].files)),
            (Column::Files, false) => kids.sort_by_key(|&id| tree[id].files),
            (Column::Modified, true) => kids.sort_by_key(|&id| Reverse(tree[id].modified)),
            // The ones without a date are not the oldest.
            (Column::Modified, false) => {
                kids.sort_by_key(|&id| tree[id].modified.wrapping_sub(1));
            }
        }
        kids
    }

    fn fill(&mut self, tree: &Tree) {
        self.rows.clear();
        let mut pending: Vec<_> = self.sorted(tree, ROOT).into_iter().rev().collect();
        while let Some(id) = pending.pop() {
            self.rows.push((id, tree.path(id).len() - 2));
            if self.open.contains(&id) {
                pending.extend(self.sorted(tree, id).into_iter().rev());
            }
        }
        self.stale = false;
    }

    fn keys(&mut self, ui: &Ui, tree: &Tree, chosen: &mut Option<Id>) {
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let at = chosen.and_then(|id| self.rows.iter().position(|r| r.0 == id));
        let row = |i: usize| self.rows.get(i).map(|r| r.0);
        let mut next = None;
        if pressed(Key::ArrowDown) {
            next = row(at.map_or(0, |i| i + 1));
        } else if pressed(Key::ArrowUp) {
            next = row(at.map_or(0, |i| i.saturating_sub(1)));
        } else if let Some(id) = *chosen {
            let folder = !tree[id].children.is_empty();
            let open = folder && self.open.contains(&id);
            if pressed(Key::ArrowRight) {
                if open {
                    next = at.and_then(|i| row(i + 1));
                } else if folder {
                    self.turn(id);
                }
            } else if pressed(Key::ArrowLeft) {
                if open {
                    self.turn(id);
                } else {
                    next = Some(tree[id].parent).filter(|&up| up != ROOT);
                }
            }
        }
        if next.is_some() {
            *chosen = next;
            self.reveal = true;
        }
    }

    /// The columns that fit, from left to right.
    fn columns(room: f32) -> Vec<Column> {
        let mut left = room - NAME - Column::Size.wide();
        let mut fit = |c: Column| {
            left -= c.wide();
            left >= 0.0
        };
        let (share, modified) = (fit(Column::Share), fit(Column::Modified));
        let files = fit(Column::Files);
        [
            (Column::Size, true),
            (Column::Share, share),
            (Column::Files, files),
            (Column::Modified, modified),
        ]
        .into_iter()
        .filter_map(|(c, fits)| fits.then_some(c))
        .collect()
    }

    /// Opens the same folders that were open in `before`, that was about other data.
    pub fn follow(&mut self, before: &Self, old: &Tree, new: &Tree) {
        let open = before.open.iter();
        self.open = open.filter_map(|&id| old.same_in(id, new)).collect();
        self.stale = true;
    }

    /// After something was taken away.
    pub fn refresh(&mut self) {
        self.stale = true;
    }

    /// Draws the list. Returns the row under the pointer, and the one whose menu was asked for.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        phone: &Phone,
        chosen: &mut Option<Id>,
        p: &Palette,
    ) -> (Option<Id>, Option<Id>) {
        let tree = &phone.tree;
        if self.stale {
            self.fill(tree);
        }
        if !eframe::egui::Popup::is_any_open(ui.ctx()) {
            self.keys(ui, tree, chosen);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        // Room for the bar that scrolls.
        let wide = ui.available_width() - 10.0;
        let columns = Self::columns(wide);
        self.titles(ui, wide, &columns, phone.source, p);
        if self.stale {
            self.fill(tree);
        }

        let mut area = ScrollArea::vertical().id_salt("folders").auto_shrink(false);
        if std::mem::take(&mut self.reveal)
            && let Some(at) = chosen.and_then(|id| self.rows.iter().position(|r| r.0 == id))
            && let Some(offset) = scroll_to(&self.seen, at, ROW)
        {
            area = area.vertical_scroll_offset(offset);
        }
        let (mut over, mut turn, mut pick, mut menu) = (None, None, None, None);
        let shown = area.show_rows(ui, ROW, self.rows.len(), |ui, range| {
            for &(id, depth) in &self.rows[range] {
                let folder = !tree[id].children.is_empty();
                let (rect, r) = ui.allocate_exact_size(vec2(wide, ROW), Sense::click());
                describe(&r, Role::Button, &tree.full_name(id));
                let arrow_at = Rect::from_min_size(
                    rect.min + vec2(4.0 + depth as f32 * STEP, 0.0),
                    vec2(ARROW, ROW),
                );
                if r.container_secondary_clicked() {
                    menu = Some(id);
                }
                if r.contains_pointer() {
                    over = Some(id);
                    ui.painter().rect_filled(rect, 6, p.panel);
                }
                if *chosen == Some(id) {
                    ui.painter().rect_filled(rect, 6, p.panel);
                    let line = Stroke::new(1.5, p.ink);
                    ui.painter().rect_stroke(rect, 6, line, StrokeKind::Inside);
                }
                if folder {
                    let open = self.open.contains(&id);
                    let a = ui.interact(arrow_at, r.id.with("arrow"), Sense::click());
                    let words = if open { "Close {}" } else { "Open {}" };
                    describe(&a, Role::Button, &say(words, &[&tree.full_name(id)]));
                    let color = if a.hovered() { p.ink } else { p.muted };
                    arrow(
                        ui.painter(),
                        arrow_at.center(),
                        open,
                        Stroke::new(1.6, color),
                    );
                    if a.on_hover_cursor(CursorIcon::PointingHand).clicked() || r.double_clicked() {
                        turn = Some(id);
                    }
                }
                if r.clicked() {
                    pick = Some(id);
                }
                row(ui.painter(), tree, id, arrow_at.right(), rect, &columns, p);
            }
        });
        let top = shown.state.clamped_offset().y;
        self.seen = top..top + shown.inner_rect.height();
        if let Some(id) = pick {
            *chosen = Some(id);
        }
        if let Some(id) = turn {
            self.turn(id);
            ui.ctx().request_repaint();
        }
        (over, menu)
    }

    fn titles(&mut self, ui: &mut Ui, wide: f32, columns: &[Column], source: Source, p: &Palette) {
        let (all, _) = ui.allocate_exact_size(vec2(wide, ROW), Sense::hover());
        let mut right = all.right();
        let mut places: Vec<_> = columns
            .iter()
            .rev()
            .map(|&c| {
                let rect = Rect::from_min_max(
                    pos2(right - c.wide(), all.top()),
                    pos2(right, all.bottom()),
                );
                right = rect.left();
                (c, rect)
            })
            .collect();
        places.push((Column::Name, all.with_max_x(right)));
        let mut sort = None;
        for (c, rect) in places {
            let name = match c {
                Column::Name => "Name",
                Column::Size => "Size",
                Column::Share => "Share",
                Column::Files if source == Source::Cable => "Items",
                Column::Files => "Files",
                Column::Modified => "Modified",
            };
            let r = ui.interact(rect, ui.scope_id().with(("title", name)), Sense::click());
            describe(
                &r,
                Role::Button,
                &say("Sort by {}", &[&t(name).to_lowercase()]),
            );
            let on = self.by == c;
            let color = if on || r.hovered() { p.ink } else { p.muted };
            let font = if on { strong(12.5) } else { text(12.5) };
            let words = ui.painter().layout_no_wrap(t(name).into(), font, color);
            let y = rect.center().y;
            let x = if c == Column::Name {
                rect.left() + 4.0 + ARROW + 20.0
            } else {
                rect.right() - 10.0 - words.size().x
            };
            let mark = if c == Column::Name {
                x + words.size().x + 10.0
            } else {
                x - 10.0
            };
            let at = pos2(x, y - words.size().y / 2.0);
            ui.painter().galley(at, words, color);
            if on {
                let d = if self.down { 1.0 } else { -1.0 };
                let points = [
                    vec2(-3.5, -1.8 * d),
                    vec2(0.0, 1.8 * d),
                    vec2(3.5, -1.8 * d),
                ];
                let points = points.map(|v| pos2(mark, y) + v).to_vec();
                ui.painter().line(points, Stroke::new(1.5, color));
            }
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                sort = Some(c);
            }
        }
        let line = Stroke::new(1.0, p.line);
        ui.painter().hline(all.x_range(), all.bottom() - 0.5, line);
        if let Some(c) = sort {
            self.sort(c);
        }
    }
}

fn arrow(painter: &Painter, c: Pos2, open: bool, line: Stroke) {
    let points = if open {
        [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)]
    } else {
        [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)]
    };
    painter.line(points.map(|v| c + v).to_vec(), line);
}

/// What a row says. The name starts at `left`.
fn row(
    painter: &Painter,
    tree: &Tree,
    id: Id,
    left: f32,
    rect: Rect,
    columns: &[Column],
    p: &Palette,
) {
    let n = &tree[id];
    let y = rect.center().y;
    let color = p.item(tree, id);
    let mut right = rect.right();
    for &c in columns.iter().rev() {
        let at = pos2(right - 10.0, y);
        right -= c.wide();
        let write = |words: String, font, color| {
            painter.text(at, Align2::RIGHT_CENTER, words, font, color);
        };
        match c {
            Column::Name => {}
            Column::Size => write(size_text(n.size), strong(13.0), p.ink),
            // For just one file it says nothing.
            Column::Files if n.children.is_empty() && n.files == 1 => {}
            Column::Files => write(count_text(n.files), text(12.5), p.muted),
            Column::Modified => {
                write(date_text(n.modified, "%-d %b %Y"), text(12.5), p.muted);
            }
            Column::Share => {
                let whole = tree[n.parent].size;
                write(percent_text(n.size, whole), text(12.5), p.muted);
                let bar =
                    Rect::from_min_max(pos2(right + 10.0, y - 3.0), pos2(at.x - 46.0, y + 3.0));
                painter.rect_filled(bar, 3, p.line);
                let part = (n.size as f64 / whole.max(1) as f64) as f32;
                let part = vec2((part * bar.width()).max(3.0), bar.height());
                painter.rect_filled(Rect::from_min_size(bar.min, part), 3, color);
            }
        }
    }
    let dot = Rect::from_center_size(pos2(left + 7.5, y), vec2(11.0, 11.0));
    painter.rect_filled(dot, 3, color);
    let font = if n.children.is_empty() {
        text(13.0)
    } else {
        strong(13.0)
    };
    let name = elided(painter, &tree.name(id), font, right - left - 22.0);
    let at = pos2(left + 20.0, y - name.size().y / 2.0);
    painter.galley(at, name, p.ink);
}
