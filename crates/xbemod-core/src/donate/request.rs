//! Specific Clan Castle Request housing-space table, config parser, and composition planner.

use super::card::{
    canonical_donate_stem, CapacityProgress, KNOWN_DONATE_SIEGES, KNOWN_DONATE_SPELLS,
    KNOWN_DONATE_TROOPS,
};
use crate::helpers::image_search::Rect;
use std::collections::BTreeMap;

/// Category of a Clan Castle reinforcement unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnitCategory {
    Troop,
    Spell,
    Siege,
}

impl UnitCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Troop => "troop",
            Self::Spell => "spell",
            Self::Siege => "siege",
        }
    }
}

/// Official Clash of Clans housing space for a canonical or short unit stem.
pub fn unit_housing_space(stem: &str) -> Option<u32> {
    let canon = canonical_donate_stem(stem);
    let space = match canon.to_ascii_lowercase().as_str() {
        // Elixir Troops
        "barbarian" => 1,
        "archer" => 1,
        "goblin" => 1,
        "wallbreaker" => 2,
        "wizard" => 4,
        "giant" => 5,
        "balloon" => 5,
        "miner" => 6,
        "babydragon" => 10,
        "healer" => 14,
        "thrower" => 16,
        "yeti" => 18,
        "dragon" => 20,
        "rootrider" => 20,
        "pekka" => 25,
        "dragonrider" => 25,
        "electrodragon" => 30,
        "electrotitan" => 32,
        "meteorgolem" => 40,

        // Dark Elixir Troops
        "minion" => 2,
        "hogrider" => 5,
        "bowler" => 6,
        "headhunter" => 6,
        "valkyrie" => 8,
        "witch" => 12,
        "icegolem" => 15,
        "druid" => 16,
        "furnace" => 18,
        "apprenticewarden" => 20,
        "ruinwitch" => 26,
        "golem" => 30,
        "lavahound" => 30,

        // Super Troops
        "sneakygoblin" => 3,
        "superbarbarian" => 5,
        "superwallbreaker" => 8,
        "rocketballoon" => 8,
        "supergiant" => 10,
        "superwizard" => 10,
        "superarcher" => 12,
        "superminion" => 12,
        "superhogrider" => 12,
        "infernodragon" => 15,
        "supervalkyrie" => 20,
        "superminer" => 24,
        "superbowler" => 30,
        "superyeti" => 35,
        "superdragon" => 40,
        "superwitch" => 40,
        "icehound" => 40,

        // Spells
        "lightningspell"
        | "freezespell"
        | "invisibilityspell"
        | "poisonspell"
        | "earthquakespell"
        | "hastespell"
        | "skeletonspell"
        | "batspell"
        | "iceblockspell"
        | "angryspell"
        | "totemspell" => 1,
        "healspell"
        | "ragespell"
        | "jumpspell"
        | "recallspell"
        | "revivespell"
        | "heroicspell"
        | "overgrowthspell" => 2,
        "clonespell" => 3,

        // Siege Machines (each occupies 1 siege housing slot)
        "wallwrecker"
        | "battleblimp"
        | "stoneslammer"
        | "siegebarracks"
        | "loglauncher"
        | "flameflinger"
        | "battledrill"
        | "trooplauncher"
        | "skywagon" => 1,

        _ => return None,
    };
    Some(space)
}

/// Classify a unit stem into Troop, Spell, or Siege.
pub fn unit_category(stem: &str) -> Option<UnitCategory> {
    let canon = canonical_donate_stem(stem);
    if KNOWN_DONATE_SPELLS.iter().any(|s| s.eq_ignore_ascii_case(canon)) {
        Some(UnitCategory::Spell)
    } else if KNOWN_DONATE_SIEGES.iter().any(|s| s.eq_ignore_ascii_case(canon)) {
        Some(UnitCategory::Siege)
    } else if KNOWN_DONATE_TROOPS.iter().any(|s| s.eq_ignore_ascii_case(canon)) {
        Some(UnitCategory::Troop)
    } else {
        None
    }
}

/// All selectable canonical unit names for GUI dropdowns (`Troops`, `Spells`, `Sieges`).
pub fn all_requestable_units() -> Vec<(&'static str, UnitCategory, u32)> {
    let mut out = Vec::new();
    for &u in KNOWN_DONATE_TROOPS {
        if let Some(sp) = unit_housing_space(u) {
            out.push((u, UnitCategory::Troop, sp));
        }
    }
    for &u in KNOWN_DONATE_SPELLS {
        if let Some(sp) = unit_housing_space(u) {
            out.push((u, UnitCategory::Spell, sp));
        }
    }
    for &u in KNOWN_DONATE_SIEGES {
        if let Some(sp) = unit_housing_space(u) {
            out.push((u, UnitCategory::Siege, sp));
        }
    }
    out
}

/// Parsed item from `DonateConfig::request_troops`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestSpecItem {
    pub name: String,
    pub category: UnitCategory,
    pub housing_space: u32,
    /// `Some(n)` for exact count (`Name:N`), `None` for fill remaining (`Name`).
    pub count: Option<u32>,
}

/// Parse a single entry like `"Balloon:2"` or `"Balloon"`.
/// Returns `None` if empty or unit name is unknown.
pub fn parse_request_spec_entry(raw: &str) -> Option<RequestSpecItem> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (raw_name, count) = if let Some((left, right)) = trimmed.split_once(':') {
        let num_str = right.trim().trim_start_matches(['x', 'X']);
        let parsed = num_str.parse::<u32>().ok().filter(|&v| v > 0);
        (left.trim(), parsed)
    } else {
        (trimmed, None)
    };

    let canon = canonical_donate_stem(raw_name).to_string();
    let category = unit_category(&canon)?;
    let housing_space = unit_housing_space(&canon)?;
    Some(RequestSpecItem {
        name: canon,
        category,
        housing_space,
        count,
    })
}

/// Format a `RequestSpecItem` back into config string (`"Name:Count"` or `"Name"`).
pub fn format_request_spec_entry(name: &str, count: Option<u32>) -> String {
    let canon = canonical_donate_stem(name);
    match count.filter(|&c| c > 0) {
        Some(n) => format!("{canon}:{n}"),
        None => canon.to_string(),
    }
}

/// Parse `config.donate.request_troops`, returning valid specs and invalid raw entries.
pub fn parse_request_troops(raw: &[String]) -> (Vec<RequestSpecItem>, Vec<String>) {
    let mut specs = Vec::new();
    let mut invalid = Vec::new();
    for entry in raw {
        let t = entry.trim();
        if t.is_empty() {
            continue;
        }
        match parse_request_spec_entry(t) {
            Some(item) => specs.push(item),
            None => invalid.push(t.to_string()),
        }
    }
    (specs, invalid)
}

/// Capacities read from `Request Reinforcements` or `Edit Request` (`cur/max`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CcCapacities {
    pub troops: Option<CapacityProgress>,
    pub spells: Option<CapacityProgress>,
    pub siege: Option<CapacityProgress>,
}

/// A single slot currently visible in `Request Reinforcements` or `Edit Request`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentRequestSlot {
    pub name: String,
    pub category: UnitCategory,
    pub count: u32,
    /// `true` when the slot is an editable request (blue border / has `-` button);
    /// `false` when already donated/locked in CC (gray border, cannot be removed).
    pub removable: bool,
    pub slot_rect: Rect,
    pub remove_btn_center: Option<(i32, i32)>,
}

/// Resolved target request composition and extra-capacity filler summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestPlan {
    /// Total desired units per category (ordered map: canonical name -> count),
    /// covering both locked (already donated) and editable requested slots.
    pub troop_targets: Vec<(String, u32)>,
    pub spell_targets: Vec<(String, u32)>,
    pub siege_targets: Vec<(String, u32)>,
    /// Units automatically added beyond user config because CC capacity had leftover room.
    pub filler_added: Vec<(String, u32)>,
    /// Remaining capacity per category after user's explicit config (before filler).
    pub extra_capacity_troops: u32,
    pub extra_capacity_spells: u32,
    pub extra_capacity_siege: u32,
}

impl RequestPlan {
    /// Total housing space requested by user specs (ignoring filler).
    pub fn configured_space_by_category(specs: &[RequestSpecItem]) -> (u32, u32, u32) {
        let mut t = 0u32;
        let mut sp = 0u32;
        let mut sg = 0u32;
        for s in specs {
            if let Some(n) = s.count {
                let add = s.housing_space.saturating_mul(n);
                match s.category {
                    UnitCategory::Troop => t = t.saturating_add(add),
                    UnitCategory::Spell => sp = sp.saturating_add(add),
                    UnitCategory::Siege => sg = sg.saturating_add(add),
                }
            }
        }
        (t, sp, sg)
    }

    pub fn all_targets_map(&self) -> BTreeMap<String, u32> {
        let mut map = BTreeMap::new();
        for (k, v) in self
            .troop_targets
            .iter()
            .chain(self.spell_targets.iter())
            .chain(self.siege_targets.iter())
        {
            *map.entry(k.clone()).or_insert(0) += *v;
        }
        map
    }

    pub fn has_filler(&self) -> bool {
        !self.filler_added.is_empty()
    }
}

fn add_count(order: &mut Vec<(String, u32)>, name: &str, count: u32) {
    if count == 0 {
        return;
    }
    if let Some((_, existing)) = order.iter_mut().find(|(n, _)| n == name) {
        *existing = existing.saturating_add(count);
    } else {
        order.push((name.to_string(), count));
    }
}

/// Fill remaining troop capacity using Option A:
/// 1) Repeat user's configured troops (that fit `remaining`, preferring larger-fitting count / order)
/// 2) 5-space easy fillers (`Balloon`, `Giant`)
/// 3) Small fillers (`Wizard` 4, `Minion` 2, `Archer` 1) so odd space never stays stuck.
fn fill_remaining_troops(
    specs: &[RequestSpecItem],
    mut remaining: u32,
    targets: &mut Vec<(String, u32)>,
    filler_added: &mut Vec<(String, u32)>,
) -> u32 {
    if remaining == 0 {
        return 0;
    }
    let troop_specs: Vec<&RequestSpecItem> = specs
        .iter()
        .filter(|s| s.category == UnitCategory::Troop)
        .collect();

    // Step 1: Try adding troops already in user's config (most recently listed / smallest that fits,
    // prioritizing exact/orderly fit).
    loop {
        if remaining == 0 {
            break;
        }
        let mut picked: Option<&RequestSpecItem> = None;
        for s in troop_specs.iter().rev() {
            if s.housing_space <= remaining {
                picked = Some(*s);
                break;
            }
        }
        let Some(unit) = picked else {
            break;
        };
        add_count(targets, &unit.name, 1);
        add_count(filler_added, &unit.name, 1);
        remaining -= unit.housing_space;
    }

    // Step 2: 5-space easy fillers (Balloon / Giant) then small units down to 1 space.
    const EASY_TROOP_FILLERS: &[(&str, u32)] = &[
        ("Balloon", 5),
        ("Giant", 5),
        ("Wizard", 4),
        ("Minion", 2),
        ("Archer", 1),
    ];
    while remaining > 0 {
        let mut progressed = false;
        for &(name, sp) in EASY_TROOP_FILLERS {
            if sp <= remaining {
                let qty = if sp == 5 {
                    remaining / 5
                } else {
                    remaining / sp
                };
                if qty > 0 {
                    add_count(targets, name, qty);
                    add_count(filler_added, name, qty);
                    remaining -= sp * qty;
                    progressed = true;
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
    remaining
}

/// Fill remaining spell capacity using Option A:
/// 1) Repeat user's configured spells that fit
/// 2) 1-space easy spell fillers (`FreezeSpell`, `LightningSpell`).
fn fill_remaining_spells(
    specs: &[RequestSpecItem],
    mut remaining: u32,
    targets: &mut Vec<(String, u32)>,
    filler_added: &mut Vec<(String, u32)>,
) -> u32 {
    if remaining == 0 {
        return 0;
    }
    let spell_specs: Vec<&RequestSpecItem> = specs
        .iter()
        .filter(|s| s.category == UnitCategory::Spell)
        .collect();

    loop {
        if remaining == 0 {
            break;
        }
        let mut picked: Option<&RequestSpecItem> = None;
        for s in spell_specs.iter().rev() {
            if s.housing_space <= remaining {
                picked = Some(*s);
                break;
            }
        }
        let Some(unit) = picked else {
            break;
        };
        add_count(targets, &unit.name, 1);
        add_count(filler_added, &unit.name, 1);
        remaining -= unit.housing_space;
    }

    const EASY_SPELL_FILLERS: &[(&str, u32)] = &[("FreezeSpell", 1), ("LightningSpell", 1)];
    while remaining > 0 {
        let Some(&(name, sp)) = EASY_SPELL_FILLERS.iter().find(|&&(_, sp)| sp <= remaining) else {
            break;
        };
        let qty = remaining / sp;
        add_count(targets, name, qty);
        add_count(filler_added, name, qty);
        remaining -= sp * qty;
    }
    remaining
}

/// Build the target request plan for the current CC capacities and any locked (already-donated) slots.
pub fn build_target_request_plan(
    specs: &[RequestSpecItem],
    caps: &CcCapacities,
    preferred_siege: &str,
    locked_slots: &[CurrentRequestSlot],
) -> RequestPlan {
    let mut plan = RequestPlan::default();

    let mut locked_troop_space = 0u32;
    let mut locked_spell_space = 0u32;
    let mut locked_siege_space = 0u32;

    for slot in locked_slots {
        if slot.removable {
            continue;
        }
        let sp = unit_housing_space(&slot.name).unwrap_or(1);
        let used = sp.saturating_mul(slot.count);
        match slot.category {
            UnitCategory::Troop => {
                locked_troop_space = locked_troop_space.saturating_add(used);
                add_count(&mut plan.troop_targets, &slot.name, slot.count);
            }
            UnitCategory::Spell => {
                locked_spell_space = locked_spell_space.saturating_add(used);
                add_count(&mut plan.spell_targets, &slot.name, slot.count);
            }
            UnitCategory::Siege => {
                locked_siege_space = locked_siege_space.saturating_add(used);
                add_count(&mut plan.siege_targets, &slot.name, slot.count);
            }
        }
    }

    let mut rem_troop = caps
        .troops
        .map(|c| c.max.saturating_sub(locked_troop_space))
        .unwrap_or(0);
    let mut rem_spell = caps
        .spells
        .map(|c| c.max.saturating_sub(locked_spell_space))
        .unwrap_or(0);
    let mut rem_siege = caps
        .siege
        .map(|c| c.max.saturating_sub(locked_siege_space))
        .unwrap_or(0);

    // Phase 1: Apply user's explicit-count specs first, then unbounded ("Name") specs.
    for is_unbounded in [false, true] {
        for spec in specs {
            if spec.count.is_none() != is_unbounded {
                continue;
            }
            let (rem, targets) = match spec.category {
                UnitCategory::Troop => (&mut rem_troop, &mut plan.troop_targets),
                UnitCategory::Spell => (&mut rem_spell, &mut plan.spell_targets),
                UnitCategory::Siege => (&mut rem_siege, &mut plan.siege_targets),
            };
            if *rem < spec.housing_space {
                continue;
            }
            let max_fit = *rem / spec.housing_space;
            let take = match spec.count {
                Some(n) => n.min(max_fit),
                None => max_fit,
            };
            if take > 0 {
                add_count(targets, &spec.name, take);
                *rem -= take * spec.housing_space;
            }
        }
    }

    // Phase 2: Extra CC capacity leftover after user's explicit config -> Option A fillers.
    if rem_troop > 0 {
        plan.extra_capacity_troops = rem_troop;
        fill_remaining_troops(specs, rem_troop, &mut plan.troop_targets, &mut plan.filler_added);
    }
    if rem_spell > 0 {
        plan.extra_capacity_spells = rem_spell;
        fill_remaining_spells(specs, rem_spell, &mut plan.spell_targets, &mut plan.filler_added);
    }
    if rem_siege > 0 {
        plan.extra_capacity_siege = rem_siege;
        let fallback_siege = {
            let pref = preferred_siege.trim();
            if !pref.is_empty() {
                let canon = canonical_donate_stem(pref);
                if unit_category(canon) == Some(UnitCategory::Siege) {
                    canon.to_string()
                } else {
                    "WallWrecker".to_string()
                }
            } else {
                "WallWrecker".to_string()
            }
        };
        add_count(&mut plan.siege_targets, &fallback_siege, rem_siege);
        add_count(&mut plan.filler_added, &fallback_siege, rem_siege);
    }

    plan
}

/// Aggregate current slots into `canonical_name -> total_count`.
pub fn aggregate_slots(slots: &[CurrentRequestSlot]) -> BTreeMap<String, u32> {
    let mut map = BTreeMap::new();
    for s in slots {
        let canon = canonical_donate_stem(&s.name).to_string();
        *map.entry(canon).or_insert(0) += s.count;
    }
    map
}

/// Return `true` when the currently active request slots already match `plan`
/// AND all capacity categories are completely full (`cur >= max`).
pub fn is_current_request_matching(
    current: &[CurrentRequestSlot],
    caps: &CcCapacities,
    plan: &RequestPlan,
) -> bool {
    for cap_opt in [caps.troops, caps.spells, caps.siege] {
        if let Some(cap) = cap_opt {
            if cap.max > 0 && cap.current < cap.max {
                return false;
            }
        }
    }
    aggregate_slots(current) == plan.all_targets_map()
}

// ============================================================================
// Vision Inspection Helpers (Request Reinforcements & Edit Request)
// ============================================================================

pub const COC_REQUEST_FONT: &str = "coc-request";
const DONATE_BUTTONS_DIR: &str = "assets/templates/donate/buttons";
const REQ_SLOTS_DIR: &str = "assets/templates/donate/request_slots";
const REQ_PICKER_DIR: &str = "assets/templates/donate/request_picker";
const REQ_FALLBACK_DIRS: &[&str] = &[
    "assets/templates/donate/troops",
    "assets/templates/donate/spells",
    "assets/templates/donate/sieges",
    "assets/templates/donate/events",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestPopupMode {
    Main,
    Edit,
}

pub struct RequestTemplateSet {
    pub edit_btn: Option<xbemod_vision::Template>,
    pub remove_btn: Option<xbemod_vision::Template>,
    pub confirm_btn: Option<xbemod_vision::Template>,
    pub send_btn: Option<xbemod_vision::Template>,
    pub slot_templates: Vec<(String, xbemod_vision::Template)>,
    pub picker_templates: Vec<(String, xbemod_vision::Template)>,
}

fn load_btn(name: &str) -> Option<xbemod_vision::Template> {
    let p = std::path::Path::new(DONATE_BUTTONS_DIR).join(format!("{name}.png"));
    if !xbemod_vision::assets::exists(&p) {
        return None;
    }
    xbemod_vision::Template::load(&p)
        .ok()
        .map(|t| t.with_scales(vec![1.0]))
}

fn load_dir_templates(dirs: &[&str], scales: Vec<f32>) -> Vec<(String, xbemod_vision::Template)> {
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    for dir in dirs {
        let dir_path = std::path::Path::new(dir);
        if !xbemod_vision::assets::is_dir(dir_path) {
            continue;
        }
        let Ok(entries) = xbemod_vision::assets::list_files(dir_path) else {
            continue;
        };
        for p in entries {
            let is_png = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("png"))
                .unwrap_or(false);
            if !is_png {
                continue;
            }
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                files.push((stem.to_string(), p));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::new();
    for (stem, p) in files {
        if let Ok(t) = xbemod_vision::Template::load(&p) {
            out.push((stem, t.with_scales(scales.clone())));
        }
    }
    out
}

impl RequestTemplateSet {
    fn load_with_overrides(override_dir: &str) -> Vec<(String, xbemod_vision::Template)> {
        let overrides = load_dir_templates(&[override_dir], vec![1.0]);
        let override_keys: std::collections::HashSet<String> = overrides
            .iter()
            .map(|(s, _)| canonical_donate_stem(s).to_ascii_lowercase())
            .collect();
        let mut combined = overrides;
        for (stem, tmpl) in load_dir_templates(REQ_FALLBACK_DIRS, vec![1.0]) {
            let key = canonical_donate_stem(&stem).to_ascii_lowercase();
            if !override_keys.contains(&key) {
                combined.push((stem, tmpl));
            }
        }
        combined
    }

    pub fn load() -> Self {
        let slot_templates = Self::load_with_overrides(REQ_SLOTS_DIR);
        let picker_templates = Self::load_with_overrides(REQ_PICKER_DIR);

        Self {
            edit_btn: load_btn("edit_request_btn"),
            remove_btn: load_btn("remove_slot_btn"),
            confirm_btn: load_btn("confirm_request_btn"),
            send_btn: load_btn("send_request_btn"),
            slot_templates,
            picker_templates,
        }
    }
}

/// Load `coc-request` OCR font (falling back to `coc-donate` if `coc-request` is absent).
pub fn load_request_ocr_font() -> (xbemod_vision::SymbolOcr, &'static str, bool) {
    let mut ocr = xbemod_vision::SymbolOcr::new();
    let req_dir = std::path::Path::new("assets/ocr_symbols").join(COC_REQUEST_FONT);
    if xbemod_vision::assets::is_dir(&req_dir) {
        let _ = ocr.load_font(COC_REQUEST_FONT, &req_dir);
        let ready = ocr
            .fonts
            .get(COC_REQUEST_FONT)
            .map(|f| !f.symbols.is_empty())
            .unwrap_or(false);
        if ready {
            return (ocr, COC_REQUEST_FONT, true);
        }
    }
    let don_dir = std::path::Path::new("assets/ocr_symbols").join(super::card::COC_DONATE_FONT);
    if xbemod_vision::assets::is_dir(&don_dir) {
        let _ = ocr.load_font(super::card::COC_DONATE_FONT, &don_dir);
    }
    let ready = ocr
        .fonts
        .get(super::card::COC_DONATE_FONT)
        .map(|f| !f.symbols.is_empty())
        .unwrap_or(false);
    (ocr, super::card::COC_DONATE_FONT, ready)
}

/// Parse slot badge quantities like `"5x"`, `"12x"`, or `"x5"` into `Some(n)`.
pub fn parse_request_qty_str(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let digits: String = if let Some(pos) = trimmed.find(['x', 'X']) {
        let before: String = trimmed[..pos].chars().filter(|c| c.is_ascii_digit()).collect();
        if !before.is_empty() {
            before
        } else {
            trimmed[pos + 1..].chars().filter(|c| c.is_ascii_digit()).collect()
        }
    } else {
        trimmed.chars().filter(|c| c.is_ascii_digit()).collect()
    };
    let val = digits.parse::<u32>().ok()?;
    if val == 0 { None } else { Some(val) }
}

pub fn detect_request_popup_mode(
    screen: &xbemod_vision::Image,
    roi: &super::roi::DonateRoiConfig,
    tset: &RequestTemplateSet,
    min_conf: f32,
) -> Option<RequestPopupMode> {
    let m = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: min_conf.clamp(0.0, 1.0),
        ..Default::default()
    };
    if let Some(ref confirm_t) = tset.confirm_btn {
        if m.find_best_region(screen, confirm_t, roi.edit_confirm_btn_rect).is_some() {
            return Some(RequestPopupMode::Edit);
        }
    }
    if let Some(ref send_t) = tset.send_btn {
        if m.find_best_region(screen, send_t, roi.send_request_btn_rect).is_some() {
            return Some(RequestPopupMode::Main);
        }
    }
    if let Some(ref edit_t) = tset.edit_btn {
        if m.find_best_region(screen, edit_t, roi.req_win_edit_btn_rect).is_some() {
            return Some(RequestPopupMode::Main);
        }
    }
    None
}

fn isolate_request_text(img: &xbemod_vision::ImageBuf) -> xbemod_vision::ImageBuf {
    xbemod_vision::ocr::isolate_target_color(img, [0xF9, 0xFB, 0xFD], 30, 6, true, 120)
}

fn ocr_capacity_roi(
    screen: &xbemod_vision::Image,
    rect: Rect,
    ocr: Option<(&xbemod_vision::SymbolOcr, &str)>,
    dump_path: Option<&std::path::Path>,
) -> (Option<CapacityProgress>, String) {
    let Some((_, crop)) = super::card::crop_clamped(screen, rect) else {
        return (None, String::new());
    };
    let white = isolate_request_text(&crop);
    if let Some(p) = dump_path {
        let _ = white.save(p);
    }
    let Some((engine, font_name)) = ocr else {
        return (None, String::new());
    };
    if !engine.fonts.contains_key(font_name) {
        return (None, String::new());
    }
    match engine.recognize(&white, font_name) {
        Ok(res) => {
            let parsed = super::card::parse_capacity_str(&res.text);
            (parsed, res.text)
        }
        Err(_) => (None, String::new()),
    }
}

/// Read CC Troop/Spell/Siege capacity headers (`cur/max`) from RequestWindow or EditRequest.
pub fn read_cc_capacities(
    screen: &xbemod_vision::Image,
    mode: RequestPopupMode,
    roi: &super::roi::DonateRoiConfig,
    ocr: Option<(&xbemod_vision::SymbolOcr, &str)>,
    dump_dir: Option<&std::path::Path>,
) -> (CcCapacities, [String; 3]) {
    let (r_t, r_s, r_g) = match mode {
        RequestPopupMode::Main => (
            roi.req_win_troop_cap_rect,
            roi.req_win_spell_cap_rect,
            roi.req_win_siege_cap_rect,
        ),
        RequestPopupMode::Edit => (
            roi.edit_troop_cap_rect,
            roi.edit_spell_cap_rect,
            roi.edit_siege_cap_rect,
        ),
    };
    let p_t = dump_dir.map(|d| d.join("req_cap_troop_mask.png"));
    let p_s = dump_dir.map(|d| d.join("req_cap_spell_mask.png"));
    let p_g = dump_dir.map(|d| d.join("req_cap_siege_mask.png"));

    let (troops, raw_t) = ocr_capacity_roi(screen, r_t, ocr, p_t.as_deref());
    let (spells, raw_s) = ocr_capacity_roi(screen, r_s, ocr, p_s.as_deref());
    let (siege, raw_g) = ocr_capacity_roi(screen, r_g, ocr, p_g.as_deref());

    (
        CcCapacities {
            troops,
            spells,
            siege,
        },
        [raw_t, raw_s, raw_g],
    )
}

fn rect_has_card_content(screen: &xbemod_vision::Image, rect: Rect) -> (bool, f32) {
    let Some((_, crop)) = super::card::crop_clamped(screen, rect) else {
        return (false, 0.0);
    };
    let (w, h) = crop.dimensions();
    if w < 10 || h < 10 {
        return (false, 0.0);
    }
    // Sample central card portrait area only, avoiding outer tray borders & top qty/+1 badge.
    let x0 = (w * 22) / 100;
    let x1 = (w * 68) / 100;
    let y0 = (h * 28) / 100;
    let y1 = (h * 72) / 100;
    let mut sum_luma = 0.0f64;
    let mut sum_luma_sq = 0.0f64;
    let mut sum_chroma = 0.0f64;
    let mut count = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = crop.get_pixel(x, y).0;
            let r = p[0] as f64;
            let g = p[1] as f64;
            let b = p[2] as f64;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            sum_luma += luma;
            sum_luma_sq += luma * luma;
            sum_chroma += chroma;
            count += 1;
        }
    }
    if count == 0 {
        return (false, 0.0);
    }
    let mean_luma = sum_luma / count as f64;
    let var_luma = (sum_luma_sq / count as f64 - mean_luma * mean_luma).max(0.0);
    let std_luma = var_luma.sqrt();
    let mean_chroma = (sum_chroma / count as f64) as f32;
    // Empty popup tray is flat warm-gray (std_luma < 14); real card portraits have high edge contrast.
    let has_card = std_luma >= 18.0;
    (has_card, mean_chroma)
}

#[derive(Debug, Clone)]
pub struct SlotInspectionDetail {
    pub slot_idx: usize,
    pub occupied: bool,
    pub mean_chroma: f32,
    pub slot_rect: Rect,
    pub qty_rect: Rect,
    pub raw_qty: String,
    pub parsed_qty: Option<u32>,
    pub best_unit: Option<(String, UnitCategory, f32, f32)>,
    pub remove_btn_center: Option<(i32, i32)>,
    pub remove_btn_conf: Option<f32>,
}

/// Inspect active slots in `Request Reinforcements` (`Main`) or `Edit Request` (`Edit`).
pub fn inspect_request_slots(
    screen: &xbemod_vision::Image,
    mode: RequestPopupMode,
    roi: &super::roi::DonateRoiConfig,
    tset: &RequestTemplateSet,
    ocr: Option<(&xbemod_vision::SymbolOcr, &str)>,
    min_conf: f32,
    dump_dir: Option<&std::path::Path>,
) -> (Vec<CurrentRequestSlot>, Vec<SlotInspectionDetail>) {
    let (strip_rect, max_slots, stride_x, tile_w, qty_dx, qty_dy, qty_w, qty_h) = match mode {
        RequestPopupMode::Main => (roi.req_win_slots_rect, 6usize, 78i32, 74u32, 0i32, -5i32, 74u32, 28u32),
        RequestPopupMode::Edit => {
            let dx = (roi.edit_slot1_qty_rect.0 - roi.edit_selected_slots_rect.0)
                .saturating_sub(8)
                .max(0);
            let dy = (roi.edit_slot1_qty_rect.1 - roi.edit_selected_slots_rect.1)
                .saturating_sub(1)
                .max(0);
            (
                roi.edit_selected_slots_rect,
                8usize,
                90i32,
                86u32,
                dx,
                dy,
                roi.edit_slot1_qty_rect.2.max(66),
                roi.edit_slot1_qty_rect.3.max(22),
            )
        }
    };

    let (sw, sh) = screen.dimensions();
    let probe = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.65,
        ..Default::default()
    };
    let rem_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.65,
        ..Default::default()
    };

    let mut slots = Vec::new();
    let mut details = Vec::new();

    for idx in 0..max_slots {
        let sx = strip_rect.0 + (idx as i32) * stride_x;
        let slot_rect: Rect = (sx, strip_rect.1, tile_w, strip_rect.3);
        let qty_rect: Rect = (sx + qty_dx, (strip_rect.1 + qty_dy).max(0), qty_w, qty_h);

        let (occupied, mean_chroma) = rect_has_card_content(screen, slot_rect);
        if !occupied {
            details.push(SlotInspectionDetail {
                slot_idx: idx,
                occupied: false,
                mean_chroma,
                slot_rect,
                qty_rect,
                raw_qty: String::new(),
                parsed_qty: None,
                best_unit: None,
                remove_btn_center: None,
                remove_btn_conf: None,
            });
            continue;
        }

        if let Some(d) = dump_dir {
            if let Some((_, sc)) = super::card::crop_clamped(screen, slot_rect) {
                let _ = sc.save(d.join(format!("req_slot_{idx}.png")));
            }
        }

        let mut remove_btn_center = None;
        let mut remove_btn_conf = None;
        if mode == RequestPopupMode::Edit {
            if let Some(ref rem_t) = tset.remove_btn {
                let rx0 = sx.max(0);
                let ry0 = (strip_rect.1 + (strip_rect.3 as i32 * 60) / 100).max(0);
                let rx1 = (sx + tile_w as i32).min(sw as i32);
                let ry1 = (strip_rect.1 + strip_rect.3 as i32).min(sh as i32);
                if let Some(hit) = rem_matcher.find_best_region(screen, rem_t, (rx0, ry0, rx1, ry1)) {
                    remove_btn_conf = Some(hit.confidence);
                    if hit.confidence >= min_conf.min(0.82) {
                        remove_btn_center = Some(hit.center());
                    }
                }
            }
        }

        let mut raw_qty = String::new();
        let mut parsed_qty = None;
        if let Some((_, qcrop)) = super::card::crop_clamped(screen, qty_rect) {
            let white_q = isolate_request_text(&qcrop);
            if let Some(d) = dump_dir {
                let _ = qcrop.save(d.join(format!("req_slot_{idx}_qty_raw.png")));
                let _ = white_q.save(d.join(format!("req_slot_{idx}_qty_mask.png")));
            }
            if let Some((engine, font_name)) = ocr {
                if engine.fonts.contains_key(font_name) {
                    if let Ok(res) = engine.recognize(&white_q, font_name) {
                        raw_qty = res.text;
                        parsed_qty = parse_request_qty_str(&raw_qty);
                    }
                }
            }
        }

        let mut best_unit: Option<(String, UnitCategory, f32, f32)> = None;
        let bounds = (
            sx.max(0),
            (strip_rect.1 + 16).max(0),
            (sx + tile_w as i32).min(sw as i32),
            (strip_rect.1 + strip_rect.3 as i32).min(sh as i32),
        );
        if let Some(cache) = xbemod_vision::TemplateMatcher::prepare_region_cache(screen, bounds) {
            for (stem, tmpl) in &tset.slot_templates {
                if let Some(m) = probe.find_best_cached(&cache, tmpl) {
                    let canon = canonical_donate_stem(stem).to_string();
                    if let Some(cat) = unit_category(&canon) {
                        if best_unit.as_ref().map_or(true, |b| m.confidence > b.2) {
                            best_unit = Some((canon, cat, m.confidence, m.scale));
                        }
                    }
                }
            }
        }

        let removable = match mode {
            RequestPopupMode::Edit => remove_btn_center.is_some(),
            RequestPopupMode::Main => mean_chroma >= 12.0,
        };

        if let Some((ref name, cat, conf, _)) = best_unit {
            if conf >= min_conf.min(0.75) {
                slots.push(CurrentRequestSlot {
                    name: name.clone(),
                    category: cat,
                    count: parsed_qty.unwrap_or(1),
                    removable,
                    slot_rect,
                    remove_btn_center,
                });
            }
        }

        details.push(SlotInspectionDetail {
            slot_idx: idx,
            occupied: true,
            mean_chroma,
            slot_rect,
            qty_rect,
            raw_qty,
            parsed_qty,
            best_unit,
            remove_btn_center,
            remove_btn_conf,
        });
    }

    (slots, details)
}

#[derive(Debug, Clone)]
pub struct PickerCellDetail {
    pub row: usize,
    pub col: usize,
    pub cell_rect: Rect,
    pub occupied: bool,
    pub active: bool,
    pub mean_chroma: f32,
    pub best_unit: Option<(String, UnitCategory, f32, f32)>,
}

/// Inspect the 2x8 unit picker grid inside `Edit Request` (`edit_picker_rect`).
pub fn inspect_edit_picker_grid(
    screen: &xbemod_vision::Image,
    roi: &super::roi::DonateRoiConfig,
    tset: &RequestTemplateSet,
    dump_dir: Option<&std::path::Path>,
) -> Vec<PickerCellDetail> {
    let pr = roi.edit_picker_rect;
    let cols = 8usize;
    let rows = 2usize;
    let cell_w = (pr.2 / cols as u32).max(1);
    let cell_h = (pr.3 / rows as u32).max(1);
    let (sw, sh) = screen.dimensions();

    let probe = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.65,
        ..Default::default()
    };

    let mut out = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let cx = pr.0 + (col as i32) * (cell_w as i32);
            let cy = pr.1 + (row as i32) * (cell_h as i32);
            let cell_rect: Rect = (cx, cy, cell_w, cell_h);
            let (occupied, mean_chroma) = rect_has_card_content(screen, cell_rect);
            let active = occupied && mean_chroma >= 12.0;

            if occupied {
                if let Some(d) = dump_dir {
                    if let Some((_, pc)) = super::card::crop_clamped(screen, cell_rect) {
                        let _ = pc.save(d.join(format!("req_picker_r{row}_c{col}.png")));
                    }
                }
            }

            let mut best_unit: Option<(String, UnitCategory, f32, f32)> = None;
            if occupied {
                let bounds = (
                    cx.max(0),
                    (cy + 16).max(0),
                    (cx + cell_w as i32).min(sw as i32),
                    (cy + cell_h as i32).min(sh as i32),
                );
                if let Some(cache) = xbemod_vision::TemplateMatcher::prepare_region_cache(screen, bounds) {
                    for (stem, tmpl) in &tset.picker_templates {
                        if let Some(m) = probe.find_best_cached(&cache, tmpl) {
                            let canon = canonical_donate_stem(stem).to_string();
                            if let Some(cat) = unit_category(&canon) {
                                if best_unit.as_ref().map_or(true, |b| m.confidence > b.2) {
                                    best_unit = Some((canon, cat, m.confidence, m.scale));
                                }
                            }
                        }
                    }
                }
            }

            out.push(PickerCellDetail {
                row,
                col,
                cell_rect,
                occupied,
                active,
                mean_chroma,
                best_unit,
            });
        }
    }
    out
}

// ============================================================================
// Specific CC Request Execution (Edit -> Remove -> Input -> Confirm -> Send)
// ============================================================================

const PICKER_CLICK_MIN_CONF: f32 = 0.80;
const SLOT_READ_MIN_CONF: f32 = 0.80;
const MAX_PICKER_PAGES: usize = 8;
const REQUEST_FILLER_NOTIFY_COOLDOWN_SECS: u64 = 4 * 3600;

#[derive(Debug, Clone)]
pub enum RequestExecutionOutcome {
    /// `request_troops` config had no valid entries -> sent active request directly.
    LegacyDirectSend,
    /// Active Request popup already matched user config + full capacity -> sent without editing.
    AlreadyMatched,
    /// Bot opened Edit Request, replaced mismatched slots, confirmed, and sent.
    EditedAndSent {
        filler_added: Vec<(String, u32)>,
        missing_units: Vec<(String, u32)>,
        caps: CcCapacities,
    },
    /// Dry-run inspection summary (no clicks performed).
    DryRunSummary(String),
    /// Request Reinforcements / Edit Request window was not open.
    PopupNotReady(String),
}

fn format_unit_list(items: &[(String, u32)]) -> String {
    if items.is_empty() {
        return "none".to_string();
    }
    items
        .iter()
        .map(|(n, c)| format!("{n}:{c}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_caps_summary(caps: &CcCapacities) -> String {
    let fmt = |c: Option<CapacityProgress>| match c {
        Some(p) => format!("{}/{}", p.current, p.max),
        None => "?".to_string(),
    };
    format!(
        "T:{} S:{} G:{}",
        fmt(caps.troops),
        fmt(caps.spells),
        fmt(caps.siege)
    )
}

fn compute_remaining_needed(plan: &RequestPlan, locked_slots: &[CurrentRequestSlot]) -> Vec<(String, UnitCategory, u32)> {
    let mut locked_counts: BTreeMap<String, u32> = BTreeMap::new();
    for s in locked_slots {
        if !s.removable {
            let canon = canonical_donate_stem(&s.name).to_string();
            *locked_counts.entry(canon).or_insert(0) += s.count;
        }
    }

    let mut out = Vec::new();
    for (cat, list) in [
        (UnitCategory::Troop, &plan.troop_targets),
        (UnitCategory::Spell, &plan.spell_targets),
        (UnitCategory::Siege, &plan.siege_targets),
    ] {
        for (name, target_cnt) in list {
            let have = locked_counts.get(name).copied().unwrap_or(0);
            let need = target_cnt.saturating_sub(have);
            if need > 0 {
                out.push((name.clone(), cat, need));
            }
        }
    }
    out
}

fn mean_crop_diff(a: &xbemod_vision::ImageBuf, b: &xbemod_vision::ImageBuf) -> f32 {
    if a.dimensions() != b.dimensions() {
        return f32::MAX;
    }
    let (w, h) = a.dimensions();
    if w == 0 || h == 0 {
        return 0.0;
    }
    let mut sum = 0u64;
    let count = (w as u64) * (h as u64) * 3;
    for y in 0..h {
        for x in 0..w {
            let pa = a.get_pixel(x, y).0;
            let pb = b.get_pixel(x, y).0;
            sum += (pa[0] as i32 - pb[0] as i32).unsigned_abs() as u64
                + (pa[1] as i32 - pb[1] as i32).unsigned_abs() as u64
                + (pa[2] as i32 - pb[2] as i32).unsigned_abs() as u64;
        }
    }
    sum as f32 / count as f32
}

fn all_main_slots_confident(details: &[SlotInspectionDetail]) -> bool {
    let occupied: Vec<&SlotInspectionDetail> = details.iter().filter(|d| d.occupied).collect();
    // Main popup only shows up to 6 slots at once; 6 full slots may hide slots #7..#8 -> verify in Edit.
    if occupied.len() >= 6 {
        return false;
    }
    occupied.iter().all(|d| {
        d.parsed_qty.is_some()
            && d.best_unit
                .as_ref()
                .map_or(false, |(_, _, conf, _)| *conf >= SLOT_READ_MIN_CONF)
    })
}

fn all_edit_slots_confident(details: &[SlotInspectionDetail]) -> bool {
    details.iter().filter(|d| d.occupied).all(|d| {
        d.parsed_qty.is_some()
            && d.best_unit
                .as_ref()
                .map_or(false, |(_, _, conf, _)| *conf >= SLOT_READ_MIN_CONF)
    })
}

fn send_filler_discord_alert(
    bot: &mut crate::bot::Bot,
    caps: &CcCapacities,
    filler_added: &[(String, u32)],
    screen_shot: Option<&xbemod_vision::Image>,
) {
    use crate::notify::{save_temp_image_png, NotifyEvent, NotifyMessage, NotifySeverity};
    if filler_added.is_empty() || !bot.notifier.is_enabled(NotifyEvent::ManualAction) {
        return;
    }
    let shot_path = screen_shot.and_then(save_temp_image_png);
    let cap_str = format_caps_summary(caps);
    let filler_str = format_unit_list(filler_added);

    bot.notifier.send(NotifyMessage {
        event: NotifyEvent::ManualAction,
        severity: NotifySeverity::Warning,
        title: xbemod_common::tr("notify.request_filler_title").to_string(),
        description: xbemod_common::tr("notify.request_filler_desc").to_string(),
        fields: vec![
            (
                xbemod_common::tr("notify.field_cc_capacity").to_string(),
                cap_str,
                true,
            ),
            (
                xbemod_common::tr("notify.field_filler_added").to_string(),
                filler_str,
                true,
            ),
        ],
        ping: true,
        delete_screenshot_after_send: shot_path.is_some(),
        screenshot_path: shot_path,
        cooldown_key: Some("request_cc_filler".to_string()),
        cooldown: std::time::Duration::from_secs(REQUEST_FILLER_NOTIFY_COOLDOWN_SECS),
    });
}

/// Inspect and (unless `dry_run`) update & send the CC request inside an open
/// `Request Reinforcements` (`Main`) or `Edit Request` (`Edit`) popup.
pub async fn execute_specific_cc_request(
    bot: &mut crate::bot::Bot,
    dry_run: bool,
    send_after_edit: bool,
) -> anyhow::Result<RequestExecutionOutcome> {
    use crate::helpers::click::{click_drag, tap, tap_rect_center};
    use crate::helpers::pixels::grab_screen;
    use std::time::Duration;

    let roi = bot.donate_roi.clone();
    let min_conf = bot.config.advanced.template_confidence;
    let preferred_siege = bot.config.attack.preferred_siege.clone();
    let (specs, invalid_specs) = parse_request_troops(&bot.config.donate.request_troops);
    if !invalid_specs.is_empty() {
        tracing::warn!("request: ignoring invalid request_troops entries: {:?}", invalid_specs);
    }

    if specs.is_empty() {
        if dry_run {
            return Ok(RequestExecutionOutcome::DryRunSummary(
                "request_troops empty -> legacy direct Send".to_string(),
            ));
        }
        if send_after_edit {
            tap_rect_center(&*bot.emulator, roi.send_request_click_rect).await?;
            crate::control::sleep_control(Duration::from_millis(600)).await?;
        }
        return Ok(RequestExecutionOutcome::LegacyDirectSend);
    }

    let tset = RequestTemplateSet::load();
    let (ocr, font_name, font_ready) = load_request_ocr_font();
    let ocr_opt = if font_ready { Some((&ocr, font_name)) } else { None };
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: min_conf.clamp(0.0, 1.0),
        ..Default::default()
    };

    let screen0 = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let Some(mode) = detect_request_popup_mode(&screen0, &roi, &tset, min_conf) else {
        return Ok(RequestExecutionOutcome::PopupNotReady(
            "neither Request Reinforcements nor Edit Request detected".to_string(),
        ));
    };

    // 1. If on Main popup: check if current request already matches user config.
    if mode == RequestPopupMode::Main {
        let (caps, _) = read_cc_capacities(&screen0, RequestPopupMode::Main, &roi, ocr_opt, None);
        let (slots, details) = inspect_request_slots(
            &screen0,
            RequestPopupMode::Main,
            &roi,
            &tset,
            ocr_opt,
            min_conf,
            None,
        );
        let plan = build_target_request_plan(&specs, &caps, &preferred_siege, &[]);
        let caps_readable = caps.troops.is_some();
        let confident = caps_readable && all_main_slots_confident(&details);

        if confident && is_current_request_matching(&slots, &caps, &plan) {
            tracing::info!(
                "request: Main popup matches user config ({}) -> sending directly",
                format_caps_summary(&caps)
            );
            if dry_run {
                return Ok(RequestExecutionOutcome::DryRunSummary(format!(
                    "Main matches config ({}) -> direct Send (no edit, no Discord alert)",
                    format_caps_summary(&caps)
                )));
            }
            if send_after_edit {
                tap_rect_center(&*bot.emulator, roi.send_request_click_rect).await?;
                crate::control::sleep_control(Duration::from_millis(600)).await?;
            }
            return Ok(RequestExecutionOutcome::AlreadyMatched);
        }

        if dry_run {
            let needed = compute_remaining_needed(&plan, &[]);
            return Ok(RequestExecutionOutcome::DryRunSummary(format!(
                "Main mismatch/unverified (caps={}, confident={}) -> would click Edit, target=[{}], filler=[{}]",
                format_caps_summary(&caps),
                confident,
                format_unit_list(
                    &needed
                        .iter()
                        .map(|(n, _, c)| (n.clone(), *c))
                        .collect::<Vec<_>>()
                ),
                format_unit_list(&plan.filler_added)
            )));
        }

        let Some(ref edit_tmpl) = tset.edit_btn else {
            anyhow::bail!("request: missing template edit_request_btn.png");
        };
        let Some(edit_hit) = matcher.find_best_region(&screen0, edit_tmpl, roi.req_win_edit_btn_rect) else {
            anyhow::bail!("request: edit_request_btn not found in {:?}", roi.req_win_edit_btn_rect);
        };
        let (ex, ey) = edit_hit.center();
        tracing::info!("request: opening Edit Request at ({}, {}) conf={:.2}", ex, ey, edit_hit.confidence);
        tap(&*bot.emulator, ex, ey).await?;

        let mut entered_edit = false;
        for _ in 0..12 {
            crate::control::sleep_control(Duration::from_millis(250)).await?;
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if detect_request_popup_mode(&s, &roi, &tset, min_conf) == Some(RequestPopupMode::Edit) {
                entered_edit = true;
                break;
            }
        }
        if !entered_edit {
            anyhow::bail!("request: Edit Request window did not open after tapping Edit");
        }
    }

    // 2. Inside Edit Request: inspect full 8 slots, locked slots, and capacities.
    let edit_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (caps, _) = read_cc_capacities(&edit_screen, RequestPopupMode::Edit, &roi, ocr_opt, None);
    let (slots, details) = inspect_request_slots(
        &edit_screen,
        RequestPopupMode::Edit,
        &roi,
        &tset,
        ocr_opt,
        min_conf,
        None,
    );
    let locked_slots: Vec<CurrentRequestSlot> = slots.iter().filter(|s| !s.removable).cloned().collect();
    let plan = build_target_request_plan(&specs, &caps, &preferred_siege, &locked_slots);

    if caps.troops.is_some()
        && all_edit_slots_confident(&details)
        && is_current_request_matching(&slots, &caps, &plan)
    {
        tracing::info!(
            "request: Edit popup already matches config ({}) -> Confirm & Send",
            format_caps_summary(&caps)
        );
        if dry_run {
            return Ok(RequestExecutionOutcome::DryRunSummary(format!(
                "Edit matches config ({}) -> Confirm & Send (no Discord alert)",
                format_caps_summary(&caps)
            )));
        }
        if let Some(ref conf_t) = tset.confirm_btn {
            if let Some(hit) = matcher.find_best_region(&edit_screen, conf_t, roi.edit_confirm_btn_rect) {
                let (cx, cy) = hit.center();
                tap(&*bot.emulator, cx, cy).await?;
                for _ in 0..12 {
                    crate::control::sleep_control(Duration::from_millis(250)).await?;
                    let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                    if detect_request_popup_mode(&s, &roi, &tset, min_conf) == Some(RequestPopupMode::Main) {
                        break;
                    }
                }
                if send_after_edit {
                    tap_rect_center(&*bot.emulator, roi.send_request_click_rect).await?;
                    crate::control::sleep_control(Duration::from_millis(600)).await?;
                }
            }
        }
        return Ok(RequestExecutionOutcome::AlreadyMatched);
    }

    let mut needed = compute_remaining_needed(&plan, &locked_slots);
    let removable_count = details.iter().filter(|d| d.remove_btn_center.is_some()).count();

    if dry_run {
        return Ok(RequestExecutionOutcome::DryRunSummary(format!(
            "Edit needed (caps={}, removable_slots={}, locked_slots={}) -> would remove & input [{}], filler=[{}]",
            format_caps_summary(&caps),
            removable_count,
            locked_slots.len(),
            format_unit_list(
                &needed
                    .iter()
                    .map(|(n, _, c)| (n.clone(), *c))
                    .collect::<Vec<_>>()
            ),
            format_unit_list(&plan.filler_added)
        )));
    }

    // 3. Remove all removable slots (`-` click reduces 1 unit per tap).
    tracing::info!(
        "request: removing {} removable slots before inputting [{}]",
        removable_count,
        format_unit_list(
            &needed
                .iter()
                .map(|(n, _, c)| (n.clone(), *c))
                .collect::<Vec<_>>()
        )
    );
    for _ in 0..64 {
        crate::control::check_control().await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (_, cur_details) = inspect_request_slots(
            &s,
            RequestPopupMode::Edit,
            &roi,
            &tset,
            ocr_opt,
            min_conf,
            None,
        );
        let Some(target) = cur_details.iter().find(|d| d.remove_btn_center.is_some()) else {
            break;
        };
        let (rx, ry) = target.remove_btn_center.unwrap();
        let qty = target.parsed_qty.unwrap_or(1);
        let burst = qty.saturating_sub(1).min(8);
        for _ in 0..burst {
            bot.emulator.tap(rx, ry).await?;
            crate::control::sleep_control(Duration::from_millis(85)).await?;
        }
        bot.emulator.tap(rx, ry).await?;
        crate::control::sleep_control(Duration::from_millis(180)).await?;
    }

    // 4. Input needed units across Edit Request 2x8 horizontal picker pages (fast targeted scan + transparent logs).
    let picker_min_conf = min_conf.max(PICKER_CLICK_MIN_CONF);
    let mut prev_picker_crop: Option<xbemod_vision::ImageBuf> = None;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let fast_probe = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.60,
        ..Default::default()
    };

    for page in 0..MAX_PICKER_PAGES {
        if needed.iter().all(|(_, _, rem)| *rem == 0) {
            break;
        }
        crate::control::check_control().await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (sw, sh) = s.dimensions();
        let pr = roi.edit_picker_rect;
        let cell_w = (pr.2 / 8).max(1);
        let cell_h = (pr.3 / 2).max(1);
        let mut overlay = s.clone();

        // Precompute cell metadata & region caches once per page.
        struct FastCell {
            row: usize,
            col: usize,
            rect: Rect,
            active: bool,
            occupied: bool,
            cache: Option<xbemod_vision::template::RegionCache>,
        }
        let mut cells = Vec::with_capacity(16);
        for row in 0..2usize {
            for col in 0..8usize {
                let cx = pr.0 + (col as i32) * (cell_w as i32);
                let cy = pr.1 + (row as i32) * (cell_h as i32);
                let cell_rect: Rect = (cx, cy, cell_w, cell_h);
                let (occupied, mean_chroma) = rect_has_card_content(&s, cell_rect);
                let active = occupied && mean_chroma >= 12.0;
                let cache = if active {
                    let bounds = (
                        cx.max(0),
                        (cy + 16).max(0),
                        (cx + cell_w as i32).min(sw as i32),
                        (cy + cell_h as i32).min(sh as i32),
                    );
                    xbemod_vision::TemplateMatcher::prepare_region_cache(&s, bounds)
                } else {
                    None
                };
                if occupied {
                    let col_rgba = if active { (0, 180, 255, 255) } else { (130, 130, 130, 255) };
                    crate::helpers::pixels::draw_rect(&mut overlay, cx, cy, cell_w, cell_h, col_rgba, 1);
                }
                cells.push(FastCell {
                    row,
                    col,
                    rect: cell_rect,
                    active,
                    occupied,
                    cache,
                });
            }
        }

        let need_summary: Vec<String> = needed
            .iter()
            .filter(|(_, _, rem)| *rem > 0)
            .map(|(n, _, rem)| format!("{n}:{rem}"))
            .collect();
        let active_count = cells.iter().filter(|c| c.active).count();
        let occ_count = cells.iter().filter(|c| c.occupied).count();
        let mut page_hits = Vec::new();
        let mut page_notes = Vec::new();

        for (unit_name, _cat, rem) in needed.iter_mut() {
            if *rem == 0 {
                continue;
            }
            let unit_tmpls: Vec<&xbemod_vision::Template> = tset
                .picker_templates
                .iter()
                .filter(|(stem, _)| canonical_donate_stem(stem).eq_ignore_ascii_case(unit_name))
                .map(|(_, t)| t)
                .collect();
            if unit_tmpls.is_empty() {
                page_notes.push(format!("{unit_name}:NO_TMPL"));
                continue;
            }

            // Find best active cell for this specific needed unit.
            let mut best: Option<(usize, f32)> = None;
            for (ci, cell) in cells.iter().enumerate() {
                if !cell.active {
                    continue;
                }
                let Some(ref cache) = cell.cache else {
                    continue;
                };
                for tmpl in &unit_tmpls {
                    if let Some(m) = fast_probe.find_best_cached(cache, tmpl) {
                        if best.map_or(true, |b| m.confidence > b.1) {
                            best = Some((ci, m.confidence));
                        }
                    }
                }
            }

            let Some((ci, conf)) = best else {
                page_notes.push(format!("{unit_name}:MISS(<0.60)"));
                continue;
            };
            let cell = &cells[ci];
            if conf < picker_min_conf {
                page_notes.push(format!(
                    "{unit_name}:NEAR({conf:.2}@r{}c{}<min={picker_min_conf:.2})",
                    cell.row, cell.col
                ));
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    cell.rect.0,
                    cell.rect.1,
                    cell.rect.2,
                    cell.rect.3,
                    (255, 200, 0, 255),
                    2,
                );
                continue;
            }

            // Verify winner-takes-all against all other templates on this matched cell only.
            let mut rival: Option<(String, f32)> = None;
            if let Some(ref cache) = cell.cache {
                for (stem, tmpl) in &tset.picker_templates {
                    let canon = canonical_donate_stem(stem);
                    if canon.eq_ignore_ascii_case(unit_name) {
                        continue;
                    }
                    if let Some(m) = fast_probe.find_best_cached(cache, tmpl) {
                        if rival.as_ref().map_or(true, |r| m.confidence > r.1) {
                            rival = Some((canon.to_string(), m.confidence));
                        }
                    }
                }
            }
            if let Some((ref r_name, r_conf)) = rival {
                if r_conf > conf + 0.005 {
                    page_notes.push(format!(
                        "{unit_name}:BEATEN({conf:.2}<{r_name}:{r_conf:.2}@r{}c{})",
                        cell.row, cell.col
                    ));
                    crate::helpers::pixels::draw_rect(
                        &mut overlay,
                        cell.rect.0,
                        cell.rect.1,
                        cell.rect.2,
                        cell.rect.3,
                        (255, 100, 0, 255),
                        2,
                    );
                    continue;
                }
            }

            let cx = cell.rect.0 + (cell.rect.2 as i32) / 2;
            let cy = cell.rect.1 + (cell.rect.3 as i32) / 2;
            let rival_info = rival
                .as_ref()
                .map(|(rn, rc)| format!(" vs {rn}={rc:.2}"))
                .unwrap_or_default();
            page_hits.push(format!(
                "{unit_name} x{}@{:.2}(r{}c{}{rival_info})",
                *rem, conf, cell.row, cell.col
            ));
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                cell.rect.0,
                cell.rect.1,
                cell.rect.2,
                cell.rect.3,
                (0, 255, 80, 255),
                3,
            );

            tracing::info!(
                "request: page {} clicking {} x{} at ({}, {}) r{}c{} conf={:.2}{}",
                page,
                unit_name,
                *rem,
                cx,
                cy,
                cell.row,
                cell.col,
                conf,
                rival_info
            );
            let clicks = *rem;
            for idx in 0..clicks {
                crate::control::check_control().await?;
                bot.emulator.tap(cx, cy).await?;
                crate::control::sleep_control(Duration::from_millis(95)).await?;
                if (idx + 1) % 6 == 0 && (idx + 1) < clicks {
                    crate::control::sleep_control(Duration::from_millis(120)).await?;
                }
            }
            *rem = 0;
        }

        let _ = overlay.save(dbg_dir.join(format!("req_picker_page_{page}.png")));
        tracing::info!(
            "request: page {} summary (occ={}/16 active={}) need=[{}] | hits=[{}] | notes=[{}] | saved Logs/donate_crops/req_picker_page_{}.png",
            page,
            occ_count,
            active_count,
            need_summary.join(", "),
            page_hits.join(", "),
            page_notes.join(", "),
            page
        );

        if needed.iter().all(|(_, _, rem)| *rem == 0) {
            break;
        }

        let cur_crop = super::card::crop_clamped(&s, roi.edit_picker_rect).map(|(_, img)| img);
        if let (Some(prev), Some(cur)) = (&prev_picker_crop, &cur_crop) {
            let diff = mean_crop_diff(prev, cur);
            if diff < 6.0 {
                tracing::info!("request: picker reached end of scroll at page {} (diff={:.2})", page, diff);
                break;
            }
            tracing::debug!("request: picker page {} scroll diff={:.2}", page, diff);
        }
        prev_picker_crop = cur_crop;

        if page + 1 < MAX_PICKER_PAGES {
            let (sx, sy, ex, ey, dur) = roi.edit_picker_swipe;
            tracing::info!("request: swiping picker page {} -> {} via click_drag ({},{})->({},{}) {}ms", page, page + 1, sx, sy, ex, ey, dur);
            click_drag(bot, sx, sy, ex, ey, dur).await;
            crate::control::sleep_control(Duration::from_millis(750)).await?;
        }
    }

    let missing_units: Vec<(String, u32)> = needed
        .into_iter()
        .filter(|(_, _, rem)| *rem > 0)
        .map(|(n, _, rem)| (n, rem))
        .collect();
    if !missing_units.is_empty() {
        tracing::warn!(
            "request: some requested units could not be matched/input in picker: {:?}",
            missing_units
        );
    }

    // 5. Confirm back to Main popup, capture final screenshot, Send, and alert Discord if filler was added.
    let Some(ref confirm_t) = tset.confirm_btn else {
        anyhow::bail!("request: missing template confirm_request_btn.png");
    };
    let s_end = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let Some(conf_hit) = matcher.find_best_region(&s_end, confirm_t, roi.edit_confirm_btn_rect) else {
        anyhow::bail!("request: confirm_request_btn not found after edit");
    };
    let (cx, cy) = conf_hit.center();
    tracing::info!("request: confirming edited request at ({}, {}) conf={:.2}", cx, cy, conf_hit.confidence);
    tap(&*bot.emulator, cx, cy).await?;

    let mut main_screen_final = None;
    for _ in 0..12 {
        crate::control::sleep_control(Duration::from_millis(250)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_request_popup_mode(&s, &roi, &tset, min_conf) == Some(RequestPopupMode::Main) {
            main_screen_final = Some(s);
            break;
        }
    }

    if plan.has_filler() {
        send_filler_discord_alert(bot, &caps, &plan.filler_added, main_screen_final.as_ref());
    }

    if send_after_edit && main_screen_final.is_some() {
        tracing::info!("request: tapping Send at {:?}", roi.send_request_click_rect);
        tap_rect_center(&*bot.emulator, roi.send_request_click_rect).await?;
        crate::control::sleep_control(Duration::from_millis(600)).await?;
    }

    Ok(RequestExecutionOutcome::EditedAndSent {
        filler_added: plan.filler_added,
        missing_units,
        caps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_request_qty_handles_suffix_and_prefix_x() {
        assert_eq!(parse_request_qty_str("5x"), Some(5));
        assert_eq!(parse_request_qty_str("12X"), Some(12));
        assert_eq!(parse_request_qty_str("x6"), Some(6));
        assert_eq!(parse_request_qty_str("1"), Some(1));
        assert_eq!(parse_request_qty_str("x"), None);
    }
    #[test]
    fn housing_space_covers_all_known_units() {
        for &u in KNOWN_DONATE_TROOPS {
            assert!(unit_housing_space(u).is_some(), "missing troop space: {}", u);
            assert_eq!(unit_category(u), Some(UnitCategory::Troop));
        }
        for &u in KNOWN_DONATE_SPELLS {
            assert!(unit_housing_space(u).is_some(), "missing spell space: {}", u);
            assert_eq!(unit_category(u), Some(UnitCategory::Spell));
        }
        for &u in KNOWN_DONATE_SIEGES {
            assert!(unit_housing_space(u).is_some(), "missing siege space: {}", u);
            assert_eq!(unit_category(u), Some(UnitCategory::Siege));
        }
        assert_eq!(unit_housing_space("Ball"), Some(5));
        assert_eq!(unit_housing_space("EDrag"), Some(30));
        assert_eq!(unit_housing_space("Thrower"), Some(16));
        assert_eq!(unit_housing_space("Furnace"), Some(18));
        assert_eq!(unit_housing_space("MeteorGolem"), Some(40));
        assert_eq!(unit_housing_space("RuinWitch"), Some(26));
        assert_eq!(unit_housing_space("RageSpell"), Some(2));
        assert_eq!(unit_housing_space("CloneSpell"), Some(3));
    }

    #[test]
    fn parse_request_troops_handles_counts_and_aliases() {
        let raw = vec![
            "Balloon:4".to_string(),
            "dragon:1".to_string(),
            "rspell".to_string(),
            "unknown_unit:2".to_string(),
        ];
        let (specs, invalid) = parse_request_troops(&raw);
        assert_eq!(invalid, vec!["unknown_unit:2".to_string()]);
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].name, "Balloon");
        assert_eq!(specs[0].count, Some(4));
        assert_eq!(specs[0].housing_space, 5);
        assert_eq!(specs[1].name, "Dragon");
        assert_eq!(specs[1].count, Some(1));
        assert_eq!(specs[2].name, "RageSpell");
        assert_eq!(specs[2].count, None);
        assert_eq!(specs[2].category, UnitCategory::Spell);
    }

    #[test]
    fn plan_adds_option_a_filler_and_preferred_siege_when_cc_grows() {
        // User config covers 35 troop space + 2 spell space, no siege.
        // Actual CC upgraded to 50 troop, 3 spell, 2 siege.
        let (specs, _) = parse_request_troops(&[
            "Dragon:1".to_string(),
            "Balloon:3".to_string(),
            "RageSpell:1".to_string(),
        ]);
        let caps = CcCapacities {
            troops: Some(CapacityProgress { current: 50, max: 50 }),
            spells: Some(CapacityProgress { current: 3, max: 3 }),
            siege: Some(CapacityProgress { current: 2, max: 2 }),
        };

        let plan = build_target_request_plan(&specs, &caps, "BattleBlimp", &[]);
        // 50 - 35 = 15 extra troop -> repeats Balloon (5) -> +3 Balloon => total 6 Balloon
        assert_eq!(plan.extra_capacity_troops, 15);
        assert_eq!(plan.extra_capacity_spells, 1);
        assert_eq!(plan.extra_capacity_siege, 2);
        assert_eq!(
            plan.troop_targets,
            vec![("Dragon".to_string(), 1), ("Balloon".to_string(), 6)]
        );
        // 3 - 2 = 1 extra spell -> RageSpell doesn't fit (2), falls back to FreezeSpell (1)
        assert_eq!(
            plan.spell_targets,
            vec![("RageSpell".to_string(), 1), ("FreezeSpell".to_string(), 1)]
        );
        // preferred_siege active -> BattleBlimp:2
        assert_eq!(plan.siege_targets, vec![("BattleBlimp".to_string(), 2)]);
        assert!(plan.has_filler());
    }

    #[test]
    fn plan_uses_easy_5space_and_small_filler_plus_wallwrecker_default() {
        // Config only has Dragon:1 (20), CC is 43 -> leftover 23.
        // Dragon (20) repeats once (20), leaving 3 -> Wizard (4) too big -> Minion (2) + Archer (1).
        // Empty preferred_siege -> WallWrecker.
        let (specs, _) = parse_request_troops(&["Dragon:1".to_string()]);
        let caps = CcCapacities {
            troops: Some(CapacityProgress { current: 43, max: 43 }),
            spells: None,
            siege: Some(CapacityProgress { current: 1, max: 1 }),
        };
        let plan = build_target_request_plan(&specs, &caps, "", &[]);
        assert_eq!(
            plan.troop_targets,
            vec![
                ("Dragon".to_string(), 2),
                ("Minion".to_string(), 1),
                ("Archer".to_string(), 1),
            ]
        );
        assert_eq!(plan.siege_targets, vec![("WallWrecker".to_string(), 1)]);
    }

    #[test]
    fn matching_checks_exact_units_and_full_capacity() {
        let (specs, _) = parse_request_troops(&[
            "Wizard:5".to_string(),
            "Giant:6".to_string(),
            "Balloon:1".to_string(),
            "LightningSpell:3".to_string(),
            "BattleBlimp:1".to_string(),
        ]);
        let caps = CcCapacities {
            troops: Some(CapacityProgress { current: 55, max: 55 }),
            spells: Some(CapacityProgress { current: 3, max: 3 }),
            siege: Some(CapacityProgress { current: 1, max: 1 }),
        };
        let plan = build_target_request_plan(&specs, &caps, "", &[]);

        let mk = |name: &str, category: UnitCategory, count: u32| CurrentRequestSlot {
            name: name.to_string(),
            category,
            count,
            removable: true,
            slot_rect: (0, 0, 0, 0),
            remove_btn_center: None,
        };
        let current = vec![
            mk("Wizard", UnitCategory::Troop, 5),
            mk("Giant", UnitCategory::Troop, 6),
            mk("Balloon", UnitCategory::Troop, 1),
            mk("LightningSpell", UnitCategory::Spell, 3),
            mk("BattleBlimp", UnitCategory::Siege, 1),
        ];
        assert!(is_current_request_matching(&current, &caps, &plan));

        let not_full = CcCapacities {
            troops: Some(CapacityProgress { current: 50, max: 55 }),
            ..caps
        };
        assert!(!is_current_request_matching(&current, &not_full, &plan));
    }
}