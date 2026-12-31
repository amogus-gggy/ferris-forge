use super::*;
use sha2::{Digest, Sha256};
use ssh_key::{
    rand_core::{OsRng, RngCore},
    LineEnding, PrivateKey,
};
use zeroize::{Zeroize, Zeroizing};

const SERVICE: &str = "Ferris Forge SSH";
const ASK: &str = "FERRIS_FORGE_ASKPASS";

#[derive(Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Auth {
    #[default]
    System,
    Password,
    Key,
}

fn folder() -> PathBuf {
    data_dir().join("ssh")
}
fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
fn random() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let value = bytes.iter().map(|b| format!("{b:02x}")).collect();
    bytes.zeroize();
    value
}
fn entry(id: &str) -> Result<keyring::Entry, String> {
    if !valid_id(id) {
        return Err("Invalid credential ID".into());
    }
    keyring::Entry::new(SERVICE, id).map_err(|e| e.to_string())
}

fn expected_prompt(method: &str, prompt: &str) -> bool {
    let prompt = prompt.to_ascii_lowercase();
    match method {
        "password" => prompt.trim_end().ends_with("password:"),
        "key" => prompt.starts_with("enter passphrase for key"),
        _ => false,
    }
}

fn new_host_prompt(prompt: &str) -> bool {
    prompt.contains("The authenticity of host ")
        && prompt.contains("key fingerprint is SHA256:")
        && prompt.contains("Are you sure you want to continue connecting")
        && !prompt.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")
}

// A host confirmation is handled separately and never reads the vault.
pub(crate) fn askpass() -> Option<bool> {
    let verify = std::env::var_os("FERRIS_FORGE_VERIFY_HOST").is_some();
    let id = std::env::var(ASK).ok();
    if !verify && id.is_none() {
        return None;
    }
    let prompt = std::env::args_os()
        .nth(1)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if verify && new_host_prompt(&prompt) {
        let answer=rfd::MessageDialog::new()
            .set_title("Ferris Forge | Verify SSH host key")
            .set_level(rfd::MessageLevel::Warning)
            .set_description(format!("Compare the SHA256 fingerprint with the server console. Choose Yes only if it matches. OpenSSH will remember this host.\n\n{prompt}"))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        let yes = answer == rfd::MessageDialogResult::Yes;
        let mut out = io::stdout().lock();
        return Some(
            writeln!(out, "{}", if yes { "yes" } else { "no" })
                .and_then(|_| out.flush())
                .is_ok()
                && yes,
        );
    }
    let Some(id) = id else { return Some(false) };
    let expected = expected_prompt(
        &std::env::var("FERRIS_FORGE_AUTH").unwrap_or_default(),
        &prompt,
    );
    if !expected || std::env::var_os("SSH_ASKPASS_PROMPT").is_some() {
        return Some(false);
    }
    let Ok(e) = entry(&id) else {
        return Some(false);
    };
    let Ok(secret) = e.get_password() else {
        return Some(false);
    };
    let secret = Zeroizing::new(secret);
    let mut stdout = io::stdout().lock();
    Some(
        stdout
            .write_all(secret.as_bytes())
            .and_then(|_| stdout.write_all(b"\n"))
            .and_then(|_| stdout.flush())
            .is_ok(),
    )
}

impl Target {
    fn endpoint(&self) -> String {
        format!(
            "{}:{}",
            self.host,
            if self.port.is_empty() {
                "default"
            } else {
                &self.port
            }
        )
    }
    fn profile(&self) -> PathBuf {
        folder().join(format!(
            "{:x}.json",
            Sha256::digest(self.endpoint().as_bytes())
        ))
    }
    fn account(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(format!(
                "{}|{}|{}",
                self.endpoint(),
                self.auth as u8,
                self.token
            ))
        )
    }
    pub(super) fn configure(&self, cmd: &mut Command) -> Result<(), String> {
        if self.auth == Auth::System {
            return Ok(());
        }
        if !valid_id(&self.token) {
            return Err("Save the SSH credentials first".into());
        }
        let account = self.account();
        cmd.env(
            "SSH_ASKPASS",
            std::env::current_exe().map_err(|e| e.to_string())?,
        )
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env(ASK, &account)
        .args(["-o", "NumberOfPasswordPrompts=1"]);
        if self.auth == Auth::Password {
            cmd.env("FERRIS_FORGE_AUTH", "password")
                .args(["-o", "PreferredAuthentications=password"]);
        } else {
            let path = folder().join(format!("{account}.key"));
            if !path.is_file() {
                return Err("Import the private key again".into());
            }
            cmd.env("FERRIS_FORGE_AUTH", "key")
                .args([
                    "-o",
                    "PreferredAuthentications=publickey",
                    "-o",
                    "IdentitiesOnly=yes",
                    "-i",
                ])
                .arg(path);
        }
        Ok(())
    }
    fn forget_secret(&self) -> Result<(), String> {
        if self.auth == Auth::System || self.token.is_empty() {
            return Ok(());
        }
        let id = self.account();
        match entry(&id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(e) => return Err(e.to_string()),
        }
        if self.auth == Auth::Key {
            let file = folder().join(format!("{id}.key"));
            if file.exists() {
                fs::remove_file(file).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

fn install_key(path: &Path, password: &str, dest: &Path) -> Result<Zeroizing<String>, String> {
    let err = |e: io::Error| e.to_string();
    if !path.is_file() || path.metadata().map_err(err)?.len() > 128 * 1024 {
        return Err("Choose an OpenSSH private key".into());
    }
    let bytes = Zeroizing::new(fs::read(path).map_err(err)?);
    let key =
        PrivateKey::from_openssh(&bytes[..]).map_err(|_| "Expected an OpenSSH private key")?;
    let key = if key.is_encrypted() {
        key.decrypt(password)
            .map_err(|_| "Cannot unlock this key. Check its passphrase.")?
    } else {
        key
    };
    let secret = Zeroizing::new(random());
    let encrypted = key
        .encrypt(&mut OsRng, secret.as_bytes())
        .and_then(|k| k.to_openssh(LineEnding::LF))
        .map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(folder()).map_err(err)?;
    tmp.write_all(encrypted.as_bytes()).map_err(err)?;
    #[cfg(windows)]
    {
        let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Missing SystemRoot")?)
            .join("System32");
        let output = command(&system.join("whoami.exe").to_string_lossy(), &system)
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .map_err(err)?;
        let sid = String::from_utf8_lossy(&output.stdout);
        let sid = sid
            .trim()
            .rsplit(',')
            .next()
            .unwrap_or("")
            .trim_matches('"');
        if !sid.starts_with("S-1-")
            || !command(&system.join("icacls.exe").to_string_lossy(), &system)
                .arg(tmp.path())
                .args(["/inheritance:r", "/grant:r", &format!("*{sid}:F")])
                .output()
                .map_err(err)?
                .status
                .success()
        {
            return Err("Could not restrict the key to your Windows account".into());
        }
    }
    tmp.persist_noclobber(dest).map_err(|e| e.to_string())?;
    Ok(secret)
}

fn profiles() -> Vec<Target> {
    let mut list: Vec<Target> = fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| serde_json::from_slice(&fs::read(f.path()).ok()?).ok())
        .collect();
    list.sort_by_key(Target::endpoint);
    list
}

fn save(mut t: Target, path: Option<PathBuf>, secret: Zeroizing<String>) -> Result<Target, String> {
    let err = |e: io::Error| e.to_string();
    fs::create_dir_all(folder()).map_err(err)?;
    let old: Option<Target> = if t.profile().exists() {
        Some(
            serde_json::from_slice(&fs::read(t.profile()).map_err(err)?)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    if old
        .as_ref()
        .is_some_and(|o| !o.token.is_empty() && o.token != t.token)
    {
        return Err("Select the saved connection before changing its credentials.".into());
    }
    let update = match t.auth {
        Auth::System => false,
        Auth::Password => !secret.is_empty(),
        Auth::Key => path.is_some(),
    };
    if t.auth == Auth::System {
        t.token.clear();
    } else if update {
        t.token = random();
        let id = t.account();
        let e = entry(&id)?;
        let keyfile = folder().join(format!("{id}.key"));
        let value = if t.auth == Auth::Key {
            install_key(&path.unwrap(), &secret, &keyfile)?
        } else {
            secret
        };
        if let Err(error) = e.set_password(&value) {
            if t.auth == Auth::Key {
                let _ = fs::remove_file(keyfile);
            }
            return Err(error.to_string());
        }
    } else if !old
        .as_ref()
        .is_some_and(|o| o.auth == t.auth && o.token == t.token && valid_id(&t.token))
    {
        return Err("Enter a password or choose a private key".into());
    }
    if let Err(e) = atomic(
        &t.profile(),
        &serde_json::to_vec(&t).map_err(|e| e.to_string())?,
    ) {
        if update {
            let _ = t.forget_secret();
        }
        return Err(e.to_string());
    }
    if let Some(old) = old {
        if old.token != t.token {
            old.forget_secret()?;
        }
    }
    Ok(t)
}

#[derive(Default)]
pub(super) struct Credentials {
    secret: Zeroizing<String>,
    key: Option<PathBuf>,
    saved: Option<Vec<Target>>,
    pending: Option<Receiver<Result<Target, String>>>,
    pub(super) connect: bool,
    edit_id: u64,
}
impl Credentials {
    pub(super) fn clear(&mut self) {
        self.edit_id = self.edit_id.wrapping_add(1);
        self.secret.zeroize();
        self.key = None;
    }
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn store(&mut self, ctx: Context, t: Target, connect: bool) -> Result<(), String> {
        t.validate()?;
        let (tx, rx) = channel();
        self.edit_id = self.edit_id.wrapping_add(1);
        let secret = std::mem::take(&mut self.secret);
        let path = self.key.take();
        self.pending = Some(rx);
        self.connect = connect;
        std::thread::spawn(move || {
            let _ = tx.send(save(t, path, secret));
            ctx.request_repaint();
        });
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Option<Result<Target, String>> {
        let result = match self.pending.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(_) => Err("SSH storage unavailable".into()),
            Ok(r) => r,
        };
        self.pending = None;
        self.saved = None;
        Some(result)
    }
    pub(super) fn choose(&mut self, ui: &mut Ui, t: &mut Target, notice: &mut String) {
        let mut chosen = None;
        let mut remove = None;
        let list = self.saved.get_or_insert_with(profiles);
        if !list.is_empty() {
            ui.horizontal(|ui| {
                ComboBox::from_id_salt("ssh-profiles")
                    .selected_text("Saved connections")
                    .show_ui(ui, |ui| {
                        for item in list.iter() {
                            if ui.selectable_label(false, item.endpoint()).clicked() {
                                chosen = Some(item.clone())
                            }
                        }
                    });
                if let Some(item) = list.iter().find(|i| i.endpoint() == t.endpoint()) {
                    if ui.button("Forget").clicked() {
                        remove = Some(item.clone());
                    }
                }
            });
        }
        if let Some(item) = chosen {
            self.clear();
            *t = item;
            notice.clear();
        }
        if let Some(item) = remove {
            match item
                .forget_secret()
                .and_then(|_| fs::remove_file(item.profile()).map_err(|e| e.to_string()))
            {
                Ok(()) => {
                    self.saved = None;
                    self.clear();
                    t.token.clear();
                    *notice = "Connection removed".into();
                }
                Err(e) => *notice = e,
            }
        }
    }
    pub(super) fn fields(&mut self, ui: &mut Ui, t: &mut Target) {
        let prev = t.auth;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut t.auth, Auth::System, "SSH config");
            ui.selectable_value(&mut t.auth, Auth::Password, "Password");
            ui.selectable_value(&mut t.auth, Auth::Key, "Private key");
        });
        if prev != t.auth {
            self.clear();
        }
        let has_saved = self.saved.as_ref().is_some_and(|items| {
            items
                .iter()
                .any(|item| item.auth == t.auth && item.token == t.token && !t.token.is_empty())
        });
        if t.auth == Auth::Key {
            ui.horizontal(|ui| {
                if ui.button("Import OpenSSH key…").clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                        self.clear();
                        self.key = Some(path);
                    }
                }
                if let Some(name) = self.key.as_ref().and_then(|p| p.file_name()) {
                    ui.label(name.to_string_lossy());
                } else if has_saved {
                    ui.label("Key saved");
                }
            });
        }
        if t.auth == Auth::Password || self.key.is_some() {
            let hint = if t.auth == Auth::Key {
                "Key passphrase (if encrypted)"
            } else if !has_saved {
                "SSH password"
            } else {
                "Saved password · type to replace"
            };
            ui.add(
                TextEdit::singleline(&mut *self.secret)
                    .id_salt(("ssh-secret", self.edit_id))
                    .password(true)
                    .hint_text(hint),
            );
        }
        ui.label("On first connection, verify the fingerprint against the server console.");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_are_scoped_to_user_host_port_and_method() {
        let t = Target {
            ssh: true,
            host: "dev@localhost".into(),
            project: "/demo".into(),
            auth: Auth::Password,
            token: random(),
            ..Default::default()
        };
        let id = t.account();
        let mut other = t.clone();
        other.host = "other@localhost".into();
        assert_ne!(other.account(), id);
        other = t.clone();
        other.port = "2222".into();
        assert_ne!(other.account(), id);
        other = t.clone();
        other.auth = Auth::Key;
        assert_ne!(other.account(), id);
        let cmd = t.prepare(":", false).unwrap();
        assert_eq!(cmd.get_program(), "ssh");
        assert!(!cmd.get_args().any(|a| a == id.as_str()));
        assert!(cmd
            .get_args()
            .any(|a| a == "PreferredAuthentications=password"));
        assert!(cmd.get_args().any(|a| a == "StrictHostKeyChecking=yes"));
    }
    #[test]
    fn host_confirmation_requires_fingerprint_and_rejects_changed_keys() {
        let p="The authenticity of host 'example' can't be established.\nED25519 key fingerprint is SHA256:example.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?";
        assert!(new_host_prompt(p));
        assert!(!new_host_prompt("user@example's password:"));
        assert!(!new_host_prompt(&format!(
            "REMOTE HOST IDENTIFICATION HAS CHANGED! {p}"
        )));
        assert!(!new_host_prompt(&p.replace("SHA256:", "")));
    }
    #[test]
    fn password_prompt_is_not_used_for_host_verification() {
        assert!(expected_prompt("password", "user@host's password: "));
        assert!(expected_prompt(
            "key",
            "Enter passphrase for key 'id_ed25519': "
        ));
        assert!(!expected_prompt(
            "password",
            "Are you sure you want to continue connecting (yes/no)?"
        ));
        assert!(!expected_prompt("key", "user@host's password: "));
        assert!(!expected_prompt(
            "password",
            "Enter passphrase for key 'identity': "
        ));
    }
}
