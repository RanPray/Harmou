//! Starts HarmonyOS in Harker and follows how far it comes.
use crate::{android, harker, screen, News};
use harmou::locale::Locale;
use harmou::machine::{self, Battery, Input, Machine};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What HarmonyOS' services report, in the order they usually come, and how full that is.
const WAY: [(&str, &str, f32); 10] = [
    ("bootevent.samgr.ready", "b_services", 0.15),
    ("bootevent.hdf_devmgr.ready", "b_services", 0.22),
    ("bootevent.appspawn.started", "b_services", 0.30),
    ("bootevent.composer_host.ready", "b_screen", 0.38),
    ("bootevent.renderservice.ready", "b_screen", 0.50),
    ("bootevent.appfwk.ready", "b_screen", 0.62),
    ("bootevent.bootanimation.started", "b_screen", 0.70),
    ("bootevent.bms.main.bundles.ready", "b_home", 0.85),
    ("bootevent.account.ready", "b_home", 0.90),
    ("bootevent.launcher.ready", "b_home", 1.0),
];

/// The drivers that came with this APK, put over HarmonyOS' own once for each version of it.
fn lay(dir: &Path, version: &str) -> io::Result<()> {
    let (root, mark) = (dir.join("root"), dir.join("laid"));
    if fs::read_to_string(&mark).is_ok_and(|v| v == version) { return Ok(()); }
    let all = android::asset(c"lay.tar").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "this APK has no drivers"))?;
    // HUAWEI's own graphics driver would be found first.
    for f in fs::read_dir(root.join("vendor/etc/vulkan/icd.d"))? { fs::remove_file(f?.path())?; }
    // Several stock EGL/GLES names point at the same vendor blob. Remove the links
    // themselves before the overlay is written, so these libraries stay separate.
    const GRAPHICS: [&str; 4] = ["libEGL_impl.so", "libGLESv1_impl.so", "libGLESv2_impl.so", "libGLESv3_impl.so"];
    let vendor = root.join("vendor/lib64");
    for directory in ["passthrough", "chipsetsdk"] {
        for name in GRAPHICS {
            match fs::remove_file(vendor.join(directory).join(name)) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    for name in ["vulkan.tu.so", "vulkan.mali.so", "vulkan.mali.jm.so"] {
        let _ = fs::remove_file(vendor.join("passthrough").join(format!("{name}.bundled")));
    }
    let mut tar = Command::new("/system/bin/tar").args(["-x", "-f", "-", "-C"]).arg(&root).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let written = io::Write::write_all(&mut tar.stdin.take().unwrap(), &all);
    let end = tar.wait_with_output()?;
    if !end.status.success() { return Err(io::Error::other(format!("tar: {}", String::from_utf8_lossy(&end.stderr).trim()))); }
    written?;
    for name in GRAPHICS {
        let path = vendor.join("passthrough").join(name);
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(io::Error::other(format!("missing Mesa graphics library: {name}")));
        }
    }
    log::info!("HarmonyOS graphics overlay installed: Mesa EGL/GLES and Vulkan bridge");
    fs::write(mark, version)
}

pub struct Start { pub version: String, pub zone: String, pub language: Locale, pub size: (u32, u32), pub hz: i32, pub dpi: i32, pub turnip_debug: Option<&'static str>, pub gpu: harmou::graphics::Driver, pub driver: harmou::graphics::Driver }

/// Runs it until it ends or `stop` is set.
pub fn run(dir: &Path, log: &Path, s: &Start, input: &Mutex<Option<Input>>, stop: &Arc<AtomicBool>, tell: &dyn Fn(News)) -> io::Result<()> {
    let kmsg = dir.join("kmsg.log");
    match fs::remove_file(&kmsg) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(io::Error::new(err.kind(), format!("clearing the previous guest log: {err}"))),
    }
    lay(dir, &s.version)?;
    crate::graphics::select(dir, dir.parent().unwrap_or(dir), s.gpu, s.driver)?;
    log::info!("Guest Vulkan driver selected: {:?}", s.driver);
    let root = dir.join("root");
    machine::begin(dir)?;
    *input.lock().unwrap() = Some(machine::prepare(dir, &Machine { w: s.size.0, h: s.size.1, zone: &s.zone, language: s.language })?);
    let (mut battery, mut asked) = (None, std::time::Instant::now());
    feed(&root, &mut battery);
    let _listener = screen::open(&root, s.size.0 as i32, s.size.1 as i32, s.hz, s.dpi)?;
    let mut command = harker().ok_or(io::ErrorKind::NotFound)?;
    command.arg(&root).args(["/system/bin/init", "init"])
        .env_clear().env("PATH", "/system/bin:/vendor/bin")
        .current_dir(&root).process_group(0)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(File::create(log)?);
    if let Some(mode) = s.turnip_debug {
        command.env("TU_DEBUG", mode);
        log::info!("HarmonyOS Turnip compatibility mode: {mode}");
    }
    let mut init = command.spawn()?;
    let (mut read, mut left, mut reached, mut shown, mut launcher_ready) = (0, String::new(), 0u16, false, false);
    let mut woken: Option<std::time::Instant> = None;
    let end = loop {
        if let Some(s) = init.try_wait()? { break Err(io::Error::other(format!("init ended: {s}"))); }
        // With init, Harker ends all the others.
        if stop.load(Relaxed) {
            // Its log is gone with it, and a start that got stuck is asked about afterwards.
            if !launcher_ready { let _ = std::fs::write(dir.join(LAST), graphics_log(dir, true).1); }
            init.kill()?;
            init.wait()?;
            break Ok(());
        }
        if let Ok(mut f) = File::open(&kmsg) {
            let mut b = vec![];
            f.seek(SeekFrom::Start(read))?;
            read += f.read_to_end(&mut b)? as u64;
            left += &String::from_utf8_lossy(&b);
            for (index, (event, stage, level)) in WAY.into_iter().enumerate() {
                if reached & (1 << index) == 0 && harmou::logs::guest_parameter_set(&left, event) {
                    reached |= 1 << index;
                    if event == "bootevent.account.ready" { File::create(dir.join(machine::LIVED))?; }
                    launcher_ready |= event == "bootevent.launcher.ready";
                    tell(News::Way(stage, level, event));
                }
            }
            // Chosen in HarmonyOS: Harmou speaks it too.
            if left.contains("key: persist.global.language") {
                if let Some(l) = ask(&root, &["/system/bin/param", "param", "get", "persist.global.language"]).ok().and_then(|b| Locale::from_tag(String::from_utf8_lossy(&b).trim())) { tell(News::Language(l)); }
            }
            // The start of a name may be at the end of what there is so far.
            let keep = (left.len().saturating_sub(64)..left.len()).find(|i| left.is_char_boundary(*i)).unwrap_or(left.len());
            left.drain(..keep);
        }
        if !shown && screen::ready_to_open(launcher_ready) { shown = true; tell(News::Shown); }
        // HarmonyOS turns its screen off after half a minute without a finger, and no finger wakes it again.
        if !screen::watched() { woken = None; } else if woken.is_none_or(|t| t.elapsed() > Duration::from_secs(15)) {
            woken = Some(std::time::Instant::now());
            if let Some(i) = input.lock().unwrap().as_mut() { i.key(143, true); i.key(143, false); }
        }
        if asked.elapsed() > Duration::from_secs(5) { asked = std::time::Instant::now(); feed(&root, &mut battery); }
        std::thread::sleep(Duration::from_millis(200));
    };
    *input.lock().unwrap() = None;
    end
}

/// Hands HarmonyOS the phone's battery when it has changed.
fn feed(root: &Path, last: &mut Option<Battery>) {
    let now = android::battery();
    if now.is_none() || now == *last { return; }
    if let Err(e) = machine::battery(root, &now.unwrap()) { log::warn!("battery: {e}"); }
    *last = now;
}

/// What a program of HarmonyOS' says, run beside it.
fn ask(root: &Path, program: &[&str]) -> io::Result<Vec<u8>> {
    let runtime = harker().ok_or(io::ErrorKind::NotFound)?;
    let mut child = Command::new("/system/bin/toybox")
        .args(["timeout", "-s", "KILL", "40"])
        .arg(runtime.get_program()).arg(root)
        .args(program)
        .env_clear().env("PATH", "/system/bin:/vendor/bin").current_dir(root)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut all = vec![];
    child.stdout.take().unwrap().take(32 << 20).read_to_end(&mut all)?;
    let status = child.wait()?;
    if all.is_empty() { return Err(io::Error::other(format!("{} returned nothing ({status})", program[1]))); }
    Ok(all)
}

/// What HarmonyOS' log held when a start was stopped before its home screen.
pub const LAST: &str = "harmony-now.txt";

/// Export a bounded dump of the guest graphics tags while its hilog service is alive.
/// The display's and launcher's part of HarmonyOS' log, and all of what it holds now.
pub fn graphics_log(dir: &Path, running: bool) -> (Vec<u8>, Vec<u8>) {
    let root = dir.join("root");
    let all = if running {
        ask(&root, &["/system/bin/hilog", "hilog", "-x"]).unwrap_or_else(|err| format!("{err}\n").into_bytes())
    } else {
        Vec::new()
    };
    let mut output = harmou::logs::filter_guest_trace(&all[..]);
    let persisted = harmou::logs::guest_graphics_from_disk(&root);
    if !persisted.is_empty() {
        output.extend_from_slice(b"\n--- persisted guest graphics logs ---\n");
        output.extend_from_slice(&persisted);
    }
    (output, harmou::logs::tail(all))
}
