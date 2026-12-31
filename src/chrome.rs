use super::*;
use icons::{draw, Icon};

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    #[cfg(windows)]
    let (base, ui, code) = (
        PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
            .join("Fonts"),
        ["segoeui.ttf", "arial.ttf"],
        ["consola.ttf", "CascadiaMono.ttf"],
    );
    #[cfg(not(windows))]
    let (base, ui, code) = (
        PathBuf::from("/usr/share/fonts"),
        [
            "truetype/dejavu/DejaVuSans.ttf",
            "dejavu-sans-fonts/DejaVuSans.ttf",
        ],
        [
            "truetype/dejavu/DejaVuSansMono.ttf",
            "dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
        ],
    );
    for (family, candidates) in [
        (FontFamily::Proportional, ui),
        (FontFamily::Monospace, code),
    ] {
        for name in candidates {
            if let Ok(bytes) = fs::read(base.join(name)) {
                fonts
                    .font_data
                    .insert(name.into(), FontData::from_owned(bytes));
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .insert(0, name.into());
                break;
            }
        }
    }
    for (family, name, bytes) in [
        (
            FontFamily::Proportional,
            "Inter",
            include_bytes!("../assets/fonts/Inter-Regular.otf").as_slice(),
        ),
        (
            FontFamily::Monospace,
            "JetBrains Mono",
            include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes));
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.into());
    }
    fonts.font_data.insert(
        "Inter SemiBold".into(),
        FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.otf")),
    );
    let mut names = fonts.families[&FontFamily::Proportional].clone();
    names.insert(0, "Inter SemiBold".to_owned());
    fonts
        .families
        .insert(FontFamily::Name("Heading".into()), names);
    ctx.set_fonts(fonts);
}

pub fn brand_texture(ctx: &Context) -> TextureHandle {
    if let Some(texture) = ctx.data_mut(|data| data.get_temp::<TextureHandle>(Id::new("brand"))) {
        return texture;
    }
    let icon = icons::app_icon();
    let image =
        ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let texture = ctx.load_texture(APP_NAME, image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(Id::new("brand"), texture.clone()));
    texture
}

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
pub fn tone(ui: &Ui, dark: u32, light: u32) -> Color32 {
    rgb(if ui.visuals().dark_mode { dark } else { light })
}
pub fn ink(ui: &Ui) -> Color32 {
    tone(ui, 0xc2c6cf, 0x505763)
}
pub fn muted(ui: &Ui) -> Color32 {
    tone(ui, 0x929aa7, 0x687282)
}
pub fn green(ui: &Ui) -> Color32 {
    tone(ui, 0x5abb80, 0x20804a)
}
pub fn heading() -> FontId {
    FontId::new(13., FontFamily::Name("Heading".into()))
}
pub fn hover(ui: &Ui) -> Color32 {
    tone(ui, 0x313338, 0xe8ebef)
}
pub fn separator(ui: &Ui) -> Stroke {
    Stroke::new(1.0_f32, tone(ui, 0x2d2f33, 0xdfe2e7))
}
pub fn theme(ctx: &Context, light: bool) {
    let mut style = (*ctx.style()).clone();
    let mut v = if light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    let color = |d, l| rgb(if light { l } else { d });
    v.panel_fill = color(0x1b1c1e, 0xffffff);
    v.window_fill = color(0x282a2e, 0xffffff);
    v.extreme_bg_color = color(0x191a1c, 0xf7f8fa);
    v.faint_bg_color = color(0x222428, 0xf1f5fb);
    v.hyperlink_color = color(0x78aafa, 0x235fb5);
    v.window_stroke = Stroke::new(1.0_f32, color(0x45484f, 0xd4d7dc));
    v.window_rounding = Rounding::same(7.);
    v.selection.bg_fill = color(0x25436a, 0xc8defd);
    v.selection.stroke = Stroke::new(1.0_f32, color(0x8cbaff, 0x2365bd));
    let w = &mut v.widgets;
    w.noninteractive.fg_stroke.color = color(0xd2d5dd, 0x292d34);
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, color(0x34363a, 0xdfe2e7));
    w.inactive.weak_bg_fill = color(0x32353b, 0xebedf1);
    w.inactive.fg_stroke.color = color(0xc8cdd6, 0x323741);
    w.inactive.bg_stroke = Stroke::new(1.0_f32, color(0x41444b, 0xd8dce1));
    w.hovered.bg_fill = color(0x3d414a, 0xdfebfc);
    w.hovered.weak_bg_fill = w.hovered.bg_fill;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, color(0x535861, 0xbac3d2));
    w.active.bg_stroke = v.selection.stroke;
    for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.rounding = Rounding::same(4.);
        s.expansion = 0.;
    }
    style.visuals = v;
    for role in [TextStyle::Body, TextStyle::Button] {
        style.text_styles.insert(role, FontId::proportional(13.));
    }
    style.text_styles.insert(TextStyle::Heading, heading());
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(13.));
    style.spacing.item_spacing = vec2(6., 5.);
    style.spacing.interact_size.y = 25.;
    style.spacing.button_padding = vec2(8., 4.);
    style.spacing.menu_margin = Margin::same(5.);
    style.spacing.scroll.bar_width = 9.;
    style.spacing.scroll.floating_allocated_width = 0.;
    style.spacing.scroll.bar_inner_margin = 0.;
    style.spacing.scroll.bar_outer_margin = 0.;
    ctx.set_style(style)
}

pub fn display_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.strip_prefix(r"\\?\").unwrap_or(&path).into()
}

pub fn text_at(ui: &Ui, at: Pos2, text: &str, font: FontId, color: Color32, width: f32) -> f32 {
    if width < 5. {
        return 0.;
    }
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let g = ui.fonts(|f| f.layout_job(job));
    let size = g.size();
    ui.painter().galley(at - vec2(0., size.y / 2.), g, color);
    size.x
}
pub fn measure(ui: &Ui, text: &str) -> f32 {
    ui.fonts(|f| {
        f.layout_no_wrap(text.to_owned(), FontId::proportional(13.), Color32::WHITE)
            .size()
            .x
    })
}
pub fn tool(ui: &mut Ui, icon: Icon, title: &str, selected: bool) -> Response {
    let (r, res) = ui.allocate_exact_size(Vec2::splat(28.), Sense::click());
    if selected || res.hovered() || res.has_focus() {
        let bg = if selected {
            tone(ui, 0x494c53, 0xd6dbe4)
        } else {
            tone(ui, 0x393c43, 0xe0e4eb)
        };
        ui.painter().rect_filled(r, 5., bg);
    }
    let color = match icon {
        Icon::Run | Icon::Test => green(ui),
        Icon::Stop => rgb(0xe87070),
        _ if selected => tone(ui, 0xf1f3f7, 0x1e2733),
        _ => ink(ui),
    };
    draw(ui.painter(), r.center(), icon, color);
    res.on_hover_text(title)
}
pub fn popup(ui: &mut Ui, button: &Response, contents: impl FnOnce(&mut Ui)) {
    let id = button.id.with("popup");
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id))
    }
    popup_below_widget(
        ui,
        id,
        button,
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(202.);
            ui.spacing_mut().item_spacing = vec2(4., 2.);
            contents(ui)
        },
    );
}
pub fn action(ui: &mut Ui, label: &str, shortcut: &str) -> bool {
    let (rect, r) =
        ui.allocate_exact_size(vec2(ui.available_width().max(202.), 26.), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, 4., ui.visuals().selection.bg_fill);
    }
    ui.painter().text(
        rect.left_center() + vec2(8., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.),
        ui.visuals().text_color(),
    );
    ui.painter().text(
        rect.right_center() - vec2(8., 0.),
        Align2::RIGHT_CENTER,
        shortcut,
        FontId::proportional(12.),
        muted(ui),
    );
    if r.clicked() {
        ui.memory_mut(|m| m.close_popup())
    }
    r.clicked()
}
pub fn strip(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(7., 0.)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 3.;
    content(&mut row);
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, separator(ui));
}
pub fn panel_frame(ctx: &Context) -> Frame {
    Frame::none()
        .fill(ctx.style().visuals.panel_fill)
        .outer_margin(Margin::symmetric(2., 0.))
        .rounding(8.)
}

impl Ide {
    pub fn pick_folder(&mut self) {
        if self.remote.session.is_some() {
            self.remote.open = true;
            return;
        }
        if let Some(p) = rfd::FileDialog::new().pick_folder() {
            self.open_project(p)
        }
    }
    pub fn pick_file(&mut self) {
        if self.remote.session.is_some() {
            self.nav.prompt("File");
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .pick_file()
            .and_then(|p| p.canonicalize().ok())
        {
            if self
                .workspace
                .root
                .as_deref()
                .is_some_and(|root| p.starts_with(root))
            {
                self.open(p, 0)
            } else {
                self.open_project(p)
            }
        }
    }
    fn file_menu(&mut self, ui: &mut Ui) {
        if action(ui, "Remote development…", "") {
            self.remote.open = true;
        }
        if action(ui, "Open folder…", self.settings.values.key("Ctrl+Shift+O")) {
            self.pick_folder()
        }
        if action(ui, "Open file…", self.settings.values.key("Ctrl+O")) {
            self.pick_file()
        }
        if self.workspace.root.is_some() && action(ui, "Close project", "") {
            self.close_project()
        }
        if action(ui, "Save all", self.settings.values.key("Ctrl+S")) {
            self.save_all();
        }
        ui.separator();
        if action(ui, "Project", self.settings.values.key("Alt+1")) {
            self.layout.tree = true;
            self.layout.side = 0
        }
        if action(ui, "Find", self.settings.values.key("Ctrl+F")) {
            self.show_find()
        }
        if action(ui, "Terminal", self.settings.values.key("Alt+F12")) {
            self.toggle_terminal()
        }
        if action(ui, "Settings…", self.settings.values.key("Ctrl+Alt+S")) {
            self.settings.begin(0)
        }
        if action(ui, "Tasks", "") {
            self.layout.cargo_open = true;
            if ui.ctx().screen_rect().width() < 1020. {
                self.layout.tree = false
            }
        }
        if !self.workspace.trusted && action(ui, "Trust workspace…", "") {
            self.workspace.confirm = true
        }
    }
    pub fn show_plugins(&mut self) {
        self.plugins.refresh();
        self.settings.begin(4);
    }
    pub fn show_find(&mut self) {
        self.search.matches.hidden = false;
        self.layout.side = 2;
        self.layout.tree = true;
        self.search.focus = true;
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 1000.;
        let medium = ui.available_width() >= 800.;
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        let project = root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        ui.spacing_mut().item_spacing.x = 4.;
        ui.add_space(8.);
        let logo = brand_texture(ui.ctx());
        ui.image((logo.id(), Vec2::splat(22.)))
            .on_hover_text(format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION")));
        let menu = tool(ui, Icon::Menu, "Main menu", false);
        popup(ui, &menu, |ui| self.file_menu(ui));
        if medium {
            ui.add_space(3.);
            if ui
                .add_enabled_ui(!self.tabs.history.is_empty(), |ui| {
                    tool(
                        ui,
                        Icon::Back,
                        &self.settings.values.hint("Back", "Ctrl+Alt+Left"),
                        false,
                    )
                })
                .inner
                .clicked()
            {
                self.navigate(false)
            }
            if ui
                .add_enabled_ui(!self.tabs.forward.is_empty(), |ui| {
                    tool(
                        ui,
                        Icon::Forward,
                        &self.settings.values.hint("Forward", "Ctrl+Alt+Right"),
                        false,
                    )
                })
                .inner
                .clicked()
            {
                self.navigate(true)
            }
            ui.add_space(5.);
        }
        let width = measure(ui, &project).min(if wide { 150. } else { 85. });
        let (rect, res) = ui.allocate_exact_size(vec2(width + 52., 30.), Sense::click());
        if res.hovered() {
            ui.painter().rect_filled(rect, 5., hover(ui));
        }
        let badge = rect.left_center() + vec2(14., 0.);
        ui.painter().rect_filled(
            Rect::from_center_size(badge, Vec2::splat(20.)),
            4.,
            rgb(0x8754c9),
        );
        let initials = project
            .chars()
            .filter(|c| c.is_uppercase())
            .take(2)
            .collect::<String>();
        let initials = if initials.len() < 2 {
            project.chars().take(2).collect::<String>().to_uppercase()
        } else {
            initials
        };
        ui.painter().text(
            badge,
            Align2::CENTER_CENTER,
            initials,
            FontId::monospace(11.),
            Color32::WHITE,
        );
        text_at(
            ui,
            rect.left_center() + vec2(31., 0.),
            &project,
            FontId::proportional(13.),
            ui.visuals().text_color(),
            width + 1.,
        );
        draw(
            ui.painter(),
            rect.right_center() - vec2(10., 0.),
            Icon::Down,
            ink(ui),
        );
        popup(ui, &res.on_hover_text(display_path(&root)), |ui| {
            if action(ui, "Show in Project", self.settings.values.key("Alt+1")) {
                self.layout.side = 0;
                self.layout.tree = true
            }
            if action(ui, "Open folder…", self.settings.values.key("Ctrl+Shift+O")) {
                self.pick_folder()
            }
            if action(ui, "Copy project path", "") {
                ui.output_mut(|o| o.copied_text = display_path(&root))
            }
            if action(ui, "Close project", "") {
                self.close_project()
            }
        });
        if wide && self.plugins.git().is_some() {
            if let Some(branch) = &self.workspace.branch {
                let size = measure(ui, branch).min(120.);
                let (r, button) = ui.allocate_exact_size(vec2(size + 46., 28.), Sense::click());
                if button.hovered() {
                    ui.painter().rect_filled(r, 4., hover(ui));
                }
                draw(
                    ui.painter(),
                    r.left_center() + vec2(14., 0.),
                    Icon::Branch,
                    ink(ui),
                );
                text_at(
                    ui,
                    r.left_center() + vec2(29., 0.),
                    branch,
                    FontId::proportional(13.),
                    ink(ui),
                    size + 1.,
                );
                draw(
                    ui.painter(),
                    r.right_center() - vec2(7., 0.),
                    Icon::Down,
                    ink(ui),
                );
                if button.clicked() {
                    self.open_git(2)
                }
            }
        }
        let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if cfg!(windows) {
                window_buttons(ui, max);
            }
            ui.add_space(6.);
            if tool(
                ui,
                Icon::Settings,
                &self.settings.values.hint("Settings", "Ctrl+Alt+S"),
                self.settings.open,
            )
            .clicked()
            {
                self.settings.begin(0);
            }
            if tool(
                ui,
                Icon::Search,
                &self.settings.values.hint("Find", "Ctrl+F"),
                false,
            )
            .clicked()
            {
                self.show_find()
            }
            if wide {
                ui.add_space(6.);
                ui.separator();
                ui.add_space(4.);
            }
            let actions = self
                .tools()
                .map(|l| {
                    l.commands
                        .iter()
                        .map(|cmd| cmd[0].clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let cargo = self.tools().is_some_and(|l| l.workspace == "cargo");
            let selected = (if cargo {
                self.runner.choice
            } else {
                self.plugins.choice
            })
            .min(actions.len().saturating_sub(1));
            let title = actions
                .get(selected)
                .map(String::as_str)
                .unwrap_or("Plugins…");
            let options = tool(ui, Icon::More, "Run actions", false);
            popup(ui, &options, |ui| {
                for (index, label) in actions.iter().enumerate() {
                    if action(ui, label, "") {
                        self.plugin_command(index)
                    }
                }
                if !actions.is_empty() {
                    ui.separator();
                }
                if actions.is_empty() && action(ui, "Plugins…", "") {
                    self.show_plugins()
                }
                if !self.runner.last.is_empty()
                    && action(ui, "Repeat", self.settings.values.key("Shift+F10"))
                {
                    self.launch(self.runner.last.clone())
                }
            });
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
            } else if tool(ui, Icon::Run, title, false).clicked() {
                if actions.is_empty() {
                    self.show_plugins()
                } else {
                    self.plugin_command(selected)
                }
            }
            if medium
                && tool(
                    ui,
                    Icon::Build,
                    &self.settings.values.hint("Build", "Ctrl+F9"),
                    false,
                )
                .clicked()
            {
                if actions.len() > 1 {
                    self.plugin_command(1)
                } else {
                    self.show_plugins()
                }
            }
            let (r, select) = ui.allocate_exact_size(vec2(117., 28.), Sense::click());
            if select.hovered() {
                ui.painter().rect_filled(r, 4., hover(ui));
            }
            draw(
                ui.painter(),
                r.left_center() + vec2(13., 0.),
                Icon::Package,
                ink(ui),
            );
            text_at(
                ui,
                r.left_center() + vec2(26., 0.),
                title,
                FontId::proportional(13.),
                ui.visuals().text_color(),
                78.,
            );
            draw(
                ui.painter(),
                r.right_center() - vec2(10., 0.),
                Icon::Down,
                ink(ui),
            );
            popup(ui, &select.on_hover_text("Select command"), |ui| {
                if !actions.is_empty() {
                    for (i, label) in actions.iter().enumerate() {
                        if action(ui, label, if i == selected { "Selected" } else { "" }) {
                            if cargo {
                                self.runner.choice = i
                            } else {
                                self.plugins.choice = i
                            }
                        }
                    }
                    return;
                }
                if action(ui, "Plugins…", "") {
                    self.show_plugins()
                }
            });
            if !self.workspace.trusted {
                let label = if wide { "Restricted" } else { "" };
                let (r, lock) =
                    ui.allocate_exact_size(vec2(if wide { 98. } else { 28. }, 28.), Sense::click());
                let amber = tone(ui, 0xe2b378, 0x92591a);
                if lock.hovered() {
                    ui.painter().rect_filled(r, 4., hover(ui));
                }
                draw(
                    ui.painter(),
                    r.left_center() + vec2(13., 0.),
                    Icon::Lock,
                    amber,
                );
                text_at(
                    ui,
                    r.left_center() + vec2(27., 0.),
                    label,
                    FontId::proportional(13.),
                    amber,
                    70.,
                );
                if lock
                    .on_hover_text("Trust workspace to enable tools")
                    .clicked()
                {
                    self.workspace.confirm = true
                }
            }
            if cfg!(windows) {
                let drag = ui.interact(
                    ui.available_rect_before_wrap(),
                    ui.id().with("drag"),
                    Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max))
                } else if drag.drag_started() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag)
                }
            }
        });
    }
    fn status_bar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let color = tone(ui, 0xa5adb9, 0x505c6d);
        let font = FontId::proportional(12.5);
        let mut x = r.left() + 14.;
        let mut right = r.right() - 14.;
        if let Some(d) = self.tabs.docs.get(self.tabs.active) {
            let pos = d.position();
            let loc = format!(
                "{}:{}",
                pos["line"].as_u64().unwrap_or(0) + 1,
                pos["character"].as_u64().unwrap_or(0) + 1
            );
            for label in ["UTF-8", if d.crlf() { "CRLF" } else { "LF" }, &loc] {
                let rr = ui.painter().text(
                    pos2(right, r.center().y),
                    Align2::RIGHT_CENTER,
                    label,
                    font.clone(),
                    color,
                );
                right = rr.left() - 18.;
            }
            if self.language.ready && r.width() > 820. {
                let rr = ui.painter().text(
                    pos2(right, r.center().y),
                    Align2::RIGHT_CENTER,
                    if self.language.analyzer == "rust" {
                        "rust-analyzer"
                    } else {
                        &self.language.analyzer
                    },
                    font.clone(),
                    color,
                );
                ui.painter()
                    .circle_filled(rr.left_center() - vec2(9., 0.), 3., green(ui));
                right = rr.left() - 28.;
            }
            let root = self.root_path();
            let mut crumbs = vec![root.file_name().unwrap_or_default().to_string_lossy()];
            for part in d.path.strip_prefix(root).unwrap_or(&d.path).iter() {
                crumbs.push(part.to_string_lossy())
            }
            let limit = r.width() * 0.48;
            for (n, name) in crumbs.iter().enumerate() {
                let last = n + 1 == crumbs.len();
                if !last && x > limit - 120. {
                    continue;
                }
                let c = pos2(x + 7., r.center().y);
                icons::file_mark(
                    ui,
                    c,
                    if last {
                        icons::file_icon(&d.path)
                    } else {
                        Icon::Folder
                    },
                );
                x += 20.;
                x += text_at(
                    ui,
                    pos2(x, r.center().y),
                    name,
                    font.clone(),
                    color,
                    (limit - x).min(160.),
                );
                if !last {
                    draw(
                        ui.painter(),
                        pos2(x + 11., r.center().y),
                        Icon::Right,
                        muted(ui),
                    );
                    x += 23.;
                }
            }
        }
        if !self.status.is_empty() {
            let width = (right - x - 18.).max(0.);
            let left = right - width.min(measure(ui, &self.status));
            text_at(
                ui,
                pos2(left, r.center().y),
                &self.status,
                font,
                color,
                width,
            );
            ui.interact(
                Rect::from_min_max(pos2(left, r.top()), pos2(right, r.bottom())),
                ui.id().with("status"),
                Sense::hover(),
            )
            .on_hover_text(&self.status);
        }
    }
    pub fn chrome(&mut self, ctx: &Context) {
        let shell = if self.layout.light {
            rgb(0xf0f2f5)
        } else {
            rgb(0x25272b)
        };
        let frame = Frame::none().fill(shell);
        ctx.layer_painter(LayerId::background())
            .rect_filled(ctx.screen_rect(), 0., shell);
        TopBottomPanel::top("tools")
            .exact_height(43.)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| {
                let r = ui.max_rect();
                let mut mesh = Mesh::default();
                let tint = tone(ui, 0x3a334b, 0xe6e1f2);
                for (pos, color) in [
                    (r.left_top(), tint),
                    (r.left_bottom(), tint),
                    (r.left_top() + vec2(570., 0.), shell),
                    (r.left_bottom() + vec2(570., 0.), shell),
                ] {
                    mesh.colored_vertex(pos, color)
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(1, 2, 3);
                ui.painter().add(mesh);
                ui.horizontal_centered(|ui| self.toolbar(ui));
            });
        TopBottomPanel::bottom("status")
            .exact_height(28.)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| self.status_bar(ui));
        let rail = frame.inner_margin(Margin::symmetric(6., 5.));
        SidePanel::left("activity")
            .exact_width(40.)
            .resizable(false)
            .show_separator_line(false)
            .frame(rail)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 10.;
                for (n, icon, label) in [
                    (
                        0,
                        Icon::Folder,
                        self.settings.values.hint("Project", "Alt+1"),
                    ),
                    (3, Icon::Outline, "Structure".into()),
                    (2, Icon::Search, self.settings.values.hint("Find", "Ctrl+F")),
                ] {
                    if tool(ui, icon, &label, self.layout.tree && self.layout.side == n).clicked() {
                        self.layout.tree = !self.layout.tree || self.layout.side != n;
                        self.layout.side = n;
                        self.search.focus = n == 2
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    if self.plugins.git().is_some()
                        && tool(
                            ui,
                            Icon::Branch,
                            &self.settings.values.hint("Git", "Alt+9"),
                            self.layout.tree && self.layout.side == 4,
                        )
                        .clicked()
                    {
                        self.toggle_git()
                    }
                    if tool(
                        ui,
                        Icon::Terminal,
                        &self.settings.values.hint("Terminal", "Alt+F12"),
                        self.layout.bottom && self.layout.panel == PanelTab::Terminal,
                    )
                    .clicked()
                    {
                        self.toggle_terminal()
                    }
                    if tool(
                        ui,
                        Icon::Output,
                        "Output",
                        self.layout.bottom && self.layout.panel == PanelTab::Output,
                    )
                    .clicked()
                    {
                        self.layout.bottom =
                            !self.layout.bottom || self.layout.panel != PanelTab::Output;
                        self.layout.panel = PanelTab::Output
                    }
                });
            });
        SidePanel::right("actions")
            .exact_width(40.)
            .resizable(false)
            .show_separator_line(false)
            .frame(rail)
            .show(ctx, |ui| {
                let compact = ctx.screen_rect().width() < 1020.;
                let visible = self.layout.cargo_open && (!compact || !self.layout.tree);
                if tool(
                    ui,
                    Icon::Package,
                    self.tools().map_or("Plugins", |l| &l.name),
                    visible,
                )
                .clicked()
                {
                    self.layout.cargo_open = !visible;
                    if compact && self.layout.cargo_open {
                        self.layout.tree = false
                    }
                }
            });
        if cfg!(windows) {
            resize_edges(ctx)
        }
    }
    pub fn panels(&mut self, ctx: &Context) {
        let w = ctx.available_rect().width();
        let frame = panel_frame(ctx);
        let git = self.layout.tree && self.layout.side == 4;
        let cargo = !git
            && self.layout.cargo_open
            && (ctx.screen_rect().width() >= 1020. || !self.layout.tree);
        if self.layout.tree {
            let max = (w - if cargo { 730. } else { 460. }).clamp(185., w.max(370.) * 0.5);
            SidePanel::left(if git { "version-control" } else { "side" })
                .show_separator_line(false)
                .default_width(if git {
                    320.
                } else {
                    (w * 0.202).clamp(222., 365.)
                })
                .width_range(if git {
                    285. ..=(w * 0.6).max(300.)
                } else {
                    185.0..=max
                })
                .frame(frame)
                .show(ctx, |ui| {
                    if git {
                        self.git_panel(ui)
                    } else {
                        self.sidebar(ui, self.layout.side)
                    }
                });
        }
        if cargo {
            let available = ctx.available_rect().width();
            SidePanel::right("cargo")
                .show_separator_line(false)
                .default_width((w * 0.19).clamp(224., 360.))
                .width_range(210.0..=(available - 490.).max(210.).min(w * 0.45))
                .frame(frame)
                .show(ctx, |ui| self.sidebar(ui, 1));
        }
        CentralPanel::default().frame(frame).show(ctx, |ui| {
            if git && self.git.view.is_some() {
                self.git_diff(ui)
            } else {
                self.editor(ui)
            }
        });
    }
}

pub fn window_buttons(ui: &mut Ui, max: bool) {
    ui.spacing_mut().item_spacing.x = 0.;
    for (icon, cmd) in [
        (Icon::Close, ViewportCommand::Close),
        (
            if max { Icon::Restore } else { Icon::Maximize },
            ViewportCommand::Maximized(!max),
        ),
        (Icon::Hide, ViewportCommand::Minimized(true)),
    ] {
        let (r, response) =
            ui.allocate_exact_size(vec2(43., ui.available_height()), Sense::click());
        let warn = response.hovered() && icon == Icon::Close;
        if response.hovered() {
            ui.painter()
                .rect_filled(r, 0., if warn { rgb(0xc42b1c) } else { hover(ui) });
        }
        draw(
            ui.painter(),
            r.center(),
            icon,
            if warn { Color32::WHITE } else { ink(ui) },
        );
        if response.clicked() {
            ui.ctx().send_viewport_cmd(cmd)
        }
    }
    ui.spacing_mut().item_spacing.x = 4.;
}

fn resize_edges(ctx: &Context) {
    use ResizeDirection::*;
    let Some(p) = ctx.pointer_hover_pos() else {
        return;
    };
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let r = ctx.screen_rect();
    let (direction, cursor) = match (
        p.x < 4.,
        p.y < 4.,
        p.x > r.right() - 4.,
        p.y > r.bottom() - 4.,
    ) {
        (true, true, _, _) => (NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (SouthWest, CursorIcon::ResizeNeSw),
        (_, _, true, true) => (SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (West, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (East, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction))
    }
}
