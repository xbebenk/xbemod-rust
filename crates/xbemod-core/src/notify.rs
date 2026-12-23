//! Discord webhook notifications using Windows built-in `curl.exe` (zero extra deps).
//!
//! Designed to be non-blocking, safe on UTF-8/emoji payloads (sent via temp files,
//! never command-line JSON), and resilient against spam via per-key cooldowns.

use crate::attack::report::{AttackReportEntry, SessionLootReport};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use xbemod_common::NotifyConfig;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_SCREENSHOT_BYTES: u64 = 8 * 1024 * 1024;
const DEFAULT_ERROR_COOLDOWN: Duration = Duration::from_secs(300);
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Known notification event names (used for UI presets and filtering).
pub const ALL_EVENT_NAMES: &[&str] = &[
    "BotStarted",
    "BotStopped",
    "BotError",
    "UpdateRequired",
    "AttackLoot",
    "LootSummary",
    "UpgradeStarted",
    "ManualAction",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyEvent {
    BotStarted,
    BotStopped,
    BotError,
    UpdateRequired,
    AttackLoot,
    LootSummary,
    UpgradeStarted,
    ManualAction,
    ClanGamesStarted,
    ClanGamesCompleted,
}

impl NotifyEvent {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BotStarted => "BotStarted",
            Self::BotStopped => "BotStopped",
            Self::BotError => "BotError",
            Self::UpdateRequired => "UpdateRequired",
            Self::AttackLoot => "AttackLoot",
            Self::LootSummary => "LootSummary",
            Self::UpgradeStarted => "UpgradeStarted",
            Self::ManualAction => "ManualAction",
            Self::ClanGamesStarted => "ClanGamesStarted",
            Self::ClanGamesCompleted => "ClanGamesCompleted",
        }
    }

    pub const fn default_ping(self) -> bool {
        matches!(self, Self::BotError | Self::UpdateRequired | Self::ManualAction)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifySeverity {
    Info,
    Success,
    Warning,
    Error,
}

impl NotifySeverity {
    pub const fn color(self) -> u32 {
        match self {
            Self::Info => 0x3B82F6,
            Self::Success => 0x22C55E,
            Self::Warning => 0xF59E0B,
            Self::Error => 0xEF4444,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NotifyContext {
    pub profile_name: String,
    pub emulator: String,
    pub instance: String,
    pub account_label: Option<String>,
}

impl NotifyContext {
    pub fn new(profile_name: String, emulator: String, instance: String) -> Self {
        Self {
            profile_name,
            emulator,
            instance,
            account_label: None,
        }
    }

    pub fn label(&self) -> String {
        let base = format!("{} - {} - {}", self.profile_name, self.emulator, self.instance);
        match self.account_label.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(acc) => format!("{} | {}", base, acc),
            None => base,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NotifyMessage {
    pub event: NotifyEvent,
    pub severity: NotifySeverity,
    pub title: String,
    pub description: String,
    pub fields: Vec<(String, String, bool)>,
    pub ping: bool,
    pub screenshot_path: Option<PathBuf>,
    /// If true, remove `screenshot_path` after the send finishes (for temp PNG captures).
    pub delete_screenshot_after_send: bool,
    pub cooldown_key: Option<String>,
    pub cooldown: Duration,
}

/// Returns true if Discord webhook is configured and `event` passes `cfg.events`.
/// When `cfg.events` is empty, all events are enabled by default.
pub fn is_event_enabled(cfg: &NotifyConfig, event: NotifyEvent) -> bool {
    let url = cfg.discord_webhook.trim();
    if url.is_empty() || !is_valid_discord_webhook(url) {
        return false;
    }
    if cfg.events.is_empty() {
        return true;
    }
    let target = event.as_str();
    cfg.events.iter().any(|e| {
        let t = e.trim();
        t == "*" || t.eq_ignore_ascii_case("all") || t.eq_ignore_ascii_case(target)
    })
}

/// Basic validation so we only post to legitimate Discord webhook endpoints.
pub fn is_valid_discord_webhook(url: &str) -> bool {
    let u = url.trim();
    u.starts_with("https://discord.com/api/webhooks/")
        || u.starts_with("https://discordapp.com/api/webhooks/")
        || u.starts_with("https://canary.discord.com/api/webhooks/")
        || u.starts_with("https://ptb.discord.com/api/webhooks/")
}

fn sanitize_user_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    if !id.is_empty() && id.len() >= 15 && id.len() <= 22 && id.bytes().all(|b| b.is_ascii_digit()) {
        Some(id.to_string())
    } else {
        None
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

/// Format UTC timestamp as RFC3339 (`YYYY-MM-DDTHH:MM:SSZ`) using std only.
pub fn rfc3339_utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3600;
    let min = (sod % 3600) / 60;
    let sec = sod % 60;

    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", year, m, d, hour, min, sec)
}

pub fn format_duration_hms(total_secs: u64) -> String {
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{}h {:02}m {:02}s", h, m, s)
    } else if m > 0 {
        format!("{}m {:02}s", m, s)
    } else {
        format!("{}s", s)
    }
}

pub fn format_number(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn build_discord_payload(
    cfg: &NotifyConfig,
    ctx: &NotifyContext,
    msg: &NotifyMessage,
    has_attachment: bool,
) -> Value {
    let fields: Vec<Value> = msg
        .fields
        .iter()
        .take(25)
        .map(|(name, value, inline)| {
            json!({
                "name": truncate_chars(name, 256),
                "value": truncate_chars(if value.is_empty() { "-" } else { value }, 1024),
                "inline": *inline,
            })
        })
        .collect();

    let mut embed = json!({
        "title": truncate_chars(&msg.title, 256),
        "description": truncate_chars(&msg.description, 4000),
        "color": msg.severity.color(),
        "fields": fields,
        "footer": {
            "text": truncate_chars(&format!("{} | {}", ctx.label(), msg.event.as_str()), 2048)
        },
        "timestamp": rfc3339_utc_now(),
    });

    if has_attachment {
        embed["image"] = json!({ "url": "attachment://screen.png" });
    }

    let ping_uid = if msg.ping {
        sanitize_user_id(&cfg.discord_user_id)
    } else {
        None
    };

    if let Some(uid) = ping_uid {
        json!({
            "username": "xbeMod",
            "content": format!("<@{}>", uid),
            "allowed_mentions": { "users": [uid] },
            "embeds": [embed],
        })
    } else {
        json!({
            "username": "xbeMod",
            "allowed_mentions": { "parse": [] },
            "embeds": [embed],
        })
    }
}

struct TempFilesGuard(Vec<PathBuf>);

impl Drop for TempFilesGuard {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

fn next_temp_path(ext: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("xbemod_discord_{}_{}.{}", pid, id, ext))
}

/// Save an in-memory screenshot into a unique temp PNG for Discord upload.
pub fn save_temp_image_png(img: &xbemod_vision::Image) -> Option<PathBuf> {
    let path = next_temp_path("shot.png");
    match img.save(&path) {
        Ok(()) => Some(path),
        Err(e) => {
            let _ = fs::remove_file(&path);
            tracing::warn!("Gagal menyimpan temp screenshot untuk Discord: {}", e);
            None
        }
    }
}

fn usable_screenshot(path: Option<&Path>) -> Option<&Path> {
    let p = path?;
    let meta = fs::metadata(p).ok()?;
    if meta.is_file() && meta.len() > 0 && meta.len() <= MAX_SCREENSHOT_BYTES {
        Some(p)
    } else {
        None
    }
}

/// Synchronously sends a Discord webhook payload via Windows `curl.exe`.
/// Never logs or embeds the secret webhook URL in returned error messages.
pub fn send_discord_sync(
    webhook_url: &str,
    payload: &Value,
    screenshot_path: Option<&Path>,
) -> Result<()> {
    let url = webhook_url.trim();
    if url.is_empty() {
        bail!("Discord webhook URL masih kosong");
    }
    if !is_valid_discord_webhook(url) {
        bail!("Discord webhook URL tidak valid (harus https://discord.com/api/webhooks/...)");
    }

    let mut guard = TempFilesGuard(Vec::new());
    let json_path = next_temp_path("json");
    let json_bytes = serde_json::to_vec(payload).context("Gagal serialize JSON Discord")?;
    fs::write(&json_path, &json_bytes).context("Gagal menulis temp file payload Discord")?;
    guard.0.push(json_path.clone());

    let mut png_copy_path: Option<PathBuf> = None;
    if let Some(src) = usable_screenshot(screenshot_path) {
        let dst = next_temp_path("png");
        if fs::copy(src, &dst).is_ok() {
            guard.0.push(dst.clone());
            png_copy_path = Some(dst);
        }
    }

    let mut cmd = Command::new("curl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.args([
        "--silent",
        "--show-error",
        "--connect-timeout",
        "10",
        "--max-time",
        "15",
        "-w",
        "\n%{http_code}",
    ]);

    if let Some(ref png) = png_copy_path {
        let json_arg = format!("payload_json=<{};type=application/json", json_path.display());
        let file_arg = format!("files[0]=@{};filename=screen.png;type=image/png", png.display());
        cmd.arg("-F").arg(json_arg).arg("-F").arg(file_arg);
    } else {
        let data_arg = format!("@{}", json_path.display());
        cmd.args(["-H", "Content-Type: application/json", "--data-binary"])
            .arg(data_arg);
    }
    cmd.arg(url);

    let output = cmd
        .output()
        .map_err(|e| anyhow!("Gagal menjalankan curl.exe: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() {
        let detail = stderr.trim();
        let detail = if detail.is_empty() {
            format!("exit status {}", output.status)
        } else {
            detail.to_string()
        };
        bail!("curl.exe gagal: {}", detail);
    }

    let status_code: u16 = stdout
        .lines()
        .last()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0);

    if (200..300).contains(&status_code) {
        return Ok(());
    }
    if status_code == 429 {
        bail!("Discord rate limited (HTTP 429)");
    }
    bail!("Discord menolak webhook (HTTP {})", status_code);
}

/// Sends a test embed immediately (ignores `events` filter and cooldown).
pub fn send_test_discord(cfg: &NotifyConfig, ctx: &NotifyContext) -> Result<()> {
    let url = cfg.discord_webhook.trim();
    let msg = NotifyMessage {
        event: NotifyEvent::ManualAction,
        severity: NotifySeverity::Success,
        title: xbemod_common::tr("notify.test_title").to_string(),
        description: xbemod_common::tr("notify.test_desc").to_string(),
        fields: vec![
            (xbemod_common::tr("notify.field_profile").to_string(), ctx.profile_name.clone(), true),
            (
                xbemod_common::tr("notify.field_emulator").to_string(),
                format!("{} ({})", ctx.emulator, ctx.instance),
                true,
            ),
            (
                xbemod_common::tr("notify.field_event_filter").to_string(),
                if cfg.events.is_empty() {
                    xbemod_common::tr("notify.all_events").to_string()
                } else {
                    cfg.events.join(", ")
                },
                false,
            ),
        ],
        ping: sanitize_user_id(&cfg.discord_user_id).is_some(),
        screenshot_path: None,
        delete_screenshot_after_send: false,
        cooldown_key: None,
        cooldown: Duration::ZERO,
    };
    let payload = build_discord_payload(cfg, ctx, &msg, false);
    send_discord_sync(url, &payload, None)
}

fn loot_summary_fields(report: &SessionLootReport, elapsed_secs: u64) -> Vec<(String, String, bool)> {
    vec![
        (
            xbemod_common::tr("notify.field_duration").to_string(),
            format_duration_hms(elapsed_secs),
            true,
        ),
        (
            xbemod_common::tr("notify.field_attacks_wins").to_string(),
            format!("{} / {}", report.total_attacks, report.total_wins),
            true,
        ),
        (
            xbemod_common::tr("notify.field_searches").to_string(),
            format_number(report.total_searches as u64),
            true,
        ),
        (
            xbemod_common::tr("notify.field_gold").to_string(),
            format_number(report.total_gold),
            true,
        ),
        (
            xbemod_common::tr("notify.field_elixir").to_string(),
            format_number(report.total_elixir),
            true,
        ),
        (
            xbemod_common::tr("notify.field_dark").to_string(),
            format_number(report.total_dark),
            true,
        ),
    ]
}

/// Stateful per-bot notifier with per-key anti-spam cooldowns.
pub struct Notifier {
    config: NotifyConfig,
    ctx: NotifyContext,
    cooldowns: HashMap<String, Instant>,
}

impl Notifier {
    pub fn new(config: NotifyConfig, profile_name: String, emulator: String, instance: String) -> Self {
        Self {
            config,
            ctx: NotifyContext::new(profile_name, emulator, instance),
            cooldowns: HashMap::new(),
        }
    }

    pub fn update_account(&mut self, account_label: Option<String>) {
        self.ctx.account_label = account_label;
    }

    pub fn account_key(&self) -> &str {
        self.ctx.account_label.as_deref().unwrap_or("default")
    }
    pub fn is_enabled(&self, event: NotifyEvent) -> bool {
        is_event_enabled(&self.config, event)
    }

    pub fn should_capture_attack_screenshot(&self) -> bool {
        self.config.discord_attach_screenshot && self.is_enabled(NotifyEvent::AttackLoot)
    }

    pub fn loot_summary_interval(&self) -> Option<Duration> {
        let mins = self.config.loot_summary_interval_mins;
        (mins > 0).then(|| Duration::from_secs(mins.saturating_mul(60)))
    }

    fn prepare(&mut self, msg: &NotifyMessage) -> Option<(String, Value, Option<PathBuf>)> {
        if !is_event_enabled(&self.config, msg.event) {
            return None;
        }
        if !msg.cooldown.is_zero() {
            if let Some(ref key) = msg.cooldown_key {
                let now = Instant::now();
                if let Some(&last) = self.cooldowns.get(key) {
                    if now.duration_since(last) < msg.cooldown {
                        return None;
                    }
                }
                self.cooldowns.insert(key.clone(), now);
            }
        }
        let shot = if self.config.discord_attach_screenshot {
            msg.screenshot_path
                .as_deref()
                .and_then(|p| usable_screenshot(Some(p)))
                .map(Path::to_path_buf)
        } else {
            None
        };
        let payload = build_discord_payload(&self.config, &self.ctx, msg, shot.is_some());
        Some((self.config.discord_webhook.trim().to_string(), payload, shot))
    }

    /// Fire-and-forget on a background thread so bot loop never blocks.
    pub fn send(&mut self, msg: NotifyMessage) {
        let cleanup_path = msg
            .delete_screenshot_after_send
            .then(|| msg.screenshot_path.clone())
            .flatten();
        let Some((url, payload, shot)) = self.prepare(&msg) else {
            if let Some(p) = cleanup_path {
                let _ = fs::remove_file(p);
            }
            return;
        };
        let event_name = msg.event.as_str();
        let cleanup_on_err = cleanup_path.clone();
        let spawn_res = std::thread::Builder::new()
            .name("discord-notify".to_string())
            .spawn(move || {
                if let Err(e) = send_discord_sync(&url, &payload, shot.as_deref()) {
                    tracing::warn!("Discord notify ({}) gagal: {}", event_name, e);
                }
                if let Some(p) = cleanup_path {
                    let _ = fs::remove_file(p);
                }
            });
        if let Err(e) = spawn_res {
            if let Some(p) = cleanup_on_err {
                let _ = fs::remove_file(p);
            }
            tracing::warn!("Gagal spawn thread Discord notify ({}): {}", event_name, e);
        }
    }

    /// Blocking send (used on BotStopped so headless/CLI exits after delivery).
    pub fn send_blocking(&mut self, msg: NotifyMessage) {
        let cleanup_path = msg
            .delete_screenshot_after_send
            .then(|| msg.screenshot_path.clone())
            .flatten();
        let Some((url, payload, shot)) = self.prepare(&msg) else {
            if let Some(p) = cleanup_path {
                let _ = fs::remove_file(p);
            }
            return;
        };
        if let Err(e) = send_discord_sync(&url, &payload, shot.as_deref()) {
            tracing::warn!("Discord notify ({}) gagal: {}", msg.event.as_str(), e);
        }
        if let Some(p) = cleanup_path {
            let _ = fs::remove_file(p);
        }
    }

    pub fn notify_bot_started(&mut self) {
        self.send(NotifyMessage {
            event: NotifyEvent::BotStarted,
            severity: NotifySeverity::Success,
            title: xbemod_common::tr("notify.bot_started_title").to_string(),
            description: xbemod_common::tr_fmt(
                "notify.bot_started_desc",
                &[("profile", &self.ctx.profile_name)],
            ),
            fields: vec![
                (xbemod_common::tr("notify.field_emulator").to_string(), self.ctx.emulator.clone(), true),
                (xbemod_common::tr("notify.field_instance").to_string(), self.ctx.instance.clone(), true),
            ],
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }

    pub fn notify_bot_stopped(
        &mut self,
        reason: &str,
        report: &SessionLootReport,
        elapsed_secs: u64,
        fatal: bool,
    ) {
        let fields = loot_summary_fields(report, elapsed_secs);
        self.send_blocking(NotifyMessage {
            event: NotifyEvent::BotStopped,
            severity: if fatal {
                NotifySeverity::Error
            } else {
                NotifySeverity::Warning
            },
            title: xbemod_common::tr("notify.bot_stopped_title").to_string(),
            description: xbemod_common::tr_fmt("notify.bot_stopped_desc", &[("reason", reason)]),
            fields,
            ping: fatal,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }

    pub fn notify_loot_summary(
        &mut self,
        title: &str,
        report: &SessionLootReport,
        elapsed_secs: u64,
    ) {
        self.send(NotifyMessage {
            event: NotifyEvent::LootSummary,
            severity: NotifySeverity::Info,
            title: title.to_string(),
            description: xbemod_common::tr("notify.loot_summary_desc").to_string(),
            fields: loot_summary_fields(report, elapsed_secs),
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: Some("loot_summary".to_string()),
            cooldown: Duration::from_secs(60),
        });
    }

    pub fn notify_error(
        &mut self,
        event: NotifyEvent,
        title: &str,
        detail: &str,
        screenshot_path: Option<PathBuf>,
        blocking: bool,
    ) {
        let msg = NotifyMessage {
            event,
            severity: NotifySeverity::Error,
            title: title.to_string(),
            description: detail.to_string(),
            fields: Vec::new(),
            ping: event.default_ping(),
            screenshot_path,
            delete_screenshot_after_send: false,
            cooldown_key: Some(format!("err:{}", event.as_str())),
            cooldown: if blocking {
                Duration::ZERO
            } else {
                DEFAULT_ERROR_COOLDOWN
            },
        };
        if blocking {
            self.send_blocking(msg);
        } else {
            self.send(msg);
        }
    }

    pub fn notify_upgrade_started(&mut self, category: &str, item: &str, cost_text: &str) {
        self.send(NotifyMessage {
            event: NotifyEvent::UpgradeStarted,
            severity: NotifySeverity::Success,
            title: xbemod_common::tr("notify.upgrade_started_title").to_string(),
            description: xbemod_common::tr_fmt("notify.upgrade_started_desc", &[("item", item)]),
            fields: vec![
                (xbemod_common::tr("notify.field_category").to_string(), category.to_string(), true),
                (xbemod_common::tr("notify.field_cost").to_string(), cost_text.to_string(), true),
            ],
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }

    pub fn notify_attack_loot(&mut self, entry: &AttackReportEntry, screenshot_path: Option<PathBuf>) {
        let is_win = entry.won.unwrap_or(entry.stars >= 1);
        let stars_str = if entry.stars > 0 {
            "⭐".repeat(entry.stars.min(3) as usize)
        } else {
            "0★".to_string()
        };
        let pct_str = entry
            .destruction_pct
            .map(|p| format!(" ({}%)", p))
            .unwrap_or_default();
        let outcome = if is_win {
            xbemod_common::tr("notify.attack_win")
        } else {
            xbemod_common::tr("notify.attack_lose")
        };
        let title = xbemod_common::tr_fmt(
            "notify.attack_title",
            &[
                ("idx", &entry.index.to_string()),
                ("outcome", outcome),
                ("stars", &stars_str),
                ("pct", &pct_str),
            ],
        );

        let mut fields = vec![
            (xbemod_common::tr("notify.field_mode").to_string(), entry.strategy.clone(), true),
            (xbemod_common::tr("notify.field_searches").to_string(), format_number(entry.searches as u64), true),
            (xbemod_common::tr("notify.field_duration").to_string(), format_duration_hms(entry.duration_secs), true),
            (xbemod_common::tr("notify.field_gold").to_string(), format_number(entry.gained_loot.gold), true),
            (xbemod_common::tr("notify.field_elixir").to_string(), format_number(entry.gained_loot.elixir), true),
            (xbemod_common::tr("notify.field_dark").to_string(), format_number(entry.gained_loot.dark), true),
        ];
        if entry.bonus_loot.gold > 0 || entry.bonus_loot.elixir > 0 || entry.bonus_loot.dark > 0 {
            fields.push((
                xbemod_common::tr("notify.field_win_bonus").to_string(),
                format!(
                    "G: {} | E: {} | D: {}",
                    format_number(entry.bonus_loot.gold),
                    format_number(entry.bonus_loot.elixir),
                    format_number(entry.bonus_loot.dark),
                ),
                false,
            ));
        }

        self.send(NotifyMessage {
            event: NotifyEvent::AttackLoot,
            severity: if is_win {
                NotifySeverity::Success
            } else {
                NotifySeverity::Warning
            },
            title,
            description: xbemod_common::tr_fmt(
                "notify.attack_desc",
                &[
                    ("idx", &entry.index.to_string()),
                    ("reason", &entry.end_reason),
                ],
            ),
            fields,
            ping: false,
            screenshot_path,
            delete_screenshot_after_send: true,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }

    /// Reusable helper for future features (e.g., Free Magic Items needing manual action).
    pub fn notify_manual_action(
        &mut self,
        title: &str,
        detail: &str,
        cooldown_key: Option<String>,
        cooldown: Duration,
        screenshot_path: Option<PathBuf>,
    ) {
        self.send(NotifyMessage {
            event: NotifyEvent::ManualAction,
            severity: NotifySeverity::Warning,
            title: title.to_string(),
            description: detail.to_string(),
            fields: Vec::new(),
            ping: true,
            screenshot_path,
            delete_screenshot_after_send: false,
            cooldown_key,
            cooldown,
        });
    }

    /// Fire-and-forget summary after finishing one or more Clan Capital Raid battles.
    pub fn notify_cg_started(
        &mut self,
        account: &str,
        challenge: &str,
        side: &str,
        points: u32,
        score: Option<u32>,
        limit: Option<u32>,
    ) {
        let score_text = match (score, limit) {
            (Some(s), Some(l)) => format!("{} / {}", s, l),
            (Some(s), None) => s.to_string(),
            _ => "-".to_string(),
        };
        self.send(NotifyMessage {
            event: NotifyEvent::ClanGamesStarted,
            severity: NotifySeverity::Info,
            title: xbemod_common::tr("notify.cg_started_title").to_string(),
            description: xbemod_common::tr_fmt(
                "notify.cg_started_desc",
                &[
                    ("challenge", challenge),
                    ("points", &points.to_string()),
                ],
            ),
            fields: vec![
                (xbemod_common::tr("notify.field_account").to_string(), account.to_string(), true),
                (xbemod_common::tr("notify.field_mode").to_string(), side.to_string(), true),
                (xbemod_common::tr("notify.field_score").to_string(), score_text, true),
            ],
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }

    pub fn notify_cg_completed(
        &mut self,
        account: &str,
        challenge: &str,
        side: &str,
        score: Option<u32>,
        limit: Option<u32>,
    ) {
        let score_text = match (score, limit) {
            (Some(s), Some(l)) => format!("{} / {}", s, l),
            (Some(s), None) => s.to_string(),
            _ => "-".to_string(),
        };
        self.send(NotifyMessage {
            event: NotifyEvent::ClanGamesCompleted,
            severity: NotifySeverity::Success,
            title: xbemod_common::tr("notify.cg_completed_title").to_string(),
            description: xbemod_common::tr_fmt(
                "notify.cg_completed_desc",
                &[("challenge", challenge)],
            ),
            fields: vec![
                (xbemod_common::tr("notify.field_account").to_string(), account.to_string(), true),
                (xbemod_common::tr("notify.field_mode").to_string(), side.to_string(), true),
                (xbemod_common::tr("notify.field_score").to_string(), score_text, true),
            ],
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }
    pub fn notify_capital_raid_summary(&mut self, title: &str, detail: &str) {
        self.send(NotifyMessage {
            event: NotifyEvent::LootSummary,
            severity: NotifySeverity::Success,
            title: title.to_string(),
            description: detail.to_string(),
            fields: Vec::new(),
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cfg(webhook: &str) -> NotifyConfig {
        NotifyConfig {
            discord_webhook: webhook.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn webhook_validation_checks_discord_prefix() {
        assert!(is_valid_discord_webhook("https://discord.com/api/webhooks/123/abc"));
        assert!(is_valid_discord_webhook("https://discordapp.com/api/webhooks/123/abc"));
        assert!(is_valid_discord_webhook("https://canary.discord.com/api/webhooks/123/abc"));
        assert!(!is_valid_discord_webhook("http://discord.com/api/webhooks/123/abc"));
        assert!(!is_valid_discord_webhook("https://example.com/hook"));
        assert!(!is_valid_discord_webhook(""));
    }

    #[test]
    fn empty_events_allows_all_events() {
        let cfg = sample_cfg("https://discord.com/api/webhooks/123/abc");
        assert!(is_event_enabled(&cfg, NotifyEvent::BotStarted));
        assert!(is_event_enabled(&cfg, NotifyEvent::ManualAction));
        assert!(is_event_enabled(&cfg, NotifyEvent::LootSummary));
    }

    #[test]
    fn non_empty_events_filters_case_insensitively() {
        let mut cfg = sample_cfg("https://discord.com/api/webhooks/123/abc");
        cfg.events = vec!["manualaction".to_string(), "BotStopped".to_string()];
        assert!(is_event_enabled(&cfg, NotifyEvent::ManualAction));
        assert!(is_event_enabled(&cfg, NotifyEvent::BotStopped));
        assert!(!is_event_enabled(&cfg, NotifyEvent::BotStarted));
    }

    #[test]
    fn payload_includes_ping_and_attachment_when_requested() {
        let mut cfg = sample_cfg("https://discord.com/api/webhooks/123/abc");
        cfg.discord_user_id = "123456789012345678".to_string();
        let mut ctx = NotifyContext::new("xbemod".into(), "MuMu".into(), "0".into());
        ctx.account_label = Some("Main TH16 (Slot #1)".into());
        let msg = NotifyMessage {
            event: NotifyEvent::ManualAction,
            severity: NotifySeverity::Warning,
            title: "Manual Action".into(),
            description: "Book duplikat".into(),
            fields: vec![("Item".into(), "Book of Building".into(), true)],
            ping: true,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        };
        let payload = build_discord_payload(&cfg, &ctx, &msg, true);
        assert_eq!(payload["content"], "<@123456789012345678>");
        assert_eq!(payload["allowed_mentions"]["users"][0], "123456789012345678");
        assert_eq!(payload["embeds"][0]["image"]["url"], "attachment://screen.png");
        assert!(payload["embeds"][0]["footer"]["text"]
            .as_str()
            .unwrap()
            .contains("xbemod - MuMu - 0 | Main TH16 (Slot #1)"));
    }

    #[test]
    fn payload_disables_mentions_when_not_pinging() {
        let cfg = sample_cfg("https://discord.com/api/webhooks/123/abc");
        let ctx = NotifyContext::new("p".into(), "MuMu".into(), "0".into());
        let msg = NotifyMessage {
            event: NotifyEvent::BotStarted,
            severity: NotifySeverity::Success,
            title: "Start".into(),
            description: "ok @everyone".into(),
            fields: vec![],
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        };
        let payload = build_discord_payload(&cfg, &ctx, &msg, false);
        assert!(payload.get("content").is_none());
        assert_eq!(payload["allowed_mentions"]["parse"], json!([]));
    }

    #[test]
    fn format_helpers_and_timestamp() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1_234_567), "1,234,567");
        assert_eq!(format_duration_hms(45), "45s");
        assert_eq!(format_duration_hms(125), "2m 05s");
        assert_eq!(format_duration_hms(3725), "1h 02m 05s");
        let ts = rfc3339_utc_now();
        assert!(ts.ends_with('Z') && ts.len() == 20, "bad ts: {}", ts);
    }

    #[test]
    fn notifier_cooldown_suppresses_duplicate_keys() {
        let cfg = sample_cfg("https://discord.com/api/webhooks/123/abc");
        let mut n = Notifier::new(cfg, "p".into(), "MuMu".into(), "0".into());
        let make_msg = || NotifyMessage {
            event: NotifyEvent::BotError,
            severity: NotifySeverity::Error,
            title: "Err".into(),
            description: "x".into(),
            fields: vec![],
            ping: false,
            screenshot_path: None,
            delete_screenshot_after_send: false,
            cooldown_key: Some("err:BotError".into()),
            cooldown: Duration::from_secs(60),
        };
        assert!(n.prepare(&make_msg()).is_some());
        assert!(n.prepare(&make_msg()).is_none());
    }

    #[test]
    fn truncate_chars_handles_multibyte_safely() {
        let s = "Halo 🎮 dunia 🚀 test";
        let t = truncate_chars(s, 10);
        assert!(t.ends_with("..."));
        assert!(t.chars().count() <= 10);
    }

    #[test]
    fn attack_loot_event_filters_and_cleans_up_temp_file_when_disabled() {
        let mut cfg = sample_cfg("https://discord.com/api/webhooks/123/abc");
        cfg.events = vec!["BotStopped".to_string()]; // AttackLoot disabled
        let mut n = Notifier::new(cfg, "p".into(), "MuMu".into(), "0".into());
        assert!(!n.should_capture_attack_screenshot());

        let tmp = next_temp_path("cleanup_test.png");
        fs::write(&tmp, b"dummy").unwrap();
        assert!(tmp.exists());
        n.send(NotifyMessage {
            event: NotifyEvent::AttackLoot,
            severity: NotifySeverity::Success,
            title: "Attack".into(),
            description: "ok".into(),
            fields: vec![],
            ping: false,
            screenshot_path: Some(tmp.clone()),
            delete_screenshot_after_send: true,
            cooldown_key: None,
            cooldown: Duration::ZERO,
        });
        assert!(!tmp.exists(), "temp file harus dihapus saat event skipped");
    }
}
