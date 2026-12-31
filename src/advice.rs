//! Where on the phone each thing can be deleted, and what goes away with it.

use crate::{
    sort::{LIVE, STUCK, UNKNOWN},
    tree::{Id, Kind, Phone, Source},
};

#[derive(Debug, PartialEq)]
pub struct Step {
    /// Where to go on the phone. Empty when there is nowhere to go.
    pub route: String,
    pub words: &'static str,
}

const STORAGE: [&str; 3] = ["Settings", "General", "iPhone Storage"];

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
        Kind::Cloud => vec![
            step(
                &["Files", "iCloud Drive"],
                "Hold the file and tap Remove Download. It frees the space, and the file stays in iCloud.",
            ),
            only("Delete, instead, takes it away from iCloud and from your other devices too."),
        ],
        Kind::Ios => vec![only("This is iOS itself. It cannot be deleted.")],
        Kind::System if name(2) == STUCK => vec![only(
            "It cannot be deleted by hand. It was left there by a bug that Apple fixed in iOS 26.1.",
        )],
        Kind::System => vec![only(
            "It cannot be deleted by hand. iOS removes a part by itself when space runs low.",
        )],
        Kind::Other => {
            let app = match name(2) {
                "Music" => "Music",
                "Voice memos" => "Voice Memos",
                "Books" => "Books",
                _ => {
                    return vec![only(
                        "This program does not know where on the iPhone it can be deleted.",
                    )];
                }
            };
            vec![step(&[app], "It can be deleted in that app.")]
        }
        Kind::Rest if phone.source == Source::Cable => {
            vec![only("Open the full report to see what is inside.")]
        }
        Kind::Rest => vec![only("The report does not say what this is.")],
    }
}

fn photos(part: &str) -> Vec<Step> {
    let find = match part {
        LIVE => "This is the part of a Live Photo that moves. It goes away with the photo.",
        "" | "Photos" | "Videos" => {
            "Delete it there. Swipe up on a photo to see its name. With iCloud Photos, it is \
             deleted from your other devices too."
        }
        _ => {
            return vec![only(
                "iOS makes this for the Photos app. It cannot be deleted by hand.",
            )];
        }
    };
    vec![
        step(&["Photos"], find),
        step(
            &["Photos", "Collections", "Utilities", "Recently Deleted"],
            "Empty it too. Until then, what you delete still takes its space, for up to 30 days.",
        ),
    ]
}

/// `part` is what is chosen inside of the app, if it is not all of it.
fn apps(app: &str, part: &str) -> Vec<Step> {
    let settings = |words| step(&[&STORAGE[..], &[app]].concat(), words);
    match app {
        "" => {
            return vec![step(
                &STORAGE,
                "All the apps are there. Tap one to delete it.",
            )];
        }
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
        _ if app.starts_with("com.apple.") => {
            return vec![only("It is a part of iOS. It cannot be deleted by hand.")];
        }
        _ if app.starts_with(UNKNOWN) => {
            return vec![only(
                "The report does not say which app this is. Open it again with the iPhone \
                 plugged in to see the names.",
            )];
        }
        _ => {}
    }
    if part == "App" {
        return vec![settings(
            "Offload App removes only this and keeps the data. Delete App removes both.",
        )];
    }
    let inside = if app.starts_with("WhatsApp") {
        step(
            &[app, "Storage and data", "Manage storage"],
            "Choose what to delete, chat by chat.",
        )
    } else {
        step(
            &[app],
            "Some apps can clear their downloads or their cache in their own settings.",
        )
    };
    let all = "Delete App removes the app with all its data. Offload App keeps the data.";
    vec![inside, settings(all)]
}

/// The names in the settings change with who made the phone, but not by much.
fn android(group: Kind, app: &str) -> Vec<Step> {
    match group {
        Kind::Photos | Kind::Video => vec![only(
            "Delete it in the app where you see your photos, and empty its bin too: until then, it still \
             takes its space. If they are synced with the cloud, it can be deleted from there too.",
        )],
        Kind::Apps if app.is_empty() => vec![step(
            &["Settings", "Apps"],
            "Tap an app to see how much it takes, and to uninstall it.",
        )],
        Kind::Apps => {
            let inside = if app.starts_with("WhatsApp") {
                step(
                    &[app, "Settings", "Storage and data", "Manage storage"],
                    "Choose what to delete, chat by chat.",
                )
            } else {
                step(
                    &[app],
                    "Some apps can clear their downloads in their own settings.",
                )
            };
            let all = "Clear cache only removes what the app can make again. Clear storage or data removes \
                       everything that it has, and its sessions.";
            vec![inside, step(&["Settings", "Apps", app, "Storage"], all)]
        }
        Kind::Rest => vec![step(
            &["Settings", "Storage"],
            "The phone says there how much the apps and the system take. An app is uninstalled in \
             Settings › Apps.",
        )],
        _ => vec![step(
            &["Files"],
            "Delete it in the app of files of the phone. If you do not know what it is, an app could need it.",
        )],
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
        let deleted = "Photos › Collections › Utilities › Recently Deleted";
        assert_eq!(
            routes(&["Photos and videos", "Videos"]),
            ["Photos", deleted]
        );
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
        let drive = ["Files › iCloud Drive"];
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
        assert_eq!(routes(&["Photos and videos", "Videos"]), [""]);
        assert_eq!(routes(&[APPS]), ["Settings › Apps"]);
        assert_eq!(
            routes(&[APPS, "WhatsApp", "Media"]),
            [
                "WhatsApp › Settings › Storage and data › Manage storage",
                "Settings › Apps › WhatsApp › Storage"
            ]
        );
        assert_eq!(routes(&["Other files", "loose.zip"]), ["Files"]);
        assert_eq!(routes(&[HIDDEN]), ["Settings › Storage"]);
    }
}
