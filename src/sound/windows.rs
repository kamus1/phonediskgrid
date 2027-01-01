//! Through WASAPI, that every Windows has.

use std::{thread::sleep, time::Duration};

use windows::Win32::{
    Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eConsole, eRender,
    },
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    },
};

use crate::film::RATE;

/// How much is on its way to the ears: a tenth of a second, in parts of 100 nanoseconds.
const WAITING: i64 = 1_000_000;

struct Com;

impl Com {
    fn start() -> Self {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

/// It is opened, used and closed in the same thread.
pub struct Speaker {
    client: IAudioClient,
    line: IAudioRenderClient,
    room: u32,
    running: bool,
    // The last one to go away.
    _com: Com,
}

impl Speaker {
    pub fn open() -> Option<Self> {
        let com = Com::start();
        let opened = || unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let kind = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 2,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 4,
                nBlockAlign: 4,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let convert =
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, convert, WAITING, 0, &kind, None)?;
            let line: IAudioRenderClient = client.GetService()?;
            let room = client.GetBufferSize()?;
            windows::core::Result::Ok((client, line, room))
        };
        let (client, line, room) = opened().ok()?;
        Some(Self {
            client,
            line,
            room,
            running: false,
            _com: com,
        })
    }

    /// Waits until there is room for it. Returns in how many seconds the last of it will be heard.
    pub fn write(&mut self, data: &[i16]) -> Option<f64> {
        let mut rest = data;
        unsafe {
            while !rest.is_empty() {
                let free = self.room - self.client.GetCurrentPadding().ok()?;
                let many = free.min(rest.len() as u32 / 2);
                if many == 0 {
                    sleep(Duration::from_millis(5));
                    continue;
                }
                let (now, after) = rest.split_at(many as usize * 2);
                let to = self.line.GetBuffer(many).ok()?;
                std::ptr::copy_nonoverlapping(now.as_ptr(), to.cast(), now.len());
                self.line.ReleaseBuffer(many, 0).ok()?;
                rest = after;
                if !self.running {
                    self.client.Start().ok()?;
                    self.running = true;
                }
            }
            let waiting = f64::from(self.client.GetCurrentPadding().ok()?) / f64::from(RATE);
            let after = self.client.GetStreamLatency().unwrap_or(0) as f64 / 1e7;
            Some(waiting + after)
        }
    }

    /// What was waiting to be heard is not heard.
    pub fn stop(&mut self) {
        let _ = unsafe { self.client.Stop().and_then(|()| self.client.Reset()) };
        self.running = false;
    }
}
