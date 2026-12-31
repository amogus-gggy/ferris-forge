use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloseTarget {
    Project,
    Window,
}
pub struct ClosePrompt {
    pub target: CloseTarget,
    pub error: Option<String>,
}

pub(crate) struct Session {
    pub state: PathBuf,
    pub recent_path: PathBuf,
    pub recents: Vec<PathBuf>,
    pub detached: Vec<Value>,
    pub close_requested: bool,
    pub close_prompt: Option<ClosePrompt>,
}
impl Ide {
    pub(crate) fn dirty_paths(&self) -> Vec<PathBuf> {
        self.tabs
            .docs
            .iter()
            .filter(|d| d.dirty())
            .map(|d| d.path.clone())
            .collect()
    }
    pub fn close_project(&mut self) {
        if self.dirty_paths().is_empty() {
            self.session.close_requested = true;
        } else {
            self.session.close_prompt = Some(ClosePrompt {
                target: CloseTarget::Project,
                error: None,
            });
        }
    }
    pub(crate) fn cancel_close(&mut self, ctx: &Context) {
        self.session.close_prompt = None;
        self.session.close_requested = false;
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    }
    pub(crate) fn finish_close(&mut self, ctx: &Context, target: CloseTarget) {
        self.session.close_prompt = None;
        match target {
            CloseTarget::Project => self.session.close_requested = true,
            CloseTarget::Window => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }
    pub(crate) fn save_and_close(&mut self, ctx: &Context, close: bool) {
        let Some(prompt) = self.session.close_prompt.as_ref() else {
            return;
        };
        let target = prompt.target;
        if !self.save_all() {
            let error = self.status.clone();
            if let Some(prompt) = self.session.close_prompt.as_mut() {
                prompt.error = Some(error);
            }
            return;
        }
        if close {
            self.finish_close(ctx, target);
        } else {
            self.cancel_close(ctx);
        }
    }
    pub(crate) fn close_request(&mut self, ctx: &Context) {
        if self.session.close_prompt.is_none() && !self.dirty_paths().is_empty() {
            self.session.close_prompt = Some(ClosePrompt {
                target: CloseTarget::Window,
                error: None,
            });
        }
        if self.session.close_prompt.is_some() || !self.checkpoint() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }
    pub(crate) fn snapshot(&self) -> Value {
        let root = self.root_path();
        let tabs = self
            .tabs
            .docs
            .iter()
            .filter(|d| d.path.starts_with(root))
            .map(|d| {
                json!({
                    "path":d.path,
                    "draft":d.dirty().then_some(&d.text),
                    "base":d.dirty().then_some(&d.base),
                    "conflict":d.conflict
                })
            })
            .chain(self.session.detached.iter().cloned())
            .collect::<Vec<_>>();
        json!({"command":self.runner.choice,"cargo":self.layout.cargo_open,"active":self.tabs.active,"tree":self.layout.tree,"light":self.layout.light,"zoom":self.layout.zoom,"tabs":tabs})
    }
    pub(crate) fn persist(&mut self) {
        self.checkpoint();
    }
    pub(crate) fn checkpoint(&mut self) -> bool {
        if self.remote.session.is_some() {
            return true;
        }
        if self.workspace.root.is_none() {
            return true;
        }
        if let Err(e) = fs::create_dir_all(self.session.state.parent().unwrap())
            .and_then(|_| atomic(&self.session.state, self.snapshot().to_string().as_bytes()))
        {
            self.status = format!("Recovery write failed: {e}");
            return false;
        }
        true
    }
    pub(crate) fn save_detached(&mut self, index: usize, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let text = self.session.detached[index]["draft"].as_str().unwrap();
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
        self.session.detached.remove(index);
        self.persist();
        Ok(())
    }
}
