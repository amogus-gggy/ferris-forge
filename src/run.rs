use super::*;
use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, Stdio},
    sync::mpsc::{channel, Receiver, Sender},
};
pub struct Task {
    pub child: Child,
    pub rx: Receiver<String>,
    pub start: Instant,
    pub stopped: bool,
}
fn stream(r: impl Read + Send + 'static, tx: Sender<String>) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).split(b'\n').map_while(Result::ok) {
            if tx
                .send(String::from_utf8_lossy(&line).trim_end().to_string())
                .is_err()
            {
                break;
            }
        }
    });
}
impl Task {
    pub fn start(root: &Path, args: &[String]) -> std::io::Result<Self> {
        let mut child = transport::tool(root, args, &[], false)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (tx, rx) = channel();
        stream(child.stdout.take().unwrap(), tx.clone());
        stream(child.stderr.take().unwrap(), tx);
        Ok(Self {
            child,
            rx,
            start: Instant::now(),
            stopped: false,
        })
    }
    pub fn stop(&mut self) {
        self.stopped = true;
        let _ = kill_tree::blocking::kill_tree(self.child.id());
        let _ = self.child.kill();
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.stop();
            let _ = self.child.wait();
        }
    }
}

pub fn targets(metadata: &Value) -> Vec<(String, String, String, PathBuf)> {
    let mut list = vec![];
    for p in metadata["packages"].as_array().into_iter().flatten() {
        for t in p["targets"].as_array().into_iter().flatten() {
            let kind = t["kind"][0].as_str().unwrap_or("");
            if let Some(path) = t["src_path"].as_str().and_then(|s| {
                if transport::active() {
                    Some(PathBuf::from(s))
                } else {
                    Path::new(s).canonicalize().ok()
                }
            }) {
                list.push((
                    p["name"].as_str().unwrap_or("").into(),
                    kind.into(),
                    t["name"].as_str().unwrap_or("").into(),
                    path,
                ));
            }
        }
    }
    list
}
pub fn args(target: &(String, String, String, PathBuf), test: Option<&str>) -> Vec<String> {
    let (package, kind, name, _) = target;
    let mut a = vec![
        "cargo".into(),
        if test.is_some() { "test" } else { "run" }.into(),
        "-p".into(),
        package.clone(),
        format!("--{kind}"),
    ];
    if kind != "lib" {
        a.push(name.clone())
    }
    if let Some(filter) = test {
        if !filter.is_empty() {
            a.extend([
                "--".into(),
                filter.into(),
                "--exact".into(),
                "--nocapture".into(),
            ])
        }
    }
    a
}

#[derive(Default)]
pub(crate) struct Runner {
    pub task: Option<run::Task>,
    pub last: Vec<String>,
    pub log: String,
    pub input: String,
    pub metadata: Value,
    pub target: usize,
    pub test: String,
    pub extra: String,
    pub build_links: Vec<Location>,
    pub choice: usize,
}
impl Ide {
    pub(crate) fn launch(&mut self, args: Vec<String>) {
        let repeat = self.runner.last == args && self.plugins.last_task;
        self.start_task(args, repeat)
    }
    pub(crate) fn start_task(&mut self, args: Vec<String>, plugin: bool) {
        if !self.workspace.trusted {
            self.workspace.confirm = true;
            return;
        }
        if self.runner.task.is_some() {
            self.status = "Stop the running task first".into();
            return;
        }
        let save = plugin
            || args[0] == "cargo"
                && args.get(1).is_some_and(|s| {
                    matches!(
                        s.as_str(),
                        "build" | "check" | "clippy" | "test" | "run" | "doc"
                    )
                });
        if save && self.remote.session.is_some() && !self.remote_save(Some((args.clone(), plugin)))
        {
            return;
        }
        if save && self.remote.session.is_none() && !self.save_all() {
            return;
        }
        let Some(root) = self.workspace.root.clone() else {
            self.status = "Open a project first".into();
            return;
        };
        self.layout.panel = PanelTab::Output;
        self.layout.bottom = true;
        self.runner.log.clear();
        self.runner.build_links.clear();
        self.plugins.last_task = plugin;
        self.runner.last = args;
        match run::Task::start(&root, &self.runner.last) {
            Ok(t) => {
                self.runner.task = Some(t);
                self.status = "Running".into()
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    pub(crate) fn exec(&mut self, s: &str) {
        self.launch(s.split_whitespace().map(String::from).collect())
    }
}

impl Ide {
    pub fn poll_task(&mut self, root: &Path) {
        if let Some(task) = &mut self.runner.task {
            for _ in 0..500 {
                match task.rx.try_recv() {
                    Ok(line) => {
                        if let Ok(v) = serde_json::from_str::<Value>(&line) {
                            if v["packages"].is_array() {
                                self.runner.metadata = v;
                                self.runner.target = 0;
                                self.runner.log.push_str("Loaded workspace targets\n");
                                continue;
                            }
                            if let Some(msg) = v["message"]["rendered"].as_str() {
                                self.runner.log.push_str(msg);
                                for span in v["message"]["spans"].as_array().into_iter().flatten() {
                                    if let Some(file) = span["file_name"].as_str() {
                                        self.runner.build_links.push((
                                            root.join(file),
                                            span["line_start"]
                                                .as_u64()
                                                .unwrap_or(1)
                                                .saturating_sub(1)
                                                as usize,
                                            0,
                                            v["message"]["message"].as_str().unwrap_or("").into(),
                                        ))
                                    }
                                }
                                continue;
                            }
                        }
                        self.runner.log.push_str(&line);
                        self.runner.log.push('\n')
                    }
                    Err(TryRecvError::Disconnected) => {
                        if let Ok(Some(code)) = task.child.try_wait() {
                            if !code.success()
                                && self.runner.last.get(1).is_some_and(|arg| arg == "metadata")
                                && self.layout.panel == PanelTab::Output
                            {
                                self.layout.bottom = true;
                            }
                            let status = if task.stopped {
                                "Stopped"
                            } else if !code.success() {
                                "Failed"
                            } else if self.runner.log.contains("running 0 tests")
                                && !self.runner.log.contains("test ...")
                                && self.runner.last.iter().any(|s| s == "--exact")
                            {
                                "No matching test"
                            } else {
                                "Finished"
                            };
                            self.status =
                                format!("{status} · {:.2}s", task.start.elapsed().as_secs_f32());
                            self.runner.task = None;
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
}
