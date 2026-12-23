# Clan Games Templates (`1080x760 @ 160 dpi`)

All templates must be cropped from `1080x760 @ 160 dpi` screenshots (MuMu 12 / BlueStacks 5).
Do NOT commit random resolutions.

## Folders

### `ui/`
UI state & button markers needed before enabling `ClanGamesRoiConfig::calibrated = true`:
- `caravan.png` — Clan Games caravan in Main Village
- `window_header.png` — Clan Games board window marker
- `start_btn.png` — Green Start button inside challenge popup
- `trash_btn.png` — Red Trash / purge button
- `failed_icon.png` — Red X icon on failed challenge slot
- `cooldown.png` — Purge cooldown icon/timer marker
- `versus_badge.png` — Builder Base `Versus` badge on active challenge popup
- `mv_border.png` — Main Village tile border marker (disambiguates shared MV/BB icons)
- `reward_tab.png` — Reward tab / Ended state marker
- `claim_text.png` — Claim / bonus reward marker
- `tier_check.png` — Green checkmark above unlocked reward tier
- `tile_selected.png` — Selected reward tile marker
- `storage_full.png` — Storage-full warning icon on reward tile

### `challenges/`
Challenge tile icons using the naming rule:

`<ID>_<variant>.png`

Multiple images per logical challenge ID are supported automatically by splitting at the first `_`:
- `D-Laboratory_lv11.png` -> `D-Laboratory`
- `D-Laboratory_lv12.png` -> `D-Laboratory`
- `B-StarC_0.png` -> `B-StarC`
- `BBB-StarM_0.png` -> `BBB-StarM`

Canonical IDs are defined in `crates/xbemod-common/src/clan_games.rs`.
Note: `Misc`, `Donate`, and Hero destruction challenges are excluded.

### `rewards/`
Reward tile icons for auto-claim priority matching (grouped into 8 configurable categories):
- Books: `Books_*.png`
- Runes: `GoldRune_*.png`, `ElixRune_*.png`, `DERune_*.png`, `BBGoldRune_*.png`, `BBElixRune_*.png`
- Shovel: `Shovel_*.png`
- Super Potion: `SuperPot_*.png`
- Builder / Clock Tower / Research Potions: `BuilderPot_*.png`, `ClockTowerPot_*.png`, `ResearchPot_*.png`
- Power / Training / Hero Potions: `PowerPot_*.png`, `TrainingPot_*.png`, `HeroPot_*.png`
- Gems: `Gem_*.png`
- Resources & Wall Ring: `Gold_*.png`, `Elix_*.png`, `DarkElix_*.png`, `WallRing_*.png`

## Screenshots to Capture
- **Day 22 (15:00+ WIB — Running)**:
  1. Main Village showing the caravan
  2. Clan Games board (top 2 rows)
  3. Clan Games board scrolled down (row 3)
  4. Challenge popup showing Start button, score & timer
  5. Active challenge popup showing Trash button (MV and BB)
  6. Failed challenge slot (red X) & purge cooldown state (if seen)
- **Day 28 (15:00+ WIB — RewardWindow)**:
  1. Reward screen showing all horizontal tiers (no swipe needed)
  2. Bonus 4000+ reward picker popup
  3. Storage-full confirmation popup