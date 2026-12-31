use super::*;
use chrome::{action, display_path, heading, muted, popup, strip, text_at, tone, tool};
use icons::{draw, file_icon, file_mark, Icon};
use std::collections::BTreeMap;

fn row(
    ui: &mut Ui,
    depth: usize,
    icon: Icon,
    name: &str,
    detail: &str,
    selected: bool,
    open: Option<bool>,
) -> Response {
    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
    let r = rect.shrink2(vec2(5., 0.));
    if selected || res.hovered() || res.has_focus() {
        let bg = if selected {
            tone(ui, 0x343840, 0xdce6f8)
        } else {
            chrome::hover(ui)
        };
        ui.painter().rect_filled(r, 4., bg);
    }
    let x = r.left() + depth as f32 * 18.;
    let y = r.center().y;
    if let Some(expanded) = open {
        draw(
            ui.painter(),
            pos2(x + 10., y),
            if expanded { Icon::Down } else { Icon::Right },
            muted(ui),
        );
    }
    file_mark(ui, pos2(x + 30., y), icon);
    let width = r.right() - x - 49.;
    let font = if depth == 0 && open.is_some() {
        heading()
    } else {
        FontId::proportional(13.)
    };
    let len = text_at(
        ui,
        pos2(x + 44., y),
        name,
        font,
        ui.visuals().text_color(),
        width,
    );
    if !detail.is_empty() {
        text_at(
            ui,
            pos2(x + 52. + len, y),
            detail,
            FontId::proportional(12.),
            muted(ui),
            width - len - 8.,
        );
    }
    res
}

fn folder(
    ui: &mut Ui,
    id: Id,
    depth: usize,
    icon: Icon,
    name: &str,
    detail: &str,
    initial: bool,
) -> bool {
    let mut open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(initial);
    let response = row(ui, depth, icon, name, detail, false, Some(open));
    if response.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open))
    }
    if !detail.is_empty() {
        response.on_hover_text(detail);
    }
    open
}

struct Tree<'a> {
    badges: Option<&'a git::Git>,
    active: Option<&'a Path>,
    reveal: bool,
    collapse: bool,
    picked: Option<PathBuf>,
    command: Option<(PathBuf, project::Action)>,
    menu: project::Menu,
    target: Option<&'a Path>,
}
impl Tree<'_> {
    fn show(&mut self, ui: &mut Ui, root: &Path, paths: &[(&Path, bool)], level: usize) {
        let id = ui.make_persistent_id(("dir", root));
        let parent = self.active.is_some_and(|p| p.starts_with(root));
        if self.target.is_some_and(|p| p.starts_with(root)) {
            ui.data_mut(|data| data.insert_temp(id, true))
        } else if self.collapse || self.reveal && parent {
            ui.data_mut(|data| data.insert_temp(id, level == 0 || self.reveal && parent));
        }
        let detail = if level == 0 {
            display_path(root)
        } else {
            String::new()
        };
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let mut open = ui
            .data(|data| data.get_temp::<bool>(id))
            .unwrap_or(level == 0 || root.ends_with("src") || parent);
        let response = ui
            .push_id(root, |ui| {
                row(ui, level, Icon::Folder, &name, &detail, false, Some(open))
            })
            .inner;
        if response.clicked() {
            open = !open;
            ui.data_mut(|data| data.insert_temp(id, open));
        }
        if self.target == Some(root) {
            response.scroll_to_me(None)
        }
        if let Some(cmd) = self.menu.show(&response, root, true, level == 0) {
            self.command = Some((root.to_owned(), cmd))
        }
        if !open {
            return;
        }
        let mut folders = BTreeMap::<PathBuf, Vec<(&Path, bool)>>::new();
        let mut files = vec![];
        for &(path, empty) in paths {
            if empty && path.parent() == Some(root) {
                folders.entry(path.to_path_buf()).or_default();
            } else if path.parent() == Some(root) {
                files.push(path)
            } else if let Some(name) = path.strip_prefix(root).ok().and_then(|p| p.iter().next()) {
                folders
                    .entry(root.join(name))
                    .or_default()
                    .push((path, empty));
            }
        }
        for (dir, children) in folders {
            self.show(ui, &dir, &children, level + 1)
        }
        for p in files {
            let selected = self.active == Some(p);
            let r = ui
                .push_id(p, |ui| {
                    row(
                        ui,
                        level + 1,
                        file_icon(p),
                        &p.file_name().unwrap_or_default().to_string_lossy(),
                        &self
                            .badges
                            .and_then(|g| g.badge(p))
                            .map(|c| c.to_string())
                            .unwrap_or_default(),
                        selected,
                        None,
                    )
                })
                .inner
                .on_hover_text(display_path(p));

            if let Some(cmd) = self.menu.show(&r, p, false, false) {
                self.command = Some((p.to_owned(), cmd))
            }
            if selected && self.reveal || self.target == Some(p) {
                r.scroll_to_me(None)
            }
            if r.clicked() {
                self.picked = Some(p.to_owned())
            }
        }
    }
}
impl Ide {
    pub fn sidebar(&mut self, ui: &mut Ui, side: usize) {
        let root = self.root_path().to_path_buf();
        let mut collapse = false;
        let mut reveal = side == 0 && self.tabs.focus;
        ui.spacing_mut().item_spacing.y = 0.;
        strip(ui, 40., |ui| {
            ui.add_space(3.);
            ui.label(
                RichText::new(if side == 1 {
                    self.tools().map_or("Tasks", |l| {
                        if l.workspace == "cargo" {
                            "Cargo"
                        } else {
                            &l.name
                        }
                    })
                } else {
                    ["Project", "Cargo", "Find", "Structure", "Git"][side]
                })
                .font(heading()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                if tool(ui, Icon::Hide, "Hide panel", false).clicked() {
                    if side == 1 {
                        self.layout.cargo_open = false
                    } else {
                        self.layout.tree = false
                    }
                }
                if side == 0 {
                    collapse = tool(ui, Icon::Collapse, "Collapse all", false).clicked();
                    reveal |= tool(ui, Icon::Locate, "Select active file", false).clicked();
                    if tool(ui, Icon::Refresh, "Refresh files", false).clicked() {
                        self.refresh_project();
                    }
                }
                if side == 1 && self.language().is_some_and(|l| l.workspace != "cargo") {
                    if tool(ui, Icon::Refresh, "Restart language server", false).clicked() {
                        if self.workspace.trusted {
                            self.analyze()
                        } else {
                            self.workspace.confirm = true
                        }
                    }
                } else if side == 1 && self.cargo().is_some() {
                    let btn = tool(ui, Icon::More, "Workspace actions", false);
                    popup(ui, &btn, |ui| {
                        if action(ui, "Toolchain", "") {
                            self.exec("rustup show")
                        }
                        if action(ui, "Restart analyzer", "") {
                            if self.workspace.trusted {
                                self.analyze()
                            } else {
                                self.workspace.confirm = true
                            }
                        }
                        if action(ui, "Reload workspace", "") {
                            self.reload_workspace()
                        }
                    });
                    if tool(ui, Icon::Refresh, "Reload workspace", false).clicked() {
                        self.reload_workspace()
                    }
                }
            });
        });
        ui.add_space(5.);
        ScrollArea::vertical()
            .id_salt(("side", &root, side))
            .auto_shrink([false, false])
            .show(ui, |ui| match side {
                0 => {
                    let target = self.project.reveal.take();
                    let mut tree = Tree {
                        badges: (self.workspace.trusted
                            && self.plugins.git().is_some()
                            && self.settings.values.git_badges)
                            .then_some(&self.git),
                        command: None,
                        target: target.as_deref(),
                        menu: project::Menu {
                            paste: self.project.can_paste(),
                            rust: self.cargo().is_some(),
                            python: self.plugins.has_language("python"),
                            git: self.plugins.git().is_some(),
                        },
                        active: self
                            .tabs
                            .docs
                            .get(self.tabs.active)
                            .map(|d| d.path.as_path()),
                        collapse,
                        reveal,
                        picked: None,
                    };
                    let paths = self
                        .workspace
                        .files
                        .iter()
                        .map(|p| (p.as_path(), false))
                        .chain(self.project.empty.iter().map(|p| (p.as_path(), true)))
                        .collect::<Vec<_>>();
                    tree.show(ui, &root, &paths, 0);
                    let remaining = ui.clip_rect().bottom() - ui.cursor().top();
                    if remaining > 0. {
                        let (_, blank) = ui.allocate_exact_size(
                            vec2(ui.available_width(), remaining),
                            Sense::click(),
                        );
                        if let Some(cmd) = tree.menu.show(&blank, &root, true, true) {
                            tree.command = Some((root.clone(), cmd))
                        }
                    }
                    if let Some((path, cmd)) = tree.command {
                        self.project_action(path, cmd, ui.ctx())
                    } else if let Some(path) = tree.picked {
                        if let Some(i) = self.tabs.docs.iter().position(|d| d.path == path) {
                            self.activate_tab(i)
                        } else {
                            self.open(path, 0)
                        }
                    }
                }
                1 => {
                    if let Some(l) = self.language().filter(|l| l.workspace != "cargo") {
                        let info = l.clone();
                        ui.add_space(6.);
                        ui.label(RichText::new("Tasks").font(heading()));
                        for (index, cmd) in info.commands.iter().enumerate() {
                            if cmd.iter().any(|s| s == "{test}") {
                                ui.add_space(8.);
                                ui.add(
                                    TextEdit::singleline(&mut self.plugins.test)
                                        .hint_text("module.Class.test_name")
                                        .desired_width(f32::INFINITY),
                                );
                            }
                            if row(ui, 1, Icon::Run, &cmd[0], "", false, None)
                                .on_hover_text(cmd[1..].join(" "))
                                .clicked()
                            {
                                self.plugin_command(index)
                            }
                        }
                        ui.add_space(12.);
                        ui.weak(info.server.join(" "));
                        if self.workspace.trusted && self.language.server.is_none() {
                            ui.label("Server offline. Check installation and click Refresh.");
                        }
                        self.problems(ui);
                        if !self.workspace.trusted && ui.button("Trust workspace…").clicked() {
                            self.workspace.confirm = true;
                        }
                    } else if self.cargo().is_some() {
                        self.cargo_panel(ui);
                        self.problems(ui);
                    } else {
                        ui.label("Enable a language plugin to see project tasks.");
                        if ui.button("Plugins…").clicked() {
                            self.show_plugins()
                        }
                    }
                }
                2 => self.search_panel(ui),
                3 => self.structure(ui),
                _ => {
                    self.git_panel(ui);
                }
            });
    }
    fn problems(&mut self, ui: &mut Ui) {
        if let Some(d) = self.tabs.docs.get(self.tabs.active) {
            if let Some(issues) = self
                .language
                .server
                .as_ref()
                .and_then(|s| s.diagnostics.get(&d.path))
            {
                let mut jump = None;
                ui.add_space(12.);
                ui.label(RichText::new(format!("Problems ({})", issues.len())).font(heading()));
                for (line, msg) in issues {
                    if ui
                        .selectable_label(false, format!("{}   {}", line + 1, msg))
                        .clicked()
                    {
                        jump = Some((d.path.clone(), *line))
                    }
                }
                if let Some((p, line)) = jump {
                    self.open(p, line)
                }
            }
        }
    }
    fn structure(&mut self, ui: &mut Ui) {
        let Some(d) = self.tabs.docs.get(self.tabs.active) else {
            return;
        };
        let mut jump = None;
        let mut count = 0;
        let lang = self.language();
        for (line, text) in d.text.lines().enumerate() {
            let mut words = text.split_whitespace();
            if let Some(kind) = words.find(|s| {
                if let Some(l) = lang {
                    return l.symbols.iter().any(|k| k == *s);
                }
                false
            }) {
                let Some(word) = words.next() else { continue };
                let name = word.split(['(', '<', ';', '{', ':']).next().unwrap_or(word);
                if row(
                    ui,
                    0,
                    if kind == "mod" {
                        Icon::Folder
                    } else {
                        Icon::Rust
                    },
                    name,
                    kind,
                    false,
                    None,
                )
                .on_hover_text(text.trim())
                .clicked()
                {
                    jump = Some((d.path.clone(), line))
                }
                count += 1;
            }
        }
        if count == 0 {
            ui.add_space(10.);
            ui.centered_and_justified(|ui| ui.weak("No symbols in this file"));
        }
        if let Some((path, line)) = jump {
            self.open(path, line)
        }
    }
    fn search_panel(&mut self, ui: &mut Ui) {
        Frame::none().inner_margin(10.).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.;
            if let Some(scope) = &self.project.scope {
                let label = scope
                    .strip_prefix(self.root_path())
                    .unwrap_or(scope)
                    .display()
                    .to_string();
                let label = if label.is_empty() {
                    "Project root"
                } else {
                    &label
                };
                if ui
                    .button(format!("In {label}  ×"))
                    .on_hover_text("Clear directory filter")
                    .clicked()
                {
                    self.project.scope = None
                }
            }
            let query = ui.add(
                TextEdit::singleline(&mut self.search.query)
                    .hint_text("Find text or pattern")
                    .desired_width(f32::INFINITY),
            );
            if self.search.focus {
                query.request_focus();
                self.search.focus = false
            }
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut self.search.case, "Match case").changed()
                    | ui.checkbox(&mut self.search.regex, "Regex").changed()
                    || query.changed()
                {
                    self.search.matches.hidden = false;
                }
            });
            if !self.search.query.is_empty() {
                ui.label(self.match_counter());
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Previous")
                    .on_hover_text(self.settings.values.key("Shift+F3"))
                    .clicked()
                {
                    self.next_match(true, false)
                }
                if ui
                    .button("Next")
                    .on_hover_text(self.settings.values.key("F3"))
                    .clicked()
                {
                    self.next_match(false, false)
                }
                if ui.button("Clear").clicked() {
                    self.search.query.clear();
                    self.search.results.clear()
                }
            });
            ui.horizontal_wrapped(|ui| {
                let enter = query.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.button("Find in file").clicked() || enter && self.project.scope.is_none() {
                    self.find(false, false)
                }
                if ui
                    .button(if self.project.scope.is_some() {
                        "In directory"
                    } else {
                        "In project"
                    })
                    .clicked()
                    || enter && self.project.scope.is_some()
                {
                    self.find(true, false)
                }
            });
            ui.separator();
            ui.add(
                TextEdit::singleline(&mut self.search.replace)
                    .hint_text("Replace with")
                    .desired_width(f32::INFINITY),
            );
            ui.label("Preview replacements");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Current file").clicked() {
                    self.find(false, true)
                }
                if ui
                    .button(if self.project.scope.is_some() {
                        "Directory"
                    } else {
                        "Project"
                    })
                    .clicked()
                {
                    self.find(true, true)
                }
            });
        });
    }
    fn reload_workspace(&mut self) {
        self.exec("cargo metadata --no-deps --format-version 1");
    }
    fn cargo_panel(&mut self, ui: &mut Ui) {
        let targets = run::targets(&self.runner.metadata);
        let Some(root_path) = self.workspace.root.clone() else {
            return;
        };
        let root = root_path.file_name().unwrap_or_default().to_string_lossy();
        if folder(
            ui,
            ui.make_persistent_id(("cargo", &root_path)),
            0,
            Icon::Package,
            &root,
            "",
            true,
        ) {
            if targets.is_empty() {
                let mut pick = None;
                for p in self
                    .workspace
                    .files
                    .iter()
                    .filter(|p| p.ends_with("Cargo.toml"))
                {
                    let label = p.strip_prefix(&root_path).unwrap_or(p).to_string_lossy();
                    if row(ui, 1, Icon::Package, &label, "", false, None).clicked() {
                        pick = Some(p.clone())
                    }
                }
                if let Some(p) = pick {
                    self.open(p, 0)
                }
                if !self.workspace.trusted {
                    if row(ui, 1, Icon::Lock, "Trust workspace…", "", false, None)
                        .on_hover_text("Enable Cargo and rust-analyzer")
                        .clicked()
                    {
                        self.workspace.confirm = true
                    }
                } else if self.runner.task.is_none()
                    && row(ui, 1, Icon::Refresh, "Load targets", "", false, None).clicked()
                {
                    self.reload_workspace()
                }
            } else {
                for group in targets.chunk_by(|a, b| a.0 == b.0) {
                    let pkg = &group[0].0;
                    if !folder(
                        ui,
                        ui.make_persistent_id(("pkg", pkg)),
                        1,
                        Icon::Package,
                        pkg,
                        "",
                        true,
                    ) {
                        continue;
                    }
                    for (i, (_, kind, name, path)) in
                        targets.iter().enumerate().filter(|(_, t)| t.0 == *pkg)
                    {
                        let runnable = matches!(kind.as_str(), "bin" | "example");
                        let icon = if runnable {
                            Icon::Run
                        } else if kind == "test" {
                            Icon::Test
                        } else {
                            Icon::Rust
                        };
                        let resp = row(ui, 2, icon, name, kind, self.runner.target == i, None)
                            .on_hover_text(display_path(path));
                        if resp.clicked() {
                            if self.runner.target != i {
                                self.runner.test.clear();
                                self.runner.extra.clear()
                            }
                            self.runner.target = i;
                            self.open(path.clone(), 0);
                        }
                        if resp.double_clicked() && runnable {
                            self.launch(run::args(&targets[i], None))
                        }
                    }
                }
            }
            if folder(
                ui,
                ui.make_persistent_id("tasks"),
                1,
                Icon::Build,
                "Tasks",
                "",
                true,
            ) {
                let tasks = self.cargo().unwrap().commands.clone();
                for (index, cmd) in tasks.iter().enumerate() {
                    let label = cmd[0].trim_start_matches("cargo ");
                    let icon = match label {
                        "run" => Icon::Run,
                        "build" => Icon::Build,
                        "test" => Icon::Test,
                        "doc" => Icon::File,
                        "fmt" => Icon::Config,
                        _ => Icon::Check,
                    };
                    if row(
                        ui,
                        2,
                        icon,
                        label,
                        if label == "fmt" { "--check" } else { "" },
                        false,
                        None,
                    )
                    .on_hover_text(cmd[1..].join(" "))
                    .double_clicked()
                    {
                        self.plugin_command(index)
                    }
                }
            }
        }
        let Some(t) = targets.get(self.runner.target) else {
            return;
        };
        if !matches!(t.1.as_str(), "bin" | "example" | "lib" | "test") {
            return;
        }
        ui.add_space(9.);
        ui.separator();
        ui.add_space(5.);
        if folder(
            ui,
            ui.make_persistent_id("target-options"),
            0,
            Icon::Settings,
            "Run options",
            &t.2,
            false,
        ) {
            Frame::none()
                .inner_margin(Margin::symmetric(14., 8.))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.;
                    if matches!(t.1.as_str(), "bin" | "example") {
                        ui.add(
                            TextEdit::singleline(&mut self.runner.extra)
                                .hint_text("Program arguments")
                                .desired_width(f32::INFINITY),
                        );
                        if ui.button("Run target").clicked() {
                            let mut args = run::args(t, None);
                            args.push("--".into());
                            args.extend(self.runner.extra.split_whitespace().map(String::from));
                            self.launch(args)
                        }
                        ui.separator();
                    }
                    if ui.button("List tests").clicked() {
                        let mut a = run::args(t, Some(""));
                        a.extend(["--".into(), "--list".into()]);
                        self.launch(a);
                    }
                    if self.runner.last.last().is_some_and(|s| s == "--list") {
                        for line in self.runner.log.lines() {
                            if let Some(name) = line.strip_suffix(": test") {
                                if ui.link(name).clicked() {
                                    self.runner.test = name.into()
                                }
                            }
                        }
                    }
                    ui.add(
                        TextEdit::singleline(&mut self.runner.test)
                            .hint_text("Exact name or all tests")
                            .desired_width(f32::INFINITY),
                    );
                    let args = run::args(t, Some(self.runner.test.trim()));
                    ui.add(
                        Label::new(RichText::new(args.join(" ")).monospace().color(muted(ui)))
                            .wrap(),
                    );
                    if ui.button("Test target").clicked() {
                        self.launch(args)
                    }
                });
        }
    }
}
