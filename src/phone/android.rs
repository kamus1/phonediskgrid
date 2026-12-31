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

use super::{Cable, Hands, Job, Order, lock};
use crate::{
    android::{NOT_NOW, scan},
    camera::Ask,
    mtp::{Files, Place},
    pictures::decode,
};

const LOOK_EVERY: Duration = if cfg!(test) {
    Duration::from_millis(5)
} else {
    super::LOOK_EVERY
};
/// Telling each file would take longer than reading it.
const TELL_EVERY: Duration = Duration::from_millis(50);

const UNPLUGGED: &str = "The phone was unplugged. Check the cable and try again.";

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

type Look = Arc<dyn Fn() -> Vec<Place> + Send + Sync>;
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

    async fn plugged(&self) -> Vec<Place> {
        let look = self.look.clone();
        let all = tokio::task::spawn_blocking(move || look());
        all.await.unwrap_or_default()
    }

    /// A phone that shows its files, or what has to be done to see them. None if there is no phone.
    async fn find(&mut self, hands: &Hands) -> Result<(Place, Line<A>), Option<Cable>> {
        let places = self.plugged().await;
        self.waiting
            .retain(|id, _| places.iter().any(|p| p.id == *id));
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

impl Hands {
    /// Looks for an Android phone once, and does what the window asks for until it is unplugged. If there is none,
    /// the window says `alone`.
    pub async fn android<A: Ask + 'static>(
        &self,
        alone: Cable,
        androids: &mut Androids<A>,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        match androids.find(self).await {
            Ok((place, line)) => self.serve_android(&place, &line, androids, orders).await,
            Err(state) => self.cable(state.unwrap_or(alone)),
        }
    }

    async fn serve_android<A: Ask + 'static>(
        &self,
        place: &Place,
        line: &Line<A>,
        androids: &Androids<A>,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        while orders.try_recv().is_ok() {}
        {
            // What can be deleted is of an iPhone, and this is none.
            let mut status = lock(&self.status);
            status.udid.clear();
            status.reports = None;
        }
        self.cable(Cable::Ready);
        loop {
            let there = tokio::select! {
                order = orders.recv() => match order {
                    Some(order) => self.obey(order, place, line, androids).await,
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
                () = sleep(LOOK_EVERY) => androids.plugged().await.contains(place),
            };
            if !there {
                return;
            }
        }
    }

    /// False if the phone is not there any more, or it does not show its files.
    async fn obey<A: Ask + 'static>(
        &self,
        order: Order,
        place: &Place,
        line: &Line<A>,
        androids: &Androids<A>,
    ) -> bool {
        match order {
            Order::Scan => {}
            // There are no reports on an Android.
            Order::Look => return true,
            Order::Open(_) => {
                self.done(Err("Plug the iPhone in to open its report.".into()));
                return true;
            }
            Order::Delete(this) => {
                self.done(Err(format!(
                    "{} was not deleted: this is not the iPhone that was read.",
                    this.name
                )));
                return true;
            }
        }
        self.job(Job::Files { files: 0, bytes: 0 });
        let left = Arc::new(AtomicBool::new(false));
        let (hands, stop) = (self.clone(), left.clone());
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
            })
        });
        let gone = async {
            while androids.plugged().await.contains(place) {
                sleep(LOOK_EVERY).await;
            }
        };
        let read = tokio::select! {
            read = read => read,
            // It should have said so already, but nobody has to wait for a phone that is not there.
            () = gone => {
                self.change(|_| left.store(true, Ordering::Relaxed));
                self.done(Err(UNPLUGGED.into()));
                return false;
            }
        };
        let e = match read {
            Ok(phone) => {
                self.done(Ok(phone));
                return true;
            }
            Err(e) => e,
        };
        let now = line.ask(Files::ready).await;
        self.done(Err(match now {
            Ok(true) => format!("Could not read the phone. Unlock it and try again. ({e})"),
            Ok(false) => format!("Could not read the phone: {NOT_NOW}."),
            Err(_) => UNPLUGGED.into(),
        }));
        now == Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::{future::Future, rc::Rc, sync::Mutex};

    use super::*;
    use crate::{
        android::tests::{find, typical},
        mtp::made_up::{Phone, Way, picture},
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
    }

    fn place(files: bool) -> Place {
        let id = "3 14".into();
        Place { id, files }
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
        let (link, mut orders) = Link::idle();
        let hands = Hands {
            status: link.status.clone(),
            results: link.send_result.clone(),
            redraw: Arc::new(|| {}),
            desk: link.desk.clone(),
        };
        let desk = Rc::new(Desk {
            link,
            places: Arc::default(),
            busy: Arc::default(),
            phone: typical(),
        });
        let (places, phone, busy) = (desk.places.clone(), desk.phone.clone(), desk.busy.clone());
        let mut androids = Androids::new(
            move || places.lock().unwrap().clone(),
            move |id| match busy.load(Ordering::Relaxed) {
                true => Err("another program is using it".into()),
                false => {
                    assert_eq!(id, "3 14");
                    Ok(phone.clone())
                }
            },
        );
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        runtime.enable_all().build().unwrap().block_on(async {
            let watch = async {
                loop {
                    hands
                        .android(Cable::Unplugged, &mut androids, &mut orders)
                        .await;
                    sleep(LOOK_EVERY).await;
                }
            };
            tokio::select! {
                () = watch => {}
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
            };
            desk.plug(&[charging, place(true)]);
            desk.until_cable(Cable::Ready).await;
        });
    }
}
