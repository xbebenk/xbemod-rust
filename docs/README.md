# xbemod-rust Documentation

Index of project documentation. Project Markdown files live under `docs/`.
Kilo task plans remain in `.kilo/plans/` (gitignored/tool-managed).

| Document | Description |
|---|---|
| [`PROJECT_STATUS.md`](PROJECT_STATUS.md) | Current verified status: milestones, crate state, gaps, and next steps (updated 2026-12-11). |
| [`plan.md`](plan.md) | Original design/roadmap plus chronological progress log. |
| [`auto-upgrade-assets-todo.md`](auto-upgrade-assets-todo.md) | Required auto-upgrade template assets and their 1080x760 ROIs. |
| [`center-base-plan.md`](center-base-plan.md) | Historical plan for the initial git setup and `.gitignore` cleanup. |

## Quick facts

- Workspace: `xbemod-common`, `xbemod-vision`, `xbemod-emulator`, `xbemod-core`,
  `xbemod-gui`, `xbemod-ipc`, plus the `xbemod` CLI and `xtask`.
- Target display: **1080x760 @ 160 dpi**.
- Isolated ADB server port: **5039**.
- Baseline: `cargo check --workspace` clean; `cargo test --workspace` all passing.
