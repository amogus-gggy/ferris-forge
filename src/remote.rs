use super::*;
use std::{
    io::{self, Read, Write},
    process::Stdio,
    sync::mpsc::{channel, Receiver},
};

#[derive(Default)]
pub struct Launcher {
    pub headless: bool,
    pub picker: Option<(bool, String)>,
    pub open: bool,
    target: Target,
    running: Vec<(String, Receiver<Result<(), String>>)>,
    notice: String,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Target {
    ssh: bool,
    distro: String,
    host: String,
    project: String,
    executable: String,
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

impl Target {
    pub(super) fn prepare(&self) -> Result<(Command, String), String> {
        let valid = |s: &str| {
            !s.starts_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
        };
        if self.ssh && (self.host.is_empty() || !valid(&self.host)) {
            return Err("Enter user@host or an SSH config alias".into());
        }
        if cfg!(windows) && !valid(&self.distro) {
            return Err("Invalid WSL distribution name".into());
        }
        for path in [&self.project, &self.executable] {
            if !path.is_empty() && (!path.starts_with('/') || path.contains(char::is_control)) {
                return Err("Use absolute Linux paths without control characters".into());
            }
        }
        if self.project.is_empty() {
            return Err("Choose a project directory".into());
        }
        let mut args = Vec::new();
        if self.ssh {
            args.extend([
                "ssh",
                "-T",
                "-x",
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                "ForwardAgent=no",
                "-o",
                "ConnectTimeout=12",
                "--",
                &self.host,
            ]);
        } else if !cfg!(windows) {
            return Err("WSL requires Windows".into());
        }
        args.extend(["sh", "-s"]);
        let mut cmd = if cfg!(windows) {
            let mut wsl = command("wsl.exe", &application_dir()?);
            if !self.distro.is_empty() {
                wsl.args(["-d", &self.distro]);
            }
            wsl.args(["--cd", "~", "--exec"]);
            wsl
        } else {
            command(args.remove(0), &application_dir()?)
        };
        cmd.args(args);
        // Keep user paths out of both Windows command-line parsing and SSH's remote command.
        let exe = if self.executable.is_empty() {
            r#""$HOME/.local/bin/ferris-forge""#.to_string()
        } else {
            quoted(&self.executable)
        };
        let script = format!(
            r#"project={}
editor={exe}
[ -d "$project" ] || {{ echo "Missing folder: $project" >&2; exit 1; }}
[ -x "$editor" ] || {{ echo "Missing executable: $editor" >&2; exit 1; }}
export PATH="$HOME/.cargo/bin:$PATH"
exec "$editor" --forge-server "$project"
"#,
            quoted(&self.project)
        );
        Ok((cmd, script))
    }
}

fn application_dir() -> Result<PathBuf, String> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
        .ok_or_else(|| "Cannot locate application directory".into())
}

fn run(mut cmd: Command, script: String) -> io::Result<()> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = child.stdin.take().unwrap().write_all(script.as_bytes());
    let mut stderr = child.stderr.take().unwrap();
    let mut message = Vec::new();
    let read = (&mut stderr)
        .take(4096)
        .read_to_end(&mut message)
        .and_then(|_| io::copy(&mut stderr, &mut io::sink()));
    let status = child.wait()?;
    read?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "{status} {}",
            String::from_utf8_lossy(&message).trim()
        )));
    }
    sent
}

impl Launcher {
    fn launch(&mut self, ctx: Context) {
        let (cmd, script) = match self.target.prepare() {
            Ok(_) => {
                let mut cmd = Command::new(std::env::current_exe().unwrap());
                cmd.arg("--forge-client");
                (cmd, serde_json::to_string(&self.target).unwrap())
            }
            Err(e) => {
                self.notice = e;
                return;
            }
        };
        let name = if self.target.ssh {
            &self.target.host
        } else {
            &self.target.distro
        };
        let (tx, rx) = channel();
        self.running
            .push((format!("{} {}", name, self.target.project), rx));
        self.notice.clear();
        std::thread::spawn(move || {
            let _ = tx.send(run(cmd, script).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }

    pub fn show(&mut self, ctx: &Context) {
        self.running.retain(|(name, rx)| {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(Ok(())) => (),
                Err(TryRecvError::Disconnected) => {
                    self.notice = format!("Launcher stopped for {name}");
                    self.open = true;
                }
                Ok(Err(error)) => {
                    self.notice = format!("{name} · {error}");
                    self.open = true;
                }
            }
            false
        });
        if !self.open {
            return;
        }
        let mut visible = true;
        Window::new("Remote development")
            .open(&mut visible)
            .collapsible(false)
            .default_width(410.)
            .show(ctx, |ui| {
                let t = &mut self.target;
                if cfg!(windows) {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut t.ssh, false, "WSL");
                        ui.selectable_value(&mut t.ssh, true, "SSH via WSL");
                    });
                    ui.label("WSL distribution");
                    ui.add(TextEdit::singleline(&mut t.distro).hint_text("Default distribution"));
                } else {
                    t.ssh = true;
                }
                if t.ssh {
                    ui.label("SSH destination");
                    ui.add(
                        TextEdit::singleline(&mut t.host).hint_text("user@host or config alias"),
                    );
                    ui.label("Requires a known host and key authentication.");
                }
                ui.label("Project folder");
                ui.add(
                    TextEdit::singleline(&mut t.project)
                        .hint_text("/home/user/project")
                        .desired_width(f32::INFINITY),
                );
                ui.label("Linux backend executable");
                ui.add(
                    TextEdit::singleline(&mut t.executable)
                        .hint_text("$HOME/.local/bin/ferris-forge")
                        .desired_width(f32::INFINITY),
                );
                if ui.button("Open in new window").clicked() {
                    self.launch(ctx.clone());
                }
                for (name, _) in &self.running {
                    ui.label(format!("Session · {name}"));
                }
                if !self.notice.is_empty() {
                    ScrollArea::vertical().max_height(100.).show(ui, |ui| {
                        ui.label(&self.notice);
                    });
                }
            });
        self.open = visible;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh() -> Target {
        Target {
            ssh: true,
            host: "dev@build-box".into(),
            project: "/home/me/it's a $project".into(),
            ..Default::default()
        }
    }

    #[test]
    fn reject_options_and_relative_paths() {
        for host in ["", "-V", "host extra", "host\n"] {
            assert!(Target {
                host: host.into(),
                ..ssh()
            }
            .prepare()
            .is_err());
        }
        for project in ["", "~/code", "/tmp/a\nb"] {
            assert!(Target {
                project: project.into(),
                ..ssh()
            }
            .prepare()
            .is_err());
        }
    }

    #[test]
    fn ssh_uses_verified_hosts_and_keeps_paths_out_of_argv() {
        let (cmd, script) = ssh().prepare().unwrap();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.ends_with(&["--", "dev@build-box", "sh", "-s"]));
        assert!(args.contains(&"StrictHostKeyChecking=yes"));
        assert!(args.contains(&"BatchMode=yes"));
        assert!(args.contains(&"-x"));
        assert!(!args.iter().any(|s| s.contains("project")));
        assert!(script.contains(r#"project='/home/me/it'\''s a $project'"#));
    }

    #[cfg(unix)]
    #[test]
    fn script_passes_one_literal_path_to_linux_editor() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("it's $HOME; false");
        fs::create_dir(&folder).unwrap();
        let exe = folder.join("test editor");
        fs::write(
            &exe,
            "#!/bin/sh\n[ \"$#\" = 2 ] && [ \"$1\" = --forge-server ] && [ \"$0\" = \"$2/test editor\" ]\n",
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let target = Target {
            project: folder.display().to_string(),
            executable: exe.display().to_string(),
            ..ssh()
        };
        let (_, script) = target.prepare().unwrap();
        let mut cmd = Command::new("sh");
        cmd.env_remove("DISPLAY");
        run(cmd, script).unwrap();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires WSL with the matching backend installed"]
    fn wsl_launches_linux_process() {
        let target = Target {
            project: "/etc/skel".into(),
            executable: String::new(),
            ..Default::default()
        };
        let (cmd, script) = target.prepare().unwrap();
        transport::probe(cmd, script);
    }
}
