//! Reads a photo or a video from the phone in parts, as they are needed.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

use tokio::sync::Notify;

use crate::{film::Source, pictures::Wanted};

/// How much is asked for each time.
pub const PART: usize = 1 << 20;
/// How many parts are asked for before they are needed.
const AHEAD: u64 = 3;

/// A part of a file, and how long the whole file is.
pub struct Part {
    pub total: u64,
    pub data: Vec<u8>,
}

/// Somebody waits for a part of a file.
pub struct Request {
    pub file: Wanted,
    pub at: u64,
    /// It is there while somebody still waits for it.
    waiting: Weak<()>,
    answer: mpsc::Sender<Option<Part>>,
}

impl Request {
    /// None if the phone does not have the file any more, or not like that.
    pub fn give(self, part: Option<Part>) {
        let _ = self.answer.send(part);
    }
}

/// What the readers ask to the thread that talks to the phone.
#[derive(Default)]
pub struct Requests {
    all: Mutex<VecDeque<Request>>,
    ring: Notify,
    /// If there is somebody to answer them.
    here: AtomicBool,
}

impl Requests {
    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Request>> {
        self.all.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub async fn next(&self) -> Request {
        loop {
            let first = {
                let mut all = self.lock();
                all.retain(|r| r.waiting.strong_count() > 0);
                all.pop_front()
            };
            match first {
                Some(request) => return request,
                None => self.ring.notified().await,
            }
        }
    }

    /// Without a phone, nobody has to wait.
    pub fn open(&self, here: bool) {
        if self.here.swap(here, Relaxed) && !here {
            self.lock().clear();
        }
    }
}

/// One file of the phone.
pub struct Reader {
    requests: Arc<Requests>,
    file: Wanted,
    /// Nobody needs it any more.
    over: Arc<AtomicBool>,
    total: Option<u64>,
    coming: HashMap<u64, (Arc<()>, mpsc::Receiver<Option<Part>>)>,
    /// The last ones that came.
    here: VecDeque<(u64, Vec<u8>)>,
}

impl Reader {
    pub fn new(requests: Arc<Requests>, file: Wanted, over: Arc<AtomicBool>) -> Self {
        Self {
            requests,
            file,
            over,
            total: None,
            coming: HashMap::new(),
            here: VecDeque::new(),
        }
    }

    fn ask(&mut self, which: u64) {
        let here = self.here.iter().any(|(n, _)| *n == which);
        if here || self.coming.contains_key(&which) {
            return;
        }
        let (answer, hear) = mpsc::channel();
        let waiting = Arc::new(());
        let weak = Arc::downgrade(&waiting);
        self.coming.insert(which, (waiting, hear));
        self.requests.lock().push_back(Request {
            file: self.file.clone(),
            at: which * PART as u64,
            waiting: weak,
            answer,
        });
        self.requests.ring.notify_one();
    }

    /// Makes sure that the part is in `here`. None if it cannot be.
    fn bring(&mut self, which: u64) -> Option<()> {
        if self.here.iter().any(|(n, _)| *n == which) {
            return Some(());
        }
        self.ask(which);
        let (_waiting, hear) = self.coming.remove(&which)?;
        let part = loop {
            match hear.recv_timeout(Duration::from_millis(50)) {
                Ok(part) => break part?,
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.over.load(Relaxed) || !self.requests.here.load(Relaxed) {
                        return None;
                    }
                }
            }
        };
        self.total = Some(part.total);
        if self.here.len() > AHEAD as usize {
            self.here.pop_front();
        }
        self.here.push_back((which, part.data));
        Some(())
    }
}

impl Source for Reader {
    fn size(&mut self) -> Option<u64> {
        if self.total.is_none() {
            self.bring(0)?;
        }
        self.total
    }

    fn read(&mut self, at: u64, into: &mut [u8]) -> Option<usize> {
        if self.over.load(Relaxed) {
            return None;
        }
        let total = self.size()?;
        if at >= total {
            return Some(0);
        }
        let which = at / PART as u64;
        // It went somewhere else: what was coming is not needed.
        self.coming
            .retain(|n, _| (which..=which + AHEAD).contains(n));
        self.bring(which)?;
        for next in which + 1..=which + AHEAD {
            if next * (PART as u64) < total {
                self.ask(next);
            }
        }
        let (_, data) = self.here.iter().find(|(n, _)| *n == which)?;
        let from = (at - which * PART as u64) as usize;
        let data = data.get(from..).filter(|d| !d.is_empty())?;
        let many = data.len().min(into.len());
        into[..many].copy_from_slice(&data[..many]);
        Some(many)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Answers as a phone with those files would do, from another thread.
    pub fn phone(requests: Arc<Requests>, files: Vec<(Wanted, Vec<u8>)>) {
        requests.open(true);
        std::thread::spawn(move || {
            let time = tokio::runtime::Builder::new_current_thread().build();
            time.unwrap().block_on(async {
                loop {
                    let request = requests.next().await;
                    let file = files.iter().find(|f| f.0 == request.file);
                    let part = file.map(|(_, data)| {
                        let from = (request.at as usize).min(data.len());
                        let to = (from + PART).min(data.len());
                        Part {
                            total: data.len() as u64,
                            data: data[from..to].to_vec(),
                        }
                    });
                    request.give(part);
                }
            });
        });
    }

    pub fn wanted(path: &str) -> Wanted {
        Wanted {
            path: path.into(),
            size: 1,
            modified: 1,
        }
    }

    #[test]
    fn reads_the_same_from_anywhere() {
        let data: Vec<u8> = (0..PART * 5 + 1234).map(|i| (i * 7 / 5) as u8).collect();
        let requests = Arc::new(Requests::default());
        phone(requests.clone(), vec![(wanted("/a"), data.clone())]);
        let mut reader = Reader::new(requests.clone(), wanted("/a"), Arc::default());
        assert_eq!(reader.size(), Some(data.len() as u64));
        let mut into = vec![0; 300_000];
        for at in [
            0,
            PART - 5,
            PART * 4 + 7,
            3,
            PART * 5 + 1230,
            PART * 2,
            PART,
        ] {
            let many = reader.read(at as u64, &mut into).unwrap();
            assert!(many > 0);
            assert_eq!(into[..many], data[at..at + many], "{at}");
        }
        assert_eq!(reader.read(data.len() as u64, &mut into), Some(0));

        // Another file, or without anybody to ask.
        let mut other = Reader::new(requests.clone(), wanted("/b"), Arc::default());
        assert_eq!(other.size(), None);
        requests.open(false);
        let mut alone = Reader::new(Arc::default(), wanted("/a"), Arc::default());
        assert_eq!(alone.size(), None);
        // And when nobody needs it, it does not go on.
        reader.over.store(true, Relaxed);
        assert_eq!(reader.read(0, &mut into), None);
    }

    #[test]
    fn what_is_not_needed_is_not_brought() {
        let requests = Arc::new(Requests::default());
        requests.open(true);
        let over = Arc::new(AtomicBool::new(false));
        let mut reader = Reader::new(requests.clone(), wanted("/a"), over.clone());
        for which in 0..4 {
            reader.ask(which);
        }
        reader.ask(900);
        reader.coming.retain(|n, _| *n == 900);
        let time = tokio::runtime::Builder::new_current_thread().build();
        let first = time.unwrap().block_on(requests.next());
        assert_eq!(first.at, 900 * PART as u64);
        assert!(requests.lock().is_empty());
    }
}
