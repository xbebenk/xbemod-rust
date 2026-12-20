# xbemod-rust — Project Status

**Last audited:** 2026-12-20
**Branch:** `main`
**Baseline commit:** `8423bdc` (+ dead-code/DXGI/IPC cleanup & docs sync)

This document reflects the *current* source tree, verified directly from code and git history.
For the original design/roadmap, see [`plan.md`](plan.md).

---

## 1. Verified baseline

| Check | Result |
|---|---|
| `cargo check --workspace` | ✅ success |
| `cargo test --workspace` | ✅ all unit tests passing, 0 failed |

---

## 2. Completed milestones (verified in source)

| Milestone | Key Commit(s) | Evidence |
|---|---|---|
| GUI Config Wiring, Modern Theme & Tray | `7830d68`, `58b21b0`, `6ae6b0f` | `xbemod-gui`: profile save/create, responsive layout, KPI dashboard, system tray, sticky debug bar (`b8060c7`). |
| MuMu 12 & BlueStacks 5 + ADB Isolation + Auto-Rename | `387af2a`, `7df0775`, `d7cf179`, `1bfeb94` | `DEFAULT_ADB_SERVER_PORT = "5039"`, `BLUESTACKS_ADB_SERVER_PORT = "5041"`, `bluestacks.rs`, `mumu_adb.rs`, `shared_prefs` (`149fdea`), `MuMu<idx>-<profile>` / `BS<idx>-<profile>`. |
| Auto-Upgrade (Buildings, Lab, Blacksmith, Pet House, Apprentice, Potion) | `e4216d1`, `f838bb4`, `b85fe42`, `9275349` | `auto_upgrade/*`: Buildings, Heroes, Walls, Lab, Blacksmith (Ore-aware), Pet House, Builder Potion, Builder Apprentice, `th_warning.png`, `DEFAULT_IGNORED_UPGRADES`, Goblin Builder guard. |
| SmartFarm, CSV & Spells + Full EBO + ReturnHome Loot/Bonus | `9874e82`, `2a0edc4`, `6307e94`, `23578d4`, `3a2b19e`, `5df9bd8` | `attack/*`: 2D-NMS `AttackBar` + `#31BED3` CC check, quadrant scoring, tank-first waves, hero delays, pre-troop EQ/Zap, mid-battle Freeze/Rage/Heal/Jump/Poison, 46–49% SmartZap, CSV scripts, EBO (`damage_pct`, stars, storage full), `ReturnHome` loot & win bonus OCR. |
| Clan Chat Request & Donate | `50d090f` .. `d2dc326`, `c8e1b6d` | `donate/*`: pre-attack Army Overview request, Clan Chat badge detect, scroll buttons, grey-button protection, RGB requested strip scan, `Test Donate (Full Loop)`. |
| 3-Anchor Screen Detection, Scenery Calibration (94/95) & Own TH | `fc1df4d`, `c2be4c0`, `2c34585`, `31ce4b6`, `4d816a6` | `screen.rs` (3-anchor + 13 screen templates + `ProblemKind` + `OBSTACLE_STUCK` CoC restart `b0cd816`), `scenery.rs` (**94/95** calibrated 1080x760), `townhall.rs` + `account_th_levels` persistence. |
| Village Chores: Gembox, Achievements & Free Magic Items | `9110b01`, `6f2bbc1`, `9bb06d8`, `8423bdc` | `village/gembox.rs`, `village/achievements.rs`, `village/free_magic_items.rs`, Vision Tester dry-run/live tools & `Bot` cooldown integration. |
| Builder Base 2.0 Full Loop | `32550e3`, `772e631`, `5cf51db`, `6eace79`, `d46e4fd`, `39e015b` | `builderbase/*`: boat switch + anti-HUD guard, `BL`/`BH` converge, collect + Elixir Cart + Clock Tower, Master Builder & Star Lab upgrade, BB attack (`attack_bar_bb`, Star Bonus OCR, 2-star surrender). |
| Multi-Instance OS Locks & Per-Profile Logs | `230914d`, `1bfeb94` | `xbemod-common/src/locks.rs` (`.instance.lock` + `%LOCALAPPDATA%\xbeMod\locks`), GUI `<profile>2` auto-redirect, `Profiles/<profile>/Logs/`, `SwitchableLogWriter`. |
| Discord-Only Notifications + AttackLoot Screenshots | `3161b48`, `3f502c7` | `notify.rs`: Windows `curl.exe` (`CREATE_NO_WINDOW`), embeds, `AttackLoot` `ReturnHome` PNG capture & auto-cleanup, `ManualAction` ping, `Test Discord` GUI button. |
| Workspace Cleanup | *(current)* | Removed dead `xbemod-ipc` crate and unimplemented `Dxgi` capture references; synced GUI disabled stubs (`Use Saved Army`, upcoming Village tasks) & docs. |

---

## 3. Crate status

### `crates/xbemod` (CLI & GUI Launcher)
- Subcommands: `run` (`--gui`), `gui`, `list-profiles`, `list-instances`, `emulator-info`, `set-resolution`, `set-renderer`, `set-density`, `set-font-scale`, `rename`, `set-window`, `stop`, `village-report`, `doctor`, `zoomout`, `centerbase`, `getvillagesize`, `getvillagesizeall`, `findstone` (`--all`), `findtree`, `list-sceneries` (`--calibrated` / `--uncalibrated`), `collect`, `test-upgrades`, `test-upgrade-flow`, `test-account-detection`, `switch-account`, `test-loot-ocr`, `test-attack-bar`, `test-donate` (`--no-request`), `pull-prefs`, `push-prefs`.
- Per-profile `Logs/` setup (`SwitchableLogWriter`), `GuiLogLayer`, interactive headless console (`/start`, `/pause`, `/resume`, `/stop`, `/hide`, `/show`, `/status`, `/help`).

### `crates/xbemod-common`
- `BotConfig` (`config.rs`), `Profile` (`profile.rs`), `InstanceLockGuard` (`locks.rs`), `cleanup_logs_dir` & `logs_path` (`log_cleanup.rs`), `SleepInhibitorGuard` (`power.rs`), `XbeModError` (`error.rs`), live `debug.rs` flags.

### `crates/xbemod-core`
- `bot.rs`: `Bot` main loop, `AccountState` per-slot timers/TH/reports, 2-tier freeze recovery, `OBSTACLE_STUCK` CoC restart recovery, `UpdateRequired` halt, `HaltAttackWhen` / `HaltAttackAction`, `attacks_per_cycle`.
- `screen.rs`: `CoCScreenConfig`, `ScreenStep`, `MainKind`, `ProblemKind`, `ScreenContext`, `wait_for_main_kind`.
- `notify.rs`: Discord webhook transport via `curl.exe`.
- `village/`: `view.rs`, `size.rs`, `scenery.rs` (**94/95** calibrated), `objects.rs`, `townhall.rs`, `report.rs`, `gembox.rs`, `achievements.rs`, `free_magic_items.rs`, `mod.rs` (`collect_resources`, `switch_account`, CC wrappers, stubs `clear_obstacles`/`manage_shield`).
- `attack/`: `runner.rs`, `search.rs`, `smart_farm.rs`, `spells.rs`, `bar.rs`, `csv.rs`, `roi.rs`, `report.rs`, `models.rs`.
- `auto_upgrade/`: `runner.rs`, `vision.rs`, `scoring.rs`, `actions.rs`, `apprentice.rs`, `assets.rs`, `roi.rs`, `models.rs`.
- `builderbase/`: `mod.rs`, `collect.rs`, `upgrade.rs`, `attack.rs`, `roi.rs`.
- `donate/`: `mod.rs`, `card.rs`, `roi.rs`.
- `vision_test.rs`: diagnostic runners wired into the GUI Vision Tester tab.

### `crates/xbemod-emulator`
- `EmulatorControl`, MuMu 12 & BlueStacks 5 support, `DEFAULT_ADB_SERVER_PORT = "5039"`, `BLUESTACKS_ADB_SERVER_PORT = "5041"`, `resolve_shared_adb_exe()`, embedded `minitouch` (`minitouch.rs`), `AdbMemoryCapture`, `pull_shared_prefs` / `push_shared_prefs`, auto-rename instance.

### `crates/xbemod-gui`
- `app.rs`, `settings.rs`, `theme.rs`, `widgets.rs`, `tray.rs`: Dashboard (live preview, KPI, TH, Village & Loot summaries), Logs, Attack Report, Vision Tester, Village, Attack & Search, Upgrades, Donate, General & Accounts, Emulator, Notify & Advanced, About.

### `crates/xbemod-vision`
- `capture.rs` (`SharedFolderCapture`), `color.rs`, `template.rs` (`TemplateMatcher`, `RegionCache`, `find_all_region_cached_nms`), `ocr/mod.rs` (ZNCC segment OCR), `assets.rs` + `build.rs` (compile-time asset embedding with disk override).

---

## 4. Known gaps / upcoming items

1. **Village stubs (`bot.rs` / `village/mod.rs`)**:
   - `check_daily_bonus` (Daily / Season Challenges)
   - `collect_clan_capital_gold` & `clan_capital_contribute` (Forge + Clan Capital contribute)
   - `clear_obstacles` (trees/bushes)
   - `clan_games`
   - `manage_shield`
2. **UI-disabled placeholders**:
   - `Dead Base Detection` (`search.dead_base`)
   - `Use Saved Army` (`attack.use_saved_army`)
   - `Hero Books` (`upgrade.use_hero_books`)
   - `Request CC` troop composition editor (`donate.request_troops`)
3. **Auto-Upgrade & Assets**:
   - `auto_upgrade/actions.rs`: `find_th_in_upgrade_progress` & `read_builder_count` remain stubs.
   - Scenery calibration: **1/95** remaining (`AQ` — Awesome Quest).
   - Attack / Spells assets: `TH_7.png`, additional `smartfarm/` collector/storage & `spells/` heavy-defense templates (Scattershot, Spell Tower, mid-TH levels), and live verification of `Free Magic Items` duplicate-item Discord `ManualAction` alert & `PetHouse` locked cards.