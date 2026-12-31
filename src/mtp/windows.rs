//! Finds the Android phones on Windows, and starts to speak with them through its own driver.

use super::{Ask, Place};
use crate::camera::system::{APPLE, list, reach};

/// Windows also has memory sticks in the same list, with another beginning.
fn could_be(id: &str) -> bool {
    let id = id.to_lowercase();
    id.contains("usb#vid_") && !id.contains(APPLE)
}

/// What could be an Android phone. While it only charges, it can be here or not.
pub fn plugged() -> Vec<Place> {
    let all = list(could_be).unwrap_or_default().into_iter();
    let place = |(id, name): (String, String)| Place {
        who: String::new(),
        id,
        name: name.trim().to_owned(),
        files: true,
    };
    let mut all: Vec<_> = all.map(place).collect();
    // What Windows calls it changes with its mode, and the name does not. But two phones can have the same one.
    let names: Vec<_> = all.iter().map(|p| p.name.clone()).collect();
    for place in &mut all {
        let alone = names.iter().filter(|n| **n == place.name).count() == 1;
        let told = alone && !place.name.is_empty();
        place.who = if told { &place.name } else { &place.id }.clone();
    }
    all
}

pub fn open(place: &str) -> Result<impl Ask + use<>, String> {
    reach(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_phones_are_asked() {
        let end = "#{6ac27878-a6fa-4155-ba85-f98f491d4f33}";
        for (id, phone) in [
            (r"\\?\usb#vid_18d1&pid_4ee1#1a2b3c", true),
            (
                r"\\?\USB#VID_04E8&PID_6860&MS_COMP_MTP&SAMSUNG_Android#6",
                true,
            ),
            (r"\\?\usb#vid_05ac&pid_12a8&mi_00#0&0000", false),
            (
                r"\\?\swd#wpdbusenum#_??_usbstor#disk&ven_usb&prod_disk",
                false,
            ),
        ] {
            assert_eq!(could_be(&format!("{id}{end}")), phone, "{id}");
        }
        // Without any phone, it is only an empty list.
        plugged();
        assert!(open("nobody").is_err());
    }
}
