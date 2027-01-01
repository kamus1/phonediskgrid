//! What takes up the space, as a tree. Nodes live in one list and point to each other by position.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use crate::{
    branch::Branch,
    colors::{Colors, Tint},
    phone::{Doomed, Installed, What},
    pictures::{self, Wanted},
    sort::{Details, LIVE, Sorter, UNKNOWN, is_ours, is_video},
    words::{months, number, t},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Photos,
    Video,
    Apps,
    System,
    Ios,
    Other,
    Rest,
    Cloud,
}

pub type Id = u32;

pub struct Node {
    pub name: String,
    pub size: u64,
    pub files: u32,
    /// In seconds, the newest of what it has inside. 0 if it is not known.
    pub modified: u32,
    pub kind: Kind,
    pub parent: Id,
    /// The colour of its app, as a position in `tints` plus one. Without app, 0.
    tint: u16,
    /// The biggest first.
    pub children: Vec<Id>,
}

pub struct Tree {
    nodes: Vec<Node>,
    tints: Vec<Tint>,
    /// The real paths of the ones that are not just inside of the folder above.
    places: HashMap<Id, Vec<String>>,
    /// The names of apps that the phone gives, even if the program uses them too.
    pub theirs: HashSet<String>,
}

pub const ROOT: Id = 0;
const SMALL_FILES: &str = "Small files";

impl std::ops::Index<Id> for Tree {
    type Output = Node;
    fn index(&self, id: Id) -> &Node {
        &self.nodes[id as usize]
    }
}

impl Tree {
    pub fn new(groups: Vec<(&str, Kind, Branch)>, colors: &Colors) -> Self {
        let mut me = Self {
            nodes: vec![],
            tints: vec![],
            places: HashMap::new(),
            theirs: HashSet::new(),
        };
        me.node("Everything".into(), 0, 0, 0, Kind::Rest, ROOT);
        for (name, kind, branch) in groups {
            me.grow(name.into(), kind, branch, ROOT);
        }
        me.paint(colors);
        me.close(ROOT);
        me
    }

    fn node(
        &mut self,
        name: String,
        size: u64,
        files: u32,
        modified: u32,
        kind: Kind,
        parent: Id,
    ) -> Id {
        let id = self.nodes.len() as Id;
        self.nodes.push(Node {
            name,
            size,
            files,
            modified,
            kind,
            parent,
            tint: 0,
            children: vec![],
        });
        if id != ROOT {
            self.nodes[parent as usize].children.push(id);
        }
        id
    }

    fn grow(&mut self, name: String, kind: Kind, branch: Branch, parent: Id) {
        if branch.size == 0 {
            return;
        }
        let video = name == "Videos" || name == LIVE || is_video(&name);
        let kind = if kind == Kind::Photos && video {
            Kind::Video
        } else {
            kind
        };
        let id = self.node(
            name,
            branch.size,
            branch.files,
            branch.modified,
            kind,
            parent,
        );
        if !branch.at.is_empty() {
            self.places.insert(id, branch.at);
        }
        for (name, kid) in branch.kids {
            self.grow(name, kind, kid, id);
        }
        if branch.small > 0 && !self[id].children.is_empty() {
            self.node(
                SMALL_FILES.into(),
                branch.small,
                branch.small_files,
                branch.small_modified,
                kind,
                id,
            );
        }
        self.close(id);
    }

    /// Gives each app its colour, and the same one to all that is inside.
    fn paint(&mut self, colors: &Colors) {
        // A folder always comes before what is inside.
        for id in 1..self.nodes.len() {
            let n = &self.nodes[id];
            let above = &self.nodes[n.parent as usize];
            let app = n.kind == Kind::Apps && n.parent != ROOT && above.parent == ROOT;
            let tint = if app && self.tints.len() < usize::from(u16::MAX) {
                let color = colors.get(&n.name);
                self.tints
                    .push(color.map_or_else(|| Tint::of_name(&n.name), |&c| Tint::new(c)));
                self.tints.len() as u16
            } else {
                above.tint
            };
            self.nodes[id].tint = tint;
        }
    }

    pub fn tint(&self, id: Id) -> Option<Tint> {
        let at = usize::from(self[id].tint).checked_sub(1)?;
        self.tints.get(at).copied()
    }

    fn close(&mut self, id: Id) {
        let mut children = std::mem::take(&mut self.nodes[id as usize].children);
        // By name between equals: the same files always give the same map.
        children.sort_by(|&a, &b| {
            let (a, b) = (&self[a], &self[b]);
            b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name))
        });
        if id == ROOT {
            self.nodes[0].size = children.iter().map(|&c| self[c].size).sum();
            self.nodes[0].files = children.iter().map(|&c| self[c].files).sum();
            let newest = children.iter().map(|&c| self[c].modified).max();
            self.nodes[0].modified = newest.unwrap_or(0);
        }
        self.nodes[id as usize].children = children;
    }

    /// From the top down to `id`, both included.
    pub fn path(&self, mut id: Id) -> Vec<Id> {
        let mut path = vec![id];
        while id != ROOT {
            id = self[id].parent;
            path.push(id);
        }
        path.reverse();
        path
    }

    /// The names on the way to `id`, to find the same thing in another tree.
    fn names(&self, id: Id) -> impl Iterator<Item = &str> {
        let path = self.path(id).into_iter().skip(1);
        path.map(|id| self[id].name.as_str())
    }

    fn child(&self, id: Id, name: &str) -> Option<Id> {
        let mut kids = self[id].children.iter().copied();
        kids.find(|&kid| self[kid].name == name)
    }

    /// The same thing in `other`, and if it is not there, the closest one around it.
    pub fn closest_in(&self, id: Id, other: &Self) -> Id {
        let mut at = ROOT;
        for name in self.names(id) {
            match other.child(at, name) {
                Some(next) => at = next,
                None => break,
            }
        }
        at
    }

    pub fn same_in(&self, id: Id, other: &Self) -> Option<Id> {
        self.names(id)
            .try_fold(ROOT, |at, name| other.child(at, name))
    }

    /// The app that `id` is, or is inside of.
    pub fn app(&self, id: Id) -> Option<Id> {
        let path = self.path(id);
        let app = *path.get(2)?;
        (self[path[1]].kind == Kind::Apps).then_some(app)
    }

    /// Takes it away, with all it has inside. The folders around it that get empty go away too.
    pub fn remove(&mut self, id: Id) {
        let (size, files) = (self[id].size, self[id].files);
        let mut gone = id;
        let mut at = id;
        while at != ROOT {
            at = self[at].parent;
            let node = &mut self.nodes[at as usize];
            node.size -= size;
            node.files -= files;
            if node.size == 0 && at != ROOT {
                gone = at;
            }
        }
        let above = self[gone].parent;
        self.nodes[above as usize]
            .children
            .retain(|&kid| kid != gone);
        for at in self.path(above).into_iter().rev() {
            let kids = self[at].children.iter();
            let newest = kids.map(|&kid| self[kid].modified).max();
            self.nodes[at as usize].modified = newest.unwrap_or(0);
            self.close(at);
        }
    }

    /// Where it is on the phone. What is shown as one can be in several folders, or in none.
    pub fn places(&self, id: Id) -> Vec<String> {
        let mut inside = String::new();
        for &up in self.path(id).iter().rev() {
            if let Some(found) = self.places.get(&up) {
                return found.iter().map(|at| format!("{at}{inside}")).collect();
            }
            let n = &self[up];
            if n.name != SMALL_FILES {
                inside.insert_str(0, &n.name);
                inside.insert(0, '/');
            }
        }
        if id == ROOT || self[id].parent == ROOT {
            return vec![];
        }
        // An app, that is what its folders have in common.
        let mut all = vec![];
        for kid in &self[id].children {
            for place in self.places.get(kid).into_iter().flatten() {
                if !all.contains(place) {
                    all.push(place.clone());
                }
            }
        }
        all
    }

    /// Its name for people. The ones of the phone stay as they are, and the ones of the program are in its language.
    pub fn full_name(&self, id: Id) -> Cow<'_, str> {
        let own = &*self[id].name;
        let up = self[id].parent;
        let app = up != ROOT
            && self[up].parent == ROOT
            && matches!(self[up].kind, Kind::Apps | Kind::Cloud);
        if app && own != SMALL_FILES && (!is_ours(own) || self.theirs.contains(own)) {
            return own.into();
        }
        if let Some(code) = own.strip_prefix(UNKNOWN) {
            return format!("{}{code}", t(UNKNOWN)).into();
        }
        let words = t(own);
        let end = format!("/{own}");
        if words != own && self.places(id).iter().any(|at| at.ends_with(&end)) {
            return own.into();
        }
        words.into()
    }

    /// The same, without the folder that a photo has before its name.
    pub fn name(&self, id: Id) -> Cow<'_, str> {
        let name = self.full_name(id);
        match (self[id].kind, name.rfind('/')) {
            (Kind::Photos | Kind::Video, Some(at)) => name[at + 1..].to_owned().into(),
            _ => name,
        }
    }

    /// The step right below `from` on the way to `id`, if `id` is inside `from`.
    pub fn step_towards(&self, from: Id, mut id: Id) -> Option<Id> {
        while id != ROOT {
            let parent = self[id].parent;
            if parent == from {
                return Some(id);
            }
            id = parent;
        }
        None
    }

    /// The biggest files inside `id`.
    pub fn biggest(&self, id: Id, how_many: usize) -> Vec<Id> {
        let (mut files, mut pending) = (vec![], vec![id]);
        while let Some(n) = pending.pop() {
            for &c in &self[n].children {
                if !self[c].children.is_empty() {
                    pending.push(c);
                } else if self[c].kind != Kind::Rest && self[c].files == 1 {
                    files.push(c);
                }
            }
        }
        let size = |&f: &Id| std::cmp::Reverse(self[f].size);
        if files.len() > how_many {
            files.select_nth_unstable_by_key(how_many, size);
            files.truncate(how_many);
        }
        files.sort_by_key(size);
        files
    }
}

/// In the camera roll, the name comes with its folder: 100APPLE/IMG_1.HEIC.
pub fn short(n: &Node) -> &str {
    match n.kind {
        Kind::Photos | Kind::Video => n.name.rsplit('/').next().unwrap_or(&n.name),
        _ => &n.name,
    }
}

pub fn size_text(bytes: u64) -> String {
    let (mut n, mut unit) = (bytes as f64, 0);
    while n >= 999.5 && unit < 4 {
        n /= 1000.0;
        unit += 1;
    }
    let decimals = usize::from(unit >= 2 && n < 99.95);
    let text = format!("{n:.decimals$}");
    let text = text.strip_suffix(".0").unwrap_or(&text);
    let text = number(text.to_owned());
    format!("{text} {}", ["B", "KB", "MB", "GB", "TB"][unit])
}

pub fn percent_text(part: u64, whole: u64) -> String {
    let p = if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    };
    if p > 0.0 && p < 0.1 {
        return number("<0.1%".into());
    }
    let text = format!("{p:.1}");
    number(format!("{}%", text.strip_suffix(".0").unwrap_or(&text)))
}

pub fn date_text(modified: u32, how: &str) -> String {
    let date = chrono::DateTime::from_timestamp_secs(modified.into());
    let date = date.filter(|_| modified > 0);
    date.map_or(String::new(), |d| {
        months(&d.with_timezone(&chrono::Local).format(how).to_string())
    })
}

pub fn count_text(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    number(out)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Cable,
    /// Over the cable too, but file by file.
    Android,
    Report,
    Example,
}

/// Everything there is to show.
pub struct Phone {
    pub name: String,
    pub about: String,
    /// The size of the disk, or 0 if it is not known.
    pub total: u64,
    pub used: u64,
    pub source: Source,
    pub tree: Tree,
    /// Only when it comes from a phone that is plugged in.
    pub installed: Option<Installed>,
}

impl Phone {
    /// Takes away what is not on the phone any more. False if it was not from here.
    pub fn forget(&mut self, gone: &Doomed) -> bool {
        let Some(installed) = &self.installed else {
            return false;
        };
        let ids = match &gone.what {
            What::App(_) if installed.app(&gone.name).as_ref() == Ok(gone) => {
                let apps = self.group(Kind::Apps);
                let app = apps.and_then(|apps| self.tree.child(apps, &gone.name));
                app.into_iter().collect()
            }
            What::Photo(photo) if installed.photo(&gone.name, photo.clone()) == *gone => {
                self.photo(photo)
            }
            What::File(file) if installed.file(&gone.name, file.clone()) == *gone => {
                self.file(file).into_iter().collect()
            }
            _ => vec![],
        };
        for &id in &ids {
            self.used -= self.tree[id].size.min(self.used);
            self.tree.remove(id);
        }
        !ids.is_empty()
    }

    fn group(&self, kind: Kind) -> Option<Id> {
        let mut groups = self.tree[ROOT].children.iter().copied();
        groups.find(|&id| self.tree[id].kind == kind)
    }

    fn file(&self, wanted: &Wanted) -> Option<Id> {
        let mut pending = vec![ROOT];
        while let Some(id) = pending.pop() {
            let n = &self.tree[id];
            let could = (n.size, n.modified) == (wanted.size, wanted.modified);
            if could && pictures::file(&self.tree, id).as_ref() == Some(wanted) {
                return Some(id);
            }
            pending.extend(&n.children);
        }
        None
    }

    /// A file of the camera roll, and the part that moves if it is a Live Photo.
    fn photo(&self, photo: &Wanted) -> Vec<Id> {
        let tree = &self.tree;
        let stem = |name: &str| name.rsplit_once('.').map(|(stem, _)| stem.to_owned());
        let name = photo.path.trim_start_matches("/DCIM/");
        let mut found = vec![];
        let group = self.group(Kind::Photos).map(|g| &tree[g].children);
        for &part in group.into_iter().flatten() {
            let live = tree[part].name == LIVE && !is_video(name);
            for &id in &tree[part].children {
                let file = &tree[id].name;
                let itself = file == name && Wanted::new(tree, id).as_ref() == Some(photo);
                if itself || live && stem(file).is_some() && stem(file) == stem(name) {
                    found.push(id);
                }
            }
        }
        found
    }

    /// Over the cable, each app counts as one or two items and not by its files.
    pub fn files_text(&self, n: u32) -> String {
        let name = match self.source {
            Source::Cable => "items",
            _ => "files",
        };
        format!("{} {}", count_text(n), t(name))
    }
}

/// Made-up data. `scale` repeats the photos to try the window with many files.
pub fn example(scale: u32) -> Phone {
    const M: f64 = 1e6;
    let mut seed = 7u64;
    let mut random = move || {
        seed = seed * 16807 % 2147483647;
        seed as f64 / 2147483647.0
    };
    let mut s = Sorter::default();
    let mut days = 0u32;
    let mut put = |path: String, size: f64| {
        // Dates from two years ago until the end of 2026, always the same.
        days = (days * 37 + 11) % 730;
        let modified = 1_798_700_000 - days * 86_400 - days * 977 % 80_000;
        s.file(&path, (size * M) as u64, (size * M) as u64, modified);
    };

    for i in 0..1800 * scale {
        let part = 1.0 / f64::from(scale);
        let photo = format!(
            "/private/var/mobile/Media/DCIM/{}APPLE/IMG_{i:04}",
            100 + i / 900
        );
        put(format!("{photo}.HEIC"), (1.0 + random() * 4.0) * part);
        if i % 5 == 0 {
            put(format!("{photo}.MOV"), (2.0 + random() * 3.0) * part);
        }
        if i % 23 == 0 {
            let size = 30.0 + random().powi(4) * 2400.0;
            put(format!("{photo}V.MOV"), size * part);
        }
    }
    for i in 0..60 {
        let media = "/private/var/mobile/Media/PhotoData/Thumbnails/V2";
        put(format!("{media}/{i}.ithmb"), 40.0);
        let cache = "/private/var/mobile/Library/Caches/com.apple.cache_delete/x.discardedCaches";
        put(format!("{cache}/{i}/com.example.photos/cache.bin"), 75.0);
    }
    for (path, size) in [
        ("private/var/MobileAsset/AssetsV2/voices.asset", 3100.0),
        ("private/var/MobileAsset/AssetsV2/models.asset", 5400.0),
        ("private/var/mobile/Library/Caches/com.apple.Safari", 640.0),
        ("private/var/mobile/Library/Spotlight/index.db", 2300.0),
        ("private/var/db/diagnostics/Persist", 820.0),
        ("private/var/db/uuidtext/data", 410.0),
        ("private/var/mobile/Library/Health/healthdb.sqlite", 380.0),
        ("System/Cryptexes/OS", 5200.0),
        ("System/Library/Caches", 3900.0),
        ("System/Library/Frameworks", 1700.0),
        ("Applications/several", 900.0),
        ("private/var/mobile/Media/Downloads/movie.mkv", 1900.0),
        (
            "private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Work/talk.key",
            2600.0,
        ),
        (
            "private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Trips/map.pdf",
            900.0,
        ),
        (
            "private/var/mobile/Library/Mobile Documents/iCloud~com~example~telegram/copy.zip",
            1200.0,
        ),
        ("private/var/mobile/Media/Recordings/class.m4a", 160.0),
        ("private/var/mobile/Media/Books/manual.pdf", 85.0),
    ] {
        put(format!("/{path}"), size);
    }

    for (i, (name, app, data)) in [
        ("WhatsApp", 210.0, 9800.0),
        ("Spotify", 190.0, 5200.0),
        ("Instagram", 310.0, 2600.0),
        ("TikTok", 420.0, 3900.0),
        ("YouTube", 280.0, 1500.0),
        ("Game", 3900.0, 16500.0),
        ("Telegram", 180.0, 2100.0),
        ("Google Maps", 260.0, 900.0),
        ("Netflix", 120.0, 3100.0),
        ("Duolingo", 160.0, 340.0),
        ("Bank", 140.0, 90.0),
    ]
    .into_iter()
    .enumerate()
    {
        let uuid = format!("00000000-0000-0000-0000-{i:012}");
        let folder = format!("/private/var/containers/Bundle/Application/{uuid}/{name}.app");
        put(format!("{folder}/{name}"), app);
        let (mut left, mut n) = (data, 0);
        while left > 1.0 {
            let size = if n > 30 {
                left
            } else {
                left * (0.08 + random() * 0.3)
            };
            let place = ["Documents", "Library/Caches", "Library/Application Support"][n % 3];
            let folder = format!("/private/var/mobile/Containers/Data/Application/{uuid}/{place}");
            put(format!("{folder}/file-{n}.db"), size);
            left -= size;
            n += 1;
        }
    }

    s.colors = [
        ("WhatsApp", [37, 211, 102]),
        ("Spotify", [30, 215, 96]),
        ("Instagram", [214, 41, 118]),
        ("TikTok", [238, 29, 82]),
        ("YouTube", [255, 0, 0]),
        ("Game", [122, 108, 200]),
        ("Telegram", [42, 171, 238]),
        ("Google Maps", [52, 168, 83]),
        ("Netflix", [229, 9, 20]),
        ("Duolingo", [88, 204, 2]),
    ]
    .map(|(name, color)| (name.to_owned(), color))
    .into();

    let about = Details {
        name: "Example iPhone".into(),
        model: "iPhone 15".into(),
        ios: "18.5".into(),
        total: 256_000_000_000,
        ..Default::default()
    };
    s.finish(about, 0, "No detail", Source::Example)
}

#[cfg(test)]
pub fn find<'a>(tree: &'a Tree, path: &[&str]) -> Option<&'a Node> {
    let mut at = &tree[ROOT];
    for name in path {
        let next = at.children.iter().find(|&&c| tree[c].name == *name)?;
        at = &tree[*next];
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_add_up_and_the_biggest_goes_first() {
        let t = example(1).tree;
        assert!(t.nodes.len() > 2000);
        for n in &t.nodes {
            if !n.children.is_empty() {
                let sum: u64 = n.children.iter().map(|&c| t[c].size).sum();
                assert_eq!(n.size, sum, "{}", n.name);
                assert!(n.children.is_sorted_by(|&a, &b| t[a].size >= t[b].size));
            }
        }
    }

    #[test]
    fn taking_something_away_leaves_the_rest_adding_up() {
        let mut t = example(1).tree;
        let find = |t: &Tree, names: &[&str]| {
            let next = |at, name: &&str| t.child(at, name);
            names.iter().try_fold(ROOT, next).unwrap()
        };
        let app = find(&t, &["Apps", "WhatsApp"]);
        let inside = t[app].children[0];
        assert_eq!((t.app(app), t.app(inside)), (Some(app), Some(app)));
        assert_eq!(t.app(t[app].parent), None);
        let whole = (t[ROOT].size, t[ROOT].files);
        let gone = (t[app].size, t[app].files);
        t.remove(app);
        assert_eq!(t[ROOT].size, whole.0 - gone.0);
        assert_eq!(t[ROOT].files, whole.1 - gone.1);
        let mut pending = vec![ROOT];
        while let Some(id) = pending.pop() {
            assert_ne!(id, app);
            let kids = &t[id].children;
            if !kids.is_empty() {
                assert_eq!(t[id].size, kids.iter().map(|&c| t[c].size).sum::<u64>());
                assert!(kids.is_sorted_by(|&a, &b| t[a].size >= t[b].size));
            }
            pending.extend(kids);
        }
        // What it leaves behind takes to the closest folder that is still there.
        assert_eq!(t.closest_in(inside, &t), find(&t, &["Apps"]));
        assert_eq!(t.same_in(inside, &t), None);

        // A folder with nothing left inside goes away too.
        for id in t[find(&t, &["Apps"])].children.clone() {
            t.remove(id);
        }
        assert_eq!(t.child(ROOT, "Apps"), None);
    }

    #[test]
    fn texts() {
        assert_eq!(size_text(999), "999 B");
        assert_eq!(size_text(999_600), "1 MB");
        assert_eq!(size_text(1_550_000_000), "1.6 GB");
        assert_eq!(size_text(128_000_000_000), "128 GB");
        assert_eq!(count_text(1_076_286), "1,076,286");
        assert_eq!(percent_text(1, 100_000), "<0.1%");
        assert_eq!(percent_text(1, 2), "50%");
    }
}
