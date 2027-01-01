# xbemod-rust Feature Roadmap (MBR Parity Notes)

Ringkasan fitur dari referensi `xbeMOD v1.2.6[#140]` (MyBot v7.9.9) yang disepakati untuk dikerjakan secara bertahap di `xbemod-rust` (`v0.5.3+`).

## 1. Quick Wins (Siap Dikerjakan)
- [x] **Trader Raid Medals — Item Tambahan**: Tambah `Builder Gold`, `Builder Elixir`, `Clock Tower Potion`, `Hero Potion`, dan `Power Potion` (template PNG di `assets/templates/collect/trader/`, verifikasi halaman scroll via Vision Tester `Trader Raid Scan`, option/config/GUI/i18n). Pertimbangkan biaya per item bila perlu presisi di luar `TRADER_MAX_ITEM_COST = 350`.
- [x] **Clear Tombstones**: Selipkan deteksi & tap tombstone di alur `collect` resource Main Village.
- [x] **Collect LootCart**: Deteksi & klaim LootCart di Main Village.
- [x] **Builder Base — `Remove Obstacles`**: Bersihkan obstacle BB untuk tambahan gems (gunakan pola proteksi/overlay mirip Main Village).
- [x] **Builder Base — `Star Lab` Order**: Tambahkan config `order` & `upgrade_any` untuk Star Laboratory (ikuti gaya Lab Main Village).
- [x] **Android Util — `Enable/Disable Touches`**: Tombol utilitas ADB untuk mengaktifkan/menonaktifkan sentuhan layar emulator.
- [x] **Vision Tester — General Vision Lab**: Form interaktif OCR (`ALL FONTS`), Template (filter/ROI/multi-scale), Pixel/Color, Screenshot/Crop, dan Tap/Swipe (menggantikan bar `Fn:`).
- [x] **Auto-Start Delay (10s) & Daily Scheduler**: Countdown auto-start saat GUI dibuka (dengan tombol Cancel & status pill) serta pembatasan jam operasional harian 24 jam (`daily_active_start`..`daily_active_end`, mendukung lintas tengah malam) yang menahan bot di luar jam aktif.
- [ ] **CSV Attack Script Guide**: Dokumentasi lengkap penulisan script attack CSV (directive aktif `MAKE`/`DROP`/`WAIT`/`ABILITY`, referensi kode nama unit di `assets/templates/attack_bar/` termasuk unit baru seperti `Thrower`, serta catatan directive legacy MyBot yang diabaikan seperti `TRAIN`, `CCREQ`, `REDLN`, `DRPLN`, `RECALC`, `REMAIN`).

## 2. Fitur Inti Menengah
- [x] **Sell Magic Items (di `MagicItemWindow`)**: Modal seluruh template magic item, jual langsung dari `MagicItemWindow` (bukan dari Daily Bonus) untuk menambah gems dan membersihkan tombol boost hero/troop saat attack.
- [x] **Auto Request Specific Troop**: Edit isi slot request Clan Castle (Troop/Spell/Siege + qty) langsung di popup request CoC.
- [ ] **Hero Preference (Main Village)**: Pilih hero yang diinginkan; pengecekan & perubahan dilakukan di `ArmyOverview` sebelum berangkat attack.
- [x] **Siege Preference (Main Village)**: Cek Siege di attack bar; jika tidak sesuai preference, switch ke Siege pilihan.
- [ ] **Auto Upgrade — Books & Pet Potion**:
  - [ ] `Book of Fighting` (`> X days`)
  - [ ] `Book of Spell` (`> X days`)
  - [ ] `Book of Heroes` (`> X days`)
  - [ ] `Use Pet Potion`
- [ ] **Builder Base — `Optimize BOB Control`**: Prioritaskan quest pembukaan 6th Builder.
- [ ] **Human-like Behavior & Randomization Module**:
  - [ ] **Timing & Interval Jitter**: Variasi jeda acak pada `cycle_interval` (±15–25%), jeda antar-akun, delay observasi/scouting sebelum deploy, dan jeda acak sebelum klik `Next` saat search.
  - [ ] **Safe Housekeeping Task Shuffle**: Acak urutan tugas mandiri non-kritis (`Achievements`, `Daily Bonus`, `Clear Obstacles`, `Clear Tombstones`, `Collect LootCart`, `Gembox`, `Clan Capital Gold`) tanpa mengubah alur inti sekuensial (`FirstCheck -> Collect -> Upgrade/Wall -> Attack`) agar builder & resource tidak terbuang sia-sia.
  - [ ] **Occasional Human Idle Pause**: Jeda istirahat singkat (3–8 detik) yang muncul sesekali antar-routine atau pasca-serangan.

## 3. Belakangan / Menunggu Kondisi Khusus
- [x] **Sell Item From MagicBox**: Alur `free_magic_items` sudah ada; tinggal tunggu kejadian storage penuh untuk menangkap template.
- [ ] **Use Reinforcement Cake**: Tunggu akun yang sedang memiliki Reinforcement Cake untuk probe template & ROI.
- [ ] **Collect Event (`Cookie`, dll.)**: Tunggu event aktif untuk probe & template.
- [ ] **Enable Hero Journey**: Collect reward dari tab reward Hero Hall.
- [ ] **Join Tournament Match (`But No Attack`)**: Masuk match tournament tanpa melakukan serangan penuh.
- [x] **Attack CSV**: Standalone parser, 8-slice geometry, zoom-aware `diamond/22` scale, multi-slot drain, targeted `MAKE ... BUILDING`, `HeroAbilityScheduler`, Smart E-Drag Rage cluster adjust, universal 2-pass leftover sweep, dan Vision Tester preview/execute.
- [ ] **Builder Base — `Enable Custom Army` & `Attack Side`**: Sementara gunakan alur attack standar saat ini.

## 4. Masih Dipertimbangkan
- [ ] **Set Clan Castle to Sleep**

## 5. Dinyatakan Tidak Perlu / Sudah Cukup di Rust
- Halt Attack kompleks ala MBR (`Resume` thresholds, `When star bonus available`).
- `Skip First Check Routine` & `Skip Builder Base` saat Halt Attack.
- `Check Donate Early` & `Check AutoUpgrade Early` (di Rust sudah otomatis dicek terus).
- `Skip BB Routine on 6th Builder`.
- `Enable Extra Attack` + `Attack count` (di Rust sudah langsung diatur lewat jatah attack per switch).
- `Use Attack from: Active Base`.
- Style BB Wall Upgrade MBR (tetap pakai opt-in gaya Rust).
- Toggle BB `End Battle on 2 Stars` (tetap always surrender di 2 stars, tidak perlu stage 2).
- Style Auto-Upgrade terpisah MBR (tetap satu alur terpadu Buildings/Lab/Blacksmith/PetHouse gaya Rust).
- Bot `Stats` ala MBR (status akun & Capital Raid di Rust sudah cukup / lebih lengkap).
- Fitur MBR lama yang obsolete di CoC modern (`Train Army -> Options`, `Force Single PB logoff`, `Dock Android into Bot`, `Use minitouch`).