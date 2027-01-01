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
const RED: i32 = 0xffa51d34u32 as i32;
const PAPER: i32 = 0xfffaf3eeu32 as i32;
const CREAM: i32 = 0xfffff7f0u32 as i32;
const BLUSH: i32 = 0xffffd8d5u32 as i32;
const HAIRLINE: i32 = 0xffead9d5u32 as i32;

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
    let result = env.with_local_frame(160, |env| {
        if first_launch {
            use_android_views(env, &host)?;
        }
        if first_launch { Ok(()) } else { draw(env, &host) }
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
    let dp = env.get_field(&density, "density", "F")?.f()?;

    let width = env.get_field(&density, "widthPixels", "I")?.i()?;
    let scroll = env.new_object(
        "android/widget/ScrollView", "(Landroid/content/Context;)V", &[host.into()],
    )?;
    env.call_method(&scroll, "setFillViewport", "(Z)V", &[true.into()])?;
    env.call_method(&scroll, "setVerticalScrollBarEnabled", "(Z)V", &[false.into()])?;
    env.call_method(&scroll, "setBackgroundColor", "(I)V", &[PAPER.into()])?;
    let surface = Screen { host, dp };
    let content = surface.column(env)?;
    surface.inset(env, &content, 24, 22, 24, 30)?;
    let params = env.new_object(
        "android/widget/FrameLayout$LayoutParams",
        "(III)V",
        &[width.min(surface.px(520)).into(), (-2).into(), 1.into()],
    )?;
    env.call_method(
        &scroll, "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &[(&content).into(), (&params).into()],
    )?;

    surface.text(env, &content, "Harmou", 23.0, RED, true, 25)?;
    let hero = surface.column(env)?;
    surface.inset(env, &hero, 23, 24, 23, 22)?;
    surface.fill(env, &hero, RED, 32)?;
    surface.add_section(env, &content, &hero, 24)?;

    let memory = physical_ram(env, host)?;
    // Android reports usable RAM; advertised 6 GB phones have memory reserved by hardware.
    let memory_ok = memory.is_some_and(|bytes| bytes > 4 * (1 << 30));
    let state = if !compatible.can_try_start() || !memory_ok || storage.is_none() {
        "attention"
    } else if compatible.can_install() {
        "checks_passed"
    } else {
        "storage_low"
    };
    surface.text(env, &hero, label(locale, "check"), 14.0, BLUSH, true, 8)?;
    surface.text(env, &hero, label(locale, state), 33.0, CREAM, true, 20)?;

    let free = storage.map(|bytes| format!("{:.1} GB", bytes as f64 / 1e9)).unwrap_or_else(|| "—".into());
    surface.text(env, &hero, &free, 46.0, CREAM, true, 1)?;
    surface.text(env, &hero, label(locale, "available"), 14.0, BLUSH, false, 10)?;
    let meter = surface.storage_meter(env, &hero)?;
    let amount = storage.unwrap_or(0).min(MIN_INSTALL_BYTES);
    let progress = ((amount * 100) / MIN_INSTALL_BYTES) as i32;
    if let Some(bytes) = storage.filter(|&bytes| bytes < MIN_INSTALL_BYTES) {
        let needed = ((MIN_INSTALL_BYTES - bytes) as f64 / 1e8).ceil() / 10.0;
        let caption = label(locale, "need_more").replace("%1$s", &format!("{needed:.1} GB"));
        surface.text(env, &hero, &caption, 14.0, CREAM, true, 0)?;
    } else {
        surface.text(env, &hero, label(locale, "storage_min"), 14.0, BLUSH, false, 0)?;
    }

    let details = surface.column(env)?;
    surface.add_section(env, &content, &details, 18)?;
    surface.text(env, &details, label(locale, "device_details"), 22.0, INK, true, 14)?;
    let ram = memory.map(|bytes| format!("{:.1} GB", bytes as f64 / 1e9)).unwrap_or_else(|| "—".into());
    let chip = [manufacturer.trim(), model.trim()]
        .into_iter()
        .filter(|part| !part.is_empty() && !part.eq_ignore_ascii_case("unknown"))
        .collect::<Vec<_>>()
        .join(" ");
    let chip = if chip.is_empty() { "—".to_owned() } else { chip };
    let release = static_text_class(env, "android/os/Build$VERSION", "RELEASE")?;
    let kernel = kernel.split('-').next().unwrap_or("—");
    let chip_text = if arm64 { format!("{chip} · ARM64") } else { chip };
    for (name, value) in [
        (label(locale, "processor"), chip_text),
        ("Android", release),
        ("Kernel", format!("Linux {kernel}")),
        ("RAM", ram),
    ] {
        surface.detail(env, &details, name, &value)?;
    }
    if !compatible.can_try_start() {
        surface.text(env, &content, label(locale, "unsupported"), 15.0, RED, true, 14)?;
    }
    if !memory_ok && memory.is_some() {
        surface.text(env, &content, label(locale, "ram_min"), 15.0, RED, true, 14)?;
    }
    surface.text(env, &content, label(locale, "preview"), 14.0, MUTED, false, 0)?;
    env.call_method(host, "setContentView", "(Landroid/view/View;)V", &[(&scroll).into()])?;

    let motion = env.call_static_method(
        "android/animation/ValueAnimator", "areAnimatorsEnabled", "()Z", &[],
    )?.z()?;
    // Motion is an enhancement. Keep the attached screen if an OEM overrides an animation API.
    let enhancement = (|| -> Result<()> {
        env.call_method(&meter, "setProgress", "(IZ)V", &[progress.into(), motion.into()])?;
        if motion {
            surface.enter(env, &hero, 12.0, 250, 0)?;
            surface.enter(env, &details, 18.0, 300, 28)?;
        }
        Ok(())
    })();
    if enhancement.is_err() {
        describe_and_clear(env);
    }
    Ok(())
}

struct Screen<'host, 'object> {
    host: &'host JObject<'object>,
    dp: f32,
}

impl Screen<'_, '_> {
    fn px(&self, dp: i32) -> i32 { (dp as f32 * self.dp).round() as i32 }

    fn column<'local>(&self, env: &mut JNIEnv<'local>) -> Result<JObject<'local>> {
        let panel = env.new_object("android/widget/LinearLayout", "(Landroid/content/Context;)V", &[self.host.into()])?;
        env.call_method(&panel, "setOrientation", "(I)V", &[1.into()])?;
        Ok(panel)
    }

    fn inset(&self, env: &mut JNIEnv<'_>, view: &JObject<'_>, start: i32, top: i32, end: i32, bottom: i32) -> Result<()> {
        env.call_method(view, "setPaddingRelative", "(IIII)V", &[
            self.px(start).into(), self.px(top).into(), self.px(end).into(), self.px(bottom).into(),
        ])?;
        Ok(())
    }

    fn fill(&self, env: &mut JNIEnv<'_>, view: &JObject<'_>, color: i32, radius: i32) -> Result<()> {
        let fill = env.new_object("android/graphics/drawable/GradientDrawable", "()V", &[])?;
        env.call_method(&fill, "setColor", "(I)V", &[color.into()])?;
        env.call_method(&fill, "setCornerRadius", "(F)V", &[(self.px(radius) as f32).into()])?;
        env.call_method(view, "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[(&fill).into()])?;
        Ok(())
    }

    fn add_section(&self, env: &mut JNIEnv<'_>, parent: &JObject<'_>, view: &JObject<'_>, bottom: i32) -> Result<()> {
        let params = env.new_object("android/widget/LinearLayout$LayoutParams", "(II)V", &[(-1).into(), (-2).into()])?;
        env.call_method(&params, "setMargins", "(IIII)V", &[0.into(), 0.into(), 0.into(), self.px(bottom).into()])?;
        env.call_method(parent, "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[view.into(), (&params).into()])?;
        Ok(())
    }

    fn text(&self, env: &mut JNIEnv<'_>, parent: &JObject<'_>, value: &str, size: f32, color: i32, medium: bool, bottom: i32) -> Result<()> {
        let view = env.new_object("android/widget/TextView", "(Landroid/content/Context;)V", &[self.host.into()])?;
        let value = JObject::from(env.new_string(value)?);
        env.call_method(&view, "setText", "(Ljava/lang/CharSequence;)V", &[(&value).into()])?;
        env.call_method(&view, "setTextSize", "(F)V", &[size.into()])?;
        env.call_method(&view, "setTextColor", "(I)V", &[color.into()])?;
        env.call_method(&view, "setIncludeFontPadding", "(Z)V", &[false.into()])?;
        if medium {
            let family = JObject::from(env.new_string("sans-serif-medium")?);
            let face = env.call_static_method("android/graphics/Typeface", "create", "(Ljava/lang/String;I)Landroid/graphics/Typeface;", &[(&family).into(), 0.into()])?.l()?;
            env.call_method(&view, "setTypeface", "(Landroid/graphics/Typeface;)V", &[(&face).into()])?;
        }
        self.inset(env, &view, 0, 0, 0, bottom)?;
        env.call_method(parent, "addView", "(Landroid/view/View;)V", &[(&view).into()])?;
        Ok(())
    }

    fn storage_meter<'local>(&self, env: &mut JNIEnv<'local>, parent: &JObject<'_>) -> Result<JObject<'local>> {
        let style = env.get_static_field("android/R$attr", "progressBarStyleHorizontal", "I")?.i()?;
        let none = JObject::null();
        let bar = env.new_object(
            "android/widget/ProgressBar", "(Landroid/content/Context;Landroid/util/AttributeSet;I)V",
            &[self.host.into(), (&none).into(), style.into()],
        )?;
        env.call_method(&bar, "setMax", "(I)V", &[100.into()])?;
        for (method, color) in [("setProgressTintList", CREAM), ("setProgressBackgroundTintList", 0xffd67784u32 as i32)] {
            let tint = env.call_static_method(
                "android/content/res/ColorStateList", "valueOf", "(I)Landroid/content/res/ColorStateList;", &[color.into()],
            )?.l()?;
            env.call_method(&bar, method, "(Landroid/content/res/ColorStateList;)V", &[(&tint).into()])?;
        }
        self.add_section(env, parent, &bar, 10)?;
        Ok(bar)
    }

    fn detail(&self, env: &mut JNIEnv<'_>, parent: &JObject<'_>, name: &str, value: &str) -> Result<()> {
        let rule = env.new_object("android/view/View", "(Landroid/content/Context;)V", &[self.host.into()])?;
        env.call_method(&rule, "setBackgroundColor", "(I)V", &[HAIRLINE.into()])?;
        env.call_method(parent, "addView", "(Landroid/view/View;II)V", &[(&rule).into(), (-1).into(), self.px(1).max(1).into()])?;
        let row = self.column(env)?;
        self.inset(env, &row, 0, 10, 0, 10)?;
        self.text(env, &row, name, 13.0, MUTED, false, 4)?;
        self.text(env, &row, value, 17.0, INK, true, 0)?;
        env.call_method(parent, "addView", "(Landroid/view/View;)V", &[(&row).into()])?;
        Ok(())
    }

    fn enter(&self, env: &mut JNIEnv<'_>, view: &JObject<'_>, offset: f32, duration: i64, delay: i64) -> Result<()> {
        env.call_method(view, "setTranslationY", "(F)V", &[(offset * self.dp).into()])?;
        let effect = env.call_method(view, "animate", "()Landroid/view/ViewPropertyAnimator;", &[])?.l()?;
        let result = "Landroid/view/ViewPropertyAnimator;";
        env.call_method(&effect, "translationY", &format!("(F){result}"), &[0.0f32.into()])?;
        env.call_method(&effect, "setDuration", &format!("(J){result}"), &[duration.into()])?;
        env.call_method(&effect, "setStartDelay", &format!("(J){result}"), &[delay.into()])?;
        let curve = env.new_object("android/view/animation/DecelerateInterpolator", "(F)V", &[1.75f32.into()])?;
        env.call_method(&effect, "setInterpolator", &format!("(Landroid/animation/TimeInterpolator;){result}"), &[(&curve).into()])?;
        env.call_method(&effect, "start", "()V", &[])?;
        Ok(())
    }
}

fn static_text(env: &mut JNIEnv<'_>, field: &str) -> Result<String> {
    static_text_class(env, "android/os/Build", field)
}

fn static_text_class(env: &mut JNIEnv<'_>, class: &str, field: &str) -> Result<String> {
    let text = JString::from(env.get_static_field(class, field, "Ljava/lang/String;")?.l()?);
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
