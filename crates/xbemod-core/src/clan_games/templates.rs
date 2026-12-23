//! Pure helpers for Clan Games multi-image template stems, OCR parsing, and tile sorting.

/// Extract the canonical challenge ID from a template filename stem.
///
/// Multiple image variants can map to the same logical challenge ID by adding
/// an underscore suffix (for example `D-Laboratory_lv11` or `D-Laboratory_0_91`
/// both resolve to `D-Laboratory`).
pub fn challenge_id_from_template_stem(stem: &str) -> &str {
    stem.split('_').next().unwrap_or(stem)
}

/// Parse a Clan Games score string such as `"4200/10000"` or `"4200#10000"`.
pub fn parse_cg_score_pair(raw: &str) -> Option<(u32, u32)> {
    let cleaned = raw
        .trim()
        .replace('#', "/")
        .replace(' ', "")
        .replace(',', "")
        .replace('.', "");
    let (left, right) = cleaned.split_once('/')?;
    let score: u32 = left.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().ok()?;
    let limit: u32 = right.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().ok()?;
    if limit == 0 || score > limit {
        return None;
    }
    Some((score, limit))
}

/// Parse a Clan Games remaining-time OCR string (e.g. `"3d 5h"`, `"12h 30m"`, `"45m"`)
/// into total minutes.
pub fn parse_cg_remaining_minutes(raw: &str) -> Option<u32> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let mut num_buf = String::new();
    let mut total_mins: u32 = 0;
    let mut found_any = false;

    for ch in s.chars() {
        if ch.is_ascii_digit() {
            num_buf.push(ch);
        } else if !num_buf.is_empty() {
            let val: u32 = num_buf.parse().ok()?;
            num_buf.clear();
            match ch {
                'd' => {
                    total_mins = total_mins.saturating_add(val.saturating_mul(1440));
                    found_any = true;
                }
                'h' => {
                    total_mins = total_mins.saturating_add(val.saturating_mul(60));
                    found_any = true;
                }
                'm' => {
                    total_mins = total_mins.saturating_add(val);
                    found_any = true;
                }
                's' => {
                    found_any = true;
                }
                _ => {}
            }
        }
    }

    if found_any {
        Some(total_mins)
    } else {
        None
    }
}

/// One matched Clan Games challenge tile discovered on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CgTileCandidate {
    /// Logical challenge ID (e.g. `D-Laboratory`, `BBB-StarM`).
    pub id: String,
    /// Specific matched template stem (used to re-verify the tile before clicking).
    pub template_stem: String,
    /// Tile click coordinate (1080x760).
    pub x: i32,
    pub y: i32,
    /// Point value OCR'd from the tile.
    pub score: u32,
    /// Whether this tile belongs to Builder Base.
    pub is_bb: bool,
}

/// Sort candidates by highest score first (ties keep deterministic top-left order).
pub fn sort_candidates_by_score_desc(candidates: &mut [CgTileCandidate]) {
    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.y.cmp(&b.y))
            .then_with(|| a.x.cmp(&b.x))
    });
}


/// Summary of `.png` template files currently present under `assets/templates/clan_games/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CgTemplateCounts {
    pub ui_pngs: usize,
    pub challenge_pngs: usize,
    pub unique_challenge_ids: usize,
    pub reward_pngs: usize,
}

/// Count `.png` templates inside `ui/`, `challenges/`, and `rewards/` under `root`.
pub fn scan_cg_template_counts(root: &std::path::Path) -> CgTemplateCounts {
    use std::collections::HashSet;

    fn count_pngs(dir: &std::path::Path) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut stems = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
            {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    stems.push(stem.to_string());
                }
            }
        }
        stems
    }

    let ui_pngs = count_pngs(&root.join("ui")).len();
    let ch_stems = count_pngs(&root.join("challenges"));
    let unique_ids: HashSet<&str> = ch_stems
        .iter()
        .map(|s| challenge_id_from_template_stem(s))
        .collect();
    let reward_pngs = count_pngs(&root.join("rewards")).len();

    CgTemplateCounts {
        ui_pngs,
        challenge_pngs: ch_stems.len(),
        unique_challenge_ids: unique_ids.len(),
        reward_pngs,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_image_stems_map_to_canonical_id() {
        assert_eq!(challenge_id_from_template_stem("D-Laboratory_lv11"), "D-Laboratory");
        assert_eq!(challenge_id_from_template_stem("D-Laboratory_0_91"), "D-Laboratory");
        assert_eq!(challenge_id_from_template_stem("B-StarC"), "B-StarC");
        assert_eq!(challenge_id_from_template_stem("BBB-StarM_v2"), "BBB-StarM");
    }

    #[test]
    fn parse_score_handles_ocr_variants() {
        assert_eq!(parse_cg_score_pair("4200/10000"), Some((4200, 10000)));
        assert_eq!(parse_cg_score_pair("4200 # 4000"), None);
        assert_eq!(parse_cg_score_pair("3,500#4,000"), Some((3500, 4000)));
        assert_eq!(parse_cg_score_pair("10000/10000"), Some((10000, 10000)));
        assert_eq!(parse_cg_score_pair("bad"), None);
    }

    #[test]
    fn parse_remaining_time_to_minutes() {
        assert_eq!(parse_cg_remaining_minutes("3d 5h"), Some(3 * 1440 + 5 * 60));
        assert_eq!(parse_cg_remaining_minutes("12h30m"), Some(12 * 60 + 30));
        assert_eq!(parse_cg_remaining_minutes("45m"), Some(45));
        assert_eq!(parse_cg_remaining_minutes("2d"), Some(2880));
        assert_eq!(parse_cg_remaining_minutes(""), None);
    }

    #[test]
    fn sort_picks_highest_score_first() {
        let mut items = vec![
            CgTileCandidate { id: "L-GoldGrab".into(), template_stem: "L-GoldGrab_0".into(), x: 400, y: 200, score: 150, is_bb: false },
            CgTileCandidate { id: "B-StarC".into(), template_stem: "B-StarC_0".into(), x: 500, y: 200, score: 600, is_bb: false },
            CgTileCandidate { id: "BBB-StarM".into(), template_stem: "BBB-StarM_0".into(), x: 300, y: 200, score: 600, is_bb: true },
        ];
        sort_candidates_by_score_desc(&mut items);
        assert_eq!(items[0].id, "BBB-StarM");
        assert_eq!(items[1].id, "B-StarC");
        assert_eq!(items[2].id, "L-GoldGrab");
    }
}