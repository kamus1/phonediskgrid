//! Small pieces that the window is made of.

use std::{ops::Range, sync::Arc};

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Frame, Galley, Margin, Painter, Pos2, Rect,
    Response, Role, Sense, Stroke, StrokeKind, Theme, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

use crate::{
    pictures::Picture,
    sort::is_video,
    theme::{Palette, strong, text},
};

/// Says what something is to those who cannot see it, and to the tests.
pub fn describe(r: &Response, role: Role, name: &str) {
    r.widget_info(|| WidgetInfo::labeled(role, true, name));
}

pub fn elided(painter: &Painter, words: &str, font: FontId, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(words.into(), font, Color32::PLACEHOLDER);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    painter.layout_job(job)
}

pub fn margin(p: &Palette, left: i8, right: i8, top: i8, bottom: i8) -> Frame {
    Frame::new().fill(p.surface).inner_margin(Margin {
        left,
        right,
        top,
        bottom,
    })
}

/// A strip at the top of the window. When its content grows it takes one more frame to be drawn
/// in full, and egui does not ask for it: without this, a blank strip stays until the mouse moves.
pub fn top<R>(name: &str, frame: Frame, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    strip(egui::Panel::top(name), frame, ui, add)
}

/// The same, at the bottom.
pub fn bottom<R>(name: &str, frame: Frame, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    strip(egui::Panel::bottom(name), frame, ui, add)
}

fn strip<R>(panel: egui::Panel, frame: Frame, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = panel.frame(frame).show_separator_line(false).show(ui, add);
    let id = shown.response.id.with("tall");
    let tall = shown.response.rect.height();
    let before = ui.data_mut(|d| d.get_temp::<f32>(id));
    if before != Some(tall) {
        ui.data_mut(|d| d.insert_temp(id, tall));
        ui.ctx().request_repaint();
    }
    shown.inner
}

/// How far a list has to be scrolled to see one of its rows, if it cannot be seen already.
/// `seen` is the part that was in sight, and `tall` the height of a row.
pub fn scroll_to(seen: &Range<f32>, row: usize, tall: f32) -> Option<f32> {
    let top = row as f32 * tall;
    let height = seen.end - seen.start;
    if height <= 0.0 {
        // Nothing has been drawn yet: a few rows from the top.
        Some((top - 5.0 * tall).max(0.0))
    } else if top < seen.start {
        Some(top)
    } else if top + tall > seen.end {
        Some(top + tall - height)
    } else {
        None
    }
}

/// Two or more names side by side, with one chosen. Returns the one that was clicked.
pub fn tabs<const N: usize>(
    ui: &mut Ui,
    size: Vec2,
    names: [&str; N],
    on: usize,
    p: &Palette,
) -> Option<usize> {
    let (bar, r) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(bar, 9, p.panel);
    let part = vec2((bar.width() - 6.0) / N as f32, bar.height() - 6.0);
    let place = |i: f32| Rect::from_min_size(bar.min + vec2(3.0 + i * part.x, 3.0), part);
    let side = ui
        .ctx()
        .animate_value_with_time(r.id.with("on"), on as f32, 0.16);
    let line = Stroke::new(1.0, p.line);
    ui.painter()
        .rect(place(side), 7, p.raised, line, StrokeKind::Inside);
    let mut clicked = None;
    for (i, name) in names.into_iter().enumerate() {
        let rect = place(i as f32);
        let r = ui.interact(rect, r.id.with(i), Sense::click());
        describe(&r, Role::Button, name);
        let (font, color) = if i == on {
            (strong(13.0), p.ink)
        } else {
            (text(13.0), p.muted)
        };
        let middle = egui::Align2::CENTER_CENTER;
        ui.painter().text(rect.center(), middle, name, font, color);
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() && i != on {
            clicked = Some(i);
        }
    }
    clicked
}

/// A button with words. The `main` one of a place is filled.
pub fn button(ui: &mut Ui, name: &str, main: bool, p: &Palette) -> Response {
    let ink = if main { p.surface } else { p.ink };
    let words = ui.painter().layout_no_wrap(name.into(), strong(13.0), ink);
    let (rect, r) = ui.allocate_exact_size(words.size() + vec2(26.0, 15.0), Sense::click());
    describe(&r, Role::Button, name);
    let over = r.hovered() || r.has_focus();
    if main {
        let fill = if over {
            p.ink.lerp_to_gamma(p.surface, 0.15)
        } else {
            p.ink
        };
        ui.painter().rect_filled(rect, 8, fill);
    } else {
        let fill = if over { p.panel } else { p.surface };
        let line = Stroke::new(1.0, p.line);
        ui.painter().rect(rect, 8, fill, line, StrokeKind::Inside);
    }
    ui.painter()
        .galley(rect.center() - words.size() / 2.0, words, ink);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A small button, for the inside of a card.
pub fn small_button(ui: &mut Ui, name: &str, p: &Palette) -> Response {
    let words = ui
        .painter()
        .layout_no_wrap(name.into(), strong(12.5), p.ink);
    let (rect, r) = ui.allocate_exact_size(words.size() + vec2(16.0, 8.0), Sense::click());
    describe(&r, Role::Button, name);
    let over = r.hovered() || r.has_focus();
    let line = Stroke::new(1.0, if over { p.muted } else { p.line });
    ui.painter()
        .rect(rect, 6, p.raised, line, StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - words.size() / 2.0, words, p.ink);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A line of a menu, with something small at its right.
pub fn menu_row(ui: &mut Ui, name: &str, note: &str, p: &Palette) -> Response {
    let words = ui.painter().layout_no_wrap(name.into(), text(13.5), p.ink);
    let note = ui
        .painter()
        .layout_no_wrap(note.into(), text(12.5), p.muted);
    let wide = (words.size().x + note.size().x + 46.0).max(ui.available_width());
    let (rect, r) = ui.allocate_exact_size(vec2(wide, 32.0), Sense::click());
    describe(&r, Role::Button, name);
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 7, p.panel);
    }
    let y = rect.center().y;
    let at = pos2(rect.left() + 10.0, y - words.size().y / 2.0);
    ui.painter().galley(at, words, p.ink);
    let at = pos2(rect.right() - 10.0 - note.size().x, y - note.size().y / 2.0);
    ui.painter().galley(at, note, p.muted);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// One of a list where only one is on. It is grey while it cannot be chosen.
pub fn choice(ui: &mut Ui, name: &str, note: &str, on: bool, free: bool, p: &Palette) -> Response {
    let size = vec2(ui.available_width(), 34.0);
    let sense = if free { Sense::click() } else { Sense::hover() };
    let (rect, r) = ui.allocate_exact_size(size, sense);
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, free, on, name));
    if free && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(rect, 7, p.panel);
    }
    let ink = if free { p.ink } else { p.muted };
    let dot = pos2(rect.left() + 17.0, rect.center().y);
    if on {
        ui.painter().circle_stroke(dot, 5.0, Stroke::new(4.0, ink));
    } else {
        ui.painter()
            .circle_stroke(dot, 6.2, Stroke::new(1.5, p.muted));
    }
    let y = |tall: f32| rect.center().y - tall / 2.0;
    let note = ui
        .painter()
        .layout_no_wrap(note.into(), text(12.5), p.muted);
    let end = rect.right() - 10.0 - note.size().x;
    let from = rect.left() + 34.0;
    let words = elided(ui.painter(), name, text(13.5), end - 12.0 - from);
    ui.painter()
        .galley(pos2(from, y(words.size().y)), words, ink);
    ui.painter()
        .galley(pos2(end, y(note.size().y)), note, p.muted);
    if free {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Three lines.
pub fn settings_button(ui: &mut Ui, p: &Palette) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    describe(&r, Role::Button, "Settings");
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 8, p.panel);
    }
    for y in [-5.0, 0.0, 5.0] {
        let line = [vec2(-7.5, y), vec2(7.5, y)].map(|d| rect.center() + d);
        ui.painter().line_segment(line, Stroke::new(1.6, p.ink));
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// How far something is. Without knowing it, a piece that goes from side to side.
pub fn progress(ui: &mut Ui, wide: f32, done: Option<f32>, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(wide, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3, p.panel);
    let (from, to) = match done {
        Some(part) => (0.0, part.clamp(0.02, 1.0)),
        None => {
            ui.ctx().request_repaint();
            let time = ui.input(|i| i.time) as f32;
            let at = (time * 2.2).sin() * 0.5 + 0.5;
            (at * 0.7, at * 0.7 + 0.3)
        }
    };
    let x = |part: f32| rect.left() + rect.width() * part;
    let bar = Rect::from_min_max(pos2(x(from), rect.top()), pos2(x(to), rect.bottom()));
    ui.painter().rect_filled(bar, 3, p.ink);
}

/// Changes between light and dark.
pub fn theme_button(ui: &mut Ui, p: &Palette) {
    let dark = ui.theme() == Theme::Dark;
    let (rect, r) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let name = if dark {
        "Light colours"
    } else {
        "Dark colours"
    };
    describe(&r, Role::Button, name);
    let over = r.hovered() || r.has_focus();
    let back = if over { p.panel } else { p.surface };
    ui.painter().rect_filled(rect, 8, back);
    if dark {
        sun(ui.painter(), rect.center(), p.ink);
    } else {
        ui.painter().circle_filled(rect.center(), 7.0, p.ink);
        ui.painter()
            .circle_filled(rect.center() + vec2(3.6, -2.8), 6.0, back);
    }
    let r = r.on_hover_cursor(CursorIcon::PointingHand);
    if r.on_hover_text(name).clicked() {
        let next = if dark { Theme::Light } else { Theme::Dark };
        ui.ctx().set_theme(next);
    }
}

fn sun(painter: &Painter, c: Pos2, color: Color32) {
    painter.circle_stroke(c, 3.6, Stroke::new(1.6, color));
    for i in 0..8 {
        let d = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
        painter.line_segment([c + d * 6.2, c + d * 8.2], Stroke::new(1.6, color));
    }
}

/// A picture inside of `room`, or what there is to say while there is none.
pub fn picture_of(ui: &mut Ui, picture: &Picture, name: &str, room: Vec2, p: &Palette) -> Response {
    let (rect, r) = ui.allocate_exact_size(room, Sense::click());
    let texture = match picture {
        Picture::Ready(texture) => texture,
        Picture::Waiting => {
            ui.painter().rect_filled(rect, 8, p.line);
            return r;
        }
        Picture::Nothing(why) => {
            ui.painter().rect_filled(rect, 8, p.line);
            describe(&r, Role::Label, why);
            let middle = Align2::CENTER_CENTER;
            ui.painter()
                .text(rect.center(), middle, why, text(12.5), p.muted);
            return r;
        }
    };
    describe(&r, Role::Image, &format!("Picture of {name}"));
    let size = texture.resolution_vec2();
    let size = size * (room / size).min_elem();
    let at = Rect::from_center_size(rect.center(), size);
    egui::Image::new(texture).corner_radius(8).paint_at(ui, at);
    if is_video(name) {
        let c = at.center();
        ui.painter()
            .circle_filled(c, 18.0, Color32::from_black_alpha(140));
        let points = [vec2(-5.0, -8.0), vec2(9.0, 0.0), vec2(-5.0, 8.0)];
        let points = points.map(|v| c + v).to_vec();
        ui.painter().add(egui::Shape::convex_polygon(
            points,
            Color32::WHITE,
            Stroke::NONE,
        ));
    }
    r
}
