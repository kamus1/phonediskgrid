# PhoneDiskGrid

See what fills your phone, as a grid of coloured squares. Works with iPhone. The data does not leave your computer, and nothing is deleted or changed, unless you ask it to delete something: then it asks you first.

## Use

Open the program and plug the iPhone in. If the iPhone asks, tap "Trust". It scans by itself.

| System | File | The first time | What else it needs |
|---|---|---|---|
| Windows | `PhoneDiskGrid-windows.exe` | If Windows warns that it does not know the program: "More info", "Run anyway" | "Apple Devices" from the Microsoft Store, or iTunes |
| Mac | `PhoneDiskGrid-mac.zip`: unpack it and open the app | If macOS blocks it: System Settings › Privacy & Security › "Open Anyway" | Nothing |
| Linux | `PhoneDiskGrid-linux.tar.gz`: unpack it and open the program | | `usbmuxd` (Arch: `sudo pacman -S usbmuxd`) |

The warnings of the first time are because the program is not signed, which has to be paid for.

So far it has only been tried on Linux, with an iPhone 13 (iOS 27.2.1).

## What it shows

- **Scan over the cable:** photos and videos one by one, and the size of each app and of its data. System Data is a single block, because iOS does not show more than that.
- **Full report:** every file in Apple's "Disk Space Diagnostics" report, with those in System Data. The program explains how to make one, and opens it from the iPhone or from a file. On Windows and Mac it can also be dropped on the window.

Next to the grid there is a list, with folders that open in place and columns to sort by size, share, files or date.

Click a file, or go into a block, to see its path on the iPhone, copy it, and read where on the iPhone it can be deleted. Of a photo or a video it also shows its picture, while the iPhone is plugged in. The right button of the mouse has more options, like deleting an app or, on Windows and Linux, a photo or a video.

## Work on it

It is written in Rust, and [egui](https://github.com/emilk/egui) draws the window.

    cargo run --release
    cargo test

With an iPhone plugged in, `cargo test -- --ignored --nocapture real_iphone` scans it and prints what it finds. `real_pictures`, instead, brings the picture of each photo and video. With `SHOTS=<folder>`, `cargo test` also saves pictures of the window.

The `Build` action makes the files for the three systems: by hand from GitHub, or with a tag like `v0.1.0`, which also publishes them.

The font is [Inter](https://rsms.me/inter/), under the licence in `assets/Inter-LICENSE.txt`.
