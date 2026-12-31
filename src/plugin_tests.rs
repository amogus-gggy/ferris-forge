use super::*;

fn module_name(name: &str) -> String {
    format!("forge_{name}.wasm")
}
// Cargo places tests under either deps/ or build/<package>/<hash>/out/.
fn profile_dir(exe: &Path) -> &Path {
    exe.ancestors()
        .find(|p| p.ends_with("deps") || p.ends_with("build"))
        .and_then(Path::parent)
        .expect("expected a Cargo test executable")
}
#[test]
fn plugin_source_supports_both_cargo_layouts() {
    for path in [
        "target/debug/deps/forge-test",
        "target/debug/build/ferris-forge/abc/out/forge-test",
    ] {
        assert_eq!(profile_dir(Path::new(path)), Path::new("target/debug"));
    }
}

pub(super) fn install(dir: &Path, name: &str) -> String {
    let file = module_name(name);
    let exe = std::env::current_exe().unwrap();
    let source = profile_dir(&exe)
        .parent()
        .unwrap()
        .join("wasm32-unknown-unknown/plugin")
        .join(&file);
    fs::copy(source, dir.join(&file)).expect("run cargo build-plugins first");
    file
}
#[test]
fn discovery_does_not_load_disabled_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let file = module_name("invalid");
    fs::write(tmp.path().join(&file), b"invalid").unwrap();
    fs::write(tmp.path().join("old.dll"), b"disabled").unwrap();
    fs::write(tmp.path().join("libold.so"), b"disabled").unwrap();
    let mut p = Plugins::start(tmp.path().to_owned());
    assert_eq!(p.enabled.len(), 1);
    assert!(!p.enabled[&file] && p.errors.is_empty() && p.loaded.is_empty());
    p.enable_and_wait(&file);
    assert!(p.errors.contains_key(&file) && !p.enabled[&file]);
    fs::write(tmp.path().join("states.json"), "broken").unwrap();
    let p = Plugins::start(tmp.path().to_owned());
    assert!(p.loaded.is_empty() && !p.message.is_empty());
}

#[test]
#[ignore = "requires cargo build-plugins"]
fn hot_plugins() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let py = install(dir, "python");
    let mut p = Plugins::start(dir.into());
    let src = "def café(): return [1, (2)] # ()";
    assert!(p.spans("py", src).is_empty());
    p.enable_and_wait(&py);
    assert_eq!(p.spans("py", src)[0], (0, 3, forge_plugin::KEYWORD));
    let rainbow = install(dir, "rainbow_brackets");
    p.scan().unwrap();
    assert!(!p.enabled[&rainbow]);
    p.enable_and_wait(&rainbow);
    let colors = |p: &Plugins| {
        p.spans("py", src)
            .into_iter()
            .filter_map(|(_, _, c)| (c >= 8).then_some(c))
            .collect::<Vec<_>>()
    };
    assert_eq!(colors(&p), [8, 8, 8, 9, 9, 8]);
    assert_eq!(p.spans("rs", "{let s=\"(\"; // []\n}").len(), 2);
    fs::write(dir.join(&rainbow), b"broken update").unwrap();
    p.enable_and_wait(&rainbow);
    assert!(p.errors.contains_key(&rainbow));
    assert_eq!(colors(&p).len(), 6);
    install(dir, "rainbow_brackets");
    p.enable_and_wait(&rainbow);
    assert!(p.errors.is_empty());
    p.change(&py, false);
    drop(p);
    let mut p = Plugins::start(dir.into());
    p.wait_for_loads();
    assert!(!p.loaded.contains_key(&py));
    assert_eq!(colors(&p).len(), 6);
    p.change(&rainbow, false);
    assert!(p.spans("py", src).is_empty());
}

#[test]
#[ignore = "requires Wasm guests"]
fn rust_raw_strings_stop_at_their_own_delimiter() {
    use forge_plugin::{BRACKET, FUNCTION, KEYWORD, STRING};
    let tmp = tempfile::tempdir().unwrap();
    let rust = install(tmp.path(), "rust");
    let rainbow = install(tmp.path(), "rainbow_brackets");
    let mut plugins = Plugins::start(tmp.path().into());
    plugins.enable_and_wait(&rust);
    plugins.enable_and_wait(&rainbow);
    let source = include_str!("chrome.rs");
    let spans = plugins.spans("rs", source);
    let literal = r###"r"\\?\""###;
    let start = source.find(literal).unwrap();
    assert!(spans.contains(&(start, start + literal.len(), STRING)));
    let next = source.find("pub fn text_at").unwrap();
    assert!(spans.contains(&(next, next + 3, KEYWORD)));
    assert!(spans.contains(&(next + 7, next + 14, FUNCTION)));
    let end = start + literal.len();
    assert!(spans.iter().any(|&(a, _, c)| a == end && c >= BRACKET));
    for raw in [
        literal,
        r####"r###"{"## [ 🦀
) }"###"####,
        r###"br#"("]"#"###,
        r###"cr"\""###,
        r###""escaped \"()\" and \\""###,
    ] {
        let code = format!("let s = {raw}; fn ok() {{}}");
        let spans = plugins.spans("rs", &code);
        assert!(spans.contains(&(8, 8 + raw.len(), STRING)), "{raw}");
        let brackets: String = spans
            .iter()
            .filter(|(_, _, c)| *c >= BRACKET)
            .map(|(a, b, _)| &code[*a..*b])
            .collect();
        assert_eq!(brackets, "(){}", "{raw}");
    }
}

#[test]
#[ignore = "requires Wasm guests"]
fn rust_activation_and_external_location_links() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    fs::create_dir(&workspace).unwrap();
    let file = workspace.join("main.rs");
    fs::write(&file, "fn main() {}").unwrap();
    let dependency = root.join("lib.rs");
    fs::write(&dependency, "// library\n/*🦀*/ fn f() {}").unwrap();
    let mut ide = Ide::restore(workspace, file, root.join("state.json"));
    assert!(ide.service_name().is_empty());
    assert!(ide.plugins.spans("rs", "fn main() {}").is_empty());
    let _plugins = super::test_rust(&mut ide);
    assert_eq!(ide.service_name(), "rust");
    assert_eq!(
        ide.plugins.spans("rs", "fn main() {}")[0],
        (0, 2, forge_plugin::KEYWORD)
    );
    let link = json!({"targetUri":lsp::uri(&dependency),"targetSelectionRange":{"start":{"line":1,"character":10}}});
    ide.show_locations("definition", &link);
    assert_eq!(ide.tabs.docs.len(), 1);
    ide.workspace.trusted = true;
    ide.show_locations("definition", &link);
    let d = &ide.tabs.docs[ide.tabs.active];
    assert!(d.readonly);
    assert_eq!(d.text.chars().nth(d.cursor), Some('f'));
    assert!(ide.ensure(&dependency).is_none());
    ide.navigate(false);
    ide.plugins.change(&module_name("rust"), false);
    assert!(ide.service_name().is_empty());
    assert!(ide.cargo().is_none());
    assert!(ide.plugins.spans("rs", "fn main() {}").is_empty());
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
        std::thread::sleep(Duration::from_millis(25));
    }
}
#[test]
#[ignore = "requires Wasm guests, Python and python-lsp-server"]
fn python_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let file = dir.join("run me.py");
    fs::write(&file, "def twice(x):\n    return x*2\n\nprint(twice(21))\n").unwrap();
    let mut ide = Ide::restore(dir.clone(), file, dir.join("session.json"));
    let py = install(&dir, "python");
    ide.plugins = Plugins::start(dir.clone());
    ide.plugins.enable_and_wait(&py);
    ide.plugins
        .configure(
            &py,
            Grants {
                server: true,
                commands: true,
                git: false,
            },
        )
        .unwrap();
    let ctx = Context::default();
    chrome::install_fonts(&ctx);
    let frame = |ide: &mut Ide| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| ide.code_view(ui));
                ide.settings_window(ctx);
            },
        );
        ide.plugins.cache.as_ref().unwrap().4.clone()
    };
    ide.settings.begin(4);
    let start = Instant::now();
    let first = loop {
        let g = frame(&mut ide);
        if g.job.sections.len() > 3 {
            break g;
        }
        assert!(start.elapsed().as_secs() < 30, "{:?}", ide.plugins.errors);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(Arc::ptr_eq(&first, &frame(&mut ide)));
    assert!(first.job.sections.len() > 3);
    ide.plugins.change(&py, false);
    assert_eq!(frame(&mut ide).job.sections.len(), 1);
    ide.plugins.enable_and_wait(&py);
    ide.plugins
        .configure(
            &py,
            Grants {
                server: true,
                commands: true,
                git: false,
            },
        )
        .unwrap();
    ide.plugin_command(0);
    assert!(ide.workspace.confirm && ide.runner.task.is_none());
    ide.workspace.trusted = true;
    ide.analyze();
    wait(&mut ide, |i| {
        i.language.ready || i.language.server.is_none()
    });
    assert!(ide.language.ready, "{}", ide.status);
    ide.tabs.docs[0].cursor = ide.tabs.docs[0].text.rfind("twice").unwrap() + 1;
    ide.ask("definition");
    wait(&mut ide, |i| i.language.pending.is_none());
    assert_eq!(
        ide.language.hits.first().map(|h| h.1),
        Some(0),
        "{}",
        ide.status
    );
    ide.tabs.docs[0].cursor = ide.tabs.docs[0].text.find("print").unwrap() + 3;
    ide.ask("completion");
    wait(&mut ide, |i| i.language.pending.is_none());
    assert!(
        ide.language
            .completions
            .take()
            .is_some_and(|(_, _, items)| items
                .iter()
                .any(|item| item["textEdit"]["range"].is_object())),
        "{}",
        ide.status
    );
    ide.ask("formatting");
    wait(&mut ide, |i| i.language.pending.is_none());
    assert!(!ide.edits.preview.is_empty(), "{}", ide.status);
    ide.edits.preview.clear();
    ide.tabs.docs[0].cursor = 5;
    ide.language.rename = "double".into();
    ide.ask("rename");
    wait(&mut ide, |i| i.language.pending.is_none());
    assert!(
        ide.edits.preview.iter().any(|e| e.2.contains("double(21)")),
        "{}",
        ide.status
    );
    ide.apply(false);
    ide.plugin_command(0);
    wait(&mut ide, |i| i.runner.task.is_none());
    assert!(ide.runner.log.contains("42"), "{}", ide.runner.log);
    ide.plugin_command(1);
    wait(&mut ide, |i| i.runner.task.is_none());
    assert!(ide.status.starts_with("Finished"), "{}", ide.runner.log);
    let test = dir.join("test_example.py");
    fs::write(&test,"import unittest\nclass Example(unittest.TestCase):\n    def test_it(self): self.assertEqual(1, 1)\n").unwrap();
    ide.open(test, 0);
    ide.plugins.test = "test_example.Example.test_it".into();
    for index in [2, 3, 4] {
        ide.plugin_command(index);
        wait(&mut ide, |i| i.runner.task.is_none());
        assert!(ide.runner.log.contains("Ran 1 test"), "{}", ide.runner.log);
    }
    ide.tabs.docs[ide.tabs.active]
        .text
        .push_str("print(unknown_name)\n");
    wait(&mut ide, |i| {
        i.language
            .server
            .as_ref()
            .unwrap()
            .diagnostics
            .get(&i.tabs.docs[i.tabs.active].path)
            .is_some_and(|v| v.iter().any(|(_, s)| s.contains("unknown_name")))
    });
}

#[test]
#[ignore = "requires cargo build-plugins"]
fn actions_and_grants_follow_module_bytes() {
    use forge_plugin::{Action, Document};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let py = install(dir, "python");
    let rust = install(dir, "rust");
    let rainbow = install(dir, "rainbow_brackets");
    let mut p = Plugins::start(dir.into());
    for name in [&py, &rust, &rainbow] {
        p.enable_and_wait(name);
    }
    let run = |name: &str, id: &str, ext: &str, text: &str| {
        let doc = Document {
            id: id.into(),
            extension: ext.into(),
            text: text.into(),
            cursor: 0,
        };
        p.loaded[name]
            .guest
            .lock()
            .unwrap()
            .request::<_, Action>("forge_action_v2", &doc)
            .unwrap()
    };
    assert_eq!(
        run(&py, "final-newline", "py", "café"),
        Action::Replace("café\n".into())
    );
    assert_eq!(
        run(&rust, "todos", "rs", "let s = \"TODO\"; // TODO x"),
        Action::Locations(vec![(19, "TODO x".into())])
    );
    assert_eq!(
        run(&rainbow, "count", "rs", "() // {}"),
        Action::Message("2 colored brackets".into())
    );
    assert!(p.loaded[&py].info.server.is_empty() && p.loaded[&py].info.commands.is_empty());
    p.configure(
        &py,
        Grants {
            server: true,
            ..Default::default()
        },
    )
    .unwrap();
    drop(p);
    let mut p = Plugins::start(dir.into());
    p.wait_for_loads();
    assert!(!p.loaded[&py].info.server.is_empty() && p.loaded[&py].info.commands.is_empty());
    fs::copy(dir.join(&rust), dir.join(&py)).unwrap();
    p.enable_and_wait(&py);
    assert_eq!(p.loaded[&py].info.language, "rust");
    assert!(p.loaded[&py].info.server.is_empty() && p.loaded[&py].info.workspace.is_empty());
}

#[test]
fn action_preview_is_reviewed_and_stale_edits_are_discarded() {
    let dir = tempfile::tempdir().unwrap();
    // Match the canonical workspace and document paths used by Ide::ensure.
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("a.txt");
    fs::write(&path, "a").unwrap();
    let mut ide = Ide::restore(root.clone(), path.clone(), root.join("session.json"));
    assert_eq!(ide.tabs.docs.len(), 1, "{}", ide.status);
    let send = |ide: &mut Ide, text: &str, action| {
        let (tx, rx) = mpsc::channel();
        ide.plugins.action = Some(rx);
        tx.send(ActionReply {
            path: path.clone(),
            text: text.into(),
            generation: ide.plugins.generation,
            result: Ok(action),
        })
        .unwrap();
        ide.poll_action();
    };
    send(&mut ide, "stale", forge_plugin::Action::Replace("c".into()));
    assert!(ide.edits.preview.is_empty());
    send(&mut ide, "a", forge_plugin::Action::Replace("🦀b".into()));
    assert_eq!(ide.edits.preview.len(), 1);
    assert_eq!(ide.tabs.docs[0].text, "a");
    ide.apply(false);
    assert_eq!(ide.tabs.docs[0].text, "🦀b");
    send(
        &mut ide,
        "🦀b",
        forge_plugin::Action::Locations(vec![(1, "bad".into()), (4, "b".into())]),
    );
    assert_eq!(ide.language.hits, [(path.clone(), 0, 2, "b".into())]);
    ide.apply(true);
    assert_eq!(ide.tabs.docs[0].text, "a");
    assert_eq!(fs::read_to_string(path).unwrap(), "a");
}

#[test]
#[ignore = "requires cargo build-plugins"]
fn git_activation_and_workspace_trust_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    fs::create_dir(root.join(".git")).unwrap();
    let mut ide = Ide::restore(root.clone(), root.clone(), root.join("session.json"));
    ide.plugins = Plugins::start(root.join("plugins"));
    let ctx = Context::default();
    ide.project_git(".".into(), true);
    assert_ne!(ide.layout.side, 4);
    enable_test_git(&mut ide);
    ide.project_git(".".into(), true);
    assert!(ide.workspace.confirm && ide.layout.side == 4);
    ide.git.sample();
    ide.plugins.change(&module_name("git"), false);
    ide.workspace.trusted = true;
    ide.git_tick(&ctx);
    assert!(ide.git.view.is_none() && ide.layout.side == 0 && ide.plugins.git().is_none());
}

#[test]
#[ignore = "requires cargo build-plugins"]
fn stale_background_result_does_not_restore_disabled_colors() {
    let dir = tempfile::tempdir().unwrap();
    let rust = install(dir.path(), "rust");
    let mut plugins = Plugins::start(dir.path().into());
    let ctx = Context::default();
    plugins.enable_and_wait(&rust);
    let text = "fn café() {}";
    assert!(plugins.highlights(&ctx, "rs", text).is_empty());
    plugins.change(&rust, false);
    let start = Instant::now();
    loop {
        plugins.poll_syntax("rs", text);
        if !plugins.syntax.is_busy() {
            break;
        }
        assert!(start.elapsed().as_secs() < 30);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(plugins.highlights(&ctx, "rs", text).is_empty());
}

impl Plugins {
    pub(super) fn enable_and_wait(&mut self, name: &str) {
        self.change(name, true);
        self.wait_for_loads();
    }
    fn wait_for_loads(&mut self) {
        let ctx = Context::default();
        let start = Instant::now();
        while self.loading.is_some() || !self.queue.is_empty() {
            assert!(start.elapsed().as_secs() < 60);
            self.poll_loads(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn cancelling_pending_plugin_ignores_late_result() {
    let dir = tempfile::tempdir().unwrap();
    let name = module_name("invalid");
    fs::write(dir.path().join(&name), b"invalid").unwrap();
    let mut p = Plugins::start(dir.path().into());
    let ctx = Context::default();
    p.change(&name, true);
    p.change(&name, true);
    assert_eq!(p.queue.len(), 1);
    p.poll_loads(&ctx);
    assert!(p.is_loading(&name) && p.errors.is_empty());
    p.change(&name, false);
    p.poll_loads(&ctx);
    assert!(!p.is_loading(&name) && !p.enabled[&name] && p.errors.is_empty());
}
