//! What a photo or a video looks like. The phone keeps a small picture of each one, already as a JPEG.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use idevice::{
    IdeviceError,
    afc::{AfcClient, opcode::AfcFopenMode},
    provider::UsbmuxdProvider,
};
use tokio::{sync::Notify, time::sleep};

use crate::{
    phone::{Redraw, info, list, open},
    sort::{CAMERA, MEDIA, is_video},
    tree::{Id, Kind, Tree},
};

const THUMBNAILS: &str = "/PhotoData/Thumbnails/V2";
/// The pictures that stay in memory.
const MOST: usize = 80;

/// A file of the camera roll. With its size and its date, to know that it is the same one.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Wanted {
    /// On an iPhone, it starts inside of the folder `Media`. On an Android, with the name of the storage.
    pub path: String,
    pub size: u64,
    pub modified: u32,
}

impl Wanted {
    pub fn new(tree: &Tree, id: Id) -> Option<Self> {
        let n = &tree[id];
        if n.files != 1 || !n.children.is_empty() {
            return None;
        }
        let place = tree.places(id).pop()?;
        let path = if place.starts_with('/') {
            place.starts_with(CAMERA).then(|| &place[MEDIA.len()..])?
        } else {
            matches!(n.kind, Kind::Photos | Kind::Video).then_some(&*place)?
        };
        Some(Self {
            path: path.into(),
            size: n.size,
            modified: n.modified,
        })
    }
}

/// One file of any kind on an Android, if it is only one and it is known where it is.
pub fn file(tree: &Tree, id: Id) -> Option<Wanted> {
    let n = &tree[id];
    let mut places = tree.places(id);
    let one = n.files == 1 && n.children.is_empty() && places.len() == 1;
    Some(Wanted {
        path: places.pop().filter(|at| one && !at.starts_with('/'))?,
        size: n.size,
        modified: n.modified,
    })
}

/// Between the window and the thread that talks to the phone.
#[derive(Default)]
pub struct Desk {
    wanted: Mutex<Vec<Wanted>>,
    ring: Notify,
    found: Mutex<Vec<(Wanted, Option<ColorImage>)>>,
}

fn lock<T>(x: &Mutex<T>) -> MutexGuard<'_, T> {
    x.lock().unwrap_or_else(|e| e.into_inner())
}

impl Desk {
    /// Changes what is wanted: what is not looked at any more is not worth bringing.
    fn ask(&self, wanted: Vec<Wanted>) {
        let mut now = lock(&self.wanted);
        if *now != wanted {
            *now = wanted;
            self.ring.notify_one();
        }
    }

    pub async fn next(&self) -> Wanted {
        loop {
            let first = lock(&self.wanted).first().cloned();
            match first {
                Some(w) => return w,
                None => self.ring.notified().await,
            }
        }
    }

    pub fn give(&self, wanted: Wanted, picture: Option<ColorImage>) {
        lock(&self.wanted).retain(|w| *w != wanted);
        lock(&self.found).push((wanted, picture));
    }

    #[cfg(test)]
    pub fn wanted(&self) -> Vec<Wanted> {
        lock(&self.wanted).clone()
    }

    #[cfg(test)]
    pub fn want(&self, wanted: Wanted) {
        self.ask(vec![wanted]);
    }

    #[cfg(test)]
    pub fn found(&self) -> Vec<(Wanted, Option<ColorImage>)> {
        lock(&self.found).drain(..).collect()
    }
}

/// The pictures that the window has.
pub struct Album {
    desk: Arc<Desk>,
    known: RefCell<HashMap<Wanted, Option<TextureHandle>>>,
    /// What was looked for in this frame and is not here yet.
    missing: RefCell<Vec<Wanted>>,
    plugged: Cell<bool>,
}

pub enum Picture {
    Ready(TextureHandle),
    Waiting,
    /// Why it cannot be shown.
    Nothing(&'static str),
}

impl Album {
    pub fn new(desk: Arc<Desk>) -> Self {
        Self {
            desk,
            known: RefCell::default(),
            missing: RefCell::default(),
            plugged: Cell::new(false),
        }
    }

    /// At the start of each frame.
    pub fn receive(&self, ctx: &Context, plugged: bool) {
        self.plugged.set(plugged);
        let mut known = self.known.borrow_mut();
        for (wanted, picture) in lock(&self.desk.found).drain(..) {
            if known.len() >= MOST {
                known.clear();
            }
            let options = TextureOptions::LINEAR;
            let picture = picture.map(|p| ctx.load_texture(&wanted.path, p, options));
            known.insert(wanted, picture);
        }
    }

    /// At the end of each frame.
    pub fn ask(&self) {
        self.desk.ask(self.missing.take());
    }

    pub fn get(&self, wanted: &Wanted) -> Picture {
        match self.known.borrow().get(wanted) {
            Some(Some(picture)) => Picture::Ready(picture.clone()),
            Some(None) => Picture::Nothing("This phone has no picture of it."),
            None if !self.plugged.get() => Picture::Nothing("Plug the phone in to see it."),
            None => {
                let mut missing = self.missing.borrow_mut();
                if !missing.contains(wanted) {
                    missing.push(wanted.clone());
                }
                Picture::Waiting
            }
        }
    }
}

/// Brings what the window wants, one at a time, while the iPhone is plugged in.
pub async fn serve(provider: UsbmuxdProvider, desk: Arc<Desk>, redraw: Redraw) {
    let mut line = None;
    loop {
        let wanted = desk.next().await;
        let found = async {
            let afc = match &mut line {
                Some(afc) => afc,
                None => line.insert(open::<AfcClient>(&provider).await?),
            };
            find(afc, &wanted).await
        };
        match found.await {
            Ok(picture) => {
                desk.give(wanted, picture);
                redraw();
            }
            // If it is still wanted, it is tried again with a new connection.
            Err(_) => {
                line = None;
                sleep(Duration::from_millis(500)).await;
            }
        }
    }
}

/// If the file is on the iPhone, and it is the same one.
pub async fn still(afc: &mut AfcClient, wanted: &Wanted) -> Result<bool, IdeviceError> {
    let now = info(afc, &wanted.path).await?;
    Ok(now.is_some_and(|i| i.space() == wanted.size && i.date() == wanted.modified))
}

pub async fn find(
    afc: &mut AfcClient,
    wanted: &Wanted,
) -> Result<Option<ColorImage>, IdeviceError> {
    if !still(afc, wanted).await? {
        return Ok(None);
    }
    let mut names = vec![wanted.path.clone()];
    if is_video(&wanted.path)
        && let Some((base, _)) = wanted.path.rsplit_once('.')
    {
        // The part of a Live Photo that moves has no picture: the photo has it.
        names.extend(["HEIC", "JPG", "JPEG", "PNG"].map(|end| format!("{base}.{end}")));
    }
    for name in names {
        let mut inside = list(afc, &format!("{THUMBNAILS}{name}")).await?;
        // There is just one, called 5005.JPG. If there were more, the last name is the biggest.
        inside.retain(|n| n.to_ascii_uppercase().ends_with(".JPG"));
        inside.sort_unstable();
        let Some(path) = inside.pop() else { continue };
        let mut file = match afc.open(path, AfcFopenMode::RdOnly).await {
            Ok(file) => file,
            Err(IdeviceError::Afc(_)) => continue,
            Err(e) => return Err(e),
        };
        let data = file.read_entire().await?;
        file.close().await?;
        return Ok(decode(&data));
    }
    Ok(None)
}

pub fn decode(data: &[u8]) -> Option<ColorImage> {
    let picture = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?;
    let picture = picture.to_rgb8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(ColorImage::from_rgb(size, picture.as_raw()))
}
