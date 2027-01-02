//! Android's part of the screen, for tests where there is no Android: without_android ROOT OUT WIDTH HEIGHT DPI
//! gives HarmonyOS memory for its pictures, puts the layers together on the CPU and writes what is seen to OUT (PPM)
//! every few seconds when it has changed. One line to the standard output tells what came.
use link::{format, what, Head, Layer, Message, SOCKET};
use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[repr(C)]
struct PollFd { fd: RawFd, events: i16, revents: i16 }

extern "C" {
    fn poll(fds: *mut PollFd, count: std::ffi::c_ulong, timeout: i32) -> i32;
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn bind(s: i32, to: *const u8, len: u32) -> i32;
    fn listen(s: i32, n: i32) -> i32;
    fn accept(s: i32, a: *mut u8, b: *mut u32) -> i32;
    fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
}

struct Memory { file: std::fs::File, head: Head }
type All = Arc<Mutex<HashMap<u64, Memory>>>;

fn half(h: u16) -> f32 {
    let (e, m) = ((h >> 10 & 31) as i32, (h & 1023) as f32);
    let v = if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
    if h >> 15 == 1 { -v } else { v }
}
fn point(f: u32, b: &[u8]) -> [f32; 4] {
    let byte = |i: usize| b[i] as f32 / 255.0;
    match f {
        format::RGBA | format::RGBX => [byte(0), byte(1), byte(2), if f == format::RGBA { byte(3) } else { 1.0 }],
        format::RGBA_1010102 => { let v = u32::from_le_bytes(b[..4].try_into().unwrap()); [0, 10, 20].map(|s| (v >> s & 1023) as f32 / 1023.0).into_iter().chain([(v >> 30) as f32 / 3.0]).collect::<Vec<_>>().try_into().unwrap() }
        format::RGBA_F16 => [0, 2, 4, 6].map(|i| half(u16::from_le_bytes([b[i], b[i + 1]])).clamp(0.0, 1.0)),
        format::RGB_565 => { let v = u16::from_le_bytes([b[0], b[1]]); [(v >> 11) as f32 / 31.0, (v >> 5 & 63) as f32 / 63.0, (v & 31) as f32 / 31.0, 1.0] }
        _ => [byte(0), byte(1), byte(2), 1.0],
    }
}

fn draw(all: &All, layers: &[Layer], w: i32, h: i32) -> Vec<u8> {
    let mut seen = vec![0f32; (w * h * 3) as usize];
    for l in layers {
        let all = all.lock().unwrap();
        let (bytes, head) = match all.get(&l.memory) {
            Some(m) => { let mut b = vec![0; m.head.size as usize]; let _ = m.file.read_exact_at(&mut b, 0); (b, m.head) }
            None if l.flags & 1 != 0 => (l.color.to_le_bytes().to_vec(), Head { w: 1, h: 1, stride: 4, format: format::RGBA, ..Default::default() }),
            None => { println!("unknown memory {}", l.memory); continue }
        };
        drop(all);
        println!("  layer {:?} {:?}: {} of {} bytes are not 0", head.format, l.to, bytes.iter().filter(|b| **b != 0).count(), bytes.len());
        let step = format::step(head.format) as usize;
        let turn = l.flags >> 2 & 3;
        for y in l.to.y.max(0)..(l.to.y + l.to.h).min(h) {
            for x in l.to.x.max(0)..(l.to.x + l.to.w).min(w) {
                let (u, v) = ((x - l.to.x) as f32 / l.to.w as f32, (y - l.to.y) as f32 / l.to.h as f32);
                let (u, v) = match turn { 1 => (v, 1.0 - u), 2 => (1.0 - u, 1.0 - v), 3 => (1.0 - v, u), _ => (u, v) };
                let (sx, sy) = (l.from.x + (u * l.from.w as f32) as i32, l.from.y + (v * l.from.h as f32) as i32);
                let at = (sy.clamp(0, head.h - 1) as usize) * head.stride as usize + sx.clamp(0, head.w - 1) as usize * step;
                let Some(b) = bytes.get(at..at + step) else { continue };
                let c = point(head.format, b);
                let a = if l.flags & 2 != 0 { 1.0 } else { c[3] } * l.alpha;
                let to = &mut seen[((y * w + x) * 3) as usize..][..3];
                // Colors come multiplied by how opaque they are.
                for k in 0..3 { to[k] = c[k] * l.alpha + to[k] * (1.0 - a); }
            }
        }
    }
    seen.iter().map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8).collect()
}

fn wait_for_pixels(fds: &[OwnedFd]) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    for fd in fds {
        let mut entry = PollFd { fd: fd.as_raw_fd(), events: 1, revents: 0 };
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let status = unsafe { poll(&mut entry, 1, left.as_millis() as i32) };
            if status > 0 && entry.revents & 1 != 0 { break; }
            if status >= 0 || left.is_zero() || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return false;
            }
        }
    }
    true
}

fn serve(c: OwnedFd, all: All, out: String, size: Head) {
    let c = Arc::new(c);
    let mut last = Instant::now() - Duration::from_secs(9);
    let mut before = vec![];
    let mut count = 0u64;
    while let Some((m, fds)) = Message::receive(&*c) {
        match m.head.what {
            what::ALLOCATE => {
                let (shown, len) = (m.head.w > 0, m.head.size.next_multiple_of(4096) + 8192);
                let file = unsafe { std::fs::File::from_raw_fd(memfd_create(c"picture".as_ptr(), 1)) };
                let mut answer = Message::new(what::HELLO);
                answer.head.n = file.set_len(len).is_ok() as u32;
                let fd: RawFd = file.as_raw_fd();
                if !answer.send(&*c, &[fd]) { break; }
                if shown { all.lock().unwrap().insert(file.metadata().unwrap().ino(), Memory { file, head: m.head }); }
            }
            what::FREE => { all.lock().unwrap().remove(&m.head.number); }
            what::DISPLAY => {
                println!("the display is here");
                Message { head: Head { what: what::HELLO, ..size }, ..Default::default() }.send(&*c, &[]);
                let c = c.clone();
                let start = Instant::now();
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_millis(33));
                    let mut b = Message::new(what::BEAT);
                    b.head.number = std::fs::read_to_string("/proc/uptime").ok().and_then(|u| u.split(' ').next()?.parse::<f64>().ok()).map_or(start.elapsed().as_nanos() as u64, |s| (s * 1e9) as u64);
                    if !b.send(&*c, &[]) { break; }
                });
            }
            what::SHOW => {
                count += 1;
                let layers = &m.layers[..m.head.n as usize];
                let sample = last.elapsed() > Duration::from_secs(2);
                let ready = wait_for_pixels(&fds);
                if !ready { println!("picture {count}: acquire fence was not ready"); }
                if sample && ready {
                    let now = draw(&all, layers, size.w, size.h);
                    if now != before {
                        let ppm = [format!("P6\n{} {}\n255\n", size.w, size.h).as_bytes(), &now].concat();
                        let _ = std::fs::write(format!("{out}.new"), ppm).and_then(|_| std::fs::rename(format!("{out}.new"), format!("{out}-{count:05}.ppm")));
                        println!("picture {count}: {} layers, {:?}", layers.len(), layers.iter().map(|l| (l.to, l.format, l.flags)).collect::<Vec<_>>());
                        before = now;
                    } else { println!("picture {count}: as before"); }
                    last = Instant::now();
                }
                drop(fds);
                let mut a = Message::new(what::SHOWN);
                a.head.number = m.head.number;
                a.send(&*c, &[]);
            }
            what::POWER | what::LIGHT => println!("power or light: {:?}", (m.head.what, m.head.n)),
            _ => {}
        }
    }
    println!("somebody left after {count} pictures");
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize| a[i].parse::<i32>().unwrap();
    let size = Head { w: n(3), h: n(4), hz: 60, dpi: n(5), n: 1, ..Default::default() };
    let path = format!("{}{SOCKET}", a[1]);
    std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let s = unsafe { socket(1, 5 | 0o2000000, 0) };
    let mut name = [0u8; 110];
    name[0] = 1;
    assert!(path.len() < 107, "the path is too long for a socket");
    name[2..2 + path.len()].copy_from_slice(path.as_bytes());
    assert!(unsafe { bind(s, name.as_ptr(), 3 + path.len() as u32) == 0 && listen(s, 64) == 0 }, "{}", std::io::Error::last_os_error());
    let all: All = Default::default();
    loop {
        let c = unsafe { accept(s, std::ptr::null_mut(), std::ptr::null_mut()) };
        if c < 0 { panic!("{}", std::io::Error::last_os_error()); }
        let (c, all, out) = (unsafe { OwnedFd::from_raw_fd(c) }, all.clone(), a[2].clone());
        std::thread::spawn(move || serve(c, all, out, size));
    }
}
