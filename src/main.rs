#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod chrome;
mod editor;
mod explorer;
mod files;
mod git;
mod icons;
mod lsp;
mod navigation;
mod pairs;
mod plugins;
mod project;
mod remote;
mod run;
mod search;
mod settings;
mod terminal;
mod transport;
mod ui;
mod wasm;
mod watch;
mod workspace;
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
    if let Some(ok) = remote::askpass() {
        std::process::exit(if ok { 0 } else { 1 });
    }
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let client = path.as_deref() == Some(Path::new("--forge-client"));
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
            if client {
                return Ok(Box::new(transport::Client::start(cc.egui_ctx.clone())?));
            }
            let mut ide = Ide::new(path);
            if let Ok(exe) = std::env::current_exe() {
                ide.plugins = plugins::Plugins::start(exe.with_file_name("plugins"));
            }
            Ok(Box::new(ide))
        }),
    )
}
fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", APP_NAME, APP_NAME)
        .expect("No local application data directory")
        .data_local_dir()
        .to_path_buf()
}
fn command(tool: &str, root: &Path) -> Command {
    #[cfg(unix)]
    let tool = if tool == "python"
        && !std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .any(|dir| dir.join("python").is_file())
    {
        "python3"
    } else {
        tool
    };
    let mut c = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c.current_dir(root);
    c
}
type Change = (PathBuf, String, String);
type Location = (PathBuf, usize, usize, String);
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PanelTab {
    Output,
    Search,
    Locations,
    Docs,
    Terminal,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseTarget {
    Project,
    Window,
}
struct ClosePrompt {
    target: CloseTarget,
    error: Option<String>,
}
struct Ide {
    remote: remote::Launcher,
    plugins: plugins::Plugins,
    analyzer: String,
    idle_server: Option<(String, lsp::Server)>,
    root: Option<PathBuf>,
    watcher: Option<watch::Watcher>,
    close_requested: bool,
    close_prompt: Option<ClosePrompt>,
    recent_path: PathBuf,
    recents: Vec<PathBuf>,
    files: Vec<PathBuf>,
    project: project::Project,
    git: git::Git,
    settings: settings::Settings,
    docs: Vec<Doc>,
    detached: Vec<Value>,
    active: usize,
    history: Vec<(PathBuf, usize)>,
    closed_tabs: Vec<(PathBuf, usize)>,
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
    matches: search::Matches,
    nav: navigation::Navigation,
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
    panel: PanelTab,
    build_links: Vec<Location>,
    search_results: Vec<Location>,
    documentation: String,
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
    fn dirty_paths(&self) -> Vec<PathBuf> {
        self.docs
            .iter()
            .filter(|d| d.dirty())
            .map(|d| d.path.clone())
            .collect()
    }
    pub fn close_project(&mut self) {
        if self.dirty_paths().is_empty() {
            self.close_requested = true;
        } else {
            self.close_prompt = Some(ClosePrompt {
                target: CloseTarget::Project,
                error: None,
            });
        }
    }
    fn cancel_close(&mut self, ctx: &Context) {
        self.close_prompt = None;
        self.close_requested = false;
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    }
    fn finish_close(&mut self, ctx: &Context, target: CloseTarget) {
        self.close_prompt = None;
        match target {
            CloseTarget::Project => self.close_requested = true,
            CloseTarget::Window => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }
    fn save_and_close(&mut self, ctx: &Context, close: bool) {
        let Some(prompt) = self.close_prompt.as_ref() else {
            return;
        };
        let target = prompt.target;
        if !self.save_all() {
            let error = self.status.clone();
            if let Some(prompt) = self.close_prompt.as_mut() {
                prompt.error = Some(error);
            }
            return;
        }
        if close {
            self.finish_close(ctx, target);
        } else {
            self.cancel_close(ctx);
        }
    }
    fn close_request(&mut self, ctx: &Context) {
        if self.close_prompt.is_none() && !self.dirty_paths().is_empty() {
            self.close_prompt = Some(ClosePrompt {
                target: CloseTarget::Window,
                error: None,
            });
        }
        if self.close_prompt.is_some() || !self.checkpoint() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }
    fn snapshot(&self) -> Value {
        let root = self.root_path();
        let tabs = self
            .docs
            .iter()
            .filter(|d| d.path.starts_with(root))
            .map(|d| {
                json!({
                    "path":d.path,
                    "draft":d.dirty().then_some(&d.text),
                    "base":d.dirty().then_some(&d.base),
                    "conflict":d.conflict
                })
            })
            .chain(self.detached.iter().cloned())
            .collect::<Vec<_>>();
        json!({"command":self.run_choice,"cargo":self.cargo_open,"active":self.active,"tree":self.tree,"light":self.light,"zoom":self.zoom,"tabs":tabs})
    }
    fn persist(&mut self) {
        self.checkpoint();
    }
    fn checkpoint(&mut self) -> bool {
        if self.remote.session.is_some() {
            return true;
        }
        if self.root.is_none() {
            return true;
        }
        if let Err(e) = fs::create_dir_all(self.state.parent().unwrap())
            .and_then(|_| atomic(&self.state, self.snapshot().to_string().as_bytes()))
        {
            self.status = format!("Recovery write failed: {e}");
            return false;
        }
        true
    }
    fn save_detached(&mut self, index: usize, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let text = self.detached[index]["draft"].as_str().unwrap();
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
        self.detached.remove(index);
        self.persist();
        Ok(())
    }
    fn ensure(&mut self, p: &Path) -> Option<usize> {
        if self.remote.session.is_some() {
            return self.docs.iter().position(|d| d.path == p);
        }
        let p = p.canonicalize().ok()?;
        let inside = p.starts_with(self.root_path());
        if !inside {
            self.status = "Outside workspace".into();
            return None;
        }
        if let Some(i) = self.docs.iter().position(|d| d.path == p) {
            return Some(i);
        }
        match Doc::load(&p) {
            Ok(d) => {
                self.closed_tabs.retain(|(path, _)| *path != p);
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
        if self.remote.session.is_some() && !self.docs.iter().any(|d| d.path == path) {
            self.remote_read(&path, cursor, 0, "offset");
            return;
        }
        let Some(i) = self.source_index(&path) else {
            return;
        };
        if let Some(old) = self.docs.get(self.active) {
            let dest = if forward {
                &mut self.history
            } else {
                &mut self.forward
            };
            dest.push((old.path.clone(), old.cursor));
        }
        self.active = i;
        self.docs[i].cursor = cursor;
        self.docs[i].jump = Some(cursor);
        self.focus_edit = true;
    }
    fn open(&mut self, p: PathBuf, line: usize) {
        if self.remote.session.is_some() && !self.docs.iter().any(|d| d.path == p) {
            self.remote_read(&p, line, 0, "open");
            return;
        }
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
        if self.remote.session.is_some() {
            return self.remote_save(None);
        }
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
        let save = plugin
            || args[0] == "cargo"
                && args.get(1).is_some_and(|s| {
                    matches!(
                        s.as_str(),
                        "build" | "check" | "clippy" | "test" | "run" | "doc"
                    )
                });
        if save && self.remote.session.is_some() && !self.remote_save(Some((args.clone(), plugin)))
        {
            return;
        }
        if save && self.remote.session.is_none() && !self.save_all() {
            return;
        }
        let Some(root) = self.root.clone() else {
            self.status = "Open a project first".into();
            return;
        };
        self.panel = PanelTab::Output;
        self.bottom = true;
        self.log.clear();
        self.build_links.clear();
        self.plugins.last_task = plugin;
        self.last = args;
        match run::Task::start(&root, &self.last) {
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
    fn service_config(&self) -> Option<&plugins::Info> {
        self.language().or_else(|| {
            self.docs
                .get(self.active)
                .filter(|d| d.path.ends_with("Cargo.toml"))
                .and_then(|_| self.cargo())
        })
    }
    fn service_name(&self) -> &str {
        self.service_config().map_or("", |l| l.language.as_str())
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
        let Some(root) = self.root.clone() else {
            return;
        };
        self.ready = false;
        self.pending = None;
        self.server = None;
        self.nav = Default::default();
        self.completions = None;
        self.analyzer = self.service_name().to_owned();
        if self.analyzer.is_empty() {
            return;
        }
        let Some(config) = self.service_config().cloned() else {
            return;
        };
        if config.server.is_empty() {
            return;
        }
        match lsp::Server::start(&root, config, &self.plugins.dir) {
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
        if self.language().is_none() {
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
            "workspace/symbol" => params = json!({"query":self.nav.query}),
            "codeAction" => {
                let position = d.position();
                params = json!({"textDocument":{"uri":lsp::uri(&d.path)},"range":{"start":position,"end":position},"context":{"diagnostics":[]}});
            }
            "rename" => params["newName"] = json!(self.rename),
            "references" => params["context"] = json!({"includeDeclaration":true}),
            "formatting" => params["options"] = json!({"tabSize":4,"insertSpaces":true}),
            _ => {}
        }
        let s = self.server.as_mut().unwrap();
        match s
            .sync(&self.docs)
            .and_then(|_| s.request(&navigation::wire_method(method), params.clone()))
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
                if let Ok(id) = s.request(&navigation::wire_method(&method), params.clone()) {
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
        } else if method == "codeAction" {
            self.nav.actions = r
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| a["edit"].is_object() && a["disabled"].is_null())
                .cloned()
                .collect();
            self.nav.action_snapshot = snap;
            if self.nav.actions.is_empty() {
                self.status = "No applicable text edits at the cursor".into()
            }
        } else if matches!(method.as_str(), "callers" | "callees") {
            let Some(item) = r.get(0) else {
                self.status = "No function found here".into();
                return;
            };
            let request = if method == "callers" {
                "callHierarchy/incomingCalls"
            } else {
                "callHierarchy/outgoingCalls"
            };
            let params = json!({"item":item});
            if let Some(server) = self.server.as_mut() {
                match server.request(request, params.clone()) {
                    Ok(id) => self.pending = Some((id, request.into(), snap, params, 0)),
                    Err(e) => self.status = e.to_string(),
                }
            }
        } else if method == "rename" {
            self.preview_edit(r)
        } else if navigation::is_location(&method) {
            self.show_locations(&method, r)
        } else {
            self.panel = PanelTab::Docs;
            self.bottom = true;
            self.documentation = navigation::documentation(r);
        }
    }
    fn preview_edit(&mut self, r: &Value) {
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
                if let Some(path) = lsp::path(u) {
                    if self.remote.session.is_some()
                        && self.files.contains(&path)
                        && !self.docs.iter().any(|d| d.path == path)
                    {
                        self.remote.session.as_mut().unwrap().edit = Some(r.clone());
                        self.remote_read(&path, 0, 0, "edit");
                        return;
                    }
                }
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
}
