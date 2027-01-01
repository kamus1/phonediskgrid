//! The Android phones: the same window and the same orders as an iPhone, but asking in their own way.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use tokio::{
    sync::{mpsc::UnboundedReceiver, oneshot},
    time::sleep,
};

use super::{
    Cable, Doomed, Hands, Installed, Job, LOOK_EVERY, Order, What, Which, lock, not_deleted,
};
use crate::{
    android::{NOT_NOW, scan},
    camera::Ask,
    mtp::{Files, Place},
    pictures::decode,
    reader::{PART, Part},
    words::{say, t},
};

/// Telling each file would take longer than reading it.
const TELL_EVERY: Duration = Duration::from_millis(50);

/// What is known of the phone that is being read.
struct Served<'a, A> {
    place: &'a Place,
    this: &'a Which,
    /// It says it itself, and not the computer: what is deleted has to be of the one that was read.
    udid: String,
    line: &'a Line<A>,
    androids: &'a Androids<A>,
}

const UNPLUGGED: &str = "The phone was unplugged. Check the cable.";

type Errand<A> = Box<dyn FnOnce(&mut Files<A>) + Send>;

/// A phone, in a thread of its own: each question waits for its answer, and Windows wants them all from the same
/// thread. It says goodbye to the phone when nobody needs it any more.
struct Line<A> {
    errands: mpsc::Sender<Errand<A>>,
}

impl<A: Ask + 'static> Line<A> {
    async fn start(
        open: impl FnOnce() -> Result<A, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (errands, inbox) = mpsc::channel::<Errand<A>>();
        let (say, hear) = oneshot::channel();
        std::thread::spawn(move || {
            let mut files = match open().and_then(Files::new) {
                Ok(files) => files,
                Err(e) => {
                    let _ = say.send(Err(e));
                    return;
                }
            };
            let _ = say.send(Ok(()));
            while let Ok(errand) = inbox.recv() {
                errand(&mut files);
            }
        });
        let opened = hear.await.unwrap_or_else(|_| Err("it stopped".into()));
        opened.map(|()| Self { errands })
    }

    async fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Files<A>) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (say, hear) = oneshot::channel();
        let errand = move |files: &mut Files<A>| {
            let _ = say.send(work(files));
        };
        let _ = self.errands.send(Box::new(errand));
        hear.await.unwrap_or_else(|_| Err("it stopped".into()))
    }
}

pub type Look = Arc<dyn Fn() -> Vec<Place> + Send + Sync>;
type Open<A> = Arc<dyn Fn(&str) -> Result<A, String> + Send + Sync>;

/// How to find the phones, and the ones that are waiting for somebody to choose "File transfer" on them.
pub struct Androids<A> {
    look: Look,
    open: Open<A>,
    /// Some phones do not answer again if they are closed and opened each time.
    waiting: HashMap<String, Line<A>>,
}

impl<A: Ask + 'static> Androids<A> {
    pub fn new(
        look: impl Fn() -> Vec<Place> + Send + Sync + 'static,
        open: impl Fn(&str) -> Result<A, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            look: Arc::new(look),
            open: Arc::new(open),
            waiting: HashMap::new(),
        }
    }

    pub fn look(&self) -> Look {
        self.look.clone()
    }

    async fn there(&self, place: &Place) -> bool {
        let same = |p: &Place| (&p.id, p.files) == (&place.id, place.files);
        plugged(&self.look).await.iter().any(same)
    }

    /// A phone that shows its files, or what has to be done to see them. None if there is no phone.
    async fn find(
        &mut self,
        only: Option<&str>,
        hands: &Hands,
    ) -> Result<(Place, Line<A>), Option<Cable>> {
        let mut places = plugged(&self.look).await;
        self.waiting
            .retain(|id, _| places.iter().any(|p| p.id == *id));
        places.retain(|p| only.is_none_or(|only| p.id == only));
        let mut state = None;
        for place in places {
            if !place.files {
                state = Some(Cable::Transfer);
                continue;
            }
            let line = match self.waiting.remove(&place.id) {
                Some(line) => line,
                None => {
                    hands.connecting();
                    let (open, id) = (self.open.clone(), place.id.clone());
                    match Line::start(move || open(&id)).await {
                        Ok(line) => line,
                        Err(e) => {
                            state = Some(Cable::Failed(e));
                            continue;
                        }
                    }
                }
            };
            match line.ask(Files::ready).await {
                Ok(true) => return Ok((place, line)),
                Ok(false) => {
                    state = Some(Cable::Transfer);
                    self.waiting.insert(place.id, line);
                }
                // It has just gone away, or it has to be opened again.
                Err(_) => {}
            }
        }
        Err(state)
    }
}

pub async fn plugged(look: &Look) -> Vec<Place> {
    let look = look.clone();
    let all = tokio::task::spawn_blocking(move || look());
    all.await.unwrap_or_default()
}

impl Hands {
    /// Looks for an Android phone once, and does what the window asks for until it is unplugged or another phone is
    /// chosen. If there is none, the window says `alone`.
    pub async fn android<A: Ask + 'static>(
        &self,
        alone: Cable,
        wanted: &Option<Which>,
        only: Option<&str>,
        androids: &mut Androids<A>,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        match androids.find(only, self).await {
            Ok((place, line)) => {
                let this = Which::Android(place.who.clone());
                if self.show(wanted, this.clone()) {
                    self.serve_android(&place, &this, &line, androids, orders)
                        .await;
                }
                // Somebody could come back to it.
                if self.leaves(&this) {
                    androids.waiting.insert(place.id, line);
                }
            }
            Err(state) => {
                let mut status = lock(&self.status);
                // Another one was chosen while this one was being asked.
                if status.wanted != *wanted {
                    return;
                }
                if wanted.is_none() {
                    status.shown = None;
                }
                drop(status);
                self.cable(state.unwrap_or(alone));
            }
        }
    }

    async fn serve_android<A: Ask + 'static>(
        &self,
        place: &Place,
        this: &Which,
        line: &Line<A>,
        androids: &Androids<A>,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        while orders.try_recv().is_ok() {}
        let serial = line.ask(|files| Ok(files.about.serial.clone())).await;
        let phone = Served {
            place,
            this,
            udid: format!("{} {}", place.who, serial.unwrap_or_default()),
            line,
            androids,
        };
        self.ready(this, &phone.udid);
        loop {
            let there = tokio::select! {
                order = orders.recv() => match order {
                    Some(order) => self.obey(order, &phone).await,
                    None => return,
                },
                wanted = self.desk.next() => {
                    let photo = wanted.clone();
                    let picture = line.ask(move |files| {
                        let jpeg = files.picture(&photo.path, photo.size, photo.modified)?;
                        Ok(jpeg.and_then(|jpeg| decode(&jpeg)))
                    });
                    let picture = picture.await;
                    let there = picture.is_ok();
                    if let Ok(picture) = picture {
                        self.desk.give(wanted, picture);
                        (self.redraw)();
                    }
                    there
                }
                request = self.desk.parts.next() => {
                    let (file, at) = (request.file.clone(), request.at);
                    let part = line.ask(move |files| {
                        files.part(&file.path, file.size, file.modified, at, PART as u32)
                    });
                    let part = part.await;
                    let there = part.is_ok();
                    let part = part.ok().flatten();
                    let total = request.file.size;
                    request.give(part.map(|data| Part { total, data }));
                    there
                }
                () = self.left(this) => false,
                () = sleep(LOOK_EVERY) => androids.there(place).await,
            };
            if !there {
                return;
            }
        }
    }

    /// False if the phone is not there any more, or it does not show its files.
    async fn obey<A: Ask + 'static>(&self, order: Order, phone: &Served<'_, A>) -> bool {
        let Served { this, line, .. } = *phone;
        match order {
            Order::Scan => {}
            // There are no reports on an Android.
            Order::Look => return true,
            Order::Open(_) => {
                self.done(Err("Plug the iPhone in to open its report.".into()));
                return true;
            }
            Order::Delete(doomed) => return self.delete_file(doomed, phone).await,
        }
        self.job(Job::Files { files: 0, bytes: 0 });
        let over = Arc::new(AtomicBool::new(false));
        let (hands, stop) = (self.clone(), over.clone());
        let read = line.ask(move |files| {
            let mut last = Instant::now();
            scan(files, |files, bytes| {
                if last.elapsed() >= TELL_EVERY {
                    last = Instant::now();
                    hands.change(|s| {
                        if !stop.load(Ordering::Relaxed) {
                            s.job = Some(Job::Files { files, bytes });
                        }
                    });
                }
                !stop.load(Ordering::Relaxed)
            })
        });
        let read = tokio::select! {
            read = read => read,
            // It should have said so already, but nobody has to wait for a phone that is not there.
            () = phone.gone() => {
                self.change(|_| over.store(true, Ordering::Relaxed));
                self.done_with(this, Err(UNPLUGGED.into()));
                return false;
            }
            () = self.left(this) => {
                self.change(|s| {
                    over.store(true, Ordering::Relaxed);
                    s.job = None;
                });
                return false;
            }
        };
        let e = match read {
            Ok(mut read) => {
                read.installed = Some(Installed::new(&phone.udid, &[]));
                self.done_with(this, Ok(read));
                return true;
            }
            Err(e) => e,
        };
        let now = line.ask(Files::ready).await;
        self.done_with(
            this,
            Err(match now {
                Ok(true) => say(
                    "Could not read the phone. Unlock it and try again. ({})",
                    &[t(&e)],
                ),
                Ok(false) => say("Could not read the phone: {}.", &[t(NOT_NOW)]),
                Err(_) => UNPLUGGED.into(),
            }),
        );
        now == Ok(true)
    }

    /// False if the phone is not there any more.
    async fn delete_file<A: Ask + 'static>(&self, doomed: Doomed, phone: &Served<'_, A>) -> bool {
        // From here until the end, no other phone can be chosen.
        self.job(Job::Deleting(doomed.name.clone()));
        let name = &doomed.name;
        let file = match &doomed.what {
            What::File(file) if doomed.udid == phone.udid => file.clone(),
            _ => {
                self.done(Err(not_deleted(
                    name,
                    "this is not the phone that was read",
                )));
                return true;
            }
        };
        let answer = phone
            .line
            .ask(move |files| files.delete(&file.path, file.size, file.modified));
        let answer = tokio::select! {
            answer = answer => answer,
            () = phone.gone() => Err("it was unplugged".into()),
        };
        match answer {
            Ok(Ok(())) => self.change(|s| {
                s.job = None;
                s.error = None;
                s.deleted = Some(doomed);
            }),
            Ok(Err(why)) => self.done(Err(not_deleted(name, &why))),
            Err(e) => {
                self.done(Err(say(
                    "The phone did not say if {} was deleted. Scan again. ({})",
                    &[name, t(&e)],
                )));
                return false;
            }
        }
        true
    }
}

impl<A: Ask + 'static> Served<'_, A> {
    async fn gone(&self) {
        while self.androids.there(self.place).await {
            sleep(LOOK_EVERY).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{future::Future, rc::Rc, sync::Mutex};

    use super::*;
    use crate::{
        android::tests::{find, typical},
        mtp::made_up::{Bin, Phone, Way, picture},
        phone::{Doomed, Link, What},
        pictures::Wanted,
        tree::Source,
    };

    /// A computer where a phone that does not exist can be plugged in.
    struct Desk {
        link: Link,
        places: Arc<Mutex<Vec<Place>>>,
        /// If another program is using it.
        busy: Arc<AtomicBool>,
        phone: Phone,
        /// The one of "3 15".
        other: Phone,
    }

    fn place(files: bool) -> Place {
        Place {
            id: "3 14".into(),
            who: "A1".into(),
            name: "Pixel 8".into(),
            files,
        }
    }

    fn other() -> Place {
        Place {
            id: "3 15".into(),
            who: "B2".into(),
            name: String::new(),
            files: true,
        }
    }

    fn android(who: &str) -> Which {
        Which::Android(who.into())
    }

    impl Desk {
        /// Waits until it is like that, while the phone is being looked for.
        async fn until(&self, what: impl Fn(&Self) -> bool) {
            let wait = async {
                while !what(self) {
                    sleep(Duration::from_millis(1)).await;
                }
            };
            let done = tokio::time::timeout(Duration::from_secs(20), wait).await;
            assert!(done.is_ok(), "it is {:?}", self.link.status().cable);
        }

        async fn until_cable(&self, cable: Cable) {
            self.until(|me| me.link.status().cable == cable).await;
        }

        fn plug(&self, places: &[Place]) {
            *self.places.lock().unwrap() = places.to_vec();
        }

        /// What the scan said.
        async fn scan(&self) -> Result<crate::tree::Phone, String> {
            self.link.order(Order::Scan);
            let answer = Mutex::new(None);
            self.until(|me| {
                let mut answer = answer.lock().unwrap();
                *answer = me.link.result().map(Ok);
                if answer.is_none() {
                    *answer = me.link.status().error.take().map(Err);
                }
                answer.is_some()
            })
            .await;
            answer.into_inner().unwrap().unwrap()
        }
    }

    /// Does `what` while the program looks for phones, without touching the ones of this computer.
    fn with_desk<F: Future>(what: impl FnOnce(Rc<Desk>) -> F) {
        let (link, orders) = Link::idle();
        let hands = Hands {
            status: link.status.clone(),
            results: link.send_result.clone(),
            redraw: Arc::new(|| {}),
            desk: link.desk.clone(),
            bell: link.bell.clone(),
        };
        let desk = Rc::new(Desk {
            link,
            places: Arc::default(),
            busy: Arc::default(),
            phone: typical(),
            other: Phone::new(&[("DCIM/Camera/only.jpg", 1_000_000)]),
        });
        let (places, busy) = (desk.places.clone(), desk.busy.clone());
        let (phone, other) = (desk.phone.clone(), desk.other.clone());
        let androids = Androids::new(
            move || places.lock().unwrap().clone(),
            move |id| match busy.load(Ordering::Relaxed) {
                true => Err("another program is using it".into()),
                false if id == "3 14" => Ok(phone.clone()),
                false => {
                    assert_eq!(id, "3 15");
                    Ok(other.clone())
                }
            },
        );
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        runtime.enable_all().build().unwrap().block_on(async {
            let look = androids.look();
            let nobody = async || Ok(vec![]);
            tokio::select! {
                () = hands.lookout(nobody, &look) => {}
                () = hands.watch(nobody, androids, orders) => {}
                _ = what(desk) => {}
            }
        });
    }

    #[test]
    fn waits_for_file_transfer_and_then_scans() {
        with_desk(async |desk: Rc<Desk>| {
            desk.until_cable(Cable::Unplugged).await;
            // It only charges: the first ones do not show any files, and the others show an empty phone.
            desk.plug(&[place(false)]);
            desk.until_cable(Cable::Transfer).await;
            desk.plug(&[]);
            desk.until_cable(Cable::Unplugged).await;
            desk.phone.change(|p| p.locked = true);
            desk.plug(&[place(true)]);
            desk.until_cable(Cable::Transfer).await;
            desk.phone.change(|p| p.locked = false);
            desk.until_cable(Cable::Ready).await;

            let phone = desk.scan().await.unwrap();
            assert_eq!(
                (&*phone.name, phone.source),
                ("Ana's phone", Source::Android)
            );
            assert_eq!(desk.link.status().job, None);
            // Its pictures come too.
            let photo = find(&phone, &["Photos and videos", "Photos", "poster.jpg"]);
            let photo = Wanted::new(&phone.tree, photo).unwrap();
            desk.link.desk.want(photo.clone());
            desk.until(|me| me.link.desk.wanted().is_empty()).await;
            let found = desk.link.desk.found();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].0, photo);
            assert_eq!(found[0].1.as_ref().map(|p| p.resolution()), Some([8, 6]));
            assert!(decode(&picture()).is_some());

            desk.plug(&[]);
            desk.until_cable(Cable::Unplugged).await;
        });
    }

    #[test]
    fn says_what_went_wrong() {
        with_desk(async |desk: Rc<Desk>| {
            desk.busy.store(true, Ordering::Relaxed);
            desk.plug(&[place(true)]);
            let busy = "another program is using it".to_owned();
            desk.until_cable(Cable::Failed(busy)).await;
            desk.busy.store(false, Ordering::Relaxed);
            desk.until_cable(Cable::Ready).await;

            // What is of an iPhone is not for this one.
            desk.link.order(Order::Delete(Doomed {
                udid: String::new(),
                name: "Game".into(),
                what: What::App("com.example.game".into()),
            }));
            desk.until(|me| me.link.status().error.is_some()).await;
            let error = desk.link.status().error.take().unwrap();
            assert!(error.starts_with("Game was not deleted"), "{error}");

            // Unplugged in the middle, in both ways.
            for way in [Way::Good, Way::Unknown] {
                desk.phone.change(|p| (p.way, p.left) = (way, Some(12)));
                let error = desk.scan().await.err().unwrap();
                assert!(error.starts_with("The phone was unplugged"), "{error}");
                assert_eq!(desk.link.status().job, None);
                desk.plug(&[]);
                desk.until_cable(Cable::Unplugged).await;
                desk.phone.change(|p| p.left = None);
                desk.plug(&[place(true)]);
                desk.until_cable(Cable::Ready).await;
                assert!(desk.scan().await.is_ok());
            }

            // Somebody chose another mode.
            desk.phone.change(|p| p.locked = true);
            let error = desk.scan().await.err().unwrap();
            assert!(error.contains("Choose \"File transfer\""), "{error}");
            desk.until_cable(Cable::Transfer).await;
        });
    }

    #[test]
    fn nobody_waits_for_a_phone_that_does_not_answer() {
        with_desk(async |desk: Rc<Desk>| {
            desk.plug(&[place(true)]);
            desk.until_cable(Cable::Ready).await;
            desk.phone.change(|p| p.stuck = true);
            desk.link.order(Order::Scan);
            desk.until(|me| me.link.status().job.is_some()).await;
            desk.plug(&[]);
            desk.until(|me| me.link.status().error.is_some()).await;
            assert_eq!(desk.link.status().error.take().unwrap(), UNPLUGGED);
            desk.until_cable(Cable::Unplugged).await;
            // What was left of that scan does not come back.
            desk.phone.change(|p| p.stuck = false);
            desk.plug(&[place(true)]);
            desk.until_cable(Cable::Ready).await;
            assert_eq!(desk.link.status().job, None);
            assert!(desk.link.result().is_none());
            assert!(desk.scan().await.is_ok());
        });
    }

    #[test]
    fn a_camera_does_not_hide_the_phone() {
        with_desk(async |desk: Rc<Desk>| {
            desk.phone.change(|p| p.locked = true);
            desk.plug(&[place(true)]);
            desk.until_cable(Cable::Transfer).await;
            // One that only charges goes first, and it is not the one that can be read.
            desk.phone.change(|p| p.locked = false);
            let charging = Place {
                id: "1 1".into(),
                files: false,
                ..other()
            };
            desk.plug(&[charging, place(true)]);
            desk.until_cable(Cable::Ready).await;
        });
    }

    #[test]
    fn a_file_is_deleted_from_the_phone_that_was_read() {
        with_desk(async |desk: Rc<Desk>| {
            desk.plug(&[place(true), other()]);
            desk.until_cable(Cable::Ready).await;
            let mut phone = desk.scan().await.unwrap();
            let udid = desk.link.status().udid.clone();
            assert_eq!(udid, "A1 1A2B");
            let id = find(&phone, &["Photos and videos", "Photos", "poster.jpg"]);
            let file = crate::pictures::file(&phone.tree, id).unwrap();
            let read = phone.installed.as_ref().unwrap();
            let doomed = read.file("poster.jpg", file.clone());
            assert_eq!(doomed.udid, udid);

            // On another phone, or as if it was of an iPhone.
            let all = desk.phone.files();
            for wrong in [
                Doomed {
                    udid: "B2 1A2B".into(),
                    ..doomed.clone()
                },
                Doomed {
                    what: What::Photo(file),
                    ..doomed.clone()
                },
            ] {
                desk.link.order(Order::Delete(wrong));
                desk.until(|me| me.link.status().error.is_some()).await;
                let error = desk.link.status().error.take().unwrap();
                assert!(error.starts_with("poster.jpg was not deleted"), "{error}");
            }
            assert_eq!(desk.phone.files(), all);

            desk.link.order(Order::Delete(doomed.clone()));
            desk.until(|me| me.link.status().deleted.is_some()).await;
            let gone = desk.link.status().deleted.take().unwrap();
            assert_eq!(gone, doomed);
            assert_eq!(desk.link.status().job, None);
            assert_eq!(desk.phone.files().len(), all.len() - 1);
            assert!(!desk.phone.files().contains(&"poster.jpg".into()));

            // The map says the same as a new one.
            assert!(phone.forget(&gone));
            assert!(!phone.forget(&gone));
            let again = desk.scan().await.unwrap();
            assert_eq!(phone.used, again.used);
            assert_eq!(phone.tree[0].size, again.tree[0].size);
            assert_eq!(phone.tree[0].files, again.tree[0].files);

            // The phone says no, and then it goes away without saying anything.
            desk.phone.change(|p| p.bin = Bin::Answers(0x200f));
            let id = find(&again, &["Other files", "loose.zip"]);
            let file = crate::pictures::file(&again.tree, id).unwrap();
            let doomed = again.installed.as_ref().unwrap().file("loose.zip", file);
            desk.link.order(Order::Delete(doomed.clone()));
            desk.until(|me| me.link.status().error.is_some()).await;
            let error = desk.link.status().error.take().unwrap();
            assert!(error.contains("does not allow it"), "{error}");
            desk.phone.change(|p| p.stuck = true);
            desk.link.order(Order::Delete(doomed));
            desk.until(|me| me.link.status().job.is_some()).await;
            // Until it is known, no other phone can be chosen.
            assert!(!desk.link.choose(android("B2")));
            desk.plug(&[]);
            desk.until(|me| me.link.status().error.is_some()).await;
            let error = desk.link.status().error.take().unwrap();
            assert!(error.contains("did not say if"), "{error}");
            desk.phone.change(|p| p.stuck = false);
        });
    }

    #[test]
    fn another_phone_can_be_chosen() {
        with_desk(async |desk: Rc<Desk>| {
            desk.plug(&[place(true), other()]);
            desk.until_cable(Cable::Ready).await;
            desk.until(|me| me.link.status().phones.len() == 2).await;
            let phones = desk.link.status().phones.clone();
            let names = phones.iter().map(|p| (&*p.name, p.which.clone()));
            let all = [("Pixel 8", android("A1")), ("Android phone", android("B2"))];
            assert!(names.eq(all));
            assert_eq!(desk.link.status().shown, Some(android("A1")));
            assert_eq!(desk.scan().await.unwrap().tree[0].files, 77);

            assert!(desk.link.choose(android("B2")));
            assert_eq!(desk.link.status().cable, Cable::Searching);
            desk.until_cable(Cable::Ready).await;
            assert_eq!(desk.link.status().shown, Some(android("B2")));
            assert_eq!(desk.scan().await.unwrap().tree[0].files, 2);

            // And back, to the same connection that was left open.
            desk.busy.store(true, Ordering::Relaxed);
            assert!(desk.link.choose(android("A1")));
            desk.until_cable(Cable::Ready).await;
            assert_eq!(desk.scan().await.unwrap().tree[0].files, 77);
        });
    }

    #[test]
    fn a_scan_is_left_halfway_for_another_phone() {
        with_desk(async |desk: Rc<Desk>| {
            desk.plug(&[place(true), other()]);
            desk.until_cable(Cable::Ready).await;
            desk.phone.change(|p| p.stuck = true);
            desk.link.order(Order::Scan);
            desk.until(|me| me.link.status().job.is_some()).await;
            assert!(desk.link.choose(android("B2")));
            desk.until_cable(Cable::Ready).await;
            // The end of that scan is for nobody.
            desk.phone.change(|p| p.stuck = false);
            assert_eq!(desk.scan().await.unwrap().tree[0].files, 2);
            sleep(Duration::from_millis(100)).await;
            assert!(desk.link.result().is_none());
            let status = desk.link.status();
            assert_eq!((&status.job, &status.error), (&None, &None));
        });
    }

    #[test]
    fn what_is_being_deleted_is_not_left() {
        with_desk(async |desk: Rc<Desk>| {
            desk.plug(&[place(true), other()]);
            desk.until_cable(Cable::Ready).await;
            desk.link.status().job = Some(Job::Deleting("Game".into()));
            assert!(!desk.link.choose(android("B2")));
            assert_eq!(desk.link.status().shown, Some(android("A1")));
            assert_eq!(desk.link.status().cable, Cable::Ready);
        });
    }

    #[test]
    fn it_waits_a_little_for_the_chosen_one() {
        with_desk(async |desk: Rc<Desk>| {
            desk.plug(&[other(), place(false)]);
            desk.until_cable(Cable::Ready).await;
            assert!(desk.link.choose(android("A1")));
            desk.until_cable(Cable::Transfer).await;
            // Somebody chooses "File transfer": it goes away, and comes back in another place.
            desk.plug(&[other()]);
            desk.until_cable(Cable::Unplugged).await;
            sleep(super::super::PATIENCE / 4).await;
            assert_eq!(desk.link.status().cable, Cable::Unplugged);
            desk.plug(&[other(), place(true)]);
            desk.until_cable(Cable::Ready).await;
            assert_eq!(desk.link.status().shown, Some(android("A1")));

            // This time it does not come back.
            desk.plug(&[other()]);
            desk.until_cable(Cable::Unplugged).await;
            desk.until_cable(Cable::Ready).await;
            assert_eq!(desk.link.status().shown, Some(android("B2")));
        });
    }
}
