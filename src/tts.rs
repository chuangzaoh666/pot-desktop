//! Text to speech: fetch the Lingva audio clip, save it, play it with whatever the
//! platform has. Falls back to the system voice when the service is unreachable.

use crate::config::{Config, cache_dir};
use crate::lang;
use base64::Engine as _;
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

fn agent(cfg: &Config) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20));
    if cfg.proxy_enable && !cfg.proxy_host.trim().is_empty() {
        let port = cfg.proxy_port.trim().parse::<u16>().unwrap_or(8080);
        if let Ok(p) = ureq::Proxy::new(format!("http://{}:{}", cfg.proxy_host.trim(), port)) {
            b = b.proxy(p);
        }
    }
    b.build()
}

/// Fetches the clip and returns its bytes. Lingva first, then Google's keyless TTS.
pub fn fetch_audio(text: &str, target_lang: &str, cfg: &Config) -> Result<Vec<u8>, String> {
    match fetch_lingva(text, target_lang, cfg) {
        Ok(bytes) => Ok(bytes),
        Err(first) => fetch_google_tts(text, target_lang, cfg).map_err(|e| format!("{first}\n{e}")),
    }
}

fn fetch_google_tts(text: &str, target_lang: &str, cfg: &Config) -> Result<Vec<u8>, String> {
    let tl = lang::google_code(target_lang);
    let agent = agent(cfg);
    let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";
    let mut audio = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    let mut chunks = 0;
    while start < chars.len() && chunks < 3 {
        let end = (start + 180).min(chars.len());
        let piece: String = chars[start..end].iter().collect();
        let url = format!(
            "https://translate.google.com/translate_tts?ie=UTF-8&client=tw-ob&tl={}&q={}",
            urlencoding::encode(tl),
            urlencoding::encode(piece.trim())
        );
        match agent.get(&url).set("User-Agent", ua).call() {
            Ok(r) => {
                let mut bytes = Vec::new();
                r.into_reader()
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if !bytes.is_empty() {
                    audio.extend_from_slice(&bytes);
                }
            }
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("Google TTS failed with status {code}"));
            }
            Err(e) => return Err(format!("Google TTS network error: {e}")),
        }
        start = end;
        chunks += 1;
    }
    if audio.is_empty() {
        Err("No speech was returned".into())
    } else {
        Ok(audio)
    }
}

fn fetch_lingva(text: &str, target_lang: &str, cfg: &Config) -> Result<Vec<u8>, String> {
    let mut base = cfg.tts_request_path.trim().to_string();
    if base.is_empty() {
        base = "lingva.pot-app.com".into();
    }
    if !base.starts_with("http") {
        base = format!("https://{base}");
    }
    let url = format!(
        "{}/api/v1/audio/{}/{}",
        base.trim_end_matches('/'),
        urlencoding::encode(lang::lingva_code(target_lang)),
        urlencoding::encode(text)
    );
    let resp = agent(cfg).get(&url).call();
    match resp {
        Ok(r) => {
            let body = r.into_string().map_err(|e| e.to_string())?;
            let value: Value = serde_json::from_str(&body).map_err(|_| body.clone())?;
            let audio = value
                .get("audio")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("No audio returned\n{body}"))?;
            base64::engine::general_purpose::STANDARD
                .decode(audio)
                .map_err(|e| e.to_string())
        }
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            Err(format!("Http Request Error\nHttp Status: {code}\n{body}"))
        }
        Err(e) => Err(format!("Network error: {e}")),
    }
}

fn audio_path(extension: &str) -> PathBuf {
    let dir = cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("pot_tts.{extension}"))
}

/// Plays raw audio bytes. The Lingva clip is mp3.
pub fn play_audio(bytes: &[u8]) -> Result<PathBuf, String> {
    let ext = if bytes.starts_with(b"RIFF") {
        "wav"
    } else {
        "mp3"
    };
    let path = audio_path(ext);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    play_file(&path)?;
    Ok(path)
}

fn spawn_detached(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

pub fn play_file(path: &std::path::Path) -> Result<(), String> {
    let p = path.to_string_lossy().to_string();
    #[cfg(target_os = "linux")]
    {
        if spawn_detached("mpv", &["--no-video", "--really-quiet", &p]) {
            return Ok(());
        }
        if spawn_detached(
            "ffplay",
            &["-nodisp", "-autoexit", "-loglevel", "quiet", &p],
        ) {
            return Ok(());
        }
        if spawn_detached("paplay", &[&p]) {
            return Ok(());
        }
        if spawn_detached("xdg-open", &[&p]) {
            return Ok(());
        }
        Err("No audio player found (tried mpv, ffplay, paplay, xdg-open)".into())
    }
    #[cfg(target_os = "windows")]
    {
        if spawn_detached("cmd", &["/C", "start", "", &p]) {
            return Ok(());
        }
        Err("Could not open the audio file".into())
    }
    #[cfg(target_os = "macos")]
    {
        if spawn_detached("afplay", &[&p]) {
            return Ok(());
        }
        Err("Could not play the audio file".into())
    }
}

/// Speaks with the operating system voice (no network involved).
pub fn speak_system(text: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if spawn_detached("spd-say", &["-w", text]) {
            return Ok(());
        }
        Err("No system voice installed (spd-say)".into())
    }
    #[cfg(target_os = "windows")]
    {
        let safe = text.replace('\'', "''");
        if spawn_detached(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                &format!(
                    "Add-Type -AssemblyName System.Speech; (New-Object System.Speech.Synthesis.SpeechSynthesizer).Speak('{safe}')"
                ),
            ],
        ) {
            return Ok(());
        }
        Err("System speech failed".into())
    }
    #[cfg(target_os = "macos")]
    {
        if spawn_detached("say", &[text]) {
            return Ok(());
        }
        Err("System speech failed".into())
    }
}
