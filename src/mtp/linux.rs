//! Finds the Android phones on Linux, and starts to speak with them.

use nusb::{DeviceInfo, MaybeFuture};

use super::{Ask, Place};
use crate::camera::system::{APPLE, CAMERA, Session, claim};

/// Old phones do not say what this part is, except in its name.
const OWN: (u8, u8, u8) = (0xff, 0xff, 0);
/// For developers. A phone can have it on while it only charges, and that way it is known to be an Android.
const DEBUG: (u8, u8, u8) = (0xff, 0x42, 1);

/// The part of the phone that shows its files.
fn files(phone: &DeviceInfo) -> Option<u8> {
    let mut all = phone.interfaces();
    let part = all.find(|i| match (i.class(), i.subclass(), i.protocol()) {
        CAMERA => true,
        OWN => i.interface_string().is_some_and(|n| n.contains("MTP")),
        _ => false,
    });
    part.map(|i| i.interface_number())
}

fn id(phone: &DeviceInfo) -> String {
    format!("{} {}", phone.bus_id(), phone.device_address())
}

fn others() -> Vec<DeviceInfo> {
    let all = nusb::list_devices().wait();
    let others = all.into_iter().flatten();
    others.filter(|d| d.vendor_id() != APPLE).collect()
}

/// What could be an Android phone. It only looks at what the computer already knows.
pub fn plugged() -> Vec<Place> {
    let place = |phone: DeviceInfo| {
        let files = files(&phone).is_some();
        let debug = |i: &nusb::InterfaceInfo| (i.class(), i.subclass(), i.protocol()) == DEBUG;
        (files || phone.interfaces().any(debug)).then(|| Place {
            id: id(&phone),
            who: match phone.serial_number() {
                Some(serial) => serial.to_owned(),
                None => format!("{} {:?}", phone.bus_id(), phone.port_chain()),
            },
            name: phone.product_string().unwrap_or("").trim().to_owned(),
            files,
        })
    };
    others().into_iter().filter_map(place).collect()
}

pub fn open(place: &str) -> Result<impl Ask + use<>, String> {
    let phone = others().into_iter().find(|d| id(d) == place);
    let phone = phone.ok_or("it was unplugged")?;
    let part = files(&phone).ok_or("it does not show its files now")?;
    Session::open(claim(&phone, |i| i.interface_number() == part)?)
}
