# xbeMod

Fast, modular Clash of Clans automation written in Rust for **MuMu Player 12** and **BlueStacks 5** (`1080x760 @ 160 dpi`), featuring an `egui` desktop studio GUI and headless CLI mode.

> Developed and written with **Google Gemini** AI assistance.

## Support / Donate

xbeMod is free and open-source (`GPL-3.0-or-later`). If it saves you time or helps your farm, consider supporting development:

- **International (PayPal):** https://www.paypal.com/ncp/payment/Z774L28DTKM5E
- **Indonesia (Saweria):** https://saweria.co/xbebenk

## Features

- **SmartFarm, CSV & Spells**: Collector/Storage/TownHall quadrant scoring, tank-first deploy waves, tactical Hero roles & per-hero ability delays, pre-troop Earthquake / AirDef Lightning, mid-battle Freeze (TH12+, Eagle, Monolith, active Inferno) / Rage / Heal / Jump / Poison, 46–49% emergency Zap, CSV attack scripts, plus full EBO & `ReturnHome` loot/win-bonus OCR.
- **Auto-Upgrade**: Buildings, Heroes, Walls, Laboratory, Blacksmith (Ore-aware), Pet House, Builder Potion, Builder Apprentice, and Goblin Builder guard.
- **Village & Builder Base 2.0**: Auto zoom-out & centering across **95 sceneries (94 calibrated for 1080x760)**, collector harvest, **Gembox** auto-remove, **Profile Achievements** claim (+ auto-clear friend notifications), expiring **Free Magic Items** auto-use, plus Builder Base boat switching, BB collect / Elixir Cart / Clock Tower boost, Master Builder & Star Lab upgrades, and 2-star BB attack.
- **Clan & Multi-Account**: Clan Chat Request & Donate, 1–16 Supercell ID rotation with per-account TH persistence, OS multi-instance locks (`Profiles/<name>/.instance.lock` + machine-wide emulator locks), isolated per-profile `Logs/`, and auto-rename (`MuMu<idx>-<profile>` / `BS<idx>-<profile>`).
- **GUI, Vision Tester & Discord Notify**: Live preview, Attack Report, Log viewer, system tray, one-click Vision Tester, and Discord webhook alerts with `AttackLoot` `ReturnHome` screenshots & `ManualAction` pings.
- **Self-Contained Binary**: `assets/` templates, OCR symbol fonts, and `minitouch` are embedded into `xbemod.exe` at compile time (external `assets/` folder is optional for hotfix overrides).

## Requirements

- **Windows 10/11** + Rust MSVC toolchain (see `rust-toolchain.toml`) if building from source
- **MuMu Player 12** or **BlueStacks 5**
- Game resolution: **`1080x760 @ 160 dpi`** (English in-game language)

## Download (Pre-built Windows Binary)

Don't want to install Rust or build from source? Download the standalone `xbemod.exe` from **[GitHub Releases](https://github.com/xbebenk/xbemod-rust/releases/latest)**:

1. Place `xbemod.exe` in its own folder (templates, OCR fonts, and `minitouch` are already embedded — no extra `assets/` folder needed).
2. Double-click `xbemod.exe` or run `xbemod.exe gui` from PowerShell/CMD (`Profiles/` and per-profile `Logs/` are created automatically).
3. *(Optional)* Verify `SHA256SUMS.txt` if Windows SmartScreen prompts on an unsigned open-source binary.

## Quick Start (From Source)

See **[GUIDE.md](GUIDE.md)** for full emulator setup, configuration details, CLI commands, and troubleshooting.

```powershell
cargo run --release -- gui
```

Headless mode:

```powershell
cargo run --release -- --profile MyVillage run
```

## Project Structure (Where to Look)

| Crate / Folder | Responsibility | Key Files |
|---|---|---|
| `crates/xbemod-common` | Config TOML schema, OS locks, per-profile logs & cleanup | `config.rs`, `locks.rs`, `log_cleanup.rs`, `profile.rs` |
| `crates/xbemod-vision` | Screen capture, 2D-NMS template matcher, ZNCC OCR, embedded assets | `template.rs`, `ocr/mod.rs`, `assets.rs`, `build.rs` |
| `crates/xbemod-emulator` | MuMu 12 & BlueStacks 5 ADB, embedded `minitouch`, auto-rename, isolated ADB ports (`5039`/`5041`) | `mumu_adb.rs`, `bluestacks.rs`, `minitouch.rs`, `session.rs`, `settings.rs` |
| `crates/xbemod-core` | Main loop, screen classifier, Discord notify, Attack, Auto-Upgrade, BB, Donate, Village | `bot.rs`, `screen.rs`, `notify.rs`, `attack/*`, `auto_upgrade/*`, `builderbase/*`, `donate/*`, `village/*`, `vision_test.rs` |
| `crates/xbemod-gui` | `egui` Studio UI, settings cards, Vision Tester, system tray | `app.rs`, `settings.rs`, `widgets.rs`, `tray.rs` |
| `crates/xbemod` | CLI entrypoint, `setup_bot`, `GuiLogLayer`, diagnostic subcommands | `main.rs`, `setup.rs`, `commands/*` |
| `assets/` & `tools/` | Embedded templates, OCR fonts, `ocr-symbol-converter`, `minitouch` | `assets/templates/*`, `assets/ocr_symbols/*`, `tools/*` |

More details: [`docs/README.md`](docs/README.md) & [`docs/PROJECT_STATUS.md`](docs/PROJECT_STATUS.md).

## Roadmap (Planned / Pending)

- **Village routines**: Daily / Season Challenges, Clan Capital Forge & Contribute, Clear Obstacles, and Clan Games
- **Attack / Upgrade / Donate enhancements**: Dead Base detection, Book of Heroes automation, Saved Army training, Request troop composition editor
- **Assets & Calibration**: Remaining scenery (`AQ` 1/95) and broader SmartFarm/Spells templates (Scattershot, Spell Tower, mid-TH levels)

## Policy on Pull Requests & Forks

This project is developed as a personal, opinionated codebase under `GPL-3.0-or-later`. **External Pull Requests are not accepted.**  
You are very welcome to **fork** this repository and modify or expand it freely for your own use under the terms of the GPL-3.0 license.

## Known Issues & Tips

- **Missing templates or OCR mismatches**: enable Debug Images in *Notify & Advanced* and inspect `Profiles/<profile>/Logs/attack_crops/`.

## License & Disclaimer

Licensed under **`GPL-3.0-or-later`** — see [`LICENSE`](LICENSE). Anyone distributing modified binaries or forks must keep their source code open under the same GPL-3.0 license and retain original copyright notices.

This software is provided as-is without warranty, for personal automation use. Use at your own risk.