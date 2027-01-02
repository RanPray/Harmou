//! The screen, in the place of the vendor's libdisplay_composer_vdi_impl: HarmonyOS' pictures go to Android as the memory
//! they lie in, without a copy, and Android puts them together. What it cannot do goes back to HarmonyOS' own renderer.
use link::{format, is_shown, log, what, Handle, Head, List, Message, Rect, LAYERS};
use std::ffi::{c_int, c_void};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const OK: i32 = 0;
const FAILED: i32 = -1;
const BAD: i32 = -3;
const UNSUPPORTED: i32 = -5;
/// Put together by HarmonyOS, or by us.
const CLIENT: i32 = 0;
const DEVICE: i32 = 1;
const PLAIN_COLOR: i32 = 7;

#[derive(Clone, Copy)]
struct Picture { memory: u64, w: i32, h: i32, format: u32, usage: u64 }
struct Layer { kind: i32, to: Rect, from: Rect, z: u32, alpha: u32, blend: i32, color: u32, turn: i32, picture: Option<Picture>, fence: Option<OwnedFd> }

#[derive(Clone, Copy)]
struct Call<F>(F, usize);

struct Screen {
    app: Arc<OwnedFd>,
    size: Head,
    layers: [Option<Layer>; 64],
    /// What HarmonyOS put together itself.
    whole: Option<Picture>,
    whole_fence: Option<OwnedFd>,
    /// The layers Android shows, from the back to the front; None: `whole` is shown.
    stack: Option<Vec<usize>>,
    beats: bool,
    on_beat: Option<Call<extern "C" fn(u32, u64, *mut c_void)>>,
    beat: u32,
    sent: u64,
    shown: u64,
    power: u32,
    light: u32,
}
static SCREEN: OnceLock<(Mutex<Screen>, Condvar)> = OnceLock::new();

/// Keep just the newest panel timestamp while a callback is running. The
/// receive thread must remain free to handle SHOWN during that callback.
#[derive(Default)]
struct Vsync {
    state: Mutex<VsyncState>,
    changed: Condvar,
}

#[derive(Default)]
struct VsyncState {
    pending: Option<u64>,
    closed: bool,
}

impl Vsync {
    fn offer(&self, at: u64) {
        let mut state = self.state.lock().unwrap();
        state.pending = Some(state.pending.map_or(at, |old| old.max(at)));
        self.changed.notify_one();
    }

    fn next(&self) -> Option<u64> {
        let state = self.state.lock().unwrap();
        let (mut state, _) = self.changed.wait_timeout_while(state, Duration::from_millis(200), |s| {
            !s.closed && s.pending.is_none()
        }).unwrap();
        if state.closed { return None; }
        Some(state.pending.take().unwrap_or_else(now))
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.changed.notify_one();
    }
}

fn picture(h: &Handle) -> Option<Picture> {
    let f = std::fs::metadata(format!("/proc/self/fd/{}", h.fd)).ok()?;
    Some(Picture { memory: std::os::unix::fs::MetadataExt::ino(&f), w: h.width, h: h.height, format: h.format as u32, usage: h.usage })
}
fn file(fd: RawFd) -> Option<OwnedFd> { (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) }) }
fn now() -> u64 {
    #[repr(C)]
    struct Time { s: i64, n: i64 }
    extern "C" { fn clock_gettime(clock: c_int, t: *mut Time) -> c_int; }
    let mut t = Time { s: 0, n: 0 };
    unsafe { clock_gettime(1, &mut t); }
    t.s as u64 * 1_000_000_000 + t.n as u64
}

fn start() -> bool {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap();
    if SCREEN.get().is_some() { return true; }
    let hello = (0..50).find_map(|i| {
        if i > 0 { std::thread::sleep(Duration::from_millis(100)); }
        let app = link::connect_app()?;
        Message::new(what::DISPLAY).send(&app, &[]).then_some(())?;
        let (m, _) = Message::receive(&app)?;
        (m.head.what == what::HELLO).then_some((app, m.head))
    });
    let Some((app, size)) = hello else { log(true, "the app does not answer: no screen"); return false };
    log(false, &format!("screen: {}x{}, {} Hz, {} dpi", size.w, size.h, size.hz, size.dpi));
    let app = Arc::new(app);
    let s = Screen { app: app.clone(), size, layers: [const { None }; 64], whole: None, whole_fence: None, stack: None, beats: false, on_beat: None, beat: 0,
        sent: 0, shown: 0, power: 0, light: 255 };
    let _ = SCREEN.set((Mutex::new(s), Condvar::new()));
    let ticks = Arc::new(Vsync::default());
    let incoming = ticks.clone();
    std::thread::spawn(move || {
        while let Some((m, _)) = Message::receive(&*app) {
            match m.head.what {
                what::BEAT => incoming.offer(m.head.number),
                what::SHOWN => {
                    let (s, c) = SCREEN.get().unwrap();
                    let mut s = s.lock().unwrap();
                    s.shown = s.shown.max(m.head.number);
                    c.notify_all();
                }
                _ => {}
            }
        }
        log(true, "the app is gone");
        incoming.close();
        let (s, c) = SCREEN.get().unwrap();
        s.lock().unwrap().shown = u64::MAX;
        c.notify_all();
    });
    // A periodic tick keeps drawing alive if the Android panel falls idle.
    std::thread::spawn(move || {
        let mut previous = 0;
        while let Some(at) = ticks.next() {
            if at > previous {
                beat(at);
                previous = at;
            }
        }
    });
    true
}

fn beat(at: u64) {
    let mut s = screen();
    if !s.beats { return; }
    s.beat = s.beat.wrapping_add(1);
    let (n, call) = (s.beat, s.on_beat);
    drop(s);
    if let Some(c) = call { (c.0)(n, at, c.1 as *mut c_void); }
}

fn screen() -> MutexGuard<'static, Screen> { SCREEN.get().unwrap().0.lock().unwrap() }
/// There is one screen, number 0.
fn of(number: u32) -> Option<MutexGuard<'static, Screen>> { (number == 0 && SCREEN.get().is_some()).then(screen) }

macro_rules! with {
    ($number:expr, |$s:ident| $do:expr) => { match of($number) { Some(mut $s) => { let _ = &mut $s; $do; OK } None => BAD } };
}
macro_rules! layer {
    ($number:expr, $i:expr, |$l:ident| $do:expr) => {
        match of($number) { Some(mut s) => match s.layers.get_mut(($i as usize).wrapping_sub(1)).and_then(|l| l.as_mut()) { Some($l) => { $do; OK } None => BAD }, None => BAD }
    };
}

type Any = *mut c_void;

#[no_mangle]
extern "C" fn RegHotPlugCallback(call: Option<extern "C" fn(u32, bool, Any)>, data: Any) -> i32 {
    if !start() { return FAILED; }
    if let Some(c) = call { c(0, true, data); }
    OK
}
#[no_mangle]
extern "C" fn InitDisplay(n: u32) -> i32 { if n == 0 && start() { OK } else { FAILED } }
#[no_mangle]
extern "C" fn RegDisplayVBlankCallback(n: u32, call: Option<extern "C" fn(u32, u64, Any)>, data: Any) -> i32 { with!(n, |s| s.on_beat = call.map(|c| Call(c, data as usize))) }
#[no_mangle]
extern "C" fn SetDisplayVsyncEnabled(n: u32, on: bool) -> i32 { with!(n, |s| s.beats = on) }
#[no_mangle]
extern "C" fn WaitForVBlank(n: u32, at: Option<&mut u64>) -> i32 { with!(n, |_s| if let Some(a) = at { *a = now() }) }

#[repr(C)]
pub struct Abilities { name: [u64; 3], kind: i32, mm_w: u32, mm_h: u32, layers: u32, virtual_: u32, writes_back: bool, count: u32, more: List<u64> }
#[no_mangle]
extern "C" fn GetDisplayCapability(n: u32, a: &mut Abilities) -> i32 {
    with!(n, |s| {
        let mm = |points: i32| (points * 254 / (s.size.dpi.max(1) * 10)) as u32;
        (a.kind, a.mm_w, a.mm_h, a.layers, a.virtual_, a.writes_back, a.count) = (1, mm(s.size.w), mm(s.size.h), LAYERS as u32, 0, false, 0);
    })
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mode { w: i32, h: i32, hz: u32, id: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModeMore { mode: Mode, group: u64 }
fn mode(s: &Screen) -> Mode { Mode { w: s.size.w, h: s.size.h, hz: s.size.hz as u32, id: 0 } }
#[no_mangle]
extern "C" fn GetDisplaySupportedModes(n: u32, v: &mut List<Mode>) -> i32 { with!(n, |s| v.set(&[mode(&s)])) }
#[no_mangle]
extern "C" fn GetDisplaySupportedModesExt(n: u32, v: &mut List<ModeMore>) -> i32 { with!(n, |s| v.set(&[ModeMore { mode: mode(&s), group: 0 }])) }
#[no_mangle]
extern "C" fn GetDisplayMode(n: u32, id: &mut u32) -> i32 { with!(n, |_s| *id = 0) }
#[no_mangle]
extern "C" fn SetDisplayMode(n: u32, id: u32) -> i32 { if id == 0 { with!(n, |_s| ()) } else { BAD } }
#[no_mangle]
extern "C" fn SetDisplayModeAsync(n: u32, id: u32, call: Option<extern "C" fn(u32, u64, Any)>, data: Any) -> i32 {
    if id != 0 || of(n).is_none() { return BAD; }
    if let Some(c) = call { c(0, now(), data); }
    OK
}
#[no_mangle]
extern "C" fn GetDisplayVBlankPeriod(n: u32, t: &mut u64) -> i32 { with!(n, |s| *t = 1_000_000_000 / s.size.hz.max(1) as u64) }
#[no_mangle]
extern "C" fn GetDisplayPowerStatus(n: u32, v: &mut u32) -> i32 { with!(n, |s| *v = s.power) }
#[no_mangle]
extern "C" fn SetDisplayPowerStatus(n: u32, v: u32) -> i32 { with!(n, |s| { s.power = v; tell(&s, what::POWER, v) }) }
#[no_mangle]
extern "C" fn GetPanelPowerStatus(n: u32, v: &mut u32) -> i32 { with!(n, |_s| *v = 0) }
#[no_mangle]
extern "C" fn GetDisplayBacklight(n: u32, v: &mut u32) -> i32 { with!(n, |s| *v = s.light) }
#[no_mangle]
extern "C" fn SetDisplayBacklight(n: u32, v: u32) -> i32 { with!(n, |s| if s.light != v { s.light = v; tell(&s, what::LIGHT, v) }) }
fn tell(s: &Screen, about: u32, v: u32) { let mut m = Message::new(about); m.head.n = v; m.send(&*s.app, &[]); }
#[no_mangle]
extern "C" fn GetDisplayProperty(_: u32, _: u32, v: &mut u64) -> i32 { *v = 0; UNSUPPORTED }
#[no_mangle]
extern "C" fn GetDisplayConnectionType(n: u32, v: &mut u32) -> i32 { with!(n, |_s| *v = 0) }
#[no_mangle]
extern "C" fn GetDisplaySupportedColorGamuts(n: u32, v: &mut List<i32>) -> i32 { with!(n, |_s| v.set(&[4])) } // sRGB
#[repr(C)]
pub struct Bright { count: u32, kinds: List<i32>, most: f32, average: f32, least: f32 }
#[no_mangle]
extern "C" fn GetHDRCapabilityInfos(n: u32, b: &mut Bright) -> i32 { with!(n, |_s| { b.count = 0; b.kinds.set(&[]); (b.most, b.average, b.least) = (0.0, 0.0, 0.0) }) }
#[no_mangle]
extern "C" fn GetDisplayClientTargetProperty(n: u32, f: &mut i32, space: &mut i32) -> i32 { with!(n, |_s| (*f, *space) = (format::RGBA as i32, 0)) }

#[no_mangle]
extern "C" fn CreateLayer(n: u32, _: Any, id: &mut u32) -> i32 {
    let Some(mut s) = of(n) else { return BAD };
    let Some(i) = s.layers.iter().position(|l| l.is_none()) else { return FAILED };
    s.layers[i] = Some(Layer { kind: DEVICE, to: Rect::default(), from: Rect::default(), z: 0, alpha: 255, blend: 3, color: 0, turn: 0, picture: None, fence: None });
    *id = i as u32 + 1;
    OK
}
#[no_mangle]
extern "C" fn DestroyLayer(n: u32, i: u32) -> i32 { with!(n, |s| match s.layers.get_mut((i as usize).wrapping_sub(1)) { Some(l) => *l = None, None => return BAD }) }
#[no_mangle]
extern "C" fn SetLayerBuffer(n: u32, i: u32, h: &Handle, fence: RawFd) -> i32 { let f = file(fence); layer!(n, i, |l| { l.fence = f; l.picture = picture(h) }) }
#[no_mangle]
extern "C" fn SetLayerCompositionType(n: u32, i: u32, v: i32) -> i32 { layer!(n, i, |l| l.kind = v) }
#[no_mangle]
extern "C" fn SetLayerRegion(n: u32, i: u32, v: &Rect) -> i32 { layer!(n, i, |l| l.to = *v) }
#[no_mangle]
extern "C" fn SetLayerCrop(n: u32, i: u32, v: &Rect) -> i32 { layer!(n, i, |l| l.from = *v) }
#[no_mangle]
extern "C" fn SetLayerZorder(n: u32, i: u32, v: u32) -> i32 { layer!(n, i, |l| l.z = v) }
#[repr(C)]
pub struct Alpha { all: bool, each: bool, a0: u8, a1: u8, a: u8 }
#[no_mangle]
extern "C" fn SetLayerAlpha(n: u32, i: u32, v: &Alpha) -> i32 { layer!(n, i, |l| l.alpha = if v.all { v.a as u32 } else { 255 }) }
#[no_mangle]
extern "C" fn SetLayerBlendType(n: u32, i: u32, v: i32) -> i32 { layer!(n, i, |l| l.blend = v) }
#[no_mangle]
extern "C" fn SetLayerColor(n: u32, i: u32, v: &u32) -> i32 { layer!(n, i, |l| l.color = *v) }
#[no_mangle]
extern "C" fn SetLayerTransformMode(n: u32, i: u32, v: i32) -> i32 { layer!(n, i, |l| l.turn = v) }
#[no_mangle]
extern "C" fn SetDisplayClientBuffer(n: u32, h: &Handle, fence: RawFd) -> i32 { let f = file(fence); with!(n, |s| { s.whole_fence = f; s.whole = picture(h) }) }

#[no_mangle]
extern "C" fn PrepareDisplayLayers(n: u32, needs_client: &mut bool) -> i32 {
    with!(n, |s| {
        let mut stack: Vec<usize> = (0..64).filter(|i| s.layers[*i].as_ref().is_some_and(|l| l.kind != DEVICE || l.picture.is_some())).collect();
        let can = !stack.is_empty() && stack.len() <= LAYERS && stack.iter().all(|i| {
            let l = s.layers[*i].as_ref().unwrap();
            l.kind == PLAIN_COLOR || !matches!(l.kind, CLIENT | 5 | 6) && l.turn <= 3 && l.picture.is_some_and(|p| is_shown(p.format, p.usage))
        });
        stack.sort_by_key(|i| s.layers[*i].as_ref().unwrap().z);
        *needs_client = !can;
        s.stack = can.then_some(stack);
    })
}
#[no_mangle]
extern "C" fn GetDisplayCompChange(n: u32, ids: &mut List<u32>, kinds: &mut List<i32>) -> i32 {
    with!(n, |s| {
        let changed: Vec<u32> = if s.stack.is_some() { vec![] } else { (0..64).filter(|i| s.layers[*i].as_ref().is_some_and(|l| l.kind != CLIENT)).map(|i| i as u32 + 1).collect() };
        ids.set(&changed);
        kinds.set(&vec![CLIENT; changed.len()]);
    })
}
#[no_mangle]
extern "C" fn Commit(n: u32, fence: &mut i32) -> i32 {
    *fence = -1;
    let Some(mut s) = of(n) else { return BAD };
    let s = &mut *s;
    let mut m = Message::new(what::SHOW);
    let mut fences: Vec<OwnedFd> = vec![];
    let mut put = |p: Option<Picture>, to: Rect, from: Rect, alpha: u32, flags: u32, color: u32, f: Option<OwnedFd>| {
        let whole = Rect { x: 0, y: 0, w: p.map_or(0, |p| p.w), h: p.map_or(0, |p| p.h) };
        m.layers[m.head.n as usize] = link::Layer { memory: p.map_or(0, |p| p.memory), to, from: if from.w > 0 && from.h > 0 { from } else { whole }, alpha: alpha as f32 / 255.0,
            format: p.map_or(0, |p| p.format), flags, color, fence: if f.is_some() { fences.len() as i32 } else { -1 }, rest: 0 };
        fences.extend(f);
        m.head.n += 1;
    };
    match &s.stack {
        Some(stack) => for i in stack {
            // It may have gone since.
            let Some(l) = s.layers[*i].as_mut() else { continue };
            let opaque = l.blend == 0 || l.picture.is_some_and(|p| matches!(p.format, format::RGBX | format::RGB_565));
            put(l.picture, l.to, l.from, l.alpha, (l.kind == PLAIN_COLOR) as u32 | (opaque as u32) << 1 | (l.turn as u32 & 3) << 2, l.color, l.fence.take());
        },
        None => if s.whole.is_some() { put(s.whole, Rect { x: 0, y: 0, w: s.size.w, h: s.size.h }, Rect::default(), 255, 2, 0, s.whole_fence.take()) },
    }
    if m.head.n == 0 { return OK; }
    s.sent += 1;
    m.head.number = s.sent;
    if s.sent == 1 { log(false, "the first picture"); }
    let fds: Vec<RawFd> = fences.iter().map(|f| f.as_raw_fd()).collect();
    if !m.send(&*s.app, &fds) { s.shown = s.sent; }
    OK
}
/// What was shown before may be drawn into again once the latest picture is on the screen. Without a fence that must be so
/// when this answers, and so it waits.
/// shortcut: one picture is on its way at a time; hand out Android's own fences when that costs pictures.
#[no_mangle]
extern "C" fn GetDisplayReleaseFence(n: u32, ids: &mut List<u32>, fences: &mut List<i32>) -> i32 {
    let Some(mut s) = of(n) else { return BAD };
    let until = Instant::now() + Duration::from_millis(100);
    while s.shown < s.sent {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { break; }
        s = SCREEN.get().unwrap().1.wait_timeout(s, left).unwrap().0;
    }
    let all: Vec<u32> = (0..64).filter(|i| s.layers[*i].as_ref().is_some_and(|l| l.picture.is_some())).map(|i| i as u32 + 1).collect();
    ids.set(&all);
    fences.set(&vec![-1; all.len()]);
    OK
}
#[no_mangle]
extern "C" fn GetSupportedLayerPerFrameParameterKey(_: Any) -> i32 { OK }

/// Taken note of, and nothing changes by it.
macro_rules! fine { ($($name:ident)*) => { $(#[no_mangle] extern "C" fn $name() -> i32 { OK })* } }
fine!(RegRefreshCallback RegHwcEventCallback RegSeamlessChangeCallback RegDisplayVBlankIdleCallback DeinitDisplay SetDisplayProperty SetDisplayColorGamut SetDisplayClientCrop
    SetDisplayClientDamage SetDisplayPerFrameParameter SetDisplayConstraint SetDisplayActiveRegion SetLayerVisibleRegion SetLayerDirtyRegion SetLayerMaskInfo SetLayerPreMulti
    SetLayerCompression SetLayerColorKey SetLayerPalette SetLayerPerFrameParameter);
macro_rules! no { ($($name:ident)*) => { $(#[no_mangle] extern "C" fn $name() -> i32 { UNSUPPORTED })* } }
no!(CreateVirtualDisplay DestroyVirtualDisplay SetVirtualDisplayBuffer FastPresent GetDisplayIdentificationData GetDisplayVCPFeature SetDisplayVCPFeature GetHardwareCursorStats
    EnableHardwareCursorStats UpdateHardwareCursor SetTunnelLayerBuffer SetTunnelLayerId SetTunnelLayerPosition SetTunnelLayerProperty CommitTunnelLayer SetDisplayOverlayResolution
    GetLayerColor GetLayerAlpha GetLayerSize GetLayerColorKey GetLayerPalette GetLayerCompression SetLayerReadback InvokeLayerCmd GetDumpInfo UpdateConfig);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_vsync_keeps_the_newest_timestamp() {
        let ticks = Vsync::default();
        ticks.offer(10);
        ticks.offer(40);
        ticks.offer(20);
        assert_eq!(ticks.next(), Some(40));
        ticks.offer(70);
        ticks.close();
        assert_eq!(ticks.next(), None);
    }

    #[test]
    fn idle_vsync_uses_the_monotonic_clock() {
        let ticks = Vsync::default();
        let before = now();
        assert!(ticks.next().unwrap() >= before);
    }
}
