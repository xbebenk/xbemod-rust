//! egui ConfigApp implementation.

use eframe::egui;
use xbemod_common::{BotConfig, Profile};
use xbemod_core::{Bot, CoCScreenConfig, RunState};
use xbemod_emulator::{
    build_control, check_shared_folder, detect_mumu_paths, detect_settings, ensure_app_foreground,
    get_window_rect, launch_mumu, resolve_shared_folder, set_renderer, set_resolution, set_window,
    stop_instance, EmulatorSettings, MuMuPaths, RendererMode,
};
use xbemod_vision::SharedFolderCapture;
use std::sync::{Arc, Mutex};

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
    rt: tokio::runtime::Runtime,
}

const TABS: &[&str] = &[
    "General",
    "Attack",
    "Search",
    "Upgrade",
    "Donate",
    "Notify",
    "Scheduler",
    "Advanced",
    "Profiles",
    "Logs",
    "Emulator",
];

impl ConfigApp {
    pub fn new(_cc: &eframe::CreationContext<'_>, profile: Option<Profile>) -> Self {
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
}

impl eframe::App for ConfigApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(p) = &self.profile {
                    ui.label(format!("Profile: {}", p.name));
                } else {
                    ui.label("Profile: <none>");
                }
                ui.separator();
                if ui.button(if self.running { "Stop" } else { "Start" }).clicked() {
                    if self.running {
                        self.stop_bot();
                    } else {
                        self.start_bot();
                    }
                }
                ui.separator();
                if ui.button("Minimize to Tray").clicked() {
                    self.show_window = false;
                }
            });
        });

        egui::SidePanel::left("tabs").show(ctx, |ui| {
            ui.heading("xbeMod");
            ui.separator();
            for (i, tab) in TABS.iter().enumerate() {
                if ui.selectable_label(self.active_tab == i, *tab).clicked() {
                    self.active_tab = i;
                }
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(TABS[self.active_tab]);
            ui.separator();
            match self.active_tab {
                0 => self.general_tab(ui),
                1 => self.attack_tab(ui),
                2 => self.search_tab(ui),
                3 => self.upgrade_tab(ui),
                4 => self.donate_tab(ui),
                5 => self.notify_tab(ui),
                6 => self.scheduler_tab(ui),
                7 => self.advanced_tab(ui),
                8 => self.profiles_tab(ui),
                9 => self.logs_tab(ui),
                10 => self.emulator_tab(ui),
                _ => {}
            }
        });

        if self.running || self.emu.pending {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

impl ConfigApp {
    fn general_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("General Settings");
        if let Some(p) = &self.profile {
            ui.label(format!("Name: {}", p.name));
        }
        ui.label(format!("Emulator: {}", self.config.general.emulator));
    }

    fn attack_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Attack Settings");
        egui::ComboBox::new("attack_strategy", "Strategy")
            .selected_text(&self.config.attack.strategy)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.config.attack.strategy, "SmartFarm".to_string(), "Smart Farm");
                ui.selectable_value(&mut self.config.attack.strategy, "CSV".to_string(), "CSV Attack");
                ui.selectable_value(&mut self.config.attack.strategy, "RedArea".to_string(), "Red Area");
                ui.selectable_value(&mut self.config.attack.strategy, "SmartZap".to_string(), "Smart Zap");
            });
    }

    fn search_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Search Settings");
        ui.checkbox(&mut self.config.search.enabled, "Enabled");
        ui.add(egui::DragValue::new(&mut self.config.search.filters.min_gold).prefix("Min Gold: "));
    }

    fn upgrade_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Upgrade Settings");
        ui.label("Priorities:");
        for p in &self.config.upgrade.priority {
            ui.label(p);
        }
    }

    fn donate_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Donate Settings");
        ui.label("Request: ");
        for t in &self.config.donate.request_troops {
            ui.label(t);
        }
    }

    fn notify_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Notify Settings (post-v1 placeholder)");
        ui.label("Discord webhook, Telegram, Pushbullet coming soon.");
    }

    fn scheduler_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Scheduler Settings");
        ui.checkbox(&mut self.config.scheduler.clock_tower, "Clock Tower Boost");
        ui.checkbox(&mut self.config.scheduler.shield_check, "Shield Check");
    }

    fn advanced_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Advanced Settings");
        ui.add(egui::DragValue::new(&mut self.config.advanced.ocr_confidence)
            .range(0.0..=1.0)
            .prefix("OCR Confidence: "));
        ui.add(egui::DragValue::new(&mut self.config.advanced.template_confidence)
            .range(0.0..=1.0)
            .prefix("Template Confidence: "));
    }

    fn profiles_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Profiles");
        ui.label("Profile management coming soon.");
    }

    fn logs_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Bot Logs");
        let buffer = self.log_buffer.lock().unwrap();
        for entry in buffer.iter().rev().take(50) {
            ui.label(format!("[{}] {}: {}", entry.time, entry.level, entry.message));
        }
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
                    let emulator = build_control(&paths, &info);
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

        ui.heading("Emulator Control");
        ui.separator();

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
