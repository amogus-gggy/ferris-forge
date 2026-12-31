# Contributing to Ferris Forge

For a bug fix, start with the smallest project or sequence of actions that reproduces the problem. For a feature that changes how people edit, save or run code, describe the expected workflow in an issue or the pull request.

## Set up a checkout

Follow the [build prerequisites](README.md#build-and-run). Install the stable Rust toolchain and its matching components. Work on a branch based on `main`.

```sh
rustup toolchain install stable --profile minimal --component rustfmt,clippy,rust-src,rust-analyzer
git switch -c fix/describe-the-change
rustup target add wasm32-unknown-unknown
cargo build-plugins
cargo build --locked
cargo run --locked --example install_plugins -- --enable-rust --enable-git
cargo test --locked -- --test-threads=1
```

The test thread setting serializes the tests separately. Neither command opens a desktop window.

## Find the right module

| Area | Files |
| --- | --- |
| Startup and IDE composition | [main.rs](src/main.rs) |
| Project lifecycle, trust, recovery and close requests | [workspace.rs](src/workspace.rs), [session.rs](src/session.rs) |
| File loading, UTF-16 offsets, edit ranges and safe writes | [files.rs](src/files.rs) |
| Open buffers, navigation history and edit previews | [buffers.rs](src/buffers.rs), [edits.rs](src/edits.rs) |
| Frame updates, shortcuts, dialogs and integration tests | [ui.rs](src/ui.rs) |
| Window controls, colors, typography and icons | [chrome.rs](src/chrome.rs), [icons.rs](src/icons.rs) |
| Tabs, highlighting, project tree and Cargo targets | [editor.rs](src/editor.rs), [explorer.rs](src/explorer.rs) |
| Source navigation, search and Rust support | [navigation.rs](src/navigation.rs), [search.rs](src/search.rs), [Rust plugin](plugins/rust/src/lib.rs) |
| Language server, processes and terminal | [language.rs](src/language.rs), [lsp.rs](src/lsp.rs), [run.rs](src/run.rs), [terminal.rs](src/terminal.rs) |
| Wasm runtime, loader, ABI and integration tests | [wasm.rs](src/wasm.rs), [highlighting.rs](src/highlighting.rs), [plugins.rs](src/plugins.rs), [SDK](plugin-sdk/src/lib.rs), [plugin_tests.rs](src/plugin_tests.rs) |
| Git commands, status parsing and desktop bridge | [Git plugin](plugins/git/src/lib.rs), [Git host](src/git.rs), [panel](src/git_ui.rs) |
| Offscreen rendering | [render_test.rs](src/render_test.rs) |

## Verify a change

Run the checks relevant to your work. The default test suite includes a real shell command in a temporary directory, in-memory UI interactions and file recovery tests.

```sh
cargo fmt --all -- --check
cargo test --locked -- --test-threads=1
cargo test --locked -- ui::tests::cross_crate --ignored --exact
cargo test --locked -- ui::render_test::render_workspace --ignored --exact
```

- **Language services** require `rust-analyzer`, `rust-src`, Cargo and a native linker. The cross-crate test loads the Rust Wasm module, creates two temporary packages, follows a definition, previews source, checks callers and code actions, renames a public function and runs the chosen test twice. A failing sibling test must remain filtered out.
- **Rendering** needs a wgpu adapter. Linux CI uses Mesa Lavapipe. Review the resulting `target/preview-*.png` files for clipping, focus indicators and contrast. The test renders without creating a window. It does not verify the host window manager or IME.
- **Terminal** changes can be checked independently with `cargo test --locked shell_roundtrip`. Keep test input independent of the developer’s home directory and shell configuration.
- **Wasm plugins** require `cargo build-plugins` before `cargo test --locked -- plugins:: --include-ignored --test-threads=1`. Run `cargo test --locked -p forge-git -p forge-plugin` for guest-side tests and `cargo test --locked -- git:: --include-ignored --test-threads=1` for the desktop Git bridge. The Python test uses `python` on PATH with `python-lsp-server[autopep8,pyflakes]`. See the [plugin guide](slop_docs/plugins.md) for setup.
- **Dependencies** should include the corresponding `Cargo.lock` change. After the dependencies are cached, add `--offline` to Cargo commands to verify local operation.

[GitHub Actions](.github/workflows/ci.yml) builds the executable and runs the editor, shell and language service tests on Linux x64, Windows x64 with MSVC and macOS ARM64. Linux also checks formatting and offscreen rendering.

## Review checklist

- Keep project commands, shells and language servers behind workspace trust. Opening a folder in restricted mode must work without invoking them.
- For changes to editing or saving, test a dirty buffer and an external file change. Preserve the user’s original bytes when a write fails.
- Add a regression test for the behavior you changed. Use a temporary workspace and session path when testing recovery or preferences.
- Keep generated executables, logs and local state out of the commit. Review screenshots for personal paths and source code before sharing them.

## Open a pull request

Explain what changed, how to reproduce the old behavior and what you verified. Include the OS, toolchain and commands you ran. For interface changes, add a screenshot or describe the interaction. Call out any untested platform or migration risk so reviewers can focus their checks.

For changes to the Git panel or keymap, inspect the offscreen renders in `target/preview-git.png`, `target/preview-settings.png` and `target/preview-settings-small.png`. Check `target/preview-plugins.png` after changing module controls. The Git integration test uses a temporary working tree and a local bare remote.
