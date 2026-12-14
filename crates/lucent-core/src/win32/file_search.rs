//! Files and folders in the search (« holiday » finds `Holiday 2025.mp4`): a name index of the user's own folders
//! (Desktop, Documents, Downloads, Pictures, Videos, Music, their OneDrive copies), built on a background thread at
//! the first search and rebuilt when older than 10 minutes. Names only: no file is opened or read.
//
// shortcut: a walk of the profile folders, not the Windows Search index (no other drives, no file contents);
// switch to `Search.CollatorDSO` over OLE DB if people ask for whole-disk or content search.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::app_search::fold;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileHit {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

// One contiguous text buffer. Siblings share the directory, and already folded
// names need only one copy. Only the displayed hits get owned Windows paths.
struct Entry {
    parent: Range<usize>,
    name: Range<usize>,
    folded: Range<usize>,
    is_dir: bool,
}

#[derive(Default)]
struct Catalog {
    text: String,
    entries: Vec<Entry>,
}

impl Catalog {
    fn append(&mut self, text: &str) -> Range<usize> {
        let start = self.text.len();
        self.text.push_str(text);
        start..self.text.len()
    }

    fn add(&mut self, parent: Range<usize>, name: &str, is_dir: bool) {
        let normalized = fold(name);
        let original = self.append(name);
        let folded = if normalized == name { original.clone() } else { self.append(&normalized) };
        self.entries.push(Entry { parent, name: original, folded, is_dir });
    }

    fn hit(&self, index: usize) -> FileHit {
        let e = &self.entries[index];
        let name = &self.text[e.name.clone()];
        let path = Path::new(&self.text[e.parent.clone()]).join(name);
        FileHit { name: name.into(), path: path.to_string_lossy().into_owned(), is_dir: e.is_dir }
    }

    fn bytes(&self) -> usize {
        self.text.capacity() + self.entries.capacity() * size_of::<Entry>()
    }
}

#[derive(Default)]
struct Index {
    built: Option<Instant>,
    last_query: Option<Instant>,
    building: bool,
    catalog: Catalog,
}

static INDEX: std::sync::LazyLock<Mutex<Index>> = std::sync::LazyLock::new(Default::default);

const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 8;
const FRESH: Duration = Duration::from_secs(600);

impl Index {
    fn take_idle(&mut self, now: Instant, gaming: bool) -> Option<Catalog> {
        let ttl = if gaming { Duration::from_secs(30) } else { FRESH };
        // A slow first scan must leave time for the waiting query to run.
        let since = self.last_query?.max(self.built?);
        if self.building || now.saturating_duration_since(since) < ttl {
            return None;
        }
        self.built = None;
        self.last_query = None;
        Some(std::mem::take(&mut self.catalog))
    }
}

/// Never wait on a search from the UI tick. Drop both allocations outside the lock.
pub fn release_idle(now: Instant, gaming: bool) {
    let retired = INDEX.try_lock().ok().and_then(|mut i| i.take_idle(now, gaming));
    drop(retired);
}

pub fn memory_usage() -> Option<(usize, usize)> {
    INDEX.try_lock().ok().map(|i| (i.catalog.entries.len(), i.catalog.bytes()))
}

pub fn building() -> bool {
    INDEX.lock().is_ok_and(|i| i.building)
}

fn roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else { return Vec::new() };
    let mut out = Vec::new();
    for base in [home.clone(), home.join("OneDrive")] {
        for d in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "Bureau", "Images", "Vidéos", "Musique"] {
            let p = base.join(d);
            if p.is_dir() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// Folders never worth listing: dependencies, build output, VCS and caches.
fn skipped(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "__pycache__" | "venv" | ".venv" | "dist" | "build" | "obj" | "bin" | "$RECYCLE.BIN")
}

fn walk(dir: &Path, depth: usize, out: &mut Catalog) {
    if depth > MAX_DEPTH || out.entries.len() >= MAX_ENTRIES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut parent = None;
    for e in rd.flatten() {
        if out.entries.len() >= MAX_ENTRIES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        // Junctions / symlinks are not followed (loops, other drives).
        if ft.is_symlink() {
            continue;
        }
        let is_dir = ft.is_dir();
        if is_dir && skipped(&name) {
            continue;
        }
        let prefix = parent.get_or_insert_with(|| out.append(&dir.to_string_lossy()));
        out.add(prefix.clone(), &name, is_dir);
        if is_dir {
            walk(&e.path(), depth + 1, out);
        }
    }
}

fn build() {
    let mut catalog = Catalog::default();
    for r in roots() {
        walk(&r, 0, &mut catalog);
    }
    catalog.text.shrink_to_fit();
    catalog.entries.shrink_to_fit();
    if let Ok(mut i) = INDEX.lock() {
        std::mem::swap(&mut i.catalog, &mut catalog);
        i.built = Some(Instant::now());
        i.building = false;
    }
}

/// Rank: whole name, then name start, then a word start, then anywhere; shorter names first within a rank.
fn rank(name: &str, q: &str) -> Option<(u8, usize)> {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let r = if stem == q || name == q {
        0
    } else if name.starts_with(q) {
        1
    } else if name.match_indices(q).any(|(i, _)| i > 0 && !name.as_bytes()[i - 1].is_ascii_alphanumeric()) {
        2
    } else if name.contains(q) {
        3
    } else {
        return None;
    };
    Some((r, name.len()))
}

fn best(catalog: &Catalog, q: &str, limit: usize) -> Vec<FileHit> {
    if limit == 0 {
        return Vec::new();
    }
    // Bound temporary storage even for extensions matching every file. The
    // entry number preserves traversal order for equal ranks.
    let mut top = std::collections::BinaryHeap::new();
    for (index, e) in catalog.entries.iter().enumerate() {
        let Some(score) = rank(&catalog.text[e.folded.clone()], q) else { continue };
        let candidate = (score, index);
        if top.len() < limit {
            top.push(candidate);
        } else if let Some(mut worst) = top.peek_mut() {
            if candidate < *worst {
                *worst = candidate;
            }
        }
    }
    top.into_sorted_vec().into_iter().map(|(_, index)| catalog.hit(index)).collect()
}

/// Return immediately while a cold index builds. The flag is sampled with
/// the results so the caller cannot miss a build completing just afterwards.
pub fn search_with_status(query: &str, limit: usize) -> (Vec<FileHit>, bool) {
    let q = fold(query.trim());
    if limit == 0 || q.chars().count() < 3 {
        return (Vec::new(), false);
    }
    let Ok(mut i) = INDEX.lock() else { return (Vec::new(), false) };
    i.last_query = Some(Instant::now());
    if !i.building && i.built.is_none_or(|t| t.elapsed() > FRESH) {
        i.building = std::thread::Builder::new().name("lucent-files".into()).spawn(build).is_ok();
    }
    (best(&i.catalog, &q, limit), i.building)
}

pub fn search(query: &str, limit: usize) -> Vec<FileHit> {
    search_with_status(query, limit).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_cleanup_drops_storage_and_respects_recent_queries_and_builds() {
        let now = Instant::now();
        let mut i = Index { built: Some(now), last_query: Some(now), ..Index::default() };
        let parent = i.catalog.append(r"C:\Test");
        i.catalog.add(parent, "notes.txt", false);
        assert!(i.take_idle(now + Duration::from_secs(31), false).is_none());
        assert!(i.take_idle(now + Duration::from_secs(29), true).is_none());
        i.building = true;
        assert!(i.take_idle(now + FRESH, true).is_none());
        i.building = false;
        i.last_query = Some(now + Duration::from_secs(10));
        assert!(i.take_idle(now + FRESH, false).is_none());
        assert!(i.take_idle(now + Duration::from_secs(40), true).unwrap().bytes() > 0);
        assert_eq!(i.catalog.bytes(), 0);
        assert!(i.built.is_none() && i.last_query.is_none());
        i.last_query = Some(now);
        i.built = Some(now + FRESH);
        assert!(i.take_idle(now + FRESH, false).is_none());
        assert!(i.take_idle(now + FRESH * 2, false).is_some());
    }

    #[test]
    fn bounded_hits_preserve_accents_paths_and_ties() {
        let mut c = Catalog::default();
        for dir in [r"C:\Fotos", r"D:\Fotos"] {
            let parent = c.append(dir);
            c.add(parent.clone(), "old été.txt", false);
            c.add(parent, "Été", true);
        }
        assert!(best(&c, "ete", 0).is_empty());
        let hits = best(&c, "ete", 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].path, r"C:\Fotos\Été");
        assert_eq!(hits[1].path, r"D:\Fotos\Été");
        assert!(hits[0].is_dir);
    }

    #[test]
    fn whole_names_and_starts_rank_first() {
        let mut entries = Catalog::default();
        let parent = entries.append(r"C:\");
        for name in ["old holiday notes.txt", "Holiday 2025.mp4", "holiday.png", "myholidays.zip", "work.docx"] {
            entries.add(parent.clone(), name, false);
        }
        let names: Vec<String> = best(&entries, "holiday", 10).into_iter().map(|h| h.name).collect();
        assert_eq!(names, ["holiday.png", "Holiday 2025.mp4", "old holiday notes.txt", "myholidays.zip"]);
        assert!(skipped("node_modules") && skipped(".git") && !skipped("Photos"));
    }
}

#[cfg(test)]
mod live {
    /// `cargo test -p lucent-core --lib live_files -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_files() {
        let t = std::time::Instant::now();
        let _ = super::search("ssstik", 5);
        while super::INDEX.lock().unwrap().built.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!("built in {:?}, {} entries", t.elapsed(), super::INDEX.lock().unwrap().catalog.entries.len());
        for h in super::search("ssstik", 5) {
            println!("{}", h.path);
        }
    }
}
