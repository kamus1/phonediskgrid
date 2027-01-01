//! Understands the photos and the videos of a phone, with the part of FFmpeg that the program has inside.

use std::{
    ffi::{CString, c_char, c_int, c_void},
    io::Cursor,
    slice,
};

use eframe::egui::{Color32, ColorImage};

/// Where the right and the bottom of a picture have to go, across and down.
pub type Turn = [i32; 4];
pub const UPRIGHT: Turn = [1, 0, 0, 1];
/// How many numbers of sound there are in a second, for each ear.
pub const RATE: u32 = 48_000;

/// Where a photo or a video is read from.
pub trait Source: Send {
    fn size(&mut self) -> Option<u64>;
    /// What there is from there, at most as much as there is room. Nothing at the end, and None if it cannot.
    fn read(&mut self, at: u64, into: &mut [u8]) -> Option<usize>;
}

/// A picture, and its moment in a video.
pub struct Still {
    pub image: ColorImage,
    pub turn: Turn,
    pub at: f64,
}

pub enum Piece {
    Picture(Still),
    /// For two ears, one number for each.
    Sound {
        data: Vec<i16>,
        at: f64,
    },
    End,
}

/// The same as in film.c.
#[repr(C)]
struct Raw {
    data: *const u8,
    line: c_int,
    wide: c_int,
    tall: c_int,
    turn: [c_int; 4],
    clear: c_int,
    bright: c_int,
    samples: c_int,
    at: f64,
}

type Read = extern "C" fn(*mut c_void, i64, *mut u8, c_int) -> c_int;

unsafe extern "C" {
    fn film_open(
        read: Read,
        who: *mut c_void,
        size: i64,
        name: *const c_char,
        most: c_int,
        sound: c_int,
    ) -> *mut c_void;
    fn film_seconds(film: *const c_void) -> f64;
    fn film_has_sound(film: *const c_void) -> c_int;
    fn film_next(film: *mut c_void, piece: *mut Raw, late: f64) -> c_int;
    fn film_hurry(film: *mut c_void);
    fn film_go(film: *mut c_void, at: f64) -> c_int;
    fn film_close(film: *mut c_void);
}

extern "C" fn read(who: *mut c_void, at: i64, into: *mut u8, size: c_int) -> c_int {
    let (Ok(at), Ok(size)) = (at.try_into(), size.try_into()) else {
        return -1;
    };
    // FFmpeg only uses it between film_open and film_close, and the box is there until after that.
    let source = unsafe { &mut *who.cast::<Box<dyn Source>>() };
    let into = unsafe { slice::from_raw_parts_mut(into, size) };
    let many = source.read(at, into).map(|n| n.min(size));
    many.map_or(-1, |n| n as c_int)
}

/// A photo or a video that is open.
pub struct Film {
    raw: *mut c_void,
    source: *mut Box<dyn Source>,
    colors: Option<Colors>,
}

// It is used from one thread, that does not have to be the one that opened it.
unsafe impl Send for Film {}

impl Film {
    /// None if it cannot be understood, or read. `most` is the longest side that is worth having.
    pub fn open(mut source: Box<dyn Source>, name: &str, most: u32, sound: bool) -> Option<Self> {
        let size = source.size()?.try_into().ok()?;
        let name = CString::new(name).ok()?;
        let source = Box::into_raw(Box::new(source));
        let (most, sound) = (most as c_int, sound.into());
        let raw = unsafe { film_open(read, source.cast(), size, name.as_ptr(), most, sound) };
        let film = Self {
            raw,
            source,
            colors: None,
        };
        (!raw.is_null()).then_some(film)
    }

    /// How long it is, or 0 if it does not move.
    pub fn seconds(&self) -> f64 {
        unsafe { film_seconds(self.raw) }
    }

    pub fn has_sound(&self) -> bool {
        unsafe { film_has_sound(self.raw) != 0 }
    }

    /// What comes next, without the pictures that are before `late`. None if it cannot be understood, or read.
    pub fn next(&mut self, late: f64) -> Option<Piece> {
        let mut piece = Raw {
            data: std::ptr::null(),
            line: 0,
            wide: 0,
            tall: 0,
            turn: UPRIGHT,
            clear: 0,
            bright: 0,
            samples: 0,
            at: 0.0,
        };
        // What it points at is there until the next call, and it is copied before.
        match unsafe { film_next(self.raw, &mut piece, late) } {
            0 => Some(Piece::End),
            1 => {
                if self.colors.as_ref().map_or(0, |c| c.kind) != piece.bright {
                    self.colors = (piece.bright > 0).then(|| Colors::new(piece.bright));
                }
                Some(Piece::Picture(unsafe {
                    still(&piece, self.colors.as_ref())
                }))
            }
            2 => {
                let many = piece.samples as usize * 2;
                let data = match many {
                    0 => vec![],
                    _ => unsafe { slice::from_raw_parts(piece.data.cast(), many) }.to_vec(),
                };
                Some(Piece::Sound { data, at: piece.at })
            }
            _ => None,
        }
    }

    /// For a computer that cannot follow it: fewer pictures from now on, if it has many.
    pub fn hurry(&mut self) {
        unsafe { film_hurry(self.raw) }
    }

    /// Goes on from another moment.
    pub fn go(&mut self, at: f64) -> bool {
        unsafe { film_go(self.raw, at) >= 0 }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        unsafe {
            film_close(self.raw);
            drop(Box::from_raw(self.source));
        }
    }
}

/// Makes the colours of a video with more light than a screen fit in it. FFmpeg can do it too, but it takes longer than
/// understanding the video.
struct Colors {
    kind: c_int,
    /// What each value is in light, where 4096 is all of the screen, and back.
    light: [i32; 256],
    seen: Vec<u8>,
}

impl Colors {
    fn new(kind: c_int) -> Self {
        let light = |v: f64| {
            if kind == 2 {
                // 1 is a white paper.
                let x = v.powf(1.0 / 78.84375);
                let x = (x - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * x);
                return x.powf(1.0 / 0.1593017578125) * 10000.0 / 203.0;
            }
            // As an iPhone makes the small pictures of its own videos: it was measured with them.
            let scene = if v <= 0.5 {
                v * v / 3.0
            } else {
                (((v - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.0
            };
            scene.powf(0.9)
        };
        // What is brighter than a third has to fit in the rest.
        let fit = |x: f64| {
            if x < 0.3 {
                x
            } else {
                1.0 - 0.7 * ((0.3 - x) / 0.7).exp()
            }
        };
        let seen = |x: f64| {
            if x < 0.0031308 {
                12.92 * x
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            }
        };
        Self {
            kind,
            light: std::array::from_fn(|i| (fit(light(i as f64 / 255.0)) * 4096.0).round() as i32),
            seen: (0..=4096)
                .map(|i| (seen(f64::from(i) / 4096.0) * 255.0).round() as u8)
                .collect(),
        }
    }

    /// The greens and the reds of these videos are more intense than the ones of a screen.
    fn fit(&self, [r, g, b]: [u8; 3]) -> Color32 {
        let [r, g, b] = [r, g, b].map(|v| self.light[usize::from(v)]);
        let seen = |x: i32| self.seen[(x >> 12).clamp(0, 4096) as usize];
        Color32::from_rgb(
            seen(6801 * r - 2407 * g - 298 * b),
            seen(-510 * r + 4640 * g - 34 * b),
            seen(-74 * r - 412 * g + 4582 * b),
        )
    }
}

unsafe fn still(piece: &Raw, colors: Option<&Colors>) -> Still {
    let (wide, tall) = (piece.wide as usize, piece.tall as usize);
    let (line, clear) = (piece.line as usize, piece.clear != 0);
    let all = unsafe { slice::from_raw_parts(piece.data, line * (tall - 1) + wide * 4) };
    let mut pixels = vec![Color32::BLACK; wide * tall];
    let copy = |first: usize, rows: &mut [Color32]| {
        for (y, out) in rows.chunks_mut(wide).enumerate() {
            let (from, _) = all[(first + y) * line..][..wide * 4].as_chunks::<4>();
            for (out, &[r, g, b, a]) in out.iter_mut().zip(from) {
                *out = match colors {
                    Some(colors) => colors.fit([r, g, b]),
                    None if clear => Color32::from_rgba_unmultiplied(r, g, b, a),
                    None => Color32::from_rgb(r, g, b),
                };
            }
        }
    };
    if colors.is_some() {
        // Between some threads: a video does not have much time for each picture.
        let part = tall.div_ceil(4);
        std::thread::scope(|s| {
            for (i, rows) in pixels.chunks_mut(part * wide).enumerate() {
                s.spawn(move || copy(i * part, rows));
            }
        });
    } else {
        copy(0, &mut pixels);
    }
    Still {
        image: ColorImage::new([wide, tall], pixels),
        turn: piece.turn,
        at: piece.at,
    }
}

/// A photo with all its detail, up to `most` in its longest side.
pub fn photo(mut source: Box<dyn Source>, name: &str, most: u32) -> Option<Still> {
    // Its name can say something else.
    let mut head = [0; 8];
    if source.read(0, &mut head) == Some(8) && head == *b"\x89PNG\r\n\x1a\n" {
        return png(&mut *source, most);
    }
    let mut film = Film::open(source, name, most, false)?;
    loop {
        match film.next(f64::MIN)? {
            Piece::Picture(still) => return Some(still),
            Piece::Sound { .. } => {}
            Piece::End => return None,
        }
    }
}

/// The only kind that the program already understood by itself: it is the one of the screenshots.
fn png(source: &mut dyn Source, most: u32) -> Option<Still> {
    let mut data = vec![0; source.size()?.try_into().ok()?];
    let mut at = 0;
    while at < data.len() {
        match source.read(at as u64, &mut data[at..])? {
            0 => return None,
            n => at += n,
        }
    }
    let mut picture = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Png)
        .decode()
        .ok()?;
    if picture.width().max(picture.height()) > most {
        picture = picture.thumbnail(most, most);
    }
    let picture = picture.to_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(Still {
        image: ColorImage::from_rgba_unmultiplied(size, picture.as_raw()),
        turn: UPRIGHT,
        at: 0.0,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const VIDEO: &[u8] = include_bytes!("../film/samples/video.mov");
    pub const TILES: &[u8] = include_bytes!("../film/samples/tiles.heic");
    const QUICK: &[u8] = include_bytes!("../film/samples/quick.mp4");
    const TURNED: &[u8] = include_bytes!("../film/samples/turned.jpg");
    const SCREEN: &[u8] = include_bytes!("../film/samples/screen.png");

    pub struct Bytes(pub &'static [u8]);

    impl Source for Bytes {
        fn size(&mut self) -> Option<u64> {
            Some(self.0.len() as u64)
        }

        fn read(&mut self, at: u64, into: &mut [u8]) -> Option<usize> {
            let rest = self.0.get(at as usize..).unwrap_or(&[]);
            // In pieces, as they come from a phone.
            let many = rest.len().min(into.len()).min(1000);
            into[..many].copy_from_slice(&rest[..many]);
            Some(many)
        }
    }

    /// The colour that is seen at each corner: left and right of the top, and of the bottom.
    fn corners(still: &Still) -> [[u8; 3]; 4] {
        let [wide, tall] = still.image.resolution();
        let [a, b, c, d] = still.turn;
        [(-1, -1), (1, -1), (-1, 1), (1, 1)].map(|(x, y)| {
            // Where the corner comes from: the turn the other way around.
            let (from_x, from_y) = (a * x + b * y, c * x + d * y);
            let at = |v: i32, long: usize| if v < 0 { long / 8 } else { long - 1 - long / 8 };
            let pixel = still.image.pixels()[at(from_y, tall) * wide + at(from_x, wide)];
            // Without what it loses when it is saved.
            [pixel.r(), pixel.g(), pixel.b()].map(|v| {
                if v > 200 {
                    255
                } else if v < 55 {
                    0
                } else {
                    v
                }
            })
        })
    }

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255, 255, 255];

    #[test]
    fn photos_are_the_right_way_up() {
        let open = |data, name| photo(Box::new(Bytes(data)), name, 800).unwrap();
        let screen = open(SCREEN, "a.JPG");
        assert_eq!(screen.image.resolution(), [110, 70]);
        assert_eq!(corners(&screen), [RED, GREEN, BLUE, WHITE]);
        // Both are turned to the right.
        let tiles = open(TILES, "a.HEIC");
        assert_eq!(tiles.image.resolution(), [800, 509]);
        assert_eq!(corners(&tiles), [BLUE, RED, WHITE, GREEN]);
        let turned = open(TURNED, "a.JPG");
        assert_eq!(corners(&turned), [BLUE, RED, WHITE, GREEN]);
    }

    #[test]
    fn a_video_has_pictures_and_sound() {
        let mut film = Film::open(Box::new(Bytes(VIDEO)), "a.MOV", 80, true).unwrap();
        assert!((film.seconds() - 2.0).abs() < 0.1);
        assert!(film.has_sound());
        let (mut pictures, mut heard) = (vec![], 0);
        loop {
            match film.next(f64::MIN).unwrap() {
                Piece::Picture(still) => pictures.push(still),
                Piece::Sound { data, .. } => heard += data.len() / 2,
                Piece::End => break,
            }
        }
        assert_eq!(pictures.len(), 50);
        assert!(
            (heard as f64 / f64::from(RATE) - 2.0).abs() < 0.1,
            "{heard}"
        );
        assert!(pictures.is_sorted_by(|a, b| a.at < b.at));
        assert_eq!(pictures[0].image.resolution(), [80, 48]);
        assert_eq!(pictures[0].turn, [0, 1, -1, 0]);
        assert_eq!(corners(&pictures[0])[0], RED);
        assert_eq!(corners(&pictures[49])[0], BLUE);

        // From another moment, and without the ones that are late.
        assert!(film.go(1.5));
        let mut first = || loop {
            if let Piece::Picture(still) = film.next(1.7).unwrap() {
                return still.at;
            }
        };
        assert!((first() - 1.72).abs() < 0.03);
        assert!(film.go(0.0));
    }

    #[test]
    fn in_a_hurry_it_has_half_of_the_pictures() {
        let all = |hurry| {
            let mut film = Film::open(Box::new(Bytes(QUICK)), "a.mp4", 1000, false).unwrap();
            if hurry {
                film.hurry();
            }
            let mut all = vec![];
            while let Piece::Picture(still) = film.next(f64::MIN).unwrap() {
                all.push(still.at);
            }
            all
        };
        assert_eq!(all(false).len(), 60);
        let half = all(true);
        assert!((28..=33).contains(&half.len()), "{}", half.len());
        assert!(half.windows(2).all(|w| w[1] - w[0] < 0.04), "{half:?}");
    }

    #[test]
    fn what_has_more_light_fits_in_a_screen() {
        for kind in [1, 2] {
            let colors = Colors::new(kind);
            let grey: Vec<_> = (0..=255).map(|v| colors.fit([v; 3])).collect();
            assert!(grey.is_sorted_by_key(|c| c.g()));
            assert!(
                grey.iter()
                    .all(|c| c.r().abs_diff(c.g()) < 3 && c.b().abs_diff(c.g()) < 3)
            );
            assert!(grey[0].g() == 0 && grey[255].g() > 200);
        }
        // What an iPhone makes of a white paper in the sun.
        assert!(Colors::new(1).fit([198; 3]).g().abs_diff(154) < 6);
    }

    #[test]
    fn what_cannot_be_understood_is_nothing() {
        let broken = |data, name| photo(Box::new(Bytes(data)), name, 800).is_none();
        assert!(broken(b"this is not a photo", "a.HEIC"));
        assert!(broken(b"", "a.JPG"));
        assert!(broken(b"nor this", "a.PNG"));
        assert!(broken(&SCREEN[..100], "a.PNG"));
        assert!(broken(&TILES[..300], "a.HEIC"));
        // Cut at any place, it ends.
        for end in (0..VIDEO.len()).step_by(997) {
            let film = Film::open(Box::new(Bytes(&VIDEO[..end])), "a.MOV", 80, true);
            let Some(mut film) = film else { continue };
            while !matches!(film.next(f64::MIN), None | Some(Piece::End)) {}
        }
    }
}
