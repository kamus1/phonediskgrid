//! An Android phone that does not exist, for the tests. It answers what a real one would, and all that can go wrong.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::{Local, TimeZone};

use super::*;

pub const NOW: i64 = 1_798_700_000;
const INSIDE: u32 = 0x1_0001;
const CARD: u32 = 0x2_0001;
/// What the apps and the system take, that it does not show.
pub const HIDDEN: u64 = 20_000_000_000;
pub const TOTAL: u64 = 110_000_000_000;

/// What it does when it is asked for a whole folder.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Good,
    /// It never said that it could.
    Unknown,
    Answers(u16),
    OnlyItself,
    HalfOfThem,
    Cut,
    Noise,
    Silence,
}

/// What it does when it is asked to delete something.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bin {
    Good,
    /// It never said that it could.
    Unknown,
    Answers(u16),
    /// It says yes, and does nothing.
    Lies,
}

struct Item {
    /// It was deleted.
    gone: bool,
    handle: u32,
    store: u32,
    inside: u32,
    folder: bool,
    name: String,
    size: u64,
}

pub struct State {
    items: Vec<Item>,
    pub stores: Vec<u32>,
    pub way: Way,
    pub bin: Bin,
    /// If it can give a part of the files that are very big.
    pub big: bool,
    /// How it says that it shows all of its files.
    pub kind: u32,
    pub extension: &'static str,
    /// It does not let this folder be read.
    pub closed: Option<&'static str>,
    /// It only charges.
    pub locked: bool,
    /// It does not answer for now, and says nothing.
    pub stuck: bool,
    /// The questions that it answers before it is unplugged.
    pub left: Option<usize>,
    asked: Vec<u16>,
}

/// All the copies are the same phone.
#[derive(Clone)]
pub struct Phone(Arc<Mutex<State>>);

pub fn text(words: &str) -> Vec<u8> {
    let units: Vec<u16> = words.encode_utf16().chain([0]).collect();
    let bytes = units.iter().flat_map(|u| u.to_le_bytes());
    std::iter::once(units.len() as u8).chain(bytes).collect()
}

fn numbers(all: &[u32]) -> Vec<u8> {
    let all = std::iter::once(all.len() as u32).chain(all.iter().copied());
    all.flat_map(u32::to_le_bytes).collect()
}

fn date(handle: u32) -> String {
    let at = Local.timestamp_opt(NOW + i64::from(handle), 0).unwrap();
    at.format("%Y%m%dT%H%M%S.0").to_string()
}

/// The small picture of each photo.
/// What a file has there.
pub fn inside(handle: u32, at: u64) -> u8 {
    (at * u64::from(handle) / 3) as u8
}

pub fn picture() -> Vec<u8> {
    let mut data = vec![];
    let picture = image::RgbImage::from_pixel(8, 6, image::Rgb([200, 80, 40]));
    let mut jpeg = image::codecs::jpeg::JpegEncoder::new(&mut data);
    jpeg.encode_image(&picture).unwrap();
    data
}

impl State {
    fn put(&mut self, store: u32, path: &str, size: u64) {
        let mut inside = TOP;
        let mut names = path.split('/').peekable();
        while let Some(name) = names.next() {
            let folder = names.peek().is_some();
            let same = |i: &&Item| (i.store, i.inside, i.name.as_str()) == (store, inside, name);
            if let Some(there) = self.items.iter().find(same) {
                inside = there.handle;
                continue;
            }
            let handle = self.items.len() as u32 + 1;
            self.items.push(Item {
                gone: false,
                handle,
                store,
                inside,
                folder,
                name: name.into(),
                size: if folder { 0 } else { size },
            });
            inside = handle;
        }
    }

    pub fn remove(&mut self, name: &str) {
        let item = self.items.iter_mut().find(|i| i.name == name);
        item.unwrap().gone = true;
    }

    pub fn rename(&mut self, handle: u32, name: &str) {
        self.items[handle as usize - 1].name = name.into();
    }

    fn kids(&self, folder: u32) -> Vec<&Item> {
        let all = self.items.iter();
        all.filter(|i| i.inside == folder && !i.gone).collect()
    }

    fn one(&self, handle: u32) -> &Item {
        &self.items[handle as usize - 1]
    }

    fn is_closed(&self, folder: u32) -> bool {
        folder != TOP && self.closed == Some(self.one(folder).name.as_str())
    }

    fn details(&self, about: &[u32]) -> Result<(u16, Vec<u8>), String> {
        let &[folder, 0, what, 0, 1] = about else {
            panic!("nobody has to ask for {about:?}");
        };
        let mut all = self.kids(folder);
        match self.way {
            Way::Unknown => panic!("it said that it cannot"),
            Way::Answers(no) => return Ok((no, vec![])),
            Way::Silence => return Err("it takes too long to answer".into()),
            Way::Noise => return Ok((OK, vec![255; 40])),
            Way::OnlyItself => all.clear(),
            Way::HalfOfThem => all.truncate(all.len() / 2),
            Way::Good | Way::Cut => {}
        }
        // Android says the folder too.
        all.push(self.one(folder));
        let mut data = (all.len() as u32).to_le_bytes().to_vec();
        for item in all {
            let (kind, value): (u16, _) = match what {
                KIND => (4, item.format().to_le_bytes().to_vec()),
                SIZE => (8, item.size.to_le_bytes().to_vec()),
                NAME => (0xffff, text(&item.name)),
                CHANGED => (0xffff, text(&date(item.handle))),
                other => panic!("nobody has to ask for {other:#x}"),
            };
            data.extend(item.handle.to_le_bytes());
            data.extend((what as u16).to_le_bytes());
            data.extend(kind.to_le_bytes());
            data.extend(value);
        }
        if self.way == Way::Cut {
            data.truncate(data.len() / 2);
        }
        Ok((OK, data))
    }

    fn answer(&mut self, what: u16, about: &[u32]) -> Result<(u16, Vec<u8>), String> {
        self.asked.push(what);
        match &mut self.left {
            Some(0) => return Err("it was unplugged".into()),
            Some(left) => *left -= 1,
            None => {}
        }
        let data = match what {
            WHO => {
                let mut can = vec![
                    WHO, STORES, STORE, LIST, ABOUT, PICTURE, SETTING, DETAIL, PART,
                ];
                can.extend(self.big.then_some(PART_OF_BIG));
                if self.way != Way::Unknown {
                    can.push(DETAILS);
                }
                if self.bin != Bin::Unknown {
                    can.push(DELETE);
                }
                let mut data = vec![0; 2];
                data.extend(self.kind.to_le_bytes());
                data.extend([0, 0]);
                data.extend(text(self.extension));
                data.extend([0, 0]);
                data.extend((can.len() as u32).to_le_bytes());
                data.extend(can.iter().flat_map(|c| c.to_le_bytes()));
                data.extend([1, 0, 0, 0, 5, 5].repeat(4));
                data.extend(["Google", "Pixel 8", "1.0", "1A2B"].map(text).concat());
                data
            }
            STORES if self.locked => numbers(&[]),
            STORES => numbers(&self.stores),
            STORE => {
                let store = about[0];
                let files = self.items.iter().filter(|i| i.store == store && !i.gone);
                let files: u64 = files.map(|i| i.size).sum();
                let (name, hidden) = match store {
                    INSIDE => ("Internal shared storage", HIDDEN),
                    _ => ("SD card", 0),
                };
                let mut data = vec![3, 0, 2, 0, 0, 0];
                data.extend(TOTAL.to_le_bytes());
                data.extend((TOTAL - files - hidden).to_le_bytes());
                data.extend([255; 4]);
                data.extend(text(name));
                data.extend(text(""));
                data
            }
            LIST => {
                let &[store, 0, folder] = about else {
                    panic!("nobody has to ask for {about:?}");
                };
                if self.is_closed(folder) {
                    return Ok((0x200f, vec![]));
                }
                let all = self.kids(folder).into_iter();
                let all: Vec<_> = all.filter(|i| i.store == store).collect();
                numbers(&all.iter().map(|i| i.handle).collect::<Vec<_>>())
            }
            ABOUT if self.one(about[0]).gone => return Ok((0x2009, vec![])),
            DELETE => {
                let &[handle, 0] = about else {
                    panic!("nobody has to ask for {about:?}");
                };
                match self.bin {
                    Bin::Good => {
                        let item = &mut self.items[handle as usize - 1];
                        assert!(!item.folder && !item.gone);
                        item.gone = true;
                    }
                    Bin::Lies => {}
                    Bin::Answers(no) => return Ok((no, vec![])),
                    Bin::Unknown => panic!("it said that it cannot"),
                }
                vec![]
            }
            ABOUT => {
                let item = self.one(about[0]);
                let mut data = vec![0; 52];
                data[4..6].copy_from_slice(&item.format().to_le_bytes());
                let size = u32::try_from(item.size).unwrap_or(u32::MAX);
                data[8..12].copy_from_slice(&size.to_le_bytes());
                data.extend(text(&item.name));
                data.extend(text(""));
                data.extend(text(&date(item.handle)));
                data
            }
            DETAIL => {
                assert_eq!(about[1], SIZE);
                self.one(about[0]).size.to_le_bytes().to_vec()
            }
            DETAILS if self.is_closed(about[0]) => return Ok((0x200f, vec![])),
            DETAILS => return self.details(about),
            PART | PART_OF_BIG => {
                let (&[handle, low], rest) = about.split_first_chunk().unwrap();
                let (high, many) = match rest {
                    &[many] if what == PART => (0, many),
                    &[high, many] if what == PART_OF_BIG => (high, many),
                    other => panic!("nobody has to ask for {other:?}"),
                };
                if self.one(handle).gone {
                    return Ok((0x2009, vec![]));
                }
                let at = u64::from(high) << 32 | u64::from(low);
                let end = self.one(handle).size.min(at + u64::from(many));
                (at..end).map(|i| inside(handle, i)).collect()
            }
            PICTURE if self.one(about[0]).name.ends_with(".jpg") => picture(),
            PICTURE => return Ok((0x2010, vec![])),
            SETTING => {
                assert_eq!(about, [PHONE_NAME]);
                text("Ana's phone")
            }
            other => panic!("nobody has to ask for {other:#x}"),
        };
        Ok((OK, data))
    }
}

impl Item {
    fn format(&self) -> u16 {
        if self.folder { FOLDER } else { 0x3000 }
    }
}

impl Phone {
    pub fn new(files: &[(&str, u64)]) -> Self {
        let mut state = State {
            items: vec![],
            stores: vec![INSIDE],
            way: Way::Good,
            bin: Bin::Good,
            big: true,
            kind: 6,
            extension: "microsoft.com: 1.0; android.com: 1.0;",
            closed: None,
            locked: false,
            stuck: false,
            left: None,
            asked: vec![],
        };
        for (path, size) in files {
            state.put(INSIDE, path, *size);
        }
        Self(Arc::new(Mutex::new(state)))
    }

    /// The same phone, with a memory card.
    pub fn with_card(self, files: &[(&str, u64)]) -> Self {
        self.change(|p| {
            p.stores.push(CARD);
            for (path, size) in files {
                p.put(CARD, path, *size);
            }
        });
        self
    }

    pub fn change<T>(&self, how: impl FnOnce(&mut State) -> T) -> T {
        how(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn asked(&self) -> usize {
        self.change(|p| p.asked.len())
    }

    pub fn count(&self, what: u16) -> usize {
        self.change(|p| p.asked.iter().filter(|w| **w == what).count())
    }

    /// The files that it has now.
    pub fn files(&self) -> Vec<String> {
        let there = |i: &&Item| !i.folder && !i.gone;
        self.change(|p| {
            let all = p.items.iter().filter(there);
            all.map(|i| i.name.clone()).collect()
        })
    }

    pub fn size(&self, name: &str) -> u64 {
        self.change(|p| p.items.iter().find(|i| i.name == name).unwrap().size)
    }

    pub fn handle(&self, name: &str) -> u32 {
        self.change(|p| p.items.iter().find(|i| i.name == name).unwrap().handle)
    }
}

impl Ask for Phone {
    fn ask(&mut self, what: u16, about: &[u32], _: Duration) -> Result<(u16, Vec<u8>), String> {
        while self.change(|p| p.stuck) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.change(|p| p.answer(what, about))
    }
}
