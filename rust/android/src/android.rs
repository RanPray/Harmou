//! Android's own functions, called from Rust.
use jni::errors::Result;
use jni::objects::{JObject, JObjectArray, JString, JValue};
use jni::{JNIEnv, JavaVM, NativeMethod};
use std::fs::File;
use std::os::fd::FromRawFd;
use std::sync::{Mutex, OnceLock};
use winit::platform::android::activity::AndroidApp;

static APP: Mutex<Option<AndroidApp>> = Mutex::new(None);
static PICKED: Mutex<Option<(bool, String)>> = Mutex::new(None);
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static CONTEXT: OnceLock<(JavaVM, jni::objects::GlobalRef)> = OnceLock::new();
const PICK: i32 = 1;
const PICK_DRIVER: i32 = 2;
const FIRMWARE: &str = "firmware.zip";

/// `wake` is called when the file picker has an answer.
pub fn init(app: &AndroidApp, wake: impl Fn() + Send + Sync + 'static) {
    *APP.lock().unwrap() = Some(app.clone());
    let _ = WAKE.set(Box::new(wake));
    with(|env, act| {
        let all = env.call_method(act, "getApplicationContext", "()Landroid/content/Context;", &[])?.l()?;
        let _ = CONTEXT.set((env.get_java_vm()?, env.new_global_ref(all)?));
        let class = env.get_object_class(act)?;
        let method = NativeMethod { name: "onActivityResult".into(), sig: "(IILandroid/content/Intent;)V".into(), fn_ptr: on_result as *mut _ };
        env.register_native_methods(class, &[method])
    });
}

extern "system" fn on_result(mut env: JNIEnv, act: JObject, request: i32, _result: i32, data: JObject) {
    if !matches!(request, PICK | PICK_DRIVER) || data.is_null() { return; }
    let uri = (|| -> Result<String> {
        let uri = env.call_method(&data, "getData", "()Landroid/net/Uri;", &[])?.l()?;
        let resolver = env.call_method(&act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        // The file is read again after a restart of the app, so the permission has to stay.
        if env.call_method(resolver, "takePersistableUriPermission", "(Landroid/net/Uri;I)V", &[(&uri).into(), 1.into()]).is_err() { env.exception_clear()?; }
        text(&mut env, &uri, "toString")
    })();
    match uri {
        Ok(u) => { *PICKED.lock().unwrap() = Some((request == PICK_DRIVER, u)); if let Some(w) = WAKE.get() { w(); } }
        Err(e) => { let _ = env.exception_clear(); log::warn!("file picker: {e}"); }
    }
}

pub fn picked() -> Option<(bool, String)> { PICKED.lock().unwrap().take() }

/// Runs `f` with the activity. A Java exception is logged and becomes None.
fn with<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> Result<T>) -> Option<T> {
    let app = APP.lock().unwrap().clone()?;
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let act = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let mut out = None;
    let r = env.with_local_frame(64, |env| { out = Some(f(env, &act)?); Ok::<_, jni::errors::Error>(()) });
    if let Err(e) = r {
        log::warn!("android: {e}");
        if env.exception_check().unwrap_or(false) { let _ = env.exception_describe(); let _ = env.exception_clear(); }
        return None;
    }
    out
}

fn string(env: &mut JNIEnv, s: JObject) -> Result<String> {
    if s.is_null() { return Ok(String::new()); }
    let s = JString::from(s);
    let t = env.get_string(&s)?.into();
    Ok(t)
}

fn text(env: &mut JNIEnv, of: &JObject, method: &str) -> Result<String> {
    let s = env.call_method(of, method, "()Ljava/lang/String;", &[])?.l()?;
    string(env, s)
}

fn field(env: &mut JNIEnv, class: &str, name: &str) -> Result<String> {
    let s = env.get_static_field(class, name, "Ljava/lang/String;")?.l()?;
    string(env, s)
}

fn service<'a>(env: &mut JNIEnv<'a>, act: &JObject, name: &str) -> Result<JObject<'a>> {
    let name = env.new_string(name)?;
    env.call_method(act, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&name).into()])?.l()
}

fn uri<'a>(env: &mut JNIEnv<'a>, s: &str) -> Result<JObject<'a>> {
    let s = env.new_string(s)?;
    env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&s).into()])?.l()
}

fn intent<'a>(env: &mut JNIEnv<'a>, action: &str) -> Result<JObject<'a>> {
    let action = env.new_string(action)?;
    env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])
}

fn start(env: &mut JNIEnv, act: &JObject, intent: &JObject) -> Result<()> {
    env.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[intent.into()])?;
    Ok(())
}

// ----- The phone -----

pub struct Phone { pub sdk: u32, pub android: String, pub chip: String, pub model: String, pub arm64: bool, pub memory: Option<u64> }

pub fn phone() -> Option<Phone> {
    with(|env, act| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()? as u32;
        let mut chip = [field(env, "android/os/Build", "SOC_MANUFACTURER")?, field(env, "android/os/Build", "SOC_MODEL")?];
        for c in &mut chip { if c.eq_ignore_ascii_case("unknown") { c.clear(); } }
        let abis = JObjectArray::from(env.get_static_field("android/os/Build", "SUPPORTED_64_BIT_ABIS", "[Ljava/lang/String;")?.l()?);
        let mut arm64 = false;
        for i in 0..env.get_array_length(&abis)? {
            let abi = JString::from(env.get_object_array_element(&abis, i)?);
            arm64 |= env.get_string(&abi)?.to_bytes() == b"arm64-v8a";
        }
        let info = env.new_object("android/app/ActivityManager$MemoryInfo", "()V", &[])?;
        let manager = service(env, act, "activity")?;
        env.call_method(manager, "getMemoryInfo", "(Landroid/app/ActivityManager$MemoryInfo;)V", &[(&info).into()])?;
        Ok(Phone {
            sdk,
            android: field(env, "android/os/Build$VERSION", "RELEASE")?,
            chip: chip.join(" ").trim().into(),
            model: field(env, "android/os/Build", "MANUFACTURER")? + " " + &field(env, "android/os/Build", "MODEL")?,
            arm64,
            memory: u64::try_from(env.get_field(info, "totalMem", "J")?.j()?).ok(),
        })
    })
}

/// The phone's languages, the preferred one first.
pub fn languages() -> Option<String> {
    with(|env, act| {
        let r = env.call_method(act, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
        let c = env.call_method(r, "getConfiguration", "()Landroid/content/res/Configuration;", &[])?.l()?;
        let l = env.call_method(c, "getLocales", "()Landroid/os/LocaleList;", &[])?.l()?;
        text(env, &l, "toLanguageTags")
    })
}

pub fn animations() -> bool {
    with(|env, _| env.call_static_method("android/animation/ValueAnimator", "areAnimatorsEnabled", "()Z", &[])?.z()).unwrap_or(true)
}

/// Pixels that the system's bars and the camera take at the top and the bottom; None until the window is attached.
pub fn bars() -> Option<(i32, i32)> {
    with(|env, act| {
        let w = env.call_method(act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let v = env.call_method(w, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
        let all = env.call_method(v, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
        if all.is_null() { return Ok(None); }
        let mut kinds = 0;
        for k in ["systemBars", "displayCutout"] { kinds |= env.call_static_method("android/view/WindowInsets$Type", k, "()I", &[])?.i()?; }
        let i = env.call_method(all, "getInsets", "(I)Landroid/graphics/Insets;", &[kinds.into()])?.l()?;
        Ok(Some((env.get_field(&i, "top", "I")?.i()?, env.get_field(&i, "bottom", "I")?.i()?)))
    }).flatten()
}

/// Android's own bars, gone while HarmonyOS has the screen; a swipe from the edge shows them for a moment.
/// Shows or hides the system's bars in an activity's window, from Android's main thread.
pub fn bars_of(env: &mut JNIEnv, act: &JObject, on: bool) -> Result<()> {
    let w = env.call_method(act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    let c = env.call_method(w, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?.l()?;
    if c.is_null() { return Ok(()); }
    env.call_method(&c, "setSystemBarsBehavior", "(I)V", &[2.into()])?;
    let kinds = env.call_static_method("android/view/WindowInsets$Type", "systemBars", "()I", &[])?.i()?;
    env.call_method(&c, if on { "show" } else { "hide" }, "(I)V", &[kinds.into()])?.v()
}

/// Swipes from the edges go to the activity, not to Android, where Android allows it. From the main thread.
pub fn own_edges(env: &mut JNIEnv, act: &JObject, w: i32, h: i32) -> Result<()> {
    let window = env.call_method(act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    let view = env.call_method(window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
    let all = env.new_object("android/graphics/Rect", "(IIII)V", &[0.into(), 0.into(), w.into(), h.into()])?;
    let list = env.call_static_method("java/util/Collections", "singletonList", "(Ljava/lang/Object;)Ljava/util/List;", &[(&all).into()])?.l()?;
    env.call_method(view, "setSystemGestureExclusionRects", "(Ljava/util/List;)V", &[(&list).into()])?.v()
}

fn open_own(env: &mut JNIEnv, act: &JObject, class: &str) -> Result<()> {
    let name = env.call_method(act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    let class = env.new_string(class)?;
    let i = env.new_object("android/content/Intent", "()V", &[])?;
    env.call_method(&i, "setClassName", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[(&name).into(), (&class).into()])?;
    env.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[0x1000_0000.into()])?;
    start(env, act, &i)
}
pub fn open_harmou(env: &mut JNIEnv, act: &JObject) -> Result<()> { open_own(env, act, "app.harmou.android.HarmouActivity") }
/// Opens HarmonyOS' window or brings it to the front.
pub fn open_harmony() { with(|env, act| open_own(env, act, "android.app.NativeActivity")); }
pub fn to_front() { with(open_harmou); }
pub fn finish() { with(|env, act| env.call_method(act, "finishAndRemoveTask", "()V", &[])?.v()); }

/// The rates the phone's screen can have, lowest first.
pub fn rates() -> Option<Vec<u32>> {
    with(|env, act| {
        let d = env.call_method(act, "getDisplay", "()Landroid/view/Display;", &[])?.l()?;
        let modes = JObjectArray::from(env.call_method(d, "getSupportedModes", "()[Landroid/view/Display$Mode;", &[])?.l()?);
        let mut all = vec![];
        for i in 0..env.get_array_length(&modes)? {
            let m = env.get_object_array_element(&modes, i)?;
            all.push(env.call_method(m, "getRefreshRate", "()F", &[])?.f()?.round() as u32);
        }
        all.sort();
        all.dedup();
        Ok(all)
    })
}

/// Android's battery now. Asked of the app itself, as it goes on when no activity is left.
pub fn battery() -> Option<harmou::machine::Battery> {
    let (vm, app) = CONTEXT.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let r = env.with_local_frame(32, |env| {
        let action = env.new_string("android.intent.action.BATTERY_CHANGED")?;
        let filter = env.new_object("android/content/IntentFilter", "(Ljava/lang/String;)V", &[(&action).into()])?;
        let i = env.call_method(app, "registerReceiver", "(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;", &[(&JObject::null()).into(), (&filter).into()])?.l()?;
        if i.is_null() { return Ok(None); }
        let mut get = |name: &str, other: i32| -> Result<i32> {
            let name = env.new_string(name)?;
            env.call_method(&i, "getIntExtra", "(Ljava/lang/String;I)I", &[(&name).into(), other.into()])?.i()
        };
        Ok::<_, jni::errors::Error>(Some(harmou::machine::Battery {
            level: get("level", 50)? * 100 / get("scale", 100)?.max(1), status: get("status", 1)?, plugged: get("plugged", 0)?,
            temperature: get("temperature", 250)?, millivolts: get("voltage", 4000)?,
        }))
    });
    if r.is_err() { let _ = env.exception_clear(); }
    r.ok().flatten()
}

/// Where Android has put the programs that came with the APK.
pub fn programs() -> Option<String> {
    with(|env, act| {
        let info = env.call_method(act, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[])?.l()?;
        let s = env.get_field(info, "nativeLibraryDir", "Ljava/lang/String;")?.l()?;
        string(env, s)
    })
}

pub fn version() -> Option<(String, i32)> {
    with(|env, act| {
        let name = JString::from(env.call_method(act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?);
        let manager = env.call_method(act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let info = env.call_method(manager, "getPackageInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[(&name).into(), 0.into()])?.l()?;
        let s = env.get_field(&info, "versionName", "Ljava/lang/String;")?.l()?;
        Ok((string(env, s)?, env.get_field(&info, "versionCode", "I")?.i()?))
    })
}

/// A file that came in the APK.
pub fn asset(name: &std::ffi::CStr) -> Option<Vec<u8>> {
    let app = APP.lock().unwrap().clone()?;
    let mut a = app.asset_manager().open(name)?;
    let mut b = vec![];
    std::io::Read::read_to_end(&mut a, &mut b).ok()?;
    Some(b)
}

pub fn zone() -> Option<String> {
    with(|env, _| { let z = env.call_static_method("java/util/TimeZone", "getDefault", "()Ljava/util/TimeZone;", &[])?.l()?; text(env, &z, "getID") })
}

/// One of Android's settings for the whole phone; None where it isn't set or can't be read.
pub fn setting(name: &str) -> Option<String> {
    with(|env, act| {
        let resolver = env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let name = env.new_string(name)?;
        let v = env.call_static_method("android/provider/Settings$Global", "getString", "(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;", &[(&resolver).into(), (&name).into()])?.l()?;
        string(env, v)
    }).filter(|v| !v.is_empty())
}

// ----- Other apps -----

pub fn to_back() { with(|env, act| env.call_method(act, "moveTaskToBack", "(Z)Z", &[true.into()])?.z()); }

pub fn open(address: &str) {
    with(|env, act| {
        let (i, u) = (intent(env, "android.intent.action.VIEW")?, uri(env, address)?);
        env.call_method(&i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[(&u).into()])?;
        start(env, act, &i)
    });
}

pub fn storage_settings() {
    with(|env, act| { let i = intent(env, "android.settings.INTERNAL_STORAGE_SETTINGS")?; start(env, act, &i) });
}

/// winit makes one event loop for a process: an activity that comes back into an old one needs a new process.
pub fn restart() {
    with(|env, act| {
        let name = JString::from(env.call_method(act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?);
        let manager = env.call_method(act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let i = env.call_method(manager, "getLaunchIntentForPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&name).into()])?.l()?;
        // A new task in place of the old one.
        env.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[(0x1000_0000 | 0x8000).into()])?;
        start(env, act, &i)
    });
    std::process::exit(0);
}

pub fn pick_firmware() { pick_file(PICK); }
pub fn pick_driver() { pick_file(PICK_DRIVER); }

fn pick_file(request: i32) {
    with(|env, act| {
        let i = intent(env, "android.intent.action.OPEN_DOCUMENT")?;
        let (category, kind) = (env.new_string("android.intent.category.OPENABLE")?, env.new_string("*/*")?);
        env.call_method(&i, "addCategory", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&category).into()])?;
        env.call_method(&i, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&kind).into()])?;
        env.call_method(act, "startActivityForResult", "(Landroid/content/Intent;I)V", &[(&i).into(), request.into()])?;
        Ok(())
    });
}

/// Opens a file that the picker gave.
pub fn open_uri(address: &str) -> Option<File> {
    with(|env, act| {
        let (u, mode) = (uri(env, address)?, env.new_string("r")?);
        let resolver = env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let f = env.call_method(resolver, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[(&u).into(), (&mode).into()])?.l()?;
        let fd = env.call_method(f, "detachFd", "()I", &[])?.i()?;
        Ok(unsafe { File::from_raw_fd(fd) })
    })
}

/// Puts a ZIP into the phone's Downloads folder and opens the list of apps to hand it to.
pub fn share(name: &str, zip: &[u8], title: &str) {
    with(|env, act| {
        let values = env.new_object("android/content/ContentValues", "()V", &[])?;
        let kind = env.new_string("application/zip")?;
        for (key, value) in [("_display_name", env.new_string(name)?), ("mime_type", env.new_string("application/zip")?)] {
            let key = env.new_string(key)?;
            env.call_method(&values, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&key).into(), (&value).into()])?;
        }
        let folder = env.get_static_field("android/provider/MediaStore$Downloads", "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")?.l()?;
        let resolver = env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let u = env.call_method(&resolver, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[(&folder).into(), (&values).into()])?.l()?;
        let out = env.call_method(&resolver, "openOutputStream", "(Landroid/net/Uri;)Ljava/io/OutputStream;", &[(&u).into()])?.l()?;
        let bytes = env.byte_array_from_slice(zip)?;
        env.call_method(&out, "write", "([B)V", &[(&bytes).into()])?;
        env.call_method(&out, "close", "()V", &[])?;
        let i = intent(env, "android.intent.action.SEND")?;
        env.call_method(&i, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&kind).into()])?;
        let extra = env.new_string("android.intent.extra.STREAM")?;
        env.call_method(&i, "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[(&extra).into(), (&u).into()])?;
        // With the address as its clip, the permission reaches the app that is chosen.
        let label = env.new_string(name)?;
        let clip = env.call_static_method("android/content/ClipData", "newRawUri", "(Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;", &[(&label).into(), (&u).into()])?.l()?;
        env.call_method(&i, "setClipData", "(Landroid/content/ClipData;)V", &[(&clip).into()])?;
        env.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[1.into()])?;
        let title = env.new_string(title)?;
        let chooser = env.call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[(&i).into(), (&title).into()])?.l()?;
        start(env, act, &chooser)
    });
}

// ----- The download, by Android's own download manager: it goes on without the app and after a lost connection -----

/// Where the package goes: the app's folder on the shared storage.
pub fn firmware_path() -> Option<std::path::PathBuf> {
    with(|env, act| {
        let none = JObject::null();
        let f = env.call_method(act, "getExternalFilesDir", "(Ljava/lang/String;)Ljava/io/File;", &[(&none).into()])?.l()?;
        if f.is_null() { return Ok(None); }
        Ok(Some(std::path::PathBuf::from(text(env, &f, "getAbsolutePath")?).join(FIRMWARE)))
    }).flatten()
}

/// Starts it and gives its number.
pub fn download(address: &str) -> Option<i64> {
    with(|env, act| {
        let u = uri(env, address)?;
        let r = env.new_object("android/app/DownloadManager$Request", "(Landroid/net/Uri;)V", &[(&u).into()])?;
        let (none, name, title) = (JObject::null(), env.new_string(FIRMWARE)?, env.new_string("HarmonyOS 7.0.0.130 SP6")?);
        env.call_method(&r, "setDestinationInExternalFilesDir", "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Landroid/app/DownloadManager$Request;", &[act.into(), (&none).into(), (&name).into()])?;
        env.call_method(&r, "setTitle", "(Ljava/lang/CharSequence;)Landroid/app/DownloadManager$Request;", &[(&title).into()])?;
        env.call_method(&r, "setNotificationVisibility", "(I)Landroid/app/DownloadManager$Request;", &[1.into()])?;
        let m = service(env, act, "download")?;
        env.call_method(m, "enqueue", "(Landroid/app/DownloadManager$Request;)J", &[(&r).into()])?.j()
    })
}

pub enum Download { Gone, Waiting(u64), Running(u64), Done, Failed(i64) }

pub fn download_state(id: i64) -> Download {
    with(|env, act| {
        let ids = env.new_long_array(1)?;
        env.set_long_array_region(&ids, 0, &[id])?;
        let q = env.new_object("android/app/DownloadManager$Query", "()V", &[])?;
        env.call_method(&q, "setFilterById", "([J)Landroid/app/DownloadManager$Query;", &[(&ids).into()])?;
        let m = service(env, act, "download")?;
        let c = env.call_method(m, "query", "(Landroid/app/DownloadManager$Query;)Landroid/database/Cursor;", &[(&q).into()])?.l()?;
        let mut v = [0i64; 3];
        let there = env.call_method(&c, "moveToFirst", "()Z", &[])?.z()?;
        if there {
            for (v, name) in v.iter_mut().zip(["status", "bytes_so_far", "reason"]) {
                let name = env.new_string(name)?;
                let i = env.call_method(&c, "getColumnIndexOrThrow", "(Ljava/lang/String;)I", &[(&name).into()])?.i()?;
                *v = env.call_method(&c, "getLong", "(I)J", &[JValue::Int(i)])?.j()?;
            }
        }
        env.call_method(&c, "close", "()V", &[])?;
        let done = v[1].max(0) as u64;
        Ok(match v[0] { _ if !there => Download::Gone, 2 => Download::Running(done), 8 => Download::Done, 16 => Download::Failed(v[2]), _ => Download::Waiting(done) })
    }).unwrap_or(Download::Waiting(0))
}

/// Ends it and deletes what it has loaded.
pub fn cancel_download(id: i64) {
    with(|env, act| {
        let ids = env.new_long_array(1)?;
        env.set_long_array_region(&ids, 0, &[id])?;
        let m = service(env, act, "download")?;
        env.call_method(m, "remove", "([J)I", &[(&ids).into()])?.i()
    });
}

#[cfg(feature = "emulator")]
pub fn compositor_test_requested() -> bool {
    with(|env, activity| {
        let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
        let key = env.new_string("harmou_compositor_test")?;
        env.call_method(intent, "getBooleanExtra", "(Ljava/lang/String;Z)Z", &[(&key).into(), false.into()])?.z()
    }).unwrap_or(false)
}
