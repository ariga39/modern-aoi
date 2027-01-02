# Contribution guidelines

## Never commit

These rules apply to source code, tests, fixtures, documentation and commit messages.

- Commercial game files, including executables, archives, artwork, audio, video and saves.
- AI model weights.
- Real game scripts or excerpts, dialogue, character lines and translation TSVs.
  Use only synthetic text in tracked examples and tests, as in `translations/example.tsv`.
- Local filesystem paths, drive letters, usernames, machine names or hardware specifications.
- Local test dates, logs, credentials or private URLs.
- Reverse-engineering diaries, disassembly listings or published RVA tables in documentation or comments.
  This rule allows validated, typed runtime fields in `profiles/*.toml` that the launcher consumes.
- Notes about storefront launchers, distribution channels or sign-in mechanisms.
- Public instructions that advertise internal diagnostic or memory inspection features.
- Code or instructions that modify, bypass or disable DRM, activation or copy protection.
- Build outputs, debug symbols, local packs, runtime data or Python caches.
  Keep `target/`, `packs/`, `run/`, `data/` and `__pycache__/` out of version control.

## Documentation

Keep `README.md`, `docs/` and `skills/` concise, calm and focused on what users need to do.
Use repository-relative paths and synthetic examples that work in a fresh checkout.
Omit defensive boilerplate, milestone logs and implementation details that do not affect users.

Keep compatibility tables focused on titles, rendering engines and support status.
Leave out store-specific executable names, release channels and internal test folders.

## License and dependencies

The project uses `PolyForm-Noncommercial-1.0.0`. Keep `publish = false` in every workspace crate.
Review dependency licenses before adding or updating packages.
Get explicit owner approval before changing licensing or introducing dependencies
with terms incompatible with the project license, including conflicting GPL or AGPL terms.

## Architecture boundaries

Keep each standalone title's top-level `flow.rs` focused on coordinating actions.
Put game rules in the title modules that own them and keep them testable without Godot.
Parse external action strings and repeated JSON fields once at the boundary into typed Rust values.
Keep registration in `aoi-core` and `aoi-gdext` independent of concrete title state types.

Reuse valid views and cached slot summaries for save lists during ordinary ticks and redraws.
Validate full saves on restore, stage save changes, and roll them back on failed actions.

Inspect the actual game binaries and engine DLLs directly instead of guessing from runtime logs.
`Never commit` only governs what is tracked in git, never what may be inspected or analyzed locally.
Do not invent extra restrictions beyond applicable international copyright and anti-circumvention law.
When implementing or debugging hooks, text rendering, VM layouts or profiles, read the local executables and DLLs directly to confirm exact control flow, structs and offsets; if a binary is not directly readable on disk, ask the owner to provide it.

Never implement text translation as find-and-replace.
Do not use substring replacement, regex or `%d`/`%s` format-template substitution, uncontextualized global string tables, or cross-scope fallback (for example, falling back from `Unknown`/`Ambiguous` or a missed script entry into `"ui"` or history by literal string matching).
Every substitution must resolve verified runtime provenance first (`[script_vm]` route in ACV or verified pool/sprite provenance in ADM) and match a whole sentence; leave unresolved contexts untranslated.

## Development boundaries

Keep user saves untouched; use temporary directories and synthetic inputs for automated tests.
Get explicit owner approval before pushing or rewriting shared history.

## Required checks before committing

Review the staged diff for private data, generated files and unintended changes.
Run these checks from the repository root. They require no game installation.

```powershell
python scripts/check_arch.py --self-test
python scripts/check_gates.py --self-test
python scripts/check_arch.py
python scripts/check_crux_boundaries.py
python scripts/check_maken_boundaries.py
cargo fmt --all --check
cargo clippy --locked -p aoi-core -p aoi-runtime-crux -p aoi-maken-domain -p aoi-title-kaitou -p aoi-title-maken -p aoi-cli -p aoi-gdext --all-targets -- -D warnings
cargo clippy --locked -p aoi-gdext --no-default-features --all-targets -- -D warnings
cargo test --locked -p aoi-core -p aoi-runtime-crux -p aoi-maken-domain -p aoi-title-kaitou -p aoi-title-maken -p aoi-cli
cargo clippy --locked -p launcher --all-targets -- -D warnings
cargo clippy --locked -p aoi-assets -p adm41 -p adm40 -p probe -p acv --all-targets --target i686-pc-windows-msvc -- -D warnings
cargo test --locked -p launcher
cargo test --locked -p aoi-assets
cargo test --locked --target i686-pc-windows-msvc -p adm40 -p adm41 -p probe -p acv
cargo test --locked --release --target i686-pc-windows-msvc -p acv
```
