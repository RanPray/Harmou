#![cfg(target_os = "android")]

use harmou::device::{DeviceInfo, MIN_INSTALL_BYTES};
use harmou::locale::Locale;
use jni::errors::Result;
use jni::objects::{JObject, JString, JValue};
use jni::JNIEnv;
use ndk_sys::ANativeActivity;
use std::ffi::{c_void, CStr};
use std::mem::MaybeUninit;

const INK: i32 = 0xff241b1bu32 as i32;
const MUTED: i32 = 0xff665555u32 as i32;
const RED: i32 = 0xffb52035u32 as i32;

#[no_mangle]
/// # Safety
/// Android calls this thread entry point with a live NativeActivity and JNI environment.
pub unsafe extern "C" fn ANativeActivity_onCreate(
    activity: *mut ANativeActivity,
    _state: *mut c_void,
    _state_size: usize,
) {
    let Some(activity) = activity.as_mut() else { return };
    let Some(callbacks) = activity.callbacks.as_mut() else { return };
    callbacks.onResume = Some(refresh);
    show(activity, true);
}

unsafe extern "C" fn refresh(activity: *mut ANativeActivity) {
    let Some(activity) = activity.as_ref() else { return };
    show(activity, false);
}

unsafe fn show(activity: &ANativeActivity, first_launch: bool) {
    let Ok(mut env) = JNIEnv::from_raw(activity.env) else { return };
    let host = JObject::from_raw(activity.clazz);
    let result = env.with_local_frame(64, |env| {
        if first_launch {
            use_android_views(env, &host)?;
        }
        draw(env, &host)
    });
    if let Err(error) = result {
        describe_and_clear(&mut env);
        let result = env.with_local_frame(8, |env| startup_failure(env, &host, &error.to_string()));
        if result.is_err() {
            describe_and_clear(&mut env);
        }
    }
}

fn use_android_views(env: &mut JNIEnv<'_>, host: &JObject<'_>) -> Result<()> {
    let window = env.call_method(host, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    // NativeActivity claims the surface and input queue before loading Rust.
    // Release both before ViewRoot attaches so Android draws and dispatches to our views.
    let none = JObject::null();
    env.call_method(&window, "takeSurface", "(Landroid/view/SurfaceHolder$Callback2;)V", &[(&none).into()])?;
    env.call_method(&window, "takeInputQueue", "(Landroid/view/InputQueue$Callback;)V", &[(&none).into()])?;
    let format = env.get_static_field("android/graphics/PixelFormat", "RGBA_8888", "I")?.i()?;
    env.call_method(window, "setFormat", "(I)V", &[format.into()])?;
    Ok(())
}

fn describe_and_clear(env: &mut JNIEnv<'_>) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

fn startup_failure(env: &mut JNIEnv<'_>, host: &JObject<'_>, detail: &str) -> Result<()> {
    let tag = JObject::from(env.new_string("Harmou")?);
    let report = JObject::from(env.new_string(format!("Device check screen failed: {detail}"))?);
    env.call_static_method("android/util/Log", "e", "(Ljava/lang/String;Ljava/lang/String;)I", &[(&tag).into(), (&report).into()])?;
    let view = env.new_object("android/widget/TextView", "(Landroid/content/Context;)V", &[host.into()])?;
    let message = JObject::from(env.new_string(format!("Harmou\n{detail}"))?);
    env.call_method(&view, "setText", "(Ljava/lang/CharSequence;)V", &[(&message).into()])?;
    env.call_method(&view, "setGravity", "(I)V", &[17.into()])?;
    env.call_method(host, "setContentView", "(Landroid/view/View;)V", &[(&view).into()])?;
    Ok(())
}

fn draw(env: &mut JNIEnv<'_>, host: &JObject<'_>) -> Result<()> {
    let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()? as u32;
    let model = static_text(env, "SOC_MODEL")?;
    let manufacturer = static_text(env, "SOC_MANUFACTURER")?;
    let kernel = kernel_release();
    let storage = storage_bytes(env, host)?;
    let abi_list = env.get_static_field("android/os/Build", "SUPPORTED_64_BIT_ABIS", "[Ljava/lang/String;")?.l()?;
    let abi_array = jni::objects::JObjectArray::from(abi_list);
    let mut arm64 = false;
    for i in 0..env.get_array_length(&abi_array)? {
        let abi = JString::from(env.get_object_array_element(&abi_array, i)?);
        let text: String = env.get_string(&abi)?.into();
        arm64 |= text == "arm64-v8a";
    }
    let compatible = DeviceInfo {
        android_api: sdk,
        kernel_release: &kernel,
        supports_arm64: arm64,
        soc_manufacturer: &manufacturer,
        soc_model: &model,
        has_kgsl: std::path::Path::new("/dev/kgsl-3d0").exists(),
        available_install_bytes: storage,
    }
    .compatibility();

    let resources = env.call_method(host, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let configuration = env.call_method(&resources, "getConfiguration", "()Landroid/content/res/Configuration;", &[])?.l()?;
    let locale_list = env.call_method(configuration, "getLocales", "()Landroid/os/LocaleList;", &[])?.l()?;
    let tags = java_text(env, &locale_list, "toLanguageTags")?;
    let locale = Locale::from_android_tags(tags.split(','));
    let density = env.call_method(resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let dp = env.get_field(density, "density", "F")?.f()?;

    let scroll = env.new_object("android/widget/ScrollView", "(Landroid/content/Context;)V", &[host.into()])?;
    env.call_method(&scroll, "setFillViewport", "(Z)V", &[true.into()])?;
    env.call_method(&scroll, "setBackgroundColor", "(I)V", &[(0xfff6f0efu32 as i32).into()])?;
    let content = env.new_object("android/widget/LinearLayout", "(Landroid/content/Context;)V", &[host.into()])?;
    env.call_method(&content, "setOrientation", "(I)V", &[1.into()])?;
    let pad = (22.0 * dp).round() as i32;
    env.call_method(&content, "setPadding", "(IIII)V", &[pad.into(), pad.into(), pad.into(), pad.into()])?;
    env.call_method(&scroll, "addView", "(Landroid/view/View;)V", &[(&content).into()])?;

    text(env, host, &content, "Harmou", 24.0, RED, 10, dp)?;
    text(env, host, &content, label(locale, "check"), 32.0, INK, 14, dp)?;
    text(env, host, &content, label(locale, "requirement"), 16.0, MUTED, 24, dp)?;
    let panel = env.new_object("android/widget/LinearLayout", "(Landroid/content/Context;)V", &[host.into()])?;
    env.call_method(&panel, "setOrientation", "(I)V", &[1.into()])?;
    env.call_method(&panel, "setPadding", "(IIII)V", &[pad.into(), pad.into(), pad.into(), pad.into()])?;
    let fill = env.new_object("android/graphics/drawable/GradientDrawable", "()V", &[])?;
    env.call_method(&fill, "setColor", "(I)V", &[(0xfffffaf9u32 as i32).into()])?;
    env.call_method(&fill, "setCornerRadius", "(F)V", &[(24.0 * dp).into()])?;
    env.call_method(&panel, "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[(&fill).into()])?;
    let params = env.new_object("android/widget/LinearLayout$LayoutParams", "(II)V", &[(-1).into(), (-2).into()])?;
    env.call_method(&params, "setMargins", "(IIII)V", &[0.into(), 0.into(), 0.into(), pad.into()])?;
    env.call_method(&content, "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[(&panel).into(), (&params).into()])?;
    let free = storage.map(|bytes| format!("{:.2} GB", bytes as f64 / 1e9)).unwrap_or_else(|| "—".into());
    text(env, host, &panel, &free, 38.0, RED, 4, dp)?;
    text(env, host, &panel, label(locale, "available"), 15.0, MUTED, 0, dp)?;
    if let Some(bytes) = storage.filter(|&bytes| bytes < MIN_INSTALL_BYTES) {
        let more = format!("{:.2} GB", (MIN_INSTALL_BYTES - bytes) as f64 / 1e9);
        let message = label(locale, "need_more").replace("%1$s", &more);
        text(env, host, &panel, &message, 16.0, RED, 0, dp)?;
    }
    let ram = physical_ram(env, host)?.map(|bytes| format!("{:.1} GB", bytes as f64 / 1e9)).unwrap_or_else(|| "—".into());
    for value in [
        format!("{manufacturer} {model} · {}", if arm64 { "ARM64" } else { "—" }),
        format!("Android API {sdk}"),
        format!("Linux {kernel}"),
        format!("RAM · {ram}"),
    ] {
        text(env, host, &content, &value, 17.0, INK, 12, dp)?;
    }
    if !compatible.can_try_start() {
        text(env, host, &content, label(locale, "unsupported"), 16.0, RED, 16, dp)?;
    }
    text(env, host, &content, label(locale, "preview"), 14.0, MUTED, 16, dp)?;
    env.call_method(host, "setContentView", "(Landroid/view/View;)V", &[(&scroll).into()])?;
    Ok(())
}

fn text(
    env: &mut JNIEnv<'_>, host: &JObject<'_>, parent: &JObject<'_>, value: &str,
    size: f32, color: i32, bottom: i32, dp: f32,
) -> Result<()> {
    let view = env.new_object("android/widget/TextView", "(Landroid/content/Context;)V", &[host.into()])?;
    let value = JObject::from(env.new_string(value)?);
    env.call_method(&view, "setText", "(Ljava/lang/CharSequence;)V", &[(&value).into()])?;
    env.call_method(&view, "setTextSize", "(F)V", &[size.into()])?;
    env.call_method(&view, "setTextColor", "(I)V", &[color.into()])?;
    let inset = (bottom as f32 * dp).round() as i32;
    env.call_method(&view, "setPadding", "(IIII)V", &[0.into(), 0.into(), 0.into(), inset.into()])?;
    env.call_method(parent, "addView", "(Landroid/view/View;)V", &[(&view).into()])?;
    Ok(())
}

fn static_text(env: &mut JNIEnv<'_>, field: &str) -> Result<String> {
    let text = JString::from(env.get_static_field("android/os/Build", field, "Ljava/lang/String;")?.l()?);
    let decoded: String = env.get_string(&text)?.into();
    Ok(decoded)
}

fn java_text(env: &mut JNIEnv<'_>, value: &JObject<'_>, method: &str) -> Result<String> {
    let text = JString::from(env.call_method(value, method, "()Ljava/lang/String;", &[])?.l()?);
    let decoded: String = env.get_string(&text)?.into();
    Ok(decoded)
}

fn physical_ram(env: &mut JNIEnv<'_>, host: &JObject<'_>) -> Result<Option<u64>> {
    let service = JObject::from(env.new_string("activity")?);
    let manager = env.call_method(host, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&service).into()])?.l()?;
    if manager.is_null() { return Ok(None) }
    let memory = env.new_object("android/app/ActivityManager$MemoryInfo", "()V", &[])?;
    env.call_method(&manager, "getMemoryInfo", "(Landroid/app/ActivityManager$MemoryInfo;)V", &[(&memory).into()])?;
    Ok(u64::try_from(env.get_field(memory, "totalMem", "J")?.j()?).ok())
}

fn storage_bytes(env: &mut JNIEnv<'_>, host: &JObject<'_>) -> Result<Option<u64>> {
    let files = env.call_method(host, "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
    let path_text = java_text(env, &files, "getAbsolutePath")?;
    let path = JObject::from(env.new_string(path_text)?);
    let fs = env.new_object("android/os/StatFs", "(Ljava/lang/String;)V", &[JValue::Object(&path)])?;
    Ok(u64::try_from(env.call_method(fs, "getAvailableBytes", "()J", &[])?.j()?).ok())
}

fn kernel_release() -> String {
    let mut name = MaybeUninit::<libc::utsname>::uninit();
    unsafe {
        if libc::uname(name.as_mut_ptr()) != 0 {
            return String::new();
        }
        CStr::from_ptr(name.assume_init_ref().release.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

fn label(locale: Locale, key: &str) -> &'static str {
    if key == "preview" {
        return match locale {
            Locale::English => "Device check preview. HarmonyOS startup is not available in this build.",
            Locale::Indonesian => "Pratinjau cek perangkat. Build ini belum bisa menjalankan HarmonyOS.",
            Locale::Arabic => "معاينة فحص الهاتف. تشغيل HarmonyOS غير متاح في هذا الإصدار.",
            Locale::Japanese => "端末チェックのプレビューです。このビルドでは HarmonyOS を起動できません。",
            Locale::Vietnamese => "Bản xem trước kiểm tra thiết bị. Bản này chưa khởi động được HarmonyOS.",
            Locale::ChineseSimplified => "设备检查预览。此版本暂不能启动 HarmonyOS。",
            Locale::ChineseTraditional => "裝置檢查預覽。此版本暫時無法啟動 HarmonyOS。",
        };
    }
    let strings = match locale {
        Locale::English => include_str!("../../../app/src/main/res/values/harmou.xml"),
        Locale::Indonesian => include_str!("../../../app/src/main/res/values-id/harmou.xml"),
        Locale::Arabic => include_str!("../../../app/src/main/res/values-ar/harmou.xml"),
        Locale::Japanese => include_str!("../../../app/src/main/res/values-ja/harmou.xml"),
        Locale::Vietnamese => include_str!("../../../app/src/main/res/values-vi/harmou.xml"),
        Locale::ChineseSimplified => include_str!("../../../app/src/main/res/values-zh-rCN/harmou.xml"),
        Locale::ChineseTraditional => include_str!("../../../app/src/main/res/values-zh-rTW/harmou.xml"),
    };
    let entry = format!("<string name=\"harmou_{key}\">");
    strings.lines().find_map(|line| line.trim().strip_prefix(&entry)?.strip_suffix("</string>")).unwrap_or("")
}
