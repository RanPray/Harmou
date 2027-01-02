//! HUAWEI's update package for the Pura 70 Pro+: what it says about itself, and the way from the ZIP to HarmonyOS' files.
//! A Rust port of the parts of Droidmony's `Firmware.kt` (AGPL-3.0) that an installation needs.
use crate::image::{self, bad};
use flate2::{Decompress, FlushDecompress, Status};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

pub const URL: &str = "https://update.dbankcdn.com/download/data/pub_13/HWHOTA_hota_900_9/58/v3/i9vidU6KR1WWqSBqAhrgtw/full/update_full_base.zip";
pub const SIZE: u64 = 7_117_321_302;
pub const VERSION: &str = "7.0.0.130 SP6";
const MODELS: [&str; 3] = ["HBN-AL00", "HBN-AL10", "HBN-AL80"];
/// What is free must hold the files, and beside them the largest image while it is unpacked.
pub const ROOM: u64 = 13_000_000_000;

/// The images that make a HarmonyOS. Without the first four it is not a full package.
const IMAGES: [&str; 5] = ["system", "vendor", "sys_prod", "chip_prod", "cust"];
/// How the files are laid out; raised when those of an older Harmou no longer do, which then are made anew from the
/// package. 1 was r5's and had nothing beside the images' folders.
const LAYOUT: u32 = 2;

/// Files for HUAWEI's own chips that no other phone can use; `!` keeps what lies below such a folder after all.
const SKIP: [&str; 11] = [
    "/sys_prod/variant/region_comm/china/ai_model/llm",
    "/sys_prod/variant/region_comm/china/ai_model/aigc",
    "/chip_prod/etc/camera/cnnmodel",
    "!/chip_prod/etc/camera/cnnmodel/xtcode",
    "/vendor/etc/camera/cnnmodel",
    "/chip_prod/etc/smartisp",
    "/vendor/etc/smartisp",
    "/vendor/etc/models",
    "/chip_prod/etc/graphic/super_cache",
    "/chip_prod/anco_spec",
    "/vendor/anco_spec",
];

/// A package: the models it is for, its version, and where update.bin lies in it.
#[derive(Debug, PartialEq)]
pub struct Pack { pub models: Vec<String>, pub version: String, at: u64, packed: u64, size: u64 }

impl Pack {
    /// The one firmware that Harmou is made for.
    pub fn fits(&self) -> bool { self.models.iter().any(|m| MODELS.contains(&m.as_str())) && VERSION.starts_with(&format!("{} ", self.version)) }
}

fn read(f: &File, at: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut b = vec![0; len];
    f.read_exact_at(&mut b, at).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { bad("the package is cut off") } else { e })?;
    Ok(b)
}

fn num(b: &[u8], at: usize, len: usize) -> io::Result<u64> {
    Ok(b.get(at..at + len).ok_or_else(|| bad("a damaged zip"))?.iter().rev().fold(0, |v, x| v << 8 | *x as u64))
}

/// 20700130 is 7.0.0.130.
fn version(code: &str) -> String {
    let d = code.trim();
    if d.len() != 8 || !d.bytes().all(|b| b.is_ascii_digit()) { return d.into(); }
    format!("{}.{}.{}.{}", d[1..3].trim_start_matches('0'), &d[3..4], &d[4..5], d[5..].trim_start_matches('0'))
}

struct ZipEntry {
    name: Vec<u8>,
    method: u64,
    flags: u64,
    crc: u32,
    body: u64,
    packed: u64,
    plain: u64,
}

/// Reads the selected entries from a ZIP without expanding unrelated files.
fn zip_entries(f: &File, wanted: impl Fn(&[u8]) -> bool) -> io::Result<Vec<ZipEntry>> {
    let size = f.metadata()?.len();
    let tail = read(f, size.saturating_sub(70_000), size.min(70_000) as usize)?;
    let end = (0..tail.len().saturating_sub(21)).rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06") && i + 22 + u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize == tail.len())
        .ok_or_else(|| bad("not an update package (no zip)"))?;
    let (mut count, mut len, mut at) = (num(&tail, end + 10, 2)?, num(&tail, end + 12, 4)?, num(&tail, end + 16, 4)?);
    if count == 0xffff || len == 0xffff_ffff || at == 0xffff_ffff {
        // A package of more than 4 GB says it in the longer form.
        let before = end.checked_sub(20).filter(|&i| tail[i..].starts_with(b"PK\x06\x07")).ok_or_else(|| bad("not an update package"))?;
        let z = read(f, num(&tail, before + 8, 8)?, 56)?;
        if !z.starts_with(b"PK\x06\x06") { return Err(bad("not an update package")); }
        (count, len, at) = (num(&z, 32, 8)?, num(&z, 40, 8)?, num(&z, 48, 8)?);
    }
    if len > 1 << 20 || count > 1000 || at > size.saturating_sub(len) { return Err(bad("not an update package")); }
    let d = read(f, at, len as usize)?;
    let mut p = 0;
    let mut entries = Vec::new();
    for _ in 0..count {
        if !d.get(p..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) { return Err(bad("a damaged zip")); }
        let method = num(&d, p + 10, 2)?;
        let flags = num(&d, p + 8, 2)?;
        let crc = num(&d, p + 16, 4)? as u32;
        let (mut packed, mut plain, mut place) = (num(&d, p + 20, 4)?, num(&d, p + 24, 4)?, num(&d, p + 42, 4)?);
        let (name_len, extra, comment) = (num(&d, p + 28, 2)? as usize, num(&d, p + 30, 2)? as usize, num(&d, p + 32, 2)? as usize);
        let mut x = p + 46 + name_len;
        let name = d.get(p + 46..x).ok_or_else(|| bad("a damaged zip"))?;
        // Packed again by hand, all of it may lie in a folder.
        let name = name.rsplit(|c| *c == b'/').next().unwrap();
        let stop = x + extra;
        while x + 4 <= stop {
            let (id, n, mut q) = (num(&d, x, 2)?, num(&d, x + 2, 2)? as usize, x + 4);
            if id == 1 { for v in [&mut plain, &mut packed, &mut place] { if *v == 0xffff_ffff { *v = num(&d, q, 8)?; q += 8; } } }
            x += 4 + n;
        }
        p = stop + comment;
        if !wanted(name) { continue; }
        let h = read(f, place, 30)?;
        if !h.starts_with(b"PK\x03\x04") { return Err(bad("a damaged zip")); }
        let body = place + 30 + num(&h, 26, 2)? + num(&h, 28, 2)?;
        if body.checked_add(packed).is_none_or(|e| e > size) { return Err(bad("the package is cut off")); }
        entries.push(ZipEntry { name: name.to_vec(), method, flags, crc, body, packed, plain });
    }
    Ok(entries)
}

pub fn look(f: &File) -> io::Result<Pack> {
    let mut info = String::new();
    let mut big = None;
    for ZipEntry { name, method: how, body, packed, plain, .. } in zip_entries(f, |name| matches!(name, b"update.bin" | b"package_info" | b"packageinfo.mbn"))? {
        if name == b"update.bin" {
            if how != 8 { return Err(bad(format!("update.bin is packed in a way not known here ({how})"))); }
            big = Some((body, packed, plain));
        } else if info.is_empty() && packed < 65536 {
            let raw = read(f, body, packed as usize)?;
            let mut text = Vec::with_capacity(65536);
            if how == 0 { text = raw; } else { Decompress::new(false).decompress_vec(&raw, &mut text, FlushDecompress::Finish).map_err(|_| bad("the package is damaged"))?; }
            info = String::from_utf8_lossy(&text).into_owned();
        }
    }
    let (at, packed, size) = big.ok_or_else(|| bad("no update.bin: not a full update package"))?;
    let value = |key: &str| info.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key)).map_or("", |(_, v)| v.trim());
    Ok(Pack { models: value("deviceModel").split(';').map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()).collect(), version: version(value("versionCode")), at, packed, size })
}

/// Extracts a single named component without trusting ZIP paths or uncompressed sizes.
pub fn zip_component(file: &File, name: &str, limit: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut matches = zip_entries(file, |entry| entry == name.as_bytes())?;
    if matches.len() != 1 { return Err(bad(format!("expected one {name}"))); }
    let entry = matches.pop().unwrap();
    if entry.plain > limit || entry.packed > limit || entry.flags & 1 != 0 {
        return Err(bad("unsupported ZIP component"));
    }
    let bytes = read(file, entry.body, entry.packed as usize)?;
    let result = match entry.method {
        0 => bytes,
        8 => {
            let mut decoded = Vec::new();
            flate2::read::DeflateDecoder::new(bytes.as_slice()).take(limit + 1).read_to_end(&mut decoded)?;
            decoded
        }
        _ => return Err(bad("unsupported ZIP compression")),
    };
    let mut crc = flate2::Crc::new();
    crc.update(&result);
    if result.len() as u64 != entry.plain || crc.sum() != entry.crc { return Err(bad("ZIP component is damaged")); }
    Ok(result)
}

struct Part { name: String, at: u64, size: u64, sum: [u8; 32] }

/// The list at the head of update.bin. The files follow it without a gap, at the very end of update.bin.
fn parts(head: &[u8], whole: u64) -> io::Result<Vec<Part>> {
    let unknown = || bad("update.bin has a form not known here");
    let mut p = 0;
    while p + 4 <= head.len() {
        let (kind, len) = (num(head, p, 2)?, num(head, p + 2, 2)? as usize);
        p += 4;
        if kind != 5 { p += len; continue; }
        let list = head.get(p..p + len).filter(|_| len % 87 == 0).ok_or_else(unknown)?;
        let mut out: Vec<Part> = list.chunks_exact(87).map(|e| Part {
            name: String::from_utf8_lossy(e[..32].split(|b| *b == 0).next().unwrap()).trim_start_matches('/').into(),
            at: 0,
            size: u64::from_le_bytes(e[47..55].try_into().unwrap()),
            sum: e[55..].try_into().unwrap(),
        }).collect();
        let all = out.iter().try_fold(0u64, |s, f| s.checked_add(f.size)).ok_or_else(unknown)?;
        let mut at = whole.checked_sub(all).filter(|&at| at >= (p + len) as u64 && at <= head.len() as u64 + 65536).ok_or_else(unknown)?;
        for f in &mut out { f.at = at; at += f.size; }
        return Ok(out);
    }
    Err(unknown())
}

/// Goes through the package once, from front to back. Each image is checked against its sum in the package, handed to
/// `take` with its file, and then removed. `tell` hears how much of the package is read, and stops the work with false.
fn images(f: &File, pack: &Pack, dir: &Path, tell: &mut dyn FnMut(u64) -> bool, take: &mut dyn FnMut(&str, &File) -> io::Result<()>) -> io::Result<()> {
    let mut inflate = Decompress::new(false);
    let (mut input, mut out) = (vec![0; 1 << 18], Vec::with_capacity(1 << 20));
    // `have` of the input are filled, `used` of them unpacked; `read` of the package, `pos` of update.bin.
    let (mut have, mut used, mut read, mut pos) = (0, 0, 0u64, 0u64);
    let (mut head, mut plan): (Vec<u8>, Option<std::collections::VecDeque<Part>>) = (vec![], None);
    let mut open: Option<(File, Sha256)> = None;
    while plan.as_ref().is_none_or(|p| !p.is_empty()) {
        if used == have {
            have = (input.len() as u64).min(pack.packed - read) as usize;
            if have == 0 { return Err(bad("the package is cut off")); }
            f.read_exact_at(&mut input[..have], pack.at + read)?;
            (used, read) = (0, read + have as u64);
            if !tell(read) { return Err(io::ErrorKind::Interrupted.into()); }
        }
        let before = inflate.total_in();
        out.clear();
        let status = inflate.decompress_vec(&input[used..have], &mut out, FlushDecompress::None).map_err(|_| bad("the package is damaged"))?;
        used += (inflate.total_in() - before) as usize;
        let mut start = pos;
        pos += out.len() as u64;
        let mut bytes = &out[..];
        if plan.is_none() {
            head.extend_from_slice(bytes);
            if head.len() < 65536 && status != Status::StreamEnd { continue; }
            let all = parts(&head, pack.size)?;
            if let Some(n) = IMAGES[..4].iter().find(|n| !all.iter().any(|p| p.name == **n)) { return Err(bad(format!("not a full package of HarmonyOS: no {n}"))); }
            plan = Some(all.into_iter().filter(|p| IMAGES.contains(&p.name.as_str())).collect());
            (start, bytes) = (0, &head[..]);
        }
        let plan = plan.as_mut().unwrap();
        while let Some(p) = plan.front() {
            let end = start + bytes.len() as u64;
            if p.at >= end && p.size > 0 { break; }
            let path = dir.join(format!("{}.image", p.name));
            if open.is_none() {
                let file = File::options().read(true).write(true).create(true).truncate(true).open(&path)?;
                file.set_len(p.size)?;
                open = Some((file, Sha256::new()));
            }
            let (file, sum) = open.as_mut().unwrap();
            let (a, e) = (p.at.max(start), (p.at + p.size).min(end));
            let piece = &bytes[(a - start) as usize..(e.max(a) - start) as usize];
            sum.update(piece);
            // Places full of zeros take no room on the phone.
            let mut at = a - p.at;
            for b in piece.chunks(65536) { if b.iter().any(|x| *x != 0) { file.write_all_at(b, at)?; } at += b.len() as u64; }
            if p.at + p.size > end { break; }
            let (file, sum) = open.take().unwrap();
            if sum.finalize()[..] != p.sum { return Err(bad(format!("{}: damaged (its sum is wrong)", p.name))); }
            take(&p.name, &file)?;
            fs::remove_file(&path)?;
            plan.pop_front();
        }
        if status == Status::StreamEnd && !plan.is_empty() { return Err(bad("the package is cut off")); }
    }
    Ok(())
}

/// Makes `dir/root` with HarmonyOS' files out of the package. What an interrupted run left is removed first, and
/// `dir/installed` is written last, so a folder without it is never taken for a whole system.
pub fn install(f: &File, pack: &Pack, dir: &Path, tell: &mut dyn FnMut(f32) -> bool) -> io::Result<()> {
    remove(dir)?;
    fs::create_dir_all(dir.join("root"))?;
    let root = dir.join("root");
    let shown = std::cell::Cell::new(0.0);
    let tell = std::cell::RefCell::new(tell);
    images(f, pack, dir, &mut |read| { shown.set(read as f32 / pack.packed as f32); tell.borrow_mut()(shown.get() * 0.99) }, &mut |name, image| {
        let (only, place) = if name == "system" { (Some("system"), String::new()) } else { (None, format!("/{name}")) };
        image::unpack(image, only, &place, &root, &SKIP, &mut |_| tell.borrow_mut()(shown.get() * 0.99)).map_err(|e| if e.kind() == io::ErrorKind::InvalidData { bad(format!("{name}: {e}")) } else { e })?;
        Ok(())
    })?;
    let mark = dir.join("installed.new");
    let file = File::create(&mark)?;
    file.write_all_at(format!("{} {LAYOUT}\n", pack.version).as_bytes(), 0)?;
    file.sync_all()?;
    fs::rename(mark, dir.join("installed"))
}

pub fn installed(dir: &Path) -> bool {
    fs::read_to_string(dir.join("installed")).is_ok_and(|s| s.trim_end().ends_with(&format!(" {LAYOUT}"))) && dir.join("root/system").is_dir()
}

pub fn remove(dir: &Path) -> io::Result<()> {
    // HarmonyOS closes some folders even to their owner.
    fn open(dir: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        for e in fs::read_dir(dir)? { let e = e?; if e.file_type()?.is_dir() { open(&e.path())?; } }
        Ok(())
    }
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => { open(dir)?; fs::remove_dir_all(dir) }
        r => r,
    }
}

/// The text that tells a person what went wrong.
pub fn reason(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::StorageFull => "e_room",
        io::ErrorKind::InvalidData if e.to_string().contains("package") => "e_zip",
        io::ErrorKind::InvalidData => "e_damaged",
        _ => "e_io",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn extracts_only_the_named_gpu_library() {
        let path = std::env::temp_dir().join(format!("harmou-driver-{}.zip", std::process::id()));
        let zip = crate::logs::zip(&[("nested/vulkan.tu.so", b"driver".to_vec()), ("other.so", b"skip".to_vec())]);
        std::fs::write(&path, zip).unwrap();
        let f = File::open(&path).unwrap();
        assert_eq!(super::zip_component(&f, "vulkan.tu.so", 32).unwrap(), b"driver");
        assert!(super::zip_component(&f, "vulkan.tu.so", 2).is_err());
        assert!(super::zip_component(&f, "missing.so", 32).is_err());
        std::fs::remove_file(path).unwrap();
    }

    use super::*;
    use flate2::{write::DeflateEncoder, Compression};
    use std::io::Write;
    use std::process::Command;

    fn le(v: u64, n: usize) -> Vec<u8> { v.to_le_bytes()[..n].to_vec() }

    /// A package of the same form as HUAWEI's, in the long or the short form of ZIP.
    fn package(images: &[(&str, Vec<u8>)], model: &str, long: bool) -> Vec<u8> {
        let mut bin = [le(1, 2), le(8, 2), vec![7; 8], le(5, 2), le(87 * images.len() as u64, 2)].concat();
        for (name, data) in images {
            let mut e = [b"/", name.as_bytes()].concat();
            e.resize(47, 0);
            e.extend(le(data.len() as u64, 8));
            e.extend(Sha256::digest(data));
            bin.extend(e);
        }
        bin.extend([9; 40]);
        for (_, data) in images { bin.extend(data); }
        let (mut zip, mut table) = (vec![], vec![]);
        let info = format!("deviceModel={model}\nversionCode=20700130\n");
        for (name, data) in if long { [("full/package_info", info.as_bytes()), ("full/update.bin", &bin)] } else { [("package_info", info.as_bytes()), ("update.bin", &bin)] } {
            let mut z = DeflateEncoder::new(vec![], Compression::fast());
            z.write_all(data).unwrap();
            let packed = z.finish().unwrap();
            let at = zip.len() as u64;
            let sizes = |full: u64| le(if long { 0xffff_ffff } else { full }, 4);
            zip.extend([b"PK\x03\x04".to_vec(), vec![0; 22], le(name.len() as u64, 2), le(0, 2), name.into(), packed.clone()].concat());
            let extra = if long { [le(1, 2), le(24, 2), le(data.len() as u64, 8), le(packed.len() as u64, 8), le(at, 8)].concat() } else { vec![] };
            table.extend([b"PK\x01\x02".to_vec(), vec![0; 6], le(8, 2), vec![0; 8], sizes(packed.len() as u64), sizes(data.len() as u64), le(name.len() as u64, 2), le(extra.len() as u64, 2), vec![0; 10], sizes(at), name.into(), extra].concat());
        }
        let at = zip.len() as u64;
        zip.extend(&table);
        if long {
            let end = zip.len() as u64;
            zip.extend([b"PK\x06\x06".to_vec(), vec![0; 28], le(2, 8), le(table.len() as u64, 8), le(at, 8)].concat());
            zip.extend([b"PK\x06\x07".to_vec(), vec![0; 4], le(end, 8), vec![0; 4]].concat());
        }
        let (count, len, at) = if long { (0xffff, 0xffff_ffff, 0xffff_ffff) } else { (2, table.len() as u64, at) };
        zip.extend([b"PK\x05\x06".to_vec(), vec![0; 6], le(count, 2), le(len, 4), le(at, 4), le(0, 2)].concat());
        zip
    }

    #[test]
    fn a_package_becomes_a_system() {
        let t = std::env::temp_dir().join(format!("harmou-firmware-{}", std::process::id()));
        fs::create_dir_all(&t).unwrap();
        let image = |name: &str, folder: &str| {
            let (from, to) = (t.join(name), t.join(format!("{name}.img")));
            fs::create_dir_all(from.join(folder)).unwrap();
            fs::write(from.join(folder).join("file"), name.repeat(50_000)).unwrap();
            fs::create_dir_all(from.join("etc/models")).unwrap();
            fs::write(from.join("etc/models/npu"), "x").unwrap();
            let made = Command::new("mkfs.erofs").args(["-zlz4", to.to_str().unwrap(), from.to_str().unwrap()]).output();
            made.ok().filter(|o| o.status.success()).and_then(|_| fs::read(to).ok())
        };
        let Some(system) = image("system", "system/bin") else { assert!(std::env::var_os("CI").is_none(), "mkfs.erofs is missing"); return };
        let mut list = vec![("boot", vec![1; 5000]), ("system", system)];
        for n in ["vendor", "sys_prod", "chip_prod"] { list.push((n, image(n, "etc").unwrap())); }
        list.push(("unused", vec![3; 200_000]));
        let zip = t.join("update.zip");
        let dir = t.join("harmony");
        for long in [false, true] {
            fs::write(&zip, package(&list, "HBN-AL00;HBN-AL10", long)).unwrap();
            let f = File::open(&zip).unwrap();
            let pack = look(&f).unwrap();
            assert!(pack.fits(), "{pack:?}");
            let mut last = 0.0;
            install(&f, &pack, &dir, &mut |p| { assert!(p >= last); last = p; true }).unwrap();
            assert!(installed(&dir) && last > 0.9);
            assert_eq!(fs::read(dir.join("root/system/bin/file")).unwrap(), "system".repeat(50_000).as_bytes());
            assert_eq!(fs::read(dir.join("root/vendor/etc/file")).unwrap(), "vendor".repeat(50_000).as_bytes());
            assert!(!dir.join("root/vendor/etc/models").exists() && !dir.join("system.image").exists());
            // Stopped halfway, nothing passes for a system.
            let e = install(&f, &pack, &dir, &mut |p| p < 0.3).unwrap_err();
            assert!(e.kind() == io::ErrorKind::Interrupted && !installed(&dir));
        }
        let mut other = list.clone();
        other[2].1[3000] ^= 1;
        let mut b = package(&list, "HBN-AL00", false);
        // The sum in the list no longer fits the data behind it.
        let wrong = package(&other, "HBN-AL00", false);
        fs::write(&zip, &wrong).unwrap();
        assert!(look(&File::open(&zip).unwrap()).is_ok());
        let cut = b.len() / 2;
        b.truncate(cut);
        fs::write(&zip, &b).unwrap();
        assert_eq!(reason(&look(&File::open(&zip).unwrap()).unwrap_err()), "e_zip");
        fs::write(&zip, package(&list[..3], "HBN-AL00", false)).unwrap();
        let f = File::open(&zip).unwrap();
        assert_eq!(reason(&install(&f, &look(&f).unwrap(), &dir, &mut |_| true).unwrap_err()), "e_zip");
        fs::write(&zip, package(&list, "LMU-AL10", false)).unwrap();
        assert!(!look(&File::open(&zip).unwrap()).unwrap().fits());
        fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn a_wrong_sum_is_found() {
        let data = vec![5u8; 100_000];
        let mut bin = vec![];
        for n in &IMAGES[..4] { bin.push((*n, data.clone())); }
        let t = std::env::temp_dir().join(format!("harmou-sum-{}", std::process::id()));
        fs::create_dir_all(&t).unwrap();
        let (zip, pack_of) = (t.join("z"), |b: Vec<u8>| { fs::write(t.join("z"), b).unwrap(); let f = File::open(t.join("z")).unwrap(); let p = look(&f).unwrap(); (f, p) });
        let (f, p) = pack_of(package(&bin, "HBN-AL00", false));
        let mut taken = vec![];
        images(&f, &p, &t, &mut |_| true, &mut |n, i| { taken.push((n.to_owned(), i.metadata()?.len())); Ok(()) }).unwrap();
        assert_eq!(taken.len(), 4);
        assert!(taken.iter().all(|x| x.1 == 100_000));
        // The same list over other data.
        let mut head = parts_head(&bin);
        head.extend((0..400_000).map(|i| if i == 250_000 { 6 } else { 5u8 }));
        let whole = head.len() as u64;
        let mut z = DeflateEncoder::new(vec![], Compression::fast());
        z.write_all(&head).unwrap();
        let raw = z.finish().unwrap();
        fs::write(&zip, &raw).unwrap();
        let p = Pack { models: vec![], version: String::new(), at: 0, packed: raw.len() as u64, size: whole };
        let e = images(&File::open(&zip).unwrap(), &p, &t, &mut |_| true, &mut |_, _| Ok(())).unwrap_err();
        assert!(e.to_string().starts_with("sys_prod: damaged"), "{e}");
        assert_eq!(reason(&e), "e_damaged");
        fs::remove_dir_all(&t).unwrap();
    }

    fn parts_head(images: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut b = [le(5, 2), le(87 * images.len() as u64, 2)].concat();
        for (name, data) in images {
            let mut e = name.as_bytes().to_vec();
            e.resize(47, 0);
            e.extend(le(data.len() as u64, 8));
            e.extend(Sha256::digest(data));
            b.extend(e);
        }
        b
    }

    #[test]
    fn versions() {
        assert_eq!(version("20700130"), "7.0.0.130");
        assert_eq!(version("21200045"), "12.0.0.45");
        assert_eq!(version("odd"), "odd");
    }
}
