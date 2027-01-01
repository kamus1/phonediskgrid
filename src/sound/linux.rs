//! Through the library of PulseAudio, that PipeWire has too. If it is not there, there is no sound.

use std::ffi::{c_char, c_int, c_void};

use libloading::Library;

use crate::film::RATE;

const PLAY: c_int = 1;
const S16: c_int = 3;
/// How many bytes are on their way to the ears: a tenth of a second.
const WAITING: u32 = RATE * 4 / 10;

#[repr(C)]
struct Kind {
    format: c_int,
    rate: u32,
    ears: u8,
}

#[repr(C)]
struct Room {
    most: u32,
    target: u32,
    before: u32,
    least: u32,
    piece: u32,
}

type New = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const Kind,
    *const c_void,
    *const Room,
    *mut c_int,
) -> *mut c_void;
type Write = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
type Late = unsafe extern "C" fn(*mut c_void, *mut c_int) -> u64;
type Flush = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);

pub struct Speaker {
    line: *mut c_void,
    write: Write,
    late: Late,
    flush: Flush,
    free: Free,
    // The functions are in it.
    _library: Library,
}

impl Speaker {
    pub fn open() -> Option<Self> {
        unsafe {
            let library = Library::new("libpulse-simple.so.0").ok()?;
            let new: New = *library.get(b"pa_simple_new\0").ok()?;
            let write = *library.get(b"pa_simple_write\0").ok()?;
            let late = *library.get(b"pa_simple_get_latency\0").ok()?;
            let flush = *library.get(b"pa_simple_flush\0").ok()?;
            let free = *library.get(b"pa_simple_free\0").ok()?;
            let kind = Kind {
                format: S16,
                rate: RATE,
                ears: 2,
            };
            let room = Room {
                most: u32::MAX,
                target: WAITING,
                before: u32::MAX,
                least: u32::MAX,
                piece: u32::MAX,
            };
            let line = new(
                std::ptr::null(),
                c"PhoneDiskGrid".as_ptr(),
                PLAY,
                std::ptr::null(),
                c"Video".as_ptr(),
                &kind,
                std::ptr::null(),
                &room,
                std::ptr::null_mut(),
            );
            (!line.is_null()).then_some(Self {
                line,
                write,
                late,
                flush,
                free,
                _library: library,
            })
        }
    }

    /// Waits until there is room for it. Returns in how many seconds the last of it will be heard.
    pub fn write(&mut self, data: &[i16]) -> Option<f64> {
        let none = std::ptr::null_mut();
        unsafe {
            let sent = (self.write)(self.line, data.as_ptr().cast(), size_of_val(data), none);
            (sent >= 0).then(|| (self.late)(self.line, none) as f64 / 1e6)
        }
    }

    /// What was waiting to be heard is not heard.
    pub fn stop(&mut self) {
        unsafe { (self.flush)(self.line, std::ptr::null_mut()) };
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        unsafe { (self.free)(self.line) }
    }
}
