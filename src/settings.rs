use super::*;
use std::collections::BTreeMap;

// The factory shortcut also identifies an action in the saved keymap.
const ACTIONS: &[(&str, &str)] = &[
    ("Settings", "Ctrl+Alt+S"),
    ("Open file", "Ctrl+O"),
    ("Open folder", "Ctrl+Shift+O"),
    ("Save all", "Ctrl+S"),
    ("Close tab", "Ctrl+W"),
    ("Reopen closed tab", "Ctrl+Shift+T"),
    ("Next tab", "Ctrl+Tab"),
    ("Previous tab", "Ctrl+Shift+Tab"),
    ("Find and replace", "Ctrl+F"),
    ("Next match", "F3"),
    ("Previous match", "Shift+F3"),
    ("Project", "Alt+1"),
    ("Terminal", "Alt+F12"),
    ("Git", "Alt+9"),
    ("Commit", "Ctrl+K"),
    ("Push", "Ctrl+Shift+K"),
    ("Back", "Ctrl+Alt+Left"),
    ("Forward", "Ctrl+Alt+Right"),
    ("Go to file", "Ctrl+Shift+N"),
    ("Go to symbol", "Ctrl+Alt+N"),
    ("Go to line", "Ctrl+G"),
    ("File structure", "Ctrl+F12"),
    ("Definition", "Ctrl+B"),
    ("Type definition", "Ctrl+Shift+B"),
    ("Implementations", "Ctrl+Alt+B"),
    ("Quick definition", "Ctrl+Shift+I"),
    ("Find usages", "Alt+F7"),
    ("Callers", "Ctrl+Alt+H"),
    ("Show documentation", "Ctrl+Q"),
    ("Parameter info", "Ctrl+P"),
    ("Complete code", "Ctrl+Space"),
    ("Quick fixes", "Alt+Enter"),
    ("Rename symbol", "Shift+F6"),
    ("Format", "Ctrl+Alt+L"),
    ("Build", "Ctrl+F9"),
    ("Repeat task", "Shift+F10"),
    ("Stop", "Ctrl+F2"),
];
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub light: bool,
    pub size: f32,
    pub terminal_size: f32,
    pub numbers: bool,
    pub guides: bool,
    pub current_line: bool,
    pub indent: usize,
    pub auto_reload: bool,
    pub git_refresh: bool,
    pub git_context: usize,
    pub git_badges: bool,
    pub bindings: BTreeMap<String, String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            light: false,
            size: 14.,
            terminal_size: 14.,
            numbers: true,
            guides: true,
            current_line: true,
            indent: 4,
            auto_reload: true,
            git_refresh: true,
            git_context: 3,
            git_badges: true,
            bindings: Default::default(),
        }
    }
}
fn chord(mods: Modifiers, key: Key) -> String {
    let mut label = String::new();
    for (pressed, name) in [
        (mods.ctrl || mods.mac_cmd, "Ctrl+"),
        (mods.alt, "Alt+"),
        (mods.shift, "Shift+"),
    ] {
        if pressed {
            label.push_str(name)
        }
    }
    label.push_str(key.name());
    label
}
impl Preferences {
    pub fn key<'a>(&'a self, id: &'a str) -> &'a str {
        self.bindings.get(id).map_or(id, String::as_str)
    }
    pub fn hint(&self, label: &str, id: &str) -> String {
        let key = self.key(id);
        if key.is_empty() {
            label.into()
        } else {
            format!("{label}    {key}")
        }
    }
    fn bind(&mut self, id: &str, value: String) -> Result<(), String> {
        if !value.is_empty() {
            if let Some((name, _)) = ACTIONS
                .iter()
                .find(|(_, other)| *other != id && self.key(other) == value)
            {
                return Err(format!(
                    "{value} is assigned to {name}. Clear that binding first."
                ));
            }
        }
        if value == id {
            self.bindings.remove(id);
        } else {
            self.bindings.insert(id.into(), value);
        }
        Ok(())
    }
    pub fn take(&self, ctx: &Context, shell: bool) -> Option<&'static str> {
        ctx.input_mut(|i| {
            let (index, id) = i.events.iter().enumerate().find_map(|(n, event)| {
                let Event::Key {
                    pressed: true,
                    key,
                    modifiers,
                    ..
                } = event
                else {
                    return None;
                };
                let keys = chord(*modifiers, *key);
                ACTIONS
                    .iter()
                    .find(|(_, id)| (!shell || *id == "Alt+F12") && self.key(id) == keys)
                    .map(|(_, id)| (n, *id))
            })?;
            i.events.remove(index);
            Some(id)
        })
    }
}
#[derive(Default)]
pub struct Settings {
    pub values: Preferences,
    pub open: bool,
    pub page: usize,
    draft: Preferences,
    query: String,
    recording: Option<&'static str>,
    error: String,
    focus: bool,
}
impl Settings {
    pub fn begin(&mut self, page: usize) {
        self.page = page;
        self.open = true;
        self.focus = true;
        self.error.clear();
        self.recording = None;
        self.draft = self.values.clone();
    }
    fn bind(&mut self, id: &str, value: String) {
        self.error = self.draft.bind(id, value).err().unwrap_or_default();
        self.recording = None;
    }
    fn keymap(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.query)
                    .desired_width((ui.available_width() - 100.).max(90.))
                    .hint_text("Find an action or shortcut"),
            );
            if ui.button("Reset all").clicked() {
                self.draft.bindings.clear();
                self.error.clear();
                self.recording = None
            }
        });
        ui.weak(if self.recording.is_some() {
            "Press a new combination or Esc to cancel."
        } else {
            "Click a shortcut to change it."
        });
        ui.separator();
        let filter = self.query.to_lowercase();
        ScrollArea::vertical()
            .id_salt("bindings")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for &(name, id) in ACTIONS {
                    let key = self.draft.key(id).to_owned();
                    if !name.to_lowercase().contains(&filter)
                        && !key.to_lowercase().contains(&filter)
                    {
                        continue;
                    }
                    ui.push_id(id, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(name);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(key != id, Button::new("Reset").frame(false))
                                    .clicked()
                                {
                                    self.bind(id, id.to_owned())
                                }
                                if ui
                                    .add_enabled(!key.is_empty(), Button::new("×").frame(false))
                                    .on_hover_text("Remove shortcut")
                                    .clicked()
                                {
                                    self.bind(id, String::new())
                                }
                                let active = self.recording == Some(id);
                                if ui
                                    .add_sized(
                                        [137., 24.],
                                        Button::new(if active {
                                            "Press keys…"
                                        } else if key.is_empty() {
                                            "Unassigned"
                                        } else {
                                            &key
                                        })
                                        .selected(active),
                                    )
                                    .clicked()
                                {
                                    self.recording = Some(id);
                                    self.error.clear();
                                    ui.memory_mut(|m| m.stop_text_input());
                                }
                            });
                        })
                    });
                }
            });
    }
    pub fn capture(&mut self, ctx: &Context) {
        if self.focus {
            ctx.memory_mut(|m| m.stop_text_input());
            self.focus = false
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.recording.take().is_none() {
                self.open = false
            }
            return;
        }
        if let Some(id) = self.recording {
            let event = ctx.input_mut(|i| {
                let pressed = i.events.iter().find_map(|e| {
                    if let Event::Key {
                        key,
                        modifiers,
                        pressed: true,
                        repeat: false,
                        ..
                    } = e
                    {
                        Some((*key, *modifiers))
                    } else {
                        None
                    }
                });
                i.events.retain(|e| {
                    !matches!(
                        e,
                        Event::Key { .. }
                            | Event::Text(_)
                            | Event::Cut
                            | Event::Copy
                            | Event::Paste(_)
                    )
                });
                pressed
            });
            if let Some((key, mods)) = event {
                let value = chord(mods, key);
                if !(mods.ctrl
                    || mods.mac_cmd
                    || mods.alt
                    || key
                        .name()
                        .strip_prefix('F')
                        .is_some_and(|s| s.parse::<u8>().is_ok()))
                {
                    self.error = "Use Ctrl, Alt or a function key to keep typing available.".into();
                    self.recording = None;
                } else {
                    self.bind(id, value)
                }
            }
        }
    }
    fn category(&mut self, ui: &mut Ui, plugins: &mut plugins::Plugins) {
        ui.spacing_mut().item_spacing = vec2(8., 9.);
        let prefs = &mut self.draft;
        match self.page {
            0 => {
                ui.label("Theme");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut prefs.light, false, "Dark");
                    ui.selectable_value(&mut prefs.light, true, "Light");
                });
                ui.separator();
                ui.label("Font size");
                ui.add(
                    Slider::new(&mut prefs.size, 10.0..=30.)
                        .integer()
                        .text("Editor"),
                );
                ui.add(
                    Slider::new(&mut prefs.terminal_size, 10.0..=30.)
                        .integer()
                        .text("Terminal"),
                );
            }
            1 => {
                ui.checkbox(&mut prefs.numbers, "Show line numbers");
                ui.checkbox(&mut prefs.current_line, "Highlight the current line");
                ui.checkbox(&mut prefs.guides, "Show indentation guides");
                ui.add_enabled_ui(prefs.guides, |ui| {
                    ui.add(Slider::new(&mut prefs.indent, 2..=8).text("Spaces per guide"));
                });
                ui.separator();
                ui.checkbox(
                    &mut prefs.auto_reload,
                    "Reload unchanged files when modified on disk",
                );
                ui.weak("Unsaved edits are kept when another program changes the file.");
            }
            2 => self.keymap(ui),
            3 if plugins.git().is_none() => {
                ui.label("Enable the Git plugin and allow Git operations to use version control.");
                if ui.button("Plugins…").clicked() {
                    self.page = 4;
                    plugins.refresh();
                }
            }
            3 => {
                ui.checkbox(
                    &mut prefs.git_refresh,
                    "Refresh local changes automatically",
                );
                ui.checkbox(&mut prefs.git_badges, "Show Git status in the project tree");
                ui.add(Slider::new(&mut prefs.git_context, 1..=12).text("Diff context lines"));
                ui.separator();
                ui.weak("Git uses the system credential helper and your repository identity. Network operations run only when requested.");
            }
            _ => {
                ui.weak("Plugin changes take effect immediately.");
                plugins.panel(ui);
            }
        }
    }
}

impl Ide {
    pub fn load_preferences(&mut self) {
        let path = self.session.state.with_file_name("settings.json");
        let mut prefs = Preferences {
            size: self.layout.zoom,
            terminal_size: self.layout.zoom,
            light: self.layout.light,
            ..Default::default()
        };
        if let Ok(bytes) = fs::read(path) {
            match serde_json::from_slice(&bytes) {
                Ok(data) => prefs = data,
                Err(e) => self.status = format!("Cannot load settings · {e}"),
            }
        }
        prefs.indent = prefs.indent.clamp(2, 8);
        prefs.size = prefs.size.clamp(10., 30.);
        prefs.terminal_size = prefs.terminal_size.clamp(10., 30.);
        prefs.git_context = prefs.git_context.clamp(1, 12);
        self.layout.light = prefs.light;
        self.layout.zoom = prefs.size;
        self.settings.values = prefs;
    }
    fn save_preferences(&mut self) -> std::io::Result<()> {
        let path = self.session.state.with_file_name("settings.json");
        fs::create_dir_all(path.parent().unwrap())?;
        atomic(&path, &serde_json::to_vec_pretty(&self.settings.draft)?)?;
        self.settings.values = self.settings.draft.clone();
        self.layout.light = self.settings.values.light;
        self.layout.zoom = self.settings.values.size;
        self.git.invalidate();
        Ok(())
    }
    pub fn settings_window(&mut self, ctx: &Context) {
        if !self.settings.open {
            return;
        }
        Area::new(Id::new("settings-shade"))
            .order(Order::Middle)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                ui.allocate_rect(r, Sense::click_and_drag());
                ui.painter()
                    .rect_filled(r, 0., Color32::from_black_alpha(108));
            });
        let mut open = true;
        let mut save = false;
        let mut close = false;
        let s = &mut self.settings;
        let pages = ["Appearance", "Editor", "Keymap", "Git", "Plugins"];
        let size = (ctx.screen_rect().size() - vec2(68., 92.)).min(vec2(830., 555.));
        Window::new("Settings")
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.allocate_ui_with_layout(
                    vec2(size.x, size.y - 48.),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(151., size.y - 48.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 4.;
                                for (i, name) in pages.iter().enumerate() {
                                    if ui
                                        .add_sized(
                                            [149., 30.],
                                            Button::new(*name)
                                                .selected(i == s.page)
                                                .frame(i == s.page),
                                        )
                                        .clicked()
                                    {
                                        s.page = i;
                                        s.recording = None;
                                        s.error.clear();
                                        if i == 4 {
                                            self.plugins.refresh()
                                        }
                                    }
                                }
                            },
                        );
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            vec2(size.x - 178., size.y - 48.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.label(
                                    RichText::new(pages[s.page])
                                        .font(chrome::heading())
                                        .size(17.),
                                );
                                ui.separator();
                                s.category(ui, &mut self.plugins);
                            },
                        );
                    },
                );
                ui.separator();
                ui.allocate_ui_with_layout(
                    vec2(size.x, 30.),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        if ui
                            .add_enabled(s.recording.is_none(), Button::new("Apply"))
                            .clicked()
                        {
                            save = true
                        }
                        if ui.button("Cancel").clicked() {
                            close = true
                        }
                        if ui
                            .add_enabled(
                                s.recording.is_none(),
                                Button::new(RichText::new("    OK    ").color(Color32::WHITE))
                                    .fill(chrome::rgb(0x316ac5)),
                            )
                            .clicked()
                        {
                            save = true;
                            close = true
                        }
                        ui.add(
                            Label::new(
                                RichText::new(&s.error).color(chrome::tone(ui, 0xff8585, 0xa32d2d)),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&s.error);
                    },
                );
            });
        if save {
            if let Err(e) = self.save_preferences() {
                self.settings.error = e.to_string();
                return;
            }
            self.settings.error.clear();
        }
        self.settings.open = open && !close;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_round_trip_and_reject_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let mut ide = Ide::restore(root.clone(), root.clone(), root.join("session.json"));
        ide.settings.begin(2);
        let draft = &mut ide.settings.draft;
        assert!(draft.bind("Ctrl+S", "Ctrl+B".into()).is_err());
        draft.bind("Ctrl+S", "Ctrl+Shift+S".into()).unwrap();
        draft.indent = 2;
        ide.save_preferences().unwrap();
        ide.settings.values = Preferences::default();
        ide.load_preferences();
        assert_eq!(ide.settings.values.indent, 2);
        assert_eq!(ide.settings.values.key("Ctrl+S"), "Ctrl+Shift+S");
    }
}
