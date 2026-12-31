use super::*;

pub struct Request {
    id: u64,
    method: String,
    snap: Vec<String>,
    params: Value,
    retries: u8,
}

#[derive(Default)]
pub(crate) struct LanguageService {
    pub analyzer: String,
    pub idle_server: Option<(String, lsp::Server)>,
    pub server: Option<lsp::Server>,
    pub ready: bool,
    pub pending: Option<Request>,
    pub completions: Option<(PathBuf, String, Vec<Value>)>,
    pub hits: Vec<Location>,
    pub documentation: String,
    pub rename: String,
    pub rename_open: bool,
}
impl Ide {
    pub(crate) fn service_config(&self) -> Option<&plugins::Info> {
        self.language().or_else(|| {
            self.tabs
                .docs
                .get(self.tabs.active)
                .filter(|d| d.path.ends_with("Cargo.toml"))
                .and_then(|_| self.cargo())
        })
    }
    pub(crate) fn service_name(&self) -> &str {
        self.service_config().map_or("", |l| l.language.as_str())
    }
    // Keep one initialized server warm when switching between languages.
    pub(crate) fn switch_language(&mut self) {
        if !self.workspace.trusted || self.service_name() == self.language.analyzer {
            return;
        }
        let reuse = self
            .language
            .idle_server
            .take()
            .filter(|(name, _)| name == self.service_name());
        if self.language.ready {
            self.language.idle_server = self
                .language
                .server
                .take()
                .map(|s| (self.language.analyzer.clone(), s));
        }
        if let Some((name, server)) = reuse {
            self.language.analyzer = name;
            self.language.server = Some(server);
            self.language.ready = true;
            self.language.pending = None;
            self.language.completions = None;
        } else {
            self.analyze()
        }
    }
    pub(crate) fn analyze(&mut self) {
        if !self.workspace.trusted {
            return;
        }
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        self.language.ready = false;
        self.language.pending = None;
        self.language.server = None;
        self.nav = Default::default();
        self.language.completions = None;
        self.language.analyzer = self.service_name().to_owned();
        if self.language.analyzer.is_empty() {
            return;
        }
        let Some(config) = self.service_config().cloned() else {
            return;
        };
        if config.server.is_empty() {
            return;
        }
        match lsp::Server::start(&root, config, &self.plugins.dir) {
            Ok(s) => self.language.server = Some(s),
            Err(e) => self.status = e.to_string(),
        }
    }
    pub(crate) fn ask(&mut self, method: &str) {
        if !self.workspace.trusted {
            self.workspace.confirm = true;
            return;
        }
        self.switch_language();
        if self.language().is_none() {
            self.status = "No language service for this file".into();
            return;
        }
        if !self.language.ready {
            self.status = "Analyzer unavailable or starting".into();
            return;
        }
        let Some(d) = self.tabs.docs.get(self.tabs.active) else {
            return;
        };
        let mut params = json!({"textDocument":{"uri":lsp::uri(&d.path)},"position":d.position()});
        match method {
            "workspace/symbol" => params = json!({"query":self.nav.query}),
            "codeAction" => {
                let position = d.position();
                params = json!({"textDocument":{"uri":lsp::uri(&d.path)},"range":{"start":position,"end":position},"context":{"diagnostics":[]}});
            }
            "rename" => params["newName"] = json!(self.language.rename),
            "references" => params["context"] = json!({"includeDeclaration":true}),
            "formatting" => params["options"] = json!({"tabSize":4,"insertSpaces":true}),
            _ => {}
        }
        let s = self.language.server.as_mut().unwrap();
        match s
            .sync(&self.tabs.docs)
            .and_then(|_| s.request(&navigation::wire_method(method), params.clone()))
        {
            Ok(id) => {
                self.language.pending = Some(Request {
                    id,
                    method: method.into(),
                    snap: self.tabs.docs.iter().map(|d| d.text.clone()).collect(),
                    params,
                    retries: 0,
                });
                self.status = format!("Requesting {method}")
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    fn response(&mut self, m: Value) {
        if m["id"] == 1 && m["result"].is_object() {
            self.language.ready = true
        }
        if !self
            .language
            .pending
            .as_ref()
            .is_some_and(|p| m["id"] == p.id)
        {
            return;
        }
        let Request {
            method,
            snap,
            params,
            retries,
            ..
        } = self.language.pending.take().unwrap();
        if !snap.iter().eq(self.tabs.docs.iter().map(|d| &d.text)) {
            self.status = "Buffer changed. Retry request.".into();
            return;
        }
        if m["error"]["code"] == -32801 && retries < 4 {
            if let Some(s) = &mut self.language.server {
                if let Ok(id) = s.request(&navigation::wire_method(&method), params.clone()) {
                    self.language.pending = Some(Request {
                        id,
                        method,
                        snap,
                        params,
                        retries: retries + 1,
                    });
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
            let Some(d) = self.tabs.docs.get(self.tabs.active) else {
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
                self.language.completions = Some((d.path.clone(), d.text.clone(), items));
            } else if let Some(new) = edited(&d.text, r) {
                self.edits.preview = vec![(d.path.clone(), d.text.clone(), new)];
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
            if let Some(server) = self.language.server.as_mut() {
                match server.request(request, params.clone()) {
                    Ok(id) => {
                        self.language.pending = Some(Request {
                            id,
                            method: request.into(),
                            snap,
                            params,
                            retries: 0,
                        })
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
        } else if method == "rename" {
            self.preview_edit(r)
        } else if navigation::is_location(&method) {
            self.show_locations(&method, r)
        } else {
            self.layout.panel = PanelTab::Docs;
            self.layout.bottom = true;
            self.language.documentation = navigation::documentation(r);
        }
    }

    pub fn poll_language(&mut self) {
        if let Some(s) = self.language.server.as_mut() {
            if self.language.ready && s.synced.elapsed() >= Duration::from_millis(450) {
                if let Err(e) = s.sync(&self.tabs.docs) {
                    self.status = e.to_string()
                }
            }
        }
        while let Some(s) = &mut self.language.server {
            match s.rx.try_recv() {
                Ok(m) => {
                    if let Err(e) = s.handle(&m) {
                        self.status = e.to_string();
                        self.language.server = None;
                        self.language.ready = false;
                        break;
                    }
                    self.response(m)
                }
                Err(TryRecvError::Disconnected) => {
                    self.status = format!(
                        "{} server exited · check installation and restart",
                        self.language.analyzer
                    );
                    self.language.server = None;
                    self.language.ready = false;
                    break;
                }
                _ => break,
            }
        }
    }
}
