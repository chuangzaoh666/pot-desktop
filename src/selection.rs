//! Reading the text the person has selected in another program.
//!
//! What the original does (pot 3.0.7, the `selection` crate 1.2.0):
//!
//! * Linux (`selection::linux::get_text`, 0xc82720): read the X11 PRIMARY
//!   selection when `XDG_SESSION_TYPE=x11`; on Wayland read the Wayland PRIMARY
//!   selection, and when the compositor has no primary-selection protocol set
//!   `XDG_SESSION_TYPE=x11` / `GDK_BACKEND=x11` and try the X11 clipboard. There
//!   is no key simulation at all, so a program that never publishes PRIMARY
//!   (games, many Electron/Java windows, remote desktops) yields nothing.
//!   X11 reading uses a 100 ms selection-conversion timeout
//!   (`get_text_on_x11`, 0xc83380) and trims NUL and whitespace.
//! * Windows (same crate, `selection::windows`): first UI Automation
//!   (`UIA_TextPatternId`, for Edge/Chrome/UWP), then a simulated Ctrl+C plus a
//!   100 ms wait and a clipboard read, restoring the previous clipboard.
//!
//! The rebuild follows the same order but adds the Windows-style copy fallback
//! on Linux too, and never silently returns an unrelated clipboard value. If
//! nothing can be read, the report says which step failed.

use serde::Serialize;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Windows and the original's X11 code both allow 100 ms for the selection
/// owner to answer.
pub const SELECTION_TIMEOUT_MS: u64 = 100;
/// After a simulated copy, wait this long for the clipboard owner to publish.
const COPY_POLL_MS: u64 = 400;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub session_type: String,
    pub wayland_display: String,
    pub x11_display: String,
    pub primary_wayland: Option<String>,
    pub primary_x11: Option<String>,
    pub clipboard_before: String,
    pub copy_attempted: bool,
    pub copy_tool: String,
    pub copied: Option<String>,
    pub chosen: String,
    pub method: String,
    pub notes: Vec<String>,
}

impl Report {
    /// One line for the log file.
    pub fn log_line(&self) -> String {
        format!(
            "session={} wayland={} x11={} primary_wayland={} primary_x11={} clipboard={} copy={} method={}",
            if self.session_type.is_empty() {
                "?"
            } else {
                &self.session_type
            },
            !self.wayland_display.is_empty(),
            !self.x11_display.is_empty(),
            self.primary_wayland
                .as_ref()
                .map(|t| t.chars().count())
                .unwrap_or(0),
            self.primary_x11
                .as_ref()
                .map(|t| t.chars().count())
                .unwrap_or(0),
            self.clipboard_before.chars().count(),
            if self.copy_attempted {
                self.copy_tool.as_str()
            } else {
                "-"
            },
            if self.method.is_empty() {
                "none"
            } else {
                &self.method
            },
        )
    }

    pub fn environment_line(&self) -> String {
        let mut parts = Vec::new();
        parts.push(format!(
            "会话 {}",
            if self.session_type.is_empty() {
                "未设置"
            } else {
                &self.session_type
            }
        ));
        if !self.wayland_display.is_empty() {
            parts.push(format!("WAYLAND_DISPLAY={}", self.wayland_display));
        }
        if !self.x11_display.is_empty() {
            parts.push(format!("DISPLAY={}", self.x11_display));
        }
        parts.join(" · ")
    }

    pub fn primary_summary(&self) -> String {
        let w = match &self.primary_wayland {
            Some(t) if !t.is_empty() => format!("{} 字", t.chars().count()),
            _ => "空".to_string(),
        };
        let x = match &self.primary_x11 {
            Some(t) if !t.is_empty() => format!("{} 字", t.chars().count()),
            _ => "空".to_string(),
        };
        format!("Wayland {w} · X11 {x}")
    }

    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string())
    }

    /// Short, plain-language explanation of an empty result.
    pub fn failure_hint(&self) -> String {
        if !self.chosen.is_empty() {
            return String::new();
        }
        if self.copy_attempted {
            return "已尝试模拟 Ctrl+C，但剪贴板没有变化。目标程序可能没有把选中内容当作文本，或者按键没有送到它。".to_string();
        }
        let mut hint = String::from(
            "没有读到主选区（PRIMARY）。原版在 Linux 只读主选区，从不模拟 Ctrl+C，所以游戏、VS Code/Electron、Java 程序等不写入主选区时就得到空文本。",
        );
        if self.session_type == "wayland" && self.primary_wayland.is_none() {
            hint.push_str("此 Wayland 会话没有可读的主选区。");
        }
        if self.session_type == "wayland" && self.primary_x11.as_deref().unwrap_or("").is_empty() {
            hint.push_str("回退的 X11 主选区也为空或不可用。");
        }
        hint.push_str("用 /selection_translate 或热键时，程序会再尝试模拟一次复制。");
        hint
    }
}

pub fn read_text(allow_copy: bool) -> (String, Report) {
    let mut report = Report {
        session_type: std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
        wayland_display: std::env::var("WAYLAND_DISPLAY").unwrap_or_default(),
        x11_display: std::env::var("DISPLAY").unwrap_or_default(),
        ..Default::default()
    };
    report.clipboard_before = read_clipboard();

    #[cfg(target_os = "linux")]
    {
        if !report.wayland_display.is_empty() {
            report.primary_wayland = read_wayland_primary();
        }
        if !report.x11_display.is_empty() {
            report.primary_x11 = read_x11_primary();
        }
    }
    #[cfg(target_os = "windows")]
    {
        // UI Automation is not implemented in this rebuild; the clipboard copy
        // path below covers the same "almost all applications" case.
        report
            .notes
            .push("Windows 上使用 Ctrl+C 兜底，不读 UI Automation。".into());
    }
    #[cfg(target_os = "macos")]
    {
        report
            .notes
            .push("macOS 上使用 Cmd+C 兜底，原版通过辅助功能读取。".into());
    }

    if let Some(text) = non_empty(report.primary_wayland.clone()) {
        report.chosen = text;
        report.method = "wayland-primary".into();
    } else if let Some(text) = non_empty(report.primary_x11.clone()) {
        report.chosen = text;
        report.method = "x11-primary".into();
    } else if allow_copy {
        report.copy_attempted = true;
        report.copy_tool = copy_tool_name();
        if send_copy() {
            let started = Instant::now();
            let mut found = None;
            while started.elapsed() < Duration::from_millis(COPY_POLL_MS) {
                std::thread::sleep(Duration::from_millis(30));
                let now = read_clipboard();
                if !now.trim().is_empty() && now != report.clipboard_before {
                    found = Some(now);
                    break;
                }
            }
            restore_clipboard(&report.clipboard_before);
            report.copied = found.clone();
            if let Some(text) = non_empty(found) {
                report.chosen = text;
                report.method = "clipboard-copy".into();
            }
        } else {
            report
                .notes
                .push(format!("复制兜底不可用：{}", report.copy_tool));
        }
    }

    report.chosen = report.chosen.trim().to_string();
    crate::config::append_log(&format!("[selection] {}", report.log_line()));
    (report.chosen.clone(), report)
}

pub fn read_primary_only() -> Report {
    read_text(false).1
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|t| {
        let t = t.trim_matches('\u{0}').trim().to_string();
        if t.is_empty() { None } else { Some(t) }
    })
}

fn read_wayland_primary() -> Option<String> {
    run_text("wl-paste", &["--primary", "--no-newline"], 900)
}

fn read_x11_primary() -> Option<String> {
    for (program, args) in [
        ("xclip", &["-o", "-selection", "primary"][..]),
        ("xsel", &["-op"][..]),
    ] {
        if let Some(text) = run_text(program, args, 900) {
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
    }
    None
}

fn read_clipboard() -> String {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            if let Some(text) = run_text("wl-paste", &["--no-newline"], 900) {
                return text;
            }
        }
    }
    arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok())
        .unwrap_or_default()
}

fn restore_clipboard(old: &str) {
    if old.is_empty() {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.clear();
        }
        return;
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            if let Ok(mut child) = Command::new("wl-copy")
                .arg("--")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                use std::io::Write;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(old.as_bytes());
                }
                let _ = child.wait();
                return;
            }
        }
    }
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(old.to_string());
    }
}

fn copy_tool_name() -> String {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && which("wtype") {
            return "wtype".into();
        }
        if which("xdotool") {
            return "xdotool".into();
        }
    }
    #[cfg(target_os = "windows")]
    {
        return "powershell SendKeys".into();
    }
    #[cfg(target_os = "macos")]
    {
        return "osascript".into();
    }
    #[allow(unreachable_code)]
    "none".into()
}

fn send_copy() -> bool {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && which("wtype") {
            if Command::new("wtype")
                .args(["-M", "ctrl", "-k", "c", "-m", "ctrl"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return true;
            }
        }
        if which("xdotool") {
            return Command::new("xdotool")
                .args(["key", "--clearmodifiers", "ctrl+c"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        }
    }
    #[cfg(target_os = "windows")]
    {
        let script = "$wshell = New-Object -ComObject wscript.shell; $wshell.SendKeys('^c')";
        return Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    #[cfg(target_os = "macos")]
    {
        return Command::new("osascript")
            .args([
                "-e",
                "tell application \"System Events\" to keystroke \"c\" using command down",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    }
    #[allow(unreachable_code)]
    false
}

#[cfg(target_os = "linux")]
fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(program);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

/// Run a helper, read at most `timeout_ms` of output, and never let a stuck
/// selection owner freeze the window.
fn run_text(program: &str, args: &[&str], timeout_ms: u64) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Drain stdout on a helper thread so a large selection cannot fill the pipe
    // and block the child before it exits.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let bytes = reader.join().ok()?;
                return Some(String::from_utf8_lossy(&bytes).to_string());
            }
            Ok(None) => {
                if started.elapsed() > Duration::from_millis(timeout_ms) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    }
}
