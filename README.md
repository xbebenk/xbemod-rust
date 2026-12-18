# xbeMod

Fast, modular Clash of Clans automation written in Rust for **BlueStacks 5** and **MuMu Player 12** (1080x760 @ 160 dpi), featuring a full egui studio GUI and headless CLI mode.

## Support / Donate

xbeMod is free and open-source (GPL-3.0-or-later). If it saves you time or helps your farm, consider supporting development:

- **International (PayPal):** https://www.paypal.com/ncp/payment/Z774L28DTKM5E
- **Indonesia (Saweria):** https://saweria.co/xbebenk

## Features

- **SmartFarm & Spells**: Collector/Storage/TownHall quadrant scoring, tank-first deploy waves, tactical Hero roles (King/Queen funnel, Duke solo flank, Champion cleanup), pre-troop Earthquake / AirDef Lightning, mid-battle Freeze (TH12+, Eagle, Monolith, active Inferno) / Rage / Heal / Jump / Poison, plus 46-49% emergency Zap.
- **CSV Attack Mode**: Custom scripted attack deployments.
- **Auto-Upgrade**: Buildings, Heroes, Walls, Laboratory, Blacksmith (Ore-aware), Pet House, Builder Potion, Builder Apprentice, and Goblin Builder guard.
- **Village & Clan**: Auto zoom-out & centering across 58 sceneries, resource collection, Clan Chat Request & Donate, and 1-16 multi-account rotation with per-account TH persistence.
- **GUI & Vision Tester**: Live dashboard, attack/loot report, log viewer, emulator controls, system tray, and one-click Vision Tester.

## Requirements

- Windows + **BlueStacks 5** or **MuMu Player 12**
- Game resolution: **1080x760 @ 160 dpi**
- Rust toolchain (see `rust-toolchain.toml`) if building from source

## Quick Start

See **[GUIDE.md](GUIDE.md)** for full emulator setup, configuration details, CLI commands, and troubleshooting.

```powershell
cargo run --release -- gui
```

Headless mode:

```powershell
cargo run --release -- --profile MyVillage run
```

## Roadmap (Coming Next)

- More smartfarm/ collector/storage & heavy-defense templates (Scattershot, Spell Tower, mid-TH levels)
- Expanded Builder Base & Clan Capital automation
- Pre-built Windows release binaries

## Known Issues & Tips

- **Touch / scroll issues on specific emulator builds**: switch input_mode to LegacyAdb in *General & Accounts*.
- **Missing templates**: enable Debug Images in *Notify & Advanced* and inspect Logs/attack_crops/.

## Disclaimer

This project is provided for educational and personal automation purposes under GPL-3.0-or-later. Use at your own risk.
