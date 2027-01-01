//! The "File transfer" mode of Android phones (MTP). It grew from the camera mode, and the questions travel in the
//! same way; here are the ones about files and folders. Nothing here changes anything on the phone, except `delete`.
#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]

use std::{collections::HashMap, time::Duration};

use crate::camera::{
    ABOUT, Ask, DELETE, FOLDER, LIST, LONG, OK, SHORT, STORES, TOP, Thing as Info, WHO, saved,
    words,
};
use crate::words::say;

const STORE: u16 = 0x1005;
const PICTURE: u16 = 0x100a;
/// A part of a file. The second one is only of Android, for the files that are too long for the first.
const PART: u16 = 0x101b;
const PART_OF_BIG: u16 = 0x95c1;
const SETTING: u16 = 0x1015;
/// One detail of one file, and one detail of all that is in a folder.
const DETAIL: u16 = 0x9803;
const DETAILS: u16 = 0x9805;

/// What a phone that shows all of its files says of itself.
const MTP: u64 = 6;
/// The name that the person gave to the phone.
const PHONE_NAME: u32 = 0xd402;

// The details of a file.
const KIND: u32 = 0xdc02;
const SIZE: u32 = 0xdc04;
const NAME: u32 = 0xdc07;
const CHANGED: u32 = 0xdc09;

/// Answers that are only about one folder: general error, it is not there any more, and it is not allowed.
const ONLY_THIS: [u16; 3] = [0x2002, 0x2009, 0x200f];
/// What fits in the old way of saying a size. Bigger files say this.
const FULL: u64 = u32::MAX as u64;

/// More than any phone has. Android says a number like that when it could not find out.
const TOO_MUCH: u64 = 1 << 50;

/// Before asking again if something is still there.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 250 });

/// Something that is plugged in and could be an Android phone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Place {
    pub id: String,
    /// It is the same after it is plugged in again, if the phone or the computer can tell. `id` is not.
    pub who: String,
    pub name: String,
    /// False if it is only charging, and shows no files at all.
    pub files: bool,
}

/// What a phone says of itself.
#[derive(Debug, PartialEq)]
pub struct About {
    /// False in the mode for cameras, that only shows a part of the photos.
    all: bool,
    can: Vec<u16>,
    pub maker: String,
    pub model: String,
    pub serial: String,
}

/// The storage of the phone, or a memory card.
#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub id: u32,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

/// A file or a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub handle: u32,
    pub folder: bool,
    pub name: String,
    pub size: u64,
    pub modified: u32,
}

/// The next number, that has that many bytes.
fn number(rest: &mut &[u8], bytes: usize) -> Option<u64> {
    let (head, after) = rest.split_at_checked(bytes)?;
    *rest = after;
    // The longest ones have 16, but nothing gets that big.
    let head = head.iter().take(8).rev();
    Some(head.fold(0, |n, &b| n << 8 | u64::from(b)))
}

/// The next list: how many, and then the numbers, that have that many bytes each.
fn list(rest: &mut &[u8], bytes: usize) -> Option<Vec<u64>> {
    let many = number(rest, 4)? as usize;
    let (mut all, after) = rest.split_at_checked(many.checked_mul(bytes)?)?;
    *rest = after;
    (0..many).map(|_| number(&mut all, bytes)).collect()
}

impl About {
    fn read(data: &[u8]) -> Option<Self> {
        let rest = &mut &*data;
        number(rest, 2)?;
        let kind = number(rest, 4)?;
        number(rest, 2)?;
        let extension = words(rest)?;
        number(rest, 2)?;
        let can = list(rest, 2)?.into_iter().map(|n| n as u16).collect();
        for _ in 0..4 {
            list(rest, 2)?;
        }
        let (maker, model) = (words(rest)?, words(rest)?);
        Some(Self {
            // It says it with a number and with words, but some only with one of them.
            all: kind == MTP || !extension.is_empty(),
            can,
            maker,
            model,
            // After its version.
            serial: words(rest).and_then(|_| words(rest)).unwrap_or_default(),
        })
    }
}

/// A name cannot have what goes between the folders of a path.
fn clean(name: &str) -> String {
    match name.trim() {
        "" => "Without name".into(),
        name => name.replace('/', "_"),
    }
}

fn space(size: u64) -> u64 {
    if size < TOO_MUCH { size } else { 0 }
}

fn date(at: Option<i64>) -> u32 {
    at.and_then(|at| at.try_into().ok()).unwrap_or(0)
}

/// A detail of a file.
#[derive(Debug, PartialEq)]
enum Value {
    Number(u64),
    Words(String),
    /// A list, or something else that nobody asked for.
    Other,
}

/// One detail of many files: which one, what the detail is, its type and its value. None if it is cut short.
fn column(data: &[u8], what: u32) -> Option<HashMap<u32, Value>> {
    let rest = &mut &*data;
    let mut all = HashMap::new();
    for _ in 0..number(rest, 4)? {
        let handle = number(rest, 4)? as u32;
        let which = number(rest, 2)? as u32;
        // Numbers of 1, 2, 4, 8 and 16 bytes, each one with and without sign.
        let long = |kind: u64| 1 << ((kind - 1) / 2);
        let value = match number(rest, 2)? {
            0xffff => Value::Words(words(rest)?),
            kind @ 1..=10 => Value::Number(number(rest, long(kind))?),
            kind @ 0x4001..=0x400a => {
                list(rest, long(kind - 0x4000))?;
                Value::Other
            }
            _ => return None,
        };
        if which == what {
            all.insert(handle, value);
        }
    }
    Some(all)
}

/// If the phone can say all that is in a folder in one go. Some say that they can, and it is not true.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fast {
    No,
    Untried,
    Yes,
}

/// What came of asking for a folder in one go.
enum Whole {
    All(Vec<Thing>),
    /// Not with this folder.
    NotThis,
    /// It is not worth asking again.
    Never,
}

/// The files of a phone.
pub struct Files<A> {
    phone: A,
    pub about: About,
    fast: Fast,
    /// What has been read to find a file by its path.
    known: HashMap<(u32, u32), Vec<Thing>>,
    /// The file that is being read in parts.
    open: Option<(String, u64, u32, u32)>,
}

impl<A: Ask> Files<A> {
    pub fn new(mut phone: A) -> Result<Self, String> {
        let (answer, data) = phone.ask(WHO, &[], SHORT)?;
        let about = About::read(&data).filter(|_| answer == OK);
        let about = about.ok_or("it did not say which phone it is")?;
        let fast = if about.can.contains(&DETAILS) {
            Fast::Untried
        } else {
            Fast::No
        };
        Ok(Self {
            phone,
            about,
            fast,
            known: HashMap::new(),
            open: None,
        })
    }

    /// If it shows its files now. An error, if it is not there any more.
    pub fn ready(&mut self) -> Result<bool, String> {
        let stores = self.numbers(STORES, &[])?;
        Ok(self.about.all && stores.is_some_and(|s| s.iter().any(is_there)))
    }

    /// The name that the person gave to it, or nothing.
    pub fn name(&mut self) -> Result<String, String> {
        if !self.about.can.contains(&SETTING) {
            return Ok(String::new());
        }
        let (answer, data) = self.phone.ask(SETTING, &[PHONE_NAME], SHORT)?;
        let name = words(&mut &*data).filter(|_| answer == OK);
        Ok(name.unwrap_or_default().trim().to_owned())
    }

    /// None if the phone says no.
    fn numbers(&mut self, what: u16, about: &[u32]) -> Result<Option<Vec<u32>>, String> {
        let (answer, data) = self.phone.ask(what, about, LONG)?;
        if answer != OK {
            return Ok(None);
        }
        let all = list(&mut &*data, 4).ok_or("it sent something that cannot be understood")?;
        Ok(Some(all.into_iter().map(|n| n as u32).collect()))
    }

    pub fn stores(&mut self) -> Result<Vec<Store>, String> {
        let ids = self.numbers(STORES, &[])?.unwrap_or_default();
        let mut stores: Vec<Store> = vec![];
        for id in ids.into_iter().filter(is_there) {
            let (answer, data) = self.phone.ask(STORE, &[id], SHORT)?;
            let mut store = Store::read(id, &data)
                .filter(|_| answer == OK)
                .unwrap_or_else(|| Store {
                    id,
                    name: "Storage".into(),
                    total: 0,
                    free: 0,
                });
            // Two cards can have the same name, and the paths have to tell them apart.
            let first = store.name.clone();
            let mut turn = 2;
            while stores.iter().any(|s| s.name == store.name) {
                store.name = format!("{first} {turn}");
                turn += 1;
            }
            stores.push(store);
        }
        Ok(stores)
    }

    /// Gives `each` thing that is right inside of a folder, that can be `TOP`. What the phone does not want to say
    /// is left out.
    pub fn inside(
        &mut self,
        store: u32,
        folder: u32,
        mut each: impl FnMut(Thing),
    ) -> Result<(), String> {
        // At the top, not all of them understand the fast way in the same manner, and there is little there.
        if folder != TOP
            && self.fast != Fast::No
            && let Some(all) = self.at_once(store, folder)?
        {
            all.into_iter().for_each(each);
            return Ok(());
        }
        for handle in self.numbers(LIST, &[store, 0, folder])?.unwrap_or_default() {
            if let Some(thing) = self.thing(handle)? {
                each(thing);
            }
        }
        Ok(())
    }

    /// None if it has to be asked in the other way.
    fn at_once(&mut self, store: u32, folder: u32) -> Result<Option<Vec<Thing>>, String> {
        let all = match self.whole(folder) {
            Whole::All(all) => all,
            Whole::NotThis => return Ok(None),
            Whole::Never => {
                self.fast = Fast::No;
                return Ok(None);
            }
        };
        if self.fast == Fast::Untried {
            // The first time, both ways have to say the same.
            let mut there = self.numbers(LIST, &[store, 0, folder])?.unwrap_or_default();
            let mut here: Vec<_> = all.iter().map(|t| t.handle).collect();
            there.sort_unstable();
            here.sort_unstable();
            if here != there {
                self.fast = Fast::No;
                return Ok(None);
            }
            // An empty folder proves nothing.
            if !all.is_empty() {
                self.fast = Fast::Yes;
            }
        }
        Ok(Some(all))
    }

    /// All that is in a folder, one detail of all of them at a time. Asking for all the details takes much longer,
    /// because Android looks for the ones of each song and each photo too.
    fn whole(&mut self, folder: u32) -> Whole {
        let mut ask = |what: u32| match self.phone.ask(DETAILS, &[folder, 0, what, 0, 1], LONG) {
            Ok((OK, data)) => column(&data, what).ok_or(Whole::Never),
            Ok((answer, _)) if ONLY_THIS.contains(&answer) => Err(Whole::NotThis),
            _ => Err(Whole::Never),
        };
        let mut names = match ask(NAME) {
            Ok(names) => names,
            Err(why) => return why,
        };
        // Some say the folder itself too.
        names.remove(&folder);
        if names.is_empty() {
            return Whole::All(vec![]);
        }
        let (kinds, sizes) = match (ask(KIND), ask(SIZE)) {
            (Ok(kinds), Ok(sizes)) => (kinds, sizes),
            (Err(why), _) | (_, Err(why)) => return why,
        };
        // Without dates it is still a map.
        let dates = ask(CHANGED).unwrap_or_default();
        let mut all = vec![];
        for (handle, name) in names {
            let folder = kinds.get(&handle) == Some(&Value::Number(FOLDER.into()));
            let size = match sizes.get(&handle) {
                _ if folder => 0,
                Some(Value::Number(size)) if kinds.contains_key(&handle) => space(*size),
                // It can be new. The other way knows.
                _ => return Whole::NotThis,
            };
            let Value::Words(name) = name else {
                return Whole::Never;
            };
            let modified = match dates.get(&handle) {
                Some(Value::Words(date)) => saved(date),
                _ => None,
            };
            all.push(Thing {
                handle,
                folder,
                name: clean(&name),
                size: if size == FULL { self.big(handle) } else { size },
                modified: date(modified),
            });
        }
        Whole::All(all)
    }

    /// The same for only one. None if it is not there any more, or it cannot be understood.
    fn thing(&mut self, handle: u32) -> Result<Option<Thing>, String> {
        let (answer, data) = self.phone.ask(ABOUT, &[handle], SHORT)?;
        let Some(info) = Info::read(handle, &data).filter(|_| answer == OK) else {
            return Ok(None);
        };
        let folder = info.format == FOLDER;
        Ok(Some(Thing {
            handle,
            folder,
            name: clean(&info.name),
            size: match info.size {
                _ if folder => 0,
                FULL => self.big(handle),
                size => size,
            },
            modified: date(info.dates[1].or(info.dates[0])),
        }))
    }

    /// The size of a file of 4 GB or more. If the phone does not say it, it is at least that.
    fn big(&mut self, handle: u32) -> u64 {
        let size = match self.phone.ask(DETAIL, &[handle, SIZE], SHORT) {
            Ok((OK, data)) => number(&mut &*data, data.len().min(8)),
            _ => None,
        };
        size.map_or(0, space).max(FULL)
    }

    /// The small picture that the phone has of a photo, if it is still the same one.
    pub fn picture(
        &mut self,
        path: &str,
        size: u64,
        modified: u32,
    ) -> Result<Option<Vec<u8>>, String> {
        let Some(handle) = self.same(path, size, modified)? else {
            return Ok(None);
        };
        let (answer, data) = self.phone.ask(PICTURE, &[handle], SHORT)?;
        Ok((answer == OK).then_some(data))
    }

    /// Its number, if it is still the same one.
    fn same(&mut self, path: &str, size: u64, modified: u32) -> Result<Option<u32>, String> {
        // What was read before can be old: the second time it is read again.
        for _ in 0..2 {
            if let Some(thing) = self.find(path)?
                && (thing.size, thing.modified) == (size, modified)
                && let Some(now) = self.thing(thing.handle)?
                && (&now.name, now.size) == (&thing.name, size)
            {
                return Ok(Some(thing.handle));
            }
            self.known.clear();
        }
        Ok(None)
    }

    /// At most `many` bytes of a file, if it is still the same one.
    pub fn part(
        &mut self,
        path: &str,
        size: u64,
        modified: u32,
        at: u64,
        many: u32,
    ) -> Result<Option<Vec<u8>>, String> {
        let open = self.open.take();
        let open = open.filter(|o| (&*o.0, o.1, o.2) == (path, size, modified));
        let handle = match &open {
            Some(open) => open.3,
            None => match self.same(path, size, modified)? {
                Some(handle) => handle,
                None => return Ok(None),
            },
        };
        let (low, high) = (at as u32, (at >> 32) as u32);
        let (what, about) = if self.about.can.contains(&PART_OF_BIG) {
            (PART_OF_BIG, vec![handle, low, high, many])
        } else if self.about.can.contains(&PART) && high == 0 {
            (PART, vec![handle, low, many])
        } else {
            return Ok(None);
        };
        let (answer, data) = self.phone.ask(what, &about, LONG)?;
        if answer != OK {
            return Ok(None);
        }
        self.open = Some((path.into(), size, modified, handle));
        Ok(Some(data))
    }

    /// The file, only if it is sure that it is still the same one. An error if the phone went away; inside, the
    /// reason if it is not sure.
    fn sure(
        &mut self,
        path: &str,
        size: u64,
        modified: u32,
    ) -> Result<Result<Thing, &'static str>, String> {
        // Nothing that was read before counts.
        self.forget();
        let Some(thing) = self.find(path)? else {
            return Ok(Err("the phone does not have it there any more. Scan again"));
        };
        let now = self.thing(thing.handle)?;
        let same =
            |t: &Thing| !t.folder && (&t.name, t.size, t.modified) == (&thing.name, size, modified);
        // Those two numbers stand for everything that the phone has.
        let one = thing.handle != 0 && thing.handle != TOP;
        if one && same(&thing) && now.as_ref().is_some_and(same) {
            Ok(Ok(thing))
        } else {
            Ok(Err("it has changed on the phone. Scan again"))
        }
    }

    /// Deletes a file. An error if the phone went away, and then it is not known; inside, the reason if it was not
    /// deleted.
    pub fn delete(
        &mut self,
        path: &str,
        size: u64,
        modified: u32,
    ) -> Result<Result<(), String>, String> {
        if !self.about.can.contains(&DELETE) {
            return Ok(Err("the phone does not let a computer do it".into()));
        }
        let thing = match self.sure(path, size, modified)? {
            Ok(thing) => thing,
            Err(why) => return Ok(Err(why.into())),
        };
        let answer = self.phone.ask(DELETE, &[thing.handle, 0], LONG)?.0;
        self.forget();
        if answer != OK {
            return Ok(Err(say(
                "the phone does not allow it, {}",
                &[&format!("{answer:#x}")],
            )));
        }
        // What counts is if it is still there. It can take a moment to go away.
        for _ in 0..8 {
            if self.phone.ask(ABOUT, &[thing.handle], SHORT)?.0 != OK {
                return Ok(Ok(()));
            }
            std::thread::sleep(AGAIN);
        }
        Ok(Err("the phone said yes, but it is still there".into()))
    }

    /// Goes down from the storage to the file, folder by folder. None if two things have the same name.
    fn find(&mut self, path: &str) -> Result<Option<Thing>, String> {
        let mut names = path.split('/');
        let store = names.next().unwrap_or("");
        let Some(store) = self.stores()?.into_iter().find(|s| s.name == store) else {
            return Ok(None);
        };
        let mut at = TOP;
        let mut found = None;
        for name in names {
            let place = (store.id, at);
            if !self.known.contains_key(&place) {
                let mut all = vec![];
                self.inside(store.id, at, |thing| all.push(thing))?;
                self.known.insert(place, all);
            }
            let mut same = self.known[&place].iter().filter(|t| t.name == name);
            let (Some(next), None) = (same.next().cloned(), same.next()) else {
                return Ok(None);
            };
            at = next.handle;
            found = Some(next);
        }
        Ok(found)
    }

    /// Before reading the phone again.
    pub fn forget(&mut self) {
        self.known.clear();
        self.open = None;
    }
}

/// The place for a card has a number even without a card.
fn is_there(store: &u32) -> bool {
    store & 0xffff != 0
}

impl Store {
    fn read(id: u32, data: &[u8]) -> Option<Self> {
        let rest = &mut &*data;
        number(rest, 6)?;
        let (total, free) = (space(number(rest, 8)?), number(rest, 8)?);
        number(rest, 4)?;
        let name = words(rest)?;
        Some(Self {
            id,
            name: match clean(&name) {
                name if name == clean("") => "Storage".into(),
                name => name,
            },
            total,
            free: free.min(total),
        })
    }
}

#[cfg(target_os = "linux")]
#[path = "mtp/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "mtp/windows.rs"]
mod system;

/// It needs what each system has for phones.
#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    use super::{Ask, Place};

    enum Nobody {}

    impl Ask for Nobody {
        fn ask(
            &mut self,
            _: u16,
            _: &[u32],
            _: std::time::Duration,
        ) -> Result<(u16, Vec<u8>), String> {
            match *self {}
        }
    }

    pub fn plugged() -> Vec<Place> {
        vec![]
    }

    pub fn open(_: &str) -> Result<impl Ask + use<>, String> {
        Err::<Nobody, _>("it cannot be done from this computer".into())
    }
}

pub use system::{open, plugged};

pub const AVAILABLE: bool = cfg!(any(target_os = "linux", windows));

#[cfg(test)]
#[path = "mtp/made_up.rs"]
pub mod made_up;

#[cfg(test)]
mod tests {
    use super::{
        made_up::{Bin, Phone, Way, text},
        *,
    };

    const GB: u64 = 1_000_000_000;

    fn phone() -> Phone {
        Phone::new(&[
            ("DCIM/Camera/a.jpg", 3_000_000),
            ("DCIM/Camera/b.mp4", 6 * GB),
            ("DCIM/Camera/c.mp4", FULL),
            ("Music/ñandú/song.mp3", 5_000_000),
            ("notes.txt", 12),
        ])
    }

    /// All the files with their size, and how many times the phone was asked.
    fn all(phone: &Phone) -> (Vec<(String, u64)>, usize) {
        let before = phone.asked();
        let mut files = Files::new(phone.clone()).unwrap();
        let mut found = vec![];
        for store in files.stores().unwrap() {
            let mut pending = vec![(TOP, String::new())];
            while let Some((folder, path)) = pending.pop() {
                let each = |t: Thing| {
                    let path = format!("{path}/{}", t.name);
                    if t.folder {
                        assert_eq!(t.size, 0);
                        pending.push((t.handle, path));
                    } else {
                        assert_eq!(t.modified, made_up::NOW as u32 + t.handle);
                        found.push((path, t.size));
                    }
                };
                files.inside(store.id, folder, each).unwrap();
                assert!(pending.len() < 50, "it goes around in circles");
            }
        }
        found.sort();
        (found, phone.asked() - before)
    }

    /// Run by hand, with a phone plugged in: cargo test -- --ignored --nocapture real_android
    #[test]
    #[ignore]
    fn real_android() {
        use crate::tree::{ROOT, size_text};
        for place in plugged() {
            println!("{place:?}");
            if !place.files {
                continue;
            }
            let mut files = Files::new(open(&place.id).unwrap()).unwrap();
            println!("{:?}", files.about);
            println!("ready: {:?}", files.ready());
            for fast in [files.fast, Fast::No] {
                files.fast = fast;
                let (start, mut many) = (std::time::Instant::now(), 0);
                let phone = crate::android::scan(&mut files, |files, _| {
                    many = files;
                    true
                });
                let (time, fast) = (start.elapsed(), files.fast);
                match phone {
                    Ok(phone) => {
                        println!("{many} files in {time:.1?}, in one go: {fast:?}");
                        println!("{} of {}", size_text(phone.used), size_text(phone.total));
                        for &group in &phone.tree[ROOT].children {
                            let group = &phone.tree[group];
                            println!("  {} {}", size_text(group.size), group.name);
                        }
                    }
                    Err(e) => println!("{e}, after {many} files and {time:.1?}"),
                }
            }
        }
    }

    /// Deletes for real the file of PHONEDISKGRID_DELETE, with its path from the name of the storage, and checks that
    /// all the rest is still there: cargo test -- --ignored --nocapture real_delete
    #[test]
    #[ignore]
    fn real_delete() {
        let path = std::env::var("PHONEDISKGRID_DELETE").expect("which file");
        let place = plugged().into_iter().find(|p| p.files).unwrap();
        let mut files = Files::new(open(&place.id).unwrap()).unwrap();
        // The first storage can be a star.
        let path = path.replace('*', &files.stores().unwrap()[0].name);
        let folder = path.rsplit_once('/').unwrap().0;
        let around = |files: &mut Files<_>| {
            files.forget();
            let at = files.find(folder).unwrap().unwrap().handle;
            let store = files.stores().unwrap()[0].id;
            let mut all = vec![];
            files.inside(store, at, |t| all.push(t.name)).unwrap();
            all.sort();
            all
        };
        let mut before = around(&mut files);
        let this = files.find(&path).unwrap().unwrap();
        let mut delete = |size, modified| files.delete(&path, size, modified).unwrap();
        println!("another size: {:?}", delete(this.size + 1, this.modified));
        println!("another date: {:?}", delete(this.size, this.modified + 1));
        println!("the same one: {:?}", delete(this.size, this.modified));
        println!("once more: {:?}", delete(this.size, this.modified));
        before.retain(|name| *name != this.name);
        assert_eq!(around(&mut files), before);
        println!("the other {} of its folder are there", before.len());
    }

    /// The same, for the pictures. It only counts them: cargo test -- --ignored --nocapture real_thumbs
    #[test]
    #[ignore]
    fn real_thumbs() {
        use crate::{
            pictures::{Wanted, decode},
            tree::{Kind, ROOT},
        };
        use std::{collections::BTreeMap, time::Instant};
        for place in plugged().into_iter().filter(|p| p.files) {
            let mut files = Files::new(open(&place.id).unwrap()).unwrap();
            let start = Instant::now();
            let phone = crate::android::scan(&mut files, |_, _| true).unwrap();
            println!("scanned in {:.1?}", start.elapsed());
            let (mut all, mut pending) = (vec![], vec![ROOT]);
            while let Some(id) = pending.pop() {
                pending.extend(&phone.tree[id].children);
                if phone.tree[id].kind == Kind::Photos {
                    all.extend(Wanted::new(&phone.tree, id));
                }
            }
            let (mut found, mut times) = (BTreeMap::new(), vec![]);
            let start = Instant::now();
            // Some from all over, in no order.
            for i in 0..all.len().min(300) {
                if start.elapsed().as_secs() > 30 {
                    break;
                }
                let w = &all[i * 7919 % all.len()];
                let once = Instant::now();
                let answer = match files.picture(&w.path, w.size, w.modified) {
                    Ok(Some(data)) => match decode(&data) {
                        Some(p) => {
                            format!("{} x {}", p.width() / 100 * 100, p.height() / 100 * 100)
                        }
                        None => format!("not understood: {:02x?}", &data[..data.len().min(4)]),
                    },
                    Ok(None) => "none".into(),
                    Err(e) => e,
                };
                times.push(once.elapsed().as_secs_f32());
                if i < 40 {
                    let sure = files.sure(&w.path, w.size, w.modified).unwrap();
                    *found
                        .entry(("to delete".into(), format!("{:?}", sure.map(|_| "sure"))))
                        .or_insert(0) += 1;
                }
                let end = w.path.rsplit('.').next().unwrap().to_lowercase();
                *found.entry((end, answer)).or_insert(0) += 1;
            }
            println!("{} of {} photos: {found:#?}", times.len(), all.len());
            println!("the first one: {:.2} s", times[0]);
            times.sort_by(f32::total_cmp);
            let (middle, worst) = (times[times.len() / 2], times[times.len() - 1]);
            println!("middle {middle:.2} s, worst {worst:.2} s");
        }
    }

    #[test]
    fn both_ways_read_the_same() {
        let (quick, few) = all(&phone());
        let sizes: Vec<_> = quick.iter().map(|(p, s)| (p.as_str(), *s)).collect();
        assert_eq!(
            sizes,
            [
                ("/DCIM/Camera/a.jpg", 3_000_000),
                ("/DCIM/Camera/b.mp4", 6 * GB),
                ("/DCIM/Camera/c.mp4", FULL),
                ("/Music/ñandú/song.mp3", 5_000_000),
                ("/notes.txt", 12),
            ]
        );
        // The fast way does not depend on how many files there are.
        let names: Vec<_> = (0..500).map(|i| format!("DCIM/Camera/{i}.jpg")).collect();
        let many: Vec<_> = names.iter().map(|n| (n.as_str(), 1000)).collect();
        let (found, asked) = all(&Phone::new(&many));
        assert_eq!(found.len(), 500);
        assert!(asked < few + 10, "{asked}");
        for way in [
            // It never said that it could, or it says so and it cannot.
            Way::Unknown,
            Way::Answers(0x2005),
            Way::Answers(0xa807),
            Way::Answers(0xa808),
            Way::Answers(0x2002),
            // It is not true, or it cannot be understood.
            Way::OnlyItself,
            Way::HalfOfThem,
            Way::Cut,
            Way::Noise,
            Way::Silence,
        ] {
            let slow = phone();
            slow.change(|p| p.way = way);
            assert_eq!(all(&slow).0, quick, "{way:?}");
        }
        // What it says once is not asked for each folder.
        let slow = Phone::new(&many);
        slow.change(|p| p.way = Way::Answers(0x2005));
        assert!(all(&slow).1 > 500);
        assert_eq!(slow.count(DETAILS), 1);
    }

    #[test]
    fn a_folder_that_cannot_be_read_does_not_stop_the_rest() {
        for way in [Way::Good, Way::Unknown] {
            let phone = phone();
            phone.change(|p| {
                p.way = way;
                p.closed = Some("Camera");
            });
            let (found, _) = all(&phone);
            let names: Vec<_> = found.iter().map(|(p, _)| p.as_str()).collect();
            assert_eq!(names, ["/Music/ñandú/song.mp3", "/notes.txt"]);
        }
    }

    #[test]
    fn deletes_one_file_and_nothing_else() {
        let path = "Internal shared storage/DCIM/Camera/a.jpg";
        for way in [Way::Good, Way::Unknown] {
            let phone = phone();
            phone.change(|p| p.way = way);
            let mut files = Files::new(phone.clone()).unwrap();
            let date = made_up::NOW as u32 + phone.handle("a.jpg");
            let all = phone.files();
            // It is not there, it is another one, or it is a folder.
            for (path, size, date) in [
                (path, 3_000_001, date),
                (path, 3_000_000, date + 1),
                ("Internal shared storage/DCIM/Camera/z.jpg", 3_000_000, date),
                ("Internal shared storage/DCIM/a.jpg", 3_000_000, date),
                ("SD card/DCIM/Camera/a.jpg", 3_000_000, date),
                ("Internal shared storage/DCIM/Camera", 0, 0),
                ("Internal shared storage", 0, 0),
                ("", 0, 0),
            ] {
                let answer = files.delete(path, size, date).unwrap();
                assert!(answer.unwrap_err().contains("Scan again"), "{path}");
            }
            // Two with the same name: nobody knows which one.
            let b = phone.handle("b.mp4");
            phone.change(|p| p.rename(b, "a.jpg"));
            assert!(files.delete(path, 3_000_000, date).unwrap().is_err());
            phone.change(|p| p.rename(b, "b.mp4"));
            assert_eq!(phone.files(), all);
            assert_eq!(phone.count(DELETE), 0);

            assert_eq!(files.delete(path, 3_000_000, date), Ok(Ok(())));
            let mut left = all.clone();
            left.retain(|name| name != "a.jpg");
            assert_eq!(phone.files(), left);
            assert_eq!(phone.count(DELETE), 1);
            // Once is enough.
            assert!(files.delete(path, 3_000_000, date).unwrap().is_err());
            assert_eq!(phone.count(DELETE), 1);
        }
    }

    #[test]
    fn says_why_a_file_was_not_deleted() {
        let path = "Internal shared storage/notes.txt";
        for (bin, words) in [
            (Bin::Unknown, "does not let a computer do it"),
            (Bin::Answers(0x200f), "does not allow it, 0x200f"),
            (Bin::Lies, "it is still there"),
        ] {
            let phone = phone();
            phone.change(|p| p.bin = bin);
            let mut files = Files::new(phone.clone()).unwrap();
            let date = made_up::NOW as u32 + phone.handle("notes.txt");
            let why = files.delete(path, 12, date).unwrap().unwrap_err();
            assert!(why.contains(words), "{why}");
            // Unplugged at any moment, it is not known.
            phone.change(|p| p.bin = Bin::Good);
            let before = phone.asked();
            let mut files = Files::new(phone.clone()).unwrap();
            assert_eq!(files.delete(path, 12, date), Ok(Ok(())));
            let many = phone.asked() - before;
            for left in 1..many {
                let phone = self::phone();
                phone.change(|p| p.left = Some(left));
                let mut files = Files::new(phone).unwrap();
                assert!(files.delete(path, 12, date).is_err(), "{left} of {many}");
            }
        }
    }

    #[test]
    fn a_picture_is_of_the_same_file() {
        let phone = phone();
        let mut files = Files::new(phone.clone()).unwrap();
        let path = "Internal shared storage/DCIM/Camera/a.jpg";
        let at = phone.handle("a.jpg");
        let date = made_up::NOW as u32 + at;
        let picture = files.picture(path, 3_000_000, date).unwrap();
        assert_eq!(picture, Some(made_up::picture()));
        // The next one is quick: what is in the folder is known.
        let before = phone.asked();
        assert!(files.picture(path, 3_000_000, date).unwrap().is_some());
        assert!(phone.asked() - before < 6);
        for (path, size, date) in [
            (path, 3_000_001, date),
            (path, 3_000_000, date + 1),
            ("Internal shared storage/DCIM/Camera/z.jpg", 3_000_000, date),
            ("SD card/DCIM/Camera/a.jpg", 3_000_000, date),
            ("/DCIM/Camera/a.jpg", 3_000_000, date),
            ("", 0, 0),
        ] {
            assert_eq!(files.picture(path, size, date), Ok(None), "{path}");
        }
        // Its number is of another file now.
        phone.change(|p| p.rename(at, "other.jpg"));
        assert_eq!(files.picture(path, 3_000_000, date), Ok(None));
        // It does not have a picture of everything.
        phone.change(|p| p.rename(at, "a.mp4"));
        let path = "Internal shared storage/DCIM/Camera/a.mp4";
        assert_eq!(files.picture(path, 3_000_000, date), Ok(None));
    }

    #[test]
    fn a_part_is_of_the_same_file() {
        let phone = phone();
        let mut files = Files::new(phone.clone()).unwrap();
        let path = "Internal shared storage/DCIM/Camera/b.mp4";
        let at = phone.handle("b.mp4");
        let (size, date) = (phone.size("b.mp4"), made_up::NOW as u32 + at);
        let inside = |from: u64, many: u64| {
            let all = from..size.min(from + many);
            Some(all.map(|i| made_up::inside(at, i)).collect::<Vec<_>>())
        };
        assert!(size > FULL, "it does not fit in the numbers of before");
        for from in [0, 1000, FULL + 5, size - 10, size] {
            let part = files.part(path, size, date, from, 64).unwrap();
            assert_eq!(part, inside(from, 64), "{from}");
        }
        // After the first one, each part is only one question.
        let before = phone.asked();
        assert!(files.part(path, size, date, 64, 64).unwrap().is_some());
        assert_eq!(phone.asked() - before, 1);
        for (size, date) in [(size - 1, date), (size, date + 1)] {
            assert_eq!(files.part(path, size, date, 0, 64), Ok(None));
        }
        // An older one reaches as far as it can.
        phone.change(|p| p.big = false);
        let mut files = Files::new(phone.clone()).unwrap();
        assert_eq!(files.part(path, size, date, 9, 64).unwrap(), inside(9, 64));
        assert_eq!(files.part(path, size, date, FULL + 5, 64), Ok(None));
        // It is deleted in between.
        phone.change(|p| p.remove("b.mp4"));
        assert_eq!(files.part(path, size, date, 0, 64), Ok(None));
    }

    #[test]
    fn a_phone_that_only_charges_is_not_ready() {
        let phone = phone();
        let mut files = Files::new(phone.clone()).unwrap();
        assert_eq!(files.ready(), Ok(true));
        assert_eq!(files.name(), Ok("Ana's phone".into()));
        phone.change(|p| p.locked = true);
        assert_eq!(files.ready(), Ok(false));
        assert_eq!(files.stores(), Ok(vec![]));
        phone.change(|p| p.locked = false);
        assert_eq!(files.ready(), Ok(true));
        // The mode for cameras has neither of them.
        phone.change(|p| p.extension = "");
        assert_eq!(Files::new(phone.clone()).unwrap().ready(), Ok(true));
        phone.change(|p| p.kind = 0);
        assert_eq!(Files::new(phone.clone()).unwrap().ready(), Ok(false));
        phone.change(|p| p.left = Some(0));
        assert!(files.ready().is_err());
    }

    #[test]
    fn two_cards_with_the_same_name_are_told_apart() {
        let phone = phone();
        // The last one is a place without a card.
        phone.change(|p| p.stores.extend([0x2_0001, 0x3_0001, 0x4_0000]));
        let stores = Files::new(phone).unwrap().stores().unwrap();
        let names: Vec<_> = stores.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Internal shared storage", "SD card", "SD card 2"]);
    }

    #[test]
    fn what_cannot_be_understood_is_nothing() {
        for size in 0..300 {
            let data = vec![255; size];
            assert_eq!(About::read(&data), None);
            assert_eq!(column(&data, NAME), None);
            assert_eq!(list(&mut &*data, 4), None);
            let store = Store::read(1, &data);
            assert!(store.is_none_or(|s| s.free <= s.total));
        }
        // When Android does not know the space of a card, it says -1.
        let lost = [vec![255; 26], text("SD card")].concat();
        let lost = Store::read(1, &lost).unwrap();
        assert_eq!((&*lost.name, lost.total, lost.free), ("SD card", 0, 0));
        // Each type of number, a list in the middle and the words at the end.
        let mut data = 7u32.to_le_bytes().to_vec();
        for (kind, bytes) in [(2u16, 1), (4, 2), (6, 4), (8, 8), (10, 16)] {
            data.extend(u32::from(kind).to_le_bytes());
            data.extend((SIZE as u16).to_le_bytes());
            data.extend(kind.to_le_bytes());
            data.push(9);
            data.extend(vec![0; bytes - 1]);
        }
        data.extend(11u32.to_le_bytes());
        data.extend((SIZE as u16).to_le_bytes());
        data.extend(0x4004u16.to_le_bytes());
        data.extend(2u32.to_le_bytes());
        data.extend([1; 4]);
        data.extend(12u32.to_le_bytes());
        data.extend((NAME as u16).to_le_bytes());
        data.extend([255; 2]);
        data.extend(text("ñ"));
        let sizes = column(&data, SIZE).unwrap();
        assert_eq!(sizes.len(), 6);
        assert!(
            [2, 4, 6, 8, 10]
                .iter()
                .all(|n| sizes[n] == Value::Number(9))
        );
        let names = column(&data, NAME).unwrap();
        assert_eq!(names[&12], Value::Words("ñ".into()));
        for cut in 0..data.len() {
            assert_eq!(column(&data[..cut], NAME), None);
        }
    }
}
