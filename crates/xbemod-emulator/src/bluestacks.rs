//! BlueStacks 5 (`BlueStacks_nxt`) detection, config management, launch, and ADB wiring.

use crate::launch::verify_adb_ready;
use crate::{EmulatorInfo, EmulatorSettings, EmulatorState, MuMuPaths, RendererMode};
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::Duration;

/// Resolved BlueStacks 5 installation and config paths.
#[derive(Debug, Clone)]
pub struct BlueStacksPaths {
    pub install_dir: PathBuf,
    pub hd_player: PathBuf,
    pub adb: PathBuf,
    pub conf_path: PathBuf,
    pub data_dir: PathBuf,
}

impl BlueStacksPaths {
    /// Convert to [`MuMuPaths`] compatibility struct (`mumu_manager` holds `HD-Player.exe`).
    pub fn as_mumu_paths(&self) -> MuMuPaths {
        MuMuPaths {
            install_dir: self.install_dir.clone(),
            mumu_manager: self.hd_player.clone(),
            adb: self.adb.clone(),
        }
    }
}

/// Parsed instance entry from `bluestacks.conf`.
#[derive(Debug, Clone)]
pub struct BlueStacksInstance {
    pub index: u32,
    pub key: String,
    pub display_name: String,
    pub adb_port: u16,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub is_running: bool,
}

/// True when `emulator` config string selects BlueStacks 5.
pub fn is_bluestacks_emulator(emulator: &str) -> bool {
    let lower = emulator.trim().to_ascii_lowercase();
    lower.contains("bluestacks") || lower == "bs5"
}

fn hidden_std_cmd(program: impl AsRef<std::ffi::OsStr>) -> StdCommand {
    let mut cmd = StdCommand::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn query_bluestacks_registry() -> (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) {
    let out = match hidden_std_cmd("reg")
        .args(["query", r"HKLM\SOFTWARE\BlueStacks_nxt"])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return (None, None, None),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut install_dir = None;
    let mut data_dir = None;
    let mut user_dir = None;
    for line in text.lines() {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed.splitn(3, "REG_SZ").collect();
        if parts.len() == 2 {
            let key = parts[0].trim();
            let val = PathBuf::from(parts[1].trim());
            match key {
                "InstallDir" => install_dir = Some(val),
                "DataDir" => data_dir = Some(val),
                "UserDefinedDir" => user_dir = Some(val),
                _ => {}
            }
        }
    }
    (install_dir, data_dir, user_dir)
}

/// Detect BlueStacks 5 installation paths, `HD-Adb.exe`, and `bluestacks.conf`.
pub fn detect_bluestacks_paths(install_dir: &str, adb_path: &str) -> Result<BlueStacksPaths> {
    let (reg_install, reg_data, reg_user) = query_bluestacks_registry();

    let mut install_candidates: Vec<PathBuf> = Vec::new();
    if !install_dir.trim().is_empty() {
        install_candidates.push(PathBuf::from(install_dir.trim()));
    }
    if let Some(p) = reg_install {
        install_candidates.push(p);
    }
    install_candidates.push(PathBuf::from(r"C:\Program Files\BlueStacks_nxt"));
    install_candidates.push(PathBuf::from(r"D:\Program Files\BlueStacks_nxt"));

    let resolved_install = install_candidates
        .into_iter()
        .find(|d| d.join("HD-Player.exe").exists())
        .ok_or_else(|| {
            anyhow!(
                "BlueStacks 5 (HD-Player.exe) tidak ditemukan. Pastikan BlueStacks 5 terinstall atau isi Install Dir."
            )
        })?;

    let hd_player = resolved_install.join("HD-Player.exe");

    let adb = if !adb_path.trim().is_empty() && Path::new(adb_path.trim()).exists() {
        PathBuf::from(adb_path.trim())
    } else if let Some(shared) = crate::resolve_shared_adb_exe() {
        shared
    } else if resolved_install.join("HD-Adb.exe").exists() {
        resolved_install.join("HD-Adb.exe")
    } else if resolved_install.join("adb.exe").exists() {
        resolved_install.join("adb.exe")
    } else {
        return Err(anyhow!(
            "HD-Adb.exe tidak ditemukan di {}",
            resolved_install.display()
        ));
    };

    let mut conf_candidates: Vec<PathBuf> = Vec::new();
    if let Some(ref u) = reg_user {
        conf_candidates.push(u.join("bluestacks.conf"));
    }
    if let Some(ref d) = reg_data {
        if let Some(parent) = d.parent() {
            conf_candidates.push(parent.join("bluestacks.conf"));
        }
    }
    conf_candidates.push(PathBuf::from(r"C:\ProgramData\BlueStacks_nxt\bluestacks.conf"));

    let conf_path = conf_candidates
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| anyhow!("bluestacks.conf tidak ditemukan di C:\\ProgramData\\BlueStacks_nxt\\"))?;

    let data_dir = reg_data
        .filter(|d| d.exists())
        .unwrap_or_else(|| conf_path.parent().unwrap_or_else(|| Path::new(r"C:\ProgramData\BlueStacks_nxt")).join("Engine"));

    Ok(BlueStacksPaths {
        install_dir: resolved_install,
        hd_player,
        adb,
        conf_path,
        data_dir,
    })
}

/// Parse `bluestacks.conf` returning `(adb_access_enabled, instances)`.
pub fn parse_bluestacks_conf(conf_text: &str) -> (bool, Vec<BlueStacksInstance>) {
    let mut adb_enabled = false;
    let mut map: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();

    for raw_line in conf_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').to_string();

        if key == "bst.enable_adb_access" || key == "bst.feature.adb_access" {
            if val == "1" || val.eq_ignore_ascii_case("true") {
                adb_enabled = true;
            }
            continue;
        }

        if let Some(rest) = key.strip_prefix("bst.instance.") {
            if let Some((inst_key, prop)) = rest.split_once('.') {
                if !map.contains_key(inst_key) {
                    order.push(inst_key.to_string());
                }
                map.entry(inst_key.to_string())
                    .or_default()
                    .insert(prop.to_string(), val);
            }
        }
    }

    let instances = order
        .into_iter()
        .enumerate()
        .filter_map(|(idx, inst_key)| {
            let props = map.get(&inst_key)?;
            let status_port = props
                .get("status.adb_port")
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            let cfg_port = props
                .get("adb_port")
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            let adb_port = if status_port > 0 { status_port } else { cfg_port };
            let display_name = props
                .get("display_name")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| inst_key.clone());
            let width = props.get("fb_width").and_then(|s| s.parse().ok()).unwrap_or(0);
            let height = props.get("fb_height").and_then(|s| s.parse().ok()).unwrap_or(0);
            let dpi = props.get("dpi").and_then(|s| s.parse().ok()).unwrap_or(0);
            Some(BlueStacksInstance {
                index: idx as u32,
                key: inst_key,
                display_name,
                adb_port,
                width,
                height,
                dpi,
                is_running: false,
            })
        })
        .collect();

    (adb_enabled, instances)
}

/// Update `bst.enable_adb_access="1"` and display settings for `instance_key` in `bluestacks.conf`.
pub fn update_bluestacks_conf_text(
    conf_text: &str,
    instance_key: &str,
    width: u32,
    height: u32,
    dpi: u32,
) -> String {
    let targets = [
        ("bst.enable_adb_access".to_string(), "1".to_string()),
        (format!("bst.instance.{}.fb_width", instance_key), width.to_string()),
        (format!("bst.instance.{}.fb_height", instance_key), height.to_string()),
        (format!("bst.instance.{}.dpi", instance_key), dpi.to_string()),
        (format!("bst.instance.{}.gl_win_height", instance_key), height.to_string()),
    ];
    let mut seen = vec![false; targets.len()];
    let uses_crlf = conf_text.contains("\r\n");
    let mut out_lines: Vec<String> = Vec::new();

    for line in conf_text.lines() {
        let trimmed = line.trim();
        let mut replaced = false;
        if let Some((k, _)) = trimmed.split_once('=') {
            let k_trim = k.trim();
            for (i, (tk, tv)) in targets.iter().enumerate() {
                if k_trim == tk {
                    out_lines.push(format!("{}=\"{}\"", tk, tv));
                    seen[i] = true;
                    replaced = true;
                    break;
                }
            }
        }
        if !replaced {
            out_lines.push(line.to_string());
        }
    }

    for (i, (tk, tv)) in targets.iter().enumerate() {
        if !seen[i] {
            out_lines.push(format!("{}=\"{}\"", tk, tv));
        }
    }

    let sep = if uses_crlf { "\r\n" } else { "\n" };
    let mut res = out_lines.join(sep);
    if conf_text.ends_with('\n') && !res.ends_with('\n') {
        res.push_str(sep);
    }
    res
}

/// Resolve an instance by key (`"Pie64"`), display_name (`"BS5-Pie64"`), or numeric index (`"0"`).
pub fn resolve_bluestacks_instance<'a>(
    instances: &'a [BlueStacksInstance],
    target: &str,
) -> Option<&'a BlueStacksInstance> {
    let t = target.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(found) = instances.iter().find(|i| i.key.eq_ignore_ascii_case(t)) {
        return Some(found);
    }
    if let Some(found) = instances.iter().find(|i| i.display_name.eq_ignore_ascii_case(t)) {
        return Some(found);
    }
    if let Ok(idx) = t.parse::<u32>() {
        if let Some(found) = instances.iter().find(|i| i.index == idx) {
            return Some(found);
        }
        // Fallback: if user typed "2" for "Pie64_2" / "BS5-Pie64_2"
        let suffix = format!("_{}", idx);
        if let Some(found) = instances
            .iter()
            .find(|i| i.key.ends_with(&suffix) || i.display_name.ends_with(&suffix))
        {
            return Some(found);
        }
        return None;
    }
    // Shorthand like "bs2" -> match digits suffix if unique
    let tl = t.to_ascii_lowercase();
    let digits: String = tl.chars().filter(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let suffix = format!("_{}", digits);
        let matches: Vec<&BlueStacksInstance> = instances
            .iter()
            .filter(|i| i.key.ends_with(&suffix) || i.display_name.ends_with(&suffix))
            .collect();
        if matches.len() == 1 {
            return Some(matches[0]);
        }
    }
    None
}

fn parse_running_bluestacks_cmdline(stdout: &str) -> (bool, HashSet<String>) {
    let mut keys = HashSet::new();
    let mut has_any_process = false;
    for line in stdout.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        has_any_process = true;
        if let Some(pos) = l.find("--instance") {
            let after = l[pos + "--instance".len()..].trim_start();
            let inst = after
                .trim_start_matches('=')
                .trim_start()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches('"');
            if !inst.is_empty() {
                keys.insert(inst.to_ascii_lowercase());
                continue;
            }
        }
        keys.insert("__single_default__".to_string());
    }
    (has_any_process, keys)
}

fn detect_running_bluestacks_keys() -> HashSet<String> {
    let out = hidden_std_cmd("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process -Filter \"Name='HD-Player.exe'\" | ForEach-Object { if ($_.CommandLine) { $_.CommandLine } else { '__NO_CMDLINE__' } }",
        ])
        .output();
    let (has_any_process, mut keys) = match out {
        Ok(o) if o.status.success() => {
            parse_running_bluestacks_cmdline(&String::from_utf8_lossy(&o.stdout))
        }
        _ => (false, HashSet::new()),
    };

    // Fallback when HD-Player.exe is elevated (CommandLine hidden) or WMI/PowerShell returns empty.
    if !has_any_process {
        let tasklist_out = hidden_std_cmd("tasklist")
            .args(["/fi", "imagename eq HD-Player.exe", "/fo", "csv", "/nh"])
            .output();
        if let Ok(o) = tasklist_out {
            if o.status.success() {
                let txt = String::from_utf8_lossy(&o.stdout);
                if txt.to_ascii_lowercase().contains("hd-player.exe") {
                    keys.insert("__single_default__".to_string());
                }
            }
        }
    }
    keys
}

fn is_tcp_port_open(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

/// Apply `is_running` flags to parsed BlueStacks instances.
/// When `HD-Player.exe` runs with a hidden/empty CommandLine (`__single_default__`),
/// probe each instance's TCP `adb_port` instead of blindly assuming `idx == 0`.
fn apply_running_flags(
    instances: &mut [BlueStacksInstance],
    running: &HashSet<String>,
    probe_port: impl Fn(u16) -> bool,
) -> (Vec<String>, bool) {
    let single_default = running.contains("__single_default__");
    let mut probed_hits = Vec::new();
    let mut any_matched = false;

    for inst in instances.iter_mut() {
        let by_cmd = running.contains(&inst.key.to_ascii_lowercase());
        inst.is_running = by_cmd;
        if by_cmd {
            any_matched = true;
        }
    }

    if single_default {
        for inst in instances.iter_mut() {
            if !inst.is_running && inst.adb_port > 0 && probe_port(inst.adb_port) {
                inst.is_running = true;
                any_matched = true;
                probed_hits.push(format!("{}({})", inst.key, inst.adb_port));
            }
        }
    }

    (probed_hits, single_default && !any_matched)
}

fn read_bluestacks_instances_raw(paths: &BlueStacksPaths) -> Result<(bool, Vec<BlueStacksInstance>)> {
    let text = std::fs::read_to_string(&paths.conf_path)
        .map_err(|e| anyhow!("gagal membaca {}: {}", paths.conf_path.display(), e))?;
    let (adb_enabled, mut instances) = parse_bluestacks_conf(&text);
    let running = detect_running_bluestacks_keys();
    let (probed_hits, unresolved) = apply_running_flags(&mut instances, &running, is_tcp_port_open);
    if !probed_hits.is_empty() {
        tracing::info!(
            "BlueStacks5: CommandLine hidden; matched running instance(s) via TCP adb_port: {}",
            probed_hits.join(", ")
        );
    } else if unresolved {
        tracing::warn!(
            "BlueStacks5: HD-Player.exe is running with hidden CommandLine and no instance adb_port is listening yet; leaving all instances marked stopped instead of guessing index 0"
        );
    }
    Ok((adb_enabled, instances))
}

/// List all BlueStacks 5 instances as [`EmulatorInfo`].
pub async fn list_bluestacks_instances(paths: &BlueStacksPaths) -> Result<Vec<EmulatorInfo>> {
    let (_, instances) = read_bluestacks_instances_raw(paths)?;
    Ok(instances
        .into_iter()
        .map(|i| {
            let serial = if i.adb_port > 0 {
                format!("127.0.0.1:{}", i.adb_port)
            } else {
                String::new()
            };
            EmulatorInfo {
                index: i.index,
                name: format!("{} ({})", i.key, i.display_name),
                serial,
                adb_port: i.adb_port,
                screen_size: (i.width, i.height),
                is_running: i.is_running,
                state: if i.is_running {
                    EmulatorState::Running
                } else {
                    EmulatorState::Stopped
                },
            }
        })
        .collect())
}

/// Detect display & runtime settings for a specific BlueStacks 5 instance.
pub async fn detect_bluestacks_settings(
    paths: &BlueStacksPaths,
    target: &str,
) -> Result<(bool, BlueStacksInstance, EmulatorSettings)> {
    let (adb_enabled, instances) = read_bluestacks_instances_raw(paths)?;
    let valid: Vec<String> = instances.iter().map(|i| i.key.clone()).collect();
    let inst = resolve_bluestacks_instance(&instances, target)
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "BlueStacks5 instance '{}' tidak ditemukan (tersedia: {})",
                target,
                valid.join(", ")
            )
        })?;
    let serial = if inst.is_running && inst.adb_port > 0 {
        format!("127.0.0.1:{}", inst.adb_port)
    } else {
        String::new()
    };
    let settings = EmulatorSettings {
        name: inst.display_name.clone(),
        state: if inst.is_running {
            EmulatorState::Running
        } else {
            EmulatorState::Stopped
        },
        version: "BlueStacks5".to_string(),
        renderer: RendererMode::Unknown,
        resolution_width: inst.width,
        resolution_height: inst.height,
        resolution_dpi: inst.dpi,
        resolution_mode: "custom".to_string(),
        shared_folder: Some(resolve_bluestacks_shared_folder(paths, &None)),
        adb_serial: serial,
        raw: HashMap::new(),
    };
    Ok((adb_enabled, inst, settings))
}

/// Update `bluestacks.conf` with `width x height @ dpi` and `bst.enable_adb_access="1"`.
pub fn set_bluestacks_resolution(
    paths: &BlueStacksPaths,
    instance_key: &str,
    width: u32,
    height: u32,
    dpi: u32,
) -> Result<()> {
    let raw = std::fs::read_to_string(&paths.conf_path)?;
    let updated = update_bluestacks_conf_text(&raw, instance_key, width, height, dpi);
    std::fs::write(&paths.conf_path, updated)?;
    Ok(())
}

/// Update `bst.instance.<instance_key>.display_name` in `bluestacks.conf` text.
pub fn update_bluestacks_display_name_text(
    conf_text: &str,
    instance_key: &str,
    display_name: &str,
) -> String {
    let safe_name: String = display_name
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n'))
        .collect();
    let target_key = format!("bst.instance.{}.display_name", instance_key);
    let mut seen = false;
    let uses_crlf = conf_text.contains("\r\n");
    let mut out_lines: Vec<String> = Vec::new();

    for line in conf_text.lines() {
        let trimmed = line.trim();
        if let Some((k, _)) = trimmed.split_once('=') {
            if k.trim() == target_key {
                out_lines.push(format!("{}=\"{}\"", target_key, safe_name));
                seen = true;
                continue;
            }
        }
        out_lines.push(line.to_string());
    }

    if !seen {
        out_lines.push(format!("{}=\"{}\"", target_key, safe_name));
    }

    let sep = if uses_crlf { "\r\n" } else { "\n" };
    let mut res = out_lines.join(sep);
    if conf_text.ends_with('\n') && !res.ends_with('\n') {
        res.push_str(sep);
    }
    res
}

/// Persist `bst.instance.<instance_key>.display_name` into `bluestacks.conf`.
/// Should only be called while the instance is stopped so `HD-Player.exe` picks it up cleanly.
pub fn set_bluestacks_display_name(
    paths: &BlueStacksPaths,
    instance_key: &str,
    display_name: &str,
) -> Result<()> {
    let raw = std::fs::read_to_string(&paths.conf_path)?;
    let updated = update_bluestacks_display_name_text(&raw, instance_key, display_name);
    std::fs::write(&paths.conf_path, updated)?;
    Ok(())
}

/// Stop a running BlueStacks 5 `HD-Player.exe` instance.
pub async fn stop_bluestacks_instance(instance_key: &str) -> Result<()> {
    let key_lit = instance_key.replace('\'', "''");
    let script = format!(
        "Get-CimInstance Win32_Process -Filter \"Name='HD-Player.exe'\" | Where-Object {{ $_.CommandLine -match [regex]::Escape('{}') -or ($_.CommandLine -notmatch '--instance' -and '{}' -eq 'Pie64') }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}",
        key_lit, key_lit
    );
    let _ = hidden_std_cmd("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output();
    Ok(())
}

/// Wait until a BlueStacks 5 instance is no longer running.
pub async fn wait_for_bluestacks_stopped(
    paths: &BlueStacksPaths,
    instance_key: &str,
    timeout: Duration,
) -> Result<()> {
    let start = tokio::time::Instant::now();
    loop {
        if let Ok((_, instances)) = read_bluestacks_instances_raw(paths) {
            let stopped = resolve_bluestacks_instance(&instances, instance_key)
                .map(|i| !i.is_running)
                .unwrap_or(true);
            if stopped {
                return Ok(());
            }
        }
        if start.elapsed() >= timeout {
            return Err(anyhow!(
                "timed out waiting for BlueStacks instance '{}' to stop",
                instance_key
            ));
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
}

/// Ensure a BlueStacks 5 instance is running, connect ADB, and verify Android boot readiness.
pub async fn launch_bluestacks(
    paths: &BlueStacksPaths,
    target: &str,
    auto_launch: bool,
) -> Result<(BlueStacksInstance, EmulatorInfo)> {
    let (_, instances) = read_bluestacks_instances_raw(paths)?;
    let valid: Vec<String> = instances.iter().map(|i| i.key.clone()).collect();
    let mut inst = resolve_bluestacks_instance(&instances, target)
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "BlueStacks5 instance '{}' tidak ditemukan (tersedia: {})",
                target,
                valid.join(", ")
            )
        })?;

    if !inst.is_running {
        if !auto_launch {
            return Err(anyhow!(
                "BlueStacks5 instance '{}' belum berjalan dan auto_launch dimatikan",
                inst.key
            ));
        }
        tracing::info!(
            "BlueStacks5 '{}': spawning {} --instance {}",
            inst.key,
            paths.hd_player.display(),
            inst.key
        );
        let child = StdCommand::new(&paths.hd_player)
            .args(["--instance", &inst.key])
            .spawn()
            .map_err(|e| anyhow!("gagal menjalankan HD-Player.exe --instance {}: {}", inst.key, e))?;
        tracing::info!(
            "BlueStacks5 '{}': spawned HD-Player.exe (pid={}), waiting for process & adb_port (timeout 90s)...",
            inst.key,
            child.id()
        );

        let start = tokio::time::Instant::now();
        let mut last_state = String::new();
        let mut last_log_at: Option<tokio::time::Instant> = None;
        loop {
            let state_desc = match read_bluestacks_instances_raw(paths) {
                Ok((_, latest)) => match resolve_bluestacks_instance(&latest, &inst.key) {
                    Some(cur) => {
                        if cur.is_running && cur.adb_port > 0 {
                            tracing::info!(
                                "BlueStacks5 '{}': process running with adb_port={} ({:.1}s)",
                                inst.key,
                                cur.adb_port,
                                start.elapsed().as_secs_f32()
                            );
                            inst = cur.clone();
                            break;
                        }
                        format!("is_running={}, adb_port={}", cur.is_running, cur.adb_port)
                    }
                    None => "instance not found in bluestacks.conf".to_string(),
                },
                Err(e) => format!("failed reading bluestacks.conf: {}", e),
            };
            let elapsed = start.elapsed();
            let due = last_log_at
                .map(|t| t.elapsed() >= Duration::from_secs(8))
                .unwrap_or(true);
            if state_desc != last_state || due {
                tracing::info!(
                    "BlueStacks5 '{}': waiting for boot ({}, {}/90s)",
                    inst.key,
                    state_desc,
                    elapsed.as_secs()
                );
                last_state = state_desc;
                last_log_at = Some(tokio::time::Instant::now());
            }
            if elapsed >= Duration::from_secs(90) {
                return Err(anyhow!(
                    "timeout menunggu BlueStacks5 '{}' boot (90s)",
                    inst.key
                ));
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    } else {
        tracing::info!(
            "BlueStacks5 '{}': already running (adb_port={})",
            inst.key,
            inst.adb_port
        );
    }

    if inst.adb_port == 0 {
        return Err(anyhow!(
            "BlueStacks5 '{}' has no adb_port in {} (refusing to guess port 5555)",
            inst.key,
            paths.conf_path.display()
        ));
    }
    let port = inst.adb_port;
    let serial = format!("127.0.0.1:{}", port);

    // Try connecting ADB (retry briefly while BlueStacks ADB bridge warms up)
    tracing::info!(
        "BlueStacks5 '{}': connecting ADB to {} via {} (timeout 60s)...",
        inst.key,
        serial,
        paths.adb.display()
    );
    let conn_start = tokio::time::Instant::now();
    let conn_deadline = conn_start + Duration::from_secs(60);
    let mut attempt: u32 = 0;
    let mut last_msg = String::new();
    let mut last_log_at: Option<tokio::time::Instant> = None;
    let mut connected = false;
    loop {
        attempt += 1;
        if attempt == 1 {
            tracing::info!(
                "BlueStacks5 '{}': running adb connect {} (attempt 1)...",
                inst.key,
                serial
            );
        }
        let out = tokio::time::timeout(
            Duration::from_secs(10),
            crate::adb_command(&paths.adb)
                .args(["connect", &serial])
                .output(),
        )
        .await;
        let msg = match out {
            Ok(Ok(o)) => {
                let txt = format!(
                    "{} {}",
                    String::from_utf8_lossy(&o.stdout).trim(),
                    String::from_utf8_lossy(&o.stderr).trim()
                )
                .trim()
                .to_string();
                if txt.contains("connected to") || txt.contains("already connected") {
                    tracing::info!(
                        "BlueStacks5 '{}': adb connect {} succeeded (attempt {}, {:.1}s): {}",
                        inst.key,
                        serial,
                        attempt,
                        conn_start.elapsed().as_secs_f32(),
                        txt
                    );
                    connected = true;
                    break;
                }
                txt
            }
            Ok(Err(e)) => format!("spawn error: {}", e),
            Err(_) => "timed out (10s)".to_string(),
        };
        let due = last_log_at
            .map(|t| t.elapsed() >= Duration::from_secs(10))
            .unwrap_or(true);
        if msg != last_msg || due {
            tracing::info!(
                "BlueStacks5 '{}': adb connect {} attempt {} ({}/60s): {}",
                inst.key,
                serial,
                attempt,
                conn_start.elapsed().as_secs(),
                if msg.is_empty() { "<empty output>" } else { &msg }
            );
            last_msg = msg;
            last_log_at = Some(tokio::time::Instant::now());
        }
        if tokio::time::Instant::now() >= conn_deadline {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    if !connected {
        tracing::warn!(
            "BlueStacks5 '{}': adb connect {} did not confirm connection within 60s (last='{}'); continuing to verify_adb_ready",
            inst.key,
            serial,
            last_msg
        );
    }

    let compat_paths = paths.as_mumu_paths();
    verify_adb_ready(&compat_paths, &serial, Duration::from_secs(90)).await?;

    let info = EmulatorInfo {
        index: inst.index,
        name: inst.key.clone(),
        serial,
        adb_port: port,
        screen_size: (inst.width, inst.height),
        is_running: true,
        state: EmulatorState::Running,
    };
    Ok((inst, info))
}

/// Resolve BlueStacks 5 shared folder path (`Engine\UserData\SharedFolder`).
pub fn resolve_bluestacks_shared_folder(
    paths: &BlueStacksPaths,
    override_path: &Option<PathBuf>,
) -> PathBuf {
    if let Some(p) = override_path {
        if !p.as_os_str().is_empty() {
            return p.clone();
        }
    }
    let user_data = paths.data_dir.join("UserData").join("SharedFolder");
    if user_data.exists() {
        return user_data;
    }
    paths
        .conf_path
        .parent()
        .unwrap_or_else(|| Path::new(r"C:\ProgramData\BlueStacks_nxt"))
        .join("Engine")
        .join("UserData")
        .join("SharedFolder")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_CONF: &str = r#"
bst.enable_adb_access="1"
bst.instance.Pie64.adb_port="5555"
bst.instance.Pie64.display_name="BS5-Pie64"
bst.instance.Pie64.dpi="160"
bst.instance.Pie64.fb_height="676"
bst.instance.Pie64.fb_width="860"
bst.instance.Pie64.status.adb_port="5555"
bst.instance.Pie64_2.adb_port="5575"
bst.instance.Pie64_2.display_name="BS5-Pie64_2"
bst.instance.Pie64_2.dpi="160"
bst.instance.Pie64_2.fb_height="760"
bst.instance.Pie64_2.fb_width="1080"
bst.instance.Pie64_2.status.adb_port="5575"
"#;

    #[test]
    fn update_bluestacks_display_name_replaces_or_inserts() {
        let replaced = update_bluestacks_display_name_text(SAMPLE_CONF, "Pie64_2", "BS1-Akun2");
        assert!(replaced.contains("bst.instance.Pie64_2.display_name=\"BS1-Akun2\""));
        assert!(replaced.contains("bst.instance.Pie64.display_name=\"BS5-Pie64\""));

        let inserted = update_bluestacks_display_name_text(SAMPLE_CONF, "Nougat32", "BS2-Farm");
        assert!(inserted.contains("bst.instance.Nougat32.display_name=\"BS2-Farm\""));
    }

    #[test]
    fn parse_and_resolve_bluestacks_instances() {
        let (adb_on, list) = parse_bluestacks_conf(SAMPLE_CONF);
        assert!(adb_on);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].key, "Pie64");
        assert_eq!(list[0].adb_port, 5555);
        assert_eq!(list[0].width, 860);
        assert_eq!(list[1].key, "Pie64_2");
        assert_eq!(list[1].adb_port, 5575);

        assert!(resolve_bluestacks_instance(&list, "").is_none());
        assert_eq!(resolve_bluestacks_instance(&list, "pie64_2").unwrap().adb_port, 5575);
        assert_eq!(resolve_bluestacks_instance(&list, "BS5-Pie64").unwrap().key, "Pie64");
        assert_eq!(resolve_bluestacks_instance(&list, "1").unwrap().key, "Pie64_2");
    }

    #[test]
    fn update_bluestacks_conf_updates_display_and_adb() {
        let updated = update_bluestacks_conf_text(SAMPLE_CONF, "Pie64", 1080, 760, 160);
        let (adb_on, list) = parse_bluestacks_conf(&updated);
        assert!(adb_on);
        assert_eq!(list[0].width, 1080);
        assert_eq!(list[0].height, 760);
        assert_eq!(list[0].dpi, 160);
        assert_eq!(list[1].adb_port, 5575);
    }

    #[test]
    fn apply_running_flags_uses_port_probe_when_cmdline_hidden() {
        let (_, mut instances) = parse_bluestacks_conf(
            "bst.enable_adb_access=\"1\"\n\
             bst.instance.Pie64.adb_port=\"5555\"\n\
             bst.instance.Pie64.status.adb_port=\"5555\"\n\
             bst.instance.Pie64_1.adb_port=\"5565\"\n\
             bst.instance.Pie64_1.status.adb_port=\"5565\"\n",
        );
        let mut running = HashSet::new();
        running.insert("__single_default__".to_string());

        let (hits, unresolved) = apply_running_flags(&mut instances, &running, |p| p == 5565);
        assert_eq!(hits, vec!["Pie64_1(5565)".to_string()]);
        assert!(!unresolved);
        assert!(!instances[0].is_running);
        assert!(instances[1].is_running);

        // Never silently guess idx == 0 when CommandLine is hidden and no adb_port is open.
        let mut early = instances.clone();
        let (hits_empty, unresolved_empty) = apply_running_flags(&mut early, &running, |_| false);
        assert!(hits_empty.is_empty());
        assert!(unresolved_empty);
        assert!(!early[0].is_running);
        assert!(!early[1].is_running);
    }

    #[test]
    fn parse_running_bluestacks_cmdline_handles_instance_and_null_cmdline() {
        let (has_any, keys) = parse_running_bluestacks_cmdline(
            "\"C:\\Program Files\\BlueStacks_nxt\\HD-Player.exe\" --instance Pie64_2\n__NO_CMDLINE__\n",
        );
        assert!(has_any);
        assert!(keys.contains("pie64_2"));
        assert!(keys.contains("__single_default__"));

        let (empty, empty_keys) = parse_running_bluestacks_cmdline("\n   \n");
        assert!(!empty);
        assert!(empty_keys.is_empty());
    }
}