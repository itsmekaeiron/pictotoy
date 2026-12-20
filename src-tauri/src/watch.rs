//! Watching a folder: photos that appear in it are handed to the app to convert. Polled (a
//! listing every second or so) rather than OS notifications: it works the same on local disks,
//! network shares and synced folders, needs no extra library, and a file counts only once it has
//! stopped growing, so half-copied files are never picked up.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use crate::registry;

/// How often the folder is listed.
pub const POLL: Duration = Duration::from_millis(1200);

/// What the app itself has written lately: never picked up again (results saved into the
/// watched folder would otherwise be converted in turn).
static WRITTEN: Mutex<VecDeque<PathBuf>> = Mutex::new(VecDeque::new());
const WRITTEN_KEPT: usize = 4096;

fn key(path: &Path) -> PathBuf {
    // Windows names ignore case.
    if cfg!(windows) { PathBuf::from(path.to_string_lossy().to_lowercase()) } else { path.to_path_buf() }
}

/// Note a file the app is about to write.
pub fn wrote(path: &Path) {
    let mut w = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if w.len() >= WRITTEN_KEPT {
        w.pop_front();
    }
    w.push_back(key(path));
}

fn written_by_us(path: &Path) -> bool {
    let k = key(path);
    WRITTEN.lock().unwrap_or_else(|e| e.into_inner()).contains(&k)
}

/// The photos in `folder` (not its subfolders) that the app can read, with their size and time.
pub fn scan(folder: &Path) -> HashMap<PathBuf, (u64, Option<SystemTime>)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return HashMap::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?;
            // Hidden and temporary files (ours are ".name.pictotoy-tmp"), and partial downloads.
            if name.starts_with('.') || name.starts_with("~$") || name.ends_with(".partial") || name.ends_with(".crdownload") || name.ends_with(".tmp") {
                return None;
            }
            let format = registry::from_extension(&path)?;
            if !registry::availability(format).read {
                return None;
            }
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            Some((path, (meta.len(), meta.modified().ok())))
        })
        .collect()
}

/// Which files are new and finished: seen twice in a row with the same size and time.
#[derive(Default)]
pub struct Tracker {
    known: HashSet<PathBuf>,
    pending: HashMap<PathBuf, (u64, Option<SystemTime>)>,
}

impl Tracker {
    /// Starts with what's already there, which isn't picked up.
    pub fn new(existing: impl IntoIterator<Item = PathBuf>) -> Self {
        Self { known: existing.into_iter().collect(), pending: HashMap::new() }
    }

    /// The files that arrived and settled since the last listing.
    pub fn step(&mut self, listing: HashMap<PathBuf, (u64, Option<SystemTime>)>, ours: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
        let mut ready = Vec::new();
        // Gone before they settled.
        self.pending.retain(|p, _| listing.contains_key(p));
        // A file that went away and came back is new again.
        self.known.retain(|p| listing.contains_key(p));
        for (path, stamp) in listing {
            if self.known.contains(&path) {
                continue;
            }
            if ours(&path) {
                self.known.insert(path);
                continue;
            }
            // Empty files are still being created.
            if stamp.0 > 0 && self.pending.get(&path) == Some(&stamp) {
                self.pending.remove(&path);
                self.known.insert(path.clone());
                ready.push(path);
            } else {
                self.pending.insert(path, stamp);
            }
        }
        ready.sort();
        ready
    }
}

/// The folder being watched, if any.
#[derive(Default)]
pub struct Watcher(Mutex<Option<(PathBuf, Arc<AtomicBool>)>>);

impl Watcher {
    /// Watch `folder` (stopping any other), calling `found` with each batch of new photos.
    pub fn start(&self, folder: PathBuf, found: impl Fn(Vec<PathBuf>) + Send + 'static) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((folder.clone(), stop.clone()));
        // What's there now is listed before returning: only what arrives after counts.
        let mut tracker = Tracker::new(scan(&folder).into_keys());
        std::thread::Builder::new()
            .name("pictotoy-watch".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(POLL);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let ready = tracker.step(scan(&folder), written_by_us);
                    if !ready.is_empty() {
                        found(ready);
                    }
                }
            })
            .expect("watch thread");
    }

    pub fn stop(&self) {
        if let Some((_, stop)) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(f, _)| f.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(files: &[(&str, u64)]) -> HashMap<PathBuf, (u64, Option<SystemTime>)> {
        files.iter().map(|(n, s)| (PathBuf::from(n), (*s, None))).collect()
    }

    #[test]
    fn a_new_file_counts_once_it_stops_changing() {
        let mut t = Tracker::new([PathBuf::from("old.jpg")]);
        let never = |_: &Path| false;
        // Already there: never picked up.
        assert!(t.step(listing(&[("old.jpg", 10)]), never).is_empty());
        // Arriving: still growing, then the same twice.
        assert!(t.step(listing(&[("old.jpg", 10), ("new.jpg", 100)]), never).is_empty());
        assert!(t.step(listing(&[("old.jpg", 10), ("new.jpg", 200)]), never).is_empty());
        assert_eq!(t.step(listing(&[("old.jpg", 10), ("new.jpg", 200)]), never), [PathBuf::from("new.jpg")]);
        // Only once.
        assert!(t.step(listing(&[("old.jpg", 10), ("new.jpg", 200)]), never).is_empty());
        // Empty files wait.
        assert!(t.step(listing(&[("empty.png", 0)]), never).is_empty());
        assert!(t.step(listing(&[("empty.png", 0)]), never).is_empty());
        // Deleted and copied in again: new again.
        assert!(t.step(listing(&[]), never).is_empty());
        t.step(listing(&[("new.jpg", 200)]), never);
        assert_eq!(t.step(listing(&[("new.jpg", 200)]), never), [PathBuf::from("new.jpg")]);
    }

    #[test]
    fn what_the_app_wrote_is_never_picked_up() {
        let mut t = Tracker::default();
        let ours = |p: &Path| p.ends_with("lake-web.webp");
        let l = listing(&[("lake.jpg", 5), ("lake-web.webp", 3)]);
        t.step(l.clone(), ours);
        assert_eq!(t.step(l, ours), [PathBuf::from("lake.jpg")]);
    }

    #[test]
    fn the_listing_skips_temporary_and_unreadable_files() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", ".a.png.pictotoy-tmp", "b.jpg.partial", "notes.txt", "c.JPG"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let mut names: Vec<String> = scan(dir.path()).into_keys().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["a.png", "c.JPG"]);
        // Ours, noted when written, in any letter case.
        wrote(&dir.path().join("Lake-Web.webp"));
        assert!(written_by_us(&dir.path().join("Lake-Web.webp")));
        assert_eq!(written_by_us(&dir.path().join("lake-web.WEBP")), cfg!(windows));
    }

    #[test]
    fn a_watched_folder_reports_new_photos() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("before.png"), b"x").unwrap();
        let watcher = Watcher::default();
        let (tx, rx) = std::sync::mpsc::channel();
        watcher.start(dir.path().to_path_buf(), move |paths| {
            let _ = tx.send(paths);
        });
        assert_eq!(watcher.folder().as_deref(), Some(dir.path()));
        std::fs::write(dir.path().join("after.png"), b"xyz").unwrap();
        let got = rx.recv_timeout(POLL * 5).expect("found");
        assert_eq!(got, [dir.path().join("after.png")]);
        watcher.stop();
        assert!(watcher.folder().is_none());
    }
}
