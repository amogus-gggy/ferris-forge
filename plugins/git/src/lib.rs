//! Git's command plans and porcelain parsing live here. The editor runs the
//! plans in a trusted working directory after checking the requested operation.
mod protocol;
use forge_plugin::{export, service};
use protocol::{Operation, Snapshot, Target};

export!(r#"{"name":"Git","git":true}"#);
service!(forge_git_plan_v2, plan);
service!(forge_git_status_v2, status);

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|s| s.to_string()).collect()
}

fn plan((op, context): (Operation, usize)) -> Vec<Vec<String>> {
    use Operation::*;
    let lines = format!("--unified={context}");
    let command = match op {
        Refresh => {
            return vec![
                args(&[
                    "status",
                    "--porcelain=v1",
                    "--branch",
                    "--no-renames",
                    "-z",
                    "--untracked-files=all",
                ]),
                args(&["rev-parse", "--verify", "HEAD"]),
                args(&[
                    "log",
                    "-120",
                    "--date=short",
                    "--format=%h%x09%an%x09%ad%x09%s",
                ]),
                args(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"]),
                args(&["remote"]),
                args(&["stash", "list", "--format=%gd%x09%s"]),
            ]
        }
        View(target) => match target {
            Target::File(path, staged) => {
                let mut diff = args(&[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    &lines,
                ]);
                if staged {
                    diff.push("--cached".into())
                }
                diff.extend(args(&["--", &path]));
                if !staged {
                    return vec![
                        diff,
                        args(&["ls-files", "--others", "--exclude-standard", "--", &path]),
                    ];
                }
                diff
            }
            Target::Commit(id) => args(&[
                "show",
                "--no-ext-diff",
                "--no-textconv",
                "--format=medium",
                &lines,
                &id,
            ]),
            Target::History(path) => args(&[
                "log",
                "--follow",
                "--format=%h  %ad  %an  %s",
                "--date=short",
                "-150",
                "--",
                &path,
            ]),
            Target::Blame(path) => args(&["blame", "--date=short", "--", &path]),
            Target::ProjectHistory(path) => args(&["log", "-40", "--oneline", "--", &path]),
            Target::ProjectDiff(path) => args(&[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "HEAD",
                "--",
                &path,
            ]),
        },
        Init => args(&["init"]),
        Stage(Some(path)) => args(&["add", "--", &path]),
        Stage(None) => args(&["add", "-A"]),
        Unstage(path, false) => {
            args(&["restore", "--staged", "--", path.as_deref().unwrap_or(".")])
        }
        Unstage(Some(path), true) => args(&["rm", "--cached", "--", &path]),
        Unstage(None, true) => args(&["rm", "--cached", "-r", "--", "."]),
        Hunk(reverse) => {
            let mut cmd = args(&["apply", "--cached", "--whitespace=nowarn"]);
            if reverse {
                cmd.push("--reverse".into())
            }
            cmd
        }
        Commit(amend) => {
            let mut cmd = args(&["commit", "-F", "-"]);
            if amend {
                cmd.push("--amend".into())
            }
            cmd
        }
        Check => args(&["diff", "--cached", "--check"]),
        Switch(name, true) => args(&["switch", "-c", &name]),
        Switch(name, false) => args(&["switch", "--", &name]),
        Fetch(remote) => args(&["fetch", "--", &remote]),
        Pull(remote, branch) => args(&["pull", "--ff-only", "--", &remote, &branch]),
        Push(remote, branch) => args(&[
            "push",
            "--set-upstream",
            "--",
            &remote,
            &format!("refs/heads/{branch}:refs/heads/{branch}"),
        ]),
        Stash => args(&["stash", "push", "-m", "Ferris Forge"]),
        ApplyStash(id) => args(&["stash", "apply", &id]),
    };
    vec![command]
}

fn status([raw, head, log, branches, remotes, stashes]: [String; 6]) -> Snapshot {
    let list = |s: &str| s.lines().map(str::to_owned).collect();
    let mut repo = Snapshot {
        head: head.trim().into(),
        log: list(&log),
        branches: list(&branches),
        remotes: list(&remotes),
        stashes: list(&stashes),
        ..Default::default()
    };
    for entry in raw.split('\0').filter(|s| s.len() > 3) {
        if let Some(tracking) = entry.strip_prefix("## ") {
            repo.tracking = tracking.into();
            repo.branch = tracking
                .trim_start_matches("No commits yet on ")
                .split("...")
                .next()
                .unwrap_or_default()
                .into();
        } else if let Some(path) = entry.get(3..) {
            let bytes = entry.as_bytes();
            repo.files
                .insert(path.into(), [bytes[0] as char, bytes[1] as char]);
        }
    }
    repo
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nul_paths_and_tracking() {
        let mut output = <[String; 6]>::default();
        output[0] = "## main...origin/main\0 M two\nlines.rs\0?? café\0".into();
        let s = status(output);
        assert_eq!(s.branch, "main");
        assert_eq!(s.files["two\nlines.rs"], [' ', 'M']);
        assert_eq!(s.files["café"], ['?', '?']);
    }
}
