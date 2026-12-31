#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod buffers;
mod chrome;
mod editor;
mod edits;
mod explorer;
mod files;
mod git;
mod icons;
mod language;
mod lsp;
mod navigation;
mod pairs;
mod plugins;
mod project;
mod remote;
mod run;
mod search;
mod session;
mod settings;
mod terminal;
mod transport;
mod ui;
mod wasm;
mod watch;
mod workspace;
use eframe::egui::*;
use files::*;
use serde_json::{json, Value};
use session::CloseTarget;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use ui::PanelTab;

const APP_NAME: &str = "Ferris Forge";

fn main() -> eframe::Result<()> {
    if let Some(ok) = remote::askpass() {
        std::process::exit(if ok { 0 } else { 1 });
    }
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let client = path.as_deref() == Some(Path::new("--forge-client"));
    eframe::run_native(
        APP_NAME,
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: ViewportBuilder::default()
                .with_icon(icons::app_icon())
                .with_inner_size([1280., 820.])
                .with_min_inner_size([680., 420.])
                .with_decorations(!cfg!(windows)),
            ..Default::default()
        },
        Box::new(move |cc| {
            chrome::install_fonts(&cc.egui_ctx);
            if client {
                return Ok(Box::new(transport::Client::start(cc.egui_ctx.clone())?));
            }
            let mut ide = Ide::new(path);
            if let Ok(exe) = std::env::current_exe() {
                ide.plugins = plugins::Plugins::start(exe.with_file_name("plugins"));
            }
            Ok(Box::new(ide))
        }),
    )
}
fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", APP_NAME, APP_NAME)
        .expect("No local application data directory")
        .data_local_dir()
        .to_path_buf()
}
fn command(tool: &str, root: &Path) -> Command {
    #[cfg(unix)]
    let tool = if tool == "python"
        && !std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .any(|dir| dir.join("python").is_file())
    {
        "python3"
    } else {
        tool
    };
    let mut c = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c.current_dir(root);
    c
}
type Change = (PathBuf, String, String);
type Location = (PathBuf, usize, usize, String);
struct Ide {
    workspace: workspace::Workspace,
    session: session::Session,
    tabs: buffers::Buffers,
    language: language::LanguageService,
    runner: run::Runner,
    search: search::Search,
    layout: ui::LayoutState,
    edits: edits::Edits,
    remote: remote::Launcher,
    plugins: plugins::Plugins,
    project: project::Project,
    git: git::Git,
    settings: settings::Settings,
    status: String,
    nav: navigation::Navigation,
    terminal: Option<terminal::Terminal>,
}
