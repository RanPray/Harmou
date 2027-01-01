//! Takes the files out of a file system image as HarmonyOS' firmware has them: EROFS (lz4, blocks of 4 KB) and ext4
//! (extents), without mounting it. A Rust port of Droidmony's `native/image.cc` (AGPL-3.0). Every number comes out of a
//! file the user brought, so each is checked before it is used, and no name or link can lead out of the target folder.
use std::collections::HashMap;
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{symlink, FileExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const BLOCK: u64 = 4096;
const DIR: u32 = 0o040000;
const REGULAR: u32 = 0o100000;
const LINK: u32 = 0o120000;

pub(crate) fn bad(why: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why.into()) }

fn u16_at(b: &[u8], at: usize) -> u16 { u16::from_le_bytes(b[at..at + 2].try_into().unwrap()) }
fn u32_at(b: &[u8], at: usize) -> u32 { u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) }
fn u64_at(b: &[u8], at: usize) -> u64 { u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) }

enum Kind {
    Erofs { meta: u64 },
    Ext4 { block: u64, per_group: u32, inode: u64, descriptor: u64, first: u64, wide: bool },
}

struct Node { mode: u32, links: u32, size: u64, data: Data }

enum Data {
    /// Whole blocks from one place on; the rest, if there is one, lies at `tail`.
    Plain { at: u64, tail: Option<u64> },
    /// lz4 pieces; the index starts at `index`, in the old form with 8 bytes for each or in the compact one.
    Packed { index: u64, full: bool },
    /// Inside the inode itself.
    Inline(Vec<u8>),
    Extents(Vec<u8>),
}

struct Image<'a> { file: &'a File, size: u64, kind: Kind, root: u64 }

impl<'a> Image<'a> {
    fn open(file: &'a File) -> io::Result<Self> {
        let size = file.metadata()?.len();
        let mut image = Image { file, size, kind: Kind::Erofs { meta: 0 }, root: 0 };
        let head = image.read(1024, 512)?;
        if u32_at(&head, 0) == 0xe0f5_e1e2 {
            let newer = u32_at(&head, 80);
            if head[12] != 12 || newer & !1 != 0 { return Err(bad(format!("a newer kind of EROFS ({newer:x})"))); }
            image.kind = Kind::Erofs { meta: (u32_at(&head, 40) as u64) << 12 };
            image.root = u16_at(&head, 14) as u64;
        } else if u16_at(&head, 56) == 0xef53 {
            let (log, features, inode) = (u32_at(&head, 24), u32_at(&head, 96), u16_at(&head, 88) as u64);
            let wide = features & 0x80 != 0;
            let descriptor = if wide { u16_at(&head, 254) as u64 } else { 32 };
            let per_group = u32_at(&head, 40);
            if log > 6 || per_group == 0 || inode < 128 || descriptor < if wide { 44 } else { 32 } || features & !(0x2 | 0x40 | 0x80 | 0x200 | 0x2000 | 0x8000) != 0 {
                return Err(bad(format!("a newer kind of ext4 ({features:x})")));
            }
            image.kind = Kind::Ext4 { block: 1024 << log, per_group, inode, descriptor, first: u32_at(&head, 20) as u64, wide };
            image.root = 2;
        } else {
            return Err(bad("not a file system that is known here"));
        }
        Ok(image)
    }

    fn check(&self, at: u64, len: u64) -> io::Result<()> {
        if at > self.size || self.size - at < len { Err(bad("data outside of the image")) } else { Ok(()) }
    }

    fn read(&self, at: u64, len: usize) -> io::Result<Vec<u8>> {
        self.check(at, len as u64)?;
        let mut b = vec![0; len];
        self.file.read_exact_at(&mut b, at)?;
        Ok(b)
    }

    fn copy(&self, mut at: u64, mut len: u64, out: &mut dyn Write) -> io::Result<()> {
        // A file without blocks of its own names no place for them.
        if len == 0 { return Ok(()); }
        self.check(at, len)?;
        let mut b = vec![0; len.min(1 << 18) as usize];
        while len > 0 {
            let n = len.min(b.len() as u64) as usize;
            self.file.read_exact_at(&mut b[..n], at)?;
            out.write_all(&b[..n])?;
            (at, len) = (at + n as u64, len - n as u64);
        }
        Ok(())
    }

    fn node(&self, id: u64) -> io::Result<Node> {
        match self.kind {
            Kind::Erofs { meta } => {
                let at = id.checked_mul(32).and_then(|v| v.checked_add(meta)).ok_or_else(|| bad("a bad inode"))?;
                let h = self.read(at, 32)?;
                let format = u16_at(&h, 0);
                let long = format & 1 != 0;
                let extra = match u16_at(&h, 2) { 0 => 0, n => 12 + 4 * (n as u64 - 1) };
                let (size, links) = if long { (u64_at(&h, 8), u32_at(&self.read(at + 44, 4)?, 0)) } else { (u32_at(&h, 8) as u64, u16_at(&h, 6) as u32) };
                let (raw, body) = ((u32_at(&h, 16) as u64) << 12, at + if long { 64 } else { 32 } + extra);
                let data = match format >> 1 & 7 {
                    0 => Data::Plain { at: raw, tail: None },
                    2 => Data::Plain { at: raw, tail: Some(body) },
                    l @ (1 | 3) => Data::Packed { index: body, full: l == 1 },
                    l => return Err(bad(format!("a layout that is not known here ({l})"))),
                };
                Ok(Node { mode: u16_at(&h, 4) as u32, links, size, data })
            }
            Kind::Ext4 { block, per_group, inode, descriptor, first, wide } => {
                let n = id.checked_sub(1).ok_or_else(|| bad("a bad inode"))?;
                let d = self.read((first + 1) * block + n / per_group as u64 * descriptor, descriptor as usize)?;
                let table = u32_at(&d, 8) as u64 | if wide { (u32_at(&d, 40) as u64) << 32 } else { 0 };
                let at = table.checked_mul(block).and_then(|v| v.checked_add(n % per_group as u64 * inode)).ok_or_else(|| bad("a bad inode"))?;
                let h = self.read(at, 128)?;
                let (mode, flags) = (u16_at(&h, 0) as u32, u32_at(&h, 32));
                let size = u32_at(&h, 4) as u64 | if matches!(mode & 0o170000, REGULAR | DIR) { (u32_at(&h, 108) as u64) << 32 } else { 0 };
                let area = h[40..100].to_vec();
                let data = if mode & 0o170000 == LINK && size < 60 || flags & 0x1000_0000 != 0 {
                    if size > 60 { return Err(bad("a file inside its own description")); }
                    Data::Inline(area[..size as usize].to_vec())
                } else if flags & 0x8_0000 != 0 { Data::Extents(area) } else { return Err(bad("a file without extents")) };
                Ok(Node { mode, links: u16_at(&h, 26) as u32, size, data })
            }
        }
    }

    fn write(&self, node: &Node, out: &mut dyn Write) -> io::Result<()> {
        match &node.data {
            Data::Inline(b) => out.write_all(b),
            Data::Plain { at, tail } => {
                let rest = if tail.is_some() { node.size % BLOCK } else { 0 };
                self.copy(*at, node.size - rest, out)?;
                if let Some(t) = tail { self.copy(*t, rest, out)?; }
                Ok(())
            }
            Data::Packed { index, full } => self.packed(node.size, *index, *full, out),
            Data::Extents(list) => {
                let Kind::Ext4 { block, .. } = self.kind else { unreachable!() };
                let mut done = 0;
                self.extents(list, block, node.size, &mut done, out, 0)?;
                zeros(node.size - done, out)
            }
        }
    }

    fn all(&self, node: &Node, most: u64) -> io::Result<Vec<u8>> {
        if node.size > most { return Err(bad("larger than it can be")); }
        let mut b = Vec::with_capacity(node.size as usize);
        self.write(node, &mut b)?;
        Ok(b)
    }

    fn packed(&self, size: u64, index: u64, full: bool, out: &mut dyn Write) -> io::Result<()> {
        let head = index.next_multiple_of(8);
        let h = self.read(head, 8)?;
        let (advice, algorithm, cluster) = (u16_at(&h, 4), h[6], h[7]);
        if algorithm != 0 || cluster & 7 != 0 || advice & !1 != 0 { return Err(bad(format!("a kind of compression that is not known here ({advice:x} {algorithm:x} {cluster:x})"))); }
        let total = size.div_ceil(BLOCK);
        let base = head + if full { 16 } else { 8 };
        // The compact index has three parts: pairs of 4 bytes each up to a multiple of 32, then packs of 16 in 2 bytes each, then pairs again.
        let first = if full { 0 } else { ((32 - base % 32) / 4 % 8).min(total) };
        let middle = if !full && advice & 1 != 0 { (total - first) & !15 } else { 0 };
        let bytes = if full { total * 8 } else { first.next_multiple_of(2) * 4 + middle * 2 + (total - first - middle).next_multiple_of(2) * 4 };
        self.check(base, bytes)?;
        let table = self.read(base, bytes as usize)?;

        let mut plain = vec![0; 1 << 20];
        let mut piece: Option<(u64, u64, bool)> = None;
        let mut flush = |piece: Option<(u64, u64, bool)>, end: u64| -> io::Result<()> {
            let Some((start, block, stored)) = piece else { return Ok(()) };
            let len = end.min(size).saturating_sub(start) as usize;
            if len == 0 { return Ok(()); }
            let source = self.read(block << 12, BLOCK as usize)?;
            if stored { return out.write_all(source.get(..len).ok_or_else(|| bad("a plain piece that is too long"))?); }
            let target = plain.get_mut(..len).ok_or_else(|| bad("a piece that is too long"))?;
            let from = source.iter().position(|b| *b != 0).unwrap_or(source.len());
            if !lz4(&source[from..], target) { return Err(bad("a damaged piece")); }
            out.write_all(target)
        };
        for k in 0..total {
            let (kind, offset, block) = if full {
                let e = &table[k as usize * 8..][..8];
                (u16_at(e, 0) as u32 & 3, u16_at(e, 2) as u32, u32_at(e, 4))
            } else {
                let (from, k, width) = if k < first { (0, k, 4) } else if k < first + middle { (first * 4, k - first, 2) } else { (first * 4 + middle * 2, k - first - middle, 4) };
                let count = if width == 4 { 2 } else { 16 };
                let pack = &table[(from + k / count * count * width) as usize..][..(count * width) as usize];
                compact(pack, (k % count) as i32, if width == 4 { 16 } else { 14 })
            };
            match kind {
                2 => continue,
                0 | 1 if offset < BLOCK as u32 => {}
                _ => return Err(bad("a kind of piece that is not known here")),
            }
            let at = k * BLOCK + offset as u64;
            if piece.is_none() && at != 0 { return Err(bad("the start is missing")); }
            flush(piece, at)?;
            piece = Some((at, block as u64, kind == 0));
        }
        if size > 0 && piece.is_none() { return Err(bad("no pieces")); }
        flush(piece, size)
    }

    fn extents(&self, list: &[u8], block: u64, size: u64, done: &mut u64, out: &mut dyn Write, depth: u32) -> io::Result<()> {
        let (count, deeper) = (u16_at(list, 2) as usize, u16_at(list, 6));
        if u16_at(list, 0) != 0xf30a || 12 + 12 * count > list.len() || depth > 5 { return Err(bad("a damaged list of extents")); }
        for e in list[12..].chunks_exact(12).take(count) {
            let place = |hi: u16, lo: u32| ((hi as u64) << 32 | lo as u64).checked_mul(block).ok_or_else(|| bad("data outside of the image"));
            if deeper > 0 {
                let next = self.read(place(u16_at(e, 8), u32_at(e, 4))?, block as usize)?;
                self.extents(&next, block, size, done, out, depth + 1)?;
                continue;
            }
            let (from, mut blocks) = (u32_at(e, 0) as u64 * block, u16_at(e, 4) as u64);
            let unwritten = blocks > 32768;
            if unwritten { blocks -= 32768; }
            if from < *done { return Err(bad("extents out of order")); }
            if from >= size { return Ok(()); }
            let len = (blocks * block).min(size - from);
            zeros(from - *done, out)?;
            if unwritten { zeros(len, out)?; } else { self.copy(place(u16_at(e, 6), u32_at(e, 8))?, len, out)?; }
            *done = from + len;
        }
        Ok(())
    }

    /// Names and inodes of a folder, without "." and "..".
    fn folder(&self, node: &Node) -> io::Result<Vec<(Vec<u8>, u64)>> {
        if node.mode & 0o170000 != DIR { return Err(bad("not a folder")); }
        let b = self.all(node, 64 << 20)?;
        let damaged = || bad("a damaged folder");
        let mut out = vec![];
        match self.kind {
            Kind::Erofs { .. } => for p in b.chunks(BLOCK as usize) {
                if p.len() < 12 { return Err(damaged()); }
                let count = u16_at(p, 8) as usize / 12;
                if count == 0 || count * 12 > p.len() { return Err(damaged()); }
                for k in 0..count {
                    let from = u16_at(p, 12 * k + 8) as usize;
                    let to = if k + 1 < count { u16_at(p, 12 * k + 20) as usize } else { p.len() };
                    let name = p.get(from..to).ok_or_else(damaged)?;
                    out.push((name.split(|c| *c == 0).next().unwrap().to_vec(), u64_at(p, 12 * k)));
                }
            },
            Kind::Ext4 { block, .. } => for p in b.chunks(block as usize) {
                let mut at = 0;
                while at + 8 <= p.len() {
                    let (id, len, name) = (u32_at(p, at), u16_at(p, at + 4) as usize, p[at + 6] as usize);
                    if len < 8 || at + len > p.len() || name + 8 > len { return Err(damaged()); }
                    if id != 0 { out.push((p[at + 8..at + 8 + name].to_vec(), id as u64)); }
                    at += len;
                }
            },
        }
        out.retain(|(n, _)| n != b"." && n != b"..");
        if out.iter().any(|(n, _)| n.is_empty() || n.len() > 255 || n.contains(&b'/') || n.contains(&0)) { return Err(bad("a name that can not be")); }
        Ok(out)
    }
}

fn zeros(mut len: u64, out: &mut dyn Write) -> io::Result<()> {
    const ZERO: [u8; 65536] = [0; 65536];
    while len > 0 { let n = len.min(65536); out.write_all(&ZERO[..n as usize])?; len -= n; }
    Ok(())
}

/// One entry of a pack of the compact index: its kind, its offset and the block it lies in.
fn compact(pack: &[u8], at: i32, bits: usize) -> (u32, u32, u32) {
    let one = |q: i32| {
        let bit = bits * q as usize;
        let v = pack[bit / 8..].iter().take(4).rev().fold(0u32, |v, b| v << 8 | *b as u32) >> (bit % 8);
        (v >> 12 & 3, v & 4095)
    };
    let (kind, offset) = one(at);
    let mut block = u32_at(pack, pack.len() - 4).wrapping_add(1);
    let mut q = at;
    while q > 0 {
        q -= 1;
        let (k, back) = one(q);
        if k == 2 { q -= back as i32; }
        if q >= 0 { block = block.wrapping_add(1); }
    }
    (kind, offset, block)
}

/// Unpacks one lz4 block until `out` is full.
fn lz4(s: &[u8], out: &mut [u8]) -> bool {
    fn long(s: &[u8], i: &mut usize, n: usize) -> Option<usize> {
        let mut n = n;
        if n == 15 { loop { let c = *s.get(*i)?; *i += 1; n += c as usize; if c != 255 { break; } } }
        Some(n)
    }
    let (mut i, mut w) = (0, 0);
    let mut go = || -> Option<()> {
        while w < out.len() {
            let token = *s.get(i)?;
            i += 1;
            let literals = long(s, &mut i, token as usize >> 4)?;
            let n = literals.min(out.len() - w);
            out[w..w + n].copy_from_slice(s.get(i..i + n)?);
            (w, i) = (w + n, i + literals);
            if w == out.len() { break; }
            let back = u16::from_le_bytes(s.get(i..i + 2)?.try_into().ok()?) as usize;
            i += 2;
            if back == 0 || back > w { return None; }
            let n = (long(s, &mut i, token as usize & 15)? + 4).min(out.len() - w);
            if back >= n { out.copy_within(w - back..w - back + n, w); } else { for k in w..w + n { out[k] = out[k - back]; } }
            w += n;
        }
        Some(())
    };
    go().is_some()
}

/// What is left out: `path` is at or below one of `skip`, and no entry with a leading `!` keeps it.
fn skipped(skip: &[&str], path: &str) -> bool {
    let under = |a: &str, b: &str| b.strip_prefix(a).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    skip.iter().any(|s| !s.starts_with('!') && under(s, path)) && !skip.iter().filter_map(|s| s.strip_prefix('!')).any(|k| under(k, path) || under(path, k))
}

struct Job<'a> { image: Image<'a>, skip: &'a [&'a str], tell: &'a mut dyn FnMut(u64) -> bool, bytes: u64, seen: HashMap<u64, PathBuf> }

impl Job<'_> {
    fn folder(&mut self, node: &Node, to: &Path, inside: &str, depth: u32) -> io::Result<()> {
        if depth > 40 { return Err(bad("folders without end")); }
        match fs::create_dir(to) {
            // A link there could lead out of HarmonyOS' folder.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(to)?.is_dir() => {}
            r => r?,
        }
        for (name, id) in self.image.folder(node)? {
            let name = String::from_utf8(name).map_err(|_| bad("a name that can not be"))?;
            let path = format!("{inside}/{name}");
            if skipped(self.skip, &path) { continue; }
            self.entry(id, &to.join(&name), &path, depth).map_err(|e| if e.kind() == io::ErrorKind::InvalidData && !e.to_string().starts_with('/') { bad(format!("{path}: {e}")) } else { e })?;
        }
        fs::set_permissions(to, Permissions::from_mode(node.mode & 0o777 | 0o700))
    }

    fn entry(&mut self, id: u64, to: &Path, inside: &str, depth: u32) -> io::Result<()> {
        let node = self.image.node(id)?;
        if !(self.tell)(self.bytes) { return Err(io::ErrorKind::Interrupted.into()); }
        match node.mode & 0o170000 {
            DIR => self.folder(&node, to, inside, depth + 1),
            LINK => {
                let target = String::from_utf8(self.image.all(&node, 4096)?).map_err(|_| bad("a link that can not be"))?;
                // A link from the top would leave HarmonyOS' folder: it is told from where it lies.
                let target = match target.strip_prefix('/') {
                    Some(t) => { let t = t.trim_start_matches('/'); "../".repeat(inside.matches('/').count() - 1) + if t.is_empty() { "." } else { t } }
                    None => target,
                };
                let _ = fs::remove_file(to);
                symlink(target, to)
            }
            REGULAR => {
                if let Some(first) = self.seen.get(&id) {
                    let _ = fs::remove_file(to);
                    // Where Android allows no second name, it becomes a second file.
                    if fs::hard_link(first, to).is_ok() { return Ok(()); }
                }
                let _ = fs::remove_file(to);
                let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
                self.image.write(&node, &mut f)?;
                if f.metadata()?.len() != node.size { return Err(bad("another size than it should have")); }
                f.set_permissions(Permissions::from_mode(node.mode & 0o777 | 0o600))?;
                self.bytes += node.size;
                if node.links > 1 { self.seen.insert(id, to.into()); }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Unpacks `image` into `root`. `only` is a folder of the image to take with its contents; of what lies beside it, which
/// is HarmonyOS' "/", links come along, and folders empty. `place` is where it lies in HarmonyOS ("" or
/// "/vendor"), which its links need. `tell` hears how many bytes are written and stops the work by answering false.
pub fn unpack(image: &File, only: Option<&str>, place: &str, root: &Path, skip: &[&str], tell: &mut dyn FnMut(u64) -> bool) -> io::Result<u64> {
    let image = Image::open(image)?;
    let mut node = image.node(image.root)?;
    let mut inside = place.to_owned();
    let mut job = Job { image, skip, tell, bytes: 0, seen: HashMap::new() };
    if let Some(name) = only {
        let all = job.image.folder(&node)?;
        for (n, id) in all.iter().filter(|(n, _)| n != name.as_bytes()) {
            let n = std::str::from_utf8(n).map_err(|_| bad("a name that can not be"))?;
            match job.image.node(*id)?.mode & 0o170000 {
                DIR => if let Err(e) = fs::create_dir(root.join(n)) { if e.kind() != io::ErrorKind::AlreadyExists { return Err(e); } },
                LINK => job.entry(*id, &root.join(n), &format!("/{n}"), 0)?,
                _ => {}
            }
        }
        node = job.image.node(all.iter().find(|(n, _)| n == name.as_bytes()).ok_or_else(|| bad(format!("no folder {name}")))?.1)?;
        inside = format!("{inside}/{name}");
    }
    job.folder(&node, &root.join(inside.trim_start_matches('/')), &inside, 0)?;
    Ok(job.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// A tree with what makes images hard: packed and plain data, a tail, holes, links, a second name, many names.
    fn tree(at: &Path) {
        let d = at.join("system/etc/deep");
        fs::create_dir_all(&d).unwrap();
        fs::create_dir_all(at.join("system/ai/keep")).unwrap();
        fs::create_dir_all(at.join("data/inside")).unwrap();
        symlink("/system/etc", at.join("etc")).unwrap();
        fs::write(at.join("system/ai/model"), "left out").unwrap();
        fs::write(at.join("system/ai/keep/colour"), "kept").unwrap();
        fs::write(d.join("small"), "a few words").unwrap();
        fs::write(d.join("empty"), "").unwrap();
        fs::write(d.join("text"), (0..90_000).map(|i| format!("line {} of a text\n", i * 7919 % 1000)).collect::<String>()).unwrap();
        // Every length of the packed index, at every place it can begin.
        for i in 1..120 { fs::write(d.join(format!("{}{i}", "x".repeat(i % 7))), format!("{i} ").repeat(4096 * (1 + i % 24) / 3)).unwrap(); }
        let mut x = 1u32;
        fs::write(d.join("noise"), (0..300_001).map(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }).collect::<Vec<_>>()).unwrap();
        let hole = File::create(d.join("hole")).unwrap();
        hole.write_all_at(b"start", 0).unwrap();
        hole.write_all_at(b"end", 900_000).unwrap();
        for i in 0..400 { fs::write(d.join(format!("a_name_that_fills_the_folder_{i}")), i.to_string()).unwrap(); }
        symlink("/system/etc/deep/small", at.join("system/from_top")).unwrap();
        symlink("etc/deep", at.join("system/near")).unwrap();
        fs::hard_link(d.join("text"), at.join("system/second_name")).unwrap();
        fs::set_permissions(d.join("small"), Permissions::from_mode(0o755)).unwrap();
    }

    fn same(a: &Path, b: &Path) {
        for e in fs::read_dir(a).unwrap().map(Result::unwrap) {
            let (x, y) = (e.path(), b.join(e.file_name()));
            if x.ends_with("ai/model") { assert!(!y.exists()); continue; }
            let kind = e.file_type().unwrap();
            if kind.is_dir() { same(&x, &y); continue; }
            if !kind.is_symlink() { assert_eq!(x.metadata().unwrap().permissions().mode() | 0o600, y.metadata().unwrap().permissions().mode(), "{y:?}"); }
            if !x.ends_with("from_top") { assert!(fs::read(&x).ok() == fs::read(&y).ok(), "{y:?} differs"); }
        }
    }

    #[test]
    fn images_give_their_files_back() {
        let t = std::env::temp_dir().join(format!("harmou-image-{}", std::process::id()));
        let (source, image) = (t.join("source"), t.join("image"));
        tree(&source);
        let s = |p: &Path| p.to_str().unwrap().to_owned();
        let erofs = |more: &[&str]| { let mut c = Command::new("mkfs.erofs"); c.args(more).arg(s(&image)).arg(s(&source)); c };
        let mut ext4 = Command::new("mke2fs");
        ext4.args(["-q", "-t", "ext4", "-O", "^has_journal", "-d", &s(&source), &s(&image), "16M"]);
        for (name, mut make) in [("plain", erofs(&[])), ("lz4", erofs(&["-zlz4"])), ("old index", erofs(&["-zlz4", "-Elegacy-compress"])), ("ext4", ext4)] {
            let _ = fs::remove_file(&image);
            match make.output() {
                Ok(o) => assert!(o.status.success(), "{name}: {}", String::from_utf8_lossy(&o.stderr)),
                Err(e) if std::env::var_os("CI").is_none() => { eprintln!("{name} not tested: {e}"); continue; }
                Err(e) => panic!("{name}: {e}"),
            }
            let out = t.join("out");
            let _ = fs::remove_dir_all(&out);
            fs::create_dir(&out).unwrap();
            let file = File::open(&image).unwrap();
            unpack(&file, Some("system"), "", &out, &["/system/ai", "!/system/ai/keep"], &mut |_| true).unwrap_or_else(|e| panic!("{name}: {e}"));
            same(&source.join("system"), &out.join("system"));
            assert_eq!(fs::read_link(out.join("system/from_top")).unwrap(), Path::new("../system/etc/deep/small"));
            assert_eq!(fs::read(out.join("etc/deep/small")).unwrap(), b"a few words");
            assert_eq!(fs::read_dir(out.join("data")).unwrap().count(), 0);
            assert_eq!(fs::read(out.join("system/from_top")).unwrap(), b"a few words");
            // Any damage ends in an error or in other bytes, never in a crash.
            let good = fs::read(&image).unwrap();
            for i in 0..150 {
                let mut b = good.clone();
                let at = (i * 2_654_435_761usize) % b.len().min(400_000);
                for x in &mut b[at..][..8] { *x = !*x; }
                fs::write(&image, &b).unwrap();
                let _ = fs::remove_dir_all(&out);
                fs::create_dir(&out).unwrap();
                let _ = unpack(&File::open(&image).unwrap(), Some("system"), "", &out, &[], &mut |b| b < 50 << 20);
            }
        }
        fs::remove_dir_all(&t).unwrap();
    }
}
