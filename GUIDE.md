# xbeMod — User Guide

> Based on **v0.5.6** (commit `564e74e`).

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
2. **Configure Emulator (*General & Accounts* / *Emulator*)**:
   - **Emulator**: Choose `MuMu` or `BlueStacks5`.
   - **Instance**: Usually `"0"` for the first MuMu instance, or `"Pie64"` / `"0"` for BlueStacks 5 (run `xbemod.exe list-instances` to check your instance index/name).
   - **Capture Mode (`background_mode`)**:
     - `Adb` (default, recommended): Streams frames directly into RAM via ADB; works reliably even if the emulator window is hidden or your monitor is off.
     - `SharedFolder`: File-based capture via the emulator shared folder.
   - **Input Mode (`input_mode`)**:
     - `Minitouch` (default): Fast touch & pinch/zoom daemon.
     - `LegacyAdb`: Emergency debug fallback only (not recommended for normal farming because Android `input swipe` adds scroll momentum).
   - **Auto Launch**: Enable to automatically start the emulator and open Clash of Clans if closed.
   - **ADB Touches Toggle**: Use **Enable/Disable Touches** buttons in ADB Tools to toggle Android `show_touches` while calibrating.
3. **Verify Connection with Vision Tester**:
   - Open **Vision Tester**.
   - Make sure Clash of Clans is on your Home Village main screen.
   - Run a quick test (e.g., **Detect Screen** or **Test Village Report**) to confirm capture, resolution, and OCR are working cleanly.
   - Use **General Vision Lab** (pill `Vision Lab`) for ad-hoc debugging across 5 tabs:
     - **OCR**: Test any ROI against a specific font or `ALL FONTS` (with optional `Invert`).
     - **Template**: Probe single templates, run **Scan Group (N)** on template folders, or use dynamic Donate ROI presets (`donate_donate_troops`, `donate_donate_spells`).
     - **Color**: Sample single points or box color match percentages (`#RRGGBB` + tolerance).
     - **Capture**: Save full-screen screenshots or ROI crops to `Logs/vision_debug/`.
     - **Input**: Test `Tap`, `Swipe`, `ClickAway`, and `Back`.

---

## 4. Configuring Features

The **AUTOMATION** sidebar section is organized into 6 focused 2-column tabs: **Main Village**, **Builder Base**, **Clan Games**, **Attack & Search**, **Upgrades**, and **Donate**.

### A. Main Village (*Main Village*)
- **Collection & Chores**:
  - `collect_enabled`: Collects Gold / Elixir / Dark Elixir collectors (`collect_interval_secs`).
  - `collect_gembox`: Scans outer diamond with edge-pan protection and removes Gem Boxes automatically.
  - `collect_treasury`: Collects Clan Castle Treasury (skips safely when the Collect button is disabled grey).
  - `clan_capital_gold`: Collects Clan Capital Forge Gold (handles collapsed news/event strips and capacity OCR).
  - `achievements`: Detects Profile badge, clears friend notifications, and claims completed Achievements.
  - `free_magic_items`: Auto-uses expiring 24h Free Magic Items and notifies Discord if manual action is required.
  - `free_magic_sell_when_full`: Optional auto-sell for `Full!` Free Magic Items (still sends a Discord notification whether enabled or disabled).
- **Obstacles** (3 independent Shovel-safe toggles):
  - `clear_obstacles`: Normal obstacles (Trees / Bushes / Trunks).
  - `clear_obstacles_event`: Seasonal event obstacles.
  - `clear_obstacles_stone`: Rare stone/rock obstacles (off by default).
- **Daily / Season Challenges**:
  - `daily_bonus`: Auto-claims finished Daily / Season Challenges, Chests, and reward popups via OCR.
  - `daily_bonus_sell_when_full`: Sells/converts to Gems when storage is full (still notifies Discord in both modes).
  - `daily_bonus_reward_priority`: Optional custom reward priority order (empty = built-in smart priority: Books > Runes > Shovel > Potions > Loot).
- **Super Troop Boost**:
  - `boost_super_troop`: Keeps 1 selected Super Troop active (fast-skips via barrel timer bar when already boosted, and can re-boost automatically from **Army Overview**).
  - `boost_super_troop_priority`: Choose `DarkElixirFirst` (DE -> Potion fallback) or `PotionFirst` (Potion -> DE fallback).
- **Trader**:
  - `trader_enabled`: Collects the free daily Magic Item from the Trader.
  - `trader_buy_raid`: Buys selected Raid Medal items (`Starry Ore`, `Glowy Ore`, `Shiny Ore`, `Research Potion`, `Builder Gold`, `Builder Elixir`, `Clock Tower Potion`), stopping when medals drop below `trader_min_save_medals + 350`.
- **Loop Intervals**: `cycle_interval_secs`, `collect_interval_secs`, and `upgrade_interval_secs`.

### B. Builder Base (*Builder Base*)
Visiting Builder Base via the Boat triggers automatically whenever **any one** of the 3 sections below is enabled:
- **Builder Base Routine (`builder_base_enabled`)**:
  - `builder_base_collect`: Collects Builder Gold, Builder Elixir, Gem Mine, and Elixir Cart.
  - `clock_tower`: Triggers Clock Tower boost on schedule (`clock_tower_interval_hours`).
  - **Timers**: `builder_base_interval_secs` (single-account visit interval; multi-account runs 1x per cycle) and `clock_tower_interval_hours`.
- **Builder Base Attack (`builder_base_attack`)**:
  - Runs 2-Star + Surrender attacks (optionally filtered by `builder_base_attack_only_star_bonus`), up to `builder_base_attacks_per_cycle` attacks per visit.
- **Builder Base Upgrade (`builder_base_upgrade`)**:
  - **Buildings (`bb_buildings`)**: Independent `enabled` toggle, custom Building Priority Order (scanned across menu pages), and `upgrade_any` fallback.
  - **Star Laboratory (`bb_lab`)**: Independent `enabled` toggle, custom troop priority order, and `upgrade_any` fallback.
  - **Builder Base Walls (`wallbb_enabled`)**: Upgrades walls using Builder Gold and/or Builder Elixir while respecting `wallbb_min_gold` and `wallbb_min_elixir` reserves.

### C. Clan Games (*Clan Games*)
- **Core Settings (`clan_games`)**:
  - `stop_before_purge_score`: Switch to purge-only mode once score reaches this value (unless within `purge_until_days` of event end).
  - `purge_until_days`: Final N days to ignore the stop score and finish challenges.
  - `purge_only_max_mv_attacks`: Cap Main Village attacks per visit during purge-only / maxed score mode (`1..=10`).
  - `challenge_mode`: `All (MV + BB)`, `Main Village only`, or `Builder Base only`.
  - `normal_tier_full_storage` / `bonus_tier_full_storage`: Choose `Take Gems` or `Decline & pick other` when storage is full.
  - `auto_purge`, `force_switch_if_no_event`, and `auto_claim_reward`.
- **Reward Priority**: Reorder reward categories from highest to lowest for auto-claim.
- **Allowed Challenges**: Searchable whitelist organized by MV and BB challenge categories.

### D. Attack & Search (*Attack & Search*)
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
  - **SmartFarm** (default): Automatic quadrant scoring, tank-first waves, tactical Hero deployment & per-hero ability delays, pre-troop Earthquake/Lightning, mid-battle spells (Freeze, Rage, Heal, Jump, Poison), optional `smart_zap` (46–49% emergency Lightning), mid-battle event card handling, and 2-pass leftover troop sweep.
  - **CSV**: Deploy using a custom CSV script (`csv_file`). See [Section 7. CSV Attack Script Guide](#7-csv-attack-script-guide).
- **Early End Battle Options (EBO) & Speedup**:
  - Calibrated for `1080x760`: enemy loot `0/0/0`, loot or damage `%` stall (`no_loot_change_secs` / `pct_no_change_secs`), `1 Star` or `2 Stars`, destruction `%` threshold, or own storage full (`stop_when_storage_full`).
  - **Auto Battle Speedup**: Automatically taps the battle speed-up button after 2 minutes in Main Village, Builder Base, and Clan Capital raids.
- **Clan Capital Raid**:
  - Switches via Airship, guards Start Raid, deploys Super Miner + Battle Ramp + Graveyard/Lightning/Frost with dynamic density targeting, and notifies Discord if Capital Gold storage is almost full (`OkCancelPage`).

### E. Auto-Upgrade (*Upgrades*)
- **Buildings & Heroes**: Scores and starts upgrades while respecting `smart_min_gold` / `smart_min_elixir` reserves and `ignored_upgrades` (collectors & traps are ignored by default; `CraftingStation` is always hard-ignored even in `low_cost_mode`).
- **Town Hall Cap**: Set `stay_at_th_level` (e.g. `14`) to prevent upgrading the Town Hall past that level (`0` = no cap).
- **Heroes & Walls**:
  - Toggle individual heroes (`king`, `queen`, `warden`, `champion`) and reserve builders for heroes (`hero_reserved_builder`). *(Book of Heroes automation is currently disabled / coming soon.)*
  - Enable **Wall** upgrades (`walls.enabled`) and optionally keep 1 builder free (`upgrade_wall_save_builder`).
- **Laboratory, Blacksmith & Pet House**:
  - Set custom priority lists, or enable `upgrade_any` fallback.
  - **Blacksmith** respects minimum Ore reserves (`min_shiny_ore`, `min_glowy_ore`, `min_starry_ore`) and `prioritize_equipped`.
  - **Pet House** respects `prioritize_assigned` and `upgrade_any` (TH14+).
- **Potions & Extras**: Builder Potion (`use_builder_potion`), Research / Lab Potion (`use_lab_potion`), Builder Apprentice assignment, and automatic Goblin Builder guard.
- **Clan Capital Contribute**: Automatically contributes collected Capital Gold to Clan Capital upgrades when balance reaches `min_cc_gold_to_upgrade` (tracked per account in `general.account_cc_golds`).

### F. Clan Castle Request & Donate (*Donate*)
- **Request CC**: Automatically requests troops before/after attacking (from **Army Overview** if ready, or via Clan Chat) based on `request_interval_secs`. *(Request troop composition editor is currently disabled; sends active in-game request.)*
- **Donate CC**: Watches for the red Clan Chat badge, opens donation windows, avoids greyed-out/unavailable slots, and stops donating if your Elixir drops below `min_elixir_to_donate`.

### G. Multi-Account Rotation (*General & Accounts*)
- **Switch Accounts (`switch_accounts`)**: Add Supercell ID slot numbers (`1..=16`), e.g. `[1, 2, 3]`. Leave empty (or 1 slot) for single-account mode.
- **Start Account (`start_account`)**: Optional slot to switch to once when starting the bot.
- **Account Names (`account_names`)**: Give friendly nicknames per slot (e.g. `"Main TH16"`).
- **Supercell ID Data (`shared_prefs`)**: Pull/push Supercell ID `.xml` backups via ADB + root (`su`) on MuMu.
- Town Hall levels are remembered per slot (`account_th_levels`) so Hero/Wall/Apprentice rules stay accurate across rotations.

### H. Discord Notifications & Runtime Flags (*Notify & Advanced*)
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
  - **OCR / troop detection misses**: Enable **Debug Flags** (`Image` / `Pixel` / `OCR` / `Click`) in Vision Tester or `debug_images = true` in `[advanced]`, test directly via **General Vision Lab**, and inspect `Profiles/<ProfileName>/Logs/attack_crops/`, `village_crops/`, `ocr_debug/`, and `vision_debug/`.
  - **Monitor turned off & capture freezes**: Keep `background_mode = "Adb"` (default) or `"SharedFolder"`.

---

## 7. CSV Attack Script Guide

xbeMod uses a standalone, SmartFarm-independent CSV attack parser (`attack_csv.rs`) and executor (`attack/csv.rs`). Scripts live in `CSV/attack/*.csv` (next to `xbemod.exe`). If `CSV/attack/` contains no `.csv` files, xbeMod automatically extracts a ready-to-use sample (`CSV/attack/xbebenkMod-EdragLoon.csv`).

### 7.1 Syntax & General Rules
- **Delimiter**: Fields are separated by `|` (`TAG|field1|field2|...`).
- **Comments & Blank Lines**: Empty lines and lines starting with `#`, `;`, `'`, or `|` are ignored. Inline `;` comments are stripped before parsing fields.
- **Ranges**: Timing and quantity fields accept either a single integer (`200`, `8`) or a min–max range (`50-70`, `4-8`), sampled randomly per execution.
- **Vector Selectors (`DROP`)**: Single vector (`Q`), letter range (`M-N`), or comma-separated list (`A,C,E`).
- **Point Indices (`DROP`)**: 1-based point index along a vector: single (`1`), range (`4-7`), list (`1,3,5`), or `0` (all points in the vector).
- **Scale & Bounds**: `MAKE` offsets (`ADDTILES`) scale automatically with the detected scenery zoom (`diamond_tile_px = dist(edge_mid, center) / 22.0`), and all drop coordinates are clamped to `CSV_DEPLOY_BOUNDS = (18, 1062, 58, 635)`.

### 7.2 Active Directives

| Directive | Format | Notes |
| --- | --- | --- |
| `NOTE` | `NOTE\|<text>` | Informational header note. |
| `SIDE` | `SIDE\|EX_G\|EX_E\|EX_D\|DP_G\|DP_E\|DP_D\|TH\|FORCED_SIDE` | Resource weights + forced main attack side: `TOP-LEFT` (`TL`), `TOP-RIGHT` (`TR`), `BOTTOM-LEFT` (`BL`), `BOTTOM-RIGHT` (`BR`), `TOP-RAND`, `BOTTOM-RAND`, `LEFT-RAND`, `RIGHT-RAND`, `RANDOM`. |
| `SIDEB` | `SIDEB\|EAGLE\|INFERNO\|XBOW\|WIZTOWER\|MORTAR\|AIRDEFENSE\|SCATTER` | Defense building weights (ignored when `FORCED_SIDE` is set). |
| `MAKE` | `MAKE\|VEC\|SIDE\|DROP_PTS\|ADDTILES\|VERSUS\|RAND_X\|RAND_Y\|[BUILDING]` | Defines a named deploy vector. |
| `DROP` | `DROP\|VEC\|INDEX\|QTY_PER_VEC\|UNIT\|DELAY_DROP\|DELAY_CHANGE\|SLEEP_AFTER\|[BUILDING]` | Deploys troops, spells, heroes, or siege along `VEC`. |
| `WAIT` | `WAIT\|MS_OR_RANGE\|[BREAK_COND]` | Waits (`ms`) while checking battle end and triggering due Hero abilities on exact millisecond deadlines. |

#### `MAKE` Fields Detail
- **`SIDE`**: Relative to `SIDE`/`FORCED_SIDE` (`FRONT-LEFT`, `FRONT-RIGHT`, `LEFT-FRONT`, `LEFT-BACK`, `RIGHT-FRONT`, `RIGHT-BACK`, `BACK-LEFT`, `BACK-RIGHT`), direct absolute 8-slice (`TOP-LEFT-UP`/`TL-UP`, `TL-DOWN`, `TR-UP`, `TR-DOWN`, `BL-UP`, `BL-DOWN`, `BR-UP`, `BR-DOWN`), or `RANDOM`.
- **`ADDTILES`**: Signed tile offset along the outward isometric normal (`+` = outward from diamond edge, `-` = inward into the base for spells).
- **`VERSUS`**: `EXT-INT` (outer-to-inner along the slice), `INT-EXT` (inner-to-outer), or `IGNORE` (when targeting a `BUILDING`).
- **`BUILDING`** *(optional 8th field)*: `TOWNHALL` (`TH`), `EAGLE`, `INFERNO`, `MONOLITH`, or `AIRDEFENSE` (`AD`).
  - `TOWNHALL`, `EAGLE`, and `MONOLITH` behave as singletons when only 1 instance is detected.
  - `AIRDEFENSE` and `INFERNO` match the specified octant (`slice8`) or parent edge closest to the segment midpoint.
  - Setting `DROP_PTS = 5` on a `BUILDING` vector creates a 5-point cross ring around the target building.

#### Execution Extras (Built-In)
- **Multi-Slot Drain**: If a spell/troop slot empties mid-`DROP` (e.g. owned `LightningSpell` + CC `LightningSpell`), execution seamlessly switches to the next matching slot.
- **Smart E-Drag Rage Adjust**: Dropping `RageSpell` (`RSpell` / `Rage`) probes forward for cyan Electro Dragon clusters and shifts the drop slightly toward the core without retreating away from the village center.
- **Hero Abilities**: Scheduled automatically by `HeroAbilityScheduler` on drop using your profile's Attack Hero Ability Delay settings (works across `DROP`, `WAIT`, leftover sweep, and battle monitor handoff without double-taps).
- **Post-CSV Leftover Sweep**: After all CSV steps complete (if battle is still active), xbeMod runs a 2-pass leftover sweep for any undeployed troops/spells/sieges.

### 7.3 Unit Names & Aliases (`assets/templates/attack_bar/`)

You can write **either** the exact PNG template stem (case-insensitive, e.g. `ElectroDragon`, `Thrower`, `MeteorGolem`, `DragonDuke`) **or** any short CSV alias below:

| Category | CSV Aliases -> Canonical Template Stem |
| --- | --- |
| **Elixir Troops** | `barb`/`barbarian` -> `Barbarian`, `arch`/`archer` -> `Archer`, `giant` -> `Giant`, `gobl`/`goblin` -> `Goblin`, `wall`/`wallbreaker` -> `WallBreaker`, `ball`/`balloon` -> `Balloon`, `wiza`/`wizard` -> `Wizard`, `heal`/`healer` -> `Healer`, `drag`/`dragon` -> `Dragon`, `pekk`/`pekka` -> `Pekka`, `babyd`/`babydragon` -> `BabyDragon`, `mine`/`miner` -> `Miner`, `edrag`/`electrodragon` -> `ElectroDragon`, `yeti` -> `Yeti`, `rdrag`/`dragr`/`dragonrider` -> `DragonRider`, `etitan`/`electrotitan` -> `ElectroTitan`, `rootr`/`rootrider` -> `RootRider`, `thrower`/`throwel` -> `Thrower`, `meteorgolem`/`mgolem` -> `MeteorGolem` |
| **Dark Troops** | `mini`/`minion` -> `Minion`, `hogs`/`hogrider` -> `HogRider`, `valk`/`valkyrie` -> `Valkyrie`, `gole`/`golem` -> `Golem`, `witc`/`witch` -> `Witch`, `lava`/`lavahound` -> `LavaHound`, `bowl`/`bowler` -> `Bowler`, `iceg`/`icegolem` -> `IceGolem`, `hunt`/`headhunter` -> `Headhunter`, `appward`/`apprenticewarden` -> `ApprenticeWarden`, `druid` -> `Druid`, `furn`/`furnace` -> `Furnace` |
| **Super Troops** | `sbarb` -> `SuperBarbarian`, `sarch` -> `SuperArcher`, `sgiant` -> `SuperGiant`, `sgob`/`sgobl`/`sneakygob` -> `SneakyGoblin`, `swall`/`swallb`/`superwall` -> `SuperWallBreaker`, `rball`/`rockb`/`rocketball` -> `RocketBalloon`, `swiza`/`superwiz` -> `SuperWizard`, `sdrag`/`superdrag` -> `SuperDragon`, `idrag`/`infdrag` -> `InfernoDragon`, `smini`/`superminion` -> `SuperMinion`, `svalk`/`supervalk` -> `SuperValkyrie`, `switc`/`superwitch` -> `SuperWitch`, `ihound`/`icehound` -> `IceHound`, `sbowl`/`superbowl` -> `SuperBowler`, `sminer`/`smin` -> `SuperMiner`, `shog`/`shogr`/`superhog` -> `SuperHogRider`, `syeti`/`superyeti` -> `SuperYeti` |
| **Normal Spells** | `lspell`/`lightning` -> `LightningSpell`, `hspell`/`healspell` -> `HealSpell`, `rspell`/`rage` -> `RageSpell`, `jspell`/`jump` -> `JumpSpell`, `fspell`/`freeze` -> `FreezeSpell`, `cspell`/`clone` -> `CloneSpell`, `ispell`/`invis` -> `InvisibilitySpell`, `rclspell`/`recall` -> `RecallSpell`, `revspell`/`revive` -> `ReviveSpell`, `pspell`/`poison` -> `PoisonSpell`, `espell`/`earthquake` -> `EarthquakeSpell`, `haspell`/`haste` -> `HasteSpell`, `skspell`/`skeleton` -> `SkeletonSpell`, `bspell`/`bat` -> `BatSpell`, `ogspell`/`overgrowth` -> `OverGrowthSpell`, `ibspell`/`iceblock` -> `IceBlockSpell`, `tspell`/`totem` -> `TotemSpell` |
| **Heroes** | `king`/`barbarianking` -> `BarbarianKing`, `queen`/`archerqueen` -> `ArcherQueen`, `warden`/`grandwarden` -> `GrandWarden`, `champion`/`royalchampion` -> `RoyalChampion`, `minionp`/`prince`/`minionprince` -> `MinionPrince`, `duke`/`dragonduke` -> `DragonDuke` |
| **Sieges & CC** | `wallw` -> `WallWrecker`, `battleb` -> `BattleBlimp`, `stones` -> `StoneSlammer`, `siegeb` -> `SiegeBarracks`, `logl` -> `LogLauncher`, `flamef` -> `FlameFlinger`, `battled` -> `BattleDrill`, `troopl` -> `TroopLauncher`, `castle`/`clancastle`/`cc` -> `ClanCastle` or any equipped Siege Machine (honors `preferred_siege`) |
| **Event Units** | Any PNG stem in `assets/templates/attack_bar/event/{troop,spell}/` (matched case-insensitively, e.g. `RoyalGhost`, `LavaLoon`, `Cookie`, `Mecha`, `BroomWitch`, `SnakeBarrel`, `Yeeter`, `SantaSurprise`, `BagOfFrostmites`, `YellowCard`) |

### 7.4 Legacy MyBot Directives (Safely Ignored)
Older MyBot CSV scripts can be reused directly without editing out legacy header/control lines. xbeMod gracefully skips these directives and counts them in `ignored_legacy_lines`:
- `TRAIN` (Modern CoC auto-trains army; training happens in-game)
- `CCREQ` (Managed by xbeMod's **Auto Request Specific Troop** settings)
- `REDLN` / `DRPLN` (Replaced by scenery `diamond` + isometric normal bounds)
- `RECALC` (Slots & totals are tracked automatically per `DROP`)
- `DROP|...|REMAIN` (Handled automatically by the post-CSV universal leftover sweep)

### 7.5 Example Script & Vision Tester Verification

```csv
NOTE  |Example E-Drag + Loon + Target AirDef/Eagle
SIDE  |0|0|0|0|0|8|-15|TOP-RAND|
SIDEB |5|0|0|0|0|8|0|
MAKE  |E|FRONT-LEFT|1|0|IGNORE|0|0|AIRDEFENSE|
MAKE  |B|RIGHT-FRONT|1|0|IGNORE|0|0|EAGLE|
MAKE  |M|FRONT-LEFT|10|1|INT-EXT|0|0||
MAKE  |N|FRONT-RIGHT|10|1|INT-EXT|0|0||
MAKE  |O|FRONT-LEFT|10|-8|INT-EXT|3|2||
MAKE  |Q|FRONT-LEFT|10|1|EXT-INT|0|0||
DROP  |E|1|3|LSpell|0|200|500|AIRDEFENSE|
DROP  |M-N|4-7|8|Ball|50-70|27-50|15-20||
DROP  |M-N|2-7|6|EDrag|50-70|27-50|15-20||
DROP  |Q|10|1|King|0|50-70|150-200||
DROP  |Q|10|1|Queen|0|50-70|500||
DROP  |Q|10|1|Warden|50-70|50-70|100||
DROP  |Q|10|1|Castle|0|50-70|100||
WAIT  |8000|||
DROP  |O|5|1|RSpell|0|50-70|500||
DROP  |B|1|1|FSpell|0|50-70|1000|EAGLE|
```

- **Preview (Read-Only)**: Open an enemy scout screen in the emulator and click **Test CSV Preview** in **Vision Tester** to inspect planned vectors, drop points, and detected target buildings in `Logs/attack_crops/csv_preview_overlay.png`.
- **Live Test**: Click **Test CSV Execute** on an open battle/scout screen to test full execution (including `Logs/attack_crops/csv_rage_*.png` debug overlays).