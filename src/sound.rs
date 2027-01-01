//! What makes the sound of the videos be heard, with what each system already has.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Speaker;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::Speaker;

/// Nobody has tried it on a Mac: there the videos have no sound.
#[cfg(not(any(target_os = "linux", windows)))]
pub struct Speaker;

#[cfg(not(any(target_os = "linux", windows)))]
impl Speaker {
    pub fn open() -> Option<Self> {
        None
    }

    pub fn write(&mut self, _: &[i16]) -> Option<f64> {
        None
    }

    pub fn stop(&mut self) {}
}
