//! What takes up the space of an Android phone, from the files that it shows. It does not show the apps, their
//! private data nor the system: that is one block, with what is left of the used space.
#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]

use std::collections::HashSet;

use crate::{
    branch::{Branch, File, Real, up_to},
    camera::{Ask, TOP},
    colors::Colors,
    mtp::Files,
    sort::is_video,
    tree::{Kind, Phone, Source, Tree},
};

pub const HIDDEN: &str = "Apps and system";
pub const APPS: &str = "Files of apps";
pub const NOT_NOW: &str = "it does not show its files now. Choose \"File transfer\" on it";

/// The folder of an app, its name, and the main colour of its icon.
const KNOWN: [(&str, &str, [u8; 3]); 44] = [
    ("com.whatsapp", "WhatsApp", [37, 211, 102]),
    ("com.whatsapp.w4b", "WhatsApp Business", [0, 168, 132]),
    ("org.telegram.messenger", "Telegram", [42, 171, 238]),
    ("org.thoughtcrime.securesms", "Signal", [58, 118, 240]),
    ("com.facebook.orca", "Messenger", [168, 66, 250]),
    ("com.facebook.katana", "Facebook", [24, 119, 242]),
    ("com.instagram.android", "Instagram", [225, 48, 108]),
    ("com.zhiliaoapp.musically", "TikTok", [254, 44, 85]),
    ("com.snapchat.android", "Snapchat", [255, 252, 0]),
    ("com.twitter.android", "X", [20, 23, 26]),
    ("com.discord", "Discord", [88, 101, 242]),
    ("com.reddit.frontpage", "Reddit", [255, 69, 0]),
    ("com.pinterest", "Pinterest", [230, 0, 35]),
    ("com.viber.voip", "Viber", [115, 96, 242]),
    ("jp.naver.line.android", "LINE", [6, 199, 85]),
    ("com.spotify.music", "Spotify", [30, 215, 96]),
    ("com.google.android.youtube", "YouTube", [255, 0, 0]),
    (
        "com.google.android.apps.youtube.music",
        "YouTube Music",
        [225, 0, 40],
    ),
    ("com.netflix.mediaclient", "Netflix", [229, 9, 20]),
    (
        "com.amazon.avod.thirdpartyclient",
        "Prime Video",
        [0, 168, 225],
    ),
    ("com.disney.disneyplus", "Disney+", [17, 60, 207]),
    ("tv.twitch.android.app", "Twitch", [145, 70, 255]),
    ("org.videolan.vlc", "VLC", [255, 136, 0]),
    ("com.google.android.apps.maps", "Google Maps", [52, 168, 83]),
    (
        "com.google.android.apps.photos",
        "Google Photos",
        [251, 188, 4],
    ),
    (
        "com.google.android.apps.docs",
        "Google Drive",
        [31, 164, 99],
    ),
    (
        "com.google.android.gms",
        "Google Play services",
        [66, 133, 244],
    ),
    ("com.android.chrome", "Chrome", [66, 133, 244]),
    ("org.mozilla.firefox", "Firefox", [255, 113, 57]),
    ("com.waze", "Waze", [51, 204, 255]),
    ("com.dropbox.android", "Dropbox", [0, 97, 255]),
    ("com.duolingo", "Duolingo", [88, 204, 2]),
    ("com.miHoYo.GenshinImpact", "Genshin Impact", [94, 130, 190]),
    ("com.roblox.client", "Roblox", [0, 162, 255]),
    ("com.mojang.minecraftpe", "Minecraft", [92, 158, 57]),
    (
        "com.activision.callofduty.shooter",
        "Call of Duty: Mobile",
        [240, 180, 20],
    ),
    ("com.dts.freefireth", "Free Fire", [255, 120, 0]),
    ("com.tencent.ig", "PUBG Mobile", [242, 169, 0]),
    ("com.epicgames.fortnite", "Fortnite", [80, 60, 180]),
    ("com.supercell.clashroyale", "Clash Royale", [30, 110, 220]),
    (
        "com.supercell.clashofclans",
        "Clash of Clans",
        [240, 170, 30],
    ),
    ("com.supercell.brawlstars", "Brawl Stars", [255, 200, 0]),
    ("com.nianticlabs.pokemongo", "Pokémon GO", [60, 130, 200]),
    ("com.king.candycrushsaga", "Candy Crush Saga", [240, 90, 40]),
];

/// Before Android 11, some apps had a folder of their own at the top.
const OLD: [&str; 3] = ["WhatsApp", "WhatsApp Business", "Telegram"];

fn app_name(folder: &str) -> &str {
    let known = KNOWN.iter().find(|(id, ..)| *id == folder);
    known.map_or(folder, |(_, name, _)| name)
}

#[derive(Default)]
struct Sorter {
    photos: Branch,
    apps: Branch,
    other: Branch,
}

impl Sorter {
    /// The first name of `path` is the one of the storage.
    fn put(&mut self, path: &str, file: File) {
        let names: Vec<_> = path.split('/').skip(1).collect();
        let (group, first, rest) = match names[..] {
            ["Android", place, app, _, ..] if app.contains('.') => {
                let part = match place {
                    "media" => "Media",
                    "data" => "Data",
                    "obb" => "Game files",
                    other => other,
                };
                (&mut self.apps, vec![app_name(app), part], 3)
            }
            [app, _, ..] if OLD.contains(&app) => (&mut self.apps, vec![app, "Own folder"], 1),
            ["DCIM" | "Pictures" | "Movies", ".thumbnails", _, ..] => {
                (&mut self.photos, vec!["Thumbnails"], 2)
            }
            ["DCIM" | "Pictures" | "Movies", _, ..] if is_video(path) => {
                (&mut self.photos, vec!["Videos"], 1)
            }
            ["DCIM" | "Pictures", _, ..] => (&mut self.photos, vec!["Photos"], 1),
            _ => (&mut self.other, vec![], 0),
        };
        // Where the last of our names is, or the first one of the path when there are no names of ours.
        let (ours, at) = match first.len() {
            // An app is not only one folder, but each of its parts is.
            2 => (1, names[rest - 1]),
            _ => (first.len(), names[rest]),
        };
        let real = Real {
            path,
            ours,
            at: up_to(path, at),
        };
        let parts = [&first, &names[rest..]].concat();
        group.add(&parts, file, real);
    }
}

/// Reads all the files that the phone shows. Tells how many there are so far, and how much they take, until it hears
/// that nobody wants them.
pub fn scan<A: Ask>(
    files: &mut Files<A>,
    mut told: impl FnMut(u64, u64) -> bool,
) -> Result<Phone, String> {
    files.forget();
    let stores = files.stores()?;
    if stores.is_empty() {
        return Err(NOT_NOW.into());
    }
    let mut sorter = Sorter::default();
    let (mut many, mut bytes, mut go_on) = (0, 0, true);
    for store in &stores {
        let mut pending = vec![(TOP, store.name.clone())];
        // A phone that is confused could say that a folder is inside of itself.
        let mut seen = HashSet::new();
        while let Some((folder, path)) = pending.pop() {
            files.inside(store.id, folder, |thing| {
                let path = format!("{path}/{}", thing.name);
                if thing.folder {
                    if seen.insert(thing.handle) {
                        pending.push((thing.handle, path));
                    }
                    return;
                }
                let (size, modified) = (thing.size, thing.modified);
                many += 1;
                bytes += size;
                if size > 0 {
                    sorter.put(&path, File { size, modified });
                }
                go_on &= told(many, bytes);
            })?;
            if !go_on {
                return Err("nobody waits for it any more".into());
            }
        }
    }

    let mut groups = vec![
        ("Photos and videos", Kind::Photos, sorter.photos),
        (APPS, Kind::Apps, sorter.apps),
        ("Other files", Kind::Other, sorter.other),
    ];
    let total: u64 = stores.iter().map(|s| s.total).sum();
    let used: u64 = stores.iter().map(|s| s.total - s.free).sum();
    let seen: u64 = groups.iter().map(|g| g.2.size).sum();
    let hidden = used.saturating_sub(seen);
    if hidden > (used / 200).max(50_000_000) {
        let mut branch = Branch::default();
        let file = File {
            size: hidden,
            modified: 0,
        };
        branch.add(&[], file, Real::default());
        groups.push((HIDDEN, Kind::Rest, branch));
    }
    let colors = KNOWN
        .iter()
        .map(|(_, name, color)| ((*name).into(), *color));
    let colors: Colors = colors.collect();
    let (maker, model) = (files.about.maker.trim(), files.about.model.trim());
    // Some say who made it in the model too.
    let about = if model.to_lowercase().starts_with(&maker.to_lowercase()) {
        model.to_owned()
    } else {
        format!("{maker} {model}")
    };
    let name = files.name()?;
    let title = |name: String| match name.trim() {
        "" => "Android phone".into(),
        _ => name,
    };
    Ok(Phone {
        about: match &name {
            // It would say the same twice.
            name if name.is_empty() || *name == about => "Android".into(),
            _ => format!("{about} · Android"),
        },
        name: title(if name.is_empty() { about } else { name }),
        total,
        used: used.max(seen),
        source: Source::Android,
        notices: vec![],
        tree: Tree::new(groups, &colors),
        installed: None,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        mtp::made_up::{self, HIDDEN as UNSEEN, TOTAL, Way},
        pictures::Wanted,
        tree::{Id, ROOT},
    };

    const M: u64 = 1_000_000;

    /// A phone like many others.
    pub fn typical() -> made_up::Phone {
        let chats = "Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Video";
        let mut files: Vec<(String, u64)> = vec![
            ("DCIM/Camera/trip.mp4".into(), 5_200 * M),
            ("DCIM/Screenshots/chat.png".into(), 2 * M),
            ("Pictures/Screenshots/map.png".into(), 3 * M),
            ("Pictures/poster.jpg".into(), 9 * M),
            ("Movies/film.mkv".into(), 1_900 * M),
            ("Movies/film.srt".into(), M),
            (format!("{chats}/party.mp4"), 700 * M),
            ("WhatsApp/Databases/old.crypt14".into(), 300 * M),
            (
                "Android/data/com.spotify.music/files/song.bin".into(),
                2_400 * M,
            ),
            (
                "Android/obb/com.miHoYo.GenshinImpact/main.obb".into(),
                4_000 * M,
            ),
            (
                "Android/data/com.example.notes/files/notes.db".into(),
                40 * M,
            ),
            ("Download/book.pdf".into(), 60 * M),
            ("Music/album/song.mp3".into(), 8 * M),
            ("loose.zip".into(), 90 * M),
            ("empty.txt".into(), 0),
        ];
        files.extend((0..60).map(|i| (format!("DCIM/Camera/IMG_{i}.jpg"), (4 + i % 5) * M)));
        let files: Vec<_> = files.iter().map(|(p, s)| (p.as_str(), *s)).collect();
        made_up::Phone::new(&files).with_card(&[
            ("DCIM/Camera/IMG_0.jpg", 5 * M),
            ("Music/album/other.mp3", 7 * M),
        ])
    }

    pub fn scanned(phone: &made_up::Phone) -> Phone {
        scan(&mut Files::new(phone.clone()).unwrap(), |_, _| true).unwrap()
    }

    pub fn find(phone: &Phone, names: &[&str]) -> Id {
        names.iter().fold(ROOT, |at, name| {
            let mut kids = phone.tree[at].children.iter();
            *kids
                .find(|&&kid| phone.tree[kid].name == *name)
                .unwrap_or_else(|| panic!("{name} is not in {}", phone.tree[at].name))
        })
    }

    #[test]
    fn the_blocks_add_up_to_the_used_space() {
        for way in [Way::Good, Way::Unknown] {
            let phone = typical();
            phone.change(|p| p.way = way);
            let mut last = (0, 0);
            let told = |many, bytes| {
                last = (many, bytes);
                true
            };
            let scanned = scan(&mut Files::new(phone).unwrap(), told).unwrap();
            assert_eq!(last.0, 77);
            assert_eq!(scanned.name, "Ana's phone");
            assert_eq!(scanned.about, "Google Pixel 8 · Android");
            assert_eq!(scanned.total, 2 * TOTAL);
            assert_eq!(scanned.used, last.1 + UNSEEN);
            assert_eq!(scanned.tree[ROOT].size, scanned.used);
            let hidden = find(&scanned, &[HIDDEN]);
            assert_eq!(scanned.tree[hidden].size, UNSEEN);
            assert_eq!(scanned.tree[hidden].kind, Kind::Rest);
        }
    }

    #[test]
    fn each_thing_is_where_it_belongs_and_says_where_it_is() {
        let phone = scanned(&typical());
        let inside = "Internal shared storage";
        for (names, places) in [
            (
                &["Photos and videos", "Videos", "Camera", "trip.mp4"][..],
                &["*/DCIM/Camera/trip.mp4"][..],
            ),
            (
                &["Photos and videos", "Videos", "film.mkv"],
                &["*/Movies/film.mkv"],
            ),
            (
                &["Photos and videos", "Photos", "poster.jpg"],
                &["*/Pictures/poster.jpg"],
            ),
            // Two folders with the same name are shown as one.
            (
                &["Photos and videos", "Photos", "Screenshots"],
                &["*/DCIM/Screenshots", "*/Pictures/Screenshots"],
            ),
            (
                &["Photos and videos", "Photos", "Camera", "IMG_0.jpg"],
                &["*/DCIM/Camera/IMG_0.jpg", "SD card/DCIM/Camera/IMG_0.jpg"],
            ),
            (
                &[APPS, "WhatsApp", "Media", "WhatsApp", "Media"],
                &["*/Android/media/com.whatsapp/WhatsApp/Media"],
            ),
            (
                &[APPS, "WhatsApp", "Own folder", "Databases"],
                &["*/WhatsApp/Databases"],
            ),
            (
                &[APPS, "WhatsApp"],
                &["*/Android/media/com.whatsapp", "*/WhatsApp"],
            ),
            (
                &[APPS, "Genshin Impact", "Game files", "main.obb"],
                &["*/Android/obb/com.miHoYo.GenshinImpact/main.obb"],
            ),
            (
                &[APPS, "com.example.notes", "Data"],
                &["*/Android/data/com.example.notes"],
            ),
            (
                &["Other files", "Movies", "film.srt"],
                &["*/Movies/film.srt"],
            ),
            (
                &["Other files", "Music", "album"],
                &["*/Music/album", "SD card/Music/album"],
            ),
            (&["Other files", "loose.zip"], &["*/loose.zip"]),
            (&["Other files"], &[]),
        ] {
            let mut found = phone.tree.places(find(&phone, names));
            found.sort();
            let places: Vec<_> = places.iter().map(|p| p.replace('*', inside)).collect();
            assert_eq!(found, places, "{names:?}");
        }
    }

    #[test]
    fn each_app_has_its_name_and_its_colour() {
        let phone = scanned(&typical());
        let tint = |names: &[&str]| phone.tree.tint(find(&phone, names));
        let green = crate::colors::Tint::new([37, 211, 102]);
        assert_eq!(tint(&[APPS, "WhatsApp"]), Some(green));
        assert_eq!(tint(&[APPS, "WhatsApp", "Own folder"]), Some(green));
        assert!(tint(&[APPS, "com.example.notes"]).is_some());
        let folders: HashSet<_> = KNOWN.iter().map(|k| k.0).collect();
        let names: HashSet<_> = KNOWN.iter().map(|k| k.1).collect();
        assert_eq!((folders.len(), names.len()), (KNOWN.len(), KNOWN.len()));
        // The old folders are of apps that have a colour.
        assert!(OLD.iter().all(|name| names.contains(name)));
    }

    #[test]
    fn only_photos_and_videos_have_a_picture() {
        let phone = scanned(&typical());
        let wanted = |names: &[&str]| Wanted::new(&phone.tree, find(&phone, names));
        let photo = wanted(&["Photos and videos", "Photos", "poster.jpg"]).unwrap();
        assert_eq!(photo.path, "Internal shared storage/Pictures/poster.jpg");
        assert_eq!(photo.size, 9 * M);
        for none in [
            &["Photos and videos", "Photos", "Screenshots"][..],
            &["Other files", "loose.zip"],
            &[HIDDEN],
        ] {
            assert_eq!(wanted(none), None);
        }
    }

    #[test]
    fn halfway_there_is_no_map() {
        for way in [Way::Good, Way::Unknown] {
            let phone = typical();
            phone.change(|p| p.way = way);
            scanned(&phone);
            let all = phone.asked();
            for left in [2, 5, all / 2, all - 1] {
                let mut files = Files::new(phone.clone()).unwrap();
                phone.change(|p| p.left = Some(left.min(all - 2)));
                assert!(scan(&mut files, |_, _| true).is_err(), "{way:?} {left}");
                phone.change(|p| p.left = None);
            }
        }
        let phone = typical();
        phone.change(|p| p.locked = true);
        let mut files = Files::new(phone).unwrap();
        assert_eq!(scan(&mut files, |_, _| true).err().unwrap(), NOT_NOW);
    }
}
