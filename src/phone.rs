//! Talks to the phone over the cable. It only reads, except to delete the app or the photo of an iPhone that the window
//! asks for.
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
    time::Duration,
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
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinSet,
    time::{sleep, timeout},
};

use crate::{
    camera,
    colors::{Colors, main_color},
    models, mtp,
    pictures::{self, Desk, Wanted, still},
    report::{Reader, when},
    sort::{AppSize, Details, Media, from_cable, is_uuid, is_video, shown_name},
    tree::Phone,
};

const LOOK_EVERY: Duration = Duration::from_millis(1200);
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

#[derive(Default)]
pub struct Status {
    pub cable: Cable,
    pub job: Option<Job>,
    pub error: Option<String>,
    /// None until they have been looked for.
    pub reports: Option<Vec<Found>>,
    /// The iPhone that is plugged in, while the cable is ready.
    pub udid: String,
    /// What is not on the iPhone any more, until the window knows.
    pub deleted: Option<Doomed>,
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
    /// The iPhone that it was seen on.
    pub udid: String,
    pub name: String,
    pub what: What,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum What {
    /// With its identifier.
    App(String),
    Photo(Wanted),
}

/// The side of the window.
pub struct Link {
    status: Arc<Mutex<Status>>,
    orders: UnboundedSender<Order>,
    results: mpsc::Receiver<Phone>,
    send_result: mpsc::Sender<Phone>,
    /// Where the pictures are asked for and left.
    pub desk: Arc<Desk>,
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
        };
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(r) => r.block_on(hands.watch(orders)),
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

    /// Opens a report that is on this computer, in another thread.
    pub fn open_file(&self, path: std::path::PathBuf, redraw: impl Fn() + Send + Sync + 'static) {
        let hands = Hands {
            status: self.status.clone(),
            results: self.send_result.clone(),
            redraw: Arc::new(redraw),
            desk: self.desk.clone(),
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

    async fn watch(self, mut orders: UnboundedReceiver<Order>) {
        // An iPhone that said no is not asked again until it is plugged in again.
        let mut refused = None;
        let mut androids = android::Androids::new(mtp::plugged, mtp::open);
        loop {
            match plugged().await {
                Err(_) => {
                    refused = None;
                    // On Linux, usbmuxd only runs while an iPhone is plugged in: if it is
                    // installed, what is missing is the cable.
                    let folders = ["/usr/bin", "/usr/sbin", "/usr/local/sbin", "/sbin"];
                    let installed = cfg!(target_os = "linux")
                        && folders
                            .iter()
                            .any(|f| std::path::Path::new(f).join("usbmuxd").exists());
                    let alone = if installed {
                        Cable::Unplugged
                    } else {
                        Cable::NoService
                    };
                    self.android(alone, &mut androids, &mut orders).await;
                }
                Ok(None) => {
                    refused = None;
                    self.android(Cable::Unplugged, &mut androids, &mut orders)
                        .await;
                }
                Ok(Some(d)) if refused == Some(d.device_id) => {}
                Ok(Some(d)) => match self.connect(&d).await {
                    Ok(provider) => self.serve(&d, &provider, &mut orders).await,
                    Err(IdeviceError::PasswordProtected | IdeviceError::DeviceLocked) => {
                        self.cable(Cable::Locked);
                    }
                    Err(IdeviceError::PairingDialogResponsePending) => self.cable(Cable::Trust),
                    Err(IdeviceError::UserDeniedPairing) => {
                        refused = Some(d.device_id);
                        self.cable(Cable::Denied);
                    }
                    Err(e) => self.cable(Cable::Failed(explain(&e))),
                },
            }
            // What was asked for before this iPhone was ready is old by now.
            while orders.try_recv().is_ok() {}
            sleep(LOOK_EVERY).await;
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
    async fn connect(&self, d: &UsbmuxdDevice) -> Result<UsbmuxdProvider, IdeviceError> {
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
                self.until_unplugged(d).await;
            } => return Err(IdeviceError::DeviceNotFound),
        };
        let mut service = patiently!(address.connect(0))?;
        service.save_pair_record(&d.udid, key.serialize()?).await?;
        Ok(provider)
    }

    async fn until_unplugged(&self, d: &UsbmuxdDevice) {
        let mut silent = false;
        loop {
            sleep(LOOK_EVERY).await;
            match plugged().await {
                Ok(Some(now)) if now.device_id == d.device_id => silent = false,
                // Once without an answer can be bad luck; twice, there is nobody.
                Err(_) if !silent => silent = true,
                _ => return,
            }
        }
    }

    /// Does what the window asks for, until the iPhone is unplugged.
    async fn serve(
        &self,
        d: &UsbmuxdDevice,
        provider: &UsbmuxdProvider,
        orders: &mut UnboundedReceiver<Order>,
    ) {
        while orders.try_recv().is_ok() {}
        lock(&self.status).udid.clone_from(&provider.udid);
        self.cable(Cable::Ready);
        // On its own, so that a scan does not make it wait. It ends when the iPhone is unplugged.
        let mut pictures = JoinSet::new();
        pictures.spawn(pictures::serve(
            provider.clone(),
            self.desk.clone(),
            self.redraw.clone(),
        ));
        let known = Arc::default();
        let gone = self.until_unplugged(d);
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
            let result = tokio::select! {
                () = &mut gone => {
                    if let Some(name) = &doomed {
                        self.done(Err(format!(
                            "The iPhone was unplugged before saying if {name} was deleted. \
                             Plug it in and scan again to know."
                        )));
                    } else if !look {
                        self.done(Err("The iPhone was unplugged. Check the cable and try again.".into()));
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
                Ok(Some(phone)) => self.done(phone),
                Err(e) if doomed.is_some() => self.done(Err(format!(
                    "The iPhone did not say if {} was deleted. Scan again to know. ({})",
                    doomed.unwrap_or_default(),
                    explain(&e)
                ))),
                Err(e) => self.done(Err(format!(
                    "Could not read the iPhone. Check the cable, unlock it and try again. ({})",
                    explain(&e)
                ))),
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
            return Ok(Err(format!(
                "{name} was not deleted: this is not the iPhone that was read."
            )));
        }
        let answer = match &this.what {
            What::App(id) => delete_app(provider, name, id).await?,
            What::Photo(photo) => delete_photo(provider, name, photo, known).await?,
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

/// The first iPhone plugged in with a cable. It fails if nothing in the computer talks to iPhones.
async fn plugged() -> Result<Option<UsbmuxdDevice>, IdeviceError> {
    let address = UsbmuxdAddr::from_env_var()?;
    let mut service = patiently!(address.connect(0))?;
    let devices = service.get_devices().await?;
    Ok(devices
        .into_iter()
        .find(|d| d.connection_type == Connection::Usb))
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
        return Ok(Err(format!(
            "{name} was not deleted: the iPhone does not have it like that any more. Scan again."
        )));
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
    Ok(Err(format!("The iPhone did not delete {name}. ({why})")))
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

/// The same, with a photo or a video of the camera roll.
async fn delete_photo(
    provider: &UsbmuxdProvider,
    name: &str,
    photo: &Wanted,
    known: &Arc<Mutex<camera::Known>>,
) -> Result<Result<(), String>, IdeviceError> {
    let mut afc = open::<AfcClient>(provider).await?;
    if !still(&mut afc, photo).await? {
        return Ok(Err(format!(
            "{name} was not deleted: the iPhone does not have it like that any more. Scan again."
        )));
    }
    let who = who(provider).await?;
    let Some(sought) = sought(&mut afc, &photo.path).await? else {
        return Ok(Err(format!(
            "{name} was not deleted: iOS does not let it be read."
        )));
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
    Ok(Err(format!("{name} was not deleted: {why}.")))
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

/// The iPhone that was read, and its apps that can be deleted: the ones that the person installed.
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
                .and_modify(|before| *before = Err("Two apps have this name."))
                .or_insert(if user {
                    Ok(id)
                } else {
                    Err("It came with iOS. It cannot be deleted from here.")
                });
        }
        Self {
            udid: udid.into(),
            ids,
        }
    }

    pub fn app(&self, name: &str) -> Result<Doomed, &'static str> {
        let id = self.ids.get(name).cloned();
        let id = id.unwrap_or(Err("The iPhone does not have it as an app."))?;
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
        let d = plugged().await.unwrap().unwrap();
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
            let device = plugged().await.unwrap().unwrap();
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
            println!("  {:?}", p.notices);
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
