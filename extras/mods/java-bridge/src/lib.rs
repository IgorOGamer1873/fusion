//! Fusion's Java bridge (prototype). Igor's Box translates a Fabric client mod (with its Mixins already applied by the
//! real Fabric Loader onto a facade of Minecraft's classes) to WebAssembly: Java -> TeaVM (C) -> clang (wasm32-wasip1,
//! with wasm exceptions). This mod runs that module in its own thread and draws what it draws on the HUD.
//!
//! The module's `main` answers Fusion's events one at a time: `facade.next_event` blocks until Fusion asks for something
//! (a HUD frame, a tooltip), `facade.event_text`/`event_int` read what it asked, `draw_string`, `tooltip_piece` and
//! `tooltip_line_end` answer, `event_done` hands the answer over. Fusion never waits for it longer than [`FRAME_WAIT`]:
//! a slow mod shows its last frame (or its tooltip a frame later) instead of slowing the game. Tooltip answers are kept. The module only sees the 13 WASI calls
//! TeaVM's C runtime uses (no files, no arguments; what it prints goes to Fusion's log).
//!
//! Two modes, the same events: `FUSION_JAVA_MOD` names a translated module (translated ahead, runs in wasmtime);
//! `FUSION_JAVA_JVM` names the command Igor's Box wrote for a real Java machine ("in real time", see [`start_jvm`]).
//! With neither the bridge stays off.
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mod_api::{ClientHost, CrosshairTarget, Hooks, ItemKey, ItemTooltipEvent, Registrar, RegistrationContext, RenderGuiPostEvent, Text};
use mod_api::text::TextStyle;
use wasmtime::{Caller, Config, Engine, Extern, Linker, Module, Store};

pub const ID: &str = "java_bridge";
/// How long a HUD frame waits for the Java side, at most.
pub const FRAME_WAIT: Duration = Duration::from_millis(3);

/// One thing the Java side drew on the HUD, in GUI pixels (colours ARGB).
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    /// A line of text from its top left, with the game's shadow or not.
    Text { text: String, at: [f32; 2], argb: u32, shadow: bool },
    /// GUI sprite `name` over `dst` (`[x, y, w, h]`): `src` is its part in the sprite's own pixels, `None` the whole
    /// sprite as `GuiGraphicsExtractor.blitSprite` draws it (stretched, nine-sliced or tiled as its `gui.scaling` says).
    Sprite { name: String, src: Option<[f32; 4]>, dst: [f32; 4], argb: u32 },
    /// A filled rectangle `[x, y, w, h]`.
    Fill { rect: [f32; 4], argb: u32 },
    /// Item `id`'s icon with its top left at `at`, `size` pixels square.
    Item { id: String, at: [f32; 2], size: f32 },
}

/// A rectangle from two corners in any order (`GuiGraphicsExtractor.fill`) as `[x, y, w, h]`.
pub fn corners(x0: i32, y0: i32, x1: i32, y1: i32) -> [f32; 4] {
    let (a, b) = (x0.min(x1) as f32, y0.min(y1) as f32);
    [a, b, (x0.max(x1) as f32) - a, (y0.max(y1) as f32) - b]
}

/// A piece of a tooltip line: text and its colour (RGB; -1 keeps the line's own).
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    pub color: i32,
}

/// What Fusion asks the Java side, one at a time.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    /// Draw the HUD (`facade` event 1).
    Frame,
    /// The lines a stack's tooltip gets (`facade` event 2). `flags`: 1 advanced, 2 creative.
    Tooltip { item: String, damage: i32, max_damage: i32, flags: i32, count: i32 },
}

impl Event {
    fn kind(&self) -> i32 {
        match self {
            Event::Frame => 1,
            Event::Tooltip { .. } => 2,
        }
    }
    fn text(&self) -> &str {
        match self {
            Event::Frame => "",
            Event::Tooltip { item, .. } => item,
        }
    }
    fn int(&self, i: i32) -> i32 {
        match (self, i) {
            (Event::Tooltip { damage, .. }, 0) => *damage,
            (Event::Tooltip { max_damage, .. }, 1) => *max_damage,
            (Event::Tooltip { flags, .. }, 2) => *flags,
            (Event::Tooltip { count, .. }, 3) => *count,
            _ => 0,
        }
    }
}

/// Answers kept per tooltip: a tooltip is asked every frame it shows.
const TOOLTIP_CACHE: usize = 512;

#[derive(Default)]
struct State {
    next_id: u64,
    pending: Option<(u64, Event)>,
    current: Option<(u64, Event)>,
    done: u64,
    drawing: Vec<Draw>,
    shown: Vec<Draw>,
    /// What the Java side may ask about the game while it answers a HUD frame (`facade.query`): taken by Fusion
    /// on its render thread right before the frame is asked, so the Java side never touches the game itself.
    facts: HashMap<String, String>,
    tip_lines: Vec<Vec<Piece>>,
    tip_line: Vec<Piece>,
    tips: HashMap<Event, Vec<Vec<Piece>>>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

impl Shared {
    /// Java side: waits for the next event; 0 when the bridge stops.
    fn next_event(&self) -> i32 {
        let mut s = self.state.lock().unwrap();
        while s.pending.is_none() && !s.stopped {
            s = self.ready.wait(s).unwrap();
        }
        if s.stopped {
            return 0;
        }
        let (id, event) = s.pending.take().unwrap();
        let kind = event.kind();
        s.current = Some((id, event));
        s.drawing.clear();
        s.tip_lines.clear();
        s.tip_line.clear();
        kind
    }

    fn with_current<T>(&self, f: impl FnOnce(&Event) -> T, none: T) -> T {
        self.state.lock().unwrap().current.as_ref().map_or(none, |(_, e)| f(e))
    }

    fn draw(&self, draw: Draw) {
        let mut s = self.state.lock().unwrap();
        if s.drawing.len() < 1024 {
            s.drawing.push(draw);
        }
    }

    /// Java side: one fact about the game (empty when Fusion did not give it).
    fn fact(&self, key: &str) -> String {
        self.state.lock().unwrap().facts.get(key).cloned().unwrap_or_default()
    }

    fn tooltip_piece(&self, piece: Piece) {
        let mut s = self.state.lock().unwrap();
        if s.tip_line.len() < 64 {
            s.tip_line.push(piece);
        }
    }

    fn tooltip_line_end(&self) {
        let mut s = self.state.lock().unwrap();
        let line = std::mem::take(&mut s.tip_line);
        if s.tip_lines.len() < 64 {
            s.tip_lines.push(line);
        }
    }

    fn event_done(&self) {
        let mut s = self.state.lock().unwrap();
        let Some((id, event)) = s.current.take() else { return };
        match event {
            Event::Frame => s.shown = std::mem::take(&mut s.drawing),
            tooltip => {
                if s.tips.len() >= TOOLTIP_CACHE {
                    s.tips.clear();
                }
                let lines = std::mem::take(&mut s.tip_lines);
                s.tips.insert(tooltip, lines);
            }
        }
        s.done = id;
        self.ready.notify_all();
    }

    /// Fusion side: hands `event` over and waits for its answer at most `wait`.
    fn ask(&self, event: Event, wait: Duration) {
        let mut s = self.state.lock().unwrap();
        if s.stopped {
            return;
        }
        s.next_id += 1;
        let id = s.next_id;
        s.pending = Some((id, event));
        self.ready.notify_all();
        drop(self.ready.wait_timeout_while(s, wait, |s| s.done < id && !s.stopped).unwrap());
    }

    /// The newest HUD drawing after at most `wait`; `facts` is what the Java side may ask about the game.
    fn frame(&self, facts: HashMap<String, String>, wait: Duration) -> Vec<Draw> {
        self.state.lock().unwrap().facts = facts;
        self.ask(Event::Frame, wait);
        self.state.lock().unwrap().shown.clone()
    }

    /// The lines the Java side adds to this tooltip; `None` while it has not answered yet.
    fn tooltip(&self, event: Event, wait: Duration) -> Option<Vec<Vec<Piece>>> {
        if let Some(lines) = self.state.lock().unwrap().tips.get(&event) {
            return Some(lines.clone());
        }
        self.ask(event.clone(), wait);
        self.state.lock().unwrap().tips.get(&event).cloned()
    }

    fn stop(&self) {
        self.state.lock().unwrap().stopped = true;
        self.ready.notify_all();
    }
}

/// An RGB colour from Java (no alpha) becomes opaque.
pub fn argb(color: i32) -> u32 {
    let c = color as u32;
    if c >> 24 == 0 { c | 0xFF00_0000 } else { c }
}

/// Text colours as `GuiGraphicsExtractor.text` takes them: ARGB, so a colour with no alpha draws nothing (vanilla's
/// rule); the old `draw_string` call kept RGB as opaque ([`argb`]).
pub fn text_argb(color: i32) -> u32 {
    color as u32
}

/// A sprite draw from the facade: `src` with a negative width is the whole sprite.
pub fn sprite(name: String, dst: [i32; 4], src: [f32; 4], color: i32) -> Draw {
    let src = (src[2] >= 0.0 && src.iter().all(|v| v.is_finite())).then_some(src);
    Draw::Sprite { name, src, dst: dst.map(|v| v as f32), argb: color as u32 }
}

/// A tooltip line from its pieces: each piece keeps its colour.
pub fn tooltip_text(pieces: &[Piece]) -> Text {
    let mut line = Text::literal("");
    for p in pieces {
        let mut piece = Text::literal(p.text.clone());
        if p.color >= 0 {
            let mut style = TextStyle::default();
            style.color = Some(format!("#{:06X}", p.color & 0xFF_FFFF));
            piece = piece.with_style(style);
        }
        line = line.append(piece);
    }
    line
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
    linker.func_wrap("facade", "next_event", |c: Caller<'_, Arc<Shared>>| c.data().next_event())?;
    linker.func_wrap("facade", "event_done", |c: Caller<'_, Arc<Shared>>| c.data().event_done())?;
    linker.func_wrap("facade", "event_text", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, cap: i32| {
        let text = c.data().with_current(|e| e.text().to_owned(), String::new());
        let bytes = text.as_bytes();
        let n = bytes.len().min(usize::try_from(cap).unwrap_or(0));
        write(&mut c, ptr, &bytes[..n]);
        bytes.len() as i32
    })?;
    linker.func_wrap("facade", "event_int", |c: Caller<'_, Arc<Shared>>, i: i32| c.data().with_current(|e| e.int(i), 0))?;
    linker.func_wrap("facade", "draw_string", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, x: i32, y: i32, color: i32| {
        if let Some(bytes) = read(&mut c, ptr, len.clamp(0, 4096)) {
            c.data().draw(Draw::Text { text: String::from_utf8_lossy(&bytes).into_owned(), at: [x as f32, y as f32], argb: argb(color), shadow: true });
        }
    })?;
    linker.func_wrap("facade", "draw_text", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, x: i32, y: i32, color: i32, shadow: i32| {
        if let Some(bytes) = read(&mut c, ptr, len.clamp(0, 4096)) {
            c.data().draw(Draw::Text { text: String::from_utf8_lossy(&bytes).into_owned(), at: [x as f32, y as f32], argb: text_argb(color), shadow: shadow != 0 });
        }
    })?;
    linker.func_wrap(
        "facade",
        "draw_sprite",
        |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, x: i32, y: i32, w: i32, h: i32, sx: f32, sy: f32, sw: f32, sh: f32, color: i32| {
            if let Some(bytes) = read(&mut c, ptr, len.clamp(0, 512)) {
                c.data().draw(sprite(String::from_utf8_lossy(&bytes).into_owned(), [x, y, w, h], [sx, sy, sw, sh], color));
            }
        },
    )?;
    linker.func_wrap("facade", "fill", |c: Caller<'_, Arc<Shared>>, x0: i32, y0: i32, x1: i32, y1: i32, color: i32| {
        c.data().draw(Draw::Fill { rect: corners(x0, y0, x1, y1), argb: color as u32 });
    })?;
    linker.func_wrap("facade", "draw_item", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, x: i32, y: i32, size: i32| {
        if let Some(bytes) = read(&mut c, ptr, len.clamp(0, 512)) {
            c.data().draw(Draw::Item { id: String::from_utf8_lossy(&bytes).into_owned(), at: [x as f32, y as f32], size: size as f32 });
        }
    })?;
    linker.func_wrap("facade", "query", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, buf: i32, cap: i32| {
        let Some(key) = read(&mut c, ptr, len.clamp(0, 512)) else { return 0 };
        let value = c.data().fact(&String::from_utf8_lossy(&key));
        let bytes = value.as_bytes();
        let n = bytes.len().min(usize::try_from(cap).unwrap_or(0));
        write(&mut c, buf, &bytes[..n]);
        bytes.len() as i32
    })?;
    linker.func_wrap("facade", "tooltip_piece", |mut c: Caller<'_, Arc<Shared>>, ptr: i32, len: i32, color: i32| {
        if let Some(bytes) = read(&mut c, ptr, len.clamp(0, 4096)) {
            c.data().tooltip_piece(Piece { text: String::from_utf8_lossy(&bytes).into_owned(), color });
        }
    })?;
    linker.func_wrap("facade", "tooltip_line_end", |c: Caller<'_, Arc<Shared>>| c.data().tooltip_line_end())?;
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

/// The "in real time" mode: a real Java machine (the command of `args`, one argument per line, as Igor's Box writes it)
/// runs the real Fabric Loader + Mixin with the facade and answers the same events through a Unix socket: Fusion sends
/// an event (kind u8, text u16+UTF-8, four i32 big-endian); the Java side answers with 'D' draw (x, y, colour, text),
/// 'P' tooltip piece (colour, text), 'L' end of a tooltip line and 'E' event done.
#[cfg(unix)]
fn start_jvm(args: &str) -> std::io::Result<Arc<Shared>> {
    use std::io::{BufRead, BufReader, Error};
    use std::os::unix::net::UnixListener;
    let text = std::fs::read_to_string(args)?;
    let argv: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    let (java, rest) = argv.split_first().ok_or_else(|| Error::other("empty command"))?;
    let socket = std::env::temp_dir().join(format!("fusion-java-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let lang = std::env::var("FUSION_JAVA_LANG").unwrap_or_else(|_| "en_us".into());
    let mut child = std::process::Command::new(java)
        .arg(format!("-Dfusion.socket={}", socket.display()))
        .arg(format!("-Dfusion.lang={lang}"))
        .args(rest)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    for out in [child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|e| Box::new(e) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                log::info!("[java_bridge/jvm] {line}");
            }
        });
    }
    let shared = Arc::new(Shared::default());
    let ended = shared.clone();
    std::thread::Builder::new().name("java-bridge-jvm".into()).spawn(move || {
        let result = (|| {
            listener.set_nonblocking(true)?;
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline => {
                        if let Ok(Some(status)) = child.try_wait() {
                            return Err(Error::other(format!("the Java machine ended before connecting ({status})")));
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(e) => return Err(e),
                }
            };
            let _ = std::fs::remove_file(&socket);
            stream.set_nonblocking(false)?;
            log::info!("[java_bridge] the Java machine is connected");
            pump(&ended, stream)
        })();
        if let Err(e) = result {
            log::warn!("[java_bridge] the Java machine stopped: {e}");
        }
        ended.stop();
        let _ = child.kill();
        let _ = child.wait();
    })?;
    Ok(shared)
}

/// Hands each event to the Java machine and its answer back, until either side stops.
#[cfg(unix)]
fn pump(shared: &Shared, stream: std::os::unix::net::UnixStream) -> std::io::Result<()> {
    use std::io::{BufReader, BufWriter, Error, Read, Write};
    let mut w = BufWriter::new(stream.try_clone()?);
    let mut r = BufReader::new(stream);
    fn int(r: &mut impl Read) -> std::io::Result<i32> {
        let mut b = [0; 4];
        r.read_exact(&mut b)?;
        Ok(i32::from_be_bytes(b))
    }
    fn text(r: &mut impl Read) -> std::io::Result<String> {
        let mut n = [0; 2];
        r.read_exact(&mut n)?;
        let mut b = vec![0; usize::from(u16::from_be_bytes(n))];
        r.read_exact(&mut b)?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
    loop {
        let kind = shared.next_event();
        let (name, ints) = shared.with_current(|e| (e.text().to_owned(), [0, 1, 2, 3].map(|i| e.int(i))), (String::new(), [0; 4]));
        let name = &name.as_bytes()[..name.len().min(u16::MAX as usize)];
        w.write_all(&[kind as u8])?;
        w.write_all(&(name.len() as u16).to_be_bytes())?;
        w.write_all(name)?;
        for i in ints {
            w.write_all(&i.to_be_bytes())?;
        }
        w.flush()?;
        if kind == 0 {
            return Ok(());
        }
        loop {
            let mut tag = [0; 1];
            r.read_exact(&mut tag)?;
            match tag[0] {
                b'E' => {
                    shared.event_done();
                    break;
                }
                b'D' => {
                    let (x, y, color) = (int(&mut r)?, int(&mut r)?, int(&mut r)?);
                    let t = text(&mut r)?;
                    shared.draw(Draw::Text { text: t, at: [x as f32, y as f32], argb: argb(color), shadow: true });
                }
                b'T' => {
                    let (x, y, color, shadow) = (int(&mut r)?, int(&mut r)?, int(&mut r)?, int(&mut r)?);
                    let t = text(&mut r)?;
                    shared.draw(Draw::Text { text: t, at: [x as f32, y as f32], argb: text_argb(color), shadow: shadow != 0 });
                }
                b'S' => {
                    let dst = [int(&mut r)?, int(&mut r)?, int(&mut r)?, int(&mut r)?];
                    let src = [int(&mut r)?, int(&mut r)?, int(&mut r)?, int(&mut r)?].map(|b| f32::from_bits(b as u32));
                    let color = int(&mut r)?;
                    let name = text(&mut r)?;
                    shared.draw(sprite(name, dst, src, color));
                }
                b'F' => {
                    let (x0, y0, x1, y1, color) = (int(&mut r)?, int(&mut r)?, int(&mut r)?, int(&mut r)?, int(&mut r)?);
                    shared.draw(Draw::Fill { rect: corners(x0, y0, x1, y1), argb: color as u32 });
                }
                b'I' => {
                    let (x, y, size) = (int(&mut r)?, int(&mut r)?, int(&mut r)?);
                    let id = text(&mut r)?;
                    shared.draw(Draw::Item { id, at: [x as f32, y as f32], size: size as f32 });
                }
                b'Q' => {
                    let value = shared.fact(&text(&mut r)?);
                    let bytes = &value.as_bytes()[..value.len().min(u16::MAX as usize)];
                    w.write_all(&(bytes.len() as u16).to_be_bytes())?;
                    w.write_all(bytes)?;
                    w.flush()?;
                }
                b'P' => {
                    let color = int(&mut r)?;
                    let t = text(&mut r)?;
                    shared.tooltip_piece(Piece { text: t, color });
                }
                b'L' => shared.tooltip_line_end(),
                other => return Err(Error::other(format!("unknown answer {other}"))),
            }
        }
    }
}

#[derive(Default)]
struct JavaBridge {
    running: OnceLock<Option<Arc<Shared>>>,
    item_ids: OnceLock<HashMap<ItemKey, String>>,
    item_keys: OnceLock<HashMap<String, ItemKey>>,
    /// The widths of the printable ASCII characters in the game's font, measured once ("font.ascii").
    ascii: OnceLock<String>,
}

impl JavaBridge {
    fn shared(&self) -> Option<&Arc<Shared>> {
        self.running
            .get_or_init(|| {
                let var = |name| std::env::var(name).ok().filter(|p: &String| !p.is_empty());
                if let Some(path) = var("FUSION_JAVA_MOD") {
                    return start(&path).map_err(|e| log::warn!("[java_bridge] {path}: {e:#}")).ok();
                }
                #[cfg(unix)]
                if let Some(args) = var("FUSION_JAVA_JVM") {
                    return start_jvm(&args).map_err(|e| log::warn!("[java_bridge] {args}: {e}")).ok();
                }
                None
            })
            .as_ref()
    }

    /// What the facade may ask about the game this frame ([`Shared::fact`]).
    fn facts(&self, host: &dyn ClientHost, size: [f32; 2]) -> HashMap<String, String> {
        let mut f = HashMap::new();
        f.insert("gui.width".into(), (size[0] as i32).to_string());
        f.insert("gui.height".into(), (size[1] as i32).to_string());
        // what the crosshair is on: "player", "living" (another living entity), "entity", or nothing
        if let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target() {
            let kind = if host.player_skin(entity).is_some() {
                "player"
            } else if host.living(entity).is_some() {
                "living"
            } else {
                "entity"
            };
            f.insert("crosshair.entity".into(), kind.into());
        }
        f.insert("crosshair.living".into(), if host.crosshair_living() { "1" } else { "0" }.into());
        f
    }

    fn item_key(&self, host: &dyn ClientHost, id: &str) -> Option<ItemKey> {
        let keys = self.item_keys.get_or_init(|| host.item_ids().into_iter().filter_map(|i| Some((i.to_string(), host.item_key(&i)?))).collect());
        keys.get(id).copied()
    }

    fn item_id(&self, host: &dyn ClientHost, item: ItemKey) -> Option<String> {
        let ids = self.item_ids.get_or_init(|| {
            host.item_ids().into_iter().filter_map(|id| Some((host.item_key(&id)?, id.to_string()))).collect()
        });
        ids.get(&item).cloned()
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
        let ascii = self.ascii.get_or_init(|| (32u8..=126).map(|c| (draw.text_width(&char::from(c).to_string()).round() as i32).to_string()).collect::<Vec<_>>().join(","));
        let mut facts = self.facts(host, draw.size());
        facts.insert("font.ascii".into(), ascii.clone());
        for d in shared.frame(facts, FRAME_WAIT) {
            match d {
                Draw::Text { text, at, argb, shadow } => draw.text(&text, at, argb, shadow),
                Draw::Sprite { name, src: Some(src), dst, argb } => {
                    draw.sprite(&name, src, dst, Some(argb));
                }
                Draw::Sprite { name, src: None, dst, argb } => draw.gui_nine_slice(&name, dst, argb),
                Draw::Fill { rect, argb } => draw.fill(rect, argb),
                Draw::Item { id, at, size } => {
                    if let Some(key) = self.item_key(host, &id) {
                        draw.item(key, at, size);
                    }
                }
            }
        }
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        if !host.on(ID) {
            return;
        }
        let Some(shared) = self.shared() else { return };
        let stack = event.stack;
        let Some(item) = self.item_id(host, stack.item()) else { return };
        let ask = Event::Tooltip {
            item,
            damage: stack.damage() as i32,
            max_damage: host.max_damage(stack.item()).unwrap_or(0) as i32,
            flags: i32::from(event.advanced) | i32::from(event.creative) << 1,
            count: stack.count() as i32,
        };
        for line in shared.tooltip(ask, FRAME_WAIT).unwrap_or_default() {
            event.lines.push((tooltip_text(&line), u32::MAX));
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

    fn text_of(d: &Draw) -> &str {
        match d {
            Draw::Text { text, .. } => text,
            _ => "",
        }
    }

    fn tip(damage: i32) -> Event {
        Event::Tooltip { item: "minecraft:diamond_sword".into(), damage, max_damage: 1561, flags: 0, count: 1 }
    }

    /// A Java side that answers frames with "frame N" and tooltips with the damage it was given.
    fn java(shared: Arc<Shared>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut frames = 0;
            loop {
                match shared.next_event() {
                    0 => break,
                    1 => {
                        shared.draw(Draw::Text { text: format!("frame {frames}"), at: [1.0, 2.0], argb: 1, shadow: true });
                        frames += 1;
                    }
                    _ => {
                        let damage = shared.with_current(|e| e.int(0), -1);
                        shared.tooltip_piece(Piece { text: format!("damage {damage}"), color: 0x55FF55 });
                        shared.tooltip_line_end();
                    }
                }
                shared.event_done();
            }
        })
    }

    #[test]
    fn frames_and_tooltips_get_their_answers() {
        let shared = Arc::new(Shared::default());
        let t = java(shared.clone());
        let wait = Duration::from_secs(5);
        assert_eq!(text_of(&shared.frame(HashMap::new(), wait)[0]), "frame 0");
        assert_eq!(shared.tooltip(tip(100), wait).unwrap(), [vec![Piece { text: "damage 100".into(), color: 0x55FF55 }]]);
        assert_eq!(text_of(&shared.frame(HashMap::new(), wait)[0]), "frame 1");
        assert_eq!(shared.tooltip(tip(7), wait).unwrap()[0][0].text, "damage 7");
        shared.stop();
        t.join().unwrap();
    }

    #[test]
    fn a_tooltip_asked_again_comes_from_the_cache() {
        let shared = Arc::new(Shared::default());
        let t = java(shared.clone());
        shared.tooltip(tip(1), Duration::from_secs(5)).unwrap();
        shared.stop();
        t.join().unwrap();
        // the Java side is gone: only the cache can answer
        assert_eq!(shared.tooltip(tip(1), Duration::ZERO).unwrap()[0][0].text, "damage 1");
        assert!(shared.tooltip(tip(2), Duration::ZERO).is_none());
    }

    #[test]
    fn a_slow_java_side_never_holds_a_frame_longer_than_the_wait() {
        let shared = Shared::default();
        let t = std::time::Instant::now();
        assert!(shared.frame(HashMap::new(), Duration::from_millis(5)).is_empty());
        assert!(shared.tooltip(tip(3), Duration::from_millis(5)).is_none());
        assert!(t.elapsed() < Duration::from_millis(500));
    }

    /// The socket protocol of the real-time mode, with a fake Java machine on the other end.
    #[cfg(unix)]
    #[test]
    fn the_socket_protocol_carries_events_and_answers() {
        use std::io::{Read, Write};
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let shared = Arc::new(Shared::default());
        let pumping = shared.clone();
        let pump = std::thread::spawn(move || pump(&pumping, ours));
        let java = std::thread::spawn(move || {
            let mut events = 0;
            loop {
                let mut head = [0; 3];
                theirs.read_exact(&mut head).unwrap();
                let mut name = vec![0; usize::from(u16::from_be_bytes([head[1], head[2]]))];
                theirs.read_exact(&mut name).unwrap();
                let mut ints = [0; 16];
                theirs.read_exact(&mut ints).unwrap();
                if head[0] == 0 {
                    return events;
                }
                events += 1;
                let mut out = Vec::new();
                let text = |out: &mut Vec<u8>, t: &str| {
                    out.extend((t.len() as u16).to_be_bytes());
                    out.extend(t.as_bytes());
                };
                if head[0] == 1 {
                    // asks a fact first: the answer comes back on the socket before anything else
                    let mut q = vec![b'Q'];
                    text(&mut q, "gui.width");
                    theirs.write_all(&q).unwrap();
                    let mut n = [0; 2];
                    theirs.read_exact(&mut n).unwrap();
                    let mut v = vec![0; usize::from(u16::from_be_bytes(n))];
                    theirs.read_exact(&mut v).unwrap();
                    out.push(b'D');
                    for v in [3i32, 4, 0xffcc00] {
                        out.extend(v.to_be_bytes());
                    }
                    text(&mut out, &format!("hud {}", String::from_utf8_lossy(&v)));
                    out.push(b'S');
                    for v in [10i32, 20, 15, 15] {
                        out.extend(v.to_be_bytes());
                    }
                    for v in [-1.0f32, 0.0, -1.0, 0.0] {
                        out.extend(v.to_bits().to_be_bytes());
                    }
                    out.extend((-1i32).to_be_bytes());
                    text(&mut out, "crosshairindicator:crosshair");
                    out.push(b'F');
                    for v in [5i32, 6, 1, 2, 0x8000_0000u32 as i32] {
                        out.extend(v.to_be_bytes());
                    }
                    out.push(b'I');
                    for v in [1i32, 2, 16] {
                        out.extend(v.to_be_bytes());
                    }
                    text(&mut out, "minecraft:stone");
                } else {
                    let damage = i32::from_be_bytes(ints[0..4].try_into().unwrap());
                    out.push(b'P');
                    out.extend((-1i32).to_be_bytes());
                    text(&mut out, &format!("{} {damage}", String::from_utf8_lossy(&name)));
                    out.push(b'L');
                }
                out.push(b'E');
                theirs.write_all(&out).unwrap();
            }
        });
        let wait = Duration::from_secs(5);
        let frame = shared.frame(HashMap::from([("gui.width".to_owned(), "427".to_owned())]), wait);
        assert_eq!(frame[0], Draw::Text { text: "hud 427".into(), at: [3.0, 4.0], argb: 0xFFFF_CC00, shadow: true });
        assert_eq!(frame[1], Draw::Sprite { name: "crosshairindicator:crosshair".into(), src: None, dst: [10.0, 20.0, 15.0, 15.0], argb: u32::MAX });
        assert_eq!(frame[2], Draw::Fill { rect: [1.0, 2.0, 4.0, 4.0], argb: 0x8000_0000 });
        assert_eq!(frame[3], Draw::Item { id: "minecraft:stone".into(), at: [1.0, 2.0], size: 16.0 });
        let lines = shared.tooltip(tip(42), wait).unwrap();
        assert_eq!(lines, [vec![Piece { text: "minecraft:diamond_sword 42".into(), color: -1 }]]);
        shared.stop();
        assert_eq!(java.join().unwrap(), 2);
        pump.join().unwrap().unwrap();
    }

    #[test]
    fn tooltip_pieces_keep_their_colours() {
        let text = tooltip_text(&[Piece { text: "Durability: ".into(), color: 0xAAAAAA }, Piece { text: "10".into(), color: -1 }]);
        assert_eq!(text.plain(), "Durability: 10");
        assert_eq!(text.children[0].style.color.as_deref(), Some("#AAAAAA"));
        assert_eq!(text.children[1].style.color, None);
    }
}
