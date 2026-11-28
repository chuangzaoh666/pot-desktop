//! Screenshot capture plus OCR through the system `tesseract` binary, like the original's
//! Linux "system" recognition service.

use crate::config::cache_dir;
use crate::lang;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn screenshot_path() -> PathBuf {
    let dir = cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("pot_screenshot.png")
}

/// The cropped picture the original's OCR and plugins read. `pot::cmd::cut_image`
/// (`0x477e70`) writes it next to the full screenshot.
pub fn cut_path() -> PathBuf {
    let dir = cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("pot_screenshot_cut.png")
}

#[derive(Clone, Copy)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

/// `pot::cmd::cut_image` (`0x477e70`) checks `width >= x + w` and `height >= y + h`
/// before cropping; the rebuild returns an error instead of panicking.
fn crop_image(src: &Path, dst: &Path, rect: Rect) -> Result<(), String> {
    if rect.w == 0 || rect.h == 0 {
        return Err("Screenshot cancelled".into());
    }
    let (width, height) =
        image::image_dimensions(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
    let right = rect
        .x
        .checked_add(rect.w)
        .ok_or("Screenshot rectangle is too large")?;
    let bottom = rect
        .y
        .checked_add(rect.h)
        .ok_or("Screenshot rectangle is too large")?;
    if right > width || bottom > height {
        return Err(format!(
            "Cut image {w}x{h}+{x}+{y} is outside the {width}x{height} screenshot",
            w = rect.w,
            h = rect.h,
            x = rect.x,
            y = rect.y
        ));
    }
    let image = image::open(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
    image
        .crop_imm(rect.x, rect.y, rect.w, rect.h)
        .save_with_format(dst, image::ImageFormat::Png)
        .map_err(|e| format!("Cannot write {}: {e}", dst.display()))
}

/// Crops the whole picture; used when a region selector already wrote a region.
fn crop_whole(src: &Path, dst: &Path) -> Result<(), String> {
    let (w, h) =
        image::image_dimensions(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
    crop_image(
        src,
        dst,
        Rect {
            x: 0,
            y: 0,
            w,
            h,
        },
    )
}

fn slurp_rect() -> Option<Rect> {
    let out = Command::new("slurp").output().ok()?;
    if !out.status.success() {
        return None;
    }
    // slurp prints `<x>,<y> <w>x<h>`, for example `100,200 300x400`.
    let text = String::from_utf8_lossy(&out.stdout);
    let (position, size) = text.trim().split_once(' ')?;
    let (x, y) = position.split_once(',')?;
    let (w, h) = size.split_once('x')?;
    Some(Rect {
        x: x.trim().parse().ok()?,
        y: y.trim().parse().ok()?,
        w: w.trim().parse().ok()?,
        h: h.trim().parse().ok()?,
    })
}

/// Where an external screenshot tool (Flameshot, Starry, ...) is expected to save its
/// picture when `/ocr_recognize?screenshot=false` is used, exactly like the original.
pub fn external_screenshot_path() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "macos")]
    let base = directories::BaseDirs::new()
        .map(|d| d.home_dir().join("Library/Caches"))
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            directories::BaseDirs::new().map(|d| d.home_dir().join(".cache"))
        })
        .unwrap_or_else(std::env::temp_dir);
    base.join("com.pot-app.desktop/pot_screenshot_cut.png")
}

/// NeoPot's own cache picture (`~/.config/NeoPot/Cache/pot_screenshot.png`). The
/// rebuild reads it as a fallback so existing Alt+E scripts keep working without
/// being changed.
pub fn neopot_screenshot_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| {
        d.config_dir()
            .join("NeoPot")
            .join("Cache")
            .join("pot_screenshot.png")
    })
}

/// The picture to read for `screenshot=false`: the standard cache path first,
/// then the one NeoPot's scripts write.
pub fn find_external_screenshot() -> Option<PathBuf> {
    let standard = external_screenshot_path();
    if standard.exists() {
        return Some(standard);
    }
    neopot_screenshot_path().filter(|p| p.exists())
}

fn have(program: &str) -> bool {
    #[cfg(windows)]
    {
        Command::new("where")
            .arg(program)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        Command::new("sh")
            .arg("-c")
            .arg(format!("command -v {program}"))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

/// Captures the screen and returns the cropped picture, the same two files as the
/// original: `pot_screenshot.png` (whole display, `pot::screenshot::screenshot`
/// `0x34a880`) and `pot_screenshot_cut.png` (the region, `pot::cmd::cut_image`
/// `0x477e70`).
pub fn capture_screen() -> Result<PathBuf, String> {
    let path = screenshot_path();
    let cut = cut_path();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&cut);
    let path_str = path.to_string_lossy().to_string();

    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if wayland && have("grim") && have("slurp") {
            // Pick the region first, then capture the whole display and crop it,
            // exactly like the original's screenshot + cut_image pair.
            let Some(rect) = slurp_rect() else {
                return Err("Screenshot cancelled".into());
            };
            let out = Command::new("grim")
                .arg(&path_str)
                .output()
                .map_err(|e| e.to_string())?;
            if out.status.success() && path.exists() {
                crop_image(&path, &cut, rect)?;
                return Ok(cut);
            }
            return Err("Screenshot cancelled".into());
        }
        let attempts: Vec<(&str, Vec<String>)> = if wayland {
            vec![
                (
                    "gnome-screenshot",
                    vec!["-a".into(), "-f".into(), path_str.clone()],
                ),
                (
                    "spectacle",
                    vec![
                        "-r".into(),
                        "-b".into(),
                        "-n".into(),
                        "-o".into(),
                        path_str.clone(),
                    ],
                ),
                ("maim", vec!["-s".into(), path_str.clone()]),
            ]
        } else {
            vec![
                ("maim", vec!["-s".into(), path_str.clone()]),
                ("scrot", vec!["-s".into(), "-o".into(), path_str.clone()]),
                (
                    "gnome-screenshot",
                    vec!["-a".into(), "-f".into(), path_str.clone()],
                ),
                (
                    "spectacle",
                    vec![
                        "-r".into(),
                        "-b".into(),
                        "-n".into(),
                        "-o".into(),
                        path_str.clone(),
                    ],
                ),
            ]
        };
        for (program, args) in attempts {
            if !have(program) {
                continue;
            }
            let out = Command::new(program).args(&args).output();
            if let Ok(o) = out {
                if o.status.success() && path.exists() {
                    // These tools already crop; copy the whole picture to the cut file
                    // so both paths exist for `get_base64`.
                    crop_whole(&path, &cut)?;
                    return Ok(cut);
                }
            }
        }
        Err("No screenshot tool found.\nInstall grim + slurp (Wayland) or maim/scrot (X11).".into())
    }

    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $b=[System.Windows.Forms.SystemInformation]::VirtualScreen; \
             $bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height; \
             $g=[System.Drawing.Graphics]::FromImage($bmp); \
             $g.CopyFromScreen($b.Left,$b.Top,0,0,$bmp.Size); \
             $bmp.Save('{}',[System.Drawing.Imaging.ImageFormat]::Png); \
             $g.Dispose(); $bmp.Dispose()",
            path_str.replace('\'', "''")
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() && path.exists() {
            crop_whole(&path, &cut)?;
            Ok(cut)
        } else {
            Err(format!(
                "Screenshot failed.\n{}",
                String::from_utf8_lossy(&out.stderr)
            ))
        }
    }

    #[cfg(target_os = "macos")]
    {
        // The original captures a display; there is no separate region overlay here.
        let out = Command::new("screencapture")
            .args(["-x", &path_str])
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() && path.exists() {
            crop_whole(&path, &cut)?;
            Ok(cut)
        } else {
            Err("Screenshot cancelled".into())
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = path_str;
        Err("Screen capture is not supported on this platform".into())
    }
}

/// The exact argument list of `pot::system_ocr::system_ocr` (`0x6e5b30`):
/// `tesseract <image> stdout`, plus `-l <code>` for every language except
/// `auto` (the four bytes compared at `0x6e5c21` and `0x6e6084`).
pub fn tesseract_args(image: &Path, language: &str) -> Vec<String> {
    let mut args = vec![
        image.to_string_lossy().to_string(),
        "stdout".to_string(),
    ];
    if language != crate::mechanics::TESSERACT_AUTO {
        args.push("-l".to_string());
        args.push(lang::tesseract_code(language).to_string());
    }
    args
}

/// Runs tesseract over an image file. `language` is an app language code, `auto` included.
pub fn recognize_image(path: &Path, language: &str) -> Result<String, String> {
    let output = match Command::new(crate::mechanics::TESSERACT)
        .args(tesseract_args(path, language))
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            if e.to_string().contains("os error 2") || e.kind() == std::io::ErrorKind::NotFound {
                return Err(crate::mechanics::TESSERACT_NOT_INSTALLED.into());
            }
            return Err(e.to_string());
        }
    };
    if output.status.success() {
        // `pot::system_ocr::system_ocr` (0x6e5b30) returns the tesseract
        // stdout bytes as the text without trimming or removing spaces; the
        // frontend decides what to do with the line breaks.
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).to_string();
        // `pot::system_ocr::system_ocr` (`0x6e5b30`) tests stderr for the
        // 4-byte marker `data` with a plain byte search: no case folding.
        if err.contains("data") {
            if language == crate::mechanics::TESSERACT_AUTO {
                Err(format!("{}eng", crate::mechanics::LANG_DATA_MISSING))
            } else {
                Err(format!(
                    "{}{}",
                    crate::mechanics::LANG_DATA_MISSING,
                    lang::tesseract_code(language)
                ))
            }
        } else {
            Err(err)
        }
    }
}

pub fn screenshot_and_recognize(language: &str) -> Result<String, String> {
    let path = capture_screen()?;
    recognize_image(&path, language)
}

/// OCR for the picture another screenshot tool saved for us (`screenshot=false`).
pub fn recognize_external_screenshot(language: &str) -> Result<String, String> {
    let Some(path) = find_external_screenshot() else {
        return Err(format!(
            "Screenshot not found!\nSave it to {} and try again.",
            external_screenshot_path().display()
        ));
    };
    recognize_image(&path, language)
}

pub fn tesseract_available() -> bool {
    have("tesseract")
}
