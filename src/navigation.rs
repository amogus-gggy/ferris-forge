use super::*;
#[derive(Default)]
pub struct Navigation {
    mode: &'static str,
    pub query: String,
    pub actions: Vec<Value>,
    pub action_snapshot: Vec<String>,
    focus: bool,
    pub(super) peek: Option<(Location, String)>,
}
impl Navigation {
    #[cfg(test)]
    pub fn preview_text(&self) -> Option<&str> {
        self.peek.as_ref().map(|(_, s)| s.as_str())
    }
    pub fn prompt(&mut self, mode: &'static str) {
        self.mode = mode;
        self.query.clear();
        self.focus = true;
    }
}
pub fn wire_method(method: &str) -> String {
    match method {
        "callers" | "callees" => "textDocument/prepareCallHierarchy".into(),
        "peek" => "textDocument/definition".into(),
        name if name.contains('/') => name.into(),
        _ => format!("textDocument/{method}"),
    }
}
pub fn is_location(method: &str) -> bool {
    matches!(
        method,
        "definition"
            | "typeDefinition"
            | "implementation"
            | "references"
            | "peek"
            | "workspace/symbol"
            | "callHierarchy/incomingCalls"
            | "callHierarchy/outgoingCalls"
            | "rust-analyzer/parentModule"
    )
}
pub fn documentation(r: &Value) -> String {
    if let Some(signatures) = r["signatures"].as_array() {
        return signatures
            .iter()
            .filter_map(|s| s["label"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(contents) = r["contents"].as_array() {
        return contents
            .iter()
            .filter_map(|s| s.as_str().or_else(|| s["value"].as_str()))
            .collect::<Vec<_>>()
            .join("\n\n");
    }
    r["expansion"]
        .as_str()
        .or_else(|| r.as_str())
        .or_else(|| r["contents"]["value"].as_str())
        .or_else(|| r["contents"].as_str())
        .map(String::from)
        .unwrap_or_else(|| serde_json::to_string_pretty(r).unwrap())
}
fn location(item: &Value, method: &str) -> Option<Location> {
    let item = item.get("from").or_else(|| item.get("to")).unwrap_or(item);
    let loc = if item["location"].is_object() {
        &item["location"]
    } else {
        item
    };
    let path = lsp::path(loc["uri"].as_str().or_else(|| loc["targetUri"].as_str())?)?;
    let start = loc
        .pointer("/targetSelectionRange/start")
        .or_else(|| loc.pointer("/selectionRange/start"))
        .or_else(|| loc.pointer("/range/start"))
        .or_else(|| loc.pointer("/targetRange/start"))?;
    Some((
        path,
        start["line"].as_u64()? as usize,
        start["character"].as_u64()? as usize,
        item["name"].as_str().unwrap_or(method).into(),
    ))
}
impl Ide {
    // External sources are only opened by explicit navigation in trusted workspaces.
    // They never pass through ensure(), which is also used for edits and recovery.
    fn external_source(&self, p: &Path) -> bool {
        self.workspace.trusted && self.cargo().is_some() && p.extension().is_some_and(|e| e == "rs")
    }
    pub fn source_index(&mut self, p: &Path) -> Option<usize> {
        if self.remote.session.is_some() {
            return self.ensure(p);
        }
        let path = p.canonicalize().ok()?;
        if path.starts_with(self.root_path()) {
            return self.ensure(&path);
        }
        if !self.external_source(&path) {
            self.status = "Outside workspace".into();
            return None;
        }
        if let Some(i) = self.tabs.docs.iter().position(|d| d.path == path) {
            return Some(i);
        }
        let mut doc = Doc::load(&path).ok()?;
        doc.readonly = true;
        self.tabs.closed_tabs.retain(|(p, _)| *p != path);
        self.tabs.docs.push(doc);
        Some(self.tabs.docs.len() - 1)
    }
    pub fn go_to(&mut self, path: PathBuf, line: usize, column: usize) {
        if self.remote.session.is_some() && !self.tabs.docs.iter().any(|d| d.path == path) {
            self.remote_read(&path, line, column, "open");
            return;
        }
        let Some(index) = self.source_index(&path) else {
            return;
        };
        let d = &self.tabs.docs[index];
        let position = json!({"line":line,"character":column});
        let Some(byte) = offset(&d.text, &position) else {
            self.status = "Location has changed".into();
            return;
        };
        let cursor = d.text[..byte].chars().count();
        if let Some(old) = self.tabs.docs.get(self.tabs.active) {
            self.tabs.history.push((old.path.clone(), old.cursor));
        }
        self.tabs.forward.clear();
        self.tabs.active = index;
        let d = &mut self.tabs.docs[index];
        d.cursor = cursor;
        d.jump = Some(cursor);
        self.tabs.focus = true;
    }
    pub fn show_locations(&mut self, method: &str, result: &Value) {
        let mut hits = Vec::new();
        for item in result
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(result))
        {
            if let Some(mut hit) = location(item, method) {
                if let Some(d) = self.tabs.docs.iter().find(|d| d.path == hit.0) {
                    if let Some(source) = d.text.lines().nth(hit.1) {
                        hit.3 = source.trim().chars().take(160).collect()
                    }
                }
                hits.push(hit)
            }
        }
        hits.dedup();
        self.language.hits = hits;
        self.status = format!("{} locations", self.language.hits.len());
        if self.language.hits.is_empty() {
            return;
        }
        if self.language.hits.len() == 1
            && method != "references"
            && !method.starts_with("callHierarchy/")
        {
            let hit = self.language.hits[0].clone();
            if method == "peek" {
                if !hit.0.starts_with(self.root_path()) && !self.external_source(&hit.0) {
                    return;
                }
                let source = self
                    .tabs
                    .docs
                    .iter()
                    .find(|d| d.path == hit.0)
                    .map(|d| d.text.clone())
                    .or_else(|| {
                        if transport::active() {
                            None
                        } else {
                            Doc::load(&hit.0).ok().map(|d| d.text)
                        }
                    });
                if source.is_none() && self.remote.session.is_some() {
                    self.remote_read(&hit.0, hit.1, hit.2, "peek");
                    return;
                }
                if let Some(source) = source {
                    let snippet = source
                        .lines()
                        .enumerate()
                        .skip(hit.1.saturating_sub(2))
                        .take(19)
                        .map(|(i, line)| format!("{:>4}  {}", i + 1, line))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.nav.peek = Some((hit, snippet));
                }
            } else {
                self.go_to(hit.0, hit.1, hit.2)
            }
        } else {
            self.layout.panel = PanelTab::Locations;
            self.layout.bottom = true;
        }
    }
    fn local_navigation(&mut self, ctx: &Context) {
        let structure = self.nav.mode == "Structure";
        let mut open = true;
        let mut selection = None;
        let mut results = Vec::new();
        Window::new(if structure {
            "File structure"
        } else {
            "Go to file"
        })
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_TOP, vec2(0., 80.))
        .show(ctx, |ui| {
            let field = ui.add(
                TextEdit::singleline(&mut self.nav.query)
                    .desired_width(515.)
                    .hint_text(if structure {
                        "Filter symbols"
                    } else {
                        "Filter by path or filename"
                    }),
            );
            if std::mem::take(&mut self.nav.focus) {
                field.request_focus()
            }
            let query = self.nav.query.to_lowercase();
            if structure {
                if let (Some(d), Some(lang)) =
                    (self.tabs.docs.get(self.tabs.active), self.language())
                {
                    for (line, source) in d.text.lines().enumerate() {
                        let mut words = source.split_whitespace();
                        if words
                            .find(|s| lang.symbols.iter().any(|k| k == *s))
                            .is_none()
                        {
                            continue;
                        }
                        if let Some(word) = words.next() {
                            if !word.to_lowercase().contains(&query) {
                                continue;
                            }
                            let column = source[..source.find(word).unwrap_or(0)]
                                .encode_utf16()
                                .count();
                            results.push((d.path.clone(), line, column, source.trim().to_owned()));
                        }
                    }
                }
            } else {
                for path in &self.workspace.files {
                    let name = path
                        .strip_prefix(self.root_path())
                        .unwrap_or(path)
                        .to_string_lossy();
                    if name.to_lowercase().contains(&query) {
                        results.push((path.clone(), 0, 0, name.into_owned()));
                        if results.len() == 250 {
                            break;
                        }
                    }
                }
            }
            if results.is_empty() {
                ui.weak("No matches");
            }
            ScrollArea::vertical().max_height(315.).show(ui, |ui| {
                for (index, (_, _, _, label)) in results.iter().enumerate() {
                    if ui.selectable_label(index == 0, label).clicked() {
                        selection = Some(index)
                    }
                }
            });
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                selection = Some(0)
            }
        });
        if let Some((path, line, col, _)) = selection.and_then(|i| results.get(i)) {
            self.go_to(path.clone(), *line, *col);
            open = false;
        }
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.nav.mode = ""
        }
    }
    pub fn navigation_window(&mut self, ctx: &Context) {
        if matches!(self.nav.mode, "Structure" | "File") {
            self.local_navigation(ctx);
            return;
        }
        if !self.nav.actions.is_empty() {
            let mut open = true;
            let mut selected = None;
            Window::new("Quick fixes and refactorings")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ScrollArea::vertical().max_height(360.).show(ui, |ui| {
                        for action in &self.nav.actions {
                            if ui
                                .selectable_label(
                                    false,
                                    action["title"].as_str().unwrap_or("Review edit"),
                                )
                                .clicked()
                            {
                                selected = Some(action["edit"].clone())
                            }
                        }
                    });
                });
            if let Some(edit) = selected {
                if self
                    .nav
                    .action_snapshot
                    .iter()
                    .eq(self.tabs.docs.iter().map(|d| &d.text))
                {
                    self.preview_edit(&edit)
                } else {
                    self.status = "Buffer changed. Request actions again.".into()
                }
                open = false
            }
            if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.nav.actions.clear();
                self.nav.action_snapshot.clear();
            }
        }
        if !self.nav.mode.is_empty() {
            let mut open = true;
            let mode = self.nav.mode;
            let mut submit = false;
            Window::new(format!("Go to {}", mode))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_TOP, vec2(0., 85.))
                .show(ctx, |ui| {
                    let hint = if mode == "Line" {
                        "Line or line:column"
                    } else {
                        "Function, type or constant"
                    };
                    let query = ui.add(
                        TextEdit::singleline(&mut self.nav.query)
                            .desired_width(390.)
                            .hint_text(hint),
                    );
                    if std::mem::take(&mut self.nav.focus) {
                        query.request_focus()
                    }
                    submit = ui.button("Go").clicked()
                        || query.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
            if submit {
                if mode == "Symbol" {
                    self.ask("workspace/symbol")
                } else if let Some(d) = self.tabs.docs.get(self.tabs.active) {
                    let mut parts = self.nav.query.trim().split(':');
                    let line = parts.next().and_then(|s| s.parse::<usize>().ok());
                    let col = parts.next().unwrap_or("1").parse::<usize>().ok();
                    if let (Some(l), Some(c)) = (line, col) {
                        self.go_to(d.path.clone(), l.saturating_sub(1), c.saturating_sub(1))
                    }
                }
            }
            if !open || submit || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.nav.mode = ""
            }
        }
        if let Some(((path, line, col, _), source)) = &self.nav.peek {
            let mut open = true;
            let mut go = false;
            Window::new("Quick definition")
                .open(&mut open)
                .default_width(670.)
                .show(ctx, |ui| {
                    go = ui
                        .link(format!("{}:{}", chrome::display_path(path), line + 1))
                        .clicked();
                    ScrollArea::both().max_height(430.).show(ui, |ui| {
                        ui.monospace(source);
                    });
                });
            if go {
                self.go_to(path.clone(), *line, *col)
            }
            if !open || go || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.nav.peek = None
            }
        }
    }
}
