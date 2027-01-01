//! The camera mode on Linux: this program speaks with the iPhone by itself.

use std::time::Duration;

use nusb::{
    DeviceInfo, Endpoint, ErrorKind, Interface, MaybeFuture,
    descriptors::InterfaceDescriptor,
    transfer::{Buffer, Bulk, Direction, In, Out, TransferError},
};

use super::{Ask, OK, Who, plain};
use crate::words::say;

pub const APPLE: u16 = 0x05ac;
/// What the USB rules say that a camera is.
pub const CAMERA: (u8, u8, u8) = (6, 1, 1);
const PIECE: usize = 64 * 1024;

const OPEN: u16 = 0x1002;
const CLOSE: u16 = 0x1003;
const ALREADY_OPEN: u16 = 0x201e;

/// What goes to the phone and comes from it.
pub trait Line {
    fn send(&mut self, data: &[u8]) -> Result<(), String>;
    fn receive(&mut self, wait: Duration) -> Result<Vec<u8>, String>;
}

/// From opening it to closing it, each question has its number.
pub struct Session<L: Line> {
    line: L,
    turn: u32,
    rest: Vec<u8>,
}

impl<L: Line> Session<L> {
    pub fn open(line: L) -> Result<Self, String> {
        let mut me = Self {
            line,
            turn: 0,
            rest: vec![],
        };
        let mut answer = me.ask(OPEN, &[1], super::SHORT)?.0;
        if answer == ALREADY_OPEN {
            // Somebody left without closing it.
            me.ask(CLOSE, &[], super::SHORT)?;
            answer = me.ask(OPEN, &[1], super::SHORT)?.0;
        }
        if answer == OK {
            Ok(me)
        } else {
            Err(say(
                "it does not let it be read now, {}",
                &[&format!("{answer:#x}")],
            ))
        }
    }

    /// The next whole message. It can come in several pieces, or two in the same one.
    fn next(&mut self, wait: Duration) -> Result<(u16, u16, u32, Vec<u8>), String> {
        loop {
            if let Some(head) = self.rest.first_chunk::<12>() {
                let four =
                    |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
                let two = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
                let (size, kind, code, turn) = (four(0) as usize, two(4), two(6), four(8));
                if size < 12 {
                    return Err("it sent something that cannot be understood".into());
                }
                if self.rest.len() >= size {
                    let left = self.rest.split_off(size);
                    let message = std::mem::replace(&mut self.rest, left);
                    return Ok((kind, code, turn, message[12..].to_vec()));
                }
            }
            let more = self.line.receive(wait)?;
            self.rest.extend(more);
        }
    }
}

impl<L: Line> Ask for Session<L> {
    fn ask(&mut self, what: u16, about: &[u32], wait: Duration) -> Result<(u16, Vec<u8>), String> {
        // To open a session the number has to be 0.
        self.turn = if what == OPEN { 0 } else { self.turn + 1 };
        let mut data = ((12 + 4 * about.len()) as u32).to_le_bytes().to_vec();
        data.extend(1u16.to_le_bytes());
        data.extend(what.to_le_bytes());
        data.extend(self.turn.to_le_bytes());
        data.extend(about.iter().flat_map(|n| n.to_le_bytes()));
        self.line.send(&data)?;
        let mut found = vec![];
        loop {
            let (kind, code, turn, data) = self.next(wait)?;
            match kind {
                // What is left from before is not for this question.
                _ if turn != self.turn => {}
                2 => found = data,
                3 => return Ok((code, found)),
                _ => {}
            }
        }
    }
}

impl<L: Line> Drop for Session<L> {
    fn drop(&mut self) {
        let _ = self.ask(CLOSE, &[], super::SHORT);
    }
}

pub struct Usb {
    out: Endpoint<Bulk, Out>,
    back: Endpoint<Bulk, In>,
    _interface: Interface,
}

pub fn open(who: &Who) -> Result<impl Ask, String> {
    let mut session = Session::open(plug(&who.udid)?)?;
    if !super::is_it(&mut session, who)? {
        return Err("the iPhone is not plugged in".into());
    }
    Ok(session)
}

fn trouble(e: nusb::Error) -> String {
    match e.kind() {
        ErrorKind::Busy => {
            "another program is using it. Eject it in the file manager and try again".into()
        }
        ErrorKind::PermissionDenied => "this computer does not let this program use it".into(),
        _ => e.to_string(),
    }
}

fn plug(udid: &str) -> Result<Usb, String> {
    let mut all = nusb::list_devices().wait().map_err(trouble)?;
    let phone = all
        .find(|d| {
            let serial = d.serial_number().map(plain);
            d.vendor_id() == APPLE && serial == Some(plain(udid))
        })
        .ok_or("the iPhone is not plugged in")?;
    claim(&phone, |i| {
        (i.class(), i.subclass(), i.protocol()) == CAMERA
    })
}

/// Takes the part of a phone that `is` the one, to speak with it.
pub fn claim(phone: &DeviceInfo, is: impl Fn(&InterfaceDescriptor) -> bool) -> Result<Usb, String> {
    let phone = phone.open().wait().map_err(trouble)?;
    let missing = "it does not have that mode now";
    let setup = phone.active_configuration().map_err(|_| missing)?;
    let camera = setup.interface_alt_settings().find(is).ok_or(missing)?;
    let bulk = |way: Direction| {
        let mut all = camera.endpoints();
        let found = all.find(|e| {
            e.transfer_type() == nusb::descriptors::TransferType::Bulk && e.direction() == way
        });
        found.map(|e| e.address()).ok_or(missing)
    };
    let (out, back) = (bulk(Direction::Out)?, bulk(Direction::In)?);
    let number = camera.interface_number();
    let interface = phone.claim_interface(number).wait().map_err(trouble)?;
    Ok(Usb {
        out: interface.endpoint(out).map_err(trouble)?,
        back: interface.endpoint(back).map_err(trouble)?,
        _interface: interface,
    })
}

fn words(e: TransferError) -> String {
    match e {
        TransferError::Cancelled => "it takes too long to answer".into(),
        TransferError::Disconnected => "it was unplugged".into(),
        other => other.to_string(),
    }
}

impl Line for Usb {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        let sent = self.out.transfer_blocking(Buffer::from(data), super::SHORT);
        sent.status.map_err(words)
    }

    fn receive(&mut self, wait: Duration) -> Result<Vec<u8>, String> {
        let got = self.back.transfer_blocking(Buffer::new(PIECE), wait);
        got.status.map_err(words)?;
        Ok(got.buffer.into_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Answers with the same data that it was asked about, in pieces that do not match the messages.
    #[derive(Default)]
    struct Echo {
        answers: VecDeque<u8>,
        asked: Vec<u16>,
        open: bool,
    }

    impl Echo {
        fn say(&mut self, kind: u16, code: u16, turn: u32, data: &[u8]) {
            self.answers.extend((12 + data.len() as u32).to_le_bytes());
            self.answers.extend(kind.to_le_bytes());
            self.answers.extend(code.to_le_bytes());
            self.answers.extend(turn.to_le_bytes());
            self.answers.extend(data);
        }
    }

    impl Line for &mut Echo {
        fn send(&mut self, data: &[u8]) -> Result<(), String> {
            let four = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
            let (what, turn) = ((four(4) >> 16) as u16, four(8));
            assert_eq!((four(0) as usize, four(4) & 0xffff), (data.len(), 1));
            self.asked.push(what);
            let mut answer = OK;
            match what {
                OPEN if self.open => answer = ALREADY_OPEN,
                OPEN => {
                    assert_eq!(turn, 0);
                    self.open = true;
                }
                CLOSE => self.open = false,
                _ => {
                    // Something from before, and something that nobody asked for.
                    self.say(2, what, turn - 1, &[9; 50]);
                    self.say(4, 0x4002, turn, &[1; 4]);
                    self.say(2, what, turn, &data[12..]);
                }
            }
            self.say(3, answer, turn, &[]);
            Ok(())
        }

        fn receive(&mut self, _: Duration) -> Result<Vec<u8>, String> {
            let some = self.answers.len().min(37);
            if some == 0 {
                return Err("it does not answer".into());
            }
            Ok(self.answers.drain(..some).collect())
        }
    }

    #[test]
    fn each_question_has_its_answer() {
        for left_open in [false, true] {
            let mut phone = Echo {
                open: left_open,
                ..Echo::default()
            };
            let mut session = Session::open(&mut phone).unwrap();
            let about: Vec<u32> = (0..100).collect();
            for _ in 0..3 {
                let (answer, data) = session.ask(0x1007, &about, super::super::SHORT).unwrap();
                let same: Vec<u8> = about.iter().flat_map(|n| n.to_le_bytes()).collect();
                assert_eq!((answer, data), (OK, same));
            }
            drop(session);
            assert!(!phone.open, "the session is closed");
            let before: &[u16] = if left_open { &[OPEN, CLOSE] } else { &[] };
            let all = [before, &[OPEN, 0x1007, 0x1007, 0x1007, CLOSE]].concat();
            assert_eq!(phone.asked, all);
        }
    }

    #[test]
    fn what_cannot_be_understood_is_an_error() {
        struct Noise(Vec<Vec<u8>>);
        impl Line for Noise {
            fn send(&mut self, _: &[u8]) -> Result<(), String> {
                Ok(())
            }
            fn receive(&mut self, _: Duration) -> Result<Vec<u8>, String> {
                self.0.pop().ok_or("it does not answer".into())
            }
        }
        for noise in [
            vec![],
            vec![vec![0; 40]],
            vec![vec![255; 40]],
            vec![vec![], vec![3]],
        ] {
            assert!(Session::open(Noise(noise)).is_err());
        }
    }
}
