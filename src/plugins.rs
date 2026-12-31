#[path = "highlighting.rs"]
mod highlighting;
#[path = "plugin_state.rs"]
mod state;
#[cfg(test)]
#[path = "plugin_tests.rs"]
mod tests;
use super::*;
pub use forge_plugin::Manifest as Info;
use state::{digest, Grants};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{mpsc, Arc, Mutex},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Span = (usize, usize, u32);
struct Plugin {
    manifest: Info,
    info: Info,
    digest: String,
    guest: wasm::Guest,
    highlights: bool,
}
impl Plugin {
    fn load(path: &Path) -> Result<Self> {
        use std::io::Read;
        let mut bytes = vec![];
        const MAX: u64 = 16 * 1024 * 1024;
        fs::File::open(path)?
            .take(MAX + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX {
            return Err("Plugin exceeds 16 MiB".into());
        }
        let (runtime, manifest) = wasm::Runtime::load(&bytes)?;
        if manifest.name.trim().is_empty()
            || (!manifest.git && manifest.extensions.is_empty())
            || manifest
                .commands
                .iter()
                .any(|c| c.len() < 2 || c[1].is_empty())
            || manifest
                .actions
                .iter()
                .flatten()
                .any(|s| s.trim().is_empty())
            || (!manifest.server.is_empty()
                && (manifest.language.is_empty() || manifest.server[0].is_empty()))
        {
            return Err("Invalid v2 manifest".into());
        }
        Ok(Self {
            info: Info::default(),
            manifest,
            digest: digest(&bytes),
            highlights: runtime.highlights(),
            guest: Arc::new(Mutex::new(runtime)),
        })
    }
    fn configure(&mut self, grants: Grants) {
        self.info = self.manifest.clone();
        if !grants.server {
            self.info.server.clear()
        }
        if !grants.commands {
            self.info.commands.clear();
            self.info.workspace.clear();
        }
        self.info.git &= grants.git;
    }
    fn matches(&self, ext: &str) -> bool {
        self.info
            .extensions
            .iter()
            .any(|e| e == "*" || e.eq_ignore_ascii_case(ext))
    }
}
struct ActionReply {
    path: PathBuf,
    text: String,
    generation: u64,
    result: std::result::Result<forge_plugin::Action, String>,
}
type LoadResult = std::result::Result<Plugin, String>;
#[derive(Default)]
pub struct Plugins {
    queue: VecDeque<String>,
    loading: Option<(String, mpsc::Receiver<LoadResult>)>,
    pub dir: PathBuf,
    grants: BTreeMap<String, Grants>,
    syntax: highlighting::Syntax,
    generation: u64,
    action: Option<mpsc::Receiver<ActionReply>>,
    enabled: BTreeMap<String, bool>,
    loaded: BTreeMap<String, Plugin>,
    errors: BTreeMap<String, String>,
    message: String,
    pub cache: Option<(String, f32, bool, f32, Arc<Galley>)>,
    pub choice: usize,
    pub last_task: bool,
    pub test: String,
    pub language_changed: bool,
}
impl Plugins {
    pub fn has_language(&self, id: &str) -> bool {
        self.loaded.values().any(|p| p.info.language == id)
    }
    // Keep installation settings across projects, but discard guest memory,
    // pending actions and the previous document's highlight cache.
    pub fn fresh_workspace(&self) -> Self {
        if self.dir.as_os_str().is_empty() {
            Self::default()
        } else {
            Self::start(self.dir.clone())
        }
    }
    pub fn start(dir: PathBuf) -> Self {
        let mut p = Self {
            dir,
            ..Default::default()
        };
        p.refresh();
        p.language_changed = false;
        p
    }
    pub fn refresh(&mut self) {
        self.message = self.scan().err().map(|e| e.to_string()).unwrap_or_default();
        for (name, on) in self.enabled.clone() {
            if on && !self.loaded.contains_key(&name) {
                self.change(&name, true)
            }
        }
    }
    fn scan(&mut self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        let file = self.dir.join("states.json");
        self.grants = match fs::read(self.dir.join("permissions.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(e) => return Err(e.into()),
        };
        let old: BTreeMap<String, bool> = match fs::read(&file) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        let mut states = BTreeMap::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("wasm"))
            {
                if let Ok(name) = entry.file_name().into_string() {
                    states.insert(name.clone(), old.get(&name).copied().unwrap_or(false));
                }
            }
        }
        self.queue
            .retain(|name| states.get(name) == self.enabled.get(name));
        if self
            .loading
            .as_ref()
            .is_some_and(|(name, _)| states.get(name) != self.enabled.get(name))
        {
            self.loading = None;
        }
        self.loaded.retain(|name, p| {
            let keep = states.get(name) == Some(&true);
            if keep {
                let permissions = self.grants.get(&p.digest).copied().unwrap_or_default();
                let (server, commands) = (!p.info.server.is_empty(), !p.info.commands.is_empty());
                p.configure(permissions);
                self.language_changed |=
                    (server, commands) != (!p.info.server.is_empty(), !p.info.commands.is_empty());
            } else {
                self.language_changed |= !p.info.language.is_empty();
            }
            keep
        });
        self.generation += 1;
        self.enabled = states;
        self.cache = None;
        if self.enabled != old || !file.exists() {
            self.save()?
        }
        Ok(())
    }
    fn save(&self) -> Result<()> {
        atomic(
            &self.dir.join("states.json"),
            &serde_json::to_vec_pretty(&self.enabled)?,
        )?;
        Ok(())
    }
    fn change(&mut self, name: &str, on: bool) {
        if !self.enabled.contains_key(name) {
            return;
        }
        self.errors.remove(name);
        if on {
            if !self.is_loading(name) {
                self.queue.push_back(name.into());
            }
            return;
        }
        self.queue.retain(|n| n != name);
        if self.loading.as_ref().is_some_and(|(n, _)| n == name) {
            self.loading = None;
        }
        self.apply_plugin(name, None);
    }
    fn is_loading(&self, name: &str) -> bool {
        self.loading.as_ref().is_some_and(|(n, _)| n == name)
            || self.queue.iter().any(|n| n == name)
    }
    // Wasmtime already parallelizes compilation within a module.
    pub fn poll_loads(&mut self, ctx: &Context) {
        if let Some((name, rx)) = &self.loading {
            let result = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                    return;
                }
                Err(_) => Err("Plugin loader stopped".into()),
                Ok(result) => result,
            };
            let name = name.clone();
            self.loading = None;
            match result {
                Ok(mut p) => {
                    p.configure(self.grants.get(&p.digest).copied().unwrap_or_default());
                    self.apply_plugin(&name, Some(p));
                }
                Err(e) => {
                    self.errors.insert(name, e);
                }
            }
        }
        if let Some(name) = self.queue.pop_front() {
            let path = self.dir.join(&name);
            let (tx, rx) = mpsc::channel();
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                let result = Plugin::load(&path).map_err(|e| e.to_string());
                if tx.send(result).is_ok() {
                    repaint.request_repaint();
                }
            });
            self.loading = Some((name, rx));
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
    fn apply_plugin(&mut self, name: &str, candidate: Option<Plugin>) {
        let on = candidate.is_some();
        let previous = self.enabled[name];
        self.enabled.insert(name.into(), on);
        if previous != on {
            if let Err(e) = self.save() {
                self.enabled.insert(name.into(), previous);
                self.errors.insert(name.into(), e.to_string());
                return;
            }
        }
        self.language_changed |= candidate
            .as_ref()
            .into_iter()
            .chain(self.loaded.get(name))
            .any(|p| !p.info.language.is_empty());
        if let Some(p) = candidate {
            self.loaded.insert(name.into(), p);
        } else {
            self.loaded.remove(name);
        }
        self.generation += 1;
        self.choice = 0;
        self.cache = None;
    }
    fn matching<'a>(&'a self, ext: &'a str) -> impl Iterator<Item = &'a Plugin> {
        self.loaded.values().filter(move |p| p.matches(ext))
    }
    pub fn git(&self) -> Option<wasm::Guest> {
        self.loaded
            .values()
            .find(|p| p.info.git)
            .map(|p| p.guest.clone())
    }
    fn configure(&mut self, name: &str, grants: Grants) -> Result<()> {
        let plugin = self.loaded.get(name).ok_or("Plugin not active")?;
        let language = !plugin.info.language.is_empty();
        let mut updated = self.grants.clone();
        updated.insert(plugin.digest.clone(), grants);
        atomic(
            &self.dir.join("permissions.json"),
            &serde_json::to_vec_pretty(&updated)?,
        )?;
        self.grants = updated;
        for p in self.loaded.values_mut() {
            p.configure(self.grants.get(&p.digest).copied().unwrap_or_default());
        }
        self.language_changed |= language;
        self.generation += 1;
        self.cache = None;
        Ok(())
    }
    fn permissions(&mut self, ui: &mut Ui, name: &str) {
        let Some(p) = self.loaded.get(name) else {
            return;
        };
        let mut allow = self.grants.get(&p.digest).copied().unwrap_or_default();
        let before = allow;
        let info = &p.manifest;
        ui.push_id(name, |ui| {
            if !info.server.is_empty() {
                ui.checkbox(
                    &mut allow.server,
                    format!("Allow language server · {}", info.server.join(" ")),
                );
            }
            if !info.commands.is_empty() || !info.workspace.is_empty() {
                ui.checkbox(&mut allow.commands, "Allow external tasks")
                    .on_hover_text(
                        info.commands
                            .iter()
                            .map(|c| c[1..].join(" "))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
            }
            if info.git {
                ui.checkbox(&mut allow.git, "Allow Git operations");
            }
        });
        if before != allow {
            if let Err(e) = self.configure(name, allow) {
                self.errors.insert(name.into(), e.to_string());
            }
        }
    }
    pub fn panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 8.;
        ui.label("Wasm plugins can read matching documents. Allow external tools only for trusted plugins. Tools also require workspace trust.");
        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                self.refresh();
            }
            let path = chrome::display_path(&self.dir);
            ui.add(Label::new(RichText::new(&path).weak()).truncate())
                .on_hover_text(path);
        });
        if !self.message.is_empty() {
            ui.colored_label(Color32::LIGHT_RED, &self.message);
        }
        ui.separator();
        if self.enabled.is_empty() {
            ui.label("Copy .wasm files into this folder and refresh.");
        }
        ScrollArea::vertical()
            .max_height(ui.available_height().max(95.))
            .show(ui, |ui| {
                for (name, wanted) in self.enabled.clone() {
                    let active = self.loaded.get(&name);
                    let title = active
                        .map(|p| p.info.name.clone())
                        .unwrap_or_else(|| name.clone());
                    let loaded = active.is_some();
                    ui.horizontal(|ui| {
                        let label = Label::new(RichText::new(title).strong()).truncate();
                        ui.add_sized([185., 24.], label).on_hover_text(&name);
                        let pending = self.is_loading(&name);
                        ui.weak(if pending {
                            "Loading…"
                        } else if loaded {
                            "Active"
                        } else {
                            "Inactive"
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .button(if wanted {
                                    "Disable"
                                } else if pending {
                                    "Cancel"
                                } else {
                                    "Enable"
                                })
                                .clicked()
                            {
                                self.change(&name, !wanted && !pending);
                            }
                            if wanted && !pending && ui.button("Reload").clicked() {
                                self.change(&name, true);
                            }
                        });
                    });
                    self.permissions(ui, &name);
                    if let Some(e) = self.errors.get(&name) {
                        ui.colored_label(Color32::LIGHT_RED, e);
                    }
                }
            });
    }
}
#[cfg(test)]
pub fn test_rust(ide: &mut Ide) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let name = tests::install(dir.path(), "rust");
    ide.plugins = Plugins::start(dir.path().into());
    ide.plugins.enable_and_wait(&name);
    ide.plugins
        .configure(
            &name,
            Grants {
                server: true,
                commands: true,
                git: false,
            },
        )
        .unwrap();
    assert!(ide.cargo().is_some(), "{:?}", ide.plugins.errors);
    dir
}
#[cfg(test)]
pub fn enable_test_git(ide: &mut Ide) {
    let git = tests::install(&ide.plugins.dir, "git");
    ide.plugins.refresh();
    ide.plugins.enable_and_wait(&git);
    ide.plugins
        .configure(
            &git,
            Grants {
                git: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(ide.plugins.git().is_some());
}
impl Ide {
    pub fn language(&self) -> Option<&Info> {
        let ext = self
            .tabs
            .docs
            .get(self.tabs.active)?
            .path
            .extension()?
            .to_str()?;
        self.plugins
            .matching(ext)
            .find(|p| !p.info.language.is_empty())
            .map(|p| &p.info)
    }
    pub fn cargo(&self) -> Option<&Info> {
        self.plugins
            .loaded
            .values()
            .find(|p| p.info.workspace == "cargo")
            .map(|p| &p.info)
    }
    pub fn tools(&self) -> Option<&Info> {
        self.language().or_else(|| self.cargo())
    }
    pub fn plugin_command(&mut self, index: usize) {
        let Some(args) = self.tools().and_then(|l| l.commands.get(index)) else {
            return;
        };
        let Some(doc) = self.tabs.docs.get(self.tabs.active) else {
            if !args.iter().any(|s| s.contains("{file}")) {
                self.start_task(args[1..].to_vec(), true)
            }
            return;
        };
        let path = &doc.path;
        let path = path
            .strip_prefix(self.root_path())
            .unwrap_or(path)
            .to_string_lossy();
        let path = if path.starts_with('-') {
            format!("./{path}")
        } else {
            path.into_owned()
        };
        let path = if transport::active() {
            path.replace('\\', "/")
        } else {
            path
        };
        let test = self.plugins.test.trim();
        if args.iter().any(|s| s == "{test}") && (test.is_empty() || test.starts_with('-')) {
            self.status = "Enter a test name in the tasks panel".into();
            self.layout.cargo_open = true;
            return;
        }
        let args = args[1..]
            .iter()
            .map(|s| {
                if s == "{test}" {
                    test.to_owned()
                } else {
                    s.replace("{file}", &path)
                }
            })
            .collect();
        self.start_task(args, true)
    }
}

impl Ide {
    pub fn document_actions(&mut self, ui: &mut Ui) {
        let Some(doc) = self.tabs.docs.get(self.tabs.active) else {
            return;
        };
        let ext = doc.path.extension().and_then(|s| s.to_str()).unwrap_or("");
        for plugin in self.plugins.loaded.values().filter(|p| p.matches(ext)) {
            for [label, id] in &plugin.info.actions {
                if chrome::action(ui, label, "") {
                    let guest = plugin.guest.clone();
                    let request = forge_plugin::Document {
                        id: id.clone(),
                        extension: ext.to_owned(),
                        text: doc.text.clone(),
                        cursor: doc.cursor,
                    };
                    let path = doc.path.clone();
                    let generation = self.plugins.generation;
                    let ctx = ui.ctx().clone();
                    let (tx, rx) = mpsc::channel();
                    if self.plugins.action.is_some() {
                        self.status = "Wait for the current plugin action".into();
                        return;
                    }
                    std::thread::spawn(move || {
                        let result = guest
                            .lock()
                            .map_err(|_| "Plugin stopped".to_owned())
                            .and_then(|mut g| g.request("forge_action_v2", &request));
                        let _ = tx.send(ActionReply {
                            path,
                            text: request.text,
                            generation,
                            result,
                        });
                        ctx.request_repaint();
                    });
                    self.plugins.action = Some(rx);
                    return;
                }
            }
        }
    }
    pub fn poll_action(&mut self) {
        let Some(rx) = &self.plugins.action else {
            return;
        };
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return;
        }
        self.plugins.action = None;
        let Ok(reply) = result else {
            self.status = "Plugin stopped".into();
            return;
        };
        if reply.generation != self.plugins.generation
            || !self
                .tabs
                .docs
                .get(self.tabs.active)
                .is_some_and(|d| d.path == reply.path && d.text == reply.text)
        {
            self.status = "Document or plugin changed. Run the action again.".into();
            return;
        }
        self.status = match reply.result {
            Err(s) | Ok(forge_plugin::Action::Message(s)) => s,
            Ok(forge_plugin::Action::Locations(mut locations)) => {
                locations.truncate(1000);
                locations.sort_by_key(|(offset, _)| *offset);
                self.language.hits.clear();
                let (mut previous, mut line, mut col) = (0, 0, 0);
                for (offset, label) in locations {
                    let end = offset as usize;
                    let Some(delta) = reply.text.get(previous..end) else {
                        continue;
                    };
                    for c in delta.chars() {
                        if c == '\n' {
                            line += 1;
                            col = 0
                        } else {
                            col += c.len_utf16()
                        }
                    }
                    previous = end;
                    self.language.hits.push((
                        reply.path.clone(),
                        line,
                        col,
                        label.chars().take(200).collect(),
                    ));
                }
                self.layout.panel = PanelTab::Locations;
                self.layout.bottom = true;
                format!("{} locations", self.language.hits.len())
            }
            Ok(forge_plugin::Action::Replace(new)) => {
                if !self.edits.preview.is_empty() {
                    return;
                }
                if new.len() > 8 * 1024 * 1024 || self.tabs.docs[self.tabs.active].readonly {
                    "Cannot replace this document".into()
                } else if new == reply.text {
                    "No changes".into()
                } else {
                    self.edits.preview.push((reply.path, reply.text, new));
                    "Review the plugin edit".into()
                }
            }
        }
    }
}

#[cfg(test)]
pub fn test_git() -> (tempfile::TempDir, wasm::Guest) {
    let dir = tempfile::tempdir().unwrap();
    let name = tests::install(dir.path(), "git");
    let mut plugins = Plugins::start(dir.path().into());
    plugins.enable_and_wait(&name);
    assert!(plugins.git().is_none());
    plugins
        .configure(
            &name,
            Grants {
                git: true,
                ..Default::default()
            },
        )
        .unwrap();
    (dir, plugins.git().unwrap())
}
