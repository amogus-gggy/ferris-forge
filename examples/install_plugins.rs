//! Install already-built Wasm guests beside this profile's desktop binary.
#[path = "../src/plugin_state.rs"]
mod state;
use state::{digest, Grants};
use std::{collections::BTreeMap, env, fs, io, path::Path};

fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use io::Write;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(bytes)?;
    temp.persist(path)?;
    Ok(())
}
fn main() -> io::Result<()> {
    let exe = env::current_exe()?;
    let bin = exe.parent().unwrap().parent().unwrap();
    let guests = bin.parent().unwrap().join("wasm32-unknown-unknown/plugin");
    let dir = bin.join("plugins");
    fs::create_dir_all(&dir)?;
    let states = dir.join("states.json");
    let permissions = dir.join("permissions.json");
    let mut enabled: BTreeMap<String, bool> = read(&states)?;
    let mut grants: BTreeMap<String, Grants> = read(&permissions)?;
    for name in ["rust", "python", "rainbow_brackets", "git"] {
        let file = format!("forge_{name}.wasm");
        let bytes = fs::read(guests.join(&file)).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("Build {file} for wasm32-unknown-unknown with --profile plugin first: {e}"),
            )
        })?;
        write(&dir.join(&file), &bytes)?;
        println!("Installed {}", dir.join(&file).display());
        let approved = env::args().any(|arg| arg == format!("--enable-{name}"));
        enabled.entry(file).or_insert(approved);
        if approved {
            let language = matches!(name, "rust" | "python");
            grants.entry(digest(&bytes)).or_insert(Grants {
                server: language,
                commands: language,
                git: name == "git",
            });
        }
    }
    write(&permissions, &serde_json::to_vec_pretty(&grants)?)?;
    write(&states, &serde_json::to_vec_pretty(&enabled)?)
}
