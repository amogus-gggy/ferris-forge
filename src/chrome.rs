use super::*;

const SHELL: Color32 = Color32::from_rgb(37, 39, 43);
const SURFACE: Color32 = Color32::from_rgb(26, 27, 29);
const GREEN: Color32 = Color32::from_rgb(80, 188, 126);

fn icon(ui: &mut Ui, name: &str, active: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(30., 30.), Sense::click());
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(r, 5., ui.visuals().widgets.hovered.bg_fill);
    }
    let c = r.center();
    let ink = match name {
        "Run" => GREEN,
        "Stop" => Color32::LIGHT_RED,
        _ => ui.visuals().text_color(),
    };
    let stroke = Stroke::new(1.45_f32, ink);
    let v = |x: f32, y: f32| c + vec2(x, y);
    let line = |a, b| {
        p.line_segment([a, b], stroke);
    };
    let circle = |x, y, r| {
        p.circle_stroke(v(x, y), r, stroke);
    };
    match name {
        "Project" => {
            p.add(Shape::closed_line(
                vec![
                    v(-8., -6.),
                    v(-2., -6.),
                    v(1., -4.),
                    v(8., -4.),
                    v(8., 6.),
                    v(-8., 6.),
                ],
                stroke,
            ));
        }
        "Find" => {
            circle(-2., -2., 5.5);
            line(v(2., 2.), v(7., 7.));
        }
        "Git" => {
            circle(-4., -6., 2.);
            circle(-4., 6., 2.);
            circle(5., -4., 2.);
            line(v(-4., -4.), v(-4., 4.));
            line(v(-4., 2.), v(5., -2.));
        }
        "Outline" => {
            line(v(-6., -6.), v(-6., 5.));
            for y in [-5., 0., 5.] {
                line(v(-6., y), v(0., y));
                line(v(2., y), v(7., y));
            }
        }
        "Cargo" => {
            for x in [-7., 1.] {
                for y in [-7., 1.] {
                    p.rect_stroke(Rect::from_min_size(v(x, y), vec2(5.5, 5.5)), 1., stroke);
                }
            }
        }
        "Output" => {
            p.add(Shape::closed_line(
                vec![v(-5., -7.), v(7., 0.), v(-5., 7.)],
                stroke,
            ));
        }
        "Terminal" => {
            p.rect_stroke(r.shrink2(vec2(6., 8.)), 2., stroke);
            line(v(-5., -3.), v(-2., 0.));
            line(v(-2., 0.), v(-5., 3.));
            line(v(0., 3.), v(5., 3.));
        }
        "Run" => {
            p.add(Shape::closed_line(
                vec![v(-5., -7.), v(7., 0.), v(-5., 7.)],
                stroke,
            ));
        }
        "Stop" => {
            p.rect_stroke(r.shrink(9.), 2., stroke);
        }
        "Back" => {
            line(v(-7., 0.), v(7., 0.));
            line(v(-7., 0.), v(-1., -6.));
            line(v(-7., 0.), v(-1., 6.));
        }
        _ => {}
    }
    response.on_hover_text(name).clicked()
}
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
    ctx.set_fonts(fonts);
}

pub fn theme(ctx: &Context, light: bool) {
    let mut style = (*ctx.style()).clone();
    let mut v = if light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    if !light {
        v.panel_fill = SURFACE;
        v.window_fill = SHELL;
        v.extreme_bg_color = Color32::from_rgb(21, 22, 24);
        v.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(196, 202, 215);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(47, 49, 54));
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.hovered.bg_fill = Color32::from_rgb(68, 71, 78);
        v.widgets.hovered.weak_bg_fill = v.widgets.hovered.bg_fill;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.selection.bg_fill = Color32::from_rgb(36, 57, 89);
        v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(103, 159, 240));
    }
    style.visuals = v;
    for role in [TextStyle::Body, TextStyle::Button] {
        style.text_styles.insert(role, FontId::proportional(14.));
    }
    style.spacing.interact_size.y = 22.;
    style.spacing.item_spacing = vec2(5., 2.);
    style.spacing.button_padding = vec2(6., 3.);
    ctx.set_style(style)
}
impl Ide {
    pub fn chrome(&mut self, ctx: &Context) {
        let shell = if self.light {
            Color32::from_gray(231)
        } else {
            SHELL
        };
        let frame = Frame::none().fill(shell);
        ctx.layer_painter(LayerId::background())
            .rect_filled(ctx.screen_rect(), 0., shell);
        let compact = ctx.screen_rect().width() <= 970.;
        let project = self
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        TopBottomPanel::top("tools")
            .exact_height(43.)
            .frame(frame)
            .show(ctx, |ui| {
                if !self.light {
                    let r = ui.max_rect();
                    let mut mesh = Mesh::default();
                    let purple = Color32::from_rgb(63, 52, 85);
                    for (pos, col) in [
                        (r.left_top(), purple),
                        (r.left_bottom(), purple),
                        (r.left_top() + vec2(670., 0.), SHELL),
                        (r.left_bottom() + vec2(670., 0.), SHELL),
                    ] {
                        mesh.colored_vertex(pos, col)
                    }
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(1, 2, 3);
                    ui.painter().add(mesh);
                }
                ui.horizontal_centered(|ui| {
                    ui.add_space(9.);
                    let (logo, _) = ui.allocate_exact_size(Vec2::splat(21.), Sense::hover());
                    ui.painter()
                        .rect_filled(logo, 4., Color32::from_rgb(166, 94, 221));
                    ui.painter().text(
                        logo.center(),
                        Align2::CENTER_CENTER,
                        "Ri",
                        FontId::monospace(13.),
                        Color32::WHITE,
                    );
                    ui.menu_button("☰", |ui| {
                        if ui.button("Open folder…").clicked() {
                            ui.close_menu();
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                self.persist();
                                *self = Self::new(p)
                            }
                        }
                        if ui.button("Open file…").clicked() {
                            ui.close_menu();
                            if let Some(p) = rfd::FileDialog::new()
                                .pick_file()
                                .and_then(|p| p.canonicalize().ok())
                            {
                                if p.starts_with(&self.root) {
                                    self.open(p, 0)
                                } else {
                                    self.persist();
                                    *self = Self::new(p)
                                }
                            }
                        }
                        if ui.button("Save all      Ctrl+S").clicked() {
                            self.save_all();
                            ui.close_menu()
                        }
                    });
                    if icon(ui, "Back", false) {
                        if let Some((p, c)) = self.history.pop() {
                            if let Some(i) = self.ensure(&p) {
                                self.active = i;
                                self.docs[i].jump = Some(c);
                                self.focus_edit = true
                            }
                        }
                    }
                    if ui
                        .button(format!(
                            "{}  ›",
                            project.chars().take(24).collect::<String>()
                        ))
                        .on_hover_text(self.root.display().to_string())
                        .clicked()
                    {
                        self.tree = true;
                        self.side = 0
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(7.);
                        ui.menu_button("⚙", |ui| {
                            ui.checkbox(&mut self.light, "Light theme");
                            ui.add(Slider::new(&mut self.zoom, 10.0..=30.).text("Font size"));
                        });
                        if icon(ui, "Find", false) {
                            self.tree = true;
                            self.side = 2;
                            self.focus_find = true
                        }
                        if self.task.is_some() {
                            if icon(ui, "Stop", false) {
                                self.task.as_mut().unwrap().stop()
                            }
                        } else if icon(ui, "Run", false) {
                            self.exec("cargo run")
                        }
                        ui.menu_button("Run  ›", |ui| {
                            for (label, cmd) in [
                                ("Run workspace", "cargo run"),
                                ("Build    Ctrl+F9", "cargo build --message-format=json"),
                                ("Check", "cargo check --message-format=json"),
                                ("Test workspace", "cargo test --workspace"),
                            ] {
                                if ui.button(label).clicked() {
                                    self.exec(cmd);
                                    ui.close_menu()
                                }
                            }
                            if ui
                                .add_enabled(
                                    !self.last.is_empty(),
                                    Button::new("Repeat    Shift+F10"),
                                )
                                .clicked()
                            {
                                self.launch(self.last.clone());
                                ui.close_menu()
                            }
                        });
                        if !self.trusted
                            && ui
                                .button(
                                    RichText::new("Restricted · Trust…")
                                        .color(Color32::from_rgb(217, 143, 75)),
                                )
                                .clicked()
                        {
                            self.confirm = true
                        }
                    });
                });
            });
        TopBottomPanel::bottom("status")
            .exact_height(31.)
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(10.);
                    if let Some(d) = self.docs.get(self.active) {
                        ui.label(format!(
                            "{}  ›  {}",
                            project,
                            d.path.file_name().unwrap_or_default().to_string_lossy()
                        ));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(10.);
                        if self.ready {
                            ui.colored_label(GREEN, "rust-analyzer");
                        }
                        if let Some(d) = self.docs.get(self.active) {
                            let pos = d.position();
                            ui.label(format!(
                                "{}:{}     {}     UTF-8",
                                pos["line"].as_u64().unwrap() + 1,
                                pos["character"].as_u64().unwrap() + 1,
                                if d.crlf() { "CRLF" } else { "LF" }
                            ));
                        }
                        ui.separator();
                        ui.add(Label::new(&self.status).truncate())
                            .on_hover_text(&self.status);
                    });
                });
            });
        let rail = frame.inner_margin(Margin::symmetric(5., 4.));
        SidePanel::left("activity")
            .exact_width(40.)
            .resizable(false)
            .frame(rail)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 9.;
                for (n, name) in [(0, "Project"), (3, "Outline"), (4, "Git"), (2, "Find")] {
                    if icon(ui, name, self.tree && self.side == n) {
                        self.tree = !self.tree || self.side != n;
                        self.side = n;
                        self.focus_find = n == 2
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    if icon(ui, "Terminal", self.bottom && self.terminal_view) {
                        self.toggle_terminal()
                    }
                    if icon(ui, "Output", self.bottom && !self.terminal_view) {
                        self.bottom = !self.bottom || self.terminal_view;
                        self.terminal_view = false
                    }
                });
            });
        SidePanel::right("actions")
            .exact_width(40.)
            .resizable(false)
            .frame(rail)
            .show(ctx, |ui| {
                let visible = self.cargo_open && (!compact || !self.tree);
                if icon(ui, "Cargo", visible) {
                    self.cargo_open = !visible;
                    if compact && self.cargo_open {
                        self.tree = false
                    }
                }
            });
    }
    pub fn panels(&mut self, ctx: &Context) {
        let w = ctx.available_rect().width();
        let frame = Frame::none()
            .fill(ctx.style().visuals.panel_fill)
            .inner_margin(10.)
            .outer_margin(Margin::symmetric(2.5, 0.))
            .rounding(10.);
        let both = self.cargo_open && self.tree && w > 890.;
        if self.tree {
            SidePanel::left("side")
                .default_width((w * 0.29).max(260.))
                .width_range(180.0..=(w * 0.35).max(180.))
                .frame(frame)
                .show(ctx, |ui| self.sidebar(ui, self.side));
        }
        if self.cargo_open && (both || !self.tree) {
            SidePanel::right("cargo")
                .default_width((w * 0.21).max(245.))
                .width_range(210.0..=(w * 0.32).max(210.))
                .frame(frame)
                .show(ctx, |ui| self.sidebar(ui, 1));
        }
        CentralPanel::default()
            .frame(frame)
            .show(ctx, |ui| self.editor(ui));
    }
}
