//! Background Git adapter. All commands are scoped to the trusted worktree.
use super::*;
#[path = "git_ui.rs"]
mod ui;
use icons::Icon;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    process::Stdio,
    sync::mpsc::{self, Receiver},
};
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    File(String, bool),
    Commit(String),
    History(String),
    Blame(String),
}
#[derive(Default)]
struct Snapshot {
    files: BTreeMap<String, [char; 2]>,
    head: String,
    branch: String,
    tracking: String,
    branches: Vec<String>,
    log: Vec<String>,
    stashes: Vec<String>,
    remotes: Vec<String>,
}
#[derive(Default)]
pub struct View {
    target: Option<Target>,
    text: String,
    hunks: Vec<usize>,
    partial: bool,
}
impl View {
    fn new(target: Target, text: String) -> Self {
        let mut hunks = vec![];
        let mut partial = false;
        if matches!(target, Target::File(..)) && !text.contains("GIT binary patch") {
            let mut offset = 0;
            for line in text.split_inclusive('\n') {
                if line.starts_with("@@ ") {
                    hunks.push(offset)
                }
                if line.starts_with("new file mode ") || line.starts_with("deleted file mode ") {
                    partial = true
                }
                offset += line.len();
            }
        }
        Self {
            target: Some(target),
            text,
            hunks,
            partial,
        }
    }
    fn patch(&self, index: usize) -> String {
        let start = self.hunks[index];
        let end = self
            .hunks
            .get(index + 1)
            .copied()
            .unwrap_or(self.text.len());
        format!("{}{}", &self.text[..self.hunks[0]], &self.text[start..end])
    }
}

#[derive(Default)]
struct Job {
    args: Vec<String>,
    input: Option<String>,
    target: Option<Target>,
    touches_worktree: bool,
    clear_message: bool,
}
impl Job {
    fn command(args: &[&str]) -> Self {
        Self {
            args: args.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }
    fn view(target: Target) -> Self {
        Self {
            target: Some(target),
            ..Default::default()
        }
    }
    fn worktree(args: &[&str]) -> Self {
        Self {
            touches_worktree: true,
            ..Self::command(args)
        }
    }
}
struct Reply {
    snapshot: Option<Snapshot>,
    view: Option<View>,
    message: String,
    reset: bool,
    changed: bool,
}
#[derive(Default)]
pub struct Git {
    pub focus: bool,
    pub view: Option<View>,
    tab: usize,
    repo: Snapshot,
    badges: BTreeMap<PathBuf, char>,
    message: String,
    amend: bool,
    query: String,
    new_branch: String,
    notice: String,
    failure: String,
    confirm: Option<(String, Job)>,
    updated: Option<Instant>,
    rx: Option<Receiver<Result<Reply>>>,
    remote: String,
}

fn execute(root: &Path, args: &[String], input: Option<&str>) -> Result<Vec<u8>> {
    let mut child = command("git", root)
        .args([
            "--no-pager",
            "--literal-pathspecs",
            "-c",
            "advice.detachedHead=false",
            "-c",
            "color.ui=false",
            "-c",
            "core.quotepath=false",
        ])
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Git · {e}"))?;
    let write = if let Some(data) = input {
        child.stdin.take().unwrap().write_all(data.as_bytes())
    } else {
        Ok(())
    };
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let msg = String::from_utf8_lossy(if output.stderr.is_empty() {
            &output.stdout
        } else {
            &output.stderr
        });
        return Err(msg.lines().take(10).collect::<Vec<_>>().join("\n"));
    }
    write.map_err(|e| e.to_string())?;
    Ok(output.stdout)
}
fn read(root: &Path, args: &[&str]) -> Result<String> {
    let bytes = execute(root, &Job::command(args).args, None)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
fn snapshot(root: &Path) -> Result<Snapshot> {
    let raw = execute(
        root,
        &Job::command(&[
            "status",
            "--porcelain=v1",
            "--branch",
            "--no-renames",
            "-z",
            "--untracked-files=all",
        ])
        .args,
        None,
    )?;
    let mut repo = Snapshot::default();
    for entry in raw.split(|b| *b == 0).filter(|r| r.len() > 3) {
        let Ok(path) = std::str::from_utf8(&entry[3..]) else {
            return Err("The repository contains a non-UTF-8 path.".into());
        };
        if entry.starts_with(b"## ") {
            repo.tracking = path.into();
            repo.branch = path
                .trim_start_matches("No commits yet on ")
                .split("...")
                .next()
                .unwrap_or_default()
                .to_string();
        } else {
            repo.files
                .insert(path.into(), [entry[0] as char, entry[1] as char]);
        }
    }
    let list = |args: &[&str]| {
        read(root, args)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    repo.head = read(root, &["rev-parse", "--verify", "HEAD"])
        .unwrap_or_default()
        .trim()
        .into();
    repo.log = list(&[
        "log",
        "-120",
        "--date=short",
        "--format=%h%x09%an%x09%ad%x09%s",
    ]);
    repo.branches = list(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"]);
    repo.remotes = list(&["remote"]);
    repo.stashes = list(&["stash", "list", "--format=%gd%x09%s"]);
    Ok(repo)
}

fn preview(root: &Path, target: Target, context: usize) -> Result<View> {
    let lines = format!("--unified={context}");
    let text = match &target {
        Target::File(path, staged) => {
            let mut args = vec![
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                &lines,
            ];
            if *staged {
                args.push("--cached")
            }
            args.extend(["--", path]);
            let mut text = String::from_utf8(execute(root, &Job::command(&args).args, None)?)
                .map_err(|_| "Cannot stage hunks from non-UTF-8 content.".to_string())?;
            if !staged
                && text.is_empty()
                && read(
                    root,
                    &["ls-files", "--others", "--exclude-standard", "--", path],
                )
                .is_ok_and(|s| !s.is_empty())
            {
                let p = root.join(path);
                if !p.is_symlink() && p.is_file() {
                    let mut buf = vec![];
                    fs::File::open(p)
                        .and_then(|f| f.take(1_000_000).read_to_end(&mut buf))
                        .map_err(|e| e.to_string())?;
                    if buf.contains(&0) {
                        text = "Binary file".into()
                    } else {
                        text = String::from("New file\n");
                        for line in String::from_utf8_lossy(&buf).lines() {
                            text.push('+');
                            text.push_str(line);
                            text.push('\n')
                        }
                    }
                }
            }
            text
        }
        Target::Commit(id) => read(
            root,
            &[
                "show",
                "--no-ext-diff",
                "--no-textconv",
                "--format=medium",
                &lines,
                id,
            ],
        )?,
        Target::History(path) => read(
            root,
            &[
                "log",
                "--follow",
                "--format=%h  %ad  %an  %s",
                "--date=short",
                "-150",
                "--",
                path,
            ],
        )?,
        Target::Blame(path) => read(root, &["blame", "--date=short", "--", path])?,
    };
    if text.len() > 4 * 1024 * 1024 {
        return Err("Diff exceeds 4 MiB. Narrow the selection.".into());
    }
    Ok(View::new(target, text))
}
fn perform(root: &Path, job: Job, context: usize) -> Result<Reply> {
    if !root.join(".git").exists() && job.args.first().map(String::as_str) != Some("init") {
        return Err("Open the root of a Git repository or initialize one here.".into());
    }
    if let Some(target) = job.target {
        return Ok(Reply {
            view: Some(preview(root, target, context)?),
            snapshot: None,
            message: String::new(),
            reset: false,
            changed: false,
        });
    }
    let message = if let Some(name) = job.args.first() {
        let output = execute(root, &job.args, job.input.as_deref())?;
        let line = String::from_utf8_lossy(&output)
            .lines()
            .next()
            .unwrap_or("")
            .to_owned();
        if line.is_empty() {
            format!("git {name} completed")
        } else {
            line
        }
    } else {
        String::new()
    };
    Ok(Reply {
        snapshot: Some(snapshot(root)?),
        view: None,
        message,
        reset: job.clear_message,
        changed: job.touches_worktree,
    })
}

impl Git {
    pub fn invalidate(&mut self) {
        self.updated = None;
    }
    pub fn badge(&self, p: &Path) -> Option<char> {
        self.badges.get(p).copied()
    }
    fn ask(&mut self, title: String, job: Job) {
        self.confirm = Some((title, job))
    }
    pub fn confirm_push(&mut self) {
        let b = &self.repo.branch;
        if self.remote.is_empty() || b.is_empty() || b.starts_with("HEAD ") {
            self.failure = "Select a local branch and remote first.".into();
            return;
        }
        self.ask(
            format!("Push local {b} to {}/{b} and set upstream?", self.remote),
            Job::command(&[
                "push",
                "--set-upstream",
                "--",
                &self.remote,
                &format!("refs/heads/{b}:refs/heads/{b}"),
            ]),
        );
    }
    fn refreshing(&self) -> bool {
        self.rx.is_some()
    }
}

impl Ide {
    pub fn toggle_git(&mut self) {
        if self.tree && self.side == 4 {
            self.tree = false
        } else {
            self.open_git(self.git.tab)
        }
    }
    pub fn open_git(&mut self, tab: usize) {
        self.tree = true;
        self.side = 4;
        self.git.tab = tab;
        self.git.invalidate();
    }
    fn git_start(&mut self, job: Job) {
        if !self.trusted {
            self.confirm = true;
            return;
        }
        if self.git.refreshing() {
            self.git.failure = "Wait for the running Git operation.".into();
            return;
        }
        if job.touches_worktree
            && (self.task.is_some() || self.docs.iter().any(|d| d.dirty() || d.conflict))
        {
            self.git.failure =
                "Save or resolve changed buffers and stop active tasks first.".into();
            return;
        }
        if job.args.first().is_some_and(|s| s == "apply") && self.docs.iter().any(|d|d.dirty() && matches!(self.git.view.as_ref().and_then(|v|v.target.as_ref()),Some(Target::File(p,false)) if self.root_path().join(p)==d.path)) {self.git.failure="Save this file before staging hunks.".into();return;}
        if job.args.first().is_some_and(|s| s == "add")
            && self.docs.iter().filter(|d| d.dirty()).any(|d| {
                job.args.len() == 2
                    || job
                        .args
                        .iter()
                        .skip(2)
                        .any(|p| self.root_path().join(p) == d.path)
            })
        {
            self.git.failure = "Save edited buffers before staging.".into();
            return;
        }
        let root = self.root_path().to_path_buf();
        let context = self.settings.values.git_context;
        let (tx, rx) = mpsc::channel();
        self.git.rx = Some(rx);
        self.git.failure.clear();
        if !job.args.is_empty() {
            self.git.notice.clear();
            self.git.view = None
        }
        std::thread::spawn(move || {
            let _ = tx.send(perform(&root, job, context));
        });
    }
    pub fn git_tick(&mut self, ctx: &Context) {
        if !self.trusted {
            return;
        }
        if let Some(rx) = &self.git.rx {
            ctx.request_repaint_after(Duration::from_millis(60));
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(_) => Err("Git worker stopped".into()),
            };
            self.git.rx = None;
            self.git.updated = Some(Instant::now());
            match result {
                Ok(reply) => {
                    if let Some(repo) = reply.snapshot {
                        self.git.badges = repo
                            .files
                            .iter()
                            .map(|(p, [x, y])| {
                                (self.root_path().join(p), if *y != ' ' { *y } else { *x })
                            })
                            .collect();
                        if !repo.remotes.contains(&self.git.remote) {
                            self.git.remote = repo
                                .remotes
                                .iter()
                                .find(|r| *r == "origin")
                                .or_else(|| repo.remotes.first())
                                .cloned()
                                .unwrap_or_default();
                        }
                        self.git.repo = repo;
                    }
                    if reply.reset {
                        self.git.message.clear();
                        self.git.amend = false
                    }
                    if !reply.message.is_empty() {
                        self.git.notice = reply.message;
                    }
                    if reply.view.is_some() {
                        self.git.view = reply.view
                    }
                    if reply.changed {
                        self.refresh_project();
                        self.branch = read_branch(self.root_path());
                        self.tick = Instant::now() - Duration::from_secs(3);
                        self.hits.clear();
                        self.preview.clear();
                        self.metadata = Value::Null;
                    }
                }
                Err(e) => self.git.failure = e,
            }
        }
        let visible = self.tree && self.side == 4;
        if self.git.confirm.is_none()
            && self.root_path().join(".git").exists()
            && (visible || self.settings.values.git_badges)
            && (self.git.updated.is_none()
                || self.settings.values.git_refresh
                    && self
                        .git
                        .updated
                        .is_some_and(|t| t.elapsed().as_secs() >= if visible { 6 } else { 20 })
                    && self.git.failure.is_empty())
        {
            self.git_start(Job::default())
        }
    }
}

#[cfg(test)]
impl Git {
    pub fn sample(&mut self) {
        self.updated = Some(Instant::now());
        self.repo.tracking = "main...origin/main".into();
        let path = "src/main.rs".to_owned();
        self.repo.files.insert(path.clone(), [' ', 'M']);
        self.repo.files.insert("Cargo.toml".into(), ['M', ' ']);
        self.view=Some(View::new(Target::File(path,false),"diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    run();\n+    run_editor();\n }\n".into()));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stage_and_reverse_hunks_then_push_to_local_remote() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| read(root, args).unwrap();
        run(&["init", "-b", "main"]);
        for (k, v) in [
            ("user.name", "Forge Tests"),
            ("user.email", "forge@example.invalid"),
            ("commit.gpgSign", "false"),
            ("core.autocrlf", "false"),
        ] {
            run(&["config", k, v]);
        }
        let path = "demo [1].txt";
        let original = (0..25).map(|i| format!("line {i}\n")).collect::<String>();
        fs::write(root.join(path), &original).unwrap();
        let apply = |job: Job| execute(root, &job.args, job.input.as_deref()).unwrap();
        apply(ui::file_job(path, false, true));
        apply(ui::file_job(path, true, true));
        assert_eq!(snapshot(root).unwrap().files[path], ['?', '?']);
        apply(ui::file_job(path, false, true));
        run(&["commit", "-m", "initial"]);
        let first = original.replace("line 0\n", "first\n");
        fs::write(root.join(path), first.replace("line 24\n", "last\n")).unwrap();
        let diff = |staged| preview(root, Target::File(path.into(), staged), 3).unwrap();
        let view = diff(false);
        assert_eq!(view.hunks.len(), 2);
        apply(ui::hunk_job(&view, 0, false));
        assert_eq!(run(&["show", &format!(":{path}")]), first);
        assert_eq!(snapshot(root).unwrap().files[path], ['M', 'M']);
        apply(ui::hunk_job(&diff(true), 0, true));
        assert!(diff(true).text.is_empty());
        apply(ui::hunk_job(&view, 0, false));
        perform(root, Job::command(&["commit", "-m", "first edit"]), 3).unwrap();
        assert_eq!(run(&["show", &format!("HEAD:{path}")]), first);
        assert!(diff(false).text.contains("+last"));
        let remote = tempfile::tempdir().unwrap();
        run(&["init", "--bare", remote.path().to_str().unwrap()]);
        run(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
        let mut g = Git {
            repo: snapshot(root).unwrap(),
            remote: "origin".into(),
            ..Default::default()
        };
        g.confirm_push();
        apply(g.confirm.unwrap().1);
        assert_eq!(
            run(&["rev-parse", "origin/main"]),
            run(&["rev-parse", "HEAD"])
        );
    }
}
