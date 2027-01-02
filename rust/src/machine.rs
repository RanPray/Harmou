//! The machine that HarmonyOS finds itself on: folders, devices and descriptions that a kernel and a boot loader would give.
//! Made anew before each start. The list follows Droidmony's Main.java (AGPL-3.0).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use crate::locale::Locale;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// The screen in points, and Android's name of the time zone.
pub struct Machine<'a> { pub w: u32, pub h: u32, pub zone: &'a str, pub language: Locale }

/// As Android tells it: percent, its numbers for the state and the plug, tenths of a degree, and millivolts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery { pub level: i32, pub status: i32, pub plugged: i32, pub temperature: i32, pub millivolts: i32 }

/// Where the fingers and keys go in.
pub struct Input { touch: File, keys: File }

const FOLDERS: &str = "log mnt/sandbox mnt/data updater eng_system eng_chipset module_update dev/unix/socket dev/memcg dev/cpuset dev/cpuctl dev/__parameters__ storage config cust data tmp sys dev/input sys/dev/char sys/class/input";

fn put(path: &Path, text: &str) -> io::Result<()> {
    if let Some(p) = path.parent() { fs::create_dir_all(p)?; }
    // Changed in place only where it has changed: many of these files belong to the firmware.
    if fs::read(path).is_ok_and(|b| b == text.as_bytes()) { return Ok(()); }
    fs::write(path, text)
}

fn clear(folder: &Path) -> io::Result<()> { match fs::remove_dir_all(folder) { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => fs::create_dir_all(folder) } }

/// Twelve signs of its own, so that it is no real device's; HarmonyOS makes its device number from it.
fn serial(dir: &Path) -> io::Result<String> {
    let path = dir.join("serial");
    if let Ok(s) = fs::read_to_string(&path) { if s.len() == 16 { return Ok(s); } }
    let mut b = [0u8; 12];
    File::open("/dev/urandom")?.read_exact(&mut b)?;
    let s = format!("HRMU{}", b.map(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[b as usize % 32] as char).iter().collect::<String>());
    put(&path, &s)?;
    Ok(s)
}

/// What the security chip in software (chip/) keeps its keys with. Made once: HarmonyOS' data cannot be read with others.
/// shortcut: no certificates, so an app that asks for a proof of the device gets none; upgrade when one that matters does.
fn secrets(root: &Path) -> io::Result<()> {
    let dir = root.join("dev/msh_tee");
    if dir.exists() { return Ok(()); }
    let new = root.join("dev/msh_tee.new");
    for part in ["huks", "user_auth", "pin_auth"] { fs::create_dir_all(new.join(part))?; }
    let mut b = [0u8; 96];
    File::open("/dev/urandom")?.read_exact(&mut b)?;
    for (name, part) in [("huks/root", &b[..32]), ("huks/token", &b[32..]), ("user_auth/token", &b[32..])] {
        let mut f = File::options().write(true).create(true).truncate(true).mode(0o600).open(new.join(name))?;
        f.write_all(part)?;
        f.sync_all()?;
    }
    fs::rename(new, dir)
}

/// An input device is a pipe (Harker answers the questions about it), with a description as the kernel gives one.
fn device(root: &Path, n: u32, name: &str, what: &str) -> io::Result<File> {
    let own = root.join(format!("sys/devices/virtual/input/input{n}"));
    let event = own.join(format!("event{n}"));
    put(&own.join("name"), &format!("{name}\n"))?;
    put(&own.join("uevent"), &format!("PRODUCT=6/1/1/1\nNAME=\"{name}\"\nPHYS=\"harmou/input{n}\"\n{what}"))?;
    put(&event.join("uevent"), &format!("MAJOR=13\nMINOR={}\nDEVNAME=input/event{n}\n", 64 + n))?;
    put(&event.join("dev"), &format!("13:{}\n", 64 + n))?;
    symlink("../../../../../class/input", own.join("subsystem"))?;
    symlink("../../../../../../class/input", event.join("subsystem"))?;
    symlink(format!("../../devices/virtual/input/input{n}"), root.join(format!("sys/class/input/input{n}")))?;
    symlink(format!("../../devices/virtual/input/input{n}/event{n}"), root.join(format!("sys/class/input/event{n}")))?;
    symlink(format!("../../devices/virtual/input/input{n}/event{n}"), root.join(format!("sys/dev/char/13:{}", 64 + n)))?;
    let pipe = root.join(format!("dev/input/event{n}"));
    let path = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes())?;
    extern "C" { fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32; }
    if unsafe { mkfifo(path.as_ptr(), 0o600) } != 0 { return Err(io::Error::last_os_error()); }
    // The mark by which Harker knows it for a device, and its number.
    fs::set_permissions(&pipe, fs::Permissions::from_mode(0o1600 | n))?;
    // Never waits for a reader.
    File::options().read(true).write(true).custom_flags(0o4000).open(pipe)
}

/// HarmonyOS keeps the language that was chosen in it; told another since, it goes by that. The country stays.
fn speak(root: &Path, language: Locale) -> io::Result<()> {
    for place in ["el1/public", "el1"] { for name in ["public", "private"] {
        let path = root.join(format!("data/service/{place}/startup/parameters/{name}_persist_parameters"));
        let Ok(all) = fs::read_to_string(&path) else { continue };
        let now = all.lines().find_map(|l| l.strip_prefix("persist.global.language="));
        if now.is_none_or(|l| Locale::from_tag(l.trim()) == Some(language)) { continue; }
        let new: String = all.lines().map(|l| match l.split_once('=') {
            Some((k @ "persist.global.language", _)) => format!("{k}={}\n", language.harmony()),
            Some((k @ "persist.global.locale", v)) => format!("{k}={}-{}\n", language.harmony().trim_end_matches("-US"), v.rsplit('-').next().filter(|c| c.len() == 2).unwrap_or("CN")),
            _ => format!("{l}\n"),
        }).collect();
        put(&path, &new)?;
    } }
    Ok(())
}

/// The phone's battery, where HarmonyOS looks for a kernel's, and the news of it to all who listen (Harker's netlink sockets).
pub fn battery(root: &Path, b: &Battery) -> io::Result<()> {
    let all = root.join("sys/class/power_supply");
    let status = match b.status { 2 => "Charging", 3 => "Discharging", 4 => "Not charging", 5 => "Full", _ => "Unknown" };
    let current = match b.status { 2 => 1_000_000, 3 => -300_000, _ => 0 };
    let v = [("type", "Battery".into()), ("present", "1".into()), ("status", status.into()), ("health", "Good".into()), ("capacity", b.level.to_string()),
        ("voltage_now", (b.millivolts as i64 * 1000).to_string()), ("current_now", current.to_string()), ("temp", b.temperature.to_string()),
        ("technology", "Li-poly".into()), ("charge_full", "5000000".into()), ("charge_counter", (b.level * 50_000).to_string()), ("brand", "harmou".into())];
    for (name, v) in &v { put(&all.join("battery").join(name), &format!("{v}\n"))?; }
    // HUAWEI's battery service asks for it by this name.
    if fs::symlink_metadata(all.join("Battery")).is_err() { symlink("battery", all.join("Battery"))?; }
    put(&all.join("usb/type"), match b.plugged { 1 => "Mains\n", 4 => "Wireless\n", _ => "USB\n" })?;
    put(&all.join("usb/online"), if b.plugged != 0 { "1\n" } else { "0\n" })?;
    let mut news = String::from("change@/devices/platform/harmou/power_supply/battery\0ACTION=change\0DEVPATH=/devices/platform/harmou/power_supply/battery\0SUBSYSTEM=power_supply\0POWER_SUPPLY_NAME=battery\0");
    for (name, v) in &v { news += &format!("POWER_SUPPLY_{}={v}\0", name.to_ascii_uppercase()); }
    // The path is longer than a socket's name may be, so it is told from its folder.
    let Ok(folder) = File::open(root.join("dev/uevent")) else { return Ok(()) };
    let to = std::os::unix::net::UnixDatagram::unbound()?;
    to.set_nonblocking(true)?;
    for e in fs::read_dir(root.join("dev/uevent"))?.flatten() {
        let name = Path::new("/proc/self/fd").join(folder.as_raw_fd().to_string()).join(e.file_name());
        // Nobody is left behind some, and others never read.
        if to.send_to(news.as_bytes(), name).is_err_and(|e| e.kind() == io::ErrorKind::ConnectionRefused) { let _ = fs::remove_file(e.path()); }
    }
    Ok(())
}

/// Written in `dir` once HarmonyOS has made its user.
pub const LIVED: &str = "lived";

/// A first start that ended before HarmonyOS had made its user leaves half of one, so the next is a first start again.
/// Its logs stay.
pub fn begin(dir: &Path) -> io::Result<()> {
    if dir.join(LIVED).exists() { return Ok(()); }
    for e in fs::read_dir(dir.join("root/data")).into_iter().flatten().flatten() {
        if e.file_name() == "log" { continue; }
        if e.file_type()?.is_dir() { crate::firmware::remove(&e.path())?; } else { fs::remove_file(e.path())?; }
    }
    Ok(())
}

/// `dir`: the folder with HarmonyOS' root in it.
pub fn prepare(dir: &Path, m: &Machine) -> io::Result<Input> {
    let root = &dir.join("root");
    // Harker writes down there what Android refuses.
    for name in ["refused.log", "harmony-now.txt"] { let _ = fs::remove_file(dir.join(name)); }
    // Sockets and parameters of the last start would be taken for living ones.
    for f in ["dev/unix", "dev/__parameters__", "dev/input", "dev/uevent", "sys/dev", "sys/devices/virtual/input", "sys/class/input"] { clear(&root.join(f))?; }
    for f in FOLDERS.split(' ') { fs::create_dir_all(root.join(f))?; }
    secrets(root)?;
    // init waits five seconds for it otherwise.
    File::create(root.join("dev/console"))?;

    // What a boot loader of HUAWEI's tells: the model, whose settings are then used, the country and the serial number. init takes
    // the end of the line for a part of the last value, so that is one nobody reads.
    let serial = serial(dir)?;
    let mut models: Vec<String> = fs::read_dir(root.join("sys_prod/variant/hw_oem")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    models.sort();
    let model = models.first().map_or(String::new(), |v| format!("devmodel={v} certifiedModel={v} "));
    let country = if root.join("cust/hw/cn").is_dir() { "vendorcountry=hw/cn " } else { "" };
    put(&dir.join("cmdline"), &format!("ohos.boot.hardware=harmou ohos.boot.mode=normal ohos.boot.reboot_reason=AP_S_COLDBOOT ohos.boot.root_package=true {model}{country}oemSn={serial} ohos.boot.sn={serial} quiet\n"))?;

    if root.join("sys_prod/etc/param").is_dir() {
        // Room in the log for a whole start, so that "Share logs" shows why one stopped.
        put(&root.join("sys_prod/etc/param/harmou.para"), &format!("hilog.buffersize.global=4194304\nhilog.buffersize.app=4194304\nhilog.buffersize.core=4194304\nhilog.buffersize.init=4194304\nconst.graphics.rgba_1010108_supported=false\npersist.sys.graphic.hdrimage.enabled=0\npersist.sys.graphic.hdrvideo.enabled=0\npersist.time.timezone={}\npersist.global.language={}\npersist.global.locale={}-CN\n", m.zone, m.language.harmony(), m.language.harmony().trim_end_matches("-US")))?;
    }
    // Packages for a country and its apps are not in the firmware's file: told that they are there, HarmonyOS shows an error in place of its version.
    let parts = root.join("sys_prod/etc/xml/compose_package_content.xml");
    if let Ok(x) = fs::read_to_string(&parts) { if !root.join("preload/etc/param/meta.para").exists() { put(&parts, &x.replace(">yes<", ">no<"))?; } }

    // The setup guide without the page for Wi-Fi, which waits for a network there is none of yet, and without the anti-theft lock and the recovery keys: they ask HUAWEI's security chip, which is not here.
    if root.join("sys_prod/etc").is_dir() {
        let without = ["wlan", "activation_lock", "activation_lock_fail", "recover_key", "recovery_key_cloud"].map(|k| format!("{{\"key\":\"{k}\",\"action\":\"delete\"}}")).join(",");
        put(&root.join("sys_prod/etc/oobe/oobe_page.json"), &format!("[{without}]\n"))?;
    }

    for (name, v) in [("address", "00:00:00:00:00:00"), ("mtu", "65536"), ("carrier", "1"), ("operstate", "unknown"), ("type", "772"), ("ifindex", "1"), ("flags", "0x9")] { put(&root.join("sys/class/net/lo").join(name), &format!("{v}\n"))?; }
    speak(root, m.language)?;

    put(&root.join("sys/devices/virtual/input/input0/size"), &format!("{} {}", m.w, m.h))?;
    Ok(Input {
        touch: device(root, 0, "harmou touch screen", "PROP=2\nEV=b\nKEY=400 0 0 0 0 0\nABS=260800000000003\n")?,
        keys: device(root, 1, "harmou keys", "PROP=0\nEV=3\nKEY=40008000 1e000000000000 0\n")?,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Finger { Down, Move, Up }

impl Input {
    /// One finger, of ten, at a point of the screen; `fingers`: how many are down now.
    pub fn touch(&mut self, slot: u32, what: Finger, x: i32, y: i32, fingers: usize) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let mut e = vec![(3, 0x2f, slot as i32)];
        match what {
            Finger::Up => e.push((3, 0x39, -1)),
            w => {
                if w == Finger::Down { e.push((3, 0x39, (NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) & 0xffff) as i32)); }
                e.extend([(3, 0x35, x), (3, 0x36, y)]);
            }
        }
        if what == Finger::Down && fingers == 1 { e.push((1, 0x14a, 1)); }
        if what == Finger::Up && fingers == 0 { e.push((1, 0x14a, 0)); }
        send(&mut self.touch, &e);
    }
    /// 116 is the power button, 143 wakes the screen or keeps it awake, 158 the way back, 114 and 115 change the volume.
    pub fn key(&mut self, code: u16, down: bool) { send(&mut self.keys, &[(1, code, down as i32)]); }
}

/// As the kernel writes its input events: time, kind, code, value, and at last that they belong together.
fn send(to: &mut File, events: &[(u16, u16, i32)]) {
    #[repr(C)]
    struct Time { s: i64, n: i64 }
    extern "C" { fn clock_gettime(clock: i32, t: *mut Time) -> i32; }
    let mut t = Time { s: 0, n: 0 };
    unsafe { clock_gettime(1, &mut t); }
    let mut b = Vec::with_capacity(24 * (events.len() + 1));
    for (kind, code, value) in events.iter().copied().chain([(0, 0, 0)]) {
        b.extend(t.s.to_ne_bytes());
        b.extend((t.n / 1000).to_ne_bytes());
        b.extend(kind.to_ne_bytes());
        b.extend(code.to_ne_bytes());
        b.extend(value.to_ne_bytes());
    }
    // A full pipe means that nobody reads: then nothing is lost.
    let _ = to.write(&b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_twice() {
        let dir = std::env::temp_dir().join(format!("harmou-machine-{}", std::process::id()));
        fs::create_dir_all(dir.join("root/sys_prod/variant/hw_oem/ABC-AL10")).unwrap();
        let m = Machine { w: 1080, h: 2400, zone: "Asia/Jakarta", language: Locale::Indonesian };
        prepare(&dir, &m).unwrap();
        let first = fs::read_to_string(dir.join("cmdline")).unwrap();
        let secret = fs::read(dir.join("root/dev/msh_tee/huks/token")).unwrap();
        let mut input = prepare(&dir, &m).unwrap();
        assert!(secret.len() == 64 && secret == fs::read(dir.join("root/dev/msh_tee/user_auth/token")).unwrap());
        assert_eq!(first, fs::read_to_string(dir.join("cmdline")).unwrap());
        assert!(first.contains(" devmodel=ABC-AL10 ") && first.ends_with(" quiet\n"));
        assert_eq!(fs::read_to_string(dir.join("root/sys/class/input/event0/dev")).unwrap(), "13:64\n");
        assert_eq!(fs::metadata(dir.join("root/dev/input/event1")).unwrap().permissions().mode() & 0o7777, 0o1601);
        let heard = dir.join("root/dev/uevent/1.2");
        let listener = std::os::unix::net::UnixDatagram::bind(&heard).unwrap();
        battery(&dir.join("root"), &Battery { level: 42, status: 2, plugged: 2, temperature: 301, millivolts: 3900 }).unwrap();
        let mut news = [0u8; 2048];
        let n = listener.recv(&mut news).unwrap();
        assert!(news[..n].split(|b| *b == 0).any(|l| l == b"POWER_SUPPLY_CAPACITY=42"));
        assert_eq!(fs::read_to_string(dir.join("root/sys/class/power_supply/Battery/status")).unwrap(), "Charging\n");
        let kept = dir.join("root/data/service/el1/public/startup/parameters/private_persist_parameters");
        put(&kept, "a=b\npersist.global.language=en-Latn-US\npersist.global.locale=en-Latn-SG\n").unwrap();
        speak(&dir.join("root"), Locale::English).unwrap();
        assert!(fs::read_to_string(&kept).unwrap().contains("en-Latn-SG"));
        speak(&dir.join("root"), Locale::Indonesian).unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), "a=b\npersist.global.language=id\npersist.global.locale=id-SG\n");
        input.touch(0, Finger::Down, 5, 6, 1);
        let mut b = [0u8; 24 * 6];
        input.touch.read_exact(&mut b).unwrap();
        let e: Vec<(u16, u16, i32)> = b.chunks(24).map(|c| (u16::from_ne_bytes([c[16], c[17]]), u16::from_ne_bytes([c[18], c[19]]), i32::from_ne_bytes(c[20..24].try_into().unwrap()))).collect();
        assert_eq!(e, [(3, 0x2f, 0), (3, 0x39, e[1].2), (3, 0x35, 5), (3, 0x36, 6), (1, 0x14a, 1), (0, 0, 0)]);
        fs::create_dir_all(dir.join("root/data/app/el1")).unwrap();
        fs::create_dir_all(dir.join("root/data/log/hilog")).unwrap();
        fs::set_permissions(dir.join("root/data/app"), fs::Permissions::from_mode(0o500)).unwrap();
        begin(&dir).unwrap();
        assert!(!dir.join("root/data/app").exists() && dir.join("root/data/log/hilog").exists());
        fs::create_dir_all(dir.join("root/data/app/el1")).unwrap();
        fs::write(dir.join(LIVED), "").unwrap();
        begin(&dir).unwrap();
        assert!(dir.join("root/data/app/el1").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
