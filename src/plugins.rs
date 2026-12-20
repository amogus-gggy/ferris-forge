#[cfg(test)]
#[path = "plugin_tests.rs"]
mod tests;
use super::*;
use forge_plugin::{Highlight, Manifest};
use std::{collections::BTreeMap, ffi::CStr, sync::Arc};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Span = (usize, usize, u32);

#[derive(serde::Deserialize, Default, Clone)]
#[serde(default)]
pub struct Info {
    pub name: String,
    pub extensions: Vec<String>,
    pub language: String,
    pub server: Vec<String>,
    pub workspace: String,
    pub navigation: Vec<[String; 2]>,
    pub server_env: BTreeMap<String, String>,
    pub options: Value,
    pub server_paths: BTreeMap<String, String>,
    pub symbols: Vec<String>,
    pub commands: Vec<Vec<String>>,
}

struct Plugin {
    info: Info,
    highlight: Highlight,
    // Drop the library before removing its private copy, including on Windows.
    _library: libloading::Library,
    _dir: tempfile::TempDir,
}
impl Plugin {
    fn load(path: &Path) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let copy = dir.path().join(path.file_name().ok_or("Missing filename")?);
        fs::copy(path, &copy)?;
        // Only explicitly enabled native modules are trusted. The SDK guarantees a
        // static NUL-terminated manifest and callbacks valid until Library drops.
        unsafe {
            let library = libloading::Library::new(&copy)?;
            let manifest = library.get::<Manifest>(b"forge_manifest_v1")?;
            let ptr = manifest();
            if ptr.is_null() {
                return Err("Missing manifest".into());
            }
            let info: Info = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes())?;
            if info.name.trim().is_empty()
                || info.extensions.is_empty()
                || info.commands.iter().any(|c| c.len() < 2 || c[1].is_empty())
                || (!info.server.is_empty() && info.language.is_empty())
            {
                return Err("Invalid v1 manifest".into());
            }
            let highlight = *library.get::<Highlight>(b"forge_highlight_v1")?;
            Ok(Self {
                info,
                highlight,
                _library: library,
                _dir: dir,
            })
        }
    }
}
#[derive(Default)]
pub struct Plugins {
    pub visible: bool,
    pub dir: PathBuf,
    enabled: BTreeMap<String, bool>,
    loaded: BTreeMap<String, Plugin>,
    errors: BTreeMap<String, String>,
    message: String,
    pub cache: Option<(String, f32, bool, f32, Arc<Galley>)>,
    pub choice: usize,
    pub last_task: bool,
    pub test: String,
    pub language_changed: bool,
}
impl Plugins {
    pub fn has_language(&self, id: &str) -> bool {
        self.loaded.values().any(|p| p.info.language == id)
    }
    pub fn start(dir: PathBuf) -> Self {
        let mut p = Self {
            dir,
            ..Default::default()
        };
        p.refresh();
        p.language_changed = false;
        p
    }
    pub fn refresh(&mut self) {
        self.message = self.scan().err().map(|e| e.to_string()).unwrap_or_default();
        for (name, on) in self.enabled.clone() {
            if on && !self.loaded.contains_key(&name) {
                self.change(&name, true)
            }
        }
    }
    fn scan(&mut self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        let file = self.dir.join("states.json");
        let old: BTreeMap<String, bool> = match fs::read(&file) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        let mut states = BTreeMap::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(std::env::consts::DLL_EXTENSION))
            {
                if let Ok(name) = entry.file_name().into_string() {
                    states.insert(name.clone(), old.get(&name).copied().unwrap_or(false));
                }
            }
        }
        self.loaded.retain(|name, p| {
            let keep = states.get(name) == Some(&true);
            self.language_changed |= !keep && !p.info.language.is_empty();
            keep
        });
        self.enabled = states;
        self.cache = None;
        if self.enabled != old || !file.exists() {
            self.save()?
        }
        Ok(())
    }
    fn save(&self) -> Result<()> {
        atomic(
            &self.dir.join("states.json"),
            &serde_json::to_vec_pretty(&self.enabled)?,
        )?;
        Ok(())
    }
    fn change(&mut self, name: &str, on: bool) {
        if !self.enabled.contains_key(name) {
            return;
        }
        self.errors.remove(name);
        let candidate = if on {
            match Plugin::load(&self.dir.join(name)) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.errors.insert(name.into(), e.to_string());
                    return;
                }
            }
        } else {
            None
        };
        let previous = self.enabled[name];
        self.enabled.insert(name.into(), on);
        if previous != on {
            if let Err(e) = self.save() {
                self.enabled.insert(name.into(), previous);
                self.errors.insert(name.into(), e.to_string());
                return;
            }
        }
        self.language_changed |= candidate
            .as_ref()
            .into_iter()
            .chain(self.loaded.get(name))
            .any(|p| !p.info.language.is_empty());
        if let Some(p) = candidate {
            self.loaded.insert(name.into(), p);
        } else {
            self.loaded.remove(name);
        }
        self.choice = 0;
        self.cache = None;
    }
    fn matching<'a>(&'a self, ext: &'a str) -> impl Iterator<Item = &'a Plugin> {
        self.loaded.values().filter(move |p| {
            p.info
                .extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(ext))
        })
    }
    pub fn spans(&self, ext: &str, s: &str) -> Vec<Span> {
        struct Output<'a> {
            src: &'a str,
            spans: Vec<Span>,
        }
        unsafe extern "C" fn emit(ptr: *mut (), a: usize, b: usize, color: u32) {
            // The v1 callback must not be retained or called concurrently.
            let out = unsafe { &mut *ptr.cast::<Output<'_>>() };
            if a < b
                && out.src.get(a..b).is_some()
                && (1..=13).contains(&color)
                && out.spans.len() < out.src.len()
            {
                out.spans.push((a, b, color))
            }
        }
        let mut out = Output {
            src: s,
            spans: Vec::new(),
        };
        for p in self.matching(ext) {
            let start = out.spans.len();
            let ok = unsafe {
                (p.highlight)(
                    ext.as_ptr(),
                    ext.len(),
                    s.as_ptr(),
                    s.len(),
                    (&mut out as *mut Output).cast(),
                    emit,
                )
            };
            if !ok {
                out.spans.truncate(start)
            }
        }
        out.spans.sort_unstable_by_key(|s| s.0);
        out.spans
    }
    pub fn window(&mut self, ctx: &Context) {
        if !self.visible {
            return;
        }
        let mut visible = true;

        Window::new("Plugins")
            .open(&mut visible)
            .default_width(490.)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                ui.label("Enable only trusted libraries. Plugins run with your permissions.");
                ui.horizontal(|ui| {
                    if ui.button("Refresh").clicked() {
                        self.refresh();
                    }
                    let path = chrome::display_path(&self.dir);
                    ui.add(Label::new(RichText::new(&path).weak()).truncate())
                        .on_hover_text(path);
                });
                if !self.message.is_empty() {
                    ui.colored_label(Color32::LIGHT_RED, &self.message);
                }
                ui.separator();
                if self.enabled.is_empty() {
                    ui.label("Copy libraries into this folder and refresh.");
                }
                ScrollArea::vertical().max_height(360.).show(ui, |ui| {
                    for (name, wanted) in self.enabled.clone() {
                        let active = self.loaded.get(&name);
                        let title = active
                            .map(|p| p.info.name.clone())
                            .unwrap_or_else(|| name.clone());
                        let loaded = active.is_some();
                        ui.horizontal(|ui| {
                            let label = Label::new(RichText::new(title).strong()).truncate();
                            ui.add_sized([185., 24.], label).on_hover_text(&name);
                            ui.weak(if loaded { "Active" } else { "Inactive" });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(if wanted { "Disable" } else { "Enable" })
                                    .clicked()
                                {
                                    self.change(&name, !wanted);
                                }
                                if wanted && ui.button("Reload").clicked() {
                                    self.change(&name, true);
                                }
                            });
                        });
                        if let Some(e) = self.errors.get(&name) {
                            ui.colored_label(Color32::LIGHT_RED, e);
                        }
                    }
                });
            });
        self.visible = visible;
    }
}
#[cfg(test)]
pub fn test_rust(ide: &mut Ide) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let name = tests::install(dir.path(), "rust");
    ide.plugins = Plugins::start(dir.path().into());
    ide.plugins.change(&name, true);
    assert!(ide.cargo().is_some(), "{:?}", ide.plugins.errors);
    dir
}
impl Ide {
    pub fn language(&self) -> Option<&Info> {
        let ext = self.docs.get(self.active)?.path.extension()?.to_str()?;
        self.plugins
            .matching(ext)
            .find(|p| !p.info.language.is_empty())
            .map(|p| &p.info)
    }
    pub fn cargo(&self) -> Option<&Info> {
        self.plugins
            .loaded
            .values()
            .find(|p| p.info.workspace == "cargo")
            .map(|p| &p.info)
    }
    pub fn tools(&self) -> Option<&Info> {
        self.language().or_else(|| self.cargo())
    }
    pub fn plugin_command(&mut self, index: usize) {
        let Some(args) = self.tools().and_then(|l| l.commands.get(index)) else {
            return;
        };
        let Some(doc) = self.docs.get(self.active) else {
            if !args.iter().any(|s| s.contains("{file}")) {
                self.start_task(args[1..].to_vec(), true)
            }
            return;
        };
        let path = &doc.path;
        let path = path
            .strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy();
        let path = if path.starts_with('-') {
            format!("./{path}")
        } else {
            path.into_owned()
        };
        let test = self.plugins.test.trim();
        if args.iter().any(|s| s == "{test}") && (test.is_empty() || test.starts_with('-')) {
            self.status = "Enter a test name in the tasks panel".into();
            self.cargo_open = true;
            return;
        }
        let args = args[1..]
            .iter()
            .map(|s| {
                if s == "{test}" {
                    test.to_owned()
                } else {
                    s.replace("{file}", &path)
                }
            })
            .collect();
        self.start_task(args, true)
    }
}
