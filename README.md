# RustyIDE

A native Rust workspace editor built with egui and wgpu. This implements the primary MVP workflow from SPEC.md. The full M1 and M2 acceptance matrix is still open.

## Start

Install stable Rust with Cargo. For language services and formatting install the matching components.

```sh
rustup component add rust-analyzer rust-src rustfmt clippy
cargo run --locked -j 1 -- /path/to/workspace
```

Pass a folder, Cargo.toml, or a source file. For multi-crate analysis open the workspace root. Without an argument the editor opens the current directory. Use a desktop session with D3D12 or Vulkan. Linux builds need the native development packages for the window system and graphics stack.

The repository sets one Cargo build job. Child tools inherit CARGO_BUILD_JOBS=1. This limits parallel compilation jobs, without pinning processes to a CPU.

## Try the workflow

1. Open a folder. The editor starts restricted every time. You can edit, search, preview replacements and save without starting workspace tools. Drafts and open tabs are stored in plaintext in your user-local RustyIDE data directory. Reopen the same root to recover them.
2. Choose **Restricted · Trust** only for code you trust. This starts rust-analyzer and loads Cargo metadata. Build scripts, macros, project configuration and executables run with your permissions. Retry a navigation request if indexing is still underway.
3. Put the caret on a Rust symbol. Use Ctrl+B for definition, Alt+F7 for references, Ctrl+Q for docs, Ctrl+Space for completion and Ctrl+P for signature help. Shift+F6 focuses the rename field. Enter the new name and review the diff. Apply edits to buffers and use **Undo group** to reverse them before further changes. Ctrl+Alt+L previews formatting.
4. Ctrl+F opens search. Regex replacements accept capture groups. Ctrl+S saves all buffers. Build, Check, Clippy, Run, Doc and Test also save first. Ctrl+F9 builds. Compiler diagnostic links open the indicated source lines.
5. In **Cargo**, select the package and target, expand **Run options**, choose **List tests**, click a full name and choose **Test target**. A blank name runs the target suite. Shift+F10 repeats the most recent command. Ctrl+F2 stops it. **Git** displays status and staged or unstaged diffs.

## Terminal and design

Press Alt+F12 in a trusted workspace to open an interactive shell. Use Output for task logs. See [design decisions](slop_docs/design.md) and [terminal behavior](slop_docs/terminal.md). The embedded Inter and JetBrains Mono fonts are distributed under the [SIL Open Font License](assets/fonts/OFL.txt).

## Headless verification

```sh
cargo test --locked --offline -j 1 -- --include-ignored --test-threads=1
```

Run after caching dependencies. The ignored integration test needs rust-analyzer, rust-src, Cargo and a working native linker. It creates two temporary crates, follows a cross-crate definition, renames a public function, builds and runs the selected test twice alongside an intentionally failing unselected test. The UI tests run egui frames in memory. The opt-in render_workspace test uses a wgpu adapter to save previews to target/preview-*.png. No native window is opened.

## Current limits

- Single editor group and one running command. No project wizard, file management, multiple carets, folding, snippets, configurable keymap, saved run profiles, failed-test reruns or automatic target selection from the caret.
- Basic lexical highlighting and LSP support. No semantic colors, inlays, automatic check on save, comprehensive rename collision checks or file moves. Review diffs before applying. Outside-root navigation is restricted.
- Only files up to 8 MiB are opened. Directory scans, search, draft writes and text layout can pause the UI on large projects. Saves replace files individually. A multi-file save can partially succeed. External changes are polled and need manual conflict resolution.
- Program arguments split on whitespace. Task output is line buffered in memory. Git integration displays command output. The integrated terminal supports one shell session. No debugger yet.
- Native graphics, IME, GPU recovery and Linux compatibility require separate platform testing.