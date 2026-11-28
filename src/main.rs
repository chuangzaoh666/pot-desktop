mod config;
mod backup;
#[cfg(target_os = "linux")]
mod clickguard;
mod engine;
mod lang;
mod mechanics;
mod ocr;
mod plugin;
mod selection;
mod server;
mod tray;
mod tts;
mod ui;

use config::Config;
use std::path::PathBuf;

const HELP: &str = "pot-rust - cross-platform translator (Rust rebuild)

Usage:
  pot_translate                     Open the translation window (or a running copy)
  pot_translate --hidden            Start in the tray without showing the window
  pot_translate --screenshot FILE   Draw the window, save a PNG to FILE and exit
  pot_translate --translate TEXT    Translate TEXT in the terminal and exit
  pot_translate --selection         Print the current selection and how it was read
  pot_translate --selection --copy  Read the selection, trying a simulated Ctrl+C last
  pot_translate --speak TEXT        Speak TEXT with text-to-speech
  pot_translate --install-plugin F  Install a .potext plugin from the original (repeatable)
  pot_translate --remove-plugin N   Remove an installed plugin by folder name
  pot_translate --list-plugins      Print the installed plugins
  pot_translate --plugin-translate NAME TEXT
                                    Translate with one installed plugin and exit
  pot_translate --plugin-recognize NAME IMAGE
                                    Read text from IMAGE with one installed plugin
  pot_translate --plugin-tts NAME TEXT FILE
                                    Save the speech one installed plugin returns
  pot_translate --backup            Save config, history and plugins as a zip and exit
  pot_translate --restore FILE      Restore config, history and plugins from a backup zip
  pot_translate --list-languages    Print the supported language codes
  pot_translate --mechanics-check   Print the measured rules from the original as JSON
  pot_translate --version
  pot_translate --help

Plugins are the original's .potext files: unzip them into
<config>/com.pot-app.desktop/plugins/<translate|recognize|tts>/<name>, or use
--install-plugin / Settings > Service > Plugins. Their main.js runs in a small
JavaScript sandbox and gets the same utils the original gives it.

The app keeps running in the tray; closing the window only hides it.
Shortcuts are external calls to http://127.0.0.1:60828:
  /selection_translate  /input_translate  /ocr_recognize  /ocr_translate
  /config  /show  and POST /translate with the text as the body
(port and commands are listed in Settings > General > Local call server).";

fn main() {
    let mut args = std::env::args().skip(1);
    let mut screenshot: Option<PathBuf> = None;
    let mut translate_text: Option<String> = None;
    let mut list_languages = false;
    let mut mechanics_check = false;
    let mut speak_text: Option<String> = None;
    let mut hidden = false;
    let mut backup_now = false;
    let mut restore_path: Option<PathBuf> = None;
    let mut install_plugins: Vec<PathBuf> = Vec::new();
    let mut remove_plugin: Option<String> = None;
    let mut list_plugins = false;
    let mut plugin_translate: Option<(String, String)> = None;
    let mut plugin_recognize: Option<(String, PathBuf)> = None;
    let mut plugin_tts: Option<(String, String, PathBuf)> = None;
    let mut selection_now = false;
    let mut selection_copy = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--hidden" => hidden = true,
            "--selection" => selection_now = true,
            "--copy" => selection_copy = true,
            "--backup" => backup_now = true,
            "--install-plugin" => {
                let Some(path) = args.next() else {
                    eprintln!("error: --install-plugin needs a .potext file");
                    std::process::exit(2);
                };
                install_plugins.push(PathBuf::from(path));
            }
            "--remove-plugin" => {
                let Some(name) = args.next() else {
                    eprintln!("error: --remove-plugin needs a plugin folder name");
                    std::process::exit(2);
                };
                remove_plugin = Some(name);
            }
            "--list-plugins" => list_plugins = true,
            "--plugin-translate" => {
                let (Some(name), Some(text)) = (args.next(), args.next()) else {
                    eprintln!("error: --plugin-translate needs a plugin name and some text");
                    std::process::exit(2);
                };
                plugin_translate = Some((name, text));
            }
            "--plugin-recognize" => {
                let (Some(name), Some(path)) = (args.next(), args.next()) else {
                    eprintln!("error: --plugin-recognize needs a plugin name and an image file");
                    std::process::exit(2);
                };
                plugin_recognize = Some((name, PathBuf::from(path)));
            }
            "--plugin-tts" => {
                let (Some(name), Some(text), Some(path)) = (args.next(), args.next(), args.next())
                else {
                    eprintln!("error: --plugin-tts needs a plugin name, some text and an output file");
                    std::process::exit(2);
                };
                plugin_tts = Some((name, text, PathBuf::from(path)));
            }
            "--restore" => {
                let Some(path) = args.next() else {
                    eprintln!("error: --restore needs a backup file");
                    std::process::exit(2);
                };
                restore_path = Some(PathBuf::from(path));
            }
            "--screenshot" => {
                let Some(path) = args.next() else {
                    eprintln!("error: --screenshot needs a file path");
                    std::process::exit(2);
                };
                screenshot = Some(PathBuf::from(path));
            }
            "--translate" => {
                let Some(text) = args.next() else {
                    eprintln!("error: --translate needs some text");
                    std::process::exit(2);
                };
                translate_text = Some(text);
            }
            "--list-languages" => list_languages = true,
            "--mechanics-check" => mechanics_check = true,
            "--speak" => {
                let Some(text) = args.next() else {
                    eprintln!("error: --speak needs some text");
                    std::process::exit(2);
                };
                speak_text = Some(text);
            }
            "--version" | "-V" => {
                println!("pot-rust {}", config::APP_VERSION);
                return;
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return;
            }
            other => {
                // Text given without a flag is treated like the local call API.
                if other.starts_with('-') {
                    eprintln!("error: unknown option {other}\n\n{HELP}");
                    std::process::exit(2);
                }
                translate_text = Some(other.to_string());
            }
        }
    }

    if list_languages {
        for l in lang::LANGUAGES {
            println!("{}\t{}\t{}", l.code, l.en, l.zh);
        }
        return;
    }

    if mechanics_check {
        match serde_json::to_string_pretty(&mechanics::report()) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if list_plugins {
        let plugins = plugin::installed();
        if plugins.is_empty() {
            println!("No plugins installed in {}", plugin::folder_text());
        }
        for p in plugins {
            let languages = if p.info.language.is_empty() {
                "-".to_string()
            } else {
                let mut codes: Vec<&String> = p.info.language.keys().collect();
                codes.sort();
                codes
                    .iter()
                    .map(|c| c.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            println!(
                "{}\t{}\t{}\t{}\t{}",
                p.kind,
                p.name,
                p.title(),
                p.info.homepage,
                languages
            );
        }
        return;
    }

    if !install_plugins.is_empty() {
        match plugin::install(&install_plugins) {
            Ok(count) => println!("Installed {count} plugins"),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(name) = remove_plugin {
        let plugin = plugin::installed().into_iter().find(|p| {
            p.name == name || p.name == plugin::service_name(&name)
        });
        let Some(plugin) = plugin else {
            eprintln!("error: {name} is not installed");
            std::process::exit(1);
        };
        match plugin::remove(&plugin.kind, &plugin.name) {
            Ok(()) => println!("Removed {}", plugin.name),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some((name, text, path)) = plugin_tts {
        let cfg = Config::load();
        let language = cfg.translate_target_language.clone();
        match plugin::tts(&name, &text, &language, &cfg) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(&path, &bytes) {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
                println!("{} ({} bytes)", path.display(), bytes.len());
                return;
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }

    if let Some((name, image)) = plugin_recognize {
        let cfg = Config::load();
        let language = cfg.recognize_language.clone();
        match plugin::recognize(&name, &image, &language, &cfg) {
            Ok(value) => {
                println!("{value}");
                return;
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }

    if let Some((name, text)) = plugin_translate {
        let cfg = Config::load();
        let detected = lang::detect(&text);
        let from = if cfg.translate_source_language == "auto" {
            "auto".to_string()
        } else {
            cfg.translate_source_language.clone()
        };
        let to = cfg.translate_target_language.clone();
        match plugin::translate(&name, &text, &from, &to, &detected, &cfg) {
            Ok(value) => {
                println!("{value}");
                return;
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }

    if backup_now {
        match backup::create() {
            Ok(path) => println!("{}", path.display()),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(path) = restore_path {
        match backup::restore(&path) {
            Ok(files) => println!("restored {}", files.join(", ")),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if selection_now {
        let (text, report) = selection::read_text(selection_copy);
        println!("{}", report.json());
        if text.is_empty() {
            eprintln!("error: no selected text could be read");
            std::process::exit(1);
        }
        println!("\n{}", text);
        return;
    }

    if let Some(text) = translate_text {
        std::process::exit(translate_cli(&text));
    }

    if let Some(text) = speak_text {
        let cfg = Config::load();
        let lang = cfg.translate_target_language.clone();
        match tts::fetch_audio(&text, &lang, &cfg).and_then(|b| tts::play_audio(&b)) {
            Ok(path) => {
                println!("{}", path.display());
                return;
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }

    let cfg = Config::load();
    if screenshot.is_some() {
        // The saved picture is the only output: demo services and window
        // overrides must not be written into the person's config.json.
        // SAFETY: called before any thread or window exists.
        unsafe { std::env::set_var("POT_NO_SAVE", "1") };
    }
    // The local server port doubles as the single-instance lock: the copy that
    // binds it owns the tray icon and the shortcuts. A second copy (two autostart
    // entries firing together, or an icon click while the app runs) exits here, or
    // asks the running copy to open Settings first.
    // A tray "restart" starts the new copy while this one is still closing; the
    // environment flag makes the new copy wait for the port to be released.
    if std::env::var_os("POT_RESTART_WAIT").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    let mut server_listener = None;
    if screenshot.is_none() {
        use std::net::{TcpListener, TcpStream};
        let addr = ("127.0.0.1", cfg.server_port);
        match TcpListener::bind(addr) {
            Ok(listener) => server_listener = Some(listener),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                // Another copy holds the port. It may still be starting up, so the
                // window is only skipped once that copy answers.
                use std::io::Write;
                for _ in 0..60 {
                    if let Ok(mut stream) = TcpStream::connect(addr) {
                        if !hidden {
                            let _ = stream
                                .write_all(b"GET /config HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
                            let _ = stream.flush();
                        }
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                // An autostart copy stays silent; an icon click reports the clash.
                if !hidden {
                    eprintln!(
                        "error: port {} is in use and its owner does not answer; \
                         change the port in Settings or stop that program",
                        cfg.server_port
                    );
                    std::process::exit(1);
                }
                return;
            }
            // An invalid or privileged port: let the settings page report it.
            Err(_) => {}
        }
    }
    // Without --screenshot the root window is the settings page: starting the app
    // (or clicking its icon again) opens Settings, and the translation window is a
    // separate top-level window created only when it is asked for.
    // The saved-picture mode draws the settings page at the original's 800x600;
    // POT_SHOT_TRANSLATE draws the translation window at 350x420 instead.
    let shot_translate = screenshot.is_some() && std::env::var_os("POT_SHOT_TRANSLATE").is_some();
    // The saved-picture mode always draws the original's logical size: UI scale
    // zooms the content inside the window, never the window itself.
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_resizable(true)
        // This rebuild is named pot-rust in every window title.
        .with_title("pot-rust")
        .with_app_id("pot-rs");
    if screenshot.is_some() {
        let start_size = if shot_translate {
            [mechanics::TRANSLATE_W, mechanics::TRANSLATE_H]
        } else {
            [mechanics::SETTINGS_W, mechanics::SETTINGS_H]
        };
        viewport = viewport
            .with_inner_size(start_size)
            .with_min_inner_size(start_size)
            .with_max_inner_size(start_size)
            .with_transparent(false)
            .with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(eframe::egui::WindowLevel::AlwaysOnBottom);
        }
    } else {
        // `pot::window::config_window` (0x62cc60) sets the settings window to
        // 800x600 logical px with a minimum of 800x400 (f64 pairs at 0x1b36910
        // and 0x1fc70a0, applied at 0x62cd3d and 0x62ccf3). UI scale changes
        // the zoom of the content, not the outer size.
        viewport = viewport
            .with_inner_size([mechanics::SETTINGS_W, mechanics::SETTINGS_H])
            .with_min_inner_size([mechanics::SETTINGS_MIN_W, mechanics::SETTINGS_MIN_H])
            .with_transparent(false);
    }

    // The original is a WebKit app; either renderer is a rebuild choice. OpenGL (glow) needs
    // far less video memory than wgpu and still starts when the GPU is busy. Set POT_WGPU=1
    // to use wgpu instead.
    let renderer = if std::env::var_os("POT_WGPU").is_some() {
        eframe::Renderer::Wgpu
    } else {
        eframe::Renderer::Glow
    };
    // On Linux the NVIDIA GLX driver can refuse a second window surface while a
    // game holds the GPU ("BadAlloc"), which breaks the separate settings and
    // translation windows. Mesa's software GL creates both reliably and is fast
    // enough for this small 2D UI. POT_HARDWARE_GL=1 keeps the driver's GL.
    #[cfg(target_os = "linux")]
    if renderer == eframe::Renderer::Glow && std::env::var_os("POT_HARDWARE_GL").is_none() {
        // SAFETY: called before any window or GL context is created.
        unsafe {
            std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
            if std::env::var_os("__GLX_VENDOR_LIBRARY_NAME").is_none() {
                std::env::set_var("__GLX_VENDOR_LIBRARY_NAME", "mesa");
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer,
        ..Default::default()
    };
    // winit cannot hide or focus windows on native Wayland, and hiding on blur is part of the
    // original's behaviour. The original is an X11 app as well, so use XWayland when it is
    // available. winit 0.30 picks Wayland whenever WAYLAND_DISPLAY is set, so hide it only while
    // the event loop is created, then restore it for screenshot tools and other children.
    // Set POT_NATIVE_WAYLAND=1 to keep the native Wayland backend.
    #[cfg(target_os = "linux")]
    let saved_wayland = if std::env::var_os("DISPLAY").is_some()
        && std::env::var_os("POT_NATIVE_WAYLAND").is_none()
    {
        let value = std::env::var_os("WAYLAND_DISPLAY");
        if value.is_some() {
            // SAFETY: called before any thread is started.
            unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
        }
        value
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    let can_hide = std::env::var_os("DISPLAY").is_some();
    #[cfg(not(target_os = "linux"))]
    let can_hide = true;
    // The saved-picture mode must work while a game holds the GPU (glow then
    // cannot allocate a framebuffer). Software OpenGL draws the same window,
    // and the screenshot needs only a few frames. POT_GPU_SHOT=1 keeps the GPU.
    #[cfg(target_os = "linux")]
    if screenshot.is_some() && std::env::var_os("POT_GPU_SHOT").is_none() {
        // SAFETY: before any window or GL context is created.
        unsafe { std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1") };
    }
    let shot = screenshot.clone();
    let result = eframe::run_native(
        "pot-rust",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "linux")]
            if let Some(value) = saved_wayland {
                // SAFETY: the event loop already picked its backend.
                unsafe { std::env::set_var("WAYLAND_DISPLAY", value) };
            }
            let mut app = ui::PotApp::new(cc, shot, hidden, can_hide, server_listener);
            let tray = app.start_tray();
            Ok(Box::new(ui::PotShell::new(app, tray)))
        }),
    );
    match result {
        Ok(()) => {
            if let Some(path) = screenshot {
                if !path.exists() {
                    eprintln!("error: no screenshot was written to {}", path.display());
                    std::process::exit(1);
                }
            }
        }
        Err(e) => {
            eprintln!("error: could not start the window: {e}");
            std::process::exit(1);
        }
    }
}

fn translate_cli(text: &str) -> i32 {
    let cfg = Config::load();
    let detected = lang::detect(text);
    let mut target = cfg.translate_target_language.clone();
    if cfg.translate_source_language == "auto" && target == detected {
        target = cfg.translate_second_language.clone();
    }
    let from = if cfg.translate_source_language == "auto" {
        "auto"
    } else {
        cfg.translate_source_language.as_str()
    };
    let mut errors = Vec::new();
    for key in &cfg.translate_engines {
        match engine::translate(key, text, from, &target, &detected, &cfg) {
            Ok(value) => {
                println!("{value}");
                return 0;
            }
            Err(e) => errors.push(format!("{key}: {e}")),
        }
    }
    for e in errors {
        eprintln!("{e}");
    }
    eprintln!("error: no service could translate the text");
    1
}
