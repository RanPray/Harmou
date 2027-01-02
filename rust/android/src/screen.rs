//! HarmonyOS' screen on Android: gives its programs memory for their pictures and hands these to Android's compositor, which
//! puts the layers together without a copy. The other side is `rust/drivers`. Uses Android's own functions of libandroid and
//! libnativewindow (Android 10 and later).
use harmou::atlas::{Atlas, Weight, SIZE};
use link::{format, what, Head, Layer, Message, LAYERS, SOCKET};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

type Raw = *mut c_void;
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Description { w: u32, h: u32, layers: u32, format: u32, usage: u64, stride: u32, rest: u32, rest2: u64 }
#[repr(C)]
struct Area { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)]
struct NativeHandle { version: c_int, fds: c_int, ints: c_int, data: [c_int; 0] }

#[link(name = "nativewindow")]
extern "C" {
    fn AHardwareBuffer_allocate(d: *const Description, out: *mut Raw) -> c_int;
    fn AHardwareBuffer_describe(b: Raw, d: *mut Description);
    fn AHardwareBuffer_release(b: Raw);
    fn AHardwareBuffer_lock(b: Raw, usage: u64, fence: c_int, rect: *const Area, data: *mut Raw) -> c_int;
    fn AHardwareBuffer_unlock(b: Raw, fence: *mut c_int) -> c_int;
    fn ANativeWindow_acquire(w: Raw);
    fn ANativeWindow_release(w: Raw);
}
#[link(name = "android")]
extern "C" {
    fn ASurfaceControl_createFromWindow(w: Raw, name: *const c_char) -> Raw;
    fn ASurfaceControl_create(parent: Raw, name: *const c_char) -> Raw;
    fn ASurfaceControl_release(s: Raw);
    fn ASurfaceTransaction_create() -> Raw;
    fn ASurfaceTransaction_delete(t: Raw);
    fn ASurfaceTransaction_apply(t: Raw);
    fn ASurfaceTransaction_reparent(t: Raw, s: Raw, parent: Raw);
    fn ASurfaceTransaction_setFrameRate(t: Raw, s: Raw, hz: f32, fit: i8);
    fn ASurfaceTransaction_setVisibility(t: Raw, s: Raw, v: i8);
    fn ASurfaceTransaction_setZOrder(t: Raw, s: Raw, z: i32);
    fn ASurfaceTransaction_setBuffer(t: Raw, s: Raw, b: Raw, fence: c_int);
    fn ASurfaceTransaction_setGeometry(t: Raw, s: Raw, from: *const Area, to: *const Area, turn: i32);
    fn ASurfaceTransaction_setBufferTransparency(t: Raw, s: Raw, v: i8);
    fn ASurfaceTransaction_setBufferAlpha(t: Raw, s: Raw, v: f32);
    fn ASurfaceTransaction_setColor(t: Raw, s: Raw, r: f32, g: f32, b: f32, a: f32, space: i32);
    fn ASurfaceTransaction_setOnComplete(t: Raw, data: Raw, f: extern "C" fn(Raw, Raw));
    fn ASurfaceTransactionStats_getASurfaceControls(stats: Raw, controls: *mut *mut Raw, len: *mut usize);
    fn ASurfaceTransactionStats_releaseASurfaceControls(controls: *mut Raw);
    fn ASurfaceTransactionStats_getPreviousReleaseFenceFd(stats: Raw, s: Raw) -> c_int;
    fn AChoreographer_getInstance() -> Raw;
    fn AChoreographer_postFrameCallback64(c: Raw, f: extern "C" fn(i64, Raw), data: Raw);
    fn ALooper_prepare(options: c_int) -> Raw;
    fn ALooper_pollOnce(ms: c_int, fd: *mut c_int, events: *mut c_int, data: *mut Raw) -> c_int;
}

/// Android's memory for a picture.
struct Buffer(Raw);
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}
impl Drop for Buffer { fn drop(&mut self) { unsafe { AHardwareBuffer_release(self.0) } } }

/// A part of Android's picture, which one layer is shown in.
struct Surface(Raw);
unsafe impl Send for Surface {}
unsafe impl Sync for Surface {}
impl Drop for Surface { fn drop(&mut self) { unsafe { ASurfaceControl_release(self.0) } } }

struct Window { root: Surface, layers: Vec<Arc<Surface>>, shown: [Option<Arc<Buffer>>; LAYERS], visible: [bool; LAYERS], meter: Option<(Surface, Buffer)>, native: Raw }
unsafe impl Send for Window {}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let t = ASurfaceTransaction_create();
            ASurfaceTransaction_reparent(t, self.root.0, std::ptr::null_mut());
            ASurfaceTransaction_apply(t);
            ASurfaceTransaction_delete(t);
            ANativeWindow_release(self.native);
        }
    }
}

struct Frame {
    layers: Vec<Layer>,
    fences: Vec<OwnedFd>,
    buffers: HashMap<u64, Arc<Buffer>>,
}

#[derive(Default)]
struct Screen {
    pictures: Mutex<HashMap<u64, Arc<Buffer>>>,
    window: Mutex<Option<Window>>,
    last: Mutex<Option<Arc<Frame>>>,
    presented: AtomicU64,
    size: Mutex<Head>,
    display: Mutex<Option<Arc<OwnedFd>>>,
    count: AtomicU64,
    received: AtomicU64,
    pixels: AtomicU8,
    sampled_at: Mutex<Option<Instant>>,
}
static SCREEN: OnceLock<Screen> = OnceLock::new();
fn screen() -> &'static Screen { SCREEN.get_or_init(Screen::default) }

/// How many pictures HarmonyOS has shown.
pub fn count() -> u64 { screen().count.load(Relaxed) }
pub fn presented() -> u64 { screen().presented.load(Relaxed) }

const BLACK: u8 = 1;
const VISIBLE: u8 = 2;

/// A confirmed black buffer is never sufficient to open the guest. Where
/// buffers cannot be sampled, an actual launcher-ready event is the fallback.
pub fn ready_to_open(launcher_ready: bool) -> bool {
    match screen().pixels.load(Relaxed) {
        VISIBLE => true,
        BLACK => false,
        _ => launcher_ready && count() > 0,
    }
}

pub struct Listener(Arc<OwnedFd>);

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe { libc::shutdown(self.0.as_raw_fd(), libc::SHUT_RDWR); }
        if let Some(display) = screen().display.lock().unwrap().take() {
            unsafe { libc::shutdown(display.as_raw_fd(), libc::SHUT_RDWR); }
        }
        *screen().last.lock().unwrap() = None;
        screen().pictures.lock().unwrap().clear();
    }
}

/// Listens for HarmonyOS, whose "/" is `root`. The size is that of its screen for as long as it runs.
pub fn open(root: &Path, w: i32, h: i32, hz: i32, dpi: i32) -> std::io::Result<Listener> {
    *screen().size.lock().unwrap() = Head { what: what::HELLO, n: 1, w, h, hz, dpi, ..Default::default() };
    screen().count.store(0, Relaxed);
    screen().presented.store(0, Relaxed);
    screen().received.store(0, Relaxed);
    screen().pixels.store(0, Relaxed);
    *screen().sampled_at.lock().unwrap() = None;
    *screen().last.lock().unwrap() = None;
    let path = root.join(&SOCKET[1..]);
    std::fs::create_dir_all(path.parent().unwrap())?;
    let _ = std::fs::remove_file(&path);
    // The path is longer than a socket's name may be, so it is told from its folder.
    let folder = std::fs::File::open(path.parent().unwrap())?;
    let name = format!("/proc/self/fd/{}/{}", folder.as_raw_fd(), path.file_name().unwrap().to_str().unwrap());
    let s = unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0);
        if fd < 0 { return Err(std::io::Error::last_os_error()); }
        let s = OwnedFd::from_raw_fd(fd);
        let mut a: libc::sockaddr_un = std::mem::zeroed();
        a.sun_family = libc::AF_UNIX as _;
        for (to, c) in a.sun_path.iter_mut().zip(name.bytes()) { *to = c as _; }
        if libc::bind(fd, (&a as *const libc::sockaddr_un).cast(), size_of::<libc::sockaddr_un>() as u32) != 0 || libc::listen(fd, 64) != 0 { return Err(std::io::Error::last_os_error()); }
        s
    };
    let s = Arc::new(s);
    let server = s.clone();
    std::thread::spawn(move || loop {
        let fd = unsafe { libc::accept4(server.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC) };
        if fd < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted { continue; }
            if e.raw_os_error() != Some(libc::EINVAL) { log::warn!("screen: {e}"); }
            break;
        }
        let c = Arc::new(unsafe { OwnedFd::from_raw_fd(fd) });
        std::thread::spawn(move || serve(c));
    });
    Ok(Listener(s))
}

fn serve(c: Arc<OwnedFd>) {
    while let Some((m, fds)) = Message::receive(&*c) {
        let ok = match m.head.what {
            what::ALLOCATE => {
                let memory = allocate(&m.head);
                let mut a = Message::new(what::HELLO);
                a.head.n = memory.is_some() as u32;
                let fds: Vec<RawFd> = memory.iter().map(|m| m.as_raw_fd()).collect();
                a.send(&*c, &fds)
            }
            what::FREE => { screen().pictures.lock().unwrap().remove(&m.head.number); true }
            what::DISPLAY => {
                let size = *screen().size.lock().unwrap();
                if !(Message { head: size, ..Default::default() }).send(&*c, &[]) { break; }
                *screen().display.lock().unwrap() = Some(c.clone());
                log::info!("HarmonyOS opens its screen: {}x{} at {} Hz", size.w, size.h, size.hz);
                beat();
                true
            }
            what::SHOW => { show(&c, &m, fds); true }
            what::POWER => { log::info!("HarmonyOS' screen: {}", if m.head.n == 0 { "on" } else { "off" }); true }
            _ => true,
        };
        if !ok { break; }
    }
}

/// The file behind Android's memory, in which the picture of `need` bytes lies from the start.
fn file_of(b: &Buffer, need: u64) -> Option<BorrowedFd<'static>> {
    type Get = unsafe extern "C" fn(Raw) -> *const NativeHandle;
    static GET: OnceLock<Option<Get>> = OnceLock::new();
    let get = (*GET.get_or_init(|| unsafe {
        let l = libc::dlopen(c"libnativewindow.so".as_ptr(), libc::RTLD_NOW);
        let f = if l.is_null() { l } else { libc::dlsym(l, c"AHardwareBuffer_getNativeHandle".as_ptr()) };
        (!f.is_null()).then(|| std::mem::transmute::<Raw, Get>(f))
    }))?;
    unsafe {
        let h = get(b.0);
        if h.is_null() { return None; }
        let fds = std::slice::from_raw_parts((*h).data.as_ptr(), (*h).fds.max(0) as usize);
        // Some allocators put smaller files of their own before it.
        fds.iter().copied().find(|f| *f >= 0 && u64::try_from(libc::lseek(*f, 0, libc::SEEK_END)).is_ok_and(|size| size >= need)).map(|f| BorrowedFd::borrow_raw(f))
    }
}

fn allocate(a: &Head) -> Option<OwnedFd> {
    const NOTES: u64 = 8192;
    let need = a.size.next_multiple_of(4096) + NOTES;
    // Plain memory, that is never shown, is one row of bytes.
    let (w, h, f, usage) = if a.w > 0 {
        (a.stride / format::step(a.format), need.div_ceil(a.stride.max(1) as u64) as u32, format::android(a.format)?, 0x33 | 0x100 | 0x200 | 0x800)
    } else { (a.size as u32, 1, 0x21, 0x33 | 1 << 24) };
    let mut d = Description { w, h, layers: 1, format: f, usage, ..Default::default() };
    let mut b: Raw = std::ptr::null_mut();
    let e = unsafe { AHardwareBuffer_allocate(&d, &mut b) };
    if e != 0 { log::warn!("no memory for a picture of {}x{}, format {}: {e}", a.w, a.h, a.format); return None; }
    let b = Buffer(b);
    unsafe { AHardwareBuffer_describe(b.0, &mut d); }
    if a.w > 0 && d.stride * format::step(a.format) != a.stride { log::warn!("rows of {} points, {} wanted", d.stride, w); return None; }
    let Some(file) = file_of(&b, if a.w > 0 { need } else { a.size }) else { log::warn!("Android's memory for pictures has no file to share"); return None };
    let file = file.try_clone_to_owned().ok()?;
    if a.w > 0 {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(file.as_raw_fd(), &mut st) } != 0 { return None; }
        screen().pictures.lock().unwrap().insert(st.st_ino, Arc::new(b));
    }
    Some(file)
}

/// The app's window, or None while it has none or shows its own pages. `native`: an ANativeWindow.
/// Whether somebody can see HarmonyOS' screen.
pub fn watched() -> bool { screen().window.lock().unwrap().is_some() }

pub fn set_window(native: Option<Raw>) -> bool {
    let s = screen();
    let mut w = s.window.lock().unwrap();
    if native.is_some_and(|native| w.as_ref().is_some_and(|w| w.native == native)) { return true; }
    *w = native.and_then(|native| unsafe {
        let root = ASurfaceControl_createFromWindow(native, c"HarmonyOS".as_ptr());
        if root.is_null() { log::warn!("no surface for HarmonyOS"); return None; }
        ANativeWindow_acquire(native);
        let root = Surface(root);
        let mut layers = Vec::with_capacity(LAYERS);
        for _ in 0..LAYERS {
            let layer = ASurfaceControl_create(root.0, c"HarmonyOS layer".as_ptr());
            if layer.is_null() {
                ANativeWindow_release(native);
                log::warn!("Android could not create a HarmonyOS layer");
                return None;
            }
            layers.push(Arc::new(Surface(layer)));
        }
        let t = ASurfaceTransaction_create();
        ASurfaceTransaction_setZOrder(t, root.0, 1);
        ASurfaceTransaction_setFrameRate(t, root.0, s.size.lock().unwrap().hz as f32, 0);
        ASurfaceTransaction_setVisibility(t, root.0, 1);
        ASurfaceTransaction_apply(t);
        ASurfaceTransaction_delete(t);
        Some(Window { root, layers, shown: [const { None }; LAYERS], visible: [false; LAYERS], meter: None, native })
    });
    if let Some(w) = w.as_mut() {
        if let Some(frame) = s.last.lock().unwrap().clone() {
            put(w, &frame.layers, &frame.fences, Some(&frame.buffers), None);
        }
    }
    w.is_some()
}

#[cfg(feature = "emulator")]
pub fn cached_frame() -> bool { screen().last.lock().unwrap().is_some() }

struct Flight {
    display: Option<(Arc<OwnedFd>, u64)>,
    // Hold each displaced buffer and its layer until the transaction completes.
    before: Vec<(Arc<Surface>, Arc<Buffer>)>,
}

fn shown(display: &OwnedFd, number: u64) { let mut m = Message::new(what::SHOWN); m.head.number = number; m.send(display, &[]); }

/// Android has shown a picture: what it replaced is free, once the panel has let go of it.
extern "C" fn complete(flight: Raw, stats: Raw) {
    let f = unsafe { Box::from_raw(flight as *mut Flight) };
    let fences = release_fences(stats, &f.before);
    for fd in fences {
        let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, 100); }
    }
    if let Some((d, n)) = &f.display { screen().presented.fetch_add(1, Relaxed); shown(d, *n); }
}

fn release_fences(stats: Raw, before: &[(Arc<Surface>, Arc<Buffer>)]) -> Vec<OwnedFd> {
    if before.is_empty() || stats.is_null() { return Vec::new(); }
    let mut controls: *mut Raw = std::ptr::null_mut();
    let mut len = 0;
    unsafe {
        ASurfaceTransactionStats_getASurfaceControls(stats, &mut controls, &mut len);
        if controls.is_null() { return Vec::new(); }
        // AOSP aborts if a fence is queried for a layer omitted from these completion stats.
        let reported = std::slice::from_raw_parts(controls, len);
        let fences = before.iter()
            .filter(|(surface, _)| reported.contains(&surface.0))
            .filter_map(|(surface, _)| {
                let fd = ASurfaceTransactionStats_getPreviousReleaseFenceFd(stats, surface.0);
                (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
            })
            .collect();
        ASurfaceTransactionStats_releaseASurfaceControls(controls);
        fences
    }
}

/// Sample the hidden boot frame before acknowledging it to the guest. Log counts only.
fn sample_boot_pixels(frame: &Frame, number: u64) -> Option<u8> {
    if frame.layers.iter().any(|layer| {
        layer.flags & 1 != 0 && layer.to.w > 0 && layer.to.h > 0 && layer.alpha > 0.0
            && (layer.color & 0xff_ff_ff).to_le_bytes()[..3].iter().any(|&color| color >= 24)
    }) {
        return Some(VISIBLE);
    }
    let deadline = Instant::now() + Duration::from_millis(30);
    let mut evidence = None;
    for layer in frame.layers.iter().rev() {
        if layer.flags & 1 != 0 || layer.alpha <= 0.0 || layer.from.w <= 0 || layer.from.h <= 0 {
            continue;
        }
        let Some(buffer) = frame.buffers.get(&layer.memory) else { continue };
        if !matches!(layer.format, format::RGBA | format::RGBX) { continue; }
        if let Some(pixels) = sample_layer(layer, buffer, &frame.fences, number, deadline) {
            if pixels == VISIBLE { return Some(VISIBLE); }
            evidence = Some(pixels);
        }
        if Instant::now() >= deadline { break; }
    }
    evidence
}

fn sample_layer(layer: &Layer, buffer: &Buffer, fds: &[OwnedFd], number: u64, deadline: Instant) -> Option<u8> {
    if let Some(fence) = usize::try_from(layer.fence).ok().and_then(|i| fds.get(i)) {
        let mut entry = libc::pollfd { fd: fence.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let left = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
        if unsafe { libc::poll(&mut entry, 1, left) } <= 0 || entry.revents & libc::POLLIN == 0 {
            log::info!("HarmonyOS frame {number}: acquire fence not ready for pixel sample");
            return None;
        }
    }
    let mut d = Description::default();
    let mut data: Raw = std::ptr::null_mut();
    unsafe {
        AHardwareBuffer_describe(buffer.0, &mut d);
        let (x, y) = (layer.from.x.max(0) as u32, layer.from.y.max(0) as u32);
        let w = (layer.from.w as u32).min(d.w.saturating_sub(x));
        let h = (layer.from.h as u32).min(d.h.saturating_sub(y));
        if !matches!(d.format, 1 | 2) || d.stride < d.w || w == 0 || h == 0 { return None; }
        let status = AHardwareBuffer_lock(buffer.0, 3, -1, std::ptr::null(), &mut data);
        if status != 0 {
            log::info!("HarmonyOS frame {number}: Android buffer CPU read failed ({status})");
            return None;
        }
        let mut lit = 0;
        let mut alpha = 0;
        const GRID: u32 = 24;
        if !data.is_null() {
            for row in 0..GRID {
                let line = (y + (2 * row + 1) * h / (2 * GRID)) as usize * d.stride as usize;
                for col in 0..GRID {
                    let at = line + (x + (2 * col + 1) * w / (2 * GRID)) as usize;
                    let [r, g, b, a] = data.cast::<[u8; 4]>().add(at).read();
                    let opaque = d.format == 2 || a != 0;
                    lit += (opaque && r.max(g).max(b) >= 24) as u32;
                    alpha += opaque as u32;
                }
            }
        }
        let _ = AHardwareBuffer_unlock(buffer.0, std::ptr::null_mut());
        log::info!("HarmonyOS frame {number}: {lit}/{} lit samples, {alpha}/{} nontransparent", GRID * GRID, GRID * GRID);
        if data.is_null() { None } else { Some(if lit > 0 { VISIBLE } else { BLACK }) }
    }
}

fn should_sample(received: u64) -> bool {
    let s = screen();
    if s.pixels.load(Relaxed) == VISIBLE { return false; }
    let mut sampled = s.sampled_at.lock().unwrap();
    if received >= 3 && sampled.is_some_and(|at| at.elapsed() < Duration::from_millis(750)) {
        return false;
    }
    *sampled = Some(Instant::now());
    true
}

fn show(c: &Arc<OwnedFd>, m: &Message, fds: Vec<OwnedFd>) {
    let s = screen();
    let layers = &m.layers[..m.head.n as usize];
    let buffers: HashMap<_, _> = {
        let pictures = s.pictures.lock().unwrap();
        layers.iter().filter_map(|layer| {
            if layer.to.w <= 0 || layer.to.h <= 0 { return None; }
            Some((layer.memory, pictures.get(&layer.memory)?.clone()))
        }).collect()
    };
    let has_buffers = !buffers.is_empty();
    let received = s.received.fetch_add(1, Relaxed);
    if received < 3 {
        log::info!("HarmonyOS frame {}: {} layers, {} Android buffers", m.head.number, layers.len(), buffers.len());
        for l in layers { log::info!("frame layer: memory={}, format={}, src={:?}, dst={:?}, flags={:#x}", l.memory, l.format, l.from, l.to, l.flags); }
    }
    if has_buffers && s.count.fetch_add(1, Relaxed) == 0 {
        log::info!("the first picture of HarmonyOS with an Android buffer");
    }
    let frame = Arc::new(Frame { layers: layers.to_vec(), fences: fds, buffers });
    // Hold the last frame across Back, window replacement, and the guest going idle.
    let mut window = s.window.lock().unwrap();
    if window.is_none() && should_sample(received) {
        drop(window);
        if let Some(pixels) = sample_boot_pixels(&frame, m.head.number) {
            s.pixels.fetch_max(pixels, Relaxed);
        }
        window = s.window.lock().unwrap();
    }
    if has_buffers { *s.last.lock().unwrap() = Some(frame.clone()); }
    if let Some(w) = window.as_mut() {
        put(w, &frame.layers, &frame.fences, Some(&frame.buffers), Some((c.clone(), m.head.number)));
    } else {
        drop(window);
        std::thread::sleep(Duration::from_millis(15));
        shown(c, m.head.number);
    }
}

/// A line over the picture: in the middle and larger, or small in a corner.
pub fn meter(atlas: &mut Atlas, text: &str, scale: f32, size: (u32, u32), middle: bool) {
    let mut window = screen().window.lock().unwrap();
    let Some(w) = window.as_mut() else { return };
    if text.is_empty() {
        if let Some((surface, _)) = w.meter.take() {
            unsafe {
                let t = ASurfaceTransaction_create();
                ASurfaceTransaction_reparent(t, surface.0, std::ptr::null_mut());
                ASurfaceTransaction_apply(t);
                ASurfaceTransaction_delete(t);
            }
        }
        return;
    }
    let (px, tall) = if middle { ((20.0 * scale).round(), 32.0) } else { ((11.0 * scale).round(), 17.0) };
    let pad = (8.0 * scale).round();
    let width = (atlas.measure(Weight::Medium, px, text) + 2.0 * pad).ceil() as u32;
    let high = (tall * scale).ceil() as u32;
    let glyphs = atlas.layout(Weight::Medium, px, text, pad, if middle { 4.0 } else { 2.0 } * scale);
    let mut d = Description { w: width, h: high, layers: 1, format: 1, usage: 0x30 | 0x800, ..Default::default() };
    let mut raw = std::ptr::null_mut();
    let mut bits: Raw = std::ptr::null_mut();
    unsafe {
        if AHardwareBuffer_allocate(&d, &mut raw) != 0 { return; }
        let buffer = Buffer(raw);
        AHardwareBuffer_describe(raw, &mut d);
        if AHardwareBuffer_lock(raw, 0x30, -1, std::ptr::null(), &mut bits) != 0 { return; }
        let image = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (d.stride * high) as usize);
        image.fill([0; 4]);
        let radius = high as f32 / 2.0;
        for y in 0..high {
            for x in 0..width {
                let edge = (x as f32 + 0.5).min(width as f32 - x as f32 - 0.5);
                if (radius - edge).max(0.0).hypot(y as f32 + 0.5 - radius) <= radius {
                    image[(y * d.stride + x) as usize][3] = 0x8c;
                }
            }
        }
        for ([x, y, gw, gh], [u, v, _, _]) in glyphs {
            let (sx, sy) = ((u * SIZE as f32).round() as usize, (v * SIZE as f32).round() as usize);
            for dy in 0..gh as usize {
                for dx in 0..gw as usize {
                    let tx = x as i32 + dx as i32;
                    let ty = y as i32 + dy as i32;
                    if tx < 0 || ty < 0 || tx >= width as i32 || ty >= high as i32 { continue; }
                    let coverage = atlas.data[(sy + dy) * SIZE as usize + sx + dx];
                    image[ty as usize * d.stride as usize + tx as usize] =
                        [coverage, coverage, coverage, 0x8c + ((255 - 0x8c) * coverage as u16 / 255) as u8];
                }
            }
        }
        let mut fence = -1;
        if AHardwareBuffer_unlock(raw, &mut fence) != 0 { return; }
        let surface = if let Some((surface, _)) = w.meter.as_ref() { surface.0 } else {
            ASurfaceControl_create(w.root.0, c"Harmou FPS".as_ptr())
        };
        if surface.is_null() {
            if fence >= 0 { libc::close(fence); }
            return;
        }
        let (x, y) = if middle { ((size.0.saturating_sub(width) / 2) as i32, (size.1.saturating_sub(high) / 2) as i32) }
            else { ((24.0 * scale).round() as i32, size.1.saturating_sub(((9.0 * scale).round() as u32) + high) as i32) };
        let from = Area { left: 0, top: 0, right: width as i32, bottom: high as i32 };
        let to = Area { left: x, top: y, right: x + width as i32, bottom: y + high as i32 };
        let t = ASurfaceTransaction_create();
        ASurfaceTransaction_setZOrder(t, surface, LAYERS as i32 + 1);
        ASurfaceTransaction_setVisibility(t, surface, 1);
        ASurfaceTransaction_setBuffer(t, surface, raw, fence);
        ASurfaceTransaction_setGeometry(t, surface, &from, &to, 0);
        ASurfaceTransaction_setBufferTransparency(t, surface, 1);
        ASurfaceTransaction_apply(t);
        ASurfaceTransaction_delete(t);
        if let Some((_, old)) = w.meter.as_mut() { *old = buffer; } else { w.meter = Some((Surface(surface), buffer)); }
    }
}

fn put(w: &mut Window, layers: &[Layer], fds: &[OwnedFd], cached: Option<&HashMap<u64, Arc<Buffer>>>, display: Option<(Arc<OwnedFd>, u64)>) {
    let pictures = cached.is_none().then(|| screen().pictures.lock().unwrap());
    let pictures = cached.unwrap_or_else(|| pictures.as_deref().unwrap());
    let mut before = vec![];
    unsafe {
        let t = ASurfaceTransaction_create();
        for (i, surface) in w.layers.iter().enumerate() {
            let s = surface.0;
            let l = layers.get(i);
            let picture = l.and_then(|l| pictures.get(&l.memory)).cloned();
            let Some(l) = l.filter(|l| (picture.is_some() || l.flags & 1 != 0) && l.to.w > 0 && l.to.h > 0) else {
                if std::mem::replace(&mut w.visible[i], false) {
                    ASurfaceTransaction_setVisibility(t, s, 0);
                    ASurfaceTransaction_setBuffer(t, s, std::ptr::null_mut(), -1);
                }
                if let Some(b) = w.shown[i].take() { before.push((Arc::clone(surface), b)); }
                continue;
            };
            ASurfaceTransaction_setZOrder(t, s, i as i32 + 1);
            ASurfaceTransaction_setVisibility(t, s, 1);
            w.visible[i] = true;
            let area = |r: link::Rect| Area { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h };
            match &picture {
                Some(b) => {
                    if w.shown[i].is_none() { ASurfaceTransaction_setColor(t, s, 0.0, 0.0, 0.0, 0.0, 0); }
                    let fence = usize::try_from(l.fence).ok().and_then(|f| fds.get(f)).and_then(|f| f.as_fd().try_clone_to_owned().ok()).map_or(-1, |f| f.into_raw_fd());
                    ASurfaceTransaction_setBuffer(t, s, b.0, fence);
                    // Android's turns are bits: 4 is a quarter, 3 a half, 7 three quarters.
                    ASurfaceTransaction_setGeometry(t, s, &area(l.from), &area(l.to), [0, 4, 3, 7][(l.flags >> 2 & 3) as usize]);
                    ASurfaceTransaction_setBufferTransparency(t, s, if l.flags & 2 != 0 { 2 } else { 1 });
                    ASurfaceTransaction_setBufferAlpha(t, s, l.alpha);
                }
                None => {
                    let c = l.color.to_le_bytes().map(|c| c as f32 / 255.0);
                    ASurfaceTransaction_setBuffer(t, s, std::ptr::null_mut(), -1);
                    let bounds = Area { left: 0, top: 0, right: l.to.w, bottom: l.to.h };
                    ASurfaceTransaction_setGeometry(t, s, &bounds, &area(l.to), 0);
                    ASurfaceTransaction_setBufferAlpha(t, s, 1.0);
                    ASurfaceTransaction_setColor(t, s, c[0], c[1], c[2], l.alpha, 0);
                }
            }
            if let Some(previous) = std::mem::replace(&mut w.shown[i], picture) {
                before.push((Arc::clone(surface), previous));
            }
        }
        let flight = Box::new(Flight { display, before });
        ASurfaceTransaction_setOnComplete(t, Box::into_raw(flight).cast(), complete);
        ASurfaceTransaction_apply(t);
        ASurfaceTransaction_delete(t);
    }
}

/// Tells HarmonyOS when the panel begins a picture, which is when it draws the next.
fn beat() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    extern "C" fn on(at: i64, _: Raw) {
        // A panel may beat faster than HarmonyOS was told.
        static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        let period = 1_000_000_000 / screen().size.lock().unwrap().hz.max(1) as i64;
        let due = at - LAST.load(Relaxed) >= period * 3 / 4;
        if due { LAST.store(at, Relaxed); }
        let d = screen().display.lock().unwrap().clone();
        if let Some(d) = d.filter(|_| due) {
            let mut m = Message::new(what::BEAT);
            m.head.number = at as u64;
            if let Err(err) = m.send_tick(&*d) {
                let mut display = screen().display.lock().unwrap();
                if display.as_ref().is_some_and(|current| Arc::ptr_eq(current, &d)) {
                    *display = None;
                    log::info!("HarmonyOS display clock disconnected: {err}");
                }
            }
        }
        unsafe { AChoreographer_postFrameCallback64(AChoreographer_getInstance(), on, std::ptr::null_mut()); }
    }
    ONCE.call_once(|| { std::thread::spawn(|| unsafe {
        ALooper_prepare(0);
        AChoreographer_postFrameCallback64(AChoreographer_getInstance(), on, std::ptr::null_mut());
        loop { ALooper_pollOnce(-1, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()); }
    }); });
}

/// Exercise the same SurfaceControl pipe in Android CI without a physical GPU or guest firmware.
#[cfg(feature = "emulator")]
pub fn test_pattern(width: u32, height: u32) -> std::io::Result<()> {
    let mut w = screen().window.lock().unwrap();
    let w = w.as_mut().ok_or_else(|| std::io::Error::other("no compositor window"))?;
    let bounds = link::Rect { x: 0, y: 0, w: width as i32, h: height as i32 };
    for (id, colors) in [(1, [0x202020ffu32; 4]), (2, [0xff2020ff, 0x20e020ff, 0x2020ffff, 0xffe020ff])] {
        let mut d = Description { w: width, h: height, layers: 1, format: 1, usage: 0x30 | 0x100 | 0x800, ..Default::default() };
        let mut raw = std::ptr::null_mut();
        let mut bits = std::ptr::null_mut();
        let check = |status: c_int| if status == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(-status)) };
        unsafe { check(AHardwareBuffer_allocate(&d, &mut raw))?; }
        let buffer = Arc::new(Buffer(raw));
        let mut fence = -1;
        unsafe {
            AHardwareBuffer_describe(raw, &mut d);
            check(AHardwareBuffer_lock(raw, 0x30, -1, std::ptr::null(), &mut bits))?;
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let q = (x >= width as usize / 2) as usize + 2 * (y >= height as usize / 2) as usize;
                    bits.cast::<u32>().add(y * d.stride as usize + x).write(u32::from_ne_bytes(colors[q].to_be_bytes()));
                }
            }
            check(AHardwareBuffer_unlock(raw, &mut fence))?;
        }
        let fences: Vec<OwnedFd> = (fence >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fence) }).into_iter().collect();
        let frame = Arc::new(Frame {
            layers: vec![Layer { memory: id, to: bounds, from: bounds, alpha: 1.0, flags: 2, fence: if fences.is_empty() { -1 } else { 0 }, ..Default::default() }],
            fences,
            buffers: HashMap::from([(id, buffer)]),
        });
        put(w, &frame.layers, &frame.fences, Some(&frame.buffers), None);
        *screen().last.lock().unwrap() = Some(frame);
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(())
}
