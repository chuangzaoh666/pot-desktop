//! "Click anywhere outside closes" for the translation popup on Wayland.
//!
//! The original hides its translation window when it loses focus.  Windows and
//! X11 deliver that blur when the person clicks the desktop or another program.
//! A Wayland client is never told about clicks on other clients' surfaces, and
//! niri keeps the keyboard focus when the empty background is clicked, so the
//! normal focus event never arrives.  This module adds the missing signal with
//! the only compositor-side facility a normal client has: a transparent
//! wlr-layer-shell surface per output whose *input region* is the whole output
//! minus the translation window rectangle.
//!
//! * The surface draws nothing (a fully transparent ARGB buffer) and never
//!   takes keyboard focus (`keyboard_interactivity = none`).
//! * Clicks on the rectangle fall through the hole to the translation window.
//! * Any other pointer button press is delivered to this guard, which reports
//!   one "outside click" to the app.  The app hides the window and removes the
//!   guard, exactly like the original's close-on-blur.
//!
//! The guard is only armed while the translation window is visible, the person
//! enabled "隐藏窗口失焦" and the 600 ms open-protection has passed.  If the
//! compositor has no wlr-layer-shell the thread exits quietly and the ordinary
//! focus-blur path stays in charge.

use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_output::{self, WlOutput},
    wl_pointer::{self, WlPointer},
    wl_registry::WlRegistry,
    wl_region::WlRegion,
    wl_seat::WlSeat,
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

/// Global screen rectangle in physical pixels, as egui/winit report it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

enum Command {
    Show(Rect),
    Hide,
    Stop,
}

/// Handle owned by the app.  Sending is cheap and never blocks the UI.
pub struct Guard {
    tx: Sender<Command>,
    wake: UnixStream,
}

impl Guard {
    pub fn show(&self, rect: Rect) {
        let _ = self.tx.send(Command::Show(rect));
        self.poke();
    }

    pub fn hide(&self) {
        let _ = self.tx.send(Command::Hide);
        self.poke();
    }

    fn poke(&self) {
        use std::io::Write;
        let mut w = &self.wake;
        let _ = w.write_all(&[1]);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        self.poke();
    }
}

/// Starts the guard thread.  Returns `None` when there is no Wayland session
/// or the compositor does not offer wlr-layer-shell; the app then keeps the
/// ordinary blur behaviour.
pub fn start<F>(on_outside_click: F) -> Option<Guard>
where
    F: Fn() + Send + Sync + 'static,
{
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let (tx, rx) = channel();
    let (wake_read, wake_write) = UnixStream::pair().ok()?;
    wake_read.set_nonblocking(true).ok()?;
    wake_write.set_nonblocking(true).ok()?;
    let click = Arc::new(on_outside_click);
    std::thread::Builder::new()
        .name("pot-click-guard".into())
        .spawn(move || {
            if let Err(e) = run(rx, wake_read, click) {
                if std::env::var_os("POT_DEBUG").is_some() {
                    eprintln!("click guard unavailable: {e}");
                }
            }
        })
        .ok()?;
    Some(Guard {
        tx,
        wake: wake_write,
    })
}

fn run(
    rx: Receiver<Command>,
    mut wake: UnixStream,
    click: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) =
        registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();

    let compositor: WlCompositor = globals
        .bind(&qh, 4..=6, ())
        .map_err(|e| format!("wl_compositor: {e}"))?;
    let shm: WlShm = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| format!("wl_shm: {e}"))?;
    let seat: WlSeat = globals
        .bind(&qh, 1..=9, ())
        .map_err(|e| format!("wl_seat: {e}"))?;
    let layer_shell: ZwlrLayerShellV1 = globals
        .bind(&qh, 1..=4, ())
        .map_err(|e| format!("zwlr_layer_shell_v1: {e}"))?;

    let mut outputs: Vec<Output> = Vec::new();
    for global in globals.contents().clone_list() {
        if global.interface == "wl_output" {
            if let Ok(output) = globals.bind::<WlOutput, State, ()>(&qh, 1..=4, ()) {
                outputs.push(Output {
                    proxy: output,
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    scale: 1,
                });
            }
        }
    }
    if outputs.is_empty() {
        return Err("no wl_output".into());
    }

    let pointer: WlPointer = seat.get_pointer(&qh, ());
    let mut state = State {
        qh,
        compositor,
        shm,
        layer_shell,
        outputs,
        surfaces: Vec::new(),
        rect: None,
        click,
        _pointer: pointer,
    };
    // Collect geometry, mode, scale (and finish) for every output.
    for _ in 0..3 {
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        if state.outputs.iter().all(|o| o.width > 0 && o.height > 0) {
            break;
        }
    }
    let usable: Vec<Output> = state
        .outputs
        .iter()
        .filter(|o| o.width > 0 && o.height > 0)
        .cloned()
        .collect();
    if usable.is_empty() {
        return Err("no output geometry".into());
    }
    state.outputs = usable;

    let mut wake_buf = [0u8; 64];
    loop {
        use std::io::Read;
        // Drain queued commands (wake pipe is non-blocking).
        while wake.read(&mut wake_buf).unwrap_or(0) > 0 {}
        loop {
            match rx.try_recv() {
                Ok(Command::Show(rect)) => state.sync(rect).map_err(|e| e.to_string())?,
                Ok(Command::Hide) => state.clear(),
                Ok(Command::Stop) => {
                    state.clear();
                    return Ok(());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    state.clear();
                    return Ok(());
                }
            }
        }

        let Some(guard) = queue.prepare_read() else {
            queue.dispatch_pending(&mut state).map_err(|e| e.to_string())?;
            continue;
        };
        conn.flush().map_err(|e| e.to_string())?;
        let mut fds = [
            libc::pollfd {
                fd: conn.as_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake.as_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if n < 0 {
            drop(guard);
            continue;
        }
        if fds[1].revents != 0 {
            // Commands woke us; do not read the Wayland socket yet so the
            // surface can be replaced before more events arrive.
            drop(guard);
        } else if fds[0].revents & libc::POLLIN != 0 {
            guard.read().map_err(|e| e.to_string())?;
        } else {
            drop(guard);
        }
        queue.dispatch_pending(&mut state).map_err(|e| e.to_string())?;
    }
}

#[derive(Clone)]
struct Output {
    proxy: WlOutput,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: i32,
}

struct GuardLayer {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    buffer: WlBuffer,
    _shm: std::fs::File,
}

struct State {
    qh: QueueHandle<State>,
    compositor: WlCompositor,
    shm: WlShm,
    layer_shell: ZwlrLayerShellV1,
    outputs: Vec<Output>,
    surfaces: Vec<GuardLayer>,
    rect: Option<Rect>,
    click: Arc<dyn Fn() + Send + Sync>,
    _pointer: WlPointer,
}

impl State {
    fn clear(&mut self) {
        for s in self.surfaces.drain(..) {
            s.layer.destroy();
            s.buffer.destroy();
            s.surface.destroy();
        }
        self.rect = None;
    }

    fn sync(&mut self, rect: Rect) -> Result<(), String> {
        if self.rect == Some(rect) && !self.surfaces.is_empty() {
            return Ok(());
        }
        self.clear();
        self.rect = Some(rect);
        if std::env::var_os("POT_DEBUG").is_some() {
            eprintln!("guard sync {rect:?} outputs {:?}", self.outputs.iter().map(|o| (o.x, o.y, o.width, o.height, o.scale)).collect::<Vec<_>>());
        }

        // The output with the largest overlap with the window owns the hole;
        // every other output keeps a full input region (any click closes).
        let mut owner = 0usize;
        let mut best = 0.0f64;
        for (i, o) in self.outputs.iter().enumerate() {
            let ox = o.x as f64;
            let oy = o.y as f64;
            let ow = o.width as f64;
            let oh = o.height as f64;
            let x0 = rect.x.max(ox);
            let y0 = rect.y.max(oy);
            let x1 = (rect.x + rect.w).min(ox + ow);
            let y1 = (rect.y + rect.h).min(oy + oh);
            let area = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
            if area > best {
                best = area;
                owner = i;
            }
        }

        for (i, o) in self.outputs.iter().enumerate() {
            let scale = o.scale.max(1) as f64;
            let lw = (o.width as f64 / scale).round().max(1.0);
            let lh = (o.height as f64 / scale).round().max(1.0);
            let surface = self.compositor.create_surface(&self.qh, ());
            let layer = self.layer_shell.get_layer_surface(
                &surface,
                Some(&o.proxy),
                Layer::Overlay,
                "pot-rust".to_string(),
                &self.qh,
                (),
            );
            layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
            layer.set_size(0, 0);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);

            // `rect` and the layer surface are both in compositor logical
            // coordinates, so the hole is a plain offset by the output origin.
            let region = self.compositor.create_region(&self.qh, ());
            region.add(0, 0, lw as i32, lh as i32);
            if i == owner {
                let ox = o.x as f64;
                let oy = o.y as f64;
                let x0 = rect.x.max(ox) - ox;
                let y0 = rect.y.max(oy) - oy;
                let x1 = (rect.x + rect.w).min(ox + o.width as f64) - ox;
                let y1 = (rect.y + rect.h).min(oy + o.height as f64) - oy;
                if std::env::var_os("POT_DEBUG").is_some() {
                    eprintln!("hole owner={owner} i={i} {x0},{y0} {}x{}", x1 - x0, y1 - y0);
                }
                if x1 > x0 && y1 > y0 {
                    region.subtract(
                        x0.round() as i32,
                        y0.round() as i32,
                        (x1 - x0).round().max(1.0) as i32,
                        (y1 - y0).round().max(1.0) as i32,
                    );
                }
            }
            surface.set_input_region(Some(&region));
            region.destroy();

            // An all-zero ARGB buffer is invisible: the guard only listens.
            let pw = o.width.max(1) as u32;
            let ph = o.height.max(1) as u32;
            let stride = pw * 4;
            let size = (stride * ph) as usize;
            let file = shm_file(size)?;
            let pool = self.shm.create_pool(file.as_fd(), size as i32, &self.qh, ());
            let buffer = pool.create_buffer(
                0,
                pw as i32,
                ph as i32,
                stride as i32,
                wl_shm::Format::Argb8888,
                &self.qh,
                (),
            );
            pool.destroy();
            surface.set_buffer_scale(scale as i32);
            surface.commit();

            self.surfaces.push(GuardLayer {
                surface,
                layer,
                buffer,
                _shm: file,
            });
        }
        Ok(())
    }
}

fn shm_file(size: usize) -> Result<std::fs::File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = if PathBuf::from("/dev/shm").is_dir() {
        PathBuf::from("/dev/shm")
    } else {
        std::env::temp_dir()
    };
    let path = dir.join(format!("pot-rust-guard-{}-{n}", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&path);
    file.set_len(size as u64).map_err(|e| e.to_string())?;
    Ok(file)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        output: &WlOutput,
        event: <WlOutput as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(o) = state.outputs.iter_mut().find(|o| o.proxy.id() == output.id()) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, .. } => {
                o.x = x;
                o.y = y;
            }
            wl_output::Event::Mode { flags, width, height, .. } => {
                if let WEnum::Value(f) = flags {
                    if f.contains(wl_output::Mode::Current) {
                        o.width = width;
                        o.height = height;
                    }
                }
            }
            wl_output::Event::Scale { factor } => o.scale = factor,
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: <WlPointer as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => {
                if std::env::var_os("POT_DEBUG").is_some() {
                    eprintln!("guard enter {surface_x:.1},{surface_y:.1}");
                }
            }
            wl_pointer::Event::Leave { .. } => {
                if std::env::var_os("POT_DEBUG").is_some() {
                    eprintln!("guard leave");
                }
            }
            wl_pointer::Event::Button {
                button: _,
                state: press,
                ..
            } => {
                if std::env::var_os("POT_DEBUG").is_some() {
                    eprintln!("guard button {press:?}");
                }
                if let WEnum::Value(wl_pointer::ButtonState::Pressed) = press {
                    if !state.surfaces.is_empty() {
                        (state.click)();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &ZwlrLayerSurfaceV1,
        event: <ZwlrLayerSurfaceV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Event::Configure {
                serial,
                width: _,
                height: _,
            } => {
                if let Some(s) = state.surfaces.iter().find(|s| s.layer.id() == proxy.id()) {
                    s.layer.ack_configure(serial);
                    s.surface.attach(Some(&s.buffer), 0, 0);
                    s.surface.damage(0, 0, i32::MAX, i32::MAX);
                    s.surface.commit();
                }
            }
            wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Event::Closed => {
                state.clear();
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlRegion);
delegate_noop!(State: ignore ZwlrLayerShellV1);
