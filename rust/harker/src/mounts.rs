//! What is mounted where. An app of Android can mount nothing, so each process of HarmonyOS has a table: a path belongs to
//! the latest mount above it. Only folders and files shown a second time elsewhere count; all else lies in HarmonyOS' "/" already.

use crate::path::{Buf, ENAMETOOLONG};
use core::sync::atomic::{AtomicU32, Ordering::*};

const MOST: usize = 640;
const TEXT: usize = 112 << 10;

/// Where its two paths begin in the text, and how long they are. Without a target it is gone.
#[repr(C)]
#[derive(Clone, Copy)]
struct Mount { at: u32, target: u16, source: u16 }

/// All zeroes is an empty one.
#[repr(C)]
pub struct Table {
    /// Whether a process has it for itself.
    pub own: u32,
    n: AtomicU32, used: u32, root_len: u32, root: [u8; 512], mounts: [Mount; MOST], text: [u8; TEXT],
}

/// What of `path` comes after the folder `above`, if it lies there.
fn below<'a>(path: &'a [u8], above: &[u8]) -> Option<&'a [u8]> {
    if above == b"/" { return Some(if path == b"/" { b"" } else { path }); }
    path.strip_prefix(above).filter(|r| r.is_empty() || r[0] == b'/')
}

fn join(out: &mut Buf, a: &[u8], b: &[u8]) -> Result<(), i32> {
    out.cut(0);
    out.add(if a == b"/" && !b.is_empty() { b"" } else { a })?;
    out.add(b)
}

impl Table {
    /// What comes before the text.
    pub const HEAD: usize = size_of::<Table>() - TEXT;
    fn paths(&self, i: usize) -> (&[u8], &[u8]) {
        let m = self.mounts[i];
        let (at, t, s) = (m.at as usize, m.target as usize, m.source as usize);
        (&self.text[at..at + t], &self.text[at + t..at + t + s])
    }
    fn len(&self) -> usize { self.n.load(Acquire) as usize }
    pub fn is_empty(&self) -> bool { self.len() == 0 && self.root_len == 0 }
    pub fn root(&self) -> &[u8] { &self.root[..self.root_len as usize] }

    /// How many bytes of it are in use, from its start; the rest need not be copied.
    pub fn size(&self) -> usize { Self::HEAD + self.used as usize }

    /// Where something lies. `path` and the answer are whole paths without links; the answer ignores this table.
    pub fn cover(&self, path: &[u8], out: &mut Buf) -> Result<(), i32> {
        for i in (0..self.len()).rev() {
            let m = self.mounts[i];
            if m.target == 0 || m.target as usize > path.len() { continue; }
            let (target, source) = self.paths(i);
            if let Some(more) = below(path, target) { return join(out, source, more); }
        }
        join(out, path, b"")
    }

    /// The path by which this process reaches what lies at `place`.
    pub fn back(&self, place: &[u8], out: &mut Buf, room: &mut Buf) -> Result<(), i32> {
        let mut best = None;
        for i in (0..self.len()).rev() {
            if self.mounts[i].target == 0 { continue; }
            let (target, source) = self.paths(i);
            if best.is_some_and(|b: usize| self.paths(b).1.len() >= source.len()) { continue; }
            let Some(more) = below(place, source) else { continue };
            // Something mounted later may hide it.
            if below(target, self.root()).is_none() && self.root_len > 0 { continue; }
            join(out, target, more)?;
            self.cover(out.get(), room)?;
            if room.get() == place { best = Some(i); }
        }
        let whole: (&[u8], &[u8]) = match best { Some(i) => { let (t, s) = self.paths(i); (t, below(place, s).unwrap_or(b"")) } None => (place, b"") };
        join(room, whole.0, whole.1)?;
        let seen = if self.root_len > 0 { below(room.get(), self.root()).unwrap_or(room.get()) } else { room.get() };
        out.cut(0);
        out.add(if seen.is_empty() { b"/" } else { seen })
    }

    fn put(&mut self, target: &[&[u8]], source: &[u8]) -> Result<(), i32> {
        let n = self.len();
        let t = target.iter().map(|t| t.len()).sum::<usize>();
        let at = self.used as usize;
        if n == MOST || at + t + source.len() > TEXT || t == 0 { return Err(ENAMETOOLONG); }
        let mut to = at;
        for p in target.iter().chain([&source]) { self.text[to..][..p.len()].copy_from_slice(p); to += p.len(); }
        self.mounts[n] = Mount { at: at as u32, target: t as u16, source: source.len() as u16 };
        self.used = to as u32;
        self.n.store(n as u32 + 1, Release);
        Ok(())
    }

    /// From now on what `from` shows is at `target` too; `all`: with what is mounted below it.
    pub fn mount(&mut self, from: &[u8], target: &[u8], all: bool, room: &mut Buf) -> Result<(), i32> {
        self.cover(from, room)?;
        if room.get() == target { return Ok(()); }
        let n = self.len();
        self.put(&[target], room.get())?;
        for i in 0..if all { n } else { 0 } {
            if self.mounts[i].target == 0 { continue; }
            let (t, s) = self.paths(i);
            let Some(more) = below(t, from).filter(|m| !m.is_empty()) else { continue };
            room.cut(0);
            room.add(more)?;
            let more_len = more.len();
            room.add(s)?;
            let (more, s) = room.get().split_at(more_len);
            self.put(&[if target == b"/" { b"" } else { target }, more], s)?;
        }
        Ok(())
    }

    /// Takes away what was mounted last at `target`. Whether there was something.
    pub fn unmount(&mut self, target: &[u8]) -> bool {
        let found = (0..self.len()).rev().find(|i| self.mounts[*i].target != 0 && self.paths(*i).0 == target);
        if let Some(i) = found { self.mounts[i].target = 0; }
        found.is_some()
    }

    /// `root` is this process' "/" from now on.
    pub fn enter(&mut self, root: &[u8]) -> Result<(), i32> {
        let root = if root == b"/" { b"" } else { root };
        self.root.get_mut(..root.len()).ok_or(ENAMETOOLONG)?.copy_from_slice(root);
        self.root_len = root.len() as u32;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox() {
        let mut t: Box<Table> = unsafe { Box::new_zeroed().assume_init() };
        let (mut out, mut room) = (Buf::new(), Buf::new());
        let mut at = |t: &Table, p: &str| { t.cover(p.as_bytes(), &mut out).unwrap(); String::from_utf8(out.get().to_vec()).unwrap() };
        assert!(t.is_empty());
        assert_eq!(at(&t, "/a/b"), "/a/b");
        // As HarmonyOS makes one for an app.
        t.mount(b"/system", b"/box/app/system", true, &mut room).unwrap();
        t.mount(b"/data/app/one", b"/box/app/data/bundle", true, &mut room).unwrap();
        t.mount(b"/vendor/lib", b"/box/app/system/lib", true, &mut room).unwrap();
        assert_eq!(at(&t, "/box/app/system/bin/sh"), "/system/bin/sh");
        assert_eq!(at(&t, "/box/app/systems"), "/box/app/systems");
        assert_eq!(at(&t, "/box/app/system/lib/x"), "/vendor/lib/x");
        // What lies below comes along, if asked.
        t.mount(b"/box/app", b"/two", true, &mut room).unwrap();
        t.mount(b"/box/app", b"/three", false, &mut room).unwrap();
        assert_eq!(at(&t, "/two/system/lib/x"), "/vendor/lib/x");
        assert_eq!(at(&t, "/three/system/lib/x"), "/box/app/system/lib/x");
        // A mount out of what is mounted leads to where that lies.
        t.mount(b"/box/app/data/bundle", b"/box/app/data/again", true, &mut room).unwrap();
        assert_eq!(at(&t, "/box/app/data/again/f"), "/data/app/one/f");
        t.enter(b"/box/app").unwrap();
        for (place, seen) in [("/data/app/one/x", "/data/bundle/x"), ("/system/bin", "/system/bin"), ("/box/app", "/"), ("/box/app/tmp", "/tmp"), ("/vendor/lib", "/system/lib"), ("/other", "/other")] {
            let mut out = Buf::new();
            t.back(place.as_bytes(), &mut out, &mut room).unwrap();
            let got = String::from_utf8(out.get().to_vec()).unwrap();
            assert!(got == seen || got == "/data/again/x" && place.starts_with("/data"), "{place}: {got}");
        }
        assert!(t.unmount(b"/box/app/system/lib"));
        assert!(!t.unmount(b"/box/app/system/lib"));
        assert_eq!(at(&t, "/box/app/system/lib/x"), "/system/lib/x");
        t.mount(b"/new", b"/", true, &mut room).unwrap();
        assert_eq!(at(&t, "/x"), "/new/x");
    }
}
