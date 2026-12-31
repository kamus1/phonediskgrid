//! The camera mode of the iPhone (PTP), where iOS lets a computer delete a photo and keeps the Photos app in
//! order. Everything here is about one photo: finding it without a doubt, and asking for it to be deleted.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::{Local, NaiveDateTime, TimeZone};

use crate::sort::is_video;

const SHORT: Duration = Duration::from_secs(10);
/// Deleting a big video, or asking for all that there is.
const LONG: Duration = Duration::from_secs(60);
/// The iPhone takes a moment to show its photos after opening a session.
const READY_WAIT: Duration = Duration::from_secs(20);
/// In seconds: each one rounds the dates in its own way.
const SAME_MOMENT: i64 = 2;

const OPEN: u16 = 0x1002;
const CLOSE: u16 = 0x1003;
const STORES: u16 = 0x1004;
const LIST: u16 = 0x1007;
const ABOUT: u16 = 0x1008;
const DELETE: u16 = 0x100b;

const OK: u16 = 0x2001;
const ALREADY_OPEN: u16 = 0x201e;
const FOLDER: u16 = 0x3001;
/// Instead of a folder, what is outside of all of them.
const TOP: u32 = u32::MAX;

/// What goes to the iPhone and comes from it.
pub trait Line {
    fn send(&mut self, data: &[u8]) -> Result<(), String>;
    fn receive(&mut self, wait: Duration) -> Result<Vec<u8>, String>;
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
    format: u16,
    size: u64,
    name: String,
    /// When it was taken and when it was changed, in seconds.
    dates: [Option<i64>; 2],
}

impl Thing {
    fn read(handle: u32, data: &[u8]) -> Option<Self> {
        let format = u16::from_le_bytes(data.get(4..6)?.try_into().ok()?);
        let size = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?).into();
        let mut rest = data.get(52..)?;
        let mut next = || {
            let (&long, after) = rest.split_first()?;
            let bytes = after.get(..usize::from(long) * 2)?;
            rest = &after[bytes.len()..];
            let (units, _) = bytes.as_chunks::<2>();
            let units: Vec<u16> = units.iter().map(|c| u16::from_le_bytes(*c)).collect();
            Some(
                String::from_utf16_lossy(&units)
                    .trim_end_matches('\0')
                    .to_owned(),
            )
        };
        Some(Self {
            handle,
            format,
            size,
            name: next()?,
            dates: [(); 2].map(|()| moment(next()?.get(..15)?, "%Y%m%dT%H%M%S")),
        })
    }
}

/// The dates have the time of where the iPhone is, or was.
fn moment(date: &str, shape: &str) -> Option<i64> {
    let date = NaiveDateTime::parse_from_str(date, shape).ok()?;
    Some(Local.from_local_datetime(&date).earliest()?.timestamp())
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

pub struct Camera<'a, L> {
    line: L,
    known: &'a mut Known,
    turn: u32,
    rest: Vec<u8>,
}

impl<'a, L: Line> Camera<'a, L> {
    fn open(line: L, known: &'a mut Known) -> Result<Self, String> {
        let mut me = Self {
            line,
            known,
            turn: 0,
            rest: vec![],
        };
        let mut answer = me.ask(OPEN, &[1], SHORT)?.0;
        if answer == ALREADY_OPEN {
            // Somebody left without closing it.
            me.ask(CLOSE, &[], SHORT)?;
            answer = me.ask(OPEN, &[1], SHORT)?.0;
        }
        if answer == OK {
            Ok(me)
        } else {
            Err(format!("the camera mode did not start, {answer:#x}"))
        }
    }

    /// The answer of the iPhone, and the data that came with it.
    fn ask(&mut self, what: u16, about: &[u32], wait: Duration) -> Result<(u16, Vec<u8>), String> {
        // To open a session the number has to be 0.
        self.turn = if what == OPEN { 0 } else { self.turn + 1 };
        let mut data = ((12 + 4 * about.len()) as u32).to_le_bytes().to_vec();
        data.extend(1u16.to_le_bytes());
        data.extend(what.to_le_bytes());
        data.extend(self.turn.to_le_bytes());
        data.extend(about.iter().flat_map(|n| n.to_le_bytes()));
        self.line.send(&data)?;
        let mut found = vec![];
        loop {
            let (kind, code, turn, data) = self.next(wait)?;
            match kind {
                // What is left from before is not for this question.
                _ if turn != self.turn => {}
                2 => found = data,
                3 => return Ok((code, found)),
                _ => {}
            }
        }
    }

    /// The next whole message. It can come in several pieces, or two in the same one.
    fn next(&mut self, wait: Duration) -> Result<(u16, u16, u32, Vec<u8>), String> {
        loop {
            if let Some(head) = self.rest.first_chunk::<12>() {
                let four =
                    |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
                let two = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
                let (size, kind, code, turn) = (four(0) as usize, two(4), two(6), four(8));
                if size < 12 {
                    return Err("the iPhone sent something that cannot be understood".into());
                }
                if self.rest.len() >= size {
                    let left = self.rest.split_off(size);
                    let message = std::mem::replace(&mut self.rest, left);
                    return Ok((kind, code, turn, message[12..].to_vec()));
                }
            }
            let more = self.line.receive(wait)?;
            self.rest.extend(more);
        }
    }

    fn numbers(&mut self, what: u16, about: &[u32]) -> Result<Vec<u32>, String> {
        let (answer, data) = self.ask(what, about, LONG)?;
        if answer != OK {
            return Err(format!("the iPhone answered {answer:#x}"));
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
            return Err(format!(
                "the iPhone does not allow it, {answer:#x}. With iCloud Photos on, it may only be possible \
                 on the iPhone"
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

fn delete_with(line: impl Line, photo: &Sought, known: &mut Known) -> Result<(), String> {
    let mut camera = Camera::open(line, known)?;
    let result = camera.delete(photo);
    let _ = camera.ask(CLOSE, &[], SHORT);
    result
}

#[cfg(all(test, target_os = "linux"))]
pub use usb::rehearse;
#[cfg(target_os = "linux")]
pub use usb::{AVAILABLE, delete};

/// It needs what each system has for cameras.
#[cfg(not(target_os = "linux"))]
pub const AVAILABLE: bool = false;

#[cfg(not(target_os = "linux"))]
pub fn delete(_udid: &str, _photo: &Sought, _known: &mut Known) -> Result<(), String> {
    Err("it cannot be done from this computer".into())
}

#[cfg(target_os = "linux")]
mod usb {
    use std::time::Duration;

    use nusb::{
        Endpoint, ErrorKind, Interface, MaybeFuture,
        transfer::{Buffer, Bulk, Direction, In, Out, TransferError},
    };

    use super::{Known, Line, Sought, delete_with};

    const APPLE: u16 = 0x05ac;
    /// What the USB rules say that a camera is.
    const CAMERA: (u8, u8, u8) = (6, 1, 1);
    const PIECE: usize = 64 * 1024;

    pub const AVAILABLE: bool = true;

    /// Everything but deleting it.
    #[cfg(test)]
    pub fn rehearse(udid: &str, photo: &Sought, known: &mut Known) -> Result<(), String> {
        let mut camera = super::Camera::open(open(udid)?, known)?;
        let found = camera.find(photo).map(|_| ());
        camera.ask(super::CLOSE, &[], super::SHORT)?;
        found
    }

    struct Usb {
        out: Endpoint<Bulk, Out>,
        back: Endpoint<Bulk, In>,
        _interface: Interface,
    }

    /// Finds the photo on that iPhone and deletes it. The reason, if it was not deleted.
    pub fn delete(udid: &str, photo: &Sought, known: &mut Known) -> Result<(), String> {
        delete_with(open(udid)?, photo, known)
    }

    fn open(udid: &str) -> Result<Usb, String> {
        let words = |e: nusb::Error| {
            match e.kind() {
            ErrorKind::Busy => {
                "another program is using its camera mode. Eject it in the file manager and try again".into()
            }
            ErrorKind::PermissionDenied => "this computer does not let the camera mode be used".into(),
            _ => e.to_string(),
        }
        };
        let plain = |s: &str| s.replace('-', "").to_lowercase();
        let mut all = nusb::list_devices().wait().map_err(words)?;
        let phone = all
            .find(|d| {
                let serial = d.serial_number().map(|s| plain(s.trim_matches('\0')));
                d.vendor_id() == APPLE && serial == Some(plain(udid))
            })
            .ok_or("the iPhone is not plugged in")?;
        let phone = phone.open().wait().map_err(words)?;
        let missing = "it does not have a camera mode now";
        let setup = phone.active_configuration().map_err(|_| missing)?;
        let camera = setup
            .interface_alt_settings()
            .find(|i| (i.class(), i.subclass(), i.protocol()) == CAMERA)
            .ok_or(missing)?;
        let bulk = |way: Direction| {
            let mut all = camera.endpoints();
            let found = all.find(|e| {
                e.transfer_type() == nusb::descriptors::TransferType::Bulk && e.direction() == way
            });
            found.map(|e| e.address()).ok_or(missing)
        };
        let (out, back) = (bulk(Direction::Out)?, bulk(Direction::In)?);
        let number = camera.interface_number();
        let interface = phone.claim_interface(number).wait().map_err(words)?;
        Ok(Usb {
            out: interface.endpoint(out).map_err(words)?,
            back: interface.endpoint(back).map_err(words)?,
            _interface: interface,
        })
    }

    fn words(e: TransferError) -> String {
        match e {
            TransferError::Cancelled => "it takes too long to answer".into(),
            TransferError::Disconnected => "it was unplugged".into(),
            other => other.to_string(),
        }
    }

    impl Line for Usb {
        fn send(&mut self, data: &[u8]) -> Result<(), String> {
            let sent = self.out.transfer_blocking(Buffer::from(data), super::SHORT);
            sent.status.map_err(words)
        }

        fn receive(&mut self, wait: Duration) -> Result<Vec<u8>, String> {
            let got = self.back.transfer_blocking(Buffer::new(PIECE), wait);
            got.status.map_err(words)?;
            Ok(got.buffer.into_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const NOW: i64 = 1_798_700_000;

    fn delete_with(line: impl Line, photo: &Sought) -> Result<(), String> {
        super::delete_with(line, photo, &mut Known::new())
    }

    /// An iPhone that only knows how to answer the camera mode.
    struct Fake {
        things: Vec<Thing>,
        /// The folder of each one.
        inside: Vec<u32>,
        answers: VecDeque<u8>,
        deleted: Vec<u32>,
        asked: usize,
        /// What it answers to a deletion.
        says: u16,
        /// If deleting a photo takes the part that moves with it.
        whole: bool,
        /// Changes this one right before it is asked about for the second time.
        restless: Option<u32>,
        seen: Vec<u32>,
        open: bool,
        left_open: bool,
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
                answers: VecDeque::new(),
                deleted: vec![],
                asked: 0,
                says: OK,
                whole: true,
                restless: None,
                seen: vec![],
                open: false,
                left_open: false,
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

        fn say(&mut self, kind: u16, code: u16, turn: u32, data: &[u8]) {
            self.answers.extend((12 + data.len() as u32).to_le_bytes());
            self.answers.extend(kind.to_le_bytes());
            self.answers.extend(code.to_le_bytes());
            self.answers.extend(turn.to_le_bytes());
            self.answers.extend(data);
        }

        fn names(&self) -> Vec<&str> {
            let all = self
                .things
                .iter()
                .filter(|t| self.deleted.contains(&t.handle));
            all.map(|t| &*t.name).collect()
        }
    }

    impl Line for &mut Fake {
        fn send(&mut self, data: &[u8]) -> Result<(), String> {
            let four = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
            let (what, turn) = ((four(4) >> 16) as u16, four(8));
            assert_eq!(four(0) as usize, data.len());
            let numbers = |all: Vec<u32>| {
                let all = std::iter::once(all.len() as u32).chain(all);
                all.flat_map(u32::to_le_bytes).collect::<Vec<u8>>()
            };
            let mut answer = OK;
            match what {
                OPEN if self.left_open => {
                    self.left_open = false;
                    answer = ALREADY_OPEN;
                }
                OPEN => {
                    assert_eq!(turn, 0);
                    self.open = true;
                }
                CLOSE => self.open = false,
                STORES => self.say(2, what, turn, &numbers(vec![7])),
                LIST => {
                    assert_eq!((four(12), four(16)), (7, 0));
                    let all = self.things.iter().zip(&self.inside);
                    let all =
                        all.filter(|(t, at)| **at == four(20) && !self.deleted.contains(&t.handle));
                    let all = numbers(all.map(|(t, _)| t.handle).collect());
                    self.say(2, what, turn, &all);
                }
                ABOUT => {
                    self.asked += 1;
                    let handle = four(12);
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
                            self.say(2, what, turn, &about);
                        }
                        None => answer = 0x2009,
                    }
                }
                DELETE => {
                    answer = self.says;
                    if answer == OK {
                        self.deleted.push(four(12));
                        let name = self.things[four(12) as usize - 100].name.clone();
                        let pair = |t: &&Thing| self.whole && stem(&t.name) == stem(&name);
                        let pair: Vec<_> =
                            self.things.iter().filter(pair).map(|t| t.handle).collect();
                        self.deleted.extend(pair);
                    }
                }
                other => panic!("nobody has to ask for {other:#x}"),
            }
            self.say(3, answer, turn, &[]);
            Ok(())
        }

        /// In pieces that do not match the messages, like the real one.
        fn receive(&mut self, _wait: Duration) -> Result<Vec<u8>, String> {
            let some = self.answers.len().min(37);
            if some == 0 {
                return Err("it does not answer".into());
            }
            Ok(self.answers.drain(..some).collect())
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
            assert!(!phone.open, "the session is closed");
        }
        // It does not ask about the photos of the other months.
        let mut phone = Fake::new(&photos);
        phone.left_open = true;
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
            assert!(!phone.open);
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
        super::delete_with(&mut phone, &photo("IMG_7.HEIC", NOW), &mut known).unwrap();
        assert_eq!(phone.asked, 1 + 50 + 1);
        super::delete_with(&mut phone, &photo("IMG_8.HEIC", NOW), &mut known).unwrap();
        assert_eq!(phone.asked, 52 + 1);
        assert_eq!(phone.names(), ["IMG_7.JPG", "IMG_8.JPG"]);

        // The numbers mean something else now: nothing is deleted until it reads them again.
        phone.things[10].name = "IMG_50.JPG".into();
        phone.things[20].name = "IMG_9.JPG".into();
        let ninth = photo("IMG_9.HEIC", NOW);
        assert!(super::delete_with(&mut phone, &ninth, &mut known).is_err());
        assert_eq!(phone.names().len(), 2);
        super::delete_with(&mut phone, &ninth, &mut known).unwrap();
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
    fn what_cannot_be_understood_is_an_error() {
        struct Noise(Vec<Vec<u8>>);
        impl Line for Noise {
            fn send(&mut self, _: &[u8]) -> Result<(), String> {
                Ok(())
            }
            fn receive(&mut self, _: Duration) -> Result<Vec<u8>, String> {
                self.0.pop().ok_or("it does not answer".into())
            }
        }
        for noise in [
            vec![],
            vec![vec![0; 40]],
            vec![vec![255; 40]],
            vec![vec![], vec![3]],
        ] {
            assert!(delete_with(Noise(noise), &photo("IMG_1.HEIC", NOW)).is_err());
        }
        assert_eq!(Thing::read(1, &[1; 52]), None);
        assert_eq!(Thing::read(1, &[200; 80]), None);
    }
}
