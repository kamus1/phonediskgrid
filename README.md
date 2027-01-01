# PhoneDiskGrid

See what fills your phone, as a grid of coloured squares. Works with iPhone and, on Windows and Linux, with Android. The data does not leave your computer, and nothing is deleted or changed, unless you ask it to delete something: then it asks you first.

## Use

Open the program and plug the phone in. It scans by itself.

- **iPhone:** if it asks, tap "Trust".
- **Android:** unlock it, tap the notification about USB and choose "File transfer". It does not need developer options.

| System | File | The first time | What else it needs for an iPhone |
|---|---|---|---|
| Windows | `PhoneDiskGrid-windows.exe` | If Windows warns that it does not know the program: "More info", "Run anyway" | "Apple Devices" from the Microsoft Store, or iTunes |
| Mac | `PhoneDiskGrid-mac.zip`: unpack it and open the app | If macOS blocks it: System Settings › Privacy & Security › "Open Anyway" | Nothing |
| Linux | `PhoneDiskGrid-linux.tar.gz`: unpack it and open the program. For Ubuntu 22.04, Debian 12 and newer | | `usbmuxd` (Arch: `sudo pacman -S usbmuxd`) |

The warnings of the first time are because the program is not signed, which has to be paid for.

So far it has been tried on Linux and on Windows 11 (in a virtual machine), with an iPhone 13 (iOS 27.2.1) and a Xiaomi. It has not been tried on a Mac.

## What it shows

- **Scan over the cable:** photos and videos one by one, and the size of each app and of its data. System Data is a single block, because iOS does not show more than that.
- **Android:** every file of the shared storage and of the memory card, with the ones of each app together. The apps, their private data and the system are a single block, because Android does not show them to a computer.
- **Full report:** every file in Apple's "Disk Space Diagnostics" report, with those in System Data. The program explains how to make one, and opens it from the iPhone or from a file. On Windows and Mac it can also be dropped on the window.

Next to the grid there is a list, with folders that open in place and columns to sort by size, share, files or date.

Click a file, or go into a block, to see its path on the phone, copy it, and read where on the phone it can be deleted. Of a photo or a video it also shows its picture, while the phone is plugged in, and with a click on it the gallery opens: there they are seen big, one at a time, and the videos are played. The right button of the mouse has more options, like deleting an app of an iPhone or, on Windows and Linux, a photo or a video of an iPhone, or any file of an Android.

The window and the page are in English and in Spanish. They start in the language of the system, and it can be changed in the menu of the three lines.

## Work on it

It is written in Rust, and [egui](https://github.com/emilk/egui) draws the window.

    sh film/ffmpeg.sh x86_64-unknown-linux-gnu
    cargo run --release
    cargo test

With an iPhone plugged in, `cargo test -- --ignored --nocapture real_iphone` scans it and prints what it finds. `real_pictures`, instead, brings the picture of each photo and video, `real_gallery` opens them whole and `real_player` plays the heaviest videos (with `REAL=iphone` or `REAL=android`), and `real_android` reads an Android phone in the two ways that it knows and prints how long each one takes. With `SHOTS=<folder>`, `cargo test` also saves pictures of the window.

The texts are in English in the code, and `src/words.rs` has the Spanish of each one: a test fails if one is missing.

The `Build` action makes the files for the three systems: by hand from GitHub, or with a tag like `v0.1.0`, which also publishes them.

The page to download it is the folder `site`: open `site/index.html` to see it. `sh site/pictures.sh` makes its pictures again, and the `Page` action, by hand, publishes it.

The code is under the [MIT licence](LICENSE).

The photos and the videos are understood by [FFmpeg](https://ffmpeg.org/), under the LGPL 2.1: `film/ffmpeg.sh` has its version and how it is built.

The font of the program is [Inter](https://rsms.me/inter/), under the licence in `assets/Inter-LICENSE.txt`. The one of the page is [Rubik](https://github.com/googlefonts/rubik), under the one in `site/rubik-license.txt`.
