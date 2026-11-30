# Repository Guidelines

## Project Structure & Module Organization

PropertyModifier is a portable Windows metadata editor built with Rust 2024 and Slint. Keep it native and single-file: do not add WebView, Tauri, Node, .NET, Java, or Office/Adobe runtime dependencies.

- `src/main.rs`: application entry point.
- `src/app.rs`: UI controller, theme handling, and Windows Shell integration.
- `src/drop_target.rs`: native OLE drag-and-drop target.
- `src/metadata/`: format detection, readers/writers, and atomic saves.
- `ui/`: Slint components, palette, manifest, and embedded assets.
- `tests/fixtures/`: test files; tests live in `src/metadata/tests.rs`. Regenerate fixtures with `scripts/create_fixtures.py`.
- `preview/`: native UI screenshots. `dist/` contains release output.

## Build, Test, and Development Commands

Use Rust stable with the MSVC toolchain on Windows 10/11 x64.

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --no-fail-fast
cargo run --bin PropertyModifier
cargo build --release --bin PropertyModifier -j 4
```

`.cargo/config.toml` pins x86_64 MSVC and the static CRT. Keep the release executable portable. Never commit `target/`; if disk space is limited, set `CARGO_TARGET_DIR` outside the repository.

## Coding Style & Naming Conventions

Use `rustfmt` defaults and four-space indentation for Rust and Slint. Use `snake_case` for modules/functions/variables, `PascalCase` for types and Slint components, and `SCREAMING_SNAKE_CASE` for constants. Return fallible operations as `Result` with contextual errors.

Use semantic colors from `ui/theme.slint`, never hard-coded palette values. Preserve the frameless title bar, scrollbar-free `Flickable` layouts, custom dropdown, focus synchronization, and caret visibility. Keep the native OLE drop target; Slint `DropArea` does not work for Explorer files here. Encrypted/signed files must remain read-only, and atomic replacement, backups, and attribute preservation must not be bypassed.

## Testing Guidelines

Add behavior-focused tests to `src/metadata/tests.rs`, copying fixtures into temporary directories. Follow names such as `loads_and_saves_pdf_info`. No coverage threshold is configured; cover successful round trips and read-only/error paths.

Regenerate fixtures only for format-contract changes and review binary diffs deliberately. For GUI changes, smoke-test on Windows with Office/PDF samples, Explorer drag-and-drop, theme switching, long title/notes values, and backup verification.

## Commit & Pull Request Guidelines

There is no commit history yet. Prefer Conventional Commits, for example `fix(ui): keep caret visible in long fields`.

Pull requests should summarize the change, affected formats or UI areas, test results, and data-safety risks. Add before/after screenshots for visual changes and link related issues.
