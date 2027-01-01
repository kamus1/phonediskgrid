//! Plays a video: one thread understands it, another one makes it be heard, and the window asks what to show now.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use crate::{
    film::{Film, Piece, RATE, Source, Still},
    sound::Speaker,
};

/// The pictures that wait for their moment, and the seconds of sound that there have to be with them.
const PICTURES: usize = 8;
const SOUND: f64 = 0.3;
/// A picture that comes later than this is passed by, but one of them is shown from time to time.
const LATE: f64 = 0.06;
const SHOWN_EVERY: Duration = Duration::from_millis(200);
/// If it stops for longer than this in some seconds, this computer cannot follow it.
const STOPPED: f64 = 0.3;
const SOME_SECONDS: f64 = 6.0;

/// Which moment of the video is being seen.
struct Clock {
    at: f64,
    /// Since when, if it is moving.
    since: Option<Instant>,
    /// It does not go further than what there is.
    limit: f64,
}

impl Clock {
    fn now(&self) -> f64 {
        let gone = self.since.map_or(0.0, |s| s.elapsed().as_secs_f64());
        (self.at + gone).min(self.limit.max(self.at))
    }

    fn set(&mut self, at: f64, moving: bool) {
        self.at = at;
        self.since = moving.then(Instant::now);
    }
}

struct State {
    /// None until it is open.
    seconds: Option<f64>,
    failed: bool,
    playing: bool,
    muted: bool,
    /// Another moment to go to.
    go: Option<f64>,
    /// How many times it has gone to another moment.
    turn: u32,
    pictures: VecDeque<Still>,
    sounds: VecDeque<(f64, Vec<i16>)>,
    /// If it has sound.
    sound: bool,
    /// If the sound says which moment it is.
    heard: bool,
    /// There is nothing more to understand.
    end: bool,
    /// The next picture is shown even if it is not its moment.
    fresh: bool,
    clock: Clock,
}

struct Shared {
    state: Mutex<State>,
    bell: Condvar,
    over: Arc<AtomicBool>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        let wait = self.bell.wait_timeout(state, Duration::from_millis(100));
        wait.unwrap_or_else(|e| e.into_inner()).0
    }
}

/// What the window shows of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Now {
    pub at: f64,
    /// 0 until it is known.
    pub seconds: f64,
    pub playing: bool,
    pub failed: bool,
    pub sound: bool,
    /// In how long there is something else to show.
    pub wait: Option<Duration>,
}

pub struct Player {
    shared: Arc<Shared>,
}

impl Player {
    /// Brings what `source` has, and waits in the first picture. `over` is for it to stop waiting for the phone.
    pub fn new(
        source: impl FnOnce(Arc<AtomicBool>) -> Box<dyn Source>,
        name: &str,
        most: u32,
        muted: bool,
        redraw: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let over = Arc::new(AtomicBool::new(false));
        let source = source(over.clone());
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                seconds: None,
                failed: false,
                playing: false,
                muted,
                go: None,
                turn: 0,
                pictures: VecDeque::new(),
                sounds: VecDeque::new(),
                sound: false,
                heard: false,
                end: false,
                fresh: true,
                clock: Clock {
                    at: 0.0,
                    since: None,
                    limit: 0.0,
                },
            }),
            bell: Condvar::new(),
            over,
        });
        let (mine, name) = (shared.clone(), name.to_owned());
        std::thread::spawn(move || {
            if understand(&mine, source, &name, most, &redraw).is_none() {
                let mut state = mine.lock();
                (state.failed, state.playing) = (true, false);
                drop(state);
                redraw();
            }
        });
        Self { shared }
    }

    pub fn pause(&self) {
        let mut state = self.shared.lock();
        if state.playing {
            let now = state.clock.now();
            state.playing = false;
            state.clock.set(now, false);
            self.shared.bell.notify_all();
        }
    }

    pub fn toggle(&self) {
        let mut state = self.shared.lock();
        let now = state.clock.now();
        if state.playing {
            state.playing = false;
            state.clock.set(now, false);
        } else if state.end && state.pictures.is_empty() && state.go.is_none() {
            // It had ended: from the start.
            (state.go, state.playing) = (Some(0.0), true);
        } else {
            state.playing = true;
        }
        self.shared.bell.notify_all();
    }

    pub fn go(&self, at: f64) {
        let mut state = self.shared.lock();
        let at = at.clamp(0.0, state.seconds.unwrap_or(0.0).max(0.0));
        state.go = Some(at);
        state.clock.set(at, false);
        state.clock.limit = at;
        self.shared.bell.notify_all();
    }

    pub fn mute(&self, muted: bool) {
        self.shared.lock().muted = muted;
    }

    /// The picture of this moment, if it is not the one that is already shown.
    pub fn show(&self) -> (Option<Still>, Now) {
        let mut guard = self.shared.lock();
        let state = &mut *guard;
        let silent = !state.heard || state.end && state.sounds.is_empty();
        if state.playing && silent && state.go.is_none() {
            // Without sound, or once it is over, it goes with the clock of the computer.
            if let Some(last) = state.pictures.back() {
                state.clock.limit = state.clock.limit.max(last.at);
                if state.clock.since.is_none() {
                    let at = state.pictures[0].at.max(state.clock.at);
                    state.clock.set(at, true);
                }
            } else if !state.end {
                let now = state.clock.now();
                state.clock.set(now, false);
            }
        }
        let now = state.clock.now();
        let mut still = None;
        while state.go.is_none()
            && let Some(first) = state.pictures.front()
            && (state.fresh || first.at <= now)
        {
            still = state.pictures.pop_front();
            state.fresh = false;
        }
        if state.end && state.pictures.is_empty() && state.sounds.is_empty() && state.go.is_none() {
            let over = !state.heard || now + 0.01 >= state.clock.limit;
            if state.playing && over {
                state.playing = false;
                let end = state.seconds.unwrap_or(now);
                state.clock.set(end, false);
                state.clock.limit = end;
            }
        }
        let wait = state.playing.then(|| match state.pictures.front() {
            Some(next) => Duration::from_secs_f64((next.at - now).clamp(0.002, 0.1)),
            None => Duration::from_millis(15),
        });
        let seen = Now {
            at: now,
            seconds: state.seconds.unwrap_or(0.0),
            playing: state.playing,
            failed: state.failed,
            sound: state.sound,
            wait,
        };
        self.shared.bell.notify_all();
        (still, seen)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.over.store(true, Relaxed);
        self.shared.bell.notify_all();
    }
}

/// Until nobody looks at it. None if it cannot.
fn understand(
    shared: &Arc<Shared>,
    source: Box<dyn Source>,
    name: &str,
    most: u32,
    redraw: &impl Fn(),
) -> Option<()> {
    let over = || shared.over.load(Relaxed);
    let Some(mut film) = Film::open(source, name, most, true) else {
        return over().then_some(());
    };
    let sound = film.has_sound();
    {
        let mut state = shared.lock();
        state.seconds = Some(film.seconds());
        (state.sound, state.heard) = (sound, sound);
    }
    if sound {
        let mine = shared.clone();
        std::thread::spawn(move || {
            hear(&mine);
            // It was unplugged, or there is nothing to hear it with: it goes on without sound.
            let mut state = mine.lock();
            state.heard = false;
            state.sounds.clear();
            mine.bell.notify_all();
        });
    }

    let mut shown = Instant::now();
    // When it was looked at, and which moment of the video it was.
    let mut pace: Option<(Instant, f64)> = None;
    loop {
        let late = {
            let mut state = shared.lock();
            loop {
                if over() {
                    return Some(());
                }
                if state.go.is_some() {
                    break;
                }
                let sound: usize = state.sounds.iter().map(|s| s.1.len()).sum();
                let enough = !state.heard || sound as f64 / f64::from(RATE) / 2.0 >= SOUND;
                let many = state.pictures.len();
                // Without enough sound it goes on, but not for ever.
                if !state.end && (many < PICTURES || !enough && many < PICTURES * 4) {
                    break;
                }
                // It waits because there is enough: that is not being slow.
                let start = Instant::now();
                state = shared.wait(state);
                if let Some((since, _)) = &mut pace {
                    *since += start.elapsed();
                }
            }
            if let Some(at) = state.go.take() {
                state.turn += 1;
                state.pictures.clear();
                state.sounds.clear();
                (state.end, state.fresh) = (false, true);
                state.clock.set(at, false);
                state.clock.limit = at;
                drop(state);
                pace = None;
                if !film.go(at) {
                    return None;
                }
                continue;
            }
            let now = state.clock.now();
            pace = pace.filter(|_| state.playing && !state.fresh);
            match pace {
                Some((since, at)) => {
                    let gone = since.elapsed().as_secs_f64();
                    if gone - (now - at) > STOPPED {
                        film.hurry();
                    }
                    pace = pace.filter(|_| gone < SOME_SECONDS);
                }
                None if state.playing && state.clock.since.is_some() => {
                    pace = Some((Instant::now(), now));
                }
                None => {}
            }
            if state.playing && shown.elapsed() < SHOWN_EVERY && !state.fresh {
                state.clock.now() - LATE
            } else {
                f64::MIN
            }
        };
        let piece = film.next(late);
        let mut state = shared.lock();
        if state.go.is_some() {
            // It is not from where it has to go.
            continue;
        }
        match piece {
            Some(Piece::Picture(still)) => {
                shown = Instant::now();
                state.pictures.push_back(still);
                if state.fresh {
                    drop(state);
                    redraw();
                }
            }
            Some(Piece::Sound { data, at }) if state.heard => {
                state.sounds.push_back((at, data));
                shared.bell.notify_all();
            }
            Some(Piece::Sound { .. }) => {}
            Some(Piece::End) => state.end = true,
            None if over() => return Some(()),
            None => return None,
        }
    }
}

/// Sends the sound when it has to be heard, and says with it which moment it is.
fn hear(shared: &Shared) -> Option<()> {
    let mut state = shared.lock();
    while !state.playing {
        if shared.over.load(Relaxed) {
            return Some(());
        }
        state = shared.wait(state);
    }
    drop(state);
    // The tests are not heard, unless they say where.
    let loud = !cfg!(test) || std::env::var_os("PULSE_SINK").is_some();
    let mut speaker = loud.then(Speaker::open).flatten()?;
    let (mut turn, mut running) = (0, false);
    loop {
        let mut state = shared.lock();
        if shared.over.load(Relaxed) {
            speaker.stop();
            return Some(());
        }
        if running && (!state.playing || state.turn != turn) {
            drop(state);
            speaker.stop();
            running = false;
            continue;
        }
        turn = state.turn;
        // The first picture has to be there, or it would be heard before it is seen.
        let ready = state.playing && state.go.is_none() && (running || !state.pictures.is_empty());
        let Some((at, mut data)) = ready.then(|| state.sounds.pop_front()).flatten() else {
            drop(shared.wait(state));
            continue;
        };
        if state.muted {
            data.fill(0);
        }
        drop(state);
        shared.bell.notify_all();
        let end = at + data.len() as f64 / 2.0 / f64::from(RATE);
        let late = speaker.write(&data)?;
        running = true;
        let mut state = shared.lock();
        if state.playing && state.turn == turn && state.go.is_none() {
            state.clock.limit = end;
            state.clock.set(end - late, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::film::tests::{Bytes, VIDEO};

    fn play(data: &'static [u8]) -> Player {
        Player::new(|_| Box::new(Bytes(data)), "a.MOV", 80, true, || {})
    }

    /// Looks at it as the window does, until `enough`. Returns when each picture was shown, and its moment.
    fn look(player: &Player, enough: impl Fn(&Now) -> bool) -> (Vec<(f64, f64)>, Now) {
        let (start, mut seen) = (Instant::now(), vec![]);
        loop {
            let (still, now) = player.show();
            seen.extend(still.map(|s| (start.elapsed().as_secs_f64(), s.at)));
            if enough(&now) {
                return (seen, now);
            }
            assert!(start.elapsed().as_secs() < 20, "{now:?}");
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    #[test]
    fn plays_stops_and_goes_to_another_moment() {
        let player = play(VIDEO);
        // It waits in the first picture.
        let start = Instant::now();
        let (seen, now) = look(&player, |_| start.elapsed().as_millis() > 400);
        assert_eq!(seen.len(), 1);
        assert_eq!((now.at, now.playing, now.sound), (0.0, false, true));
        assert!((now.seconds - 2.0).abs() < 0.1);

        // Each picture is shown at its moment.
        player.toggle();
        let (seen, _) = look(&player, |n| n.at > 0.8);
        assert!(seen.len() > 10, "{}", seen.len());
        let (first, last) = (seen[0], seen[seen.len() - 1]);
        let (took, shown) = (last.0 - first.0, last.1 - first.1);
        assert!((took - shown).abs() < 0.15, "{shown} s in {took} s");

        // Stopped, it does not move.
        player.toggle();
        let (_, before) = look(&player, |n| !n.playing);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(player.show().1.at, before.at);

        // In another moment there is another picture, still stopped.
        player.go(1.5);
        let start = Instant::now();
        let (seen, now) = look(&player, |_| start.elapsed().as_millis() > 400);
        assert_eq!(seen.len(), 1);
        assert!((seen[0].1 - 1.5).abs() < 0.05, "{}", seen[0].1);
        assert_eq!((now.at, now.playing), (1.5, false));

        // It stops at the end, and then it starts again.
        player.toggle();
        let (_, now) = look(&player, |n| !n.playing);
        assert!((now.at - 2.0).abs() < 0.1, "{}", now.at);
        player.toggle();
        let (seen, _) = look(&player, |n| n.playing && (0.1..1.0).contains(&n.at));
        assert!(seen[0].1 < 0.1, "{}", seen[0].1);
    }

    /// With a place where nobody hears it: pactl load-module module-null-sink sink_name=nobody, and
    /// PULSE_SINK=nobody cargo test -- --ignored --nocapture real_sound
    #[test]
    #[ignore]
    fn real_sound() {
        assert!(std::env::var_os("PULSE_SINK").is_some());
        let player = Player::new(|_| Box::new(Bytes(VIDEO)), "a.MOV", 80, false, || {});
        look(&player, |n| n.seconds > 0.0);
        for _ in 0..3 {
            player.toggle();
            let (seen, now) = look(&player, |n| !n.playing);
            assert!(player.shared.lock().heard, "there is no sound");
            let first = seen.iter().find(|s| s.1 > 0.0).unwrap();
            let late = seen.iter().map(|s| (s.0 - first.0) - (s.1 - first.1));
            let (least, most) = late.fold((0f64, 0f64), |(a, b), v| (a.min(v), b.max(v)));
            println!(
                "{} pictures until {:.2}, from {least:.3} to {most:.3} s late",
                seen.len(),
                now.at
            );
            assert!(seen.len() > 45 && most - least < 0.15);
        }
    }

    /// A heavy video of this computer, in silence:
    /// FILE=<video> cargo test --release -- --ignored --nocapture real_file
    #[test]
    #[ignore]
    fn real_file() {
        let file = std::env::var("FILE").unwrap();
        let data: &'static [u8] = std::fs::read(&file).unwrap().leak();
        let mut film = crate::film::Film::open(Box::new(Bytes(data)), &file, 1600, true).unwrap();
        let (start, mut many) = (Instant::now(), 0);
        while let Some(piece) = film.next(f64::MIN) {
            match piece {
                crate::film::Piece::Picture(_) => many += 1,
                crate::film::Piece::End => break,
                crate::film::Piece::Sound { .. } => {}
            }
        }
        let most = f64::from(many) / start.elapsed().as_secs_f64();
        println!("{most:.0} pictures a second at most");
        drop(film);
        let player = Player::new(|_| Box::new(Bytes(data)), &file, 1600, true, || {});
        look(&player, |n| n.seconds > 0.0);
        player.toggle();
        let (start, mut behind) = (Instant::now(), 0f64);
        let (seen, now) = look(&player, |n| !n.playing && start.elapsed().as_secs() > 1);
        let first = seen[1];
        for s in &seen[1..] {
            behind = behind.max((s.0 - first.0) - (s.1 - first.1));
        }
        let rate = seen.len() as f64 / now.at;
        println!("{rate:.0} pictures a second, {behind:.2} s behind");
    }

    #[test]
    fn says_that_it_cannot() {
        let (_, now) = look(&play(b"this is not a video"), |n| n.failed);
        assert!(!now.playing);
        let cut = &VIDEO[..VIDEO.len() / 2];
        look(&play(cut), |n| n.failed);
    }
}
