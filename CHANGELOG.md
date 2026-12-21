# Changelog

Catatan rilis di sini otomatis dipakai sebagai bagian **Highlights** saat membuat GitHub Release lewat tag `v*` (disertai daftar commit otomatis per kategori).

## [Unreleased]

## [0.4.1]
- **Auto-Upgrade Low Cost Mode**: Saat low_cost_mode aktif (wall reserve, sisa 1 builder, least upgrade time > 1 hari), building murah (<= 500k) yang ada di daftar ignore tetap diizinkan agar slot builder tidak menganggur (tetap menghormati Wall OFF, stay_at_th_level, dan toggle Hero OFF).
- **Standalone Embedded Assets**: Perbaikan `gembox` (sebelumnya cek disk langsung sehingga gagal tanpa folder `assets/`), lazy-load font OCR Clan Capital, dan `scan_donate_dir_matches` di Vision Tester agar seluruhnya memakai `xbemod_vision::assets::*`.
- **Auto-Upgrade OCR (`coc-upgrademenu-name`)**: Rename template `1.png` yang salah label menjadi `l_4.png` (fix `Wa1l` -> `Wall`, `ElixirCo1lector` -> `ElixirCollector`), perluasan `strip_building_count_suffix()` untuk akhiran `l`/`I`/`?`, pelebaran ROI `upgrade_btn`, serta tie-breaker IoU & log `[OCR-TIE]`.
- **Screen Detection & Debug Logs**: Tambah detector & dismiss `RaidWeekendResult`, tambah template/ROI `snackpack` & `snackpack_collect`, rapikan duplikasi log `[PIXEL]`/`[IMAGE]`/`[SCREEN-TMPL]` di `inspect_screen()`, serta pindahkan detector template-only (`LiveReplay`, `ForgeWindow`) ke bawah modal ber-pixel (`DailyChallengeWindow` kini dievaluasi sebelum `PostDefense`).
- **Per-Profile Window State**: Pindahkan penyimpanan `window_state.json` dari `%LOCALAPPDATA%\xbeMod\` ke `Profiles/<name>/window_state.json` dengan fallback baca dari lokasi lama.
- **Blacksmith, Pet House & Vision Tester ROI**: Tambah 16 template glyph baru `coc-upgrademenu-name`, sinkronkan `vision_test::read_upgrade_menu` agar auto-detect tab/section dan memakai helper ROI live yang sama (`read_card_name_with_meta`), hapus `name_crop_one_icon` yang tidak terpakai, serta seragamkan pembacaan nama Blacksmith & Pet House ke `x=773`.
- **Unified `click_away` Helper**: Seragamkan `click_away(emulator)` menjadi 1 parameter dengan tap acak di dalam `UNKNOWN_SAFE_CLICK_RECT` pada seluruh pemanggil (`auto_upgrade`, `builderbase`, `free_magic_items`, `clan_capital`, `daily_bonus`, `obstacles`).

## [0.4.0]
- **Clan Capital Raid (`Attack Capital`)**: Airship switch, Raid Map safety guard (`Start Raid`), Super Miner + Frost Spell healthbar tracking, HUD OCR report, per-account Capital Raid Report di Accounts Status, & Discord alert/summary.
- **Emulator Reliability**: Auto-restart emulator hingga 3x saat ADB gagal/offline pada startup (MuMu 12 & BlueStacks 5).
- **GUI & QoL**: Urutan `Tab` / `Shift+Tab` langsung pindah antar input Nickname di Multi-Account list, perbaikan Request CC di `ArmyOverviewWindow`, dan pengurangan duplicate glyph dump di Vision Tester.

## [0.3.0]
- Accounts Status page, strict `BuilderMenu` entry & template-only tab detection (`HV` + `BB`), dan Lab Assistant auto-assign.
