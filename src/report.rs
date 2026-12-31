//! Reads Apple's "Disk Space Diagnostics" report: a compressed .tar with one list of files per volume.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Cursor, Read},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{
    colors::Colors,
    sort::{Details, Sorter},
    tree::{Phone, Source},
};

const DAMAGED: &str = "The file is cut short or damaged: copy it again.";

#[derive(Default)]
struct Totals {
    listings: u32,
    rows: u64,
    used: u64,
    total: u64,
    free: u64,
    biggest: u64,
    /// Names of what was not a list, to say what was found instead.
    ignored: Vec<String>,
}

/// Counts what has been read, for the progress bar.
pub struct Counted<'a, R> {
    pub from: R,
    pub count: &'a AtomicU64,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.from.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

pub struct Reader {
    sorter: Sorter,
    totals: Totals,
}

impl Reader {
    /// `known` has the name of the app of each folder, when the cable gave it.
    pub fn new(known: HashMap<String, String>, colors: Colors) -> Self {
        let mut sorter = Sorter::default();
        sorter.known = known;
        sorter.colors = colors;
        Self {
            sorter,
            totals: Totals::default(),
        }
    }

    /// Reads a file, whatever it is: the report as it comes, unpacked, or just one of its lists.
    pub fn read(&mut self, name: &str, from: &mut dyn Read) -> Result<(), String> {
        let mut head = vec![];
        let start = (&mut *from).take(512).read_to_end(&mut head);
        start.map_err(|_| DAMAGED)?;
        let is_tar = head.get(257..262) == Some(b"ustar");
        let kind = [head.first(), head.get(1)].map(|b| b.copied().unwrap_or(0));
        let mut all = Cursor::new(head).chain(from);
        if kind == [0x1f, 0x8b] {
            let name = name.strip_suffix(".gz").unwrap_or(name);
            let mut inside = flate2::read::MultiGzDecoder::new(all);
            return self.read(name, &mut inside);
        }
        if kind == *b"PK" {
            return Err("It is a .zip: unpack it and open the file inside.".into());
        }
        if is_tar {
            let mut tar = tar::Archive::new(all);
            for file in tar.entries().map_err(|_| DAMAGED)? {
                let mut file = file.map_err(|_| DAMAGED)?;
                if file.header().entry_type().is_file() && file.size() > 0 {
                    let name = String::from_utf8_lossy(&file.path_bytes()).into_owned();
                    self.read(&name, &mut file)?;
                }
            }
            return Ok(());
        }
        if name.to_ascii_lowercase().ends_with(".fslisting") {
            return self.listing(&mut all);
        }
        self.totals.ignored.push(name.to_owned());
        Ok(())
    }

    fn listing(&mut self, from: &mut dyn Read) -> Result<(), String> {
        self.totals.listings += 1;
        let mut from = BufReader::with_capacity(1 << 18, from);
        let (mut total, mut used, mut free) = (0, 0, 0);
        let (mut exact_column, mut inode_column) = (None, None);
        let (mut modified_column, mut created_column) = (None, None);
        let now = chrono::Utc::now().timestamp() as u64;
        let mut columns = None;
        let mut inodes = hashbrown::HashSet::new();
        let mut line = vec![];
        loop {
            line.clear();
            if from.read_until(b'\n', &mut line).map_err(|_| DAMAGED)? == 0 {
                break;
            }
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if matches!(line.first(), None | Some(b'<' | b'-')) {
                continue;
            }
            if columns.is_none() {
                let cells: Vec<_> = line.split(|&b| b == b'\t').collect();
                let title = cells[0].to_ascii_lowercase();
                let value = || cells.get(1).and_then(|c| number(c)).unwrap_or(0);
                match title.as_slice() {
                    b"total:" => total = value(),
                    b"used:" => used = value(),
                    b"free:" => free = value(),
                    _ => {
                        let named = |n: &[u8]| cells.iter().position(|c| *c == n);
                        if named(b"Path").is_some() {
                            exact_column = named(b"File-Size");
                            inode_column = named(b"Inode-ID");
                            modified_column = named(b"mtime");
                            created_column = named(b"btime");
                            continue;
                        }
                        // The path is column 9 in iOS 18 and 13 in iOS 27.
                        let path = cells.iter().position(|c| c.first() == Some(&b'/'));
                        let size = cells.iter().position(|c| number(c).is_some());
                        columns = size.zip(path).filter(|(size, path)| size < path);
                    }
                }
            }
            let Some((size_column, path_column)) = columns else {
                continue;
            };
            let (mut size, mut exact, mut inode, mut path) = (None, None, None, None);
            let (mut modified, mut created) = (0, 0);
            for (i, cell) in line.split(|&b| b == b'\t').enumerate() {
                if i == path_column {
                    path = Some(cell);
                    break;
                } else if i == size_column {
                    size = number(cell);
                } else if Some(i) == exact_column {
                    exact = number(cell);
                } else if Some(i) == inode_column {
                    inode = number(cell);
                } else if Some(i) == modified_column {
                    modified = number(cell).unwrap_or(0);
                } else if Some(i) == created_column {
                    created = number(cell).unwrap_or(0);
                }
            }
            let (Some(size), Some(path)) = (size, path) else {
                continue;
            };
            if path.first() != Some(&b'/') {
                continue;
            }
            self.totals.rows += 1;
            // The same file can be listed under several names.
            if size == 0 || inode.is_some_and(|i| !inodes.insert(i)) {
                continue;
            }
            let path = String::from_utf8_lossy(path);
            let modified = when(modified, created, now);
            self.sorter
                .file(&path, size, exact.unwrap_or(size), modified);
        }
        let t = &mut self.totals;
        t.used += used;
        if used > t.biggest {
            // The volumes share one disk: the totals are the ones of the main volume.
            (t.biggest, t.total, t.free) = (used, total, free);
        }
        Ok(())
    }

    pub fn finish(self, mut about: Details) -> Result<Phone, String> {
        let t = self.totals;
        if t.listings == 0 {
            let mut text =
                "There is no report from Apple here. Its file name starts with \"FilesystemMeta\"."
                    .to_owned();
            if !t.ignored.is_empty() {
                let some: Vec<_> = t.ignored.iter().take(3).map(String::as_str).collect();
                text += &format!(" This is: {}", some.join(", "));
            }
            return Err(text);
        }
        if t.rows == 0 {
            return Err(
                "The report has no files in a format that this program understands.".into(),
            );
        }
        let mut used = t.used;
        if t.total > 0 {
            if about.total == 0 {
                about.total = t.total;
            }
            about.free = t.free;
            used = about.total.saturating_sub(t.free);
        }
        Ok(self.sorter.finish(about, used, "No detail", Source::Report))
    }
}

/// When a file was modified. For some caches iOS writes when they expire, which is in the future.
pub fn when(modified: u64, created: u64, now: u64) -> u32 {
    let real = if modified > now { created } else { modified };
    u32::try_from(real).unwrap_or(0)
}

/// Opens a report from the disk: a file, or the folder that comes out of unpacking it.
pub fn open(path: &Path, count: &AtomicU64) -> Result<Phone, String> {
    let mut reader = Reader::new(HashMap::new(), Colors::new());
    let mut pending = vec![path.to_owned()];
    while let Some(path) = pending.pop() {
        let failed = |e: std::io::Error| format!("{} could not be read: {e}", path.display());
        if path.is_dir() {
            for file in path.read_dir().map_err(failed)? {
                pending.push(file.map_err(failed)?.path());
            }
            continue;
        }
        let from = std::fs::File::open(&path).map_err(failed)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        reader.read(&name, &mut Counted { from, count })?;
    }
    reader.finish(Details::default())
}

fn number(cell: &[u8]) -> Option<u64> {
    std::str::from_utf8(cell).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::tree::{Notice, find};

    const MB: u64 = 1_000_000;
    const G: u64 = 1000 * MB;
    const U1: &str = "AAAAAAAA-1111-2222-3333-444444444444";
    const U2: &str = "BBBBBBBB-1111-2222-3333-444444444444";
    const U3: &str = "CCCCCCCC-1111-2222-3333-444444444444";

    fn files() -> Vec<(String, u64)> {
        let var = |p: &str| format!("/private/var/{p}");
        let data = "mobile/Containers/Data/Application";
        let group = "mobile/Containers/Shared/AppGroup";
        vec![
            (var("mobile/Media/DCIM/100APPLE/IMG_1.HEIC"), 3 * MB),
            (var("mobile/Media/DCIM/100APPLE/IMG_1.MOV"), 2 * MB),
            (var("mobile/Media/DCIM/100APPLE/IMG_2.MOV"), 900 * MB),
            (
                var(&format!(
                    "containers/Bundle/Application/{U1}/WhatsApp.app/WhatsApp"
                )),
                200 * MB,
            ),
            (
                var(&format!(
                    "{data}/{U2}/Library/SplashBoard/Snapshots/sceneID:net.whatsapp.WhatsApp-default/a.ktx"
                )),
                MB,
            ),
            (
                var(&format!(
                    "{group}/{U3}/Library/Preferences/group.net.whatsapp.WhatsApp.shared.plist"
                )),
                100,
            ),
            (var(&format!("{group}/{U3}/Message/Media/v.mp4")), 500 * MB),
            (
                var(
                    "mobile/Library/Caches/com.apple.cache_delete/com.apple.X.discardedCaches/77/com.google.photos.mdd.downloads/f",
                ),
                700 * MB,
            ),
            ("/System/Library/some".into(), 50 * MB),
        ]
    }

    fn sum() -> u64 {
        files().iter().map(|f| f.1).sum()
    }

    /// A list with the path in that column, counted from 1.
    fn listing(column: usize) -> Vec<u8> {
        let mut t = format!(
            "Volume:\t/private/var/mobile\nUsed:\t{}\nsize\tother\n",
            sum() + G
        );
        for (path, size) in files() {
            t += &format!("{size}\t{}{path}\textra\n", "0\t".repeat(column - 2));
        }
        t.into_bytes()
    }

    fn pack(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(vec![]);
        for (name, data) in files {
            let mut h = tar::Header::new_ustar();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            tar.append_data(&mut h, name, data.as_slice()).unwrap();
        }
        tar.into_inner().unwrap()
    }

    fn zip(data: &[u8]) -> Vec<u8> {
        let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(data).unwrap();
        z.finish().unwrap()
    }

    fn read(name: &str, data: &[u8]) -> Result<Phone, String> {
        let mut r = Reader::new(HashMap::new(), Colors::new());
        r.read(name, &mut &data[..])?;
        r.finish(Details::default())
    }

    fn size(p: &Phone, path: &[&str]) -> u64 {
        find(&p.tree, path)
            .unwrap_or_else(|| panic!("no {path:?}"))
            .size
    }

    #[test]
    fn reads_the_report_with_the_path_in_any_column() {
        for column in [9, 13] {
            let tar = pack(&[
                ("x/README.txt", b"hello".to_vec()),
                ("x/private_var_mobile-1.fslisting", listing(column)),
            ]);
            let r = read("FilesystemMeta.tar.gz", &zip(&tar)).unwrap();
            assert_eq!(size(&r, &["Photos and videos", "Videos"]), 900 * MB);
            assert_eq!(
                size(&r, &["Photos and videos", "Live Photos (video part)"]),
                2 * MB
            );
            // The app, its data and its group end up together.
            assert_eq!(size(&r, &["Apps", "WhatsApp"]), 701 * MB + 100);
            assert_eq!(size(&r, &["No detail"]), G);
            assert_eq!(r.used, sum() + G);
            let from = "com.google.photos.mdd.downloads".to_owned();
            assert_eq!(
                r.notices,
                [Notice::Stuck {
                    size: 700 * MB,
                    from
                }]
            );
        }
    }

    #[test]
    fn a_loose_list_and_one_compressed_on_its_own() {
        for r in [
            read("a.fslisting", &listing(9)),
            read("a.fslisting.gz", &zip(&listing(13))),
        ] {
            assert_eq!(r.unwrap().used, sum() + G);
        }
    }

    #[test]
    fn names_from_the_cable_win_over_the_guess() {
        let known = [U1, U2, U3].map(|u| (u.to_owned(), "WhatsApp Msg".to_owned()));
        let mut r = Reader::new(known.into(), Colors::new());
        r.read("a.fslisting", &mut &listing(9)[..]).unwrap();
        let r = r.finish(Details::default()).unwrap();
        assert_eq!(size(&r, &["Apps", "WhatsApp Msg"]), 701 * MB + 100);
    }

    #[test]
    fn a_date_in_the_future_gives_way_to_the_one_of_creation() {
        const DAY: u64 = 86_400;
        let now = 1_798_700_000;
        assert_eq!(when(now - DAY, now - 9 * DAY, now), (now - DAY) as u32);
        assert_eq!(when(now + 7 * DAY, now, now), now as u32);
        assert_eq!(when(0, 0, now), 0);

        let later = chrono::Utc::now().timestamp() as u64 + 6 * DAY;
        let rows = [
            ("Library/a.db", 1_700_000_000, 1_600_000_000),
            ("Library/cache/b.db", later, 1_750_000_000),
            ("Documents/c.db", 1_650_000_000, 1_650_000_000),
            ("Documents/small", 1_660_000_000, 1_660_000_000),
        ];
        let mut t = "Size-On-Disk\tFile-Size\tatime\tmtime\tbtime\tInode-ID\tPath\n".to_owned();
        for (i, (path, modified, created)) in rows.into_iter().enumerate() {
            let size = if path.ends_with("small") { 9 } else { G };
            t += &format!(
                "{size}\t{size}\t1\t{modified}\t{created}\t{i}\t/private/var/mobile/{path}\n"
            );
        }
        let r = read("a.fslisting", t.as_bytes()).unwrap();
        let date = |path: &[&str]| find(&r.tree, path).unwrap().modified;
        let all = "System Data";
        assert_eq!(date(&[all, "mobile", "Library", "a.db"]), 1_700_000_000);
        assert_eq!(date(&[all, "mobile", "Library", "cache"]), 1_750_000_000);
        assert_eq!(date(&[all, "mobile", "Library"]), 1_750_000_000);
        assert_eq!(date(&[all, "mobile", "Documents"]), 1_660_000_000);
        assert_eq!(date(&[]), 1_750_000_000);
    }

    #[test]
    fn tells_when_the_file_is_not_valid() {
        let fails = |name: &str, data: &[u8], with: &str| {
            let e = read(name, data).err().expect("it should fail");
            assert!(e.contains(with), "{e}");
        };
        fails("photo.jpg", &[5; 900], "FilesystemMeta");
        fails("empty.fslisting", b"", "no files");
        fails(
            "a.zip",
            &[b"PK\x03\x04".to_vec(), vec![b'x'; 600]].concat(),
            "zip",
        );
        let tar = pack(&[("a.fslisting", listing(9))]);
        fails("a.tar", &tar[..900], "cut short");
        let gz = zip(&tar);
        fails("a.tgz", &gz[..gz.len() - 40], "cut short");
    }

    #[test]
    fn a_real_ios_27_layout_counts_links_and_copies_once() {
        let volume = |used: u64, rows: &[(&str, u64, u64, u64)]| {
            let mut t = format!(
                "Version:\t1023.40.3\nHashed:\tNO\nTotal:\t{}\nUsed:\t{used}\nFree:\t{}\n-----\nSize-On-Disk\tFile-Size\tCompression\tFS-Purgeable-Flags\tatime\tmtime\tbtime\tMode\tUID\tGID\tInode-ID\tFile-Flags\tPath\n-----\n<BEGIN>\n",
                100 * G,
                60 * G
            );
            for (path, disk, exact, inode) in rows {
                t += &format!(
                    "{disk}\t{exact}\t-\t0\t1\t1\t1\t33188\t501\t501\t{inode}\t0\t{path}\n"
                );
            }
            (t + "<END>\n").into_bytes()
        };
        let media = |p: &str| format!("/private/var/mobile/Media/{p}");
        let user = volume(
            30 * G,
            &[
                (
                    &media("PhotoData/CPL/storage/filecache/a.mov"),
                    8 * G,
                    7_999_999_999,
                    11,
                ),
                (&media("DCIM/100APPLE/A.MOV"), 8 * G, 7_999_999_999, 12),
                (&media("DCIM/100APPLE/CLOUD.HEIC"), 0, 4999, 13),
                (
                    &media("PhotoData/CPL/storage/filecache/b.heic"),
                    2 * G,
                    4999,
                    14,
                ),
                ("/private/var/mobile/Library/x", 15 * G, 1, 15),
                ("/private/var/mobile/Library/y", 15 * G, 1, 15),
            ],
        );
        let system = volume(
            9 * G,
            &[
                ("/usr/a", 5 * G, 1, 1_152_921_500_312_421_634),
                ("/usr/b", 4 * G, 1, 1_152_921_500_312_421_635),
            ],
        );
        let tar = pack(&[("x/mobile.fslisting", user), ("x/sys.fslisting", system)]);
        let r = read("r.tgz", &zip(&tar)).unwrap();
        // The copy of a photo that is only in iCloud does take space.
        assert_eq!(size(&r, &["Photos and videos"]), 10 * G);
        assert_eq!((r.used, r.total), (40 * G, 100 * G));
        assert_eq!(size(&r, &["No detail"]), 6 * G);
        assert_eq!(r.notices, [Notice::Copies { size: 8 * G }]);
    }
}
