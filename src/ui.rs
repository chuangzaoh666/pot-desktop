mod neo;

use crate::config::{APP_VERSION, Config, HistoryEntry};
use crate::engine::{self, ENGINES};
use crate::lang::{self, LANGUAGES};
use crate::ocr;
use crate::server::{self, ServerEvent};
use crate::tray;
use crate::tts;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Id,
    Layout, Margin, Rect, Response, RichText, Sense, Stroke, Ui, Vec2,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Theme {
    bg: Color32,
    fg: Color32,
    c1: Color32,
    c2: Color32,
    c3: Color32,
    c4: Color32,
    primary: Color32,
    primary_fg: Color32,
    dim: Color32,
    danger: Color32,
}

impl Theme {
    fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(0x20, 0x20, 0x20),
            fg: Color32::from_rgb(0xe7, 0xe7, 0xe7),
            c1: Color32::from_rgb(0x28, 0x28, 0x28),
            c2: Color32::from_rgb(0x30, 0x30, 0x30),
            c3: Color32::from_rgb(0x38, 0x38, 0x38),
            c4: Color32::from_rgb(0x40, 0x40, 0x40),
            primary: Color32::from_rgb(0x49, 0xce, 0xe9),
            primary_fg: Color32::from_rgb(0x18, 0x18, 0x18),
            dim: Color32::from_rgb(0xa7, 0xa7, 0xa7),
            danger: Color32::from_rgb(0xff, 0x8a, 0x80),
        }
    }

    fn light() -> Self {
        Self {
            bg: Color32::from_rgb(0xff, 0xff, 0xff),
            fg: Color32::from_rgb(0x18, 0x18, 0x18),
            c1: Color32::from_rgb(0xee, 0xee, 0xee),
            c2: Color32::from_rgb(0xdd, 0xdd, 0xdd),
            c3: Color32::from_rgb(0xcc, 0xcc, 0xcc),
            c4: Color32::from_rgb(0xbb, 0xbb, 0xbb),
            primary: Color32::from_rgb(0x35, 0x78, 0xe5),
            primary_fg: Color32::from_rgb(0xff, 0xff, 0xff),
            dim: Color32::from_rgb(0x68, 0x68, 0x68),
            danger: Color32::from_rgb(0xc6, 0x28, 0x28),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Hotkey,
    Translate,
    Recognize,
    Services,
    Plugin,
    History,
    Backup,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Icon {
    Speaker,
    Copy,
    Newline,
    Clear,
    Pin,
    Close,
    Swap,
    ChevronDown,
    ChevronUp,
    Gear,
    Camera,
    Clipboard,
    Bookmark,
    ArrowLeft,
}

#[derive(Clone)]
enum Status {
    Loading,
    Done(String),
    Failed(String),
}

struct EngineCard {
    engine: String,
    status: Status,
}

enum Msg {
    Engine {
        request: u64,
        engine: String,
        outcome: Result<String, String>,
    },
    Ocr {
        recognize_only: bool,
        outcome: Result<String, String>,
    },
    Toast(String),
    Server(ServerEvent),
    /// A pointer button was pressed on the guard surface, i.e. outside the
    /// translation window (Wayland has no global click event otherwise).
    ClickOutside,
}

struct Shot {
    path: Option<PathBuf>,
    frames: u32,
    requested: bool,
    saved: Arc<AtomicBool>,
    close_after: u8,
    started_at: Instant,
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct PotApp {
    cfg: Config,
    theme: Theme,
    dark: bool,
    /// The settings page is the root OS window; this is true while it is on screen.
    settings_open: bool,
    /// Translation is its own OS window, created on demand.
    translate_open: bool,
    /// Request focus for the translation window on its next frame.
    translate_focus: bool,
    tab: Tab,

    source: String,
    committed: String,
    detected: String,
    source_lang: String,
    target_lang: String,
    results: Vec<EngineCard>,
    collapsed: BTreeSet<String>,
    request: u64,
    copied_request: u64,
    last_edit: Option<Instant>,
    focus_source: bool,
    source_focused: bool,

    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    server_tx: Sender<ServerEvent>,
    wake: egui::Context,

    history: Vec<HistoryEntry>,
    history_query: String,

    toast: Option<(String, Instant)>,
    ocr_busy: bool,
    tts_busy: bool,

    last_clipboard: String,
    last_clipboard_poll: Instant,
    /// Last selection probe, shown on Settings > 翻译设置 and updated by the
    /// selection_translate route. It names the method that worked and why an
    /// empty result happened.
    selection_report: Option<crate::selection::Report>,

    tray_active: bool,
    tray_status: String,
    visible: bool,
    can_hide: bool,
    quitting: bool,
    start_hidden: bool,
    blur_since: Option<Instant>,
    /// Time of the last pointer press delivered to the translation window.
    /// Clicking inside the window can briefly report the viewport as unfocused
    /// under XWayland; such a click must never trigger the blur-to-hide path.
    inside_press_at: Option<Instant>,
    /// Set when a blur immediately follows an inside click; stays true until the
    /// window regains focus or an outside click hides it.
    blur_from_inside: bool,
    shown_at: Instant,
    was_focused: bool,
    focus_cmd_at: Instant,
    visible_frames: u32,
    ocr_result_open: bool,
    /// Set when a hidden settings window must run one UI pass (to create the
    /// translation window or to show itself again).
    needs_root_pass: bool,
    /// Last size written to the config, so a drag does not save on every frame.
    last_saved_size: Option<(f32, f32)>,

    server_status: String,
    tesseract_ok: bool,
    backup_status: String,
    plugin_path: String,
    plugin_status: String,

    shot: Shot,
    neo: neo::NeoState,
    applied_font_size: f32,
    applied_font: String,
    applied_fallback_font: String,
    applied_font_weight: String,
    applied_ui_scale: f32,
    started: bool,
    /// The original's `config_window` centers the settings window after setting
    /// its size (`WindowMessage::Center` at 0x62cd7b); this runs once, when the
    /// monitor size and the window rectangle are known.
    settings_centered: bool,
    /// Wayland click-outside guard (Linux only). `None` on other platforms or
    /// when the compositor has no wlr-layer-shell.
    #[cfg(target_os = "linux")]
    click_guard: Option<crate::clickguard::Guard>,
    #[cfg(target_os = "linux")]
    click_guard_rect: Option<crate::clickguard::Rect>,
    #[cfg(target_os = "linux")]
    click_guard_local: Option<(f64, f64)>,
    #[cfg(target_os = "linux")]
    click_guard_query_at: Instant,
}

impl PotApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        screenshot: Option<PathBuf>,
        hidden: bool,
        can_hide: bool,
        server_listener: Option<std::net::TcpListener>,
    ) -> Self {
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("PotApp::new start");
        }
        // `pot::config::is_first_run` (`0x62b7d0`): an existing but empty
        // `config.json` still counts as a first run, because the test is the
        // store map's length, not the file's presence.
        let fresh_config = Config::is_first_run();
        let mut cfg = Config::load();
        // A crash during OCR leaves the marker behind; a fresh process is never
        // busy, and the screenshot shortcut checks this file before it starts.
        let _ = std::fs::remove_file(ocr_busy_marker());
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("config loaded");
        }
        if fresh_config {
            crate::plugin::append_installed_plugins(&mut cfg);
            cfg.save();
            if std::env::var_os("POT_DEBUG").is_some() {
                eprintln!("fresh config written to {}", Config::path().display());
            }
        }
        crate::plugin::prune_service_lists(&mut cfg);
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("plugins pruned");
        }
        let shot = Shot {
            path: screenshot.clone(),
            frames: 0,
            requested: false,
            saved: Arc::new(AtomicBool::new(false)),
            close_after: 0,
            started_at: Instant::now(),
        };
        if screenshot.is_some() {
            cfg.transparent = false;
            cfg.history_disable = true;
            cfg.app_theme = "dark".into();
            // The saved picture is the original's 800x600 drawing at 100 %; the
            // person's zoom setting would enlarge every row and make the picture
            // incomparable with the reference. It is never written back.
            cfg.app_ui_scale = 100.0;
            if std::env::var_os("POT_SHOT_LANG").is_none() {
                cfg.app_language = "zh_cn".into();
            }
            if std::env::var_os("POT_SHOT_KEEP_ENGINES").is_none() {
                cfg.translate_engines = if std::env::var_os("POT_SHOT_TRANSLATE").is_some() {
                    vec!["local".into(), "mymemory".into()]
                } else {
                    // The service page in the reference shows the person's two
                    // installed plugin services (Baidu and DeepSeek). Use the
                    // installed folders when they exist so the saved picture
                    // shows the same layout, and fall back to two keyless
                    // built-ins on a machine without plugins.
                    let mut demo: Vec<String> = crate::plugin::list_kind("translate")
                        .into_iter()
                        .take(2)
                        .map(|p| p.name)
                        .collect();
                    if demo.is_empty() {
                        demo = vec!["google".into(), "local".into()];
                    }
                    demo
                };
            }
        }
        let dark = match cfg.app_theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => cc
                .egui_ctx
                .system_theme()
                .map(|t| t == egui::Theme::Dark)
                .unwrap_or(true),
        };
        install_fonts(
            &cc.egui_ctx,
            dark,
            cfg.app_font_size,
            &cfg.app_font,
            &cfg.app_fallback_font,
            &cfg.app_font_weight,
        );
        let (tx, rx) = channel();
        let (server_tx, server_rx) = channel::<ServerEvent>();
        let shot_mode = shot.path.is_some();
        // The wayland guard is created before the window so its protocol
        // objects live on their own connection; it is only armed while the
        // translation window is visible.
        #[cfg(target_os = "linux")]
        let click_guard = if shot_mode {
            None
        } else {
            let click_tx = tx.clone();
            let click_wake = cc.egui_ctx.clone();
            crate::clickguard::start(move || {
                let _ = click_tx.send(Msg::ClickOutside);
                click_wake.request_repaint();
            })
        };
        let mut app = Self {
            source_lang: cfg.translate_source_language.clone(),
            target_lang: cfg.translate_target_language.clone(),
            theme: if dark { Theme::dark() } else { Theme::light() },
            dark,
            cfg,
            settings_open: !shot_mode && !hidden,
            translate_open: false,
            translate_focus: false,
            tab: Tab::General,
            source: String::new(),
            committed: String::new(),
            detected: String::new(),
            results: Vec::new(),
            collapsed: BTreeSet::new(),
            request: 0,
            copied_request: 0,
            last_edit: None,
            focus_source: true,
            source_focused: false,
            tx: tx.clone(),
            rx,
            server_tx: server_tx.clone(),
            wake: cc.egui_ctx.clone(),
            history: crate::config::load_history(),
            history_query: String::new(),
            toast: None,
            ocr_busy: false,
            tts_busy: false,
            last_clipboard: String::new(),
            last_clipboard_poll: Instant::now() - Duration::from_secs(5),
            selection_report: None,
            tray_active: false,
            tray_status: String::new(),
            visible: shot_mode,
            can_hide,
            quitting: false,
            start_hidden: hidden,
            blur_since: None,
            inside_press_at: None,
            blur_from_inside: false,
            shown_at: Instant::now(),
            was_focused: false,
            focus_cmd_at: Instant::now() - Duration::from_secs(5),
            visible_frames: 0,
            ocr_result_open: false,
            needs_root_pass: true,
            last_saved_size: None,
            server_status: String::new(),
            tesseract_ok: ocr::tesseract_available(),
            backup_status: String::new(),
            plugin_path: String::new(),
            plugin_status: String::new(),
            shot,
            neo: neo::NeoState::default(),
            applied_font_size: 16.0,
            applied_font: String::new(),
            applied_fallback_font: String::new(),
            applied_font_weight: String::new(),
            applied_ui_scale: 100.0,
            started: false,
            settings_centered: false,
            #[cfg(target_os = "linux")]
            click_guard,
            #[cfg(target_os = "linux")]
            click_guard_rect: None,
            #[cfg(target_os = "linux")]
            click_guard_local: None,
            #[cfg(target_os = "linux")]
            click_guard_query_at: Instant::now() - Duration::from_secs(10),
        };
        app.applied_font_size = app.cfg.app_font_size;
        app.applied_font = app.cfg.app_font.clone();
        app.applied_fallback_font = app.cfg.app_fallback_font.clone();
        app.applied_font_weight = app.cfg.app_font_weight.clone();
        app.applied_ui_scale = app.cfg.app_ui_scale;
        let scale = (app.cfg.app_ui_scale / 100.0).clamp(0.8, 1.5);
        cc.egui_ctx.set_zoom_factor(scale);
        crate::config::append_log("pot-rust started");
        let shot_translate = std::env::var_os("POT_SHOT_TRANSLATE").is_some();
        if app.shot.path.is_some() {
            app.tab = if shot_translate {
                Tab::Translate
            } else {
                match std::env::var("POT_SHOT_TAB").as_deref() {
                    Ok("general") => Tab::General,
                    Ok("translate") => Tab::Translate,
                    Ok("recognize") => Tab::Recognize,
                    Ok("hotkey") => Tab::Hotkey,
                    Ok("history") => Tab::History,
                    Ok("backup") => Tab::Backup,
                    Ok("about") => Tab::About,
                    Ok("services") => Tab::Services,
                    _ => Tab::Services,
                }
            };
        }
        // Local call server, exactly like the original.
        let bridge = tx.clone();
        let bridge_wake = app.wake.clone();
        std::thread::spawn(move || {
            for event in server_rx {
                if bridge.send(Msg::Server(event)).is_err() {
                    break;
                }
                bridge_wake.request_repaint();
            }
        });
        match match server_listener {
            // The port was bound before the window was created (single instance).
            Some(listener) => {
                server::serve(listener, server_tx.clone());
                Ok(())
            }
            None => server::start(app.cfg.server_port, server_tx.clone()),
        } {
            Ok(()) => app.server_status = format!("Listening on 127.0.0.1:{}", app.cfg.server_port),
            Err(e) => app.server_status = e,
        }
        // The tray icon is started by `start_tray` from main, so its handle can be
        // kept outside the shared app state (it is not Send).
        if app.shot.path.is_some() && std::env::var_os("POT_SHOT_TRANSLATE").is_some() {
            app.source = std::env::var("POT_SHOT_TEXT").unwrap_or_else(|_| "Hello World".into());
            app.last_edit = Some(Instant::now());
        }
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("PotApp::new done");
        }
        app
    }

    /// Creates the tray icon. The caller keeps the returned handle alive.
    pub fn start_tray(&mut self) -> Option<tray::Tray> {
        if self.shot.path.is_some() {
            return None;
        }
        let zh = self.cfg.app_language == "zh_cn";
        match tray::start(
            self.server_tx.clone(),
            zh,
            self.cfg.clipboard_monitor,
            &self.cfg.translate_auto_copy,
            self.wake.clone(),
        ) {
            Ok(t) => {
                self.tray_active = true;
                let ready = self.tr("Running in the tray", "在托盘中运行");
                self.tray_status = ready;
                Some(t)
            }
            Err(e) => {
                self.tray_status = format!("Tray unavailable: {e}");
                eprintln!("Tray unavailable: {e}");
                None
            }
        }
    }

    fn tr(&self, en: &str, zh: &str) -> String {
        if self.cfg.app_language == "zh_cn" {
            zh.to_string()
        } else {
            en.to_string()
        }
    }

    // -----------------------------------------------------------------------
    // Translation
    // -----------------------------------------------------------------------

    fn trigger_translate(&mut self) {
        let text = self.source.trim().to_string();
        if text.is_empty() {
            return;
        }
        let from = self.source_lang.clone();
        let detected = if from == "auto" {
            lang::detect(&text)
        } else {
            from.clone()
        };
        self.detected = detected.clone();
        let target = lang::resolve_target(
            &from,
            &self.target_lang,
            &detected,
            &self.cfg.translate_second_language,
        );
        self.committed = text.clone();
        self.request += 1;
        let request = self.request;
        self.results = self
            .cfg
            .translate_engines
            .iter()
            .map(|e| EngineCard {
                engine: e.clone(),
                status: Status::Loading,
            })
            .collect();
        if self.results.is_empty() {
            self.show_toast("Enable a translation service in Settings → Service");
            return;
        }
        for engine_key in self.cfg.translate_engines.clone() {
            let tx = self.tx.clone();
            let text = text.clone();
            let from = from.clone();
            let target = target.clone();
            let detected = detected.clone();
            let cfg = self.cfg.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let outcome =
                    engine::translate(&engine_key, &text, &from, &target, &detected, &cfg);
                let _ = tx.send(Msg::Engine {
                    request,
                    engine: engine_key,
                    outcome,
                });
                wake.request_repaint();
            });
        }
        if self.cfg.history_disable {
            // still translating, just not recording
        }
    }

    fn apply_engine_result(
        &mut self,
        ctx: &egui::Context,
        request: u64,
        key: &str,
        outcome: Result<String, String>,
    ) {
        if request != self.request {
            return;
        }
        let text = self.committed.clone();
        let detected = self.detected.clone();
        let target = self.target_lang.clone();
        let mut success_text: Option<String> = None;
        for card in &mut self.results {
            if card.engine != key {
                continue;
            }
            match outcome {
                Ok(ref value) if !value.trim().is_empty() => {
                    card.status = Status::Done(value.trim().to_string());
                    success_text = Some(value.trim().to_string());
                }
                Ok(_) => card.status = Status::Failed("Empty answer".into()),
                Err(ref e) => card.status = Status::Failed(e.clone()),
            }
        }
        if let Some(result) = success_text {
            if !self.cfg.history_disable {
                self.history.insert(
                    0,
                    HistoryEntry {
                        text: text.clone(),
                        source: detected.clone(),
                        target: target.clone(),
                        service: key.to_string(),
                        result: result.clone(),
                        timestamp: crate::config::now_ms(),
                    },
                );
                self.history.truncate(500);
                crate::config::save_history(&self.history);
            }
            let first = self
                .cfg
                .translate_engines
                .first()
                .cloned()
                .unwrap_or_default();
            if key == first && self.copied_request != request {
                self.copied_request = request;
                let copy = match self.cfg.translate_auto_copy.as_str() {
                    "target" => Some(result.clone()),
                    "source_target" => Some(format!("{}\n\n{}", text, result)),
                    "source" => Some(text.clone()),
                    _ => None,
                };
                if let Some(value) = copy {
                    self.copy_to_clipboard(ctx, &value);
                    self.show_toast(self.tr("Copied to clipboard", "已复制到剪贴板").as_str());
                }
            }
        }
        ctx.request_repaint();
    }

    fn copy_to_clipboard(&mut self, ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_string());
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.to_string());
        }
    }

    fn read_clipboard(&mut self) -> String {
        arboard::Clipboard::new()
            .ok()
            .and_then(|mut cb| cb.get_text().ok())
            .unwrap_or_default()
    }

    fn show_toast(&mut self, text: &str) {
        self.toast = Some((text.to_string(), Instant::now()));
    }

    fn speak(&mut self, text: &str, language: &str) {
        if text.trim().is_empty() || self.tts_busy {
            return;
        }
        self.tts_busy = true;
        let tx = self.tx.clone();
        let text = text.to_string();
        let lang = language.to_string();
        let cfg = self.cfg.clone();
        let wake = self.wake.clone();
        let service = self.cfg.tts_service_list.first().cloned().unwrap_or_default();
        std::thread::spawn(move || {
            let audio = if crate::plugin::is_plugin_key(&service) {
                crate::plugin::tts(&service, &text, &lang, &cfg)
            } else {
                tts::fetch_audio(&text, &lang, &cfg)
            };
            match audio.and_then(|b| tts::play_audio(&b)) {
                Ok(_) => {}
                Err(e) => {
                    if let Err(e2) = tts::speak_system(&text) {
                        let _ = tx.send(Msg::Toast(format!("{e}\n{e2}")));
                    }
                }
            }
            wake.request_repaint();
        });
    }

    fn run_ocr(&mut self, ctx: &egui::Context, recognize_only: bool) {
        if self.ocr_busy {
            return;
        }
        self.ocr_busy = true;
        set_ocr_busy_marker(true);
        // Get the translation window out of the way of the region the person selects.
        self.hide_translate(ctx);
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let language = self.cfg.recognize_language.clone();
        let service = self.cfg.recognize_service_list.first().cloned().unwrap_or_default();
        let cfg = self.cfg.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(350));
            let outcome = if crate::plugin::is_plugin_key(&service) {
                ocr::capture_screen()
                    .and_then(|path| crate::plugin::recognize(&service, &path, &language, &cfg))
            } else {
                ocr::screenshot_and_recognize(&language)
            };
            let _ = tx.send(Msg::Ocr {
                recognize_only,
                outcome,
            });
            wake.request_repaint();
        });
    }

    /// `/ocr_recognize?screenshot=false`: another screenshot tool already saved the picture
    /// to the cache folder, so only OCR is needed.
    fn run_ocr_external(&mut self, recognize_only: bool) {
        if self.ocr_busy {
            return;
        }
        self.ocr_busy = true;
        set_ocr_busy_marker(true);
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let language = self.cfg.recognize_language.clone();
        let service = self.cfg.recognize_service_list.first().cloned().unwrap_or_default();
        let cfg = self.cfg.clone();
        std::thread::spawn(move || {
            let outcome = if crate::plugin::is_plugin_key(&service) {
                match ocr::find_external_screenshot() {
                    Some(path) => crate::plugin::recognize(&service, &path, &language, &cfg),
                    None => Err(format!(
                        "Screenshot not found!\nSave it to {} and try again.",
                        ocr::external_screenshot_path().display()
                    )),
                }
            } else {
                ocr::recognize_external_screenshot(&language)
            };
            let _ = tx.send(Msg::Ocr {
                recognize_only,
                outcome,
            });
            wake.request_repaint();
        });
    }

    fn read_selection(&mut self, allow_copy: bool) -> String {
        let (text, report) = crate::selection::read_text(allow_copy);
        self.selection_report = Some(report);
        text
    }

    // -----------------------------------------------------------------------
    // Window, tray and external calls
    // -----------------------------------------------------------------------

    /// The translation window is a separate top-level OS window, not a child of
    /// the settings page. Closing or hiding it therefore leaves the settings page
    /// alone, and the other way round.
    fn translate_viewport_id() -> egui::ViewportId {
        egui::ViewportId::from_hash_of("pot-translate-window")
    }

    fn hide_translate(&mut self, ctx: &egui::Context) {
        if std::env::var_os("POT_DEBUG").is_some() {
            let (focused, esc, close) = ctx.input(|i| {
                (
                    i.viewport().focused,
                    i.key_pressed(egui::Key::Escape),
                    i.viewport().close_requested(),
                )
            });
            eprintln!(
                "hide_translate (visible={} focused={focused:?} esc={esc} close={close} since_open={:?})",
                self.visible,
                self.shown_at.elapsed()
            );
        }
        if self.shot.path.is_some() || !self.can_hide {
            return;
        }
        self.hide_click_guard();
        self.visible = false;
        self.visible_frames = 0;
        self.blur_since = None;
        self.was_focused = false;
        self.ocr_result_open = false;
        if self.translate_open {
            ctx.send_viewport_cmd_to(
                Self::translate_viewport_id(),
                egui::ViewportCommand::Visible(false),
            );
        }
    }

    fn show_translate(&mut self, ctx: &egui::Context) {
        if !self.visible {
            self.visible_frames = 0;
        }
        self.visible = true;
        self.translate_open = true;
        self.translate_focus = true;
        self.needs_root_pass = true;
        self.blur_since = None;
        self.blur_from_inside = false;
        self.inside_press_at = None;
        self.shown_at = Instant::now();
        self.focus_cmd_at = Instant::now();
        self.was_focused = false;
        if self.shot.path.is_none() {
            ctx.send_viewport_cmd_to(
                Self::translate_viewport_id(),
                egui::ViewportCommand::Visible(true),
            );
            ctx.send_viewport_cmd_to(
                Self::translate_viewport_id(),
                egui::ViewportCommand::Focus,
            );
        }
        ctx.request_repaint();
    }

    fn toggle_translate(&mut self, ctx: &egui::Context) {
        if self.visible && self.can_hide {
            self.hide_translate(ctx);
        } else {
            self.show_translate(ctx);
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        self.settings_open = false;
        if self.translate_open && self.shot.path.is_none() {
            ctx.send_viewport_cmd_to(
                Self::translate_viewport_id(),
                egui::ViewportCommand::Close,
            );
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// `on_restart_click` (`0x398ec0`) restarts the app; a second copy of this
    /// rebuild would hand its port to the old process, so start the new process
    /// first and then close this one.
    fn restart(&mut self, ctx: &egui::Context) {
        if self.shot.path.is_none() {
            if let Ok(exe) = std::env::current_exe() {
                let args: Vec<String> = std::env::args().skip(1).collect();
                let _ = std::process::Command::new(exe)
                    .args(args)
                    .env("POT_RESTART_WAIT", "1")
                    .spawn();
            }
        }
        self.quit(ctx);
    }

    /// The settings page is the root window; opening it only shows that window.
    fn open_settings(&mut self, ctx: &egui::Context) {
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("open_settings");
        }
        self.settings_open = true;
        self.needs_root_pass = true;
        if self.shot.path.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }

    fn close_settings(&mut self, ctx: &egui::Context) {
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("close_settings");
        }
        self.settings_open = false;
        if self.shot.path.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }


    fn has_tray(&self) -> bool {
        self.tray_active
    }

    fn focus_window(&mut self, ctx: &egui::Context) {
        self.show_translate(ctx);
    }

    /// The Wayland guard only listens while the translation popup is on screen
    /// and "隐藏窗口失焦" is on.  It is a layer-shell overlay whose input region
    /// is the output minus the window, so it turns any outside click into the
    /// blur the original gets from the window manager.
    #[cfg(target_os = "linux")]
    fn sync_click_guard(&mut self, ctx: &egui::Context, embedded: bool) {
        // Pinned (always on top) suppresses blur closing, like the original.
        let close_on_blur = !self.cfg.translate_always_on_top
            && (self.cfg.translate_close_on_blur
                || (self.ocr_result_open && self.cfg.recognize_close_on_blur));
        // With a modifier held the person is likely asking the compositor to
        // move or resize the window (niri: Mod + right-drag).  The overlay must
        // not be in the way of that grab, so it is removed for the whole time a
        // modifier is down and rebuilt afterwards.
        let modifier_held = ctx.input(|i| {
            i.modifiers.any() || i.key_down(egui::Key::SuperLeft) || i.key_down(egui::Key::SuperRight)
        });
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
        let armed = self.visible
            && !embedded
            && self.shot.path.is_none()
            && close_on_blur
            && focused
            && !modifier_held
            && self.shown_at.elapsed() > Duration::from_millis(600);
        if !armed {
            self.hide_click_guard();
            return;
        }
        let Some(r) = ctx.input(|i| i.viewport().outer_rect) else {
            return;
        };
        // egui only knows the window's size under xwayland-satellite: the
        // position comes back as (0,0).  niri knows the real floating position,
        // so the hole is fetched from `niri msg` and refreshed while dragging.
        let local = (
            f64::from(r.width()),
            f64::from(r.height()),
        );
        let size_changed = self
            .click_guard_local
            .map(|(w, h)| (w - local.0).abs() > 0.5 || (h - local.1).abs() > 0.5)
            .unwrap_or(true);
        if !size_changed
            && self.click_guard_rect.is_some()
            && self.click_guard_query_at.elapsed() < Duration::from_millis(400)
        {
            return;
        }
        self.click_guard_query_at = Instant::now();
        self.click_guard_local = Some(local);
        // No guessed rectangle: if niri cannot name the window, leave the guard
        // off and let ordinary focus blur handle the closing.  An overlay with a
        // hole in the wrong place would close the window on every click inside.
        let Some(rect) = niri_window_rect(local.0, local.1) else {
            self.hide_click_guard();
            return;
        };
        if std::env::var_os("POT_DEBUG").is_some() && self.click_guard_rect != Some(rect) {
            eprintln!("guard rect {:?}", rect);
        }
        let changed = match self.click_guard_rect {
            None => true,
            Some(old) => {
                (old.x - rect.x).abs() > 0.5
                    || (old.y - rect.y).abs() > 0.5
                    || (old.w - rect.w).abs() > 0.5
                    || (old.h - rect.h).abs() > 0.5
            }
        };
        if changed {
            if let Some(guard) = &self.click_guard {
                guard.show(rect);
                self.click_guard_rect = Some(rect);
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn sync_click_guard(&mut self, _ctx: &egui::Context, _embedded: bool) {}

    fn hide_click_guard(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.click_guard_local = None;
            self.click_guard_query_at = Instant::now() - Duration::from_secs(10);
            if self.click_guard_rect.take().is_some() {
                if std::env::var_os("POT_DEBUG").is_some() {
                    eprintln!("guard hide");
                }
                if let Some(guard) = &self.click_guard {
                    guard.hide();
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Screenshot
    // -----------------------------------------------------------------------

    fn update_screenshot(&mut self, ctx: &egui::Context) {
        if self.shot.path.is_none() {
            return;
        }
        ctx.request_repaint();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        if self.shot.saved.load(Ordering::SeqCst) {
            self.shot.close_after += 1;
            if self.shot.close_after > 2 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let busy = self
            .results
            .iter()
            .any(|c| matches!(c.status, Status::Loading));
        let needed = std::env::var("POT_SHOT_FRAMES")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(120);
        // A software renderer (used when the GPU is busy) can be very slow; after
        // a few seconds and eight drawn frames the picture is complete enough.
        let enough = self.shot.frames >= needed
            || (self.shot.frames >= 8
                && self.shot.started_at.elapsed() > Duration::from_secs(4));
        if !self.shot.requested && enough && (!busy || self.shot.frames >= 300) {
            self.shot.requested = true;
            let path = self.shot.path.clone().unwrap();
            let saved = self.shot.saved.clone();
            ctx.request_screenshot(move |image| {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let w = image.size[0] as u32;
                let h = image.size[1] as u32;
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for p in &image.pixels {
                    rgba.extend_from_slice(&[p.r(), p.g(), p.b(), p.a()]);
                }
                match image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8) {
                    Ok(()) => {
                        saved.store(true, Ordering::SeqCst);
                    }
                    Err(e) => {
                        eprintln!("Could not save screenshot to {}: {e}", path.display());
                        saved.store(true, Ordering::SeqCst);
                    }
                }
            });
        }
    }

    // -----------------------------------------------------------------------
    // Update
    // -----------------------------------------------------------------------

    fn handle_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Engine {
                    request,
                    engine,
                    outcome,
                } => self.apply_engine_result(ctx, request, &engine, outcome),
                Msg::Ocr {
                    recognize_only,
                    outcome,
                } => {
                    if std::env::var_os("POT_DEBUG").is_some() {
                        eprintln!("ocr outcome: {outcome:?}");
                    }
                    self.ocr_busy = false;
                    set_ocr_busy_marker(false);
                    match outcome {
                        Ok(text) => {
                            let text = if self.cfg.recognize_delete_newline {
                                lang::delete_newlines(&text)
                            } else {
                                text.trim().to_string()
                            };
                            if text.is_empty() {
                                self.show_translate(ctx);
                                self.show_toast("No text was recognized");
                            } else {
                                self.source = text;
                                self.detected.clear();
                                self.focus_source = true;
                                if self.cfg.recognize_auto_copy {
                                    let copy = self.source.clone();
                                    self.copy_to_clipboard(ctx, &copy);
                                }
                                if !recognize_only {
                                    self.trigger_translate();
                                }
                                self.ocr_result_open = true;
                                if self.cfg.recognize_hide_window && self.cfg.recognize_auto_copy {
                                    self.hide_translate(ctx);
                                } else {
                                    self.show_translate(ctx);
                                    self.focus_window(ctx);
                                }
                                if self.cfg.recognize_auto_copy {
                                    self.show_toast(
                                        self.tr("Recognized text copied", "识别结果已复制")
                                            .as_str(),
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            self.show_translate(ctx);
                            self.show_toast(&e);
                        }
                    }
                }
                Msg::Toast(text) => self.show_toast(&text),
                Msg::ClickOutside => {
                    if std::env::var_os("POT_DEBUG").is_some() {
                        eprintln!("outside click (visible={})", self.visible);
                    }
                    if self.visible && self.shot.path.is_none() {
                        let close_on_blur = !self.cfg.translate_always_on_top
                            && (self.cfg.translate_close_on_blur
                                || (self.ocr_result_open && self.cfg.recognize_close_on_blur));
                        if close_on_blur {
                            self.hide_translate(ctx);
                        }
                    }
                }
                Msg::Server(event) => match event {
                    ServerEvent::Translate(text) => {
                        if !text.trim().is_empty() {
                            self.source = text;
                            self.trigger_translate();
                            self.focus_window(ctx);
                        }
                    }
                    ServerEvent::OpenConfig => self.open_settings(ctx),
                    ServerEvent::SelectionTranslate => {
                        // Unlike the original on Linux, an empty primary selection
                        // gets one simulated Ctrl+C before giving up; a stale
                        // clipboard value is never used as if it were the selection.
                        let mut text = self.read_selection(true);
                        if text.trim().is_empty() {
                            let hint = self
                                .selection_report
                                .as_ref()
                                .map(|r| r.failure_hint())
                                .unwrap_or_else(|| "没有读到选中内容。".to_string());
                            self.show_toast(&hint);
                        }
                        // `pot::window::selection_translate` (`0x62da00`) runs
                        // `str::trim_matches` over the selected text before it
                        // replaces the window text and emits `new_text`.
                        text = text.trim().to_string();
                        if self.cfg.translate_delete_newline {
                            text = lang::delete_newlines(&text);
                        }
                        if self.cfg.incremental_translate
                            && !self.source.trim().is_empty()
                            && !text.trim().is_empty()
                            && self.source.trim() != text.trim()
                        {
                            // Incremental translation: keep the previous text and append.
                            self.source = format!("{}\n{}", self.source.trim_end(), text.trim_start());
                        } else {
                            self.source = text;
                        }
                        self.trigger_translate();
                        if self.cfg.translate_hide_window
                            && self.cfg.translate_auto_copy != "disable"
                        {
                            // Hidden mode: the first engine's result is copied instead.
                            self.hide_translate(ctx);
                        } else {
                            self.focus_window(ctx);
                        }
                    }
                    ServerEvent::InputTranslate => {
                        self.source.clear();
                        self.detected.clear();
                        self.results.clear();
                        self.focus_source = true;
                        self.focus_window(ctx);
                    }
                    ServerEvent::OcrRecognize { screenshot } => {
                        if screenshot {
                            self.run_ocr(ctx, true);
                        } else {
                            self.run_ocr_external(true);
                        }
                    }
                    ServerEvent::OcrTranslate { screenshot } => {
                        if screenshot {
                            self.run_ocr(ctx, false);
                        } else {
                            self.run_ocr_external(false);
                        }
                    }
                    ServerEvent::ShowWindow => self.show_translate(ctx),
                    ServerEvent::ToggleWindow => self.toggle_translate(ctx),
                    ServerEvent::TrayClick => match self.cfg.tray_click_event.as_str() {
                        "translate" => self.toggle_translate(ctx),
                        "ocr_recognize" => self.run_ocr(ctx, true),
                        "ocr_translate" => self.run_ocr(ctx, false),
                        "disable" => {}
                        _ => self.open_settings(ctx),
                    },
                    ServerEvent::ToggleClipboard => {
                        self.cfg.clipboard_monitor = !self.cfg.clipboard_monitor;
                        self.last_clipboard_poll = Instant::now() - Duration::from_secs(5);
                        self.cfg.save();
                    }
                    ServerEvent::SetAutoCopy(mode) => {
                        self.cfg.translate_auto_copy = mode;
                        self.cfg.save();
                    }
                    ServerEvent::ViewLog => {
                        open_path(&crate::config::log_path().display().to_string());
                    }
                    ServerEvent::Restart => self.restart(ctx),
                    ServerEvent::Quit => self.quit(ctx),
                },
            }
        }
    }

    fn poll_clipboard(&mut self, ctx: &egui::Context) {
        if !self.cfg.clipboard_monitor {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(400));
        if self.last_clipboard_poll.elapsed() < Duration::from_millis(600) {
            return;
        }
        self.last_clipboard_poll = Instant::now();
        let text = self.read_clipboard();
        if !text.trim().is_empty() && text != self.last_clipboard {
            self.last_clipboard = text.clone();
            self.source = text;
            self.detected.clear();
            self.trigger_translate();
        }
    }

    fn dynamic_tick(&mut self, ctx: &egui::Context) {
        if !self.cfg.dynamic_translate {
            return;
        }
        if self.source.trim().is_empty() || self.source.trim() == self.committed {
            return;
        }
        if let Some(t) = self.last_edit {
            let elapsed = t.elapsed();
            if elapsed >= Duration::from_millis(1000) {
                self.trigger_translate();
            } else {
                ctx.request_repaint_after(Duration::from_millis(1000) - elapsed);
            }
        }
    }

    fn apply_settings(&mut self, ctx: &egui::Context) {
        // theme
        let dark = match self.cfg.app_theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => ctx
                .system_theme()
                .map(|t| t == egui::Theme::Dark)
                .unwrap_or(self.dark),
        };
        if dark != self.dark {
            self.dark = dark;
            self.theme = if dark { Theme::dark() } else { Theme::light() };
            install_fonts(
                ctx,
                dark,
                self.cfg.app_font_size,
                &self.cfg.app_font,
                &self.cfg.app_fallback_font,
                &self.cfg.app_font_weight,
            );
        }
        if (self.cfg.app_font_size - self.applied_font_size).abs() > f32::EPSILON
            || self.cfg.app_font != self.applied_font
            || self.cfg.app_fallback_font != self.applied_fallback_font
            || self.cfg.app_font_weight != self.applied_font_weight
        {
            self.applied_font_size = self.cfg.app_font_size;
            self.applied_font = self.cfg.app_font.clone();
            self.applied_fallback_font = self.cfg.app_fallback_font.clone();
            self.applied_font_weight = self.cfg.app_font_weight.clone();
            install_fonts(
                ctx,
                self.dark,
                self.cfg.app_font_size,
                &self.cfg.app_font,
                &self.cfg.app_fallback_font,
                &self.cfg.app_font_weight,
            );
        }
        if (self.cfg.app_ui_scale - self.applied_ui_scale).abs() > 0.01 {
            // The person asked that UI scale zoom the interface inside the
            // window they already have, instead of resizing the OS window.
            let new = (self.cfg.app_ui_scale / 100.0).clamp(0.8, 1.5);
            self.applied_ui_scale = self.cfg.app_ui_scale;
            ctx.set_zoom_factor(new);
        }
    }

    // -----------------------------------------------------------------------
    // Widgets
    // -----------------------------------------------------------------------

    fn icon_button(
        &self,
        ui: &mut Ui,
        icon: Icon,
        size: f32,
        tint: Color32,
        tip: &str,
    ) -> Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(
                rect.shrink(1.0),
                CornerRadius::same(6),
                self.theme.c3.gamma_multiply(0.75),
            );
        }
        let color = if resp.hovered() { self.theme.fg } else { tint };
        paint_icon(ui.painter(), rect.shrink(size * 0.16), icon, color);
        resp.on_hover_text(tip)
    }

    fn primary_button(&self, ui: &mut Ui, label: &str, width: f32) -> Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
        let fill = if resp.hovered() {
            self.theme.primary.gamma_multiply(1.05)
        } else {
            self.theme.primary
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        // small translate glyph: "A" over "文"
        let irect = Rect::from_min_size(rect.min + Vec2::new(9.0, 5.0), Vec2::splat(18.0));
        ui.painter().text(
            irect.center() - Vec2::new(2.0, 4.0),
            Align2::CENTER_CENTER,
            "A",
            FontId::proportional(9.0),
            self.theme.primary_fg,
        );
        ui.painter().text(
            irect.center() + Vec2::new(3.0, 5.0),
            Align2::CENTER_CENTER,
            "文",
            FontId::proportional(9.0),
            self.theme.primary_fg,
        );
        ui.painter().text(
            rect.left_center() + Vec2::new(32.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            self.theme.primary_fg,
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn chip(&self, ui: &mut Ui, text: &str) {
        let font = FontId::proportional(11.0);
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_string(), font, self.theme.fg);
        let size = Vec2::new(galley.size().x + 18.0, 20.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), self.theme.c3);
        ui.painter().circle_filled(
            rect.left_center() + Vec2::new(8.0, 0.0),
            3.0,
            self.theme.primary,
        );
        ui.painter().galley(
            rect.left_center() + Vec2::new(14.0, -galley.size().y / 2.0),
            galley,
            self.theme.fg,
        );
    }

    fn top_bar(&mut self, ui: &mut Ui, settings: bool) {
        let t = self.theme;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 35.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if settings {
                    if self
                        .icon_button(ui, Icon::ArrowLeft, 30.0, t.dim, &self.tr("Back", "返回"))
                        .clicked()
                    {
                        self.close_settings(ui.ctx());
                    }
                    ui.add_space(2.0);
                    ui.label(RichText::new(self.tr("Settings", "设置")).size(15.0).color(t.fg));
                } else {
                    let pin_on = self.cfg.translate_always_on_top;
                    let pin = self.icon_button(
                        ui,
                        Icon::Pin,
                        30.0,
                        if pin_on { t.primary } else { t.dim },
                        &self.tr("Always on top", "窗口置顶"),
                    );
                    // rotate the pin glyph 45° by drawing it ourselves; simple visual toggle
                    if pin.clicked() {
                        self.cfg.translate_always_on_top = !pin_on;
                        self.cfg.save();
                        if self.cfg.translate_always_on_top {
                            // A pinned window must not be hidden by an outside click;
                            // drop the click guard and any blur timer right away.
                            self.hide_click_guard();
                            self.blur_since = None;
                        }
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                                if self.cfg.translate_always_on_top {
                                    egui::WindowLevel::AlwaysOnTop
                                } else {
                                    egui::WindowLevel::Normal
                                },
                            ));
                    }
                }

                let right_width = if settings { 36.0 } else { 150.0 };
                let used = ui.available_width() - right_width;
                // draggable title area
                let (drag_rect, drag) =
                    ui.allocate_exact_size(Vec2::new(used.max(0.0), 30.0), Sense::click_and_drag());
                if drag.drag_started() || drag.clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                let _ = drag_rect;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self
                        .icon_button(ui, Icon::Close, 28.0, t.dim, &self.tr("Close to tray", "关闭到托盘"))
                        .clicked()
                    {
                        if settings {
                            self.close_settings(ui.ctx());
                        } else if self.can_hide {
                            self.hide_translate(ui.ctx());
                        } else {
                            self.quit(ui.ctx());
                        }
                    }
                    if !settings {
                        if self
                            .icon_button(ui, Icon::Gear, 28.0, t.dim, &self.tr("Settings", "设置"))
                            .clicked()
                        {
                            self.open_settings(ui.ctx());
                        }
                        let camera = self.icon_button(
                            ui,
                            Icon::Camera,
                            28.0,
                            if self.ocr_busy { t.primary } else { t.dim },
                            &self.tr("Screenshot translate", "截图翻译"),
                        );
                        if camera.clicked() {
                            self.run_ocr(ui.ctx(), false);
                        }
                        let listening = self.cfg.clipboard_monitor;
                        if self
                            .icon_button(
                                ui,
                                Icon::Clipboard,
                                28.0,
                                if listening { t.primary } else { t.dim },
                                &self.tr("Clipboard monitor", "剪贴板监听"),
                            )
                            .clicked()
                        {
                            self.cfg.clipboard_monitor = !listening;
                            self.cfg.save();
                            let msg = if self.cfg.clipboard_monitor {
                                self.tr("Clipboard monitor on", "已开启剪贴板监听")
                            } else {
                                self.tr("Clipboard monitor off", "已关闭剪贴板监听")
                            };
                            self.show_toast(&msg);
                        }
                    }
                });
            },
        );
    }

    fn language_combo(&mut self, ui: &mut Ui, id: &str, width: f32, source: bool) {
        let current = if source {
            self.source_lang.clone()
        } else {
            self.target_lang.clone()
        };
        let ui_zh = self.cfg.app_language == "zh_cn";
        let mut new_value = current.clone();
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .selected_text(RichText::new(lang::lang_name(&current, ui_zh)).size(14.0))
            .show_ui(ui, |ui| {
                if source {
                    ui.selectable_value(
                        &mut new_value,
                        "auto".to_string(),
                        lang::lang_name("auto", ui_zh),
                    );
                }
                for l in LANGUAGES {
                    ui.selectable_value(
                        &mut new_value,
                        l.code.to_string(),
                        lang::lang_name(l.code, ui_zh),
                    );
                }
            });
        if new_value != current {
            if source {
                self.source_lang = new_value;
                if self.cfg.translate_remember_language {
                    self.cfg.translate_source_language = self.source_lang.clone();
                    self.cfg.save();
                }
            } else {
                self.target_lang = new_value;
                if self.cfg.translate_remember_language {
                    self.cfg.translate_target_language = self.target_lang.clone();
                    self.cfg.save();
                }
            }
            if !self.committed.is_empty() {
                self.trigger_translate();
            }
        }
    }

    fn language_row(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let width = ui.available_width();
        Frame::new()
            .fill(t.c2)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(6, 0))
            .show(ui, |ui| {
                ui.set_width(width - 12.0);
                ui.set_height(35.0);
                ui.horizontal_centered(|ui| {
                    let combo_w = ((ui.available_width() - 40.0) / 2.0).max(90.0);
                    self.language_combo(ui, "source_language", combo_w, true);
                    if self
                        .icon_button(ui, Icon::Swap, 28.0, t.dim, &self.tr("Swap languages", "交换语言"))
                        .clicked()
                    {
                        if self.source_lang != "auto" {
                            std::mem::swap(&mut self.source_lang, &mut self.target_lang);
                        } else {
                            let detected = if self.detected.is_empty() {
                                lang::detect(&self.source)
                            } else {
                                self.detected.clone()
                            };
                            if !detected.is_empty() {
                                self.target_lang = detected;
                            }
                        }
                        if !self.committed.is_empty() {
                            self.trigger_translate();
                        }
                    }
                    self.language_combo(ui, "target_language", combo_w, false);
                });
            });
    }

    fn result_card(&mut self, ui: &mut Ui, index: usize) {
        let t = self.theme;
        let card = self.results[index].clone_info();
        let (key, status) = card;
        let (service_name, service_color, service_badge) = engine::service_style(&key);
        let collapsed = self.collapsed.contains(&key);
        let width = ui.available_width();

        Frame::new()
            .fill(t.c1)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_width(width);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
                let radius = CornerRadius {
                    nw: 10,
                    ne: 10,
                    sw: if collapsed { 10 } else { 0 },
                    se: if collapsed { 10 } else { 0 },
                };
                let header_fill = if resp.hovered() { t.c3 } else { t.c2 };
                ui.painter().rect_filled(rect, radius, header_fill);
                let badge = Rect::from_center_size(
                    rect.left_center() + Vec2::new(18.0, 0.0),
                    Vec2::splat(18.0),
                );
                ui.painter().rect_filled(
                    badge,
                    CornerRadius::same(5),
                    Color32::from_rgb(
                        ((service_color >> 16) & 0xff) as u8,
                        ((service_color >> 8) & 0xff) as u8,
                        (service_color & 0xff) as u8,
                    ),
                );
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    service_badge,
                    FontId::proportional(11.0),
                    Color32::WHITE,
                );
                ui.painter().text(
                    rect.left_center() + Vec2::new(34.0, 0.0),
                    Align2::LEFT_CENTER,
                    &service_name,
                    FontId::proportional(14.0),
                    t.fg,
                );
                paint_icon(
                    ui.painter(),
                    Rect::from_center_size(
                        rect.right_center() - Vec2::new(16.0, 0.0),
                        Vec2::splat(14.0),
                    ),
                    if collapsed {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronUp
                    },
                    t.dim,
                );
                if resp.clicked() {
                    if collapsed {
                        self.collapsed.remove(&key);
                    } else {
                        self.collapsed.insert(key.clone());
                    }
                }

                if !collapsed {
                    Frame::new()
                        .inner_margin(Margin {
                            left: 12,
                            right: 12,
                            top: 8,
                            bottom: 8,
                        })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            match &status {
                                Status::Loading => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Spinner::new().size(14.0));
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(self.tr("Translating…", "翻译中…"))
                                                .size(13.0)
                                                .color(t.dim),
                                        );
                                    });
                                }
                                Status::Done(text) => {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(text.as_str())
                                                .size(self.cfg.app_font_size)
                                                .color(t.fg),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                }
                                Status::Failed(err) => {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clip(err, 320))
                                                .size(13.0)
                                                .color(t.danger),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                }
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if self
                                    .icon_button(
                                        ui,
                                        Icon::Speaker,
                                        24.0,
                                        t.dim,
                                        &self.tr("Speak", "朗读"),
                                    )
                                    .clicked()
                                {
                                    if let Status::Done(text) = &status {
                                        let text = text.clone();
                                        let target = self.target_lang.clone();
                                        self.speak(&text, &target);
                                    }
                                }
                                if self
                                    .icon_button(
                                        ui,
                                        Icon::Copy,
                                        24.0,
                                        t.dim,
                                        &self.tr("Copy", "复制"),
                                    )
                                    .clicked()
                                {
                                    if let Status::Done(text) = &status {
                                        let text = text.clone();
                                        self.copy_to_clipboard(ui.ctx(), &text);
                                    }
                                }
                                if self
                                    .icon_button(
                                        ui,
                                        Icon::Bookmark,
                                        24.0,
                                        t.dim,
                                        &self.tr("Save to history", "保存到历史"),
                                    )
                                    .clicked()
                                {
                                    if let Status::Done(text) = &status {
                                        self.history.insert(
                                            0,
                                            HistoryEntry {
                                                text: self.committed.clone(),
                                                source: self.detected.clone(),
                                                target: self.target_lang.clone(),
                                                service: key.clone(),
                                                result: text.clone(),
                                                timestamp: crate::config::now_ms(),
                                            },
                                        );
                                        self.history.truncate(500);
                                        crate::config::save_history(&self.history);
                                        self.show_toast(self.tr("Saved", "已保存").as_str());
                                    }
                                }
                            });
                        });
                }
            });
        ui.add_space(8.0);
    }

    fn translate_view(&mut self, ui: &mut Ui) {
        let t = self.theme;
        self.top_bar(ui, false);
        Frame::new()
            .inner_margin(Margin {
                left: 8,
                right: 8,
                top: 2,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // The source card and the result list share the body height: a
                // divider between them sets `translate_source_ratio`, so long
                // source text scrolls inside its own card instead of pushing the
                // translations out of the window.
                let mut reserved = 0.0;
                if !self.cfg.hide_source {
                    reserved += SPLITTER_H + 2.0;
                }
                if !self.cfg.hide_language {
                    reserved += 43.0;
                }
                let body = (ui.available_height() - reserved).max(0.0);
                if self.cfg.hide_source {
                    ui.add_space(2.0);
                } else {
                    let (lo, hi) = source_ratio_bounds(body);
                    let ratio = self.cfg.translate_source_ratio.clamp(lo, hi);
                    self.source_card(ui, body * ratio);
                    ui.add_space(2.0);
                    self.source_splitter(ui, body);
                }
                if !self.cfg.hide_language {
                    self.language_row(ui);
                    ui.add_space(8.0);
                }
                egui::ScrollArea::vertical()
                    .id_salt("results")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.results.is_empty() {
                            ui.add_space(10.0);
                            let hint = if self.source.is_empty() {
                                self.tr(
                                    "Type or paste text, then press Enter to translate.",
                                    "输入或粘贴文字，按回车翻译。",
                                )
                            } else {
                                self.tr("Press Enter to translate.", "按回车开始翻译。")
                            };
                            ui.label(RichText::new(hint).size(13.0).color(t.dim));
                        }
                        let mut index = 0;
                        while index < self.results.len() {
                            self.result_card(ui, index);
                            index += 1;
                        }
                    });
            });
    }

    /// Divider between the source card and the result list. Dragging it moves
    /// the split; the ratio is stored so the next translation window opens with
    /// the same proportion.
    fn source_splitter(&mut self, ui: &mut Ui, body: f32) {
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, SPLITTER_H), Sense::drag());
        let active = resp.hovered() || resp.dragged();
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            let handle =
                Rect::from_center_size(rect.center(), Vec2::new(40.0, 3.0));
            ui.painter().rect_filled(
                handle,
                CornerRadius::same(2),
                self.theme.dim.gamma_multiply(0.75),
            );
        }
        if resp.dragged() && body > 1.0 {
            let (lo, hi) = source_ratio_bounds(body);
            let next = (self.cfg.translate_source_ratio + resp.drag_delta().y / body).clamp(lo, hi);
            if (next - self.cfg.translate_source_ratio).abs() > f32::EPSILON {
                self.cfg.translate_source_ratio = next;
                ui.ctx().request_repaint();
            }
        }
        if resp.drag_stopped() {
            self.cfg.save();
        }
    }

    fn source_card(&mut self, ui: &mut Ui, height: f32) {
        let t = self.theme;
        let ui_zh = self.cfg.app_language == "zh_cn";
        let width = ui.available_width();
        let font_size = self.cfg.app_font_size;
        let height = height.max(MIN_SOURCE_H);

        ui.allocate_ui_with_layout(
            Vec2::new(width, height),
            Layout::top_down(Align::Min),
            |ui| {
                Frame::new()
                    .fill(t.c1)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 10,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 24.0);
                        // The text area receives whatever the card has left after
                        // the action row. A scroll area caps its height, so long
                        // source text never pushes the translations out.
                        let text_height = (height - 56.0).max(28.0);
                        let hint = RichText::new(self.tr("Type text…", "输入文本…")).size(font_size);
                        let enter = self.source_focused
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
                        let focus_source = std::mem::take(&mut self.focus_source);
                        let mut changed = false;
                        let mut focused = self.source_focused;
                        let mut submit = false;
                        {
                            let edit = egui::TextEdit::multiline(&mut self.source)
                                .frame(Frame::new())
                                .desired_width(f32::INFINITY)
                                .desired_rows(1)
                                .hint_text(hint)
                                .font(FontId::proportional(font_size))
                                .margin(Margin::ZERO);
                            egui::ScrollArea::vertical()
                                .id_salt("source_text")
                                .max_height(text_height)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let out = edit.show(ui);
                                    let resp = &out.response;
                                    focused = resp.has_focus();
                                    changed = resp.changed();
                                    if focus_source {
                                        resp.request_focus();
                                    }
                                    if (resp.changed() || resp.gained_focus())
                                        && let Some(range) = out.cursor_range
                                    {
                                        let caret = out
                                            .galley
                                            .pos_from_cursor(range.primary)
                                            .translate(out.galley_pos.to_vec2());
                                        ui.scroll_to_rect(
                                            caret.expand(6.0),
                                            Some(egui::Align::Center),
                                        );
                                    }
                                });
                        }
                        self.source_focused = focused;
                        if changed {
                            self.last_edit = Some(Instant::now());
                            self.detected.clear();
                        }
                        if enter {
                            submit = true;
                        }

                        ui.horizontal(|ui| {
                            let speaker = self.icon_button(
                                ui,
                                Icon::Speaker,
                                26.0,
                                t.dim,
                                &self.tr("Speak", "朗读"),
                            );
                            if speaker.clicked() {
                                let lang = if self.source_lang == "auto" {
                                    if self.detected.is_empty() {
                                        lang::detect(&self.source)
                                    } else {
                                        self.detected.clone()
                                    }
                                } else {
                                    self.source_lang.clone()
                                };
                                self.speak(&self.source.clone(), &lang);
                            }
                            if self
                                .icon_button(ui, Icon::Copy, 26.0, t.dim, &self.tr("Copy", "复制"))
                                .clicked()
                            {
                                let text = self.source.clone();
                                self.copy_to_clipboard(ui.ctx(), &text);
                            }
                            if self
                                .icon_button(
                                    ui,
                                    Icon::Newline,
                                    26.0,
                                    t.dim,
                                    &self.tr("Delete newlines", "删除换行"),
                                )
                                .clicked()
                            {
                                self.source = lang::delete_newlines(&self.source);
                                self.trigger_translate();
                            }
                            if self
                                .icon_button(
                                    ui,
                                    Icon::Clear,
                                    26.0,
                                    t.dim,
                                    &self.tr("Clear", "清空"),
                                )
                                .clicked()
                            {
                                self.source.clear();
                                self.committed.clear();
                                self.detected.clear();
                                self.results.clear();
                            }
                            if !self.detected.is_empty() {
                                ui.add_space(4.0);
                                self.chip(ui, &lang::lang_name(&self.detected, ui_zh));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self
                                    .primary_button(
                                        ui,
                                        &self.tr("Translate", "翻译"),
                                        104.0,
                                    )
                                    .clicked()
                                {
                                    self.trigger_translate();
                                }
                            });
                        });
                        if submit {
                            self.trigger_translate();
                        }
                    });
            },
        );
    }

    // -----------------------------------------------------------------------
    // Settings
    // -----------------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let tabs = [
            (Tab::General, "General", "通用"),
            (Tab::Translate, "Translate", "翻译"),
            (Tab::Recognize, "Recognize", "识别"),
            (Tab::Hotkey, "Hotkey", "快捷键"),
            (Tab::Services, "Service", "服务"),
            (Tab::History, "History", "历史"),
            (Tab::Backup, "Backup", "备份"),
            (Tab::About, "About", "关于"),
        ];
        Frame::new()
            .fill(t.c1)
            .inner_margin(Margin::symmetric(8, 10))
            .show(ui, |ui| {
                ui.set_width(132.0);
                ui.set_min_height(ui.available_height());
                ui.vertical(|ui| {
                    for (tab, en, zh) in tabs {
                        let selected = self.tab == tab;
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 32.0),
                            Sense::click(),
                        );
                        if selected || resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(8),
                                if selected {
                                    t.c2
                                } else {
                                    t.c3.gamma_multiply(0.6)
                                },
                            );
                        }
                        ui.painter().text(
                            rect.left_center() + Vec2::new(10.0, 0.0),
                            Align2::LEFT_CENTER,
                            if self.cfg.app_language == "zh_cn" {
                                zh
                            } else {
                                en
                            },
                            FontId::proportional(14.0),
                            if selected { t.fg } else { t.dim },
                        );
                        if resp.clicked() {
                            self.tab = tab;
                        }
                        ui.add_space(2.0);
                    }
                });
            });
    }

    fn settings_header(&self, ui: &mut Ui, title_en: &str, title_zh: &str) {
        ui.label(
            RichText::new(self.tr(title_en, title_zh))
                .size(19.0)
                .strong()
                .color(self.theme.fg),
        );
        ui.add_space(2.0);
    }

    fn section(&self, ui: &mut Ui, title_en: &str, title_zh: &str) -> Frame {
        let _ = ui.label(
            RichText::new(self.tr(title_en, title_zh))
                .size(12.0)
                .color(self.theme.dim),
        );
        Frame::new()
            .fill(self.theme.c1)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 10))
    }

    fn combo_row(
        &self,
        ui: &mut Ui,
        label: &str,
        id: &str,
        value: &mut String,
        options: &[(String, String)],
    ) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(14.0).color(self.theme.fg));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let current = value.clone();
                let mut new_value = current.clone();
                egui::ComboBox::from_id_salt(id)
                    .width(170.0)
                    .selected_text(
                        options
                            .iter()
                            .find(|(k, _)| *k == current)
                            .map(|(_, v)| v.clone())
                            .unwrap_or_else(|| current.clone()),
                    )
                    .show_ui(ui, |ui| {
                        for (key, name) in options {
                            ui.selectable_value(&mut new_value, key.clone(), name);
                        }
                    });
                if new_value != current {
                    *value = new_value;
                    changed = true;
                }
            });
        });
        changed
    }

    fn language_options(&self) -> Vec<(String, String)> {
        let ui_zh = self.cfg.app_language == "zh_cn";
        LANGUAGES
            .iter()
            .map(|l| (l.code.to_string(), lang::lang_name(l.code, ui_zh)))
            .collect()
    }

    fn settings_general(&mut self, ui: &mut Ui) {
        self.settings_header(ui, "General Settings", "通用设置");
        self.section(ui, "Startup", "启动").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut auto = autostart_enabled();
            if toggle_row(
                ui,
                &self.tr("Start at login", "开机自启"),
                &mut auto,
                self.theme.fg,
            ) {
                match set_autostart(auto) {
                    Ok(()) => {
                        let message = if auto {
                            self.tr("Auto start enabled", "已开启开机自启")
                        } else {
                            self.tr("Auto start disabled", "已关闭开机自启")
                        };
                        self.show_toast(&message);
                    }
                    Err(e) => self.show_toast(&e),
                }
            }
            let mut check = self.cfg.check_update;
            if toggle_row(
                ui,
                &self.tr("Check for updates", "检查更新"),
                &mut check,
                self.theme.fg,
            ) {
                self.cfg.check_update = check;
                self.cfg.save();
            }
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(self.tr("Check now", "立即检查"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    self.show_toast(
                        self.tr(
                            "This is a local rebuild; it has no update server.",
                            "这是本地重写版本，没有更新服务器。",
                        )
                        .as_str(),
                    );
                }
                ui.label(
                    RichText::new(format!("{} {}", crate::config::APP_NAME, APP_VERSION))
                        .size(11.0)
                        .color(self.theme.dim),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.tr("Listening Port", "监听端口")).size(14.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut port = self.cfg.server_port.to_string();
                    if ui
                        .add(egui::TextEdit::singleline(&mut port).desired_width(80.0))
                        .changed()
                    {
                        if let Ok(p) = port.parse() {
                            self.cfg.server_port = p;
                            self.cfg.save();
                        }
                    }
                });
            });
            ui.label(
                RichText::new(&self.server_status)
                    .size(12.0)
                    .color(if self.server_status.starts_with("Listening") {
                        self.theme.dim
                    } else {
                        self.theme.danger
                    }),
            );
        });
        ui.add_space(10.0);
        self.section(ui, "Appearance", "外观").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut display = self.cfg.app_language.clone();
            if self.combo_row(
                ui,
                &self.tr("Display Language", "显示语言"),
                "ui_lang",
                &mut display,
                &[
                    ("en".into(), "English".into()),
                    ("zh_cn".into(), "简体中文".into()),
                ],
            ) {
                self.cfg.app_language = display;
                self.cfg.save();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.tr("Theme", "主题")).size(14.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (value, en, zh) in [
                        ("system", "System", "跟随系统"),
                        ("dark", "Dark", "深色"),
                        ("light", "Light", "浅色"),
                    ] {
                        let selected = self.cfg.app_theme == value;
                        let button =
                            egui::Button::new(RichText::new(self.tr(en, zh)).size(13.0).color(
                                if selected {
                                    self.theme.primary_fg
                                } else {
                                    self.theme.fg
                                },
                            ))
                            .fill(if selected {
                                self.theme.primary
                            } else {
                                self.theme.c3
                            })
                            .corner_radius(6);
                        if ui.add(button).clicked() {
                            self.cfg.app_theme = value.into();
                            self.cfg.save();
                        }
                    }
                });
            });
            ui.add_space(4.0);
            let mut fonts = vec![("default".to_string(), self.tr("Default", "默认").to_string())];
            fonts.extend(
                font_families()
                    .iter()
                    .map(|name| (name.clone(), name.clone())),
            );
            let mut font = self.cfg.app_font.clone();
            if self.combo_row(
                ui,
                &self.tr("App Font", "应用字体"),
                "app_font",
                &mut font,
                &fonts,
            ) {
                self.cfg.app_font = font;
                self.cfg.save();
            }
            let mut fallback = self.cfg.app_fallback_font.clone();
            if self.combo_row(
                ui,
                &self.tr("Fallback Font", "后备字体"),
                "app_fallback_font",
                &mut fallback,
                &fonts,
            ) {
                self.cfg.app_fallback_font = fallback;
                self.cfg.save();
            }
            ui.add_space(4.0);
            let mut size = format!("{}", self.cfg.app_font_size as i32);
            let options: Vec<(String, String)> = [10, 12, 14, 16, 18, 20, 24]
                .iter()
                .map(|n| (n.to_string(), format!("{n} px")))
                .collect();
            if self.combo_row(
                ui,
                &self.tr("Font Size", "字体大小"),
                "font_size",
                &mut size,
                &options,
            ) {
                self.cfg.app_font_size = size.parse().unwrap_or(16.0);
                self.cfg.save();
            }
            let mut tray = self.cfg.tray_click_event.clone();
            if self.combo_row(
                ui,
                &self.tr("Tray click action", "托盘单击动作"),
                "tray_click",
                &mut tray,
                &[
                    ("config".into(), self.tr("Open settings", "打开设置")),
                    ("translate".into(), self.tr("Show / hide window", "显示 / 隐藏窗口")),
                    ("ocr_recognize".into(), self.tr("Text recognition", "文字识别")),
                    ("ocr_translate".into(), self.tr("Screenshot translation", "截图翻译")),
                    ("disable".into(), self.tr("Do nothing", "无动作")),
                ],
            ) {
                self.cfg.tray_click_event = tray;
                self.cfg.save();
            }
            let mut transparent = self.cfg.transparent;
            if toggle_row(
                ui,
                &self.tr("Transparent Effect", "透明效果"),
                &mut transparent,
                self.theme.fg,
            ) {
                self.cfg.transparent = transparent;
                self.cfg.save();
            }
            let mut dev = self.cfg.dev_mode;
            if toggle_row(
                ui,
                &self.tr("Developer Mode", "开发模式"),
                &mut dev,
                self.theme.fg,
            ) {
                self.cfg.dev_mode = dev;
                self.cfg.save();
            }
        });
        ui.add_space(10.0);
        self.section(ui, "Proxy", "代理").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut enable = self.cfg.proxy_enable;
            if toggle_row(
                ui,
                &self.tr("Use proxy", "使用代理"),
                &mut enable,
                self.theme.fg,
            ) {
                self.cfg.proxy_enable = enable;
                self.cfg.save();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.tr("Host", "主机")).size(13.0));
                let host = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.proxy_host)
                        .desired_width(150.0)
                        .hint_text("127.0.0.1"),
                );
                ui.label(RichText::new(self.tr("Port", "端口")).size(13.0));
                let port = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.proxy_port)
                        .desired_width(60.0)
                        .hint_text("7890"),
                );
                if host.changed() || port.changed() {
                    self.cfg.save();
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.tr("Username", "用户名")).size(13.0));
                ui.add_enabled(
                    false,
                    egui::TextEdit::singleline(&mut self.cfg.proxy_username).desired_width(120.0),
                );
                ui.label(RichText::new(self.tr("Password", "密码")).size(13.0));
                ui.add_enabled(
                    false,
                    egui::TextEdit::singleline(&mut self.cfg.proxy_password)
                        .password(true)
                        .desired_width(120.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.tr("No proxy", "不使用代理")).size(13.0));
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.no_proxy).desired_width(240.0),
                );
                if response.changed() {
                    self.cfg.save();
                }
            });
            ui.label(
                RichText::new(self.tr(
                    "The original leaves proxy username and password disabled.",
                    "原版的代理用户名和密码是禁用状态。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
        });
        self.settings_invoke_section(ui);
    }

    fn settings_hotkey(&mut self, ui: &mut Ui) {
        let base = format!("http://127.0.0.1:{}", self.cfg.server_port);
        self.settings_header(ui, "Hotkey Settings", "快捷键设置");
        self.section(ui, "Shortcut keys", "快捷键").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let labels = [
                ("Selection translation", "划词翻译"),
                ("Input translation", "输入翻译"),
                ("Text recognition", "文字识别"),
                ("Screenshot translation", "截图翻译"),
            ];
            let mut values = [
                self.cfg.hotkey_selection_translate.clone(),
                self.cfg.hotkey_input_translate.clone(),
                self.cfg.hotkey_ocr_recognize.clone(),
                self.cfg.hotkey_ocr_translate.clone(),
            ];
            let mut changed = false;
            for (index, (en, zh)) in labels.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.tr(en, zh)).size(14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut values[index])
                                .desired_width(180.0)
                                .hint_text(self.tr("not set", "未设置")),
                        );
                        if response.changed() {
                            changed = true;
                        }
                    });
                });
            }
            if changed {
                self.cfg.hotkey_selection_translate = values[0].clone();
                self.cfg.hotkey_input_translate = values[1].clone();
                self.cfg.hotkey_ocr_recognize = values[2].clone();
                self.cfg.hotkey_ocr_translate = values[3].clone();
                self.cfg.save();
            }
            ui.label(
                RichText::new(self.tr(
                    "Typing a key combination here only records it. Use the commands below in your desktop's shortcut settings to make them work.",
                    "在这里填写组合键只会记录下来。要让快捷键生效，请把下面的命令绑定到桌面环境的快捷键设置里。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
        });
        ui.add_space(10.0);
        self.section(ui, "How shortcuts work", "快捷键如何触发")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(self.tr(
                        "This rebuild does not grab keys itself. Bind a system shortcut (niri, KDE, Sway, Windows) to an action's command; the app stays in the tray and the same binding works under Wayland.",
                        "本版本不在进程内抢占按键。请在系统（niri、KDE、Sway、Windows）里把快捷键绑定到下面的命令；程序常驻托盘，Wayland 下同样可用。",
                    ))
                    .size(12.0)
                    .color(self.theme.dim),
                );
            });
        ui.add_space(10.0);
        self.section(ui, "The four basic actions", "四个基本功能")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.invoke_row(
                    ui,
                    "Selection Translation",
                    "划词翻译",
                    &format!("{base}/selection_translate"),
                );
                self.invoke_row(
                    ui,
                    "Input Translation",
                    "输入翻译",
                    &format!("{base}/input_translate"),
                );
                self.invoke_row(
                    ui,
                    "Text Recognition",
                    "文字识别",
                    &format!("{base}/ocr_recognize"),
                );
                self.invoke_row(
                    ui,
                    "Screenshot Translation",
                    "截图翻译",
                    &format!("{base}/ocr_translate"),
                );
            });
        ui.add_space(10.0);
        self.section(ui, "Wayland", "Wayland 说明").show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(self.tr(
                    "The original documents the same workaround: Wayland key bindings call the local server with curl instead of using an in-app hotkey. Settings > General lists every route, including ?screenshot=false for external screenshot tools.",
                    "原作文档给出的 Wayland 方案相同：用系统快捷键执行 curl 调用本机服务，而不是依赖应用内热键。“外部调用”页列出全部路由，包括配合外部截图工具的 ?screenshot=false。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
        });
    }

    fn settings_translate(&mut self, ui: &mut Ui) {
        self.settings_header(ui, "Translation Settings", "翻译设置");
        let languages = self.language_options();
        self.section(ui, "Languages", "语言").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut source = self.cfg.translate_source_language.clone();
            let mut source_options = vec![(
                "auto".into(),
                lang::lang_name("auto", self.cfg.app_language == "zh_cn"),
            )];
            source_options.extend(languages.clone());
            if self.combo_row(
                ui,
                &self.tr("Source Language", "源语言"),
                "cfg_source_lang",
                &mut source,
                &source_options,
            ) {
                self.cfg.translate_source_language = source.clone();
                self.source_lang = source;
                self.cfg.save();
            }
            let mut target = self.cfg.translate_target_language.clone();
            if self.combo_row(
                ui,
                &self.tr("Target Language", "目标语言"),
                "cfg_target_lang",
                &mut target,
                &languages,
            ) {
                self.cfg.translate_target_language = target.clone();
                self.target_lang = target;
                self.cfg.save();
            }
            let mut second = self.cfg.translate_second_language.clone();
            if self.combo_row(
                ui,
                &self.tr("Secondary Target Language", "第二目标语言"),
                "cfg_second_lang",
                &mut second,
                &languages,
            ) {
                self.cfg.translate_second_language = second;
                self.cfg.save();
            }
            let mut detect = self.cfg.translate_detect_engine.clone();
            if self.combo_row(
                ui,
                &self.tr("Detect Engine", "语言检测引擎"),
                "cfg_detect_engine",
                &mut detect,
                &[
                    ("baidu".into(), "Baidu".into()),
                    ("tencent".into(), "Tencent".into()),
                    ("niutrans".into(), "Niutrans".into()),
                    ("google".into(), "Google".into()),
                    ("bing".into(), "Bing".into()),
                    ("yandex".into(), "Yandex".into()),
                    ("local".into(), self.tr("Local", "本地").to_string()),
                ],
            ) {
                self.cfg.translate_detect_engine = detect;
                self.cfg.save();
            }
            ui.label(
                RichText::new(self.tr(
                    "Language detection runs locally in this rebuild (the offline detector).",
                    "本版本的语种检测在本地完成（离线检测器）。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
        });
        ui.add_space(10.0);
        self.section(ui, "Behaviour", "行为").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut copy = self.cfg.translate_auto_copy.clone();
            if self.combo_row(
                ui,
                &self.tr("Auto Copy", "自动复制"),
                "cfg_auto_copy",
                &mut copy,
                &[
                    ("disable".into(), self.tr("Disable", "关闭")),
                    ("source".into(), self.tr("Source", "原文")),
                    ("target".into(), self.tr("Target", "译文")),
                    (
                        "source_target".into(),
                        self.tr("Source + Target", "原文和译文"),
                    ),
                ],
            ) {
                self.cfg.translate_auto_copy = copy;
                self.cfg.save();
            }
            let mut history_disable = self.cfg.history_disable;
            if toggle_row(
                ui,
                &self.tr("Disable History", "禁用历史记录"),
                &mut history_disable,
                self.theme.fg,
            ) {
                self.cfg.history_disable = history_disable;
                self.cfg.save();
            }
            let mut incremental = self.cfg.incremental_translate;
            if toggle_row(
                ui,
                &self.tr("Incremental Translation", "增量翻译"),
                &mut incremental,
                self.theme.fg,
            ) {
                self.cfg.incremental_translate = incremental;
                self.cfg.save();
            }
            let mut dynamic = self.cfg.dynamic_translate;
            if toggle_row(
                ui,
                &self.tr("Dynamic Translation", "动态翻译"),
                &mut dynamic,
                self.theme.fg,
            ) {
                self.cfg.dynamic_translate = dynamic;
                self.cfg.save();
            }
            let mut delete_newline = self.cfg.translate_delete_newline;
            if toggle_row(
                ui,
                &self.tr("Delete Newline", "删除换行"),
                &mut delete_newline,
                self.theme.fg,
            ) {
                self.cfg.translate_delete_newline = delete_newline;
                self.cfg.save();
            }
            let mut remember = self.cfg.translate_remember_language;
            if toggle_row(
                ui,
                &self.tr("Remember Target Language", "记住目标语言"),
                &mut remember,
                self.theme.fg,
            ) {
                self.cfg.translate_remember_language = remember;
                self.cfg.save();
            }
        });
        ui.add_space(10.0);
        self.section(ui, "Window", "窗口").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut position = self.cfg.translate_window_position.clone();
            if self.combo_row(
                ui,
                &self.tr("Window Position", "窗口位置"),
                "cfg_window_position",
                &mut position,
                &[
                    ("mouse".to_string(), self.tr("Follow mouse", "跟随鼠标")),
                    (
                        "pre_state".to_string(),
                        self.tr("Previous position", "上次位置"),
                    ),
                ],
            ) {
                self.cfg.translate_window_position = position;
                self.cfg.save();
            }
            let mut remember_size = self.cfg.translate_remember_window_size;
            if toggle_row(
                ui,
                &self.tr("Remember Window Size", "记住窗口大小"),
                &mut remember_size,
                self.theme.fg,
            ) {
                self.cfg.translate_remember_window_size = remember_size;
                self.cfg.save();
            }
            let mut close = self.cfg.translate_close_on_blur;
            if toggle_row(
                ui,
                &self.tr("Hide when focus is lost", "失去焦点时隐藏"),
                &mut close,
                self.theme.fg,
            ) {
                self.cfg.translate_close_on_blur = close;
                self.cfg.save();
            }
            let mut top = self.cfg.translate_always_on_top;
            if toggle_row(
                ui,
                &self.tr("Always on top", "窗口置顶"),
                &mut top,
                self.theme.fg,
            ) {
                self.cfg.translate_always_on_top = top;
                self.cfg.save();
                if top {
                    self.hide_click_guard();
                    self.blur_since = None;
                }
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::WindowLevel(if top {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    }));
            }
            let mut hide_source = self.cfg.hide_source;
            if toggle_row(
                ui,
                &self.tr("Hide Source Area", "隐藏原文区"),
                &mut hide_source,
                self.theme.fg,
            ) {
                self.cfg.hide_source = hide_source;
                self.cfg.save();
            }
            let mut hide_language = self.cfg.hide_language;
            if toggle_row(
                ui,
                &self.tr("Hide Language Area", "隐藏语言区"),
                &mut hide_language,
                self.theme.fg,
            ) {
                self.cfg.hide_language = hide_language;
                self.cfg.save();
            }
            let mut hide_window = self.cfg.translate_hide_window;
            if toggle_row(
                ui,
                &self.tr("Hide Translation Window", "隐藏翻译窗口"),
                &mut hide_window,
                self.theme.fg,
            ) {
                self.cfg.translate_hide_window = hide_window;
                self.cfg.save();
            }
            if self.cfg.translate_hide_window {
                ui.label(
                    RichText::new(self.tr(
                        "Works with Auto Copy: the window stays hidden and the first result is copied.",
                        "需配合“自动复制”：窗口不弹出，第一个接口的结果会复制到剪贴板。",
                    ))
                    .size(11.0)
                    .color(self.theme.dim),
                );
            }
            ui.label(
                RichText::new(self.tr(
                    "Moving and resizing are handled by the window manager (niri: Mod + left-drag / Mod + right-drag).",
                    "窗口移动与缩放交给窗口管理器（niri：Mod + 左键拖动 / Mod + 右键拖动）。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
            ui.label(
                RichText::new(self.tr(
                    "Closing or losing focus hides the window; click the tray icon to bring it back.",
                    "关闭窗口或失去焦点时窗口会隐藏；点击托盘图标即可重新打开。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
            if !self.tray_status.is_empty() {
                ui.label(
                    RichText::new(&self.tray_status)
                        .size(11.0)
                        .color(if self.has_tray() {
                            self.theme.primary
                        } else {
                            self.theme.danger
                        }),
                );
            }
        });
    }

    fn settings_recognize(&mut self, ui: &mut Ui) {
        self.settings_header(ui, "Recognition Settings", "识别设置");
        self.section(ui, "Screenshot text recognition", "截图文字识别")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut language = self.cfg.recognize_language.clone();
                let mut options = vec![("auto".into(), self.tr("Auto Detect", "自动检测"))];
                options.extend(self.language_options());
                if self.combo_row(
                    ui,
                    &self.tr("Recognition Language", "识别语言"),
                    "cfg_ocr_lang",
                    &mut language,
                    &options,
                ) {
                    self.cfg.recognize_language = language;
                    self.cfg.save();
                }
                let mut del = self.cfg.recognize_delete_newline;
                if toggle_row(
                    ui,
                    &self.tr("Auto Delete Newline", "自动删除换行"),
                    &mut del,
                    self.theme.fg,
                ) {
                    self.cfg.recognize_delete_newline = del;
                    self.cfg.save();
                }
                let mut copy = self.cfg.recognize_auto_copy;
                if toggle_row(
                    ui,
                    &self.tr("Auto Copy", "自动复制"),
                    &mut copy,
                    self.theme.fg,
                ) {
                    self.cfg.recognize_auto_copy = copy;
                    self.cfg.save();
                }
                let mut close = self.cfg.recognize_close_on_blur;
                if toggle_row(
                    ui,
                    &self.tr("Hide when focus is lost", "失去焦点时隐藏"),
                    &mut close,
                    self.theme.fg,
                ) {
                    self.cfg.recognize_close_on_blur = close;
                    self.cfg.save();
                }
                let mut hide = self.cfg.recognize_hide_window;
                if toggle_row(
                    ui,
                    &self.tr("Hide Recognize Window", "隐藏识别窗口"),
                    &mut hide,
                    self.theme.fg,
                ) {
                    self.cfg.recognize_hide_window = hide;
                    self.cfg.save();
                }
                if self.cfg.recognize_hide_window {
                    ui.label(
                        RichText::new(self.tr(
                            "Works with Auto Copy: the recognized text is copied without opening the window.",
                            "需配合“自动复制”：识别后不弹出窗口，直接复制结果。",
                        ))
                        .size(11.0)
                        .color(self.theme.dim),
                    );
                }
                ui.label(
                    RichText::new(if self.tesseract_ok {
                        self.tr("Tesseract found.", "已找到 Tesseract。")
                    } else {
                        self.tr(
                            "Tesseract not installed! Install tesseract-ocr to recognize text.",
                            "未安装 Tesseract！请安装 tesseract-ocr 后再识别。",
                        )
                    })
                    .size(12.0)
                    .color(if self.tesseract_ok {
                        self.theme.dim
                    } else {
                        self.theme.danger
                    }),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(self.tr("Recognize only", "仅识别"))
                                .fill(self.theme.c3)
                                .corner_radius(6),
                        )
                        .clicked()
                    {
                        self.run_ocr(ui.ctx(), true);
                    }
                    if ui
                        .add(
                            egui::Button::new(self.tr("Screenshot + Translate", "截图并翻译"))
                                .fill(self.theme.primary)
                                .corner_radius(6),
                        )
                        .clicked()
                    {
                        self.run_ocr(ui.ctx(), false);
                    }
                    if self.ocr_busy {
                        ui.add(egui::Spinner::new().size(14.0));
                    }
                });
                ui.label(
                    RichText::new(self.tr(
                        "Linux: grim + slurp on Wayland, maim/scrot on X11. Windows: full screen.",
                        "Linux：Wayland 用 grim + slurp，X11 用 maim/scrot。Windows：全屏截图。",
                    ))
                    .size(11.0)
                    .color(self.theme.dim),
                );
            });
    }

    fn invoke_row(&mut self, ui: &mut Ui, en: &str, zh: &str, command: &str) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.tr(en, zh)).size(14.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(self.tr("Copy", "复制"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    self.copy_to_clipboard(ui.ctx(), command);
                    self.show_toast(self.tr("Command copied", "命令已复制").as_str());
                }
                ui.add(egui::Label::new(
                    RichText::new(command)
                        .size(12.0)
                        .color(self.theme.dim)
                        .monospace(),
                ));
            });
        });
    }

    fn settings_invoke_section(&mut self, ui: &mut Ui) {
        let port = self.cfg.server_port;
        let base = format!("http://127.0.0.1:{port}");
        ui.add_space(10.0);
        self.section(ui, "Local call server", "本机调用接口")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!("{} {}", self.tr("Port", "端口"), port))
                        .size(14.0)
                        .color(self.theme.fg),
                );
                ui.label(
                    RichText::new(&self.server_status)
                        .size(12.0)
                        .color(if self.server_status.starts_with("Listening") {
                            self.theme.primary
                        } else {
                            self.theme.danger
                        }),
                );
                ui.label(
                    RichText::new(self.tr(
                        "pot-rust has no built-in hotkeys. Bind a desktop shortcut (niri, KDE, Sway, Windows) to one of these calls; the app keeps running in the tray.",
                        "pot-rust 不自带快捷键。请在桌面环境（niri、KDE、Sway、Windows）里把快捷键绑定到下面的调用；程序会常驻托盘。",
                    ))
                    .size(11.0)
                    .color(self.theme.dim),
                );
            });
        ui.add_space(10.0);
        self.section(ui, "Actions", "调用命令").show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.invoke_row(
                ui,
                "Selection Translation",
                "划词翻译",
                &format!("{base}/selection_translate"),
            );
            self.invoke_row(
                ui,
                "Input Translation",
                "输入翻译",
                &format!("{base}/input_translate"),
            );
            self.invoke_row(
                ui,
                "Text Recognition",
                "文字识别",
                &format!("{base}/ocr_recognize"),
            );
            self.invoke_row(
                ui,
                "Screenshot Translation",
                "截图翻译",
                &format!("{base}/ocr_translate"),
            );
            self.invoke_row(
                ui,
                "Settings",
                "打开设置",
                &format!("{base}/config"),
            );
            self.invoke_row(
                ui,
                "Translate text (POST body)",
                "翻译文本（POST 正文）",
                &format!("{base}/translate"),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(self.tr(
                    "Example: curl \"127.0.0.1:60828/selection_translate\"",
                    "示例：curl \"127.0.0.1:60828/selection_translate\"",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
        });
        ui.add_space(10.0);
        self.section(ui, "Screenshots from other tools", "使用其他截图工具")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(ocr::external_screenshot_path().display().to_string())
                        .size(12.0)
                        .color(self.theme.fg)
                        .monospace(),
                );
                ui.label(
                    RichText::new(self.tr(
                        "Save your screenshot there, then call /ocr_recognize?screenshot=false or /ocr_translate?screenshot=false.",
                        "把截图保存到该路径，再调用 /ocr_recognize?screenshot=false 或 /ocr_translate?screenshot=false。",
                    ))
                    .size(11.0)
                    .color(self.theme.dim),
                );
            });
    }

    fn settings_services(&mut self, ui: &mut Ui) {
        self.settings_header(ui, "Service Settings", "服务设置");
        self.section(ui, "Import from previous version", "从旧版导入")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(self.tr(
                        "Copies the service lists and window options. Plugin keys are read from the old config automatically; an encrypted API key must be typed again.",
                        "复制服务列表和窗口选项。插件参数会自动从旧配置读取；加密的 API 密钥需要重新填写。",
                    ))
                    .size(11.0)
                    .color(self.theme.dim),
                );
                if ui
                    .add(
                        egui::Button::new(self.tr("Import now", "立即导入"))
                            .fill(self.theme.primary)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    match self.cfg.import_from_neopot() {
                        Ok(message) => {
                            crate::plugin::prune_service_lists(&mut self.cfg);
                            self.plugin_status = message.clone();
                            self.show_toast(&message);
                        }
                        Err(e) => self.show_toast(&e),
                    }
                }
                if !self.plugin_status.is_empty() {
                    ui.label(
                        RichText::new(&self.plugin_status)
                            .size(11.0)
                            .color(self.theme.dim),
                    );
                }
            });
        ui.add_space(10.0);
        self.section(ui, "Translate services", "翻译服务").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut changed = false;
            for info in ENGINES {
                let mut enabled = self.cfg.translate_engines.iter().any(|e| e == info.key);
                let mut new_enabled = enabled;
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(5),
                        Color32::from_rgb(
                            ((info.color >> 16) & 0xff) as u8,
                            ((info.color >> 8) & 0xff) as u8,
                            (info.color & 0xff) as u8,
                        ),
                    );
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        info.badge,
                        FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                    ui.label(RichText::new(info.name).size(14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.checkbox(&mut new_enabled, "").changed() {
                            if new_enabled {
                                self.cfg.translate_engines.push(info.key.to_string());
                            } else if self.cfg.translate_engines.len() > 1 {
                                self.cfg.translate_engines.retain(|e| e != info.key);
                            }
                            changed = true;
                        }
                        if enabled {
                            if ui.small_button("▲").clicked() {
                                if let Some(pos) =
                                    self.cfg.translate_engines.iter().position(|e| e == info.key)
                                {
                                    if pos > 0 {
                                        self.cfg.translate_engines.swap(pos, pos - 1);
                                        changed = true;
                                    }
                                }
                            }
                            if ui.small_button("▼").clicked() {
                                if let Some(pos) =
                                    self.cfg.translate_engines.iter().position(|e| e == info.key)
                                {
                                    if pos + 1 < self.cfg.translate_engines.len() {
                                        self.cfg.translate_engines.swap(pos, pos + 1);
                                        changed = true;
                                    }
                                }
                            }
                        }
                    });
                });
                enabled = new_enabled;
                let _ = enabled;
            }
            if changed {
                self.cfg.save();
            }
            ui.label(
                RichText::new(self.tr(
                    "All services are keyless. Local Dictionary works offline for English ⇄ Chinese.",
                    "所有服务均无需密钥。本地词典可离线英汉互译。",
                ))
                .size(11.0)
                .color(self.theme.dim),
            );
        });
        ui.add_space(10.0);
        let plugins = crate::plugin::installed();
        self.section(ui, "Plugins", "插件").show(ui, |ui| {
            ui.set_width(ui.available_width());
            let folder = crate::plugin::folder_text();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(self.tr(
                        "The original's .potext plugins",
                        "原作的 .potext 插件",
                    ))
                    .size(14.0)
                    .color(self.theme.fg),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(self.tr("Open folder", "打开目录"))
                                .fill(self.theme.c3)
                                .corner_radius(6)
                                .small(),
                        )
                        .clicked()
                    {
                        let _ = std::fs::create_dir_all(crate::plugin::plugin_root());
                        open_folder(&folder);
                    }
                });
            });
            ui.label(
                RichText::new(folder.clone())
                    .size(10.5)
                    .monospace()
                    .color(self.theme.dim),
            );
            ui.add_space(4.0);
            let mut install: Option<String> = None;
            let install_label = self.tr("Install", "安装");
            let hint = self.tr(".potext file", ".potext 文件路径");
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 92.0).max(120.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.plugin_path)
                        .hint_text(hint)
                        .background_color(self.theme.c3)
                        .desired_width(width),
                );
                if ui
                    .add(
                        egui::Button::new(install_label)
                            .fill(self.theme.primary)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    install = Some(self.plugin_path.clone());
                }
            });
            if let Some(path) = install {
                let path = PathBuf::from(path.trim());
                self.plugin_status = match crate::plugin::install(&[path]) {
                    Ok(count) => format!("{} {count}", self.tr("Installed", "已安装")),
                    Err(e) => e,
                };
            }
            if !self.plugin_status.is_empty() {
                ui.label(
                    RichText::new(&self.plugin_status)
                        .size(11.0)
                        .color(self.theme.dim),
                );
            }
            ui.add_space(6.0);
            if plugins.is_empty() {
                ui.label(
                    RichText::new(self.tr(
                        "No plugins yet. Install one from the original's plugin list.",
                        "还没有插件。可以从原作的插件列表下载后安装。",
                    ))
                    .size(12.0)
                    .color(self.theme.dim),
                );
            }
            let mut remove: Option<(String, String)> = None;
            for plugin in &plugins {
                let name = plugin.name.clone();
                let kind = plugin.kind.clone();
                let title = plugin.title();
                let color = plugin.color();
                let badge = plugin.badge();
                let languages = plugin.info.language.len();
                ui.add_space(4.0);
                Frame::new()
                    .fill(self.theme.c2)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(5),
                                Color32::from_rgb(
                                    ((color >> 16) & 0xff) as u8,
                                    ((color >> 8) & 0xff) as u8,
                                    (color & 0xff) as u8,
                                ),
                            );
                            ui.painter().text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                badge,
                                FontId::proportional(11.0),
                                Color32::WHITE,
                            );
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&title).size(13.5).color(self.theme.fg));
                                ui.label(
                                    RichText::new(format!(
                                        "{kind} · {name} · {languages} languages"
                                    ))
                                    .size(10.0)
                                    .color(self.theme.dim),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(self.tr("Remove", "删除"))
                                            .fill(self.theme.c3)
                                            .corner_radius(6)
                                            .small(),
                                    )
                                    .clicked()
                                {
                                    remove = Some((kind.clone(), name.clone()));
                                }
                                match kind.as_str() {
                                    "translate" => {
                                        let mut enabled = self
                                            .cfg
                                            .translate_engines
                                            .iter()
                                            .any(|e| crate::plugin::service_name(e) == name);
                                        let label = self.tr("Use", "启用");
                                        if ui.checkbox(&mut enabled, label).changed() {
                                            if enabled {
                                                self.cfg.translate_engines.push(name.clone());
                                            } else if self.cfg.translate_engines.len() > 1 {
                                                self.cfg
                                                    .translate_engines
                                                    .retain(|e| crate::plugin::service_name(e) != name);
                                            }
                                            self.cfg.save();
                                        }
                                    }
                                    "tts" => {
                                        let mut enabled = self
                                            .cfg
                                            .tts_service_list
                                            .iter()
                                            .any(|e| crate::plugin::service_name(e) == name);
                                        let label = self.tr("Speak", "朗读");
                                        if ui.checkbox(&mut enabled, label).changed() {
                                            if enabled {
                                                self.cfg.tts_service_list =
                                                    vec![name.clone()];
                                            } else {
                                                self.cfg.tts_service_list =
                                                    vec!["lingva_tts".into()];
                                            }
                                            self.cfg.save();
                                        }
                                    }
                                    "recognize" => {
                                        let mut enabled = self
                                            .cfg
                                            .recognize_service_list
                                            .iter()
                                            .any(|e| crate::plugin::service_name(e) == name);
                                        let label = self.tr("Recognize", "识别");
                                        if ui.checkbox(&mut enabled, label).changed() {
                                            if enabled {
                                                self.cfg.recognize_service_list =
                                                    vec![name.clone()];
                                            } else {
                                                self.cfg.recognize_service_list =
                                                    vec!["tesseract".into()];
                                            }
                                            self.cfg.save();
                                        }
                                    }
                                    _ => {}
                                }
                            });
                        });
                        let config = self.cfg.plugin_config(&name, false);
                        for need in &plugin.info.needs {
                            let mut value = crate::plugin::need_value(&config, &need.key);
                            let title = if need.display.trim().is_empty() {
                                need.key.clone()
                            } else {
                                need.display.clone()
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(title).size(12.0).color(self.theme.fg),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if need.kind.as_deref() == Some("select")
                                        && !need.options.is_empty()
                                    {
                                        let mut new_value = value.clone();
                                        let selected = if value.is_empty() {
                                            need.options.values().next().cloned().unwrap_or_default()
                                        } else {
                                            need.options
                                                .get(&value)
                                                .cloned()
                                                .unwrap_or_else(|| value.clone())
                                        };
                                        egui::ComboBox::from_id_salt((
                                            "plugin_need",
                                            name.clone(),
                                            need.key.clone(),
                                        ))
                                        .width(200.0)
                                        .selected_text(selected)
                                        .show_ui(ui, |ui| {
                                            for (key, label) in &need.options {
                                                ui.selectable_value(
                                                    &mut new_value,
                                                    key.clone(),
                                                    label,
                                                );
                                            }
                                        });
                                        if new_value != value {
                                            value = new_value;
                                            self.cfg.set_plugin_field(
                                                &name, &need.key, value.clone(),
                                            );
                                            self.cfg.save();
                                        }
                                    } else {
                                        let response = ui.add(
                                            egui::TextEdit::singleline(&mut value)
                                                .background_color(self.theme.c3)
                                                .desired_width(200.0),
                                        );
                                        if response.changed() {
                                            self.cfg.set_plugin_field(
                                                &name, &need.key, value.clone(),
                                            );
                                            self.cfg.save();
                                        }
                                    }
                                });
                            });
                        }
                    });
            }
            if let Some((kind, name)) = remove {
                self.plugin_status = match crate::plugin::remove(&kind, &name) {
                    Ok(()) => format!("{} {name}", self.tr("Removed", "已删除")),
                    Err(e) => e,
                };
                self.cfg.translate_engines.retain(|e| crate::plugin::service_name(e) != name);
                self.cfg.tts_service_list.retain(|e| crate::plugin::service_name(e) != name);
                self.cfg.recognize_service_list.retain(|e| crate::plugin::service_name(e) != name);
                if self.cfg.tts_service_list.is_empty() {
                    self.cfg.tts_service_list = vec!["lingva_tts".into()];
                }
                if self.cfg.recognize_service_list.is_empty() {
                    self.cfg.recognize_service_list = vec!["tesseract".into()];
                }
                self.cfg.save();
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(self.tr(
                    "Plugins run in a JavaScript sandbox and get the same utils as the original (fetch, files, database, CryptoJS, run).",
                    "插件在 JavaScript 沙盒中运行，并获得与原作相同的 utils（网络、文件、数据库、CryptoJS、运行程序）。",
                ))
                .size(10.5)
                .color(self.theme.dim),
            );
        });
        ui.add_space(10.0);
        self.section(ui, "Recognition and speech", "识别与语音")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut recognition = self
                    .cfg
                    .recognize_service_list
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "tesseract".into());
                let mut recognition_options = vec![(
                    "tesseract".to_string(),
                    self.tr("Tesseract (system binary)", "Tesseract（系统程序）"),
                )];
                let mut speech = self
                    .cfg
                    .tts_service_list
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "lingva_tts".into());
                let mut speech_options = vec![(
                    "lingva_tts".to_string(),
                    self.tr("Lingva audio, then the system voice", "Lingva 音频，失败时使用系统语音"),
                )];
                for plugin in &plugins {
                    match plugin.kind.as_str() {
                        "recognize" => recognition_options.push((
                            plugin.name.clone(),
                            format!("{} (plugin)", plugin.title()),
                        )),
                        "tts" => speech_options.push((
                            plugin.name.clone(),
                            format!("{} (plugin)", plugin.title()),
                        )),
                        _ => {}
                    }
                }
                if self.combo_row(
                    ui,
                    &self.tr("Recognition service", "识别服务"),
                    "cfg_recognize_service",
                    &mut recognition,
                    &recognition_options,
                ) {
                    self.cfg.recognize_service_list = vec![recognition];
                    self.cfg.save();
                }
                if self.combo_row(
                    ui,
                    &self.tr("Speech service", "语音服务"),
                    "cfg_tts_service",
                    &mut speech,
                    &speech_options,
                ) {
                    self.cfg.tts_service_list = vec![speech];
                    self.cfg.save();
                }
                if !crate::plugin::is_plugin_key(
                    self.cfg.tts_service_list.first().map(|s| s.as_str()).unwrap_or(""),
                ) {
                    let mut path = self.cfg.tts_request_path.clone();
                    if self.combo_row(
                        ui,
                        &self.tr("TTS server", "语音服务器"),
                        "cfg_tts_path",
                        &mut path,
                        &[("lingva.pot-app.com".into(), "lingva.pot-app.com".into())],
                    ) {
                        self.cfg.tts_request_path = path;
                        self.cfg.save();
                    }
                }
            });
    }

    fn settings_backup(&mut self, ui: &mut Ui) {
        self.settings_header(ui, "Backup", "备份设置");
        let folder = crate::backup::dir().display().to_string();
        self.section(ui, "Local backup", "本地备份").show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(self.tr(
                    "A backup is a zip with config.json and history.json (the original also packs its plugins).",
                    "备份是一个 zip，包含 config.json 和 history.json（原作还会打包已安装的插件）。",
                ))
                .size(12.0)
                .color(self.theme.dim),
            );
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(self.tr("Back up now", "立即备份"))
                            .fill(self.theme.primary)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    self.backup_status = match crate::backup::create() {
                        Ok(path) => format!(
                            "{} {}",
                            self.tr("Saved", "已保存"),
                            path.display()
                        ),
                        Err(e) => e,
                    };
                }
                if ui
                    .add(
                        egui::Button::new(self.tr("Open folder", "打开备份目录"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    let _ = std::fs::create_dir_all(crate::backup::dir());
                    open_folder(&folder);
                }
            });
            ui.label(
                RichText::new(folder.clone())
                    .size(11.0)
                    .monospace()
                    .color(self.theme.dim),
            );
            if !self.backup_status.is_empty() {
                ui.label(
                    RichText::new(&self.backup_status)
                        .size(11.0)
                        .color(self.theme.fg),
                );
            }
        });
        ui.add_space(10.0);

        let entries = crate::backup::list();
        let mut restore: Option<PathBuf> = None;
        self.section(ui, "Saved backups", "已有备份").show(ui, |ui| {
            ui.set_width(ui.available_width());
            if entries.is_empty() {
                ui.label(
                    RichText::new(self.tr("No backups yet.", "还没有备份。"))
                        .size(12.0)
                        .color(self.theme.dim),
                );
            } else {
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for entry in &entries {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&entry.name).size(13.0).color(self.theme.fg));
                                ui.label(
                                    RichText::new(format!("{:.1} KiB", entry.size as f32 / 1024.0))
                                        .size(11.0)
                                        .color(self.theme.dim),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(self.tr("Restore", "恢复"))
                                                .fill(self.theme.c3)
                                                .corner_radius(6),
                                        )
                                        .clicked()
                                    {
                                        restore = Some(entry.path.clone());
                                    }
                                });
                            });
                        }
                    });
            }
        });

        if let Some(path) = restore {
            self.backup_status = match crate::backup::restore(&path) {
                Ok(files) => {
                    self.cfg = Config::load();
                    self.source_lang = self.cfg.translate_source_language.clone();
                    self.target_lang = self.cfg.translate_target_language.clone();
                    self.history = crate::config::load_history();
                    self.history_query.clear();
                    let message = format!(
                        "{} {}",
                        self.tr("Restored", "已恢复"),
                        files.join(", ")
                    );
                    self.show_toast(self.tr("Backup restored", "备份已恢复").as_str());
                    message
                }
                Err(e) => e,
            };
        }
    }

    fn settings_history(&mut self, ui: &mut Ui) {
        let theme = self.theme;
        self.settings_header(ui, "History", "历史记录");
        ui.horizontal(|ui| {
            let search_hint = self.tr("Search", "搜索");
            ui.add(
                egui::TextEdit::singleline(&mut self.history_query)
                    .hint_text(search_hint)
                    .desired_width(260.0),
            );
            if ui
                .add(
                    egui::Button::new(self.tr("Clear all", "清空"))
                        .fill(theme.c3)
                        .corner_radius(6),
                )
                .clicked()
            {
                self.history.clear();
                crate::config::save_history(&self.history);
            }
            ui.label(
                RichText::new(format!("{} entries", self.history.len()))
                    .size(12.0)
                    .color(theme.dim),
            );
        });
        ui.add_space(6.0);
        let query = self.history_query.to_lowercase();
        let rows: Vec<(usize, HistoryEntry)> = self
            .history
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                query.is_empty()
                    || e.text.to_lowercase().contains(&query)
                    || e.result.to_lowercase().contains(&query)
            })
            .map(|(i, e)| (i, e.clone()))
            .collect();
        let mut remove: Option<usize> = None;
        let mut copy: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (index, entry) in &rows {
                    Frame::new()
                        .fill(theme.c1)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(engine::service_style(&entry.service).0)
                                        .size(11.0)
                                        .color(theme.primary),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} → {}",
                                        lang::lang_name(&entry.source, false),
                                        lang::lang_name(&entry.target, false)
                                    ))
                                    .size(11.0)
                                    .color(theme.dim),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add(egui::Button::new("×").fill(theme.c2)).clicked() {
                                        remove = Some(*index);
                                    }
                                    if ui.add(egui::Button::new("⧉").fill(theme.c2)).clicked() {
                                        copy = Some(entry.result.clone());
                                    }
                                });
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.text).size(13.0).color(theme.dim),
                                )
                                .wrap(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.result).size(14.0).color(theme.fg),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                    ui.add_space(4.0);
                }
            });
        if let Some(text) = copy {
            self.copy_to_clipboard(ui.ctx(), &text);
        }
        if let Some(index) = remove {
            self.history.remove(index);
            crate::config::save_history(&self.history);
        }
    }

    fn settings_about(&mut self, ui: &mut Ui) {
        self.settings_header(ui, "About", "关于");
        self.section(ui, "pot-rust", "pot-rust").show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("{} {APP_VERSION}", crate::config::APP_NAME)).size(16.0).strong());
            ui.label(
                RichText::new(self.tr(
                    "A cross-platform text translation and OCR tool, rebuilt in Rust.",
                    "跨平台文本翻译与截图识别工具，使用 Rust 重写。",
                ))
                .size(13.0)
                .color(self.theme.dim),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(self.tr(
                    "This build keeps the original's compact window, parallel translation cards, history, screenshot OCR and tray icon.",
                    "此版本保留原版的紧凑窗口、多服务并行结果、历史记录、截图识别和托盘图标。",
                ))
                .size(12.0)
                .color(self.theme.dim),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(self.tr("Configuration folder", "配置目录"))
                    .size(12.0)
                    .color(self.theme.dim),
            );
            ui.label(
                RichText::new(crate::config::base_dir().display().to_string())
                    .size(12.0)
                    .monospace()
                    .color(self.theme.fg),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(self.tr("Open config folder", "打开配置目录"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    open_folder(&crate::config::base_dir().display().to_string());
                }
                if ui
                    .add(
                        egui::Button::new(self.tr("Open plugin folder", "打开插件目录"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    open_folder(&crate::plugin::folder_text());
                }
                if ui
                    .add(
                        egui::Button::new(self.tr("Open cache folder", "打开缓存目录"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    open_folder(&crate::config::cache_dir().display().to_string());
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(self.tr("Hide to tray", "最小化到托盘"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    self.hide_translate(ui.ctx());
                    self.close_settings(ui.ctx());
                }
                if ui
                    .add(
                        egui::Button::new(self.tr("Quit pot-rust", "退出 pot-rust"))
                            .fill(self.theme.c3)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    self.quit(ui.ctx());
                }
            });
        });
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        neo::settings_view(self, ui);
    }

    fn toast(&mut self, ctx: &egui::Context) {
        if let Some((text, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(3) {
                self.toast = None;
                return;
            }
            let text = text.clone();
            egui::Area::new(Id::unique("toast"))
                .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -10.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(self.theme.c4)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(text).size(12.0).color(self.theme.fg));
                        });
                });
            ctx.request_repaint();
        }
    }
}

impl PotApp {
    /// The settings page is the root window. It handles messages, the server and
    /// the tray, and it keeps the translation window registered while it exists.
    fn root_ui(
        &mut self,
        ui: &mut egui::Ui,
        _frame: &mut eframe::Frame,
        me: &Arc<Mutex<PotApp>>,
    ) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        self.apply_settings(ctx);
        self.handle_messages(ctx);
        self.poll_clipboard(ctx);
        self.dynamic_tick(ctx);
        self.center_settings_once(ctx);

        if self.shot.path.is_some() {
            self.shot.frames += 1;
            if std::env::var_os("POT_DEBUG").is_some() && self.shot.frames % 20 == 0 {
                eprintln!("frame {}", self.shot.frames);
            }
            if self.shot.frames == 2 && self.committed.is_empty() && !self.source.is_empty() {
                self.trigger_translate();
            }
            self.update_screenshot(ctx);
        }

        if !self.started {
            self.started = true;
            // Screenshot mode draws the settings page at the original's 800x600
            // (`config_window` 0x62cc60); POT_SHOT_TRANSLATE draws the translation
            // window at its 350x420 (`translate_window` 0x62cec0).
            if self.shot.path.is_some() && std::env::var_os("POT_SHOT_TRANSLATE").is_some() {
                let scale = (self.cfg.app_ui_scale / 100.0).clamp(0.8, 1.5);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                    crate::mechanics::TRANSLATE_W * scale,
                    crate::mechanics::TRANSLATE_H * scale,
                )));
            }
            if self.start_hidden {
                self.close_settings(ctx);
            }
        }

        // The translation window only exists while it should: registering the
        // deferred viewport creates the OS window, and closing it removes it
        // without touching the settings page.
        if self.shot.path.is_none() {
            self.register_translate_view(ctx, me);
        }
        self.needs_root_pass = false;

        // Closing the settings window hides it to the tray; it never ends the app
        // and it never closes the translation window.
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.quitting || self.shot.path.is_some() || !self.tray_active || !self.can_hide {
                // let it close
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_settings(ctx);
            }
        }

        if self.shot.path.is_some() && std::env::var_os("POT_SHOT_TRANSLATE").is_none() {
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(self.theme.bg)
                        .corner_radius(CornerRadius::same(10)),
                )
                .show(ui, |ui| self.settings_view(ui));
        } else if self.shot.path.is_some() {
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(self.theme.bg)
                        .corner_radius(CornerRadius::same(10)),
                )
                .show(ui, |ui| self.translate_view(ui));
        } else {
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(self.theme.bg)
                        .corner_radius(CornerRadius::same(10)),
                )
                .show(ui, |ui| self.settings_view(ui));
            resize_grips(ctx, settings_window_id());
        }

        // The person asked that Escape no longer closes the settings window;
        // it stays open until the title-bar close button, the tray or the
        // compositor closes it. (Escape still hides the translation popup.)
        self.toast(ctx);
        if self.cfg.clipboard_monitor || self.ocr_busy || self.tts_busy {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// `pot::window::config_window` (`0x62cc60`) sends three window messages after
    /// `build_window`: SetMinSize(800x400) at `0x62ccf3`, SetSize(800x600) at
    /// `0x62cd3d`, and Center at `0x62cd7b` (Tauri 1.8 `WindowMessage` variants
    /// 50, 49 and 30). egui has no Center command, so the same result is computed
    /// once from the monitor size and the window size. Wayland reports no window
    /// rectangle, so there the compositor's placement stays in charge.
    fn center_settings_once(&mut self, ctx: &egui::Context) {
        if self.settings_centered || self.shot.path.is_some() {
            return;
        }
        let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) else {
            return;
        };
        // Center the outer frame, as Tauri's `Center` does; fall back to the
        // content rectangle when the backend does not report decorations.
        let Some(rect) = ctx.input(|i| i.viewport().outer_rect.or(i.viewport().inner_rect)) else {
            return;
        };
        if monitor.x < 1.0 || monitor.y < 1.0 || rect.width() < 1.0 {
            return;
        }
        let pos = egui::pos2(
            ((monitor.x - rect.width()) * 0.5).max(0.0),
            ((monitor.y - rect.height()) * 0.5).max(0.0),
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
        self.settings_centered = true;
    }

    /// Ask egui to create (or update) the translation OS window. It is a deferred
    /// top-level viewport, so it is independent from the settings window.
    fn register_translate_view(&mut self, ctx: &egui::Context, me: &Arc<Mutex<PotApp>>) {
        if !self.translate_open {
            return;
        }
        let me = Arc::clone(me);
        let width = self.cfg.translate_window_width.max(300.0);
        let height = self.cfg.translate_window_height.max(240.0);
        let mut builder = egui::ViewportBuilder::default()
            .with_title("pot-rust")
            .with_inner_size(Vec2::new(width, height))
            .with_min_inner_size(Vec2::new(300.0, 240.0))
            .with_decorations(false)
            .with_transparent(self.cfg.transparent)
            .with_app_id("pot-rs")
            .with_taskbar(false)
            .with_resizable(true);
        // `pot::window::translate_window` (`0x62cec0`) sends
        // SetSkipTaskbar(true) at `0x62d051` (WindowMessage variant 56), so the
        // popup never gets a taskbar entry even while it is focused.
        // It also reads
        // `translate_window_position`; when it is not `mouse` the stored
        // `_x`/`_y` pair (default 0) becomes the window origin.  A global
        // cursor position is not available to winit, so `mouse` keeps the
        // existing centred placement.
        if self.cfg.translate_window_position != "mouse" {
            builder = builder.with_position(egui::pos2(
                self.cfg.translate_window_position_x as f32,
                self.cfg.translate_window_position_y as f32,
            ));
        }
        if self.cfg.translate_always_on_top {
            builder = builder.with_window_level(egui::WindowLevel::AlwaysOnTop);
        }
        ctx.show_viewport_deferred(Self::translate_viewport_id(), builder, move |ui, class| {
            match me.try_lock() {
                Ok(mut app) => app.translate_viewport_ui(ui, class),
                Err(_) => ui.ctx().request_repaint(),
            }
        });
    }

    /// Draws and governs the translation window: Escape and the close button hide
    /// only this window; losing focus hides it after 100 ms like the original.
    fn translate_viewport_ui(&mut self, ui: &mut egui::Ui, class: egui::ViewportClass) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let embedded = matches!(class, egui::ViewportClass::EmbeddedWindow);
        if !embedded {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_translate(ctx);
                return;
            }
            if self.translate_focus {
                self.translate_focus = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(self.theme.bg)
                    .corner_radius(CornerRadius::same(10)),
            )
            .show(ui, |ui| self.translate_view(ui));

        if !embedded {
            resize_grips(ctx, Self::translate_viewport_id());
            self.remember_translate_size(ctx);
            self.remember_translate_position(ctx);
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.shot.path.is_none() {
            self.hide_translate(ctx);
        }

        // Original behaviour: lose focus, wait 100 ms, hide. The original only
        // arms this after the window has actually been focused; niri takes a
        // moment to deliver focus to a newly opened window, so the first 600 ms
        // ignore blur and re-ask for focus.
        if self.visible && self.shot.path.is_none() && !embedded {
            let (focused, inside_press, pointer_down) = ctx.input(|i| {
                (
                    i.viewport().focused.unwrap_or(true),
                    i.pointer.any_pressed(),
                    i.pointer.any_down(),
                )
            });
            if inside_press {
                self.inside_press_at = Some(Instant::now());
            }
            if focused {
                self.was_focused = true;
                self.blur_since = None;
                self.blur_from_inside = false;
            } else {
                if self.shown_at.elapsed() < Duration::from_millis(600)
                    && self.focus_cmd_at.elapsed() > Duration::from_millis(120)
                {
                    self.focus_cmd_at = Instant::now();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let close_on_blur = !self.cfg.translate_always_on_top
                    && (self.cfg.translate_close_on_blur
                        || (self.ocr_result_open && self.cfg.recognize_close_on_blur));
                // A press inside the window is never a blur-to-hide: the focus
                // hand-off under XWayland can report unfocused for a moment right
                // after the click. Outside clicks arrive through the click guard
                // (or a real focus change once the button is up).
                let inside_click = self
                    .inside_press_at
                    .map(|at| at.elapsed() < Duration::from_millis(500))
                    .unwrap_or(false);
                if close_on_blur
                    && self.was_focused
                    && self.tray_active
                    && self.shown_at.elapsed() > Duration::from_millis(600)
                {
                    if inside_click || pointer_down || self.blur_from_inside {
                        if inside_click || pointer_down {
                            self.blur_from_inside = true;
                        }
                        self.blur_since = None;
                        ctx.request_repaint_after(Duration::from_millis(120));
                    } else {
                        let since = *self.blur_since.get_or_insert_with(Instant::now);
                        let waited = since.elapsed();
                        if std::env::var_os("POT_DEBUG").is_some() {
                            eprintln!("blur waiting {waited:?}");
                        }
                        if waited >= Duration::from_millis(crate::mechanics::BLUR_CLOSE_MS) {
                            self.hide_translate(ctx);
                        } else {
                            ctx.request_repaint_after(
                                Duration::from_millis(crate::mechanics::BLUR_CLOSE_MS) - waited,
                            );
                        }
                    }
                }
            }
        }
        self.toast(ctx);
        if self.visible && self.cfg.translate_close_on_blur && !self.cfg.translate_always_on_top {
            ctx.request_repaint_after(Duration::from_millis(crate::mechanics::BLUR_CLOSE_MS));
        }
        self.sync_click_guard(ctx, embedded);
    }

    fn remember_translate_size(&mut self, ctx: &egui::Context) {
        let Some(rect) = ctx.input(|i| i.viewport().inner_rect) else {
            return;
        };
        let width = rect.width().round();
        let height = rect.height().round();
        if width < 1.0 || height < 1.0 {
            return;
        }
        self.cfg.translate_window_width = width;
        self.cfg.translate_window_height = height;
        if !self.cfg.translate_remember_window_size {
            return;
        }
        let changed = self
            .last_saved_size
            .map(|(w, h)| (w - width).abs() >= 1.0 || (h - height).abs() >= 1.0)
            .unwrap_or(true);
        if changed && !ctx.input(|i| i.pointer.any_down()) {
            self.last_saved_size = Some((width, height));
            self.cfg.save();
        }
    }

    /// Keeps `translate_window_position_x/y` current while the "Previous
    /// position" mode is selected, so the next open lands where the person
    /// left it. The original reads the same keys at `0x62d389`/`0x62d3e0`.
    fn remember_translate_position(&mut self, ctx: &egui::Context) {
        if self.cfg.translate_window_position == "mouse" {
            return;
        }
        let Some(rect) = ctx.input(|i| i.viewport().outer_rect) else {
            return;
        };
        let x = rect.min.x.round() as i32;
        let y = rect.min.y.round() as i32;
        if (x - self.cfg.translate_window_position_x).abs() < 1
            && (y - self.cfg.translate_window_position_y).abs() < 1
        {
            return;
        }
        self.cfg.translate_window_position_x = x;
        self.cfg.translate_window_position_y = y;
        if !ctx.input(|i| i.pointer.any_down()) {
            self.cfg.save();
        }
    }

    fn clear_color_impl(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = self.theme.bg;
        if self.cfg.transparent && self.shot.path.is_none() {
            [
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
                0.0,
            ]
        } else {
            [
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
                1.0,
            ]
        }
    }
}

/// The settings page is the root eframe window.
pub fn settings_window_id() -> egui::ViewportId {
    egui::ViewportId::ROOT
}

/// Small invisible strips at the edges and corners let a frameless window be
/// resized with the mouse (the original's windows are frameless too).
/// Smallest source card height (text area plus its action row), smallest result
/// list height and the divider height used by the translation window split.
const MIN_SOURCE_H: f32 = 92.0;
const MIN_RESULTS_H: f32 = 90.0;
const SPLITTER_H: f32 = 8.0;

/// Busy marker shared with `pot-rs-screenshot-translate`. The external script
/// creates the region before it asks the app to read it; while this file
/// exists a second Alt+E must not open another selection window.
pub fn ocr_busy_marker() -> std::path::PathBuf {
    crate::config::cache_dir().join("ocr.busy")
}

fn set_ocr_busy_marker(busy: bool) {
    let path = ocr_busy_marker();
    if busy {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, b"1");
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

/// Allowed share of the body height for the source card at a given body height.
fn source_ratio_bounds(body: f32) -> (f32, f32) {
    if body < MIN_SOURCE_H + MIN_RESULTS_H {
        return (0.15, 0.85);
    }
    let lo = (MIN_SOURCE_H / body).clamp(0.10, 0.80);
    let hi = (1.0 - MIN_RESULTS_H / body).clamp(lo, 0.85);
    (lo, hi)
}

fn resize_grips(ctx: &egui::Context, _viewport: egui::ViewportId) {
    use egui::ResizeDirection as D;
    let screen = ctx.content_rect();
    let t = 6.0;
    let handles: [(&str, Rect, D, egui::CursorIcon); 8] = [
        (
            "n",
            Rect::from_min_max(egui::pos2(screen.left() + t, screen.top()), egui::pos2(screen.right() - t, screen.top() + t)),
            D::North,
            egui::CursorIcon::ResizeVertical,
        ),
        (
            "s",
            Rect::from_min_max(egui::pos2(screen.left() + t, screen.bottom() - t), egui::pos2(screen.right() - t, screen.bottom())),
            D::South,
            egui::CursorIcon::ResizeVertical,
        ),
        (
            "w",
            Rect::from_min_max(egui::pos2(screen.left(), screen.top() + t), egui::pos2(screen.left() + t, screen.bottom() - t)),
            D::West,
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            "e",
            Rect::from_min_max(egui::pos2(screen.right() - t, screen.top() + t), egui::pos2(screen.right(), screen.bottom() - t)),
            D::East,
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            "nw",
            Rect::from_min_max(screen.left_top(), screen.left_top() + Vec2::splat(t)),
            D::NorthWest,
            egui::CursorIcon::ResizeNwSe,
        ),
        (
            "ne",
            Rect::from_min_max(
                egui::pos2(screen.right() - t, screen.top()),
                egui::pos2(screen.right(), screen.top() + t),
            ),
            D::NorthEast,
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            "sw",
            Rect::from_min_max(
                egui::pos2(screen.left(), screen.bottom() - t),
                egui::pos2(screen.left() + t, screen.bottom()),
            ),
            D::SouthWest,
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            "se",
            Rect::from_min_max(screen.right_bottom() - Vec2::splat(t), screen.right_bottom()),
            D::SouthEast,
            egui::CursorIcon::ResizeNwSe,
        ),
    ];
    for (name, rect, dir, cursor) in handles {
        let resp = egui::Area::new(Id::unique(("pot-resize-grip", name)))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| ui.allocate_exact_size(rect.size(), Sense::drag()))
            .inner
            .1;
        if resp.hovered() {
            ctx.set_cursor_icon(cursor);
        }
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

/// eframe calls the root app through this wrapper so the deferred translation
/// window can use the same state. Both windows run in separate passes, so the
/// lock is only held for one frame at a time.
pub struct PotShell {
    app: Arc<Mutex<PotApp>>,
    /// Kept only so the tray icon stays alive; its events arrive on the app channel.
    _tray: Option<tray::Tray>,
}

impl PotShell {
    pub fn new(app: PotApp, tray: Option<tray::Tray>) -> Self {
        Self {
            app: Arc::new(Mutex::new(app)),
            _tray: tray,
        }
    }
}

impl eframe::App for PotShell {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        match self.app.try_lock() {
            Ok(mut app) => app.root_ui(ui, frame, &self.app),
            Err(_) => ui.ctx().request_repaint(),
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        match self.app.try_lock() {
            Ok(mut app) => {
                // Called even while the window is hidden, as long as a repaint was
                // requested. This is what lets an external call or a tray click
                // bring a window back.
                app.handle_messages(ctx);
                if app.tray_active || app.cfg.clipboard_monitor {
                    app.poll_clipboard(ctx);
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
                // A hidden root window still has to run one UI pass to register the
                // translation window when a call opens it.
                if app.needs_root_pass {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                    ctx.request_repaint();
                }
                let _ = frame;
            }
            Err(_) => ctx.request_repaint(),
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        match self.app.try_lock() {
            Ok(app) => app.clear_color_impl(visuals),
            Err(_) => [0.0, 0.0, 0.0, 0.0],
        }
    }
}

impl EngineCard {
    fn clone_info(&self) -> (String, Status) {
        (self.engine.clone(), self.status.clone())
    }
}

// ---------------------------------------------------------------------------
// Fonts and drawing helpers
// ---------------------------------------------------------------------------

fn clip(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn toggle_row(ui: &mut Ui, label: &str, value: &mut bool, fg: Color32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(14.0).color(fg));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = ui.checkbox(value, "").changed();
        });
    });
    changed
}

fn first_existing(paths: &[&str]) -> Option<PathBuf> {
    paths.iter().map(PathBuf::from).find(|p| p.exists())
}

/// Opens a folder in the platform's file manager.
fn open_folder(path: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

/// Opens one file (the log) with the desktop's default program.
fn open_path(path: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", path])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

fn autostart_path() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        directories::BaseDirs::new()
            .map(|d| d.config_dir().join("autostart/pot-rs.desktop"))
    }
    #[cfg(target_os = "macos")]
    {
        directories::BaseDirs::new()
            .map(|d| d.home_dir().join("Library/LaunchAgents/com.pot-app.desktop.pot-rs.plist"))
    }
    #[cfg(target_os = "windows")]
    {
        None
    }
}

fn autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("reg")
            .args([
                "query",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "/v",
                "pot-rust",
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        autostart_path().map(|p| p.exists()).unwrap_or(false)
    }
}

fn set_autostart(enable: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let status = if enable {
            std::process::Command::new("reg")
                .args([
                    "add",
                    "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                    "/v",
                    "pot-rust",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &format!("\"{}\" --hidden", exe.display()),
                    "/f",
                ])
                .status()
        } else {
            std::process::Command::new("reg")
                .args([
                    "delete",
                    "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                    "/v",
                    "pot-rust",
                    "/f",
                ])
                .status()
        };
        return status
            .map_err(|e| e.to_string())
            .and_then(|s| if s.success() { Ok(()) } else { Err("Could not change auto start".into()) });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let path = autostart_path().ok_or("No config folder")?;
        if !enable {
            let _ = std::fs::remove_file(&path);
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>com.pot-app.desktop.pot-rs</string><key>ProgramArguments</key><array><string>{}</string><string>--hidden</string></array><key>RunAtLoad</key><true/></dict></plist>\n",
            exe.display()
        );
        #[cfg(not(target_os = "macos"))]
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=pot-rust\nComment=Translation and OCR\nExec=\"{}\" --hidden\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        std::fs::write(&path, body).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Family names installed on this machine, for the font pickers. Cached once.
fn font_families() -> &'static Vec<String> {
    static FONTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut names: Vec<String> = Vec::new();
        #[cfg(target_os = "linux")]
        {
            if let Ok(out) = std::process::Command::new("fc-list")
                .args(["--format", "%{family}\n"])
                .output()
            {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    for name in line.split(',') {
                        let name = name.trim();
                        if !name.is_empty() && !names.iter().any(|n| n == name) {
                            names.push(name.to_string());
                        }
                    }
                }
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        names
    })
}

/// Resolves a font family to a loadable file with fontconfig. On Windows/macOS
/// the picker is empty, so this is only reached with "default".
fn font_file(family: &str) -> Option<PathBuf> {
    if family.is_empty() || family == "default" {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["--format", "%{file}", family])
            .output()
        {
            let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            if path.exists() {
                return Some(path);
            }
        }
    }
    None
}

/// The same family at a heavier weight. Fontconfig picks the closest face, so
/// this works for any installed family; `regular` keeps the family's normal face.
fn font_file_weight(family: &str, weight: &str) -> Option<PathBuf> {
    if weight == "regular" || family.is_empty() || family == "default" {
        return font_file(family);
    }
    #[cfg(target_os = "linux")]
    {
        let spec = format!(
            "{}:weight={}",
            family,
            if weight == "bold" { "bold" } else { "medium" }
        );
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["--format", "%{file}", &spec])
            .output()
        {
            let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            if path.exists() {
                return Some(path);
            }
        }
    }
    font_file(family)
}

fn install_fonts(
    ctx: &egui::Context,
    dark: bool,
    font_size: f32,
    app_font: &str,
    fallback_font: &str,
    font_weight: &str,
) {
    let mut fonts = FontDefinitions::default();
    let latin_regular = [
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ];
    let latin_heavy = [
        "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ];
    let latin = font_file_weight(app_font, font_weight).or_else(|| {
        if font_weight == "regular" {
            first_existing(&latin_regular)
        } else {
            first_existing(&latin_heavy)
        }
    });
    if let Some(path) = latin {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut data = FontData::from_owned(bytes);
            if path
                .extension()
                .map(|e| e.to_string_lossy() == "ttc")
                .unwrap_or(false)
            {
                data.index = 0;
            }
            fonts.font_data.insert("app_latin".into(), Arc::new(data));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.insert(0, "app_latin".into());
            }
        }
    }
    let cjk_regular = [
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/local/share/fonts/my-fonts/Sarasa-SuperTTC.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
    ];
    let cjk_heavy = [
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Medium.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Medium.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/local/share/fonts/my-fonts/Sarasa-SuperTTC.ttc",
        "C:\\Windows\\Fonts\\msyhbd.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
    ];
    let cjk = if font_weight == "regular" {
        first_existing(&cjk_regular)
    } else {
        first_existing(&cjk_heavy)
    };
    if let Some(path) = cjk {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut data = FontData::from_owned(bytes);
            data.index = 0;
            fonts.font_data.insert("app_cjk".into(), Arc::new(data));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.push("app_cjk".into());
            }
            if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
                list.push("app_cjk".into());
            }
        }
    }
    if let Some(path) = font_file(fallback_font) {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut data = FontData::from_owned(bytes);
            data.index = 0;
            fonts.font_data.insert("app_fallback".into(), Arc::new(data));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.push("app_fallback".into());
            }
            if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
                list.push("app_fallback".into());
            }
        }
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.global_style()).clone();
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(font_size, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(font_size, FontFamily::Proportional),
    );
    style.spacing.item_spacing = Vec2::new(6.0, 6.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let theme = if dark { Theme::dark() } else { Theme::light() };
    visuals.override_text_color = Some(theme.fg);
    visuals.panel_fill = theme.bg;
    visuals.window_fill = theme.c1;
    visuals.extreme_bg_color = if dark { theme.c1 } else { Color32::WHITE };
    visuals.selection.bg_fill = theme.primary.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, theme.primary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, theme.dim);
    visuals.widgets.inactive.weak_bg_fill = theme.c3;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.weak_bg_fill = theme.c4;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.active.weak_bg_fill = theme.c4;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.window_corner_radius = CornerRadius::same(10);
    style.visuals = visuals;
    ctx.set_global_style(style);
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
}

fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width();
    let stroke = Stroke::new(1.4, color);
    match icon {
        Icon::Speaker => {
            let p = painter;
            let tri = vec![
                c + Vec2::new(-s * 0.30, -s * 0.16),
                c + Vec2::new(-s * 0.10, -s * 0.16),
                c + Vec2::new(0.06 * s, -s * 0.32),
                c + Vec2::new(0.06 * s, s * 0.32),
                c + Vec2::new(-s * 0.10, s * 0.16),
                c + Vec2::new(-s * 0.30, s * 0.16),
            ];
            p.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
            for (radius, width) in [(0.24f32, 1.2f32), (0.38f32, 1.2f32)] {
                let mut pts = Vec::new();
                for i in 0..12 {
                    let a = -0.7 + (i as f32 / 11.0) * 1.4;
                    pts.push(c + Vec2::new(a.cos() * s * radius + s * 0.06, a.sin() * s * radius));
                }
                painter.add(egui::Shape::line(pts, Stroke::new(width, color)));
            }
        }
        Icon::Copy => {
            let back =
                Rect::from_center_size(c + Vec2::new(-s * 0.10, -s * 0.10), Vec2::splat(s * 0.46));
            let front =
                Rect::from_center_size(c + Vec2::new(s * 0.10, s * 0.10), Vec2::splat(s * 0.46));
            painter.rect_stroke(
                back,
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(front, CornerRadius::same(2), color);
        }
        Icon::Newline => {
            let pts = vec![
                c + Vec2::new(-s * 0.3, s * 0.1),
                c + Vec2::new(s * 0.2, s * 0.1),
                c + Vec2::new(s * 0.2, -s * 0.2),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(s * 0.05, -s * 0.05),
                    c + Vec2::new(s * 0.2, -s * 0.2),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(s * 0.2, -s * 0.2),
                    c + Vec2::new(s * 0.35, -s * 0.05),
                ],
                stroke,
            ));
        }
        Icon::Clear | Icon::Close => {
            if icon == Icon::Close {
                painter.circle_stroke(c, s * 0.42, stroke);
            }
            let d = s * 0.16;
            painter.add(egui::Shape::line(
                vec![c + Vec2::new(-d, -d), c + Vec2::new(d, d)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![c + Vec2::new(d, -d), c + Vec2::new(-d, d)],
                stroke,
            ));
        }
        Icon::Pin => {
            let head = Rect::from_center_size(
                c + Vec2::new(0.0, -s * 0.12),
                Vec2::new(s * 0.34, s * 0.22),
            );
            painter.rect_filled(head, CornerRadius::same(3), color);
            painter.add(egui::Shape::line(
                vec![c + Vec2::new(0.0, s * 0.0), c + Vec2::new(0.0, s * 0.38)],
                Stroke::new(1.6, color),
            ));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-s * 0.20, s * 0.05),
                    c + Vec2::new(s * 0.20, s * 0.05),
                    c + Vec2::new(0.0, s * 0.22),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Swap => {
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-s * 0.32, -s * 0.1),
                    c + Vec2::new(s * 0.30, -s * 0.1),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(s * 0.34, s * 0.1),
                    c + Vec2::new(-s * 0.28, s * 0.1),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(s * 0.18, -s * 0.22),
                    c + Vec2::new(s * 0.32, -s * 0.1),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(s * 0.18, s * 0.02),
                    c + Vec2::new(s * 0.32, -s * 0.1),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-s * 0.16, s * 0.22),
                    c + Vec2::new(-s * 0.30, s * 0.1),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-s * 0.16, -s * 0.02),
                    c + Vec2::new(-s * 0.30, s * 0.1),
                ],
                stroke,
            ));
        }
        Icon::ChevronDown | Icon::ChevronUp => {
            let up = icon == Icon::ChevronUp;
            let y = if up { s * 0.1 } else { -s * 0.1 };
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-s * 0.24, y),
                    c + Vec2::new(0.0, y - s * 0.18),
                    c + Vec2::new(s * 0.24, y),
                ],
                stroke,
            ));
        }
        Icon::Gear => {
            painter.circle_stroke(c, s * 0.18, stroke);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                painter.add(egui::Shape::line(
                    vec![
                        c + Vec2::new(a.cos() * s * 0.22, a.sin() * s * 0.22),
                        c + Vec2::new(a.cos() * s * 0.38, a.sin() * s * 0.38),
                    ],
                    Stroke::new(2.0, color),
                ));
            }
        }
        Icon::Camera => {
            let body = Rect::from_center_size(c, Vec2::new(s * 0.72, s * 0.5));
            painter.rect_stroke(
                body,
                CornerRadius::same(3),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.circle_stroke(c + Vec2::new(0.0, s * 0.02), s * 0.13, stroke);
            painter.rect_filled(
                Rect::from_center_size(
                    c + Vec2::new(-s * 0.18, -s * 0.25),
                    Vec2::new(s * 0.2, s * 0.08),
                ),
                CornerRadius::same(1),
                color,
            );
        }
        Icon::Clipboard => {
            let body =
                Rect::from_center_size(c + Vec2::new(0.0, s * 0.04), Vec2::new(s * 0.5, s * 0.62));
            painter.rect_stroke(
                body,
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(0.0, -s * 0.3), Vec2::new(s * 0.28, s * 0.12)),
                CornerRadius::same(2),
                color,
            );
        }
        Icon::Bookmark => {
            let pts = vec![
                c + Vec2::new(-s * 0.2, -s * 0.3),
                c + Vec2::new(s * 0.2, -s * 0.3),
                c + Vec2::new(s * 0.2, s * 0.32),
                c + Vec2::new(0.0, s * 0.14),
                c + Vec2::new(-s * 0.2, s * 0.32),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::ArrowLeft => {
            painter.add(egui::Shape::line(
                vec![c + Vec2::new(-s * 0.3, 0.0), c + Vec2::new(s * 0.3, 0.0)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-s * 0.3, 0.0),
                    c + Vec2::new(-s * 0.1, -s * 0.18),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-s * 0.3, 0.0),
                    c + Vec2::new(-s * 0.1, s * 0.18),
                ],
                stroke,
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// niri window position (Linux)
// ---------------------------------------------------------------------------

/// `niri msg --json <cmd>` as parsed JSON; `None` when niri is not running.
#[cfg(target_os = "linux")]
fn niri_json(command: &str) -> Option<serde_json::Value> {
    let out = std::process::Command::new("niri")
        .args(["msg", "--json", command])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// Workspace id → the logical screen origin of its output, cached for 30 s.
#[cfg(target_os = "linux")]
fn niri_workspace_origins() -> Vec<(i64, f64, f64)> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<Option<(Instant, Vec<(i64, f64, f64)>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let Ok(mut slot) = cache.lock() else {
        return Vec::new();
    };
    let fresh = slot
        .as_ref()
        .map(|(at, _)| at.elapsed() < Duration::from_secs(30))
        .unwrap_or(false);
    if !fresh {
        let mut list = Vec::new();
        if let (Some(workspaces), Some(outputs)) =
            (niri_json("workspaces"), niri_json("outputs"))
        {
            let mut origins = std::collections::HashMap::new();
            if let Some(map) = outputs.as_object() {
                for (name, info) in map {
                    if let Some(logical) = info.get("logical") {
                        let x = logical.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let y = logical.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        origins.insert(name.clone(), (x, y));
                    }
                }
            }
            if let Some(items) = workspaces.as_array() {
                for ws in items {
                    let id = ws.get("id").and_then(|v| v.as_i64()).unwrap_or(-1);
                    let output = ws.get("output").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some((x, y)) = origins.get(output) {
                        list.push((id, *x, *y));
                    }
                }
            }
        }
        *slot = Some((Instant::now(), list));
    }
    slot.as_ref().map(|(_, list)| list.clone()).unwrap_or_default()
}

/// The translation window's real position on the output layout.  winit's
/// XWayland backend reports every deferred window at (0,0), so the position is
/// read from niri; `None` falls back to the local rect (single output at 0,0).
#[cfg(target_os = "linux")]
fn niri_window_rect(w: f64, h: f64) -> Option<crate::clickguard::Rect> {
    let windows = niri_json("windows")?;
    let items = windows.as_array()?;
    // `w`/`h` are egui's zoomed logical size and the compositor's size can differ
    // when the interface zoom is not 100 % (measured here: 549 x 690 reported by
    // the app, 604 x 759 by niri at 110 %).  Exact pixel matching therefore never
    // found the window and the guard covered it.
    //
    // The window that owns the hole is the focused `pot-rs` window: the guard is
    // only armed while the popup is on screen, and the popup is the only focused
    // pot-rs window then.  If niri reports no focused one, only a size very close
    // to the requested one is accepted; the hidden settings window (800 x 600)
    // must never become the hole.
    let mut focused_rect: Option<(f64, f64, f64, f64, i64)> = None;
    let mut fallback: Option<(f64, f64, f64, f64, i64)> = None;
    let mut best = f64::MAX;
    for win in items {
        if win.get("app_id").and_then(|v| v.as_str()) != Some("pot-rs") {
            continue;
        }
        let Some(size) = win.pointer("/layout/window_size").and_then(|v| v.as_array()) else {
            continue;
        };
        let Some(sw) = size.first().and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(sh) = size.get(1).and_then(|v| v.as_f64()) else {
            continue;
        };
        if sw < 1.0 || sh < 1.0 {
            continue;
        }
        let Some(pos) = win
            .pointer("/layout/tile_pos_in_workspace_view")
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        let Some(px) = pos.first().and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(py) = pos.get(1).and_then(|v| v.as_f64()) else {
            continue;
        };
        let focused = win
            .get("is_focused")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let workspace = win
            .get("workspace_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(-1);
        if focused {
            focused_rect = Some((px, py, sw, sh, workspace));
            break;
        }
        let score = (sw / w.max(1.0) - 1.0).abs() + (sh / h.max(1.0) - 1.0).abs();
        if score < best {
            best = score;
            fallback = Some((px, py, sw, sh, workspace));
        }
    }
    let (px, py, sw, sh, workspace) = focused_rect.or_else(|| {
        if best <= 0.25 {
            fallback
        } else {
            // No window close enough in size: better to keep the guard off than
            // to put its hole in the wrong place and swallow clicks meant for
            // the app.
            None
        }
    })?;
    let origin = niri_workspace_origins()
        .into_iter()
        .find(|(id, ..)| *id == workspace)
        .map(|(_, x, y)| (x, y))
        .unwrap_or((0.0, 0.0));
    Some(crate::clickguard::Rect {
        x: origin.0 + px,
        y: origin.1 + py,
        w: sw,
        h: sh,
    })
}
