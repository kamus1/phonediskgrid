//! A folder or a file while the tree is being built, and where it really is on the iPhone.

use hashbrown::{HashMap, hash_map::Entry};

/// Smaller files are added up together, to avoid keeping millions of them.
const SMALL: u64 = 65536;

/// Where a file is on the iPhone, next to the names it is shown under.
#[derive(Clone, Copy, Default)]
pub struct Real<'a> {
    pub path: &'a str,
    /// How many of the first names are only ours, and stand for no folder.
    pub ours: usize,
    /// The folder that the next name stands for. From there on, the names are the ones in `path`.
    pub at: &'a str,
}

/// What a file adds to the folders it is in.
#[derive(Clone, Copy, Default)]
pub struct File {
    pub size: u64,
    pub modified: u32,
}

#[derive(Default)]
pub struct Branch {
    pub size: u64,
    pub files: u32,
    /// When it was last modified, or the newest thing inside, in seconds. 0 if it is not known.
    pub modified: u32,
    pub small: u64,
    pub small_files: u32,
    pub small_modified: u32,
    pub kids: HashMap<String, Branch>,
    /// Its real path. Empty when it is the one above plus its name, or when it has none.
    /// With more than one, each of the kids has its own.
    pub at: Vec<String>,
}

impl Branch {
    pub fn add(&mut self, parts: &[&str], file: File, real: Real) {
        self.put(parts, file, real, 0, false);
    }

    /// `known` is if the path of this one is the one of the file that is being added.
    fn put(&mut self, parts: &[&str], file: File, real: Real, depth: usize, known: bool) {
        self.size += file.size;
        self.files += 1;
        self.modified = self.modified.max(file.modified);
        let [first, rest @ ..] = parts else {
            return;
        };
        if rest.is_empty() && file.size < SMALL {
            self.small += file.size;
            self.small_files += 1;
            self.small_modified = self.small_modified.max(file.modified);
            return;
        }
        let kid = self.kids.entry_ref(*first).or_default();
        let here = match depth.checked_sub(real.ours) {
            None => "",
            Some(0) => real.at,
            Some(_) => up_to(real.path, first),
        };
        let known = !here.is_empty() && kid.stand(here, known);
        kid.put(rest, file, real, depth + 1, known);
    }

    /// Says that this one is `here`. False if it is in other places too.
    fn stand(&mut self, here: &str, follows: bool) -> bool {
        if self.at.is_empty() {
            if !follows {
                self.at.push(here.into());
            }
            return true;
        }
        if self.at == [here] {
            return true;
        }
        self.settle();
        if !self.at.iter().any(|a| a == here) {
            self.at.push(here.into());
        }
        false
    }

    /// Before this one gets a second path, the kids write down their own.
    fn settle(&mut self) {
        if let [at] = &self.at[..] {
            for (name, kid) in &mut self.kids {
                if kid.at.is_empty() {
                    kid.at.push(format!("{at}/{name}"));
                }
            }
        }
    }

    fn places(&self) -> Vec<String> {
        if self.at.is_empty() {
            self.kids.values().flat_map(|k| k.at.clone()).collect()
        } else {
            self.at.clone()
        }
    }

    /// Puts `kid` inside, together with the one that has the same name.
    pub fn insert(&mut self, name: String, kid: Self) {
        match self.kids.entry(name) {
            Entry::Vacant(e) => {
                e.insert(kid);
            }
            Entry::Occupied(mut e) => e.get_mut().merge(kid),
        }
    }

    fn merge(&mut self, mut other: Self) {
        if self.at != other.at {
            let mut all = self.places();
            for place in other.places() {
                if !all.contains(&place) {
                    all.push(place);
                }
            }
            self.settle();
            other.settle();
            self.at = all;
        }
        self.size += other.size;
        self.files += other.files;
        self.modified = self.modified.max(other.modified);
        self.small += other.small;
        self.small_files += other.small_files;
        self.small_modified = self.small_modified.max(other.small_modified);
        for (name, kid) in other.kids {
            self.insert(name, kid);
        }
    }
}

/// The start of `path` until the end of `part`, which has to be a piece of it.
pub fn up_to<'a>(path: &'a str, part: &str) -> &'a str {
    let start = (part.as_ptr() as usize).checked_sub(path.as_ptr() as usize);
    let end = start.and_then(|s| s.checked_add(part.len()));
    end.and_then(|end| path.get(..end)).unwrap_or("")
}
