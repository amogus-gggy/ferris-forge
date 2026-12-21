# Ferris Forge

[![CI](https://github.com/amogus-gggy/ferris-forge/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/amogus-gggy/ferris-forge/actions/workflows/ci.yml)

Ferris Forge is a native desktop IDE for Rust. Follow a call across crates, preview a rename, run one test and inspect the Git diff in the same window.

The editor runs locally. You can open an unfamiliar project, search it and edit files before allowing any project tools to run.

![Ferris Forge with a Rust source file between the project tree and Cargo targets](slop_docs/workspace.png)

[Build and run](#build-and-run) · [First session](#first-session) · [Shortcuts](#shortcuts) · [Contributing](CONTRIBUTING.md)

## Build and run

Install [Rust with rustup](https://rustup.rs/) and Git. The desktop targets are **Windows x64** and **Linux x64**. CI also builds and tests on macOS ARM64 as a compatibility check.

| System | Build and runtime requirements |
| --- | --- |
| Windows | Stable MSVC toolchain, Visual Studio C++ Build Tools with a Windows SDK, D3D12 or Vulkan |
| Linux | Stable GNU toolchain, C linker, X11 or Wayland, Vulkan driver and a desktop portal for file dialogs |

On Ubuntu, install the native dependencies with the following command. Use your GPU vendor’s Vulkan driver if you already have one.

```sh
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan1 mesa-vulkan-drivers xdg-desktop-portal
```

Clone the repository and open it in Ferris Forge.

```sh
git clone https://github.com/amogus-gggy/ferris-forge.git
cd ferris-forge
rustup component add rust-analyzer rust-src rustfmt clippy
cargo build --locked --workspace
cargo run --locked --example install_plugins -- --enable-rust
cargo run --locked -- .
```

To open a different project, replace `.` with a directory, `Cargo.toml` or a file path. For a multi-crate project, pass the workspace root. Launching with no path argument opens the start screen, with recent projects and options to open a folder or file, and **Close project** from the project menu returns to it. For an optimized build, add `--release` before `--locked` to each Cargo command above. The binary is `target/release/ferris-forge` on Linux and `target\release\ferris-forge.exe` on Windows.

## Plugins

The quick start installs the three bundled libraries. `--enable-rust` enables Rust on first install and preserves previous choices. To update the libraries while Ferris Forge is running, use the commands below, then click **Reload** for the changed plugin.

```sh
cargo build --workspace --locked
cargo run --locked --example install_plugins
```

Open **Settings → Plugins** from the gear icon. **Enable** loads a library immediately. **Reload** picks up a replacement while the editor stays open. New libraries start disabled. Your choices live in `plugins/states.json` beside the executable. Only enable trusted libraries. Native plugins run with your account permissions even when project commands are restricted.

- **Rust** provides syntax highlighting, Cargo tasks and rust-analyzer integration. Disabling it detaches Rust tools without closing files.
- **Rainbow Brackets** colors matching brackets by nesting depth.
- **Python** adds highlighting, an outline, script execution, syntax checks and unittest commands. Install `python-lsp-server[autopep8,pyflakes]` for completion, diagnostics, navigation, formatting and rename.

See the [plugin guide and SDK example](slop_docs/plugins.md) in Russian for installation, local Python dependencies and the native ABI.

## First session

1. **Explore in restricted mode.** Select a file in **Project**. Use **Find** for literal or regex search and preview replacements before applying them.
2. **Enable project tools.** Click the lock in the top bar and choose **Trust and load** only for a project you trust. Cargo, build scripts, macros and the shell can run code with your permissions. Trust ends when you switch projects or quit.
3. **Change a symbol.** After rust-analyzer indexes the workspace, use **Ctrl+B** to follow a definition. Press **Shift+F6**, enter a name and review the diff. **Apply to buffers** leaves the changes unsaved. The editor menu offers **Undo group** until the affected text changes.
4. **Run one test.** In **Cargo**, select a target and expand **Run options**. Choose **List tests**, select the full test name and click **Test target**. A blank name runs the whole target. **Shift+F10** repeats the last command.
5. **Review the result.** Compiler links in **Output** open source lines. Use **Git** for status and diffs, or open **Terminal** to run your own commands.

Build, check, run, test, Clippy and documentation commands save edited buffers first. The repository and tools launched by the IDE default to one Cargo build job.

## Git and settings

Open the repository root, trust the project and press **Alt+9**. In **Changes**, click a file to review its diff. Stage a whole file with **+** or click **Stage hunk** next to a block in a modified text file. Select the staged copy to undo individual hunks. **Ctrl+K** focuses the message field. **Commit staged** uses the Git index, so other edits stay in your working tree.

Use **Log** to search the latest 120 commits and view their patches. **Branches** lets you create and switch local branches, stash tracked changes, apply a stash, fetch, fast-forward from the same branch on a remote or push with confirmation. Git uses your configured identity and credentials. Set up authentication outside the IDE first. Resolve merge conflicts in the editor or terminal.

Open **Settings → Keymap** to search by command or combination. Select a shortcut and press a replacement. Clear conflicting bindings first. **Apply** saves preferences in `settings.json` alongside the session. Settings also cover theme, editor and terminal text sizes, indentation guides, automatic reload, Git badges and diff context. Plugin changes take effect immediately.

## Default shortcuts

| Shortcut | Action |
| --- | --- |
| Ctrl+Alt+S | Settings |
| Alt+9 / Ctrl+K / Ctrl+Shift+K | Git / commit message / review push |
| Ctrl+O / Ctrl+Shift+O | Open a file / folder |
| Ctrl+S | Save all buffers |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+F / F3 / Shift+F3 | Find and replace / next match / previous match |
| Ctrl+Shift+N / Ctrl+Alt+N | Find a file / workspace symbol |
| Ctrl+F12 / Ctrl+G | Filter file structure / jump to line or line:column |
| Ctrl+Click / Ctrl+Shift+I | Open definition / peek at source |
| Ctrl+Alt+B / Ctrl+Shift+B | Implementations / type definition |
| Ctrl+Alt+H / Alt+Enter | Callers / preview a quick fix or refactoring |
| Ctrl+B / Alt+F7 | Go to definition / find references |
| Ctrl+Alt+Left / Right | Navigate back / forward |
| Ctrl+Space / Ctrl+Q / Ctrl+P | Complete / show documentation / show parameters |
| Shift+F6 / Ctrl+Alt+L | Preview rename / formatting |
| Ctrl+F9 / Shift+F10 / Ctrl+F2 | Build / repeat / stop |
| Alt+1 / Alt+F12 | Toggle project panel / terminal |

## Local data and limits

Tabs, preferences, unsaved drafts and the recent-project list are stored in **plaintext** in the local application data directory. On Windows this is `%LOCALAPPDATA%\Ferris Forge\Ferris Forge\data`. On Linux it defaults to `~/.local/share/ferrisforge` and respects `XDG_DATA_HOME`. Reopen the same folder to recover a draft. Existing RustyIDE sessions are imported on first use without modifying the old files.

This is an MVP. It supports one editor group, one running task and one shell session. Individual files are limited to 8 MiB. Invalid UTF-8 opens read-only. Each file is saved independently, so a multi-file save can partially succeed. Review refactoring previews before saving. There is no integrated debugger yet.

## Project notes

- [Contributing and running tests](CONTRIBUTING.md)
- [Interface design](slop_docs/design.md) · [Terminal behavior](slop_docs/terminal.md) (Russian)
- [Font credits and SIL Open Font License](assets/fonts/OFL.txt) for the bundled Inter and JetBrains Mono fonts
