use crate::ocr_tab::{OcrPreprocess, OcrState};
use crate::roi_tab::RoiState;
use crate::scanner_tab::ScannerState;
use crate::scenery_tab::{CalibStep, SceneryState};
use xbemod_core::village::objects::{STONE_REGION, TREE_REGION};
use xbemod_core::village::scenery::expand_diamond_tiles;
use xbemod_vision::Image;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioMode {
    Scenery,
    Roi,
    Scanner,
    Ocr,
}

pub struct CanvasState {
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub show_grid: bool,
    pub hover_px: Option<(i32, i32)>,
    pub hover_rgb: Option<[u8; 3]>,
    pub drag_roi_start: Option<(i32, i32)>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            show_grid: true,
            hover_px: None,
            hover_rgb: None,
            drag_roi_start: None,
        }
    }
}

impl CanvasState {
    pub fn fit_to_rect(&mut self, avail: egui::Vec2, img_w: f32, img_h: f32) {
        if img_w <= 0.0 || img_h <= 0.0 {
            return;
        }
        let z = (avail.x / img_w).min(avail.y / img_h).clamp(0.4, 1.0);
        self.zoom = z;
        self.pan = egui::Vec2::new(
            ((avail.x - img_w * z) * 0.5).max(0.0),
            ((avail.y - img_h * z) * 0.5).max(0.0),
        );
    }

    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&egui::TextureHandle>,
        img: Option<&Image>,
        mode: StudioMode,
        scenery: &mut SceneryState,
        roi: &mut RoiState,
        scanner: &ScannerState,
        ocr: &mut OcrState,
    ) {
        let avail = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(avail, egui::Sense::click_and_drag());
        let painter = ui.painter_at(avail);
        painter.rect_filled(avail, 0.0, egui::Color32::from_rgb(14, 16, 20));

        let (Some(tex), Some(src)) = (tex, img) else {
            painter.text(
                avail.center(),
                egui::Align2::CENTER_CENTER,
                "Capture from MuMu/BlueStacks or Load PNG (1080x760)",
                egui::FontId::proportional(16.0),
                egui::Color32::from_rgb(145, 155, 175),
            );
            return;
        };

        let img_w = src.width() as f32;
        let img_h = src.height() as f32;

        // Scroll wheel zoom centered around cursor (use raw_scroll_delta so 1 notch = 1 step)
        if response.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let step = (scroll / 60.0).clamp(-1.0, 1.0);
                let factor = 1.12_f32.powf(step);
                let old_zoom = self.zoom;
                let new_zoom = (old_zoom * factor).clamp(0.4, 16.0);
                if (new_zoom - old_zoom).abs() > 1e-4 {
                    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                        let local = pos - avail.min;
                        let img_pt = (local - self.pan) / old_zoom;
                        self.zoom = new_zoom;
                        self.pan = local - img_pt * new_zoom;
                    } else {
                        self.zoom = new_zoom;
                    }
                }
            }
        }

        // Pan with middle drag, right drag, or Space + primary drag
        let space_down = ui.input(|i| i.key_down(egui::Key::Space));
        let pan_drag = response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
            || (space_down && response.dragged_by(egui::PointerButton::Primary));
        if pan_drag {
            self.pan += response.drag_delta();
        }

        let origin = avail.min + self.pan;
        let img_rect = egui::Rect::from_min_size(origin, egui::vec2(img_w * self.zoom, img_h * self.zoom));

        painter.image(
            tex.id(),
            img_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );

        // Hover pixel telemetry & crosshair cursor
        self.hover_px = None;
        self.hover_rgb = None;
        if let Some(pos) = response.hover_pos() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            let ix = ((pos.x - origin.x) / self.zoom).floor() as i32;
            let iy = ((pos.y - origin.y) / self.zoom).floor() as i32;
            if ix >= 0 && iy >= 0 && ix < src.width() as i32 && iy < src.height() as i32 {
                self.hover_px = Some((ix, iy));
                let p = src.get_pixel(ix as u32, iy as u32).0;
                self.hover_rgb = Some([p[0], p[1], p[2]]);
            }
        }

        // Pixel grid at high zoom
        if self.show_grid && self.zoom >= 5.0 {
            let x0 = ((avail.left() - origin.x) / self.zoom).floor().max(0.0) as i32;
            let x1 = ((avail.right() - origin.x) / self.zoom).ceil().min(img_w) as i32;
            let y0 = ((avail.top() - origin.y) / self.zoom).floor().max(0.0) as i32;
            let y1 = ((avail.bottom() - origin.y) / self.zoom).ceil().min(img_h) as i32;
            let grid_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 26));
            for gx in x0..=x1 {
                let sx = origin.x + (gx as f32) * self.zoom;
                painter.line_segment(
                    [egui::pos2(sx, avail.top()), egui::pos2(sx, avail.bottom())],
                    grid_stroke,
                );
            }
            for gy in y0..=y1 {
                let sy = origin.y + (gy as f32) * self.zoom;
                painter.line_segment(
                    [egui::pos2(avail.left(), sy), egui::pos2(avail.right(), sy)],
                    grid_stroke,
                );
            }
        }

        let to_screen = |x: f32, y: f32| egui::pos2(origin.x + x * self.zoom, origin.y + y * self.zoom);
        let to_screen_rect = |rx: i32, ry: i32, rw: u32, rh: u32| {
            egui::Rect::from_min_max(
                to_screen(rx as f32, ry as f32),
                to_screen((rx + rw as i32) as f32, (ry + rh as i32) as f32),
            )
        };

        // Primary interaction (click or drag ROI) when not holding Space
        if !space_down {
            match mode {
                StudioMode::Scenery => {
                    if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some((ix, iy)) = self.hover_px {
                            scenery.handle_canvas_click(ix, iy);
                        }
                    }
                }
                StudioMode::Roi => {
                    if !roi.fixed_crop_enabled {
                        if response.drag_started_by(egui::PointerButton::Primary) {
                            if let Some((ix, iy)) = self.hover_px {
                                self.drag_roi_start = Some((ix, iy));
                            }
                        }
                        if response.dragged_by(egui::PointerButton::Primary) {
                            if let (Some((sx, sy)), Some(pos)) = (self.drag_roi_start, response.interact_pointer_pos()) {
                                let ex = ((pos.x - origin.x) / self.zoom).floor().clamp(0.0, img_w - 1.0) as i32;
                                let ey = ((pos.y - origin.y) / self.zoom).floor().clamp(0.0, img_h - 1.0) as i32;
                                let x0 = sx.min(ex);
                                let y0 = sy.min(ey);
                                let w = (sx.max(ex) - x0 + 1).max(1) as u32;
                                let h = (sy.max(ey) - y0 + 1).max(1) as u32;
                                roi.roi = (x0, y0, w, h);
                                roi.preview_dirty = true;
                            }
                        }
                        if response.drag_stopped() {
                            self.drag_roi_start = None;
                        }
                    } else {
                        self.drag_roi_start = None;
                    }
                    if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some((ix, iy)) = self.hover_px {
                            if roi.fixed_crop_enabled {
                                roi.apply_fixed_crop_at(ix, iy, src.width() as i32, src.height() as i32);
                            }
                            roi.picked_px = Some((ix, iy));
                            let p = src.get_pixel(ix as u32, iy as u32).0;
                            roi.picked_rgb = [p[0], p[1], p[2]];
                            roi.preview_dirty = true;
                        }
                    }
                }
                StudioMode::Scanner => {}
                StudioMode::Ocr => {
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        if let Some((ix, iy)) = self.hover_px {
                            self.drag_roi_start = Some((ix, iy));
                        }
                    }
                    if response.dragged_by(egui::PointerButton::Primary) {
                        if let (Some((sx, sy)), Some(pos)) = (self.drag_roi_start, response.interact_pointer_pos()) {
                            let ex = ((pos.x - origin.x) / self.zoom).floor().clamp(0.0, img_w - 1.0) as i32;
                            let ey = ((pos.y - origin.y) / self.zoom).floor().clamp(0.0, img_h - 1.0) as i32;
                            let x0 = sx.min(ex);
                            let y0 = sy.min(ey);
                            let w = (sx.max(ex) - x0 + 1).max(1) as u32;
                            let h = (sy.max(ey) - y0 + 1).max(1) as u32;
                            ocr.roi = (x0, y0, w, h);
                            ocr.preview_dirty = true;
                        }
                    }
                    if response.drag_stopped() {
                        self.drag_roi_start = None;
                    }
                    if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some((ix, iy)) = self.hover_px {
                            ocr.picked_px = Some((ix, iy));
                            let p = src.get_pixel(ix as u32, iy as u32).0;
                            ocr.target_rgb = [p[0], p[1], p[2]];
                            ocr.preview_dirty = true;
                        }
                    }
                }
            }
        }

        // Draw overlays per mode
        match mode {
            StudioMode::Scenery => {
                // STONE_REGION & TREE_REGION
                let sr = to_screen_rect(
                    STONE_REGION.0,
                    STONE_REGION.1,
                    (STONE_REGION.2 - STONE_REGION.0) as u32,
                    (STONE_REGION.3 - STONE_REGION.1) as u32,
                );
                painter.rect_stroke(
                    sr,
                    0.0,
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 80, 80, 140)),
                );
                let tr = to_screen_rect(
                    TREE_REGION.0,
                    TREE_REGION.1,
                    (TREE_REGION.2 - TREE_REGION.0) as u32,
                    (TREE_REGION.3 - TREE_REGION.1) as u32,
                );
                painter.rect_stroke(
                    tr,
                    0.0,
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(80, 180, 255, 140)),
                );

                if let Some((sx, sy)) = scenery.stone {
                    let x0 = sx - (scenery.stone_w as i32) / 2;
                    let y0 = sy - (scenery.stone_h as i32) / 2;
                    let r = to_screen_rect(x0, y0, scenery.stone_w, scenery.stone_h);
                    painter.rect_stroke(r, 0.0, egui::Stroke::new(2.0_f32, egui::Color32::RED));
                    let c = to_screen(sx as f32 + 0.5, sy as f32 + 0.5);
                    painter.line_segment([c - egui::vec2(10.0, 0.0), c + egui::vec2(10.0, 0.0)], egui::Stroke::new(1.5_f32, egui::Color32::RED));
                    painter.line_segment([c - egui::vec2(0.0, 10.0), c + egui::vec2(0.0, 10.0)], egui::Stroke::new(1.5_f32, egui::Color32::RED));
                }
                if let Some((tx, ty)) = scenery.tree {
                    let x0 = tx - (scenery.tree_w as i32) / 2;
                    let y0 = ty - (scenery.tree_h as i32) / 2;
                    let r = to_screen_rect(x0, y0, scenery.tree_w, scenery.tree_h);
                    let blue = egui::Color32::from_rgb(0, 191, 255);
                    painter.rect_stroke(r, 0.0, egui::Stroke::new(2.0_f32, blue));
                    let c = to_screen(tx as f32 + 0.5, ty as f32 + 0.5);
                    painter.line_segment([c - egui::vec2(10.0, 0.0), c + egui::vec2(10.0, 0.0)], egui::Stroke::new(1.5_f32, blue));
                    painter.line_segment([c - egui::vec2(0.0, 10.0), c + egui::vec2(0.0, 10.0)], egui::Stroke::new(1.5_f32, blue));
                }
                if let (Some((sx, sy)), Some((tx, ty))) = (scenery.stone, scenery.tree) {
                    painter.line_segment(
                        [to_screen(sx as f32 + 0.5, sy as f32 + 0.5), to_screen(tx as f32 + 0.5, ty as f32 + 0.5)],
                        egui::Stroke::new(1.5_f32, egui::Color32::GOLD),
                    );
                }
                if let Some((dl, dr, dt, db)) = scenery.diamond() {
                    let exp = expand_diamond_tiles((dl, dr, dt, db), 1.5);
                    draw_diamond_overlay(&painter, &to_screen, exp, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(150, 200, 255)));
                    draw_diamond_overlay(&painter, &to_screen, (dl, dr, dt, db), egui::Stroke::new(2.0_f32, egui::Color32::GREEN));
                }

                if let Some(ref vs) = scenery.last_vision {
                    let is_fallback = vs.scenery == "DS_FALLBACK";
                    if let Some((dl, dr, dt, db)) = vs.diamond {
                        if is_fallback {
                            let fb_col = egui::Color32::from_rgb(255, 90, 90);
                            draw_diamond_overlay(&painter, &to_screen, (dl, dr, dt, db), egui::Stroke::new(2.0_f32, fb_col));
                            let top_pt = to_screen(((dl + dr) as f32) * 0.5, dt as f32) - egui::vec2(70.0, 18.0);
                            draw_label_badge(&painter, top_pt, "VISION: DS_FALLBACK (stone < 0.85)".to_string(), fb_col);
                        } else {
                            let exp = expand_diamond_tiles((dl, dr, dt, db), 1.5);
                            draw_diamond_overlay(
                                &painter,
                                &to_screen,
                                exp,
                                egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(0, 255, 255, 200)),
                            );
                            let inner_col = egui::Color32::from_rgb(255, 180, 0);
                            draw_diamond_overlay(&painter, &to_screen, (dl, dr, dt, db), egui::Stroke::new(2.0_f32, inner_col));
                            let top_pt = to_screen(((dl + dr) as f32) * 0.5, dt as f32) - egui::vec2(90.0, 18.0);
                            draw_label_badge(
                                &painter,
                                top_pt,
                                format!("VISION {} | size={:.1} zoom={:.3}", vs.scenery, vs.size, vs.zoom),
                                inner_col,
                            );
                        }
                    }

                    if !is_fallback {
                        let stone_col = egui::Color32::from_rgb(255, 0, 255);
                        let sc = to_screen(vs.stone.x as f32 + 0.5, vs.stone.y as f32 + 0.5);
                        let sr_box = to_screen_rect(vs.stone.x - 12, vs.stone.y - 12, 24, 24);
                        painter.rect_stroke(sr_box, 0.0, egui::Stroke::new(2.0_f32, stone_col));
                        painter.circle_stroke(sc, 6.0, egui::Stroke::new(1.5_f32, stone_col));
                        draw_label_badge(
                            &painter,
                            sr_box.min - egui::vec2(0.0, 16.0),
                            format!("VIS STONE {} {:.2}", vs.scenery, vs.stone.confidence),
                            stone_col,
                        );

                        if !vs.tree.template.is_empty() {
                            let tree_col = egui::Color32::from_rgb(255, 255, 0);
                            let tc = to_screen(vs.tree.x as f32 + 0.5, vs.tree.y as f32 + 0.5);
                            let tr_box = to_screen_rect(vs.tree.x - 12, vs.tree.y - 12, 24, 24);
                            painter.rect_stroke(tr_box, 0.0, egui::Stroke::new(2.0_f32, tree_col));
                            painter.circle_stroke(tc, 6.0, egui::Stroke::new(1.5_f32, tree_col));
                            painter.line_segment(
                                [sc, tc],
                                egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 0, 180)),
                            );
                            draw_label_badge(
                                &painter,
                                tr_box.min - egui::vec2(0.0, 16.0),
                                format!("VIS TREE {:.2}", vs.tree.confidence),
                                tree_col,
                            );
                        }
                    }
                }

                // Live hover ghost marker for active step
                if !space_down {
                    if let Some((hx, hy)) = self.hover_px {
                        let hc = to_screen(hx as f32 + 0.5, hy as f32 + 0.5);
                        match scenery.step {
                            CalibStep::Stone => {
                                let x0 = hx - (scenery.stone_w as i32) / 2;
                                let y0 = hy - (scenery.stone_h as i32) / 2;
                                let r = to_screen_rect(x0, y0, scenery.stone_w, scenery.stone_h);
                                let col = egui::Color32::from_rgba_unmultiplied(255, 90, 90, 185);
                                painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5_f32, col));
                                painter.line_segment([hc - egui::vec2(14.0, 0.0), hc + egui::vec2(14.0, 0.0)], egui::Stroke::new(1.0_f32, col));
                                painter.line_segment([hc - egui::vec2(0.0, 14.0), hc + egui::vec2(0.0, 14.0)], egui::Stroke::new(1.0_f32, col));
                            }
                            CalibStep::Tree => {
                                let x0 = hx - (scenery.tree_w as i32) / 2;
                                let y0 = hy - (scenery.tree_h as i32) / 2;
                                let r = to_screen_rect(x0, y0, scenery.tree_w, scenery.tree_h);
                                let col = egui::Color32::from_rgba_unmultiplied(80, 200, 255, 185);
                                painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5_f32, col));
                                painter.line_segment([hc - egui::vec2(14.0, 0.0), hc + egui::vec2(14.0, 0.0)], egui::Stroke::new(1.0_f32, col));
                                painter.line_segment([hc - egui::vec2(0.0, 14.0), hc + egui::vec2(0.0, 14.0)], egui::Stroke::new(1.0_f32, col));
                            }
                            CalibStep::DiamondTop | CalibStep::DiamondBottom => {
                                let col = egui::Color32::from_rgba_unmultiplied(120, 255, 120, 150);
                                painter.line_segment([egui::pos2(avail.left(), hc.y), egui::pos2(avail.right(), hc.y)], egui::Stroke::new(1.0_f32, col));
                                painter.line_segment([hc - egui::vec2(0.0, 14.0), hc + egui::vec2(0.0, 14.0)], egui::Stroke::new(1.5_f32, col));
                                painter.circle_stroke(hc, 4.0, egui::Stroke::new(1.5_f32, col));
                            }
                            CalibStep::DiamondLeft | CalibStep::DiamondRight => {
                                let col = egui::Color32::from_rgba_unmultiplied(120, 255, 120, 150);
                                painter.line_segment([egui::pos2(hc.x, avail.top()), egui::pos2(hc.x, avail.bottom())], egui::Stroke::new(1.0_f32, col));
                                painter.line_segment([hc - egui::vec2(14.0, 0.0), hc + egui::vec2(14.0, 0.0)], egui::Stroke::new(1.5_f32, col));
                                painter.circle_stroke(hc, 4.0, egui::Stroke::new(1.5_f32, col));
                            }
                        }

                        // Preview ghost diamond when 3 other diamond edges are already set
                        let preview_d = match scenery.step {
                            CalibStep::DiamondTop => match (scenery.d_left, scenery.d_right, scenery.d_bottom) {
                                (Some(l), Some(r), Some(b)) => Some((l, r, hy, b)),
                                _ => None,
                            },
                            CalibStep::DiamondRight => match (scenery.d_left, scenery.d_top, scenery.d_bottom) {
                                (Some(l), Some(t), Some(b)) => Some((l, hx, t, b)),
                                _ => None,
                            },
                            CalibStep::DiamondBottom => match (scenery.d_left, scenery.d_right, scenery.d_top) {
                                (Some(l), Some(r), Some(t)) => Some((l, r, t, hy)),
                                _ => None,
                            },
                            CalibStep::DiamondLeft => match (scenery.d_right, scenery.d_top, scenery.d_bottom) {
                                (Some(r), Some(t), Some(b)) => Some((hx, r, t, b)),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(pd) = preview_d {
                            draw_diamond_overlay(
                                &painter,
                                &to_screen,
                                pd,
                                egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(120, 255, 120, 140)),
                            );
                        }
                    }
                }
            }
            StudioMode::Roi => {
                if !space_down {
                    if let Some((hx, hy)) = self.hover_px {
                        let hc = to_screen(hx as f32 + 0.5, hy as f32 + 0.5);
                        let col = egui::Color32::from_rgba_unmultiplied(255, 255, 120, 130);
                        painter.line_segment([hc - egui::vec2(12.0, 0.0), hc + egui::vec2(12.0, 0.0)], egui::Stroke::new(1.0_f32, col));
                        painter.line_segment([hc - egui::vec2(0.0, 12.0), hc + egui::vec2(0.0, 12.0)], egui::Stroke::new(1.0_f32, col));
                        if roi.fixed_crop_enabled {
                            let fw = roi.fixed_crop_w.max(1);
                            let fh = roi.fixed_crop_h.max(1);
                            let fx0 = (hx - (fw as i32) / 2).clamp(0, (src.width() as i32 - 1).max(0));
                            let fy0 = (hy - (fh as i32) / 2).clamp(0, (src.height() as i32 - 1).max(0));
                            let fwc = fw.min((src.width() as i32 - fx0).max(1) as u32);
                            let fhc = fh.min((src.height() as i32 - fy0).max(1) as u32);
                            let pr = to_screen_rect(fx0, fy0, fwc, fhc);
                            let prev_col = egui::Color32::from_rgba_unmultiplied(255, 220, 60, 210);
                            painter.rect_stroke(pr, 0.0, egui::Stroke::new(1.5_f32, prev_col));
                            painter.text(
                                pr.min - egui::vec2(0.0, 13.0),
                                egui::Align2::LEFT_TOP,
                                format!("{}x{} ({},{})", fwc, fhc, fx0, fy0),
                                egui::FontId::monospace(10.0),
                                prev_col,
                            );
                        }
                    }
                }
                let (rx, ry, rw, rh) = roi.roi;
                let r = to_screen_rect(rx, ry, rw, rh);
                let cyan = egui::Color32::from_rgb(0, 230, 255);
                painter.rect_stroke(r, 0.0, egui::Stroke::new(2.0_f32, cyan));
                if let Some((px, py)) = roi.picked_px {
                    let c = to_screen(px as f32 + 0.5, py as f32 + 0.5);
                    painter.circle_stroke(c, 5.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(255, 165, 0)));
                }
                for m in &roi.ncc_matches {
                    let mr = to_screen_rect(m.x, m.y, m.w, m.h);
                    painter.rect_stroke(mr, 0.0, egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(80, 255, 120)));
                    painter.text(
                        mr.min - egui::vec2(0.0, 14.0),
                        egui::Align2::LEFT_TOP,
                        format!("{:.3}", m.confidence),
                        egui::FontId::monospace(11.0),
                        egui::Color32::from_rgb(80, 255, 120),
                    );
                }
                if let Some((sx, sy, sw, sh)) = roi.tmpl_search_rect {
                    if (sx, sy, sw, sh) != roi.roi {
                        let sr = to_screen_rect(sx, sy, sw, sh);
                        painter.rect_stroke(
                            sr,
                            0.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(110, 190, 255, 160)),
                        );
                    }
                }
                for h in &roi.tmpl_hits {
                    let col = egui::Color32::from_rgb(h.color[0], h.color[1], h.color[2]);
                    let mr = to_screen_rect(h.x, h.y, h.w, h.h);
                    let stroke_w = if h.is_near_miss { 1.5_f32 } else { 2.0_f32 };
                    painter.rect_stroke(mr, 0.0, egui::Stroke::new(stroke_w, col));
                    painter.circle_filled(mr.center(), 2.5, col);
                    let txt = if h.is_near_miss {
                        format!("~{} {:.2} @{:.2}", h.label, h.confidence, h.scale)
                    } else {
                        format!("{} {:.2} @{:.2}", h.label, h.confidence, h.scale)
                    };
                    let font = egui::FontId::monospace(10.5);
                    let galley = painter.layout_no_wrap(txt, font, col);
                    let lp = egui::pos2(mr.min.x, (mr.min.y - galley.size().y - 2.0).max(0.0));
                    let bg = egui::Rect::from_min_size(lp - egui::vec2(2.0, 1.0), galley.size() + egui::vec2(4.0, 2.0));
                    painter.rect_filled(bg, 2.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 190));
                    painter.galley(lp, galley, col);
                }
            }
            StudioMode::Scanner => {
                if let Some(d) = scanner.diamond {
                    draw_diamond_overlay(
                        &painter,
                        &to_screen,
                        d,
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(120, 255, 120, 160)),
                    );
                }
                for h in &scanner.hits {
                    let col = egui::Color32::from_rgb(h.color[0], h.color[1], h.color[2]);
                    let mr = to_screen_rect(h.x, h.y, h.w, h.h);
                    painter.rect_stroke(mr, 0.0, egui::Stroke::new(2.0_f32, col));
                    let lbl = if h.confidence < 0.999 {
                        format!("{} {:.2}", h.label, h.confidence)
                    } else {
                        h.label.clone()
                    };
                    painter.text(
                        mr.min - egui::vec2(0.0, 14.0),
                        egui::Align2::LEFT_TOP,
                        lbl,
                        egui::FontId::monospace(11.0),
                        col,
                    );
                }
            }
            StudioMode::Ocr => {
                if !space_down {
                    if let Some((hx, hy)) = self.hover_px {
                        let hc = to_screen(hx as f32 + 0.5, hy as f32 + 0.5);
                        let col = egui::Color32::from_rgba_unmultiplied(255, 255, 120, 130);
                        painter.line_segment([hc - egui::vec2(12.0, 0.0), hc + egui::vec2(12.0, 0.0)], egui::Stroke::new(1.0_f32, col));
                        painter.line_segment([hc - egui::vec2(0.0, 12.0), hc + egui::vec2(0.0, 12.0)], egui::Stroke::new(1.0_f32, col));
                    }
                }
                let (rx, ry, rw, rh) = ocr.roi;
                let r = to_screen_rect(rx, ry, rw, rh);
                painter.rect_stroke(r, 0.0, egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(0, 230, 255)));
                if ocr.preprocess == OcrPreprocess::TargetColor {
                    if let Some((px, py)) = ocr.picked_px {
                        let c = to_screen(px as f32 + 0.5, py as f32 + 0.5);
                        painter.circle_stroke(c, 5.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(255, 165, 0)));
                    }
                }

                for g in &ocr.glyphs {
                    let gr = to_screen_rect(g.x, g.y, g.w, g.h);
                    painter.rect_stroke(
                        gr,
                        0.0,
                        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 120, 255, 200)),
                    );
                }

                for h in &ocr.char_boxes {
                    let hr = to_screen_rect(h.x, h.y, h.w, h.h);
                    let col = if h.confidence >= 0.90 {
                        egui::Color32::from_rgb(80, 255, 120)
                    } else {
                        egui::Color32::from_rgb(255, 210, 0)
                    };
                    painter.rect_stroke(hr, 0.0, egui::Stroke::new(1.5_f32, col));
                    draw_label_badge(
                        &painter,
                        hr.min - egui::vec2(0.0, 15.0),
                        format!("{} {:.2}", h.ch, h.confidence),
                        col,
                    );
                }
            }
        }
    }
}

fn draw_diamond_overlay(
    painter: &egui::Painter,
    to_screen: &dyn Fn(f32, f32) -> egui::Pos2,
    d: (i32, i32, i32, i32),
    stroke: egui::Stroke,
) {
    let (l, r, t, b) = d;
    let mx = ((l + r) as f32) * 0.5;
    let my = ((t + b) as f32) * 0.5;
    let pts = [
        to_screen(mx, t as f32),
        to_screen(r as f32, my),
        to_screen(mx, b as f32),
        to_screen(l as f32, my),
        to_screen(mx, t as f32),
    ];
    for w in pts.windows(2) {
        painter.line_segment([w[0], w[1]], stroke);
    }
}

fn draw_label_badge(painter: &egui::Painter, pos: egui::Pos2, text: String, color: egui::Color32) {
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(11.0), color);
    let bg_rect = egui::Rect::from_min_size(pos, galley.size()).expand2(egui::vec2(4.0, 2.0));
    painter.rect_filled(bg_rect, 2.0, egui::Color32::from_rgba_unmultiplied(12, 14, 18, 210));
    painter.galley(pos, galley, color);
}