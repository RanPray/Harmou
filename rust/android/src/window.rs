//! HarmonyOS' own window: a second activity with its own card in Recents, so that swipes and keys there are HarmonyOS'.
//! Android's NativeActivity hands all of it to `harmony_window`, on Android's main thread.
use crate::{android, screen, News};
use harmou::machine::{Finger, Input};
use jni::objects::JObject;
use jni::JNIEnv;
use ndk_sys::*;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use winit::event_loop::EventLoopProxy;

/// Where HarmonyOS' fingers and keys go in while it runs.
pub static INPUT: Mutex<Option<Input>> = Mutex::new(None);
static FINGERS: Mutex<[Option<i32>; 10]> = Mutex::new([None; 10]);
static TELL: OnceLock<EventLoopProxy<News>> = OnceLock::new();
/// The activity that is there, or 0.
static NOW: AtomicUsize = AtomicUsize::new(0);
static CLOSING: AtomicBool = AtomicBool::new(false);
static SIZE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

pub fn init(news: EventLoopProxy<News>) { let _ = TELL.set(news); }
pub fn size() -> (u32, u32) { (SIZE[0].load(Relaxed), SIZE[1].load(Relaxed)) }
fn tell(n: News) { if let Some(t) = TELL.get() { let _ = t.send_event(n); } }

/// HarmonyOS has ended: its card goes, and who was looking at it sees Harmou, which says why.
pub fn close() {
    let a = NOW.load(Relaxed);
    if a == 0 { return; }
    CLOSING.store(true, Relaxed);
    if screen::watched() { android::to_front(); }
    unsafe { ANativeActivity_finish(a as *mut _); }
}

#[no_mangle]
unsafe extern "C" fn harmony_window(a: *mut ANativeActivity, _saved: *mut c_void, _len: usize) {
    // Android brings the card back after the process has ended, and HarmonyOS with it: Harmou starts anew.
    if TELL.get().is_none() {
        java(a, |env, act| android::open_harmou(env, act));
        ANativeActivity_finish(a);
        return;
    }
    NOW.store(a as usize, Relaxed);
    CLOSING.store(false, Relaxed);
    let c = &mut *(*a).callbacks;
    c.onNativeWindowCreated = Some(created);
    c.onNativeWindowResized = Some(resized);
    c.onNativeWindowDestroyed = Some(destroyed);
    c.onInputQueueCreated = Some(listen);
    c.onInputQueueDestroyed = Some(deaf);
    c.onWindowFocusChanged = Some(focus);
    c.onDestroy = Some(gone);
    ANativeActivity_setWindowFlags(a, 0x80 | 0x400, 0); // keep the screen on, fullscreen
}

unsafe fn java(a: *mut ANativeActivity, f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<()>) {
    let Ok(mut env) = JNIEnv::from_raw((*a).env.cast()) else { return };
    let act = JObject::from_raw((*a).clazz.cast());
    if let Err(e) = env.with_local_frame(32, |env| f(env, &act)) {
        log::warn!("HarmonyOS' window: {e}");
        let _ = env.exception_clear();
    }
}

unsafe extern "C" fn created(a: *mut ANativeActivity, w: *mut ANativeWindow) {
    // A window without a picture of its own shows none of its layers: black, under HarmonyOS'.
    ANativeWindow_setBuffersGeometry(w, 0, 0, 1);
    let mut b: ANativeWindow_Buffer = std::mem::zeroed();
    if ANativeWindow_lock(w, &mut b, std::ptr::null_mut()) == 0 {
        std::slice::from_raw_parts_mut(b.bits.cast::<u32>(), (b.stride * b.height) as usize).fill(0xff00_0000);
        ANativeWindow_unlockAndPost(w);
    }
    resized(a, w);
    if !screen::set_window(Some(w.cast())) { log::warn!("HarmonyOS could not attach to the Android window"); }
    log::info!("Guest display attached: {}", screen::watched());
    tell(News::Window);
}

unsafe extern "C" fn resized(a: *mut ANativeActivity, w: *mut ANativeWindow) {
    let (wide, high) = (ANativeWindow_getWidth(w).max(1), ANativeWindow_getHeight(w).max(1));
    SIZE[0].store(wide as u32, Relaxed);
    SIZE[1].store(high as u32, Relaxed);
    java(a, |env, act| android::own_edges(env, act, wide, high));
}

unsafe extern "C" fn destroyed(_: *mut ANativeActivity, _: *mut ANativeWindow) {
    release();
    screen::set_window(None);
    log::info!("Guest display attached: false");
}

unsafe extern "C" fn focus(a: *mut ANativeActivity, has: c_int) {
    if has != 0 { java(a, |env, act| android::bars_of(env, act, false)); } else { release(); }
}

unsafe extern "C" fn gone(a: *mut ANativeActivity) {
    if NOW.compare_exchange(a as usize, 0, Relaxed, Relaxed).is_err() { return; }
    let mut closed = false;
    java(a, |env, act| { closed = env.call_method(act, "isFinishing", "()Z", &[])?.z()?; Ok(()) });
    if closed && !CLOSING.load(Relaxed) { log::info!("HarmonyOS' card was closed"); tell(News::Closed); }
}

unsafe extern "C" fn listen(_: *mut ANativeActivity, q: *mut AInputQueue) {
    AInputQueue_attachLooper(q, ALooper_forThread(), 0, Some(heard), q.cast());
}
unsafe extern "C" fn deaf(_: *mut ANativeActivity, q: *mut AInputQueue) { AInputQueue_detachLooper(q); }

unsafe extern "C" fn heard(_: c_int, _: c_int, q: *mut c_void) -> c_int {
    let q = q.cast::<AInputQueue>();
    let mut e = std::ptr::null_mut();
    while AInputQueue_getEvent(q, &mut e) >= 0 {
        if AInputQueue_preDispatchEvent(q, e) != 0 { continue; }
        let ours = match AInputEvent_getType(e) { 1 => key(e), 2 => { touch(e); true } _ => false };
        AInputQueue_finishEvent(q, e, ours as c_int);
    }
    1
}

unsafe fn key(e: *const AInputEvent) -> bool {
    // The volume keys are heard by both: HarmonyOS follows, and Android changes the phone's.
    let (code, ours) = match AKeyEvent_getKeyCode(e) { 4 => (158, true), 24 => (115, false), 25 => (114, false), 164 => (113, false), _ => return false };
    if AKeyEvent_getRepeatCount(e) == 0 {
        if let Some(i) = INPUT.lock().unwrap().as_mut() { i.key(code, AKeyEvent_getAction(e) == 0); }
    }
    ours
}

unsafe fn touch(e: *const AInputEvent) {
    let action = AMotionEvent_getAction(e);
    let at = (action >> 8 & 0xff) as usize;
    match action & 0xff {
        0 | 5 => finger(e, at, Finger::Down),
        1 | 6 => finger(e, at, Finger::Up),
        2 => for i in 0..AMotionEvent_getPointerCount(e) { finger(e, i, Finger::Move); },
        3 => release(),
        _ => {}
    }
}

unsafe fn finger(e: *const AInputEvent, at: usize, what: Finger) {
    let id = AMotionEvent_getPointerId(e, at);
    let mut fingers = FINGERS.lock().unwrap();
    let Some(slot) = fingers.iter().position(|f| if what == Finger::Down { f.is_none() } else { *f == Some(id) }) else { return };
    fingers[slot] = (what != Finger::Up).then_some(id);
    let down = fingers.iter().flatten().count();
    if let Some(i) = INPUT.lock().unwrap().as_mut() { i.touch(slot as u32, what, AMotionEvent_getX(e, at) as i32, AMotionEvent_getY(e, at) as i32, down); }
}

fn release() {
    let mut fingers = FINGERS.lock().unwrap();
    for slot in 0..fingers.len() {
        if fingers[slot].take().is_none() { continue; }
        let down = fingers.iter().flatten().count();
        if let Some(i) = INPUT.lock().unwrap().as_mut() { i.touch(slot as u32, Finger::Up, 0, 0, down); }
    }
}
