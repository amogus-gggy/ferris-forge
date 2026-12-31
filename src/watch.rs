//! Background workspace file watcher.
//!
//! The platform watcher delivers events on its own thread and the IDE drains
//! coalesced paths without blocking the frame loop.
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as NotifyWatcher};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

pub struct Watcher {
    rx: Receiver<Vec<PathBuf>>,
    inner: RecommendedWatcher,
    dirs: Vec<PathBuf>,
}

impl Watcher {
    pub fn start(root: &Path) -> notify::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let mut inner = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) || event.paths.is_empty() {
                return;
            }
            let _ = tx.send(event.paths);
        })?;
        let mut watcher = Self {
            rx,
            inner,
            dirs: vec![],
        };
        watcher.sync(root);
        Ok(watcher)
    }
    // One non-recursive watch per tracked directory keeps ignored trees
    // (target, .git, node_modules) from flooding the event queue.
    pub fn sync(&mut self, root: &Path) {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut wanted = vec![];
        directories(&root, &mut wanted);
        wanted.sort();
        self.dirs.retain(|dir| {
            let keep = dir.starts_with(&root) && wanted.contains(dir);
            if !keep {
                let _ = self.inner.unwatch(dir);
            }
            keep
        });
        for dir in wanted {
            if self.dirs.contains(&dir) {
                continue;
            }
            if self.inner.watch(&dir, RecursiveMode::NonRecursive).is_ok() {
                self.dirs.push(dir);
            }
        }
    }
    pub fn drain(&mut self) -> Vec<PathBuf> {
        let mut paths = vec![];
        while let Ok(batch) = self.rx.try_recv() {
            paths.extend(batch);
        }
        paths.sort();
        paths.dedup();
        paths
    }
}

fn directories(dir: &Path, out: &mut Vec<PathBuf>) {
    out.push(dir.to_path_buf());
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_symlink()
            || entry
                .file_name()
                .to_str()
                .is_some_and(super::files::ignored)
        {
            continue;
        }
        if path.is_dir() {
            directories(&path, out);
        }
    }
}
