# xbemod-rust — Project Status

**Last audited:** 2026-12-11
**Branch:** `main`
**HEAD:** `6d569ad Merge feat/attack-loop-cycle into main`

This document reflects the *current* source tree, verified directly from code and git history.
For the original design/roadmap, see [`plan.md`](plan.md). Historical task plans remain
in `.kilo/plans/` (gitignored/tool-managed).

---

## 1. Verified baseline

| Check | Result |
|---|---|
| `cargo check --workspace` | ✅ success (pre-existing warnings only) |
| `cargo test --workspace` | ✅ all unit tests passing, 0 failed |

---

## 2. Completed milestones (verified in source)

| Milestone | Commit(s) | Evidence |
|---|---|---|
| GUI Config Wiring | `7830d68` / `baa70be` | `xbemod-gui/src/app.rs`: `build_runtime_profile`, profile save/create, roundtrip test. `settings.rs`: all config tabs. |
| Emulator pre-flight + live GUI logs | `0d62711` / `76639fc` | `xbemod-emulator/src/session.rs`: display check + auto-reconfigure (`1080x760 @ 160 dpi`). `xbemod/src/main.rs`: `GuiLogLayer`. `xbemod-gui`: `push_global_log` + `logs_tab`. |
| Modern GUI polish | `58b21b0` | `theme.rs`, `widgets.rs`, KPI dashboard, Phosphor icons. |
| ADB daemon isolation + auto-reconnect | `387af2a` | `xbemod-emulator/src/lib.rs`: `DEFAULT_ADB_SERVER_PORT = "5039"`, env injection `ANDROID_ADB_SERVER_PORT`; `mumu_adb.rs`: reconnect + relaunch. |
| Auto-upgrade wiring + loop/potion logging | `e4216d1` | `UpgradeConfig` auto-upgrade fields; `From<&UpgradeConfig> for AutoUpgradeConfig`; `Bot::new`; `check_builder_potion`; runner report refresh. |
| Switch Account | `bce9577` | `xbemod-core/src/village/mod.rs::switch_account`; CLI `switch-account <ACCOUNT_NUMBER>`. |
| Attack OCR, Dynamic Diamond, EBO & Battle Popups | `6eb2888` .. `c20c7db` | `attack/search.rs`, `attack/smart_farm.rs`, `attack/roi.rs`, `attack/bar.rs`, `EndBattleConfig`, `coc-damage` OCR, `own_storage_full`, `AttackBar`, `BattleCardChoice`, `ConfirmSurrenderWindow`, `ReturnHomeLose`, `start_account`. |
| StarBonusPage, Smart Spells & Attack Report | `9874e82` / `5801177` | `StarBonusPage`, `attack/report.rs`, GUI `Attack Report` tab (`Logs/attack_report.txt` & `Logs/attack_log.csv`), smart spells, ReturnHome Gain & Win Bonus OCR fields. |
| Clan Chat Request & Donate + Vision Tester | `50d090f` / `4b211e6` | `donate/mod.rs` & `donate/roi.rs`, `chat_new_badge`, `donate_window_anchor.png` relative troop/siege/spell scan, CLI `test-donate`, GUI `1150x900` + Vision Tester cards. |
| Scenery Calibration Audit & 1080x760 Scaling | `a086aeb` | `scenery.rs`: `resolve_stone_ref_1080`, `format_scenery_tag`; `objects.rs`: `audit_scenery_templates`, `check_scenery_calibration`; `view.rs`: `DEFAULT_RES_SCALE` ref scaling; CLI `list-sceneries`, `findstone --all`. |
| Donate Chat Scroll/Request Vision, MS 1080x760 & Slim Header | `d2dc326` | `scroll_up`/`scroll_down` navigation, grey-button protection (`is_slot_active`), `ScreenStep::RequestWindow`, scenery `MS` calibrated (**7/58** total: `DS, DM, CS, JS, MA, EG, MS`), split Vision Tester status + unified slim header pill. |
| `ProblemKind` Classifier, Halt-Attack Storage Full & Multi-Attack Cycle Loop | `17534a3` / `6d569ad` | `screen.rs`: `ProblemKind` crop classifier (`assets/templates/problem/`), `XbeModError::UpdateRequired` immediate bot stop; `village/report.rs`: `main_storage_full` (`has_dark` guard) + `Test Main Storage`; `config.rs`/`bot.rs`/`settings.rs`: `HaltAttackWhen`, `HaltAttackAction` (`SkipAttack`/`ExcludeFromSwitch`/`StopBot`), `skip_collect_when_full`, `attacks_per_cycle` (`1..=10`), `FirstCheck` -> Chat -> `attack_loop` -> post-attack hooks -> `switch_or_halt_at_end`. |

---

## 3. Crate status

### `crates/xbemod` (CLI)
- Commands: `run` (`--gui`), `gui`, `list-profiles`, `list-instances`, `emulator-info`,
  `set-resolution`, `set-renderer`, `set-density`, `set-font-scale`, `rename`,
  `set-window`, `stop`, `village-report`, `doctor`, `zoomout`, `centerbase`,
  `getvillagesize`, `getvillagesizeall`, `findstone` (`--all`), `findtree`,
  `list-sceneries` (`--calibrated` / `--uncalibrated`), `collect`, `test-upgrades`,
  `test-upgrade-flow`, `test-account-detection`, `switch-account`,
  `test-loot-ocr`, `test-attack-bar`, `test-donate` (`--no-request`).
- `setup.rs`: `setup_bot` connects the emulator session, loads auto-upgrade/attack/donate
  assets and OCR fonts (`coc-ms`, `coc-Builders`, `coc-attack`, `coc-damage`, etc.).
- Interactive headless console: `/start`, `/pause`, `/resume`, `/stop`, `/status`, `/help`.
- `GuiLogLayer` forwards `tracing` events to the GUI log buffer.

### `crates/xbemod-common`
- `BotConfig` sections: `general` (incl. `switch_accounts`, `start_account`), `attack`
  (incl. `EndBattleConfig`), `search` (incl. `attacks_per_cycle`, `HaltAttackWhen`,
  `HaltAttackAction`, `skip_collect_when_full`), `upgrade`, `donate`, `notify`,
  `scheduler`, `advanced`; all `#[serde(default)]`.
- `XbeModError` includes `UpdateRequired` for clean halt when CoC demands a store update.
- `load_config`, `save_config`, `validate_config`, `Profile`, `list_profiles`.

### `crates/xbemod-core`
- `bot.rs`: structured `main_loop_iteration`:
  1. `ensure_ready` + `InitiateSwitchAcc` (`pending_start_account`)
  2. `first_check_routine` (`recover_main_screen` -> `converge_view` -> `VillageReport` & TH -> auto-upgrade if halted & builder ready -> re-converge -> re-check halt)
  3. Clan Chat (`has_badge` -> `donate -> request`, else `request -> donate`)
  4. `attack_loop` (`attacks_per_cycle` 1..=10: search/attack -> recover -> chat, with mid-loop storage check)
  5. `collect_resources` (respects `skip_collect_when_full`), post-attack stubs (`check_daily_bonus`, `check_achievements`, `collect_clan_capital_gold`), unified `run_upgrade_phase`, stub `builderbase_routine`
  6. `switch_or_halt_at_end` (`SkipAttack`, `ExcludeFromSwitch`, `StopBot`, normal account rotation)
  - Exits cleanly on `XbeModError::UpdateRequired` without restart/relaunch loops.
- `screen.rs`: `CoCScreenConfig`, `ScreenStep` (incl. `RequestWindow`, `DonateWindow`,
  `UpdateAvailable`, `StarBonusPage`, `ConfirmSurrenderWindow`, `BattleCardChoice`, etc.),
  `MainKind`, `ProblemKind` crop classifier (`problem_crop_rect`, `assets/templates/problem/*.png`,
  `Logs/problem_crops/` debug dumps), `dismiss_screen_step_with_image`, `wait_main_screen`.
- `village/`: `zoomout`/`converge_view`, `collect_resources`, `manage_shield` (log-only),
  `switch_account`, `objects` (`audit_scenery_templates`), `size`, `scenery` (**7/58**
  calibrated for 1080x760), `report.rs` (`VillageReport` OCR + `detect_main_storage_full`
  with `has_dark` guard + `inspect_main_storage`).
- `attack/`: `search.rs`, `smart_farm.rs`, `roi.rs`, `bar.rs`, `report.rs` (loot totals + CSV/txt logs), `attack_csv.rs`.
- `donate/`: `mod.rs` & `roi.rs` (chat badge check, scroll-button navigation, grey-button protection, request & quick-donate).
- `auto_upgrade/`: `models`, `assets`, `roi`, `vision`, `scoring`, `actions`, `apprentice`, `runner`.
- `vision_test.rs`: diagnostic helpers for donate/scroll/request/donate-btn/upgrade/attack.

### `crates/xbemod-emulator`
- `EmulatorControl`, `DEFAULT_ADB_SERVER_PORT = "5039"`, `session.rs` (`1080x760 @ 160 dpi`),
  `mumu_adb.rs`, `minitouch.rs`, `capture.rs`.

### `crates/xbemod-gui`
- `app.rs`: 6-tab sidebar (Dashboard, Attack Report, Village, Vision, Settings, Logs),
  unified slim header status pill, per-card Vision Tester status (incl. `All sceneries (58)`,
  `Audit Templates`, `Test Chat Scroll Btns`, `Test Request Button`, `Test Donate Button`,
  `Test Main Storage`, EBO & ReturnHome loot tests), background worker + `RunState`.
- `settings.rs`: all config tabs including `Search -> Halt Attack (Storage Full)` & `Attacks per cycle`.

### `crates/xbemod-vision`
- `capture.rs`, `color.rs`, `template.rs` (`TemplateMatcher`, `RegionCache`), `ocr/mod.rs` (ZNCC segment OCR).
- `build.rs` remains a stub (no asset embedding yet).

### `crates/xbemod-ipc`
- `manager.rs` remains a placeholder (`acquire_lock`, `send_command`, `InstanceLock::release` are no-ops).

---

## 4. Known gaps / attention items

### 4.1 Live testing & calibration remaining
- **Live `Request & Donate` full verification**: verify `Test Chat Scroll Btns`, `Test Donate Button`, and CLI `test-donate --no-request` / `test-donate`.
- **`ReturnHome` loot ROIs (`attack/roi.rs`)**: calibrate & live-test `gain_gold`, `gain_elixir`, `gain_dark`, `win_bonus_*`, and fonts (`coc-wingain`, `coc-winbonus`).
- **Remaining Sceneries (51/58)**: calibrate remaining 1080x760 sceneries and replace legacy out-of-ROI hints (`stoneTD-89-203`, `treeSM-62-123`).
- **Attack assets**: complete digits `0, 3, 5, 7, 9` in `assets/ocr_symbols/coc-troopcount/`, update `StoneS` in `assets/templates/attack_bar/`, populate `smartfarm/` & `spells/` templates, and audit CSV attack flow.
- **Problem popup templates (`assets/templates/problem/`)**: `update.png` and `anyone_there.png` are present; optionally add `another_device.png` (needed to trigger the 5-minute cooldown) and `connection_lost.png` / `out_of_sync.png` as encountered.

### 4.2 Missing auto-upgrade templates
`auto_upgrade/assets.rs` still logs missing file warnings at startup for paths in [`auto-upgrade-assets-todo.md`](auto-upgrade-assets-todo.md), and `auto_upgrade/roi.rs` / `find_th_in_upgrade_progress` / `read_builder_count` still need calibration/implementation.

### 4.3 Config wiring & placeholder hooks
- `bot.rs` intervals (`cycle_interval = 30s`, `attack_interval = 0s`, `collect_interval = 600s`, `upgrade_interval = 300s`) are still hardcoded in `Bot::new`, not read from `BotConfig`.
- `scheduler`, `notify`, and parts of `AdvancedConfig` are not yet wired into the `bot.rs` loop.
- Post-attack & BB hooks in `bot.rs` (`check_daily_bonus`, `check_achievements`, `collect_clan_capital_gold`, `builderbase_routine`) are currently log-only stubs.
- `village/mod.rs::manage_shield` is log-only; `xbemod-ipc` and `xbemod-vision/build.rs` are stubs.

---

## 5. Recommended next steps
1. Run live tests for `Request & Donate` (`test-donate`) and `ReturnHome` loot calibration (`Test ReturnHome Loot`).
2. Test `Halt Attack (Storage Full)` + `attacks_per_cycle` + `ProblemKind` (`another_device.png` capture when encountered) live on MuMu.
3. Calibrate remaining high-frequency sceneries (51/58) and clean up `stoneTD-89-203` / `treeSM-62-123`.
4. Complete attack OCR/template assets (`coc-troopcount/`, `StoneS`, `smartfarm/`, `spells/`) and audit CSV attack flow.
5. Wire hardcoded intervals in `Bot::new` from `BotConfig`, implement post-attack hooks (`daily_bonus`, `achievements`, `clan_capital_gold`, `builderbase_routine`), and clean up missing `auto_upgrade` template warnings.