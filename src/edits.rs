use super::*;

#[derive(Default)]
pub(crate) struct Edits {
    pub preview: Vec<Change>,
    pub undo: Vec<Change>,
}
impl Ide {
    pub(crate) fn preview_edit(&mut self, r: &Value) {
        self.edits.preview.clear();
        let mut changes = r["changes"].as_object().cloned().unwrap_or_default();
        if let Some(entries) = r["documentChanges"].as_array() {
            for entry in entries {
                let Some(uri) = entry["textDocument"]["uri"].as_str() else {
                    self.status = "File operations are unsupported".into();
                    return;
                };
                if changes
                    .insert(uri.to_owned(), entry["edits"].clone())
                    .is_some()
                {
                    self.status = "Multiple edit batches for one file".into();
                    return;
                }
            }
        }
        if !changes.is_empty() {
            let mut plan = vec![];
            for (u, edits) in &changes {
                if let Some(path) = lsp::path(u) {
                    if let Some(session) = self.remote.session.as_mut().filter(|_| {
                        self.workspace.files.contains(&path)
                            && !self.tabs.docs.iter().any(|d| d.path == path)
                    }) {
                        session.edit = Some(r.clone());
                        self.remote_read(&path, 0, 0, "edit");
                        return;
                    }
                }
                let Some(i) = lsp::path(u).and_then(|p| self.ensure(&p)) else {
                    self.status = "Cannot edit all affected files".into();
                    return;
                };
                let d = &self.tabs.docs[i];
                let Some(new) = edited(&d.text, edits) else {
                    self.status = "Invalid edit".into();
                    return;
                };
                plan.push((d.path.clone(), d.text.clone(), new));
            }
            self.edits.preview = plan;
        } else {
            self.status = "Unsupported workspace edit".into()
        }
    }
    pub(crate) fn apply(&mut self, undo: bool) {
        let plan = if undo {
            &self.edits.undo
        } else {
            &self.edits.preview
        };
        for (p, old, new) in plan {
            if !self.tabs.docs.iter().any(|d| {
                d.path == *p
                    && !d.readonly
                    && !d.conflict
                    && d.text == *if undo { new } else { old }
            }) {
                self.status = "Edits are stale or read-only".into();
                return;
            }
        }
        for (p, old, new) in plan {
            self.tabs
                .docs
                .iter_mut()
                .find(|d| d.path == *p)
                .unwrap()
                .text
                .clone_from(if undo { old } else { new })
        }
        self.edits.undo = std::mem::take(&mut self.edits.preview);
        self.persist()
    }
}
