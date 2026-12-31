use super::*;

#[derive(Default)]
pub(crate) struct Buffers {
    pub docs: Vec<Doc>,
    pub active: usize,
    pub history: Vec<(PathBuf, usize)>,
    pub forward: Vec<(PathBuf, usize)>,
    pub closed_tabs: Vec<(PathBuf, usize)>,
    pub focus: bool,
}
impl Ide {
    pub(crate) fn ensure(&mut self, p: &Path) -> Option<usize> {
        if self.remote.session.is_some() {
            return self.tabs.docs.iter().position(|d| d.path == p);
        }
        let p = p.canonicalize().ok()?;
        let inside = p.starts_with(self.root_path());
        if !inside {
            self.status = "Outside workspace".into();
            return None;
        }
        if let Some(i) = self.tabs.docs.iter().position(|d| d.path == p) {
            return Some(i);
        }
        match Doc::load(&p) {
            Ok(d) => {
                self.tabs.closed_tabs.retain(|(path, _)| *path != p);
                self.tabs.docs.push(d);
                Some(self.tabs.docs.len() - 1)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }
    pub(crate) fn navigate(&mut self, forward: bool) {
        let Some((path, cursor)) = (if forward {
            self.tabs.forward.pop()
        } else {
            self.tabs.history.pop()
        }) else {
            return;
        };
        if self.remote.session.is_some() && !self.tabs.docs.iter().any(|d| d.path == path) {
            self.remote_read(&path, cursor, 0, "offset");
            return;
        }
        let Some(i) = self.source_index(&path) else {
            return;
        };
        if let Some(old) = self.tabs.docs.get(self.tabs.active) {
            let dest = if forward {
                &mut self.tabs.history
            } else {
                &mut self.tabs.forward
            };
            dest.push((old.path.clone(), old.cursor));
        }
        self.tabs.active = i;
        self.tabs.docs[i].cursor = cursor;
        self.tabs.docs[i].jump = Some(cursor);
        self.tabs.focus = true;
    }
    pub(crate) fn open(&mut self, p: PathBuf, line: usize) {
        if self.remote.session.is_some() && !self.tabs.docs.iter().any(|d| d.path == p) {
            self.remote_read(&p, line, 0, "open");
            return;
        }
        let old = self
            .tabs
            .docs
            .get(self.tabs.active)
            .map(|d| (d.path.clone(), d.cursor));
        if let Some(i) = self.ensure(&p) {
            self.tabs.forward.clear();
            if let Some(prev) = old {
                self.tabs.history.push(prev)
            }
            self.tabs.active = i;
            let d = &mut self.tabs.docs[i];
            d.jump = Some(
                d.text
                    .split_inclusive('\n')
                    .take(line)
                    .map(|s| s.chars().count())
                    .sum(),
            );
            self.tabs.focus = true;
        }
    }
    pub(crate) fn save_all(&mut self) -> bool {
        if self.remote.session.is_some() {
            return self.remote_save(None);
        }
        for d in &mut self.tabs.docs {
            if d.conflict {
                self.status = "Resolve external changes first".into();
                return false;
            }
            if let Err(e) = d.save() {
                self.status = e.to_string();
                return false;
            }
        }
        self.status = "Saved".into();
        self.persist();
        true
    }
}
