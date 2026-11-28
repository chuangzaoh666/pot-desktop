//! Tray icon and its menu.
//!
//! One implementation for every platform: `tray-icon` uses the native tray on Windows and
//! macOS, and StatusNotifierItem (no GTK needed) on Linux. Menu clicks are turned into the
//! same events as the local HTTP calls, so the app keeps running in the tray and the
//! window is only hidden.

use crate::server::ServerEvent;
use std::sync::mpsc::Sender;
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub struct Tray {
    _icon: TrayIcon,
}

pub fn start(
    tx: Sender<ServerEvent>,
    zh: bool,
    clipboard_monitor: bool,
    auto_copy: &str,
    wake: egui::Context,
) -> Result<Tray, String> {
    let t = |en: &str, cn: &str| if zh { cn.to_string() } else { en.to_string() };

    // The item order and ids are the original's (`pot::tray::update_tray`
    // 0x39fa70 and `tray_event_handler` 0x397ab0): input_translate,
    // clipboard_monitor, the translate_auto_copy radio group, ocr_recognize,
    // ocr_translate, config, view_log, restart, quit. `check_update` has no
    // updater in this rebuild, so it is the one original item left out.
    let menu = Menu::new();
    let input = MenuItem::with_id(
        "input_translate",
        t("Input Translate", "输入翻译"),
        true,
        None,
    );
    let clipboard = CheckMenuItem::with_id(
        "clipboard_monitor",
        t("Clipboard Monitor", "监听剪切板"),
        true,
        clipboard_monitor,
        None,
    );
    let copy = Submenu::with_id(
        "copy_auto",
        t("Copy Automatically", "自动复制"),
        true,
    );
    let copy_target = CheckMenuItem::with_id(
        "copy_target",
        t("Target", "译文"),
        true,
        auto_copy == "target",
        None,
    );
    let copy_source = CheckMenuItem::with_id(
        "copy_source",
        t("Source", "原文"),
        true,
        auto_copy == "source",
        None,
    );
    let copy_both = CheckMenuItem::with_id(
        "copy_source_target",
        t("Source+Target", "原文+译文"),
        true,
        auto_copy == "source_target",
        None,
    );
    let copy_off = CheckMenuItem::with_id(
        "copy_disable",
        t("Disable", "关闭"),
        true,
        auto_copy == "disable",
        None,
    );
    copy.append_items(&[&copy_target, &copy_source, &copy_both, &copy_off])
        .map_err(|e| e.to_string())?;

    let recognize = MenuItem::with_id(
        "ocr_recognize",
        t("OCR Recognize", "文字识别"),
        true,
        None,
    );
    let ocr = MenuItem::with_id(
        "ocr_translate",
        t("OCR Translate", "截图翻译"),
        true,
        None,
    );
    let settings = MenuItem::with_id("config", t("Config", "偏好设置"), true, None);
    let log = MenuItem::with_id("view_log", t("View Log", "查看日志"), true, None);
    let restart = MenuItem::with_id(
        "restart",
        t("Restart", "重启应用"),
        true,
        None,
    );
    let quit = MenuItem::with_id("quit", t("Quit", "退出"), true, None);
    menu.append_items(&[
        &input,
        &clipboard,
        &copy,
        &PredefinedMenuItem::separator(),
        &recognize,
        &ocr,
        &PredefinedMenuItem::separator(),
        &settings,
        &restart,
        &log,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .map_err(|e| e.to_string())?;

    let icon = Icon::from_rgba(icon_rgba(32), 32, 32).map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::new()
        // Without an explicit id the StatusNotifierItem id is automatically
        // `"<pid>-<counter>"`, which dux-shell prints as e.g. "24766-1" in its
        // right-click menu. A fixed id/title makes every shell show pot-rust.
        .with_id("pot-rust")
        .with_title("pot-rust")
        .with_menu(Box::new(menu))
        .with_tooltip("pot-rust")
        .with_icon(icon)
        .build()
        .map_err(|e| e.to_string())?;

    let menu_tx = tx.clone();
    let menu_wake = wake.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let ev = match event.id.0.as_str() {
            "input_translate" => Some(ServerEvent::InputTranslate),
            "clipboard_monitor" => Some(ServerEvent::ToggleClipboard),
            "copy_target" => Some(ServerEvent::SetAutoCopy("target".into())),
            "copy_source" => Some(ServerEvent::SetAutoCopy("source".into())),
            "copy_source_target" => Some(ServerEvent::SetAutoCopy("source_target".into())),
            "copy_disable" => Some(ServerEvent::SetAutoCopy("disable".into())),
            "ocr_recognize" => Some(ServerEvent::OcrRecognize { screenshot: true }),
            "ocr_translate" => Some(ServerEvent::OcrTranslate { screenshot: true }),
            "config" => Some(ServerEvent::OpenConfig),
            "view_log" => Some(ServerEvent::ViewLog),
            "restart" => Some(ServerEvent::Restart),
            "quit" => Some(ServerEvent::Quit),
            _ => None,
        };
        if let Some(ev) = ev {
            let _ = menu_tx.send(ev);
        }
        menu_wake.request_repaint();
    }));

    let click_tx = tx;
    let click_wake = wake;
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = click_tx.send(ServerEvent::TrayClick);
            click_wake.request_repaint();
        }
    }));

    Ok(Tray { _icon: tray })
}

/// A small Pot-like mark: rounded teal square with two white arrows.
fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let radius = s * 0.22;
    let teal = [0x49u8, 0xce, 0xe9];
    let white = [0xffu8, 0xff, 0xff];
    let segs = [
        // arrow to the right (top)
        ((s * 0.28, s * 0.36), (s * 0.68, s * 0.36)),
        ((s * 0.68, s * 0.36), (s * 0.56, s * 0.25)),
        ((s * 0.68, s * 0.36), (s * 0.56, s * 0.47)),
        // arrow to the left (bottom)
        ((s * 0.32, s * 0.64), (s * 0.72, s * 0.64)),
        ((s * 0.32, s * 0.64), (s * 0.44, s * 0.53)),
        ((s * 0.32, s * 0.64), (s * 0.44, s * 0.75)),
    ];
    let half = s * 0.045;
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let cover = rounded_cover(px, py, s, radius);
            if cover <= 0.0 {
                continue;
            }
            let mut ink = 0.0f32;
            for (a, b) in segs {
                let d = dist_to_segment(px, py, a, b);
                ink = ink.max((half + 0.6 - d).clamp(0.0, 1.0));
            }
            let color = [
                mix(teal[0], white[0], ink),
                mix(teal[1], white[1], ink),
                mix(teal[2], white[2], ink),
            ];
            let i = ((y * size + x) * 4) as usize;
            rgba[i] = color[0];
            rgba[i + 1] = color[1];
            rgba[i + 2] = color[2];
            rgba[i + 3] = (cover * 255.0).round() as u8;
        }
    }
    rgba
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)).round() as u8
}

fn rounded_cover(x: f32, y: f32, size: f32, radius: f32) -> f32 {
    let cx = x.clamp(radius, size - radius);
    let cy = y.clamp(radius, size - radius);
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    (radius + 0.5 - d).clamp(0.0, 1.0)
}

fn dist_to_segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (ax, ay) = a;
    let (bx, by) = b;
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 0.0 {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = wx - vx * t;
    let dy = wy - vy * t;
    (dx * dx + dy * dy).sqrt()
}
