//! egui ConfigApp implementation (modern VS Code / OpenCode-style layout).

use eframe::egui;
use xbemod_common::{list_profiles, BotConfig, Profile};
use xbemod_core::{Bot, CoCScreenConfig, RunState};
use xbemod_emulator::{
    build_control, check_shared_folder, detect_mumu_paths, detect_settings, ensure_app_foreground,
    get_window_rect, launch_mumu, resolve_shared_folder, set_renderer, set_resolution, set_window,
    stop_instance, EmulatorSettings, MuMuPaths, RendererMode,
};
use xbemod_vision::SharedFolderCapture;
use std::sync::{Arc, Mutex};

use crate::theme::apply_modern_theme;

/// A single log entry shown in the Logs tab.
#[derive(Clone, Debug)]
pub struct LogEntry {
    pub level: String,
    pub message: String,
    pub time: String,
}

/// Mutable UI state for the Emulator tab.
pub struct EmulatorTabState {
    pub instance: String,
    pub status: String,
    pub detected: Option<EmulatorSettings>,
    pub window: Option<(i32, i32, u32, u32)>,
    pub res_w: u32,
    pub res_h: u32,
    pub res_dpi: u32,
    pub renderer: String,
    pub density: u32,
    pub new_name: String,
    pub win_x: i32,
    pub win_y: i32,
    pub win_w: u32,
    pub win_h: u32,
    pub pending: bool,
    pub rx: Option<std::sync::mpsc::Receiver<String>>,
}

impl Default for EmulatorTabState {
    fn default() -> Self {
        Self {
            instance: "0".to_string(),
            status: String::new(),
            detected: None,
            window: None,
            res_w: 860,
            res_h: 676,
            res_dpi: 160,
            renderer: "vk".to_string(),
            density: 160,
            new_name: String::new(),
            win_x: 0,
            win_y: 0,
            win_w: 1080,
            win_h: 720,
            pending: false,
            rx: None,
        }
    }
}

/// The main configuration application.
pub struct ConfigApp {
    pub profile: Option<Profile>,
    pub config: BotConfig,
    pub active_tab: usize,
    pub running: bool,
    pub log_buffer: Arc<Mutex<Vec<LogEntry>>>,
    pub show_window: bool,
    pub emu: EmulatorTabState,
    pub bot_control: Option<Arc<Mutex<RunState>>>,
    pub log_collapsed: bool,
    pub log_filter: String,
    pub vision_status: String,
    pub vision_scenery: String,
    rt: tokio::runtime::Runtime,
}

const NAV: &[&str] = &[
    "Dashboard",
    "Village",
    "Upgrades",
    "Vision Tester",
    "Logs",
    "Settings",
];

const PROFILES_DIR: &str = "Profiles";

fn to_touch_backend(mode: xbemod_common::InputMode) -> xbemod_emulator::TouchBackend {
    match mode {
        xbemod_common::InputMode::Minitouch => xbemod_emulator::TouchBackend::Minitouch,
        xbemod_common::InputMode::LegacyAdb => xbemod_emulator::TouchBackend::LegacyAdb,
    }
}


impl ConfigApp {
    pub fn new(cc: &eframe::CreationContext<'_>, profile: Option<Profile>) -> Self {
        apply_modern_theme(&cc.egui_ctx);
        let config = profile
            .as_ref()
            .map(|p| p.config.clone())
            .unwrap_or_default();
        let mut emu = EmulatorTabState::default();
        if let Some(p) = &profile {
            emu.instance = p.config.general.instance.clone();
        }
        Self {
            profile,
            config,
            active_tab: 0,
            running: false,
            log_buffer: Arc::new(Mutex::new(Vec::new())),
            show_window: true,
            emu,
            bot_control: None,
            log_collapsed: false,
            log_filter: String::new(),
            vision_status: String::new(),
            vision_scenery: String::new(),
            rt: tokio::runtime::Runtime::new().expect("failed to build tokio runtime"),
        }
    }

    fn add_log(&self, level: &str, message: &str) {
        let mut buffer = self.log_buffer.lock().unwrap();
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs().to_string())
            .unwrap_or_else(|_| "?".to_string());
        buffer.push(LogEntry {
            level: level.to_string(),
            message: message.to_string(),
            time,
        });
        if buffer.len() > 1000 {
            buffer.remove(0);
        }
    }

    /// Build a one-shot Bot (launch/foreground, shared folder, capture) for actions.
    fn make_action_bot(&self) -> anyhow::Result<Bot> {
        let profile = self
            .profile
            .clone()
            .ok_or_else(|| anyhow::anyhow!("no profile loaded"))?;
        let cfg = &profile.config.general;
        let paths = detect_mumu_paths(&cfg.install_dir, &cfg.adb_path)?;
        let index: u32 = self
            .emu
            .instance
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid instance index"))?;
        let info = self.rt.block_on(launch_mumu(&paths, index, cfg.auto_launch))?;
        let package = if cfg.package_name.is_empty() {
            xbemod_emulator::DEFAULT_PACKAGE.to_string()
        } else {
            cfg.package_name.clone()
        };
        self.rt.block_on(ensure_app_foreground(
            &paths.adb,
            &info.serial,
            &package,
            std::time::Duration::from_secs(120),
        ))?;
        let shared = resolve_shared_folder(&paths, &cfg.shared_folder_path, &self.emu.instance);
        check_shared_folder(&shared)?;
        let screenshot_path = shared.join("screenshot.png");
        let emulator = build_control(&paths, &info).with_touch_backend(
            match cfg.input_mode {
                xbemod_common::InputMode::Minitouch => xbemod_emulator::TouchBackend::Minitouch,
                xbemod_common::InputMode::LegacyAdb => xbemod_emulator::TouchBackend::LegacyAdb,
            },
            "tools/minitouch/minitouch",
        );
        let capture = SharedFolderCapture::new(shared);
        let mut bot = Bot::new(profile, Box::new(emulator), Box::new(capture));
        bot.adb_path = paths.adb.clone();
        bot.serial = info.serial.clone();
        bot.package = package;
        bot.screenshot_path = screenshot_path;
        bot.screen_cfg = CoCScreenConfig::default();
        Ok(bot)
    }

    fn profile_names(&self) -> Vec<String> {
        list_profiles(PROFILES_DIR).unwrap_or_default()
    }

    fn reload_profile(&mut self, name: &str) {
        match Profile::load(std::path::Path::new(PROFILES_DIR).join(name)) {
            Ok(p) => {
                self.emu.instance = p.config.general.instance.clone();
                self.config = p.config.clone();
                self.profile = Some(p);
                self.add_log("INFO", &format!("Loaded profile '{}'.", name));
            }
            Err(e) => self.add_log("ERROR", &format!("Load profile '{}': {}", name, e)),
        }
    }

    fn card(&mut self, ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut Self, &mut egui::Ui)) {
        egui::Frame::group(ui.style())
            .fill(ui.visuals().panel_fill)
            .stroke(egui::Stroke::new(1.0_f32, ui.visuals().widgets.inactive.bg_stroke.color))
            .rounding(egui::Rounding::same(8.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.heading(title);
                ui.add_space(4.0);
                add(self, ui);
            });
        ui.add_space(8.0);
    }
}

impl eframe::App for ConfigApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Top header bar.
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let names = self.profile_names();
                let current = self
                    .profile
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let mut selected = current.clone();
                egui::ComboBox::from_id_source("profile_sel")
                    .selected_text(if current.is_empty() { "<select>".into() } else { current.clone() })
                    .show_ui(ui, |ui| {
                        for n in &names {
                            ui.selectable_value(&mut selected, n.clone(), n);
                        }
                    });
                if selected != current && !selected.is_empty() {
                    self.reload_profile(&selected);
                }
                ui.separator();
                ui.label("Instance:");
                ui.add(egui::TextEdit::singleline(&mut self.emu.instance).desired_width(70.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(if self.running { "■ Stop Bot" } else { "▶ Start Bot" })
                        .clicked()
                    {
                        if self.running {
                            self.stop_bot();
                        } else {
                            self.start_bot();
                        }
                    }
                    if ui.button("Minimize").clicked() {
                        self.show_window = false;
                    }
                });
            });
        });

        // Left navigation sidebar.
        egui::SidePanel::left("nav")
            .exact_width(180.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                for (i, name) in NAV.iter().enumerate() {
                    if ui.selectable_label(self.active_tab == i, *name).clicked() {
                        self.active_tab = i;
                    }
                }
            });

        // Central panel with cards.
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(NAV[self.active_tab]);
            ui.add_space(6.0);
            match self.active_tab {
                0 => self.dashboard_tab(ui),
                1 => self.village_tab(ui),
                2 => self.upgrades_tab(ui),
                3 => self.vision_tab(ui),
                4 => self.logs_tab(ui),
                5 => self.settings_tab(ui),
                _ => {}
            }
        });

        // Bottom log panel (collapsible tail).
        egui::TopBottomPanel::bottom("logpanel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(if self.log_collapsed { "▲ Logs" } else { "▼ Logs" })
                    .clicked()
                {
                    self.log_collapsed = !self.log_collapsed;
                }
                ui.label(format!("{} entries", self.log_buffer.lock().unwrap().len()));
            });
            if !self.log_collapsed {
                ui.add_space(4.0);
                let filter = self.log_filter.clone();
                let buffer = self.log_buffer.lock().unwrap();
                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                    for e in buffer.iter().rev().take(200) {
                        if filter.is_empty()
                            || e.level.contains(&filter)
                            || e.message.contains(&filter)
                        {
                            ui.label(
                                egui::RichText::new(format!("[{}] {}: {}", e.time, e.level, e.message))
                                    .monospace(),
                            );
                        }
                    }
                });
            }
        });

        if self.running || self.emu.pending {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

impl ConfigApp {
    fn dashboard_tab(&mut self, ui: &mut egui::Ui) {
        let profile_name = self.profile.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let emulator = self.config.general.emulator.clone();
        self.card(ui, "Profile", |s, ui| {
            ui.label(format!("Name: {}", if profile_name.is_empty() { "<none>" } else { &profile_name }));
            ui.label(format!("Emulator: {}", emulator));
            ui.label(format!("Status: {}", if s.running { "Running" } else { "Idle" }));
        });
        let status = self.emu.status.clone();
        let inst = self.emu.instance.clone();
        self.card(ui, "Emulator", |_s, ui| {
            ui.label(format!("Instance: {}", inst));
            ui.label(format!("{}", if status.is_empty() { "<no status>" } else { &status }));
        });
    }

    fn village_tab(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Actions", |s, ui| {
            if ui.button("Collect Resources").clicked() {
                s.vision_status = match s.make_action_bot() {
                    Ok(mut b) => match s.rt.block_on(xbemod_core::village::collect_resources(&mut b)) {
                        Ok(()) => "collect: ok".to_string(),
                        Err(e) => format!("collect error: {}", e),
                    },
                    Err(e) => format!("collect error: {}", e),
                };
            }
            ui.label(&s.vision_status);
        });
    }

    fn upgrades_tab(&mut self, ui: &mut egui::Ui) {
        let prio = self.config.upgrade.priority.clone();
        self.card(ui, "Priorities", |_s, ui| {
            if prio.is_empty() {
                ui.label("<empty>");
            }
            for p in &prio {
                ui.label(p);
            }
        });
    }

    fn vision_tab(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Village Size / Stone / Tree", |s, ui| {
            ui.horizontal(|ui| {
                if ui.button("Get Village Size").clicked() {
                    s.vision_status = match s.make_action_bot() {
                        Ok(mut b) => s.rt.block_on(async {
                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                            let img = b.capture.capture(None).await?;
                            let vs = xbemod_core::village::size::get_village_size(&img);
                            Ok::<String, anyhow::Error>(format!(
                                "size={:.2} zoom={:.3} scenery={}",
                                vs.size, vs.zoom, vs.scenery
                            ))
                        })
                        .unwrap_or_else(|e| format!("error: {}", e)),
                        Err(e) => format!("error: {}", e),
                    };
                }
                if ui.button("Find Stone").clicked() {
                    s.vision_status = match s.make_action_bot() {
                        Ok(mut b) => s.rt.block_on(async {
                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                            let img = b.capture.capture(None).await?;
                            let st = xbemod_core::village::objects::find_stone(&img);
                            Ok::<String, anyhow::Error>(format!(
                                "scenery={} at ({},{}) conf={:.2}",
                                st.scenery, st.x, st.y, st.confidence
                            ))
                        })
                        .unwrap_or_else(|e| format!("error: {}", e)),
                        Err(e) => format!("error: {}", e),
                    };
                }
            });
            ui.horizontal(|ui| {
                ui.label("Scenery:");
                ui.add(egui::TextEdit::singleline(&mut s.vision_scenery).desired_width(60.0));
                if ui.button("Find Tree").clicked() {
                    let code = s.vision_scenery.clone();
                    s.vision_status = match s.make_action_bot() {
                        Ok(mut b) => s.rt.block_on(async {
                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                            let img = b.capture.capture(None).await?;
                            let tr = xbemod_core::village::objects::find_tree(&img, &code);
                            Ok::<String, anyhow::Error>(format!(
                                "tree at ({},{}) conf={:.2}",
                                tr.x, tr.y, tr.confidence
                            ))
                        })
                        .unwrap_or_else(|e| format!("error: {}", e)),
                        Err(e) => format!("error: {}", e),
                    };
                }
            });
            ui.label(&s.vision_status);
        });
        self.card(ui, "Upgrade Menu (test-upgrades)", |s, ui| {
            if ui.button("Read Upgrade Menu").clicked() {
                s.vision_status = match s.make_action_bot() {
                    Ok(mut b) => {
                        let corner = std::path::PathBuf::from("assets")
                            .join("templates").join("upgrade").join("corner.png");
                        let font = std::path::PathBuf::from("assets")
                            .join("ocr_symbols").join("coc-upgrademenu-name");
                        s.rt.block_on(async {
                            let rows = xbemod_core::vision_test::read_upgrade_menu(
                                &*b.emulator,
                                &mut *b.capture,
                                &b.screenshot_path,
                                &corner,
                                &font,
                                "coc-upgrademenu-name",
                            )
                            .await?;
                            Ok::<String, anyhow::Error>(format!("{} rows", rows.len()))
                        })
                        .unwrap_or_else(|e| format!("error: {}", e))
                    }
                    Err(e) => format!("error: {}", e),
                };
            }
            ui.label(&s.vision_status);
        });
    }

    fn logs_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.add(egui::TextEdit::singleline(&mut self.log_filter).desired_width(160.0));
            if ui.button("Clear").clicked() {
                self.log_buffer.lock().unwrap().clear();
            }
        });
        ui.add_space(4.0);
        let filter = self.log_filter.clone();
        let buffer = self.log_buffer.lock().unwrap();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for e in buffer.iter().rev() {
                if filter.is_empty() || e.level.contains(&filter) || e.message.contains(&filter) {
                    ui.label(
                        egui::RichText::new(format!("[{}] {}: {}", e.time, e.level, e.message))
                            .monospace(),
                    );
                }
            }
        });
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        let strategy = self.config.attack.strategy.clone();
        self.card(ui, "Attack", |s, ui| {
            egui::ComboBox::new("attack_strategy", "Strategy")
                .selected_text(&s.config.attack.strategy)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.config.attack.strategy, "SmartFarm".to_string(), "Smart Farm");
                    ui.selectable_value(&mut s.config.attack.strategy, "CSV".to_string(), "CSV Attack");
                    ui.selectable_value(&mut s.config.attack.strategy, "RedArea".to_string(), "Red Area");
                    ui.selectable_value(&mut s.config.attack.strategy, "SmartZap".to_string(), "Smart Zap");
                });
            let _ = strategy;
        });
        self.card(ui, "Search", |s, ui| {
            ui.checkbox(&mut s.config.search.enabled, "Enabled");
            ui.add(egui::DragValue::new(&mut s.config.search.filters.min_gold).prefix("Min Gold: "));
        });
        self.card(ui, "Donate", |s, ui| {
            for t in &s.config.donate.request_troops {
                ui.label(t);
            }
        });
        self.card(ui, "Scheduler", |s, ui| {
            ui.checkbox(&mut s.config.scheduler.clock_tower, "Clock Tower Boost");
            ui.checkbox(&mut s.config.scheduler.shield_check, "Shield Check");
        });
        self.card(ui, "Advanced", |s, ui| {
            ui.add(egui::DragValue::new(&mut s.config.advanced.ocr_confidence).range(0.0..=1.0).prefix("OCR Confidence: "));
            ui.add(egui::DragValue::new(&mut s.config.advanced.template_confidence).range(0.0..=1.0).prefix("Template Confidence: "));
        });
        self.card(ui, "Emulator", |s, ui| {
            s.emulator_tab(ui);
        });
        self.card(ui, "Input", |s, ui| {
            egui::ComboBox::new("input_mode", "Touch Backend")
                .selected_text(match s.config.general.input_mode {
                    xbemod_common::InputMode::Minitouch => "Minitouch (Daemon)",
                    xbemod_common::InputMode::LegacyAdb => "Legacy ADB (input tap/swipe)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut s.config.general.input_mode,
                        xbemod_common::InputMode::Minitouch,
                        "Minitouch (Daemon)",
                    );
                    ui.selectable_value(
                        &mut s.config.general.input_mode,
                        xbemod_common::InputMode::LegacyAdb,
                        "Legacy ADB (input tap/swipe)",
                    );
                });
        });
    }

    fn emu_paths(&self) -> Option<MuMuPaths> {
        let p = self.profile.as_ref()?;
        let cfg = &p.config.general;
        detect_mumu_paths(&cfg.install_dir, &cfg.adb_path).ok()
    }

    fn emu_index(&self) -> Option<u32> {
        self.emu.instance.trim().parse::<u32>().ok()
    }

    fn start_bot(&mut self) {
        if self.running {
            return;
        }
        let Some(profile) = self.profile.clone() else {
            self.add_log("ERROR", "No profile loaded; cannot start bot.");
            return;
        };
        let cfg = &profile.config.general;
        let paths = match detect_mumu_paths(&cfg.install_dir, &cfg.adb_path) {
            Ok(p) => p,
            Err(e) => {
                self.add_log("ERROR", &format!("detect paths: {}", e));
                return;
            }
        };
        let index: u32 = match self.emu.instance.trim().parse() {
            Ok(v) => v,
            Err(_) => {
                self.add_log("ERROR", "Invalid instance index.");
                return;
            }
        };
        let package = if cfg.package_name.is_empty() {
            xbemod_emulator::DEFAULT_PACKAGE.to_string()
        } else {
            cfg.package_name.clone()
        };
        let auto = cfg.auto_launch;
        let input_mode = cfg.input_mode;
        let shared_override = cfg.shared_folder_path.clone();
        let instance_str = self.emu.instance.clone();

        let control = Arc::new(Mutex::new(RunState::Running));
        self.bot_control = Some(control.clone());

        let (tx, rx) = std::sync::mpsc::channel();
        self.emu.rx = Some(rx);
        self.emu.pending = true;
        self.emu.status = "Starting bot...".to_string();
        self.running = true;

        std::thread::spawn(move || {
            let msg = (|| -> anyhow::Result<String> {
                let rt = tokio::runtime::Runtime::new()?;
                rt.block_on(async move {
                    let info = launch_mumu(&paths, index, auto).await?;
                    ensure_app_foreground(
                        &paths.adb,
                        &info.serial,
                        &package,
                        std::time::Duration::from_secs(120),
                    )
                    .await?;
                    let shared = resolve_shared_folder(&paths, &shared_override, &instance_str);
                    check_shared_folder(&shared)?;
                    let screenshot_path = shared.join("screenshot.png");
                    let emulator = build_control(&paths, &info).with_touch_backend(
                        match input_mode {
                            xbemod_common::InputMode::Minitouch => xbemod_emulator::TouchBackend::Minitouch,
                            xbemod_common::InputMode::LegacyAdb => xbemod_emulator::TouchBackend::LegacyAdb,
                        },
                        "tools/minitouch/minitouch",
                    );
                    let capture = SharedFolderCapture::new(shared);
                    let mut bot = Bot::new(profile, Box::new(emulator), Box::new(capture));
                    bot.control = control;
                    bot.adb_path = paths.adb.clone();
                    bot.serial = info.serial.clone();
                    bot.package = package.clone();
                    bot.screenshot_path = screenshot_path;
                    bot.screen_cfg = CoCScreenConfig::default();
                    bot.run().await?;
                    Ok("Bot stopped.".to_string())
                })
            })();
            let _ = tx.send(match msg {
                Ok(s) => s,
                Err(e) => format!("Error: {}", e),
            });
        });
    }

    fn stop_bot(&mut self) {
        if let Some(c) = &self.bot_control {
            *c.lock().unwrap() = RunState::Stopped;
        }
        self.running = false;
        self.add_log("INFO", "Stop requested.");
    }

    fn emu_detect(&mut self, paths: &MuMuPaths) {
        let Some(idx) = self.emu_index() else {
            self.emu.status = "Invalid instance index.".to_string();
            return;
        };
        match self.rt.block_on(detect_settings(paths, idx)) {
            Ok(s) => {
                self.emu.res_w = s.resolution_width;
                self.emu.res_h = s.resolution_height;
                self.emu.res_dpi = s.resolution_dpi;
                self.emu.density = s.resolution_dpi;
                self.emu.renderer = s.renderer.as_str().to_string();
                if !s.name.is_empty() {
                    self.emu.new_name = s.name.clone();
                }
                self.emu.window = if s.state == xbemod_emulator::EmulatorState::Running {
                    self.rt.block_on(get_window_rect(paths, idx)).unwrap_or(None)
                } else {
                    None
                };
                self.emu.status = format!("Detected settings for instance {} (state {:?}).", idx, s.state);
                self.emu.detected = Some(s);
            }
            Err(e) => {
                self.emu.status = format!("Detect error: {}", e);
            }
        }
    }

    fn emulator_tab(&mut self, ui: &mut egui::Ui) {
        // Poll a pending background result (e.g. Launch) without blocking the UI.
        if let Some(rx) = self.emu.rx.take() {
            match rx.try_recv() {
                Ok(msg) => {
                    if msg == "Bot stopped." || msg.starts_with("Error") {
                        self.running = false;
                    }
                    self.emu.status = msg;
                    self.emu.pending = false;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.emu.rx = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.emu.status = "Background task ended unexpectedly.".to_string();
                    self.emu.pending = false;
                }
            }
        }

        let Some(paths) = self.emu_paths() else {
            ui.label("No profile loaded — cannot detect MuMu paths.");
            return;
        };

        ui.horizontal(|ui| {
            ui.label("Instance:");
            ui.add(egui::TextEdit::singleline(&mut self.emu.instance).desired_width(80.0));
            if ui.button("Detect / Refresh").clicked() {
                self.emu_detect(&paths);
            }
        });

        if let Some(s) = &self.emu.detected {
            ui.label(format!("Name:      {}", if s.name.is_empty() { "<unknown>" } else { &s.name }));
            ui.label(format!("State:     {:?}", s.state));
            ui.label(format!("Version:   {}", s.version));
            ui.label(format!("Renderer:  {:?} ({})", s.renderer, s.renderer.as_str()));
            ui.label(format!(
                "Resolution: {}x{} @ {} dpi (mode: {})",
                s.resolution_width, s.resolution_height, s.resolution_dpi, s.resolution_mode
            ));
            match self.emu.window {
                Some((x, y, w, h)) => {
                    ui.label(format!("Window:    pos ({},{}) size {}x{}", x, y, w, h));
                }
                None => {
                    ui.label("Window:    <not available>");
                }
            }
            ui.label(format!(
                "Shared:    {}",
                s.shared_folder.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "<none>".into())
            ));
            ui.label(format!("ADB:       {}", if s.adb_serial.is_empty() { "<not running>" } else { &s.adb_serial }));
        }

        ui.separator();
        ui.label("Resolution (width / height / dpi):");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut self.emu.res_w).prefix("W: "));
            ui.add(egui::DragValue::new(&mut self.emu.res_h).prefix("H: "));
            ui.add(egui::DragValue::new(&mut self.emu.res_dpi).prefix("DPI: "));
            if ui.button("Apply Resolution").clicked() {
                if let Some(idx) = self.emu_index() {
                    let (w, h, d) = (self.emu.res_w, self.emu.res_h, self.emu.res_dpi);
                    self.emu.status = match self.rt.block_on(set_resolution(&paths, idx, w, h, d)) {
                        Ok(()) => format!("Resolution set to {}x{} @ {} dpi.", w, h, d),
                        Err(e) => format!("Error: {}", e),
                    };
                }
            }
        });

        ui.separator();
        ui.label("Renderer:");
        ui.horizontal(|ui| {
            egui::ComboBox::new("emu_renderer", "")
                .selected_text(&self.emu.renderer)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.emu.renderer, "vk".to_string(), "Vulkan (vk)");
                    ui.selectable_value(&mut self.emu.renderer, "dx".to_string(), "DirectX (dx)");
                });
            if ui.button("Apply Renderer").clicked() {
                if let Some(idx) = self.emu_index() {
                    let mode = if self.emu.renderer == "dx" { RendererMode::Dx } else { RendererMode::Vk };
                    self.emu.status = match self.rt.block_on(set_renderer(&paths, idx, mode)) {
                        Ok(()) => format!("Renderer set to {}.", mode.as_str()),
                        Err(e) => format!("Error: {}", e),
                    };
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut self.emu.density).prefix("Density DPI: "));
            if ui.button("Apply Density").clicked() {
                if let Some(idx) = self.emu_index() {
                    let d = self.emu.density;
                    self.emu.status = match self.rt.block_on(xbemod_emulator::set_density(&paths, idx, d)) {
                        Ok(()) => format!("Density set to {} dpi.", d),
                        Err(e) => format!("Error: {}", e),
                    };
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.emu.new_name).desired_width(180.0).hint_text("New instance name"));
            if ui.button("Rename").clicked() {
                if let Some(idx) = self.emu_index() {
                    let name = self.emu.new_name.clone();
                    self.emu.status = match self.rt.block_on(xbemod_emulator::rename_instance(&paths, idx, &name)) {
                        Ok(()) => format!("Renamed to '{}'.", name),
                        Err(e) => format!("Error: {}", e),
                    };
                }
            }
        });

        ui.separator();
        ui.label("Window (x / y / width / height):");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut self.emu.win_x).prefix("X: "));
            ui.add(egui::DragValue::new(&mut self.emu.win_y).prefix("Y: "));
            ui.add(egui::DragValue::new(&mut self.emu.win_w).prefix("W: "));
            ui.add(egui::DragValue::new(&mut self.emu.win_h).prefix("H: "));
            if ui.button("Apply Window").clicked() {
                if let Some(idx) = self.emu_index() {
                    let (x, y, w, h) = (self.emu.win_x, self.emu.win_y, self.emu.win_w, self.emu.win_h);
                    self.emu.status = match self.rt.block_on(set_window(&paths, idx, x, y, w, h)) {
                        Ok(()) => format!("Window set to pos ({},{}) size {}x{}.", x, y, w, h),
                        Err(e) => format!("Error: {}", e),
                    };
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Launch").clicked() {
                if let Some(idx) = self.emu_index() {
                    let auto = self.profile.as_ref().map(|p| p.config.general.auto_launch).unwrap_or(true);
                    let paths2 = paths.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let rt = match tokio::runtime::Runtime::new() {
                            Ok(rt) => rt,
                            Err(e) => {
                                let _ = tx.send(format!("Error: runtime: {}", e));
                                return;
                            }
                        };
                        let msg = match rt.block_on(launch_mumu(&paths2, idx, auto)) {
                            Ok(info) => format!("Instance {} launched ({}).", info.index, info.serial),
                            Err(e) => format!("Error: {}", e),
                        };
                        let _ = tx.send(msg);
                    });
                    self.emu.rx = Some(rx);
                    self.emu.pending = true;
                    self.emu.status = "Launching instance (this can take a while)...".to_string();
                }
            }
            if ui.button("Stop").clicked() {
                if let Some(idx) = self.emu_index() {
                    self.emu.status = match self.rt.block_on(stop_instance(&paths, idx)) {
                        Ok(()) => format!("Instance {} stopped.", idx),
                        Err(e) => format!("Error: {}", e),
                    };
                }
            }
            if ui.button("Read Window").clicked() {
                if let Some(idx) = self.emu_index() {
                    self.emu.window = self.rt.block_on(get_window_rect(&paths, idx)).unwrap_or(None);
                }
            }
        });

        if !self.emu.status.is_empty() {
            ui.separator();
            ui.label(&self.emu.status);
        }
    }
}