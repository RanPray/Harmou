//! Harmou's Android app: the window, and what the pages ask for.
#![cfg(target_os = "android")]

mod android;
mod harmony;
mod graphics;
mod screen;

use android::Download;
use harmou::device::{self, Device, Gpu};
use harmou::locale::Locale;
use harmou::graphics::{Driver, meter_line};
use harmou::machine::{Finger, Input};
use harmou::text::text;
use harmou::ui::{Boot, Event, Firmware, Ui, REPOSITORY};
use harmou::{atlas::Atlas, firmware, gfx, logs};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, StartCause, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::platform::android::activity::{AndroidApp, WindowManagerFlags};
use winit::window::{Window, WindowId};

/// What the threads tell the window.
enum News { Picked, Progress(f32), Installed(Result<(), &'static str>), SelfTest(bool), Line(String), Ran(bool), Way(&'static str, f32, &'static str), Shown, Ended(bool), DriverImported(bool) }

struct Screen { window: Arc<Window>, surface: wgpu::Surface<'static>, config: wgpu::SurfaceConfiguration, configured: Option<(u32, u32)> }

struct App {
    activity: AndroidApp,
    news: EventLoopProxy<News>,
    data: PathBuf,
    ui: Ui,
    atlas: Atlas,
    instance: Option<wgpu::Instance>,
    adapter: Option<wgpu::Adapter>,
    renderer: Option<gfx::Renderer>,
    screen: Option<Screen>,
    device: Option<Device>,
    last: Instant,
    /// The system's bars are known; until then a few frames ask again.
    bars: u32,
    download: Option<i64>,
    poll: Instant,
    stop: Arc<AtomicBool>,
    input: Arc<Mutex<Option<Input>>>,
    /// A start of HarmonyOS hasn't ended yet.
    runs: bool,
    /// HarmonyOS has the window and the fingers; each of them has a place of its own.
    live: bool,
    fingers: [Option<u64>; 10],
    active_driver: Driver,
    last_milestone: Instant,
    meter_tick: Instant,
    meter_frames: u64,
}

impl App {
    fn harmony(&self) -> PathBuf { self.data.join("harmony") }
    fn imported(&self) -> Option<String> { fs::read_to_string(self.data.join("import")).ok() }

    /// The package that was downloaded or picked.
    fn package(&self) -> io::Result<File> {
        match self.imported() {
            Some(uri) => android::open_uri(&uri).ok_or_else(|| io::ErrorKind::NotFound.into()),
            None => File::open(android::firmware_path().ok_or(io::ErrorKind::NotFound)?),
        }
    }

    /// What the package is, without reading it whole: its images are checked when they are unpacked.
    fn judge(&self) -> Firmware {
        match self.package().and_then(|f| firmware::look(&f)) {
            Ok(p) if p.fits() => Firmware::Ready,
            Ok(p) => { log::warn!("another package: {:?} {}", p.models, p.version); Firmware::Failed("e_model") }
            Err(e) => { log::warn!("package: {e}"); Firmware::Failed(firmware::reason(&e)) }
        }
    }

    /// What is on the phone when the app opens.
    fn find(&mut self) {
        self.download = fs::read_to_string(self.data.join("download")).ok().and_then(|s| s.trim().parse().ok());
        self.ui.firmware = if firmware::installed(&self.harmony()) { Firmware::Installed } else if self.imported().is_some() { self.judge() } else { Firmware::None };
        if self.ui.firmware == Firmware::None { self.look_at_download(); }
    }

    fn look_at_download(&mut self) {
        let Some(id) = self.download else { return };
        let total = firmware::SIZE;
        self.ui.firmware = match android::download_state(id) {
            Download::Running(done) => Firmware::Downloading { done, total, waiting: false },
            Download::Waiting(done) => Firmware::Downloading { done, total, waiting: true },
            Download::Done => self.judge(),
            Download::Gone => { self.forget_download(); Firmware::None }
            Download::Failed(why) => {
                log::warn!("download failed: {why}");
                android::cancel_download(id);
                self.forget_download();
                Firmware::Failed(if why == 1006 { "e_room" } else { "e_net" })
            }
        };
    }

    fn forget_download(&mut self) { self.download = None; let _ = fs::remove_file(self.data.join("download")); }

    fn drop_package(&mut self) {
        if let Some(id) = self.download { android::cancel_download(id); }
        self.forget_download();
        if let Some(p) = android::firmware_path() { let _ = fs::remove_file(p); }
        let _ = fs::remove_file(self.data.join("import"));
    }

    fn free(&self) -> Option<u64> {
        let path = std::ffi::CString::new(self.data.as_os_str().as_encoded_bytes()).ok()?;
        let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(path.as_ptr(), s.as_mut_ptr()) } != 0 { return None; }
        let s = unsafe { s.assume_init() };
        Some(s.f_bavail as u64 * s.f_frsize as u64)
    }

    fn check(&mut self) {
        let Some(p) = android::phone() else { return };
        let name = self.adapter.as_ref().map(|a| a.get_info().name).unwrap_or_default();
        let there = |p: &str| Path::new(p).exists();
        let gpu = if there("/dev/kgsl-3d0") || name.contains("Adreno") || cfg!(feature = "emulator") { Gpu::Adreno } else if there("/dev/mali0") || name.contains("Mali") || name.contains("Immortalis") { Gpu::Mali } else { Gpu::Other };
        self.ui.graphics.hardware = match gpu { Gpu::Adreno => Driver::Turnip, Gpu::Mali => Driver::PanVk, Gpu::Other => Driver::Auto };
        self.ui.graphics.imported = graphics::has_import(&self.data, self.ui.graphics.hardware);
        let device = Device {
            chip: p.chip,
            arm64: p.arm64 || cfg!(feature = "emulator"),
            gpu,
            gpu_name: name,
            memory: p.memory,
            free: self.free(),
            android_api: p.sdk,
            android: p.android,
            kernel: fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_else(|_| kernel()).trim().into(),
            harker: self.device.as_ref().and_then(|d| d.harker),
            installed: self.ui.firmware == Firmware::Installed,
            // shortcut: a limit that was only made higher with ADB's device_config can't be seen from an app.
            limited: !android::setting("settings_enable_monitor_phantom_procs").is_some_and(|v| v == "false" || v == "0"),
        };
        self.ui.free = device.free;
        self.ui.checks = device::checks(&device);
        self.device = Some(device);
    }

    /// Whether Harker works on this phone, asked of Harker itself.
    fn self_test(&self) {
        let (news, folder) = (self.news.clone(), self.data.clone());
        std::thread::spawn(move || {
            let Some(mut c) = harker() else { return };
            let ok = match c.arg("--self-test").arg(&folder).output() {
                Ok(o) => { log::info!("self-test: {} {}", o.status, String::from_utf8_lossy(&o.stderr).trim()); o.status.success() }
                Err(e) => { log::warn!("harker: {e}"); false }
            };
            let _ = news.send_event(News::SelfTest(ok));
        });
    }

    fn install(&mut self) {
        if !cfg!(feature = "emulator") && self.free().is_some_and(|f| f < firmware::ROOM) { self.ui.firmware = Firmware::Failed("e_room"); return; }
        let package = match self.package() { Ok(f) => f, Err(e) => { log::warn!("package: {e}"); self.ui.firmware = Firmware::Failed("e_io"); return; } };
        self.ui.firmware = Firmware::Installing(0.0);
        self.activity.set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON, WindowManagerFlags::empty());
        self.stop = Arc::new(AtomicBool::new(false));
        let (news, stop, dir) = (self.news.clone(), self.stop.clone(), self.harmony());
        std::thread::spawn(move || {
            let mut told = Instant::now();
            let started = Instant::now();
            let r = firmware::look(&package).and_then(|p| firmware::install(&package, &p, &dir, &mut |f| {
                if told.elapsed() > Duration::from_millis(100) { told = Instant::now(); let _ = news.send_event(News::Progress(f)); }
                !stop.load(Relaxed)
            }));
            match &r { Ok(()) => log::info!("prepared in {:?}", started.elapsed()), Err(e) => { log::warn!("prepare: {e}"); let _ = firmware::remove(&dir); } }
            let _ = news.send_event(News::Installed(r.map_err(|e| if stop.load(Relaxed) { "" } else { firmware::reason(&e) })));
        });
    }

    /// Runs HarmonyOS' own shell in Harker and shows what it says.
    fn test_harker(&mut self) {
        self.ui.boot = Some(Boot { title: "harker_running", stage: "b_system", level: 0.1, line: String::new(), end: None, shown: false });
        self.stop = Arc::new(AtomicBool::new(false));
        let (news, stop, root, log) = (self.news.clone(), self.stop.clone(), self.harmony().join("root"), self.data.join("harker.log"));
        std::thread::spawn(move || {
            let r = run(&news, &stop, &root, &log);
            if let Err(e) = &r { log::warn!("harker: {e}"); }
            let _ = news.send_event(News::Ran(r.unwrap_or(false)));
        });
    }

    fn start(&mut self) {
        // The one before is still being ended.
        if self.runs { return; }
        let Some(window) = self.screen.as_ref().map(|s| s.window.clone()) else { return };
        self.ui.boot = Some(Boot { title: "boot_title", stage: "b_system", level: 0.03, line: String::new(), end: None, shown: false });
        self.runs = true;
        self.stop = Arc::new(AtomicBool::new(false));
        let size = window.inner_size();
        let hz = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map_or(60, |r| (r as i32 + 500) / 1000);
        let driver = self.ui.graphics.effective();
        let gpu = self.ui.graphics.hardware;
        self.active_driver = driver;
        self.last_milestone = Instant::now();
        self.ui.boot_waiting = false;
        self.ui.boot_stopping = false;
        let turnip_debug = self.device.as_ref().and_then(|d| device::turnip_debug(d.gpu, &d.gpu_name));
        let s = harmony::Start { version: self.ui.version.clone(), zone: android::zone().unwrap_or("Etc/UTC".into()), size: (size.width, size.height), hz, dpi: (window.scale_factor() * 160.0) as i32, turnip_debug, gpu, driver };
        let (news, stop, dir, log, input) = (self.news.clone(), self.stop.clone(), self.harmony(), self.data.join("harker.log"), self.input.clone());
        std::thread::spawn(move || {
            let r = harmony::run(&dir, &log, &s, &input, &stop, &|n| { let _ = news.send_event(n); });
            if let Err(e) = &r { log::warn!("HarmonyOS: {e}"); }
            let _ = news.send_event(News::Ended(r.is_ok()));
        });
    }

    /// Gives HarmonyOS the window, or takes it back for Harmou's own pages.
    fn show_harmony(&mut self, on: bool) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let native = self.screen.as_ref().and_then(|s| match s.window.window_handle().ok()?.as_raw() { RawWindowHandle::AndroidNdk(h) => Some(h.a_native_window.as_ptr()), _ => None });
        if !on { self.release_fingers(); }
        self.live = screen::set_window(native.filter(|_| on));
        self.meter_tick = Instant::now();
        self.meter_frames = screen::presented();
        log::info!("Guest display attached: {}", self.live);
        if on && !self.live { log::warn!("HarmonyOS could not attach to the Android window"); }
        self.window_flags();
        if !self.live {
            if let Some(size) = self.screen.as_ref().map(|s| s.window.inner_size()) { self.resize(size.width, size.height); }
        }
    }

    fn release_fingers(&mut self) {
        if self.live {
            if let Some(input) = self.input.lock().unwrap().as_mut() {
                let mut remaining = self.fingers.iter().flatten().count();
                for (slot, finger) in self.fingers.iter_mut().enumerate() {
                    if finger.take().is_some() {
                        remaining -= 1;
                        input.touch(slot as u32, Finger::Up, 0, 0, remaining);
                    }
                }
            }
        }
        self.fingers = [None; 10];
    }

    fn window_flags(&self) {
        let flags = WindowManagerFlags::FULLSCREEN | WindowManagerFlags::KEEP_SCREEN_ON;
        let (add, remove) = if self.live { (flags, WindowManagerFlags::empty()) } else { (WindowManagerFlags::empty(), flags) };
        self.activity.set_window_flags(add, remove);
        android::show_bars(!self.live);
    }

    fn finger(&mut self, id: u64, phase: TouchPhase, x: i32, y: i32) {
        let down = phase == TouchPhase::Started;
        let Some(slot) = self.fingers.iter().position(|f| if down { f.is_none() } else { *f == Some(id) }) else { return };
        let what = match phase { TouchPhase::Started => Finger::Down, TouchPhase::Moved => Finger::Move, _ => Finger::Up };
        self.fingers[slot] = (what != Finger::Up).then_some(id);
        let count = self.fingers.iter().flatten().count();
        if let Some(i) = self.input.lock().unwrap().as_mut() { i.touch(slot as u32, what, x, y, count); }
    }

    fn update_meter(&mut self) {
        let now = Instant::now();
        let frames = screen::presented();
        let fps = meter_line(frames.saturating_sub(self.meter_frames), now.duration_since(self.meter_tick).as_secs_f64(),
            text(self.ui.locale(), self.active_driver.key()), text(self.ui.locale(), "gpu_still"));
        let height = self.screen.as_ref().map_or(0, |s| s.config.height);
        let scale = self.scale();
        screen::meter(&mut self.atlas, &fps, scale, height);
        self.meter_frames = frames;
        self.meter_tick = now;
    }

    fn share_logs(&self) {
        let mut about = format!("Harmou {}\n", self.ui.version);
        if let Some(p) = android::phone() { about += &format!("{}, Android {} (SDK {})\n", p.model, p.android, p.sdk); }
        for c in &self.ui.checks { about += &format!("{}: {} ({:?}, {})\n", c.title, c.value, c.level, c.note); }
        about += &format!("firmware: {:?}\nfree: {:?}\nguest driver: {:?}\nnext driver: {:?}\n",
            self.ui.firmware, self.free(), self.active_driver, self.ui.graphics.effective());
        let (data, guest, running, title) = (self.data.clone(), self.harmony(), self.runs, text(self.ui.locale(), "share_logs"));
        std::thread::spawn(move || {
            let mut files = vec![("device.txt", about.into_bytes())];
            for name in ["harmou.log", "harmou.prev.log", "harker.log"] { if let Ok(b) = fs::read(data.join(name)) { files.push((name, logs::tail(b))); } }
            for name in ["kmsg.log", "refused.log"] { if let Ok(b) = fs::read(guest.join(name)) { files.push((name, logs::tail(b))); } }
            let (graphics, now) = harmony::graphics_log(&guest, running);
            let now = if now.is_empty() { fs::read(guest.join(harmony::LAST)).unwrap_or_default() } else { now };
            if !graphics.is_empty() { files.push(("harmony-graphics.txt", graphics)); }
            for (name, b) in [("harmony-now.txt", now), ("harmony-reports.txt", logs::guest_reports(&guest.join("root")))] { if !b.is_empty() { files.push((name, b)); } }
            if let Ok(o) = Command::new("/system/bin/logcat").args(["-d", "-v", "threadtime"]).output() { files.push(("logcat.txt", logs::tail(o.stdout))); }
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            android::share(&format!("harmou-logs-{time}.zip"), &logs::zip(&files), title);
        });
    }

    fn handle(&mut self, e: Event) {
        log::info!("{e:?}");
        match e {
            Event::Recheck => { self.check(); self.self_test(); }
            Event::StorageSettings => android::storage_settings(),
            Event::Source => android::open(REPOSITORY),
            Event::Import => android::pick_firmware(),
            Event::Download => {
                if !cfg!(feature = "emulator") && self.free().is_some_and(|f| f < device::MIN_INSTALL_BYTES) { self.ui.firmware = Firmware::Failed("e_room"); return; }
                self.drop_package();
                let Some(id) = android::download(firmware::URL) else { self.ui.firmware = Firmware::Failed("e_net"); return };
                self.download = Some(id);
                let _ = fs::write(self.data.join("download"), id.to_string());
                self.look_at_download();
            }
            Event::Cancel => if let Firmware::Installing(_) = self.ui.firmware { self.stop.store(true, Relaxed); } else { self.drop_package(); self.ui.firmware = Firmware::None; },
            Event::Prepare => self.install(),
            Event::Remove => {
                // Work on it ends first; its thread then clears the folder itself.
                self.stop.store(true, Relaxed);
                self.drop_package();
                let (dir, gone) = (self.harmony(), self.data.join("harmony.gone"));
                let _ = fs::remove_file(dir.join("installed"));
                if !matches!(self.ui.firmware, Firmware::Installing(_)) && fs::rename(&dir, &gone).is_ok() { std::thread::spawn(move || firmware::remove(&gone)); }
                self.ui.firmware = Firmware::None;
                self.check();
            }
            Event::Language(l) => { let _ = match l { Some(l) => fs::write(self.data.join("language"), l.tag()), None => fs::remove_file(self.data.join("language")) }; }
            Event::SetupDone => { let _ = File::create(self.data.join("setup_done")); }
            Event::TestHarker => { if !self.runs { self.test_harker(); } },
            Event::Start => self.start(),
            Event::Enter => {
                self.show_harmony(true);
                #[cfg(feature = "emulator")]
                if android::compositor_test_requested() && self.live && !screen::cached_frame() {
                    if let Some(size) = self.screen.as_ref().map(|s| s.window.inner_size()) {
                        match screen::test_pattern(size.width, size.height) {
                            Ok(()) => {
                                self.active_driver = Driver::Turnip;
                                self.ui.graphics.meter = true;
                                log::info!("compositor test submitted");
                            }
                            Err(e) => log::error!("compositor test failed: {e}"),
                        }
                    }
                }
            }
            Event::StopBoot => {
                self.stop.store(true, Relaxed);
                self.ui.boot_stopping = self.runs;
            }
            Event::ShareLogs => self.share_logs(),
            Event::ImportDriver => { if !self.ui.graphics.importing { android::pick_driver(); } }
            Event::SelectDriver(driver) => {
                if self.ui.graphics.available(driver) {
                    self.ui.graphics.selected = driver;
                    let _ = fs::write(self.data.join("gpu-driver"), driver.key());
                    self.ui.graphics.message = Some("gpu_next_start");
                    self.ui.show(harmou::ui::Screen::Main(2));
                }
            }
            Event::ToggleMeter => {
                self.ui.graphics.meter = !self.ui.graphics.meter;
                let mark = self.data.join("gpu-meter");
                if self.ui.graphics.meter { let _ = File::create(mark); } else { let _ = fs::remove_file(mark); }
            }
        }
    }

    fn scale(&self) -> f32 { self.screen.as_ref().map_or(1.0, |s| s.window.scale_factor() as f32) }
    fn redraw(&self) { if let Some(s) = &self.screen { s.window.request_redraw(); } }

    fn resize(&mut self, w: u32, h: u32) {
        let (Some(s), Some(r)) = (&mut self.screen, &self.renderer) else { return };
        (s.config.width, s.config.height) = (w.max(1), h.max(1));
        // Reconfiguring the UI swapchain disconnects its native buffer queue.
        // Keep it attached while the guest's SurfaceControl children are on screen.
        let dimensions = (s.config.width, s.config.height);
        if !self.live && s.configured != Some(dimensions) {
            s.surface.configure(&r.device, &s.config);
            s.configured = Some(dimensions);
        }
        let k = s.window.scale_factor() as f32;
        (self.ui.w, self.ui.h) = (w as f32 / k, h as f32 / k);
        self.bars = 0;
    }

    fn draw(&mut self) {
        if self.live { return; }
        let scale = self.scale();
        let (Some(s), Some(r)) = (&self.screen, &mut self.renderer) else { return };
        let frame = match s.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => { s.surface.configure(&r.device, &s.config); return; }
        };
        let (quads, clear) = self.ui.build(&mut self.atlas, scale);
        r.render(&frame.texture.create_view(&Default::default()), s.config.format, (s.config.width, s.config.height), clear, &quads, &mut self.atlas);
        s.window.pre_present_notify();
        r.queue.present(frame);
    }

    fn open_window(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let window = Arc::new(el.create_window(Window::default_attributes().with_title("Harmou")).map_err(|e| e.to_string())?);
        let instance = self.instance.get_or_insert_with(|| gfx::instance(Some(Box::new(el.owned_display_handle()))));
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        if self.renderer.is_none() {
            let (adapter, device, queue) = pollster::block_on(gfx::device(instance, Some(&surface)))?;
            log::info!("graphics: {:?}", adapter.get_info());
            self.adapter = Some(adapter);
            self.renderer = Some(gfx::Renderer::new(device, queue));
        }
        let adapter = self.adapter.as_ref().unwrap();
        let size = window.inner_size();
        let caps = surface.get_capabilities(adapter);
        let mut config = surface.get_default_config(adapter, size.width.max(1), size.height.max(1)).ok_or("the surface does not fit the graphics")?;
        config.format = caps.formats.iter().copied().find(|f| !f.has_srgb_suffix()).unwrap_or(caps.formats[0]);
        config.present_mode = wgpu::PresentMode::Fifo;
        self.screen = Some(Screen { window, surface, config, configured: None });
        self.resize(size.width, size.height);
        Ok(())
    }
}

fn kernel() -> String {
    let mut n = std::mem::MaybeUninit::<libc::utsname>::uninit();
    if unsafe { libc::uname(n.as_mut_ptr()) } != 0 { return String::new(); }
    unsafe { std::ffi::CStr::from_ptr(n.assume_init_ref().release.as_ptr()) }.to_string_lossy().into_owned()
}

fn harker() -> Option<Command> { Some(Command::new(Path::new(&android::programs()?).join("libharker.so"))) }

/// HarmonyOS' shell, asked for things that only work if its programs really run: another program, a pipe, a file.
fn run(news: &EventLoopProxy<News>, stop: &AtomicBool, root: &Path, log: &Path) -> io::Result<bool> {
    const ASK: &str = "echo harmou-start; cat /system/etc/param/ohos.para | head -n 3; uname -m; id -u; echo harmou-end";
    let mut file = File::create(log)?;
    let mut child = harker().ok_or(io::ErrorKind::NotFound)?
        .arg(root).args(["/system/bin/sh", "sh", "-c", ASK])
        .env_clear().env("PATH", "/system/bin:/vendor/bin").env("HOME", "/data")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(File::options().append(true).open(log)?)
        .spawn()?;
    let out = child.stdout.take().unwrap();
    let (reader, tell) = (news.clone(), file.try_clone()?);
    let lines = std::thread::spawn(move || {
        let (mut all, mut tell) = (vec![], tell);
        for l in io::BufRead::lines(io::BufReader::new(out)).map_while(Result::ok) { let _ = writeln!(tell, "{l}"); let _ = reader.send_event(News::Line(l.clone())); all.push(l); }
        all
    });
    let began = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? { break Some(s); }
        if stop.load(Relaxed) || began.elapsed() > Duration::from_secs(20) { let _ = child.kill(); child.wait()?; break None; }
        std::thread::sleep(Duration::from_millis(30));
    };
    // A program left behind may hold the pipe; the thread is not waited for then.
    let said = if status.is_some() { lines.join().unwrap_or_default() } else { vec![] };
    writeln!(file, "ended: {status:?} after {:?}", began.elapsed())?;
    Ok(status.is_some_and(|s| s.success()) && said.first().is_some_and(|l| l == "harmou-start") && said.last().is_some_and(|l| l == "harmou-end"))
}

impl ApplicationHandler<News> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.screen.is_some() { return; }
        if let Err(e) = self.open_window(el) { log::error!("no window: {e}"); return; }
        self.last = Instant::now();
        self.ui.motion = android::animations();
        self.ui.phone = Locale::from_android_tags(android::languages().unwrap_or_default().split(','));
        if self.device.is_none() { self.find(); self.self_test(); }
        self.check();
        self.window_flags();
        self.redraw();
    }

    // Android takes the window away when the app goes to the background.
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.release_fingers();
        screen::set_window(None);
        self.live = false;
        self.screen = None;
    }

    fn user_event(&mut self, _: &ActiveEventLoop, news: News) {
        match news {
            News::Picked => if let Some((is_driver, uri)) = android::picked() {
                if is_driver {
                    self.ui.graphics.importing = true;
                    self.ui.graphics.message = None;
                    let (news, data, gpu) = (self.news.clone(), self.data.clone(), self.ui.graphics.hardware);
                    std::thread::spawn(move || {
                        let result = android::open_uri(&uri).ok_or_else(|| io::Error::other("cannot open GPU driver"))
                            .and_then(|file| graphics::import(file, &data, gpu));
                        if let Err(e) = &result { log::warn!("GPU driver import: {e}"); }
                        let _ = news.send_event(News::DriverImported(result.is_ok()));
                    });
                } else if !matches!(self.ui.firmware, Firmware::Installing(_)) {
                    self.drop_package();
                    let _ = fs::write(self.data.join("import"), uri);
                    self.ui.firmware = self.judge();
                    if let Firmware::Failed(_) = self.ui.firmware { let _ = fs::remove_file(self.data.join("import")); }
                }
            },
            News::DriverImported(ok) => {
                self.ui.graphics.importing = false;
                self.ui.graphics.imported = graphics::has_import(&self.data, self.ui.graphics.hardware);
                self.ui.graphics.message = Some(if ok { "gpu_import_ok" } else { "gpu_import_error" });
                if ok {
                    self.ui.graphics.selected = Driver::Imported;
                    let _ = fs::write(self.data.join("gpu-driver"), Driver::Imported.key());
                }
            }
            News::Progress(f) => if let Firmware::Installing(_) = self.ui.firmware { self.ui.firmware = Firmware::Installing(f); },
            News::Installed(r) => {
                self.activity.set_window_flags(WindowManagerFlags::empty(), WindowManagerFlags::KEEP_SCREEN_ON);
                // Removed in the meantime: nothing is left to tell.
                if let Firmware::Installing(_) = self.ui.firmware {
                    self.ui.firmware = match r { Ok(()) => Firmware::Installed, Err("") => Firmware::Ready, Err(why) => Firmware::Failed(why) };
                }
                self.check();
            }
            News::SelfTest(ok) => { if let Some(d) = &mut self.device { d.harker = Some(ok); self.ui.checks = device::checks(d); } }
            News::Line(l) => if let Some(b) = &mut self.ui.boot { b.level = (b.level + 0.15).min(0.9); b.line = l; },
            News::Way(stage, level, event) => if let Some(b) = self.ui.boot.as_mut().filter(|b| level > b.level) {
                log::info!("HarmonyOS: {event}");
                self.last_milestone = Instant::now();
                self.ui.boot_waiting = false;
                (b.stage, b.level, b.line) = (stage, level, event.into());
            },
            News::Shown => if let Some(b) = &mut self.ui.boot {
                b.shown = true;
                log::info!("HarmonyOS frame available to open");
            },
            News::Ended(ok) => {
                self.runs = false;
                self.ui.boot_stopping = false;
                if self.live { self.show_harmony(false); }
                if let Some(b) = &mut self.ui.boot { b.end = Some(if ok { Ok(()) } else { Err(()) }); }
            }
            News::Ran(ok) => if let Some(b) = &mut self.ui.boot {
                (b.stage, b.end) = if ok { ("harker_runs", Some(Ok(()))) } else { ("harker_stops", Some(Err(()))) };
                if ok { b.level = 1.0; }
            },
        }
        self.redraw();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let s = self.scale();
        match e {
            WindowEvent::Resized(z) => { self.resize(z.width, z.height); self.redraw(); }
            WindowEvent::ScaleFactorChanged { .. } => if let Some(z) = self.screen.as_ref().map(|s| s.window.inner_size()) { self.resize(z.width, z.height); self.redraw(); },
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32().min(0.05);
                self.last = now;
                let mut moving = self.ui.update(dt);
                if self.bars < 120 {
                    self.bars = match android::bars() { Some((top, bottom)) => { (self.ui.top, self.ui.bottom) = (top as f32 / s, bottom as f32 / s); u32::MAX } None => self.bars + 1 };
                    moving = true;
                }
                self.draw();
                #[cfg(feature = "emulator")]
                if android::compositor_test_requested() && self.ui.boot.is_none() {
                    match graphics::test_driver_selection(&self.data) {
                        Ok(()) => log::info!("Android GPU driver selection: bundled, imported, bundled"),
                        Err(err) => log::error!("Android GPU driver selection failed: {err}"),
                    }
                    self.ui.show(harmou::ui::Screen::Boot);
                    self.ui.boot = Some(Boot { title: "boot_title", stage: "b_screen", level: 0.5, line: String::new(), end: None, shown: false });
                    let _ = self.news.send_event(News::Shown);
                }
                if self.runs && !self.ui.boot_waiting && self.last_milestone.elapsed() >= Duration::from_secs(45)
                    && self.ui.boot.as_ref().is_some_and(|b| b.level >= 0.85 && b.level < 1.0 && b.end.is_none())
                {
                    self.ui.boot_waiting = true;
                    moving = true;
                }
                if moving && !self.live { self.redraw(); }
                return;
            }
            WindowEvent::Touch(t) if self.live => { self.finger(t.id, t.phase, t.location.x as i32, t.location.y as i32); return; }
            WindowEvent::Touch(t) => {
                let phase = match t.phase { TouchPhase::Started => 0, TouchPhase::Moved => 1, TouchPhase::Ended => 2, TouchPhase::Cancelled => 3 };
                self.ui.touch(t.id, phase, t.location.x as f32 / s, t.location.y as f32 / s);
            }
            // Back to Harmou's page, from which HarmonyOS can be opened again or stopped.
            WindowEvent::KeyboardInput { event, .. } if self.live && matches!(event.logical_key, Key::Named(NamedKey::GoBack | NamedKey::BrowserBack)) => {
                if event.state == ElementState::Pressed { self.show_harmony(false); }
            }
            WindowEvent::KeyboardInput { event, .. } if matches!(event.logical_key, Key::Named(NamedKey::GoBack | NamedKey::BrowserBack)) => {
                if event.state == ElementState::Pressed && !event.repeat && !self.ui.back() { android::to_back(); }
            }
            // Back from the settings or another app: room and language may be others now.
            WindowEvent::Focused(true) => {
                self.ui.phone = Locale::from_android_tags(android::languages().unwrap_or_default().split(','));
                self.check();
            }
            _ => return,
        }
        for e in self.ui.take_events() { self.handle(e); }
        self.redraw();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if !matches!(cause, StartCause::ResumeTimeReached { .. }) { return; }
        if self.live && self.ui.graphics.meter && self.meter_tick.elapsed() >= Duration::from_secs(1) { self.update_meter(); }
        if Instant::now() >= self.poll {
            if let Firmware::Downloading { .. } = self.ui.firmware { self.look_at_download(); self.redraw(); }
            self.poll = Instant::now() + Duration::from_millis(700);
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Nothing runs while nothing moves. Only a download is asked for now and then, and only while it can be seen.
        let watch = self.screen.is_some() && matches!(self.ui.firmware, Firmware::Downloading { .. });
        let mut next = watch.then_some(self.poll);
        if self.live && self.ui.graphics.meter {
            let meter = self.meter_tick + Duration::from_secs(1);
            next = Some(next.map_or(meter, |alarm| alarm.min(meter)));
        }
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

/// Every line goes to Android's log and to `harmou.log`, which "Share logs" hands on.
struct Log { file: Mutex<File>, android: android_logger::AndroidLogger }

impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool { m.level() <= if m.target().starts_with("harmou") { log::Level::Info } else { log::Level::Warn } }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) { return; }
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        if let Ok(mut f) = self.file.lock() { let _ = writeln!(f, "{t:.3} {} {}: {}", r.level(), r.target(), r.args()); }
        self.android.log(r);
    }
    fn flush(&self) {}
}

fn start_log(data: &Path) {
    static LOG: OnceLock<Log> = OnceLock::new();
    if LOG.get().is_some() { return; }
    let path = data.join("harmou.log");
    let _ = fs::rename(&path, data.join("harmou.prev.log"));
    let Ok(file) = File::create(path) else { return };
    let log = LOG.get_or_init(|| Log { file: Mutex::new(file), android: android_logger::AndroidLogger::new(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("Harmou")) });
    if log::set_logger(log).is_ok() { log::set_max_level(log::LevelFilter::Info); }
    std::panic::set_hook(Box::new(|p| log::error!("{p}")));
}

#[no_mangle]
fn android_main(activity: AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let Some(data) = activity.internal_data_path() else { return };
    start_log(&data);
    let event_loop = match EventLoop::<News>::with_user_event().with_android_app(activity.clone()).build() {
        Ok(e) => e,
        Err(e) => {
            log::warn!("{e}: a new process");
            android::init(&activity, || ());
            android::restart();
            return;
        }
    };
    let news = event_loop.create_proxy();
    let wake = news.clone();
    android::init(&activity, move || { let _ = wake.send_event(News::Picked); });
    // What a removal was not done with.
    let gone = data.join("harmony.gone");
    if gone.exists() { std::thread::spawn(move || firmware::remove(&gone)); }
    let mut ui = Ui::new(data.join("setup_done").exists());
    let (name, code) = android::version().unwrap_or_default();
    ui.version = format!("{name} (r{code})");
    ui.graphics.meter = data.join("gpu-meter").exists();
    if let Ok(mode) = fs::read_to_string(data.join("gpu-driver")) {
        ui.graphics.selected = Driver::ALL.into_iter().find(|driver| driver.key() == mode).unwrap_or_default();
    }
    ui.chosen = fs::read_to_string(data.join("language")).ok().map(|t| Locale::from_android_tags([t.as_str()]));
    log::info!("Harmou {}", ui.version);
    let mut app = App {
        activity, news, data, ui,
        atlas: Atlas::new(), instance: None, adapter: None, renderer: None, screen: None, device: None,
        last: Instant::now(), bars: 0, download: None, poll: Instant::now(), stop: Arc::new(AtomicBool::new(false)),
        input: Arc::default(), runs: false, live: false, fingers: [None; 10],
        active_driver: Driver::Auto, last_milestone: Instant::now(), meter_tick: Instant::now(), meter_frames: 0,
    };
    if let Err(e) = event_loop.run_app(&mut app) { log::error!("{e}"); }
}
