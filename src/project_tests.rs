use super::*;

#[test]
fn reopen_tabs_in_reverse_order_and_clamp_cursor() {
    let (_tmp, mut ide) = setup();
    let first = ide.tabs.docs[ide.tabs.active].path.clone();
    ide.tabs.docs[ide.tabs.active].cursor = 4;
    ide.close_tab(ide.tabs.active);
    let second = ide.root_path().join("src/sample.rs");
    ide.open(second.clone(), 0);
    ide.close_tab(ide.tabs.active);
    fs::write(&first, "я").unwrap();
    ide.reopen_tab();
    assert_eq!(ide.tabs.docs[ide.tabs.active].path, second);
    ide.reopen_tab();
    assert_eq!(ide.tabs.docs[ide.tabs.active].path, first);
    assert_eq!(ide.tabs.docs[ide.tabs.active].jump, Some(1));
    assert!(ide.tabs.closed_tabs.is_empty());
}

fn setup() -> (tempfile::TempDir, Ide) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/sample.rs"), "fn sample() {}").unwrap();
    fs::write(root.join("other.txt"), "sample").unwrap();
    let ide = Ide::restore(
        root.clone(),
        root.join("other.txt"),
        root.join("state.json"),
    );
    (tmp, ide)
}
fn execute(ide: &mut Ide, path: &Path, action: Action, name: &str) -> io::Result<()> {
    ide.dispatch_project(path.into(), action, &Context::default())?;
    if let Some(mut d) = ide.project.dialog.take() {
        d.input = name.to_owned();
        ide.execute_dialog(&d)
    } else {
        Ok(())
    }
}

#[test]
fn create_move_and_rename_keep_open_drafts() {
    let (_tmp, mut ide) = setup();
    let root = ide.workspace.root.clone().unwrap();
    let folder = root.join("new dir");
    execute(&mut ide, &root, Folder, "new dir").unwrap();
    assert!(ide.project.empty.contains(&folder));
    execute(&mut ide, &folder, New("rs"), "draft").unwrap();
    let file = folder.join("draft.rs");
    assert_eq!(ide.tabs.docs[ide.tabs.active].path, file);
    assert!(!ide.project.empty.contains(&folder));
    ide.tabs.docs[ide.tabs.active].text = "unsaved".into();
    assert!(execute(&mut ide, &folder, Trash, "").is_err());
    assert!(execute(&mut ide, &file, New(""), "draft.rs").is_err());
    assert!(execute(&mut ide, &folder, Rename, "src").is_err());
    assert!(execute(&mut ide, &file, Rename, "../invalid").is_err());
    assert!(execute(&mut ide, &folder, Move, "new dir").is_err());
    execute(&mut ide, &folder, Rename, "renamed").unwrap();
    execute(&mut ide, &root.join("renamed/draft.rs"), Move, "src").unwrap();
    let moved = root.join("src/draft.rs");
    assert_eq!(ide.tabs.docs[ide.tabs.active].path, moved);
    assert_eq!(ide.tabs.docs[ide.tabs.active].text, "unsaved");
    assert_eq!(fs::read_to_string(&moved).unwrap(), "");
    assert!(ide.save_all());
    assert_eq!(fs::read_to_string(&moved).unwrap(), "unsaved");
    assert!(!file.exists());
}
#[test]
fn copy_cut_find_and_trust() {
    let (_tmp, mut ide) = setup();
    let root = ide.workspace.root.clone().unwrap();
    let src = root.join("src");
    execute(&mut ide, &src, Duplicate, "backup").unwrap();
    assert!(root.join("backup/sample.rs").is_file());
    execute(&mut ide, &src, Find, "").unwrap();
    ide.search.query = "sample".into();
    ide.find(true, false);
    assert_eq!(ide.search.results.len(), 1);
    execute(&mut ide, &src.join("sample.rs"), Copy, "").unwrap();
    execute(&mut ide, &root, Paste, "").unwrap();
    assert!(execute(&mut ide, &root, Paste, "").is_err());
    execute(&mut ide, &root.join("sample.rs"), Rename, "renamed.rs").unwrap();
    execute(&mut ide, &root.join("renamed.rs"), Cut, "").unwrap();
    execute(&mut ide, &src, Paste, "").unwrap();
    assert!(src.join("renamed.rs").is_file());
    assert!(!ide.project.can_paste());
    execute(&mut ide, &src, Terminal, "").unwrap();
    assert!(ide.workspace.confirm && ide.terminal.is_none());
    assert!(execute(&mut ide, &root, Trash, "").is_err());
}
#[test]
fn right_click_targets_the_clicked_row() {
    let (_tmp, mut ide) = setup();
    let ctx = Context::default();
    chrome::install_fonts(&ctx);
    let frame = |ide: &mut Ide, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 740.))),
                events,
                ..Default::default()
            },
            |ctx| {
                SidePanel::left("tree")
                    .exact_width(280.)
                    .show(ctx, |ui| ide.sidebar(ui, 0));
                ide.project_dialog(ctx);
            },
        )
    };
    let label = |out: &FullOutput, title: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == title => Some(t.pos + t.galley.size() / 2.),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {title}"))
    };
    let click = |ide: &mut Ide, pos, button| {
        for pressed in [true, false] {
            let _ = frame(
                ide,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        let _ = frame(ide, vec![]);
        frame(ide, vec![])
    };
    let _ = frame(&mut ide, vec![]);
    let output = frame(&mut ide, vec![]);
    let menu = click(
        &mut ide,
        label(&output, "sample.rs"),
        PointerButton::Secondary,
    );
    let _ = click(&mut ide, label(&menu, "Rename…"), PointerButton::Primary);
    assert_eq!(
        ide.project.dialog.as_ref().unwrap().path,
        ide.root_path().join("src/sample.rs")
    );
    assert!(ide.tabs.docs[ide.tabs.active].path.ends_with("other.txt"));
    let _ = frame(&mut ide, vec![Event::Text("moved.rs".into())]);
    let _ = frame(
        &mut ide,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            modifiers: Modifiers::NONE,
            repeat: false,
        }],
    );
    assert!(ide.root_path().join("src/moved.rs").is_file());
    assert!(!ide.root_path().join("src/sample.rs").exists());
    let _ = frame(&mut ide, vec![]);
    let menu = click(&mut ide, pos2(90., 330.), PointerButton::Secondary);
    label(&menu, "New");
    assert!(!menu
        .shapes
        .iter()
        .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Rename…")));
}
