//! Talks to the iPhone over the cable. It only reads: nothing is deleted or changed.
//! It lives in its own thread; the window sees its `Status` and sends it an `Order`.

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
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinSet,
    time::{sleep, timeout},
};

use crate::{
    colors::{Colors, main_color},
    models,
    pictures::{self, Desk},
    report::{Reader, when},
    sort::{AppSize, Details, Media, from_cable, is_uuid, shown_name},
    tree::Phone,
};

const LOOK_EVERY: Duration = Duration::from_millis(1200);
/// iOS answers one request at a time on each connection, so several are opened.
const CONNECTIONS: usize = 8;
const CHUNK: usize = 1 << 20;
const ICON_CONNECTIONS: usize = 4;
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
}

pub enum Order {
    Scan,
    Look,
    Open(Found),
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
                    self.cable(if installed {
                        Cable::Unplugged
                    } else {
                        Cable::NoService
                    });
                }
                Ok(None) => {
                    refused = None;
                    self.cable(Cable::Unplugged);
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

    /// Opens a session, asking for permission if this computer does not have it.
    async fn connect(&self, d: &UsbmuxdDevice) -> Result<UsbmuxdProvider, IdeviceError> {
        if matches!(
            lock(&self.status).cable,
            Cable::Searching | Cable::Unplugged | Cable::NoService
        ) {
            self.cable(Cable::Connecting);
        }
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
        self.cable(Cable::Ready);
        // On its own, so that a scan does not make it wait. It ends when the iPhone is unplugged.
        let mut pictures = JoinSet::new();
        pictures.spawn(pictures::serve(
            provider.clone(),
            self.desk.clone(),
            self.redraw.clone(),
        ));
        let gone = self.until_unplugged(d);
        tokio::pin!(gone);
        loop {
            let order = tokio::select! {
                () = &mut gone => break,
                order = orders.recv() => order,
            };
            let Some(order) = order else { break };
            let look = matches!(order, Order::Look);
            let result = tokio::select! {
                () = &mut gone => {
                    if !look {
                        self.done(Err("The iPhone was unplugged. Check the cable and try again.".into()));
                    }
                    break;
                }
                result = async {
                    match order {
                        Order::Scan => self.scan(provider).await.map(Some),
                        Order::Open(found) => self.open(provider, &found).await.map(Some),
                        Order::Look => self.look(provider).await.map(|()| None),
                    }
                } => result,
            };
            match result {
                Ok(None) => self.change(|s| s.job = None),
                // Nobody asked to look for reports: if it fails, there is nothing to tell.
                Err(_) if look => self.change(|s| s.job = None),
                Ok(Some(phone)) => self.done(phone),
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
        Ok(Ok(from_cable(about, &files, &apps, colors)))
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
                reader.finish(about)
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

/// The installed apps. iOS takes a few seconds to add up their sizes.
async fn apps(provider: &UsbmuxdProvider, sizes: bool) -> Result<Vec<plist::Value>, IdeviceError> {
    let mut wanted = vec![
        "CFBundleIdentifier",
        "CFBundleDisplayName",
        "CFBundleName",
        "Path",
        "Container",
        "GroupContainers",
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
        let seconds = |nanos: i64| (nanos / 1_000_000_000).max(0) as u64;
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
        };
        wait("connect", &|s| s.cable == Cable::Ready);
        link.order(Order::Scan);
        wait("start", &|s| s.job.is_some());
        wait("files", &|s| matches!(s.job, Some(Job::Files { .. })));
        wait("apps", &|s| s.job == Some(Job::Apps));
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
