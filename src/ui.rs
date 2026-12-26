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
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

static CURRENT_DARK: AtomicBool = AtomicBool::new(true);
static CURRENT_FONT_SIZE: AtomicU32 = AtomicU32::new(16.0f32.to_bits());

pub(super) fn is_dark_mode() -> bool {
    CURRENT_DARK.load(Ordering::Relaxed)
}

/// Scales a design-time UI font size (based on 16 px) by the current app font
/// size setting, so every custom-painted label follows the font-size control.
pub(super) fn fs(size: f32) -> f32 {
    let base = f32::from_bits(CURRENT_FONT_SIZE.load(Ordering::Relaxed));
    size * (base / 16.0)
}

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
    /// Debounce timestamp for writing history.json after a burst of results.
    history_save_at: Option<Instant>,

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

    shot: Shot,
    neo: neo::NeoState,
    applied_font_size: f32,
    applied_ui_fonts: Vec<String>,
    applied_source_fonts: Vec<String>,
    applied_target_fonts: Vec<String>,
    applied_font_weight: String,
    applied_source_weight: String,
    applied_target_weight: String,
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
            cfg.app_theme = match std::env::var("POT_SHOT_THEME").as_deref() {
                Ok("light") => "light".into(),
                _ => "dark".into(),
            };
            // The saved picture is the original's 800x600 drawing at 100 %; the
            // person's zoom setting would enlarge every row and make the picture
            // incomparable with the reference. POT_SHOT_UI_SCALE lets the layout
            // tests exercise the zoomed pages without touching real config.
            cfg.app_ui_scale = std::env::var("POT_SHOT_UI_SCALE")
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(100.0)
                .clamp(80.0, 150.0);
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
        let (ui_fonts, source_fonts, target_fonts) = effective_font_stacks(&cfg);
        ensure_fonts(
            &cc.egui_ctx,
            &ui_fonts,
            &source_fonts,
            &target_fonts,
            &cfg.app_font_weight,
            &cfg.translate_source_font_weight,
            &cfg.translate_target_font_weight,
        );
        apply_style(&cc.egui_ctx, dark, cfg.app_font_size);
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
            history_save_at: None,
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
            shot,
            neo: neo::NeoState::default(),
            applied_font_size: 16.0,
            applied_ui_fonts: Vec::new(),
            applied_source_fonts: Vec::new(),
            applied_target_fonts: Vec::new(),
            applied_font_weight: String::new(),
            applied_source_weight: String::new(),
            applied_target_weight: String::new(),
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
        let (ui_fonts, source_fonts, target_fonts) = effective_font_stacks(&app.cfg);
        app.applied_ui_fonts = ui_fonts;
        app.applied_source_fonts = source_fonts;
        app.applied_target_fonts = target_fonts;
        app.applied_font_weight = app.cfg.app_font_weight.clone();
        app.applied_source_weight = app.cfg.translate_source_font_weight.clone();
        app.applied_target_weight = app.cfg.translate_target_font_weight.clone();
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
        let cfg = Arc::new(self.cfg.clone());
        for engine_key in self.cfg.translate_engines.clone() {
            let tx = self.tx.clone();
            let text = text.clone();
            let from = from.clone();
            let target = target.clone();
            let detected = detected.clone();
            let cfg = Arc::clone(&cfg);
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
                self.history_save_at =
                    Some(Instant::now() + Duration::from_millis(400));
                ctx.request_repaint_after(Duration::from_millis(400));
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
        self.flush_history_now();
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

    fn flush_history_if_due(&mut self, ctx: &egui::Context) {
        let Some(at) = self.history_save_at else {
            return;
        };
        let now = Instant::now();
        if now >= at {
            self.history_save_at = None;
            crate::config::save_history(&self.history);
        } else {
            ctx.request_repaint_after(at - now);
        }
    }

    fn flush_history_now(&mut self) {
        if self.history_save_at.take().is_some() {
            crate::config::save_history(&self.history);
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
        let previous_dark = self.dark;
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
        }
        let (ui_fonts, source_fonts, target_fonts) = effective_font_stacks(&self.cfg);
        let fonts_changed = ui_fonts != self.applied_ui_fonts
            || source_fonts != self.applied_source_fonts
            || target_fonts != self.applied_target_fonts
            || self.cfg.app_font_weight != self.applied_font_weight
            || self.cfg.translate_source_font_weight != self.applied_source_weight
            || self.cfg.translate_target_font_weight != self.applied_target_weight;
        let size_changed = (self.cfg.app_font_size - self.applied_font_size).abs() > f32::EPSILON;
        if fonts_changed {
            self.applied_ui_fonts = ui_fonts;
            self.applied_source_fonts = source_fonts;
            self.applied_target_fonts = target_fonts;
            self.applied_font_weight = self.cfg.app_font_weight.clone();
            self.applied_source_weight = self.cfg.translate_source_font_weight.clone();
            self.applied_target_weight = self.cfg.translate_target_font_weight.clone();
            ensure_fonts(
                ctx,
                &self.applied_ui_fonts,
                &self.applied_source_fonts,
                &self.applied_target_fonts,
                &self.cfg.app_font_weight,
                &self.cfg.translate_source_font_weight,
                &self.cfg.translate_target_font_weight,
            );
        }
        if dark != previous_dark || fonts_changed || size_changed {
            self.applied_font_size = self.cfg.app_font_size;
            // Reapplying the style only updates colours and text sizes; the
            // font files are not read again for a theme or font-size change.
            apply_style(ctx, self.dark, self.cfg.app_font_size);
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
            FontId::proportional(fs(9.0)),
            self.theme.primary_fg,
        );
        ui.painter().text(
            irect.center() + Vec2::new(3.0, 5.0),
            Align2::CENTER_CENTER,
            "文",
            FontId::proportional(fs(9.0)),
            self.theme.primary_fg,
        );
        ui.painter().text(
            rect.left_center() + Vec2::new(32.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(fs(14.0)),
            self.theme.primary_fg,
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn chip(&self, ui: &mut Ui, text: &str) {
        let font = FontId::proportional(fs(11.0));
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
                    ui.label(RichText::new(self.tr("Settings", "设置")).size(fs(15.0)).color(t.fg));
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
            .selected_text(RichText::new(lang::lang_name(&current, ui_zh)).size(fs(14.0)))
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
                    FontId::proportional(fs(11.0)),
                    Color32::WHITE,
                );
                ui.painter().text(
                    rect.left_center() + Vec2::new(34.0, 0.0),
                    Align2::LEFT_CENTER,
                    &service_name,
                    FontId::proportional(fs(14.0)),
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
                                                .size(fs(13.0))
                                                .color(t.dim),
                                        );
                                    });
                                }
                                Status::Done(text) => {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(text.as_str())
                                                .size(self.cfg.translate_target_font_size.clamp(8.0, 48.0))
                                                .family(target_font_family())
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
                                                .size(fs(13.0))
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
                                        self.history_save_at =
                                            Some(Instant::now() + Duration::from_millis(400));
                                        ui.ctx().request_repaint_after(
                                            Duration::from_millis(400),
                                        );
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
                            ui.label(RichText::new(hint).size(fs(13.0)).color(t.dim));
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
        let font_size = self.cfg.translate_source_font_size.clamp(8.0, 48.0);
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
                        let hint = RichText::new(self.tr("Type text…", "输入文本…"))
                            .size(font_size)
                            .family(source_font_family());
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
                                .font(FontId::new(font_size, source_font_family()))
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
                            ui.label(RichText::new(text).size(fs(12.0)).color(self.theme.fg));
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
        self.flush_history_if_due(ctx);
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

/// Cached option list for the font pickers; avoids cloning every installed font
/// name twice on each settings frame.
fn font_options() -> &'static Vec<(String, String)> {
    static OPTIONS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    OPTIONS.get_or_init(|| {
        let mut options = vec![("default".to_string(), "默认".to_string())];
        options.extend(font_families().iter().map(|f| (f.clone(), f.clone())));
        options
    })
}

fn installed_family(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    font_families()
        .iter()
        .find(|family| family.to_lowercase() == lower)
        .cloned()
}

fn fc_match_family(spec: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let out = std::process::Command::new("fc-match")
            .args(["--format", "%{family}", spec])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let family = text.lines().next()?.split(',').next()?.trim();
        if family.is_empty() {
            None
        } else {
            Some(family.to_string())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = spec;
        None
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct BaseFonts {
    pub english: Option<String>,
    pub localized: Option<String>,
    pub math: Option<String>,
}

/// Detects the machine's base Latin, localized (zh-CN) and math fonts once.
pub(super) fn base_fonts() -> &'static BaseFonts {
    static BASE: std::sync::OnceLock<BaseFonts> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        let mut result = BaseFonts::default();
        result.english = fc_match_family("sans-serif:lang=en").or_else(|| {
            ["Noto Sans", "DejaVu Sans", "Liberation Sans", "Arial"]
                .iter()
                .find_map(|name| installed_family(name))
        });
        for candidate in [
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "Sarasa UI K",
            "Sarasa UI SC",
            "WenQuanYi Zen Hei",
            "WenQuanYi Micro Hei",
        ] {
            if let Some(family) = installed_family(candidate) {
                result.localized = Some(family);
                break;
            }
        }
        if result.localized.is_none() {
            result.localized = fc_match_family("sans-serif:lang=zh-cn");
        }
        for candidate in [
            "Latin Modern Math",
            "STIX Two Math",
            "XITS Math",
            "Noto Sans Math",
            "DejaVu Math TeX Gyre",
            "Libertinus Math",
            "Asana Math",
            "TeX Gyre Termes Math",
            "Cambria Math",
        ] {
            if let Some(family) = installed_family(candidate) {
                result.math = Some(family);
                break;
            }
        }
        if result.math.is_none() {
            result.math = font_families()
                .iter()
                .find(|family| family.to_lowercase().contains("math"))
                .cloned();
        }
        result
    })
}

/// (role key, display label, detected family) for the built-in base fonts.
pub(super) fn base_font_entries() -> Vec<(&'static str, &'static str, String)> {
    let base = base_fonts();
    let mut entries = Vec::new();
    if let Some(family) = &base.english {
        entries.push(("english", "英文", family.clone()));
    }
    if let Some(family) = &base.localized {
        entries.push(("localized", "本地化", family.clone()));
    }
    if let Some(family) = &base.math {
        entries.push(("math", "数学", family.clone()));
    }
    entries
}

fn append_builtin_fonts(mut list: Vec<String>, disabled: &[String]) -> Vec<String> {
    for (role, _, family) in base_font_entries() {
        if disabled.iter().any(|item| item == role) {
            continue;
        }
        if !list.iter().any(|item| item == &family) {
            list.push(family);
        }
    }
    list
}

/// Returns the effective UI / translation-source / translation-target stacks
/// including active built-in base fonts.
pub(super) fn effective_font_stacks(cfg: &Config) -> (Vec<String>, Vec<String>, Vec<String>) {
    let ui = append_builtin_fonts(cfg.app_fonts.clone(), &cfg.disabled_base_fonts);
    if cfg.translate_share_ui_fonts {
        (ui.clone(), ui.clone(), ui)
    } else {
        let source_base = cfg
            .translate_source_fonts
            .clone()
            .unwrap_or_else(|| cfg.app_fonts.clone());
        let target_base = cfg
            .translate_target_fonts
            .clone()
            .unwrap_or_else(|| cfg.app_fonts.clone());
        let source = append_builtin_fonts(source_base, &cfg.disabled_base_fonts);
        let target = append_builtin_fonts(target_base, &cfg.disabled_base_fonts);
        (ui, source, target)
    }
}

/// Resolves a font family and weight to a concrete file and face index with
/// fontconfig. The index matters for collections such as Noto Sans CJK TTC.
fn font_face(family: &str, weight: &str) -> Option<(PathBuf, u32)> {
    if family.is_empty() || family == "default" {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        let spec = if weight == "regular" {
            family.to_string()
        } else {
            format!(
                "{family}:weight={}",
                if weight == "bold" { "bold" } else { "medium" }
            )
        };
        let out = std::process::Command::new("fc-match")
            .args(["--format", "%{file}\n%{index}", &spec])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        let path = PathBuf::from(lines.next()?.trim());
        if !path.exists() {
            return None;
        }
        let index = lines
            .next()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or(0);
        return Some((path, index));
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (family, weight);
        None
    }
}

const SOURCE_FONT_FAMILY: &str = "pot-source";
const TARGET_FONT_FAMILY: &str = "pot-target";

fn source_font_family() -> FontFamily {
    FontFamily::Name(SOURCE_FONT_FAMILY.into())
}

fn target_font_family() -> FontFamily {
    FontFamily::Name(TARGET_FONT_FAMILY.into())
}

fn normalize_weight(weight: &str) -> &'static str {
    match weight {
        "bold" => "bold",
        "medium" => "medium",
        _ => "regular",
    }
}

struct CachedFontDefinitions {
    key: (String, String, String, String, String, String),
    defs: FontDefinitions,
}

static FONT_CACHE: std::sync::OnceLock<Mutex<Option<CachedFontDefinitions>>> =
    std::sync::OnceLock::new();

/// Loads the font files only when a font list or one of the weights changes.
/// Theme and font-size changes call `apply_style` instead, so they never re-read
/// large TTC files (Sarasa SuperTTC is ~793 MB on this machine).
fn ensure_fonts(
    ctx: &egui::Context,
    ui_fonts: &[String],
    source_fonts: &[String],
    target_fonts: &[String],
    ui_weight: &str,
    source_weight: &str,
    target_weight: &str,
) {
    let key = (
        ui_fonts.join("\u{1f}"),
        source_fonts.join("\u{1f}"),
        target_fonts.join("\u{1f}"),
        normalize_weight(ui_weight).to_string(),
        normalize_weight(source_weight).to_string(),
        normalize_weight(target_weight).to_string(),
    );
    let cache = FONT_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut slot) = cache.lock() {
        if let Some(cached) = slot.as_ref() {
            if cached.key == key {
                ctx.set_fonts(cached.defs.clone());
                return;
            }
        }
        let defs = load_font_definitions(
            ui_fonts,
            source_fonts,
            target_fonts,
            &key.3,
            &key.4,
            &key.5,
        );
        ctx.set_fonts(defs.clone());
        *slot = Some(CachedFontDefinitions { key, defs });
    } else {
        ctx.set_fonts(load_font_definitions(
            ui_fonts,
            source_fonts,
            target_fonts,
            normalize_weight(ui_weight),
            normalize_weight(source_weight),
            normalize_weight(target_weight),
        ));
    }
}

/// Maps a font file read-only and keeps the mapping for the process lifetime.
/// The font stack can point at large collections (Sarasa SuperTTC is ~793 MB);
/// reading such a file into a `Vec` costs its full size in anonymous memory,
/// while a mapping only faults in the tables and glyphs actually used.
fn font_bytes(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, &'static [u8]>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().ok()?;
    if let Some(bytes) = map.get(path) {
        return Some(*bytes);
    }
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() == 0 {
        return None;
    }
    // SAFETY: the file is opened read-only and the mapping lives for the whole
    // process; the font files are not modified while the app runs.
    let mmap = unsafe { memmap2::Mmap::map(&file).ok()? };
    let bytes: &'static [u8] = &*Box::leak(Box::new(mmap));
    map.insert(path.to_path_buf(), bytes);
    Some(bytes)
}

fn ensure_font_key(
    fonts: &mut FontDefinitions,
    cache: &mut HashMap<(PathBuf, u32), String>,
    path: &std::path::Path,
    index: u32,
) -> Option<String> {
    let cache_key = (path.to_path_buf(), index);
    if let Some(key) = cache.get(&cache_key) {
        return Some(key.clone());
    }
    let mut data = FontData::from_static(font_bytes(path)?);
    data.index = index;
    let key = format!("pot_font_{}", fonts.font_data.len());
    fonts.font_data.insert(key.clone(), Arc::new(data));
    cache.insert(cache_key, key.clone());
    Some(key)
}

fn push_unique(list: &mut Vec<String>, key: String) {
    if !list.contains(&key) {
        list.push(key);
    }
}

/// Resolves an ordered font-family priority stack for one weight.
fn load_font_keys(
    fonts: &mut FontDefinitions,
    cache: &mut HashMap<(PathBuf, u32), String>,
    families: &[String],
    weight: &str,
) -> Vec<String> {
    let mut keys = Vec::new();
    for family in families {
        let family = family.trim();
        if family.is_empty() || family == "default" {
            continue;
        }
        if let Some((path, index)) = font_face(family, weight) {
            if let Some(key) = ensure_font_key(fonts, cache, &path, index) {
                push_unique(&mut keys, key);
            }
        }
    }
    keys
}

fn compose_family(base: &[String], keys: &[String]) -> Vec<String> {
    let mut list = keys.to_vec();
    list.extend(base.iter().cloned());
    list
}

fn load_font_definitions(
    ui_fonts: &[String],
    source_fonts: &[String],
    target_fonts: &[String],
    ui_weight: &str,
    source_weight: &str,
    target_weight: &str,
) -> FontDefinitions {
    let ui_weight = normalize_weight(ui_weight);
    let source_weight = normalize_weight(source_weight);
    let target_weight = normalize_weight(target_weight);
    let mut fonts = FontDefinitions::default();
    let base_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let base_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let mut file_cache: HashMap<(PathBuf, u32), String> = HashMap::new();
    let ui_keys = load_font_keys(&mut fonts, &mut file_cache, ui_fonts, ui_weight);
    let source_keys = load_font_keys(&mut fonts, &mut file_cache, source_fonts, source_weight);
    let target_keys = load_font_keys(&mut fonts, &mut file_cache, target_fonts, target_weight);

    fonts.families.insert(
        FontFamily::Proportional,
        compose_family(&base_prop, &ui_keys),
    );
    fonts.families.insert(
        FontFamily::Monospace,
        compose_family(&base_mono, &ui_keys),
    );
    fonts.families.insert(
        FontFamily::Name(SOURCE_FONT_FAMILY.into()),
        compose_family(&base_prop, &source_keys),
    );
    fonts.families.insert(
        FontFamily::Name(TARGET_FONT_FAMILY.into()),
        compose_family(&base_prop, &target_keys),
    );
    fonts
}

fn apply_style(ctx: &egui::Context, dark: bool, font_size: f32) {
    CURRENT_DARK.store(dark, Ordering::Relaxed);
    CURRENT_FONT_SIZE.store(font_size.to_bits(), Ordering::Relaxed);
    let mut style = (*ctx.global_style()).clone();
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(font_size, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(font_size, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(fs(11.0), FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(fs(22.0), FontFamily::Proportional),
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
    // Switch the active theme first: set_global_style writes only the currently
    // active theme's style, so doing this in the opposite order made the new
    // theme fall back to egui's default visuals on the next frame.
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_global_style(style);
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

