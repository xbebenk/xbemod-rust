mod canvas;
mod ocr_tab;
mod roi_tab;
mod scanner_tab;
mod scenery_tab;

use canvas::{CanvasState, StudioMode};
use ocr_tab::{OcrPreprocess, OcrState, OCR_PRESETS};
use roi_tab::{MaskMode, RoiState};
use scanner_tab::{ScanPreset, ScannerState};
use scenery_tab::{CalibStep, SceneryState};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use xbemod_vision::{Image, ScreenCapture};

#[derive(Debug, Clone)]
struct EmuTarget {
    label: String,
    serial: String,
    adb_path: PathBuf,
}

enum BgEvent {
    Instances(Vec<EmuTarget>, String),
    Captured(Result<(Image, String, u128), String>),
    OpenPngPicked(Option<PathBuf>),
    SavePngDone(Option<Result<String, String>>),
    AuditResult(String),
}

struct DevStudioApp {
    rt: tokio::runtime::Runtime,
    tx: Sender<BgEvent>,
    rx: Receiver<BgEvent>,

    mode: StudioMode,
    canvas: CanvasState,
    scenery: SceneryState,
    roi: RoiState,
    scanner: ScannerState,
    ocr: OcrState,

    current_image: Option<Image>,
    current_tex: Option<egui::TextureHandle>,
    source_label: String,

    instances: Vec<EmuTarget>,
    selected_instance: usize,
    quick_files: Vec<PathBuf>,
    selected_quick: usize,

    busy: bool,
    dialog_open: bool,
    status_log: String,
    scenery_popup_open: bool,
    scenery_jump_char: Option<char>,
}

impl DevStudioApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            rt,
            tx,
            rx,
            mode: StudioMode::Scenery,
            canvas: CanvasState::default(),
            scenery: SceneryState::default(),
            roi: RoiState::default(),
            scanner: ScannerState::default(),
            ocr: OcrState::default(),
            current_image: None,
            current_tex: None,
            source_label: "None".to_string(),
            instances: Vec::new(),
            selected_instance: 0,
            quick_files: Vec::new(),
            selected_quick: 0,
            busy: false,
            dialog_open: false,
            status_log: "Ready. Select an emulator instance to capture or open a PNG.".to_string(),
            scenery_popup_open: false,
            scenery_jump_char: None,
        };
        app.refresh_quick_files();
        app.spawn_refresh_instances();
        app
    }

    fn set_image(&mut self, ctx: &egui::Context, img: Image, label: String) {
        let ci = egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        );
        self.current_tex = Some(ctx.load_texture("studio_canvas", ci, egui::TextureOptions::NEAREST));
        self.current_image = Some(img);
        self.source_label = label;
        self.scenery.preview_dirty = true;
        self.scenery.last_vision = None;
        self.roi.preview_dirty = true;
        self.roi.clear_all_hits();
        self.ocr.preview_dirty = true;
        self.ocr.clear_results();
    }

    fn refresh_quick_files(&mut self) {
        let mut files = Vec::new();
        for dir in [
            "Logs/unknown_sceneries",
            "Logs/scenery_raw",
            "Logs/village_crops",
            "Logs/attack_crops",
        ] {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("png")) {
                        files.push(p);
                    }
                }
            }
        }
        files.sort();
        self.quick_files = files;
        if self.selected_quick >= self.quick_files.len() {
            self.selected_quick = 0;
        }
    }

    fn spawn_refresh_instances(&mut self) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let mut found: Vec<EmuTarget> = Vec::new();
            let mut notes: Vec<String> = Vec::new();

            match xbemod_emulator::detect::detect_mumu_paths("", "") {
                Ok(paths) => match xbemod_emulator::detect::list_mumu_instances(&paths).await {
                    Ok(list) => {
                        for info in list {
                            if !info.is_running {
                                continue;
                            }
                            let serial = if !info.serial.is_empty() {
                                Some(info.serial)
                            } else {
                                xbemod_emulator::detect::get_adb_serial(&paths, info.index).await
                            };
                            if let Some(serial) = serial.filter(|s| !s.is_empty()) {
                                found.push(EmuTarget {
                                    label: format!("MuMu [{}] {} ({})", info.index, info.name, serial),
                                    serial,
                                    adb_path: paths.adb.clone(),
                                });
                            }
                        }
                    }
                    Err(e) => notes.push(format!("MuMu list err: {}", e)),
                },
                Err(e) => notes.push(format!("MuMu not found: {}", e)),
            }

            if let Ok(bs_paths) = xbemod_emulator::bluestacks::detect_bluestacks_paths("", "") {
                if let Ok(list) = xbemod_emulator::bluestacks::list_bluestacks_instances(&bs_paths).await {
                    for info in list {
                        if info.is_running && !info.serial.is_empty() {
                            found.push(EmuTarget {
                                label: format!("BlueStacks [{}] {} ({})", info.index, info.name, info.serial),
                                serial: info.serial,
                                adb_path: bs_paths.adb.clone(),
                            });
                        }
                    }
                }
            }

            let msg = if found.is_empty() {
                format!("No running emulator instances detected ({})", notes.join(", "))
            } else {
                format!("Detected {} running emulator instance(s).", found.len())
            };
            let _ = tx.send(BgEvent::Instances(found, msg));
        });
    }

    fn spawn_capture(&mut self, ctx: &egui::Context) {
        let Some(target) = self.instances.get(self.selected_instance).cloned() else {
            self.status_log = "No emulator instance selected.".to_string();
            return;
        };
        self.busy = true;
        self.status_log = format!("Capturing from {}...", target.label);
        let tx = self.tx.clone();
        let rep_ctx = ctx.clone();
        self.rt.spawn(async move {
            let t0 = std::time::Instant::now();
            let mut cap = xbemod_emulator::capture::AdbMemoryCapture::new(&target.adb_path, &target.serial);
            let mut res = cap.capture(None).await;
            if res.is_err() {
                let mut cmd = xbemod_emulator::adb_command(&target.adb_path);
                let _ = cmd.arg("connect").arg(&target.serial).output().await;
                res = cap.capture(None).await;
            }
            let elapsed_ms = t0.elapsed().as_millis();
            let mapped = res
                .map(|img| (img, target.label.clone(), elapsed_ms))
                .map_err(|e| format!("Capture failed ({}, {}ms): {}", target.serial, elapsed_ms, e));
            let _ = tx.send(BgEvent::Captured(mapped));
            rep_ctx.request_repaint();
        });
    }

    fn spawn_audit_test(&mut self, ctx: &egui::Context) {
        self.busy = true;
        self.status_log = "Running cargo test scenery_templates_consistent_with_calibrated_flags...".to_string();
        let tx = self.tx.clone();
        let rep_ctx = ctx.clone();
        self.rt.spawn_blocking(move || {
            let res = std::process::Command::new("cargo")
                .args([
                    "test",
                    "-p",
                    "xbemod-core",
                    "scenery_templates_consistent_with_calibrated_flags",
                ])
                .output();
            let msg = match res {
                Ok(out) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    format!(
                        "Audit exit={:?}\n{}\n{}",
                        out.status.code(),
                        stdout.trim(),
                        stderr.trim()
                    )
                }
                Err(e) => format!("Failed to spawn cargo test: {}", e),
            };
            let _ = tx.send(BgEvent::AuditResult(msg));
            rep_ctx.request_repaint();
        });
    }

    fn load_png_file(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        match image::open(path) {
            Ok(dyn_img) => {
                let rgba = dyn_img.to_rgba8();
                let w = rgba.width();
                let h = rgba.height();
                self.set_image(ctx, rgba, path.display().to_string());
                self.status_log = format!("Loaded {} ({}x{})", path.display(), w, h);
            }
            Err(e) => {
                self.status_log = format!("Failed to open {}: {}", path.display(), e);
            }
        }
    }

    fn poll_bg(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                BgEvent::Instances(list, msg) => {
                    self.instances = list;
                    if self.selected_instance >= self.instances.len() {
                        self.selected_instance = 0;
                    }
                    self.status_log = msg;
                }
                BgEvent::OpenPngPicked(opt_path) => {
                    self.dialog_open = false;
                    if let Some(p) = opt_path {
                        self.load_png_file(ctx, &p);
                    } else {
                        self.status_log = "Open PNG cancelled.".to_string();
                    }
                }
                BgEvent::SavePngDone(opt_res) => {
                    self.dialog_open = false;
                    match opt_res {
                        Some(Ok(m)) => self.status_log = m,
                        Some(Err(e)) => self.status_log = format!("SAVE ERROR: {}", e),
                        None => self.status_log = "Save PNG cancelled.".to_string(),
                    }
                }
                BgEvent::Captured(res) => {
                    self.busy = false;
                    match res {
                        Ok((img, label, elapsed_ms)) => {
                            let w = img.width();
                            let h = img.height();
                            let _ = std::fs::create_dir_all("Logs/scenery_raw");
                            let _ = img.save("Logs/scenery_raw/last_capture.png");
                            self.set_image(ctx, img, label.clone());
                            self.refresh_quick_files();
                            let warn = if w != 1080 || h != 760 {
                                " WARNING: size is not 1080x760!"
                            } else {
                                ""
                            };
                            self.status_log = format!(
                                "Captured {}x{} in {}ms from {}.{}",
                                w, h, elapsed_ms, label, warn
                            );
                        }
                        Err(e) => self.status_log = e,
                    }
                }
                BgEvent::AuditResult(msg) => {
                    self.busy = false;
                    self.status_log = msg;
                }
            }
        }
    }

    fn handle_keyboard_nudge(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        if self.mode == StudioMode::Scenery && self.scenery_popup_open {
            let typed = ctx.input(|i| {
                i.events.iter().find_map(|ev| match ev {
                    egui::Event::Text(t) => t.chars().next().filter(|c| c.is_ascii_alphanumeric()),
                    _ => None,
                })
            });
            if let Some(ch) = typed {
                self.scenery_jump_char = Some(ch.to_ascii_uppercase());
                return;
            }
        }
        let step = if ctx.input(|i| i.modifiers.shift) { 5 } else { 1 };
        let resize = ctx.input(|i| i.modifiers.ctrl);
        let mut dx = 0i32;
        let mut dy = 0i32;
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) { dx -= step; }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) { dx += step; }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) { dy -= step; }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) { dy += step; }
        if dx != 0 || dy != 0 {
            match self.mode {
                StudioMode::Scenery => {
                    let _ = self.scenery.nudge_last(dx, dy);
                }
                StudioMode::Roi => {
                    let (w, h) = self
                        .current_image
                        .as_ref()
                        .map(|img| (img.width() as i32, img.height() as i32))
                        .unwrap_or((1080, 760));
                    self.roi.nudge_roi(dx, dy, resize, w, h);
                }
                StudioMode::Scanner => {}
                StudioMode::Ocr => {
                    let (w, h) = self
                        .current_image
                        .as_ref()
                        .map(|img| (img.width() as i32, img.height() as i32))
                        .unwrap_or((1080, 760));
                    self.ocr.nudge_roi(dx, dy, resize, w, h);
                }
            }
        }
    }

    fn spawn_save_png_dialog(&mut self, ctx: &egui::Context) {
        if self.dialog_open {
            return;
        }
        let Some(ref img) = self.current_image else {
            return;
        };
        self.roi.clamp_roi(img.width() as i32, img.height() as i32);
        let (cx, cy, cw, ch) = self.roi.roi;
        let crop = image::imageops::crop_imm(img, cx as u32, cy as u32, cw, ch).to_image();
        let default_name = self.roi.save_name.clone();
        self.dialog_open = true;
        self.status_log = "Opening save dialog...".to_string();
        let tx = self.tx.clone();
        let ctx_bg = ctx.clone();
        std::thread::spawn(move || {
            let res = save_png_dialog(&default_name).map(|p| {
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                crop.save(&p)
                    .map(|_| format!("Saved crop {}x{} -> {}", cw, ch, p.display()))
                    .map_err(|e| e.to_string())
            });
            let _ = tx.send(BgEvent::SavePngDone(res));
            ctx_bg.request_repaint();
        });
    }
}

impl eframe::App for DevStudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_bg(ctx);
        if self.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        self.handle_keyboard_nudge(ctx);
        if self.mode == StudioMode::Roi
            && self.current_image.is_some()
            && !self.dialog_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
        {
            self.spawn_save_png_dialog(ctx);
        }
        self.scenery.refresh_previews(ctx, self.current_image.as_ref(), self.canvas.hover_px);
        self.roi.refresh_mask_preview(ctx, self.current_image.as_ref());
        self.ocr.refresh_previews(ctx, self.current_image.as_ref());

        egui::TopBottomPanel::top("top_toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("xbeMod Dev Studio");
                ui.separator();

                let cur_emu = self
                    .instances
                    .get(self.selected_instance)
                    .map(|t| t.label.as_str())
                    .unwrap_or("(no running emulator)");
                egui::ComboBox::from_id_source("emu_sel")
                    .selected_text(cur_emu)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        for (i, inst) in self.instances.iter().enumerate() {
                            ui.selectable_value(&mut self.selected_instance, i, &inst.label);
                        }
                    });
                if ui.button("Refresh").clicked() {
                    self.spawn_refresh_instances();
                }
                if ui.add_enabled(!self.busy && !self.instances.is_empty(), egui::Button::new("Capture")).clicked() {
                    self.spawn_capture(ctx);
                }

                ui.separator();
                if ui.add_enabled(!self.dialog_open, egui::Button::new("Open PNG...")).clicked() {
                    self.dialog_open = true;
                    self.status_log = "Opening file dialog...".to_string();
                    let tx = self.tx.clone();
                    let ctx_bg = ctx.clone();
                    std::thread::spawn(move || {
                        let picked = pick_png_dialog();
                        let _ = tx.send(BgEvent::OpenPngPicked(picked));
                        ctx_bg.request_repaint();
                    });
                }
                if !self.quick_files.is_empty() {
                    let cur_q = self
                        .quick_files
                        .get(self.selected_quick)
                        .and_then(|p| p.to_str())
                        .unwrap_or("-");
                    egui::ComboBox::from_id_source("quick_png")
                        .selected_text(cur_q)
                        .width(210.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in self.quick_files.iter().enumerate() {
                                let txt = p.display().to_string();
                                ui.selectable_value(&mut self.selected_quick, i, txt);
                            }
                        });
                    if ui.button("Load").clicked() {
                        if let Some(p) = self.quick_files.get(self.selected_quick).cloned() {
                            self.load_png_file(ctx, &p);
                        }
                    }
                }

                ui.separator();
                for z in [1.0f32, 2.0, 4.0, 8.0] {
                    if ui.selectable_label((self.canvas.zoom - z).abs() < 0.05, format!("{}x", z as i32)).clicked() {
                        self.canvas.zoom = z;
                    }
                }
                if ui.button("Reset View").clicked() {
                    self.canvas.zoom = 1.0;
                    self.canvas.pan = egui::Vec2::ZERO;
                }
                ui.checkbox(&mut self.canvas.show_grid, "Grid>=5x");
            });
        });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let hover_txt = match (self.canvas.hover_px, self.canvas.hover_rgb) {
                    (Some((x, y)), Some([r, g, b])) => {
                        format!("Cursor: ({}, {})  RGB({}, {}, {})  #{:02X}{:02X}{:02X}", x, y, r, g, b, r, g, b)
                    }
                    _ => "Cursor: (-, -)".to_string(),
                };
                ui.monospace(hover_txt);
                ui.separator();
                ui.monospace(format!("Zoom: {:.2}x", self.canvas.zoom));
                ui.separator();
                ui.label("Pan: Right/Middle Drag | Zoom: Wheel | Nudge: Arrow (Shift=5px)");
            });
        });

        egui::SidePanel::right("right_panel")
            .resizable(true)
            .default_width(355.0)
            .min_width(310.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.mode, StudioMode::Scenery, "1. Scenery");
                    ui.selectable_value(&mut self.mode, StudioMode::Roi, "2. ROI & Template");
                    ui.selectable_value(&mut self.mode, StudioMode::Scanner, "3. Building Scanner");
                    ui.selectable_value(&mut self.mode, StudioMode::Ocr, "4. OCR Lab");
                });
                ui.separator();

                egui::ScrollArea::vertical().id_source("right_scroll").show(ui, |ui| {
                    match self.mode {
                        StudioMode::Scenery => self.draw_scenery_tab(ui),
                        StudioMode::Roi => self.draw_roi_tab(ui),
                        StudioMode::Scanner => self.draw_scanner_tab(ui),
                        StudioMode::Ocr => self.draw_ocr_tab(ui),
                    }

                    ui.separator();
                    ui.label("Log / Result:");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.status_log)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let img = self.current_image.clone();
                if ui.input(|i| i.key_pressed(egui::Key::F)) && !ctx.wants_keyboard_input() {
                    if let Some(ref im) = img {
                        self.canvas.fit_to_rect(ui.available_size(), im.width() as f32, im.height() as f32);
                    }
                }
                self.canvas.draw(
                    ui,
                    self.current_tex.as_ref(),
                    img.as_ref(),
                    self.mode,
                    &mut self.scenery,
                    &mut self.roi,
                    &self.scanner,
                    &mut self.ocr,
                );
            });
    }
}

impl DevStudioApp {
    fn draw_scenery_tab(&mut self, ui: &mut egui::Ui) {
        if ui.checkbox(&mut self.scenery.only_todo, "Show TODO (uncalibrated) only").changed() {
            let code = self.scenery.selected_entry().map(|e| e.code.clone());
            self.scenery.rebuild_filter(code.as_deref());
        }
        ui.horizontal(|ui| {
            ui.label("Search:");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.scenery.search_query)
                    .hint_text("code or name...")
                    .desired_width(185.0),
            );
            if resp.changed() {
                let code = self.scenery.selected_entry().map(|e| e.code.clone());
                self.scenery.rebuild_filter(code.as_deref());
            }
            if ui.button("Clear").clicked() {
                self.scenery.search_query.clear();
                let code = self.scenery.selected_entry().map(|e| e.code.clone());
                self.scenery.rebuild_filter(code.as_deref());
            }
        });

        // Show matching results inline immediately while typing in Search
        if !self.scenery.search_query.trim().is_empty() {
            let mut picked_code: Option<String> = None;
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::same(4.0))
                .show(ui, |ui| {
                    if self.scenery.filtered_indices.is_empty() {
                        ui.weak("No matching scenery.");
                    } else {
                        egui::ScrollArea::vertical()
                            .id_source("scenery_search_inline")
                            .max_height(150.0)
                            .show(ui, |ui| {
                                for (f_idx, &e_idx) in self.scenery.filtered_indices.iter().enumerate() {
                                    let e = &self.scenery.entries[e_idx];
                                    let tag = if e.calibrated_1080 { "OK" } else { "TODO" };
                                    let lbl = format!("{} - {} [{}]", e.code, e.name, tag);
                                    let is_sel = self.scenery.selected_filtered_idx == Some(f_idx);
                                    if ui.selectable_label(is_sel, lbl).clicked() {
                                        picked_code = Some(e.code.clone());
                                    }
                                }
                            });
                    }
                });
            if let Some(code) = picked_code {
                self.scenery.search_query.clear();
                self.scenery.rebuild_filter(Some(&code));
            }
        }

        let sel_txt = self
            .scenery
            .selected_entry()
            .map(|e| {
                let tag = if e.calibrated_1080 { "OK" } else { "TODO" };
                format!("{} - {} [{}]", e.code, e.name, tag)
            })
            .unwrap_or_else(|| "(select scenery...)".to_string());
        let mut popup_open = false;
        let jump_ch = self.scenery_jump_char.take();
        egui::ComboBox::from_id_source("scenery_combo")
            .selected_text(sel_txt)
            .width(315.0)
            .height(260.0)
            .show_ui(ui, |ui| {
                popup_open = true;
                ui.selectable_value(
                    &mut self.scenery.selected_filtered_idx,
                    None,
                    "(select scenery...)",
                );
                let mut jumped = false;
                for (f_idx, &e_idx) in self.scenery.filtered_indices.iter().enumerate() {
                    let e = &self.scenery.entries[e_idx];
                    let tag = if e.calibrated_1080 { "OK" } else { "TODO" };
                    let lbl = format!("{} - {} [{}]", e.code, e.name, tag);
                    let resp = ui.selectable_value(
                        &mut self.scenery.selected_filtered_idx,
                        Some(f_idx),
                        lbl,
                    );
                    if !jumped {
                        if let Some(ch) = jump_ch {
                            if e.code.to_ascii_uppercase().starts_with(ch) {
                                resp.scroll_to_me(Some(egui::Align::TOP));
                                self.scenery.selected_filtered_idx = Some(f_idx);
                                jumped = true;
                            }
                        }
                    }
                }
            });
        self.scenery_popup_open = popup_open;
        ui.label(format!(
            "Calibrated: {} / {}",
            self.scenery.calibrated_count(),
            self.scenery.entries.len()
        ));

        ui.separator();
        ui.strong("Click 6 Points (auto-advances, Arrows = 1px nudge)");
        for step in CalibStep::ALL {
            let val_str = match step {
                CalibStep::Stone => self.scenery.stone.map(|(x, y)| format!("({},{})", x, y)).unwrap_or_else(|| "-".into()),
                CalibStep::Tree => self.scenery.tree.map(|(x, y)| format!("({},{})", x, y)).unwrap_or_else(|| "-".into()),
                CalibStep::DiamondTop => self.scenery.d_top.map(|v| format!("y={}", v)).unwrap_or_else(|| "-".into()),
                CalibStep::DiamondRight => self.scenery.d_right.map(|v| format!("x={}", v)).unwrap_or_else(|| "-".into()),
                CalibStep::DiamondBottom => self.scenery.d_bottom.map(|v| format!("y={}", v)).unwrap_or_else(|| "-".into()),
                CalibStep::DiamondLeft => self.scenery.d_left.map(|v| format!("x={}", v)).unwrap_or_else(|| "-".into()),
            };
            ui.horizontal(|ui| {
                if ui.radio(self.scenery.step == step, step.label()).clicked() {
                    self.scenery.step = step;
                    self.scenery.last_edited = step;
                    self.scenery.preview_dirty = true;
                }
                ui.monospace(val_str);
            });
        }

        ui.horizontal(|ui| {
            if ui.button("Prefill Ref Diamond").clicked() {
                if let Some(msg) = self.scenery.prefill_ref_diamond() {
                    self.status_log = msg;
                }
            }
            if ui.button("Reset Points").clicked() {
                self.scenery.reset_points();
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let s_lbl = if self.scenery.step == CalibStep::Stone && self.canvas.hover_px.is_some() {
                    "Stone (Live)"
                } else {
                    "Stone Crop"
                };
                ui.label(s_lbl);
                if let Some(t) = &self.scenery.stone_tex {
                    ui.image(egui::load::SizedTexture::new(t.id(), egui::vec2(76.0, 76.0)));
                } else {
                    ui.allocate_space(egui::vec2(76.0, 76.0));
                }
            });
            ui.vertical(|ui| {
                let t_lbl = if self.scenery.step == CalibStep::Tree && self.canvas.hover_px.is_some() {
                    "Tree (Live)"
                } else {
                    "Tree Crop"
                };
                ui.label(t_lbl);
                if let Some(t) = &self.scenery.tree_tex {
                    ui.image(egui::load::SizedTexture::new(t.id(), egui::vec2(76.0, 76.0)));
                } else {
                    ui.allocate_space(egui::vec2(76.0, 76.0));
                }
            });
            ui.vertical(|ui| {
                ui.label("Loupe (25x25)");
                let (rect, _) = ui.allocate_exact_size(egui::vec2(76.0, 76.0), egui::Sense::hover());
                let lp = ui.painter_at(rect);
                lp.rect_filled(rect, 0.0, egui::Color32::BLACK);
                if let Some(t) = &self.scenery.loupe_tex {
                    lp.image(
                        t.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                    let c = rect.center();
                    let cross = egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 0, 180));
                    lp.line_segment([egui::pos2(c.x, rect.top()), egui::pos2(c.x, rect.bottom())], cross);
                    lp.line_segment([egui::pos2(rect.left(), c.y), egui::pos2(rect.right(), c.y)], cross);
                }
                lp.rect_stroke(rect, 0.0, egui::Stroke::new(1.0_f32, egui::Color32::GRAY));
            });
        });

        ui.horizontal(|ui| {
            ui.label("Stone WxH:");
            if ui.add(egui::DragValue::new(&mut self.scenery.stone_w).range(12..=48)).changed() {
                self.scenery.preview_dirty = true;
            }
            if ui.add(egui::DragValue::new(&mut self.scenery.stone_h).range(12..=48)).changed() {
                self.scenery.preview_dirty = true;
            }
            ui.label("Conf:");
            ui.add(egui::DragValue::new(&mut self.scenery.conf).range(80..=98));
        });
        ui.horizontal(|ui| {
            ui.label("Tree WxH:");
            if ui.add(egui::DragValue::new(&mut self.scenery.tree_w).range(12..=48)).changed() {
                self.scenery.preview_dirty = true;
            }
            if ui.add(egui::DragValue::new(&mut self.scenery.tree_h).range(12..=48)).changed() {
                self.scenery.preview_dirty = true;
            }
        });

        let ref_dist_txt = self
            .scenery
            .selected_entry()
            .map(|e| format!("{:.2}", e.dist))
            .unwrap_or_else(|| "-".to_string());
        let dist_txt = self
            .scenery
            .stone_to_tree_dist()
            .map(|d| format!("{:.2}", d))
            .unwrap_or_else(|| "-".to_string());
        ui.monospace(format!("Dist: {} (ref {})", dist_txt, ref_dist_txt));

        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.current_image.is_some(), egui::Button::new("Test Live Vision (xbemod-vision)"))
                .clicked()
            {
                if let Some(ref img) = self.current_image {
                    self.status_log = self.scenery.test_live_vision(img);
                }
            }
            if self.scenery.last_vision.is_some() && ui.button("Clear Vision").clicked() {
                self.scenery.last_vision = None;
            }
        });
        let can_save = self.current_image.is_some() && self.scenery.selected_entry().is_some();
        if ui
            .add_enabled(can_save, egui::Button::new("Save Templates + Update scenery.rs"))
            .clicked()
        {
            if let Some(ref img) = self.current_image {
                match self.scenery.save_and_update(img) {
                    Ok(msg) => self.status_log = msg,
                    Err(e) => self.status_log = format!("SAVE ERROR: {}", e),
                }
            }
        }
        if ui.add_enabled(!self.busy, egui::Button::new("Run Audit Test (cargo test)")).clicked() {
            self.spawn_audit_test(ui.ctx());
        }
    }

    fn draw_roi_tab(&mut self, ui: &mut egui::Ui) {
        if self.roi.fixed_crop_enabled {
            ui.strong("1-Click Fixed Crop on canvas (preview follows cursor)");
        } else {
            ui.strong("Drag on canvas for ROI | Click for PixelPoint");
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.roi.fixed_crop_enabled, "Fixed Crop (1-click)");
            ui.label("W:");
            ui.add(egui::DragValue::new(&mut self.roi.fixed_crop_w).range(1..=512));
            ui.label("H:");
            ui.add(egui::DragValue::new(&mut self.roi.fixed_crop_h).range(1..=512));
        });
        ui.horizontal_wrapped(|ui| {
            for (pw, ph) in [(24u32, 24u32), (30, 30), (36, 36), (40, 40), (50, 50)] {
                if ui.small_button(format!("{}x{}", pw, ph)).clicked() {
                    self.roi.fixed_crop_w = pw;
                    self.roi.fixed_crop_h = ph;
                    self.roi.fixed_crop_enabled = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("X:"); ui.add(egui::DragValue::new(&mut self.roi.roi.0).range(0..=1079));
            ui.label("Y:"); ui.add(egui::DragValue::new(&mut self.roi.roi.1).range(0..=759));
            ui.label("W:"); ui.add(egui::DragValue::new(&mut self.roi.roi.2).range(1..=1080));
            ui.label("H:"); ui.add(egui::DragValue::new(&mut self.roi.roi.3).range(1..=760));
        });
        let (rx, ry, rw, rh) = self.roi.roi;
        let roi_tuple = format!("({}, {}, {}, {})", rx, ry, rw, rh);
        let bounds_tuple = format!("({}, {}, {}, {})", rx, ry, rx + rw as i32, ry + rh as i32);
        ui.horizontal(|ui| {
            if ui.button(format!("Copy {}", roi_tuple)).clicked() {
                ui.ctx().copy_text(roi_tuple.clone());
                self.status_log = format!("Copied {}", roi_tuple);
            }
            if ui.button("Copy Bounds").clicked() {
                ui.ctx().copy_text(bounds_tuple.clone());
                self.status_log = format!("Copied {}", bounds_tuple);
            }
        });

        if let Some((px, py)) = self.roi.picked_px {
            let [r, g, b] = self.roi.picked_rgb;
            let snip = format!("PixelPoint::rgb({}, {}, 0x{:02X}, 0x{:02X}, 0x{:02X})", px, py, r, g, b);
            ui.monospace(&snip);
            if ui.button("Copy PixelPoint::rgb").clicked() {
                ui.ctx().copy_text(snip.clone());
                self.status_log = format!("Copied {}", snip);
            }
        }

        ui.separator();
        ui.strong("Live Template Match (Self-NCC from ROI)");
        ui.horizontal(|ui| {
            ui.label("Min Conf:");
            ui.add(egui::DragValue::new(&mut self.roi.ncc_min_conf).speed(0.01).range(0.50..=0.99));
            if ui.add_enabled(self.current_image.is_some(), egui::Button::new("Test ROI NCC")).clicked() {
                if let Some(ref img) = self.current_image {
                    self.status_log = self.roi.run_self_ncc(img);
                }
            }
            if ui.button("Clear Hits").clicked() {
                self.roi.clear_all_hits();
            }
        });

        ui.horizontal(|ui| {
            ui.label("Name:");
            ui.text_edit_singleline(&mut self.roi.save_name);
        });
        ui.horizontal(|ui| {
            if ui.add_enabled(self.current_image.is_some(), egui::Button::new("Save to Logs/dev_crops")).clicked() {
                if let Some(ref img) = self.current_image {
                    match self.roi.save_roi_crop(img, None) {
                        Ok(m) => self.status_log = m,
                        Err(e) => self.status_log = e,
                    }
                }
            }
            if ui.add_enabled(self.current_image.is_some() && !self.dialog_open, egui::Button::new("Save As PNG... (Ctrl+S)")).clicked() {
                self.spawn_save_png_dialog(ui.ctx());
            }
        });

        ui.separator();
        ui.strong("Template Search (in ROI)");
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.roi.tmpl_full_screen, "Full Screen");
            if self.roi.tmpl_full_screen {
                ui.monospace("Search: full image");
            } else {
                ui.monospace(format!("Search: {}", roi_tuple));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Mode:");
            ui.selectable_value(
                &mut self.roi.tmpl_mode,
                roi_tab::TmplSearchMode::BestPerTemplate,
                "Best (1/tmpl)",
            );
            ui.selectable_value(
                &mut self.roi.tmpl_mode,
                roi_tab::TmplSearchMode::AllNms,
                "All (NMS)",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Min Conf:");
            ui.add(
                egui::DragValue::new(&mut self.roi.tmpl_min_conf)
                    .speed(0.01)
                    .range(0.10..=0.99)
                    .fixed_decimals(2),
            );
            ui.label("NMS IoU:");
            ui.add(
                egui::DragValue::new(&mut self.roi.tmpl_nms_iou)
                    .speed(0.01)
                    .range(0.05..=0.95)
                    .fixed_decimals(2),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Scales:");
            ui.add(
                egui::TextEdit::singleline(&mut self.roi.tmpl_scales_text)
                    .desired_width(135.0)
                    .hint_text("1.0 or 0.8, 0.9, 1.0"),
            );
            if ui.small_button("1.0").clicked() {
                self.roi.tmpl_scales_text = "1.0".to_string();
            }
            if ui.small_button("0.8..1.2").clicked() {
                self.roi.tmpl_scales_text = "0.8, 0.9, 1.0, 1.1, 1.2".to_string();
            }
        });

        let all_tmpls = self.roi.ensure_templates().to_vec();
        ui.horizontal_wrapped(|ui| {
            ui.label("Group:");
            let cur_group = self.roi.tmpl_group.clone();
            let cur_cnt = xbemod_core::vision_lab::filter_templates_by_alias(&all_tmpls, &cur_group, "").len();
            ui.push_id("roi_tmpl_group_combo", |ui| {
                egui::ComboBox::from_label("")
                    .selected_text(format!("{} ({})", cur_group, cur_cnt))
                    .width(205.0)
                    .show_ui(ui, |ui| {
                        for alias in xbemod_core::vision_lab::TEMPLATE_ALIASES {
                            let cnt = xbemod_core::vision_lab::filter_templates_by_alias(&all_tmpls, alias.key, "").len();
                            let lbl = format!("{} ({})", alias.key, cnt);
                            ui.selectable_value(&mut self.roi.tmpl_group, alias.key.to_string(), lbl);
                        }
                    });
            });
            if ui.small_button("Refresh").clicked() {
                self.roi.refresh_templates();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.add(
                egui::TextEdit::singleline(&mut self.roi.tmpl_filter)
                    .desired_width(f32::INFINITY)
                    .hint_text("balloon / subfolder"),
            );
        });

        let filtered = self.roi.filtered_templates();
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Check Filtered").clicked() {
                for item in &filtered {
                    self.roi.tmpl_selected.insert(item.clone());
                }
            }
            if ui.small_button("Uncheck All").clicked() {
                self.roi.tmpl_selected.clear();
            }
            ui.monospace(format!("Checked: {} | Shown: {}", self.roi.tmpl_selected.len(), filtered.len()));
        });

        egui::Frame::none()
            .fill(egui::Color32::from_rgb(24, 24, 28))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(65, 65, 74)))
            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
            .show(ui, |ui| {
                let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
                egui::ScrollArea::vertical()
                    .id_source("roi_tmpl_multi_picker")
                    .max_height(145.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, filtered.len(), |ui, range| {
                        if filtered.is_empty() {
                            ui.label("No templates match filter.");
                        } else {
                            for idx in range {
                                let item = &filtered[idx];
                                let mut checked = self.roi.tmpl_selected.contains(item);
                                if ui.checkbox(&mut checked, egui::RichText::new(item).monospace().size(11.0)).changed() {
                                    if checked {
                                        self.roi.tmpl_selected.insert(item.clone());
                                    } else {
                                        self.roi.tmpl_selected.remove(item);
                                    }
                                }
                            }
                        }
                    });
            });

        ui.horizontal(|ui| {
            let can_run = self.current_image.is_some() && !self.roi.tmpl_selected.is_empty();
            if ui.add_enabled(can_run, egui::Button::new("Run Template Search")).clicked() {
                if let Some(ref img) = self.current_image {
                    self.status_log = self.roi.run_template_search(img);
                }
            }
            if ui.button("Clear Hits").clicked() {
                self.roi.clear_all_hits();
            }
        });

        ui.separator();
        ui.strong("Live Color Mask Preview (ROI)");
        ui.horizontal(|ui| {
            if ui.radio_value(&mut self.roi.mask_mode, MaskMode::Off, "Off").changed() {
                self.roi.preview_dirty = true;
            }
            if ui.radio_value(&mut self.roi.mask_mode, MaskMode::RgbTol, "RGB +- Tol").changed() {
                self.roi.preview_dirty = true;
            }
            if ui.radio_value(&mut self.roi.mask_mode, MaskMode::WhiteDigits, "White Digits").changed() {
                self.roi.preview_dirty = true;
            }
        });
        match self.roi.mask_mode {
            MaskMode::Off => {}
            MaskMode::RgbTol => {
                ui.horizontal(|ui| {
                    ui.label("Tol:");
                    if ui.add(egui::DragValue::new(&mut self.roi.mask_tol).range(0..=120)).changed() {
                        self.roi.preview_dirty = true;
                    }
                    ui.monospace(format!(
                        "#{:02X}{:02X}{:02X}",
                        self.roi.picked_rgb[0], self.roi.picked_rgb[1], self.roi.picked_rgb[2]
                    ));
                });
            }
            MaskMode::WhiteDigits => {
                ui.horizontal(|ui| {
                    ui.label("MinRGB:");
                    if ui.add(egui::DragValue::new(&mut self.roi.white_min_rgb).range(150..=255)).changed() {
                        self.roi.preview_dirty = true;
                    }
                    ui.label("MaxSat:");
                    if ui.add(egui::DragValue::new(&mut self.roi.white_max_sat).range(0..=100)).changed() {
                        self.roi.preview_dirty = true;
                    }
                });
            }
        }
        if !self.roi.mask_stats.is_empty() {
            ui.monospace(&self.roi.mask_stats);
        }
        if let Some(t) = &self.roi.mask_tex {
            let sz = t.size_vec2();
            let scale = (280.0 / sz.x.max(1.0)).min(120.0 / sz.y.max(1.0)).clamp(1.0, 4.0);
            ui.image(egui::load::SizedTexture::new(t.id(), sz * scale));
        }
    }
}

impl DevStudioApp {
    fn draw_scanner_tab(&mut self, ui: &mut egui::Ui) {
        ui.strong("Read-only live building scanner (safe while bot runs)");
        egui::ComboBox::from_id_source("scanner_preset")
            .selected_text(self.scanner.preset.label())
            .width(305.0)
            .show_ui(ui, |ui| {
                for p in ScanPreset::ALL {
                    ui.selectable_value(&mut self.scanner.preset, p, p.label());
                }
            });
        if self.scanner.preset == ScanPreset::Custom {
            ui.horizontal(|ui| {
                ui.label("Dir:");
                ui.text_edit_singleline(&mut self.scanner.custom_dir);
            });
        }
        ui.horizontal(|ui| {
            ui.label("Min Conf:");
            ui.add(egui::DragValue::new(&mut self.scanner.min_conf).speed(0.01).range(0.50..=0.99));
            ui.label("Dedup px:");
            ui.add(egui::DragValue::new(&mut self.scanner.dedup_px).range(0..=80));
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.scanner.multi_scale, "Multi-scale (0.9..1.1)");
            ui.checkbox(&mut self.scanner.inside_diamond_only, "Inside diamond");
        });

        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.current_image.is_some(), egui::Button::new("Scan Folder (Fresh Disk)"))
                .clicked()
            {
                if let Some(ref img) = self.current_image {
                    self.status_log = self.scanner.scan_folders(img);
                }
            }
            if ui.button("Clear").clicked() {
                self.scanner.clear();
            }
        });
        if ui
            .add_enabled(self.current_image.is_some(), egui::Button::new("Scan Live Bot Defenses (airdef+freeze+TH)"))
            .clicked()
        {
            if let Some(ref img) = self.current_image {
                self.status_log = self.scanner.scan_live_bot_defenses(img);
            }
        }
        if ui.button("Switch to 2. ROI & Template (crop missing)").clicked() {
            self.mode = StudioMode::Roi;
        }

        if !self.scanner.hits.is_empty() {
            ui.separator();
            ui.label(format!("Hits: {} (scenery={})", self.scanner.hits.len(), self.scanner.last_scenery));
            egui::ScrollArea::vertical()
                .id_source("scanner_hits_scroll")
                .max_height(145.0)
                .show(ui, |ui| {
                    for h in &self.scanner.hits {
                        let cx = h.x + (h.w as i32) / 2;
                        let cy = h.y + (h.h as i32) / 2;
                        let col = egui::Color32::from_rgb(h.color[0], h.color[1], h.color[2]);
                        ui.colored_label(col, format!("{}  {:.3} @ ({},{})", h.label, h.confidence, cx, cy));
                    }
                });
        }
    }

    fn draw_ocr_tab(&mut self, ui: &mut egui::Ui) {
        ui.strong("Drag on canvas for OCR ROI | Arrow/Ctrl+Arrow nudge");
        ui.horizontal(|ui| {
            ui.label("X:");
            if ui.add(egui::DragValue::new(&mut self.ocr.roi.0).range(0..=1079)).changed() {
                self.ocr.preview_dirty = true;
            }
            ui.label("Y:");
            if ui.add(egui::DragValue::new(&mut self.ocr.roi.1).range(0..=759)).changed() {
                self.ocr.preview_dirty = true;
            }
            ui.label("W:");
            if ui.add(egui::DragValue::new(&mut self.ocr.roi.2).range(1..=1080)).changed() {
                self.ocr.preview_dirty = true;
            }
            ui.label("H:");
            if ui.add(egui::DragValue::new(&mut self.ocr.roi.3).range(1..=760)).changed() {
                self.ocr.preview_dirty = true;
            }
        });
        let (rx, ry, rw, rh) = self.ocr.roi;
        let roi_tuple = format!("({}, {}, {}, {})", rx, ry, rw, rh);
        ui.horizontal(|ui| {
            if ui.button(format!("Copy {}", roi_tuple)).clicked() {
                ui.ctx().copy_text(roi_tuple.clone());
                self.status_log = format!("Copied {}", roi_tuple);
            }
            if ui.button("Use Tab 2 ROI").clicked() {
                self.ocr.roi = self.roi.roi;
                self.ocr.preview_dirty = true;
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Preset:");
            let cur_preset = self
                .ocr
                .selected_preset
                .and_then(|i| OCR_PRESETS.get(i))
                .map(|p| p.name)
                .unwrap_or("(select preset...)");
            egui::ComboBox::from_id_source("ocr_preset_sel")
                .selected_text(cur_preset)
                .width(215.0)
                .show_ui(ui, |ui| {
                    for (i, p) in OCR_PRESETS.iter().enumerate() {
                        if ui.selectable_label(self.ocr.selected_preset == Some(i), p.name).clicked() {
                            if let Some(msg) = self.ocr.apply_preset(i) {
                                self.status_log = msg;
                            }
                        }
                    }
                });
            if let Some(i) = self.ocr.selected_preset {
                if ui.small_button("Reset").clicked() {
                    if let Some(msg) = self.ocr.apply_preset(i) {
                        self.status_log = msg;
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Font:");
            egui::ComboBox::from_id_source("ocr_font_sel")
                .selected_text(&self.ocr.selected_font)
                .width(175.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(
                            &mut self.ocr.selected_font,
                            xbemod_core::vision_lab::ALL_FONTS_LABEL.to_string(),
                            xbemod_core::vision_lab::ALL_FONTS_LABEL,
                        )
                        .clicked()
                    {}
                    for f in &self.ocr.fonts {
                        if ui.selectable_value(&mut self.ocr.selected_font, f.clone(), f).clicked() {
                            self.ocr.export_font = f.clone();
                        }
                    }
                });
            if ui.button("Reload").clicked() {
                match self.ocr.reload_fonts() {
                    Ok(n) => self.status_log = format!("Reloaded {} OCR fonts from disk.", n),
                    Err(e) => self.status_log = format!("Reload error: {}", e),
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Filter:");
            egui::ComboBox::from_id_source("ocr_preproc_sel")
                .selected_text(self.ocr.preprocess.label())
                .width(235.0)
                .show_ui(ui, |ui| {
                    for p in OcrPreprocess::ALL {
                        if ui.selectable_value(&mut self.ocr.preprocess, p, p.label()).changed() {
                            self.ocr.preview_dirty = true;
                        }
                    }
                });
        });
        if self.ocr.preprocess == OcrPreprocess::NeutralWhite {
            ui.horizontal(|ui| {
                ui.label("MinRGB:");
                if ui.add(egui::DragValue::new(&mut self.ocr.white_min_chan).range(140..=255)).changed() {
                    self.ocr.preview_dirty = true;
                }
                ui.label("MaxChroma:");
                if ui.add(egui::DragValue::new(&mut self.ocr.white_max_chroma).range(0..=100)).changed() {
                    self.ocr.preview_dirty = true;
                }
            });
        }
        if self.ocr.preprocess == OcrPreprocess::TargetColor {
            ui.horizontal(|ui| {
                ui.label("Target:");
                if ui.color_edit_button_srgb(&mut self.ocr.target_rgb).changed() {
                    self.ocr.preview_dirty = true;
                }
                ui.monospace(format!(
                    "#{:02X}{:02X}{:02X}",
                    self.ocr.target_rgb[0], self.ocr.target_rgb[1], self.ocr.target_rgb[2]
                ));
                ui.label("Tol:");
                if ui.add(egui::DragValue::new(&mut self.ocr.target_tol).range(0..=150)).changed() {
                    self.ocr.preview_dirty = true;
                }
                if ui.small_button("Tab 2 RGB").clicked() {
                    self.ocr.target_rgb = self.roi.picked_rgb;
                    self.ocr.picked_px = self.roi.picked_px;
                    self.ocr.preview_dirty = true;
                }
            });
            ui.horizontal(|ui| {
                if ui.checkbox(&mut self.ocr.target_require_outline, "Dark Outline").changed() {
                    self.ocr.preview_dirty = true;
                }
                if self.ocr.target_require_outline {
                    ui.label("Dark<=");
                    if ui.add(egui::DragValue::new(&mut self.ocr.target_outline_max_rgb).range(20..=220)).changed() {
                        self.ocr.preview_dirty = true;
                    }
                }
                ui.label("MinPx:");
                let mut ma = self.ocr.target_min_area as u32;
                if ui.add(egui::DragValue::new(&mut ma).range(1..=100)).changed() {
                    self.ocr.target_min_area = ma as usize;
                    self.ocr.preview_dirty = true;
                }
                ui.small("(Click canvas to pick)");
            });
        }
        ui.horizontal(|ui| {
            ui.label("Min Conf:");
            ui.add(egui::DragValue::new(&mut self.ocr.min_conf).speed(0.01).range(0.40..=0.99));
            if ui.checkbox(&mut self.ocr.invert, "Invert").changed() {
                self.ocr.preview_dirty = true;
            }
            ui.label("Thresh:");
            if ui.add(egui::DragValue::new(&mut self.ocr.bin_threshold).range(100..=255)).changed() {
                self.ocr.preview_dirty = true;
            }
        });

        ui.horizontal(|ui| {
            if ui.add_enabled(self.current_image.is_some(), egui::Button::new("Run OCR")).clicked() {
                if let Some(ref img) = self.current_image {
                    self.status_log = self.ocr.run_ocr(img);
                }
            }
            if ui.add_enabled(self.current_image.is_some(), egui::Button::new("Segment Glyphs")).clicked() {
                if let Some(ref img) = self.current_image {
                    self.status_log = self.ocr.segment_glyphs(ui.ctx(), img);
                }
            }
            if ui.button("Clear").clicked() {
                self.ocr.clear_results();
            }
        });

        if !self.ocr.bin_stats.is_empty() {
            ui.monospace(&self.ocr.bin_stats);
        }
        if self.ocr.raw_tex.is_some() || self.ocr.bin_tex.is_some() {
            ui.horizontal(|ui| {
                if let Some(t) = &self.ocr.raw_tex {
                    let sz = t.size_vec2();
                    let scale = (145.0 / sz.x.max(1.0)).min(70.0 / sz.y.max(1.0)).clamp(1.0, 4.0);
                    ui.vertical(|ui| {
                        ui.small("Raw");
                        ui.image(egui::load::SizedTexture::new(t.id(), sz * scale));
                    });
                }
                if let Some(t) = &self.ocr.bin_tex {
                    let sz = t.size_vec2();
                    let scale = (145.0 / sz.x.max(1.0)).min(70.0 / sz.y.max(1.0)).clamp(1.0, 4.0);
                    ui.vertical(|ui| {
                        ui.small("Mask (SymbolOcr)");
                        ui.image(egui::load::SizedTexture::new(t.id(), sz * scale));
                    });
                }
            });
        }

        if !self.ocr.last_text.is_empty() || !self.ocr.char_boxes.is_empty() {
            ui.separator();
            ui.strong(format!("Result: {:?} (avg={:.3})", self.ocr.last_text, self.ocr.last_conf));
            if !self.ocr.char_boxes.is_empty() {
                egui::ScrollArea::vertical()
                    .id_source("ocr_chars_scroll")
                    .max_height(85.0)
                    .show(ui, |ui| {
                        for h in &self.ocr.char_boxes {
                            let col = if h.confidence >= 0.90 {
                                egui::Color32::from_rgb(80, 255, 120)
                            } else {
                                egui::Color32::from_rgb(255, 210, 0)
                            };
                            ui.colored_label(
                                col,
                                format!("'{}' [{}] {:.3} ({}x{})", h.ch, h.template_name, h.confidence, h.w, h.h),
                            );
                        }
                    });
            }
        }

        if !self.ocr.all_fonts_rows.is_empty() {
            ui.separator();
            ui.strong("ALL FONTS Top Matches:");
            egui::ScrollArea::vertical()
                .id_source("ocr_all_fonts_scroll")
                .max_height(90.0)
                .show(ui, |ui| {
                    for (f, t, c, n) in self.ocr.all_fonts_rows.iter().take(10) {
                        ui.horizontal(|ui| {
                            if ui.small_button("Use").clicked() {
                                self.ocr.selected_font = f.clone();
                                self.ocr.export_font = f.clone();
                            }
                            ui.monospace(format!("{} -> {:?} ({:.3}, n={})", f, t, c, n));
                        });
                    }
                });
        }

        if !self.ocr.glyphs.is_empty() {
            ui.separator();
            ui.strong(format!("Glyph Export ({} segments)", self.ocr.glyphs.len()));
            ui.horizontal(|ui| {
                ui.label("Target Font:");
                ui.text_edit_singleline(&mut self.ocr.export_font);
            });
            if ui.button("Save All Labeled Glyphs").clicked() {
                match self.ocr.save_all_labeled() {
                    Ok(m) => self.status_log = m,
                    Err(e) => self.status_log = format!("SAVE ERROR: {}", e),
                }
            }
            egui::ScrollArea::vertical()
                .id_source("ocr_glyphs_scroll")
                .max_height(155.0)
                .show(ui, |ui| {
                    let mut save_idx: Option<usize> = None;
                    for (i, g) in self.ocr.glyphs.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let sz = g.tex.size_vec2();
                            let scale = (32.0 / sz.x.max(1.0)).min(26.0 / sz.y.max(1.0)).clamp(1.0, 3.0);
                            ui.image(egui::load::SizedTexture::new(g.tex.id(), sz * scale));
                            ui.monospace(format!("{}x{}", g.w, g.h));
                            ui.add(
                                egui::TextEdit::singleline(&mut g.label)
                                    .desired_width(28.0)
                                    .char_limit(1),
                            );
                            if ui.button("Save").clicked() {
                                save_idx = Some(i);
                            }
                        });
                    }
                    if let Some(i) = save_idx {
                        match self.ocr.save_glyph(i) {
                            Ok(m) => self.status_log = m,
                            Err(e) => self.status_log = format!("SAVE ERROR: {}", e),
                        }
                    }
                });
        }
    }
}

fn run_hidden_powershell_dialog(script: &str) -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-STA", "-Command", script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if txt.is_empty() { None } else { Some(PathBuf::from(txt)) }
}

fn pick_png_dialog() -> Option<PathBuf> {
    let ps = "Add-Type -AssemblyName System.Windows.Forms; $o = New-Object System.Windows.Forms.Form; $o.TopMost = $true; $o.StartPosition = 'CenterScreen'; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'PNG Images (*.png)|*.png'; if ($d.ShowDialog($o) -eq 'OK') { Write-Output $d.FileName }; $o.Dispose()";
    run_hidden_powershell_dialog(ps)
}

fn save_png_dialog(default_name: &str) -> Option<PathBuf> {
    let clean: String = default_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let fname = if clean.is_empty() { "crop_sample".to_string() } else { clean };
    let ps = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $o = New-Object System.Windows.Forms.Form; $o.TopMost = $true; $o.StartPosition = 'CenterScreen'; $d = New-Object System.Windows.Forms.SaveFileDialog; $d.Filter = 'PNG Images (*.png)|*.png'; $d.AddExtension = $true; $d.DefaultExt = 'png'; $d.FileName = '{}.png'; if ($d.ShowDialog($o) -eq 'OK') {{ Write-Output $d.FileName }}; $o.Dispose()",
        fname
    );
    run_hidden_powershell_dialog(&ps)
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1460.0, 860.0])
            .with_title("xbeMod Dev Studio"),
        ..Default::default()
    };
    eframe::run_native(
        "xbeMod Dev Studio",
        options,
        Box::new(|cc| Ok(Box::new(DevStudioApp::new(cc)))),
    )
}