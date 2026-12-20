//! Run after cargo build --workspace, with the same profile.
use std::{env, fs, io};
fn main() -> io::Result<()> {
    let exe = env::current_exe()?;
    let bin = exe.parent().unwrap().parent().unwrap();
    let dir = bin.join("plugins");
    fs::create_dir_all(&dir)?;
    let states = dir.join("states.json");
    let mut enabled: std::collections::BTreeMap<String, bool> = match fs::read(&states) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Default::default(),
        Err(e) => return Err(e),
    };
    for name in ["forge_rust", "forge_python", "forge_rainbow_brackets"] {
        let file = std::env::consts::DLL_PREFIX.to_owned() + name + std::env::consts::DLL_SUFFIX;
        let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
        io::copy(&mut fs::File::open(bin.join(&file))?, &mut temp)?;
        temp.persist(dir.join(&file))?;
        println!("Installed {}", dir.join(&file).display());
        enabled
            .entry(file)
            .or_insert(name == "forge_rust" && env::args().any(|arg| arg == "--enable-rust"));
    }
    let temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&temp, &enabled)?;
    temp.persist(states)?;
    Ok(())
}
