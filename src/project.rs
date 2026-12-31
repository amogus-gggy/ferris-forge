//! Project tree commands. The path is captured on the row that owns the menu.
use super::*;
#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
use icons::Icon;
use std::io;
use std::path::Component;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    New(&'static str),
    Folder,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Rename,
    Move,
    Trash,
    Absolute,
    Relative,
    Find,
    Reveal,
    Terminal,
    Refresh,
    History,
    Diff,
    Run,
    Cargo(&'static str),
    ReplaceShell,
}
use Action::*;
#[derive(Default)]
pub struct Project {
    pub empty: Vec<PathBuf>,
    pub scope: Option<PathBuf>,
    pub reveal: Option<PathBuf>,
    clipboard: Option<(PathBuf, bool)>,
    dialog: Option<Dialog>,
    pub after_trust: Option<(PathBuf, Action)>,
}
struct Dialog {
    path: PathBuf,
    action: Action,
    title: &'static str,
    input: String,
    error: String,
    focus: bool,
}
impl Project {
    pub fn busy(&self) -> bool {
        self.dialog.is_some()
    }
    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }
}

fn item(ui: &mut Ui, icon: Option<Icon>, title: &str) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(196.), 23.), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, 3., ui.visuals().selection.bg_fill);
    }
    let color = if ui.is_enabled() {
        chrome::ink(ui)
    } else {
        chrome::muted(ui)
    };
    if let Some(icon) = icon {
        icons::draw(
            ui.painter(),
            rect.left_center() + vec2(13., 0.),
            icon,
            color,
        );
    }
    ui.painter().text(
        rect.left_center() + vec2(30., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.),
        color,
    );
    if response.clicked() {
        ui.close_menu();
        true
    } else {
        false
    }
}

fn submenu(ui: &mut Ui, icon: Icon, title: &str, content: impl FnOnce(&mut Ui)) {
    let mut label = text::LayoutJob::default();
    label.append(
        title,
        30. - ui.spacing().button_padding.x,
        TextFormat::simple(FontId::proportional(13.), chrome::ink(ui)),
    );
    let response = ui
        .menu_button(label, |ui| {
            ui.set_width(200.);
            ui.spacing_mut().item_spacing.y = 1.;
            content(ui)
        })
        .response;
    icons::draw(
        ui.painter(),
        response.rect.left_center() + vec2(13., 0.),
        icon,
        chrome::ink(ui),
    );
}
#[derive(Clone, Copy)]
pub struct Menu {
    pub paste: bool,
    pub rust: bool,
    pub python: bool,
    pub git: bool,
}
impl Menu {
    pub fn show(self, response: &Response, path: &Path, dir: bool, root: bool) -> Option<Action> {
        let mut answer = None;
        response.context_menu(|ui| {
            ui.set_width(225.);
            ui.spacing_mut().item_spacing.y = 1.;
            ui.spacing_mut().interact_size.y = 23.;
            let mut option = |ui: &mut Ui, icon, label, action| {
                if item(ui, icon, label) {
                    answer = Some(action)
                }
            };
            if !dir {
                option(ui, Some(Icon::File), "Open", Open)
            }
            submenu(ui, Icon::Add, "New", |ui| {
                ui.set_width(196.);
                option(ui, Some(Icon::File), "File", New(""));
                option(ui, Some(Icon::Folder), "Directory", Folder);
                if self.rust {
                    option(ui, Some(Icon::Rust), "Rust File", New("rs"))
                }
                if self.python {
                    option(ui, Some(Icon::File), "Python File", New("py"))
                }
            });
            ui.separator();
            if !root {
                option(ui, None, "Cut", Cut);
                option(ui, Some(Icon::Copy), "Copy", Copy);
            }
            ui.add_enabled_ui(self.paste, |ui| option(ui, None, "Paste", Paste));
            submenu(ui, Icon::Copy, "Copy Path / Reference", |ui| {
                ui.set_width(200.);
                option(ui, None, "Absolute Path", Absolute);
                option(ui, None, "Path from Project Root", Relative);
            });
            if !root {
                option(ui, None, "Duplicate…", Duplicate);
                ui.separator();
                option(ui, None, "Rename…", Rename);
                option(ui, None, "Move…", Move);
                option(ui, None, "Move to Trash…", Trash);
            }
            ui.separator();
            option(
                ui,
                Some(Icon::Search),
                if dir {
                    "Find in Files…"
                } else {
                    "Find in File…"
                },
                Find,
            );
            if !dir && self.python && path.extension().is_some_and(|e| e == "py" || e == "pyw") {
                option(ui, Some(Icon::Run), "Run Python", Run);
            }
            if self.rust
                && (dir
                    || path.ends_with("Cargo.toml")
                    || path.extension().is_some_and(|e| e == "rs"))
            {
                submenu(ui, Icon::Package, "Cargo", |ui| {
                    for (label, sub, icon) in [
                        ("Run", "run", Icon::Run),
                        ("Build", "build", Icon::Build),
                        ("Check", "check", Icon::Check),
                        ("Test", "test", Icon::Test),
                        ("Clippy", "clippy", Icon::Check),
                    ] {
                        option(ui, Some(icon), label, Cargo(sub))
                    }
                });
            }
            option(ui, Some(Icon::Terminal), "Open in Terminal", Terminal);
            option(
                ui,
                Some(Icon::Folder),
                if cfg!(windows) {
                    "Show in Explorer"
                } else if cfg!(target_os = "macos") {
                    "Reveal in Finder"
                } else {
                    "Show in File Manager"
                },
                Reveal,
            );
            if self.git {
                submenu(ui, Icon::Branch, "Git", |ui| {
                    option(ui, Some(Icon::Branch), "Show History", History);
                    option(ui, None, "Show Diff", Diff);
                });
            }
            option(ui, Some(Icon::Refresh), "Refresh", Refresh);
        });
        answer
    }
}

fn folder_of(path: &Path) -> &Path {
    if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    }
}
fn check_path(root: &Path, p: &Path) -> io::Result<()> {
    if !p.starts_with(root) || p.is_symlink() || p.canonicalize()? != p {
        return Err(io::Error::other(
            "The path changed or is outside this project. Refresh the tree.",
        ));
    }
    Ok(())
}
fn validate(name: &str) -> io::Result<()> {
    let mut parts = Path::new(name).components();
    if !matches!(parts.next(), Some(Component::Normal(_)))
        || parts.next().is_some()
        || name.trim().is_empty()
        || name.contains(['/', '\\', ':', '\0'])
        || name.eq_ignore_ascii_case(".git")
        || cfg!(windows) && name.ends_with(['.', ' '])
    {
        return Err(io::Error::other("Enter a single valid name without a path"));
    }
    Ok(())
}

fn copy_tree(source: &Path, target: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if meta.is_file() {
        let mut input = fs::File::open(source)?;
        let mut output = fs::File::create_new(target)?;
        io::copy(&mut input, &mut output)?;
        output.set_permissions(meta.permissions())
    } else if meta.is_dir() {
        fs::create_dir(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_tree(&entry.path(), &target.join(entry.file_name()))?
        }
        Ok(())
    } else {
        Err(io::Error::other(
            "Copying links and special files is unsupported",
        ))
    }
}

fn reveal(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = Command::new("explorer.exe");
        if !path.is_dir() {
            cmd.arg("/select,");
        }
        cmd.arg(chrome::display_path(path));
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = Command::new("open");
        cmd.arg("-R").arg(path);
        cmd
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut cmd = {
        let mut cmd = Command::new("xdg-open");
        cmd.arg(folder_of(path));
        cmd
    };
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl Ide {
    fn project_folder<'a>(&self, p: &'a Path) -> &'a Path {
        if self.remote.session.is_some() {
            if self.workspace.files.iter().any(|f| f == p) {
                p.parent().unwrap_or(p)
            } else {
                p
            }
        } else {
            folder_of(p)
        }
    }
    pub fn refresh_project(&mut self) {
        if let Some(s) = &self.remote.session {
            s.request(json!(["scan"]));
            return;
        }
        let root = self.root_path().to_path_buf();
        self.workspace.files = scan(&root, &mut self.project.empty);
    }
    fn open_item(&mut self, path: &Path) {
        if let Some(i) = self.tabs.docs.iter().position(|d| d.path == path) {
            self.activate_tab(i)
        } else {
            self.open(path.to_owned(), 0)
        }
    }
    pub fn project_action(&mut self, path: PathBuf, action: Action, ctx: &Context) {
        if let Err(e) = self.dispatch_project(path, action, ctx) {
            self.project.dialog = Some(Dialog {
                path: self.root_path().to_path_buf(),
                action: Refresh,
                title: "Project",
                input: String::new(),
                error: e.to_string(),
                focus: false,
            });
        }
    }
    fn dispatch_project(&mut self, path: PathBuf, action: Action, ctx: &Context) -> io::Result<()> {
        if action == Refresh {
            self.refresh_project();
            return Ok(());
        }
        if self.remote.session.is_some() {
            if !path.starts_with(self.root_path())
                || matches!(action, Copy | Cut | Paste | Trash | Duplicate | Reveal)
            {
                return Err(io::Error::other(
                    "Use the remote terminal for this operation",
                ));
            }
        } else {
            check_path(self.root_path(), &path)?;
        }
        if path == self.root_path()
            && matches!(action, Move | Trash | Rename | Cut | Copy | Duplicate)
        {
            return Err(io::Error::other(
                "The project root cannot be moved, copied or removed",
            ));
        }
        if !self.workspace.trusted && matches!(action, Terminal | Run | Cargo(_) | History | Diff) {
            self.project.after_trust = Some((path, action));
            self.workspace.confirm = true;
            return Ok(());
        }
        let relative = path.strip_prefix(self.root_path()).unwrap();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match action {
            Open => self.open_item(&path),
            Find => {
                if self.project_folder(&path) == path {
                    self.project.scope = Some(path)
                } else {
                    self.project.scope = None;
                    self.open_item(&path)
                }
                self.tabs.focus = false;
                self.show_find()
            }
            Relative | Absolute => {
                let value = if action == Absolute {
                    chrome::display_path(&path)
                } else if relative.as_os_str().is_empty() {
                    ".".into()
                } else {
                    relative.to_string_lossy().into_owned()
                };
                ctx.output_mut(|o| o.copied_text = value);
                self.status = "Path copied".into()
            }
            Copy | Cut => {
                self.project.clipboard = Some((path, action == Cut));
                self.status = "Choose a destination and Paste".into()
            }
            Paste => {
                let (from, cut) = self
                    .project
                    .clipboard
                    .clone()
                    .ok_or_else(|| io::Error::other("Nothing to paste"))?;
                let target = self.project_folder(&path).join(
                    from.file_name()
                        .ok_or_else(|| io::Error::other("Invalid source"))?,
                );
                if !cut && from == target {
                    return self.dispatch_project(from, Duplicate, ctx);
                }
                self.transfer(&from, &target, cut)?;
                if cut {
                    self.project.clipboard = None
                }
            }
            Terminal if self.terminal.is_none() => self.shell_here(self.project_folder(&path))?,
            Reveal => reveal(&path)?,
            History | Diff => {
                let path = if relative.as_os_str().is_empty() {
                    ".".to_string()
                } else {
                    relative.to_string_lossy().into_owned()
                };
                self.project_git(path, action == History);
            }
            Cargo(sub) => {
                let manifest = self
                    .project_folder(&path)
                    .ancestors()
                    .take_while(|p| p.starts_with(self.root_path()))
                    .map(|p| p.join("Cargo.toml"))
                    .find(|p| self.workspace.files.contains(p))
                    .ok_or_else(|| {
                        io::Error::other("No Cargo.toml in this directory or its parents")
                    })?;
                if self.remote.session.is_none() {
                    check_path(self.root_path(), &manifest)?;
                }
                let mut args = vec![
                    "cargo".into(),
                    sub.into(),
                    "--manifest-path".into(),
                    manifest
                        .strip_prefix(self.root_path())
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                ];
                if matches!(sub, "check" | "build" | "clippy") {
                    args.push("--message-format=json".into());
                }
                if transport::active() {
                    args[3] = transport::unix(Path::new(&args[3]));
                }
                self.start_task(args, true);
            }
            Run => {
                if self.remote.session.is_some() && !self.tabs.docs.iter().any(|d| d.path == path) {
                    self.remote_read(&path, 0, 0, "run");
                    return Ok(());
                }
                self.open_item(&path);
                if self
                    .tabs
                    .docs
                    .get(self.tabs.active)
                    .is_some_and(|d| d.path == path)
                    && self.language().is_some_and(|l| l.language == "python")
                {
                    self.plugin_command(0)
                }
            }
            _ => {
                let (title, input) = match action {
                    New("rs") => ("New Rust File", String::new()),
                    New("py") => ("New Python File", String::new()),
                    New(_) => ("New File", String::new()),
                    Folder => ("New Directory", String::new()),
                    Rename => ("Rename", name.into_owned()),
                    Move => ("Move to Directory", String::new()),
                    Duplicate => ("Duplicate", format!("copy_{name}")),
                    Trash => ("Move to Trash?", String::new()),
                    Terminal => ("Replace Terminal Session?", String::new()),
                    _ => return Ok(()),
                };
                self.project.dialog = Some(Dialog {
                    path,
                    action: if action == Terminal {
                        ReplaceShell
                    } else {
                        action
                    },
                    title,
                    input,
                    error: String::new(),
                    focus: true,
                });
            }
        }
        Ok(())
    }

    fn transfer(&mut self, source: &Path, dest: &Path, moving: bool) -> io::Result<()> {
        if source == self.root_path() || dest.starts_with(source) {
            return Err(io::Error::other(
                "Choose a different destination outside the source",
            ));
        }
        check_path(self.root_path(), source)?;
        let parent = dest
            .parent()
            .ok_or_else(|| io::Error::other("Invalid destination"))?;
        check_path(self.root_path(), parent)?;
        if dest.try_exists()? || dest.is_symlink() {
            return Err(io::Error::other(
                "A file or directory with that name already exists",
            ));
        }
        if moving {
            fs::rename(source, dest)?;
            let update = |p: &mut PathBuf| {
                if let Ok(rest) = p.strip_prefix(source) {
                    *p = if rest.as_os_str().is_empty() {
                        dest.to_owned()
                    } else {
                        dest.join(rest)
                    }
                }
            };
            for doc in &mut self.tabs.docs {
                if doc.path.starts_with(source) {
                    update(&mut doc.path);
                    doc.jump = Some(doc.cursor);
                }
            }
            for (p, _) in self
                .tabs
                .history
                .iter_mut()
                .chain(&mut self.tabs.forward)
                .chain(&mut self.tabs.closed_tabs)
            {
                update(p)
            }
            if let Some(scope) = &mut self.project.scope {
                update(scope)
            }
            if let Some((p, _)) = &mut self.project.clipboard {
                update(p)
            }
            self.invalidate_paths();
        } else {
            if self
                .tabs
                .docs
                .iter()
                .any(|d| d.path.starts_with(source) && d.dirty())
            {
                return Err(io::Error::other("Save changes before copying"));
            }
            // Build a complete copy in the destination directory before publishing it.
            let tmp = tempfile::tempdir_in(parent)?;
            let copy = tmp.path().join("copy");
            copy_tree(source, &copy)?;
            fs::rename(copy, dest)?;
        }
        self.refresh_project();
        self.project.reveal = Some(dest.to_owned());
        self.persist();
        Ok(())
    }
    fn invalidate_paths(&mut self) {
        self.language.hits.clear();
        self.search.results.clear();
        self.runner.build_links.clear();
        self.edits.preview.clear();
        self.edits.undo.clear();
        self.language.pending = None;
        self.language.completions = None;
        self.nav = Default::default();
        self.runner.metadata = Value::Null;
        self.runner.last.clear();
        self.language.idle_server = None;
    }

    fn execute_dialog(&mut self, d: &Dialog) -> io::Result<()> {
        if d.action == Refresh {
            return Ok(());
        }
        if let Some(s) = &self.remote.session {
            let name = d.input.trim();
            let rel = |p: &Path| transport::unix(p.strip_prefix(self.root_path()).unwrap());
            match d.action {
                Folder | New(_) => {
                    validate(name)?;
                    let mut dest = self.project_folder(&d.path).join(name);
                    if let New(ext) = d.action {
                        if !ext.is_empty() && dest.extension().is_none() {
                            dest.set_extension(ext);
                        }
                    }
                    s.request(json!(["new", rel(&dest), d.action == Folder]));
                }
                Rename | Move => {
                    if s.busy() {
                        return Err(io::Error::other("Wait for save"));
                    }
                    let dest = if d.action == Rename {
                        validate(name)?;
                        d.path.with_file_name(name)
                    } else {
                        let mut folder = self.root_path().to_owned();
                        for part in name.split('/') {
                            if part != "." {
                                validate(part)?;
                                folder.push(part);
                            }
                        }
                        folder.join(d.path.file_name().unwrap())
                    };
                    s.request(json!(["move", rel(&d.path), rel(&dest)]));
                }
                ReplaceShell => self.shell_here(self.project_folder(&d.path))?,
                _ => return Err(io::Error::other("Unsupported remote operation")),
            }
            return Ok(());
        }
        check_path(self.root_path(), &d.path)?;
        let name = d.input.trim();
        let p = &d.path;
        match d.action {
            Folder | New(_) => {
                validate(name)?;
                let mut path = folder_of(p).join(name);
                if let New(ext) = d.action {
                    if !ext.is_empty() && path.extension().is_none() {
                        path.set_extension(ext);
                    }
                    fs::File::create_new(&path)?;
                    self.open_item(&path);
                } else {
                    fs::create_dir(&path)?
                }
                self.project.reveal = Some(path);
                self.refresh_project();
            }
            Rename | Duplicate => {
                validate(name)?;
                self.transfer(p, &p.with_file_name(name), d.action == Rename)?;
            }
            Move => {
                if name.is_empty() {
                    return Err(io::Error::other(
                        "Enter a directory or . for the project root",
                    ));
                }
                let mut dir = self.root_path().to_path_buf();
                for part in Path::new(name).components() {
                    match part {
                        Component::CurDir => (),
                        Component::Normal(s) => {
                            validate(&s.to_string_lossy())?;
                            dir.push(s);
                        }
                        _ => return Err(io::Error::other("Use a project-relative directory")),
                    }
                }
                self.transfer(p, &dir.join(p.file_name().unwrap()), true)?;
            }
            Trash => {
                if p == self.root_path()
                    || self
                        .tabs
                        .docs
                        .iter()
                        .any(|doc| doc.path.starts_with(p) && doc.dirty())
                {
                    return Err(io::Error::other("Save changed files before removing them"));
                }
                trash::delete(p).map_err(io::Error::other)?;
                let current = self.tabs.docs.get(self.tabs.active).map(|d| d.path.clone());
                self.tabs.docs.retain(|d| !d.path.starts_with(p));
                self.tabs.active = self
                    .tabs
                    .docs
                    .iter()
                    .position(|d| Some(&d.path) == current.as_ref())
                    .unwrap_or_else(|| {
                        self.tabs.active.min(self.tabs.docs.len().saturating_sub(1))
                    });
                self.tabs.history.retain(|(f, _)| !f.starts_with(p));
                self.tabs.forward.retain(|(f, _)| !f.starts_with(p));
                self.tabs.closed_tabs.retain(|(f, _)| !f.starts_with(p));
                self.project.clipboard = None;
                self.project.scope = None;
                self.invalidate_paths();
                self.refresh_project();
                self.persist();
            }
            ReplaceShell => self.shell_here(self.project_folder(p))?,
            _ => (),
        }
        Ok(())
    }

    pub fn project_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.project.dialog.take() else {
            return;
        };
        let mut open = true;
        let mut apply = false;
        let mut cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        Area::new(Id::new("project-dialog-shade"))
            .order(Order::Middle)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .show(ctx, |ui| {
                let rect = ctx.screen_rect();
                ui.allocate_rect(rect, Sense::click_and_drag());
                ui.painter()
                    .rect_filled(rect, 0., Color32::from_black_alpha(85));
            });
        Window::new(d.title)
            .open(&mut open)
            .id(Id::new("project-file-dialog"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(400.);
                ui.spacing_mut().item_spacing.y = 10.;
                if d.action != Refresh {
                    let subject = if matches!(d.action, Folder | New(_) | ReplaceShell) {
                        self.project_folder(&d.path)
                    } else {
                        &d.path
                    };
                    ui.label(RichText::new(chrome::display_path(subject)).weak());
                }
                let button = match d.action {
                    Trash => {
                        ui.label("Move this item and all its contents to the system trash?");
                        "Move to Trash"
                    }
                    ReplaceShell => {
                        ui.label("This will end the current shell and start a new one here.");
                        "Replace Session"
                    }
                    Refresh => "Close",
                    _ => {
                        let hint = if d.action == Move {
                            "Existing directory relative to project root, e.g. src or ."
                        } else {
                            "Name"
                        };
                        let mut field = TextEdit::singleline(&mut d.input)
                            .hint_text(hint)
                            .desired_width(f32::INFINITY)
                            .show(ui);
                        if d.focus {
                            field.response.request_focus();
                            let end = d.input.chars().count();
                            field
                                .state
                                .cursor
                                .set_char_range(Some(text::CCursorRange::two(
                                    text::CCursor::new(0),
                                    text::CCursor::new(end),
                                )));
                            field.state.store(ctx, field.response.id);
                            d.focus = false;
                        }
                        apply =
                            field.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        match d.action {
                            Move => "Move",
                            Rename => "Rename",
                            Duplicate => "Duplicate",
                            _ => "Create",
                        }
                    }
                };
                if !d.error.is_empty() {
                    ui.colored_label(chrome::tone(ui, 0xff8585, 0xa32d2d), &d.error);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut b = Button::new(button);
                    if d.action == Trash {
                        b = b.fill(chrome::rgb(0xa23539))
                    }
                    apply |= ui.add(b).clicked();
                    if d.action != Refresh {
                        cancel |= ui.button("Cancel").clicked();
                    }
                });
            });
        if open && !cancel {
            if apply {
                match self.execute_dialog(&d) {
                    Ok(()) => return,
                    Err(e) => d.error = e.to_string(),
                }
            }
            self.project.dialog = Some(d)
        }
    }
}
