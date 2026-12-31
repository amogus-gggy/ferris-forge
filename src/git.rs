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

#[path = "../plugins/git/src/protocol.rs"]
mod protocol;
use protocol::{Operation, Snapshot, Target};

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
    op: Operation,
    input: Option<String>,
}
impl Job {
    fn new(op: Operation) -> Self {
        Self { op, input: None }
    }
    fn view(target: Target) -> Self {
        Self::new(Operation::View(target))
    }
    fn touches_worktree(&self) -> bool {
        matches!(
            self.op,
            Operation::Switch(..)
                | Operation::Pull(..)
                | Operation::Stash
                | Operation::ApplyStash(_)
        )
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
    let mut argv: Vec<String> = [
        "git",
        "--no-pager",
        "--literal-pathspecs",
        "-c",
        "advice.detachedHead=false",
        "-c",
        "color.ui=false",
        "-c",
        "core.quotepath=false",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    argv.extend_from_slice(args);
    let mut child = transport::tool(
        root,
        &argv,
        &[
            ("LC_ALL".into(), "C".into()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GCM_INTERACTIVE".into(), "never".into()),
        ],
        false,
    )
    .map_err(|e| e.to_string())?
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
fn plan(provider: &wasm::Guest, op: &Operation, context: usize) -> Result<Vec<Vec<String>>> {
    use Operation::*;
    let commands: Vec<Vec<String>> = provider
        .lock()
        .map_err(|_| "Git plugin stopped")?
        .request("forge_git_plan_v2", &(op, context))?;
    // The host chooses the executable, cwd and allowed operation. In particular
    // refreshes, badge updates and previews can never request a push or commit.
    let verbs: &[&str] = match op {
        Refresh => &[
            "status",
            "rev-parse",
            "log",
            "for-each-ref",
            "remote",
            "stash",
        ],
        View(Target::File(_, false)) => &["diff", "ls-files"],
        View(Target::File(_, true) | Target::ProjectDiff(_)) | Check => &["diff"],
        View(Target::Commit(_)) => &["show"],
        View(Target::History(_) | Target::ProjectHistory(_)) => &["log"],
        View(Target::Blame(_)) => &["blame"],
        Init => &["init"],
        Stage(_) => &["add"],
        Unstage(_, true) => &["rm"],
        Unstage(_, false) => &["restore"],
        Hunk(_) => &["apply"],
        Commit(_) => &["commit"],
        Switch(..) => &["switch"],
        Fetch(_) => &["fetch"],
        Pull(..) => &["pull"],
        Push(..) => &["push"],
        Stash | ApplyStash(_) => &["stash"],
    };
    if commands.len() != verbs.len()
        || commands.iter().zip(verbs).any(|(args, verb)| {
            args.first().map(String::as_str) != Some(*verb)
                || args.len() > 32
                || args.iter().any(|a| a.contains('\0'))
        })
    {
        return Err("Unexpected Git command plan".into());
    }
    if matches!(op, Refresh)
        && (commands[4].len() != 1 || commands[5].get(1).map(String::as_str) != Some("list"))
    {
        return Err("Expected read-only Git queries".into());
    }
    Ok(commands)
}
fn snapshot(root: &Path, provider: &wasm::Guest) -> Result<Snapshot> {
    let queries = plan(provider, &Operation::Refresh, 0)?;
    let mut results = <[String; 6]>::default();
    for (i, args) in queries.iter().enumerate() {
        let bytes = execute(root, args, None);
        results[i] = if i == 0 {
            String::from_utf8(bytes?).map_err(|_| "The repository contains a non-UTF-8 path.")?
        } else {
            // An unborn repository has no HEAD or history yet.
            String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
        };
    }
    provider
        .lock()
        .map_err(|_| "Git plugin stopped")?
        .request("forge_git_status_v2", &results)
}
fn preview(root: &Path, target: Target, commands: &[Vec<String>]) -> Result<View> {
    let bytes = execute(root, &commands[0], None)?;
    let mut text = if let Target::File(..) = target {
        String::from_utf8(bytes).map_err(|_| "Cannot stage hunks from non-UTF-8 content.")?
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    if let Target::File(path, false) = &target {
        if text.is_empty() && execute(root, &commands[1], None).is_ok_and(|s| !s.is_empty()) {
            let p = root.join(path);
            if transport::active()
                || (!p.is_symlink()
                    && p.is_file()
                    && p.canonicalize().is_ok_and(|p| p.starts_with(root)))
            {
                let mut buf = vec![];
                if transport::active() {
                    buf = transport::preview(path).map_err(|e| e.to_string())?;
                    buf.truncate(1_000_000);
                } else {
                    fs::File::open(p)
                        .and_then(|f| f.take(1_000_000).read_to_end(&mut buf))
                        .map_err(|e| e.to_string())?;
                }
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
    }
    if text.len() > 4 * 1024 * 1024 {
        return Err("Diff exceeds 4 MiB. Narrow the selection.".into());
    }
    Ok(View::new(target, text))
}
fn perform(root: &Path, job: Job, context: usize, provider: &wasm::Guest) -> Result<Reply> {
    if !transport::git_repo(root) && !matches!(job.op, Operation::Init) {
        return Err("Open the root of a Git repository or initialize one here.".into());
    }
    let mut message = String::new();
    if !matches!(job.op, Operation::Refresh) {
        let commands = plan(provider, &job.op, context)?;
        if let Operation::View(target) = job.op {
            return Ok(Reply {
                view: Some(preview(root, target, &commands)?),
                snapshot: None,
                message,
                reset: false,
                changed: false,
            });
        }
        let args = &commands[0];
        let output = execute(root, args, job.input.as_deref())?;
        message = String::from_utf8_lossy(&output)
            .lines()
            .next()
            .unwrap_or("")
            .to_owned();
        if message.is_empty() {
            message = format!("git {} completed", args[0])
        }
    }
    Ok(Reply {
        snapshot: Some(snapshot(root, provider)?),
        view: None,
        message,
        reset: matches!(job.op, Operation::Commit(_)),
        changed: job.touches_worktree(),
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
            Job::new(Operation::Push(self.remote.clone(), b.clone())),
        );
    }
    fn refreshing(&self) -> bool {
        self.rx.is_some()
    }
}

impl Ide {
    pub fn project_git(&mut self, path: String, history: bool) {
        if self.plugins.git().is_none() {
            return;
        }
        self.open_git(0);
        let target = if history {
            Target::ProjectHistory(path)
        } else {
            Target::ProjectDiff(path)
        };
        self.git_start(Job::view(target))
    }
    pub fn toggle_git(&mut self) {
        if self.layout.tree && self.layout.side == 4 {
            self.layout.tree = false
        } else {
            self.open_git(self.git.tab)
        }
    }
    pub fn open_git(&mut self, tab: usize) {
        if self.plugins.git().is_none() {
            self.show_plugins();
            return;
        }
        self.layout.tree = true;
        self.layout.side = 4;
        self.git.tab = tab;
        self.git.invalidate();
    }
    fn git_start(&mut self, job: Job) {
        let Some(provider) = self.plugins.git() else {
            return;
        };
        if !self.workspace.trusted {
            self.workspace.confirm = true;
            return;
        }
        if self.git.refreshing() {
            self.git.failure = "Wait for the running Git operation.".into();
            return;
        }
        if job.touches_worktree()
            && (self.runner.task.is_some()
                || self.tabs.docs.iter().any(|d| d.dirty() || d.conflict))
        {
            self.git.failure =
                "Save or resolve changed buffers and stop active tasks first.".into();
            return;
        }
        if matches!(job.op, Operation::Hunk(false)) {
            if let Some(Target::File(path, false)) =
                self.git.view.as_ref().and_then(|v| v.target.as_ref())
            {
                if self
                    .tabs
                    .docs
                    .iter()
                    .any(|d| d.dirty() && self.root_path().join(path) == d.path)
                {
                    self.git.failure = "Save this file before staging hunks.".into();
                    return;
                }
            }
        }
        if let Operation::Stage(path) = &job.op {
            if self.tabs.docs.iter().any(|d| {
                d.dirty()
                    && path
                        .as_ref()
                        .is_none_or(|p| self.root_path().join(p) == d.path)
            }) {
                self.git.failure = "Save edited buffers before staging.".into();
                return;
            }
        }
        let root = self.root_path().to_path_buf();
        let context = self.settings.values.git_context;
        let (tx, rx) = mpsc::channel();
        self.git.rx = Some(rx);
        self.git.failure.clear();
        if !matches!(job.op, Operation::View(_) | Operation::Refresh) {
            self.git.notice.clear();
            self.git.view = None
        }
        std::thread::spawn(move || {
            let _ = tx.send(perform(&root, job, context, &provider));
        });
    }
    pub fn git_tick(&mut self, ctx: &Context) {
        if self.plugins.git().is_none() {
            if self.layout.side == 4 {
                self.layout.side = 0;
            }
            self.workspace.branch = None;
            self.git = Git::default();
            return;
        }
        if !self.workspace.trusted {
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
                        if transport::active() {
                            transport::mark_git_repo();
                            self.workspace.branch = Some(repo.branch.clone());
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
                        if !transport::active() {
                            self.workspace.branch = read_branch(self.root_path());
                        }
                        self.workspace.tick = Instant::now() - Duration::from_secs(3);
                        self.language.hits.clear();
                        self.search.results.clear();
                        self.runner.build_links.clear();
                        self.edits.preview.clear();
                        self.runner.metadata = Value::Null;
                    }
                }
                Err(e) => self.git.failure = e,
            }
        }
        let visible = self.layout.tree && self.layout.side == 4;
        if self.git.confirm.is_none()
            && transport::git_repo(self.root_path())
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
    #[ignore = "requires forge_git.wasm"]
    fn stage_and_reverse_hunks_then_push_to_local_remote() {
        let (_plugins, provider) = plugins::test_git();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| {
            let words = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            String::from_utf8(execute(root, &words, None).unwrap()).unwrap()
        };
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
        let apply = |job: Job| perform(root, job, 3, &provider).unwrap();
        apply(ui::file_job(path, false, true));
        apply(ui::file_job(path, true, true));
        assert_eq!(snapshot(root, &provider).unwrap().files[path], ['?', '?']);
        apply(ui::file_job(path, false, true));
        run(&["commit", "-m", "initial"]);
        let first = original.replace("line 0\n", "first\n");
        fs::write(root.join(path), first.replace("line 24\n", "last\n")).unwrap();
        let diff = |staged| {
            apply(Job::view(Target::File(path.into(), staged)))
                .view
                .unwrap()
        };
        let view = diff(false);
        assert_eq!(view.hunks.len(), 2);
        apply(ui::hunk_job(&view, 0, false));
        assert_eq!(run(&["show", &format!(":{path}")]), first);
        assert_eq!(snapshot(root, &provider).unwrap().files[path], ['M', 'M']);
        apply(ui::hunk_job(&diff(true), 0, true));
        assert!(diff(true).text.is_empty());
        apply(ui::hunk_job(&view, 0, false));
        apply(Job {
            op: Operation::Commit(false),
            input: Some("first edit".into()),
        });
        assert_eq!(run(&["show", &format!("HEAD:{path}")]), first);
        assert!(diff(false).text.contains("+last"));
        let remote = tempfile::tempdir().unwrap();
        run(&["init", "--bare", remote.path().to_str().unwrap()]);
        run(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
        let mut g = Git {
            repo: snapshot(root, &provider).unwrap(),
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
