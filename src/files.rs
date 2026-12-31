use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

// Directories skipped by the project tree, search and file watcher.
pub fn ignored(name: &str) -> bool {
    matches!(
        name,
        ".git" | ".venv" | "__pycache__" | "target" | "node_modules" | ".idea"
    )
}
pub fn scan(root: &Path, empty: &mut Vec<PathBuf>) -> Vec<PathBuf> {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>, empty: &mut Vec<PathBuf>) {
        let before = out.len() + empty.len();
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_symlink() || e.file_name().to_str().is_some_and(ignored) {
                continue;
            }
            if p.is_dir() {
                visit(&p, out, empty)
            } else if p.is_file() {
                out.push(p)
            }
        }
        if before == out.len() + empty.len() {
            empty.push(dir.to_path_buf())
        }
    }
    empty.clear();
    let mut paths = vec![];
    visit(root, &mut paths, empty);
    empty.retain(|p| p != root);
    paths.sort();
    paths
}
pub fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(data)?;
    if let Ok(meta) = path.metadata() {
        if meta.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        temp.as_file().set_permissions(meta.permissions())?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}
pub struct Doc {
    pub path: PathBuf,
    pub text: String,
    pub base: String,
    pub raw: Vec<u8>,
    pub readonly: bool,
    pub conflict: bool,
    pub cursor: usize,
    pub jump: Option<usize>,
}
impl Doc {
    pub fn load(path: &Path) -> io::Result<Self> {
        if !path.is_file() || path.metadata()?.len() > 8 * 1024 * 1024 {
            return Err(io::Error::other("Expected a regular file up to 8 MiB"));
        }
        Ok(Self::from_bytes(path, fs::read(path)?))
    }
    pub fn from_bytes(path: &Path, raw: Vec<u8>) -> Self {
        let readonly = std::str::from_utf8(&raw).is_err() || raw.contains(&0);
        let text = String::from_utf8_lossy(&raw)
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n");
        Self {
            path: path.into(),
            base: text.clone(),
            text,
            raw,
            readonly,
            conflict: false,
            cursor: 0,
            jump: None,
        }
    }
    pub fn dirty(&self) -> bool {
        self.text != self.base
    }
    pub fn crlf(&self) -> bool {
        self.raw.windows(2).any(|w| w == b"\r\n")
    }
    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty() {
            return Ok(());
        }
        if self.readonly || fs::read(&self.path)? != self.raw {
            self.conflict = true;
            return Err(io::Error::other(
                "Read-only or changed on disk. Compare before saving.",
            ));
        }
        let data = self.encoded();
        atomic(&self.path, &data)?;
        self.raw = data;
        self.base.clone_from(&self.text);
        self.conflict = false;
        Ok(())
    }
    pub fn encoded(&self) -> Vec<u8> {
        let mut data = if self.crlf() {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        if self.raw.starts_with(b"\xef\xbb\xbf") {
            data.insert(0, '\u{feff}')
        }
        data.into_bytes()
    }
    pub fn position(&self) -> Value {
        let s: String = self.text.chars().take(self.cursor).collect();
        json!({"line":s.matches('\n').count(),"character":s.rsplit('\n').next().unwrap().encode_utf16().count()})
    }
}
pub fn offset(s: &str, pos: &Value) -> Option<usize> {
    let mut start = 0;
    for _ in 0..pos["line"].as_u64()? {
        start += s[start..].find('\n')? + 1
    }
    let mut n = pos["character"].as_u64()? as usize;
    for c in s[start..].chars() {
        if n == 0 {
            break;
        }
        if c == '\n' {
            return None;
        }
        n = n.checked_sub(c.len_utf16())?;
        start += c.len_utf8()
    }
    (n == 0).then_some(start)
}
pub fn edited(s: &str, changes: &Value) -> Option<String> {
    let mut edits = vec![];
    for e in changes.as_array()? {
        let r = &e["range"];
        edits.push((
            offset(s, &r["start"])?,
            offset(s, &r["end"])?,
            e["newText"].as_str()?,
        ));
    }
    edits.sort();
    let mut end = s.len();
    let mut out = s.to_owned();
    for (a, b, t) in edits.into_iter().rev() {
        if a > b || b > end {
            return None;
        }
        out.replace_range(a..b, t);
        end = a
    }
    Some(out)
}
// A branch label is available before trust without invoking Git or following a gitdir file.
pub fn read_branch(root: &Path) -> Option<String> {
    let dir = root.join(".git");
    let head = dir.join("HEAD");
    if dir.is_symlink()
        || head.is_symlink()
        || !head.is_file()
        || head.metadata().ok()?.len() > 1024
    {
        return None;
    }
    let s = fs::read_to_string(head).ok()?;
    let s = s.trim();
    if let Some(name) = s.strip_prefix("ref: refs/heads/") {
        Some(name.into())
    } else if s.len() >= 8 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s[..8].into())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_save() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("файл.rs");
        fs::write(&p, "\u{feff}x\r\n").unwrap();
        let mut doc = Doc::load(&p).unwrap();
        doc.text.push_str("y\n");
        doc.save().unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "\u{feff}x\r\ny\r\n");
        fs::write(&p, [255]).unwrap();
        doc.text.clear();
        assert!(doc.save().is_err());
        assert!(Doc::load(&p).unwrap().readonly);
        assert_eq!(fs::read(p).unwrap(), [255]);
    }
    #[test]
    fn utf16() {
        let s = "a\n🦀foo";
        assert_eq!(offset(s, &json!({"line":1,"character":2})), Some(6));
        assert_eq!(offset(s, &json!({"line":1,"character":1})), None)
    }
}
