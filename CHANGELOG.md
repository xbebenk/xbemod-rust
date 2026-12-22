# Changelog

Catatan rilis di sini otomatis dipakai sebagai bagian **Highlights** saat membuat GitHub Release lewat tag `v*` (disertai daftar commit otomatis per kategori).

## [Unreleased]

## [0.4.4]
- **Multi-Language Support (English & Bahasa Indonesia)**: Menambahkan dukungan multi-bahasa untuk seluruh GUI utama (`xbemod-gui`), status langkah live di Dashboard (`BotTelemetry.step_label`), notifikasi Discord (`notify.rs` & alert di `bot.rs`), dan menu system tray (diambil saat startup) dengan 725 key terjemahan yang sinkron 100% di `en.toml` dan `id.toml`.
- **Live Language Switch & Backward-Compatible Config**: Menambahkan dropdown **UI Language / Bahasa UI** di tab **General & Accounts** yang langsung mengubah bahasa tanpa restart dan tersimpan otomatis ke `Profiles/<name>/config.toml`. `GeneralConfig.language` dimigrasi ke enum `UiLanguage` (`En`, `Id`) dengan deserialisasi aman (string tak dikenal otomatis fallback ke `en`) serta fallback key otomatis ke `en.toml`.
- **Debug-Friendly Log & Vision Policy**: Seluruh log teknis `tracing::` (`Logs/xbemod.log`), tab **Vision Tester**, serta nama item/unit/bangunan CoC sengaja dipertahankan dalam bahasa Inggris agar mudah dicari dan didiagnosis saat ada laporan bug di GitHub Issues.
- **Pondasi & Automated Locale Tests**: Menambahkan modul `xbemod-common::i18n` berbasis `AtomicU8` (lock-free) + `OnceLock` TOML bundles (`include_str!`), lengkap dengan unit test otomatis yang memvalidasi sintaks TOML, kesamaan key 100%, tidak adanya string kosong, serta kecocokan placeholder `{...}` antar bahasa.
- **Panduan Kontributor Multi-Bahasa (`docs/i18n.md`)**: Menambahkan dokumentasi lengkap langkah demi langkah untuk menambahkan bahasa baru (termasuk aturan placeholder, catatan font non-Latin, dan checklist test) — silakan buka [`docs/i18n.md`](docs/i18n.md) bagi yang ingin berkontribusi terjemahan bahasa lain!

## [0.4.3]
- **Builder Base Wall Upgrade**: Runner mandiri 2-pass BB Builder Menu (maks 8 scroll) dengan konfigurasi independen (`wallbb_enabled`, `use_gold/elixir`, `min_gold/elixir`), aturan `BB_WALL_MIN_ELIXIR_COST = 400_000` (skip otomatis Wall lv 1–6 Gold-only saat pakai Elixir), guard `allow_decrease = false` terhadap glitch OCR pindah tab, konfirmasi via `upgrade_window_bb` + safe rect, serta tombol **Test BB Upgrade Wall** di Vision Tester.
- **Wall Min-Cost Cache & Rightmost `add_wall` Matcher**: Menambahkan multi-match `match_all_in_rect` yang selalu memilih kandidat `+1` paling kanan (mencegah salah klik tombol `+10` di Main Village & Builder Base), serta cache cost Wall per akun (`main_wall_cache` / `bb_wall_cache`) untuk skip membuka Builder Menu saat saldo di bawah batas minimum.
- **Builder Base Popup & Screen Detection**: Menambahkan detector `upgrade_window_bb`, pembaruan `upgrade_window_bb_lab`, obstacle `VillageEditModeBb` / `VillageEditModeMain`, `WelcombackReward` (`welcomback_reward`), serta pengamanan `click_rect` upgrade BB agar tidak mengenai tombol Layout Editor.
- **ADB & Minitouch Anti-Hang Timeouts**: Menambahkan timeout per-command agar bot tidak pernah freeze/deadlock saat socket ADB putus atau zombie di tengah game: `adb_shell` (15s), `take_screenshot` (15s), `adb_connect` (15s), `ensure_ready` `get-state` (5s, MuMu & BlueStacks), sub-command `verify_adb_ready` (`get-state`, `getprop`, `pm path`, `connect` masing-masing 5s — mencegah hang hingga 9 menit), serta `minitouch` (`write_all`/`flush` 5s, `ensure_remote_binary` 10s). Waktu tunggu `adb_wait_for_device` tetap longgar (60s) agar aman dari boot loop pada PC berat.
- **Anti-Zombie ADB Process**: Menambahkan `cmd.kill_on_drop(true)` pada `adb_command` di `xbemod-emulator` sehingga setiap command ADB yang terkena timeout otomatis mematikan subprocess `adb.exe` terkait di Windows.

## [0.4.2]
- **Dedicated Wall Upgrade (Main Village)**: Runner mandiri 2-pass smart via Builder Menu tanpa scan tembok manual di map: Pass 1 mengumpulkan semua variasi cost Wall & early-exit jika saldo di bawah batas minimum (reset scroll via tab Lab -> Buildings), Pass 2 mengeksekusi Wall termurah dengan prioritas Elixir baru Gold (fallback otomatis). Mendukung single-wall maupun multi-wall batch (upgrade_more + dd_wall), serta berjalan independen di FirstCheck dan Step 8 loop utama selama ada builder bebas. Regular auto-upgrade otomatis mengabaikan kartu Wall.
- **Wall Upgrade Configuration & UI Settings**: Opsi konfigurasi baru WallConfig dengan toggle independen use_gold & use_elixir serta batas cadangan saldo min_gold & min_elixir. Card Settings UI kini dilengkapi kontrol toggle dan input batas minimum tersebut.
- **Wall Upgrade Assets & Vision Tester**: Penambahan 7 template action bar/konfirmasi (dd_wall, up_with_gold, up_with_elix, upgrade_more, confirm_gold, confirm_elix, upgrade_wall_okay) beserta ROI terkait, serta tombol baru Test Upgrade Wall di Vision Tester GUI (mendukung opsi Dry-Run dan Stop).
- **Builder Menu Swipe & Transition Tuning**: Jarak swipe Builder Menu dioptimalkan dari y=250 ke y=100 agar scroll kartu jauh lebih cepat, tracking state menu_open, serta penambahan delay penutupan (800ms) dan settle HUD report (1000ms) untuk mencegah glitch visual OCR ????????.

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
