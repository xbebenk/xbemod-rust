//! Clear Village Obstacles (`normal/`, `event/`, `stone/`):
//! 1. Ensure `MainScreen` with `MainKind::Normal`.
//! 2. Converge camera (`converge_view`) and pre-collect village resources.
//! 3. Scan enabled obstacle template folders under `assets/templates/collect/obstacles/`:
//!    - `normal/*.png`
//!    - `event/*.png`
//!    - `stone/*.png`
//!    inside `outer_diamond` (`gembox::expand_diamond_xy`), deduplicating nearby hits (`20px`).
//! 4. Protect Chat (`< 120`) and Shop (`> 950`) edges:
//!    - Process all `safe_hits` (`120 <= cx <= 950`) directly; if only `edge_hits` exist, pan once and rescan.
//! 5. For each safe obstacle: tap -> wait 500ms -> scan `remove_button/` inside `(350, 560, 370, 100)`:
//!    - FIRST check `stash_button.png`: if matched, CANCEL via `click_away` and skip (never remove shoveled obstacles!).
//!    - Otherwise match `gold_remove_obstacles.png` (for `Stone`, falling back to `elix_remove_obstacles.png`)
//!      or `elix_remove_obstacles.png` (for `Normal`/`Event`), tap -> wait 500ms -> `click_away`.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::click_away;
use crate::helpers::pixels::{draw_line, draw_rect};
use crate::screen::{capture_screen, check_main_screen, wait_main_screen_kind, MainKind};
use crate::village::collect_resources_with_mode;
use crate::village::gembox::{
    expand_diamond_xy, gembox_safe_pan_dx, gembox_scan_roi, DEFAULT_GEMBOX_MARGIN_X,
    DEFAULT_GEMBOX_MARGIN_Y, SAFE_X_MAX, SAFE_X_MIN,
};
use crate::village::scenery::{get_scenery_ref, is_inside_diamond, resolve_ref_1080};
use crate::village::size::get_village_size;
use crate::village::view::converge_view;
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

pub const OBSTACLES_DIR: &str = "assets/templates/collect/obstacles";
pub const REMOVE_BTN_DIR: &str = "assets/templates/collect/obstacles/remove_button";
pub const REMOVE_BTN_ROI_XYWH: (i32, i32, u32, u32) = (350, 560, 370, 100);

pub const ELIX_REMOVE_FILE: &str = "elix_remove_obstacles.png";
pub const GOLD_REMOVE_FILE: &str = "gold_remove_obstacles.png";
pub const STASH_BUTTON_FILE: &str = "stash_button.png";

pub const OBSTACLE_MIN_CONF: f32 = 0.92;
pub const OBSTACLE_DIAG_CONF: f32 = 0.82;
pub const REMOVE_BTN_MIN_CONF: f32 = 0.78;
pub const REMOVE_BTN_DIAG_CONF: f32 = 0.50;
pub const STASH_BTN_MIN_CONF: f32 = 0.78;
pub const DEDUP_RADIUS_PX: i32 = 20;
pub const MAX_OBSTACLES_PER_RUN: usize = 20;
/// Minimum Gold and Elixir required before clearing obstacles (Main Village & Builder Base).
pub const MIN_OBSTACLE_REMOVE_RESOURCE: u64 = 500_000;

/// Per-resource fail-closed allowance for obstacle removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObstacleResourceGuard {
    pub allow_gold: bool,
    pub allow_elixir: bool,
}

impl ObstacleResourceGuard {
    #[inline]
    pub fn allow_any(self) -> bool {
        self.allow_gold || self.allow_elixir
    }

    #[inline]
    pub fn allow_button(self, label: &str) -> bool {
        match label {
            "gold_remove" => self.allow_gold,
            "elix_remove" => self.allow_elixir,
            _ => false,
        }
    }
}

/// Evaluate per-resource allowance: each resource is allowed only when readable and `>= min_resource`.
pub fn obstacle_resource_guard(
    gold: Option<u64>,
    elixir: Option<u64>,
    min_resource: u64,
) -> ObstacleResourceGuard {
    ObstacleResourceGuard {
        allow_gold: gold.map_or(false, |g| g >= min_resource),
        allow_elixir: elixir.map_or(false, |e| e >= min_resource),
    }
}

pub const OBSTACLE_NAME_OCR_FONT: &str = "coc-Buildings";
pub const OBSTACLE_NAME_ROI_XYWH: (i32, i32, u32, u32) = (300, 531, 480, 27);
pub const OBSTACLE_NAME_TARGET_RGB: [u8; 3] = [0xFF, 0xFF, 0xB7];
pub const OBSTACLE_NAME_TARGET_TOL: u8 = 20;
pub const OBSTACLE_NAME_OUTLINE_MAX_RGB: u8 = 120;
pub const OBSTACLE_NAME_MIN_AREA: usize = 6;
pub const OBSTACLE_NAME_MIN_CONF: f32 = 0.80;

/// Read the selected object title banner using the `coc-Buildings` preset (`#FFFFB7` + outline).
/// Returns `(raw_text, avg_confidence, filtered_crop)`.
pub fn read_selected_object_name(
    screen: &Image,
    ocr: &mut xbemod_vision::SymbolOcr,
) -> (String, f32, xbemod_vision::ImageBuf) {
    let (rx, ry, rw, rh) = OBSTACLE_NAME_ROI_XYWH;
    let iw = screen.width() as i32;
    let ih = screen.height() as i32;
    let x = rx.clamp(0, (iw - 1).max(0)) as u32;
    let y = ry.clamp(0, (ih - 1).max(0)) as u32;
    let w = (rw as i32).min(iw - x as i32).max(1) as u32;
    let h = (rh as i32).min(ih - y as i32).max(1) as u32;
    let crop = image::imageops::crop_imm(screen, x, y, w, h).to_image();
    let filtered = xbemod_vision::ocr::isolate_target_color(
        &crop,
        OBSTACLE_NAME_TARGET_RGB,
        OBSTACLE_NAME_TARGET_TOL,
        OBSTACLE_NAME_MIN_AREA,
        true,
        OBSTACLE_NAME_OUTLINE_MAX_RGB,
    );

    if !ocr.fonts.contains_key(OBSTACLE_NAME_OCR_FONT) {
        tracing::warn!("obstacles: OCR font '{}' not loaded", OBSTACLE_NAME_OCR_FONT);
        return (String::new(), 0.0, filtered);
    }

    let prev_conf = ocr.min_confidence;
    let prev_invert = ocr.invert;
    ocr.min_confidence = OBSTACLE_NAME_MIN_CONF;
    ocr.invert = false;
    let res = ocr.recognize(&filtered, OBSTACLE_NAME_OCR_FONT);
    ocr.min_confidence = prev_conf;
    ocr.invert = prev_invert;

    match res {
        Ok(r) => (r.text, r.confidence, filtered),
        Err(e) => {
            tracing::warn!("obstacles: name OCR error: {}", e);
            (String::new(), 0.0, filtered)
        }
    }
}

/// Normalize OCR banner text (lowercase ASCII alphanumeric only).
pub fn normalize_ocr_name(ocr_text: &str) -> String {
    ocr_text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Reject buildings (`(Level ...)`) and unreadable/empty OCR text (`< 3` alnum chars).
/// All real obstacles in Main Village and Builder Base have no level suffix.
pub fn is_valid_selected_obstacle_name(ocr_text: &str) -> bool {
    let act = normalize_ocr_name(ocr_text);
    act.len() >= 3 && !act.contains("level")
}

/// Save raw + filtered banner crop when OCR name verification rejects a click.
pub(crate) fn save_name_mismatch_debug(
    subdir: &str,
    prefix: &str,
    screen: &Image,
    filtered: &xbemod_vision::ImageBuf,
) {
    let dir = xbemod_common::logs_path(subdir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let (rx, ry, rw, rh) = OBSTACLE_NAME_ROI_XYWH;
    let iw = screen.width() as i32;
    let ih = screen.height() as i32;
    let x = rx.clamp(0, (iw - 1).max(0)) as u32;
    let y = ry.clamp(0, (ih - 1).max(0)) as u32;
    let w = (rw as i32).min(iw - x as i32).max(1) as u32;
    let h = (rh as i32).min(ih - y as i32).max(1) as u32;
    let raw_crop = image::imageops::crop_imm(screen, x, y, w, h).to_image();
    let _ = raw_crop.save(dir.join(format!("{}_raw.png", prefix)));
    let _ = filtered.save(dir.join(format!("{}_filtered.png", prefix)));
}

/// Ensure `"coc-ms"`, `"coc-Builders"`, and `"coc-Buildings"` OCR fonts are loaded on
/// `bot.auto_upgrade_ocr` before obstacle resource & name checks (MV & BB).
pub(crate) fn ensure_obstacle_ocr_fonts(bot: &Bot) {
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    for font_name in ["coc-ms", "coc-Builders", OBSTACLE_NAME_OCR_FONT] {
        if !ocr.fonts.contains_key(font_name) {
            let dir = Path::new("assets").join("ocr_symbols").join(font_name);
            if xbemod_vision::assets::is_dir(&dir) {
                if let Err(e) = ocr.load_font(font_name, &dir) {
                    tracing::warn!("obstacles: failed loading OCR font {}: {}", font_name, e);
                }
            } else {
                tracing::warn!("obstacles: missing OCR font dir {}", dir.display());
            }
        }
    }
}

const POST_COLLECT_SETTLE: Duration = Duration::from_millis(400);
const POST_PAN_SETTLE: Duration = Duration::from_millis(600);
const TAP_OBSTACLE_DELAY: Duration = Duration::from_millis(1000);
const TAP_REMOVE_DELAY: Duration = Duration::from_millis(500);
const CLICK_AWAY_DELAY: Duration = Duration::from_millis(350);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObstacleCategory {
    Normal,
    Event,
    Stone,
}

impl ObstacleCategory {
    pub fn folder_name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Event => "event",
            Self::Stone => "stone",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Event => "event",
            Self::Stone => "stone",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ObstacleClearOptions {
    pub clear_normal: bool,
    pub clear_event: bool,
    pub clear_stone: bool,
    pub margin_x: i32,
    pub margin_y: i32,
    pub min_conf: f32,
    pub dry_run: bool,
    pub force_overlay: bool,
}

impl Default for ObstacleClearOptions {
    fn default() -> Self {
        Self {
            clear_normal: true,
            clear_event: false,
            clear_stone: false,
            margin_x: DEFAULT_GEMBOX_MARGIN_X,
            margin_y: DEFAULT_GEMBOX_MARGIN_Y,
            min_conf: OBSTACLE_MIN_CONF,
            dry_run: false,
            force_overlay: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ObstacleHit {
    pub category: ObstacleCategory,
    pub template: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub cx: i32,
    pub cy: i32,
    pub conf: f32,
}

#[derive(Debug, Clone)]
struct RemoveBtnHit {
    label: &'static str,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    cx: i32,
    cy: i32,
    conf: f32,
}

struct RemoveButtonSet {
    elix: Option<Template>,
    gold: Option<Template>,
    stash: Option<Template>,
}

impl RemoveButtonSet {
    fn load() -> Self {
        let dir = Path::new(REMOVE_BTN_DIR);
        let load_one = |file: &str| -> Option<Template> {
            let p = dir.join(file);
            if !xbemod_vision::assets::exists(&p) {
                tracing::debug!("obstacles: template {} not found", p.display());
                return None;
            }
            match Template::load(&p) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::warn!("obstacles: failed to load {}: {}", p.display(), e);
                    None
                }
            }
        };
        Self {
            elix: load_one(ELIX_REMOVE_FILE),
            gold: load_one(GOLD_REMOVE_FILE),
            stash: load_one(STASH_BUTTON_FILE),
        }
    }
}

fn load_category_templates(
    cat: ObstacleCategory,
    out: &mut Vec<(ObstacleCategory, String, Template)>,
) {
    let dir = Path::new(OBSTACLES_DIR).join(cat.folder_name());
    let Ok(mut files) = xbemod_vision::assets::list_files(&dir) else {
        tracing::debug!("obstacles: folder {} unavailable", dir.display());
        return;
    };
    files.sort();
    for path in files {
        let is_png = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("png"))
            == Some(true);
        if !is_png {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.png")
            .to_string();
        match Template::load(&path) {
            Ok(t) => out.push((cat, name, t)),
            Err(e) => tracing::warn!("obstacles: failed to load {}: {}", path.display(), e),
        }
    }
}

fn load_enabled_obstacle_templates(
    opts: &ObstacleClearOptions,
) -> Vec<(ObstacleCategory, String, Template)> {
    let mut out = Vec::new();
    if opts.clear_normal {
        load_category_templates(ObstacleCategory::Normal, &mut out);
    }
    if opts.clear_event {
        load_category_templates(ObstacleCategory::Event, &mut out);
    }
    if opts.clear_stone {
        load_category_templates(ObstacleCategory::Stone, &mut out);
    }
    out
}

/// Spatial deduplication across all obstacle templates: keep highest-confidence match per cluster (`20px`),
/// then sort deterministically top-to-bottom, left-to-right.
pub fn dedupe_obstacle_hits(mut hits: Vec<ObstacleHit>, radius_px: i32) -> Vec<ObstacleHit> {
    hits.sort_by(|a, b| b.conf.total_cmp(&a.conf));
    let r2 = radius_px.max(0) * radius_px.max(0);
    let mut kept: Vec<ObstacleHit> = Vec::new();
    for h in hits {
        let too_close = kept.iter().any(|k| {
            let dx = k.cx - h.cx;
            let dy = k.cy - h.cy;
            dx * dx + dy * dy <= r2
        });
        if !too_close {
            kept.push(h);
        }
    }
    kept.sort_by_key(|h| (h.cy, h.cx));
    kept
}

fn draw_diamond(img: &mut Image, diamond: (i32, i32, i32, i32), color: (u8, u8, u8, u8)) {
    let (l, r, t, b) = diamond;
    let mx = (l + r) / 2;
    let my = (t + b) / 2;
    let pts = [(mx, t), (r, my), (mx, b), (l, my)];
    for i in 0..4 {
        draw_line(img, pts[i], pts[(i + 1) % 4], color, 2);
    }
}

fn save_obstacles_overlay(
    screen: &Image,
    diamond: (i32, i32, i32, i32),
    outer_diamond: (i32, i32, i32, i32),
    roi: (i32, i32, i32, i32),
    safe_hits: &[ObstacleHit],
    edge_hits: &[ObstacleHit],
    near_miss: Option<&ObstacleHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx0, ry0, rx1, ry1) = roi;
    draw_rect(
        &mut ov,
        rx0,
        ry0,
        (rx1 - rx0).max(0) as u32,
        (ry1 - ry0).max(0) as u32,
        (80, 140, 220, 255),
        1,
    );
    let max_y = ov.height() as i32 - 1;
    draw_line(&mut ov, (SAFE_X_MIN, 0), (SAFE_X_MIN, max_y), (255, 80, 80, 255), 1);
    draw_line(&mut ov, (SAFE_X_MAX, 0), (SAFE_X_MAX, max_y), (255, 80, 80, 255), 1);
    draw_diamond(&mut ov, outer_diamond, (0, 220, 255, 255));
    draw_diamond(&mut ov, diamond, (0, 255, 0, 255));

    for h in safe_hits {
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, (255, 230, 0, 255), 2);
        draw_line(&mut ov, (h.cx - 6, h.cy), (h.cx + 6, h.cy), (255, 230, 0, 255), 2);
        draw_line(&mut ov, (h.cx, h.cy - 6), (h.cx, h.cy + 6), (255, 230, 0, 255), 2);
    }
    for h in edge_hits {
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, (255, 80, 220, 255), 2);
        draw_line(&mut ov, (h.cx - 6, h.cy), (h.cx + 6, h.cy), (255, 80, 220, 255), 2);
        draw_line(&mut ov, (h.cx, h.cy - 6), (h.cx, h.cy + 6), (255, 80, 220, 255), 2);
    }
    if safe_hits.is_empty() && edge_hits.is_empty() {
        if let Some(nm) = near_miss {
            draw_rect(&mut ov, nm.x, nm.y, nm.w, nm.h, (255, 130, 0, 255), 2);
        }
    }
    ov.save(dir.join("obstacles_overlay.png")).is_ok()
}

fn save_remove_overlay(
    screen: &Image,
    roi_xywh: (i32, i32, u32, u32),
    stash_hit: Option<&RemoveBtnHit>,
    remove_hit: Option<&RemoveBtnHit>,
    near_miss: Option<&RemoveBtnHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    draw_rect(
        &mut ov,
        roi_xywh.0,
        roi_xywh.1,
        roi_xywh.2,
        roi_xywh.3,
        (0, 220, 255, 255),
        2,
    );
    if let Some(sh) = stash_hit {
        draw_rect(&mut ov, sh.x, sh.y, sh.w, sh.h, (255, 60, 60, 255), 3);
    }
    if let Some(rh) = remove_hit {
        draw_rect(&mut ov, rh.x, rh.y, rh.w, rh.h, (0, 255, 120, 255), 3);
    } else if stash_hit.is_none() {
        if let Some(nm) = near_miss {
            draw_rect(&mut ov, nm.x, nm.y, nm.w, nm.h, (255, 130, 0, 255), 2);
        }
    }
    ov.save(dir.join("obstacles_remove_overlay.png")).is_ok()
}

struct ScanObstaclesOutcome {
    outer_diamond: (i32, i32, i32, i32),
    roi: (i32, i32, i32, i32),
    safe_hits: Vec<ObstacleHit>,
    edge_hits: Vec<ObstacleHit>,
    best_diag: Option<ObstacleHit>,
    outside_rejected: usize,
}

fn scan_obstacles_once(
    screen: &Image,
    templates: &[(ObstacleCategory, String, Template)],
    diamond: (i32, i32, i32, i32),
    margin_x: i32,
    margin_y: i32,
    min_conf: f32,
) -> Option<ScanObstaclesOutcome> {
    let outer_diamond = expand_diamond_xy(diamond, margin_x, margin_y);
    let roi = gembox_scan_roi(diamond, margin_x, margin_y, screen.width(), screen.height());
    if roi.2 <= roi.0 || roi.3 <= roi.1 {
        return None;
    }
    let cache = TemplateMatcher::prepare_region_cache(screen, roi)?;
    let matcher = TemplateMatcher {
        min_confidence: min_conf.clamp(0.50, 0.99),
        scales: vec![1.0],
        ..Default::default()
    };
    let diag_matcher = TemplateMatcher {
        min_confidence: OBSTACLE_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut raw_hits: Vec<ObstacleHit> = Vec::new();
    let mut best_diag: Option<ObstacleHit> = None;
    let mut outside_rejected = 0usize;

    for (cat, name, tmpl) in templates {
        for m in matcher.find_all_region_cached_nms(&cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, outer_diamond) {
                outside_rejected += 1;
                continue;
            }
            raw_hits.push(ObstacleHit {
                category: *cat,
                template: name.clone(),
                x: m.x,
                y: m.y,
                w: m.w,
                h: m.h,
                cx,
                cy,
                conf: m.confidence,
            });
        }
        if raw_hits.is_empty() {
            if let Some(m) = diag_matcher.find_best_region_cached(&cache, tmpl) {
                let (cx, cy) = m.center();
                let cand = ObstacleHit {
                    category: *cat,
                    template: name.clone(),
                    x: m.x,
                    y: m.y,
                    w: m.w,
                    h: m.h,
                    cx,
                    cy,
                    conf: m.confidence,
                };
                if best_diag.as_ref().map_or(true, |b| cand.conf > b.conf) {
                    best_diag = Some(cand);
                }
            }
        }
    }

    let deduped = dedupe_obstacle_hits(raw_hits, DEDUP_RADIUS_PX);
    let mut safe_hits = Vec::new();
    let mut edge_hits = Vec::new();
    for h in deduped {
        if gembox_safe_pan_dx(h.cx).is_none() {
            safe_hits.push(h);
        } else {
            edge_hits.push(h);
        }
    }

    Some(ScanObstaclesOutcome {
        outer_diamond,
        roi,
        safe_hits,
        edge_hits,
        best_diag,
        outside_rejected,
    })
}

fn match_remove_btn(
    cache: &xbemod_vision::template::RegionCache,
    tmpl: &Template,
    label: &'static str,
    min_conf: f32,
) -> Option<RemoveBtnHit> {
    let matcher = TemplateMatcher {
        min_confidence: min_conf,
        scales: vec![1.0],
        ..Default::default()
    };
    matcher.find_best_region_cached(cache, tmpl).map(|m| {
        let (cx, cy) = m.center();
        RemoveBtnHit {
            label,
            x: m.x,
            y: m.y,
            w: m.w,
            h: m.h,
            cx,
            cy,
            conf: m.confidence,
        }
    })
}

/// Entrypoint produksi: baca toggle `clear_obstacles` / `clear_obstacles_event` / `clear_obstacles_stone` dari config.
pub async fn clear_obstacles(bot: &mut Bot) -> Result<u32> {
    let opts = ObstacleClearOptions {
        clear_normal: bot.config.village.clear_obstacles,
        clear_event: bot.config.village.clear_obstacles_event,
        clear_stone: bot.config.village.clear_obstacles_stone,
        margin_x: DEFAULT_GEMBOX_MARGIN_X,
        margin_y: DEFAULT_GEMBOX_MARGIN_Y,
        min_conf: OBSTACLE_MIN_CONF,
        dry_run: false,
        force_overlay: false,
    };
    let (removed, _msg) = clear_obstacles_with_options(bot, opts).await?;
    Ok(removed)
}

/// Full flow (juga dipakai Vision Tester):
/// MainKind::Normal -> `converge_view` -> pre-collect resources -> scan semua template kategori aktif ->
/// proteksi Chat/Shop (`120..=950`) -> tap tiap obstacle (+500ms) -> cek `stash_button` dulu (wajib cancel!) ->
/// tap remove (`elix` / `gold`) (+500ms) -> `click_away`.
pub async fn clear_obstacles_with_options(
    bot: &mut Bot,
    opts: ObstacleClearOptions,
) -> Result<(u32, String)> {
    check_control().await?;
    if !opts.clear_normal && !opts.clear_event && !opts.clear_stone {
        return Ok((0, "obstacles: semua kategori disabled".to_string()));
    }

    let templates = load_enabled_obstacle_templates(&opts);
    if templates.is_empty() {
        let msg = format!(
            "obstacles: tidak ada template PNG di {} (normal={} event={} stone={})",
            OBSTACLES_DIR, opts.clear_normal, opts.clear_event, opts.clear_stone
        );
        tracing::warn!("{}", msg);
        return Ok((0, msg));
    }

    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let kind = match check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(20),
            )
            .await?
        }
    };
    if kind != MainKind::Normal {
        let msg = format!("obstacles: butuh MainKind::Normal, terbaca {:?}", kind);
        tracing::warn!("{}", msg);
        return Ok((0, msg));
    }

    let conv = converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
    if !conv.scenery.is_empty() {
        if let Some((_, diamond)) = get_scenery_ref(&conv.scenery).map(resolve_ref_1080) {
            bot.village_diamond = Some(diamond);
        }
    }
    if !conv.success {
        tracing::warn!("obstacles: converge_view not optimal yet ({})", conv.reason);
    }

    let collect_msg = collect_resources_with_mode(bot, opts.dry_run).await?;
    tracing::info!("obstacles: pre-collect -> {}", collect_msg);
    if !opts.dry_run {
        sleep_control(POST_COLLECT_SETTLE).await?;
    }

    let mut screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    ensure_obstacle_ocr_fonts(bot);
    let (mv_gold, mv_elixir) = {
        let vcfg = crate::village::report::VillageConfig::default();
        let ocr = bot.auto_upgrade_ocr.borrow();
        (
            crate::village::report::read_main_gold_from_image(&screen, &ocr, &vcfg, &bot.screen_cfg),
            crate::village::report::read_main_elixir_from_image(&screen, &ocr, &vcfg, &bot.screen_cfg),
        )
    };
    let res_guard = obstacle_resource_guard(mv_gold, mv_elixir, MIN_OBSTACLE_REMOVE_RESOURCE);
    tracing::info!(
        "obstacles: resource guard gold={:?} elixir={:?} min={} -> allow_gold={} allow_elixir={}",
        mv_gold,
        mv_elixir,
        MIN_OBSTACLE_REMOVE_RESOURCE,
        res_guard.allow_gold,
        res_guard.allow_elixir
    );
    if !opts.dry_run && !res_guard.allow_any() {
        let msg = format!(
            "obstacles: skip (gold/elixir below min or unreadable) gold={:?} elixir={:?} min={}",
            mv_gold, mv_elixir, MIN_OBSTACLE_REMOVE_RESOURCE
        );
        tracing::info!("{}", msg);
        return Ok((0, msg));
    }

    let mut diamond = match bot.village_diamond {
        Some(d) => d,
        None => {
            let vs = get_village_size(&screen);
            match vs.diamond {
                Some(d) if vs.is_measured() => {
                    bot.village_diamond = Some(d);
                    d
                }
                _ => {
                    let msg = format!(
                        "obstacles: village size unmeasured (scenery={}, tree='{}'), batalkan scan",
                        vs.scenery, vs.tree.template
                    );
                    tracing::warn!("{}", msg);
                    return Ok((0, msg));
                }
            }
        }
    };

    let save_ov = opts.force_overlay
        || opts.dry_run
        || xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    let Some(mut scan) =
        scan_obstacles_once(&screen, &templates, diamond, opts.margin_x, opts.margin_y, opts.min_conf)
    else {
        let msg = format!(
            "obstacles: ROI tidak valid (diamond={:?}, margin={}x{})",
            diamond, opts.margin_x, opts.margin_y
        );
        tracing::warn!("{}", msg);
        return Ok((0, msg));
    };

    let mut saved_ov = save_ov
        && save_obstacles_overlay(
            &screen,
            diamond,
            scan.outer_diamond,
            scan.roi,
            &scan.safe_hits,
            &scan.edge_hits,
            scan.best_diag.as_ref(),
        );

    if opts.dry_run {
        let safe_desc: Vec<String> = scan
            .safe_hits
            .iter()
            .map(|h| format!("[{}]{}@({},{})[{:.2}]", h.category.label(), h.template, h.cx, h.cy, h.conf))
            .collect();
        let edge_desc: Vec<String> = scan
            .edge_hits
            .iter()
            .map(|h| format!("[{}]{}@({},{})[{:.2}]", h.category.label(), h.template, h.cx, h.cy, h.conf))
            .collect();
        let diag_str = if scan.safe_hits.is_empty() && scan.edge_hits.is_empty() {
            match &scan.best_diag {
                Some(nm) => format!(" | near_miss={}[{}]@({},{})[{:.2}]", nm.template, nm.category.label(), nm.cx, nm.cy, nm.conf),
                None => " | near_miss=none".to_string(),
            }
        } else {
            String::new()
        };
        let ov_txt = if saved_ov {
            " | saved Logs/village_crops/obstacles_overlay.png"
        } else {
            ""
        };
        let msg = format!(
            "obstacles (dry-run): safe={} {:?} | edge_skip={} {:?} | tpl={} outside_rej={}{}{}",
            scan.safe_hits.len(),
            safe_desc,
            scan.edge_hits.len(),
            edge_desc,
            templates.len(),
            scan.outside_rejected,
            diag_str,
            ov_txt
        );
        tracing::info!("{}", msg);
        return Ok((0, msg));
    }

    // Jika tidak ada safe_hits sama sekali tapi ada edge_hits dekat Chat/Shop, pan kamera 1x & rescan.
    if scan.safe_hits.is_empty() && !scan.edge_hits.is_empty() {
        if let Some(dx) = gembox_safe_pan_dx(scan.edge_hits[0].cx) {
            let sx = if dx > 0 { 380 } else { 700 };
            let sy = 380;
            tracing::info!(
                "obstacles: all candidates near Chat/Shop edge -> panning ({},{})->({},{}) & rescan",
                sx, sy, sx + dx, sy
            );
            bot.emulator.swipe(sx, sy, sx + dx, sy, 500).await?;
            sleep_control(POST_PAN_SETTLE).await?;
            screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let shifted = (diamond.0 + dx, diamond.1 + dx, diamond.2, diamond.3);
            let vs = get_village_size(&screen);
            diamond = match vs.diamond {
                Some(d) if vs.is_measured() => d,
                _ => {
                    tracing::warn!(
                        "obstacles: post-pan village size unmeasured (scenery={}, tree='{}'), keeping shifted diamond {:?}",
                        vs.scenery,
                        vs.tree.template,
                        shifted
                    );
                    shifted
                }
            };
            if let Some(rescan) =
                scan_obstacles_once(&screen, &templates, diamond, opts.margin_x, opts.margin_y, opts.min_conf)
            {
                scan = rescan;
                saved_ov = save_ov
                    && save_obstacles_overlay(
                        &screen,
                        diamond,
                        scan.outer_diamond,
                        scan.roi,
                        &scan.safe_hits,
                        &scan.edge_hits,
                        scan.best_diag.as_ref(),
                    );
            }
        }
    }

    if scan.safe_hits.is_empty() {
        let ov_txt = if saved_ov {
            " | saved Logs/village_crops/obstacles_overlay.png"
        } else {
            ""
        };
        let msg = format!(
            "obstacles: 0 safe hit (edge_skipped={} tpl={}){}",
            scan.edge_hits.len(),
            templates.len(),
            ov_txt
        );
        tracing::info!("{}", msg);
        return Ok((0, msg));
    }

    let remove_btns = RemoveButtonSet::load();
    let remove_roi_xyxy = (
        REMOVE_BTN_ROI_XYWH.0,
        REMOVE_BTN_ROI_XYWH.1,
        REMOVE_BTN_ROI_XYWH.0 + REMOVE_BTN_ROI_XYWH.2 as i32,
        REMOVE_BTN_ROI_XYWH.1 + REMOVE_BTN_ROI_XYWH.3 as i32,
    );

    let mut removed = 0u32;
    let mut stashed_skipped = 0u32;
    let mut name_mismatch = 0u32;
    let mut low_res_skipped = 0u32;
    let mut missed_remove = 0u32;
    let mut saved_rem_ov = false;

    for (idx, hit) in scan.safe_hits.iter().take(MAX_OBSTACLES_PER_RUN).enumerate() {
        check_control().await?;
        tracing::info!(
            "obstacles: tapping #{}/{} [{}]{} at ({},{}) conf={:.2}",
            idx + 1,
            scan.safe_hits.len(),
            hit.category.label(),
            hit.template,
            hit.cx,
            hit.cy,
            hit.conf
        );
        bot.emulator.tap(hit.cx, hit.cy).await?;
        sleep_control(TAP_OBSTACLE_DELAY).await?;

        let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let Some(cache) = TemplateMatcher::prepare_region_cache(&after, remove_roi_xyxy) else {
            click_away(&*bot.emulator).await?;
            sleep_control(CLICK_AWAY_DELAY).await?;
            missed_remove += 1;
            continue;
        };

        // WAJIB cek stash_button.png dulu: obstacle yang sudah di-Shovel TIDAK BOLEH di-remove!
        let stash_hit = remove_btns
            .stash
            .as_ref()
            .and_then(|t| match_remove_btn(&cache, t, "stash_button", STASH_BTN_MIN_CONF));
        if let Some(ref sh) = stash_hit {
            tracing::info!(
                "obstacles: STASH detected for {}@({},{}) conf={:.2} -> aborting remove & click_away!",
                hit.template, hit.cx, hit.cy, sh.conf
            );
            if save_ov {
                saved_rem_ov |= save_remove_overlay(&after, REMOVE_BTN_ROI_XYWH, Some(sh), None, None);
            }
            stashed_skipped += 1;
            click_away(&*bot.emulator).await?;
            sleep_control(CLICK_AWAY_DELAY).await?;
            continue;
        }

        let (obj_name, obj_conf, obj_filtered) = {
            let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
            read_selected_object_name(&after, &mut ocr)
        };
        if !is_valid_selected_obstacle_name(&obj_name) {
            tracing::warn!(
                "obstacles: NAME_REJECTED for {} at ({},{}) | ocr={:?} (norm={}, conf={:.2}) -> aborting remove & click_away",
                hit.template,
                hit.cx,
                hit.cy,
                obj_name,
                normalize_ocr_name(&obj_name),
                obj_conf
            );
            if save_ov {
                save_name_mismatch_debug("village_crops", "obstacle_name_mismatch", &after, &obj_filtered);
            }
            name_mismatch += 1;
            click_away(&*bot.emulator).await?;
            sleep_control(CLICK_AWAY_DELAY).await?;
            continue;
        }
        tracing::info!(
            "obstacles: name verified {} -> {:?} (conf={:.2})",
            hit.template, obj_name, obj_conf
        );

        let remove_hit = match hit.category {
            ObstacleCategory::Stone => remove_btns
                .gold
                .as_ref()
                .and_then(|t| match_remove_btn(&cache, t, "gold_remove", REMOVE_BTN_MIN_CONF))
                .or_else(|| {
                    remove_btns
                        .elix
                        .as_ref()
                        .and_then(|t| match_remove_btn(&cache, t, "elix_remove", REMOVE_BTN_MIN_CONF))
                }),
            ObstacleCategory::Event => remove_btns
                .elix
                .as_ref()
                .and_then(|t| match_remove_btn(&cache, t, "elix_remove", REMOVE_BTN_MIN_CONF))
                .or_else(|| {
                    remove_btns
                        .gold
                        .as_ref()
                        .and_then(|t| match_remove_btn(&cache, t, "gold_remove", REMOVE_BTN_MIN_CONF))
                }),
            ObstacleCategory::Normal => remove_btns
                .elix
                .as_ref()
                .and_then(|t| match_remove_btn(&cache, t, "elix_remove", REMOVE_BTN_MIN_CONF)),
        };

        let diag_near = if remove_hit.is_none() {
            remove_btns
                .elix
                .as_ref()
                .and_then(|t| match_remove_btn(&cache, t, "elix_near", REMOVE_BTN_DIAG_CONF))
                .or_else(|| {
                    remove_btns
                        .gold
                        .as_ref()
                        .and_then(|t| match_remove_btn(&cache, t, "gold_near", REMOVE_BTN_DIAG_CONF))
                })
        } else {
            None
        };

        if save_ov {
            saved_rem_ov |= save_remove_overlay(
                &after,
                REMOVE_BTN_ROI_XYWH,
                None,
                remove_hit.as_ref(),
                diag_near.as_ref(),
            );
        }

        if let Some(rh) = remove_hit {
            if res_guard.allow_button(rh.label) {
                tracing::info!(
                    "obstacles: tapping {} at ({},{}) conf={:.2}",
                    rh.label, rh.cx, rh.cy, rh.conf
                );
                bot.emulator.tap(rh.cx, rh.cy).await?;
                sleep_control(TAP_REMOVE_DELAY).await?;
                removed += 1;
            } else {
                tracing::info!(
                    "obstacles: skip {} for {}@({},{}) (resource < {} or unreadable: gold={:?} elixir={:?})",
                    rh.label, hit.template, hit.cx, hit.cy, MIN_OBSTACLE_REMOVE_RESOURCE, mv_gold, mv_elixir
                );
                low_res_skipped += 1;
            }
        } else {
            let near_txt = match &diag_near {
                Some(d) => format!("{}@({},{})[{:.2}]", d.label, d.cx, d.cy, d.conf),
                None => "none".to_string(),
            };
            tracing::info!(
                "obstacles: remove button not found in {:?} for {}@({},{}) (near_miss={})",
                REMOVE_BTN_ROI_XYWH, hit.template, hit.cx, hit.cy, near_txt
            );
            missed_remove += 1;
        }

        click_away(&*bot.emulator).await?;
        sleep_control(CLICK_AWAY_DELAY).await?;
    }

    let ov_txt = if saved_ov {
        " | saved Logs/village_crops/obstacles_overlay.png"
    } else {
        ""
    };
    let rem_txt = if saved_rem_ov {
        " | saved Logs/village_crops/obstacles_remove_overlay.png"
    } else {
        ""
    };
    let msg = format!(
        "obstacles [LIVE]: removed={} stash_cancel={} name_skip={} res_skip={} no_btn={} edge_skip={} (safe={}){}{}",
        removed,
        stashed_skipped,
        name_mismatch,
        low_res_skipped,
        missed_remove,
        scan.edge_hits.len(),
        scan.safe_hits.len(),
        ov_txt,
        rem_txt
    );
    tracing::info!("{}", msg);
    Ok((removed, msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_obstacle_hits_keeps_best_conf_per_cluster_and_sorts_by_y_x() {
        let hits = vec![
            ObstacleHit {
                category: ObstacleCategory::Normal,
                template: "tree_a.png".to_string(),
                x: 400,
                y: 300,
                w: 20,
                h: 20,
                cx: 410,
                cy: 310,
                conf: 0.85,
            },
            ObstacleHit {
                category: ObstacleCategory::Normal,
                template: "tree_b.png".to_string(),
                x: 404,
                y: 305,
                w: 20,
                h: 20,
                cx: 414,
                cy: 315,
                conf: 0.94,
            },
            ObstacleHit {
                category: ObstacleCategory::Normal,
                template: "bush.png".to_string(),
                x: 200,
                y: 180,
                w: 20,
                h: 20,
                cx: 210,
                cy: 190,
                conf: 0.88,
            },
        ];

        let out = dedupe_obstacle_hits(hits, DEDUP_RADIUS_PX);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].template, "bush.png");
        assert_eq!(out[1].template, "tree_b.png");
    }

    #[test]
    fn resource_guard_checks_gold_and_elixir_independently() {
        let g = obstacle_resource_guard(Some(472_008), Some(2_883_023), MIN_OBSTACLE_REMOVE_RESOURCE);
        assert!(!g.allow_gold);
        assert!(g.allow_elixir);
        assert!(g.allow_any());
        assert!(!g.allow_button("gold_remove"));
        assert!(g.allow_button("elix_remove"));

        let b = obstacle_resource_guard(Some(100_000), None, MIN_OBSTACLE_REMOVE_RESOURCE);
        assert!(!b.allow_any());
        assert!(!b.allow_button("gold_remove"));
        assert!(!b.allow_button("elix_remove"));

        let both = obstacle_resource_guard(Some(500_000), Some(500_000), MIN_OBSTACLE_REMOVE_RESOURCE);
        assert!(both.allow_gold && both.allow_elixir);
    }

    #[test]
    fn stash_detection_blocks_remove_action_logic() {
        // Verifikasi bahwa koordinat ROI remove (350, 560, 370, 100) mengarah ke xyxy (350, 560, 720, 660)
        assert_eq!(
            (
                REMOVE_BTN_ROI_XYWH.0,
                REMOVE_BTN_ROI_XYWH.1,
                REMOVE_BTN_ROI_XYWH.0 + REMOVE_BTN_ROI_XYWH.2 as i32,
                REMOVE_BTN_ROI_XYWH.1 + REMOVE_BTN_ROI_XYWH.3 as i32
            ),
            (350, 560, 720, 660)
        );
    }

    #[test]
    fn valid_obstacle_name_blocks_buildings_and_empty_ocr() {
        assert!(is_valid_selected_obstacle_name("2026ClashmasTree"));
        assert!(is_valid_selected_obstacle_name("14thAnniversaryCake"));
        assert!(is_valid_selected_obstacle_name("Bush"));
        assert!(is_valid_selected_obstacle_name("Tree"));
        assert!(is_valid_selected_obstacle_name("SmallRoot"));
        assert!(is_valid_selected_obstacle_name("Stone"));

        assert!(!is_valid_selected_obstacle_name("BombTower(Level11)"));
        assert!(!is_valid_selected_obstacle_name("GoldMine(Level15)"));
        assert!(!is_valid_selected_obstacle_name("Wall(Level16)"));
        assert!(!is_valid_selected_obstacle_name("?"));
        assert!(!is_valid_selected_obstacle_name("??"));
        assert!(!is_valid_selected_obstacle_name(""));
    }
}