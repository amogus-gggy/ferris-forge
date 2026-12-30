use super::*;
#[path = "credentials.rs"]
mod credentials;
pub(crate) use credentials::askpass;
use credentials::{Auth, Credentials};
use std::{
    io::{self, Read, Write},
    process::Stdio,
    sync::mpsc::{channel, Receiver},
};

#[derive(Default)]
pub struct Launcher {
    pub session: Option<transport::Session>,
    pub open: bool,
    target: Target,
    credentials: Credentials,
    running: Vec<(String, Receiver<Result<(), String>>)>,
    notice: String,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Target {
    ssh: bool,
    #[serde(default)]
    auth: Auth,
    #[serde(default)]
    token: String,
    #[serde(default)]
    port: String,
    distro: String,
    host: String,
    pub project: String,
}

pub(super) fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

impl Target {
    pub(super) fn validate(&self) -> Result<(), String> {
        let valid = |s: &str| {
            !s.starts_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
        };
        if self.ssh && (self.host.is_empty() || !valid(&self.host)) {
            return Err("Enter user@host or an SSH config alias".into());
        }
        let use_wsl = cfg!(windows) && !self.ssh;
        if use_wsl && !valid(&self.distro) {
            return Err("Invalid WSL distribution name".into());
        }
        if !self.project.starts_with('/') || self.project.contains(char::is_control) {
            return Err("Enter an absolute Linux project directory".into());
        }
        if self.ssh && !self.port.is_empty() && !matches!(self.port.parse::<u16>(), Ok(1..)) {
            return Err("Enter a port between 1 and 65535".into());
        }
        Ok(())
    }
    pub(super) fn prepare(&self, script: &str, tty: bool) -> Result<Command, String> {
        self.prepare_command(script, tty, false)
    }

    // Only the initial file connection can ask the user to trust a new host.
    pub(super) fn connect(&self, script: &str) -> Result<Command, String> {
        self.prepare_command(script, false, true)
    }

    fn prepare_command(&self, script: &str, tty: bool, first: bool) -> Result<Command, String> {
        self.validate()?;
        let mut args = Vec::new();
        if self.ssh {
            args.push("ssh");
            if !self.port.is_empty() {
                args.extend(["-p", self.port.as_str()]);
            }
            args.extend([
                if tty { "-tt" } else { "-T" },
                "-x",
                "-o",
                if !first && self.auth == Auth::System {
                    "BatchMode=yes"
                } else {
                    "BatchMode=no"
                },
                "-o",
                if first {
                    "StrictHostKeyChecking=ask"
                } else {
                    "StrictHostKeyChecking=yes"
                },
                "-o",
                "ForwardAgent=no",
                "-o",
                "ConnectTimeout=12",
            ]);
        } else if !cfg!(windows) {
            return Err("WSL requires Windows".into());
        }

        let mut cmd = if !self.ssh {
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
        if self.ssh {
            self.configure(&mut cmd)?;
            if first {
                cmd.env(
                    "SSH_ASKPASS",
                    std::env::current_exe().map_err(|e| e.to_string())?,
                )
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("FERRIS_FORGE_VERIFY_HOST", "1")
                .env("LC_ALL", "C");
                if self.auth == Auth::System {
                    cmd.args([
                        "-o",
                        "PasswordAuthentication=no",
                        "-o",
                        "KbdInteractiveAuthentication=no",
                    ]);
                }
            }
            cmd.args(["--", &self.host, script]);
        } else {
            cmd.args(["sh", "-c", script]);
        }
        Ok(cmd)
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
        let (cmd, script) = match self.target.prepare(":", false) {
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
        if let Some(result) = self.credentials.poll() {
            match result {
                Ok(t) => {
                    self.target = t;
                    self.notice = "Connection saved".into();
                    if self.credentials.connect {
                        self.launch(ctx.clone());
                    }
                }
                Err(e) => {
                    self.open = true;
                    self.notice = e;
                }
            }
        }
        if !self.open {
            return;
        }
        let mut visible = true;
        Window::new("Remote development")
            .open(&mut visible)
            .collapsible(false)
            .default_width(410.)
            .show(ctx, |ui| {
                if self.credentials.busy() {
                    ui.spinner();
                    ui.label("Saving credentials...");
                    return;
                }
                let t = &mut self.target;
                if cfg!(windows) {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut t.ssh, false, "WSL");
                        ui.selectable_value(&mut t.ssh, true, "SSH");
                    });
                    if !t.ssh {
                        self.credentials.clear();
                        ui.label("WSL distribution");
                        ui.add(
                            TextEdit::singleline(&mut t.distro).hint_text("Default distribution"),
                        );
                    }
                } else {
                    t.ssh = true;
                }
                if t.ssh {
                    self.credentials.choose(ui, t, &mut self.notice);
                    let old = (t.host.clone(), t.port.clone());
                    ui.label("SSH destination");
                    ui.add(
                        TextEdit::singleline(&mut t.host).hint_text("user@host or config alias"),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Port");
                        ui.add(
                            TextEdit::singleline(&mut t.port)
                                .desired_width(130.)
                                .hint_text("SSH config or 22"),
                        );
                    });
                    if old != (t.host.clone(), t.port.clone()) {
                        self.credentials.clear();
                        t.token.clear();
                    }
                    self.credentials.fields(ui, t);
                }
                ui.label("Project folder");
                ui.add(
                    TextEdit::singleline(&mut t.project)
                        .hint_text("/home/user/project")
                        .desired_width(f32::INFINITY),
                );
                ui.label("Local editor / SSH or WSL / Python 3 on target");
                if t.ssh {
                    let (save, open) = ui
                        .horizontal(|ui| {
                            (
                                ui.button("Save connection").clicked(),
                                ui.button("Save and connect").clicked(),
                            )
                        })
                        .inner;
                    if save || open {
                        self.notice.clear();
                        if let Err(e) = self.credentials.store(ctx.clone(), t.clone(), open) {
                            self.notice = e;
                        }
                    }
                } else if ui.button("Open in new window").clicked() {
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
        if !visible {
            self.credentials.clear();
        }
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
            .prepare(":", false)
            .is_err());
        }
        for project in ["", "~/code", "/tmp/a\nb"] {
            assert!(Target {
                project: project.into(),
                ..ssh()
            }
            .prepare(":", false)
            .is_err());
        }
    }

    #[test]
    fn ssh_uses_verified_hosts_and_keeps_paths_out_of_argv() {
        let cmd = ssh().prepare(":", false).unwrap();
        assert_eq!(cmd.get_program(), "ssh");
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.ends_with(&["--", "dev@build-box", ":"]));
        assert!(args.contains(&"StrictHostKeyChecking=yes"));
        assert!(args.contains(&"BatchMode=yes"));
    }
    #[test]
    fn only_initial_connection_prompts_for_unknown_hosts() {
        let t = ssh();
        let init = t.connect("true").unwrap();
        assert!(init.get_args().any(|a| a == "StrictHostKeyChecking=ask"));
        assert!(init
            .get_envs()
            .any(|(k, _)| k == "FERRIS_FORGE_VERIFY_HOST"));
        for tty in [false, true] {
            let task = t.prepare("true", tty).unwrap();
            assert!(task.get_args().any(|a| a == "StrictHostKeyChecking=yes"));
            assert!(!task
                .get_envs()
                .any(|(k, _)| k == "FERRIS_FORGE_VERIFY_HOST"));
        }
    }
    #[test]
    fn ssh_custom_port() {
        let mut target = ssh();
        for port in ["0", "65536", "-V", "22 -v"] {
            target.port = port.into();
            assert!(target.prepare(":", false).is_err());
        }
        target.port = "2222".into();
        let cmd = target.prepare(":", true).unwrap();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.starts_with(&["-p", "2222", "-tt"]));
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "requires WSL and Python 3"]
    fn wsl_launches_linux_process() {
        transport::probe(Target {
            project: "/tmp".into(),
            ..Default::default()
        });
    }
}
