//! Workspace lifecycle, session recovery and recent projects.
use super::*;

fn load_recents(path: &Path) -> Vec<PathBuf> {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<PathBuf>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_dir() || p.is_file())
        .take(8)
        .collect()
}
impl Ide {
    pub(super) fn new(path: Option<PathBuf>) -> Self {
        Self::new_in(path, data_dir())
    }
    pub(super) fn new_in(path: Option<PathBuf>, dir: PathBuf) -> Self {
        let Some(path) = path else {
            return Self::start(dir);
        };
        use std::hash::{Hash, Hasher};
        let path = path.canonicalize().unwrap_or(path);
        let root = if path.is_file() {
            path.parent().unwrap().to_owned()
        } else {
            path.clone()
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        root.hash(&mut h);
        let file = format!("{:x}.json", h.finish());
        let legacy = directories::ProjectDirs::from("dev", "RustyIDE", "RustyIDE")
            .expect("No local application data directory")
            .data_local_dir()
            .join(&file);
        let mut app = Self::restore_session(root, path, dir.join(file), Some(legacy));
        app.load_preferences();
        app.remember_recent();
        app
    }
    pub(super) fn start(dir: PathBuf) -> Self {
        let recent_path = dir.join("recent.json");
        let recents = load_recents(&recent_path);
        let mut app = Self::base(
            None,
            dir.join("start.json"),
            recent_path,
            recents,
            &Value::Null,
        );
        app.load_preferences();
        app
    }
    fn base(
        root: Option<PathBuf>,
        state: PathBuf,
        recent_path: PathBuf,
        recents: Vec<PathBuf>,
        saved: &Value,
    ) -> Self {
        let mut project = project::Project::default();
        let files = root
            .as_deref()
            .map(|root| scan(root, &mut project.empty))
            .unwrap_or_default();
        let watcher = root
            .as_deref()
            .filter(|_| !transport::active())
            .and_then(|root| watch::Watcher::start(root).ok());
        Self {
            remote: remote::Launcher::default(),
            closed_tabs: vec![],
            files,
            project,
            git: Default::default(),
            settings: Default::default(),
            plugins: Default::default(),
            analyzer: String::new(),
            idle_server: None,
            branch: None,
            run_choice: saved["command"].as_u64().unwrap_or(0).min(6) as usize,
            forward: vec![],
            root,
            watcher,
            close_requested: false,
            close_prompt: None,
            recent_path,
            recents,
            docs: vec![],
            detached: vec![],
            active: 0,
            history: vec![],
            trusted: false,
            confirm: false,
            server: None,
            ready: false,
            pending: None,
            task: None,
            last: vec![],
            log: String::new(),
            status: String::new(),
            input: String::new(),
            metadata: Value::Null,
            target: 0,
            test: String::new(),
            extra: String::new(),
            matches: Default::default(),
            nav: Default::default(),
            search: String::new(),
            replace: String::new(),
            hits: vec![],
            rename: String::new(),
            preview: vec![],
            completions: None,
            undo: vec![],
            side: 0,
            cargo_open: saved["cargo"].as_bool().unwrap_or(true),
            rename_open: false,
            bottom: false,
            panel: PanelTab::Output,
            build_links: vec![],
            search_results: vec![],
            documentation: String::new(),
            terminal: None,
            tree: saved["tree"].as_bool().unwrap_or(true),
            zoom: saved["zoom"].as_f64().unwrap_or(14.) as f32,
            light: saved["light"].as_bool().unwrap_or(false),
            tick: Instant::now(),
            state,
            focus_find: false,
            focus_edit: false,
            regex: false,
            case: false,
        }
    }
    #[cfg(test)]
    pub(super) fn restore(root: PathBuf, path: PathBuf, state: PathBuf) -> Self {
        Self::restore_session(root, path, state, None)
    }
    pub(super) fn restore_session(
        root: PathBuf,
        path: PathBuf,
        state: PathBuf,
        legacy: Option<PathBuf>,
    ) -> Self {
        // Read the old workspace once. All future writes go to the new data directory.
        let saved: Value = fs::read(&state)
            .or_else(|err| match legacy {
                Some(old) if err.kind() == std::io::ErrorKind::NotFound => fs::read(old),
                _ => Err(err),
            })
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let recent_path = state
            .parent()
            .map(|p| p.join("recent.json"))
            .unwrap_or_else(|| PathBuf::from("recent.json"));
        let recents = load_recents(&recent_path);
        let mut app = Self::base(Some(root), state, recent_path, recents, &saved);
        for tab in saved["tabs"].as_array().into_iter().flatten() {
            let Some(path) = tab["path"].as_str() else {
                continue;
            };
            let index = app.ensure(Path::new(path));
            let Some(draft) = tab["draft"].as_str() else {
                continue;
            };
            let Some(i) = index.filter(|&i| !app.docs[i].readonly && !app.docs[i].dirty()) else {
                app.detached.push(tab.clone());
                continue;
            };
            let d = &mut app.docs[i];
            d.text = draft.into();
            d.conflict = tab["conflict"] == true || tab["base"].as_str() != Some(&d.base);
            app.status = "Recovered unsaved work".into()
        }
        app.active = saved["active"].as_u64().unwrap_or(0) as usize;
        if app.active >= app.docs.len() {
            app.active = 0
        }
        if path.is_file() {
            app.open(path, 0)
        } else if let Some(p) = app
            .root
            .as_ref()
            .map(|root| root.join("Cargo.toml"))
            .filter(|p| p.exists())
        {
            if app.docs.is_empty() {
                app.open(p, 0)
            }
        }
        app
    }
    pub(super) fn root_path(&self) -> &Path {
        self.root.as_deref().unwrap_or_else(|| Path::new(""))
    }
    pub(super) fn remember_recent(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.recents.retain(|p| p != &root);
        self.recents.insert(0, root);
        self.recents.truncate(8);
        if let Err(e) = self.save_recents() {
            self.status = format!("Recent projects write failed: {e}")
        }
    }
    pub(super) fn save_recents(&self) -> std::io::Result<()> {
        let data = serde_json::to_vec(&self.recents).map_err(std::io::Error::other)?;
        if let Some(parent) = self.recent_path.parent() {
            fs::create_dir_all(parent)?;
        }
        atomic(&self.recent_path, &data)
    }
    pub(super) fn open_project(&mut self, p: PathBuf) {
        if self.remote.session.is_some() || !self.checkpoint() {
            return;
        }
        let dir = self
            .recent_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(data_dir);
        let mut next = Self::new_in(Some(p), dir);
        next.plugins = if self.root.is_some() {
            self.plugins.fresh_workspace()
        } else {
            std::mem::take(&mut self.plugins)
        };
        next.remote = std::mem::take(&mut self.remote);
        *self = next;
    }
    pub(super) fn open_recent(&mut self, p: PathBuf) {
        if p.exists() {
            self.open_project(p)
        } else {
            self.recents.retain(|recent| recent != &p);
            if let Err(e) = self.save_recents() {
                self.status = format!("Recent projects write failed: {e}")
            } else {
                self.status = format!("Project not found: {}", chrome::display_path(&p))
            }
        }
    }
}
