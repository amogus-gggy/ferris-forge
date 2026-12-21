use super::*;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};

pub fn uri(p: &Path) -> String {
    url::Url::from_file_path(p).unwrap().into()
}
pub fn path(s: &str) -> Option<PathBuf> {
    url::Url::parse(s)
        .ok()?
        .to_file_path()
        .ok()?
        .canonicalize()
        .ok()
}
pub struct Server {
    config: plugins::Info,
    child: Child,
    input: ChildStdin,
    pub rx: Receiver<Value>,
    id: u64,
    opened: HashMap<String, String>,
    pub diagnostics: HashMap<PathBuf, Vec<(usize, String)>>,
    pub synced: Instant,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn read(mut r: impl BufRead, tx: Sender<Value>) -> io::Result<()> {
    loop {
        let mut len = None;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length:") {
                len = n.trim().parse::<usize>().ok()
            }
        }
        let mut data = vec![
            0;
            len.filter(|n| *n <= 64 * 1024 * 1024)
                .ok_or(io::ErrorKind::InvalidData)?
        ];
        r.read_exact(&mut data)?;
        if tx.send(serde_json::from_slice(&data)?).is_err() {
            return Ok(());
        }
    }
}
impl Server {
    pub fn start(root: &Path, config: plugins::Info, dir: &Path) -> io::Result<Self> {
        let mut cmd = command(&config.server[0], root);
        for (key, relative) in &config.server_paths {
            let path = dir.join(relative);
            if path.is_dir() {
                cmd.env(key, path);
            }
        }
        let mut child = cmd
            .args(&config.server[1..])
            .envs(&config.server_env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (tx, rx) = channel();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            let _ = read(BufReader::new(stdout), tx);
        });
        let mut server = Self {
            config,
            input: child.stdin.take().unwrap(),
            child,
            rx,
            id: 0,
            opened: HashMap::new(),
            diagnostics: HashMap::new(),
            synced: Instant::now(),
        };
        let options = if server.config.options.is_object() {
            server.config.options.clone()
        } else {
            json!({})
        };
        server.request("initialize",json!({
            "processId":std::process::id(),
            "rootUri":uri(root),
            "capabilities":{
                "workspace":{"workspaceEdit":{"documentChanges":false}},
                "textDocument":{
                    "codeAction":{"codeActionLiteralSupport":{"codeActionKind":{
                        "valueSet":["","quickfix","refactor","refactor.extract","refactor.inline","refactor.rewrite","source"]
                    }}},
                    "definition":{"linkSupport":true},
                    "implementation":{"linkSupport":true},
                    "typeDefinition":{"linkSupport":true},
                    "hover":{"contentFormat":["plaintext"]}
                }
            },
            "initializationOptions":options
        }))?;
        Ok(server)
    }
    fn send(&mut self, msg: Value) -> io::Result<()> {
        let s = msg.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{}", s.len(), s)?;
        self.input.flush()
    }
    pub fn request(&mut self, method: &str, params: Value) -> io::Result<u64> {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))?;
        Ok(self.id)
    }
    fn notify(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
    }
    pub fn handle(&mut self, m: &Value) -> io::Result<()> {
        if m["method"] == "textDocument/publishDiagnostics" {
            if let Some(p) = m["params"]["uri"].as_str().and_then(path) {
                let issues = m["params"]["diagnostics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|issue| {
                        Some((
                            issue["range"]["start"]["line"].as_u64()? as usize,
                            issue["message"].as_str()?.to_owned(),
                        ))
                    })
                    .collect();
                self.diagnostics.insert(p, issues);
            }
        }
        if m["id"] == 1 && m["result"].is_object() {
            self.notify("initialized", json!({}))?
        }
        if m["method"].is_string() && !m["id"].is_null() {
            self.send(json!({"jsonrpc":"2.0","id":m["id"],"result":null}))?
        }
        Ok(())
    }
    pub fn sync(&mut self, docs: &[Doc]) -> io::Result<()> {
        self.synced = Instant::now();
        for u in self.opened.keys().cloned().collect::<Vec<_>>() {
            if !docs.iter().any(|d| uri(&d.path) == u) {
                self.notify("textDocument/didClose", json!({"textDocument":{"uri":u}}))?;
                self.opened.remove(&u);
            }
        }
        for d in docs {
            if !d
                .path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|x| {
                    self.config
                        .extensions
                        .iter()
                        .any(|e| e.eq_ignore_ascii_case(x))
                })
            {
                continue;
            }
            let u = uri(&d.path);
            if let Some(old) = self.opened.get(&u) {
                if old == &d.text {
                    continue;
                }
                self.id += 1;
                self.notify("textDocument/didChange",json!({"textDocument":{"uri":u,"version":self.id},"contentChanges":[{"text":d.text}]}))?;
            } else {
                self.notify(
                    "textDocument/didOpen",
                    json!({"textDocument":{"uri":u,"languageId":self.config.language,"version":0,"text":d.text}}),
                )?;
            }
            self.opened.insert(u, d.text.clone());
        }
        Ok(())
    }
}
