# xbeMod Rust Rewrite - Implementation Plan

**Goal:** Rewrite xbeMOD Clash of Clans bot in Rust + egui with clean-room vision stack (template matching, color analysis, symbol-based OCR). No dependency on MyBot.run.dll or AutoIt.

**Target:** Single native binary (~5-10MB), hard to reverse-engineer, lightweight GUI for config only, multi-instance capable.

**New Project Location:** `C:\Users\xbe\Documents\xbemod-rust` (separate from AutoIt repo)

---

## Architecture Overview

```
xbemod/
├── Cargo.toml                 # Workspace root
├── xtask/                     # Build automation
├── crates/
│   ├── xbemod-common/           # Bot logic (Village, Army, Attack, Search, Config, Scheduler)
│   ├── xbemod-vision/         # Vision stack (Template matching, OCR, Screen capture)
│   ├── xbemod-emulator/       # Emulator control (ADB, MuMu shared folder, DXGI/WinAPI)
│   ├── xbemod-core/           # Bot logic (Village, Army, Attack, Search, Config, Scheduler)
│   ├── xbemod-gui/            # egui config UI (headless by default)
│   ├── xbemod-ipc/            # Multi-instance coordination (named pipes)
│   └── xbemod-common/         # Shared types, errors, config schema
├── assets/
│   ├── templates/             # PNG template images (UI elements, buildings, icons)
│   ├── ocr_symbols/           # Per-font symbol templates (replaces ImgLoc XML)
│   └── config_schema.json     # JSON Schema for config validation
└── xbemod.exe                 # Single release binary
```

---

## Crate Details

### 1. xbemod-common
**Shared types, configuration, error handling**

```rust
// Core domain types
pub struct Profile { pub name: String, pub config: BotConfig, paths: ProfilePaths }
pub struct BotConfig { 
    pub general: GeneralConfig,
    pub attack: AttackConfig,
    pub search: SearchConfig,
    pub upgrade: UpgradeConfig,
    pub donate: DonateConfig,
    pub notify: NotifyConfig,      // Deferred post-v1
    pub scheduler: SchedulerConfig,
    pub advanced: AdvancedConfig,
}

// Config loading with validation (JSON Schema + serde)
pub fn load_profile(name: &str) -> Result<Profile>;
pub fn save_profile(profile: &Profile) -> Result<()>;
pub fn migrate_config(old: &mut BotConfig) -> Result<()>;

// Error types
#[derive(Debug, thiserror::Error)]
pub enum XbeModError { ... }
```

### 2. xbemod-vision
**Clean-room vision stack - NO external DLL dependency**

```rust
// Screen capture abstraction (DUAL MODE per your spec)
pub trait ScreenCapture {
    fn capture(&mut self, region: Option<Rect>) -> Result<ImageBuffer<Bgr, Vec<u8>>>;
    fn capture_async(&mut self, region: Option<Rect>) -> impl Future<Output = Result<ImageBuffer>>;
}

// Implementations:
// 1. SharedFolderCapture (TRUE BACKGROUND - any renderer)
//    - Emulator writes region to shared folder (e.g., MuMu shared folder)
//    - Bot reads file from shared folder
//    - Works regardless of graphics renderer (OpenGL/DirectX/Vulkan)
//    - Slower due to file I/O
//
// 2. DxgiCapture (WINAPI BACKGROUND - DirectX only)
//    - DXGI Desktop Duplication API for screen capture
//    - WinAPI input injection (SendInput / PostMessage)
//    - Requires DirectX-capable emulator (MuMu with DirectX mode)
//    - Screen must be visible (not fully obscured)
//    - Faster - memory-based, no file I/O
//
// 3. AdbCapture (Fallback)
//    - `adb exec-out screencap` universal, works background

// Template Matching (replaces ImgLoc SearchTile/SearchMultipleTiles)
pub struct TemplateMatcher {
    pub method: MatchMethod,      // TM_CCOEFF_NORMED default
    pub scales: Vec<f32>,         // Multi-scale pyramid [0.8, 0.9, 1.0, 1.1, 1.2]
    pub rotation_invariant: bool, // ORB/AKAZE for rotated templates
    pub nms_threshold: f32,       // Non-maximum suppression
    pub min_confidence: f32,      // 0.85 default
}

impl TemplateMatcher {
    pub fn find_all(&self, haystack: &Image, needle: &Template) -> Vec<Match>;
    pub fn find_best(&self, haystack: &Image, needle: &Template) -> Option<Match>;
    pub fn find_at_scales(&self, haystack: &Image, needle: &Template) -> Vec<Match>;
}

pub struct Template {
    pub image: ImageBuffer<Bgra, Vec<u8>>,  // Preprocessed (edge-enhanced)
    pub mask: Option<ImageBuffer<Luma<u8>, Vec<u8>>>, // Alpha mask for transparent regions
    pub scales: Vec<f32>,                    // Precomputed pyramid
    pub orb_features: Option<OrbFeatures>,   // For rotation-invariant matching
}

// Color Analysis (replaces PixelSearch/ColorCheck)
pub struct ColorAnalyzer;
impl ColorAnalyzer {
    pub fn dominant_color(&self, region: &Image, k: usize) -> Rgb<u8>;  // k-means
    pub fn color_mask(&self, image: &Image, target: Rgb<u8>, tolerance: u8) -> ImageBuffer<Luma<u8>>;
    pub fn histogram(&self, region: &Image) -> [u32; 256];
    pub fn is_color_present(&self, image: &Image, target: Rgb<u8>, threshold: f32) -> bool;
}

// Symbol-based OCR (replaces ImgLoc DoOCR)
pub struct SymbolOcr {
    pub fonts: HashMap<String, FontSymbols>,  // "coc-build", "coc-latinA", etc.
    pub segmenter: TextSegmenter,
    pub min_confidence: f32,
}

pub struct FontSymbols {
    pub symbols: HashMap<char, Vec<Template>>,  // Multiple variants per char
    pub char_width_range: (u32, u32),
    pub char_height_range: (u32, u32),
    pub baseline_offset: i32,
}

pub struct TextSegmenter;
impl TextSegmenter {
    pub fn segment_line(&self, image: &Image) -> Vec<CharRegion>;  // Projection profile + connected components
    pub fn segment_multi_line(&self, image: &Image) -> Vec<Vec<CharRegion>>;
}

pub struct CharRegion { pub bbox: Rect, pub image: ImageBuffer<Bgra, Vec<u8>> }

impl SymbolOcr {
    pub fn recognize(&self, image: &Image, font_name: &str) -> OcrResult;
    pub fn recognize_region(&self, region: &CharRegion, font_name: &str) -> Option<(char, f32)>;
}

// ML Fallback OCR (for low-confidence symbol matches)
pub struct MlOcr {
    pub session: ort::Session,  // ONNX Runtime (PaddleOCR/CRNN model)
    pub input_size: (u32, u32),
}

impl MlOcr {
    pub fn recognize(&self, image: &Image) -> String;
}
```

**Asset Pipeline (build-time):**
- `assets/ocr_symbols/coc-build/` → `image_0.png`, `image_a.png`, `image_UP_A.png` → compile into `FontSymbols` at build time
- `assets/templates/` → UI element templates (buttons, icons, buildings) → compile into `Template` structs
- Use `include_bytes!` + `image::load_from_memory` for zero-copy embedding

### 3. xbemod-emulator
**MuMu-first emulator control via ADB + Shared Folder + DXGI/WinAPI**

```rust
pub trait EmulatorControl {
    async fn tap(&self, x: i32, y: i32) -> Result<()>;
    async fn swipe(&self, x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u32) -> Result<()>;
    async fn type_text(&self, text: &str) -> Result<()>;
    async fn key_event(&self, keycode: i32) -> Result<()>;
    fn get_screen_size(&self) -> (u32, u32);
    fn is_foreground(&self) -> bool;
}

// MuMu-specific implementations:
pub struct MuMuAdbControl {          // ADB-based (primary)
    pub serial: String,
    pub adb_path: PathBuf,
    pub screen_size: (u32, u32),
}

pub struct MuMuSharedFolderCapture {  // TRUE BACKGROUND MODE
    pub shared_folder: PathBuf,       // e.g., \\localhost\mumu_shared or local path
    pub region: Rect,
}

pub struct MuMuDxgiCapture {          // WINAPI BACKGROUND MODE (DirectX only)
    pub hwnd: HWND,
    pub duplication: DesktopDuplication,
}

pub struct MuMuWinApiInput {          // WinAPI input injection
    pub hwnd: HWND,
}

// Emulator detection & management
pub fn list_mumu_instances() -> Vec<EmulatorInfo>;
pub fn detect_running_mumu() -> Option<EmulatorInfo>;
pub fn launch_mumu(config: &MuMuConfig) -> Result<Box<dyn EmulatorControl>>;
```

### 4. xbemod-core
**Bot logic ported from AutoIt (Village, Army, Attack, Search, Config, Scheduler)**

```rust
// Main bot loop
pub struct Bot {
    pub profile: Profile,
    pub vision: VisionSystem,
    pub emulator: Box<dyn EmulatorControl>,
    pub capture: Box<dyn ScreenCapture>,  // Dual mode: SharedFolder | Dxgi | Adb
    pub state: BotState,
    pub scheduler: Scheduler,
    pub notifier: Notifier,               // Deferred post-v1
}

impl Bot {
    pub async fn run(&mut self) -> Result<()>;
    async fn main_loop(&mut self) -> Result<()>;
    async fn check_main_screen(&mut self) -> Result<bool>;
    async fn handle_village_tasks(&mut self) -> Result<()>;
    async fn handle_attack_cycle(&mut self) -> Result<()>;
    async fn handle_search(&mut self) -> Result<SearchResult>;
}

// Village Management
pub mod village {
    pub async fn collect_resources(bot: &mut Bot) -> Result<()>;
    pub async fn upgrade_buildings(bot: &mut Bot) -> Result<()>;
    pub async fn upgrade_heroes(bot: &mut Bot) -> Result<()>;
    pub async fn upgrade_walls(bot: &mut Bot) -> Result<()>;
    pub async fn upgrade_lab(bot: &mut Bot) -> Result<()>;
    pub async fn upgrade_pet_house(bot: &mut Bot) -> Result<()>;
    pub async fn request_cc(bot: &mut Bot) -> Result<()>;
    pub async fn donate_cc(bot: &mut Bot) -> Result<()>;
    pub async fn clan_games(bot: &mut Bot) -> Result<()>;
    pub async fn achievements(bot: &mut Bot) -> Result<()>;
    pub async fn clear_obstacles(bot: &mut Bot) -> Result<()>;
    pub async fn manage_shield(bot: &mut Bot) -> Result<()>;
    pub async fn switch_account(bot: &mut Bot, account_number: u32) -> Result<()>;
}

// Attack Systems
pub mod attack {
    pub async fn smart_farm(bot: &mut Bot) -> Result<AttackResult>;
    pub async fn csv_attack(bot: &mut Bot, csv: &AttackCsv) -> Result<AttackResult>;
    pub async fn red_area_attack(bot: &mut Bot) -> Result<AttackResult>;
    pub async fn smart_zap(bot: &mut Bot) -> Result<AttackResult>;
    pub async fn builder_base_attack(bot: &mut Bot) -> Result<AttackResult>;
    pub async fn clan_capital_attack(bot: &mut Bot) -> Result<AttackResult>;
    
    // CSV parsing (from xbebenkMod-EdragLoon.csv)
    pub struct AttackCsv { 
        pub notes: Vec<String>,
        pub train: TrainConfig,           // Troop/spell/hero counts per TH
        pub redln_drpln: RedLineConfig,   // REDLN/DRPLN per TH
        pub ccreq: CCRequestConfig,       // CCREQ per TH
        pub side: SideConfig,             // SIDE resources, forced side
        pub sideb: SideBuildingConfig,    // SIDEB building priorities
        pub make: Vec<MakeCommand>,       // MAKE vector drops
        pub drop: Vec<DropCommand>,       // DROP troop/spell/hero actions
        pub wait: Vec<WaitCommand>,       // WAIT delays
    }
    pub fn parse_attack_csv(path: &Path) -> Result<AttackCsv>;
}

// Search
pub mod search {
    pub async fn village_search(bot: &mut Bot, filters: &SearchFilters) -> Result<SearchResult>;
    pub async fn dead_base_detect(bot: &mut Bot) -> Result<DeadBaseResult>;
    pub async fn weak_base_detect(bot: &mut Bot) -> Result<bool>;
    pub fn compare_resources(current: &Resources, target: &Resources) -> bool;
}

// Army (No auto-train - manual train, bot uses composition)
pub mod army {
    pub async fn read_army_composition(bot: &mut Bot) -> Result<ArmyComposition>;
    pub async fn read_cc_troops(bot: &mut Bot) -> Result<CCTroops>;
    pub async fn wait_for_training(bot: &mut Bot) -> Result<()>;
    pub fn calculate_attack_army(config: &AttackConfig, available: &ArmyComposition) -> ArmyPlan;
}

// Scheduler (Boost, Clock Tower, Shield)
pub mod scheduler {
    pub struct Scheduler { tasks: Vec<ScheduledTask> }
    pub enum ScheduledTask { BoostBarracks, BoostHeroes, ClockTower, ShieldCheck, ... }
    impl Scheduler { pub fn tick(&mut self, bot: &mut Bot) -> Result<()>; }
}
```

### 5. xbemod-gui
**egui config UI - headless by default, opens on demand**

```rust
pub fn run_gui(profile: Option<Profile>) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([800.0, 600.0])
            .with_icon(load_icon()),
        ..Default::default()
    };
    eframe::run_native("xbeMod Config", options, Box::new(|cc| Box::new(ConfigApp::new(cc, profile))))?;
    Ok(())
}

struct ConfigApp {
    profile: Profile,
    tabs: Vec<Tab>,
    active_tab: usize,
    running: bool,
    log_buffer: Arc<Mutex<Vec<LogEntry>>>,
}

impl eframe::App for ConfigApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Top bar: Profile selector, Start/Stop, Minimize to tray
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| { ... });
        
        // Side panel: Tab navigator
        egui::SidePanel::left("tabs").show(ctx, |ui| { ... });
        
        // Central panel: Active tab content
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.active_tab {
                0 => self.general_tab(ui),
                1 => self.attack_tab(ui),
                2 => self.search_tab(ui),
                3 => self.upgrade_tab(ui),
                4 => self.donate_tab(ui),
                5 => self.notify_tab(ui),      // Placeholder for post-v1
                6 => self.scheduler_tab(ui),
                7 => self.advanced_tab(ui),
                8 => self.profiles_tab(ui),
                9 => self.logs_tab(ui),
                _ => {}
            }
        });
    }
}

// Tabs mirror AutoIt GUI structure:
// General, Attack, Search, Upgrade, Donate, Notify (placeholder), Scheduler, Advanced, Profiles, Logs
```

### 6. xbemod-ipc
**Multi-instance coordination via named pipes**

```rust
pub struct InstanceManager {
    pipe_name: String,           // "xbemod-{profile-name}"
    listener: Option<tokio::net::windows::named_pipe::Server>,
    clients: HashMap<String, ClientHandle>,
}

impl InstanceManager {
    pub fn acquire_lock(profile: &str) -> Result<InstanceLock>;
    pub fn register_instance(profile: &str, handle: InstanceHandle) -> Result<()>;
    pub fn send_command(profile: &str, cmd: InstanceCommand) -> Result<()>;
    pub fn broadcast(cmd: InstanceCommand) -> Result<()>;
}

pub enum InstanceCommand {
    Pause, Resume, Stop, ReloadConfig, SwitchProfile(String), GetStatus,
}

// Single-process multi-instance (recommended):
// - One Tokio runtime, multiple Bot tasks
// - Shared vision cache, isolated profile state
// - Mutex per profile for config/files
```

---

## Vision Stack Implementation Details

### Template Matching Pipeline

```
Input: Game screen (BGR) + Template (BGRA with alpha mask)

1. Preprocess haystack:
   - Convert to grayscale
   - Optional: CLAHE for lighting normalization
   - Build image pyramid (scales: 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3)

2. Preprocess needle (done at asset build time):
   - Edge enhancement (Laplacian/Sobel)
   - Extract alpha mask from BGRA
   - Build scale pyramid + ORB features

3. Match at each scale:
   - cv::matchTemplate(gray_haystack, gray_needle, TM_CCOEFF_NORMED, mask)
   - Threshold > min_confidence (0.85)
   - Non-maximum suppression (IoU > 0.3)

4. Aggregate matches across scales:
   - Group nearby matches (DBSCAN, eps=10px)
   - Weight by confidence * scale_factor
   - Return best N matches with sub-pixel refinement

5. Rotation-invariant fallback (if enabled):
   - Detect ORB keypoints in haystack region
   - Match against needle ORB descriptors
   - Estimate homography → warp → verify
```

### Symbol OCR Pipeline

```
Input: Text region image (BGR) + Font name (e.g., "coc-build")

1. Preprocess:
   - Convert to grayscale
   - Binarize (adaptive threshold / Otsu)
   - Invert if text is dark on light

2. Segment:
   - Horizontal projection profile → line detection
   - Per line: Vertical projection → character gaps
   - Connected components for touching chars
   - Filter by aspect ratio, size (font-specific ranges)

3. Recognize per character:
   - Resize char to canonical size (font-specific)
   - For each template variant of target charset:
     - matchTemplate(TM_CCOEFF_NORMED)
   - Best match > threshold → character
   - If all < threshold → ML fallback (PaddleOCR ONNX)

4. Post-process:
   - Join characters with space heuristic
   - Dictionary correction (game-specific vocab)
   - Confidence scoring
```

### Asset Format (replaces ImgLoc XML)

```
assets/
├── templates/                    # UI/Building/Icon templates (MINIMAL SET)
│   ├── buttons/
│   │   ├── attack.png           # Attack button
│   │   ├── next.png             # Next base button
│   │   ├── donate.png           # Donate button
│   │   └── ...
│   ├── buildings/
│   │   ├── builder_hut.png      # Builder hut icon
│   │   ├── townhall.png         # Town Hall
│   │   └── ...
│   └── icons/
│       ├── gold.png             # Gold icon
│       ├── elixir.png           # Elixir icon
│       ├── dark_elixir.png      # Dark Elixir icon
│       └── ...
│
└── ocr_symbols/                 # Per-font symbol sets (from listSymbols_xxx/)
    ├── coc-build/               # Build menu font (digits, (), letters)
    │   ├── image_0.png          # 16x24 BGRA
    │   ├── image_a.png
    │   ├── image_UP_A.png       # Uppercase variant
    │   └── meta.json            # { "char_width": [12,18], "baseline": 4 }
    ├── coc-latinA/              # General Latin font
    ├── coc-bonus/               # Bonus screen font
    └── ...
```

**Build-time compilation** (`build.rs`):
```rust
// In xbemod-vision build.rs
fn main() {
    // Embed templates
    let templates = embed_templates("assets/templates");
    std::fs::write("src/embedded_templates.rs", &templates)?;
    
    // Embed OCR fonts
    let fonts = embed_ocr_fonts("assets/ocr_symbols");
    std::fs::write("src/embedded_fonts.rs", &fonts)?;
}
```

---

## OCR Symbol Converter Tool

**New tool:** `tools/ocr-symbol-converter/`

```rust
// Converts your existing listSymbols_xxx/ PNG folders → embedded FontSymbols
// Input: C:\Users\xbe\Desktop\ImglocUtilities\MBR OCR TOOL v4.1\listSymbols_coc-build\
// Output: FontSymbols struct embedded in xbemod-vision

fn main() {
    let source_dir = std::env::args().nth(1).expect("source dir");
    let output_dir = std::env::args().nth(2).expect("output dir");
    
    // Scan listSymbols_coc-xxx/ folders
    // Parse filename convention: image_{char}.png, image_UP_{char}.png
    // Load each PNG → BGRA template with alpha mask
    // Generate meta.json with char_width_range, char_height_range, baseline_offset
    // Write to assets/ocr_symbols/{font_name}/
}
```

---

## CSV Attack Parser (from xbebenkMod-EdragLoon.csv)

```rust
pub struct AttackCsv {
    pub notes: Vec<String>,
    pub train: TrainConfig,           // TRAIN section: troop/spell/hero per TH
    pub redln_drpln: RedLineConfig,   // REDLN/DRPLN per TH
    pub ccreq: CCRequestConfig,       // CCREQ per TH range
    pub side: SideConfig,             // SIDE: resource thresholds, forced side
    pub sideb: SideBuildingConfig,    // SIDEB: building priorities per TH
    pub make: Vec<MakeCommand>,       // MAKE: vector drops
    pub drop: Vec<DropCommand>,       // DROP: troop/spell/hero deployment
    pub wait: Vec<WaitCommand>,       // WAIT: delays
}

pub struct TrainConfig {
    pub troops: HashMap<String, Vec<TroopCount>>,  // per TH level
    pub spells: HashMap<String, Vec<SpellCount>>,
    pub heroes: HashMap<String, Vec<HeroCount>>,   // with activation mode (1=auto, 2=timed, 3=checkboth)
}

pub struct MakeCommand {
    pub vector: char,           // Q,R,M,N,O,S,T,U,V,C,D,W,B,K,P,E,F,G,H,I,J
    pub side: String,           // FRONT-LEFT, FRONT-RIGHT, LEFT-FRONT, RIGHT-FRONT, BACK-LEFT, BACK-RIGHT
    pub drop_points: u32,
    pub add_tiles: i32,
    pub versus: String,         // EXT-INT, INT-EXT, IGNORE
    pub random_x: u32,
    pub random_y: u32,
    pub target_building: Option<String>,  // INFERNO, EAGLE, TOWNHALL, AIRDEFENSE
}

pub struct DropCommand {
    pub vector: String,         // Q,R,M-N,O,S,T,U,V,C,D,W,B,K,P,E,F,G,H,I,J
    pub index: String,          // 1, 4-7, 2-7, 10, etc.
    pub qty_per_vector: u32,
    pub troop_name: String,     // LSpell, Ball, EDrag, RSpell, FSpell, King, Queen, etc.
    pub delay_drop: String,     // 0, 55-70, 50-70
    pub delay_change: String,   // 200, 27-50, 50-70
    pub sleep_after: String,    // 500, 15-20, 6000-7000
    pub target_building: Option<String>,
}
```

---

## Configuration Migration (AutoIt INI → TOML)

```toml
# config.toml (per profile)
[general]
profile_name = "MyVillage"
emulator = "MuMu"
instance = "MuMuPlayer"
language = "en"
background_mode = "SharedFolder"  # SharedFolder | Dxgi | Adb

[attack]
strategy = "CSV"                  # SmartFarm | CSV | RedArea | SmartZap | BuilderBase | ClanCapital
csv_file = "Attacks/EdragLoon.csv"
troop_composition = { ... }
spell_usage = { ... }
hero_usage = { ... }

[search]
enabled = true
filters = { min_gold = 100000, min_elixir = 100000, min_th = 1, max_th = 15, ... }
dead_base = { enabled = true, threshold = 0.3 }
next_button_search = true

[upgrade]
priority = ["TownHall", "EagleArtillery", "InfernoTower", ...]
heroes = { king = true, queen = true, warden = true, champion = true }
walls = { enabled = true, max_level = 16 }
lab = { enabled = true, priority = [] }
pet_house = { enabled = true }

[donate]
request_troops = ["Balloon", "Dragon", ...]
donate_troops = ["Archer", "Barbarian", ...]
blacklist = []
whitelist = []

[notify]
# Placeholder for post-v1
discord_webhook = ""
telegram_bot_token = ""
telegram_chat_id = ""
pushbullet_token = ""
events = []

[scheduler]
boost_barracks = { enabled = true, interval_hours = 24 }
boost_heroes = { enabled = true, interval_hours = 24 }
clock_tower = { enabled = true, interval_hours = 8 }
shield_check = { enabled = true, interval_minutes = 30 }

[advanced]
ocr_confidence = 0.85
template_confidence = 0.85
debug_images = false
headless = false
multi_instance = true
shared_folder_path = "C:\\MuMu\\shared"  # For SharedFolder capture mode
```

**Migration tool:** `tools/xbemod-migrate/` reads `Profiles/*/config.ini` → writes `config.toml`

---

## Implementation Phases

### Phase 1: Foundation (Week 1-2)
- [ ] Create `C:\Users\xbe\Documents\xbemod-rust` workspace
- [ ] Workspace setup: `cargo new --workspace xbemod-rust`
- [ ] Crates: common, vision, emulator, core, gui, ipc
- [ ] xtask for asset embedding (build.rs)
- [ ] xbemod-common: Config schema, Profile loading, Error types
- [ ] xbemod-vision: ScreenCapture trait, basic TemplateMatcher (single scale)
- [ ] xbemod-emulator: MuMu ADB control (tap, swipe, screencap)
- [ ] Asset pipeline: embed minimal templates, OCR symbols (sample set)
- [ ] Basic CLI: `xbemod --profile MyVillage --headless run`

### Phase 2: Vision Stack (Week 3-4)
- [ ] Multi-scale template matching + pyramid + NMS
- [ ] Rotation-invariant matching (ORB) for buildings
- [ ] Color analyzer (dominant color, masking, histogram)
- [ ] Text segmenter (projection profiles + CC)
- [ ] Symbol OCR engine (per-font, multi-variant)
- [ ] ML OCR fallback (ONNX Runtime + PaddleOCR model) - optional for v1
- [ ] **Dual capture modes:**
    - [ ] SharedFolderCapture (MuMu shared folder)
    - [ ] DxgiCapture (DXGI Desktop Duplication + WinAPI input)
- [ ] Vision benchmarks vs AutoIt on real screenshots

### Phase 3: Core Bot Logic (Week 5-8)
- [ ] Village: Collect, Upgrade (buildings/heroes/walls/lab/pet), CC, Obstacles, Shield
- [ ] Army: Read composition, Read CC, Wait training, Plan attack
- [ ] Search: Village search loop, Filters, Dead base detect, Weak base
- [ ] Attack: Smart Farm, **CSV parser**, Red Area, Smart Zap, Builder Base, Clan Capital
- [ ] Scheduler: Boosts, Clock Tower, Shield check
- [ ] Profile switching, Multi-instance coordination

### Phase 4: GUI & Polish (Week 9-10)
- [ ] egui ConfigApp with all tabs (General, Attack, Search, Upgrade, Donate, Notify-placeholder, Scheduler, Advanced, Profiles, Logs)
- [ ] System tray integration (minimize to tray, notifications)
- [ ] Config migration tool (AutoIt INI → TOML)
- [ ] Logging: structured (tracing), file rotation, in-GUI log viewer
- [ ] Debug image saving (organized by feature/timestamp)
- [ ] Performance profiling, memory leak checks

### Phase 5: Testing & Release (Week 11-12)
- [ ] Integration tests on MuMu (primary), BlueStacks 5 (secondary)
- [ ] Windows 11 background mode: **Both SharedFolder and DXGI/WinAPI**
- [ ] Multi-instance stress test (3+ profiles)
- [ ] OCR accuracy validation on all fonts
- [ ] Attack success rate benchmark vs AutoIt version
- [ ] Release build: `cargo build --release --target x86_64-pc-windows-msvc`
- [ ] Single binary < 15MB, starts < 2s, memory < 200MB
- [ ] Documentation, README, config examples

---

## Key Technical Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Language | Rust | Native, no runtime, hard to RE, memory safe |
| GUI | egui | Immediate mode, tiny, perfect for config-only UI |
| Vision | OpenCV (opencv-rust) | Industry standard, fast, multi-scale, feature matching |
| OCR | Symbol-based + ML fallback | Matches ImgLoc design, deterministic, extensible |
| Screen Capture | **Dual: SharedFolder (primary) + DXGI/WinAPI (DirectX)** | Matches your two background modes |
| Emulator | **MuMu first** (ADB + shared folder) | Your priority |
| Emulator Control | ADB primary, WinAPI input for DXGI mode | Universal + DirectX background |
| Config Format | TOML (runtime) + JSON Schema (validation) | Human-readable, typed, migratable |
| Multi-instance | Single process + Tokio tasks | Shared vision cache, low overhead, isolated state |
| Async Runtime | Tokio | Mature, performant, good ecosystem |
| Logging | tracing + tracing-appender | Structured, leveled, file rotation |
| Serialization | serde + serde_json/toml | Standard, fast, flexible |
| Image Processing | image + imageproc + opencv | Pure Rust + OpenCV bindings |

---

## Risks & Mitigations

| Risk | Likelihood | Impact | Mitigation |
|------|------------|--------|------------|
| OpenCV build complexity | High | Medium | Use `opencv` crate with prebuilt binaries; vendor if needed |
| ONNX Runtime integration | Medium | Medium | Use `ort` crate; bundle model in binary via `include_bytes` |
| DXGI Desktop Duplication | Medium | High | SharedFolder primary; DXGI as optional feature flag |
| Template matching accuracy | Medium | High | Extensive test corpus; tune thresholds per template |
| OCR symbol coverage | Medium | High | Start with your existing symbol images; expand iteratively |
| Anti-cheat detection | Low | Critical | Human-like delays, random offsets, background mode |
| Config migration fidelity | Medium | Medium | Round-trip test: INI → TOML → INI comparison |
| Multi-instance contention | Low | Medium | Per-profile mutex, separate temp dirs, named pipe IPC |
| MuMu shared folder path | Medium | Medium | Detect automatically; configurable fallback |

---

## Validation Criteria

**MVP (Phase 3 complete):**
- [ ] Bot runs headless on MuMu for 1 hour without crash
- [ ] Successfully completes: Collect → Upgrade → Request CC → Search → Attack → Return
- [ ] OCR reads gold/elixir/dark elixir correctly 95%+
- [ ] Template matching finds attack button, next button, builder huts 99%+
- [ ] **Both capture modes work:** SharedFolder (any renderer) + DXGI (DirectX)
- [ ] Multi-instance: 3 profiles run simultaneously without conflict

**Full Release (Phase 5 complete):**
- [ ] All attack strategies work (Smart Farm, CSV, Red Area, Smart Zap, BB, Capital)
- [ ] **Both background modes functional** (SharedFolder + DXGI/WinAPI)
- [ ] GUI config saves/loads correctly, all tabs functional
- [ ] Config migration from AutoIt profiles works 100%
- [ ] Single binary < 15MB, starts < 2s, memory < 200MB
- [ ] Documentation, README, config examples

---

## Deferred Decisions (Post-v1)

1. **License** - GPLv3 vs MIT vs Apache-2.0 vs proprietary (discuss later)
2. **Notifier Channels** - Discord, Telegram, Pushbullet, Webhook, Email
3. **Additional Emulators** - BlueStacks 5, MEmu, LDPlayer, Nox
4. **ML OCR Model Training** - Custom PaddleOCR/CRNN for game fonts
5. **Web Dashboard** - Remote monitoring/control via web UI
6. **Plugin System** - Dynamic attack strategy loading

---

## File Structure Summary

```
xbemod-rust/
├── Cargo.toml
├── xtask/
│   ├── Cargo.toml
│   └── src/main.rs              # Build automation (embed assets, generate code)
├── crates/
│   ├── xbemod-common/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── config.rs        # Config schema, loading, validation, migration
│   │       ├── profile.rs       # Profile management
│   │       └── error.rs
│   ├── xbemod-vision/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── capture.rs       # ScreenCapture trait + SharedFolderCapture/DxgiCapture/AdbCapture
│   │       ├── template.rs      # TemplateMatcher, Template, pyramid, ORB
│   │       ├── color.rs         # ColorAnalyzer
│   │       ├── ocr/
│   │       │   ├── mod.rs
│   │       │   ├── symbols.rs   # SymbolOcr, FontSymbols, TextSegmenter
│   │       │   └── ml.rs        # MlOcr (ONNX Runtime) - optional
│   │       └── embedded.rs      # Generated by build.rs (include_bytes! assets)
│   ├── xbemod-emulator/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── mumu_adb.rs      # MuMu ADB control
│   │       ├── mumu_shared.rs   # MuMu SharedFolder capture
│   │       ├── mumu_dxgi.rs     # MuMu DXGI capture + WinAPI input
│   │       └── detect.rs        # MuMu instance detection
│   ├── xbemod-core/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── bot.rs           # Main Bot struct, run loop
│   │       ├── state.rs         # BotState, enums
│   │       ├── village/         # Village management modules
│   │       ├── attack/          # Attack strategy modules (CSV parser!)
│   │       ├── search/          # Search modules
│   │       ├── army/            # Army modules
│   │       ├── scheduler/       # Scheduler
│   │       └── notifier/        # Notifier (placeholder)
│   ├── xbemod-gui/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── app.rs           # ConfigApp (eframe)
│   │       ├── tabs/            # Per-tab UI modules
│   │       └── widgets/         # Custom egui widgets
│   └── xbemod-ipc/
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs
│           ├── manager.rs       # InstanceManager
│           └── protocol.rs      # InstanceCommand, serialization
├── assets/
│   ├── templates/               # Source template images (MINIMAL SET)
│   ├── ocr_symbols/             # Source symbol images (from listSymbols_xxx/)
│   └── config_schema.json       # JSON Schema for config validation
├── tools/
│   ├── ocr-symbol-converter/    # Converts listSymbols_xxx/ → assets/ocr_symbols/
│   └── xbemod-migrate/          # Config migration (AutoIt INI → TOML)
└── .github/
    └── workflows/               # CI/CD (build, test, release)
```

---

## Next Steps

1. **Create new project folder:** `C:\Users\xbe\Documents\xbemod-rust`
2. **Initialize workspace:** `cargo new --workspace xbemod-rust` inside that folder
3. **Set up xtask** for asset embedding
4. **Start Phase 1** implementation

The plan is ready for implementation. The vision stack design with dual capture modes (SharedFolder + DXGI/WinAPI) and MuMu-first emulator support is the critical path.

---

## Progress Log

### 2026-12-05 — Foundation + Emulator + Screen Detection (DONE)
Build & tests hijau (`cargo build --release`, `cargo test`).

**Build fixes**
- Fixed compile errors (emulator `Command`, core `Instant`, `tracing-appender`, test mutability, CSV/IPC/template test expectations).
- Config structs now `#[serde(default)]` so partial `config.toml` works.

**Emulator (`xbemod-emulator`)**
- List / launch / stop instances (`control -v N launch|shutdown`).
- Screenshot via `adb exec-out screencap` → shared folder.
- Settings: version, renderer (`vk`/`dx`), resolution (`resolution_*.custom`), density/font scale (tied to DPI), rename, window pos/size (`control layout_window`).
- Shared folder from `.nemu`; custom `adb_path` support.
- App lifecycle: `get_pid` / `is_foreground` / `launch_app` / `ensure_app_foreground` (bring-to-front).
- Verbose pixel/setting logs.

**Screen detection (`xbemod-core/src/screen.rs`)**
- `CoCScreenConfig` holds all coords/colors + `tolerance` (single place to tweak).
- Stages: logo → loading → welcome → problem → main screen.
- `wait_main_screen()` writes a fresh screenshot each tick, classifies, dismisses popups (Welcome Okay, Problem/dismiss).
- Helpers: `is_logo`, `is_loading`, `is_main_screen`, `is_builder_screen`, `is_normal_screen`, `is_welcome_page`, `is_problem_affect`, `detect_main_kind` (normal village vs builder base).

**CLI (`xbemod`)**
- Subcommands: run, gui, list-profiles, list-instances, emulator-info, set-resolution, set-renderer, set-density, set-font-scale, rename, set-window, stop, village-report, doctor, zoomout, centerbase, getvillagesize, findstone, findtree, collect.
- Interactive commands during run: `/start`, `/pause`, `/resume`, `/stop`, `/status`, `/help` with `xbemod>` prompt.
- Logging to console + `Logs/xbemod.log`, default level `info`.

**GUI (`xbemod-gui`)**
- Emulator tab: detect/refresh, apply resolution/renderer/density/rename/window, launch/stop (threaded, non-blocking).
- Start/Stop wired to real `Bot::run` via background thread + shared `RunState`.
- Fixed "Cannot start a runtime from within a runtime" (main is non-async; GUI not wrapped in `block_on`).

**Bot loop (`xbemod-core/src/bot.rs`)**
- `RunState {Running, Paused, Stopped}` + `Arc<Mutex<RunState>>` control.
- Loop honors pause/stop without holding the lock during sleep.

### OCR Fix 2026-12-05 — Overlap Resolution
- **Problem**: Gold 1294002 terbaca 1222002 — digit "9"/"4" di x=23 kalah overlap dengan "1" (narrow ≤4px).
- **Fix**: Overlap resolution di `recognize()` sekarang prioritas template lebih lebar > narrow (≤4px), baru score. `crates/xbemod-vision/src/ocr/mod.rs:299`.
- **Greedy**: `greedy_threshold` default diturunkan 0.15 → 0.05 (MSE 0.15+ terlalu longgar, menghasilkan false match).
- Build & test hijau (46 tests).

### 2026-12-07 — OCR Greedy Matcher Removal
- **Removed**: OCR greedy matcher entirely from CLI and codebase
- **Changes**: 
  - Removed `--greedy` and `--greedy-threshold` flags from `village-report` CLI command
  - Removed `greedy` and `greedy_threshold` parameters from `village_report()` function
  - Removed code that attempted to set `ocr.greedy` and `ocr.greedy_threshold` (fields no longer exist in `SymbolOcr`)
  - Removed `#[allow(clippy::too_many_arguments)]` from `village_report` (fewer args)
- **Rationale**: The new ZNCC-based OCR engine (rewritten 2026-12-06) uses segment-level matching with overlap resolution, making the fallback greedy MSE matcher obsolete
- Build & test hijau (all 63 tests pass).

### 2026-12-06 — Village Report, OCR Rewrite, Village Size, Zoom/Center, Collect (DONE)
Build & test hijau (`cargo build --release`, `cargo test` = 10 tests).

**VillageReport (`village_report.rs`) + CLI `village-report`**
- Baca Gold/Elixir/Dark/Gems/Builders via OCR; flag `--only --ocr-invert --ocr-min --greedy --greedy-threshold --ocr-debug`.
- Hasil terverifikasi (contoh: 51374 / 1754468 / 116634 / 1572 / 1-6).

**OCR Engine (`ocr/mod.rs`) — REWRITE**
- Segmentasi (binarize 230 → proyeksi vertikal) + ZNCC per segmen (bukan sliding MSE).
- Template NOT inverted; `min_confidence` 0.80; `greedy_threshold` 0.05.

**Minitouch (`minitouch.rs`)**
- Push binary ke `/data/local/tmp/minitouch` + chmod 755; push script; run `minitouch -i -f`.
- Binary: `tools/minitouch/minitouch`.

**Village Size (`village_size.rs`) + CLI `getvillagesize`/`findstone`/`findtree`**
- `find_stone` (region 0,380→420,700) + `find_tree` (380,0→1080,280); `get_village_size` → jarak stone-tree → zoom.
- Tabel referensi 58 scenery (`SceneryRef`, diamond 1080x760); `save_village_debug_image`.
- Deteksi pasangan stone+tree: `find_stone_candidates` (conf≥0.85, Top-3) → pilih tree pertama yang ketemu.

**Zoom + Center (`converge_view`) — CLI `zoomout`/`centerbase`**
- Hybrid: zoom-out preset pinch-in statis (`ZoomOut`/`ZoomOutFine`) + centering drag minitouch.
- Mapping MyBot: `dev = (760 - game_y, game_x)` (rotasi 90°, game 1080x760 → device 760x1080).
- Drag: start acak ±100px sekitar pusat game, sub-step ~15px, pressure 100, timing 250/10/1000, stream stdin.
- Exit SUKSES: stone ter-center (`|delta|<=tol` default 25) DAN `0.9<=zoom<=1.2`. Tolak undershoot (<0.9). Break no-move (<3px).
- Cache: binary+script push sekali; zoom via `-i -f`, drag via `-i` stdin.

**Collect (`village.rs`) + CLI `collect`**
- `get_village_size` → diamond; per jenis (gold/elixir/dark) `find_all` (conf≥0.80) → filter `is_inside_diamond` → pilih confidence tertinggi dalam diamond.
- `is_inside_diamond` (diamond rotated: `|x-cx|/hw + |y-cy|/hh <= 1`) + unit tests.
- Tap 1 coord per jenis (dedup <20px, delay 300ms).

**Tooling**
- `git init` (branch main, commit "Initial commit"); `.gitignore` (`/Logs`, `build_*.txt`, `run1_out.txt`, `.kilo/`); plan dipindah ke `docs/center-base-plan.md`.

### 2026-12-09 — GUI, Preflight, ADB Isolation, Auto-Upgrade Wiring, Switch Account (DONE)

Audit langsung dari source + `cargo check/test --workspace` (69 test lulus, 0 gagal).

**Milestone ter-merge ke `main`**
- **GUI Config Wiring** (`7830d68`, `baa70be`): semua field `BotConfig` terhubung ke GUI,
  profile save/create, runtime sync, test roundtrip config.
- **Emulator Pre-flight + Live GUI Logs** (`0d62711`, `76639fc`): sesi menolak/mengonfigurasi
  ulang display yang bukan `1080x760@160dpi`; `GuiLogLayer` meneruskan `tracing` ke GUI.
- **Modern GUI Polish** (`58b21b0`): theme, Phosphor icons, KPI dashboard, custom widgets.
- **ADB Daemon Isolation + Auto-Reconnect** (`387af2a`): `DEFAULT_ADB_SERVER_PORT = "5039"`,
  env `ANDROID_ADB_SERVER_PORT`/`XBEMOD_ADB_SERVER_PORT`, reconnect serial lalu relaunch.
- **Auto-Upgrade Wiring + Loop/Potion Logging** (`e4216d1`):
  `UpgradeConfig` diperluas dengan field auto-upgrade; `From<&UpgradeConfig> for
  AutoUpgradeConfig` dipanggil di `Bot::new`; `check_builder_potion -> Result<bool>` dan
  runner me-refresh report + membuka ulang menu; `bot.rs` mencatat alasan skip dan sisa
  cooldown; GUI tab Upgrades menampilkan card baru.
- **Switch Account** (`bce9577`): CLI `switch-account <ACCOUNT_NUMBER>` +
  `village::switch_account(bot, account_number)` (validasi 1–16, deteksi splitter,
  paging, tap di atas splitter, jeda reload).

**Gap yang masih terbuka (lihat `docs/PROJECT_STATUS.md` §4)**
- Beberapa template `assets/templates/auto_upgrade/` belum ada; `dialogs/upgrade_button.png`
  tidak cocok dengan file `menu/upgrade_button.png`.
- `switch_accounts` dan interval (`cycle/collect/upgrade`) belum di-wire dari `BotConfig`.
- `attack`/`search`/`donate`/`scheduler`/`notify` masih GUI-only; belum ada implementasi core.
- Stub: `find_th_in_upgrade_progress`, `read_builder_count`, `manage_shield`, `xbemod-ipc`,
  `xbemod-vision/build.rs`.
- Koordinat switch-account `(885,363)` dan `(725,178)` masih perlu verifikasi/kalibrasi.

### 2026-12-11 — Attack/EBO/Report, Donate CC, Scenery Audit, ProblemKind, Halt-Attack & Multi-Attack Cycle (DONE)

**Milestone ter-merge ke `main` (`6d569ad`)**
- **Attack, OCR & Report** (`6eb2888` .. `5801177`): `attack/search.rs`, `attack/smart_farm.rs`, `attack/bar.rs`, `attack/report.rs` (`Attack Report` tab + `Logs/attack_report.txt` & `Logs/attack_log.csv`), dynamic diamond, EBO (`EndBattleConfig` + `coc-damage`), smart spells, `StarBonusPage`, `ConfirmSurrenderWindow`, `ReturnHomeLose`, CLI `test-loot-ocr` & `test-attack-bar`.
- **Clan Chat Request & Donate** (`50d090f` .. `d2dc326`): `donate/mod.rs` & `donate/roi.rs`, `chat_new_badge`, `RequestWindow`, tombol `scroll_up`/`scroll_down`, proteksi grey-button, CLI `test-donate`, Vision Tester per-card status + tombol tes donate, header pill terpadu.
- **Scenery Calibration & Audit** (`a086aeb`, `d2dc326`): `resolve_stone_ref_1080`, `audit_scenery_templates`, `check_scenery_calibration`, `MS` terkalibrasi (7/58 `calibrated_1080 = true`), CLI `list-sceneries` & `findstone --all`.
- **ProblemKind Crop Classifier, Halt-Attack & Multi-Attack Cycle** (`17534a3`, `6d569ad`):
  - `ProblemKind` (`Update` stop bot tanpa klik Play Store, `AnotherDevice` cooldown 5m lalu `problem_ok`, lainnya tap `problem_ok`, `Unknown` dump crop ke `Logs/problem_crops/`).
  - `HaltAttackWhen` / `HaltAttackAction` (`SkipAttack`, `ExcludeFromSwitch`, `StopBot`) + `skip_collect_when_full` via `main_storage_full` (`has_dark` guard) & Vision Tester `Test Main Storage`.
  - `attacks_per_cycle` (`1..=10`) dalam alur terstruktur: `FirstCheck` -> Chat (`has_badge` prioritas `donate -> request`, normal `request -> donate`) -> `attack_loop` -> `collect` & post-attack hooks (`daily_bonus`, `achievements`, `clan_capital_gold`) -> unified `check_autoupgrade` -> `builderbase_routine` -> `switch_or_halt_at_end`.

### Next (updated 2026-12-11)
- Uji live lengkap `Request & Donate`, `Halt Attack (Storage Full)`, `attacks_per_cycle`, dan `ProblemKind` (`another_device.png`).
- Kalibrasi & uji live `ReturnHome` loot (`gain_gold`, `gain_elixir`, `gain_dark`, `win_bonus_*`).
- Kalibrasi scenery tersisa (51/58) dan bereskan hint lama (`stoneTD-89-203`, `treeSM-62-123`).
- Lengkapi aset attack (`coc-troopcount` `0,3,5,7,9`, `StoneS`, `smartfarm/`, `spells/`) & audit CSV attack.
- Wire interval di `Bot::new` dari `BotConfig`, lengkapi hook post-attack/BB, dan bereskan warning missing `auto_upgrade` templates.

---

### 2026-12-12 — SmartFarm/TH Centralization, BlueStacks, Exact RegionCache & Village Housekeeping

- **SmartFarm & Spells** (`2a0edc4`, `55acaf7`, `6307e94`, `6319f36`, `e921309`): quadrant scoring, tactical Hero/Siege waves, `HeroAbilityDelays`, enemy TH12+/Eagle/Monolith/Inferno Freeze, Poison, 46–49% emergency Zap, `amount_after_x_crop` 26→35, enemy DE icon & digit despeckle/splitting.
- **TH Centralization, `RegionCache` 1x1 & Emulator/GUI** (`31ce4b6`, `4d816a6`, `7669523`, `6ae6b0f`, `7df0775`, `1a1873f`): centralized `assets/templates/townhall/` (TH4..6, 8..18), `account_th_levels` persistence + GUI TH row, `find_all_region_cached` exact 1x1 scan, BlueStacks 5 support, tray/responsive sidebar, `DEFAULT_IGNORED_UPGRADES`, `th_warning.png`, `Test Donate (Full Loop)`.
- **Village Housekeeping**: removed 5 legacy `upgrade_*` stubs in `village/mod.rs` (consolidated on `auto_upgrade`), added `VillageTasksConfig` (`BotConfig::village`) and wired `cycle_interval`, `collect_interval`, and `upgrade_interval` in `Bot::new`.

---

*Plan finalized on 2026-12-03 with user decisions incorporated. Status updated 2026-12-12.*
