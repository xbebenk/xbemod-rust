# xbemod-rust — Project Status

**Last audited:** 2026-12-09
**Branch:** `main` (audit), worktree clean
**HEAD:** `dfc10a8 Merge branch 'fix/auto-upgrade-wiring'`

This document reflects the *current* source tree, verified directly from code and commands.
For the original design/roadmap, see [`plan.md`](plan.md). Historical task plans remain
in `.kilo/plans/` (gitignored/tool-managed).

---

## 1. Verified baseline

| Check | Result |
|---|---|
| `cargo check --workspace` | ✅ success (pre-existing warnings only) |
| `cargo test --workspace` | ✅ **69 passed, 0 failed, 0 ignored** |

Unit-test breakdown: ocr-symbol-converter 1, xbemod lib 1, xbemod main 0,
xbemod-common 6, xbemod-core 24, xbemod-emulator 18, xbemod-gui 3,
xbemod-ipc 3, xbemod-vision 12, xtask 1. Doc-tests: 0.

---

## 2. Completed milestones (verified in source)

| Milestone | Commit(s) | Evidence |
|---|---|---|
| GUI Config Wiring | `7830d68` / `baa70be` | `xbemod-gui/src/app.rs`: `build_runtime_profile`, profile save/create, roundtrip test. `settings.rs`: all config tabs. |
| Emulator pre-flight + live GUI logs | `0d62711` / `76639fc` | `xbemod-emulator/src/session.rs`: display check + auto-reconfigure. `xbemod/src/main.rs`: `GuiLogLayer`. `xbemod-gui`: `push_global_log` + `logs_tab`. |
| Modern GUI polish | `58b21b0` | `theme.rs`, `widgets.rs`, KPI dashboard, Phosphor icons. |
| ADB daemon isolation + auto-reconnect | `387af2a` | `xbemod-emulator/src/lib.rs`: `DEFAULT_ADB_SERVER_PORT = "5039"`, env injection `ANDROID_ADB_SERVER_PORT`; `mumu_adb.rs`: reconnect + relaunch. |
| Auto-upgrade wiring + loop/potion logging | `e4216d1` | `UpgradeConfig` auto-upgrade fields; `From<&UpgradeConfig> for AutoUpgradeConfig`; called in `Bot::new`; `check_builder_potion -> Result<bool>`; runner refreshes report and reopens menu; `bot.rs` skip/cooldown logs; GUI Upgrades cards. |
| Switch Account | `bce9577` | `xbemod-core/src/village/mod.rs::switch_account`; CLI `switch-account <ACCOUNT_NUMBER>`. |

---

## 3. Crate status

### `crates/xbemod` (CLI)
- Commands: `run` (`--gui`), `gui`, `list-profiles`, `list-instances`, `emulator-info`,
  `set-resolution`, `set-renderer`, `set-density`, `set-font-scale`, `rename`,
  `set-window`, `stop`, `village-report`, `doctor`, `zoomout`, `centerbase`,
  `getvillagesize`, `findstone`, `findtree`, `collect`, `test-upgrades`,
  `test-upgrade-flow`, `test-account-detection`, `switch-account`.
- `setup.rs`: `setup_bot` connects the emulator session, loads auto-upgrade assets and
  4 OCR fonts; `capture_fresh_screen`; `resolve_target`; `load_ocr_fonts_into`
  sets `min_confidence = 0.60`.
- Interactive headless console: `/start`, `/pause`, `/resume`, `/stop`, `/status`, `/help`.
- `GuiLogLayer` forwards `tracing` events to the GUI log buffer.

### `crates/xbemod-common`
- `BotConfig` sections: `general`, `attack`, `search`, `upgrade`, `donate`, `notify`,
  `scheduler`, `advanced`; all `#[serde(default)]`.
- `load_config`, `save_config`, `validate_config` (profile/emulator non-empty,
  confidence 0.0–1.0).
- `Profile` + `list_profiles` in `profile.rs`; 6 unit tests.

### `crates/xbemod-core`
- `bot.rs`: `RunState {Running, Paused, Stopped}` loop, `ensure_ready`,
  `wait_main_screen`, `converge_view`, collect/upgrade cooldowns, auto-upgrade,
  multi-account rotation, responsive sleep.
- `screen.rs`: `CoCScreenConfig`, `ScreenStep`, `MainKind`, page helpers
  (logo/loading/main/welcome/goldpass/snackpack/chest/problem/builder/normal),
  `wait_main_screen`.
- `village/`: zoom/center, collect, shield (log-only), `switch_account`,
  objects/size/scenery/view/report.
- `village/report.rs`: `VillageConfig`, `VillageReport`, `run_village_report`
  (OCR gold/elixir/dark/gems/builders).
- `auto_upgrade/`: `models`, `assets`, `roi`, `vision`, `scoring`, `actions`,
  `apprentice`, `runner`.
- `attack_csv.rs`: CSV/attack parser + tests.
- `state.rs`: `BotState` enum.

### `crates/xbemod-emulator`
- `lib.rs`: `EmulatorControl` trait, `adb_server_port()` (env
  `XBEMOD_ADB_SERVER_PORT` → `ANDROID_ADB_SERVER_PORT` → `5039`),
  `TouchBackend`, `EmulatorInfo`, `MuMuPaths`.
- `session.rs`: `1080x760 @ 160 dpi` constants; `connect_mumu_session_with_progress`
  (detect → stop/reconfigure → launch → ADB → foreground → shared folder).
- `mumu_adb.rs`: tap/swipe/type/key/screenshot, reconnect serial, relaunch,
  `ensure_app_running`.
- `minitouch.rs`: persistent daemon, drag/tap scripts (`build_drag_script_with_delay`
  timing 250/10/1000 ms).
- `capture.rs`: `AdbMemoryCapture` with shared serial `Arc<RwLock<String>>`.

### `crates/xbemod-gui`
- `app.rs`: 5-tab sidebar (Dashboard, Village, Vision, Settings, Logs) + footer log;
  start/stop uses a background thread and shared `RunState`; global log buffer capped
  at 1000 entries.
- `settings.rs`: all config tabs (General, Attack, Search, Upgrade, Donate, Scheduler,
  Advanced, Profiles, Notify, Logs).
- `widgets.rs`, `theme.rs`: modern card/pill/toggle/CTA styling.
- Workspace deps: `egui = "0.28"`, `eframe = "0.28"`, `egui-phosphor = "0.6"`
  (exact patch resolved by `Cargo.lock`).

### `crates/xbemod-vision`
- `capture.rs`, `color.rs`, `template.rs` (TemplateMatcher), `ocr/mod.rs`
  (ZNCC segment-based OCR).
- `build.rs` is still a **stub** (warning only; no asset embedding yet).

### `crates/xbemod-ipc`
- `manager.rs` is still a **placeholder**: `acquire_lock`, `send_command`,
  `InstanceLock::release` are no-ops. `protocol.rs` defines the command enum.
  Not used by the runtime yet.

---

## 4. Known gaps / attention items

### 4.1 Missing auto-upgrade templates
`auto_upgrade/assets.rs` loads these paths, but they are absent on disk, producing
`os error 2` warnings at startup:

- `menu/gear_badge.png`
- `dialogs/upgrade_button.png` — **path mismatch**: the file exists as
  `menu/upgrade_button.png`
- `dialogs/confirm_button.png`, `dialogs/cancel_button.png`, `dialogs/th_warning.png`
- `dialogs/hero_hall.png`, `dialogs/magic_items.png`, `dialogs/apprentice_badge.png`
- `dialogs/keep_assign.png`, `dialogs/builder_potion.png`
- `dialogs/dialog_max_level.png`, `dialogs/dialog_not_enough.png`,
  `dialogs/dialog_hero_upgrade.png`, `dialogs/dialog_wall.png`

`menu/builder_menu_frame.png` exists but is not loaded by the current loader.
See [`auto-upgrade-assets-todo.md`](auto-upgrade-assets-todo.md).

### 4.2 Config not wired to runtime
- `switch_accounts` is declared on `Bot` and consumed by the loop, but is **never
  populated** from config → multi-account rotation is dormant.
- `cycle_interval` (30 s), `collect_interval` (600 s), `upgrade_interval` (300 s) are
  **hardcoded** in `Bot::new`, not read from `BotConfig`.
- `attack`, `search`, `donate`, `scheduler`, `notify` are GUI-only; core implementations
  do not exist yet.
- `AdvancedConfig` (`ocr_confidence`, `template_confidence`, `debug_images`, `headless`,
  `multi_instance`) is not consumed by the runtime.

### 4.3 Stubs / placeholders
- `auto_upgrade/actions.rs::find_th_in_upgrade_progress` always returns `false`.
- `auto_upgrade/actions.rs::read_builder_count` always returns `(0, 0)`.
- `auto_upgrade/roi.rs` coordinates are explicitly marked **placeholder, manual
  calibration required**.
- `village/mod.rs::manage_shield` only logs.
- `bot.rs::GameState` / state detection is not used by the main loop.
- `xbemod-ipc` is entirely placeholder.
- `xbemod-vision/build.rs` is an asset-embedding stub.
- Switch-account top pixel `(885, 363)` carries a `TODO` calibration note.

### 4.4 Switch-account drift from the original spec
The committed implementation (`bce9577`) currently uses:
- timeout `8 s`, interval `150 ms`, post-list wait `1500 ms`, post-switch wait `10 s`;
- switch-account pixel `(725, 178)` (spec draft used `(728, 128)`);
- top pixel `(885, 363)` (spec draft used `(666, 330)`; still TODO);
- list swipe x `885` (spec draft used `666`);
- only requires **non-empty** splitters (not exactly 3);
- after 5 failed drags it **continues** with a warning instead of aborting.

Confirm whether these newer coordinates are real calibration or a regression.

### 4.5 Documentation
- `plan.md` progress log stopped at 2026-12-07 before this audit; it has been updated
  in this reorg with the 2026-12-09 milestone entry.
- Historical `.kilo/plans/*.md` files remain in `.kilo/plans/` (gitignored/tool-managed).

---

## 5. Recommended next steps
1. Fix auto-upgrade asset paths and fill/remove missing templates so startup is warning-free.
2. Wire `switch_accounts` and interval values from `BotConfig`.
3. Implement `find_th_in_upgrade_progress` / `read_builder_count`, or mark them explicitly
   as unimplemented.
4. Re-verify switch-account coordinates `(885, 363)` and `(725, 178)` against a real screen.
5. Decide the fate of `xbemod-ipc` (implement or remove from the workspace).
6. Consider adding a root-level `README.md` or making `docs/README.md` the entry point.
