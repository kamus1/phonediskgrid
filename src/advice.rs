//! Where on the phone each thing can be deleted, and what goes away with it.

use crate::{
    sort::{LIVE, STUCK, UNKNOWN},
    tree::{Id, Kind, Phone, Source},
};

#[derive(Debug, PartialEq)]
pub struct Step {
    /// Where to go on the phone. Empty when there is nowhere to go.
    pub route: String,
    /// What is good to know there, or why there is nowhere to go.
    pub words: &'static str,
}

const STORAGE: [&str; 3] = ["Settings", "General", "iPhone Storage"];
/// What is inside of the block that nobody explains.
const HIDDEN_BY_IOS: &str = "Only the full report shows what is inside";
const HIDDEN_BY_ANDROID: &str = "Android does not show what is inside";

/// In one line, what a block is, when its name is not enough.
pub fn what_it_is(phone: &Phone, id: Id) -> Option<&'static str> {
    match (phone.tree[id].kind, phone.source) {
        (Kind::Rest, Source::Cable) => Some(HIDDEN_BY_IOS),
        (Kind::Rest, Source::Android) => Some(HIDDEN_BY_ANDROID),
        (Kind::Rest, _) => Some("The report does not say what this is"),
        _ => None,
    }
}

pub fn how_to_delete(phone: &Phone, id: Id) -> Vec<Step> {
    let tree = &phone.tree;
    let path = tree.path(id);
    let name = |i: usize| path.get(i).map_or("", |&id| tree[id].name.as_str());
    let Some(&group) = path.get(1) else {
        return vec![];
    };
    if phone.source == Source::Android {
        return android(tree[group].kind, name(2));
    }
    match tree[group].kind {
        Kind::Photos | Kind::Video => photos(name(2)),
        Kind::Apps => apps(name(2), name(3)),
        Kind::Cloud => vec![step(
            &["Files", "iCloud Drive", "Remove Download"],
            "The file stays in iCloud. Delete takes it away from there and from your other devices too.",
        )],
        Kind::Ios => vec![only("It cannot be deleted")],
        Kind::System if name(2) == STUCK => {
            vec![only("Left by a bug that Apple fixed in iOS 26.1")]
        }
        Kind::System => vec![only("Only iOS can delete it")],
        Kind::Other => match name(2) {
            "Music" => vec![step(&["Music"], "")],
            "Voice memos" => vec![step(&["Voice Memos"], "")],
            "Books" => vec![step(&["Books"], "")],
            _ => vec![],
        },
        Kind::Rest => what_it_is(phone, id).map(only).into_iter().collect(),
    }
}

fn photos(part: &str) -> Vec<Step> {
    let words = match part {
        LIVE => {
            "It goes away with its photo. It takes its space until Recently Deleted is emptied."
        }
        "" | "Photos" | "Videos" => {
            "It takes its space until Recently Deleted is emptied. With iCloud Photos, it goes away from \
             your other devices too."
        }
        _ => return vec![only("Only iOS can delete it")],
    };
    vec![step(&["Photos", "Recently Deleted"], words)]
}

/// `part` is what is chosen inside of the app, if it is not all of it.
fn apps(app: &str, part: &str) -> Vec<Step> {
    let settings = |words| step(&[&STORAGE[..], &[app]].concat(), words);
    match app {
        "" => return vec![step(&STORAGE, "")],
        "Messages" => return vec![settings("The biggest attachments can be deleted there.")],
        "Safari" => {
            let route = [
                "Settings",
                "Apps",
                "Safari",
                "Clear History and Website Data",
            ];
            return vec![step(&route, "It also closes the sessions of the websites.")];
        }
        _ if app.starts_with("com.apple.") => return vec![only("It is a part of iOS")],
        _ if app.starts_with(UNKNOWN) => {
            return vec![only(
                "To see its name, open the report with the iPhone plugged in",
            )];
        }
        _ => {}
    }
    let all = settings("Offload App keeps the data. Delete App does not.");
    if part != "App" && app.starts_with("WhatsApp") {
        return vec![step(&[app, "Storage and data", "Manage storage"], ""), all];
    }
    vec![all]
}

/// The names in the settings change with who made the phone, but not by much.
fn android(group: Kind, app: &str) -> Vec<Step> {
    match group {
        Kind::Photos | Kind::Video => vec![step(
            &["Photos", "Bin"],
            "It takes its space until the bin is emptied. If it is synced with the cloud, it can go away from \
             there too.",
        )],
        Kind::Apps if app.is_empty() => vec![step(&["Settings", "Apps"], "")],
        Kind::Apps => {
            let all = step(
                &["Settings", "Apps", app, "Storage"],
                "Clear cache keeps the data and the sessions. Clear data does not.",
            );
            if app.starts_with("WhatsApp") {
                let route = [app, "Settings", "Storage and data", "Manage storage"];
                return vec![step(&route, ""), all];
            }
            vec![all]
        }
        Kind::Rest => vec![only(HIDDEN_BY_ANDROID), step(&["Settings", "Storage"], "")],
        _ => vec![step(&["Files"], "")],
    }
}

fn step(route: &[&str], words: &'static str) -> Step {
    Step {
        route: route.join(" › "),
        words,
    }
}

fn only(words: &'static str) -> Step {
    step(&[], words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ROOT, example};

    #[test]
    fn says_where_to_go_for_each_thing() {
        let phone = example(1);
        let t = &phone.tree;
        let routes = |names: &[&str]| {
            let id = names.iter().fold(ROOT, |at, name| {
                let mut kids = t[at].children.iter();
                *kids.find(|&&c| t[c].name == *name).unwrap()
            });
            let steps = how_to_delete(&phone, id);
            assert!(!steps.is_empty(), "{names:?}");
            let routes = steps.into_iter().map(|s| s.route);
            routes.filter(|r| !r.is_empty()).collect::<Vec<_>>()
        };
        let deleted = ["Photos › Recently Deleted"];
        assert_eq!(routes(&["Photos and videos", "Videos"]), deleted);
        let thumbnails = "Thumbnails and Photos data";
        assert!(routes(&["Photos and videos", thumbnails]).is_empty());
        assert_eq!(
            routes(&["Apps", "WhatsApp"]),
            [
                "WhatsApp › Storage and data › Manage storage",
                "Settings › General › iPhone Storage › WhatsApp"
            ]
        );
        assert_eq!(
            routes(&["Apps", "Spotify", "App"]),
            ["Settings › General › iPhone Storage › Spotify"]
        );
        let drive = ["Files › iCloud Drive › Remove Download"];
        assert_eq!(routes(&["iCloud Drive", "Work", "talk.key"]), drive);
        assert!(routes(&["System Data", STUCK]).is_empty());
        assert!(routes(&["iOS"]).is_empty());
        assert_eq!(routes(&["Other files", "Voice memos"]), ["Voice Memos"]);
    }

    #[test]
    fn an_android_has_its_own_ways() {
        use crate::android::{APPS, HIDDEN, tests};
        let phone = tests::scanned(&tests::typical());
        let routes = |names: &[&str]| {
            let steps = how_to_delete(&phone, tests::find(&phone, names));
            assert!(
                steps
                    .iter()
                    .all(|s| !s.words.contains("iP") && !s.words.contains("iOS"))
            );
            steps.into_iter().map(|s| s.route).collect::<Vec<_>>()
        };
        assert_eq!(routes(&["Photos and videos", "Videos"]), ["Photos › Bin"]);
        assert_eq!(routes(&[APPS]), ["Settings › Apps"]);
        assert_eq!(
            routes(&[APPS, "WhatsApp", "Media"]),
            [
                "WhatsApp › Settings › Storage and data › Manage storage",
                "Settings › Apps › WhatsApp › Storage"
            ]
        );
        assert_eq!(routes(&["Other files", "loose.zip"]), ["Files"]);
        assert_eq!(routes(&[HIDDEN]), ["", "Settings › Storage"]);
    }
}
