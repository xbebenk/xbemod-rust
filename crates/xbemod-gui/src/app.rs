//! egui ConfigApp implementation (modern VS Code / OpenCode-style layout).

use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use xbemod_common::{list_profiles, validate_config, BotConfig, Profile};
use xbemod_core::{Bot, CoCScreenConfig, RunState};
use xbemod_emulator::{
    connect_mumu_session, connect_mumu_session_with_progress, detect_mumu_paths, detect_settings, get_window_rect, launch_mumu,
    set_renderer, set_resolution, set_window, stop_instance, EmulatorSessionConfig,
    EmulatorSettings, MuMuPaths, RendererMode,
};

use crate::theme::apply_modern_theme;

/// A single log entry shown in the Logs tab.
#[derive(Clone, Debug)]
pub struct LogEntry {
    pub level: String,
    pub message: String,
    pub time: String,
}

static GLOBAL_LOGS: OnceLock<Arc<Mutex<Vec<LogEntry>>>> = OnceLock::new();

/// Shared global log buffer connected to both GUI actions and `tracing` events.
pub fn global_log_buffer() -> Arc<Mutex<Vec<LogEntry>>> {
    GLOBAL_LOGS
        .get_or_init(|| Arc::new(Mutex::new(Vec::new())))
        .clone()
}

/// Append a log entry into the global GUI log buffer (capped at 1000 entries).
pub fn push_global_log(level: &str, message: &str) {
    let buf_arc = global_log_buffer();
    let mut buffer = buf_arc.lock().unwrap();
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| {
            let s = d.as_secs() % 86400;
            format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
        })
        .unwrap_or_else(|_| "??:??:??".to_string());
    buffer.push(LogEntry {
        level: level.to_string(),
        message: message.to_string(),
        time,
    });
    if buffer.len() > 1000 {
        buffer.remove(0);
    }
}

fn init_bot_assets(bot: &mut Bot) -> anyhow::Result<()> {
    let assets_dir = std::path::Path::new("assets");
    bot.auto_upgrade_assets = xbemod_core::auto_upgrade::assets::AutoUpgradeAssets::load(
        &assets_dir.join("templates").join("auto_upgrade"),
    );
    let ocr_dir = assets_dir.join("ocr_symbols");
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    ocr.load_font("coc-ms", &ocr_dir.join("coc-ms"))?;
    ocr.load_font("coc-Builders", &ocr_dir.join("coc-Builders"))?;
    ocr.load_font("coc-upgrademenu-name", &ocr_dir.join("coc-upgrademenu-name"))?;
    ocr.load_font("coc-upgrademenu-cost", &ocr_dir.join("coc-upgrademenu-cost"))?;
    ocr.min_confidence = 0.60;
    Ok(())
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
            res_w: 1080,
            res_h: 760,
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
    pub settings_subtab: usize,
    pub running: bool,
    pub log_buffer: Arc<Mutex<Vec<LogEntry>>>,
    pub show_window: bool,
    pub emu: EmulatorTabState,
    pub bot_control: Option<Arc<Mutex<RunState>>>,
    pub log_collapsed: bool,
    pub log_filter: String,
    pub log_level_filter: String,
    pub vision_status: String,
    pub vision_scenery: String,
    pub profiles_dir: PathBuf,
    pub new_profile_name: String,
    pub config_status: String,
    pub config_status_err: bool,
    pub(crate) list_drafts: HashMap<String, String>,
    pub(crate) map_u32_drafts: HashMap<String, u32>,
    pub(crate) map_bool_drafts: HashMap<String, bool>,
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
        let profiles_dir = profile
            .as_ref()
            .and_then(|p| p.root.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(PROFILES_DIR));

        Self {
            profile,
            config,
            active_tab: 0,
            settings_subtab: 0,
            running: false,
            log_buffer: global_log_buffer(),
            show_window: true,
            emu,
            bot_control: None,
            log_collapsed: false,
            log_filter: String::new(),
            log_level_filter: String::new(),
            vision_status: String::new(),
            vision_scenery: String::new(),
            profiles_dir,
            new_profile_name: String::new(),
            config_status: String::new(),
            config_status_err: false,
            list_drafts: HashMap::new(),
            map_u32_drafts: HashMap::new(),
            map_bool_drafts: HashMap::new(),
            rt: tokio::runtime::Runtime::new().expect("failed to build tokio runtime"),
        }
    }

    fn set_config_status(&mut self, msg: impl Into<String>, is_err: bool) {
        self.config_status = msg.into();
        self.config_status_err = is_err;
    }

    fn add_log(&self, level: &str, message: &str) {
        let mut buffer = self.log_buffer.lock().unwrap();
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| {
                let s = d.as_secs() % 86400;
                format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
            })
            .unwrap_or_else(|_| "??:??:??".to_string());
        buffer.push(LogEntry {
            level: level.to_string(),
            message: message.to_string(),
            time,
        });
        if buffer.len() > 1000 {
            buffer.remove(0);
        }
    }

    /// Keep `self.config.general.instance` synchronized with `self.emu.instance`.
    pub(crate) fn sync_instance_to_config(&mut self) {
        self.config.general.instance = self.emu.instance.trim().to_string();
    }

    /// Build a validated Profile reflecting the current in-memory GUI `self.config`.
    pub(crate) fn build_runtime_profile(&mut self) -> anyhow::Result<Profile> {
        self.sync_instance_to_config();
        validate_config(&self.config)?;
        let mut profile = self
            .profile
            .clone()
            .ok_or_else(|| anyhow::anyhow!("no profile loaded"))?;
        profile.config = self.config.clone();
        Ok(profile)
    }

    /// Build an `EmulatorSessionConfig` from current GUI `self.config.general`.
    fn session_config_from_gui(&mut self) -> EmulatorSessionConfig {
        self.sync_instance_to_config();
        let mut sess_cfg = EmulatorSessionConfig::from(&self.config.general);
        let use_shared = self
            .config
            .general
            .background_mode
            .eq_ignore_ascii_case("SharedFolder");
        sess_cfg.use_shared_folder_capture = use_shared;
        sess_cfg.skip_disk_screenshot = !use_shared;
        sess_cfg
    }

    /// Save `self.config` to the active profile (or create one from `profile_name`).
    pub(crate) fn save_current_profile(&mut self) -> anyhow::Result<()> {
        self.sync_instance_to_config();
        validate_config(&self.config)?;

        let mut profile = match self.profile.take() {
            Some(p) => p,
            None => Profile::load(self.profiles_dir.join(&self.config.general.profile_name))?,
        };
        profile.config = self.config.clone();
        profile.save()?;
        let name = profile.name.clone();
        let path = profile.config_path.display().to_string();
        self.profile = Some(profile);

        let msg = format!("Saved profile '{}' ({}).", name, path);
        self.add_log("INFO", &msg);
        self.set_config_status(msg, false);
        Ok(())
    }

    /// Create and select a brand-new profile folder with `config.toml`.
    pub(crate) fn create_profile(&mut self, name: &str) -> anyhow::Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            anyhow::bail!("profile name must not be empty");
        }
        let target = self.profiles_dir.join(trimmed);
        if target.join("config.toml").exists() {
            anyhow::bail!("profile '{}' already exists", trimmed);
        }
        let mut profile = Profile::load(&target)?;
        profile.config.general.profile_name = trimmed.to_string();
        profile.save()?;
        self.emu.instance = profile.config.general.instance.clone();
        self.config = profile.config.clone();
        self.profile = Some(profile);
        let msg = format!("Created profile '{}'.", trimmed);
        self.add_log("INFO", &msg);
        self.set_config_status(msg, false);
        Ok(())
    }

    /// Build a one-shot Bot (launch/foreground, shared folder, capture) for actions.
    fn make_action_bot(&mut self) -> anyhow::Result<Bot> {
        let profile = self.build_runtime_profile()?;
        let sess_cfg = self.session_config_from_gui();

        let session = self.rt.block_on(connect_mumu_session(&sess_cfg))?;
        let mut bot = Bot::new(profile, session.emulator, session.capture);
        bot.package = session.package;
        bot.screenshot_path = session.screenshot_path;
        bot.screen_cfg = CoCScreenConfig::default();
        init_bot_assets(&mut bot)?;
        Ok(bot)
    }

    fn profile_names(&self) -> Vec<String> {
        list_profiles(&self.profiles_dir).unwrap_or_default()
    }

    fn reload_profile(&mut self, name: &str) {
        match Profile::load(self.profiles_dir.join(name)) {
            Ok(p) => {
                self.emu.instance = p.config.general.instance.clone();
                self.config = p.config.clone();
                self.profile = Some(p);
                let msg = format!("Loaded profile '{}'.", name);
                self.add_log("INFO", &msg);
                self.set_config_status(msg, false);
            }
            Err(e) => {
                let msg = format!("Load profile '{}': {}", name, e);
                self.add_log("ERROR", &msg);
                self.set_config_status(msg, true);
            }
        }
    }

    pub(crate) fn card(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        add: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        egui::Frame::group(ui.style())
            .fill(ui.visuals().panel_fill)
            .stroke(egui::Stroke::new(
                1.0_f32,
                ui.visuals().widgets.inactive.bg_stroke.color,
            ))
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
        self.poll_bg_messages();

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
                    .selected_text(if current.is_empty() {
                        "<select>".into()
                    } else {
                        current.clone()
                    })
                    .show_ui(ui, |ui| {
                        for n in &names {
                            ui.selectable_value(&mut selected, n.clone(), n);
                        }
                    });
                if selected != current && !selected.is_empty() {
                    self.reload_profile(&selected);
                }
                if ui.button("Save").clicked() {
                    if let Err(e) = self.save_current_profile() {
                        let msg = format!("Save error: {}", e);
                        self.add_log("ERROR", &msg);
                        self.set_config_status(msg, true);
                    }
                }
                if ui
                    .add_enabled(!current.is_empty(), egui::Button::new("Reload"))
                    .clicked()
                {
                    self.reload_profile(&current);
                }

                ui.separator();
                ui.label("Instance:");
                let inst_resp =
                    ui.add(egui::TextEdit::singleline(&mut self.emu.instance).desired_width(60.0));
                if inst_resp.changed() {
                    self.sync_instance_to_config();
                }

                if !self.config_status.is_empty() {
                    ui.separator();
                    let color = if self.config_status_err {
                        egui::Color32::from_rgb(248, 113, 113)
                    } else {
                        egui::Color32::from_rgb(74, 222, 128)
                    };
                    ui.colored_label(color, &self.config_status);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(if self.running {
                            "Stop Bot"
                        } else {
                            "Start Bot"
                        })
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
                let log_count = self.log_buffer.lock().unwrap().len();
                for (i, name) in NAV.iter().enumerate() {
                    let label = if i == 4 && log_count > 0 {
                        format!("{} ({})", name, log_count)
                    } else {
                        (*name).to_string()
                    };
                    if ui.selectable_label(self.active_tab == i, label).clicked() {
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

        // Compact 1-line status footer; full logs live in the Logs navbar tab.
        egui::TopBottomPanel::bottom("logpanel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (count, latest) = {
                    let buffer = self.log_buffer.lock().unwrap();
                    (buffer.len(), buffer.last().cloned())
                };
                if ui.button(format!("Logs ({})", count)).clicked() {
                    self.active_tab = 4;
                }
                ui.separator();
                if let Some(e) = latest {
                    let color = match e.level.as_str() {
                        "ERROR" => egui::Color32::from_rgb(248, 113, 113),
                        "WARN" => egui::Color32::from_rgb(251, 191, 36),
                        _ => ui.visuals().text_color(),
                    };
                    ui.colored_label(
                        color,
                        egui::RichText::new(format!("[{}] {}: {}", e.time, e.level, e.message))
                            .monospace(),
                    );
                } else {
                    ui.label("No log entries yet.");
                }
            });
        });

        if self.running || self.emu.pending {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

impl ConfigApp {
    fn dashboard_tab(&mut self, ui: &mut egui::Ui) {
        let profile_name = self
            .profile
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let emulator = self.config.general.emulator.clone();
        let bg_mode = self.config.general.background_mode.clone();
        let input_mode = self.config.general.input_mode;
        let strategy = self.config.attack.strategy.clone();

        self.card(ui, "Profile", |s, ui| {
            ui.label(format!(
                "Folder:   {}",
                if profile_name.is_empty() {
                    "<none>"
                } else {
                    &profile_name
                }
            ));
            ui.label(format!("Name:     {}", s.config.general.profile_name));
            ui.label(format!("Emulator: {} ({})", emulator, bg_mode));
            ui.label(format!("Input:    {:?}", input_mode));
            ui.label(format!("Strategy: {}", strategy));
            ui.label(format!(
                "Status:   {}",
                if s.running { "Running" } else { "Idle" }
            ));

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Create Profile:");
                ui.add(
                    egui::TextEdit::singleline(&mut s.new_profile_name)
                        .desired_width(160.0)
                        .hint_text("New profile name"),
                );
                if ui.button("Create").clicked() {
                    let name = s.new_profile_name.clone();
                    match s.create_profile(&name) {
                        Ok(()) => s.new_profile_name.clear(),
                        Err(e) => {
                            let msg = format!("Create error: {}", e);
                            s.add_log("ERROR", &msg);
                            s.set_config_status(msg, true);
                        }
                    }
                }
            });
        });

        let status = self.emu.status.clone();
        let inst = self.emu.instance.clone();
        self.card(ui, "Emulator", |_s, ui| {
            ui.label(format!("Instance: {}", inst));
            ui.label(if status.is_empty() {
                "<no status>"
            } else {
                &status
            });
        });

        let recent: Vec<LogEntry> = {
            let buf = self.log_buffer.lock().unwrap();
            buf.iter().rev().take(6).cloned().collect()
        };
        self.card(ui, "Recent Activity", |s, ui| {
            if recent.is_empty() {
                ui.label("<no activity yet>");
            } else {
                for e in &recent {
                    let color = match e.level.as_str() {
                        "ERROR" => egui::Color32::from_rgb(248, 113, 113),
                        "WARN" => egui::Color32::from_rgb(251, 191, 36),
                        _ => ui.visuals().text_color(),
                    };
                    ui.colored_label(
                        color,
                        egui::RichText::new(format!("[{}] {}: {}", e.time, e.level, e.message))
                            .monospace(),
                    );
                }
                ui.add_space(4.0);
                if ui.small_button("Open Full Logs").clicked() {
                    s.active_tab = 4;
                }
            }
        });
    }

    fn village_tab(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Actions", |s, ui| {
            if ui.button("Collect Resources").clicked() {
                s.vision_status = match s.make_action_bot() {
                    Ok(mut b) => match s.rt.block_on(xbemod_core::village::collect_resources(&mut b))
                    {
                        Ok(()) => "collect: ok".to_string(),
                        Err(e) => format!("collect error: {}", e),
                    },
                    Err(e) => format!("collect error: {}", e),
                };
            }
            ui.label(&s.vision_status);
        });
    }

    fn vision_tab(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Village Size / Stone / Tree", |s, ui| {
            ui.horizontal(|ui| {
                if ui.button("Get Village Size").clicked() {
                    s.vision_status = match s.make_action_bot() {
                        Ok(mut b) => s
                            .rt
                            .block_on(async {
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
                        Ok(mut b) => s
                            .rt
                            .block_on(async {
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
                        Ok(mut b) => s
                            .rt
                            .block_on(async {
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
                            .join("templates")
                            .join("upgrade")
                            .join("corner.png");
                        let font = std::path::PathBuf::from("assets")
                            .join("ocr_symbols")
                            .join("coc-upgrademenu-name");
                        s.rt
                            .block_on(async {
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
        ui.horizontal_wrapped(|ui| {
            ui.label("Level:");
            for (lvl, label) in [("", "All"), ("INFO", "INFO"), ("WARN", "WARN"), ("ERROR", "ERROR")]
            {
                if ui
                    .selectable_label(self.log_level_filter == lvl, label)
                    .clicked()
                {
                    self.log_level_filter = lvl.to_string();
                }
            }
            ui.separator();
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut self.log_filter)
                    .desired_width(180.0)
                    .hint_text("Filter text..."),
            );
            if ui.button("Copy All").clicked() {
                let text = self.filtered_log_lines().join("\n");
                ui.ctx().output_mut(|o| o.copied_text = text);
            }
            if ui.button("Clear").clicked() {
                self.log_buffer.lock().unwrap().clear();
            }
        });
        ui.separator();

        let level_filter = self.log_level_filter.clone();
        let text_filter = self.log_filter.to_lowercase();
        let buffer = self.log_buffer.lock().unwrap();

        egui::Frame::group(ui.style())
            .fill(ui.visuals().extreme_bg_color)
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut shown = 0usize;
                        for e in buffer.iter().rev() {
                            if !level_filter.is_empty() && e.level != level_filter {
                                continue;
                            }
                            if !text_filter.is_empty()
                                && !e.message.to_lowercase().contains(&text_filter)
                                && !e.level.to_lowercase().contains(&text_filter)
                            {
                                continue;
                            }
                            let color = match e.level.as_str() {
                                "ERROR" => egui::Color32::from_rgb(248, 113, 113),
                                "WARN" => egui::Color32::from_rgb(251, 191, 36),
                                _ => egui::Color32::from_rgb(220, 224, 235),
                            };
                            ui.colored_label(
                                color,
                                egui::RichText::new(format!(
                                    "[{}] {:<5} {}",
                                    e.time, e.level, e.message
                                ))
                                .monospace(),
                            );
                            shown += 1;
                        }
                        if shown == 0 {
                            ui.label("No matching log entries.");
                        }
                    });
            });
    }

    fn filtered_log_lines(&self) -> Vec<String> {
        let text_filter = self.log_filter.to_lowercase();
        let buffer = self.log_buffer.lock().unwrap();
        buffer
            .iter()
            .filter(|e| {
                (self.log_level_filter.is_empty() || e.level == self.log_level_filter)
                    && (text_filter.is_empty()
                        || e.message.to_lowercase().contains(&text_filter)
                        || e.level.to_lowercase().contains(&text_filter))
            })
            .map(|e| format!("[{}] {:<5} {}", e.time, e.level, e.message))
            .collect()
    }

    fn emu_paths(&self) -> Option<MuMuPaths> {
        let cfg = &self.config.general;
        detect_mumu_paths(&cfg.install_dir, &cfg.adb_path).ok()
    }

    fn emu_index(&self) -> Option<u32> {
        self.emu.instance.trim().parse::<u32>().ok()
    }

    fn start_bot(&mut self) {
        if self.running {
            return;
        }
        let profile = match self.build_runtime_profile() {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("Cannot start bot: {}", e);
                self.add_log("ERROR", &msg);
                self.set_config_status(msg, true);
                return;
            }
        };
        let sess_cfg = self.session_config_from_gui();

        let control = Arc::new(Mutex::new(RunState::Running));
        self.bot_control = Some(control.clone());

        let (tx, rx) = std::sync::mpsc::channel();
        self.emu.rx = Some(rx);
        self.emu.pending = true;
        self.emu.status = "Starting bot...".to_string();
        self.running = true;

        let tx_prog = tx.clone();
        std::thread::spawn(move || {
            let msg = (|| -> anyhow::Result<String> {
                let rt = tokio::runtime::Runtime::new()?;
                rt.block_on(async move {
                    let session = connect_mumu_session_with_progress(&sess_cfg, |step| {
                        let _ = tx_prog.send(format!("PROGRESS:{}", step));
                    })
                    .await?;
                    let _ = tx_prog.send("PROGRESS:Bot running.".to_string());
                    let mut bot = Bot::new(profile, session.emulator, session.capture);
                    bot.control = control;
                    bot.package = session.package;
                    bot.screenshot_path = session.screenshot_path;
                    bot.screen_cfg = CoCScreenConfig::default();
                    init_bot_assets(&mut bot)?;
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
                self.emu.status = format!(
                    "Detected settings for instance {} (state {:?}).",
                    idx, s.state
                );
                self.emu.detected = Some(s);
            }
            Err(e) => {
                self.emu.status = format!("Detect error: {}", e);
            }
        }
    }

    fn poll_bg_messages(&mut self) {
        let Some(rx) = self.emu.rx.take() else {
            return;
        };
        let mut keep = true;
        loop {
            match rx.try_recv() {
                Ok(msg) => {
                    if let Some(step) = msg.strip_prefix("PROGRESS:") {
                        self.emu.status = step.to_string();
                    } else {
                        if msg == "Bot stopped." || msg.starts_with("Error") {
                            self.running = false;
                        }
                        if msg.starts_with("Error") {
                            self.add_log("ERROR", &msg);
                            self.set_config_status(msg.clone(), true);
                        } else {
                            self.add_log("INFO", &msg);
                        }
                        self.emu.status = msg;
                        self.emu.pending = false;
                        keep = false;
                        break;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    self.emu.status = "Background task ended unexpectedly.".to_string();
                    self.emu.pending = false;
                    keep = false;
                    break;
                }
            }
        }
        if keep {
            self.emu.rx = Some(rx);
        }
    }

    pub(crate) fn emulator_tab(&mut self, ui: &mut egui::Ui) {

        let Some(paths) = self.emu_paths() else {
            ui.label("Cannot detect MuMu paths - check General -> Install Dir / ADB Path.");
            return;
        };

        ui.horizontal(|ui| {
            ui.label("Instance:");
            let resp =
                ui.add(egui::TextEdit::singleline(&mut self.emu.instance).desired_width(80.0));
            if resp.changed() {
                self.sync_instance_to_config();
            }
            if ui.button("Detect / Refresh").clicked() {
                self.emu_detect(&paths);
            }
        });

        if let Some(s) = &self.emu.detected {
            ui.label(format!(
                "Name:       {}",
                if s.name.is_empty() {
                    "<unknown>"
                } else {
                    &s.name
                }
            ));
            ui.label(format!("State:      {:?}", s.state));
            ui.label(format!("Version:    {}", s.version));
            ui.label(format!(
                "Renderer:   {:?} ({})",
                s.renderer,
                s.renderer.as_str()
            ));
            ui.label(format!(
                "Resolution: {}x{} @ {} dpi (mode: {})",
                s.resolution_width, s.resolution_height, s.resolution_dpi, s.resolution_mode
            ));
            match self.emu.window {
                Some((x, y, w, h)) => {
                    ui.label(format!("Window:     pos ({},{}) size {}x{}", x, y, w, h));
                }
                None => {
                    ui.label("Window:     <not available>");
                }
            }
            ui.label(format!(
                "Shared:     {}",
                s.shared_folder
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "<none>".into())
            ));
            ui.label(format!(
                "ADB:        {}",
                if s.adb_serial.is_empty() {
                    "<not running>"
                } else {
                    &s.adb_serial
                }
            ));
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
                    self.emu.status =
                        match self.rt.block_on(set_resolution(&paths, idx, w, h, d)) {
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
                    ui.selectable_value(
                        &mut self.emu.renderer,
                        "vk".to_string(),
                        "Vulkan (vk)",
                    );
                    ui.selectable_value(
                        &mut self.emu.renderer,
                        "dx".to_string(),
                        "DirectX (dx)",
                    );
                });
            if ui.button("Apply Renderer").clicked() {
                if let Some(idx) = self.emu_index() {
                    let mode = if self.emu.renderer == "dx" {
                        RendererMode::Dx
                    } else {
                        RendererMode::Vk
                    };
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
                    self.emu.status =
                        match self.rt.block_on(xbemod_emulator::set_density(&paths, idx, d)) {
                            Ok(()) => format!("Density set to {} dpi.", d),
                            Err(e) => format!("Error: {}", e),
                        };
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.emu.new_name)
                    .desired_width(180.0)
                    .hint_text("New instance name"),
            );
            if ui.button("Rename").clicked() {
                if let Some(idx) = self.emu_index() {
                    let name = self.emu.new_name.clone();
                    self.emu.status = match self
                        .rt
                        .block_on(xbemod_emulator::rename_instance(&paths, idx, &name))
                    {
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
                    let (x, y, w, h) = (
                        self.emu.win_x,
                        self.emu.win_y,
                        self.emu.win_w,
                        self.emu.win_h,
                    );
                    self.emu.status =
                        match self.rt.block_on(set_window(&paths, idx, x, y, w, h)) {
                            Ok(()) => {
                                format!("Window set to pos ({},{}) size {}x{}.", x, y, w, h)
                            }
                            Err(e) => format!("Error: {}", e),
                        };
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Launch").clicked() {
                if let Some(idx) = self.emu_index() {
                    let auto = self.config.general.auto_launch;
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
                            Ok(info) => {
                                format!("Instance {} launched ({}).", info.index, info.serial)
                            }
                            Err(e) => format!("Error: {}", e),
                        };
                        let _ = tx.send(msg);
                    });
                    self.emu.rx = Some(rx);
                    self.emu.pending = true;
                    self.emu.status =
                        "Launching instance (this can take a while)...".to_string();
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
                    self.emu.window = self
                        .rt
                        .block_on(get_window_rect(&paths, idx))
                        .unwrap_or(None);
                }
            }
        });

        if !self.emu.status.is_empty() {
            ui.separator();
            ui.label(&self.emu.status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xbemod_common::InputMode;

    fn make_test_app(profiles_dir: PathBuf, profile: Option<Profile>) -> ConfigApp {
        let config = profile
            .as_ref()
            .map(|p| p.config.clone())
            .unwrap_or_default();
        let mut emu = EmulatorTabState::default();
        if let Some(p) = &profile {
            emu.instance = p.config.general.instance.clone();
        }
        ConfigApp {
            profile,
            config,
            active_tab: 0,
            settings_subtab: 0,
            running: false,
            log_buffer: global_log_buffer(),
            show_window: true,
            emu,
            bot_control: None,
            log_collapsed: false,
            log_filter: String::new(),
            log_level_filter: String::new(),
            vision_status: String::new(),
            vision_scenery: String::new(),
            profiles_dir,
            new_profile_name: String::new(),
            config_status: String::new(),
            config_status_err: false,
            list_drafts: HashMap::new(),
            map_u32_drafts: HashMap::new(),
            map_bool_drafts: HashMap::new(),
            rt: tokio::runtime::Runtime::new().unwrap(),
        }
    }

    #[test]
    fn runtime_profile_and_save_persist_gui_edits() {
        let dir = std::env::temp_dir().join(format!("xbemod_gui_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let profile = Profile::load(dir.join("TestVillage")).unwrap();
        let mut app = make_test_app(dir.clone(), Some(profile));

        app.emu.instance = "3".to_string();
        app.config.general.input_mode = InputMode::LegacyAdb;
        app.config.general.background_mode = "Adb".to_string();
        app.config.attack.strategy = "CSV".to_string();
        app.config.search.filters.min_gold = 250_000;
        app.config.upgrade.priority.push("XBow".to_string());
        app.config.donate.request_troops.push("Yeti".to_string());

        // Runtime profile & session config must reflect unsaved GUI edits immediately.
        let rt_profile = app.build_runtime_profile().unwrap();
        assert_eq!(rt_profile.config.general.instance, "3");
        assert_eq!(rt_profile.config.general.input_mode, InputMode::LegacyAdb);
        assert_eq!(rt_profile.config.attack.strategy, "CSV");
        assert_eq!(rt_profile.config.search.filters.min_gold, 250_000);

        let sess = app.session_config_from_gui();
        assert_eq!(sess.instance, "3");
        assert!(!sess.use_shared_folder_capture);
        assert!(sess.skip_disk_screenshot);

        // Save must persist to disk and reload identically.
        app.save_current_profile().unwrap();
        let reloaded = Profile::load(dir.join("TestVillage")).unwrap();
        assert_eq!(reloaded.config.general.instance, "3");
        assert_eq!(reloaded.config.general.input_mode, InputMode::LegacyAdb);
        assert_eq!(reloaded.config.attack.strategy, "CSV");
        assert_eq!(reloaded.config.search.filters.min_gold, 250_000);
        assert!(reloaded.config.upgrade.priority.iter().any(|x| x == "XBow"));
        assert!(reloaded
            .config
            .donate
            .request_troops
            .iter()
            .any(|x| x == "Yeti"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_profile_writes_config_toml() {
        let dir =
            std::env::temp_dir().join(format!("xbemod_gui_create_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut app = make_test_app(dir.clone(), None);

        app.create_profile("VillageTwo").unwrap();
        assert_eq!(app.config.general.profile_name, "VillageTwo");
        assert!(dir.join("VillageTwo").join("config.toml").exists());
        assert_eq!(app.profile_names(), vec!["VillageTwo".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}



