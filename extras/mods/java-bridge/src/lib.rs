//! Fusion's Java bridge (prototype). Igor's Box translates a Fabric client mod (with its Mixins already applied by the
//! real Fabric Loader onto a facade of Minecraft's classes) to WebAssembly: Java -> TeaVM (C) -> clang (wasm32-wasip1,
//! with wasm exceptions). This mod runs that module in its own thread and draws what it draws on the HUD.
//!
//! The module's `main` is the facade's game loop: `facade.wait_frame` blocks until Fusion draws a HUD frame,
//! `facade.draw_string` adds a line, `facade.frame_done` hands the frame over. Fusion never waits for it longer than
//! [`FRAME_WAIT`]: a slow mod shows its last frame instead of slowing the game. The module only sees the 13 WASI calls
//! TeaVM's C runtime uses (no files, no arguments; what it prints goes to Fusion's log).
//!
//! Only on when `FUSION_JAVA_MOD` names a translated module.
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mod_api::{ClientHost, Hooks, Registrar, RegistrationContext, RenderGuiPostEvent};
use wasmtime::{Caller, Config, Engine, Extern, Linker, Module, Store};

pub const ID: &str = "java_bridge";
/// How long a HUD frame waits for the Java side, at most.
pub const FRAME_WAIT: Duration = Duration::from_millis(3);

/// One line the Java side drew: text, position in GUI pixels, colour (ARGB).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub at: [f32; 2],
    pub argb: u32,
}

#[derive(Default)]
struct Frames {
    asked: u64,     // frames Fusion asked for
    taken: u64,     // the frame the Java side is drawing
    finished: u64,  // the last frame the Java side handed over
    drawing: Vec<Line>,
    shown: Vec<Line>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    frames: Mutex<Frames>,
    ready: Condvar,
}

impl Shared {
    /// Java side: waits for the next frame; false when the bridge stops.
    fn wait_frame(&self) -> bool {
        let mut f = self.frames.lock().unwrap();
        while f.asked == f.taken && !f.stopped {
            f = self.ready.wait(f).unwrap();
        }
        f.taken = f.asked;
        f.drawing.clear();
        !f.stopped
    }

    fn draw(&self, line: Line) {
        let mut f = self.frames.lock().unwrap();
        if f.drawing.len() < 256 {
            f.drawing.push(line);
        }
    }

    fn frame_done(&self) {
        let mut f = self.frames.lock().unwrap();
        f.shown = std::mem::take(&mut f.drawing);
        f.finished = f.taken;
        self.ready.notify_all();
    }

    /// Fusion side: asks for a frame and gives the newest lines it has after at most `wait`.
    fn frame(&self, wait: Duration) -> Vec<Line> {
        let mut f = self.frames.lock().unwrap();
        if f.stopped {
            return f.shown.clone();
        }
        f.asked += 1;
        let want = f.asked;
        self.ready.notify_all();
        let (f, _) = self.ready.wait_timeout_while(f, wait, |f| f.finished < want && !f.stopped).unwrap();
        f.shown.clone()
    }

    fn stop(&self) {
        self.frames.lock().unwrap().stopped = true;
        self.ready.notify_all();
    }
}

/// An RGB colour from Java (no alpha) becomes opaque.
pub fn argb(color: i32) -> u32 {
    let c = color as u32;
    if c >> 24 == 0 { c | 0xFF00_0000 } else { c }
}

fn memory(caller: &mut Caller<'_, Arc<Shared>>) -> Option<wasmtime::Memory> {
    match caller.get_export("memory") {
        Some(Extern::Memory(m)) => Some(m),
        _ => None,
    }
}

fn read(caller: &mut Caller<'_, Arc<Shared>>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    let mem = memory(caller)?;
    let data = mem.data(&caller);
    let (start, len) = (usize::try_from(ptr).ok()?, usize::try_from(len).ok()?);
    data.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
}

fn write(caller: &mut Caller<'_, Arc<Shared>>, ptr: i32, bytes: &[u8]) -> bool {
    let Some(mem) = memory(caller) else { return false };
    let Ok(start) = usize::try_from(ptr) else { return false };
    mem.write(caller, start, bytes).is_ok()
}

const ESUCCESS: i32 = 0;
const EBADF: i32 = 8;
const ESPIPE: i32 = 70;

/// The WASI calls of TeaVM's C runtime: an empty world, with stdout and stderr going to the log.
fn add_wasi(linker: &mut Linker<Arc<Shared>>) -> wasmtime::Result<()> {
    let m = "wasi_snapshot_preview1";
    for name in ["args_sizes_get", "environ_sizes_get"] {
        linker.func_wrap(m, name, |mut c: Caller<'_, Arc<Shared>>, count: i32, size: i32| {
            write(&mut c, count, &0u32.to_le_bytes());
            write(&mut c, size, &0u32.to_le_bytes());
            ESUCCESS
        })?;
    }
    for name in ["args_get", "environ_get"] {
        linker.func_wrap(m, name, |_: Caller<'_, Arc<Shared>>, _: i32, _: i32| ESUCCESS)?;
    }
    linker.func_wrap(m, "clock_time_get", |mut c: Caller<'_, Arc<Shared>>, _id: i32, _precision: i64, out: i32| {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        write(&mut c, out, &nanos.to_le_bytes());
        ESUCCESS
    })?;
    linker.func_wrap(m, "fd_write", |mut c: Caller<'_, Arc<Shared>>, fd: i32, iovs: i32, count: i32, written: i32| {
        let mut out = Vec::new();
        for i in 0..count.clamp(0, 64) {
            let Some(iov) = read(&mut c, iovs + i * 8, 8) else { return EBADF };
            let (ptr, len) = (i32::from_le_bytes(iov[0..4].try_into().unwrap()), i32::from_le_bytes(iov[4..8].try_into().unwrap()));
            if let Some(bytes) = read(&mut c, ptr, len.min(1 << 16)) {
                out.extend_from_slice(&bytes);
            }
        }
        if fd == 1 || fd == 2 {
            for line in String::from_utf8_lossy(&out).lines().filter(|l| !l.trim().is_empty()) {
                log::info!("[java_bridge] {line}");
            }
        }
        write(&mut c, written, &(out.len() as u32).to_le_bytes());
        if fd == 1 || fd == 2 { ESUCCESS } else { EBADF }
    })?;
    linker.func_wrap(m, "fd_close", |_: Caller<'_, Arc<Shared>>, _: i32| ESUCCESS)?;
    linker.func_wrap(m, "fd_fdstat_get", |mut c: Caller<'_, Arc<Shared>>, fd: i32, out: i32| {
        if !(0..=2).contains(&fd) {
            return EBADF;
        }
        let mut stat = [0u8; 24];
        stat[0] = 2; // character device
        write(&mut c, out, &stat);
        ESUCCESS
    })?;
    linker.func_wrap(m, "fd_prestat_get", |_: Caller<'_, Arc<Shared>>, _: i32, _: i32| EBADF)?;
    linker.func_wrap(m, "fd_prestat_dir_name", |_: Caller<'_, Arc<Shared>>, _: i32, _: i32, _: i32| EBADF)?;
    linker.func_wrap(m, "fd_seek", |_: Caller<'_, Arc<Shared>>, _: i32, _: i64, _: i32, _: i32| ESPIPE)?;
    linker.func_wrap(m, "poll_oneoff", |mut c: Caller<'_, Arc<Shared>>, _: i32, _: i32, _: i32, events: i32| {
        write(&mut c, events, &0u32.to_le_bytes());
        ESUCCESS
    })?;
    linker.func_wrap(m, "proc_exit", |_: Caller<'_, Arc<Shared>>, code: i32| -> wasmtime::Result<()> {
        Err(wasmtime::Error::msg(format!("the Java mod exited with code {code}")))
    })?;
    Ok(())
}

fn add_facade(linker: &mut Linker<Arc<Shared>>) -> wasmtime::Result<()> {
    linker.func_wrap("facade", "wait_frame", |c: Caller<'_, Arc<Shared>>| i32::from(c.data().wait_frame()))?;
    linker.func_wrap("facade", "frame_done", |c: Caller<'_, Arc<Shared>>| c.data().frame_done())?;
    linker.func_wrap("facade", "draw_string", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, x: i32, y: i32, color: i32| {
        if let Some(bytes) = read(&mut c, ptr, len.clamp(0, 4096)) {
            let line = Line { text: String::from_utf8_lossy(&bytes).into_owned(), at: [x as f32, y as f32], argb: argb(color) };
            c.data().draw(line);
        }
    })?;
    Ok(())
}

/// Starts the module of `path` in its own thread.
fn start(path: &str) -> wasmtime::Result<Arc<Shared>> {
    let bytes = std::fs::read(path).map_err(|e| wasmtime::Error::msg(format!("{path}: {e}")))?;
    let mut config = Config::new();
    config.wasm_exceptions(true);
    let engine = Engine::new(&config)?;
    let module = Module::new(&engine, &bytes)?;
    let mut linker = Linker::new(&engine);
    add_wasi(&mut linker)?;
    add_facade(&mut linker)?;
    let shared = Arc::new(Shared::default());
    let mut store = Store::new(&engine, shared.clone());
    let instance = linker.instantiate(&mut store, &module)?;
    let main = instance.get_typed_func::<(), ()>(&mut store, "_start")?;
    let ended = shared.clone();
    std::thread::Builder::new().name("java-bridge".into()).spawn(move || {
        match main.call(&mut store, ()) {
            Ok(()) => log::info!("[java_bridge] the Java mod ended"),
            Err(e) => log::warn!("[java_bridge] the Java mod stopped: {e:#}"),
        }
        ended.stop();
    })?;
    log::info!("[java_bridge] running {path}");
    Ok(shared)
}

#[derive(Default)]
struct JavaBridge {
    running: OnceLock<Option<Arc<Shared>>>,
}

impl JavaBridge {
    fn shared(&self) -> Option<&Arc<Shared>> {
        self.running
            .get_or_init(|| {
                let path = std::env::var("FUSION_JAVA_MOD").ok().filter(|p| !p.is_empty())?;
                start(&path).map_err(|e| log::warn!("[java_bridge] {path}: {e:#}")).ok()
            })
            .as_ref()
    }
}

#[mod_api::horizon_mod]
impl Hooks for JavaBridge {
    fn register(&self, _: &mut dyn Registrar, _: &RegistrationContext) {}

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if !host.on(ID) {
            return;
        }
        let Some(shared) = self.shared() else { return };
        let draw = &mut *event.draw;
        for line in shared.frame(FRAME_WAIT) {
            draw.text(&line.text, line.at, line.argb, true);
        }
    }
}

/// Package metadata: the game has this mod built in.
pub const MANIFEST_TOML: &str = include_str!("../horizon-mod.toml");

pub const BUILT: mod_api::__private::native::BuiltMod = mod_api::__private::native::BuiltMod {
    id: ID,
    version: "0.1.0",
    side: mod_api::Side::Client,
};

pub fn entry() -> mod_api::ModEntry {
    mod_api::ModEntry::new(ID, Box::new(JavaBridge::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_becomes_opaque_and_argb_stays() {
        assert_eq!(argb(0xffcc00), 0xFFFF_CC00);
        assert_eq!(argb(0x80ff_ffffu32 as i32), 0x80FF_FFFF);
    }

    #[test]
    fn a_frame_hands_over_what_the_java_side_drew() {
        let shared = Arc::new(Shared::default());
        let java = shared.clone();
        let t = std::thread::spawn(move || {
            for i in 0..3 {
                assert!(java.wait_frame());
                java.draw(Line { text: format!("line {i}"), at: [1.0, 2.0], argb: 1 });
                java.frame_done();
            }
            assert!(!java.wait_frame());
        });
        for i in 0..3 {
            let lines = shared.frame(Duration::from_secs(5));
            assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), [format!("line {i}")]);
        }
        shared.stop();
        t.join().unwrap();
    }

    #[test]
    fn a_slow_java_side_never_holds_a_frame_longer_than_the_wait() {
        let shared = Shared::default();
        let t = std::time::Instant::now();
        assert!(shared.frame(Duration::from_millis(5)).is_empty());
        assert!(t.elapsed() < Duration::from_millis(500));
    }
}
