//! Uses the whole window without opening it. With SHOTS=<folder> it also saves pictures of it.

use eframe::egui::{Color32, ColorImage, Key, OutputCommand, Theme, Vec2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{
    app::App,
    phone::{Cable, Found, Job, Link, Order},
    sort::{AppSize, Details, Media, from_cable},
    theme,
    tree::{Phone, example},
};

type Window = Harness<'static, App>;

/// `phone` is what it shows, or None for the first screen.
fn window(theme: Theme, size: Vec2, phone: Option<Phone>) -> (Window, UnboundedReceiver<Order>) {
    let (link, orders) = Link::idle();
    let mut settings = Harness::builder()
        .with_size(size)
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
        id: name.into(),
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

const NORMAL: Vec2 = vec2(1220.0, 800.0);
const SMALL: Vec2 = vec2(760.0, 480.0);

#[test]
fn enter_with_a_click_and_go_back_with_escape() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(example(1)));
    assert!(h.query_by_label("Genshin Impact").is_none());
    h.get_all_by_label("Apps").next().unwrap().click();
    h.run();
    h.get_by_label("Genshin Impact").click();
    h.run();
    assert!(h.query_by_label("Data").is_some());
    h.key_press(Key::Escape);
    h.run();
    h.get_by_label("Genshin Impact");
    h.key_press(Key::Escape);
    h.run();
    assert!(h.query_by_label("Genshin Impact").is_none());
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
    assert!(h.query_by_label("How to delete it").is_none());
    h.get_by_label("Biggest files").click();
    h.run();
    h.get_by_label("talk.key").click();
    h.run();
    h.get_by_label("About talk.key");
    h.get_by_label("Files › iCloud Drive");
    let path = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Work/talk.key";
    h.get_by_label(path);
    shot(&mut h, "card-file-dark");
    h.get_by_label("Copy").click();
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
    assert!(h.query_by_label("How to delete it").is_none());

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
    h.get_by_label("What is in the grey block?");
    shot(&mut h, "list-cable-dark");
}

#[test]
fn a_photo_is_seen_in_the_card_and_bigger_with_a_click() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, Some(example(1)));
    let desk = h.state().link.desk.clone();
    h.get_by_label("Biggest files").click();
    h.run();
    h.get_by_label("100APPLE/IMG_0529V.MOV").click();
    h.run();
    h.get_by_label("Plug the iPhone in to see it.");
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
    h.run();
    let wide = |h: &Window| {
        let all = h.get_all_by_label(name).map(|n| n.rect().width());
        all.fold(0.0, f32::max)
    };
    assert!(wide(&h) > small.width() * 2.0);
    shot(&mut h, "picture-big-dark");
    // Escape only closes the picture.
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(wide(&h), small.width());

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
    h.get_by_label("This iPhone has no picture of it.");
}

#[test]
fn every_state_of_the_cable_says_what_to_do() {
    let (mut h, _orders) = window(Theme::Dark, NORMAL, None);
    for (cable, words, name) in [
        (
            Cable::NoService,
            "Apple's USB service is missing",
            "missing",
        ),
        (
            Cable::Unplugged,
            "Plug the iPhone in with the cable",
            "unplugged",
        ),
        (Cable::Trust, "Tap \"Trust\" on the iPhone", "trust"),
        (Cable::Locked, "Unlock the iPhone", "locked"),
        (
            Cable::Denied,
            "The iPhone did not give permission",
            "denied",
        ),
        (
            Cable::Failed("no".into()),
            "Could not connect to the iPhone",
            "failed",
        ),
    ] {
        h.state_mut().link.status().cable = cable;
        h.run();
        h.get_by_label(words);
        h.get_by_label("Choose file");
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
    h.get_by_label("Reading your iPhone…");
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
    h.get_by_label("What is in the grey block?");
    h.get_by_label("Get the full report").click();
    h.run();
    h.get_by_label("How to make the full report");
    shot(&mut h, "steps-light");
    h.get_by_label("Got it").click();
    h.run();
    assert!(h.query_by_label("Got it").is_none());

    let found = Found {
        path: "/FilesystemMeta-x.tgz".into(),
        size: 18_740_562,
        date: chrono::DateTime::from_timestamp_nanos(1_798_600_000_000_000_000).into(),
    };
    h.state_mut().link.status().reports = Some(vec![found]);
    h.run();
    h.get_by_label("Full report").click();
    h.run();
    h.get_by_label("Choose a file…");
    shot(&mut h, "menu-light");
    h.key_press(Key::Escape);
    h.run();
    h.get_by_label("Open the full report").click();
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
