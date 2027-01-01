//! The camera mode of the iPhone (PTP), where iOS lets a computer delete a photo and keeps the Photos app in
//! order. Everything here is about one photo: finding it without a doubt, and asking for it to be deleted. How
//! to speak with the iPhone is of each system.
#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::{Local, NaiveDateTime, TimeZone};

use crate::{sort::is_video, words::say};

pub const SHORT: Duration = Duration::from_secs(10);
/// Deleting a big video, or asking for all that there is.
pub const LONG: Duration = Duration::from_secs(60);
/// The iPhone takes a moment to show its photos after opening a session.
const READY_WAIT: Duration = Duration::from_secs(20);
/// In seconds: each one rounds the dates in its own way.
const SAME_MOMENT: i64 = 2;

pub const WHO: u16 = 0x1001;
pub const STORES: u16 = 0x1004;
pub const LIST: u16 = 0x1007;
pub const ABOUT: u16 = 0x1008;
pub const DELETE: u16 = 0x100b;

pub const OK: u16 = 0x2001;
pub const FOLDER: u16 = 0x3001;
/// Instead of a folder, what is outside of all of them.
pub const TOP: u32 = u32::MAX;

/// Asks something to the phone, by its number and with what it is about. What comes back is its answer, and the
/// data that came with it.
pub trait Ask {
    fn ask(&mut self, what: u16, about: &[u32], wait: Duration) -> Result<(u16, Vec<u8>), String>;
}

/// Which iPhone it has to be. The cable knows it by the first one, and the camera mode by the other: the serial
/// number that it has in its settings.
#[derive(Clone, Debug)]
pub struct Who {
    #[cfg_attr(windows, allow(dead_code))]
    pub udid: String,
    pub serial: String,
}

/// What is known of a photo or a video, to find it here. The camera mode shows a HEIC as a JPG, some with
/// another name, and it has the moment when it was taken, that can be long before its file was saved.
#[derive(Clone, Debug)]
pub struct Sought {
    pub path: String,
    pub size: u64,
    /// When it was taken, if the file says it, and when the file was saved.
    pub moments: Vec<i64>,
}

/// The dates that are written inside of a photo, like 2026:12:31 14:02:55, from its first part.
pub fn taken(head: &[u8]) -> Vec<i64> {
    let shape = |date: &[u8]| {
        date.iter().enumerate().all(|(i, c)| match i {
            4 | 7 | 13 | 16 => *c == b':',
            10 => *c == b' ',
            _ => c.is_ascii_digit(),
        })
    };
    let dates = head.windows(19).filter(|w| shape(w));
    let mut dates: Vec<_> = dates
        .filter_map(|w| moment(std::str::from_utf8(w).ok()?, "%Y:%m:%d %H:%M:%S"))
        .collect();
    dates.dedup();
    dates
}

/// Something that the camera mode shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    handle: u32,
    pub format: u16,
    pub size: u64,
    pub name: String,
    /// When it was taken and when it was changed, in seconds.
    pub dates: [Option<i64>; 2],
}

impl Thing {
    pub fn read(handle: u32, data: &[u8]) -> Option<Self> {
        let format = u16::from_le_bytes(data.get(4..6)?.try_into().ok()?);
        let size = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?).into();
        let mut rest = data.get(52..)?;
        Some(Self {
            handle,
            format,
            size,
            name: words(&mut rest)?,
            dates: [(); 2].map(|()| saved(&words(&mut rest)?)),
        })
    }
}

/// The next words: how many letters, and then the letters.
pub fn words(rest: &mut &[u8]) -> Option<String> {
    let (&long, after) = rest.split_first()?;
    let (bytes, after) = after.split_at_checked(usize::from(long) * 2)?;
    *rest = after;
    let (units, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let words = String::from_utf16_lossy(&units);
    Some(words.trim_end_matches('\0').to_owned())
}

/// Which iPhone it is, from what it says of itself.
fn serial(about: &[u8]) -> Option<String> {
    let mut rest = about.get(8..)?;
    words(&mut rest)?;
    rest = rest.get(2..)?;
    // What it can do, in lists of numbers: how many, and then the numbers.
    for _ in 0..5 {
        let many = u32::from_le_bytes(*rest.first_chunk()?) as usize;
        rest = rest.get(4 + many * 2..)?;
    }
    // Who made it, its model and its version.
    for _ in 0..3 {
        words(&mut rest)?;
    }
    words(&mut rest)
}

/// If what answers is that iPhone.
fn is_it(phone: &mut impl Ask, who: &Who) -> Result<bool, String> {
    let (answer, about) = phone.ask(WHO, &[], SHORT)?;
    let same = |serial: String| !serial.is_empty() && plain(&serial) == plain(&who.serial);
    Ok(answer == OK && serial(&about).is_some_and(same))
}

/// The same iPhone can be written with a hyphen, or without it.
fn plain(udid: &str) -> String {
    udid.trim_matches('\0').replace('-', "").to_lowercase()
}

/// The dates have the time of where the iPhone is, or was.
fn moment(date: &str, shape: &str) -> Option<i64> {
    let date = NaiveDateTime::parse_from_str(date, shape).ok()?;
    Some(Local.from_local_datetime(&date).earliest()?.timestamp())
}

/// How the camera mode writes a date: 20261231T140255, and sometimes more after that.
pub fn saved(date: &str) -> Option<i64> {
    moment(date.get(..15)?, "%Y%m%dT%H%M%S")
}

fn months(at: i64) -> Option<String> {
    let at = Local.timestamp_opt(at, 0).earliest()?;
    Some(at.format("%Y%m").to_string())
}

/// IMG_1.HEIC here can be IMG_1.JPG there: what counts is the name without its end.
fn stem(name: &str) -> &str {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// If it could be the same one, by its name or by its size.
fn alike(thing: &Thing, photo: &Sought) -> bool {
    let end = |name: &str| name.rsplit('.').next().unwrap_or("").to_ascii_uppercase();
    let (here, there) = (end(&thing.name), end(&photo.path));
    let same_size = here == there && thing.size == photo.size;
    is_video(&thing.name) == is_video(&photo.path)
        && (here == "AAE") == (there == "AAE")
        && (same_size || stem(&thing.name) == stem(&photo.path))
}

/// If it is the same one without a doubt: it is from the same moment too.
fn same(thing: &Thing, photo: &Sought) -> bool {
    let mut dates = thing.dates.iter().flatten();
    alike(thing, photo) && dates.any(|d| photo.moments.iter().any(|m| (d - m).abs() <= SAME_MOMENT))
}

/// What has been read of each thing, by its number: to ask for a whole month takes some seconds.
pub type Known = HashMap<u32, Thing>;

struct Camera<'a, A> {
    phone: A,
    known: &'a mut Known,
}

impl<A: Ask> Camera<'_, A> {
    fn ask(&mut self, what: u16, about: &[u32], wait: Duration) -> Result<(u16, Vec<u8>), String> {
        self.phone.ask(what, about, wait)
    }

    fn numbers(&mut self, what: u16, about: &[u32]) -> Result<Vec<u32>, String> {
        let (answer, data) = self.ask(what, about, LONG)?;
        if answer != OK {
            return Err(say("the iPhone answered {}", &[&format!("{answer:#x}")]));
        }
        // How many there are goes first.
        let (all, _) = data.get(4..).unwrap_or_default().as_chunks::<4>();
        Ok(all.iter().map(|c| u32::from_le_bytes(*c)).collect())
    }

    fn about(&mut self, handle: u32) -> Result<Option<Thing>, String> {
        let (answer, data) = self.ask(ABOUT, &[handle], SHORT)?;
        let thing = Thing::read(handle, &data).filter(|_| answer == OK);
        match &thing {
            Some(thing) => self.known.insert(handle, thing.clone()),
            None => self.known.remove(&handle),
        };
        Ok(thing)
    }

    /// The same, but it can be from before.
    fn remember(&mut self, handle: u32) -> Result<Option<Thing>, String> {
        match self.known.get(&handle) {
            Some(thing) => Ok(Some(thing.clone())),
            None => self.about(handle),
        }
    }

    fn stores(&mut self) -> Result<Vec<u32>, String> {
        let start = Instant::now();
        loop {
            let stores = self.numbers(STORES, &[])?;
            if !stores.is_empty() {
                return Ok(stores);
            }
            if start.elapsed() > READY_WAIT {
                return Err("it does not show its photos. Unlock it and try again".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// All that could be the photo, or the part of it that moves, from the months when it could be taken: to ask
    /// for everything takes a minute.
    fn look(&mut self, photo: &Sought) -> Result<Vec<Thing>, String> {
        let edges = |m: &i64| [m - SAME_MOMENT, m + SAME_MOMENT];
        let when = photo.moments.iter().flat_map(edges);
        let when: HashSet<String> = when.filter_map(months).collect();
        let could = |t: &Thing| alike(t, photo) || stem(&t.name) == stem(&photo.path);
        let mut found = vec![];
        for store in self.stores()? {
            for handle in self.numbers(LIST, &[store, 0, TOP])? {
                let Some(thing) = self.remember(handle)? else {
                    continue;
                };
                if thing.format != FOLDER {
                    found.extend(could(&thing).then_some(thing));
                    continue;
                }
                // They are called 202611_a, 202611_b.
                if !thing
                    .name
                    .get(..6)
                    .is_some_and(|month| when.contains(month))
                {
                    continue;
                }
                for handle in self.numbers(LIST, &[store, 0, handle])? {
                    found.extend(self.remember(handle)?.filter(could));
                }
            }
        }
        Ok(found)
    }

    /// The photo, and all that is like it. An error if it is not sure which one it is.
    fn find(&mut self, photo: &Sought) -> Result<(Thing, Vec<Thing>), String> {
        let found = self.look(photo)?;
        let sure: Vec<_> = found.iter().filter(|t| same(t, photo)).collect();
        let named = sure.iter().filter(|t| stem(&t.name) == stem(&photo.path));
        let named: Vec<_> = named.copied().collect();
        // A copy of a photo has its same size and moment, but not its name.
        let (([one], _) | ([], [one])) = (&named[..], &sure[..]) else {
            return Err(if found.is_empty() {
                "the iPhone does not show it to this computer. If it is new or you have just plugged the \
                 iPhone in, wait a moment and try again. It can also be hidden, or deleted already"
            } else {
                "it is not sure which one it is on the iPhone"
            }
            .into());
        };
        // What is known of it can be old, and between looking and deleting it could have changed.
        let one = (*one).clone();
        if self.about(one.handle)?.as_ref() != Some(&one) {
            self.known.clear();
            return Err("it has just changed on the iPhone. Try again".into());
        }
        Ok((one, found))
    }

    /// The reason, if it was not deleted.
    fn delete(&mut self, photo: &Sought) -> Result<(), String> {
        let (one, found) = self.find(photo)?;
        let answer = self.ask(DELETE, &[one.handle, 0], LONG)?.0;
        if answer != OK {
            return Err(say(
                "the iPhone does not allow it, {}. With iCloud Photos on, it may only be possible on the \
                 iPhone",
                &[&format!("{answer:#x}")],
            ));
        }
        // The part of a Live Photo that moves, if it did not go away with the photo.
        for other in found
            .iter()
            .filter(|t| !is_video(&photo.path) && is_video(&t.name))
        {
            let together = one.dates[0].is_some() && one.dates[0] == other.dates[0];
            if together && self.about(other.handle)?.as_ref() == Some(other) {
                self.ask(DELETE, &[other.handle, 0], LONG)?;
            }
        }
        Ok(())
    }
}

/// Everything but deleting it.
#[cfg(all(test, any(target_os = "linux", windows)))]
pub fn rehearse(who: &Who, photo: &Sought, known: &mut Known) -> Result<(), String> {
    let mut camera = Camera {
        phone: system::open(who)?,
        known,
    };
    camera.find(photo).map(|_| ())
}

#[cfg(target_os = "linux")]
#[path = "camera/linux.rs"]
pub mod system;
#[cfg(windows)]
#[path = "camera/windows.rs"]
pub mod system;

pub const AVAILABLE: bool = cfg!(any(target_os = "linux", windows));

/// Finds the photo on that iPhone and deletes it. The reason, if it was not deleted.
#[cfg(any(target_os = "linux", windows))]
pub fn delete(who: &Who, photo: &Sought, known: &mut Known) -> Result<(), String> {
    let phone = system::open(who)?;
    Camera { phone, known }.delete(photo)
}

/// It needs what each system has for cameras.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn delete(_who: &Who, _photo: &Sought, _known: &mut Known) -> Result<(), String> {
    Err("it cannot be done from this computer".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_700_000;

    fn delete_with(phone: impl Ask, photo: &Sought) -> Result<(), String> {
        remember_with(phone, photo, &mut Known::new())
    }

    fn remember_with(phone: impl Ask, photo: &Sought, known: &mut Known) -> Result<(), String> {
        Camera { phone, known }.delete(photo)
    }

    /// An iPhone that only knows how to answer the camera mode.
    struct Fake {
        things: Vec<Thing>,
        /// The folder of each one.
        inside: Vec<u32>,
        deleted: Vec<u32>,
        asked: usize,
        /// What it answers to a deletion.
        says: u16,
        /// If deleting a photo takes the part that moves with it.
        whole: bool,
        /// Changes this one right before it is asked about for the second time.
        restless: Option<u32>,
        seen: Vec<u32>,
    }

    fn date(at: i64) -> String {
        let at = Local.timestamp_opt(at, 0).unwrap();
        at.format("%Y%m%dT%H%M%S.7").to_string()
    }

    impl Fake {
        fn new(photos: &[(&str, i64)]) -> Self {
            let mut me = Self {
                things: vec![],
                inside: vec![],
                deleted: vec![],
                asked: 0,
                says: OK,
                whole: true,
                restless: None,
                seen: vec![],
            };
            for &(name, at) in photos {
                let month = format!("{}_a", Local.timestamp_opt(at, 0).unwrap().format("%Y%m"));
                let folder = match me.things.iter().find(|t| t.name == month) {
                    Some(t) => t.handle,
                    None => me.put(FOLDER, &month, NOW, TOP),
                };
                me.put(0x3801, name, at, folder);
            }
            me
        }

        fn put(&mut self, format: u16, name: &str, at: i64, inside: u32) -> u32 {
            let handle = self.things.len() as u32 + 100;
            self.things.push(Thing {
                handle,
                format,
                size: 900 + u64::from(handle),
                name: name.into(),
                dates: [Some(at), Some(at)],
            });
            self.inside.push(inside);
            handle
        }

        fn names(&self) -> Vec<&str> {
            let all = self
                .things
                .iter()
                .filter(|t| self.deleted.contains(&t.handle));
            all.map(|t| &*t.name).collect()
        }
    }

    impl Ask for &mut Fake {
        fn ask(&mut self, what: u16, on: &[u32], _: Duration) -> Result<(u16, Vec<u8>), String> {
            let numbers = |all: Vec<u32>| {
                let all = std::iter::once(all.len() as u32).chain(all);
                all.flat_map(u32::to_le_bytes).collect::<Vec<u8>>()
            };
            let (mut answer, mut data) = (OK, vec![]);
            match what {
                STORES => data = numbers(vec![7]),
                LIST => {
                    assert_eq!(on[..2], [7, 0]);
                    let all = self.things.iter().zip(&self.inside);
                    let all =
                        all.filter(|(t, at)| **at == on[2] && !self.deleted.contains(&t.handle));
                    data = numbers(all.map(|(t, _)| t.handle).collect());
                }
                ABOUT => {
                    self.asked += 1;
                    let handle = on[0];
                    if self.seen.contains(&handle) && self.restless == Some(handle) {
                        self.things[handle as usize - 100].name = "IMG_9999.JPG".into();
                    }
                    self.seen.push(handle);
                    let there = !self.deleted.contains(&handle);
                    match self
                        .things
                        .iter()
                        .find(|t| there && t.handle == handle)
                        .cloned()
                    {
                        Some(t) => {
                            let mut about = vec![0; 52];
                            about[4..6].copy_from_slice(&t.format.to_le_bytes());
                            about[8..12].copy_from_slice(&(t.size as u32).to_le_bytes());
                            for words in [
                                &t.name,
                                &date(t.dates[0].unwrap()),
                                &date(t.dates[1].unwrap()),
                            ] {
                                let units: Vec<u16> = words.encode_utf16().chain([0]).collect();
                                about.push(units.len() as u8);
                                about.extend(units.iter().flat_map(|u| u.to_le_bytes()));
                            }
                            data = about;
                        }
                        None => answer = 0x2009,
                    }
                }
                DELETE => {
                    answer = self.says;
                    if answer == OK {
                        self.deleted.push(on[0]);
                        let name = self.things[on[0] as usize - 100].name.clone();
                        let pair = |t: &&Thing| self.whole && stem(&t.name) == stem(&name);
                        let pair: Vec<_> =
                            self.things.iter().filter(pair).map(|t| t.handle).collect();
                        self.deleted.extend(pair);
                    }
                }
                other => panic!("nobody has to ask for {other:#x}"),
            }
            Ok((answer, data))
        }
    }

    /// A file that was saved at that moment.
    fn photo(name: &str, at: i64) -> Sought {
        Sought {
            path: format!("/DCIM/102APPLE/{name}"),
            size: 5,
            moments: vec![at, at],
        }
    }

    const MONTH: i64 = 31 * 86_400;

    #[test]
    fn deletes_only_the_one_that_was_chosen() {
        let mut photos = vec![
            ("IMG_1.JPG", NOW),
            ("IMG_2.JPG", NOW + 1),
            ("IMG_3.MOV", NOW),
        ];
        photos.extend([("IMG_4.JPG", NOW - MONTH), ("IMG_5.JPG", NOW - 3 * MONTH)]);
        // In the camera mode the photos are JPG, and the dates can be off by one second.
        for (name, at, gone) in [
            ("IMG_1.HEIC", NOW, "IMG_1.JPG"),
            ("IMG_2.HEIC", NOW + 2, "IMG_2.JPG"),
            ("IMG_3.MOV", NOW, "IMG_3.MOV"),
            ("IMG_5.PNG", NOW - 3 * MONTH, "IMG_5.JPG"),
        ] {
            let mut phone = Fake::new(&photos);
            assert_eq!(delete_with(&mut phone, &photo(name, at)), Ok(()));
            assert_eq!(phone.names(), [gone]);
        }
        // It does not ask about the photos of the other months.
        let mut phone = Fake::new(&photos);
        delete_with(&mut phone, &photo("IMG_4.HEIC", NOW - MONTH)).unwrap();
        assert_eq!(phone.names(), ["IMG_4.JPG"]);
        assert_eq!(phone.asked, 3 + 1 + 1);
    }

    #[test]
    fn knows_a_photo_by_what_is_written_inside() {
        // It was saved much later than it was taken, that was at the end of the month before.
        let taken = NOW - MONTH;
        let head = Local
            .timestamp_opt(taken, 0)
            .unwrap()
            .format("..Exif%Y:%m:%d %H:%M:%S..");
        let mut late = photo("IMG_1.HEIC", NOW);
        let photos = [("IMG_1.JPG", taken), ("IMG_2.JPG", taken)];
        let mut phone = Fake::new(&photos);
        assert!(delete_with(&mut phone, &late).is_err());
        assert_eq!(phone.deleted, []);
        late.moments
            .extend(super::taken(head.to_string().as_bytes()));
        assert_eq!(late.moments.len(), 3);
        let mut phone = Fake::new(&photos);
        assert_eq!(delete_with(&mut phone, &late), Ok(()));
        assert_eq!(phone.names(), ["IMG_1.JPG"]);

        // With another name, by its exact size and its moment. A HEIC has another size there.
        for (name, size, at, gone) in [
            ("IMG_7.JPG", 1001, NOW, 1),
            ("IMG_7.JPG", 1002, NOW, 0),
            ("IMG_7.JPG", 1001, NOW + 9, 0),
            ("IMG_7.HEIC", 1001, NOW, 0),
            ("IMG_7.MOV", 1001, NOW, 0),
        ] {
            let mut phone = Fake::new(&[("ABCD1234.JPG", NOW), ("EFGH1234.JPG", NOW + 9)]);
            let other = Sought {
                size,
                ..photo(name, at)
            };
            assert_eq!(
                delete_with(&mut phone, &other).is_ok(),
                gone == 1,
                "{name} {size}"
            );
            assert_eq!(phone.deleted.len(), gone * 2);
        }

        let dates = |text: &str| super::taken(text.as_bytes()).len();
        assert_eq!(dates("2026:12:31 14:02:55 2026:12:31 14:02:55"), 1);
        assert_eq!(
            dates("2026:13:31 14:02:55 2026-12-31 14:02:55 0000:00:00 00:00:00"),
            0
        );
        assert_eq!(dates("áé"), 0);
    }

    #[test]
    fn with_any_doubt_it_deletes_nothing() {
        let refuse = |photos: &[(&str, i64)], name: &str, change: fn(&mut Fake)| {
            let mut phone = Fake::new(photos);
            change(&mut phone);
            let why = delete_with(&mut phone, &photo(name, NOW)).unwrap_err();
            assert_eq!(phone.deleted, [], "{why}");
            why
        };
        let nothing = |_: &mut Fake| {};
        // Not there, from another moment, of another kind, only part of the name, or two of them.
        assert!(refuse(&[], "IMG_1.HEIC", nothing).contains("does not show it"));
        let old = [("IMG_1.JPG", NOW - 2 * MONTH)];
        assert!(refuse(&old, "IMG_1.HEIC", nothing).contains("does not show it"));
        for photos in [
            &[("IMG_1.JPG", NOW + 60)][..],
            &[("IMG_1.MOV", NOW)],
            &[("IMG_1.AAE", NOW)],
            &[("IMG_1.JPG", NOW), ("IMG_1.PNG", NOW)],
        ] {
            assert!(refuse(photos, "IMG_1.HEIC", nothing).contains("not sure"));
        }
        let others = [("IMG_10.JPG", NOW), ("IMG_E1.JPG", NOW), ("img_1.JPG", NOW)];
        assert!(refuse(&others, "IMG_1.HEIC", nothing).contains("does not show it"));
        // It changes in the middle, or the iPhone says no.
        let one = [("IMG_1.JPG", NOW)];
        let why = refuse(&one, "IMG_1.HEIC", |phone| phone.restless = Some(101));
        assert!(why.contains("just changed"));
        let why = refuse(&one, "IMG_1.HEIC", |phone| phone.says = 0x200f);
        assert!(why.contains("0x200f"));
    }

    #[test]
    fn a_copy_is_told_apart_by_its_name() {
        let mut phone = Fake::new(&[("IMG_1.JPG", NOW), ("IMG_2.JPG", NOW)]);
        phone.things.iter_mut().for_each(|t| t.size = 77);
        let copy = |name| Sought {
            size: 77,
            ..photo(name, NOW)
        };
        // Without its name, it could be any of them.
        assert!(delete_with(&mut phone, &copy("IMG_3.JPG")).is_err());
        assert_eq!(phone.deleted, []);
        assert_eq!(delete_with(&mut phone, &copy("IMG_2.JPG")), Ok(()));
        assert_eq!(phone.names(), ["IMG_2.JPG"]);
    }

    #[test]
    fn remembers_what_it_has_read_but_asks_again_before_deleting() {
        let names: Vec<_> = (0..50).map(|i| format!("IMG_{i}.JPG")).collect();
        let photos: Vec<_> = names.iter().map(|n| (&**n, NOW)).collect();
        let (mut phone, mut known) = (Fake::new(&photos), Known::new());
        remember_with(&mut phone, &photo("IMG_7.HEIC", NOW), &mut known).unwrap();
        assert_eq!(phone.asked, 1 + 50 + 1);
        remember_with(&mut phone, &photo("IMG_8.HEIC", NOW), &mut known).unwrap();
        assert_eq!(phone.asked, 52 + 1);
        assert_eq!(phone.names(), ["IMG_7.JPG", "IMG_8.JPG"]);

        // The numbers mean something else now: nothing is deleted until it reads them again.
        phone.things[10].name = "IMG_50.JPG".into();
        phone.things[20].name = "IMG_9.JPG".into();
        let ninth = photo("IMG_9.HEIC", NOW);
        assert!(remember_with(&mut phone, &ninth, &mut known).is_err());
        assert_eq!(phone.names().len(), 2);
        remember_with(&mut phone, &ninth, &mut known).unwrap();
        assert_eq!(phone.names(), ["IMG_7.JPG", "IMG_8.JPG", "IMG_9.JPG"]);
        assert!(phone.deleted.contains(&120));
    }

    #[test]
    fn a_live_photo_goes_away_whole() {
        let photos = [("IMG_1.JPG", NOW), ("IMG_1.MOV", NOW), ("IMG_2.MOV", NOW)];
        for whole in [true, false] {
            let mut phone = Fake::new(&photos);
            phone.whole = whole;
            assert_eq!(delete_with(&mut phone, &photo("IMG_1.HEIC", NOW)), Ok(()));
            assert_eq!(phone.names(), ["IMG_1.JPG", "IMG_1.MOV"]);
        }
        // A video that only shares the name is not part of it.
        let mut phone = Fake::new(&[("IMG_1.JPG", NOW), ("IMG_1.MOV", NOW + 90)]);
        phone.whole = false;
        assert_eq!(delete_with(&mut phone, &photo("IMG_1.HEIC", NOW)), Ok(()));
        assert_eq!(phone.names(), ["IMG_1.JPG"]);
    }

    #[test]
    fn what_cannot_be_understood_is_nothing() {
        assert_eq!(Thing::read(1, &[1; 52]), None);
        assert_eq!(Thing::read(1, &[200; 80]), None);
        for size in 0..300 {
            assert_eq!(serial(&vec![255; size]), None);
        }
    }

    #[test]
    fn says_which_iphone_it_is() {
        let text = |words: &str| {
            let units: Vec<u16> = words.encode_utf16().chain([0]).collect();
            let bytes = units.iter().flat_map(|u| u.to_le_bytes());
            std::iter::once(units.len() as u8)
                .chain(bytes)
                .collect::<Vec<u8>>()
        };
        let list = |many: u32| [many.to_le_bytes().to_vec(), vec![7; many as usize * 2]].concat();
        let mut about = vec![0; 8];
        about.extend(text("microsoft.com: 1.0"));
        about.extend([0, 0]);
        about.extend([12, 0, 3, 1, 40].map(list).concat());
        about.extend(["Apple Inc.", "Apple iPhone", "18.1"].map(text).concat());
        about.extend(text("F2LX12AB"));
        assert_eq!(serial(&about).as_deref(), Some("F2LX12AB"));
        struct Says(Vec<u8>);
        impl Ask for Says {
            fn ask(&mut self, what: u16, _: &[u32], _: Duration) -> Result<(u16, Vec<u8>), String> {
                assert_eq!(what, WHO);
                Ok((OK, self.0.clone()))
            }
        }
        let is_it = |about: &[u8], serial: &str| {
            let (udid, serial) = ("00008000-12AB".into(), serial.into());
            super::is_it(&mut Says(about.to_vec()), &Who { udid, serial }).unwrap()
        };
        assert!(is_it(&about, "F2LX12AB"));
        assert!(!is_it(&about, "F2LX12AC"));
        // If nobody knows, it is not that one.
        assert!(!is_it(&about, "") && !is_it(&[], ""));
        for cut in 0..about.len() {
            assert_eq!(serial(&about[..cut]), None);
        }
    }
}
