//! Turns a tree into squares: where each one goes, and how it moves when you enter or leave one.

use std::collections::HashMap;

use eframe::egui::{Pos2, Rect, Vec2, lerp, pos2, vec2};

use crate::tree::{Id, Tree};

const GAP: f32 = 1.0;
const TITLE: f32 = 22.0;
const DEEPEST: usize = 6;
/// Below this area, in points, what is left of a folder is drawn as one square.
const DUST: f64 = 3.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    /// Shows its children inside, below a title.
    Group,
    Single,
    /// The files of a folder that are too small to be seen.
    Dust,
}

#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub id: Id,
    pub rect: Rect,
    pub look: Look,
}

pub struct Layout {
    pub root: Id,
    pub area: Rect,
    pub tiles: Vec<Tile>,
    by_id: HashMap<Id, usize>,
}

impl Layout {
    pub fn new(tree: &Tree, root: Id, area: Rect) -> Self {
        let mut me = Self {
            root,
            area,
            tiles: vec![],
            by_id: HashMap::new(),
        };
        me.fill(tree, root, area, 0);
        me.by_id = me
            .tiles
            .iter()
            .enumerate()
            .filter(|(_, t)| t.look != Look::Dust)
            .map(|(i, t)| (t.id, i))
            .collect();
        me
    }

    fn fill(&mut self, tree: &Tree, folder: Id, area: Rect, depth: usize) {
        let children = &tree[folder].children;
        let mut left = children.iter().map(|&c| tree[c].size as f64).sum::<f64>();
        let (mut x, mut y) = (f64::from(area.min.x), f64::from(area.min.y));
        let (mut w, mut h) = (f64::from(area.width()), f64::from(area.height()));
        let mut i = 0;
        while i < children.len() && left > 0.0 && w > 0.0 && h > 0.0 {
            let (side, scale) = (w.min(h), w * h / left);
            let size = |i: usize| tree[children[i]].size as f64 * scale;
            if size(i) < DUST {
                let rect = Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32));
                self.push(tree, folder, rect, Look::Dust, depth);
                return;
            }
            // Adds squares to the row for as long as the least square of them improves.
            let (mut row, mut worst, mut end) = (0.0, f64::INFINITY, i);
            while end < children.len() {
                let thick = (row + size(end)) / side;
                let ratio = (size(i) / thick / thick).max(thick * thick / size(end));
                if ratio > worst {
                    break;
                }
                (row, worst, end) = (row + size(end), ratio, end + 1);
            }
            let thick = row / side;
            let mut along = 0.0;
            for (n, &child) in children.iter().enumerate().take(end).skip(i) {
                let long = size(n) / thick;
                let (px, py, pw, ph) = if w >= h {
                    (x, y + along, thick, long)
                } else {
                    (x + along, y, long, thick)
                };
                let rect =
                    Rect::from_min_size(pos2(px as f32, py as f32), vec2(pw as f32, ph as f32));
                self.push(tree, child, rect, Look::Single, depth);
                along += long;
            }
            if w >= h {
                x += thick;
                w -= thick;
            } else {
                y += thick;
                h -= thick;
            }
            left -= row / scale;
            i = end;
        }
    }

    fn push(&mut self, tree: &Tree, id: Id, rect: Rect, look: Look, depth: usize) {
        // The gap shrinks with the square: otherwise the small ones would vanish.
        let gap = |side: f32| GAP.min(side * 0.1);
        let rect = rect.shrink2(vec2(gap(rect.width()), gap(rect.height())));
        if rect.width() < 0.5 || rect.height() < 0.5 {
            return;
        }
        let group = look == Look::Single
            && !tree[id].children.is_empty()
            && rect.width() > 64.0
            && rect.height() > 46.0
            && depth < DEEPEST;
        self.tiles.push(Tile {
            id,
            rect,
            look: if group { Look::Group } else { look },
        });
        if group {
            let inside =
                Rect::from_min_max(rect.min + vec2(3.0, TITLE), rect.max - Vec2::splat(3.0));
            self.fill(tree, id, inside, depth + 1);
        }
    }

    pub fn at(&self, pos: Pos2) -> Option<Tile> {
        self.tiles
            .iter()
            .rev()
            .find(|t| t.rect.contains(pos))
            .copied()
    }

    pub fn tile(&self, id: Id) -> Option<Tile> {
        self.by_id.get(&id).map(|&i| self.tiles[i])
    }

    /// The square of `id`, or of the closest folder around it that can be seen.
    pub fn closest(&self, tree: &Tree, mut id: Id) -> Option<Tile> {
        while id != self.root {
            if let Some(tile) = self.tile(id) {
                return Some(tile);
            }
            if id == tree[id].parent {
                return None;
            }
            id = tree[id].parent;
        }
        None
    }
}

/// The zoom from one layout to another. Between a folder and one inside it, the `inner` layout
/// grows out of the square that the folder has in the `outer` one, or shrinks back into it.
pub struct Motion {
    outer: Vec<Tile>,
    inner: Vec<Tile>,
    outer_root: Id,
    pub inner_root: Id,
    spot: Rect,
    area: Rect,
    from: f32,
    to: f32,
}

/// The part of the zoom in which one layout takes the place of the other.
const SWAP: f32 = 0.5;

impl Motion {
    /// `last` is the move that was still going on, and how far it had got.
    pub fn new(tree: &Tree, before: &Layout, after: &Layout, last: Option<(&Self, f32)>) -> Self {
        let spot = |l: &Layout, id: Id| l.closest(tree, id).map(|t| t.rect);
        let (outer, inner, spot, inwards) = if let Some(r) = spot(before, after.root) {
            (before, after, r, true)
        } else if let Some(r) = spot(after, before.root) {
            (after, before, r, false)
        } else {
            (before, after, after.area, true)
        };
        let (from, to) = if inwards { (0.0, 1.0) } else { (1.0, 0.0) };
        // Undoing a move halfway goes back from where it was.
        let halfway = last
            .filter(|(m, _)| m.outer_root == outer.root && m.inner_root == inner.root)
            .map(|(m, t)| m.zoom(t));
        Self {
            outer: outer.tiles.clone(),
            inner: inner.tiles.clone(),
            outer_root: outer.root,
            inner_root: inner.root,
            spot,
            area: after.area,
            from: halfway.unwrap_or(from),
            to,
        }
    }

    /// How far in it is: 0 shows only the outer layout and 1 only the inner one.
    pub fn zoom(&self, t: f32) -> f32 {
        lerp(self.from..=self.to, t)
    }

    /// Where the inner layout goes, and how solid it is.
    pub fn window(&self, t: f32) -> (Rect, f32) {
        let zoom = self.zoom(t);
        (
            self.spot.lerp_towards(&self.area, zoom),
            (zoom / SWAP).min(1.0),
        )
    }

    pub fn outer(&self, t: f32) -> impl Iterator<Item = Tile> {
        let window = self.window(t).0;
        self.outer.iter().map(move |&tile| Tile {
            rect: carry(tile.rect, self.spot, window),
            ..tile
        })
    }

    pub fn inner(&self, t: f32) -> impl Iterator<Item = Tile> {
        let window = self.window(t).0;
        self.inner.iter().map(move |&tile| Tile {
            rect: carry(tile.rect, self.area, window),
            ..tile
        })
    }
}

/// Moves `r` the way that takes `from` to `to`.
fn carry(r: Rect, from: Rect, to: Rect) -> Rect {
    let scale = to.size() / from.size().max(Vec2::splat(1.0));
    let point = |p: Pos2| to.min + (p - from.min) * scale;
    Rect::from_min_max(point(r.min), point(r.max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ROOT, example};

    fn area() -> Rect {
        Rect::from_min_size(pos2(10.0, 20.0), vec2(900.0, 600.0))
    }

    #[test]
    fn squares_stay_inside_and_match_their_size() {
        let tree = example(1).tree;
        let l = Layout::new(&tree, ROOT, area());
        let scale = f64::from(area().area()) / tree[ROOT].size as f64;
        for &c in &tree[ROOT].children {
            let r = l.tile(c).unwrap().rect.expand(GAP);
            assert!(area().expand(0.1).contains_rect(r));
            let ideal = tree[c].size as f64 * scale;
            assert!((f64::from(r.area()) - ideal).abs() < ideal * 0.02 + 1.0);
        }
    }

    #[test]
    fn a_folder_with_many_files_does_not_fill_the_map_with_specks() {
        let tree = example(400).tree;
        let l = Layout::new(&tree, ROOT, area());
        assert!(tree[ROOT].files > 700_000);
        assert!(l.tiles.len() < 60_000, "{}", l.tiles.len());
    }

    #[test]
    fn the_zoom_starts_and_ends_exactly_at_the_layouts() {
        let tree = example(1).tree;
        let all = Layout::new(&tree, ROOT, area());
        let apps = Layout::new(&tree, tree[ROOT].children[0], area());
        let same = |a: Vec<Tile>, b: &Layout| {
            assert_eq!(a.len(), b.tiles.len());
            for (a, b) in a.iter().zip(&b.tiles) {
                assert!((a.rect.min - b.rect.min).length() < 0.01);
                assert!((a.rect.max - b.rect.max).length() < 0.01);
            }
        };
        let enter = Motion::new(&tree, &all, &apps, None);
        same(enter.outer(0.0).collect(), &all);
        assert_eq!(enter.window(0.0).1, 0.0);
        same(enter.inner(1.0).collect(), &apps);
        assert_eq!(enter.window(1.0), (area(), 1.0));

        let leave = Motion::new(&tree, &apps, &all, None);
        same(leave.inner(0.0).collect(), &apps);
        same(leave.outer(1.0).collect(), &all);
        assert_eq!(leave.window(1.0).1, 0.0);

        // Going back halfway starts from where it was.
        let back = Motion::new(&tree, &apps, &all, Some((&enter, 0.4)));
        assert_eq!(back.window(0.0), enter.window(0.4));
    }
}
