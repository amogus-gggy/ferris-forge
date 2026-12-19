use super::*;
use std::io::Write;
const MINT: Color32 = Color32::from_rgb(47, 186, 157);
const ORANGE: Color32 = Color32::from_rgb(239, 146, 83);
fn highlight(ui: &Ui, s: &str, size: f32) -> std::sync::Arc<Galley> {
    static TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"//[^\n]*|#[^\n]*|"(?:\\.|[^"\\])*"|\b(fn|mut|let|self|pub|struct|enum|use|impl|mod|match|if|else|for|in|loop|return|const|async|await|trait|type|where|ref|true|false|unsafe|as|crate|super|move|while|static|dyn|[0-9]+)\b|\b[A-Z]\w*"#).unwrap()
    });
    let mut job = text::LayoutJob::default();
    let mut start = 0;
    let normal = ui.visuals().text_color();
    for m in TOKEN.find_iter(s) {
        job.append(
            &s[start..m.start()],
            0.,
            TextFormat::simple(FontId::monospace(size), normal),
        );
        let color = match m.as_str().as_bytes()[0] {
            b'/' | b'#' => Color32::from_rgb(123, 145, 157),
            b'"' => MINT,
            b'A'..=b'Z' => Color32::from_rgb(106, 157, 231),
            _ => ORANGE,
        };
        job.append(
            m.as_str(),
            0.,
            TextFormat::simple(FontId::monospace(size), color),
        );
        start = m.end()
    }
    job.append(
        &s[start..],
        0.,
        TextFormat::simple(FontId::monospace(size), normal),
    );
    ui.fonts(|f| f.layout_job(job))
}
impl Drop for Ide {
    fn drop(&mut self) {
        self.persist()
    }
}
impl eframe::App for Ide {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.draw(ctx)
    }
}
impl Ide {
    fn poll(&mut self) {
        if self.tick.elapsed() > Duration::from_secs(2) {
            self.tick = Instant::now();
            for d in &mut self.docs {
                if let Ok(fresh) = Doc::load(&d.path) {
                    if d.raw != fresh.raw {
                        if d.dirty() {
                            d.conflict = true
                        } else {
                            let cursor = d.cursor;
                            *d = fresh;
                            d.jump = Some(cursor)
                        }
                    }
                }
            }
            self.persist();
        }
        while let Some(s) = &mut self.server {
            match s.rx.try_recv() {
                Ok(m) => {
                    if let Err(e) = s.handle(&m) {
                        self.status = e.to_string();
                        self.server = None;
                        self.ready = false;
                        break;
                    }
                    self.response(m)
                }
                Err(TryRecvError::Disconnected) => {
                    self.status = "Analyzer exited · restart from Cargo".into();
                    self.server = None;
                    self.ready = false;
                    break;
                }
                _ => break,
            }
        }
        if let Some(task) = &mut self.task {
            for _ in 0..500 {
                match task.rx.try_recv() {
                    Ok(line) => {
                        if let Ok(v) = serde_json::from_str::<Value>(&line) {
                            if v["packages"].is_array() {
                                self.metadata = v;
                                self.target = 0;
                                self.log.push_str("Loaded workspace targets\n");
                                continue;
                            }
                            if let Some(msg) = v["message"]["rendered"].as_str() {
                                self.log.push_str(msg);
                                for span in v["message"]["spans"].as_array().into_iter().flatten() {
                                    if let Some(file) = span["file_name"].as_str() {
                                        self.hits.push((
                                            self.root.join(file),
                                            span["line_start"]
                                                .as_u64()
                                                .unwrap_or(1)
                                                .saturating_sub(1)
                                                as usize,
                                            v["message"]["message"].as_str().unwrap_or("").into(),
                                        ))
                                    }
                                }
                                continue;
                            }
                        }
                        self.log.push_str(&line);
                        self.log.push('\n')
                    }
                    Err(TryRecvError::Disconnected) => {
                        if let Ok(Some(code)) = task.child.try_wait() {
                            let status = if task.stopped {
                                "Stopped"
                            } else if !code.success() {
                                "Failed"
                            } else if self.log.contains("running 0 tests")
                                && !self.log.contains("test ...")
                                && self.last.iter().any(|s| s == "--exact")
                            {
                                "No matching test"
                            } else {
                                "Finished"
                            };
                            self.status =
                                format!("{status} · {:.2}s", task.start.elapsed().as_secs_f32());
                            self.task = None;
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
    fn draw(&mut self, ctx: &Context) {
        self.poll();
        if let Some(t) = &mut self.terminal {
            t.poll();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F12)) {
            self.toggle_terminal()
        }
        ctx.request_repaint_after(Duration::from_millis(
            if (self.bottom && self.terminal_view) || self.task.is_some() || self.pending.is_some()
            {
                60
            } else {
                500
            },
        ));
        chrome::theme(ctx, self.light);
        let hot = |mods, key| ctx.input_mut(|i| i.consume_key(mods, key));
        if hot(Modifiers::CTRL, Key::S) {
            self.save_all();
        }
        if hot(Modifiers::CTRL, Key::B) {
            self.ask("definition")
        }
        if hot(Modifiers::CTRL, Key::Space) {
            self.ask("completion")
        }
        if hot(Modifiers::CTRL | Modifiers::ALT, Key::L) {
            self.ask("formatting")
        }
        if hot(Modifiers::CTRL, Key::P) {
            self.ask("signatureHelp")
        }
        if hot(Modifiers::CTRL, Key::Q) {
            self.ask("hover")
        }
        if hot(Modifiers::ALT, Key::F7) {
            self.ask("references")
        }
        if hot(Modifiers::CTRL, Key::F) {
            self.tree = true;
            self.side = 2;
            self.focus_find = true
        }
        if hot(Modifiers::ALT, Key::Num1) {
            self.tree = !self.tree
        }
        if hot(Modifiers::CTRL, Key::F9) {
            self.exec("cargo build --message-format=json")
        }
        if hot(Modifiers::SHIFT, Key::F10) && !self.last.is_empty() {
            self.launch(self.last.clone())
        }
        if hot(Modifiers::CTRL, Key::F2) {
            if let Some(t) = &mut self.task {
                t.stop()
            }
        }
        self.chrome(ctx);
        if self.bottom {
            TopBottomPanel::bottom("output")
                .resizable(true)
                .default_height(240.)
                .show(ctx, |ui| {
                    if self.terminal_view {
                        self.shell_panel(ui);
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.strong("OUTPUT");
                        if ui.button("Terminal").clicked() {
                            self.toggle_terminal()
                        }
                        ui.monospace(self.last.join(" "));
                        if ui.button("Copy").clicked() {
                            ui.output_mut(|o| o.copied_text = self.log.clone())
                        }
                        if ui.button("×").clicked() {
                            self.bottom = false
                        }
                    });
                    if let Some(t) = &mut self.task {
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.input);
                            if ui.button("Send").clicked() {
                                if let Some(w) = &mut t.child.stdin {
                                    let _ = writeln!(w, "{}", self.input);
                                    self.input.clear()
                                }
                            }
                            if ui.button("EOF").clicked() {
                                t.child.stdin.take();
                            }
                        });
                    }
                    ScrollArea::both()
                        .stick_to_bottom(self.task.is_some())
                        .show(ui, |ui| {
                            let mut go = None;
                            for (p, line, label) in &self.hits {
                                if ui
                                    .link(format!(
                                        "{}:{}   {}",
                                        p.strip_prefix(&self.root).unwrap_or(p).display(),
                                        line + 1,
                                        label
                                    ))
                                    .clicked()
                                {
                                    go = Some((p.clone(), *line))
                                }
                            }
                            if let Some((p, line)) = go {
                                self.open(p, line)
                            }
                            ui.monospace(&self.log)
                        });
                });
        }
        self.panels(ctx);
        if self.confirm {
            Window::new("Trust this workspace?").collapsible(false).show(ctx,|ui|{
                ui.label(self.root.display().to_string());
                ui.label("Cargo, build scripts, macros and project tools can execute code with your permissions.");
                ui.label("Trust lasts until you switch projects or quit.");
                ui.horizontal(|ui|{
                    if ui.button("Trust and load").clicked(){
                        self.confirm=false;
                        self.trusted=true;
                        self.analyze();
                        let shell=self.bottom&&self.terminal_view;
                        self.exec("cargo metadata --no-deps --format-version 1");
                        if shell{self.toggle_terminal()}
                        self.cargo_open=true;self.side=0;
                        self.tree=ctx.screen_rect().width()>970.
                    }
                    if ui.button("Keep restricted").clicked(){self.confirm=false}
                });
            });
        }
        if let Some((path, old, items)) = &self.completions {
            let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
            Window::new("Completions").show(ctx, |ui| {
                if ui.button("Dismiss").clicked() {
                    close = true
                }
                ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                    for item in items {
                        if !item["textEdit"]["range"].is_object() {
                            continue;
                        }
                        if ui
                            .selectable_label(false, item["label"].as_str().unwrap_or(""))
                            .on_hover_text(item["detail"].as_str().unwrap_or(""))
                            .clicked()
                        {
                            let mut edits = vec![item["textEdit"].clone()];
                            if let Some(extra) = item["additionalTextEdits"].as_array() {
                                edits.extend(extra.iter().cloned())
                            }
                            if let Some(d) = self
                                .docs
                                .get_mut(self.active)
                                .filter(|d| d.path == *path && d.text == *old && !d.readonly)
                            {
                                if let Some(new) = edited(old, &Value::Array(edits)) {
                                    d.jump = Some(d.cursor.saturating_add_signed(
                                        new.chars().count() as isize - old.chars().count() as isize,
                                    ));
                                    d.text = new;
                                    self.focus_edit = true;
                                }
                            }
                            close = true;
                        }
                    }
                });
            });
            if close {
                self.completions = None
            }
        }
        if !self.preview.is_empty() {
            Window::new("Review changes")
                .default_width(680.)
                .show(ctx, |ui| {
                    ScrollArea::both().max_height(420.).show(ui, |ui| {
                        for (p, old, new) in &self.preview {
                            ui.strong(p.display().to_string());
                            ui.monospace(
                                similar::TextDiff::from_lines(old, new)
                                    .unified_diff()
                                    .to_string(),
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Apply to buffers").clicked() {
                            self.apply(false)
                        }
                        if ui.button("Cancel").clicked() {
                            self.preview.clear()
                        }
                    });
                });
        }
    }
}
impl Ide {
    pub fn sidebar(&mut self, ui: &mut Ui, side: usize) {
        ui.horizontal(|ui| {
            ui.strong(["Project", "Cargo", "Find", "Structure", "Git"][side]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("−").clicked() {
                    if side == 1 {
                        self.cargo_open = false
                    } else {
                        self.tree = false
                    }
                }
                if side == 0 && ui.button("↻").on_hover_text("Refresh").clicked() {
                    self.files = scan(&self.root)
                }
            });
        });
        ui.add_space(4.);
        ui.separator();
        ScrollArea::both()
            .id_salt(("sidebar", side))
            .show(ui, |ui| match side {
                0 => {
                    ui.horizontal(|ui| {
                        ui.strong(self.root.file_name().unwrap_or_default().to_string_lossy());
                        ui.weak(self.root.display().to_string());
                    });
                    let pick = tree(
                        ui,
                        &self.root,
                        &self.files,
                        self.docs.get(self.active).map(|d| d.path.as_path()),
                    );
                    if let Some(p) = pick {
                        self.open(p, 0)
                    }
                }
                1 => {
                    if !self.trusted {
                        ui.add_space(10.);
                        ui.label("Cargo requires workspace trust.");
                        if ui.button("Trust workspace…").clicked() {
                            self.confirm = true
                        }
                        return;
                    }
                    ui.menu_button("Workspace  ›", |ui| {
                        for (label, cmd) in [
                            (
                                "Reload workspace",
                                "cargo metadata --no-deps --format-version 1",
                            ),
                            ("Toolchain", "rustup show"),
                            ("Clippy", "cargo clippy --message-format=json"),
                            ("Format check", "cargo fmt --all -- --check"),
                            ("Documentation", "cargo doc --no-deps"),
                        ] {
                            if ui.button(label).clicked() {
                                self.exec(cmd)
                            }
                        }
                        if ui.button("Restart analyzer").clicked() {
                            self.analyze()
                        }
                    });
                    ui.separator();
                    let targets = run::targets(&self.metadata);
                    for group in targets.chunk_by(|a, b| a.0 == b.0) {
                        let pkg = &group[0].0;
                        CollapsingHeader::new(format!("📦  {pkg}"))
                            .id_salt(("pkg", pkg))
                            .default_open(true)
                            .show(ui, |ui| {
                                for (i, (_, k, n, p)) in
                                    targets.iter().enumerate().filter(|(_, t)| t.0 == *pkg)
                                {
                                    let row = ui.selectable_label(
                                        self.target == i,
                                        format!("{n}   ·   {k}"),
                                    );
                                    if row.clicked() {
                                        self.target = i;
                                        self.open(p.clone(), 0)
                                    }
                                    if row.double_clicked()
                                        && matches!(k.as_str(), "bin" | "example")
                                    {
                                        self.launch(run::args(&targets[i], None))
                                    }
                                }
                            });
                    }
                    if let Some(t) = targets.get(self.target) {
                        if matches!(t.1.as_str(), "bin" | "example") {
                            ui.label("Program arguments");
                            ui.text_edit_singleline(&mut self.extra);
                            if ui.button("▶ Run target").clicked() {
                                let mut a = run::args(t, None);
                                a.push("--".into());
                                a.extend(self.extra.split_whitespace().map(String::from));
                                self.launch(a)
                            }
                        }
                        if matches!(t.1.as_str(), "bin" | "lib" | "test" | "example") {
                            if ui.button("List tests").clicked() {
                                let mut a = run::args(t, Some(""));
                                a.extend(["--".into(), "--list".into()]);
                                self.launch(a)
                            }
                            if self.last.last().is_some_and(|a| a == "--list") {
                                for line in self.log.lines() {
                                    if let Some(name) = line.strip_suffix(": test") {
                                        if ui.link(name).clicked() {
                                            self.test = name.into()
                                        }
                                    }
                                }
                            }
                            ui.label("Exact test · blank for all");
                            ui.add(
                                TextEdit::singleline(&mut self.test).hint_text("tests::adds_two"),
                            );
                            let args = run::args(t, Some(self.test.trim()));
                            ui.monospace(args.join(" "));
                            if ui.button("▶ Test target").clicked() {
                                self.launch(args)
                            }
                        }
                    }
                }
                2 => {
                    ui.strong("SEARCH");
                    let f =
                        ui.add(TextEdit::singleline(&mut self.search).hint_text("Text or pattern"));
                    if self.focus_find {
                        f.request_focus();
                        self.focus_find = false
                    }
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.regex, "Regex");
                        ui.checkbox(&mut self.case, "Match case");
                    });
                    if ui.button("Find in file").clicked()
                        || (f.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        self.find(false, false)
                    }
                    if ui.button("Find in project").clicked() {
                        self.find(true, false)
                    }
                    ui.add(TextEdit::singleline(&mut self.replace).hint_text("Replace with"));
                    if ui.button("Preview file replacement").clicked() {
                        self.find(false, true)
                    }
                    if ui.button("Preview project replacement").clicked() {
                        self.find(true, true)
                    }
                }
                3 => {
                    let mut go = None;
                    if let Some(d) = self.docs.get(self.active) {
                        for (i, line) in d.text.lines().enumerate() {
                            if line.split_whitespace().any(|s| {
                                matches!(
                                    s,
                                    "fn" | "struct" | "trait" | "enum" | "impl" | "mod" | "type"
                                )
                            }) {
                                if ui.link(line.trim()).clicked() {
                                    go = Some((d.path.clone(), i))
                                }
                            }
                        }
                    }
                    if let Some((p, i)) = go {
                        self.open(p, i)
                    }
                }
                _ => {
                    for (label, cmd) in [
                        ("Changes", "git status --short --branch"),
                        ("Working tree", "git diff --no-ext-diff"),
                        ("Staged", "git diff --cached --no-ext-diff"),
                    ] {
                        if ui.button(label).clicked() {
                            self.exec(cmd)
                        }
                    }
                }
            });
    }
    pub fn editor(&mut self, ui: &mut Ui) {
        if self.docs.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(100.);
                ui.heading("RustyIDE");
                ui.label("Open a folder or select a project file");
            });
            return;
        }
        let mut close = None;
        ui.horizontal(|ui| {
            ui.menu_button("•••", |ui| {
                for (label, method) in [
                    ("Definition    Ctrl+B", "definition"),
                    ("Type", "typeDefinition"),
                    ("Implementations", "implementation"),
                    ("Usages    Alt+F7", "references"),
                    ("Docs    Ctrl+Q", "hover"),
                    ("Complete    Ctrl+Space", "completion"),
                    ("Format    Ctrl+Alt+L", "formatting"),
                ] {
                    if ui.button(label).clicked() {
                        self.ask(method);
                        ui.close_menu()
                    }
                }
                if ui.button("Rename    Shift+F6").clicked() {
                    self.rename_open = true;
                    ui.close_menu()
                }
                if !self.undo.is_empty() && ui.button("Undo group").clicked() {
                    self.apply(true);
                    ui.close_menu()
                }
            });
            ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, d) in self.docs.iter().enumerate() {
                        let name = format!(
                            "{}{}",
                            d.path.file_name().unwrap().to_string_lossy(),
                            if d.dirty() { " •" } else { "" }
                        );
                        if ui
                            .selectable_label(self.active == i, name)
                            .on_hover_text(d.path.display().to_string())
                            .clicked()
                        {
                            self.active = i;
                            self.focus_edit = true
                        }
                        if !d.dirty() && ui.small_button("×").clicked() {
                            close = Some(i)
                        }
                        ui.separator();
                    }
                });
            });
        });
        if let Some(i) = close {
            self.docs.remove(i);
            if i <= self.active {
                self.active = self.active.saturating_sub(1)
            }
            return;
        }
        if self.rename_open || ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F6)) {
            let focus = !self.rename_open;
            self.rename_open = true;
            ui.horizontal(|ui| {
                let r = ui.add(TextEdit::singleline(&mut self.rename).hint_text("New name"));
                if focus {
                    r.request_focus()
                }
                if (ui.button("Rename…").clicked()
                    || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))))
                    && !self.rename.is_empty()
                {
                    self.ask("rename");
                    self.rename_open = false
                }
                if ui.button("×").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.rename_open = false
                }
            });
        }
        let d = &mut self.docs[self.active];
        if d.readonly {
            ui.colored_label(ORANGE, "Read only · binary or invalid UTF-8");
        }
        if d.conflict {
            ui.colored_label(ORANGE, "Disk changed · save blocked");
            if let Ok(fresh) = Doc::load(&d.path) {
                ui.collapsing("Compare disk to buffer", |ui| {
                    ui.monospace(
                        similar::TextDiff::from_lines(&fresh.text, &d.text)
                            .unified_diff()
                            .to_string(),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button("Discard buffer and reload").clicked() {
                        *d = fresh
                    } else if !fresh.readonly && ui.button("Keep buffer over disk").clicked() {
                        d.base = fresh.base;
                        d.raw = fresh.raw;
                        d.conflict = false
                    }
                });
            }
        }
        ui.separator();
        let size = self.zoom;
        let height = ui.fonts(|f| f.row_height(&FontId::monospace(size)));
        let mut scroll = ScrollArea::both().id_salt(("editor", &d.path));
        if let Some(c) = d.jump {
            let line = d.text.chars().take(c).filter(|c| *c == '\n').count();
            scroll = scroll.vertical_scroll_offset(line.saturating_sub(5) as f32 * height)
        }
        scroll.show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let count = d.text.matches('\n').count() + 1;
                let gutter = ((count.to_string().len() + 2) as f32 * size * 0.65).max(55.);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(gutter, height * count as f32), Sense::hover());
                let first = ((ui.clip_rect().top() - rect.top()) / height) as usize;
                let last = ((ui.clip_rect().bottom() - rect.top()) / height) as usize;
                let current = d.text.chars().take(d.cursor).filter(|c| *c == '\n').count();
                let y = rect.top() + current as f32 * height;
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(rect.left(), y), vec2(ui.clip_rect().width(), height)),
                    0.,
                    ui.visuals().faint_bg_color,
                );
                ui.painter().vline(
                    rect.right(),
                    rect.y_range(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                for n in first..=last.min(count - 1) {
                    ui.painter().text(
                        rect.right_top() + vec2(-6., height * n as f32),
                        Align2::RIGHT_TOP,
                        n + 1,
                        FontId::monospace(size),
                        if n == current {
                            ui.visuals().text_color()
                        } else {
                            Color32::from_rgb(92, 106, 128)
                        },
                    );
                }
                let id = ui.make_persistent_id(&d.path);
                let mut out = TextEdit::multiline(&mut d.text)
                    .id(id)
                    .font(FontId::monospace(size))
                    .code_editor()
                    .lock_focus(true)
                    .frame(false)
                    .interactive(!d.readonly)
                    .desired_width(ui.available_width().max(400.))
                    .desired_rows(30)
                    .layouter(&mut |ui, s, _| highlight(ui, s, size))
                    .show(ui);
                if self.focus_edit {
                    out.response.request_focus();
                    self.focus_edit = false
                }
                if let Some(c) = d.jump.take() {
                    d.cursor = c.min(d.text.chars().count());
                    out.state
                        .cursor
                        .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(
                            d.cursor,
                        ))));
                    out.state.store(ui.ctx(), id)
                } else if let Some(range) = out.cursor_range {
                    d.cursor = range.primary.ccursor.index
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, Ide) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (p,t) in [
("Cargo.toml","[workspace]\nmembers=['math','app']\nresolver='2'\n"),
("math/Cargo.toml","[package]\nname='math'\nversion='0.1.0'\nedition='2021'\n"),
("math/src/lib.rs","pub fn triple(x:i32)->i32{x*3}\n"),
("app/Cargo.toml","[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nmath={path='../math'}\n"),
("app/src/lib.rs","pub fn value()->i32{math::triple(2)}\n#[test] fn selected(){assert_eq!(value(),6)}\n#[test] fn other(){panic!()}\n"),
]{
let path=root.join(p);fs::create_dir_all(path.parent().unwrap()).unwrap();fs::write(path,t).unwrap()
}
        let mut ide = Ide::new(root.into());
        ide.state = root.join("session.json");
        ide.open(root.join("app/src/lib.rs"), 0);
        (dir, ide)
    }
    #[test]
    fn recovery_blocks_external_overwrite() {
        let (_dir, mut ide) = setup();
        let path = ide.docs[ide.active].path.clone();
        ide.docs[ide.active].text.push_str("// draft");
        ide.persist();
        fs::write(&path, "// changed externally").unwrap();
        let mut reopened = Ide::restore(ide.root.clone(), ide.root.clone(), ide.state.clone());
        assert!(reopened.docs[reopened.active].text.ends_with("// draft"));
        assert!(!reopened.save_all());
        assert_eq!(fs::read_to_string(path).unwrap(), "// changed externally");
    }
    #[test]
    fn headless_ui_and_restricted_mode() {
        let (_dir, mut ide) = setup();
        let ctx = Context::default();
        chrome::install_fonts(&ctx);
        for (n, width) in [(0, 1920.), (2, 1280.), (3, 940.), (4, 680.), (0, 800.)] {
            ide.side = n;
            ide.light = n == 3;
            ide.tree = width != 800.;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 820.))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| ide.draw(ctx));
            assert!(!output.shapes.is_empty());
            ctx.fonts(|fonts| {
                assert!(fonts.has_glyphs(&FontId::monospace(15.), "Привет, Rust!"));
                let missing: String = "Проект☰⚙•📦📁↻=−›"
                    .chars()
                    .filter(|c| !fonts.has_glyph(&FontId::proportional(13.), *c))
                    .collect();
                assert!(missing.is_empty(), "{missing}");
            });
        }
        ide.exec("cargo build");
        ide.analyze();
        ide.toggle_terminal();
        assert!(ide.confirm && ide.terminal.is_none());
        assert!(ide.task.is_none() && ide.server.is_none());
        ide.search = "triple".into();
        ide.replace = "new_name".into();
        ide.find(true, true);
        assert_eq!(ide.preview.len(), 2);
        ide.apply(false);
        assert_eq!(ide.docs.iter().filter(|d| d.dirty()).count(), 2);
        ide.apply(true);
        assert!(ide.docs.iter().all(|d| !d.dirty()));
    }
    fn wait(ide: &mut Ide, done: impl Fn(&Ide) -> bool) {
        let start = Instant::now();
        while !done(ide) {
            ide.poll();
            assert!(start.elapsed().as_secs() < 60, "{} {}", ide.status, ide.log);
            std::thread::sleep(Duration::from_millis(50))
        }
    }
    #[test]
    #[ignore = "uses installed rust-analyzer and Cargo"]
    fn cross_crate() {
        let (_dir, mut ide) = setup();
        ide.trusted = true;
        ide.analyze();
        wait(&mut ide, |i| i.ready);
        let start = Instant::now();
        loop {
            ide.docs[ide.active].cursor = 28;
            ide.ask("definition");
            wait(&mut ide, |i| i.pending.is_none());
            if ide.docs[ide.active].path.ends_with("math/src/lib.rs") {
                break;
            }
            assert!(
                start.elapsed().as_secs() < 45,
                "{} {:?}",
                ide.status,
                ide.hits
            );
            std::thread::sleep(Duration::from_millis(300))
        }
        ide.docs[ide.active].cursor = 9;
        ide.rename = "three_times".into();
        ide.ask("rename");
        wait(&mut ide, |i| i.pending.is_none());
        assert_eq!(ide.preview.len(), 2, "{}", ide.status);
        ide.apply(false);
        assert!(ide.save_all());
        ide.exec("cargo metadata --no-deps --format-version 1");
        wait(&mut ide, |i| i.task.is_none());
        let t = run::targets(&ide.metadata)
            .into_iter()
            .find(|t| t.0 == "app")
            .expect(&ide.log);
        ide.exec("cargo build --message-format=json");
        wait(&mut ide, |i| i.task.is_none());
        assert!(ide.status.starts_with("Finished"), "{}", ide.log);
        ide.launch(run::args(&t, Some("selected")));
        for i in 0..2 {
            if i == 1 {
                ide.launch(ide.last.clone())
            }
            wait(&mut ide, |i| i.task.is_none());
            assert!(
                ide.log.contains("1 passed") && ide.log.contains("1 filtered out"),
                "{}",
                ide.log
            )
        }
    }
}

fn tree(ui: &mut Ui, root: &Path, files: &[PathBuf], active: Option<&Path>) -> Option<PathBuf> {
    let mut pick = None;
    let mut folders = std::collections::BTreeMap::<PathBuf, Vec<PathBuf>>::new();
    for p in files {
        if p.parent() != Some(root) {
            if let Some(name) = p.strip_prefix(root).ok()?.components().next() {
                folders.entry(root.join(name)).or_default().push(p.clone())
            }
        }
    }
    for (folder, children) in folders {
        CollapsingHeader::new(format!("📁  {}", folder.file_name()?.to_string_lossy()))
            .id_salt(&folder)
            .default_open(folder.ends_with("src") || active.is_some_and(|p| p.starts_with(&folder)))
            .show(ui, |ui| {
                if let Some(child) = tree(ui, &folder, &children, active) {
                    pick = Some(child)
                }
            });
    }
    for p in files.iter().filter(|p| p.parent() == Some(root)) {
        let (mark, color) = match p.extension().and_then(|e| e.to_str()) {
            Some("rs") => ("R", ORANGE),
            Some("toml" | "lock") => ("📦", ORANGE),
            Some("md") => ("M", Color32::from_rgb(98, 151, 239)),
            _ => ("=", ui.visuals().weak_text_color()),
        };
        let name = p.file_name()?.to_string_lossy();
        if ui
            .horizontal(|ui| {
                ui.add_space(15.);
                ui.colored_label(color, RichText::new(mark).monospace());
                ui.selectable_label(active == Some(p), name).clicked()
            })
            .inner
        {
            pick = Some(p.clone())
        }
    }
    pick
}
