//! One local window per connection. Only file requests and tool streams cross SSH.
use super::*;
use remote::{quoted, Target};
use sha2::{Digest, Sha256};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, Sender},
        OnceLock,
    },
};

// Each --forge-client process owns a single target, also used by Git worker threads.
static TARGET: OnceLock<Target> = OnceLock::new();
static GIT: AtomicBool = AtomicBool::new(false);
pub fn active() -> bool {
    TARGET.get().is_some()
}
pub fn mark_git_repo() {
    GIT.store(true, Ordering::Relaxed);
}
pub fn preview(name: &str) -> io::Result<Vec<u8>> {
    let t = TARGET.get().ok_or(io::ErrorKind::NotConnected)?;
    let mut c = Connection::start(t)?;
    let (header, data) = c.call(&json!(["preview", t.project, name]), vec![])?;
    if header[0] != "file" {
        return Err(io::Error::other(header[1].to_string()));
    }
    Ok(data)
}
pub fn git_repo(root: &Path) -> bool {
    if active() {
        GIT.load(Ordering::Relaxed)
    } else {
        root.join(".git").exists()
    }
}
pub fn unix(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}
fn relative(root: &Path, p: &Path) -> String {
    unix(p.strip_prefix(root).expect("workspace path"))
}

fn shell_script(root: &Path) -> String {
    // SSH sends one command. Keep it on one line for Windows command builders.
    // Bash startup files may open a server menu or change the project directory.
    format!(
        concat!(
            r#"cd {} || exit 1; export PATH="$HOME/.cargo/bin:$PATH"; "#,
            r#"shell="$SHELL"; "#,
            r#"if [ ! -f "$shell" ] || [ ! -x "$shell" ]; then "#,
            r#"shell=$(command -v bash || command -v sh || command -v ash) || "#,
            r#"{{ echo 'No interactive shell found' >&2; exit 127; }}; fi; "#,
            r#"case "$shell" in bash|*/bash) exec "$shell" --norc -i ;; "#,
            r#"*) exec "$shell" -i ;; esac"#
        ),
        quoted(&unix(root))
    )
}
#[cfg(all(test, unix))]
#[test]
fn shell_preserves_project_directory() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("project's files");
    fs::create_dir(&project).unwrap();
    fs::write(home.path().join(".bashrc"), "cd /; exit 43").unwrap();
    for shell in ["/bin/bash", "/missing/shell"] {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(shell_script(&project))
            .env("SHELL", shell)
            .env("HOME", home.path())
            .env("PROJECT", &project)
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                br#"test "$PWD" = "$PROJECT"
exit $?
"#,
            )
            .unwrap();
        assert!(child.wait().unwrap().success());
    }
}

pub fn shell(root: &Path) -> io::Result<Command> {
    TARGET
        .get()
        .ok_or(io::ErrorKind::NotConnected)?
        .prepare(&shell_script(root), true)
        .map_err(io::Error::other)
}

pub fn tool(
    root: &Path,
    argv: &[String],
    env: &[(String, String)],
    tty: bool,
) -> io::Result<Command> {
    let Some(t) = TARGET.get() else {
        let mut c = command(&argv[0], root);
        c.args(&argv[1..]);
        for (k, v) in env {
            c.env(k, v);
        }
        return Ok(c);
    };
    remote_command(t, root, argv, env, tty)
}
fn remote_command(
    t: &Target,
    root: &Path,
    argv: &[String],
    env: &[(String, String)],
    tty: bool,
) -> io::Result<Command> {
    let mut script = format!(
        "cd {} && export PATH=\"$HOME/.cargo/bin:$PATH\" && ",
        quoted(&unix(root))
    );
    if argv[0] == "python" {
        script.push_str("if command -v python >/dev/null; then py=python; else py=python3; fi && ");
    }
    script.push_str("exec env");
    for (k, v) in env {
        script.push(' ');
        script.push_str(&quoted(&format!("{k}={v}")));
    }
    for (i, a) in argv.iter().enumerate() {
        script.push(' ');
        if i == 0 && a == "python" {
            script.push_str("\"$py\"")
        } else {
            script.push_str(&quoted(a))
        }
    }
    t.prepare(&script, tty).map_err(io::Error::other)
}

fn connection_error(err: &str) -> io::Error {
    let reason = if err.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        "SSH host key changed. Verify the new fingerprint with the administrator before updating known_hosts."
    } else if err.contains("Host key verification failed") {
        "SSH host key was not accepted. Check the fingerprint and reconnect."
    } else if err.contains("Permission denied") {
        "SSH authentication failed. Check the username and credentials."
    } else {
        "Remote connection failed."
    };
    io::Error::other(format!("{reason}\n{}", err.trim()))
}
struct Connection {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Connection {
    fn start(t: &Target) -> io::Result<Self> {
        let mut child = t
            .connect("exec python3 -I -B -u -c 'import sys;exec(sys.stdin.buffer.readline())'")
            .map_err(io::Error::other)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut conn = Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        if let Err(e) = writeln!(
            conn.input,
            "exec({})",
            serde_json::to_string(include_str!("remote_fs.py"))?
        ) {
            return Err(conn.diagnose(e));
        }
        Ok(conn)
    }
    fn diagnose(&mut self, fallback: io::Error) -> io::Error {
        let mut err = String::new();
        if let Some(stderr) = self.child.stderr.take() {
            let _ = stderr.take(8192).read_to_string(&mut err);
        }
        if err.trim().is_empty() {
            fallback
        } else {
            connection_error(&err)
        }
    }
    fn call(&mut self, req: &Value, mut data: Vec<u8>) -> io::Result<(Value, Vec<u8>)> {
        if let Err(e) = writeln!(self.input, "{req}")
            .and_then(|_| self.input.write_all(&data))
            .and_then(|_| self.input.flush())
        {
            return Err(self.diagnose(e));
        }
        let mut line = String::new();
        if (&mut self.output).take(32 << 20).read_line(&mut line)? == 0 {
            return Err(self.diagnose(io::Error::other("Remote connection closed before a reply")));
        }
        let reply: Value = serde_json::from_str(&line)?;
        if reply[0] == "file" {
            let n = reply[1]
                .as_u64()
                .filter(|n| *n <= 8 << 20)
                .ok_or(io::ErrorKind::InvalidData)?;
            data.resize(n as usize, 0);
            self.output.read_exact(&mut data)?;
        }
        Ok((reply, data))
    }
}
struct Reply {
    request: Value,
    result: Value,
    data: Vec<u8>,
}
type Task = (Vec<String>, bool);
pub struct Session {
    tx: Sender<(Value, Vec<u8>)>,
    rx: Receiver<io::Result<Reply>>,
    saving: usize,
    checking: bool,
    failed: bool,
    pub edit: Option<Value>,
    run: Option<Task>,
    pub conflicts: std::collections::HashMap<PathBuf, Vec<u8>>,
}
impl Session {
    fn start(ctx: Context, target: Target) -> Self {
        let (tx, requests) = channel();
        let (results, rx) = channel();
        std::thread::spawn(move || {
            let process = || -> io::Result<()> {
                let mut conn = Connection::start(&target)?;
                for (request, data) in requests {
                    let (result, data) = conn.call(&request, data)?;
                    if results
                        .send(Ok(Reply {
                            request,
                            result,
                            data,
                        }))
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
                Ok(())
            };
            if let Err(e) = process() {
                let _ = results.send(Err(e));
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            saving: 0,
            checking: false,
            failed: false,
            edit: None,
            run: None,
            conflicts: Default::default(),
        }
    }
    pub fn request(&self, req: Value) {
        let _ = self.tx.send((req, vec![]));
    }
    pub fn busy(&self) -> bool {
        self.saving > 0
    }
}
pub struct Client {
    ide: Ide,
    target: Target,
    missing: bool,
    error: Option<String>,
    closing: bool,
}
impl Client {
    pub fn start(ctx: Context) -> io::Result<Self> {
        let target: Target = serde_json::from_reader(io::stdin().lock())?;
        let mut ide = Ide::start(data_dir());
        ide.session.recents.clear();
        ide.plugins = plugins::Plugins::start(std::env::current_exe()?.with_file_name("plugins"));
        let session = Session::start(ctx, target.clone());
        session.request(json!(["open", target.project]));

        ide.remote.session = Some(session);
        Ok(Self {
            ide,
            target,
            missing: false,
            error: None,
            closing: false,
        })
    }
}
impl eframe::App for Client {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let ide = &mut self.ide;
        while let Ok(reply) = ide.remote.session.as_ref().unwrap().rx.try_recv() {
            match reply {
                Ok(r) if ide.workspace.root.is_none() && r.result[0] == "error" => {
                    self.missing = r.result[2] == true;
                    self.error = Some(
                        r.result[1]
                            .as_str()
                            .unwrap_or("Cannot open remote folder")
                            .to_owned(),
                    )
                }
                Ok(r) => {
                    if ide.workspace.root.is_none() && r.result[0] == "tree" {
                        TARGET.get_or_init(|| self.target.clone());
                    }
                    ide.remote_reply(r)
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    ide.remote.session.as_mut().unwrap().saving = 0;
                }
            }
        }
        if ide.workspace.root.is_none() {
            CentralPanel::default().show(ctx, |ui| {
                ui.label(
                    self.error
                        .as_deref()
                        .unwrap_or("Loading remote file list..."),
                );
                if self.error.is_some() {
                    ui.label("Remote project folder");
                    if ui
                        .add(TextEdit::singleline(&mut self.target.project).desired_width(400.))
                        .changed()
                    {
                        self.missing = false;
                    }
                    let retry = ui.button("Retry connection").clicked();
                    let create = self.missing
                        && ui
                            .button("Create this folder on the server and open it")
                            .clicked();
                    if retry || create {
                        match self.target.validate() {
                            Ok(()) => {
                                let session = Session::start(ctx.clone(), self.target.clone());
                                session.request(json!([
                                    if create { "create" } else { "open" },
                                    self.target.project
                                ]));
                                ide.remote.session = Some(session);
                                self.missing = false;
                                self.error = None;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                if ui.button("Close").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
            return;
        }
        if ide.session.close_requested || ctx.input(|i| i.viewport().close_requested()) {
            ide.session.close_requested = false;
            if ide.tabs.docs.iter().any(Doc::dirty) || ide.remote.session.as_ref().unwrap().busy() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.closing = true;
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }
        if ide.workspace.tick.elapsed() > Duration::from_secs(3)
            && self.error.is_none()
            && !ide.tabs.docs.is_empty()
        {
            let root = ide.root_path().to_owned();
            let s = ide.remote.session.as_mut().unwrap();
            if !s.checking && !s.busy() {
                let paths = ide
                    .tabs
                    .docs
                    .iter()
                    .filter(|d| !d.conflict)
                    .map(|d| relative(&root, &d.path))
                    .collect::<Vec<_>>();
                s.request(json!(["check", paths]));
                s.checking = true;
                ide.workspace.tick = Instant::now();
            }
        }
        ide.draw(ctx);
        ide.remote.show(ctx);
        if let Some(e) = &self.error {
            Window::new("Disconnected").show(ctx, |ui| {
                ui.label(e);
            });
        }
        if self.closing {
            Window::new("Unsaved remote files").show(ctx, |ui| {
                ui.label("Changes only exist in memory until saved.");
                if ui.button("Keep editing").clicked() {
                    self.closing = false;
                }
                if !ide.remote.session.as_ref().unwrap().busy()
                    && ui.button("Discard and close").clicked()
                {
                    for d in &mut ide.tabs.docs {
                        d.text.clone_from(&d.base);
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
        }
    }
}

impl Ide {
    pub fn remote_read(&self, p: &Path, line: usize, col: usize, mode: &str) {
        if let Some(s) = &self.remote.session {
            if p.starts_with(self.root_path()) {
                s.request(json!([
                    "read",
                    relative(self.root_path(), p),
                    line,
                    col,
                    mode
                ]));
            }
        }
    }
    pub fn remote_save(&mut self, run: Option<Task>) -> bool {
        let root = self.root_path().to_owned();
        let s = self.remote.session.as_mut().unwrap();
        if s.busy() {
            self.status = "Save already pending".into();
            return false;
        }
        if self
            .tabs
            .docs
            .iter()
            .any(|d| d.dirty() && (d.readonly || d.conflict))
        {
            self.status = "Resolve conflicts before saving".into();
            return false;
        }
        s.failed = false;
        for d in self.tabs.docs.iter().filter(|d| d.dirty()) {
            let bytes = d.encoded();
            let req = json!([
                "save",
                relative(&root, &d.path),
                format!("{:x}", Sha256::digest(&d.raw)),
                bytes.len()
            ]);
            if s.tx.send((req, bytes)).is_err() {
                self.status = "Disconnected".into();
                return false;
            }
            s.saving += 1;
        }
        if s.busy() {
            s.run = run;
            self.status = "Saving on server...".into();
            false
        } else {
            true
        }
    }
    fn remote_reply(&mut self, r: Reply) {
        let q = r.request;
        let v = r.result;
        if q[0] == "save" {
            let p = self.root_path().join(q[1].as_str().unwrap());
            let s = self.remote.session.as_mut().unwrap();
            s.saving -= 1;
            if v[0] == "saved" {
                if let Some(d) = self.tabs.docs.iter_mut().find(|d| d.path == p) {
                    let saved = Doc::from_bytes(&p, r.data);
                    d.base = saved.text;
                    d.raw = saved.raw;
                }
                if !s.busy() && !s.failed {
                    self.status = "Saved on server".into();
                    if let Some((args, plugin)) = s.run.take() {
                        self.start_task(args, plugin);
                    }
                }
            } else {
                s.run = None;
                s.failed = true;
                self.status = v[1].to_string();
                if let Some(d) = self.tabs.docs.iter_mut().find(|d| d.path == p) {
                    d.conflict = true;
                }
                self.remote_read(&p, 0, 0, "conflict");
            }
            return;
        }
        if q[0] == "check" {
            self.remote.session.as_mut().unwrap().checking = false;
        }
        match v[0].as_str() {
            Some("changed") => {
                if !self.remote.session.as_ref().unwrap().busy() {
                    for n in v[1].as_array().unwrap().iter().filter_map(Value::as_str) {
                        let p = self.root_path().join(n);
                        if self.tabs.docs.iter().any(|d| d.path == p) {
                            self.remote_read(&p, 0, 0, "refresh");
                        }
                    }
                }
            }
            Some("tree") => {
                let root = PathBuf::from(v[1].as_str().unwrap());
                self.workspace.root = Some(root.clone());
                self.workspace.files.clear();
                self.project.empty.clear();
                for name in v[2].as_array().unwrap().iter().filter_map(Value::as_str) {
                    if name.contains('\\')
                        || name.starts_with('/')
                        || name.split('/').any(|c| c == ".." || c.contains(':'))
                    {
                        continue;
                    }
                    if name.ends_with('/') {
                        self.project
                            .empty
                            .push(root.join(name.trim_end_matches('/')))
                    } else {
                        self.workspace.files.push(root.join(name))
                    }
                }
                self.workspace.files.sort();
                GIT.store(v[3] == true, Ordering::Relaxed);
                self.status = format!("Remote · {} files", self.workspace.files.len());

                if q[0] == "new" && q[2] == false {
                    self.open(root.join(q[1].as_str().unwrap()), 0);
                }
                if q[0] == "move" {
                    let old = root.join(q[1].as_str().unwrap());
                    let new = root.join(q[2].as_str().unwrap());
                    for doc in &mut self.tabs.docs {
                        if let Ok(rest) = doc.path.strip_prefix(&old) {
                            doc.path = if rest.as_os_str().is_empty() {
                                new.clone()
                            } else {
                                new.join(rest)
                            };
                        }
                    }
                }
            }
            Some("file") => {
                let path = self.root_path().join(q[1].as_str().unwrap());
                if q[4] == "peek" {
                    let line = q[2].as_u64().unwrap() as usize;
                    let snippet = String::from_utf8_lossy(&r.data)
                        .lines()
                        .enumerate()
                        .skip(line.saturating_sub(2))
                        .take(19)
                        .map(|(i, l)| format!("{:>4}  {}", i + 1, l))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.nav.peek = Some((
                        (path, line, q[3].as_u64().unwrap() as usize, String::new()),
                        snippet,
                    ));
                    return;
                }
                if q[4] == "refresh" {
                    let Some(d) = self.tabs.docs.iter_mut().find(|d| d.path == path) else {
                        return;
                    };
                    if r.data == d.raw {
                        return;
                    }
                    if d.dirty() || !self.settings.values.auto_reload {
                        d.conflict = true;
                    } else {
                        let cursor = d.cursor;
                        *d = Doc::from_bytes(&path, r.data);
                        d.jump = Some(cursor);
                        return;
                    }
                }
                if q[4] == "conflict" || q[4] == "refresh" {
                    if !self.tabs.docs.iter().any(|d| d.path == path) {
                        return;
                    }
                    self.remote
                        .session
                        .as_mut()
                        .unwrap()
                        .conflicts
                        .insert(path, r.data);
                    return;
                }
                if !self.tabs.docs.iter().any(|d| d.path == path) {
                    self.tabs.docs.push(Doc::from_bytes(&path, r.data));
                    self.tabs.closed_tabs.retain(|(p, _)| p != &path);
                }
                if q[4] == "edit" {
                    if let Some(edit) = self.remote.session.as_mut().unwrap().edit.take() {
                        self.preview_edit(&edit);
                    }
                    return;
                }
                let line = q[2].as_u64().unwrap() as usize;
                let col = q[3].as_u64().unwrap() as usize;
                if q[4] == "run" {
                    let i = self.tabs.docs.iter().position(|d| d.path == path).unwrap();
                    self.activate_tab(i);
                    if self.language().is_some_and(|l| l.language == "python") {
                        self.plugin_command(0);
                    }
                } else if q[4] == "offset" {
                    let i = self.tabs.docs.iter().position(|d| d.path == path).unwrap();
                    self.activate_tab(i);
                    self.tabs.docs[i].cursor = line.min(self.tabs.docs[i].text.chars().count());
                    self.tabs.docs[i].jump = Some(self.tabs.docs[i].cursor);
                } else {
                    self.go_to(path, line, col);
                }
            }
            Some("hits") => {
                if q[1] != self.search.query {
                    return;
                }
                for entry in v[1].as_array().unwrap() {
                    if self.language.hits.len() >= 1000 {
                        break;
                    }
                    self.language.hits.push((
                        self.root_path().join(entry[0].as_str().unwrap()),
                        entry[1].as_u64().unwrap() as usize,
                        entry[2].as_u64().unwrap() as usize,
                        entry[3].as_str().unwrap().into(),
                    ));
                }
                self.status = format!("{} matches", self.language.hits.len());
            }
            _ => self.status = v[1].to_string(),
        }
    }
}
#[cfg(all(test, windows))]
pub fn probe(t: Target) {
    let tmp = t
        .prepare("mktemp -d /tmp/forge-rpc.XXXXXXXX", false)
        .unwrap()
        .output()
        .unwrap();
    let root = String::from_utf8(tmp.stdout).unwrap();
    let root = root.trim();
    assert!(root.starts_with("/tmp/forge-rpc.") && !root[5..].contains('/'));
    let echo = remote_command(
        &t,
        Path::new(root),
        &["printf".into(), "%s".into(), "test ' $HOME".into()],
        &[],
        false,
    )
    .unwrap()
    .output()
    .unwrap();
    assert_eq!(echo.stdout, b"test ' $HOME");
    let mut conn = Connection::start(&t).unwrap();
    let missing = format!("{root}/missing");
    let (err, _) = conn.call(&json!(["open", missing]), vec![]).unwrap();
    assert_eq!(err[2], true);
    let (tree, data) = conn.call(&json!(["open", root]), vec![]).unwrap();
    assert_eq!(tree[0], "tree", "{tree}");
    assert!(data.is_empty());
    let file = "sample file.rs";
    let (tree, data) = conn.call(&json!(["new", file, false]), vec![]).unwrap();
    assert_eq!(tree[2], json!([file]));
    assert!(data.is_empty());
    let content = b"fn main() {}\r\n";
    let req = json!([
        "save",
        file,
        format!("{:x}", Sha256::digest([])),
        content.len()
    ]);
    assert_eq!(conn.call(&req, content.to_vec()).unwrap().0[0], "saved");
    assert_eq!(
        conn.call(&req, vec![0; content.len()]).unwrap().0[0],
        "error"
    );
    let (header, bytes) = conn.call(&json!(["read", file]), vec![]).unwrap();
    assert_eq!(header[0], "file");
    assert_eq!(bytes, content);
    let result = conn
        .call(&json!(["search", "main", false, true, null, []]), vec![])
        .unwrap()
        .0;
    assert_eq!(result[1][0][0], file);
    assert_eq!(
        conn.call(&json!(["read", "../outside"]), vec![]).unwrap().0[0],
        "error"
    );
    drop(conn);
    assert!(t
        .prepare(
            &format!(
                "cd {} && rm -- 'sample file.rs' && cd / && rmdir {}",
                quoted(root),
                quoted(root)
            ),
            false
        )
        .unwrap()
        .status()
        .unwrap()
        .success());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_drafts_stay_in_memory_until_server_acknowledges_save() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, requests) = channel();
        let (_, rx) = channel();
        let mut ide = Ide::start(dir.path().to_owned());
        ide.remote.session = Some(Session {
            tx,
            rx,
            saving: 0,
            checking: false,
            failed: false,
            run: None,
            edit: None,
            conflicts: Default::default(),
        });
        ide.remote_reply(Reply {
            request: json!(["open", "/repo"]),
            result: json!(["tree", "/repo", ["Cargo.toml", "sample.rs"], false]),
            data: vec![],
        });
        assert!(ide.tabs.docs.is_empty());
        assert!(requests.try_recv().is_err());
        ide.open(PathBuf::from("/repo/sample.rs"), 0);
        let (request, _) = requests.recv().unwrap();
        assert_eq!(request[0], "read");
        ide.remote_reply(Reply {
            request,
            result: json!(["file", 3]),
            data: b"a\r\n".to_vec(),
        });
        ide.tabs.docs[0].text = "b\n".into();
        ide.save_all();
        let (request, data) = requests.recv().unwrap();
        assert_eq!(data, b"b\r\n");
        assert!(ide.tabs.docs[0].dirty());
        ide.tabs.docs[0].text = "c\n".into();
        ide.remote_reply(Reply {
            request,
            result: json!(["saved"]),
            data,
        });
        assert_eq!(ide.tabs.docs[0].base, "b\n");
        assert_eq!(ide.tabs.docs[0].text, "c\n");
        drop(ide);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
