# xbemod-rust Documentation

Index of project documentation. User-facing docs live at the repository root; engineering & historical planning docs live under `docs/`.

| Document | Description |
|---|---|
| [`../README.md`](../README.md) | Overview, feature summary, contributor/fork policy, and "Where to Look" crate map. |
| [`../GUIDE.md`](../GUIDE.md) | User & setup guide (MuMu 12 / BlueStacks 5, GUI tabs, CLI diagnostics, troubleshooting). |
| [`PROJECT_STATUS.md`](PROJECT_STATUS.md) | Current verified status: milestones, crate breakdown, and remaining stubs (updated 2026-12-20). |
| [`plan.md`](plan.md) | Original design/roadmap plus chronological progress log (through 2026-12-12). |
| [`auto-upgrade-assets-todo.md`](auto-upgrade-assets-todo.md) | Auto-upgrade template assets reference and 1080x760 ROIs. |
| [`todo_bb`](todo_bb) | Builder Base 2.0 implementation notes & template paths. |
| [`center-base-plan.md`](center-base-plan.md) | Historical plan for the initial git setup and `.gitignore` cleanup. |
| [`i18n.md`](i18n.md) | Contributor guide for adding new UI/Discord/telemetry languages (`locales/*.toml`). |

## Quick facts

- Workspace crates: `xbemod-common`, `xbemod-vision`, `xbemod-emulator`, `xbemod-core`, `xbemod-gui`, `xbemod`, plus `xtask` and `tools/ocr-symbol-converter`.
- Target display: **1080x760 @ 160 dpi** (Windows; MuMu 12 & BlueStacks 5).
- Isolated ADB server ports: **5039** (MuMu / shared Google SDK) and **5041** (BlueStacks `HD-Adb.exe`).
- Baseline: `cargo check --workspace` clean; `cargo test --workspace` all passing.