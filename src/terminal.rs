use super::*;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

pub struct Terminal {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    output: Receiver<Vec<u8>>,
    input: SyncSender<Vec<u8>>,
    parser: vt100::Parser,
    focus: bool,
    ended: bool,
}
fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Terminal {
    fn start(root: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let pair = native_pty_system().openpty(size(24, 100))?;
        let mut cmd = if transport::active() {
            let c = transport::shell(root)?;
            let mut shell = CommandBuilder::new(c.get_program());
            for a in c.get_args() {
                shell.arg(a);
            }
            for (name, value) in c.get_envs() {
                if let Some(value) = value {
                    shell.env(name, value);
                }
            }
            shell
        } else {
            #[cfg(windows)]
            let mut cmd = {
                let mut cmd = CommandBuilder::new(
                    PathBuf::from(
                        std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
                    )
                    .join("System32")
                    .join("cmd.exe"),
                );
                cmd.arg("/D");
                cmd
            };
            #[cfg(not(windows))]
            let mut cmd = CommandBuilder::new(
                std::env::var_os("SHELL")
                    .filter(|p| Path::new(p).is_file())
                    .unwrap_or_else(|| "sh".into()),
            );
            // cmd treats verbatim drive paths returned by canonicalize as UNC.
            #[cfg(windows)]
            let root = {
                use std::os::windows::ffi::{OsStrExt, OsStringExt};
                use std::path::{Component, Prefix};
                match root.components().next() {
                    Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::VerbatimDisk(_)) => {
                        let wide: Vec<_> = root.as_os_str().encode_wide().skip(4).collect();
                        PathBuf::from(std::ffi::OsString::from_wide(&wide))
                    }
                    Some(Component::Prefix(p))
                        if matches!(p.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)) =>
                    {
                        return Err("Map the network folder to a drive before using cmd.exe".into())
                    }
                    _ => root.to_owned(),
                }
            };
            cmd.cwd(root);
            cmd
        };
        cmd.env("TERM", "xterm-256color");
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        // portable-pty requests PSEUDOCONSOLE_INHERIT_CURSOR. ConPTY waits
        // for a cursor position report before releasing the shell prompt.
        #[cfg(windows)]
        writer.write_all(b"\x1b[1;1R")?;
        let (tx, output) = sync_channel(128);
        std::thread::spawn(move || {
            let mut bytes = [0; 8192];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 || tx.send(bytes[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let (input, rx) = sync_channel::<Vec<u8>>(128);
        std::thread::spawn(move || {
            for bytes in rx {
                if writer
                    .write_all(&bytes)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            master: pair.master,
            child,
            output,
            input,
            parser: vt100::Parser::new(24, 100, 5000),
            focus: true,
            ended: false,
        })
    }
    pub fn poll(&mut self) {
        for _ in 0..128 {
            let Ok(bytes) = self.output.try_recv() else {
                break;
            };
            self.parser.process(&bytes)
        }
        if !self.ended {
            self.ended = matches!(self.child.try_wait(), Ok(Some(_)))
        }
    }
    fn show(&mut self, ui: &mut Ui, zoom: f32) -> Option<String> {
        let font = FontId::monospace(zoom);
        let cell = ui.fonts(|f| vec2(f.glyph_width(&font, 'M'), f.row_height(&font)));
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let response = ui.interact(rect, Id::new("shell-input"), Sense::click());
        if self.focus || response.clicked() {
            response.request_focus();
            self.focus = false
        }
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
        }
        let rows = (rect.height() / cell.y).clamp(2., 250.) as u16;
        let cols = (rect.width() / cell.x).clamp(10., 500.) as u16;
        if self.parser.screen().size() != (rows, cols) {
            if let Err(e) = self.master.resize(size(rows, cols)) {
                return Some(e.to_string());
            }
            self.parser.screen_mut().set_size(rows, cols)
        }
        if response.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.5 {
                let offset = self
                    .parser
                    .screen()
                    .scrollback()
                    .saturating_add_signed((dy / cell.y).round() as isize);
                self.parser.screen_mut().set_scrollback(offset)
            }
        }
        if response.has_focus() && !self.ended {
            let mut bytes = vec![];
            ui.input_mut(|i| {
                i.events.retain(|e| {
                    match e {
                        Event::Text(s) | Event::Paste(s) => bytes.extend_from_slice(
                            s.replace("\r\n", "\n").replace('\n', "\r").as_bytes(),
                        ),
                        Event::Copy => bytes.push(3),
                        Event::Cut => bytes.push(24),
                        Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } => {
                            if let Some(seq) = sequence(
                                *key,
                                *modifiers,
                                self.parser.screen().application_cursor(),
                            ) {
                                bytes.extend(seq)
                            }
                        }
                        _ => return true,
                    }
                    false
                })
            });
            if !bytes.is_empty() {
                self.parser.screen_mut().set_scrollback(0);
                if let Err(e) = self.input.try_send(bytes) {
                    return Some(format!("Terminal input: {e}"));
                }
            }
        }
        let screen = self.parser.screen();
        let painter = ui.painter_at(rect);
        let bg = ui.visuals().panel_fill;
        painter.rect_filled(rect, 3., bg);
        for row in 0..rows {
            for col in 0..cols {
                let Some(ch) = screen.cell(row, col) else {
                    continue;
                };
                let pos = rect.min + cell * vec2(col as f32, row as f32);
                let mut fg = color(ch.fgcolor(), ui.visuals().text_color());
                let mut back = color(ch.bgcolor(), bg);
                if ch.inverse() {
                    std::mem::swap(&mut fg, &mut back)
                }
                if back != bg {
                    painter.rect_filled(Rect::from_min_size(pos, cell), 0., back);
                }
                if ch.has_contents() {
                    painter.text(pos, Align2::LEFT_TOP, ch.contents(), font.clone(), fg);
                }
                if screen.cursor_position() == (row, col)
                    && screen.scrollback() == 0
                    && !screen.hide_cursor()
                    && response.has_focus()
                {
                    painter.rect_stroke(
                        Rect::from_min_size(pos, cell),
                        0.,
                        Stroke::new(1.0_f32, ui.visuals().text_color()),
                    );
                }
            }
        }
        None
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if !self.ended {
            if let Some(pid) = self.child.process_id() {
                let _ = kill_tree::blocking::kill_tree(pid);
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
fn sequence(key: Key, mods: Modifiers, app: bool) -> Option<Vec<u8>> {
    if mods.ctrl && (Key::A as u8..=Key::Z as u8).contains(&(key as u8)) {
        return Some(vec![key as u8 - Key::A as u8 + 1]);
    }
    let code = match key {
        Key::Enter => "\r",
        Key::Tab => "\t",
        Key::Escape => "\x1b",
        Key::Backspace => "\x7f",
        Key::ArrowUp => "\x1b[A",
        Key::ArrowDown => "\x1b[B",
        Key::ArrowRight => "\x1b[C",
        Key::ArrowLeft => "\x1b[D",
        Key::Home => "\x1b[H",
        Key::End => "\x1b[F",
        Key::Delete => "\x1b[3~",
        Key::PageUp => "\x1b[5~",
        Key::PageDown => "\x1b[6~",
        _ => return None,
    };
    let mut bytes = code.as_bytes().to_vec();
    if app && bytes.len() == 3 {
        bytes[1] = b'O'
    }
    Some(bytes)
}
fn color(c: vt100::Color, default: Color32) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(i) if i < 16 => {
            let rgb = [
                0x202328, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                0x686e78, 0xff8791, 0xafe48a, 0xffda94, 0x89caff, 0xe09aff, 0x75dde8, 0xffffff,
            ][i as usize] as u32;
            Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
        }
        vt100::Color::Idx(i) if i >= 232 => Color32::from_gray(8 + (i - 232) * 10),
        vt100::Color::Idx(i) => {
            let n = i - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            Color32::from_rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
    }
}
impl Ide {
    pub fn toggle_terminal(&mut self) {
        if self.layout.bottom && self.layout.panel == PanelTab::Terminal {
            self.layout.bottom = false;
            return;
        }
        self.layout.bottom = true;
        self.layout.panel = PanelTab::Terminal;
        self.tabs.focus = false;
        if let Some(t) = &mut self.terminal {
            t.focus = true
        } else if self.workspace.trusted {
            self.start_shell()
        } else {
            self.workspace.confirm = true
        }
    }
    pub fn shell_here(&mut self, dir: &Path) -> std::io::Result<()> {
        if !self.workspace.trusted {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let mut terminal =
            Terminal::start(dir).map_err(|e| std::io::Error::other(e.to_string()))?;
        terminal.focus = true;
        self.terminal = Some(terminal);
        self.layout.bottom = true;
        self.layout.panel = PanelTab::Terminal;
        self.tabs.focus = false;
        Ok(())
    }
    fn start_shell(&mut self) {
        if !self.workspace.trusted {
            self.workspace.confirm = true;
            return;
        }
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        match Terminal::start(&root) {
            Ok(t) => self.terminal = Some(t),
            Err(e) => self.status = format!("Shell failed: {e}"),
        }
    }
    pub fn shell_tools(&mut self, ui: &mut Ui) {
        use chrome::tool;
        use icons::Icon;
        if let Some(t) = &self.terminal {
            if tool(ui, Icon::Copy, "Copy screen", false).clicked() {
                ui.output_mut(|o| o.copied_text = t.parser.screen().contents())
            }
            if tool(ui, Icon::Close, "End session", false).clicked() {
                self.terminal = None
            }
        } else if tool(ui, Icon::Add, "Start shell", false).clicked() {
            self.start_shell()
        }
    }
    pub fn shell_panel(&mut self, ui: &mut Ui) {
        if self.terminal.as_ref().is_some_and(|t| t.ended)
            && ui.button("Shell exited. Restart").clicked()
        {
            self.terminal = None;
            self.start_shell();
        }
        if let Some(t) = &mut self.terminal {
            if let Some(err) = t.show(ui, self.settings.values.terminal_size) {
                self.status = err
            }
        } else if ui
            .button(if self.workspace.trusted {
                "Start shell"
            } else {
                "Trust workspace…"
            })
            .clicked()
        {
            self.start_shell()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("probe.txt"), "PTY_WORKS\n").unwrap();
        let mut t = Terminal::start(&dir.path().canonicalize().unwrap()).unwrap();
        let command = if cfg!(windows) {
            "type probe.txt\r"
        } else {
            "cat probe.txt\r"
        };
        let ctx = Context::default();
        chrome::install_fonts(&ctx);
        for events in [
            vec![],
            vec![
                Event::Text(command.trim_end().into()),
                Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        ] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 300.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    assert_eq!(t.show(ui, 15.), None);
                });
            });
        }
        let now = Instant::now();
        loop {
            t.poll();
            let text = t.parser.screen().contents();
            if text.contains("PTY_WORKS") {
                break;
            }
            assert!(
                now.elapsed() < Duration::from_secs(12),
                "Shell output {text:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(sequence(Key::C, Modifiers::CTRL, false), Some(vec![3]));
    }
}
