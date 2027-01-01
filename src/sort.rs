//! Decides where each file of the iPhone goes, and builds the tree. The same for the cable and the report.

use std::collections::{HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;

use crate::{
    branch::{Branch, File, Real, up_to},
    colors::Colors,
    tree::{Kind, Phone, Source, Tree},
};

pub const MEDIA: &str = "/private/var/mobile/Media";
const COPIES: &str = "/private/var/mobile/Media/PhotoData/CPL/storage/";
pub const CAMERA: &str = "/private/var/mobile/Media/DCIM/";
pub const STUCK: &str = "Deleted cache not removed";
pub const LIVE: &str = "Live Photos (video part)";
pub const UNKNOWN: &str = "Unidentified app";

/// What the cable says about an app.
pub struct AppSize {
    pub id: String,
    pub name: String,
    pub app: u64,
    pub data: u64,
    /// Where they are on the iPhone.
    pub app_path: String,
    pub data_path: String,
}

/// A file that iOS shows over the cable.
#[derive(Default)]
pub struct Media {
    /// It starts inside of the folder `Media`.
    pub path: String,
    /// The space on the disk.
    pub size: u64,
    pub exact: u64,
    pub modified: u32,
}

#[derive(Default)]
pub struct Details {
    pub name: String,
    pub model: String,
    pub ios: String,
    pub total: u64,
    pub free: u64,
    /// What iOS itself takes, when the iPhone says it.
    pub system: u64,
}

struct Copy {
    path: String,
    file: File,
    exact: u64,
}

#[derive(Default)]
pub struct Sorter {
    photos: Branch,
    apps: Branch,
    system: Branch,
    ios: Branch,
    cloud: Branch,
    other: Branch,
    /// App folders are named with a UUID: they get the name of the app at the end.
    folders: HashMap<String, Branch>,
    /// UUID of a folder -> name of its app, when the cable gave it.
    pub known: HashMap<String, String>,
    pub colors: Colors,
    /// The names of apps that the phone gives.
    theirs: HashSet<String>,
    /// UUID of a folder -> name of the .app inside.
    programs: HashMap<String, String>,
    hints: HashMap<String, Vec<(String, u8)>>,
    originals: HashMap<u64, u32>,
    copies: Vec<Copy>,
}

enum Place<'a> {
    Group(Kind),
    Folder(&'a str),
}

struct Spot<'a> {
    place: Place<'a>,
    /// The names it is shown under.
    parts: Vec<&'a str>,
    /// The first of them that are only ours, and the real path of the next one.
    ours: usize,
    at: &'a str,
}

impl Sorter {
    fn put(&mut self, path: &str, file: File) {
        let Spot {
            place,
            parts,
            ours,
            at,
        } = self.classify(path);
        let branch = match place {
            Place::Group(kind) => self.group(kind),
            Place::Folder(uuid) => {
                if !self.folders.contains_key(uuid) {
                    self.folders.insert(uuid.into(), Branch::default());
                }
                self.folders.get_mut(uuid).expect("it was just added")
            }
        };
        branch.add(&parts, file, Real { path, ours, at });
    }

    fn group(&mut self, kind: Kind) -> &mut Branch {
        match kind {
            Kind::Photos | Kind::Video => &mut self.photos,
            Kind::Apps => &mut self.apps,
            Kind::System => &mut self.system,
            Kind::Ios => &mut self.ios,
            Kind::Cloud => &mut self.cloud,
            Kind::Other | Kind::Rest => &mut self.other,
        }
    }

    /// `size` is the space on the disk, and `exact` the length of the file.
    pub fn file(&mut self, path: &str, size: u64, exact: u64, modified: u32) {
        let file = File { size, modified };
        if size == 0 {
            return;
        }
        // iCloud sync keeps a copy of each photo that shares its space with the original: counting
        // both would double the photos. They are settled at the end, when all originals are known.
        if path.starts_with(COPIES) {
            self.copies.push(Copy {
                path: path.into(),
                file,
                exact,
            });
            return;
        }
        // A photo that is only in iCloud takes no space, so its copy does count.
        if path.starts_with(CAMERA) {
            *self.originals.entry(exact).or_default() += 1;
        }
        self.put(path, file);
    }

    /// A file that iOS shows over the cable, where the paths start inside of `Media`.
    pub fn media(&mut self, f: &Media) {
        self.file(&format!("{MEDIA}{}", f.path), f.size, f.exact, f.modified);
    }

    pub fn app(&mut self, a: &AppSize) {
        let name = shown_name(&a.id, &a.name);
        if apple_app(&a.id).is_none() {
            self.theirs.insert(name.into());
        }
        for (part, size, at) in [
            ("App", a.app, &a.app_path),
            ("Documents and data", a.data, &a.data_path),
        ] {
            if size > 0 {
                let real = Real {
                    path: at,
                    ours: 1,
                    at,
                };
                self.apps
                    .add(&[name, part], File { size, modified: 0 }, real);
            }
        }
    }

    pub fn ios(&mut self, size: u64) {
        if size > 0 {
            self.ios
                .add(&[], File { size, modified: 0 }, Real::default());
        }
    }

    fn classify<'a>(&mut self, path: &'a str) -> Spot<'a> {
        let mut p: Vec<&str> = path.split('/').filter(|x| !x.is_empty()).collect();
        if p.first() == Some(&"var") {
            p.insert(0, "private");
        }
        let at = |i: usize| p.get(i).copied().unwrap_or("");
        // `from` is the piece of the path that the first name stands for.
        let spot = |place, parts, from| Spot {
            place,
            parts,
            ours: 0,
            at: up_to(path, from),
        };
        let group = |kind, parts, from| spot(Place::Group(kind), parts, from);
        if at(0) != "private" || at(1) != "var" {
            return group(Kind::Ios, p.clone(), at(0));
        }
        if at(2) == "mobile" {
            match (at(3), at(4)) {
                ("Media", folder) => {
                    if folder == "DCIM" && p.len() > 6 {
                        let kind = if is_video(path) { "Videos" } else { "Photos" };
                        let name = path.split_once("/DCIM/").map_or(path, |x| x.1);
                        return group(Kind::Photos, vec![kind, name], folder);
                    }
                    let photos = [
                        "DCIM",
                        "PhotoData",
                        "Photos",
                        "PhotoStreamsData",
                        "PhotoCloudSharingData",
                        "MediaAnalysis",
                    ];
                    let kind = if photos.contains(&folder) {
                        Kind::Photos
                    } else {
                        Kind::Other
                    };
                    return group(kind, with_name(&p[4..]), folder);
                }
                ("Containers", shared) if is_uuid(at(6)) && at(5) != "InternalDaemon" => {
                    let kind = match (shared, at(5)) {
                        ("Shared", _) => "Shared data",
                        (_, "PluginKitPlugin") => "Extensions",
                        _ => "Data",
                    };
                    self.hint(p[6], &p[7..]);
                    let mut parts = vec![kind];
                    parts.extend(&p[7..]);
                    return spot(Place::Folder(p[6]), parts, p[6]);
                }
                ("Library", "SMS") => {
                    return group(Kind::Apps, named("Messages", &p[5..]), at(4));
                }
                // The folder of iCloud Drive itself, and one for each app that keeps files in it.
                ("Library", "Mobile Documents") => {
                    let own = at(5) == "com~apple~CloudDocs";
                    let first = if own { 6 } else { 5 };
                    let parts = p.get(first..).unwrap_or_default().to_vec();
                    return group(Kind::Cloud, parts, at(first));
                }
                ("Library", "Mail") => return group(Kind::Apps, named("Mail", &p[5..]), at(4)),
                _ => {}
            }
            if let Some(d) = p.iter().position(|x| x.ends_with(".discardedCaches"))
                && p.len() > d + 2
            {
                let mut parts = vec![STUCK, p[d + 2], p[d + 1]];
                parts.extend(&p[d + 3..]);
                return Spot {
                    ours: 2,
                    ..group(Kind::System, parts, p[d + 2])
                };
            }
        }
        if at(2) == "containers" && at(3) == "Bundle" && is_uuid(at(5)) {
            if let Some(name) = at(6).strip_suffix(".app")
                && !self.programs.contains_key(p[5])
            {
                self.programs.insert(p[5].into(), name.into());
            }
            return spot(Place::Folder(p[5]), named("App", &p[6..]), p[5]);
        }
        group(Kind::System, with_name(&p[2..]), at(2))
    }

    /// Without the cable, the app of a folder is guessed from typical files inside.
    fn hint(&mut self, uuid: &str, inside: &[&str]) {
        let ["Library", place, name, rest @ ..] = inside else {
            return;
        };
        let (id, weight) = match (*place, rest) {
            ("SplashBoard", [scene, ..]) => {
                let id = match scene.strip_prefix("sceneID:") {
                    Some(s) => cut(s, "-"),
                    None => cut(scene, " - "),
                };
                (id, 8)
            }
            ("Saved Application State", _) => (name.strip_suffix(".savedState"), 4),
            ("Preferences", _) => {
                let id = name.strip_suffix(".plist").filter(|n| is_id(n));
                (id, 2)
            }
            ("Caches", _) => {
                let letters = |n: &str| {
                    let first = n.split('.').next().unwrap_or("");
                    first.bytes().all(|b| b.is_ascii_alphabetic())
                };
                (Some(*name).filter(|n| is_id(n) && letters(n)), 1)
            }
            _ => return,
        };
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            return;
        };
        if !self.hints.contains_key(uuid) {
            self.hints.insert(uuid.into(), vec![]);
        }
        let votes = self.hints.get_mut(uuid).expect("it was just added");
        match votes.iter_mut().find(|v| v.0 == id) {
            Some(v) => v.1 |= weight,
            None => votes.push((id.into(), weight)),
        }
    }

    /// The names of the apps that were seen, without repeating.
    fn seen(&self) -> Vec<String> {
        let mut names: Vec<_> = self.programs.values().cloned().collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// In iCloud Drive, the folder of an app is named after its identifier: iCloud~com~company~app.
    fn name_cloud(&mut self) {
        let seen = self.seen();
        let seen: Vec<_> = seen.iter().map(String::as_str).collect();
        let folders: Vec<_> = {
            let kids = self.cloud.kids.extract_if(|name, _| name.contains('~'));
            kids.collect()
        };
        for (folder, branch) in folders {
            let team = |s: &str| {
                s.len() == 10
                    && s.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            };
            let id = match folder.split_once('~') {
                Some((first, id)) if first == "iCloud" || team(first) => id,
                _ => &folder,
            };
            let id = id.replace('~', ".");
            let name = apple_app(&id).or_else(|| closest(&id, &seen));
            let name = name.unwrap_or(&id).to_owned();
            self.cloud.insert(name, branch);
        }
    }

    fn name_folders(&mut self) {
        let programs = self.seen();
        let programs: Vec<_> = programs.iter().map(String::as_str).collect();
        for (uuid, branch) in std::mem::take(&mut self.folders) {
            let known = self.known.get(&uuid.to_uppercase()).cloned();
            let name = known.or_else(|| self.programs.get(&uuid).cloned());
            let name = name.or_else(|| {
                let votes = self.hints.get(&uuid)?;
                // Between equals, the first one found.
                let best = votes.iter().rev().max_by_key(|v| v.1)?;
                let id = best.0.strip_prefix("group.").unwrap_or(&best.0);
                let name = match apple_app(id) {
                    Some(name) => name,
                    None if id.starts_with("com.apple.") => id,
                    None => closest(id, &programs).unwrap_or(id),
                };
                Some(name.to_owned())
            });
            let name = name.unwrap_or_else(|| {
                let start: String = uuid.chars().take(8).collect();
                format!("{UNKNOWN} ({start})")
            });
            self.apps.size += branch.size;
            self.apps.files += branch.files;
            self.apps.modified = self.apps.modified.max(branch.modified);
            self.apps.insert(name, branch);
        }
    }

    /// A Live Photo is a photo plus a short video with the same name: not a video that the person recorded.
    fn split_live_photos(&mut self) {
        let base = |n: &str| n.rsplit_once('.').map_or(n, |x| x.0).to_owned();
        let Some(photos) = self.photos.kids.get("Photos") else {
            return;
        };
        let photos: hashbrown::HashSet<_> = photos.kids.keys().map(|n| base(n)).collect();
        let Some(videos) = self.photos.kids.get_mut("Videos") else {
            return;
        };
        let mut live = Branch {
            at: videos.at.clone(),
            ..Default::default()
        };
        let found = videos
            .kids
            .extract_if(|n, _| extension(n) == "mov" && photos.contains(&base(n)));
        for (name, kid) in found {
            live.size += kid.size;
            live.files += kid.files;
            live.modified = live.modified.max(kid.modified);
            live.kids.insert(name, kid);
        }
        videos.size -= live.size;
        videos.files -= live.files;
        let left = videos.kids.values().map(|k| k.modified);
        videos.modified = left.max().unwrap_or(0).max(videos.small_modified);
        if live.size > 0 {
            self.photos.kids.insert(LIVE.into(), live);
        }
    }

    /// `rest` is the name for the part of `used` that no file explains.
    pub fn finish(mut self, about: Details, used: u64, rest: &str, source: Source) -> Phone {
        for copy in std::mem::take(&mut self.copies) {
            match self.originals.get_mut(&copy.exact) {
                Some(n) if *n > 0 => *n -= 1,
                _ => self.put(&copy.path, copy.file),
            }
        }
        self.name_cloud();
        self.name_folders();
        self.split_live_photos();

        let mut groups = vec![
            ("Photos and videos", Kind::Photos, self.photos),
            ("Apps", Kind::Apps, self.apps),
            ("System Data", Kind::System, self.system),
            ("iOS", Kind::Ios, self.ios),
            ("iCloud Drive", Kind::Cloud, self.cloud),
            ("Other files", Kind::Other, self.other),
        ];
        let seen: u64 = groups.iter().map(|g| g.2.size).sum();
        let missing = used.saturating_sub(seen);
        if missing > (used / 200).max(50_000_000) {
            let mut branch = Branch::default();
            branch.add(
                &[],
                File {
                    size: missing,
                    modified: 0,
                },
                Real::default(),
            );
            groups.push((rest, Kind::Rest, branch));
        }
        let mut tree = Tree::new(groups, &self.colors);
        tree.theirs = self.theirs;
        let about_text = [
            about.model.clone(),
            match about.ios.as_str() {
                "" => String::new(),
                ios => format!("iOS {ios}"),
            },
        ];
        let about_text: Vec<_> = about_text.into_iter().filter(|x| !x.is_empty()).collect();
        Phone {
            name: match about.name.as_str() {
                "" => "iPhone".into(),
                name => name.into(),
            },
            about: about_text.join(" · "),
            total: about.total,
            used: used.max(seen),
            source,
            tree,
            installed: None,
        }
    }
}

/// The scan over the cable.
pub fn from_cable(about: Details, files: &[Media], apps: &[AppSize], colors: Colors) -> Phone {
    let mut s = Sorter {
        colors,
        ..Default::default()
    };
    for f in files {
        s.media(f);
    }
    for a in apps {
        s.app(a);
    }
    s.ios(about.system);
    let used = about.total.saturating_sub(about.free);
    // Its chats are not in the size of the app, and they can be most of what is left.
    let chats = apps.iter().any(|a| a.name.starts_with("WhatsApp"));
    let rest = match about.system {
        0 => "iOS and System Data",
        _ if chats => "WhatsApp, iCloud Drive and system",
        _ => "System Data and others",
    };
    s.finish(about, used, rest, Source::Cable)
}

fn named<'a>(first: &'a str, rest: &[&'a str]) -> Vec<&'a str> {
    let mut parts = vec![first];
    parts.extend(rest);
    parts
}

fn with_name<'a>(parts: &[&'a str]) -> Vec<&'a str> {
    let mut parts = parts.to_vec();
    if let Some(first) = parts.first_mut() {
        *first = match *first {
            "PhotoData" => "Thumbnails and Photos data",
            "iTunes_Control" => "Music",
            "Recordings" => "Voice memos",
            "MobileAsset" | "MobileAssets" => "Siri, voices, languages and models (MobileAsset)",
            other => other,
        };
    }
    parts
}

/// How the program calls an app.
pub fn shown_name<'a>(id: &str, name: &'a str) -> &'a str {
    apple_app(id).unwrap_or(name)
}

const APPLE: [(&str, &str); 9] = [
    ("com.apple.MobileSMS", "Messages"),
    ("com.apple.mobileslideshow", "Photos (app)"),
    ("com.apple.mobilemail", "Mail"),
    ("com.apple.mobilesafari", "Safari"),
    ("com.apple.mobilenotes", "Notes"),
    ("com.apple.Maps", "Maps"),
    ("com.apple.podcasts", "Podcasts"),
    ("com.apple.Music", "Music"),
    ("com.apple.DocumentsApp", "Files"),
];

fn apple_app(id: &str) -> Option<&'static str> {
    APPLE.iter().find(|app| app.0 == id).map(|app| app.1)
}

/// If the program gives this name to an app. Any other name is the one that the phone gives.
pub fn is_ours(name: &str) -> bool {
    APPLE.iter().any(|app| app.1 == name) || name.starts_with(UNKNOWN) || name == STUCK
}

/// The name of the installed app that looks the most like an identifier.
fn closest<'a>(id: &str, names: &[&'a str]) -> Option<&'a str> {
    const GENERIC: [&str; 13] = [
        "com", "net", "org", "app", "apps", "ios", "iphone", "mobile", "group", "shared", "apple",
        "inc", "client",
    ];
    let plain = |s: &str| -> String {
        let letters = s.nfd().flat_map(char::to_lowercase);
        letters.filter(char::is_ascii_alphanumeric).collect()
    };
    let parts: Vec<_> = id
        .split('.')
        .map(plain)
        .filter(|x| x.len() > 2 && !GENERIC.contains(&x.as_str()))
        .collect();
    let (mut best, mut score) = (None, 0);
    for &name in names {
        let n = plain(name);
        if n.len() < 3 {
            continue;
        }
        for p in &parts {
            let long = p.len() > 3 && n.len() > 3;
            let value = if *p == n {
                1000
            } else if long && (p.contains(&n) || n.contains(p)) {
                p.len().min(n.len())
            } else {
                0
            };
            if value > score {
                (best, score) = (Some(name), value);
            }
        }
    }
    best
}

fn extension(name: &str) -> String {
    let end = name.rsplit_once('.').map_or("", |x| x.1);
    end.to_ascii_lowercase()
}

pub fn is_photo(name: &str) -> bool {
    let photo = [
        "heic", "heif", "jpg", "jpeg", "png", "gif", "webp", "bmp", "dng", "avif",
    ];
    photo.contains(&extension(name).as_str())
}

pub fn is_video(name: &str) -> bool {
    let video = ["mov", "mp4", "m4v", "3gp", "avi", "mkv", "webm"];
    video.contains(&extension(name).as_str())
}

pub fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// At least three parts between dots, like com.company.app.
fn is_id(s: &str) -> bool {
    let word = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    s.split('.').count() > 2 && s.split('.').all(word)
}

fn cut<'a>(s: &'a str, end: &str) -> Option<&'a str> {
    s.split_once(end).map(|x| x.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ROOT, find};

    const G: u64 = 1_000_000_000;

    fn media(path: &str, size: u64, exact: u64) -> Media {
        Media {
            path: path.into(),
            size,
            exact,
            modified: 0,
        }
    }

    fn app(id: &str, name: &str, app: u64, data: u64) -> AppSize {
        AppSize {
            id: id.into(),
            name: name.into(),
            app,
            data,
            app_path: format!("/private/var/containers/Bundle/Application/{id}/{name}.app"),
            data_path: String::new(),
        }
    }

    #[test]
    fn the_blocks_of_the_cable_add_up_to_the_used_space() {
        let about = Details {
            total: 10 * G,
            free: 4 * G,
            ..Default::default()
        };
        let files = [
            media("/DCIM/100APPLE/A.MOV", G, G),
            media("/Books/b.pdf", G / 10, G / 10),
        ];
        let apps = [app("x.y", "Game", G, G / 2), app("z", "Nothing", 0, 0)];
        let r = from_cable(about, &files, &apps, Colors::new());
        assert_eq!(r.tree[0].size, 6 * G);
        let rest = find(&r.tree, &["iOS and System Data"]).unwrap();
        assert_eq!(rest.size, 6 * G - 26 * G / 10);
        assert_eq!(find(&r.tree, &["Apps", "Game", "App"]).unwrap().size, G);
        assert!(find(&r.tree, &["Apps", "Nothing"]).is_none());
    }

    #[test]
    fn copies_for_icloud_are_not_counted_twice_and_ios_goes_apart() {
        let about = Details {
            total: 100 * G,
            free: 20 * G,
            system: 8 * G,
            ..Default::default()
        };
        let copy = |n: &str| format!("/PhotoData/CPL/storage/filecache/{n}");
        let files = [
            media("/DCIM/100APPLE/A.MOV", 8 * G, 7_999_999_999),
            media("/DCIM/100APPLE/B.HEIC", G, 999),
            media(&copy("x/1.mov"), 8 * G, 7_999_999_999),
            media(&copy("x/2.mov"), 8 * G, 7_999_999_999),
            media(&copy("y/3.heic"), G, 998),
        ];
        let r = from_cable(about, &files, &[], Colors::new());
        // One copy per original is left out, and only with the exact size.
        assert_eq!(find(&r.tree, &["Photos and videos"]).unwrap().size, 18 * G);
        assert_eq!(find(&r.tree, &["iOS"]).unwrap().size, 8 * G);
        let rest = find(&r.tree, &["System Data and others"]).unwrap();
        assert_eq!(rest.size, (80 - 18 - 8) * G);
    }

    #[test]
    fn icloud_drive_goes_apart_with_the_names_of_the_apps() {
        let mut s = Sorter::default();
        let uuid = "BBBBBBBB-1111-2222-3333-444444444444";
        let program = format!("/private/var/containers/Bundle/Application/{uuid}/Notability.app/x");
        s.file(&program, G, G, 0);
        let drive = "/private/var/mobile/Library/Mobile Documents";
        for (path, size) in [
            ("com~apple~CloudDocs/Work/plan.pdf", 2 * G),
            ("com~apple~CloudDocs/only-in-icloud.mov", 0),
            ("iCloud~com~gingerlabs~Notability/a.note", G),
            ("57T9237FN3~net~example~Unknown/copy.db", G),
        ] {
            s.file(&format!("{drive}/{path}"), size, 9, 0);
        }
        s.file("/private/var/mobile/Library/Health/db", G, G, 0);
        let r = s.finish(Details::default(), 0, "No detail", Source::Report);
        let size = |path: &[&str]| find(&r.tree, path).map(|n| n.size);
        assert_eq!(size(&["iCloud Drive"]), Some(4 * G));
        assert_eq!(size(&["iCloud Drive", "Work", "plan.pdf"]), Some(2 * G));
        assert_eq!(size(&["iCloud Drive", "only-in-icloud.mov"]), None);
        assert_eq!(size(&["iCloud Drive", "Notability"]), Some(G));
        assert_eq!(size(&["iCloud Drive", "net.example.Unknown"]), Some(G));
        assert_eq!(size(&["System Data"]), Some(G));
    }

    #[test]
    fn an_app_and_all_inside_share_the_colour_of_its_icon() {
        use crate::colors::Tint;
        let green = [37, 211, 102];
        let apps = [app("x", "Green", G, 2 * G), app("y", "Other", G, 0)];
        let files = [media("/DCIM/100APPLE/A.MOV", G, G)];
        let colors = Colors::from([("Green".into(), green)]);
        let about = Details {
            total: 9 * G,
            ..Default::default()
        };
        let t = from_cable(about, &files, &apps, colors).tree;
        let child = |id, name: &str| {
            let found = t[id].children.iter().find(|&&c| t[c].name == name);
            *found.unwrap()
        };
        let all = child(ROOT, "Apps");
        let inside = child(child(all, "Green"), "App");
        assert_eq!(t.tint(all), None);
        assert_eq!(t.tint(inside), Some(Tint::new(green)));
        assert_eq!(t.tint(child(all, "Other")), Some(Tint::of_name("Other")));
        assert_eq!(t.tint(child(ROOT, "Photos and videos")), None);
    }

    #[test]
    fn every_file_is_where_the_iphone_has_it() {
        let uuid = |n: u32| format!("{n:08}-1111-2222-3333-444444444444");
        let bundle = "/private/var/containers/Bundle/Application";
        let data = "/private/var/mobile/Containers/Data/Application";
        let shared = "/private/var/mobile/Containers/Shared/AppGroup";
        let library = "/private/var/mobile/Library";
        let stuck = "com.apple.cache_delete";
        let paths = [
            "/System/Library/a.dylib".to_owned(),
            "/private/var/mobile/Media/DCIM/100APPLE/IMG_1.HEIC".into(),
            "/private/var/mobile/Media/DCIM/100APPLE/IMG_1.MOV".into(),
            "/private/var/mobile/Media/DCIM/100APPLE/IMG_2.MOV".into(),
            "/private/var/mobile/Media/PhotoData/Thumbnails/1.ithmb".into(),
            "/private/var/mobile/Media/Recordings/a.m4a".into(),
            "/private/var/MobileAsset/AssetsV2/voices.asset".into(),
            format!("{bundle}/{}/Chat.app/Chat", uuid(1)),
            format!("{data}/{}/Library/x.db", uuid(2)),
            // Two folders of the same app, with things that have the same name.
            format!("{shared}/{}/Library/x.db", uuid(3)),
            format!("{shared}/{}/Library/only-3.db", uuid(3)),
            format!("{shared}/{}/Library/x.db", uuid(4)),
            format!("{shared}/{}/Media/only-4.db", uuid(4)),
            format!("{library}/SMS/Attachments/a.mov"),
            format!("{library}/Mail/b.emlx"),
            format!("{library}/Mobile Documents/com~apple~CloudDocs/Work/c.key"),
            format!("{library}/Mobile Documents/iCloud~com~example~Chat/d.zip"),
            format!("{library}/Caches/{stuck}/x.discardedCaches/0/com.a.b/e.bin"),
            format!("{library}/Caches/{stuck}/x.discardedCaches/1/com.a.b/e.bin"),
            format!("{library}/Caches/{stuck}/y.discardedCaches/1/com.a.b/e.bin"),
            format!("{library}/Caches/{stuck}/y.discardedCaches/1/com.a.b/f/g.bin"),
        ];
        let mut s = Sorter {
            known: (1..5).map(|n| (uuid(n), "Chat".to_owned())).collect(),
            ..Default::default()
        };
        paths.iter().for_each(|p| s.file(p, G, G, 0));
        let t = s.finish(Details::default(), 0, "", Source::Report).tree;

        let id = |names: &[&str]| {
            names.iter().fold(ROOT, |at, name| {
                let mut kids = t[at].children.iter();
                *kids.find(|&&c| t[c].name == *name).unwrap()
            })
        };
        let (mut found, mut pending) = (vec![], vec![ROOT]);
        while let Some(id) = pending.pop() {
            pending.extend(&t[id].children);
            if t[id].children.is_empty() {
                let places = t.places(id);
                assert_eq!(places.len() as u32, t[id].files, "{places:?}");
                found.extend(places);
            }
        }
        found.sort();
        let mut paths = paths.to_vec();
        paths.sort();
        assert_eq!(found, paths);

        let places = |names: &[&str]| t.places(id(names));
        assert!(places(&["Apps"]).is_empty());
        let camera = "/private/var/mobile/Media/DCIM";
        assert_eq!(places(&["Photos and videos", "Videos"]), [camera]);
        // The app, in all of its folders.
        assert_eq!(places(&["Apps", "Chat"]).len(), 4);
        let mut both = places(&["Apps", "Chat", "Shared data"]);
        both.sort();
        assert_eq!(both, [3, 4].map(|n| format!("{shared}/{}", uuid(n))));
    }

    #[test]
    fn a_uuid_in_a_system_path_is_not_taken_for_an_app() {
        let mut s = Sorter::default();
        let uuid = "AAAAAAAA-1111-2222-3333-444444444444";
        let path = format!("/private/var/containers/Data/System/{uuid}/x");
        let place = s.classify(&path).place;
        assert!(matches!(place, Place::Group(Kind::System)));
        let place = s.classify("/var/mobile/Media/DCIM/100APPLE/a.heic").place;
        assert!(matches!(place, Place::Group(Kind::Photos)));
    }
}
