# xbeMod — User Guide

**xbeMod** is an automated Clash of Clans bot for Windows supporting **MuMu Player 12** and **BlueStacks 5**. It can run with a full desktop **GUI** or in **Headless CLI** mode.

---

## 1. Prerequisites & Emulator Setup

Before running the bot, make sure your emulator and system meet these requirements:

1. **Supported Emulators (Windows)**:
   - **MuMu Player 12** (recommended)
   - **BlueStacks 5**
2. **Required Emulator Display**:
   - Resolution: **`1080 x 760`**
   - DPI: **`160 dpi`**
   - *(Tip: xbeMod checks & configures MuMu/BlueStacks display settings automatically on launch, and auto-renames instances to `MuMu<idx>-<profile>` / `BS<idx>-<profile>`.)*
3. **Standalone Folder Layout**:
   - `assets/` templates, OCR fonts, and `minitouch` are **embedded inside `xbemod.exe`** at compile time (placing an `assets/` folder next to `xbemod.exe` is optional for hotfix template overrides).
   - `Profiles/<ProfileName>/config.toml` is auto-created per profile.
   - `Profiles/<ProfileName>/Logs/` is auto-created per profile (stores daily logs, loot reports, and debug images isolated per instance).
4. **In-Game Preparation**:
   - Use **English** in-game language for Clash of Clans.
   - Train your farming army before starting (the bot uses your ready army; Saved Army training is not implemented yet).
   - If using **Multi-Account Rotation**, make sure your accounts are logged into **Supercell ID** (slots `1..=16`).

---

## 2. Launching xbeMod

### Option A: Open the GUI (Recommended for First-Time Setup)
From source:
```powershell
cargo run --release -- gui
```
Or using the compiled binary:
```powershell
xbemod.exe gui
```
To launch a specific profile:
```powershell
xbemod.exe --profile MyVillage gui
```
*(If a profile is already locked by another running xbeMod window, GUI startup automatically opens or clones `<profile>2`, `<profile>3`, etc., and machine-wide emulator locks prevent two bots from driving the same emulator instance simultaneously.)*

### Option B: Run Headless (CLI Mode)
```powershell
xbemod.exe --profile MyVillage run
```
While running in interactive CLI mode, you can type commands directly in the console:
- `/help` — list available commands
- `/status` — show bot state
- `/pause` / `/resume` — pause or resume the bot
- `/hide` / `/show` — hide or show the emulator window
- `/stop` — stop the bot cleanly

---

## 3. Initial Setup Checklist (GUI)

1. **Create or Select a Profile**:
   - Each village setup is saved under `Profiles/<ProfileName>/config.toml`.
2. **Configure Emulator (*General & Accounts*)**:
   - **Emulator**: Choose `MuMu` or `BlueStacks5`.
   - **Instance**: Usually `"0"` for the first MuMu instance, or `"Pie64"` / `"0"` for BlueStacks 5 (run `xbemod.exe list-instances` to check your instance index/name).
   - **Capture Mode (`background_mode`)**:
     - `Adb` (default, recommended): Streams frames directly into RAM via ADB; works reliably even if the emulator window is hidden or your monitor is off.
     - `SharedFolder`: File-based capture via the emulator shared folder.
   - **Input Mode (`input_mode`)**:
     - `Minitouch` (default): Fast touch & pinch/zoom daemon.
     - `LegacyAdb`: Emergency debug fallback only (not recommended for normal farming because Android `input swipe` adds scroll momentum).
   - **Auto Launch**: Enable to automatically start the emulator and open Clash of Clans if closed.
3. **Verify Connection with Vision Tester**:
   - Open **Vision Tester**.
   - Make sure Clash of Clans is on your Home Village main screen.
   - Run a quick test (e.g., **Detect Screen** or **Test Village Report**) to confirm capture, resolution, and OCR are working cleanly.

---

## 4. Configuring Features

### A. Multi-Account Rotation (*General & Accounts*)
- **Switch Accounts (`switch_accounts`)**: Add Supercell ID slot numbers (`1..=16`), e.g. `[1, 2, 3]`. Leave empty (or 1 slot) for single-account mode.
- **Start Account (`start_account`)**: Optional slot to switch to once when starting the bot.
- **Account Names (`account_names`)**: Give friendly nicknames per slot (e.g. `"Main TH16"`).
- **Supercell ID Data (`shared_prefs`)**: Pull/push Supercell ID `.xml` backups via ADB + root (`su`) on MuMu.
- Town Hall levels are remembered per slot (`account_th_levels`) so Hero/Wall/Apprentice rules stay accurate across rotations.

### B. Search & Attack (*Attack & Search*)
- **Loot Filters**: Set minimum `Gold`, `Elixir`, `Gold + Elixir`, and `Dark Elixir` thresholds. *(Dead Base detection is currently disabled / coming soon.)*
- **Max Searches**: Maximum `Next` clicks per attack cycle (`1..=500`).
- **Attacks Per Cycle**: How many attacks to run before cycling back to village/account tasks (`1..=10`).
- **Halt Attack When Storage Full (`halt_attack_when`)**:
  - Options: `Disabled`, `GoldFull`, `ElixirFull`, `DarkFull`, `GoldAndElixirFull`, `AllFull`, `AnyFull`.
  - **Halt Action (`halt_attack_action`)**:
    - `SkipAttack`: Skip attacks for now, continue other tasks & account rotation.
    - `ExcludeFromSwitch`: In multi-account mode, remove full accounts from the active rotation.
    - `StopBot`: In single-account mode, stop the bot cleanly.
- **Attack Strategy**:
  - **SmartFarm** (default): Automatic quadrant scoring, tank-first waves, tactical Hero deployment & per-hero ability delays, pre-troop Earthquake/Lightning, mid-battle spells (Freeze, Rage, Heal, Jump, Poison), optional `smart_zap` (46–49% emergency Lightning), and mid-battle event card handling.
  - **CSV**: Deploy using a custom CSV script (`csv_file`).
- **Early End Battle Options (EBO)**:
  - All EBO rules are calibrated for 1080x760: enemy loot `0/0/0`, loot or damage `%` stall (`no_loot_change_secs` / `pct_no_change_secs`), `1 Star` or `2 Stars`, destruction `%` threshold, or own storage full (`stop_when_storage_full`).

### C. Auto-Upgrade (*Upgrades*)
- **Buildings & Heroes**: Scores and starts upgrades while respecting `smart_min_gold` / `smart_min_elixir` reserves and `ignored_upgrades` (collectors & traps are ignored by default).
- **Town Hall Cap**: Set `stay_at_th_level` (e.g. `14`) to prevent upgrading the Town Hall past that level (`0` = no cap).
- **Heroes & Walls**:
  - Toggle individual heroes (`king`, `queen`, `warden`, `champion`) and reserve builders for heroes (`hero_reserved_builder`). *(Book of Heroes automation is currently disabled / coming soon.)*
  - Enable **Wall** upgrades (`walls.enabled`) and optionally keep 1 builder free (`upgrade_wall_save_builder`).
- **Laboratory, Blacksmith & Pet House**:
  - Set custom priority lists, or enable `upgrade_any` fallback.
  - **Blacksmith** respects minimum Ore reserves (`min_shiny_ore`, `min_glowy_ore`, `min_starry_ore`) and `prioritize_equipped`.
  - **Pet House** respects `prioritize_assigned` and `upgrade_any` (TH14+).
- **Extras**: Builder Potion (`use_builder_potion`), Builder Apprentice assignment, and automatic Goblin Builder guard.

### D. Clan Castle Request & Donate (*Donate*)
- **Request CC**: Automatically requests troops before/after attacking (from **Army Overview** if ready, or via Clan Chat) based on `request_interval_secs`. *(Request troop composition editor is currently disabled; sends active in-game request.)*
- **Donate CC**: Watches for the red Clan Chat badge, opens donation windows, avoids greyed-out/unavailable slots, and stops donating if your Elixir drops below `min_elixir_to_donate`.

### E. Village & Builder Base (*Village*)
- **Home Village Routines**:
  - `collect_enabled`: Collects Gold/Elixir/Dark Elixir collectors (`collect_interval_secs`).
  - `collect_gembox`: Scans outer diamond with edge-pan protection and removes Gem Boxes automatically.
  - `achievements`: Detects Profile badge, clears friend notifications, and claims completed Achievements.
  - `free_magic_items`: Auto-uses expiring 24h Free Magic Items and sends a Discord `ManualAction` alert (with screenshot & optional ping) if storage is full / item is duplicated.
  - *(Daily/Season Challenges, Clan Capital Forge & Contribute, Clear Obstacles, and Clan Games are currently disabled / coming soon.)*
- **Builder Base 2.0**:
  - Enable `builder_base_enabled` to visit Builder Base via the boat:
  - `builder_base_collect`: Collects Builder Gold, Builder Elixir, Gem Mine, and Elixir Cart.
  - `builder_base_upgrade`: Runs Master Builder & Star Laboratory upgrades.
  - `clock_tower`: Triggers Clock Tower boost on schedule (`clock_tower_interval_hours`).
  - `builder_base_attack`: Attacks in Builder Base (optionally `builder_base_attack_only_star_bonus`), deploys troops + Hero abilities, and surrenders automatically at 2 stars.

### F. Discord Notifications & Runtime Flags (*Notify & Advanced*)
- **Discord Webhook**: Paste your Discord webhook URL (`https://discord.com/api/webhooks/...`), optional `Discord User ID` for `@mention` pings on `BotError` / `UpdateRequired` / `ManualAction`, optional `Attach screenshot PNG` (including `AttackLoot` `ReturnHome` screenshots), `Loot Summary (min)` periodic interval, and event filter (`empty` = all events). Use **Test Discord** to verify delivery live.
- **Headless (`advanced.headless`)**: Hides the emulator window while running.
- **System Tray**: Minimize the GUI to the Windows system tray while farming.
- **Monitor Off**: xbeMod prevents Windows from sleeping (`SleepInhibitorGuard`) while allowing your monitor to turn off.

---

## 5. Useful CLI Diagnostic Commands

Run `xbemod.exe --help` to see all commands. Commonly used tools:
- `xbemod.exe list-instances` — List detected MuMu / BlueStacks instances.
- `xbemod.exe doctor` — Check emulator installation, ADB connection, and shared folder.
- `xbemod.exe set-resolution 1080 760 160` — Apply required emulator resolution & DPI.
- `xbemod.exe village-report` — Capture MainScreen and print resources/builders OCR.
- `xbemod.exe zoomout` / `centerbase` — Test auto zoom-out and village centering.
- `xbemod.exe test-donate` / `test-attack-bar` / `test-loot-ocr` — Run targeted vision diagnostics.
- `xbemod.exe pull-prefs` / `push-prefs` — Backup or restore Supercell ID `shared_prefs/*.xml` via MuMu root ADB.

---

## 6. Logs, Reports & Troubleshooting

- **Session Reports**: Check `Profiles/<ProfileName>/Logs/attack_report.txt` and `Profiles/<ProfileName>/Logs/attack_log.csv` for per-attack loot gains, win bonuses, stars, and hourly farming rates.
- **Daily Logs**: Saved in `Profiles/<ProfileName>/Logs/xbemod.log.*` (old logs and debug crops are pruned automatically on startup and every 6 hours).
- **Troubleshooting**:
  - **Bot stuck on a popup or Unknown screen**: Check `Profiles/<ProfileName>/Logs/vision_debug/stuck_obstacle_latest.png` to see what screen blocked the bot.
  - **Clicks/swipes not registering**: Keep `input_mode = "Minitouch"`, run `xbemod.exe doctor`, or restart the emulator instance to re-attach the minitouch daemon.
  - **OCR / troop detection misses**: Enable **Debug Flags** (`Image` / `OCR` / `Click`) in Vision Tester or `debug_images = true` in `[advanced]`, then inspect `Profiles/<ProfileName>/Logs/attack_crops/` and `village_crops/`.
  - **Monitor turned off & capture freezes**: Keep `background_mode = "Adb"` (default) or `"SharedFolder"`.