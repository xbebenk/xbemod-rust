//! Minitouch-based touch injection via ADB (one-shot scripts + persistent socket daemon).

use anyhow::{anyhow, Result};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Child;
use tokio::sync::Mutex;

/// Default on-device path for the minitouch binary.
pub const MINITOUCH_REMOTE_PATH: &str = "/data/local/tmp/minitouch";
/// Default on-device directory for script files.
#[allow(dead_code)]
pub const MINITOUCH_REMOTE_DIR: &str = "/data/local/tmp";
/// Default local path to minitouch binary.
pub const DEFAULT_LOCAL_MINITOUCH: &str = "tools/minitouch/minitouch";
/// Default landscape game height (1080x760).
const GAME_HEIGHT: i32 = 760;

/// Device capabilities reported by minitouch header (`^ <contacts> <max_x> <max_y> <max_pressure>`).
#[derive(Debug, Clone, Copy)]
pub struct MinitouchCaps {
    pub max_contacts: u32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_pressure: i32,
}

impl Default for MinitouchCaps {
    fn default() -> Self {
        Self {
            max_contacts: 10,
            max_x: 760,
            max_y: 1080,
            max_pressure: 100,
        }
    }
}

/// Mapping koordinat MyBot (MumuAdjustClickCoordinates): rotasi 90Â°, tanpa scale.
/// game (1080x760) -> device (760x1080): `dev = (GAME_HEIGHT - y, x)`.
#[inline]
pub fn adjust_click_coordinates(x: i32, y: i32) -> (i32, i32) {
    (GAME_HEIGHT - y, x)
}

/// Bangun script drag single-finger (device-space) dari `(sx, sy)` ke `(ex, ey)`.
/// Timing MyBot: start 250, move 10, end `stop_delay_ms`; pressure 100; loops = max(dist/15, 1).
pub fn build_drag_script_for_swipe(
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
    loops: i32,
    stop_delay_ms: u32,
    pressure: i32,
    end_wait_ms: u32,
) -> String {
    let steps = loops.max(1);
    let p = pressure.clamp(1, 100);
    let mut s = String::new();
    s.push_str("r\n");
    s.push_str(&format!("d 0 {} {} {}\nc\nw 80\n", sx, sy, p));
    for i in 1..=steps {
        let (x, y, wait) = if i == steps {
            (ex, ey, stop_delay_ms)
        } else {
            let x = sx + (ex - sx) * i / steps;
            let y = sy + (ey - sy) * i / steps;
            (x, y, 10)
        };
        s.push_str(&format!("m 0 {} {} {}\nc\nw {}\n", x, y, p, wait));
    }
    s.push_str(&format!("u 0\nc\nw {}\n", end_wait_ms));
    s
}

#[allow(dead_code)]
pub fn build_drag_script_with_delay(
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
    stop_delay_ms: u32,
) -> String {
    let dist = (((ex - sx) * (ex - sx) + (ey - sy) * (ey - sy)) as f32).sqrt();
    let loops = (dist / 15.0).round().clamp(1.0, 45.0) as i32;
    build_drag_script_for_swipe(sx, sy, ex, ey, loops, stop_delay_ms, 100, 120)
}

/// Bangun script drag single-finger dengan stop delay standar MyBot (1000 ms).
#[allow(dead_code)]
#[inline]
pub fn build_drag_script(sx: i32, sy: i32, ex: i32, ey: i32) -> String {
    build_drag_script_with_delay(sx, sy, ex, ey, 1000)
}

/// Hitung total delay `w <ms>` di dalam sebuah script minitouch.
pub fn estimate_script_duration_ms(script: &str) -> u64 {
    script
        .lines()
        .filter_map(|line| line.trim().strip_prefix("w "))
        .filter_map(|rest| rest.trim().parse::<u64>().ok())
        .sum()
}

static EMBEDDED_MINITOUCH: &[u8] = include_bytes!("../../../tools/minitouch/minitouch");

fn resolve_local_minitouch_bin(local_bin: &Path) -> Result<PathBuf> {
    if local_bin.exists() {
        return Ok(local_bin.to_path_buf());
    }
    let is_default = local_bin == Path::new(DEFAULT_LOCAL_MINITOUCH)
        || local_bin.file_name().and_then(|s| s.to_str()) == Some("minitouch");
    if !is_default {
        return Err(anyhow!(
            "minitouch binary not found at '{}' (switch input_mode to 'legacy_adb' in profile config if minitouch is unavailable)",
            local_bin.display()
        ));
    }
    let dir = std::env::temp_dir().join("xbemod_minitouch");
    std::fs::create_dir_all(&dir)?;
    let out_path = dir.join("minitouch");
    let need_write = std::fs::metadata(&out_path)
        .map(|m| m.len() != EMBEDDED_MINITOUCH.len() as u64)
        .unwrap_or(true);
    if need_write {
        std::fs::write(&out_path, EMBEDDED_MINITOUCH)?;
    }
    Ok(out_path)
}

/// Push the minitouch binary to the device and chmod 755.
pub async fn push_binary(adb: &Path, serial: &str, local_bin: &Path) -> Result<()> {
    let actual_bin = resolve_local_minitouch_bin(local_bin)?;
    tracing::info!("minitouch: pushing {} -> {}", actual_bin.display(), MINITOUCH_REMOTE_PATH);
    let push = crate::adb_command(adb)
        .args(["-s", serial, "push", &actual_bin.to_string_lossy(), MINITOUCH_REMOTE_PATH])
        .output()
        .await
        .map_err(|e| anyhow!("adb push minitouch failed: {}", e))?;
    if !push.status.success() {
        return Err(anyhow!(
            "adb push minitouch failed: {}",
            String::from_utf8_lossy(&push.stderr)
        ));
    }
    let chmod = crate::adb_command(adb)
        .args(["-s", serial, "shell", "chmod", "755", MINITOUCH_REMOTE_PATH])
        .output()
        .await
        .map_err(|e| anyhow!("adb chmod minitouch failed: {}", e))?;
    if !chmod.status.success() {
        return Err(anyhow!(
            "adb chmod minitouch failed: {}",
            String::from_utf8_lossy(&chmod.stderr)
        ));
    }
    tracing::info!("minitouch: binary ready at {}", MINITOUCH_REMOTE_PATH);
    Ok(())
}

/// Push a script file to the device and run minitouch with `-i -f`.
#[allow(dead_code)]
pub async fn run_script(
    adb: &Path,
    serial: &str,
    local_script: &Path,
    remote_name: &str,
) -> Result<()> {
    if !local_script.exists() {
        return Err(anyhow!("minitouch script not found at {}", local_script.display()));
    }
    let remote_path = format!("{}/{}", MINITOUCH_REMOTE_DIR, remote_name);
    tracing::info!("minitouch: pushing script {} -> {}", local_script.display(), remote_path);
    let push = crate::adb_command(adb)
        .args(["-s", serial, "push", &local_script.to_string_lossy(), &remote_path])
        .output()
        .await
        .map_err(|e| anyhow!("adb push script failed: {}", e))?;
    if !push.status.success() {
        return Err(anyhow!("adb push script failed: {}", String::from_utf8_lossy(&push.stderr)));
    }

    tracing::info!("minitouch: running -i -f {}", remote_path);
    let output = crate::adb_command(adb)
        .args(["-s", serial, "shell", MINITOUCH_REMOTE_PATH, "-i", "-f", &remote_path])
        .output()
        .await
        .map_err(|e| anyhow!("adb run minitouch failed: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.is_empty() {
        tracing::info!("minitouch stdout: {}", stdout.trim());
    }
    if !stderr.is_empty() {
        tracing::warn!("minitouch stderr: {}", stderr.trim());
    }
    if !output.status.success() {
        return Err(anyhow!("minitouch exited with {}", output.status));
    }
    tracing::info!("minitouch: script done");
    Ok(())
}

struct MinitouchSession {
    stream: TcpStream,
    caps: MinitouchCaps,
    port: u16,
    adb_path: PathBuf,
    serial: String,
    child: Option<Child>,
}

impl Drop for MinitouchSession {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
        let _ = crate::adb_std_command(&self.adb_path)
            .args(["-s", &self.serial, "forward", "--remove", &format!("tcp:{}", self.port)])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Persistent minitouch socket daemon client (lazy-connect + auto-reconnect).
pub struct MinitouchDaemon {
    adb_path: PathBuf,
    serial: String,
    local_bin: PathBuf,
    socket_name: String,
    rotate_90: bool,
    session: Mutex<Option<MinitouchSession>>,
}

impl MinitouchDaemon {
    pub fn new(
        adb_path: impl Into<PathBuf>,
        serial: impl Into<String>,
        local_bin: impl Into<PathBuf>,
    ) -> Self {
        let serial = serial.into();
        let sanitized: String = serial
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let socket_name = format!("xbemod_mt_{}", sanitized);
        Self {
            adb_path: adb_path.into(),
            serial,
            local_bin: local_bin.into(),
            socket_name,
            rotate_90: true,
            session: Mutex::new(None),
        }
    }

    /// Configure whether device touch space is rotated 90 deg (true = MuMu, false = BlueStacks5).
    pub fn with_rotate_90(mut self, rotate_90: bool) -> Self {
        self.rotate_90 = rotate_90;
        self
    }

    pub fn set_rotate_90(&mut self, rotate_90: bool) {
        self.rotate_90 = rotate_90;
    }

    /// Tap at game-space coordinates `(x, y)` via minitouch daemon.
    pub async fn tap(&self, x: i32, y: i32) -> Result<()> {
        let mut guard = self.session.lock().await;
        let caps = self.ensure_connected(&mut guard).await?;
        let (tx, ty) = Self::map_game_to_device(x, y, self.rotate_90, caps);
        let p = caps.max_pressure.min(100).max(1);
        let cmd = format!("r\nd 0 {} {} {}\nc\nw 40\nu 0\nc\nw 10\n", tx, ty, p);
        self.write_and_wait(&mut guard, &cmd, 50).await
    }

    /// Swipe from `(x1, y1)` to `(x2, y2)` in game-space via minitouch daemon.
    pub async fn swipe(&self, x1: i32, y1: i32, x2: i32, y2: i32, stop_delay_ms: u32) -> Result<()> {
        let mut guard = self.session.lock().await;
        let caps = self.ensure_connected(&mut guard).await?;
        let (sx, sy) = Self::map_game_to_device(x1, y1, self.rotate_90, caps);
        let (ex, ey) = Self::map_game_to_device(x2, y2, self.rotate_90, caps);
        let game_dist = (((x2 - x1) * (x2 - x1) + (y2 - y1) * (y2 - y1)) as f32).sqrt();
        let loops = (game_dist / 15.0).round().clamp(4.0, 45.0) as i32;
        let p = caps.max_pressure.min(100).max(1);
        let script = build_drag_script_for_swipe(sx, sy, ex, ey, loops, stop_delay_ms, p, 120);
        let wait_ms = estimate_script_duration_ms(&script);
        self.write_and_wait(&mut guard, &script, wait_ms).await
    }

    /// Two-finger pinch-in zoom-out generated dynamically for the connected device's caps.
    pub async fn pinch_zoom_out(&self, fine: bool) -> Result<()> {
        let mut guard = self.session.lock().await;
        let caps = self.ensure_connected(&mut guard).await?;
        let script = Self::build_pinch_zoom_out_script(fine, self.rotate_90, caps);
        let wait_ms = estimate_script_duration_ms(&script);
        self.write_and_wait(&mut guard, &script, wait_ms).await
    }

    /// Two-finger pinch-out zoom-in generated dynamically for the connected device's caps (testing helper).
    pub async fn pinch_zoom_in(&self, fine: bool) -> Result<()> {
        let mut guard = self.session.lock().await;
        let caps = self.ensure_connected(&mut guard).await?;
        let script = Self::build_pinch_zoom_in_script(fine, self.rotate_90, caps);
        let wait_ms = estimate_script_duration_ms(&script);
        self.write_and_wait(&mut guard, &script, wait_ms).await
    }

    fn build_pinch_zoom_out_script(fine: bool, rotate_90: bool, caps: MinitouchCaps) -> String {
        let (f0_start, f0_end, f1_start, f1_end, steps) = if fine {
            ((340, 260), (460, 340), (740, 500), (620, 420), 8i32)
        } else {
            ((280, 175), (490, 310), (800, 445), (590, 310), 12i32)
        };
        Self::build_pinch_script(f0_start, f0_end, f1_start, f1_end, steps, rotate_90, caps)
    }

    fn build_pinch_zoom_in_script(fine: bool, rotate_90: bool, caps: MinitouchCaps) -> String {
        let (f0_start, f0_end, f1_start, f1_end, steps) = if fine {
            ((460, 340), (340, 260), (620, 420), (740, 500), 8i32)
        } else {
            ((480, 355), (220, 180), (600, 405), (860, 580), 14i32)
        };
        Self::build_pinch_script(f0_start, f0_end, f1_start, f1_end, steps, rotate_90, caps)
    }

    fn build_pinch_script(
        f0_start: (i32, i32),
        f0_end: (i32, i32),
        f1_start: (i32, i32),
        f1_end: (i32, i32),
        steps: i32,
        rotate_90: bool,
        caps: MinitouchCaps,
    ) -> String {
        let p = caps.max_pressure.min(100).max(1);
        let (s0x, s0y) = Self::map_game_to_device(f0_start.0, f0_start.1, rotate_90, caps);
        let (e0x, e0y) = Self::map_game_to_device(f0_end.0, f0_end.1, rotate_90, caps);
        let (s1x, s1y) = Self::map_game_to_device(f1_start.0, f1_start.1, rotate_90, caps);
        let (e1x, e1y) = Self::map_game_to_device(f1_end.0, f1_end.1, rotate_90, caps);

        let mut s = String::from("r\n");
        s.push_str(&format!(
            "d 0 {} {} {}\nd 1 {} {} {}\nc\nw 60\n",
            s0x, s0y, p, s1x, s1y, p
        ));
        for i in 1..=steps {
            let x0 = s0x + (e0x - s0x) * i / steps;
            let y0 = s0y + (e0y - s0y) * i / steps;
            let x1 = s1x + (e1x - s1x) * i / steps;
            let y1 = s1y + (e1y - s1y) * i / steps;
            let wait = if i == steps { 180 } else { 20 };
            s.push_str(&format!(
                "m 0 {} {} {}\nm 1 {} {} {}\nc\nw {}\n",
                x0, y0, p, x1, y1, p, wait
            ));
        }
        s.push_str("u 0\nu 1\nc\nw 120\n");
        s
    }

    /// Execute an arbitrary device-space minitouch script via the daemon.
    pub async fn send_script(&self, script: &str) -> Result<()> {
        let mut guard = self.session.lock().await;
        let _ = self.ensure_connected(&mut guard).await?;
        let mut normalized = script.to_string();
        if !normalized.ends_with('\n') {
            normalized.push('\n');
        }
        let wait_ms = estimate_script_duration_ms(&normalized);
        self.write_and_wait(&mut guard, &normalized, wait_ms).await
    }

    /// Map landscape game-space `(0..1080, 0..760)` to minitouch device-space.
    pub fn map_game_to_device(x: i32, y: i32, rotate_90: bool, caps: MinitouchCaps) -> (i32, i32) {
        let gx = x.clamp(0, 1080);
        let gy = y.clamp(0, GAME_HEIGHT);
        if rotate_90 && caps.max_x <= caps.max_y {
            let (dx, dy) = adjust_click_coordinates(gx, gy);
            if caps.max_x > 2000 && caps.max_y > 2000 {
                let sx = ((dx as f32 / 760.0) * caps.max_x as f32).round() as i32;
                let sy = ((dy as f32 / 1080.0) * caps.max_y as f32).round() as i32;
                return (sx.clamp(0, caps.max_x), sy.clamp(0, caps.max_y));
            }
            return (dx, dy);
        }
        // Landscape touch space (e.g. BlueStacks 5: caps=32767x32767 -> Round(32767 / 1080 * x))
        if caps.max_x > 2000 && caps.max_y > 2000 {
            let sx = ((gx as f32 / 1080.0) * caps.max_x as f32).round() as i32;
            let sy = ((gy as f32 / GAME_HEIGHT as f32) * caps.max_y as f32).round() as i32;
            return (sx.clamp(0, caps.max_x), sy.clamp(0, caps.max_y));
        }
        if caps.max_x > 0 && caps.max_y > 0 && (caps.max_x != 1080 || caps.max_y != GAME_HEIGHT) {
            let sx = ((gx as f32 / 1080.0) * caps.max_x as f32).round() as i32;
            let sy = ((gy as f32 / GAME_HEIGHT as f32) * caps.max_y as f32).round() as i32;
            return (sx.clamp(0, caps.max_x), sy.clamp(0, caps.max_y));
        }
        (gx, gy)
    }

    async fn write_and_wait(
        &self,
        guard: &mut Option<MinitouchSession>,
        payload: &str,
        wait_ms: u64,
    ) -> Result<()> {
        for attempt in 0..2 {
            let _ = self.ensure_connected(guard).await?;
            let sess = guard.as_mut().expect("session connected");
            match tokio::time::timeout(
                Duration::from_secs(5),
                sess.stream.write_all(payload.as_bytes()),
            )
            .await
            {
                Ok(Ok(())) => {
                    match tokio::time::timeout(Duration::from_secs(5), sess.stream.flush()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            tracing::warn!("minitouch flush error (attempt {}): {}", attempt + 1, e);
                            *guard = None;
                            continue;
                        }
                        Err(_) => {
                            tracing::warn!("minitouch flush timed out (5s, attempt {})", attempt + 1);
                            *guard = None;
                            continue;
                        }
                    }
                    if wait_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                    }
                    return Ok(());
                }
                Ok(Err(e)) => {
                    tracing::warn!(
                        "minitouch write error (attempt {}), reconnecting: {}",
                        attempt + 1,
                        e
                    );
                    *guard = None;
                }
                Err(_) => {
                    tracing::warn!(
                        "minitouch write timed out (5s, attempt {}), reconnecting",
                        attempt + 1
                    );
                    *guard = None;
                }
            }
        }
        Err(anyhow!(
            "minitouch daemon write failed after reconnect; periksa emulator atau ubah input_mode = \"legacy_adb\" di config"
        ))
    }

    async fn ensure_connected(&self, guard: &mut Option<MinitouchSession>) -> Result<MinitouchCaps> {
        if let Some(sess) = guard.as_ref() {
            return Ok(sess.caps);
        }
        let sess = self.connect_or_spawn().await?;
        let caps = sess.caps;
        *guard = Some(sess);
        Ok(caps)
    }

    async fn ensure_remote_binary(&self) -> Result<()> {
        let exists = tokio::time::timeout(
            Duration::from_secs(10),
            crate::adb_command(&self.adb_path)
                .args(["-s", &self.serial, "shell", "ls", MINITOUCH_REMOTE_PATH])
                .output(),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|o| o.status.success())
        .unwrap_or(false);
        if !exists {
            push_binary(&self.adb_path, &self.serial, &self.local_bin).await?;
        }
        Ok(())
    }

    async fn connect_or_spawn(&self) -> Result<MinitouchSession> {
        if self.adb_path.as_os_str().is_empty() || self.serial.is_empty() {
            return Err(anyhow!(
                "minitouch daemon requires valid adb_path and serial (or set input_mode = \"legacy_adb\")"
            ));
        }

        self.ensure_remote_binary().await?;

        let port = pick_free_local_port()?;
        let forward = crate::adb_command(&self.adb_path)
            .args([
                "-s",
                &self.serial,
                "forward",
                &format!("tcp:{}", port),
                &format!("localabstract:{}", self.socket_name),
            ])
            .output()
            .await
            .map_err(|e| anyhow!("adb forward failed: {}", e))?;
        if !forward.status.success() {
            return Err(anyhow!(
                "adb forward failed ({}): {}; coba input_mode = \"legacy_adb\"",
                forward.status,
                String::from_utf8_lossy(&forward.stderr).trim()
            ));
        }

        // 1. Coba sambung jika daemon dengan socket ini sudah berjalan di device.
        if let Ok((stream, caps)) = try_connect_and_handshake(port).await {
            tracing::info!(
                "minitouch daemon attached: sock={} port={} caps={}x{} pressure={}",
                self.socket_name, port, caps.max_x, caps.max_y, caps.max_pressure
            );
            return Ok(MinitouchSession {
                stream,
                caps,
                port,
                adb_path: self.adb_path.clone(),
                serial: self.serial.clone(),
                child: None,
            });
        }

        // 2. Belum berjalan -> spawn daemon baru.
        let mut child = crate::adb_command(&self.adb_path)
            .args([
                "-s",
                &self.serial,
                "shell",
                MINITOUCH_REMOTE_PATH,
                "-n",
                &self.socket_name,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                anyhow!(
                    "gagal spawn minitouch daemon: {} (ubah input_mode = \"legacy_adb\" di config untuk fallback)",
                    e
                )
            })?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = child.try_wait()? {
                let mut err_msg = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    use tokio::io::AsyncReadExt;
                    let _ = stderr.read_to_string(&mut err_msg).await;
                }
                let _ = crate::adb_command(&self.adb_path)
                    .args(["-s", &self.serial, "forward", "--remove", &format!("tcp:{}", port)])
                    .output()
                    .await;
                return Err(anyhow!(
                    "minitouch daemon exited immediately ({}): {} â€” periksa device/binary atau ubah input_mode = \"legacy_adb\" di config",
                    status,
                    err_msg.trim()
                ));
            }

            if let Ok((stream, caps)) = try_connect_and_handshake(port).await {
                tracing::info!(
                    "minitouch daemon started: sock={} port={} caps={}x{} pressure={}",
                    self.socket_name, port, caps.max_x, caps.max_y, caps.max_pressure
                );
                return Ok(MinitouchSession {
                    stream,
                    caps,
                    port,
                    adb_path: self.adb_path.clone(),
                    serial: self.serial.clone(),
                    child: Some(child),
                });
            }

            if tokio::time::Instant::now() >= deadline {
                let _ = child.start_kill();
                let _ = crate::adb_command(&self.adb_path)
                    .args(["-s", &self.serial, "forward", "--remove", &format!("tcp:{}", port)])
                    .output()
                    .await;
                return Err(anyhow!(
                    "timed out connecting to minitouch daemon (sock={}); ubah input_mode = \"legacy_adb\" di config untuk fallback",
                    self.socket_name
                ));
            }

            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

fn pick_free_local_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| anyhow!("failed to bind ephemeral port for minitouch forward: {}", e))?;
    Ok(listener.local_addr()?.port())
}

async fn try_connect_and_handshake(port: u16) -> Result<(TcpStream, MinitouchCaps)> {
    let stream = tokio::time::timeout(
        Duration::from_millis(400),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .map_err(|_| anyhow!("connect timeout"))?
    .map_err(|e| anyhow!("connect error: {}", e))?;

    let _ = stream.set_nodelay(true);
    let mut reader = BufReader::new(stream);
    let mut caps = MinitouchCaps::default();
    let mut line = String::new();
    let mut got_header = false;

    let read_res = tokio::time::timeout(Duration::from_millis(800), async {
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await?;
            if n == 0 {
                return Err(anyhow!("EOF before minitouch banner"));
            }
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("^ ") {
                let parts: Vec<i32> = rest
                    .split_whitespace()
                    .filter_map(|p| p.parse::<i32>().ok())
                    .collect();
                if parts.len() >= 4 {
                    caps = MinitouchCaps {
                        max_contacts: parts[0].max(1) as u32,
                        max_x: parts[1],
                        max_y: parts[2],
                        max_pressure: parts[3],
                    };
                }
                got_header = true;
            } else if trimmed.starts_with("$ ") || trimmed == "$" {
                break;
            }
        }
        Ok::<(), anyhow::Error>(())
    })
    .await;

    match read_res {
        Ok(Ok(())) if got_header => Ok((reader.into_inner(), caps)),
        Ok(Ok(())) => Err(anyhow!("missing minitouch capability line")),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(anyhow!("handshake timeout")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mumu_vs_bluestacks5_coordinate_mapping() {
        let mumu_caps = MinitouchCaps { max_contacts: 10, max_x: 760, max_y: 1080, max_pressure: 100 };
        assert_eq!(MinitouchDaemon::map_game_to_device(42, 707, true, mumu_caps), (53, 42));

        let bs5_caps = MinitouchCaps { max_contacts: 10, max_x: 32767, max_y: 32767, max_pressure: 0 };
        assert_eq!(MinitouchDaemon::map_game_to_device(540, 380, false, bs5_caps), (16384, 16384));
        assert_eq!(MinitouchDaemon::map_game_to_device(1080, 760, false, bs5_caps), (32767, 32767));
        assert_eq!(MinitouchDaemon::map_game_to_device(42, 707, false, bs5_caps), (1274, 30482));
    }

    #[test]
    fn drag_script_steps_scale_from_game_dist_not_bs5_caps() {
        let bs5_caps = MinitouchCaps { max_contacts: 10, max_x: 32767, max_y: 32767, max_pressure: 0 };
        let (sx, sy) = MinitouchDaemon::map_game_to_device(850, 580, false, bs5_caps);
        let (ex, ey) = MinitouchDaemon::map_game_to_device(850, 250, false, bs5_caps);
        let game_dist = 330.0_f32;
        let loops = (game_dist / 15.0).round().clamp(4.0, 45.0) as i32;
        let script = build_drag_script_for_swipe(sx, sy, ex, ey, loops, 220, 1, 120);
        let total_ms = estimate_script_duration_ms(&script);
        assert_eq!(loops, 22);
        assert!(total_ms < 700, "expected fast <700ms swipe, got {}ms", total_ms);
    }
}
