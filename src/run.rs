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
