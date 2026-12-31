use super::*;
use std::io::Write;
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelTab {
    Output,
    Search,
    Locations,
    Docs,
    Terminal,
}

pub(crate) struct LayoutState {
    pub side: usize,
    pub cargo_open: bool,
    pub bottom: bool,
    pub panel: PanelTab,
    pub tree: bool,
    pub zoom: f32,
    pub light: bool,
}

impl LayoutState {
    pub fn from_saved(saved: &Value) -> Self {
        Self {
            side: 0,
            cargo_open: saved["cargo"].as_bool().unwrap_or(true),
            bottom: false,
            panel: PanelTab::Output,
            tree: saved["tree"].as_bool().unwrap_or(true),
            zoom: saved["zoom"].as_f64().unwrap_or(14.) as f32,
            light: saved["light"].as_bool().unwrap_or(false),
        }
    }
}

const ORANGE: Color32 = chrome::rgb(0xe59964);
impl Drop for Ide {
    fn drop(&mut self) {
        self.persist()
    }
}
impl eframe::App for Ide {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.close_request(ctx);
        }
        self.draw(ctx);
        self.remote.show(ctx);
    }
}
impl Ide {
    fn refresh_docs(&mut self, root: &Path, changed: Option<&[PathBuf]>) {
        for i in 0..self.tabs.docs.len() {
            let path = self.tabs.docs[i].path.clone();
            if changed.is_some_and(|paths| !paths.contains(&path)) {
                continue;
            }
            if let Ok(mut fresh) = Doc::load(&path) {
                fresh.readonly |= !path.starts_with(root);
                let d = &mut self.tabs.docs[i];
                if d.raw != fresh.raw {
                    if d.dirty() || !self.settings.values.auto_reload {
                        d.conflict = true
                    } else {
                        let cursor = d.cursor;
                        *d = fresh;
                        d.jump = Some(cursor)
                    }
                }
            }
        }
    }
    pub(crate) fn poll(&mut self) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        let events = self
            .workspace
            .watcher
            .as_mut()
            .map(|w| w.drain())
            .unwrap_or_default();
        if !events.is_empty() {
            if let Some(w) = self.workspace.watcher.as_mut() {
                w.sync(&root);
            }
            self.refresh_project();
            self.refresh_docs(&root, Some(&events));
        }
        if self.remote.session.is_none() && self.workspace.tick.elapsed() > Duration::from_secs(2) {
            self.workspace.tick = Instant::now();
            self.workspace.branch = self.plugins.git().and_then(|_| read_branch(&root));
            // Fall back to polling only when no platform watcher is available.
            if self.workspace.watcher.is_none() {
                self.refresh_docs(&root, None);
            }
            self.persist();
        }
        self.poll_language();
        self.poll_task(&root);
    }
    pub(super) fn draw(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.session.close_requested) && self.checkpoint() {
            let dir = self
                .session
                .recent_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(data_dir);
            let mut start = Self::start(dir);
            start.remote = std::mem::take(&mut self.remote);
            start.plugins = self.plugins.fresh_workspace();
            *self = start;
        }
        self.plugins.poll_loads(ctx);
        if self.workspace.root.is_none() {
            chrome::theme(ctx, self.layout.light);
            self.start_screen(ctx);
            return;
        }
        // Plugin changes already restart the language service after settings.
        if !self.plugins.language_changed {
            self.switch_language();
        }
        self.poll();
        self.git_tick(ctx);
        self.poll_action();
        if let Some(t) = &mut self.terminal {
            t.poll();
        }
        let modal = self.settings.open;
        if modal {
            self.settings.capture(ctx)
        }
        ctx.request_repaint_after(Duration::from_millis(
            if (self.layout.bottom && self.layout.panel == PanelTab::Terminal)
                || self.runner.task.is_some()
                || self.language.pending.is_some()
            {
                60
            } else {
                500
            },
        ));
        chrome::theme(ctx, self.layout.light);
        if let Some(prompt) = &self.session.close_prompt {
            let target = prompt.target;
            if self.dirty_paths().is_empty() {
                self.finish_close(ctx, target);
            } else {
                self.close_dialog(ctx);
            }
            return;
        }
        let shell_focused = self.layout.bottom
            && self.layout.panel == PanelTab::Terminal
            && ctx.memory(|m| m.has_focus(Id::new("shell-input")));
        let pressed =
            if !modal && !self.remote.open && !self.workspace.confirm && !self.project.busy() {
                self.settings.values.take(ctx, shell_focused)
            } else {
                None
            };
        let hot = |id: &str| pressed == Some(id);
        if hot("Ctrl+Alt+S") {
            self.settings.begin(0)
        }
        if hot("Alt+F12") {
            self.toggle_terminal()
        }
        if hot("Shift+F6") {
            self.language.rename_open = true;
            self.tabs.focus = false;
            ctx.memory_mut(|m| m.stop_text_input());
        }
        if self.plugins.git().is_some() && hot("Alt+9") {
            self.toggle_git()
        }
        if self.plugins.git().is_some() && hot("Ctrl+K") {
            self.open_git(0);
            self.git.focus = true
        }
        if self.plugins.git().is_some() && hot("Ctrl+Shift+K") {
            self.open_git(2);
            if self.workspace.trusted {
                self.git.confirm_push();
            }
        }
        if hot("Ctrl+Shift+O") {
            self.pick_folder()
        } else if hot("Ctrl+O") {
            self.pick_file()
        }
        let count = self.tabs.docs.len();
        if count > 1 {
            if hot("Ctrl+Shift+Tab") {
                self.activate_tab((self.tabs.active + count - 1) % count)
            } else if hot("Ctrl+Tab") {
                self.activate_tab((self.tabs.active + 1) % count)
            }
        }
        if hot("Ctrl+W") && !self.tabs.docs.is_empty() {
            self.close_tab(self.tabs.active)
        }
        if hot("Ctrl+Shift+T") {
            self.reopen_tab()
        }
        if hot("Ctrl+Alt+Left") {
            self.navigate(false)
        }
        if hot("Ctrl+Alt+Right") {
            self.navigate(true)
        }
        if hot("Ctrl+S") {
            self.save_all();
        }
        if hot("Ctrl+Alt+B") {
            self.ask("implementation")
        } else if hot("Ctrl+Shift+B") {
            self.ask("typeDefinition")
        } else if hot("Ctrl+B") {
            self.ask("definition")
        }
        if hot("Alt+Enter") {
            self.ask("codeAction")
        }
        if hot("Ctrl+Alt+H") {
            self.ask("callers")
        }
        if hot("Ctrl+Space") {
            self.ask("completion")
        }
        if hot("Ctrl+Alt+L") {
            self.ask("formatting")
        }
        if hot("Ctrl+P") {
            self.ask("signatureHelp")
        }
        if hot("Ctrl+Q") {
            self.ask("hover")
        }
        if hot("Alt+F7") {
            self.ask("references")
        }
        if self.layout.side == 2 && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.search.matches.hidden = true;
            self.tabs.focus = true;
        }
        if hot("Shift+F3") {
            self.next_match(true, false)
        } else if hot("F3") {
            self.next_match(false, false)
        }
        if hot("Ctrl+F12") {
            self.nav.prompt("Structure")
        }
        if hot("Ctrl+Shift+N") {
            self.nav.prompt("File")
        } else if hot("Ctrl+Alt+N") {
            self.nav.prompt("Symbol")
        }
        if hot("Ctrl+G") {
            self.nav.prompt("Line")
        }
        if hot("Ctrl+Shift+I") {
            self.ask("peek")
        }
        if hot("Ctrl+F") {
            self.search.matches.hidden = false;
            self.layout.tree = true;
            self.layout.side = 2;
            self.search.focus = true
        }
        if hot("Alt+1") {
            self.layout.tree = !self.layout.tree || self.layout.side != 0;
            self.layout.side = 0;
        }
        if hot("Ctrl+F9") {
            if self.tools().is_some_and(|l| l.commands.len() > 1) {
                self.plugin_command(1)
            } else {
                self.show_plugins()
            }
        }
        if hot("Shift+F10") && !self.runner.last.is_empty() {
            self.launch(self.runner.last.clone())
        }
        if hot("Ctrl+F2") {
            if let Some(t) = &mut self.runner.task {
                t.stop()
            }
        }
        self.chrome(ctx);
        if !self.session.detached.is_empty() {
            TopBottomPanel::top("detached-drafts").show(ctx, |ui| {
                let tab = &self.session.detached[0];
                let path = chrome::display_path(Path::new(tab["path"].as_str().unwrap()));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Save draft as new file…").clicked() {
                        let dialog = rfd::FileDialog::new().set_directory(self.root_path());
                        if let Some(dest) = dialog.save_file() {
                            if let Err(e) = self.save_detached(0, &dest) {
                                self.status = format!("Cannot save draft: {e}");
                            }
                        }
                    }
                    ui.label(format!("Original unavailable: {path}"));
                });
            });
        }
        if self.layout.bottom {
            self.bottom_panel(ctx)
        }
        self.panels(ctx);
        if self.workspace.confirm {
            self.trust_dialog(ctx);
            if !self.workspace.confirm {
                if let Some((path, action)) = self.project.after_trust.take() {
                    if self.workspace.trusted {
                        self.project_action(path, action, ctx)
                    }
                }
            }
            return;
        }
        if self.project.busy() {
            self.project_dialog(ctx);
            return;
        }
        self.settings_window(ctx);
        if std::mem::take(&mut self.plugins.language_changed) {
            self.language.idle_server = None;
            if self.plugins.last_task
                || self.cargo().is_none() && self.runner.last.first().is_some_and(|s| s == "cargo")
            {
                self.runner.last.clear();
                self.plugins.last_task = false;
            }
            if self.workspace.trusted
                && self.cargo().is_some()
                && self.runner.metadata.is_null()
                && self.runner.task.is_none()
                && self
                    .workspace
                    .files
                    .contains(&self.root_path().join("Cargo.toml"))
            {
                self.exec("cargo metadata --no-deps --format-version 1");
            }
            if self.workspace.trusted
                && (self.language().is_some() || self.language.analyzer != self.service_name())
            {
                self.analyze()
            }
        }
        if self.settings.open || modal {
            return;
        }
        self.navigation_window(ctx);
        if let Some((path, old, items)) = &self.language.completions {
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
                                .tabs
                                .docs
                                .get_mut(self.tabs.active)
                                .filter(|d| d.path == *path && d.text == *old && !d.readonly)
                            {
                                if let Some(new) = edited(old, &Value::Array(edits)) {
                                    d.jump = Some(d.cursor.saturating_add_signed(
                                        new.chars().count() as isize - old.chars().count() as isize,
                                    ));
                                    d.text = new;
                                    self.tabs.focus = true;
                                }
                            }
                            close = true;
                        }
                    }
                });
            });
            if close {
                self.language.completions = None
            }
        }
        if !self.edits.preview.is_empty() {
            Window::new("Review changes")
                .default_width(680.)
                .show(ctx, |ui| {
                    ScrollArea::both().max_height(420.).show(ui, |ui| {
                        for (p, old, new) in &self.edits.preview {
                            ui.heading(
                                p.strip_prefix(self.root_path())
                                    .unwrap_or(p)
                                    .display()
                                    .to_string(),
                            );
                            let diff = similar::TextDiff::from_lines(old, new)
                                .unified_diff()
                                .to_string();
                            let mut job = text::LayoutJob::default();
                            for line in diff.split_inclusive('\n') {
                                let color = match line.as_bytes().first() {
                                    Some(b'+') => chrome::green(ui),
                                    Some(b'-') => chrome::tone(ui, 0xf28b82, 0xb82a34),
                                    Some(b'@') => ui.visuals().hyperlink_color,
                                    _ => chrome::ink(ui),
                                };
                                job.append(
                                    line,
                                    0.,
                                    TextFormat::simple(FontId::monospace(13.), color),
                                );
                            }
                            ui.label(job);
                            ui.separator();
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Apply to buffers").clicked() {
                            self.apply(false)
                        }
                        if ui.button("Cancel").clicked() {
                            self.edits.preview.clear()
                        }
                    });
                });
        }
    }
}
impl Ide {
    pub fn editor(&mut self, ui: &mut Ui) {
        if self.tabs.docs.is_empty() {
            self.empty_editor(ui);
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        self.tabs(ui);
        if self.tabs.docs.is_empty() {
            return;
        }
        if self.language.rename_open {
            let focus = !self.language.rename_open || ui.memory(|m| m.focused().is_none());
            self.language.rename_open = true;
            ui.horizontal(|ui| {
                let r = ui.add(
                    TextEdit::singleline(&mut self.language.rename)
                        .id(Id::new("rename-field"))
                        .hint_text("New name"),
                );
                if focus {
                    r.request_focus()
                }
                if (ui.button("Rename…").clicked()
                    || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))))
                    && !self.language.rename.is_empty()
                {
                    self.ask("rename");
                    self.language.rename_open = false
                }
                if ui.button("×").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.language.rename_open = false
                }
            });
        }
        let in_root = self.tabs.docs[self.tabs.active]
            .path
            .starts_with(self.root_path());
        let d = &mut self.tabs.docs[self.tabs.active];
        if d.readonly {
            ui.colored_label(
                ORANGE,
                if in_root {
                    "Read only · binary or invalid UTF-8"
                } else {
                    "Dependency source · read only"
                },
            );
        }
        if d.conflict {
            ui.colored_label(ORANGE, "Disk changed · save blocked");
            let fresh = if let Some(s) = &self.remote.session {
                s.conflicts
                    .get(&d.path)
                    .map(|raw| Doc::from_bytes(&d.path, raw.clone()))
            } else {
                Doc::load(&d.path).ok()
            };
            if let Some(fresh) = fresh {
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
        self.code_view(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, Ide) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for (p,t) in [
("Cargo.toml","[workspace]\nmembers=['math','app']\nresolver='2'\n"),
("math/Cargo.toml","[package]\nname='math'\nversion='0.1.0'\nedition='2021'\n"),
("math/src/lib.rs","pub fn triple(x:i32)->i32{x*3}\n"),
("app/Cargo.toml","[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nmath={path='../math'}\n"),
("app/src/lib.rs","pub fn value()->i32{math::triple(2)}\n#[test] fn selected(){assert_eq!(value(),6)}\n#[test] fn other(){panic!()}\n"),
]{
let path=root.join(p);fs::create_dir_all(path.parent().unwrap()).unwrap();fs::write(path,t).unwrap()
}
        let mut ide = Ide::restore(root.clone(), root.clone(), root.join("session.json"));
        ide.open(root.join("app/src/lib.rs"), 0);
        (dir, ide)
    }
    #[test]
    fn rebrand_restores_drafts_without_overwriting_either_session() {
        let (dir, mut old) = setup();
        let root = old.workspace.root.clone().unwrap();
        let legacy = old.session.state.clone();
        let new = dir.path().join("ferris-forge").join("session.json");
        old.tabs.docs[old.tabs.active].text.push_str("// unsaved");
        old.layout.zoom = 18.;
        old.workspace.trusted = true;
        drop(old);
        let original = fs::read(&legacy).unwrap();
        let open = || {
            Ide::restore_session(
                root.clone(),
                root.clone(),
                new.clone(),
                Some(legacy.clone()),
            )
        };
        let mut migrated = open();
        assert!(!migrated.workspace.trusted);
        assert_eq!(migrated.layout.zoom, 18.);
        assert!(migrated.tabs.docs[migrated.tabs.active]
            .text
            .ends_with("// unsaved"));
        migrated.layout.zoom = 16.;
        drop(migrated);
        assert_eq!(fs::read(&legacy).unwrap(), original);
        assert_eq!(open().layout.zoom, 16.);
    }
    #[test]
    fn recovery_blocks_external_overwrite() {
        let (_dir, mut ide) = setup();
        let path = ide.tabs.docs[ide.tabs.active].path.clone();
        ide.tabs.docs[ide.tabs.active].text.push_str("// draft");
        ide.persist();
        fs::write(&path, "// changed externally").unwrap();
        let root = ide.workspace.root.clone().unwrap();
        let mut reopened = Ide::restore(root.clone(), root, ide.session.state.clone());
        assert!(reopened.tabs.docs[reopened.tabs.active]
            .text
            .ends_with("// draft"));
        assert!(!reopened.save_all());
        assert_eq!(fs::read_to_string(path).unwrap(), "// changed externally");
    }
    #[test]
    fn detached_draft_survives_restarts_and_cannot_overwrite_a_file() {
        let (_dir, mut ide) = setup();
        let root = ide.workspace.root.clone().unwrap();
        let state = ide.session.state.clone();
        let path = ide.tabs.docs[ide.tabs.active].path.clone();
        ide.tabs.docs[ide.tabs.active].text = "draft".into();
        drop(ide);
        fs::remove_file(&path).unwrap();
        let reopen = || Ide::restore(root.clone(), root.clone(), state.clone());
        assert_eq!(reopen().session.detached[0]["draft"], "draft");
        fs::write(&path, [0xff]).unwrap();
        let mut ide = reopen();
        assert!(ide.save_detached(0, &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), [0xff]);
        let copy = root.join("copy.rs");
        ide.save_detached(0, &copy).unwrap();
        assert_eq!(fs::read_to_string(copy).unwrap(), "draft");
        drop(ide);
        assert!(reopen().session.detached.is_empty());
    }
    #[test]
    fn failed_checkpoint_keeps_the_project_open() {
        let (_dir, mut ide) = setup();
        let root = ide.workspace.root.clone().unwrap();
        ide.session.state = root.join("Cargo.toml/session.json");
        ide.tabs.docs[ide.tabs.active].text.push_str("// unsaved");
        ide.open_project(root.join("math"));
        assert_eq!(ide.workspace.root.as_ref(), Some(&root));
        assert!(ide.tabs.docs[ide.tabs.active].dirty());
        assert!(ide.status.starts_with("Recovery write failed"));
    }
    #[test]
    fn title_menu_and_tabs_respond_to_pointer_input() {
        let (_dir, mut ide) = setup();
        let ctx = Context::default();
        chrome::install_fonts(&ctx);
        let frame = |ide: &mut Ide, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
                    events,
                    ..Default::default()
                },
                |ctx| ide.draw(ctx),
            )
        };
        let click = |ide: &mut Ide, pos| {
            for pressed in [true, false] {
                let _ = frame(
                    ide,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let position = |output: &FullOutput, title: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t)
                        if t.galley.text() == title && (title != "Cargo.toml" || t.pos.y < 85.) =>
                    {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing label {title}"))
        };
        let _ = frame(&mut ide, vec![]);
        let out = frame(&mut ide, vec![]);
        let manifest = position(&out, "Cargo.toml");
        assert!(ide.tabs.docs[ide.tabs.active].path.ends_with("lib.rs"));
        click(&mut ide, pos2(48., 21.));
        let out = frame(&mut ide, vec![]);
        click(&mut ide, position(&out, "Find"));
        assert_eq!(ide.layout.side, 2);
        assert!(!ctx.memory(|m| m.any_popup_open()));
        let _ = frame(&mut ide, vec![]);
        let out = frame(&mut ide, vec![]);
        let tab = position(&out, "Cargo.toml");
        assert!((tab.x - manifest.x).abs() < 1.);
        click(&mut ide, tab);
        assert!(ide.tabs.docs[ide.tabs.active].path.ends_with("Cargo.toml"));
        ide.navigate(false);
        assert!(ide.tabs.docs[ide.tabs.active].path.ends_with("lib.rs"));
        ide.navigate(true);
        assert!(ide.tabs.docs[ide.tabs.active].path.ends_with("Cargo.toml"));
    }
    #[test]
    fn start_screen_lists_recents_and_reopens_and_closes_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='demo'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        fs::write(root.join("lib.rs"), "pub fn demo() {}\n").unwrap();
        let canonical = root.canonicalize().unwrap();
        fs::write(
            dir.path().join("recent.json"),
            serde_json::to_vec(&vec![canonical.clone()]).unwrap(),
        )
        .unwrap();
        let mut ide = Ide::start(dir.path().to_path_buf());
        assert!(ide.workspace.root.is_none());
        let ctx = Context::default();
        chrome::install_fonts(&ctx);
        let frame = |ide: &mut Ide, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
                    events,
                    ..Default::default()
                },
                |ctx| ide.draw(ctx),
            )
        };
        let click = |ide: &mut Ide, pos| {
            for pressed in [true, false] {
                let _ = frame(
                    ide,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let position = |output: &FullOutput, text: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == text => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing label {text}"))
        };
        let _ = frame(&mut ide, vec![]);
        let out = frame(&mut ide, vec![]);
        for label in [
            "Ferris Forge",
            "Open folder…",
            "Open file…",
            "Ctrl+Shift+O",
            "Ctrl+O",
            "Recent projects",
            "Remote development…",
            "demo",
        ] {
            let _ = position(&out, label);
        }
        let folder = position(&out, "Open folder…");
        let file = position(&out, "Open file…");
        let folder_key = position(&out, "Ctrl+Shift+O");
        let file_key = position(&out, "Ctrl+O");
        assert!(
            (folder_key.x - folder.x).abs() < 1.,
            "{folder_key:?} {folder:?}"
        );
        assert!((file_key.x - file.x).abs() < 1., "{file_key:?} {file:?}");
        click(&mut ide, position(&out, "demo"));
        assert_eq!(ide.workspace.root.as_deref(), Some(canonical.as_path()));
        assert!(ide.tabs.docs.iter().any(|d| d.path.ends_with("Cargo.toml")));
        ide.close_project();
        let _ = frame(&mut ide, vec![]);
        assert!(ide.workspace.root.is_none());
        let out = frame(&mut ide, vec![]);
        let _ = position(&out, "demo");
        assert_eq!(ide.session.recents, vec![canonical]);
    }

    #[test]
    fn headless_ui_and_restricted_mode() {
        let (_dir, mut ide) = setup();
        let ctx = Context::default();
        chrome::install_fonts(&ctx);
        for (n, width) in [(0, 1920.), (2, 1280.), (3, 940.), (4, 680.), (0, 800.)] {
            ide.layout.side = n;
            ide.layout.light = n == 3;
            ide.layout.tree = width != 800.;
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
        assert!(ide.workspace.confirm && ide.terminal.is_none());
        assert!(ide.runner.task.is_none() && ide.language.server.is_none());
        ide.search.query = "triple".into();
        ide.search.replace = "new_name".into();
        ide.find(true, true);
        assert_eq!(ide.edits.preview.len(), 2);
        ide.apply(false);
        assert_eq!(ide.tabs.docs.iter().filter(|d| d.dirty()).count(), 2);
        ide.apply(true);
        assert!(ide.tabs.docs.iter().all(|d| !d.dirty()));
    }
    #[test]
    fn ctrl_click_uses_pointer_position_and_respects_trust() {
        let (_dir, mut ide) = setup();
        let ctx = Context::default();
        chrome::install_fonts(&ctx);
        let frame = |ide: &mut Ide, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(940., 540.))),
                    modifiers: Modifiers::CTRL,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| ide.code_view(ui));
                },
            )
        };
        let output = frame(&mut ide, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().contains("math::triple") => {
                    Some(t.pos + vec2(t.galley.rows[0].x_offset(28), 9.))
                }
                _ => None,
            })
            .unwrap();
        for pressed in [true, false] {
            frame(
                &mut ide,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::CTRL,
                    },
                ],
            );
        }
        assert!(ide.workspace.confirm && ide.language.server.is_none());
        assert_eq!(ide.tabs.docs[ide.tabs.active].cursor, 28);
    }
    #[test]
    fn project_search_preserves_build_output_and_locations() {
        let (_dir, mut ide) = setup();
        let hit = (
            ide.tabs.docs[ide.tabs.active].path.clone(),
            1,
            0,
            "error".into(),
        );
        ide.runner.build_links.push(hit.clone());
        ide.language.hits.push(hit.clone());
        ide.runner.log = "build failed".into();
        ide.search.query = "triple".into();
        ide.find(true, false);
        assert!(ide.layout.panel == PanelTab::Search);
        assert_eq!(ide.search.results.len(), 2);
        assert_eq!(ide.runner.log, "build failed");
        assert_eq!(ide.runner.build_links, std::slice::from_ref(&hit));
        assert_eq!(ide.language.hits, [hit]);
    }
    #[test]
    fn find_marks_unicode_and_navigates_each_match() {
        let (_dir, mut ide) = setup();
        let d = &mut ide.tabs.docs[ide.tabs.active];
        d.text = "🦀 test Test\ntest".into();
        d.jump = None;
        ide.search.query = "test".into();
        ide.find(false, false);
        assert_eq!(ide.tabs.docs[ide.tabs.active].jump, Some(2));
        assert_eq!(ide.match_counter(), "1 / 3");
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| ide.code_view(ui));
        });
        let g = &ide.plugins.cache.as_ref().unwrap().4;
        let marks = ide
            .search
            .matches
            .paint(&g.rows, 0, Pos2::ZERO, Rect::EVERYTHING, 2);
        assert_eq!(marks.len(), 3);
        let Shape::Rect(a) = &marks[0] else { panic!() };
        let Shape::Rect(b) = &marks[1] else { panic!() };
        assert_ne!(a.fill, b.fill);
        ide.next_match(false, false);
        assert_eq!(ide.tabs.docs[ide.tabs.active].jump, Some(7));
        ide.next_match(true, false);
        ide.next_match(true, false);
        assert_eq!(ide.tabs.docs[ide.tabs.active].jump, Some(12));
        ide.find(true, false);
        assert_eq!(
            ide.search
                .results
                .iter()
                .filter(|h| h.0 == ide.tabs.docs[ide.tabs.active].path)
                .map(|h| h.2)
                .collect::<Vec<_>>(),
            [3, 8, 0]
        );
        ide.search.case = true;
        ide.search.regex = true;
        ide.search.query = "t.st".into();
        assert_eq!(ide.match_counter(), "2 / 2");
        ide.search.query = "[".into();
        assert!(ide.match_counter().contains("error"));
    }
    fn wait(ide: &mut Ide, done: impl Fn(&Ide) -> bool) {
        let start = Instant::now();
        while !done(ide) {
            ide.poll();
            assert!(
                start.elapsed().as_secs() < 60,
                "{} {}",
                ide.status,
                ide.runner.log
            );
            std::thread::sleep(Duration::from_millis(50))
        }
    }
    #[test]
    #[ignore = "uses installed rust-analyzer and Cargo"]
    fn cross_crate() {
        let (_dir, mut ide) = setup();
        let _plugins = plugins::test_rust(&mut ide);
        ide.workspace.trusted = true;
        ide.analyze();
        wait(&mut ide, |i| i.language.ready);
        let start = Instant::now();
        loop {
            ide.tabs.docs[ide.tabs.active].cursor = 28;
            ide.ask("definition");
            wait(&mut ide, |i| i.language.pending.is_none());
            if ide.tabs.docs[ide.tabs.active]
                .path
                .ends_with("math/src/lib.rs")
            {
                break;
            }
            assert!(
                start.elapsed().as_secs() < 45,
                "{} {:?}",
                ide.status,
                ide.language.hits
            );
            std::thread::sleep(Duration::from_millis(300))
        }
        assert_eq!(
            ide.tabs.docs[ide.tabs.active].cursor, 7,
            "definition must land on the function name"
        );
        ide.navigate(false);
        assert!(ide.tabs.docs[ide.tabs.active]
            .path
            .ends_with("app/src/lib.rs"));
        ide.ask("peek");
        wait(&mut ide, |i| i.language.pending.is_none());
        assert!(ide
            .nav
            .preview_text()
            .is_some_and(|s| s.contains("fn triple")));
        assert!(ide.tabs.docs[ide.tabs.active]
            .path
            .ends_with("app/src/lib.rs"));
        ide.navigate(true);
        ide.ask("references");
        wait(&mut ide, |i| i.language.pending.is_none());
        assert!(ide
            .language
            .hits
            .iter()
            .any(|h| h.0.ends_with("app/src/lib.rs") && h.2 > 0));
        ide.ask("callers");
        wait(&mut ide, |i| i.language.pending.is_none());
        assert!(
            ide.language
                .hits
                .iter()
                .any(|h| h.0.ends_with("app/src/lib.rs") && h.2 == 7),
            "{} {:?}",
            ide.status,
            ide.language.hits
        );
        ide.nav.query = "triple".into();
        ide.ask("workspace/symbol");
        wait(&mut ide, |i| i.language.pending.is_none());
        assert!(
            ide.language
                .hits
                .iter()
                .any(|h| h.0.ends_with("math/src/lib.rs")),
            "{} {:?}",
            ide.status,
            ide.language.hits
        );
        ide.tabs.docs[ide.tabs.active].cursor =
            ide.tabs.docs[ide.tabs.active].text.find('*').unwrap();
        ide.ask("codeAction");
        wait(&mut ide, |i| i.language.pending.is_none());
        assert!(!ide.nav.actions.is_empty(), "{}", ide.status);
        let first = ide.nav.actions.remove(0);
        ide.preview_edit(&first["edit"]);
        assert!(
            !ide.edits.preview.is_empty(),
            "{} {:?}",
            ide.status,
            first["title"]
        );
        ide.edits.preview.clear();
        ide.tabs.docs[ide.tabs.active].cursor = 9;
        ide.language.rename = "three_times".into();
        ide.ask("rename");
        wait(&mut ide, |i| i.language.pending.is_none());
        assert_eq!(ide.edits.preview.len(), 2, "{}", ide.status);
        ide.apply(false);
        assert!(ide.save_all());
        ide.exec("cargo metadata --no-deps --format-version 1");
        wait(&mut ide, |i| i.runner.task.is_none());
        let t = run::targets(&ide.runner.metadata)
            .into_iter()
            .find(|t| t.0 == "app")
            .expect(&ide.runner.log);
        ide.exec("cargo build --message-format=json");
        wait(&mut ide, |i| i.runner.task.is_none());
        assert!(ide.status.starts_with("Finished"), "{}", ide.runner.log);
        ide.launch(run::args(&t, Some("selected")));
        for i in 0..2 {
            if i == 1 {
                ide.launch(ide.runner.last.clone())
            }
            wait(&mut ide, |i| i.runner.task.is_none());
            assert!(
                ide.runner.log.contains("1 passed") && ide.runner.log.contains("1 filtered out"),
                "{}",
                ide.runner.log
            )
        }
    }
}

#[cfg(test)]
#[path = "render_test.rs"]
mod render_test;

impl Ide {
    fn start_screen(&mut self, ctx: &Context) {
        use chrome::{display_path, heading, muted, text_at, tone};
        use icons::{draw, Icon};

        if self.workspace.root.is_some() {
            return;
        }
        match (!self.remote.open)
            .then(|| self.settings.values.take(ctx, false))
            .flatten()
        {
            Some("Ctrl+Shift+O") => {
                self.pick_folder();
                return;
            }
            Some("Ctrl+O") => {
                self.pick_file();
                return;
            }
            _ => {}
        }

        let bg = if self.layout.light {
            chrome::rgb(0xf7f8fa)
        } else {
            chrome::rgb(0x1b1c1e)
        };
        let screen = ctx.screen_rect();
        ctx.layer_painter(LayerId::background())
            .rect_filled(screen, 0., bg);

        if cfg!(windows) {
            let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            TopBottomPanel::top("start-tools")
                .exact_height(43.)
                .show_separator_line(false)
                .frame(Frame::none().fill(bg))
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(10.);
                        let logo = chrome::brand_texture(ui.ctx());
                        ui.image((logo.id(), Vec2::splat(20.)));
                        ui.label(RichText::new(APP_NAME).font(heading()).size(13.));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            chrome::window_buttons(ui, max);
                        });
                        let drag = ui.interact(
                            ui.available_rect_before_wrap(),
                            ui.id().with("start-drag"),
                            Sense::click_and_drag(),
                        );
                        if drag.double_clicked() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max))
                        } else if drag.drag_started() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag)
                        }
                    });
                });
        }

        let recents = self.session.recents.clone();
        let status = self.status.clone();
        let folder_key = self.settings.values.key("Ctrl+Shift+O").to_owned();
        let file_key = self.settings.values.key("Ctrl+O").to_owned();
        let mut open: Option<PathBuf> = None;
        let mut picked_folder = false;
        let mut picked_file = false;
        CentralPanel::default()
            .frame(Frame::none().fill(bg))
            .show(ctx, |ui| {
                let list_height = if recents.is_empty() {
                    24.
                } else {
                    46. * recents.len() as f32
                };
                let content_height = 293. + list_height;
                let chrome = if cfg!(windows) { 43. } else { 0. };
                let top_pad =
                    ((screen.height() - chrome - content_height) * 0.5).max(20.);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(top_pad);
                        ui.vertical_centered(|ui| {
                            let logo = chrome::brand_texture(ui.ctx());
                            ui.image((logo.id(), Vec2::splat(58.)));
                            ui.add_space(14.);
                            ui.label(
                                RichText::new(APP_NAME)
                                    .font(heading())
                                    .size(28.)
                                    .color(ui.visuals().text_color()),
                            );
                            ui.add_space(5.);
                            ui.label(
                                RichText::new(
                                    "A native Rust IDE. Open a project or continue where you left off.",
                                )
                                .size(13.5)
                                .color(muted(ui)),
                            );
                            ui.add_space(24.);
                            ui.allocate_ui_with_layout(
                                vec2(284., 52.),
                                Layout::left_to_right(Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 10.;
                                    ui.allocate_ui_with_layout(
                                        vec2(142., 0.),
                                        Layout::top_down(Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 4.;
                                            let folder = Button::new(
                                                RichText::new("Open folder…").color(Color32::WHITE),
                                            )
                                            .fill(chrome::rgb(0x316ac5))
                                            .min_size(vec2(142., 34.));
                                            if ui
                                                .add(folder)
                                                .on_hover_text("Open a folder or Cargo workspace")
                                                .clicked()
                                            {
                                                picked_folder = true;
                                            }
                                            ui.label(
                                                RichText::new(&folder_key)
                                                    .size(11.)
                                                    .color(muted(ui)),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        vec2(132., 0.),
                                        Layout::top_down(Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 4.;
                                            let file = Button::new("Open file…")
                                                .min_size(vec2(132., 34.));
                                            if ui.add(file).clicked() {
                                                picked_file = true;
                                            }
                                            ui.label(
                                                RichText::new(&file_key).size(11.).color(muted(ui)),
                                            );
                                        },
                                    );
                                },
                            );
                            if ui.button("Remote development…").clicked() {
                                self.remote.open = true;
                            }
                            if !status.is_empty() {
                                ui.add_space(8.);
                                ui.label(
                                    RichText::new(status)
                                        .size(12.5)
                                        .color(tone(ui, 0xe2b378, 0x92591a)),
                                );
                            }
                            ui.add_space(28.);
                            let col_width = (ui.available_width() - 48.).clamp(260., 600.);
                            ui.allocate_ui_with_layout(
                                vec2(col_width, 0.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.label(
                                        RichText::new("Recent projects")
                                            .font(heading())
                                            .size(13.)
                                            .color(muted(ui)),
                                    );
                                    ui.add_space(6.);
                                    if recents.is_empty() {
                                        ui.add_space(2.);
                                        ui.label(
                                            RichText::new("Folders you open will appear here.")
                                                .size(12.5)
                                                .color(muted(ui)),
                                        );
                                    }
                                    for path in &recents {
                                        let (rect, response) = ui.allocate_exact_size(
                                            vec2(col_width, 46.),
                                            Sense::click(),
                                        );
                                        let row = rect.shrink2(vec2(8., 2.));
                                        if response.hovered() || response.has_focus() {
                                            ui.painter().rect_filled(row, 6., chrome::hover(ui));
                                        }
                                        let badge = row.left_center() + vec2(20., 0.);
                                        ui.painter().rect_filled(
                                            Rect::from_center_size(badge, Vec2::splat(28.)),
                                            5.,
                                            tone(ui, 0x2a2d33, 0xeef1f5),
                                        );
                                        draw(ui.painter(), badge, Icon::Folder, chrome::ink(ui));
                                        let name = path
                                            .file_name()
                                            .map(|s| s.to_string_lossy().to_string())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| display_path(path));
                                        text_at(
                                            ui,
                                            row.left_center() + vec2(46., -8.),
                                            &name,
                                            FontId::proportional(14.),
                                            ui.visuals().text_color(),
                                            row.width() - 60.,
                                        );
                                        text_at(
                                            ui,
                                            row.left_center() + vec2(46., 9.),
                                            &display_path(path),
                                            FontId::proportional(11.5),
                                            muted(ui),
                                            row.width() - 60.,
                                        );
                                        if response
                                            .on_hover_text(format!(
                                                "Open {}",
                                                display_path(path)
                                            ))
                                            .clicked()
                                        {
                                            open = Some(path.clone());
                                        }
                                    }
                                },
                            );
                        });
                        ui.add_space(32.);
                    });
            });
        if picked_folder {
            self.pick_folder();
        } else if picked_file {
            self.pick_file();
        } else if let Some(path) = open {
            self.open_recent(path);
        }
    }

    fn bottom_panel(&mut self, ctx: &Context) {
        use chrome::{heading, muted, strip, tool};
        use icons::Icon;
        TopBottomPanel::bottom("output")
            .frame(chrome::panel_frame(ctx).outer_margin(Margin {
                left: 2.,
                right: 2.,
                top: 4.,
                bottom: 0.,
            }))
            .resizable(true)
            .show_separator_line(false)
            .default_height(240.)
            .height_range(116.0..=(ctx.available_rect().height() - 180.).max(116.))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                strip(ui, 36., |ui| {
                    for (tab, title) in [
                        (PanelTab::Output, "Output"),
                        (PanelTab::Search, "Search"),
                        (PanelTab::Locations, "Locations"),
                        (PanelTab::Docs, "Docs"),
                        (PanelTab::Terminal, "Terminal"),
                    ] {
                        let active = self.layout.panel == tab;
                        let text = RichText::new(title).font(heading()).color(if active {
                            ui.visuals().text_color()
                        } else {
                            muted(ui)
                        });
                        let r = ui.add_sized(
                            [chrome::measure(ui, title) + 20., 28.],
                            Button::new(text).frame(false),
                        );
                        if active {
                            let y = ui.max_rect().bottom() - 1.5;
                            ui.painter().hline(
                                r.rect.x_range(),
                                y,
                                Stroke::new(2.0_f32, ui.visuals().hyperlink_color),
                            );
                        } else if r.clicked() {
                            if tab == PanelTab::Terminal {
                                self.toggle_terminal()
                            } else {
                                self.layout.panel = tab
                            }
                        }
                    }
                    ui.add_space(8.);
                    let width = (ui.available_width() - 110.).max(1.);
                    let text = if self.layout.panel == PanelTab::Terminal {
                        if transport::active() {
                            "Remote shell".to_string()
                        } else if cfg!(windows) {
                            "cmd.exe".to_string()
                        } else {
                            std::env::var("SHELL").unwrap_or_else(|_| "sh".into())
                        }
                    } else {
                        match self.layout.panel {
                            PanelTab::Output => self.runner.last.join(" "),
                            PanelTab::Search => format!("{} matches", self.search.results.len()),
                            PanelTab::Locations => {
                                format!("{} locations", self.language.hits.len())
                            }
                            _ => String::new(),
                        }
                    };
                    ui.add_sized(
                        [width, 22.],
                        Label::new(RichText::new(&text).color(muted(ui)).monospace()).truncate(),
                    )
                    .on_hover_text(text);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if tool(ui, Icon::Hide, "Hide panel", false).clicked() {
                            self.layout.bottom = false
                        }
                        if self.layout.panel == PanelTab::Terminal {
                            self.shell_tools(ui)
                        } else if self.layout.panel == PanelTab::Output {
                            if tool(ui, Icon::Copy, "Copy output", false).clicked() {
                                ui.output_mut(|o| o.copied_text = self.runner.log.clone())
                            }
                            if let Some(t) = &mut self.runner.task {
                                if tool(
                                    ui,
                                    Icon::Stop,
                                    &self.settings.values.hint("Stop", "Ctrl+F2"),
                                    false,
                                )
                                .clicked()
                                {
                                    t.stop()
                                }
                            } else if !self.runner.last.is_empty()
                                && tool(
                                    ui,
                                    Icon::Refresh,
                                    &self.settings.values.hint("Repeat", "Shift+F10"),
                                    false,
                                )
                                .clicked()
                            {
                                self.launch(self.runner.last.clone())
                            }
                        }
                    });
                });
                ui.spacing_mut().item_spacing.y = 5.;
                Frame::none()
                    .inner_margin(Margin::symmetric(12., 8.))
                    .show(ui, |ui| {
                        if self.layout.panel == PanelTab::Terminal {
                            self.shell_panel(ui);
                            return;
                        }
                        let output = self.layout.panel == PanelTab::Output;
                        if let Some(t) = self.runner.task.as_mut().filter(|_| output) {
                            if t.child.stdin.is_some() {
                                ui.horizontal(|ui| {
                                    let input = ui.add(
                                        TextEdit::singleline(&mut self.runner.input)
                                            .hint_text("Program input"),
                                    );
                                    if ui.button("Send").clicked()
                                        || input.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        if let Some(w) = &mut t.child.stdin {
                                            let _ = writeln!(w, "{}", self.runner.input);
                                            self.runner.input.clear();
                                            input.request_focus()
                                        }
                                    }
                                    if ui.button("EOF").clicked() {
                                        t.child.stdin.take();
                                    }
                                });
                            }
                        }
                        let (links, text, empty): (&[Location], &str, &str) = match self
                            .layout
                            .panel
                        {
                            PanelTab::Output => (
                                &self.runner.build_links,
                                self.runner.log.as_str(),
                                "Build the project to see compiler output.",
                            ),
                            PanelTab::Search => (&self.search.results, "", "No search results."),
                            PanelTab::Locations => (&self.language.hits, "", "No locations."),
                            PanelTab::Docs => (&[], &self.language.documentation, "No docs."),
                            PanelTab::Terminal => return,
                        };
                        let running = output && self.runner.task.is_some();
                        let go = ScrollArea::both()
                            .id_salt(self.layout.panel)
                            .stick_to_bottom(running)
                            .show(ui, |ui| {
                                if links.is_empty() && text.is_empty() && !running {
                                    ui.label(RichText::new(empty).color(muted(ui)));
                                }
                                let mut go = None;
                                for (p, line, col, label) in links {
                                    ui.horizontal(|ui| {
                                        let path =
                                            p.strip_prefix(self.root_path()).unwrap_or(p).display();
                                        if ui
                                            .link(format!("{}:{}:{}", path, line + 1, col + 1))
                                            .clicked()
                                        {
                                            go = Some((p.clone(), *line, *col))
                                        }
                                        ui.monospace(label);
                                    });
                                }
                                ui.monospace(text);
                                go
                            })
                            .inner;
                        if let Some((p, line, col)) = go {
                            self.go_to(p, line, col)
                        }
                    });
            });
    }

    fn close_dialog(&mut self, ctx: &Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.cancel_close(ctx);
            return;
        }
        Area::new(Id::new("close-shade"))
            .order(Order::Middle)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .show(ctx, |ui| {
                let rect = ctx.screen_rect();
                ui.allocate_rect(rect, Sense::click_and_drag());
                ui.painter()
                    .rect_filled(rect, 0., Color32::from_black_alpha(108));
            });
        Window::new("Unsaved changes")
            .collapsible(false)
            .title_bar(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .frame(Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| self.close_content(ui));
    }

    fn close_content(&mut self, ui: &mut Ui) {
        ui.set_width(430.);
        ui.spacing_mut().item_spacing.y = 10.;
        let project = self
            .session
            .close_prompt
            .as_ref()
            .is_some_and(|p| p.target == CloseTarget::Project);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
            let amber = chrome::tone(ui, 0xe2b378, 0x955f1b);
            icons::draw(ui.painter(), r.center(), icons::Icon::File, amber);
            let title = if project {
                "Save changes before closing the project?"
            } else {
                "Save changes before closing?"
            };
            ui.label(RichText::new(title).font(chrome::heading()).size(16.));
        });
        ui.label("These files have unsaved changes:");
        ScrollArea::vertical().max_height(180.).show(ui, |ui| {
            for path in self.dirty_paths() {
                let text = path
                    .strip_prefix(self.root_path())
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                ui.add(Label::new(RichText::new(text.clone()).monospace()).truncate())
                    .on_hover_text(chrome::display_path(&path));
            }
        });
        if let Some(error) = self
            .session
            .close_prompt
            .as_ref()
            .and_then(|p| p.error.as_deref())
        {
            ui.colored_label(chrome::tone(ui, 0xe2b378, 0x955f1b), error);
        }
        ui.add_space(3.);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let primary = Button::new(RichText::new("Save & Close").color(Color32::WHITE))
                    .fill(chrome::rgb(0x316ac5));
                if ui.add(primary).clicked() {
                    self.save_and_close(ui.ctx(), true);
                }
                if ui
                    .button("Save")
                    .on_hover_text("Save files and keep the editor open")
                    .clicked()
                {
                    self.save_and_close(ui.ctx(), false);
                }
                if ui
                    .button("Cancel")
                    .on_hover_text("Keep unsaved buffers and cancel closing")
                    .clicked()
                {
                    self.cancel_close(ui.ctx());
                }
            });
        });
    }

    fn trust_dialog(&mut self, ctx: &Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.workspace.confirm = false;
            return;
        }
        Area::new(Id::new("trust-shade"))
            .order(Order::Middle)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .show(ctx, |ui| {
                let rect = ctx.screen_rect();
                ui.allocate_rect(rect, Sense::click_and_drag());
                ui.painter()
                    .rect_filled(rect, 0., Color32::from_black_alpha(108));
            });
        Window::new("Trust workspace")
            .collapsible(false)
            .title_bar(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .frame(Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| self.trust_content(ui));
    }

    fn trust_content(&mut self, ui: &mut Ui) {
        ui.set_width(400.);
        ui.spacing_mut().item_spacing.y = 10.;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
            let amber = chrome::tone(ui, 0xe2b378, 0x955f1b);
            icons::draw(ui.painter(), r.center(), icons::Icon::Lock, amber);
            ui.label(
                RichText::new("Trust this workspace?")
                    .font(chrome::heading())
                    .size(16.),
            );
        });
        let path = chrome::display_path(self.root_path());
        let label = RichText::new(&path).monospace().color(chrome::muted(ui));
        ui.add(Label::new(label).truncate()).on_hover_text(path);
        ui.label("Language servers, builds and scripts can run code with your permissions.");
        ui.label(
            "You can keep editing in restricted mode. Trust lasts until you close this project.",
        );
        ui.add_space(3.);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = Button::new(RichText::new("Trust and load").color(Color32::WHITE))
                    .fill(chrome::rgb(0x316ac5));
                if ui.add(button).clicked() {
                    self.workspace.confirm = false;
                    self.workspace.trusted = true;
                    self.analyze();
                    let was_visible = self.layout.bottom;
                    let shell = was_visible && self.layout.panel == PanelTab::Terminal;
                    if self.project.after_trust.is_none()
                        && self.cargo().is_some()
                        && self
                            .workspace
                            .files
                            .contains(&self.root_path().join("Cargo.toml"))
                    {
                        self.exec("cargo metadata --no-deps --format-version 1");
                    }
                    self.layout.bottom = was_visible;
                    if shell {
                        self.toggle_terminal()
                    }
                    self.layout.cargo_open = true;
                    if self.layout.side != 4 {
                        self.layout.side = 0;
                        self.layout.tree = ui.ctx().screen_rect().width() >= 1020.;
                    }
                }
                if ui.button("Keep restricted").clicked() {
                    self.workspace.confirm = false
                }
            });
        });
    }
}

#[test]
#[ignore = "requires cargo build-plugins"]
fn wasm_plugins_survive_close_and_reopen_without_project_state() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("demo.rs");
    fs::write(&file, "fn demo() {}").unwrap();
    let mut ide = Ide::new_in(Some(file.clone()), dir.path().join("state"));
    let _plugins = plugins::test_rust(&mut ide);
    plugins::enable_test_git(&mut ide);
    let before = ide.plugins.git().unwrap();
    ide.plugins.test = "previous_project".into();
    ide.workspace.trusted = true;
    ide.close_project();
    let ctx = Context::default();
    chrome::install_fonts(&ctx);
    let _ = ctx.run(Default::default(), |ctx| ide.draw(ctx));
    assert!(ide.workspace.root.is_none() && !ide.workspace.trusted && ide.plugins.test.is_empty());
    let start = Instant::now();
    while ide.plugins.git().is_none() || !ide.plugins.has_language("rust") {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(10));
        let _ = ctx.run(Default::default(), |ctx| ide.draw(ctx));
    }
    ide.open_project(file);
    assert!(!ide.workspace.trusted && ide.cargo().is_some() && ide.plugins.cache.is_none());
    assert!(!std::sync::Arc::ptr_eq(
        &before,
        &ide.plugins.git().unwrap()
    ));
}
