# xbemod-rust — Project Status

**Last audited:** 2026-12-12
**Branch:** `main`
**Baseline commit:** `67ea14b` (+ village housekeeping & docs sync)

This document reflects the *current* source tree, verified directly from code and git history.
For the original design/roadmap, see [`plan.md`](plan.md). Historical task plans remain
in `.kilo/plans/` (gitignored/tool-managed).

---

## 1. Verified baseline

| Check | Result |
|---|---|
| `cargo check --workspace` | ✅ success |
| `cargo test --workspace` | ✅ all unit tests passing, 0 failed |

---

## 2. Completed milestones (verified in source)

| Milestone | Commit(s) | Evidence |
|---|---|---|
| GUI Config Wiring | `7830d68` / `baa70be` | `xbemod-gui/src/app.rs`: profile save/create, roundtrip test. `settings.rs`: all config tabs. |
| Emulator pre-flight + live GUI logs | `0d62711` / `76639fc` | `xbemod-emulator/src/session.rs`: display check + auto-reconfigure (`1080x760 @ 160 dpi`). `xbemod/src/main.rs`: `GuiLogLayer`. `xbemod-gui`: `push_global_log` + `logs_tab`. |
| Modern GUI polish, responsive layout & tray | `58b21b0`, `6ae6b0f` | `theme.rs`, `widgets.rs`, KPI dashboard, Phosphor icons, collapsible sidebar, app icon & system tray. |
| ADB daemon isolation + auto-reconnect + BlueStacks 5 | `387af2a`, `6307e94`, `7df0775` | `DEFAULT_ADB_SERVER_PORT = "5039"`, `mumu_adb.rs`, `bluestacks.rs`, `shared_prefs` (`149fdea`), tolerant screen checks & zoom_in. |
| Auto-upgrade wiring, potions, TH warning & defaults | `e4216d1`, `f838bb4`, `31ce4b6`, `1a1873f` | `UpgradeConfig`, `From<&UpgradeConfig> for AutoUpgradeConfig`, `check_builder_potion`, `th_warning.png`, `DEFAULT_IGNORED_UPGRADES` + GUI `Defaults` button. |
| Switch Account & General cleanup | `bce9577`, `8958954` | `village/mod.rs::switch_account`, CLI `switch-account <N>`, account nicknames & `start_account`. |
| Attack OCR, Dynamic Diamond, EBO & Battle Popups | `6eb2888` .. `c20c7db`, `6319f36`, `e921309` | `attack/search.rs`, `attack/roi.rs` (`amount_after_x_crop = 35`), `attack/bar.rs`, `EndBattleConfig`, `coc-damage` OCR, enemy DE icon check, digit despeckle/splitting, `BattleCardChoice` 7.5s non-blocking cooldown. |
| SmartFarm & Smart Spells overhaul | `9874e82`, `2a0edc4`, `55acaf7`, `6307e94` | Quadrant scoring (`collector`/`storage`/`townhall`), tank-first deploy waves, tactical Hero roles (`hero_delays`), Siege/CC wave, pre-troop EQ/Zap, mid-battle Freeze (TH12+, Eagle, Monolith, active Inferno) / Rage / Heal / Jump / Poison, 46–49% emergency Zap, `Test SmartFarm Plan`. |
| Clan Chat Request & Donate + Vision Tester | `50d090f` .. `d2dc326`, `283027d`, `7669523` | `donate/mod.rs` & `donate/roi.rs`, `chat_new_badge`, `scroll_up`/`scroll_down`, grey-button protection, RGB requested strip scan, `Test Donate (Full Loop)` (+ optional Request CC), embedded assets (`872a0b5`). |
| Scenery Calibration, `RegionCache` 1x1 & Own TH Persistence | `a086aeb`, `413da3e`, `4ac4b8e`, `0f71303`, `d395111`, `31ce4b6`, `4d816a6` | `find_all_region_cached` exact 1x1 scan, `template_confidence` wiring (`806d874`), centralized `assets/templates/townhall/` (TH4..6, 8..18), `account_th_levels` persistence & GUI TH row, `converge_view` improvements (`7df0775`). |
| `ProblemKind` Classifier, Halt-Attack & Multi-Attack Cycle | `17534a3`, `6d569ad`, `617ac95` | `ProblemKind` crop classifier, `XbeModError::UpdateRequired`, `main_storage_full` (`has_dark` guard), `HaltAttackWhen` / `HaltAttackAction`, `attacks_per_cycle` (`1..=10`), post-attack report/storage/chat. |
| Village Housekeeping & Interval Config | *(current)* | Removed 5 legacy `upgrade_*` stubs in `village/mod.rs`; added `VillageTasksConfig` (`BotConfig::village`) and wired `cycle/collect/upgrade` intervals into `Bot::new`. |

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
- `BotConfig` sections: `general` (incl. `switch_accounts`, `start_account`, `account_names`, `account_th_levels`),
  `attack` (incl. `EndBattleConfig`, `HeroAbilityDelays`), `search` (incl. `attacks_per_cycle`, `HaltAttackWhen`,
  `HaltAttackAction`, `skip_collect_when_full`), `upgrade` (incl. `DEFAULT_IGNORED_UPGRADES`), `donate`, `notify`,
  `village` (`VillageTasksConfig`: loop intervals + task toggles), `scheduler`, `advanced`; all `#[serde(default)]`.
- `XbeModError` includes `UpdateRequired` for clean halt when CoC demands a store update.

### `crates/xbemod-core`
- `bot.rs`: structured `main_loop_iteration` using configured `cycle_interval`, `collect_interval`, `upgrade_interval`:
  1. `ensure_ready` + `InitiateSwitchAcc` (`pending_start_account`)
  2. `first_check_routine` (`recover_main_screen` -> `converge_view` -> `VillageReport` & own TH -> auto-upgrade if halted & builder ready -> re-converge -> re-check halt)
  3. Clan Chat (`has_badge` -> `donate -> request`, else `request -> donate`)
  4. `attack_loop` (`attacks_per_cycle` 1..=10: search/attack -> recover -> chat -> report/storage check)
  5. `collect_resources` (gated by `village.collect_enabled` & `skip_collect_when_full`) + village hooks (`check_daily_bonus`, `check_achievements`, `collect_clan_capital_gold`)
  6. Unified `run_upgrade_phase` (`auto_upgrade`) -> `builderbase_routine` -> `switch_or_halt_at_end`
- `screen.rs`: `CoCScreenConfig`, `ScreenStep` (incl. `RequestWindow`, `DonateWindow`, `UpdateAvailable`, `StarBonusPage`, `DailyChallengeWindow`, `EventWindow`, `ConfirmSurrenderWindow`, `BattleCardChoice`, etc.), `MainKind`, `ProblemKind` crop classifier, `open_profile_modal`, `dismiss_screen_step_with_image`, `wait_main_screen`.
- `village/`: `zoomout`/`converge_view`, `collect_resources`, `request_cc`/`donate_cc` wrappers, `switch_account`, `townhall` (`assets/templates/townhall/` TH4..6, 8..18), `objects` (`audit_scenery_templates`), `size`, `scenery` (**7/58** calibrated for 1080x760), `report.rs` (`VillageReport` OCR + `detect_main_storage_full`), `manage_shield`/`clear_obstacles` (stubs).
- `attack/`: `search.rs`, `smart_farm.rs`, `spells.rs`, `roi.rs`, `bar.rs`, `report.rs`, `attack_csv.rs`.
- `donate/`: `mod.rs`, `card.rs`, `roi.rs`.
- `auto_upgrade/`: `models`, `assets`, `roi`, `vision`, `scoring`, `actions`, `apprentice`, `runner`.
- `vision_test.rs`: diagnostic helpers for TH, Village Report, Main Storage, SmartFarm plan, Enemy Base Size, Donate full loop, Upgrade flow, Attack bar/loot.

### `crates/xbemod-emulator`
- `EmulatorControl`, `DEFAULT_ADB_SERVER_PORT = "5039"`, `session.rs` (`1080x760 @ 160 dpi`),
  `mumu_adb.rs`, `bluestacks.rs`, `minitouch.rs`, `capture.rs`.

### `crates/xbemod-gui`
- `app.rs`, `settings.rs`, `theme.rs`, `widgets.rs`, `tray.rs`: collapsible sidebar, system tray, Dashboard with Town Hall + Village Report + Loot totals, Attack Report, Village Actions, Vision Tester, Settings, Logs.

### `crates/xbemod-vision`
- `capture.rs`, `color.rs`, `template.rs` (`TemplateMatcher`, exact 1x1 `RegionCache`), `ocr/mod.rs` (ZNCC segment OCR), `assets.rs` (embedded assets), `build.rs` (asset embedding codegen).

### `crates/xbemod-ipc`
- `manager.rs` remains a placeholder (`acquire_lock`, `send_command`, `InstanceLock::release` are no-ops).

---

## 4. Known gaps / attention items

### 4.1 Village routines & Builder Base / Clan Capital (next focus)
- **Stubs in `bot.rs` / `village/mod.rs`:** `check_daily_bonus` (Daily/Season Challenges), `check_achievements` (Profile Achievements claim), `collect_clan_capital_gold` (Forge daily/craft + Clan Capital Contribute/Upgrade), `builderbase_routine` (Boat switch, BB collect, Clock Tower via `SchedulerConfig`), `clear_obstacles`, `manage_shield`, and `Clan Games` (not yet implemented).
- **GUI exposure:** `Village` tab currently only exposes `Collect Resources`; toggles/intervals in `VillageTasksConfig` and manual test buttons still need GUI controls.

### 4.2 Live testing & calibration remaining
- **`ReturnHome` loot ROIs (`attack/roi.rs`)**: verify `gain_gold`, `gain_elixir`, `gain_dark`, `win_bonus_*` across live raids.
- **Remaining Sceneries (51/58)**: calibrate remaining 1080x760 sceneries and replace legacy out-of-ROI hints (`stoneTD-89-203`, `treeSM-62-123`).
- **Attack / SmartFarm / Spells assets**: complete `TH_7.png`, digits `0, 3, 5, 7, 9` in `assets/ocr_symbols/coc-troopcount/`, `StoneS`, additional `smartfarm/` collector/storage & `spells/` defense templates (Scattershot, Spell Tower, mid-TH levels), and audit CSV attack flow.
- **Problem popup templates (`assets/templates/problem/`)**: add `another_device.png` / `connection_lost.png` / `out_of_sync.png` as encountered.

### 4.3 Auto-upgrade & runtime gaps
- `auto_upgrade/actions.rs`: `find_th_in_upgrade_progress` & `read_builder_count` are still stubs; some optional dialog templates in [`auto-upgrade-assets-todo.md`](auto-upgrade-assets-todo.md) are missing.
- `scheduler`, `notify`, `xbemod-ipc` remain unwired / placeholder.

---

## 5. Recommended next steps
1. Implement & wire Village routines step-by-step (`achievements`, `daily_bonus`, `clan_capital_gold` + Contribute, `builderbase_routine`, `clear_obstacles`, `clan_games`) + GUI controls in the `Village` tab.
2. Audit SmartFarm side scoring, tactical deploy timing, enemy TH detection (`detect_enemy_th_from_image`), and missing `smartfarm/` + `spells/` templates.
3. Calibrate remaining high-frequency sceneries (51/58) and clean up legacy hints (`stoneTD-89-203` / `treeSM-62-123`).
4. Complete `auto_upgrade` stubs (`find_th_in_upgrade_progress`, `read_builder_count`) and remaining OCR/template assets.