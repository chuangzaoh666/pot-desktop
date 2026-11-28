//! Values and formulas read from the original program, and a self-check that
//! proves the build really uses them.
//!
//! Every constant names the function and instruction that produced it. The
//! addresses are the inner program's built-in addresses (`usr/bin/pot`, sha256
//! `41e5215c9badee5e40b023db34d9644043d5f9dd54cb82d61340c596d6ee4f19`);
//! Ghidra loads that file at `+0x100000`.
//!
//! `--mechanics-check` runs the pure rules that the same constants feed
//! (server routing, OCR command line, plugin naming, window placement) and
//! prints the measured results, so a value in `MECHANICS.md` is not just a
//! comment next to a literal.

use serde_json::{json, Value};
use std::path::Path;

/// `pot::window::translate_window` `0x62cec0`: default at `0x62d082`
/// (`mov r13d, 0x15e`), written by `config::set` at `0x62d099`.
pub const TRANSLATE_W: f32 = 350.0;
/// `pot::window::translate_window` `0x62cec0`: default at `0x62d0f2`
/// (`mov r14d, 0x1a4`), written by `config::set` at `0x62d109`.
pub const TRANSLATE_H: f32 = 420.0;

/// `pot::window::recognize_window` `0x62e740`: default at `0x62e899`
/// (`mov r12d, 0x320`), written at `0x62e8ab`.
pub const RECOGNIZE_W: f32 = 800.0;
/// `pot::window::recognize_window` `0x62e740`: default at `0x62e91c`
/// (`mov edx, 0x190`), written at `0x62e928`.
pub const RECOGNIZE_H: f32 = 400.0;

/// `pot::window::config_window` `0x62cc60`: minimum pair 800.0/400.0 at
/// `0x1fc70a0`/`0x1fc70a8`, loaded at `0x62ccd3`, applied at `0x62ccf3`.
pub const SETTINGS_MIN_W: f32 = 800.0;
pub const SETTINGS_MIN_H: f32 = 400.0;
/// Same function: inner size 800.0/600.0 at `0x1b36910`/`0x1b36918`, loaded at
/// `0x62cd18`, applied at `0x62cd3d`.
pub const SETTINGS_W: f32 = 800.0;
pub const SETTINGS_H: f32 = 600.0;

/// `pot::window::translate_window` `0x62cec0` reads
/// `translate_window_position` at `0x62d24f`; the absent value is the five
/// bytes `mouse` built at `0x62d298`.
pub const POSITION_MOUSE: &str = "mouse";

/// `pot::server::start_server` `0x343a00`: absent `server_port` is written as
/// `0xed9c` at `0x343a40`.
pub const DEFAULT_PORT: u16 = 60828;

/// `src/window/Translate/index.jsx` (the frontend inside the same program):
/// a blur starts a 100 ms timer, cancelled by focus or move.
pub const BLUR_CLOSE_MS: u64 = 100;

/// `pot::system_ocr::system_ocr` `0x6e5b30`: the binary is `tesseract`
/// (`0x6e5c58`), the second argument is `stdout` (`0x6e5c60`). When the four
/// language bytes equal `auto` (`0x6e5c21`, `0x6e6084`) the `-l` pair is
/// omitted; otherwise `-l` (`0x6e5c31`) and the language follow.
pub const TESSERACT: &str = "tesseract";
pub const TESSERACT_AUTO: &str = "auto";
pub const TESSERACT_NOT_INSTALLED: &str = "Tesseract not installed!";
pub const LANG_DATA_MISSING: &str =
    "Language data not installed!\nPlease try install tesseract-ocr-";

/// `pot::cmd::install_plugin` `0x479840`: the suffix test is six bytes
/// `potext` (`0x4799a9`); the base name then loses every `.potext`
/// (`alloc::str::replace` called at `0x4799b0`) and must start with `plugin`
/// (six-byte test, error at `0x47b93c`).
pub const PLUGIN_SUFFIX: &str = "potext";
pub const PLUGIN_DOT_SUFFIX: &str = ".potext";
pub const PLUGIN_PREFIX: &str = "plugin";
pub const PLUGIN_INFO: &str = "info.json";
pub const PLUGIN_MAIN: &str = "main.js";
pub const PLUGIN_ERR_PREFIX: &str = "Invalid Plugin: file name must start with plugin";
pub const PLUGIN_ERR_INFO: &str = "Invalid Plugin: miss info.json";
pub const PLUGIN_ERR_TYPE: &str = "can't find plugin type in info.json";
pub const PLUGIN_ERR_MAIN: &str = "Invalid Plugin: miss main.js";

/// `pot::window::input_translate` `0x62dd10` / `image_translate` `0x62e4a0`:
/// the 17-byte markers replaced in the window text.
pub const MARKER_INPUT: &str = "[INPUT_TRANSLATE]";
pub const MARKER_IMAGE: &str = "[IMAGE_TRANSLATE]";

/// `pot::tray::update_tray` `0x39fa70` fills these when absent:
/// `app_language` = `en` (`0x39fb97`), the 19-byte auto-copy key = `disable`
/// (`0x3a01d5`, value at `0x1b44670`) and `clipboard_monitor` = false
/// (`0x3a09ec`).
pub const APP_LANGUAGE: &str = "en";
pub const AUTO_COPY: &str = "disable";
pub const CLIPBOARD_MONITOR: bool = false;

/// `pot::window::translate_window` at `0x62d1d0` / `0x62d1ec` calls
/// `u32 as tauri_runtime::window::dpi::Pixel::from_f64`
/// (`0x13be890`), which rounds. The physical size is therefore
/// `round(logical x monitor.scale_factor)`.
pub fn physical_size(logical: f32, scale: f64) -> u32 {
    (logical as f64 * scale).round() as u32
}

/// The `mouse` branch at `0x62d542`–`0x62d5a3` (x) and `0x62d5ed`–`0x62d653`
/// (y): start at the cursor, and when the cursor plus the window would pass
/// the monitor's right/bottom edge, subtract the window size. The result is
/// cast to `i32` with Rust's saturating cast (`maxsd`/`minsd` with
/// `0x1fc1e80`/`0x1fc1e88`, then `cvttsd2si`).
pub fn mouse_origin(
    cursor_x: f64,
    cursor_y: f64,
    width: f32,
    height: f32,
    monitor_x: f64,
    monitor_y: f64,
    monitor_w: f64,
    monitor_h: f64,
) -> (i32, i32) {
    let mut x = cursor_x;
    let mut y = cursor_y;
    if x + width as f64 > monitor_x + monitor_w {
        x -= width as f64;
    }
    if y + height as f64 > monitor_y + monitor_h {
        y -= height as f64;
    }
    (x as i32, y as i32)
}

/// `pot::config::check_available` `0x629070` splits a service key at `@`; the
/// rebuild also accepts the `plugin:` prefix NeoPot writes. This is the same
/// split used by pruning and by the plugin runner.
pub fn service_name(key: &str) -> String {
    let base = key.split('@').next().unwrap_or(key);
    base.strip_prefix("plugin:").unwrap_or(base).to_string()
}

/// Runs the pure rules the build shares with the original and returns a JSON
/// report. No window, network or config file is touched.
pub fn report() -> Value {
    let defaults = crate::config::Config::default();
    let routes: Vec<Value> = [
        "/",
        "/translate",
        "/config",
        "/input_translate",
        "/selection_translate",
        "/ocr_recognize",
        "/ocr_recognize?screenshot=true",
        "/ocr_recognize?screenshot=false",
        "/ocr_recognize?foo=false",
        "/ocr_translate",
        "/ocr_translate?screenshot=false",
        "/nope",
    ]
    .into_iter()
    .map(|target| {
        json!({
            "target": target,
            "route": crate::server::route_target(target).map(|r| r.label()),
        })
    })
    .collect();

    let args_auto = crate::ocr::tesseract_args(Path::new("/tmp/pot_screenshot_cut.png"), "auto");
    let args_en = crate::ocr::tesseract_args(Path::new("/tmp/pot_screenshot_cut.png"), "en");

    json!({
        "source": {
            "program": "usr/bin/pot",
            "sha256": "41e5215c9badee5e40b023db34d9644043d5f9dd54cb82d61340c596d6ee4f19",
        },
        "window": {
            "translate": [TRANSLATE_W, TRANSLATE_H],
            "settings": [SETTINGS_W, SETTINGS_H],
            "settings_min": [SETTINGS_MIN_W, SETTINGS_MIN_H],
            "recognize": [RECOGNIZE_W, RECOGNIZE_H],
            "position_default": POSITION_MOUSE,
            "physical_350_at_1_0": physical_size(350.0, 1.0),
            "physical_350_at_1_5": physical_size(350.0, 1.5),
            "mouse_origin_bottom_right": mouse_origin(1900.0, 1000.0, 350.0, 420.0, 0.0, 0.0, 1920.0, 1080.0),
            "mouse_origin_inside": mouse_origin(100.0, 100.0, 350.0, 420.0, 0.0, 0.0, 1920.0, 1080.0),
        },
        "server": {
            "port": DEFAULT_PORT,
            "routes": routes,
        },
        "ocr": {
            "auto_args": args_auto,
            "en_args": args_en,
            "not_installed": TESSERACT_NOT_INSTALLED,
            "missing_data": LANG_DATA_MISSING,
        },
        "window_text_markers": [MARKER_INPUT, MARKER_IMAGE],
        "plugins": {
            "suffix": PLUGIN_SUFFIX,
            "prefix": PLUGIN_PREFIX,
            "service_name_plain": service_name("deepl@abc"),
            "service_name_plugin": service_name("plugin:plugin-baidu@hash"),
            "builtin_counts": crate::plugin::builtin_service_counts(),
        },
        "defaults": {
            "app_language": defaults.app_language,
            "translate_auto_copy": defaults.translate_auto_copy,
            "clipboard_monitor": defaults.clipboard_monitor,
            "translate_window_width": defaults.translate_window_width,
            "translate_window_height": defaults.translate_window_height,
            "recognize_window_width": defaults.recognize_window_width,
            "recognize_window_height": defaults.recognize_window_height,
            "server_port": defaults.server_port,
            "position": defaults.translate_window_position,
            "position_x": defaults.translate_window_position_x,
            "position_y": defaults.translate_window_position_y,
        },
        "blur_close_ms": BLUR_CLOSE_MS,
    })
}
