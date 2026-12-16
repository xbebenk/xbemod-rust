//! Parser kartu request di Clan Chat (baris kapasitas `cur/max` + tile `Requested: xN`).

use crate::helpers::image_search::Rect;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use xbemod_vision::{Image, ImageBuf, Match, SymbolOcr, Template, TemplateMatcher};

pub const COC_DONATE_FONT: &str = "coc-donate";
const SPELLS_DIR: &str = "assets/templates/donate/spells";
const SIEGES_DIR: &str = "assets/templates/donate/sieges";
const REQUESTED_DIR: &str = "assets/templates/donate/requested";

pub const KNOWN_DONATE_TROOPS: &[&str] = &[
    "ApprenticeWarden", "Archer", "BabyDragon", "Balloon", "Barbarian", "Bowler", "Dragon",
    "DragonRider", "Druid", "ElectroDragon", "ElectroTitan", "Furnace", "Giant", "Goblin",
    "Golem", "Headhunter", "Healer", "HogRider", "IceGolem", "IceHound", "InfernoDragon",
    "LavaHound", "MeteorGolem", "Miner", "Minion", "Pekka", "RocketBalloon", "RootRider",
    "SneakyGoblin", "SuperArcher", "SuperBarbarian", "SuperBowler", "SuperDragon", "SuperGiant",
    "SuperHogRider", "SuperMiner", "SuperMinion", "SuperValkyrie", "SuperWallBreaker",
    "SuperWitch", "SuperWizard", "SuperYeti", "Thrower", "Valkyrie", "WallBreaker", "Witch",
    "Wizard", "Yeti",
];

pub const KNOWN_DONATE_SPELLS: &[&str] = &[
    "AngrySpell", "BatSpell", "CloneSpell", "EarthquakeSpell", "FreezeSpell", "HasteSpell",
    "HealSpell", "IceBlockSpell", "InvisibilitySpell", "JumpSpell", "LightningSpell",
    "OverGrowthSpell", "PoisonSpell", "RageSpell", "RecallSpell", "ReviveSpell", "SkeletonSpell",
    "TotemSpell",
];

pub const KNOWN_DONATE_SIEGES: &[&str] = &[
    "BattleBlimp", "BattleDrill", "FlameFlinger", "LogLauncher", "SiegeBarracks",
    "StoneSlammer", "TroopLauncher", "WallWrecker",
];

pub const KNOWN_EVENT_TROOPS: &[&str] = &[
    "Duke", "IceWizard", "RuinWitch", "SQBarch", "SQGiwiz", "SQMini", "SQWall",
];

const SIEGE_NAMES: &[&str] = KNOWN_DONATE_SIEGES;

/// Strip trailing `+` and `_<digits>` variant suffixes (e.g. `Balloon_2` -> `Balloon`).
pub fn strip_donate_variant_suffix(stem: &str) -> &str {
    let base = stem.trim_end_matches('+');
    if let Some((head, tail)) = base.rsplit_once('_') {
        if !head.is_empty() && !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            return head;
        }
    }
    base
}

/// Normalize shortnames (`Arch`, `LSpell`, `Ball_2`) and long names (`Archer`, `LightningSpell`)
/// into a single canonical stem so `requested/` and `troops/spells/sieges/` always match.
pub fn canonical_donate_stem(stem: &str) -> &str {
    let base = strip_donate_variant_suffix(stem);
    match base.to_ascii_lowercase().as_str() {
        "appward" | "apprenticewarden" => "ApprenticeWarden",
        "arch" | "archer" => "Archer",
        "babyd" | "babydragon" => "BabyDragon",
        "ball" | "balloon" => "Balloon",
        "barb" | "barbarian" => "Barbarian",
        "bowl" | "bowler" => "Bowler",
        "drag" | "dragon" => "Dragon",
        "druid" => "Druid",
        "edrag" | "electrodragon" => "ElectroDragon",
        "etitan" | "electrotitan" => "ElectroTitan",
        "furn" | "furnace" => "Furnace",
        "giant" => "Giant",
        "gobl" | "goblin" => "Goblin",
        "gole" | "golem" => "Golem",
        "heal" | "healer" => "Healer",
        "hogs" | "hogrider" => "HogRider",
        "hunt" | "headhunter" => "Headhunter",
        "iceg" | "icegolem" => "IceGolem",
        "lava" | "lavahound" => "LavaHound",
        "meteorgolem" => "MeteorGolem",
        "mine" | "miner" => "Miner",
        "mini" | "minion" => "Minion",
        "pekk" | "pekka" => "Pekka",
        "rball" | "rocketballoon" => "RocketBalloon",
        "rdrag" | "dragr" | "dragonrider" => "DragonRider",
        "rootr" | "rootrider" => "RootRider",
        "sarch" | "superarcher" => "SuperArcher",
        "sbabyd" | "infernodragon" => "InfernoDragon",
        "sbarb" | "superbarbarian" => "SuperBarbarian",
        "sbowl" | "superbowler" => "SuperBowler",
        "sdrag" | "superdragon" => "SuperDragon",
        "sgiant" | "supergiant" => "SuperGiant",
        "sgobl" | "sneakygoblin" => "SneakyGoblin",
        "shogs" | "superhogrider" => "SuperHogRider",
        "slava" | "icehound" => "IceHound",
        "smine" | "superminer" => "SuperMiner",
        "smini" | "superminion" => "SuperMinion",
        "svalk" | "supervalkyrie" => "SuperValkyrie",
        "swall" | "superwallbreaker" => "SuperWallBreaker",
        "switc" | "superwitch" => "SuperWitch",
        "swiza" | "superwizard" => "SuperWizard",
        "superyeti" => "SuperYeti",
        "thrower" => "Thrower",
        "valk" | "valkyrie" => "Valkyrie",
        "wall" | "wallbreaker" => "WallBreaker",
        "witc" | "witch" => "Witch",
        "wiza" | "wizard" => "Wizard",
        "yeti" => "Yeti",
        "angryspell" => "AngrySpell",
        "bspell" | "batspell" => "BatSpell",
        "cspell" | "clonespell" => "CloneSpell",
        "eqspell" | "espell" | "earthquakespell" => "EarthquakeSpell",
        "fspell" | "freezespell" => "FreezeSpell",
        "haspell" | "hastespell" => "HasteSpell",
        "hspell" | "healspell" => "HealSpell",
        "iceblockspell" => "IceBlockSpell",
        "ispell" | "invisibilityspell" => "InvisibilitySpell",
        "jspell" | "jumpspell" => "JumpSpell",
        "lspell" | "lightningspell" => "LightningSpell",
        "ospell" | "overgrowthspell" => "OverGrowthSpell",
        "pspell" | "poisonspell" => "PoisonSpell",
        "revspell" | "revivespell" => "ReviveSpell",
        "rspell" | "ragespell" => "RageSpell",
        "recallspell" => "RecallSpell",
        "skspell" | "skeletonspell" => "SkeletonSpell",
        "totspell" | "totemspell" => "TotemSpell",
        "battleb" | "battleblimp" => "BattleBlimp",
        "battled" | "battledrill" => "BattleDrill",
        "flamef" | "flameflinger" => "FlameFlinger",
        "logl" | "loglauncher" => "LogLauncher",
        "siegeb" | "siegebarracks" => "SiegeBarracks",
        "stones" | "stoneslammer" => "StoneSlammer",
        "troopl" | "trooplauncher" => "TroopLauncher",
        "wallw" | "wallwrecker" => "WallWrecker",
        _ => base,
    }
}

pub fn is_siege_stem(stem: &str) -> bool {
    let canon = canonical_donate_stem(stem);
    SIEGE_NAMES.iter().any(|s| s.eq_ignore_ascii_case(canon))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityProgress {
    pub current: u32,
    pub max: u32,
}

impl CapacityProgress {
    pub fn is_full(self) -> bool {
        self.max > 0 && self.current >= self.max
    }

    pub fn remaining(self) -> u32 {
        self.max.saturating_sub(self.current)
    }
}

#[derive(Debug, Clone)]
pub struct RequestedUnit {
    pub name: String,
    pub category: &'static str,
    pub count: Option<u32>,
    pub raw_qty_ocr: String,
    pub tile_rect: Rect,
    pub qty_rect: Rect,
    pub match_confidence: f32,
    pub match_scale: f32,
}

#[derive(Debug, Clone, Default)]
pub struct DonateCardInfo {
    pub btn_rect: Rect,
    pub cap_band: Rect,
    pub cap_clusters: Vec<(Rect, Option<CapacityProgress>, String)>,
    pub troops: Option<CapacityProgress>,
    pub spells: Option<CapacityProgress>,
    pub siege: Option<CapacityProgress>,
    pub req_band: Rect,
    pub requested: Vec<RequestedUnit>,
    /// `true` jika tombol Donate terlalu dekat atas chat (`btn_cy < 175`) sehingga tile `Requested:` berisiko terpotong.
    pub clipped_top: bool,
}

/// Rencana aksi di dalam `DonateWindow` hasil pembacaan kartu chat.
#[derive(Debug, Clone)]
pub struct DonatePlan {
    pub need_troops: bool,
    pub need_spells: bool,
    pub need_siege: bool,
    pub troop_max_clicks: usize,
    pub spell_max_clicks: usize,
    pub siege_max_clicks: usize,
    pub total_clicks: usize,
    /// `true` jika kartu punya bar `Requested:` dan semua tile-nya teridentifikasi (tidak ada "?").
    pub has_requested_cards: bool,
    pub all_requested_known: bool,
    /// Sisa klik yang diminta per nama template (lowercase -> remaining clicks).
    pub requested_remaining: HashMap<String, Option<u32>>,
    /// Unit yang sudah terlihat di halaman `DonateWindow` saat ini/sebelumnya.
    pub seen_requested: HashSet<String>,
    /// Kategori unit yang diminta (lowercase -> "troop" | "spell" | "siege").
    requested_categories: HashMap<String, &'static str>,
}

impl DonatePlan {
    pub fn from_card(info: Option<&DonateCardInfo>) -> Self {
        let mut plan = Self {
            need_troops: true,
            need_spells: true,
            need_siege: true,
            troop_max_clicks: 30,
            spell_max_clicks: 5,
            siege_max_clicks: 1,
            total_clicks: 0,
            has_requested_cards: false,
            all_requested_known: false,
            requested_remaining: HashMap::new(),
            seen_requested: HashSet::new(),
            requested_categories: HashMap::new(),
        };
        let Some(card) = info else {
            return plan;
        };
        if card.clipped_top {
            plan.need_troops = false;
            plan.need_spells = false;
            plan.need_siege = false;
            plan.troop_max_clicks = 0;
            plan.spell_max_clicks = 0;
            plan.siege_max_clicks = 0;
            return plan;
        }

        if let Some(t) = card.troops {
            if t.is_full() {
                plan.need_troops = false;
                plan.troop_max_clicks = 0;
            } else {
                plan.troop_max_clicks = (t.remaining() as usize).clamp(1, 55);
            }
        }
        if let Some(sp) = card.spells {
            if sp.is_full() {
                plan.need_spells = false;
                plan.spell_max_clicks = 0;
            } else {
                plan.spell_max_clicks = (sp.remaining() as usize).clamp(1, 10);
            }
        }
        if let Some(sg) = card.siege {
            if sg.is_full() {
                plan.need_siege = false;
                plan.siege_max_clicks = 0;
            } else {
                plan.siege_max_clicks = 1;
            }
        }

        if !card.requested.is_empty() {
            plan.has_requested_cards = true;
            let mut has_unknown = false;
            let mut has_troop = false;
            let mut has_spell = false;
            let mut has_siege = false;

            for u in &card.requested {
                if u.name == "?" {
                    has_unknown = true;
                    continue;
                }
                match u.category {
                    "spell" => has_spell = true,
                    "siege" => has_siege = true,
                    _ => has_troop = true,
                }
                let key = canonical_donate_stem(&u.name).to_ascii_lowercase();
                plan.requested_categories.insert(key.clone(), u.category);
                match plan.requested_remaining.get_mut(&key) {
                    Some(Some(existing)) => {
                        if let Some(add) = u.count {
                            *existing = existing.saturating_add(add);
                        }
                    }
                    Some(None) => {}
                    None => {
                        plan.requested_remaining.insert(key, u.count);
                    }
                }
            }

            plan.all_requested_known = !has_unknown && !plan.requested_remaining.is_empty();
            if plan.all_requested_known {
                if !has_troop {
                    plan.need_troops = false;
                    plan.troop_max_clicks = 0;
                }
                if !has_spell {
                    plan.need_spells = false;
                    plan.spell_max_clicks = 0;
                }
                if !has_siege {
                    plan.need_siege = false;
                    plan.siege_max_clicks = 0;
                }
            }
        }

        plan
    }

    pub fn has_remaining_troop_or_siege(&self) -> bool {
        (self.need_troops && self.troop_max_clicks > 0)
            || (self.need_siege && self.siege_max_clicks > 0)
    }

    pub fn has_remaining_spell(&self) -> bool {
        self.need_spells && self.spell_max_clicks > 0
    }

    /// Apakah template `name` boleh dicoba di `DonateWindow` saat ini.
    pub fn allows_template(&self, name: &str, is_spell_cat: bool) -> bool {
        let siege = !is_spell_cat && is_siege_stem(name);
        if is_spell_cat && (!self.need_spells || self.spell_max_clicks == 0) {
            return false;
        }
        if siege && (!self.need_siege || self.siege_max_clicks == 0) {
            return false;
        }
        if !is_spell_cat && !siege && (!self.need_troops || self.troop_max_clicks == 0) {
            return false;
        }
        let canon = canonical_donate_stem(name).to_ascii_lowercase();
        match self.requested_remaining.get(&canon) {
            Some(Some(0)) => return false,
            Some(_) => return true,
            None => {
                if self.all_requested_known {
                    return false;
                }
            }
        }
        true
    }

    /// Maksimum klik untuk sekali burst pada template `name`.
    pub fn burst_budget(&self, name: &str, is_spell_cat: bool) -> usize {
        let cat_cap = if is_spell_cat {
            self.spell_max_clicks
        } else if is_siege_stem(name) {
            self.siege_max_clicks
        } else {
            self.troop_max_clicks
        };
        let canon = canonical_donate_stem(name).to_ascii_lowercase();
        if let Some(Some(n)) = self.requested_remaining.get(&canon) {
            (*n as usize).min(cat_cap)
        } else {
            cat_cap
        }
    }

    pub fn record_click(&mut self, name: &str, is_spell_cat: bool) {
        self.total_clicks += 1;
        if is_spell_cat {
            self.spell_max_clicks = self.spell_max_clicks.saturating_sub(1);
        } else if is_siege_stem(name) {
            self.siege_max_clicks = self.siege_max_clicks.saturating_sub(1);
        } else {
            self.troop_max_clicks = self.troop_max_clicks.saturating_sub(1);
        }
        let canon = canonical_donate_stem(name).to_ascii_lowercase();
        if let Some(Some(n)) = self.requested_remaining.get_mut(&canon) {
            *n = n.saturating_sub(1);
        }
    }

    pub fn mark_seen(&mut self, name: &str) {
        self.seen_requested.insert(canonical_donate_stem(name).to_ascii_lowercase());
    }

    pub fn has_unseen_troop_or_siege(&self) -> bool {
        self.requested_remaining.iter().any(|(k, v)| {
            !matches!(v, Some(0))
                && !self.seen_requested.contains(k)
                && self
                    .requested_categories
                    .get(k)
                    .map(|&c| c != "spell")
                    .unwrap_or(true)
        })
    }

    pub fn has_unseen_spell(&self) -> bool {
        self.requested_remaining.iter().any(|(k, v)| {
            !matches!(v, Some(0))
                && !self.seen_requested.contains(k)
                && self
                    .requested_categories
                    .get(k)
                    .map(|&c| c == "spell")
                    .unwrap_or(false)
        })
    }

    pub fn all_requested_done(&self) -> bool {
        self.all_requested_known
            && self
                .requested_remaining
                .values()
                .all(|v| matches!(v, Some(0)))
    }
}

pub struct CardTemplateSet {
    pub requested_templates: Vec<(String, Template)>,
    spell_stems: HashSet<String>,
    siege_stems: HashSet<String>,
}

fn list_png_stems(dir: &str) -> Vec<(String, std::path::PathBuf)> {
    let dir_path = Path::new(dir);
    if !xbemod_vision::assets::is_dir(dir_path) {
        return Vec::new();
    }
    let Ok(entries) = xbemod_vision::assets::list_files(dir_path) else {
        return Vec::new();
    };
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .into_iter()
        .filter_map(|p| {
            let is_png = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("png"))
                .unwrap_or(false);
            if !is_png {
                return None;
            }
            let stem = p.file_stem().and_then(|s| s.to_str())?.to_string();
            Some((stem, p))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

impl CardTemplateSet {
    pub fn load() -> Self {
        let mut requested_templates = Vec::new();
        for (stem, path) in list_png_stems(REQUESTED_DIR) {
            if let Ok(t) = Template::load(&path) {
                requested_templates.push((stem, t.with_scales(vec![1.0])));
            }
        }
        let spell_stems: HashSet<String> = list_png_stems(SPELLS_DIR)
            .into_iter()
            .map(|(s, _)| s.to_ascii_lowercase())
            .collect();
        let mut siege_stems: HashSet<String> = list_png_stems(SIEGES_DIR)
            .into_iter()
            .map(|(s, _)| s.to_ascii_lowercase())
            .collect();
        for &s in SIEGE_NAMES {
            siege_stems.insert(s.to_ascii_lowercase());
        }
        Self {
            requested_templates,
            spell_stems,
            siege_stems,
        }
    }

    fn category_for(&self, stem: &str) -> &'static str {
        let low = canonical_donate_stem(stem).to_ascii_lowercase();
        if self.spell_stems.contains(&low)
            || KNOWN_DONATE_SPELLS.iter().any(|s| s.eq_ignore_ascii_case(&low))
        {
            "spell"
        } else if self.siege_stems.contains(&low)
            || KNOWN_DONATE_SIEGES.iter().any(|s| s.eq_ignore_ascii_case(&low))
        {
            "siege"
        } else {
            "troop"
        }
    }
}

pub fn crop_clamped(img: &Image, rect: Rect) -> Option<(Rect, ImageBuf)> {
    let (iw, ih) = img.dimensions();
    if rect.2 == 0 || rect.3 == 0 {
        return None;
    }
    let x0 = rect.0.max(0) as u32;
    let y0 = rect.1.max(0) as u32;
    if x0 >= iw || y0 >= ih {
        return None;
    }
    let w = rect.2.min(iw - x0);
    let h = rect.3.min(ih - y0);
    if w == 0 || h == 0 {
        return None;
    }
    let cropped = image::imageops::crop_imm(img, x0, y0, w, h).to_image();
    Some(((x0 as i32, y0 as i32, w, h), cropped))
}

/// Isolate crisp neutral-white text (`r,g,b >= min_chan` and low chroma) onto pure black.
pub fn isolate_white_text(img: &ImageBuf, min_chan: u8, max_chroma: u8) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    for (x, y, p) in img.enumerate_pixels() {
        let (r, g, b) = (p[0], p[1], p[2]);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        if min_c >= min_chan && (max_c - min_c) <= max_chroma {
            out.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    out
}

fn cluster_x_tokens(bin_img: &ImageBuf, max_gap: u32, min_w: u32, min_h: u32) -> Vec<Rect> {
    let (w, h) = bin_img.dimensions();
    let mut col_active = vec![false; w as usize];
    for x in 0..w {
        for y in 0..h {
            if bin_img.get_pixel(x, y).0[0] >= 200 {
                col_active[x as usize] = true;
                break;
            }
        }
    }

    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut in_run = false;
    let mut run_start = 0u32;
    let mut last_active = 0u32;

    for x in 0..w {
        if col_active[x as usize] {
            if !in_run {
                in_run = true;
                run_start = x;
            }
            last_active = x;
        } else if in_run && (x - last_active) > max_gap {
            runs.push((run_start, last_active + 1));
            in_run = false;
        }
    }
    if in_run {
        runs.push((run_start, last_active + 1));
    }

    let mut out = Vec::new();
    for (rx0, rx1) in runs {
        let rw = rx1.saturating_sub(rx0);
        if rw < min_w {
            continue;
        }
        let mut min_y = h;
        let mut max_y = 0u32;
        let mut any = false;
        for y in 0..h {
            for x in rx0..rx1 {
                if bin_img.get_pixel(x, y).0[0] >= 200 {
                    any = true;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    break;
                }
            }
        }
        if !any {
            continue;
        }
        let rh = max_y - min_y + 1;
        if rh < min_h {
            continue;
        }
        let pad_x = 1u32;
        let pad_y = 1u32;
        let cx0 = rx0.saturating_sub(pad_x);
        let cy0 = min_y.saturating_sub(pad_y);
        let cx1 = (rx1 + pad_x).min(w);
        let cy1 = (max_y + 1 + pad_y).min(h);
        out.push((cx0 as i32, cy0 as i32, cx1 - cx0, cy1 - cy0));
    }
    out
}

pub fn parse_capacity_str(raw: &str) -> Option<CapacityProgress> {
    let pos = raw.find(['#', '/'])?;
    let left: String = raw[..pos].chars().filter(|c| c.is_ascii_digit()).collect();
    let right: String = raw[pos + 1..].chars().filter(|c| c.is_ascii_digit()).collect();
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let current: u32 = left.parse().ok()?;
    let max: u32 = right.parse().ok()?;
    if max == 0 {
        return None;
    }
    Some(CapacityProgress { current, max })
}

pub fn parse_qty_str(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let tail: String = if let Some(pos) = trimmed.find(['x', 'X']) {
        trimmed[pos + 1..].to_string()
    } else if trimmed.chars().count() >= 2 {
        // Karakter pertama selalu 'x' (jika misread jadi '?' atau '1', buang index 0).
        trimmed.chars().skip(1).collect()
    } else {
        trimmed.to_string()
    };
    let digits: String = tail.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let v: u32 = digits.parse().ok()?;
    if v == 0 { None } else { Some(v) }
}

fn mean_abs_rgb_diff(screen: &Image, x0: i32, y0: i32, tmpl: &Template) -> f32 {
    let (tw, th) = tmpl.image.dimensions();
    if tw == 0 || th == 0 || x0 < 0 || y0 < 0 {
        return f32::MAX;
    }
    let (sw, sh) = screen.dimensions();
    if (x0 as u32) + tw > sw || (y0 as u32) + th > sh {
        return f32::MAX;
    }
    let mut sum = 0u64;
    let count = (tw as u64) * (th as u64) * 3;
    for dy in 0..th {
        for dx in 0..tw {
            let sp = screen.get_pixel(x0 as u32 + dx, y0 as u32 + dy).0;
            let tp = tmpl.image.get_pixel(dx, dy).0;
            sum += (sp[0] as i32 - tp[0] as i32).unsigned_abs() as u64
                + (sp[1] as i32 - tp[1] as i32).unsigned_abs() as u64
                + (sp[2] as i32 - tp[2] as i32).unsigned_abs() as u64;
        }
    }
    sum as f32 / count as f32
}

/// Inspect a single Donate request card anchored at `btn` (`donate_btn` match).
/// If `glyph_dump_dir` is `Some`, saves white-isolated glyph crops there for building `coc-donate`.
pub fn inspect_donate_card(
    screen: &Image,
    btn: &Match,
    ocr: Option<&SymbolOcr>,
    templates: Option<&CardTemplateSet>,
    glyph_dump_dir: Option<&Path>,
    card_tag: &str,
) -> DonateCardInfo {
    let (_, btn_cy) = btn.center();
    let btn_rect: Rect = (btn.x, btn.y, btn.w, btn.h);

    // Capacity strip to the left of Donate button (x=50..284, y=btn_cy-16..btn_cy+8).
    let cap_band: Rect = (50, (btn_cy - 16).max(0), 234, 24);
    let mut cap_clusters = Vec::new();
    let mut troops = None;
    let mut spells = None;
    let mut siege = None;

    if let Some((actual_cap, cap_crop)) = crop_clamped(screen, cap_band) {
        let white_cap = isolate_white_text(&cap_crop, 215, 32);
        let local_clusters = cluster_x_tokens(&white_cap, 3, 14, 6);

        for (idx, rel) in local_clusters.into_iter().enumerate() {
            let abs_rect: Rect = (
                actual_cap.0 + rel.0,
                actual_cap.1 + rel.1,
                rel.2,
                rel.3,
            );
            let mut raw_text = String::new();
            let mut parsed = None;

            if let Some((_, tok_img)) = crop_clamped(&white_cap, rel) {
                if let Some(dir) = glyph_dump_dir {
                    let _ = xbemod_vision::ocr::extract_glyph_crops(
                        &tok_img,
                        dir,
                        &format!("{}_cap{}", card_tag, idx),
                        230,
                    );
                }
                if let Some(ocr_engine) = ocr {
                    if ocr_engine.fonts.contains_key(COC_DONATE_FONT) {
                        if let Ok(res) = ocr_engine.recognize(&tok_img, COC_DONATE_FONT) {
                            raw_text = res.text;
                            parsed = parse_capacity_str(&raw_text);
                        }
                    }
                }
            }

            match idx {
                0 => troops = parsed,
                1 => spells = parsed,
                2 => siege = parsed,
                _ => {}
            }
            cap_clusters.push((abs_rect, parsed, raw_text));
        }
    }

    // Scan per slot (43 + slot * 61) pakai find_best_cached + validasi RGB nyata (anti false-positive kotak kosong).
    // Jika btn_cy < 175, bagian atas kartu ketutup header "Online: x/x" -> tandai clipped_top agar tidak salah donate bebas.
    let clipped_top = btn_cy < 175;
    let req_y0 = btn_cy - 109;
    let req_band: Rect = (43, req_y0.max(0), 366, 64);
    let mut requested = Vec::new();

    if !clipped_top {
        if let Some(tset) = templates {
            if !tset.requested_templates.is_empty() {
                const TILE_W: i32 = 61;
                const MIN_CONF: f32 = 0.88;
                const MAX_RGB_DIFF: f32 = 28.0;

                let (sw, sh) = screen.dimensions();
                let ry0 = req_band.1.max(0);
                let ry1 = (req_band.1 + req_band.3 as i32).min(sh as i32);
                let probe = TemplateMatcher {
                    scales: vec![1.0],
                    min_confidence: 0.70,
                    ..Default::default()
                };
                let mut slot_logs = Vec::new();

                for slot_idx in 0..6usize {
                    let slot_x = req_band.0 + (slot_idx as i32) * TILE_W;
                    let sx0 = slot_x.max(0);
                    let sx1 = (slot_x + TILE_W).min(sw as i32);
                    if sx1 <= sx0 || ry1 <= ry0 {
                        continue;
                    }
                    let Some(cache) =
                        TemplateMatcher::prepare_region_cache(screen, (sx0, ry0, sx1, ry1))
                    else {
                        continue;
                    };

                    let mut best_raw: Option<(String, f32, f32)> = None;
                    let mut best_valid: Option<(String, &'static str, f32, f32)> = None;

                    for (name, tmpl) in &tset.requested_templates {
                        if let Some(m) = probe.find_best_cached(&cache, tmpl) {
                            let rgb_diff = mean_abs_rgb_diff(screen, m.x, m.y, tmpl);
                            if best_raw.as_ref().map_or(true, |b| m.confidence > b.1) {
                                best_raw = Some((name.clone(), m.confidence, rgb_diff));
                            }
                            if m.confidence >= MIN_CONF
                                && rgb_diff <= MAX_RGB_DIFF
                                && best_valid.as_ref().map_or(true, |b| m.confidence > b.2)
                            {
                                best_valid = Some((
                                    name.clone(),
                                    tset.category_for(name),
                                    m.confidence,
                                    rgb_diff,
                                ));
                            }
                        }
                    }

                    let Some((name, category, match_confidence, rgb_diff)) = best_valid else {
                        if let Some((rn, rc, rd)) = best_raw {
                            slot_logs.push(format!(
                                "s{}:SKIP({} ncc={:.2} rgb_diff={:.1})",
                                slot_idx, rn, rc, rd
                            ));
                        } else {
                            slot_logs.push(format!("s{}:EMPTY", slot_idx));
                        }
                        continue;
                    };
                    slot_logs.push(format!(
                        "s{}:{}({:.2},rgb={:.1})",
                        slot_idx, name, match_confidence, rgb_diff
                    ));

                    let tile_rect: Rect = (slot_x, req_band.1, TILE_W as u32, req_band.3);
                    let qty_rect: Rect = (
                        slot_x + 2,
                        (btn_cy - 105).max(0),
                        38,
                        20,
                    );

                    let mut raw_qty_ocr = String::new();
                    let mut count = None;
                    if let Some((_, q_crop)) = crop_clamped(screen, qty_rect) {
                        let white_q = isolate_white_text(&q_crop, 236, 15);
                        if let Some(dir) = glyph_dump_dir {
                            let _ = xbemod_vision::ocr::extract_glyph_crops(
                                &white_q,
                                dir,
                                &format!("{}_t{}_qty", card_tag, slot_idx),
                                230,
                            );
                        }
                        if let Some(ocr_engine) = ocr {
                            if ocr_engine.fonts.contains_key(COC_DONATE_FONT) {
                                if let Ok(res) = ocr_engine.recognize(&white_q, COC_DONATE_FONT) {
                                    raw_qty_ocr = res.text;
                                    count = parse_qty_str(&raw_qty_ocr);
                                }
                            }
                            if count.is_none() {
                                tracing::warn!(
                                    "donate: gagal baca angka qty untuk '{}' di slot {} (raw={:?}), fallback anggap 1",
                                    name,
                                    slot_idx,
                                    raw_qty_ocr
                                );
                                count = Some(1);
                            }
                        }
                    }

                    requested.push(RequestedUnit {
                        name,
                        category,
                        count,
                        raw_qty_ocr,
                        tile_rect,
                        qty_rect,
                        match_confidence,
                        match_scale: 1.0,
                    });
                }

                if glyph_dump_dir.is_some() {
                    tracing::info!(
                        "donate_card[{}]: {}",
                        card_tag,
                        slot_logs.join(" | ")
                    );
                }
            }
        }
    }

    DonateCardInfo {
        btn_rect,
        cap_band,
        cap_clusters,
        troops,
        spells,
        siege,
        req_band,
        requested,
        clipped_top,
    }
}

#[derive(Debug, Clone, Default)]
pub struct DonateAuditReport {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

fn resolve_donate_subdir(sub: &str) -> std::path::PathBuf {
    let local = Path::new("assets").join("templates").join("donate").join(sub);
    if xbemod_vision::assets::is_dir(&local) {
        local
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("templates")
            .join("donate")
            .join(sub)
    }
}

fn stems_in_dir(sub: &str) -> Vec<String> {
    let dir = resolve_donate_subdir(sub);
    let Ok(entries) = xbemod_vision::assets::list_files(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("png"))
                == Some(true)
        })
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string()))
        .collect();
    out.sort();
    out
}

fn in_list(list: &[&str], stem: &str) -> bool {
    let canon = canonical_donate_stem(stem);
    list.iter().any(|s| s.eq_ignore_ascii_case(canon))
}

/// Audit folder `assets/templates/donate/{troops,spells,sieges,requested,events}`
/// terhadap daftar unit resmi di kode.
pub fn audit_donate_templates() -> DonateAuditReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let troop_stems = stems_in_dir("troops");
    let spell_stems = stems_in_dir("spells");
    let siege_stems = stems_in_dir("sieges");
    let req_stems = stems_in_dir("requested");
    let event_stems = stems_in_dir("events");

    for s in &troop_stems {
        if !in_list(KNOWN_DONATE_TROOPS, s) {
            errors.push(format!("donate/troops/{}.png bukan troop donate terdaftar (cek spells/sieges/events)", s));
        }
    }
    for s in &spell_stems {
        if !in_list(KNOWN_DONATE_SPELLS, s) {
            errors.push(format!("donate/spells/{}.png bukan spell terdaftar", s));
        }
    }
    for s in &siege_stems {
        if !in_list(KNOWN_DONATE_SIEGES, s) {
            errors.push(format!("donate/sieges/{}.png bukan siege terdaftar", s));
        }
    }
    for s in &event_stems {
        if !in_list(KNOWN_EVENT_TROOPS, s) {
            errors.push(format!("donate/events/{}.png bukan event troop terdaftar", s));
        }
    }
    for s in &req_stems {
        let valid = in_list(KNOWN_DONATE_TROOPS, s)
            || in_list(KNOWN_DONATE_SPELLS, s)
            || in_list(KNOWN_DONATE_SIEGES, s)
            || in_list(KNOWN_EVENT_TROOPS, s);
        if !valid {
            errors.push(format!("donate/requested/{}.png tidak cocok dengan daftar unit mana pun", s));
        }
    }

    for &k in KNOWN_DONATE_TROOPS {
        if !troop_stems.iter().any(|s| canonical_donate_stem(s).eq_ignore_ascii_case(k)) {
            warnings.push(format!("donate/troops/{}.png belum ada", k));
        }
        if !req_stems.iter().any(|s| canonical_donate_stem(s).eq_ignore_ascii_case(k)) {
            warnings.push(format!("donate/requested/{}.png belum ada", k));
        }
    }
    for &k in KNOWN_DONATE_SPELLS {
        if !spell_stems.iter().any(|s| canonical_donate_stem(s).eq_ignore_ascii_case(k)) {
            warnings.push(format!("donate/spells/{}.png belum ada", k));
        }
    }
    for &k in KNOWN_DONATE_SIEGES {
        if !siege_stems.iter().any(|s| canonical_donate_stem(s).eq_ignore_ascii_case(k)) {
            warnings.push(format!("donate/sieges/{}.png belum ada", k));
        }
    }

    DonateAuditReport { errors, warnings }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_capacity_and_qty_strings() {
        assert_eq!(
            parse_capacity_str("49#50"),
            Some(CapacityProgress { current: 49, max: 50 })
        );
        assert_eq!(
            parse_capacity_str("3/3"),
            Some(CapacityProgress { current: 3, max: 3 })
        );
        assert_eq!(parse_capacity_str("?"), None);
        assert_eq!(parse_qty_str("x4"), Some(4));
        assert_eq!(parse_qty_str("x10"), Some(10));
        assert_eq!(parse_qty_str("15"), Some(5));
        assert_eq!(parse_qty_str("110"), Some(10));
        assert_eq!(parse_qty_str("?7"), Some(7));
        assert_eq!(parse_qty_str("x"), None);
    }

    #[test]
    fn donate_plan_skips_full_or_unrequested_categories() {
        let info = DonateCardInfo {
            troops: Some(CapacityProgress { current: 0, max: 50 }),
            spells: Some(CapacityProgress { current: 3, max: 3 }),
            siege: Some(CapacityProgress { current: 0, max: 1 }),
            requested: vec![
                RequestedUnit {
                    name: "Wiza".to_string(),
                    category: "troop",
                    count: Some(6),
                    raw_qty_ocr: "x6".to_string(),
                    tile_rect: (0, 0, 0, 0),
                    qty_rect: (0, 0, 0, 0),
                    match_confidence: 0.95,
                    match_scale: 1.0,
                },
                RequestedUnit {
                    name: "Giant".to_string(),
                    category: "troop",
                    count: Some(5),
                    raw_qty_ocr: "x5".to_string(),
                    tile_rect: (0, 0, 0, 0),
                    qty_rect: (0, 0, 0, 0),
                    match_confidence: 0.95,
                    match_scale: 1.0,
                },
            ],
            ..Default::default()
        };
        let mut plan = DonatePlan::from_card(Some(&info));
        assert!(plan.need_troops);
        assert!(!plan.need_spells);
        assert!(!plan.need_siege);
        assert!(plan.allows_template("Wiza", false));
        assert!(!plan.allows_template("Arch", false));
        assert!(!plan.allows_template("LogL", false));
        assert!(!plan.allows_template("LSpell", true));
        assert_eq!(plan.burst_budget("Wiza", false), 6);

        for _ in 0..6 {
            plan.record_click("Wiza", false);
        }
        assert!(!plan.allows_template("Wiza", false));
        assert!(!plan.all_requested_done());

        for _ in 0..5 {
            plan.record_click("Giant", false);
        }
        assert!(plan.all_requested_done());
    }

    #[test]
    fn canonical_donate_stem_normalizes_short_and_long_names() {
        assert_eq!(canonical_donate_stem("SBarb"), "SuperBarbarian");
        assert_eq!(canonical_donate_stem("SuperBarbarian"), "SuperBarbarian");
        assert_eq!(canonical_donate_stem("OSpell"), "OverGrowthSpell");
        assert_eq!(canonical_donate_stem("BattleD"), "BattleDrill");
        assert_eq!(canonical_donate_stem("Ball_2"), "Balloon");
        assert_eq!(canonical_donate_stem("Balloon_2+"), "Balloon");
    }

    #[test]
    fn donate_templates_no_misplaced_or_unknown_files() {
        let rep = audit_donate_templates();
        assert!(
            rep.errors.is_empty(),
            "Donate template audit errors:\n{}", 
            rep.errors.join("\n")
        );
    }
}