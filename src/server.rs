//! The local call server (same idea as the original's port 60828).
//!
//! POST /translate with the text as body; GET /config opens settings; the OCR routes
//! start a screenshot. Every route answers `ok`, exactly like the original.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// The seven routes `pot::server::http_handle` (`0x343b30`) matches, plus the
/// OCR query tails it accepts. The dispatch is by the exact byte length of the
/// request target: 1 (`/`), 7 (`/config`), 10 (`/translate`), 14 (the two OCR
/// paths), 16 (`/input_translate`), 20 (`/selection_translate`), 30
/// (`…?screenshot=true`) and 31 (`…?screenshot=false`). A 31-byte target is
/// treated as "no screenshot" when it ends in `false` (last byte `e`, the four
/// bytes before it `fals`), so the literal `screenshot=false` is not required.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Translate,
    Config,
    InputTranslate,
    SelectionTranslate,
    OcrRecognize { screenshot: bool },
    OcrTranslate { screenshot: bool },
}

impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Route::Translate => "translate",
            Route::Config => "config",
            Route::InputTranslate => "input_translate",
            Route::SelectionTranslate => "selection_translate",
            Route::OcrRecognize { screenshot: true } => "ocr_recognize",
            Route::OcrRecognize { screenshot: false } => "ocr_recognize?screenshot=false",
            Route::OcrTranslate { screenshot: true } => "ocr_translate",
            Route::OcrTranslate { screenshot: false } => "ocr_translate?screenshot=false",
        }
    }
}

/// The native route table. Extensions of this rebuild (`/show`,
/// `/selection_diag`) are handled separately before this function.
pub fn route_target(target: &str) -> Option<Route> {
    match target {
        "/" | "/translate" => return Some(Route::Translate),
        "/config" => return Some(Route::Config),
        "/input_translate" => return Some(Route::InputTranslate),
        "/selection_translate" => return Some(Route::SelectionTranslate),
        "/ocr_recognize" => return Some(Route::OcrRecognize { screenshot: true }),
        "/ocr_translate" => return Some(Route::OcrTranslate { screenshot: true }),
        "/ocr_recognize?screenshot=true" => {
            return Some(Route::OcrRecognize { screenshot: true })
        }
        "/ocr_translate?screenshot=true" => {
            return Some(Route::OcrTranslate { screenshot: true })
        }
        _ => {}
    }
    let bytes = target.as_bytes();
    if bytes.len() == 31 && bytes[30] == b'e' && &bytes[26..30] == b"fals" {
        if target.starts_with("/ocr_recognize?") {
            return Some(Route::OcrRecognize { screenshot: false });
        }
        if target.starts_with("/ocr_translate?") {
            return Some(Route::OcrTranslate { screenshot: false });
        }
    }
    None
}

#[derive(Clone, Debug)]
pub enum ServerEvent {
    Translate(String),
    OpenConfig,
    SelectionTranslate,
    InputTranslate,
    OcrRecognize { screenshot: bool },
    OcrTranslate { screenshot: bool },
    /// Tray menu and tray click.
    ShowWindow,
    ToggleWindow,
    TrayClick,
    ToggleClipboard,
    SetAutoCopy(String),
    ViewLog,
    Restart,
    Quit,
}

pub fn start(port: u16, tx: Sender<ServerEvent>) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("Server start failed: {e}\nPlease change the port and restart."))?;
    serve(listener, tx);
    Ok(())
}

/// Serves on a listener the caller already bound. The first copy to bind the port
/// owns it, which is what keeps a second copy from starting its own server and a
/// second tray icon (two autostart entries can launch at the same moment).
pub fn serve(listener: TcpListener, tx: Sender<ServerEvent>) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = handle(stream, tx);
            });
        }
    });
}

fn handle(mut stream: TcpStream, tx: Sender<ServerEvent>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0).min(1_000_000);
            }
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }
    let body = String::from_utf8_lossy(&body).to_string();

    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    // `handle_ocr_recognize` / `handle_ocr_translate` (0x3442a0 / 0x3443a0) do not
    // look for a `screenshot` parameter: for a 31-byte target they only test the
    // last byte `e` and the four bytes before it `fals`. `route_target` carries
    // that rule together with the exact path lengths.
    let query_text = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("text="))
        .map(|v| {
            urlencoding::decode(v)
                .map(|c| c.into_owned())
                .unwrap_or_default()
        });

    // Read-only diagnosis of the selection path. It is answered on this thread
    // so the person can select text in another program and call it with curl
    // without the settings window taking focus.
    if path == "/selection_diag" {
        let (_, report) = crate::selection::read_text(false);
        let body = report.json();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=UTF-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes())?;
        stream.flush()?;
        return Ok(());
    }

    let route = route_target(&target)
        // Extension: `/translate?text=…` for a one-line shortcut. The native
        // `handle_translate` only reads the request body.
        .or_else(|| (path == "/translate").then_some(Route::Translate));
    let event = match route {
        Some(Route::Translate) => {
            // `handle_translate` (0x344000) reads the request body and passes it
            // to `window::text_translate`; it does not read a query parameter.
            // The query fallback is kept as an extension for simple shortcuts.
            let text = if !body.trim().is_empty() {
                body
            } else {
                query_text.unwrap_or_default()
            };
            Some(ServerEvent::Translate(text))
        }
        Some(Route::Config) => Some(ServerEvent::OpenConfig),
        Some(Route::SelectionTranslate) => Some(ServerEvent::SelectionTranslate),
        Some(Route::InputTranslate) => Some(ServerEvent::InputTranslate),
        Some(Route::OcrRecognize { screenshot }) => {
            Some(ServerEvent::OcrRecognize { screenshot })
        }
        Some(Route::OcrTranslate { screenshot }) => {
            Some(ServerEvent::OcrTranslate { screenshot })
        }
        None if path == "/show" => Some(ServerEvent::ShowWindow),
        None => None,
    };
    let Some(event) = event else {
        // `http_handle` (0x343b30) only logs and drops an unknown request; it
        // sends no HTTP response and closes the connection.
        return Ok(());
    };
    let _ = tx.send(event);

    let _ = method;
    let response = "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Length: 2\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\nok";
    stream.write_all(response.as_bytes())?;
    stream.flush()?;
    Ok(())
}
