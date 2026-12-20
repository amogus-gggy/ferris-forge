#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod chrome;
mod editor;
mod explorer;
mod files;
mod icons;
mod lsp;
mod plugins;
mod run;
mod terminal;
mod ui;
use eframe::egui::*;
use files::*;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

const APP_NAME: &str = "Ferris Forge";

fn main() -> eframe::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());
    eframe::run_native(
        APP_NAME,
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: ViewportBuilder::default()
                .with_icon(icons::app_icon())
                .with_inner_size([1280., 820.])
                .with_min_inner_size([680., 420.])
                .with_decorations(!cfg!(windows)),
            ..Default::default()
        },
        Box::new(move |cc| {
            chrome::install_fonts(&cc.egui_ctx);
            let mut ide = Ide::new(path);
            if let Ok(exe) = std::env::current_exe() {
                ide.plugins = plugins::Plugins::start(exe.with_file_name("plugins"));
            }
            Ok(Box::new(ide))
        }),
    )
}
fn command(tool: &str, root: &Path) -> Command {
    let mut c = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c.current_dir(root).env("CARGO_BUILD_JOBS", "1");
    c
}
type Change = (PathBuf, String, String);
type Location = (PathBuf, usize, String);
struct Ide {
    plugins: plugins::Plugins,
    analyzer: String,
    idle_server: Option<(String, lsp::Server)>,
    root: PathBuf,
    files: Vec<PathBuf>,
    docs: Vec<Doc>,
    active: usize,
    history: Vec<(PathBuf, usize)>,
    forward: Vec<(PathBuf, usize)>,
    branch: Option<String>,
    run_choice: usize,
    trusted: bool,
    confirm: bool,
    server: Option<lsp::Server>,
    ready: bool,
    pending: Option<(u64, String, Vec<String>, Value, u8)>,
    task: Option<run::Task>,
    last: Vec<String>,
    log: String,
    status: String,
    input: String,
    metadata: Value,
    target: usize,
    test: String,
    extra: String,
    search: String,
    replace: String,
    hits: Vec<Location>,
    rename: String,
    preview: Vec<Change>,
    completions: Option<(PathBuf, String, Vec<Value>)>,
    undo: Vec<Change>,
    side: usize,
    cargo_open: bool,
    rename_open: bool,
    bottom: bool,
    terminal_view: bool,
    terminal: Option<terminal::Terminal>,
    tree: bool,
    zoom: f32,
    light: bool,
    tick: Instant,
    state: PathBuf,
    focus_find: bool,
    focus_edit: bool,
    regex: bool,
    case: bool,
}
impl Ide {
    fn new(path: PathBuf) -> Self {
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
        let state_for = |name: &str| {
            directories::ProjectDirs::from("dev", name, name)
                .expect("No local application data directory")
                .data_local_dir()
                .join(&file)
        };
        Self::restore_session(root, path, state_for(APP_NAME), Some(state_for("RustyIDE")))
    }
    #[cfg(test)]
    fn restore(root: PathBuf, path: PathBuf, state: PathBuf) -> Self {
        Self::restore_session(root, path, state, None)
    }
    fn restore_session(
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
        let mut app = Self {
            files: scan(&root),
            plugins: Default::default(),
            analyzer: String::new(),
            idle_server: None,
            branch: read_branch(&root),
            run_choice: saved["command"].as_u64().unwrap_or(0).min(3) as usize,
            forward: vec![],
            root,
            docs: vec![],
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
            terminal_view: false,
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
        };
        for tab in saved["tabs"].as_array().into_iter().flatten() {
            if let Some(p) = tab["path"].as_str() {
                if let Some(i) = app.ensure(Path::new(p)) {
                    if let Some(draft) = tab["draft"].as_str() {
                        let d = &mut app.docs[i];
                        if !d.readonly {
                            d.text = draft.into();
                            d.conflict =
                                tab["conflict"] == true || tab["base"].as_str() != Some(&d.base);
                            app.status = "Recovered unsaved work".into()
                        }
                    }
                }
            }
        }
        app.active = saved["active"].as_u64().unwrap_or(0) as usize;
        if app.active >= app.docs.len() {
            app.active = 0
        }
        if path.is_file() {
            app.open(path, 0)
        } else if app.docs.is_empty() && app.root.join("Cargo.toml").exists() {
            app.open(app.root.join("Cargo.toml"), 0)
        }
        app
    }
    fn snapshot(&self) -> Value {
        let tabs = self
            .docs
            .iter()
            .map(|d| {
                json!({
                    "path":d.path,
                    "draft":d.dirty().then_some(&d.text),
                    "base":d.dirty().then_some(&d.base),
                    "conflict":d.conflict
                })
            })
            .collect::<Vec<_>>();
        json!({"command":self.run_choice,"cargo":self.cargo_open,"active":self.active,"tree":self.tree,"light":self.light,"zoom":self.zoom,"tabs":tabs})
    }
    fn persist(&mut self) {
        if let Err(e) = fs::create_dir_all(self.state.parent().unwrap())
            .and_then(|_| atomic(&self.state, self.snapshot().to_string().as_bytes()))
        {
            self.status = format!("Recovery write failed: {e}")
        }
    }
    fn ensure(&mut self, p: &Path) -> Option<usize> {
        let p = p.canonicalize().ok()?;
        if !p.starts_with(&self.root) {
            self.status = "Outside workspace".into();
            return None;
        }
        if let Some(i) = self.docs.iter().position(|d| d.path == p) {
            return Some(i);
        }
        match Doc::load(&p) {
            Ok(d) => {
                self.docs.push(d);
                Some(self.docs.len() - 1)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }
    fn navigate(&mut self, forward: bool) {
        let Some((path, cursor)) = (if forward {
            self.forward.pop()
        } else {
            self.history.pop()
        }) else {
            return;
        };
        let Some(i) = self.ensure(&path) else { return };
        if let Some(old) = self.docs.get(self.active) {
            let dest = if forward {
                &mut self.history
            } else {
                &mut self.forward
            };
            dest.push((old.path.clone(), old.cursor));
        }
        self.active = i;
        self.docs[i].jump = Some(cursor);
        self.focus_edit = true;
    }
    fn open(&mut self, p: PathBuf, line: usize) {
        let old = self
            .docs
            .get(self.active)
            .map(|d| (d.path.clone(), d.cursor));
        if let Some(i) = self.ensure(&p) {
            self.forward.clear();
            if let Some(prev) = old {
                self.history.push(prev)
            }
            self.active = i;
            let d = &mut self.docs[i];
            d.jump = Some(
                d.text
                    .split_inclusive('\n')
                    .take(line)
                    .map(|s| s.chars().count())
                    .sum(),
            );
            self.focus_edit = true;
        }
    }
    fn save_all(&mut self) -> bool {
        for d in &mut self.docs {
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
    fn launch(&mut self, args: Vec<String>) {
        let repeat = self.last == args && self.plugins.last_task;
        self.start_task(args, repeat)
    }
    fn start_task(&mut self, args: Vec<String>, plugin: bool) {
        if !self.trusted {
            self.confirm = true;
            return;
        }
        if self.task.is_some() {
            self.status = "Stop the running task first".into();
            return;
        }
        if (plugin
            || args[0] == "cargo"
                && args.get(1).is_some_and(|s| {
                    matches!(
                        s.as_str(),
                        "build" | "check" | "clippy" | "test" | "run" | "doc"
                    )
                }))
            && !self.save_all()
        {
            return;
        }
        self.terminal_view = false;
        self.bottom = true;
        self.log.clear();
        self.hits.clear();
        self.plugins.last_task = plugin;
        self.last = args;
        match run::Task::start(&self.root, &self.last) {
            Ok(t) => {
                self.task = Some(t);
                self.status = "Running".into()
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    fn exec(&mut self, s: &str) {
        self.launch(s.split_whitespace().map(String::from).collect())
    }
    fn service_name(&self) -> &str {
        if let Some(info) = self.language() {
            return &info.language;
        }
        if self
            .docs
            .get(self.active)
            .is_some_and(|d| d.path.extension().is_some_and(|e| e == "rs"))
            || self
                .docs
                .get(self.active)
                .is_some_and(|d| d.path.ends_with("Cargo.toml"))
        {
            "rust"
        } else {
            ""
        }
    }
    // Keep one initialized server warm when switching between languages.
    fn switch_language(&mut self) {
        if !self.trusted || self.service_name() == self.analyzer {
            return;
        }
        let reuse = self
            .idle_server
            .take()
            .filter(|(name, _)| name == self.service_name());
        if self.ready {
            self.idle_server = self.server.take().map(|s| (self.analyzer.clone(), s));
        }
        if let Some((name, server)) = reuse {
            self.analyzer = name;
            self.server = Some(server);
            self.ready = true;
            self.pending = None;
            self.completions = None;
        } else {
            self.analyze()
        }
    }
    fn analyze(&mut self) {
        if !self.trusted {
            return;
        }
        self.ready = false;
        self.pending = None;
        self.server = None;
        self.completions = None;
        self.analyzer = self.service_name().to_owned();
        if self.analyzer.is_empty() {
            return;
        }
        let config = self.language().cloned().unwrap_or_else(|| plugins::Info {
            language: "rust".into(),
            extensions: vec!["rs".into()],
            server: vec!["rust-analyzer".into()],
            ..Default::default()
        });
        if config.server.is_empty() {
            return;
        }
        match lsp::Server::start(&self.root, config, &self.plugins.dir) {
            Ok(s) => self.server = Some(s),
            Err(e) => self.status = e.to_string(),
        }
    }
    fn ask(&mut self, method: &str) {
        if !self.trusted {
            self.confirm = true;
            return;
        }
        self.switch_language();
        if self.language().is_none()
            && !self
                .docs
                .get(self.active)
                .is_some_and(|d| d.path.extension().is_some_and(|x| x == "rs"))
        {
            self.status = "No language service for this file".into();
            return;
        }
        if !self.ready {
            self.status = "Analyzer unavailable or starting".into();
            return;
        }
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let mut params = json!({"textDocument":{"uri":lsp::uri(&d.path)},"position":d.position()});
        match method {
            "rename" => params["newName"] = json!(self.rename),
            "references" => params["context"] = json!({"includeDeclaration":true}),
            "formatting" => params["options"] = json!({"tabSize":4,"insertSpaces":true}),
            _ => {}
        }
        let s = self.server.as_mut().unwrap();
        match s
            .sync(&self.docs)
            .and_then(|_| s.request(&format!("textDocument/{method}"), params.clone()))
        {
            Ok(id) => {
                self.pending = Some((
                    id,
                    method.into(),
                    self.docs.iter().map(|d| d.text.clone()).collect(),
                    params,
                    0,
                ));
                self.status = format!("Requesting {method}")
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    fn response(&mut self, m: Value) {
        if m["id"] == 1 && m["result"].is_object() {
            self.ready = true
        }
        if !self.pending.as_ref().is_some_and(|p| m["id"] == p.0) {
            return;
        }
        let (_, method, snap, params, retries) = self.pending.take().unwrap();
        if !snap.iter().eq(self.docs.iter().map(|d| &d.text)) {
            self.status = "Buffer changed. Retry request.".into();
            return;
        }
        if m["error"]["code"] == -32801 && retries < 4 {
            if let Some(s) = &mut self.server {
                if let Ok(id) = s.request(&format!("textDocument/{method}"), params.clone()) {
                    self.pending = Some((id, method, snap, params, retries + 1));
                    return;
                }
            }
        }
        let r = &m["result"];
        if r.is_null() {
            self.status = m["error"]["message"]
                .as_str()
                .unwrap_or("No result yet. Retry after indexing.")
                .into();
            return;
        }
        self.status = method.clone();
        if method == "completion" || method == "formatting" {
            let Some(d) = self.docs.get(self.active) else {
                return;
            };
            if params["textDocument"]["uri"] != lsp::uri(&d.path) {
                return;
            }
            if method == "completion" {
                let mut items = r["items"]
                    .as_array()
                    .or_else(|| r.as_array())
                    .cloned()
                    .unwrap_or_default();
                // Some servers return a plain insertText without a TextEdit.
                let pos = &params["position"];
                if let Some(end) = offset(&d.text, pos) {
                    let prefix = d.text[..end]
                        .chars()
                        .rev()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .map(char::len_utf16)
                        .sum::<usize>();
                    let mut start = pos.clone();
                    start["character"] = json!(pos["character"]
                        .as_u64()
                        .unwrap_or(0)
                        .saturating_sub(prefix as u64));
                    for item in &mut items {
                        if item["textEdit"].is_null() && item["insertTextFormat"] != 2 {
                            if let Some(insert) = item["insertText"]
                                .as_str()
                                .or_else(|| item["label"].as_str())
                            {
                                item["textEdit"] =
                                    json!({"range":{"start":start,"end":pos},"newText":insert})
                            }
                        }
                    }
                }
                self.completions = Some((d.path.clone(), d.text.clone(), items));
            } else if let Some(new) = edited(&d.text, r) {
                self.preview = vec![(d.path.clone(), d.text.clone(), new)];
            }
        } else if method == "rename" {
            self.preview.clear();
            let mut changes = r["changes"].as_object().cloned().unwrap_or_default();
            if let Some(entries) = r["documentChanges"].as_array() {
                for entry in entries {
                    let Some(uri) = entry["textDocument"]["uri"].as_str() else {
                        self.status = "File operations are unsupported".into();
                        return;
                    };
                    if changes
                        .insert(uri.to_owned(), entry["edits"].clone())
                        .is_some()
                    {
                        self.status = "Multiple edit batches for one file".into();
                        return;
                    }
                }
            }
            if !changes.is_empty() {
                let mut plan = vec![];
                for (u, edits) in &changes {
                    let Some(i) = lsp::path(u).and_then(|p| self.ensure(&p)) else {
                        self.status = "Cannot edit all affected files".into();
                        return;
                    };
                    let d = &self.docs[i];
                    let Some(new) = edited(&d.text, edits) else {
                        self.status = "Invalid edit".into();
                        return;
                    };
                    plan.push((d.path.clone(), d.text.clone(), new));
                }
                self.preview = plan;
            } else {
                self.status = "Unsupported workspace edit".into()
            }
        } else if matches!(
            method.as_str(),
            "definition" | "typeDefinition" | "implementation" | "references"
        ) {
            self.hits.clear();
            for loc in r
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(r))
            {
                if let Some(p) = loc["uri"].as_str().and_then(lsp::path) {
                    let line = loc["range"]["start"]["line"].as_u64().unwrap_or(0) as usize;
                    self.hits.push((p, line, method.clone()))
                }
            }
            if self.hits.len() == 1 {
                let (p, l, _) = self.hits[0].clone();
                self.open(p, l)
            } else {
                self.terminal_view = false;
                self.bottom = true;
                self.log.clear()
            }
        } else {
            self.terminal_view = false;
            self.bottom = true;
            self.hits.clear();
            self.log = r["contents"]["value"]
                .as_str()
                .or(r["contents"].as_str())
                .map(String::from)
                .unwrap_or_else(|| serde_json::to_string_pretty(r).unwrap());
        }
    }
    fn apply(&mut self, undo: bool) {
        let plan = if undo { &self.undo } else { &self.preview };
        for (p, old, new) in plan {
            if !self.docs.iter().any(|d| {
                d.path == *p
                    && !d.readonly
                    && !d.conflict
                    && d.text == *if undo { new } else { old }
            }) {
                self.status = "Edits are stale or read-only".into();
                return;
            }
        }
        for (p, old, new) in plan {
            self.docs
                .iter_mut()
                .find(|d| d.path == *p)
                .unwrap()
                .text
                .clone_from(if undo { old } else { new })
        }
        self.undo = std::mem::take(&mut self.preview);
        self.persist()
    }
    fn find(&mut self, project: bool, replace: bool) {
        if self.search.is_empty() {
            return;
        }
        let pattern = if self.regex {
            self.search.clone()
        } else {
            regex::escape(&self.search)
        };
        let re = match regex::RegexBuilder::new(&pattern)
            .case_insensitive(!self.case)
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        self.hits.clear();
        self.preview.clear();
        self.log.clear();
        self.terminal_view = false;
        self.bottom = true;
        let paths = if project {
            self.files.clone()
        } else {
            self.docs
                .get(self.active)
                .map(|d| vec![d.path.clone()])
                .unwrap_or_default()
        };
        for p in paths {
            let owned;
            let d = if let Some(d) = self.docs.iter().find(|d| d.path == p) {
                d
            } else {
                let Ok(doc) = Doc::load(&p) else { continue };
                owned = doc;
                &owned
            };
            if d.readonly {
                continue;
            }
            if replace && re.is_match(&d.text) {
                let new = if self.regex {
                    re.replace_all(&d.text, self.replace.as_str())
                } else {
                    re.replace_all(&d.text, regex::NoExpand(&self.replace))
                };
                self.preview.push((p, d.text.clone(), new.into_owned()))
            } else if !replace {
                for (line, t) in d.text.lines().enumerate() {
                    if re.is_match(t) {
                        self.hits
                            .push((p.clone(), line, t.chars().take(180).collect()));
                        if self.hits.len() == 1000 {
                            return;
                        }
                    }
                }
            }
        }
        for (p, _, _) in self.preview.clone() {
            self.ensure(&p);
        }
        self.status = format!(
            "{} matching lines · {} files to change",
            self.hits.len(),
            self.preview.len()
        );
    }
}
