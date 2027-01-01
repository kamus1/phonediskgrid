//! Talks to the phone over the cable. It only reads, except to delete what the window asks for.
//! It lives in its own thread; the window sees its `Status` and sends it an `Order`.

mod android;

use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use idevice::{
    IdeviceError, IdeviceService,
    afc::{AfcClient, opcode::AfcFopenMode},
    crashreportcopymobile::{CrashReportCopyMobileClient, flush_reports},
    installation_proxy::InstallationProxyClient,
    lockdown::LockdownClient,
    provider::{IdeviceProvider, UsbmuxdProvider},
    springboardservices::SpringBoardServicesClient,
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdDevice},
};
use tokio::{
    io::AsyncReadExt,
    sync::{
        Notify,
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    },
    task::JoinSet,
    time::{sleep, timeout},
};

use crate::{
    camera,
    colors::{Colors, main_color},
    models,
    mtp::{self, Place},
    pictures::{self, Desk, Wanted, still},
    report::{Reader, when},
    sort::{AppSize, Details, Media, from_cable, is_uuid, is_video, shown_name},
    tree::Phone,
    words::{say, t},
};

const LOOK_EVERY: Duration = if cfg!(test) {
    Duration::from_millis(20)
} else {
    Duration::from_millis(1200)
};
/// A phone goes away for a moment when somebody chooses "File transfer" on it.
const PATIENCE: Duration = if cfg!(test) {
    Duration::from_millis(400)
} else {
    Duration::from_secs(10)
};
/// The name is only for the list.
const NAME_WAIT: Duration = Duration::from_secs(2);
/// iOS answers one request at a time on each connection, so several are opened.
const CONNECTIONS: usize = 8;
const CHUNK: usize = 1 << 20;
const ICON_CONNECTIONS: usize = 4;
/// The dates of the files come in them.
const NANOS: i64 = 1_000_000_000;
/// The first part of a photo, that says when it was taken. In a real iPhone, it was always in the first 30 KB.
const HEAD: u64 = 64 * 1024;
/// A big app takes a while to go away.
const DELETE_WAIT: Duration = Duration::from_secs(120);
/// The colours are nice to have: once all the rest is ready, they do not make anybody wait longer.
const ICONS_WAIT: Duration = Duration::from_millis(1500);

/// What talks to the iPhone on this computer only lets a few wait in line (five, on Linux). With the line
/// full it turns the next one away, and it is only a matter of asking again. A macro, because threads do not
/// accept a closure here.
macro_rules! patiently {
    ($ask:expr) => {{
        let mut left = 150;
        loop {
            match $ask.await {
                Err(IdeviceError::Socket(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock && left > 0 =>
                {
                    left -= 1;
                    sleep(Duration::from_millis(20)).await;
                }
                other => break other,
            }
        }
    }};
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Cable {
    #[default]
    Searching,
    /// The computer does not have the program of Apple (or usbmuxd) that talks to the iPhone.
    NoService,
    Unplugged,
    Connecting,
    Trust,
    Locked,
    Denied,
    /// An Android phone that does not show its files until somebody chooses "File transfer" on it.
    Transfer,
    Ready,
    Failed(String),
}

/// What is being done now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Job {
    Apps,
    Files { files: u64, bytes: u64 },
    Looking,
    Copying { done: u64, total: u64 },
    Reading { done: u64, total: u64 },
    Deleting(String),
}

/// A report that is still on the iPhone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Found {
    pub path: String,
    pub size: u64,
    pub date: chrono::DateTime<chrono::Local>,
}

/// One of the phones that are plugged in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Which {
    /// With its identifier.
    Iphone(String),
    Android(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Plugged {
    pub which: Which,
    pub name: String,
}

#[derive(Default)]
pub struct Status {
    pub cable: Cable,
    pub job: Option<Job>,
    pub error: Option<String>,
    /// None until they have been looked for.
    pub reports: Option<Vec<Found>>,
    /// The phone that is plugged in, while the cable is ready.
    pub udid: String,
    /// What is not on the phone any more, until the window knows.
    pub deleted: Option<Doomed>,
    /// All that are plugged in.
    pub phones: Vec<Plugged>,
    /// The one that all the rest is about.
    pub shown: Option<Which>,
    /// The one that the person chose, if there was a choice.
    wanted: Option<Which>,
}

impl Status {
    /// If another phone can be chosen now. What is being deleted has to be known until the end.
    pub fn free(&self) -> bool {
        use Job::{Apps, Files, Looking};
        matches!(self.job, None | Some(Apps | Files { .. } | Looking))
    }
}

pub enum Order {
    Scan,
    Look,
    Open(Found),
    /// Only after the person has confirmed it.
    Delete(Doomed),
}

/// What to delete.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Doomed {
    /// The phone that it was seen on.
    pub udid: String,
    pub name: String,
    pub what: What,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum What {
    /// With its identifier.
    App(String),
    Photo(Wanted),
    /// Of an Android.
    File(Wanted),
}

/// The side of the window.
pub struct Link {
    status: Arc<Mutex<Status>>,
    orders: UnboundedSender<Order>,
    results: mpsc::Receiver<Phone>,
    send_result: mpsc::Sender<Phone>,
    /// Where the pictures are asked for and left.
    pub desk: Arc<Desk>,
    /// Rings when another phone was chosen.
    bell: Arc<Notify>,
}

pub type Redraw = Arc<dyn Fn() + Send + Sync>;

impl Link {
    pub fn start(redraw: impl Fn() + Send + Sync + 'static) -> Self {
        let (me, orders) = Self::idle();
        let hands = Hands {
            status: me.status.clone(),
            results: me.send_result.clone(),
            redraw: Arc::new(redraw),
            desk: me.desk.clone(),
            bell: me.bell.clone(),
        };
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(r) => r.block_on(async {
                    let androids = android::Androids::new(mtp::plugged, mtp::open);
                    let look = androids.look();
                    tokio::select! {
                        () = hands.lookout(plugged, &look) => {}
                        () = hands.watch(plugged, androids, orders) => {}
                    }
                }),
                Err(e) => hands.cable(Cable::Failed(e.to_string())),
            }
        });
        me
    }

    /// Without a cable: for the tests.
    pub fn idle() -> (Self, UnboundedReceiver<Order>) {
        let (orders, inbox) = unbounded_channel();
        let (send_result, results) = mpsc::channel();
        let me = Self {
            status: Arc::default(),
            orders,
            results,
            send_result,
            desk: Arc::default(),
            bell: Arc::default(),
        };
        (me, inbox)
    }

    pub fn status(&self) -> MutexGuard<'_, Status> {
        lock(&self.status)
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    pub fn result(&self) -> Option<Phone> {
        self.results.try_recv().ok()
    }

    /// From now on, everything is about that phone. False if it has to wait.
    pub fn choose(&self, which: Which) -> bool {
        let mut status = self.status();
        if !status.free() {
            return false;
        }
        if status.shown.as_ref() == Some(&which) {
            status.wanted = Some(which);
            return true;
        }
        status.wanted = Some(which.clone());
        status.shown = Some(which);
        status.cable = Cable::Searching;
        status.job = None;
        status.error = None;
        status.reports = None;
        status.udid.clear();
        // With the status in hand, nobody can leave a map of the other one after this.
        while self.results.try_recv().is_ok() {}
        self.bell.notify_one();
        true
    }

    /// Opens a report that is on this computer, in another thread.
    pub fn open_file(&self, path: std::path::PathBuf, redraw: impl Fn() + Send + Sync + 'static) {
        let hands = Hands {
            status: self.status.clone(),
            results: self.send_result.clone(),
            redraw: Arc::new(redraw),
            desk: self.desk.clone(),
            bell: self.bell.clone(),
        };
        // From now on, and not when the thread starts, so that nobody finds it idle in between.
        let mut status = self.status();
        status.error = None;
        status.job = Some(Job::Reading { done: 0, total: 0 });
        drop(status);
        std::thread::spawn(move || {
            let total =
                std::fs::metadata(&path).map_or(0, |m| if m.is_file() { m.len() } else { 0 });
            let count = Arc::new(AtomicU64::new(0));
            let counted = count.clone();
            let result = hands.reading(total, &count, move || crate::report::open(&path, &counted));
            hands.done(result);
        });
    }
}

fn lock(status: &Mutex<Status>) -> MutexGuard<'_, Status> {
    status.lock().unwrap_or_else(|e| e.into_inner())
}

/// The side of the thread.
#[derive(Clone)]
struct Hands {
    status: Arc<Mutex<Status>>,
    results: mpsc::Sender<Phone>,
    redraw: Redraw,
    desk: Arc<Desk>,
    bell: Arc<Notify>,
}

/// Whose turn it is.
#[derive(Debug)]
enum Turn {
    Iphone(UsbmuxdDevice),
    /// Only that one, or the first that can be read.
    Android(Option<String>),
}

/// None if the chosen phone is not there. An iPhone goes first when nobody has chosen.
fn turn(wanted: Option<&Which>, iphones: &[UsbmuxdDevice], androids: &[Place]) -> Option<Turn> {
    Some(match wanted {
        Some(Which::Iphone(udid)) => {
            Turn::Iphone(iphones.iter().find(|d| d.udid == *udid)?.clone())
        }
        Some(Which::Android(who)) => {
            Turn::Android(Some(androids.iter().find(|p| p.who == *who)?.id.clone()))
        }
        None => match iphones.first() {
            Some(d) => Turn::Iphone(d.clone()),
            None => Turn::Android(None),
        },
    })
}

impl Hands {
    fn change(&self, f: impl FnOnce(&mut Status)) {
        f(&mut lock(&self.status));
        (self.redraw)();
    }

    fn cable(&self, cable: Cable) {
        if lock(&self.status).cable != cable {
            self.change(|s| s.cable = cable);
        }
    }

    fn job(&self, job: Job) {
        self.change(|s| s.job = Some(job));
    }

    fn done(&self, result: Result<Phone, String>) {
        let error = match result {
            Ok(phone) => {
                let _ = self.results.send(phone);
                None
            }
            Err(e) => Some(e),
        };
        self.change(|s| {
            s.job = None;
            s.error = error;
        });
    }

    /// The same, if nobody has chosen another phone.
    fn done_with(&self, this: &Which, result: Result<Phone, String>) {
        self.change(|s| {
            if s.wanted.as_ref().is_some_and(|w| w != this) {
                return;
            }
            s.job = None;
            s.error = match result {
                Ok(phone) => {
                    let _ = self.results.send(phone);
                    None
                }
                Err(e) => Some(e),
            };
        });
    }

    /// The window can ask for things now, if nobody has chosen another phone.
    fn ready(&self, this: &Which, udid: &str) {
        self.change(|s| {
            if s.wanted.as_ref().is_some_and(|w| w != this) {
                return;
            }
            s.udid = udid.into();
            s.reports = None;
            s.cable = Cable::Ready;
        });
    }

    /// If somebody has chosen another phone, and this one can be left now.
    fn leaves(&self, this: &Which) -> bool {
        let status = lock(&self.status);
        status.free() && status.wanted.as_ref().is_some_and(|w| w != this)
    }

    /// Until it is time to leave this phone.
    async fn left(&self, this: &Which) {
        while !self.leaves(this) {
            self.pause().await;
        }
    }

    /// Before looking again. It is shorter if somebody chooses another phone.
    async fn pause(&self) {
        tokio::select! {
            () = sleep(LOOK_EVERY) => {}
            () = self.bell.notified() => {}
        }
    }

    /// From now on everything is about this phone. False if somebody has just chosen another one.
    fn show(&self, wanted: &Option<Which>, this: Which) -> bool {
        let mut status = lock(&self.status);
        if status.wanted != *wanted {
            return false;
        }
        status.shown = Some(this);
        true
    }

    /// Does the work while it tells how much has been read.
    fn reading<T: Send>(
        &self,
        total: u64,
        count: &AtomicU64,
        work: impl FnOnce() -> T + Send,
    ) -> T {
        std::thread::scope(|scope| {
            let work = scope.spawn(work);
            while !work.is_finished() {
                let done = count.load(Ordering::Relaxed);
                self.job(Job::Reading { done, total });
                std::thread::sleep(Duration::from_millis(60));
            }
            match work.join() {
                Ok(x) => x,
                Err(e) => std::panic::resume_unwind(e),
            }
        })
    }

    /// Keeps the list of the phones that are plugged in.
    async fn lookout(&self, iphones: impl AsyncFn() -> Iphones, androids: &android::Look) {
        let mut names = HashMap::new();
        loop {
            let mut phones = vec![];
            for d in iphones().await.unwrap_or_default() {
                if !names.contains_key(&d.udid)
                    && let Ok(Ok(name)) = timeout(NAME_WAIT, iphone_name(&d)).await
                {
                    names.insert(d.udid.clone(), name);
                }
                phones.push(Plugged {
                    name: names.get(&d.udid).cloned().unwrap_or("iPhone".into()),
                    which: Which::Iphone(d.udid),
                });
            }
            for place in android::plugged(androids).await {
                phones.push(Plugged {
                    name: match place.name.as_str() {
                        "" => "Android phone".into(),
                        _ => place.name,
                    },
                    which: Which::Android(place.who),
                });
            }
            if lock(&self.status).phones != phones {
                self.change(|s| s.phones = phones);
            }
            sleep(LOOK_EVERY).await;
        }
    }

    async fn watch<A: camera::Ask + 'static>(
        &self,
        iphones: impl AsyncFn() -> Iphones,
        mut androids: android::Androids<A>,
        mut orders: UnboundedReceiver<Order>,
    ) {
        // An iPhone that said no is not asked again until it is plugged in again.
        let mut refused = None;
        // Since when the chosen phone is not there.
        let mut away: Option<Instant> = None;
        loop {
            // What was asked for before this phone was ready is old by now.
            while orders.try_recv().is_ok() {}
            let mut wanted = lock(&self.status).wanted.clone();
            let all = iphones().await;
            let places = android::plugged(&androids.look()).await;
            let here = all.as_deref().unwrap_or_default();
            if !here.iter().any(|d| refused == Some(d.device_id)) {
                refused = None;
            }
            let turn = match turn(wanted.as_ref(), here, &places) {
                Some(turn) => turn,
                None if away.get_or_insert_with(Instant::now).elapsed() < PATIENCE => {
                    self.cable(Cable::Unplugged);
                    self.pause().await;
                    continue;
                }
                None => {
                    // It does not come back: as if nobody had chosen.
                    let mut status = lock(&self.status);
                    if status.wanted != wanted {
                        continue;
                    }
                    (status.wanted, status.shown, wanted) = (None, None, None);
                    drop(status);
                    match turn(None, here, &places) {
                        Some(turn) => turn,
                        None => continue,
                    }
                }
            };
            away = None;
            match turn {
                Turn::Iphone(d) => {
                    let this = Which::Iphone(d.udid.clone());
                    if !self.show(&wanted, this.clone()) {
                        continue;
                    }
                    self.iphone(&d, &this, &mut refused, &mut orders).await;
                }
                Turn::Android(only) => {
                    // On Linux, usbmuxd only runs while an iPhone is plugged in: if it is
                    // installed, what is missing is the cable.
                    let folders = ["/usr/bin", "/usr/sbin", "/usr/local/sbin", "/sbin"];
                    let installed = cfg!(target_os = "linux")
                        && folders
                            .iter()
                            .any(|f| std::path::Path::new(f).join("usbmuxd").exists());
                    let alone = if all.is_ok() || installed {
                        Cable::Unplugged
                    } else {
                        Cable::NoService
                    };
                    let only = only.as_deref();
                    self.android(alone, &wanted, only, &mut androids, &mut orders)
                        .await;
                }
            }
            // Whoever has just chosen another phone does not have to wait.
            if lock(&self.status).wanted == wanted {
                self.pause().await;
            }
        }
    }

    async fn iphone(
        &self,
        d: &UsbmuxdDevice,
        this: &Which,
        refused: &mut Option<u32>,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        if *refused == Some(d.device_id) {
            self.cable(Cable::Denied);
            return;
        }
        match self.connect(d, this).await {
            Ok(provider) => self.serve(d, this, &provider, orders).await,
            Err(_) if self.leaves(this) => {}
            Err(IdeviceError::PasswordProtected | IdeviceError::DeviceLocked) => {
                self.cable(Cable::Locked);
            }
            Err(IdeviceError::PairingDialogResponsePending) => self.cable(Cable::Trust),
            Err(IdeviceError::UserDeniedPairing) => {
                *refused = Some(d.device_id);
                self.cable(Cable::Denied);
            }
            Err(e) => self.cable(Cable::Failed(explain(&e))),
        }
    }

    /// Only at first: what is wrong stays in sight while it tries again.
    fn connecting(&self) {
        if matches!(
            lock(&self.status).cable,
            Cable::Searching | Cable::Unplugged | Cable::NoService
        ) {
            self.cable(Cable::Connecting);
        }
    }

    /// Opens a session, asking for permission if this computer does not have it.
    async fn connect(
        &self,
        d: &UsbmuxdDevice,
        this: &Which,
    ) -> Result<UsbmuxdProvider, IdeviceError> {
        self.connecting();
        let address = UsbmuxdAddr::from_env_var()?;
        let provider = d.to_provider(address.clone(), "phonediskgrid");
        if let Ok(key) = patiently!(provider.get_pairing_file()) {
            let mut lockdown = open::<LockdownClient>(&provider).await?;
            match lockdown.start_session(&key).await {
                Err(IdeviceError::InvalidHostID) => {}
                other => return other.map(|_| provider),
            }
        }
        let system = patiently!(address.connect(0))?.get_buid().await?;
        let host = uuid::Uuid::new_v4().to_string().to_uppercase();
        let mut lockdown = open::<LockdownClient>(&provider).await?;
        let ask = lockdown.pair(host, system, None);
        // A locked iPhone answers at once; if it takes longer, it is because it is asking.
        let key = tokio::select! {
            key = ask => key?,
            () = async {
                sleep(Duration::from_millis(1500)).await;
                self.cable(Cable::Trust);
                self.until_over(d, this).await;
            } => return Err(IdeviceError::DeviceNotFound),
        };
        let mut service = patiently!(address.connect(0))?;
        service.save_pair_record(&d.udid, key.serialize()?).await?;
        Ok(provider)
    }

    /// Until it is unplugged, or another phone is chosen.
    async fn until_over(&self, d: &UsbmuxdDevice, this: &Which) {
        let mut silent = false;
        while !self.leaves(this) {
            self.pause().await;
            match plugged().await {
                Ok(all) if all.iter().any(|now| now.device_id == d.device_id) => silent = false,
                // Once without an answer can be bad luck; twice, there is nobody.
                Err(_) if !silent => silent = true,
                _ => return,
            }
        }
    }

    /// Does what the window asks for, until the iPhone is unplugged or another phone is chosen.
    async fn serve(
        &self,
        d: &UsbmuxdDevice,
        this: &Which,
        provider: &UsbmuxdProvider,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        while orders.try_recv().is_ok() {}
        self.ready(this, &provider.udid);
        // On its own, so that a scan does not make it wait. It ends when the iPhone is unplugged.
        let mut pictures = JoinSet::new();
        pictures.spawn(pictures::serve(
            provider.clone(),
            self.desk.clone(),
            self.redraw.clone(),
        ));
        pictures.spawn(pictures::serve_parts(
            provider.clone(),
            self.desk.parts.clone(),
        ));
        let known = Arc::default();
        let gone = self.until_over(d, this);
        tokio::pin!(gone);
        loop {
            let order = tokio::select! {
                () = &mut gone => break,
                order = orders.recv() => order,
            };
            let Some(order) = order else { break };
            let look = matches!(order, Order::Look);
            let doomed = match &order {
                Order::Delete(this) => Some(this.name.clone()),
                _ => None,
            };
            if let Some(name) = &doomed {
                // From here until the end, no other phone can be chosen.
                self.job(Job::Deleting(name.clone()));
            }
            let result = tokio::select! {
                () = &mut gone => {
                    if self.leaves(this) {
                        // Nobody waits for it any more.
                    } else if let Some(name) = &doomed {
                        self.done(Err(say(
                            "Unplugged before knowing if {} was deleted. Scan again.",
                            &[name],
                        )));
                    } else if !look {
                        self.done(Err("The iPhone was unplugged. Check the cable.".into()));
                    }
                    break;
                }
                result = async {
                    match order {
                        Order::Scan => self.scan(provider).await.map(Some),
                        Order::Open(found) => self.open(provider, &found).await.map(Some),
                        Order::Look => self.look(provider).await.map(|()| None),
                        Order::Delete(this) => self
                            .delete(provider, &this, &known)
                            .await
                            .map(|answer| answer.err().map(Err)),
                    }
                } => result,
            };
            match result {
                Ok(None) => self.change(|s| s.job = None),
                // Nobody asked to look for reports: if it fails, there is nothing to tell.
                Err(_) if look => self.change(|s| s.job = None),
                Ok(Some(phone)) => self.done_with(this, phone),
                Err(e) if doomed.is_some() => self.done(Err(say(
                    "The iPhone did not say if {} was deleted. Scan again. ({})",
                    &[&doomed.unwrap_or_default(), &explain(&e)],
                ))),
                Err(e) => self.done_with(
                    this,
                    Err(say(
                        "Could not read the iPhone. Unlock it and check the cable. ({})",
                        &[&explain(&e)],
                    )),
                ),
            }
        }
        self.change(|s| {
            s.job = None;
            s.reports = None;
        });
    }

    /// The reason, if the app is still there.
    async fn delete(
        &self,
        provider: &UsbmuxdProvider,
        this: &Doomed,
        known: &Arc<Mutex<camera::Known>>,
    ) -> Result<Result<(), String>, IdeviceError> {
        let name = &this.name;
        self.job(Job::Deleting(name.clone()));
        if provider.udid != this.udid {
            return Ok(Err(not_deleted(
                name,
                "this is not the iPhone that was read",
            )));
        }
        let answer = match &this.what {
            What::App(id) => delete_app(provider, name, id).await?,
            What::Photo(photo) => delete_photo(provider, name, photo, known).await?,
            What::File(_) => Err(not_deleted(name, "it is not of an iPhone")),
        };
        if answer.is_ok() {
            self.change(|s| s.deleted = Some(this.clone()));
        }
        Ok(answer)
    }

    async fn scan(
        &self,
        provider: &UsbmuxdProvider,
    ) -> Result<Result<Phone, String>, IdeviceError> {
        self.job(Job::Apps);
        let icons = Icons::start(provider);
        let all = tokio::try_join!(
            details(provider),
            apps(provider, true),
            self.media(provider)
        )?;
        let (about, apps, files) = all;
        let installed = Installed::new(&provider.udid, &apps);
        let apps: Vec<_> = apps
            .iter()
            .map(|a| AppSize {
                id: text(a, "CFBundleIdentifier"),
                name: app_name(a),
                app: whole(a, "StaticDiskUsage"),
                data: whole(a, "DynamicDiskUsage"),
                app_path: text(a, "Path"),
                data_path: text(a, "Container"),
            })
            .collect();
        let colors = icons.colors().await;
        let mut phone = from_cable(about, &files, &apps, colors);
        phone.installed = Some(installed);
        Ok(Ok(phone))
    }

    /// Every file that iOS shows over the cable.
    async fn media(&self, provider: &UsbmuxdProvider) -> Result<Vec<Media>, IdeviceError> {
        let shared = Arc::new(Mutex::new(Walk {
            pending: vec![Step::List("/".into())],
            ..Default::default()
        }));
        let mut workers = JoinSet::new();
        for _ in 0..CONNECTIONS {
            workers.spawn(walk(provider.clone(), shared.clone()));
        }
        let mut last = 0;
        loop {
            tokio::select! {
                ended = workers.join_next() => match ended {
                    None => break,
                    Some(Ok(result)) => result?,
                    Some(Err(e)) => return Err(IdeviceError::InternalError(e.to_string())),
                },
                () = sleep(Duration::from_millis(50)) => {
                    let w = shared.lock().unwrap_or_else(|e| e.into_inner());
                    let (files, bytes) = (w.files.len() as u64, w.bytes);
                    drop(w);
                    if files != last {
                        last = files;
                        self.job(Job::Files { files, bytes });
                    }
                }
            }
        }
        // iOS takes longer to add up the apps.
        self.job(Job::Apps);
        let mut w = shared.lock().unwrap_or_else(|e| e.into_inner());
        Ok(std::mem::take(&mut w.files))
    }

    /// Looks for reports on the iPhone.
    async fn look(&self, provider: &UsbmuxdProvider) -> Result<(), IdeviceError> {
        self.job(Job::Looking);
        // Moves the new ones to where they can be read. If it fails, the old ones are still there.
        let _ = flush_reports(provider).await;
        let mut afc = open::<CrashReportCopyMobileClient>(provider)
            .await?
            .to_afc_client();
        let mut found = vec![];
        for top in list(&mut afc, "/").await? {
            let mut inside = vec![top.clone()];
            if !is_report(&top) {
                inside = match info(&mut afc, &top).await? {
                    Some(i) if i.folder => list(&mut afc, &top).await?,
                    _ => continue,
                };
            }
            for path in inside.into_iter().filter(|p| is_report(p)) {
                let Some(i) = info(&mut afc, &path).await? else {
                    continue;
                };
                let files = report_files(&mut afc, &path).await?;
                found.push(Found {
                    path,
                    size: files.iter().map(|f| f.1).sum(),
                    date: chrono::DateTime::from_timestamp_nanos(i.modified).into(),
                });
            }
        }
        found.sort_by_key(|f| std::cmp::Reverse(f.date));
        self.change(|s| s.reports = Some(found));
        Ok(())
    }

    /// Copies a report from the iPhone to memory, and reads it.
    async fn open(
        &self,
        provider: &UsbmuxdProvider,
        found: &Found,
    ) -> Result<Result<Phone, String>, IdeviceError> {
        self.job(Job::Copying {
            done: 0,
            total: found.size,
        });
        let icons = Icons::start(provider);
        let (about, apps) = tokio::try_join!(details(provider), apps(provider, false))?;
        let mut afc = open::<CrashReportCopyMobileClient>(provider)
            .await?
            .to_afc_client();
        let mut files = vec![];
        let mut done = 0;
        for (path, size) in report_files(&mut afc, &found.path).await? {
            let mut data = Vec::with_capacity(size as usize);
            let mut file = afc.open(path.clone(), AfcFopenMode::RdOnly).await?;
            while (data.len() as u64) < size {
                let part = file.read_n(CHUNK.min(size as usize - data.len())).await?;
                if part.is_empty() {
                    let e = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
                    return Err(e.into());
                }
                done += part.len() as u64;
                data.extend(part);
                self.job(Job::Copying {
                    done,
                    total: found.size,
                });
            }
            file.close().await?;
            files.push((path, data));
        }

        let hands = self.clone();
        let total = found.size;
        let colors = icons.colors().await;
        let installed = Installed::new(&provider.udid, &apps);
        let read = tokio::task::spawn_blocking(move || {
            let count = AtomicU64::new(0);
            let mut reader = Reader::new(folders(&apps), colors);
            hands.reading(total, &count, || {
                for (path, data) in files {
                    let from = Cursor::new(data);
                    reader.read(
                        &path,
                        &mut crate::report::Counted {
                            from,
                            count: &count,
                        },
                    )?;
                }
                let mut phone = reader.finish(about)?;
                phone.installed = Some(installed);
                Ok(phone)
            })
        });
        read.await
            .map_err(|e| IdeviceError::InternalError(e.to_string()))
    }
}

pub async fn open<S: IdeviceService>(provider: &UsbmuxdProvider) -> Result<S, IdeviceError> {
    patiently!(S::connect(provider))
}

type Iphones = Result<Vec<UsbmuxdDevice>, IdeviceError>;

/// The iPhones that are plugged in with a cable. It fails if nothing in the computer talks to iPhones.
async fn plugged() -> Iphones {
    let address = UsbmuxdAddr::from_env_var()?;
    let mut service = patiently!(address.connect(0))?;
    let devices = service.get_devices().await?;
    Ok(devices
        .into_iter()
        .filter(|d| d.connection_type == Connection::Usb)
        .collect())
}

/// It says it also before somebody taps "Trust" on it.
async fn iphone_name(d: &UsbmuxdDevice) -> Result<String, IdeviceError> {
    let provider = d.to_provider(UsbmuxdAddr::from_env_var()?, "phonediskgrid");
    let mut lockdown = open::<LockdownClient>(&provider).await?;
    let name = lockdown.get_value(Some("DeviceName"), None).await?;
    name.into_string()
        .ok_or_else(|| IdeviceError::UnexpectedResponse("a name that is not words".into()))
}

fn explain(e: &IdeviceError) -> String {
    match std::error::Error::source(e) {
        Some(cause) => format!("{e}: {cause}"),
        None => e.to_string(),
    }
}

async fn details(provider: &UsbmuxdProvider) -> Result<Details, IdeviceError> {
    let mut lockdown = open::<LockdownClient>(provider).await?;
    let key = patiently!(provider.get_pairing_file())?;
    lockdown.start_session(&key).await?;
    let mut about = Details::default();
    for (key, place) in [
        ("DeviceName", &mut about.name),
        ("ProductType", &mut about.model),
        ("ProductVersion", &mut about.ios),
    ] {
        let value = lockdown.get_value(Some(key), None).await?;
        *place = value.into_string().unwrap_or_default();
    }
    about.model = models::model(&about.model).to_owned();
    if let Ok(disk) = lockdown.get_value(None, Some("com.apple.disk_usage")).await {
        about.total = whole(&disk, "TotalDiskCapacity");
        about.system = whole(&disk, "TotalSystemCapacity");
    }
    let mut afc = open::<AfcClient>(provider).await?;
    let disk = afc.get_device_info().await?;
    about.free = disk.free_bytes as u64;
    if about.total == 0 {
        about.total = disk.total_bytes as u64;
    }
    Ok(about)
}

/// The reason, if the app is still there.
async fn delete_app(
    provider: &UsbmuxdProvider,
    name: &str,
    id: &str,
) -> Result<Result<(), String>, IdeviceError> {
    // What the window knows can be old: the iPhone has the last word on which app this is.
    let now = installed_app(provider, id).await?;
    if now
        .as_ref()
        .is_none_or(|a| shown_name(id, &app_name(a)) != name)
    {
        return Ok(Err(not_deleted(name, CHANGED)));
    }
    let mut service = open::<InstallationProxyClient>(provider).await?;
    let answer = timeout(DELETE_WAIT, service.uninstall(id, None)).await;
    // Whatever it answered, what counts is if it is still there.
    if installed_app(provider, id).await?.is_none() {
        return Ok(Ok(()));
    }
    let why = match answer {
        Ok(Err(e)) => explain(&e),
        Ok(Ok(())) => "it did not say why".into(),
        Err(_) => "it is taking too long: scan again to know if it did".into(),
    };
    Ok(Err(say(
        "The iPhone did not delete {}. ({})",
        &[name, t(&why)],
    )))
}

/// What the camera mode needs to find a file without a doubt.
async fn sought(afc: &mut AfcClient, path: &str) -> Result<Option<camera::Sought>, IdeviceError> {
    let Some(about) = info(afc, path).await?.filter(|i| i.file) else {
        return Ok(None);
    };
    let mut moments = vec![];
    if !is_video(path) {
        let mut head = vec![];
        let mut file = match afc.open(path, AfcFopenMode::RdOnly).await {
            Ok(file) => file,
            Err(IdeviceError::Afc(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        let read = AsyncReadExt::take(&mut file, HEAD)
            .read_to_end(&mut head)
            .await;
        file.close().await?;
        read?;
        moments = camera::taken(&head);
    }
    moments.extend([about.modified, about.created].map(|n| n / NANOS));
    Ok(Some(camera::Sought {
        path: path.into(),
        size: about.size,
        moments,
    }))
}

async fn who(provider: &UsbmuxdProvider) -> Result<camera::Who, IdeviceError> {
    let mut lockdown = open::<LockdownClient>(provider).await?;
    let key = patiently!(provider.get_pairing_file())?;
    lockdown.start_session(&key).await?;
    let serial = lockdown.get_value(Some("SerialNumber"), None).await?;
    Ok(camera::Who {
        udid: provider.udid.clone(),
        serial: serial.into_string().unwrap_or_default(),
    })
}

const CHANGED: &str = "the iPhone does not have it like that any more. Scan again";

fn not_deleted(name: &str, why: &str) -> String {
    say("{} was not deleted: {}.", &[name, t(why)])
}

/// The same, with a photo or a video of the camera roll.
async fn delete_photo(
    provider: &UsbmuxdProvider,
    name: &str,
    photo: &Wanted,
    known: &Arc<Mutex<camera::Known>>,
) -> Result<Result<(), String>, IdeviceError> {
    let mut afc = open::<AfcClient>(provider).await?;
    if !still(&mut afc, photo).await? {
        return Ok(Err(not_deleted(name, CHANGED)));
    }
    let who = who(provider).await?;
    let Some(sought) = sought(&mut afc, &photo.path).await? else {
        return Ok(Err(not_deleted(name, "iOS does not let it be read")));
    };
    let known = known.clone();
    let answer = tokio::task::spawn_blocking(move || {
        let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
        camera::delete(&who, &sought, &mut known)
    });
    let answer = answer.await;
    let answer = answer.unwrap_or_else(|e| Err(e.to_string()));
    // Whatever it answered, what counts is if it is still there. It can take a moment to go away.
    let mut left = if answer.is_ok() { 20 } else { 1 };
    while left > 0 {
        if !still(&mut afc, photo).await? {
            return Ok(Ok(()));
        }
        left -= 1;
        sleep(Duration::from_millis(250)).await;
    }
    let why = answer.err();
    let why = why.unwrap_or_else(|| "the iPhone said yes, but it is still there".into());
    Ok(Err(not_deleted(name, &why)))
}

/// One of the apps that the person installed, if the iPhone has it now.
async fn installed_app(
    provider: &UsbmuxdProvider,
    id: &str,
) -> Result<Option<plist::Value>, IdeviceError> {
    let mut service = open::<InstallationProxyClient>(provider).await?;
    let mut found = service
        .get_apps(Some("User"), Some(vec![id.to_owned()]))
        .await?;
    Ok(found.remove(id))
}

/// The phone that was read, and the apps of an iPhone that can be deleted: the ones that the person installed.
#[derive(Default)]
pub struct Installed {
    udid: String,
    /// The name that is shown -> the identifier, or why it cannot be deleted.
    ids: HashMap<String, Result<String, &'static str>>,
}

impl Installed {
    pub fn new(udid: &str, apps: &[plist::Value]) -> Self {
        let mut ids = HashMap::new();
        for a in apps {
            let id = text(a, "CFBundleIdentifier");
            let user = text(a, "ApplicationType") == "User" && !id.is_empty();
            ids.entry(shown_name(&id, &app_name(a)).to_owned())
                .and_modify(|before| *before = Err("Two apps have this name"))
                .or_insert(if user {
                    Ok(id)
                } else {
                    Err("It came with iOS")
                });
        }
        Self {
            udid: udid.into(),
            ids,
        }
    }

    pub fn app(&self, name: &str) -> Result<Doomed, &'static str> {
        let id = self.ids.get(name).cloned();
        let id = id.unwrap_or(Err("The iPhone does not show it as an app"))?;
        Ok(Doomed {
            udid: self.udid.clone(),
            name: name.into(),
            what: What::App(id),
        })
    }

    pub fn photo(&self, name: &str, photo: Wanted) -> Doomed {
        Doomed {
            udid: self.udid.clone(),
            name: name.into(),
            what: What::Photo(photo),
        }
    }

    pub fn file(&self, name: &str, file: Wanted) -> Doomed {
        Doomed {
            udid: self.udid.clone(),
            name: name.into(),
            what: What::File(file),
        }
    }
}

/// The installed apps. iOS takes a few seconds to add up their sizes.
async fn apps(provider: &UsbmuxdProvider, sizes: bool) -> Result<Vec<plist::Value>, IdeviceError> {
    let mut wanted = vec![
        "CFBundleIdentifier",
        "CFBundleDisplayName",
        "CFBundleName",
        "Path",
        "Container",
        "GroupContainers",
        "ApplicationType",
    ];
    if sizes {
        wanted.extend(["StaticDiskUsage", "DynamicDiskUsage"]);
    }
    let wanted = wanted.into_iter().map(plist::Value::from).collect();
    let options = plist::Dictionary::from_iter([
        ("ApplicationType", plist::Value::from("Any")),
        ("ReturnAttributes", plist::Value::Array(wanted)),
    ]);
    let mut service = open::<InstallationProxyClient>(provider).await?;
    service.browse(Some(options.into())).await
}

/// The colours of the icons, read while other things are being done.
struct Icons {
    found: Arc<Mutex<Colors>>,
    /// If the scan is left halfway, this ends too.
    work: JoinSet<Result<(), IdeviceError>>,
}

impl Icons {
    fn start(provider: &UsbmuxdProvider) -> Self {
        let found = Arc::default();
        let mut work = JoinSet::new();
        work.spawn(icons(provider.clone(), Arc::clone(&found)));
        Self { found, work }
    }

    /// What there is by now. An app without icon gets a colour from its name.
    async fn colors(mut self) -> Colors {
        let _ = timeout(ICONS_WAIT, self.work.join_next()).await;
        std::mem::take(&mut *self.found.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

async fn icons(provider: UsbmuxdProvider, found: Arc<Mutex<Colors>>) -> Result<(), IdeviceError> {
    let pending: Vec<_> = apps(&provider, false)
        .await?
        .iter()
        .map(|a| (text(a, "CFBundleIdentifier"), app_name(a)))
        .collect();
    let pending = Arc::new(Mutex::new(pending));
    let mut workers = JoinSet::new();
    for _ in 0..ICON_CONNECTIONS {
        workers.spawn(read_icons(provider.clone(), pending.clone(), found.clone()));
    }
    while let Some(ended) = workers.join_next().await {
        ended.map_err(|e| IdeviceError::InternalError(e.to_string()))??;
    }
    Ok(())
}

async fn read_icons(
    provider: UsbmuxdProvider,
    pending: Arc<Mutex<Vec<(String, String)>>>,
    found: Arc<Mutex<Colors>>,
) -> Result<(), IdeviceError> {
    let mut service = open::<SpringBoardServicesClient>(&provider).await?;
    loop {
        let next = pending.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let Some((id, name)) = next else {
            return Ok(());
        };
        let png = match service.get_icon_pngdata(id.clone()).await {
            Ok(png) => png,
            // Apps without a window have no icon.
            Err(IdeviceError::UnexpectedResponse(_)) => continue,
            Err(e) => return Err(e),
        };
        let color = tokio::task::spawn_blocking(move || {
            let icon = eframe::icon_data::from_png_bytes(&png).ok()?;
            main_color(&icon.rgba)
        });
        if let Ok(Some(color)) = color.await {
            let mut found = found.lock().unwrap_or_else(|e| e.into_inner());
            found.insert(shown_name(&id, &name).to_owned(), color);
            found.insert(name, color);
        }
    }
}

fn text(a: &plist::Value, key: &str) -> String {
    let value = a.as_dictionary().and_then(|d| d.get(key));
    value
        .and_then(|v| v.as_string())
        .unwrap_or_default()
        .to_owned()
}

fn whole(a: &plist::Value, key: &str) -> u64 {
    let value = a.as_dictionary().and_then(|d| d.get(key));
    value.and_then(|v| v.as_unsigned_integer()).unwrap_or(0)
}

fn app_name(a: &plist::Value) -> String {
    // Some names come with marks that cannot be seen, and that would spoil the order.
    let hidden = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    ["CFBundleDisplayName", "CFBundleName", "CFBundleIdentifier"]
        .into_iter()
        .map(|key| text(a, key).replace(hidden, "").trim().to_owned())
        .find(|name| !name.is_empty())
        .unwrap_or_default()
}

/// UUID of each app folder -> name of the app, to name the paths in the report.
fn folders(apps: &[plist::Value]) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for a in apps {
        let groups = a.as_dictionary().and_then(|d| d.get("GroupContainers"));
        let groups = groups.and_then(|g| g.as_dictionary());
        let groups = groups.into_iter().flat_map(|g| g.values());
        let groups = groups.filter_map(|p| p.as_string().map(str::to_owned));
        for path in [text(a, "Path"), text(a, "Container")]
            .into_iter()
            .chain(groups)
        {
            if let Some(uuid) = path.split('/').find(|p| is_uuid(p)) {
                names
                    .entry(uuid.to_uppercase())
                    .or_insert_with(|| app_name(a));
            }
        }
    }
    names
}

pub struct Info {
    folder: bool,
    file: bool,
    blocks: u64,
    size: u64,
    /// In nanoseconds.
    modified: i64,
    created: i64,
}

impl Info {
    /// Blocks, not size: a photo that is only in iCloud takes no space here.
    pub fn space(&self) -> u64 {
        self.blocks * 512
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn date(&self) -> u32 {
        let seconds = |nanos: i64| (nanos / NANOS).max(0) as u64;
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        when(seconds(self.modified), seconds(self.created), now)
    }
}

/// None if iOS does not let this one be seen.
pub async fn info(afc: &mut AfcClient, path: &str) -> Result<Option<Info>, IdeviceError> {
    let values = match afc.get_file_info_raw(path).await {
        Ok(v) => v,
        Err(IdeviceError::Afc(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    let number = |key: &str| {
        values
            .get(key)
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let kind = values.get("st_ifmt").map_or("", String::as_str);
    Ok(Some(Info {
        folder: kind == "S_IFDIR",
        file: kind == "S_IFREG",
        blocks: number("st_blocks").max(0) as u64,
        size: number("st_size").max(0) as u64,
        modified: number("st_mtime"),
        created: number("st_birthtime"),
    }))
}

/// The full paths inside a folder. Empty if iOS does not let it be seen.
pub async fn list(afc: &mut AfcClient, folder: &str) -> Result<Vec<String>, IdeviceError> {
    let names = match afc.list_dir(folder).await {
        Ok(names) => names,
        Err(IdeviceError::Afc(_)) => vec![],
        Err(e) => return Err(e),
    };
    let folder = folder.trim_end_matches('/');
    let names = names.into_iter().filter(|n| n != "." && n != "..");
    Ok(names.map(|n| format!("{folder}/{n}")).collect())
}

fn is_report(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("FilesystemMeta")
}

/// iOS keeps a report as one file, or as a folder with its lists.
async fn report_files(afc: &mut AfcClient, path: &str) -> Result<Vec<(String, u64)>, IdeviceError> {
    let (mut files, mut pending) = (vec![], vec![path.to_owned()]);
    while let Some(path) = pending.pop() {
        match info(afc, &path).await? {
            Some(i) if i.folder => pending.extend(list(afc, &path).await?),
            Some(i) if i.file => files.push((path, i.size)),
            _ => {}
        }
    }
    Ok(files)
}

enum Step {
    List(String),
    Ask(Vec<String>),
}

#[derive(Default)]
struct Walk {
    pending: Vec<Step>,
    busy: usize,
    files: Vec<Media>,
    bytes: u64,
}

/// One of the connections that go through the files. It ends when none is left.
async fn walk(provider: UsbmuxdProvider, shared: Arc<Mutex<Walk>>) -> Result<(), IdeviceError> {
    let mut afc = open::<AfcClient>(&provider).await?;
    let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let step = {
            let mut w = lock();
            let step = w.pending.pop();
            w.busy += usize::from(step.is_some());
            if step.is_none() && w.busy == 0 {
                return Ok(());
            }
            step
        };
        match step {
            None => {
                sleep(Duration::from_millis(3)).await;
                continue;
            }
            Some(Step::List(folder)) => {
                let paths = list(&mut afc, &folder).await?;
                let steps = paths.chunks(64).map(|c| Step::Ask(c.to_vec()));
                lock().pending.extend(steps);
            }
            Some(Step::Ask(paths)) => {
                for path in paths {
                    match info(&mut afc, &path).await? {
                        Some(i) if i.folder => lock().pending.push(Step::List(path)),
                        Some(i) if i.file => {
                            let mut w = lock();
                            w.bytes += i.space();
                            w.files.push(Media {
                                path,
                                size: i.space(),
                                exact: i.size,
                                modified: i.date(),
                            });
                        }
                        _ => {}
                    }
                }
            }
        }
        lock().busy -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(values: &[(&str, plist::Value)]) -> plist::Value {
        plist::Dictionary::from_iter(values.iter().cloned()).into()
    }

    #[test]
    fn the_chosen_phone_goes_first() {
        let iphone = |udid: &str| UsbmuxdDevice {
            connection_type: Connection::Usb,
            udid: udid.into(),
            device_id: 1,
        };
        let android = |id: &str, who: &str| Place {
            id: id.into(),
            who: who.into(),
            name: String::new(),
            files: true,
        };
        let whose = |wanted: Option<Which>, iphones: &[&str], androids: &[Place]| {
            let iphones: Vec<_> = iphones.iter().map(|u| iphone(u)).collect();
            match turn(wanted.as_ref(), &iphones, androids) {
                Some(Turn::Iphone(d)) => d.udid,
                Some(Turn::Android(only)) => only.unwrap_or("any".into()),
                None => "nobody".into(),
            }
        };
        let two = [android("1", "A"), android("2", "B")];
        let chosen = |who: &str| Some(Which::Android(who.into()));
        assert_eq!(whose(None, &["one", "two"], &two), "one");
        assert_eq!(whose(None, &[], &two), "any");
        assert_eq!(whose(chosen("B"), &["one"], &two), "2");
        assert_eq!(
            whose(Some(Which::Iphone("two".into())), &["one", "two"], &two),
            "two"
        );
        // It is not there.
        assert_eq!(whose(chosen("C"), &["one"], &two), "nobody");
        assert_eq!(whose(chosen("C"), &["one"], &[]), "nobody");
        assert_eq!(
            whose(Some(Which::Iphone("two".into())), &["one"], &two),
            "nobody"
        );
    }

    #[test]
    fn names_of_apps_and_of_their_folders() {
        let uuid = |c: &str| format!("{}-1111-2222-3333-444444444444", c.repeat(8));
        let groups = app(&[("group.x", format!("/x/{}", uuid("c")).into())]);
        let a = app(&[
            ("CFBundleIdentifier", "net.whatsapp".into()),
            ("CFBundleDisplayName", "\u{200e}WhatsApp ".into()),
            ("Path", format!("/x/{}/WhatsApp.app", uuid("A")).into()),
            ("GroupContainers", groups),
            ("StaticDiskUsage", 5.into()),
        ]);
        assert_eq!(app_name(&a), "WhatsApp");
        assert_eq!(
            (whole(&a, "StaticDiskUsage"), whole(&a, "DynamicDiskUsage")),
            (5, 0)
        );
        let names = folders(&[a, app(&[("CFBundleIdentifier", "only.id".into())])]);
        assert_eq!(names.len(), 2);
        assert_eq!(names[&uuid("C")], "WhatsApp");
    }

    #[test]
    fn only_the_apps_of_the_person_can_be_deleted() {
        let named = |id: &str, name: &str, kind: &str| {
            app(&[
                ("CFBundleIdentifier", id.into()),
                ("CFBundleDisplayName", name.into()),
                ("ApplicationType", kind.into()),
            ])
        };
        let all = Installed::new(
            "one",
            &[
                named("com.game", "Game", "User"),
                named("com.apple.Maps", "Maps", "System"),
                named("com.a.notes", "Notes", "User"),
                named("com.b.notes", "Notes", "User"),
                app(&[("CFBundleIdentifier", "com.unknown".into())]),
            ],
        );
        let game = all.app("Game").unwrap();
        assert_eq!(
            (&*game.udid, game.what),
            ("one", What::App("com.game".into()))
        );
        for other in ["Maps", "Notes", "com.unknown", "Something else"] {
            assert!(all.app(other).is_err(), "{other}");
        }
    }

    #[tokio::test]
    async fn asks_again_only_when_the_line_is_full() {
        let fails = |kind: std::io::ErrorKind| IdeviceError::Socket(kind.into());
        let mut times = 0;
        let mut ask = |kind| {
            times += 1;
            let answer = if times < 4 {
                Err(fails(kind))
            } else {
                Ok(times)
            };
            std::future::ready(answer)
        };
        let answer = patiently!(ask(std::io::ErrorKind::WouldBlock));
        assert_eq!(answer.unwrap(), 4);

        times = 0;
        let mut ask = |kind| {
            times += 1;
            std::future::ready(Err::<(), _>(fails(kind)))
        };
        let answer: Result<(), _> = patiently!(ask(std::io::ErrorKind::NotFound));
        assert!(answer.is_err());
        assert_eq!(times, 1);
    }

    /// With an iPhone, deletes nothing: cargo test --release -- --ignored --nocapture real_camera
    #[cfg(any(target_os = "linux", windows))]
    #[tokio::test]
    #[ignore]
    async fn real_camera() {
        let d = plugged().await.unwrap().remove(0);
        let provider = d.to_provider(UsbmuxdAddr::from_env_var().unwrap(), "phonediskgrid");
        let mut afc = open::<AfcClient>(&provider).await.unwrap();
        let this = who(&provider).await.unwrap();
        let mut all = vec![];
        for folder in list(&mut afc, "/DCIM").await.unwrap() {
            all.extend(list(&mut afc, &folder).await.unwrap());
        }
        let stem = |p: &str| p.rsplit_once('.').unwrap().0.to_owned();
        let photos = all.iter().filter(|p| !is_video(p)).map(|p| stem(p));
        let photos: std::collections::HashSet<_> = photos.collect();
        // The part of a Live Photo that moves is not deleted alone.
        all.retain(|p| !p.ends_with(".AAE") && !(is_video(p) && photos.contains(&stem(p))));
        let start = std::time::Instant::now();
        let (mut sure, mut doubts) = (0, std::collections::BTreeMap::new());
        let (mut times, mut known) = (vec![], camera::Known::new());
        // Some from all over, in no order. It gets faster as it knows more months.
        for i in 0.. {
            if start.elapsed().as_secs() > 60 {
                break;
            }
            let path = &all[i * 7919 % all.len()];
            let once = std::time::Instant::now();
            let Some(photo) = sought(&mut afc, path).await.unwrap() else {
                let there = info(&mut afc, path).await.unwrap();
                let what = there.map(|i| (i.file, i.size > 0, i.blocks > 0));
                let end = path.rsplit('.').next().unwrap();
                *doubts
                    .entry(format!("cannot be read: {end} {what:?}"))
                    .or_insert(0) += 1;
                continue;
            };
            match camera::rehearse(&this, &photo, &mut known) {
                Ok(()) => sure += 1,
                Err(why) => *doubts.entry(why).or_insert(0) += 1,
            }
            times.push(once.elapsed().as_secs_f32());
        }
        println!("the last one: {:.1} s", times[times.len() - 1]);
        times.sort_by(f32::total_cmp);
        println!("sure of {sure} of {}; the others: {doubts:?}", times.len());
        let (middle, worst) = (times[times.len() / 2], times[times.len() - 1]);
        println!("middle {middle:.1} s, worst {worst:.1} s");
    }

    /// With two phones: cargo test -- --ignored --nocapture real_change
    #[test]
    #[ignore]
    fn real_change() {
        let link = Link::start(|| {});
        let start = Instant::now();
        let until = |what: &dyn Fn(&Status) -> bool| {
            let since = Instant::now();
            while !what(&link.status()) {
                let status = link.status();
                assert!(
                    since.elapsed().as_secs() < 60,
                    "{:?} {:?}",
                    status.cable,
                    status.job
                );
                drop(status);
                std::thread::sleep(Duration::from_millis(10));
            }
            since.elapsed()
        };
        let ready = |which: &Which| {
            let there = |s: &Status| s.cable == Cable::Ready && s.shown.as_ref() == Some(which);
            until(&there)
        };
        until(&|s| s.phones.len() == 2 && s.phones.iter().all(|p| p.name != "iPhone"));
        let phones = link.status().phones.clone();
        println!("{:.1?}: the list has {}", start.elapsed(), phones.len());
        // The first ones are left halfway.
        for (turn, phone) in phones.iter().rev().cycle().take(6).enumerate() {
            let which = &phone.which;
            let kind = match which {
                Which::Iphone(_) => "iPhone",
                Which::Android(_) => "Android",
            };
            assert!(link.choose(which.clone()));
            let time = ready(which);
            assert!(link.result().is_none());
            link.order(Order::Scan);
            until(&|s| matches!(s.job, Some(Job::Files { files: 100.., .. })));
            if turn < 4 {
                println!("{kind}: ready in {time:.1?}, left halfway");
                continue;
            }
            until(&|s| s.job.is_none());
            assert_eq!(link.status().error, None);
            let read = link.result().unwrap();
            let files = read.tree[crate::tree::ROOT].files;
            println!(
                "{kind}: ready in {time:.1?}, {files} in the map, from {:?}",
                read.source
            );
        }
    }

    /// With an iPhone: cargo test --release -- --ignored --nocapture real_pictures
    #[test]
    #[ignore]
    fn real_pictures() {
        use crate::{
            pictures::{Wanted, find},
            tree::{Kind, ROOT},
        };
        let link = Link::start(|| {});
        let start = std::time::Instant::now();
        let mut ordered = false;
        let phone = loop {
            assert!(start.elapsed().as_secs() < 60, "{:?}", link.status().cable);
            if link.status().cable == Cable::Ready && !ordered {
                ordered = true;
                link.order(Order::Scan);
            }
            if let Some(phone) = link.result() {
                break phone;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let device = plugged().await.unwrap().remove(0);
            let provider = device.to_provider(UsbmuxdAddr::from_env_var().unwrap(), "test");
            let mut afc = open::<AfcClient>(&provider).await.unwrap();
            let mut counts = [[0; 2]; 2];
            let (mut times, mut pending) = (vec![], vec![ROOT]);
            while let Some(id) = pending.pop() {
                pending.extend(&phone.tree[id].children);
                let Some(wanted) = Wanted::new(&phone.tree, id) else {
                    continue;
                };
                let start = std::time::Instant::now();
                let found = find(&mut afc, &wanted).await.unwrap().is_some();
                times.push(start.elapsed().as_micros());
                let video = phone.tree[id].kind == Kind::Video;
                counts[usize::from(video)][usize::from(found)] += 1;
            }
            times.sort_unstable();
            println!("photos without and with a picture: {:?}", counts[0]);
            println!("videos without and with a picture: {:?}", counts[1]);
            let (middle, worst) = (times[times.len() / 2], times[times.len() - 1]);
            println!("middle {middle} us, worst {worst} us");
        });
    }

    /// What the phone that is plugged in has: REAL=iphone, or REAL=android.
    fn real_phone() -> (Link, Phone) {
        let link = Link::start(|| {});
        let start = std::time::Instant::now();
        let android = std::env::var("REAL").is_ok_and(|r| r == "android");
        let mut ordered = false;
        loop {
            assert!(start.elapsed().as_secs() < 150, "{:?}", link.status().cable);
            let all = link.status().phones.clone();
            let this = all
                .iter()
                .find(|p| matches!(p.which, Which::Android(_)) == android);
            if let Some(this) = this {
                let shown = link.status().shown.as_ref() == Some(&this.which);
                if !shown {
                    link.choose(this.which.clone());
                } else if link.status().cable == Cable::Ready && !ordered {
                    ordered = true;
                    link.order(Order::Scan);
                }
            }
            if let Some(phone) = link.result() {
                link.desk.parts.open(true);
                return (link, phone);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Plays the heaviest videos, and says if they stop. In silence, or with PULSE_SINK where nobody hears it. With a
    /// phone: REAL=iphone (or android) cargo test --release -- --ignored --nocapture real_player
    #[test]
    #[ignore]
    fn real_player() {
        use crate::{pictures::Wanted, player::Player, reader::Reader, sort::is_video, tree::ROOT};
        use std::time::Instant;
        let (link, phone) = real_phone();
        let videos = phone.tree.biggest(ROOT, 2000).into_iter();
        let videos = videos.filter_map(|id| Wanted::new(&phone.tree, id));
        let number = |name, other| std::env::var(name).map_or(other, |s| s.parse().unwrap());
        let (from, take) = (number("SKIP", 0), number("TAKE", 6));
        let videos = videos.filter(|w| is_video(&w.path)).skip(from).take(take);
        'videos: for w in videos {
            // How quick it is read, and how quick it is understood.
            let reader = || Reader::new(link.desk.parts.clone(), w.clone(), Arc::default());
            let (mut alone, mut into) = (reader(), vec![0; 1 << 16]);
            let (start, mut read) = (Instant::now(), 0);
            while start.elapsed().as_secs_f32() < 1.5 {
                match crate::film::Source::read(&mut alone, read, &mut into) {
                    Some(n) if n > 0 => read += n as u64,
                    _ => break,
                }
            }
            let speed = read as f32 / 1e6 / start.elapsed().as_secs_f32();
            drop(alone);
            let (mut rate, mut wide) = (0.0, [0, 0]);
            if let Some(mut film) = crate::film::Film::open(Box::new(reader()), &w.path, 1600, true)
            {
                let (start, mut many, mut last) = (Instant::now(), 0, 0.0);
                while start.elapsed().as_secs_f32() < 2.5
                    && let Some(piece) = film.next(f64::MIN)
                {
                    match piece {
                        crate::film::Piece::Picture(still) => {
                            (many, last) = (many + 1, still.at);
                            wide = still.image.resolution();
                        }
                        crate::film::Piece::End => break,
                        crate::film::Piece::Sound { .. } => {}
                    }
                }
                rate = many as f32 / start.elapsed().as_secs_f32();
                println!("{:.0} pictures a second has the video", many as f64 / last);
            }
            println!(
                "read at {speed:.0} MB/s, understood at {rate:.0} pictures a second, {wide:?}"
            );
            let (parts, file) = (link.desk.parts.clone(), w.clone());
            let source =
                |over| -> Box<dyn crate::film::Source> { Box::new(Reader::new(parts, file, over)) };
            let player = Player::new(source, &w.path, 1600, false, || {});
            let start = Instant::now();
            while player.show().0.is_none() {
                if player.show().1.failed || start.elapsed().as_secs() > 20 {
                    println!("{} MB: not opened", w.size / 1_000_000);
                    continue 'videos;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let first = start.elapsed().as_secs_f32();
            let long = player.show().1.seconds;
            let mut slow = 0f64;
            // From the start, and then from the middle.
            let mut rates = vec![];
            for from in [0.0, long / 2.0] {
                player.go(from);
                player.toggle();
                let (start, mut moved, mut shown) = (Instant::now(), None, 0);
                while start.elapsed().as_secs_f32() < 4.0 {
                    let (still, now) = player.show();
                    shown += usize::from(still.is_some());
                    if now.at > from {
                        let (since, at) = *moved.get_or_insert((Instant::now(), now.at));
                        slow = slow.max(since.elapsed().as_secs_f64() - (now.at - at));
                    }
                    if !now.playing {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(3));
                }
                let waited = moved.map(|m| (m.0 - start).as_secs_f32());
                rates.push((shown as f32 / start.elapsed().as_secs_f32(), waited));
                if player.show().1.playing {
                    player.toggle();
                }
            }
            println!(
                "{} MB, {long:.0} s: seen in {first:.2} s, pictures a second and wait {rates:.2?}, behind {slow:.2} s",
                w.size / 1_000_000
            );
        }
        let memory = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        println!("{:?}", memory.lines().find(|l| l.starts_with("VmHWM")));
    }

    /// Opens photos and videos whole, and compares them with the small pictures that the phone has of them. It only says
    /// numbers. With a phone: REAL=iphone (or android) cargo test --release -- --ignored --nocapture real_gallery
    #[test]
    #[ignore]
    fn real_gallery() {
        use crate::{
            film::{Film, Piece, Still, photo},
            pictures::Wanted,
            reader::Reader,
            sort::is_video,
            tree::ROOT,
        };
        use eframe::egui::ColorImage;
        use std::{collections::BTreeMap, time::Instant};
        let (link, phone) = real_phone();
        let (mut all, mut pending) = (BTreeMap::<String, Vec<Wanted>>::new(), vec![ROOT]);
        while let Some(id) = pending.pop() {
            pending.extend(&phone.tree[id].children);
            let parent = &phone.tree[phone.tree[id].parent].name;
            if let Some(w) = Wanted::new(&phone.tree, id).filter(|_| parent != crate::sort::LIVE) {
                let end = w.path.rsplit('.').next().unwrap().to_lowercase();
                all.entry(end).or_default().push(w);
            }
        }
        // How different they are, from 0 to 255, in some points that are in the same place once it is turned.
        let different = |big: &Still, small: &ColorImage| {
            let [a, b, c, d] = big.turn;
            let at = |image: &ColorImage, x: i32, y: i32| {
                let [wide, tall] = image.resolution().map(|v| v as i32);
                let (x, y) = ((x + 50) * wide / 100, (y + 50) * tall / 100);
                let p = image.pixels()[(y * wide + x) as usize];
                [p.r(), p.g(), p.b()]
            };
            let points = (-49..50).flat_map(|y| (-49..50).map(move |x| (x, y)));
            let all = points.flat_map(|(x, y)| {
                let (one, other) = (
                    at(&big.image, a * x + b * y, c * x + d * y),
                    at(small, x, y),
                );
                [0, 1, 2].map(|i| f32::from(one[i].abs_diff(other[i])))
            });
            all.sum::<f32>() / 99.0 / 99.0 / 3.0
        };
        let middle = |mut all: Vec<f32>| {
            all.sort_by(f32::total_cmp);
            let worst = all.last().copied().unwrap_or(-1.0);
            (all.get(all.len() / 2).copied().unwrap_or(-1.0), worst)
        };
        for (end, files) in all {
            let (mut first, mut far, mut speeds, mut none) = (vec![], vec![], vec![], 0);
            let kind = Instant::now();
            for i in 0..files.len().min(40) {
                if kind.elapsed().as_secs() > 8 {
                    break;
                }
                let w = &files[i * 7919 % files.len()];
                link.desk.want(w.clone());
                let small = loop {
                    if let Some(found) = link.desk.found().into_iter().find(|f| f.0 == *w) {
                        break found.1;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                };
                let start = Instant::now();
                let source = Reader::new(link.desk.parts.clone(), w.clone(), Arc::default());
                if !is_video(&w.path) {
                    let Some(still) = photo(Box::new(source), &w.path, 2560) else {
                        none += 1;
                        continue;
                    };
                    first.push(start.elapsed().as_secs_f32());
                    far.extend(small.map(|small| different(&still, &small)));
                    continue;
                }
                let Some(mut film) = Film::open(Box::new(source), &w.path, 1600, true) else {
                    none += 1;
                    continue;
                };
                // The small one can be of any moment: the nearest one.
                let (mut took, mut last, mut best) = (None, 0.0, f32::MAX);
                while last < 2.0
                    && let Some(piece) = film.next(f64::MIN)
                {
                    match piece {
                        Piece::Picture(still) => {
                            last = still.at;
                            took = took.or(Some(start.elapsed()));
                            if let Some(small) = &small {
                                best = best.min(different(&still, small));
                            }
                        }
                        Piece::Sound { .. } => {}
                        Piece::End => break,
                    }
                }
                first.extend(took.map(|t| t.as_secs_f32()));
                far.extend((best < f32::MAX).then_some(best));
                if last > 1.0 {
                    speeds.push(start.elapsed().as_secs_f32() / last as f32);
                }
            }
            let (many, total) = (first.len(), files.len());
            println!("{end}: {many} of {total}, {none} not opened");
            println!(
                "   seconds until it is seen, middle and worst: {:.2?}",
                middle(first)
            );
            println!("   different from the small one: {:.1?}", middle(far));
            if !speeds.is_empty() {
                println!(
                    "   seconds for each second of video: {:.2?}",
                    middle(speeds)
                );
            }
        }
    }

    /// With an iPhone: cargo test --release -- --ignored --nocapture real_iphone
    #[test]
    #[ignore]
    fn real_iphone() {
        let link = Link::start(|| {});
        let wait = |what: &str, ready: &dyn Fn(&Status) -> bool| {
            let start = std::time::Instant::now();
            while !ready(&link.status()) {
                assert!(
                    start.elapsed().as_secs() < 90,
                    "{what}: {:?}",
                    link.status().cable
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            println!("{what}: {:.1} s", start.elapsed().as_secs_f32());
        };
        let show = |p: Phone| {
            println!(
                "  {} · {} of {}, {} files",
                p.about, p.used, p.total, p.tree[0].files
            );
            for &c in &p.tree[0].children {
                println!("  {:>14}  {}", p.tree[c].size, p.tree[c].name);
            }
            // Nothing is deleted: it only counts the ones that could be.
            let ours = p.installed.as_ref().unwrap();
            let kids = |id: u32| p.tree[id].children.iter();
            let apps = kids(0).find(|&&id| p.tree[id].kind == crate::tree::Kind::Apps);
            let mut can = 0;
            let mut cannot = std::collections::BTreeMap::new();
            for &id in kids(*apps.unwrap()) {
                match ours.app(&p.tree[id].name) {
                    Ok(_) => can += 1,
                    Err(why) => *cannot.entry(why).or_insert(0) += 1,
                }
            }
            println!("  apps that can be deleted: {can}; the others: {cannot:?}");
        };
        wait("connect", &|s| s.cable == Cable::Ready);
        link.order(Order::Scan);
        wait("start", &|s| s.job.is_some());
        wait("files", &|s| matches!(s.job, Some(Job::Files { .. })));
        // The last part can be over before looking.
        wait("apps", &|s| matches!(s.job, Some(Job::Apps) | None));
        wait("scan", &|s| s.job.is_none());
        assert_eq!(link.status().error, None);
        show(link.result().unwrap());
        link.order(Order::Look);
        wait("look", &|s| s.reports.is_some());
        let first = link.status().reports.clone().unwrap().into_iter().next();
        if let Some(found) = first {
            println!("  {} bytes, {}", found.size, found.date);
            wait("idle", &|s| s.job.is_none());
            link.order(Order::Open(found));
            wait("start", &|s| s.job.is_some());
            wait("open", &|s| s.job.is_none());
            assert_eq!(link.status().error, None);
            show(link.result().unwrap());
        }
    }
}
