# iPhone storage

Shows what takes up the storage of an iPhone as coloured squares. It only reads: nothing is deleted or changed, and the data does not leave your computer.

## Use

**With the cable (Linux, Windows and Mac):** install [uv](https://docs.astral.sh/uv/getting-started/installation/) and, in this folder, run:

    uv run iphone_treesize.py

It opens in the browser. Plug the iPhone in, unlock it and tap "Trust". To close the program: Ctrl+C.

| System | What else it needs |
|---|---|
| Linux | `usbmuxd` (Arch: `sudo pacman -S usbmuxd`) |
| Windows | "Apple Devices" from the Microsoft Store, or iTunes |
| Mac | Nothing |

So far it has only been tried on Linux.

**Without installing anything:** open `web/index.html` and drop Apple's report on it. The steps to make one are on that page.

## What each mode shows

- **Scan over the cable:** photos and videos one by one, and the size of each app and of its data. System Data is a single block, because iOS does not show more than that.
- **Full report:** every file in Apple's "Disk Space Diagnostics" report, with those in System Data.

## Tests

    node --test tests/core.test.mjs
    uv run --with pytest --with "pymobiledevice3>=11.84,<12" pytest -q tests

`tests/fake_iphone.py` runs the program with a simulated iPhone.
