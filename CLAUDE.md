# BlastApp

Local BLAST runner for ONT reads: QC → host depletion (deacon) → BLAST vs nt → taxonomy → report → Excel export.
Architecture and milestones: `PLAN.md`.

## Conventions

- Comments: short, professional, describe what the code does. No references to history, situations or discussions.
- Commits: short, professional, conventional prefix (`feat:`, `fix:`, `add:`, `style:`, `docs:`, `refactor:`, `test:`, `chore:`). Milestone-sized commits, no commit inflation. No AI attribution.
- Versions and tags without `v` prefix (`0.1.0`).
- UI: plain, functional, user-friendly desktop-tool look. No decorative effects.

## Layout

- `crates/core` — pipeline, storage (DuckDB), report, export, DB manager. No UI code.
- `crates/cli` — `blastapp-cli`, headless front-end to core.
- `packaging/` — pinned tool versions (`tools.toml`) and `fetch-tools.sh` (BLAST+, deacon → `packaging/vendor/bin`).

## Commands

- `./packaging/fetch-tools.sh` — fetch bundled tools for development.
- `cargo test --workspace`
