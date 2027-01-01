//! Uses the whole window without opening it. With SHOTS=<folder> it also saves pictures of it.

use eframe::egui::{
    Color32, ColorImage, Key, OutputCommand, Pos2, Shape, Theme, Vec2, accesskit::Role, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{
    app::App,
    camera,
    phone::{Cable, Found, Installed, Job, Link, Order, Plugged, What, Which},
    sort::{AppSize, Details, Media, Sorter, from_cable},
    theme,
    tree::{Phone, Source, example},
    words::{
        in_spanish, say, t,
        tests::{is_english, speak},
    },
};

type Window = Harness<'static, App>;

/// `phone` is what it shows, or None for the first screen.
fn window(theme: Theme, size: Vec2, phone: Option<Phone>) -> (Window, UnboundedReceiver<Order>) {
    window_at(1.0, theme, size, phone)
}

/// `scale` is how many pixels the screen has for each point.
fn window_at(
    scale: f32,
    theme: Theme,
    size: Vec2,
    phone: Option<Phone>,
) -> (Window, UnboundedReceiver<Order>) {
    let (link, orders) = Link::idle();
    let mut settings = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(scale)
        .with_theme(theme)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(200);
    if std::env::var("SHOTS").is_ok() {
        settings = settings.wgpu();
    }
    let mut h = settings.build_eframe(|cc| {
        theme::install(&cc.egui_ctx);
        let mut app = App::new(link);
        if let Some(phone) = phone {
            app.show(phone);
        }
        app
    });
    h.run();
    (h, orders)
}

fn shot(h: &mut Window, name: &str) {
    if let Ok(folder) = std::env::var("SHOTS") {
        let picture = h.render().unwrap();
        picture.save(format!("{folder}/{name}.png")).unwrap();
    }
}

fn scanned() -> Phone {
    const M: u64 = 1_000_000;
    let about = Details {
        name: "Ana's iPhone".into(),
        model: "iPhone 13".into(),
        ios: "27.2.1".into(),
        total: 128_000 * M,
        free: 18_000 * M,
        system: 8_400 * M,
    };
    let file = |path: String, size: u64, exact: u64| Media {
        path,
        size: size * M,
        exact,
        modified: 1_790_000_000 + exact as u32 * 90_000,
    };
    let copy = "/PhotoData/CPL/storage/filecache/a.mov".to_owned();
    let mut files = vec![file(copy, 900, 7)];
    files.extend((0..40).map(|i| file(format!("/DCIM/100APPLE/IMG_{i}.MOV"), 600, 7 + i)));
    let app = |name: &str, app: u64, data: u64| AppSize {
        id: if name == "Maps" {
            "com.apple.Maps"
        } else {
            name
        }
        .into(),
        name: name.into(),
        app: app * M,
        data: data * M,
        app_path: format!("/private/var/containers/Bundle/Application/{name}.app"),
        data_path: String::new(),
    };
    let apps = [
        app("Spotify", 190, 10_000),
        app("Maps", 300, 2_000),
        app("Game", 4_000, 9_000),
    ];
    from_cable(about, &files, &apps, Default::default())
}

/// The same, with a game that can be deleted and an app of iOS that cannot.
fn mine() -> Phone {
    let app = |id: &str, name: &str, kind: &str| {
        plist::Value::from(plist::Dictionary::from_iter([
            ("CFBundleIdentifier", id),
            ("CFBundleDisplayName", name),
            ("ApplicationType", kind),
        ]))
    };
    let apps = [
        app("com.example.game", "Game", "User"),
        app("com.apple.Maps", "Maps", "System"),
    ];
    let mut phone = scanned();
    phone.installed = Some(Installed::new("one", &apps));
    phone
}

/// The window with an iPhone that is plugged in, inside of the folder of the apps.
fn among_apps(theme: Theme) -> (Window, UnboundedReceiver<Order>) {
    let (mut h, mut orders) = window(theme, NORMAL, Some(mine()));
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "one".into();
    h.run();
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    while orders.try_recv().is_ok() {}
    (h, orders)
}

fn options(h: &mut Window, name: &str) {
    // The note beside the pointer has the name too, and at the top the colours do: the list is
    // the one at the right.
    let all = h.get_all_by_role_and_label(Role::Button, name);
    let row = all.max_by_key(|n| n.rect().left() as i32);
    row.unwrap().click_secondary();
    h.run_steps(8);
    let short = name.rsplit('/').next().unwrap();
    h.get_by_label(&say("Options of {}", &[short]));
}

const NORMAL: Vec2 = vec2(1220.0, 800.0);
const SMALL: Vec2 = vec2(760.0, 480.0);

#[test]
fn enter_with_a_click_and_go_back_with_escape() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(example(1)));
    assert!(h.query_by_label("Game").is_none());
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    h.get_by_label("Game").click();
    h.run();
    assert!(h.query_by_label("Data").is_some());
    h.key_press(Key::Escape);
    h.run();
    h.get_by_label("Game");
    h.key_press(Key::Escape);
    h.run();
    assert!(h.query_by_label("Game").is_none());
}

#[test]
fn the_list_of_biggest_files() {
    let (mut h, _orders) = window(Theme::Light, NORMAL, Some(example(1)));
    h.get_by_label("Biggest files").click();
    h.run();
    h.get_by_label("models.asset");
    shot(&mut h, "biggest-light");
}

#[test]
fn the_card_says_where_a_file_is_and_how_to_delete_it() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(example(1)));
    assert!(h.query_by_label("Delete it on the phone").is_none());
    h.get_by_label("Biggest files").click();
    h.run();
    h.get_by_label("talk.key").click();
    h.run();
    h.get_by_label("About talk.key");
    h.get_by_label("Files › iCloud Drive › Remove Download");
    let path = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Work/talk.key";
    h.get_by_label(path);
    shot(&mut h, "card-file-dark");
    h.get_by_label("Copy path").click();
    h.step();
    let copied = OutputCommand::CopyText(path.into());
    let all = |h: &Window| h.output().platform_output.commands.clone();
    let mut commands = all(&h);
    h.step();
    commands.extend(all(&h));
    assert!(commands.contains(&copied), "{commands:?}");
    h.get_by_label("Copied");

    // Another click leaves it, and at the top there is nothing to tell.
    h.get_by_label("talk.key").click();
    h.run();
    assert!(h.query_by_label("Delete it on the phone").is_none());

    // Inside of an app, the card is about the app, in its two folders.
    h.get_by_label("Contents").click();
    h.run();
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    h.get_by_label("WhatsApp").click();
    h.run();
    h.get_by_label("About WhatsApp");
    h.get_by_label("WhatsApp › Storage and data › Manage storage");
    h.get_by_label(
        "/private/var/containers/Bundle/Application/00000000-0000-0000-0000-000000000000",
    );
    shot(&mut h, "card-app-dark");
}

#[test]
fn the_list_opens_folders_in_place_and_keeps_the_view() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(example(1)));
    // From inside of an app to the list, and there it is.
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    h.get_by_label("WhatsApp").click();
    h.run();
    h.get_by_label("List").click();
    h.run();
    h.get_by_label("About WhatsApp");
    h.get_by_label("Close WhatsApp");
    h.get_by_label("Open Spotify");
    let wide = |h: &Window| h.get_by_label("About WhatsApp").rect().width();
    let before = wide(&h);
    h.run_steps(10);
    assert_eq!(wide(&h), before, "the card keeps its width");
    shot(&mut h, "list-app-dark");

    // The keys close it, go to the folder around it, and close that one too.
    let top = |h: &Window, name: &str| h.get_all_by_label(name).last().unwrap().rect().top();
    for (key, about) in [
        (Key::ArrowLeft, "About WhatsApp"),
        (Key::ArrowDown, "About Spotify"),
        (Key::ArrowUp, "About WhatsApp"),
        (Key::ArrowLeft, "About Apps"),
        (Key::ArrowLeft, "About Apps"),
    ] {
        h.key_press(key);
        h.run();
        h.get_by_label(about);
    }
    assert!(h.query_by_label("WhatsApp").is_none());
    assert!(top(&h, "Apps") < top(&h, "Photos and videos"));

    // By size it starts with the biggest, and another click turns it around.
    h.get_by_label("Sort by size").click();
    h.run();
    assert!(top(&h, "Apps") > top(&h, "Photos and videos"));
    h.get_by_label("Sort by name").click();
    h.run();
    assert!(top(&h, "Apps") < top(&h, "iCloud Drive"));
    assert!(top(&h, "iCloud Drive") < top(&h, "iOS"));
    h.get_by_label("Open iCloud Drive").click();
    h.run();
    h.get_by_label("Open Work").click();
    h.run();
    h.get_by_label("talk.key").click();
    h.run();
    h.get_by_label("About talk.key");
    h.get_by_label("Sort by modified").click();
    h.run();
    shot(&mut h, "list-file-dark");

    // Back in the grid, it is in the folder of the file.
    h.get_by_label("Grid").click();
    h.run();
    h.get_by_label("About talk.key");
    h.get_by_label("Work");
    assert!(h.query_by_label("Sort by size").is_none());

    // Other data does not change the view.
    h.get_by_label("List").click();
    h.run();
    h.state_mut().show(scanned());
    h.run();
    h.get_by_label("Sort by items");
    shot(&mut h, "list-cable-dark");
}

#[test]
fn a_photo_is_seen_in_the_card_and_in_the_gallery_with_a_click() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(example(1)));
    let desk = h.state().link.desk.clone();
    h.get_by_label("Biggest files").click();
    h.run();
    h.get_by_label("100APPLE/IMG_0529V.MOV").click();
    h.run();
    h.get_by_label("Plug the phone in");
    shot(&mut h, "picture-unplugged-dark");
    assert!(desk.wanted().is_empty());

    // Once it is plugged in, the picture is asked for, and it appears when it comes.
    h.state_mut().link.status().cable = Cable::Ready;
    h.run_steps(3);
    let wanted = desk.wanted();
    assert_eq!(wanted.len(), 1);
    assert_eq!(wanted[0].path, "/DCIM/100APPLE/IMG_0529V.MOV");
    let pixel = |i: usize| {
        let (x, y) = ((i % 480) as u8 / 2, (i / 480 / 3) as u8);
        Color32::from_rgb(x, y + 60, 200 - x / 2)
    };
    let picture = ColorImage::new([480, 360], (0..480 * 360).map(pixel).collect());
    desk.give(wanted[0].clone(), Some(picture));
    h.run();
    let name = "Picture of 100APPLE/IMG_0529V.MOV";
    let small = h.get_all_by_label(name).last().unwrap().rect();
    shot(&mut h, "picture-card-dark");
    assert!(desk.wanted().is_empty(), "it is not asked for again");
    // The card is taller now, but the row is still in sight.
    h.get_by_label("100APPLE/IMG_0529V.MOV");

    h.get_all_by_label(name).last().unwrap().click();
    h.run_steps(3);
    h.get_by_label("Small picture of 100APPLE/IMG_0529V.MOV");
    // Escape goes back to the same place.
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.get_all_by_label(name).last().unwrap().rect(), small);

    // One that this iPhone does not have.
    h.get_by_label("Contents").click();
    h.run();
    h.get_all_by_label("Photos and videos")
        .next()
        .unwrap()
        .click();
    h.run();
    h.get_by_label("Videos").click();
    h.run();
    h.get_by_label("101APPLE/IMG_1127V.MOV").click();
    h.run_steps(3);
    desk.give(desk.wanted()[0].clone(), None);
    h.run();
    h.get_by_label("No picture");
}

/// Until it is there: what is read from the phone and understood goes at its own pace.
fn wait_for(h: &mut Window, name: &str) {
    let start = std::time::Instant::now();
    while h.query_all_by_label(name).next().is_none() {
        assert!(start.elapsed().as_secs() < 20, "there is no {name}");
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(1);
    }
}

#[test]
fn the_gallery_goes_from_one_to_the_next() {
    use crate::{film::tests, pictures::Wanted, reader, tree::ROOT};
    const M: u64 = 1_000_000;
    let about = Details {
        name: "Ana's iPhone".into(),
        total: 128_000 * M,
        free: 60_000 * M,
        ..Default::default()
    };
    let files = [
        ("IMG_0001.HEIC", 3, 40, tests::TILES),
        ("IMG_0002.MOV", 90, 30, tests::VIDEO),
        ("IMG_0003.HEIC", 5, 20, b"it is broken"),
        ("IMG_0003.MOV", 4, 20, tests::VIDEO),
        ("IMG_0004.HEIC", 2, 10, tests::TILES),
    ];
    let media = files.map(|(name, size, day, data)| Media {
        path: format!("/DCIM/100APPLE/{name}"),
        size: size * M,
        exact: data.len() as u64,
        modified: 1_790_000_000 + day * 86_400,
    });
    let mut phone = from_cable(about, &media, &[], Default::default());
    phone.installed = Some(Installed::new("one", &[]));
    let (mut all, mut pending) = (vec![], vec![ROOT]);
    while let Some(id) = pending.pop() {
        pending.extend(&phone.tree[id].children);
        all.extend(Wanted::new(&phone.tree, id));
    }
    let all: Vec<_> = all
        .into_iter()
        .map(|w| {
            let data = files.iter().find(|f| w.path.ends_with(f.0)).unwrap().3;
            (w, data.to_vec())
        })
        .collect();
    assert_eq!(all.len(), 5);

    let (mut h, mut orders) = window(Theme::Dark, NORMAL, Some(phone));
    let desk = h.state().link.desk.clone();
    let small = |h: &mut Window| {
        // The small pictures, as they are asked for.
        for _ in 0..6 {
            h.run_steps(2);
            for w in desk.wanted() {
                let color = Color32::from_rgb(w.size as u8, 120, 160);
                desk.give(w, Some(ColorImage::filled([160, 120], color)));
            }
        }
    };
    h.get_by_label("Gallery").click();
    h.run();
    h.get_by_label("Plug the phone in");
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "one".into();
    reader::tests::phone(desk.parts.clone(), all);
    small(&mut h);
    while orders.try_recv().is_ok() {}

    // By date, without the part of the Live Photo that moves.
    wait_for(&mut h, "Big picture of 100APPLE/IMG_0001.HEIC");
    shot(&mut h, "gallery-photo-dark");
    assert!(h.query_by_label("Previous").is_none());
    h.key_press(Key::ArrowRight);
    wait_for(&mut h, "Big picture of 100APPLE/IMG_0002.MOV");
    wait_for(&mut h, "Play");
    shot(&mut h, "gallery-video-dark");
    h.key_press(Key::Space);
    wait_for(&mut h, "Pause");
    h.key_press(Key::Space);
    wait_for(&mut h, "Play");
    h.get_by_label("Moment");
    h.set_size(SMALL);
    h.ctx.set_theme(Theme::Light);
    h.run_steps(5);
    shot(&mut h, "gallery-small-light");
    h.set_size(NORMAL);
    h.ctx.set_theme(Theme::Dark);
    h.run_steps(5);
    h.get_by_label("Next").click();
    wait_for(&mut h, "It cannot be opened");
    h.get_by_label("Small picture of 100APPLE/IMG_0003.HEIC");
    shot(&mut h, "gallery-broken-dark");
    h.key_press(Key::End);
    wait_for(&mut h, "Big picture of 100APPLE/IMG_0004.HEIC");
    assert!(h.query_by_label("Next").is_none());

    // By size, it is the same one in another place.
    h.get_by_label("Biggest").click();
    wait_for(&mut h, "Big picture of 100APPLE/IMG_0004.HEIC");
    h.key_press(Key::Home);
    wait_for(&mut h, "Big picture of 100APPLE/IMG_0002.MOV");
    h.get_by_label("Newest").click();
    h.run_steps(3);

    // The same question as always, and then the next one is there.
    if camera::AVAILABLE {
        h.key_press(Key::Delete);
        h.run_steps(40);
        h.get_by_label("Delete IMG_0002.MOV?");
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        h.get_by_label("Delete").click();
        h.run_steps(3);
        let Ok(Order::Delete(gone)) = orders.try_recv() else {
            panic!("it was not asked for");
        };
        h.state_mut().link.status().deleted = Some(gone);
        wait_for(&mut h, "Small picture of 100APPLE/IMG_0003.HEIC");
        h.state_mut().link.status().udid = "two".into();
        h.run_steps(3);
        h.get_by_label("Delete, not available");
    }

    // Outside, the last one that was seen is chosen.
    h.get_by_label("Close").click();
    h.run();
    h.get_by_label("About 100APPLE/IMG_0003.HEIC");
    h.get_by_label("Grid");
}

#[test]
fn every_state_of_the_cable_says_what_to_do() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, None);
    for (cable, words, name) in [
        (
            Cable::NoService,
            if cfg!(windows) {
                "An iPhone needs Apple Devices"
            } else {
                "An iPhone needs usbmuxd"
            },
            "missing",
        ),
        (Cable::Unplugged, "Plug the phone in", "unplugged"),
        (
            Cable::Transfer,
            "Choose \"File transfer\" on the phone",
            "transfer",
        ),
        (Cable::Trust, "Tap \"Trust\" on the iPhone", "trust"),
        (Cable::Locked, "Unlock the iPhone", "locked"),
        (Cable::Denied, "Plug the iPhone in again", "denied"),
        (
            Cable::Failed("no".into()),
            "Could not connect to the phone",
            "failed",
        ),
    ] {
        h.state_mut().link.status().cable = cable;
        h.run();
        h.get_by_label(words);
        h.get_by_label("Full report");
        shot(&mut h, &format!("cable-{name}"));
    }
}

#[test]
fn it_scans_by_itself_and_opens_the_report_of_the_iphone() {
    let (mut h, mut orders) = window(Theme::Light, NORMAL, None);
    assert!(orders.try_recv().is_err());
    h.state_mut().link.status().cable = Cable::Ready;
    h.run();
    assert!(matches!(orders.try_recv(), Ok(Order::Scan)));
    assert!(matches!(orders.try_recv(), Ok(Order::Look)));
    assert!(orders.try_recv().is_err(), "only once");

    let job = Job::Files {
        files: 8_210,
        bytes: 21_400_000_000,
    };
    h.state_mut().link.status().job = Some(job);
    h.run_steps(20);
    h.get_by_label("Reading your phone…");
    h.get_by_label("8,210 files · 21.4 GB");
    shot(&mut h, "scanning-light");

    // If it fails there is a way to try again.
    h.state_mut().link.status().job = None;
    h.run();
    h.get_by_label("Scan").click();
    h.run();
    assert!(matches!(orders.try_recv(), Ok(Order::Scan)));
    assert!(matches!(orders.try_recv(), Ok(Order::Look)));

    h.state_mut().show(scanned());
    h.run();
    h.get_by_label("Full report").click();
    h.run();
    h.get_by_label("How to make one").click();
    h.run();
    shot(&mut h, "steps-light");
    h.get_by_label("Got it").click();
    h.run();
    assert!(h.query_by_label("Got it").is_none());

    let found = Found {
        path: "/FilesystemMeta-x.tgz".into(),
        size: 18_740_562,
        date: chrono::DateTime::from_timestamp_nanos(1_798_600_000_000_000_000).into(),
    };
    let name = found.date.format("%-d %b %Y, %H:%M").to_string();
    h.state_mut().link.status().reports = Some(vec![found]);
    h.run();
    h.get_by_label("Full report").click();
    h.run();
    h.get_by_label("Choose a file…");
    shot(&mut h, "menu-light");
    h.get_by_label(&name).click();
    h.run();
    assert!(matches!(orders.try_recv(), Ok(Order::Open(f)) if f.size == 18_740_562));

    // Plugged in again, it does not take away what is on the screen.
    h.state_mut().link.status().cable = Cable::Unplugged;
    h.run();
    h.state_mut().link.status().cable = Cable::Ready;
    h.run();
    assert!(matches!(orders.try_recv(), Ok(Order::Look)));
    assert!(orders.try_recv().is_err());
}

#[test]
fn only_the_red_button_deletes_an_app() {
    let (mut h, mut orders) = among_apps(Theme::Dark);
    let open = |h: &Window| h.query_by_label("Delete Game?").is_some();
    let ask = |h: &mut Window| {
        options(h, "Game");
        h.get_by_label("Delete…").click();
        h.run();
        assert!(open(h));
        assert!(h.query_by_label("Options of Game").is_none());
    };
    options(&mut h, "Game");
    h.get_by_label("About Game");
    shot(&mut h, "options-dark");
    h.key_press(Key::Escape);
    h.run();
    assert!(h.query_by_label("Options of Game").is_none());
    h.get_by_label("About Game");

    // Nothing else says yes, and the window stays where it was.
    for key in [Key::Escape, Key::Enter, Key::Space] {
        ask(&mut h);
        h.run_steps(40);
        h.key_press(key);
        h.run();
        assert!(!open(&h), "{key:?}");
        h.get_by_label("About Game");
    }
    ask(&mut h);
    h.run_steps(40);
    shot(&mut h, "question-dark");
    let outside = eframe::egui::pos2(30.0, 700.0);
    for pressed in [true, false] {
        h.event(eframe::egui::Event::PointerMoved(outside));
        h.event(eframe::egui::Event::PointerButton {
            pos: outside,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
    }
    h.run();
    assert!(!open(&h));
    ask(&mut h);
    h.run_steps(40);
    h.get_by_label("Cancel").click();
    h.run();
    assert!(!open(&h));
    // The second click of a double click.
    ask(&mut h);
    h.get_by_label("Delete").click();
    h.run();
    assert!(orders.try_recv().is_err());
    if !open(&h) {
        ask(&mut h);
    }

    h.run_steps(40);
    h.get_by_label("Delete").click();
    h.run();
    assert!(!open(&h));
    let Ok(Order::Delete(app)) = orders.try_recv() else {
        panic!("it was not asked for");
    };
    assert_eq!(app.udid, "one");
    assert_eq!(app.what, What::App("com.example.game".into()));
    assert!(orders.try_recv().is_err(), "only once");

    // It is still there until the iPhone says so.
    h.get_by_label("110 GB");
    let row = |h: &Window| h.query_by_role_and_label(Role::Button, "Game").is_some();
    assert!(row(&h));
    h.state_mut().link.status().job = Some(Job::Deleting("Game".into()));
    h.run_steps(5);
    h.get_by_label("Deleting Game");
    options(&mut h, "Game");
    h.get_by_label("The iPhone is being read");
    h.key_press(Key::Escape);
    h.run_steps(2);

    // Only the app that was asked for, of the iPhone that is on the screen.
    let other = crate::phone::Doomed {
        udid: "two".into(),
        ..app.clone()
    };
    h.state_mut().link.status().job = None;
    h.state_mut().link.status().deleted = Some(other);
    h.run();
    assert!(row(&h));
    assert!(orders.try_recv().is_err());
    h.state_mut().link.status().deleted = Some(app);
    h.run();
    assert!(!row(&h));
    h.get_by_label("Spotify");
    h.get_by_label("97 GB");
    h.get_by_label("31 GB");
    assert!(matches!(orders.try_recv(), Ok(Order::Scan)));
    shot(&mut h, "deleted-dark");
}

#[test]
fn a_photo_is_deleted_after_seeing_it() {
    if !camera::AVAILABLE {
        return;
    }
    const M: u64 = 1_000_000;
    let about = Details {
        name: "Ana's iPhone".into(),
        total: 128_000 * M,
        free: 60_000 * M,
        ..Default::default()
    };
    let file = |name: String, size: u64| Media {
        path: format!("/DCIM/100APPLE/{name}"),
        size: size * M,
        exact: size * M,
        modified: 1_790_000_000,
    };
    let mut files: Vec<_> = (0..60)
        .map(|i| file(format!("IMG_{i:04}.HEIC"), 1000 - i))
        .collect();
    files.push(file("IMG_0050.MOV".into(), 300));
    let mut phone = from_cable(about, &files, &[], Default::default());
    phone.installed = Some(Installed::new("one", &[]));

    let (mut h, mut orders) = window(Theme::Dark, NORMAL, Some(phone));
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "one".into();
    h.run();
    while orders.try_recv().is_ok() {}
    h.get_by_label("68 GB");
    options(&mut h, "Photos and videos");
    h.get_by_label("Choose one photo or video");
    h.key_press(Key::Escape);
    h.run();
    h.get_by_label("Biggest files").click();
    h.run();
    h.hover_at(eframe::egui::pos2(1050.0, 400.0));
    h.event(eframe::egui::Event::MouseWheel {
        unit: eframe::egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -2100.0),
        phase: eframe::egui::TouchPhase::Move,
        source: eframe::egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    });
    h.run();
    let row = |h: &Window, name: &str| {
        let row = h.query_by_role_and_label(Role::Button, name);
        row.map(|r| r.rect().top())
    };
    options(&mut h, "100APPLE/IMG_0050.HEIC");
    h.get_by_label("Delete…").click();
    h.run_steps(40);
    h.get_by_label("Delete IMG_0050.HEIC?");
    let wanted = h.state().link.desk.wanted();
    assert_eq!(wanted[0].path, "/DCIM/100APPLE/IMG_0050.HEIC");
    let picture = ColorImage::filled([480, 360], Color32::from_rgb(90, 140, 120));
    h.state().link.desk.give(wanted[0].clone(), Some(picture));
    h.run_steps(40);
    assert!(
        h.get_all_by_label("Picture of 100APPLE/IMG_0050.HEIC")
            .count()
            > 1
    );
    shot(&mut h, "question-photo-dark");
    h.get_by_label("Delete").click();
    h.run();
    let Ok(Order::Delete(gone)) = orders.try_recv() else {
        panic!("it was not asked for");
    };
    assert_eq!(gone.what, What::Photo(wanted[0].clone()));

    // It goes away with the part that moves, without another scan, and the list stays there.
    h.hover_at(eframe::egui::pos2(5.0, 5.0));
    h.run();
    let before = row(&h, "100APPLE/IMG_0049.HEIC").unwrap();
    h.state_mut().link.status().deleted = Some(gone);
    h.run();
    assert_eq!(row(&h, "100APPLE/IMG_0050.HEIC"), None);
    let after = row(&h, "100APPLE/IMG_0049.HEIC").unwrap();
    assert!((before - after).abs() < 200.0, "from {before} to {after}");
    assert!(orders.try_recv().is_err());
    h.get_by_label("Contents").click();
    h.run();
    h.get_all_by_label("Photos and videos")
        .next()
        .unwrap()
        .click();
    h.run();
    assert_eq!(row(&h, "Live Photos (video part)"), None);
    // 68 GB were used, and 950 + 300 MB went away.
    h.get_by_label("66.8 GB");
}

#[test]
fn the_note_of_the_grey_block_says_what_it_is() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(scanned()));
    let words = "Only the full report shows what is inside";
    assert!(h.query_by_label(words).is_none());
    h.hover_at(eframe::egui::pos2(150.0, 400.0));
    h.run_steps(40);
    h.get_by_label(words);
    shot(&mut h, "hover-grey-dark");
}

/// The chats of WhatsApp are not in the size of the app, and nobody would look for them there.
#[test]
fn the_grey_block_says_what_it_has_and_opens_the_full_report() {
    const M: u64 = 1_000_000;
    let about = Details {
        name: "Ana's iPhone".into(),
        total: 128_000 * M,
        free: 3_000 * M,
        system: 8_000 * M,
        ..Default::default()
    };
    let files = [Media {
        path: "/DCIM/100APPLE/IMG_0001.MOV".into(),
        size: 21_000 * M,
        exact: 21_000 * M,
        modified: 1_790_000_000,
    }];
    let apps = ["WhatsApp", "Spotify"].map(|name| AppSize {
        id: name.into(),
        name: name.into(),
        app: 400 * M,
        data: 9_000 * M,
        app_path: format!("/private/var/containers/Bundle/Application/{name}.app"),
        data_path: String::new(),
    });
    let phone = from_cable(about, &files, &apps, Default::default());
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(phone));
    assert!(
        h.query_all_by_label("WhatsApp, iCloud Drive and system")
            .next()
            .is_some()
    );
    shot(&mut h, "grey-block-dark");
    h.get_by_label("See what is inside").click();
    h.run();
    shot(&mut h, "grey-block-menu-dark");
    h.get_by_label("How to make one").click();
    h.run();
    h.get_by_label("Apple makes it on the iPhone.");
    shot(&mut h, "grey-block-steps-dark");
}

#[test]
fn what_cannot_be_deleted_says_why() {
    let (mut h, _orders) = among_apps(Theme::Light);
    // From inside of an app, it says that all of it goes away.
    h.get_by_label("Game").click();
    h.run();
    options(&mut h, "Documents and data");
    h.get_by_label("Delete all of Game…").click();
    h.run();
    h.get_by_label("Delete Game?");
    for _ in 0..2 {
        h.key_press(Key::Escape);
        h.run();
    }
    let why = |h: &mut Window, name: &str, words: &str| {
        options(h, name);
        assert!(h.query_by_label("Delete…").is_none());
        h.get_by_label("Delete, not available");
        h.get_by_label(words);
    };
    why(&mut h, "Maps", "It came with iOS");
    shot(&mut h, "options-grey-light");
    h.key_press(Key::Escape);
    h.run();
    why(&mut h, "Spotify", "The iPhone does not show it as an app");
    h.key_press(Key::Escape);
    h.run();
    h.state_mut().link.status().udid = "two".into();
    why(&mut h, "Game", "Another iPhone is plugged in");
    h.key_press(Key::Escape);
    h.run();
    h.state_mut().link.status().cable = Cable::Unplugged;
    why(&mut h, "Game", "Plug the iPhone in");
    h.key_press(Key::Escape);
    h.run();

    // Unplugged with the question open.
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "one".into();
    h.run();
    options(&mut h, "Game");
    h.get_by_label("Delete…").click();
    h.run_steps(40);
    h.get_by_label("Delete");
    h.state_mut().link.status().cable = Cable::Unplugged;
    h.run();
    assert!(h.query_by_label("Delete").is_none());
    h.get_by_label("Plug the iPhone in");

    // Made-up data, and a photo.
    let (mut h, _orders) = window(Theme::Light, NORMAL, Some(example(1)));
    options(&mut h, "iCloud Drive");
    h.get_by_label("Only on the iPhone, in Files");
}

#[test]
fn the_menu_opens_copies_and_changes_the_view() {
    let (mut h, _orders) = window(Theme::Light, NORMAL, Some(example(1)));
    options(&mut h, "Apps");
    h.get_by_label("Choose one app");
    assert!(h.query_by_label("Copy path").is_none());
    h.get_by_label("Open").click();
    h.run();
    options(&mut h, "WhatsApp");
    // A click outside only closes it.
    h.get_by_label("Game").click();
    h.run();
    assert!(h.query_by_label("Options of WhatsApp").is_none());
    h.get_by_label("About WhatsApp");
    options(&mut h, "WhatsApp");
    // On another one, it changes to that one.
    options(&mut h, "Game");
    h.key_press(Key::Escape);
    h.run();
    options(&mut h, "Spotify");
    assert!(h.query_by_label("Options of WhatsApp").is_none());
    h.get_by_label("This is only an example");
    // The card has a button for it too.
    let all = h.get_all_by_label("Copy path");
    all.min_by_key(|n| n.rect().left() as i32).unwrap().click();
    h.step();
    h.run_steps(2);
    h.get_by_label("Copied");
    h.run();
    options(&mut h, "Spotify");
    h.get_by_label("Show in list").click();
    h.run();
    h.get_by_label("Close Spotify");
    h.get_by_label("About Spotify");

    // In the rows of the list, and in the card.
    options(&mut h, "WhatsApp");
    h.get_by_label("About WhatsApp");
    shot(&mut h, "options-list-light");
    h.get_by_label("Show in grid").click();
    h.run();
    h.get_by_label("About WhatsApp").click_secondary();
    h.run();
    h.get_by_label("Options of WhatsApp");
    assert!(h.query_by_label("Open").is_none(), "it is already open");
    h.key_press(Key::Escape);
    h.run();

    // In the grid, what is under the pointer.
    let map = h.get_by_label("Map of the used space").rect();
    h.get_by_label("Map of the used space").click_secondary();
    h.run();
    h.get_by_label("Show in list");
    assert!(map.width() > 300.0);
    shot(&mut h, "options-map-light");
}

#[test]
fn a_new_scan_stays_in_the_same_place() {
    let (mut h, _orders) = among_apps(Theme::Dark);
    h.get_by_label("Game").click();
    h.run();
    h.state_mut().show(mine());
    h.run();
    h.get_by_label("About Game");
    h.get_by_label("List").click();
    h.run();
    h.state_mut().show(mine());
    h.run();
    h.get_by_label("Close Apps");
    h.get_by_label("About Game");
    // Another iPhone starts from the top.
    h.state_mut().show(Phone {
        name: "Another".into(),
        ..mine()
    });
    h.run();
    h.get_by_label("Open Apps");
    assert!(h.query_by_label("About Game").is_none());
}

#[test]
fn an_error_keeps_what_was_on_the_screen_and_can_be_closed() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(scanned()));
    let words = "There is no report from Apple here.";
    h.state_mut().link.status().error = Some(words.into());
    h.run();
    h.get_by_label(words);
    assert!(h.get_all_by_label("Apps").next().is_some());
    // The frame it stops at is the one that stays on the screen: it has to have the words.
    let mut drawn = false;
    for clipped in &h.output().shapes {
        if let eframe::egui::Shape::Text(t) = &clipped.shape {
            drawn |= t.galley.text() == words && clipped.clip_rect.contains(t.pos);
        }
    }
    assert!(drawn, "the error is there but it cannot be seen");
    shot(&mut h, "error-dark");
    h.get_by_label("Close").click();
    h.run();
    assert!(h.query_by_label(words).is_none());
}

#[test]
fn a_report_of_this_computer_is_opened_and_another_file_is_not() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, None);
    let folder = std::env::temp_dir().join(format!("phonediskgrid-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut open = |name: &str, data: &str| {
        let path = folder.join(name);
        std::fs::write(&path, data).unwrap();
        h.state_mut().waiting = Some(path);
        for _ in 0..200 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
            let s = h.state().link.status();
            if s.job.is_none() && (s.error.is_some() || h.query_by_label("Everything").is_some()) {
                break;
            }
        }
        h.run();
    };
    open("photo.jpg", "nothing");
    open(
        "a.fslisting",
        "900000000\t0\t/private/var/mobile/Media/DCIM/100APPLE/A.MOV\n",
    );
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(
        h.state().link.status().error.is_none(),
        "opening another one clears the error"
    );
    assert!(h.get_all_by_label("Photos and videos").next().is_some());
}

#[test]
fn pictures() {
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let (mut h, _orders) = window(theme, NORMAL, Some(example(1)));
        shot(&mut h, &format!("start-{name}"));
        h.hover_at(eframe::egui::pos2(500.0, 420.0));
        h.run();
        shot(&mut h, &format!("hover-{name}"));
        h.get_all_by_label("Apps").next().unwrap().click();
        h.run_steps(8);
        shot(&mut h, &format!("moving-{name}"));
        h.run();
        shot(&mut h, &format!("apps-{name}"));
    }
    let (mut h, _orders) = window(Theme::Dark, SMALL, Some(scanned()));
    shot(&mut h, "small-dark");
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    h.get_by_label("Spotify").click();
    h.run();
    shot(&mut h, "card-small-dark");
    let (mut h, _orders) = window(Theme::Light, NORMAL, Some(example(1)));
    h.get_all_by_label("Photos and videos")
        .next()
        .unwrap()
        .click();
    h.run();
    h.get_by_label("Videos").click();
    h.run();
    h.get_by_label("Biggest files").click();
    h.run();
    let pos = eframe::egui::pos2(200.0, 300.0);
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(eframe::egui::Event::PointerButton {
            pos,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
    }
    h.run();
    h.hover_at(eframe::egui::pos2(5.0, 5.0));
    h.run();
    shot(&mut h, "card-photo-light");
    let (mut h, _orders) = window(Theme::Light, NORMAL, Some(example(1)));
    h.get_by_label("List").click();
    h.run();
    for name in ["Photos and videos", "Videos"] {
        h.get_by_label(&format!("Open {name}")).click();
        h.run();
    }
    h.get_by_label("100APPLE/IMG_0529V.MOV").click();
    h.run();
    shot(&mut h, "list-light");
    let (mut h, _orders) = window(Theme::Dark, SMALL, Some(scanned()));
    h.get_by_label("List").click();
    h.run();
    shot(&mut h, "list-small-dark");
    let (mut h, _orders) = window(Theme::Dark, SMALL, None);
    h.state_mut().link.status().cable = Cable::Unplugged;
    h.run();
    shot(&mut h, "small-start");
}

#[test]
fn an_android_phone_is_shown_in_the_same_window() {
    use crate::android::{APPS, HIDDEN, tests};
    let phone = tests::typical();
    let mut read = tests::scanned(&phone);
    read.installed = Some(Installed::new("A1", &[]));
    let (mut h, mut orders) = window(Theme::Dark, NORMAL, Some(read));
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "A1".into();
    h.run();
    while orders.try_recv().is_ok() {}
    h.get_by_label("Ana's phone");
    // The report is only of iPhones.
    assert!(h.query_by_label("Full report").is_none());
    h.get_by_label("Scan again");
    shot(&mut h, "android-dark");

    // Only one file can be deleted each time, and it says why.
    for (name, why) in [
        (APPS, "Choose one file"),
        (HIDDEN, "Android does not allow it"),
        ("Photos and videos", "Choose one file"),
    ] {
        options(&mut h, name);
        h.get_by_label(why);
        h.get_by_label("Delete, not available");
        h.key_press(Key::Escape);
        h.run();
    }
    h.get_all_by_label(APPS).next().unwrap().click();
    h.run();
    options(&mut h, "WhatsApp");
    h.get_by_label("Uninstall it on the phone");
    shot(&mut h, "android-menu-dark");
    // One closes the menu, and the other goes back to the top.
    for _ in 0..2 {
        h.key_press(Key::Escape);
        h.run();
    }

    // A photo has its picture, its path and how to delete it.
    h.get_by_label("Biggest files").click();
    h.run();
    h.get_by_label("poster.jpg").click();
    h.run();
    h.get_by_label("Photos › Bin");
    h.get_by_label("Internal shared storage/Pictures/poster.jpg");
    let desk = h.state().link.desk.clone();
    let wanted = desk.wanted();
    assert_eq!(
        wanted[0].path,
        "Internal shared storage/Pictures/poster.jpg"
    );
    let picture = ColorImage::filled([480, 360], Color32::from_rgb(90, 140, 120));
    desk.give(wanted[0].clone(), Some(picture));
    h.run();
    assert!(h.get_all_by_label("Picture of poster.jpg").count() > 0);
    shot(&mut h, "android-photo-dark");

    // It is deleted after a question that says where it is.
    options(&mut h, "poster.jpg");
    h.get_by_label("Delete…").click();
    h.run_steps(40);
    h.get_by_label("Delete poster.jpg?");
    h.get_by_label_contains("in Internal shared storage/Pictures. It cannot be recovered.");
    shot(&mut h, "android-question-dark");
    // The phone can be unplugged, or another one plugged in, while the question is there.
    for (cable, udid, why) in [
        (Cable::Unplugged, "A1", "Plug the phone in"),
        (Cable::Ready, "B2", "Another phone is plugged in"),
    ] {
        let mut status = h.state_mut().link.status();
        (status.cable, status.udid) = (cable, udid.into());
        drop(status);
        h.run_steps(4);
        h.get_by_label(why);
        assert!(h.query_by_label("Delete").is_none());
    }
    h.state_mut().link.status().udid = "A1".into();
    h.run_steps(4);
    while orders.try_recv().is_ok() {}
    h.get_by_label("Delete").click();
    h.run();
    let Ok(Order::Delete(gone)) = orders.try_recv() else {
        panic!("it was not asked for");
    };
    assert_eq!(gone.what, What::File(wanted[0].clone()));
    h.state_mut().link.status().deleted = Some(gone);
    h.run();
    assert!(h.query_by_label("poster.jpg").is_none());
    // It is not scanned again.
    assert!(orders.try_recv().is_err());

    // One of an app says of which one.
    options(&mut h, "notes.db");
    h.get_by_label("Delete…").click();
    h.run_steps(40);
    h.get_by_label_contains("com.example.notes could need it.");
    shot(&mut h, "android-question-app-dark");
    h.key_press(Key::Escape);
    h.run();

    // The list says files and not items.
    h.key_press(Key::Escape);
    h.run();
    h.get_by_label("List").click();
    h.run();
    h.get_by_label("Sort by files");
    shot(&mut h, "android-list-dark");
}

#[test]
fn another_phone_is_chosen_in_the_settings() {
    let one = |which: Which, name: &str| Plugged {
        which,
        name: name.into(),
    };
    let (iphone, android) = (Which::Iphone("one".into()), Which::Android("A1".into()));
    for (theme, look) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let (mut h, mut orders) = window(theme, NORMAL, None);
        // Before anything is plugged in.
        h.get_by_label("Settings").click();
        h.run();
        h.get_by_label("No phone is plugged in");
        h.key_press(Key::Escape);
        h.run();
        {
            let mut status = h.state_mut().link.status();
            status.phones = vec![
                one(iphone.clone(), "Ana's iPhone"),
                one(
                    android.clone(),
                    "POCO X3 NFC with a name that is much longer than the panel",
                ),
            ];
            status.shown = Some(iphone.clone());
            status.cable = Cable::Ready;
        }
        h.run();
        assert!(matches!(orders.try_recv(), Ok(Order::Scan)));
        while orders.try_recv().is_ok() {}
        h.state_mut().show(scanned());
        h.run();

        // While something is being deleted, nothing happens with a click.
        h.state_mut().link.status().job = Some(Job::Deleting("Game".into()));
        h.run_steps(4);
        h.get_by_label("Settings").click();
        h.run_steps(8);
        shot(&mut h, &format!("settings-busy-{look}"));
        h.get_by_label_contains("POCO X3 NFC").click();
        h.run_steps(8);
        assert_eq!(h.state().link.status().shown, Some(iphone.clone()));
        h.state_mut().link.status().job = None;
        h.key_press(Key::Escape);
        h.run();

        // The scan of the other one does not have to end.
        h.state_mut().link.status().job = Some(Job::Files { files: 1, bytes: 1 });
        h.run_steps(4);
        h.get_by_label("Settings").click();
        h.run_steps(8);
        shot(&mut h, &format!("settings-{look}"));
        h.get_by_label_contains("POCO X3 NFC").click();
        h.run_steps(8);
        {
            let status = h.state().link.status();
            assert_eq!(status.shown, Some(android.clone()));
            assert_eq!((&status.cable, &status.job), (&Cable::Searching, &None));
        }
        // The map of the other one is not there any more, and this one is scanned as soon as it can.
        h.get_by_label("Connecting…");
        assert!(orders.try_recv().is_err());
        h.state_mut().link.status().cable = Cable::Ready;
        h.run();
        assert!(matches!(orders.try_recv(), Ok(Order::Scan)));
    }
}

/// Takes a picture in Spanish, and looks for a text that is still in English.
fn all_in_spanish(h: &mut Window, name: &str) {
    shot(h, &format!("spanish-{name}"));
    let mut all = vec![];
    for n in h.query_all_by(|n| n.label().or(n.value()).is_some()) {
        let n = n.accesskit_node();
        all.extend(n.label().or(n.value()));
    }
    // Most of it is painted without more.
    let mut shapes: Vec<_> = h.output().shapes.iter().map(|s| &s.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            Shape::Vec(more) => shapes.extend(more),
            Shape::Text(text) => all.push(text.galley.text().to_owned()),
            _ => {}
        }
    }
    assert!(
        all.iter()
            .any(|text| text == "PhoneDiskGrid" || text == "Ana's iPhone")
    );
    all.retain(|text| is_english(text));
    assert!(all.is_empty(), "{name}: {all:?}");
}

#[test]
fn it_can_be_read_in_spanish() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(mine()));
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "one".into();
    h.run();
    h.get_by_label("Settings").click();
    h.run();
    h.get_by_label("Español").click();
    h.run();
    h.get_by_label("Configuración").click();
    h.run();
    all_in_spanish(&mut h, "settings");
    h.key_press(Key::Escape);
    h.run();
    h.get_by_label("de 128 GB");
    all_in_spanish(&mut h, "grid");
    h.get_by_label("Informe completo").click();
    h.run();
    h.get_by_label("Cómo hacer uno").click();
    h.run();
    all_in_spanish(&mut h, "steps");
    h.get_by_label("Entendido").click();
    h.run();

    // An app, that can be deleted.
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    let game = h.get_all_by_role_and_label(Role::Button, "Game");
    let game = game.max_by_key(|n| n.rect().left() as i32);
    game.unwrap().click_secondary();
    h.run_steps(8);
    all_in_spanish(&mut h, "menu");
    h.get_by_label("Eliminar…").click();
    h.run();
    h.get_by_label("¿Eliminar Game?");
    all_in_spanish(&mut h, "question");
    h.get_by_label("Cancelar").click();
    h.run();
    h.get_by_label("Más grandes").click();
    h.run();
    all_in_spanish(&mut h, "biggest");
    h.get_by_label("Lista").click();
    h.run();
    all_in_spanish(&mut h, "list");
    h.get_by_label("Galería").click();
    h.run_steps(5);
    all_in_spanish(&mut h, "gallery");

    // Small, and with what is not known inside.
    h.get_by_label("Cuadros").click();
    h.run_steps(5);
    h.set_size(SMALL);
    h.ctx.set_theme(Theme::Light);
    h.run();
    all_in_spanish(&mut h, "small");

    // It can go back.
    h.get_by_label("Configuración").click();
    h.run();
    h.get_by_label("English").click();
    h.run();
    h.get_by_label("Settings");

    for (i, cable) in [
        Cable::Searching,
        Cable::NoService,
        Cable::Unplugged,
        Cable::Transfer,
        Cable::Trust,
        Cable::Locked,
        Cable::Denied,
        Cable::Ready,
    ]
    .into_iter()
    .enumerate()
    {
        speak(true);
        let (mut h, _orders) = window(Theme::Dark, SMALL, None);
        let busy = cable == Cable::Ready;
        h.state_mut().link.status().cable = cable;
        h.state_mut().link.status().job = busy.then_some(Job::Files {
            files: 1234,
            bytes: 5_600_000_000,
        });
        h.run_steps(4);
        all_in_spanish(&mut h, &format!("start-{i}"));
    }
}

#[test]
fn only_the_names_of_the_program_are_in_spanish() {
    speak(true);
    let app = |id: &str, name: &str| AppSize {
        id: id.into(),
        name: name.into(),
        app: 50_000_000,
        data: 0,
        app_path: String::new(),
        data_path: String::new(),
    };
    let shown = |apps: &[AppSize]| {
        let tree = from_cable(Details::default(), &[], apps, Default::default()).tree;
        let all = tree[tree[crate::tree::ROOT].children[0]].children.iter();
        let mut all: Vec<_> = all.map(|&id| tree.name(id).into_owned()).collect();
        all.sort();
        all
    };
    // Apple's are called by the program, and the others by the phone.
    let apps = [
        app("com.apple.Maps", "Karten"),
        app("com.a.data", "Data"),
        app("com.a.music", "Music"),
    ];
    assert_eq!(shown(&apps), ["Data", "Mapas", "Music"]);
    assert_eq!(shown(&[app("com.apple.Music", "Music")]), ["Música"]);

    // One of a report, that nothing says what it is.
    let mut lost = Sorter::default();
    let folder =
        "/private/var/mobile/Containers/Data/Application/1A2B3C4D-0000-0000-0000-000000000000";
    lost.file(&format!("{folder}/Documents/a"), 50_000_000, 0, 0);
    let tree = lost
        .finish(Details::default(), 0, "No detail", Source::Report)
        .tree;
    let apps = &tree[tree[crate::tree::ROOT].children[0]];
    assert_eq!(
        tree.name(apps.children[0]),
        "App sin identificar (1A2B3C4D)"
    );
}

#[test]
fn the_names_of_the_phone_stay_as_they_are() {
    use crate::mtp::made_up::Phone as Made;
    speak(true);
    let made = Made::new(&[
        ("Music/song.mp3", 5_000_000),
        ("DCIM/Camera/a.jpg", 1_000_000),
    ]);
    let phone =
        crate::android::scan(&mut crate::mtp::Files::new(made).unwrap(), |_, _| true).unwrap();
    let names = |id| {
        let kids = phone.tree[id].children.iter();
        kids.map(|&kid| phone.tree.name(kid).into_owned())
            .collect::<Vec<_>>()
    };
    let root = names(crate::tree::ROOT);
    assert!(
        root.contains(&"Otros archivos".into()) && root.contains(&"Fotos y videos".into()),
        "{root:?}"
    );
    let other = phone.tree[crate::tree::ROOT].children.iter();
    let other = other
        .copied()
        .find(|&id| phone.tree[id].name == "Other files")
        .unwrap();
    assert_eq!(names(other), ["Music"]);
}

/// Run by hand: cargo test --release -- --ignored --nocapture speed
#[test]
#[ignore]
fn speed() {
    use std::time::Instant;
    let mut h = Harness::builder()
        .with_size(vec2(1900.0, 1000.0))
        .with_step_dt(1.0 / 144.0)
        .build_eframe(|cc| {
            theme::install(&cc.egui_ctx);
            let mut app = App::new(Link::idle().0);
            app.show(example(400));
            app
        });
    h.run_steps(3);
    let time = |what: &str, h: &mut Window, steps: usize| {
        let mut all: Vec<f64> = (0..steps)
            .map(|_| {
                let start = Instant::now();
                h.step();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        all.sort_by(f64::total_cmp);
        let (middle, worst) = (all[steps / 2], all[steps - 1]);
        println!("{what}: middle {middle:.1} ms, worst {worst:.1} ms");
    };
    time("still", &mut h, 100);
    let mut photos = h.get_all_by_label("Photos and videos");
    photos.next().unwrap().click();
    drop(photos);
    time("entering", &mut h, 45);
    h.key_press(Key::Escape);
    time("leaving", &mut h, 45);
}

/// An iPhone that is almost full, for the pictures of the page.
fn full() -> Phone {
    const M: u64 = 1_000_000;
    let about = Details {
        name: if in_spanish() {
            "iPhone de Ana"
        } else {
            "Ana's iPhone"
        }
        .into(),
        model: "iPhone 13".into(),
        ios: "27.2.1".into(),
        total: 128_000 * M,
        free: 4_300 * M,
        system: 10_200 * M,
    };
    let file = |i: u32, end: &str, size: u64| Media {
        path: format!("/DCIM/10{}APPLE/IMG_{i:04}.{end}", i / 1000),
        size,
        exact: size,
        modified: 1_796_000_000 - i * 7_001,
    };
    let videos = [
        6_400, 4_100, 3_300, 2_600, 2_200, 1_900, 1_500, 1_300, 1_100, 900, 800, 700, 620, 540,
        480, 400, 330, 260, 210, 160,
    ];
    let mut files: Vec<_> = (0..1400)
        .map(|i| {
            file(
                i * 2,
                "HEIC",
                (2_000 + u64::from(i * 7919 % 7_000)) * M / 1000,
            )
        })
        .collect();
    files.extend(
        (0..)
            .zip(videos)
            .map(|(i, size)| file(1843 - i * 74, "MOV", size * M)),
    );
    let apps = [
        ("Game", 3_900, 13_800, [122, 108, 200]),
        ("Netflix", 120, 11_600, [229, 9, 20]),
        ("Spotify", 190, 7_400, [30, 215, 96]),
        ("TikTok", 420, 5_200, [238, 29, 82]),
        ("Discord", 210, 4_300, [88, 101, 242]),
        ("Instagram", 310, 2_900, [214, 41, 118]),
        ("Telegram", 180, 2_600, [42, 171, 238]),
        ("YouTube", 280, 1_700, [255, 0, 0]),
        ("Google Maps", 260, 1_100, [52, 168, 83]),
        ("Duolingo", 160, 400, [88, 204, 2]),
    ];
    let colors = apps
        .iter()
        .map(|(name, .., color)| ((*name).into(), *color));
    let sizes: Vec<_> = apps
        .iter()
        .map(|(name, app, data, _)| AppSize {
            id: (*name).into(),
            name: (*name).into(),
            app: app * M,
            data: data * M,
            app_path: format!("/private/var/containers/Bundle/Application/{name}.app"),
            data_path: String::new(),
        })
        .collect();
    let mut phone = from_cable(about, &files, &sizes, colors.collect());
    phone.installed = Some(Installed::new("one", &[]));
    phone
}

fn desk_file(phone: &Phone, name: &str) -> crate::pictures::Wanted {
    let mut pending = vec![crate::tree::ROOT];
    while let Some(id) = pending.pop() {
        pending.extend(&phone.tree[id].children);
        if let Some(w) = crate::pictures::Wanted::new(&phone.tree, id)
            && w.path.ends_with(name)
        {
            return w;
        }
    }
    panic!("there is no {name}");
}

/// A lake at different hours, that nobody took. The first one is at sunset.
fn landscape([wide, high]: [usize; 2], hour: usize) -> ColorImage {
    // The top and the bottom of the sky, the far hills, the near ones, the sun, and where it is.
    type Rgb = [u8; 3];
    let hours: [(Rgb, Rgb, Rgb, Rgb, Rgb, f32); 5] = [
        (
            [64, 92, 158],
            [255, 178, 122],
            [98, 96, 140],
            [48, 62, 96],
            [255, 236, 196],
            0.64,
        ),
        (
            [74, 144, 214],
            [196, 226, 244],
            [112, 150, 160],
            [58, 104, 96],
            [255, 250, 224],
            0.3,
        ),
        (
            [18, 24, 56],
            [62, 70, 120],
            [44, 50, 92],
            [26, 32, 62],
            [236, 238, 246],
            0.76,
        ),
        (
            [150, 96, 148],
            [255, 206, 168],
            [156, 108, 138],
            [92, 66, 104],
            [255, 232, 204],
            0.42,
        ),
        (
            [120, 168, 176],
            [232, 224, 190],
            [132, 158, 128],
            [70, 104, 78],
            [255, 244, 206],
            0.54,
        ),
    ];
    let (top, bottom, far, near, sun_color, sun_at) = hours[hour % hours.len()];
    let paint = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let turn_more = hour as f32 * 0.7;
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let c: [u8; 3] = std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) as u8);
        Color32::from_rgb(c[0], c[1], c[2])
    };
    let sky = |y: f32| mix(top.map(f32::from), bottom.map(f32::from), y * 1.7);
    let hill = |x: f32, at: f32, high: f32, turn: f32| {
        let x = x * turn + turn_more;
        at - high * (x.sin() * 0.6 + (x * 2.3 + 1.0).sin() * 0.4)
    };
    let mut pixels = vec![];
    for y in 0..high {
        for x in 0..wide {
            let (x, y) = (x as f32 / wide as f32, y as f32 / high as f32);
            let seen = if y < 0.62 { y } else { 1.24 - y };
            let sun = ((x - sun_at) * 1.33).hypot(seen - 0.4) < 0.07;
            let color = if y > 0.9 - 0.1 * x + 0.01 * (x * 40.0).sin() {
                Color32::from_rgb(24, 34, 48)
            } else if seen > hill(x, 0.56, 0.05, 9.0) {
                paint(near)
            } else if seen > hill(x, 0.46, 0.09, 6.0) {
                paint(far)
            } else if sun {
                paint(sun_color)
            } else {
                sky(seen)
            };
            // The water is darker, and it moves.
            let wave = y >= 0.62 && ((y * 300.0).sin() + (x * 30.0 + y * 90.0).sin()) > 1.1;
            let light = if wave { 0.95 } else { 0.8 };
            pixels.push(if y < 0.62 {
                color
            } else {
                color.gamma_multiply(light).to_opaque()
            });
        }
    }
    ColorImage::new([wide, high], pixels)
}

/// With SHOTS=<folder> it makes the pictures that the page has.
#[test]
fn the_pictures_of_the_page() {
    pictures_of_the_page("");
    speak(true);
    pictures_of_the_page("-es");
}

fn pictures_of_the_page(end: &str) {
    let shot = |h: &mut Window, name: &str| shot(h, &format!("{name}{end}"));
    let open = || {
        let (mut h, orders) = window_at(2.0, Theme::Dark, vec2(1180.0, 740.0), Some(full()));
        h.state_mut().link.status().cable = Cable::Ready;
        h.state_mut().link.status().udid = "one".into();
        h.run();
        (h, orders)
    };
    let (mut h, _orders) = open();
    shot(&mut h, "page-grid");
    h.get_by_label(t("List")).click();
    h.run();
    for name in ["Photos and videos", "Videos"] {
        h.get_by_label(&say("Open {}", &[t(name)])).click();
        h.run();
    }
    h.set_size(vec2(830.0, 545.0));
    h.hover_at(eframe::egui::pos2(828.0, 543.0));
    h.run();
    shot(&mut h, "page-list");

    let (mut h, _orders) = open();
    h.get_by_label(t("Biggest files")).click();
    h.run();
    h.get_by_role_and_label(Role::Button, "101APPLE/IMG_1843.MOV")
        .click();
    h.run_steps(8);
    for wanted in h.state().link.desk.wanted() {
        let small = landscape([480, 360], 0);
        h.state().link.desk.give(wanted, Some(small));
    }
    h.run_steps(40);
    if camera::AVAILABLE {
        options(&mut h, "101APPLE/IMG_1843.MOV");
        shot(&mut h, "page-menu");
        h.get_by_label(t("Delete…")).click();
        h.run_steps(40);
        shot(&mut h, "page-question");
        h.key_press(Key::Escape);
        h.run_steps(20);
    }

    // The same video while it is played, among the others.
    let lake = include_bytes!("../film/samples/lake.mp4");
    let heavy = desk_file(&full(), "IMG_1843.MOV");
    let desk = h.state().link.desk.clone();
    h.set_size(vec2(780.0, 595.0));
    h.run_steps(5);
    h.get_by_label(t("Gallery")).click();
    h.run_steps(3);
    let mut hour = 0;
    for _ in 0..40 {
        h.run_steps(2);
        for wanted in desk.wanted() {
            hour += 1;
            let hour = if wanted == heavy { 0 } else { hour };
            desk.give(wanted, Some(landscape([480, 360], hour)));
        }
    }
    crate::reader::tests::phone(desk.parts.clone(), vec![(heavy, lake.to_vec())]);
    wait_for(
        &mut h,
        &say("Big picture of {}", &["101APPLE/IMG_1843.MOV"]),
    );
    let bar = h.get_by_label(t("Moment")).rect();
    let at = bar.left_center() + vec2(bar.width() * 0.4, 0.0);
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(1);
    h.drop_at(at);
    h.run_steps(10);
    h.key_press(Key::Space);
    wait_for(&mut h, t("Pause"));
    h.hover_at(eframe::egui::pos2(778.0, 593.0));
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(1);
    }
    shot(&mut h, "page-gallery");
}

/// The pictures of a film, with the pointer drawn on them, and how long each one is seen.
struct Movie {
    at: Pos2,
    name: String,
    list: String,
    count: usize,
    /// The video that it is about, and how many small pictures have been given.
    heavy: crate::pictures::Wanted,
    given: usize,
}

impl Movie {
    fn keep(&mut self, h: &mut Window, seconds: f32) {
        let Ok(folder) = std::env::var("SHOTS") else {
            return;
        };
        let mut picture = h.render().unwrap();
        arrow(&mut picture, self.at, h.ctx.pixels_per_point());
        self.count += 1;
        let file = format!("{}-{:04}.png", self.name, self.count);
        picture.save(format!("{folder}/{file}")).unwrap();
        self.list += &format!("file '{file}'\nduration {seconds:.2}\n");
        std::fs::write(format!("{folder}/{}.txt", self.name), &self.list).unwrap();
    }

    /// The phone gives the small pictures that are asked for.
    fn steps(&mut self, h: &mut Window, steps: usize) {
        for _ in 0..steps {
            h.run_steps(1);
            let desk = h.state().link.desk.clone();
            for wanted in desk.wanted() {
                self.given += 1;
                let hour = if wanted == self.heavy { 0 } else { self.given };
                desk.give(wanted, Some(landscape([480, 360], hour)));
            }
        }
    }

    /// What moves by itself, for some pictures.
    fn run(&mut self, h: &mut Window, pictures: usize) {
        for _ in 0..pictures {
            self.steps(h, 2);
            self.keep(h, 0.04);
        }
    }

    fn go(&mut self, h: &mut Window, to: Pos2) {
        let from = self.at;
        for i in 1..=14 {
            let part = i as f32 / 14.0;
            self.at = from + (to - from) * (part * part * (3.0 - 2.0 * part));
            h.hover_at(self.at);
            self.run(h, 1);
        }
        self.keep(h, 0.15);
    }

    fn press(&mut self, h: &mut Window) {
        h.drag_at(self.at);
        self.run(h, 2);
        h.drop_at(self.at);
        self.run(h, 2);
    }

    fn press_on(&mut self, h: &mut Window, name: &str) {
        let to = h.get_all_by_label(name).last().unwrap().rect().center();
        self.go(h, to);
        self.press(h);
    }
}

/// Draws the pointer of the mouse.
fn arrow(picture: &mut image::RgbaImage, at: Pos2, scale: f32) {
    const EDGE: [(f32, f32); 7] = [
        (0.0, 0.0),
        (0.0, 16.0),
        (3.7, 12.6),
        (6.2, 18.5),
        (8.7, 17.4),
        (6.3, 11.8),
        (11.3, 11.8),
    ];
    let sides = || (0..7).map(|i| (EDGE[i], EDGE[(i + 1) % 7]));
    let color = |x: f32, y: f32| {
        let crossed = sides().filter(|(a, b)| {
            (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0
        });
        let inside = crossed.count() % 2 == 1;
        let near = sides().any(|(a, b)| {
            let side = vec2(b.0 - a.0, b.1 - a.1);
            let from = vec2(x - a.0, y - a.1);
            let part = (from.dot(side) / side.length_sq()).clamp(0.0, 1.0);
            (from - side * part).length() < 0.9
        });
        match (near, inside) {
            (true, _) => Some(0.0),
            (_, true) => Some(255.0),
            _ => None,
        }
    };
    let (left, top) = ((at.x * scale) as i32, (at.y * scale) as i32);
    for y in -3..(21.0 * scale) as i32 {
        for x in -3..(14.0 * scale) as i32 {
            let (to_x, to_y) = (left + x, top + y);
            if to_x < 0 || to_y < 0 {
                continue;
            }
            let Some(pixel) = picture.get_pixel_mut_checked(to_x as u32, to_y as u32) else {
                continue;
            };
            let mut sum = [0.0; 3];
            for i in 0..16 {
                let (dx, dy) = ((i % 4) as f32 / 4.0, (i / 4) as f32 / 4.0);
                let here = color((x as f32 + dx) / scale, (y as f32 + dy) / scale);
                for c in 0..3 {
                    sum[c] += here.unwrap_or(f32::from(pixel[c])) / 16.0;
                }
            }
            for c in 0..3 {
                pixel[c] = sum[c] as u8;
            }
        }
    }
}

/// With SHOTS=<folder> it makes the film of the README: a video is seen, played and deleted.
#[test]
fn the_film_of_the_readme() {
    if camera::AVAILABLE {
        film_of_the_readme("film");
    }
}

#[test]
fn the_film_of_the_readme_in_spanish() {
    if camera::AVAILABLE {
        speak(true);
        film_of_the_readme("film-es");
    }
}

fn film_of_the_readme(name: &str) {
    const NAME: &str = "101APPLE/IMG_1843.MOV";
    let (mut h, mut orders) = window_at(1.5, Theme::Dark, vec2(1000.0, 640.0), Some(full()));
    h.state_mut().link.status().cable = Cable::Ready;
    h.state_mut().link.status().udid = "one".into();
    let heavy = desk_file(&full(), "IMG_1843.MOV");
    let lake = include_bytes!("../film/samples/lake.mp4");
    let desk = h.state().link.desk.clone();
    crate::reader::tests::phone(desk.parts.clone(), vec![(heavy.clone(), lake.to_vec())]);
    let mut movie = Movie {
        at: eframe::egui::pos2(850.0, 480.0),
        name: name.into(),
        list: String::new(),
        count: 0,
        heavy,
        given: 0,
    };
    // Its own pointer is a plain triangle.
    h.set_render_cursor(false);
    h.hover_at(movie.at);
    h.run();
    while orders.try_recv().is_ok() {}
    movie.keep(&mut h, 1.6);

    // The biggest video of the grid.
    movie.go(&mut h, eframe::egui::pos2(350.0, 260.0));
    movie.keep(&mut h, 0.4);
    movie.press(&mut h);
    movie.run(&mut h, 12);
    movie.go(&mut h, eframe::egui::pos2(150.0, 260.0));
    movie.press(&mut h);
    movie.run(&mut h, 12);
    movie.keep(&mut h, 0.4);
    movie.press(&mut h);
    h.get_by_label(&say("About {}", &[NAME]));
    movie.steps(&mut h, 30);
    movie.keep(&mut h, 1.2);

    // It is played.
    movie.press_on(&mut h, &say("Picture of {}", &[NAME]));
    wait_for(&mut h, &say("Big picture of {}", &[NAME]));
    movie.steps(&mut h, 30);
    movie.keep(&mut h, 0.6);
    if h.query_by_label(t("Play")).is_some() {
        movie.press_on(&mut h, t("Play"));
    }
    wait_for(&mut h, t("Pause"));
    let start = std::time::Instant::now();
    let mut last = 0.0;
    let long = if std::env::var("SHOTS").is_ok() {
        2.0
    } else {
        0.1
    };
    while last < long {
        std::thread::sleep(std::time::Duration::from_millis(60));
        h.run_steps(1);
        let now = start.elapsed().as_secs_f32();
        movie.keep(&mut h, now - last);
        last = now;
    }

    // It is deleted, and there is more free space.
    movie.press_on(&mut h, t("Delete…"));
    movie.run(&mut h, 8);
    h.run_steps(30);
    movie.keep(&mut h, 1.4);
    movie.press_on(&mut h, t("Delete"));
    let Ok(Order::Delete(gone)) = orders.try_recv() else {
        panic!("it was not asked for");
    };
    h.state_mut().link.status().job = Some(Job::Deleting(gone.name.clone()));
    movie.press_on(&mut h, t("Grid"));
    movie.go(&mut h, eframe::egui::pos2(868.0, 62.0));
    movie.run(&mut h, 8);
    h.state_mut().link.status().job = None;
    h.state_mut().link.status().deleted = Some(gone);
    movie.run(&mut h, 20);
    movie.keep(&mut h, 2.4);
}
