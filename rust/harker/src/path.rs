//! HarmonyOS' "/" is a folder of the app. This finds where one of its paths lies, and follows links as its kernel would:
//! a link from the top starts at that folder, and ".." ends there.

pub const MAX: usize = 4096;
pub const ENOENT: i32 = 2;
pub const ENAMETOOLONG: i32 = 36;
pub const ELOOP: i32 = 40;

/// A path of bytes without a zero at its end.
pub struct Buf { b: [u8; MAX], n: usize }

impl Buf {
    pub const fn new() -> Self { Buf { b: [0; MAX], n: 0 } }
    pub fn get(&self) -> &[u8] { &self.b[..self.n] }
    pub fn cut(&mut self, n: usize) { self.n = self.n.min(n); }
    pub fn add(&mut self, s: &[u8]) -> Result<(), i32> {
        // One byte stays free for the zero.
        if s.len() >= MAX - self.n { return Err(ENAMETOOLONG); }
        self.b[self.n..][..s.len()].copy_from_slice(s);
        self.n += s.len();
        Ok(())
    }
    /// With a zero behind it, for the kernel.
    pub fn zero(&mut self) -> *const u8 { self.b[self.n] = 0; self.b.as_ptr() }
    pub fn room(&mut self) -> &mut [u8; MAX] { &mut self.b }
    pub fn set_len(&mut self, n: usize) { self.n = n.min(MAX - 1); }
}

impl Default for Buf { fn default() -> Self { Self::new() } }

/// Android's own files that HarmonyOS' programs use as they are.
fn from_host(path: &[u8]) -> bool {
    path == b"/proc" || path.strip_prefix(b"/dev/").is_some_and(|n| matches!(n, b"null" | b"zero" | b"full" | b"random" | b"urandom" | b"tty" | b"ptmx" | b"pts" | b"fd" | b"stdin" | b"stdout" | b"stderr" | b"kgsl-3d0" | b"mali0"))
}

/// Puts into `out` where `path` lies for the host. A path that does not begin with "/" is meant from `base`, a path of
/// HarmonyOS. `last`: whether a link at the very end is followed too. `link` reads a link of the host: how long it is, if it is one.
/// `rest` is room to work in.
pub fn resolve(root: &[u8], base: &[u8], path: &[u8], last: bool, out: &mut Buf, rest: &mut Buf, link: &mut dyn FnMut(*const u8, &mut [u8; MAX]) -> Option<usize>) -> Result<(), i32> {
    if path.is_empty() { return Err(ENOENT); }
    out.cut(0);
    out.add(root)?;
    // What is still to go lies at the end of `rest`, so that a link's target can be put before it.
    let mut from = MAX;
    let mut before = |rest: &mut Buf, s: &[u8]| -> Result<usize, i32> {
        from = from.checked_sub(s.len() + 1).ok_or(ENAMETOOLONG)?;
        rest.b[from..][..s.len()].copy_from_slice(s);
        rest.b[from + s.len()] = b'/';
        Ok(from)
    };
    let folder = path.ends_with(b"/");
    let mut at = before(rest, path)?;
    if path[0] != b'/' { at = before(rest, base)?; }
    let mut links = 0;
    loop {
        while at < MAX && rest.b[at] == b'/' { at += 1; }
        if at == MAX { break; }
        let end = at + rest.b[at..].iter().position(|c| *c == b'/').unwrap_or(MAX - at);
        let (name, next) = (at..end, end);
        let ends = rest.b[next..].iter().all(|c| *c == b'/');
        if rest.b[name.clone()] == *b"." { at = next; continue; }
        if rest.b[name.clone()] == *b".." {
            if out.n > root.len() { out.n = out.b[..out.n].iter().rposition(|c| *c == b'/').unwrap_or(0).max(root.len()); }
            at = next;
            continue;
        }
        let parent = out.n;
        out.add(b"/")?;
        out.add(&rest.b[name])?;
        at = next;
        if from_host(&out.b[root.len()..out.n]) {
            // The host's kernel does the rest.
            let n = out.n;
            out.b.copy_within(root.len()..n, 0);
            out.n = n - root.len();
            if !ends {
                let tail = MAX - rest.b[at..].iter().rev().take_while(|c| **c == b'/').count();
                out.add(&rest.b[at..tail])?;
            }
            return Ok(());
        }
        if ends && !last && !folder { break; }
        let mut target = [0; MAX];
        if let Some(n) = link(out.zero(), &mut target) {
            links += 1;
            if links > 40 { return Err(ELOOP); }
            if n == 0 { return Err(ENOENT); }
            out.n = if target[0] == b'/' { root.len() } else { parent };
            at = at.checked_sub(n + 1).ok_or(ENAMETOOLONG)?;
            rest.b[at..][..n].copy_from_slice(&target[..n]);
            rest.b[at + n] = b'/';
        }
    }
    if out.n == 0 { out.add(b"/")?; }
    Ok(())
}

/// The path that HarmonyOS knows for one of the host's, if it lies in `root`.
pub fn inside<'a>(root: &[u8], host: &'a [u8]) -> Option<&'a [u8]> {
    match host.strip_prefix(root)? { b"" => Some(b"/"), p if p[0] == b'/' => Some(p), _ => None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: &str, path: &str, last: bool) -> Result<String, i32> {
        let links = [("/r/bin", "/system/bin"), ("/r/system/etc", "../vendor/etc/"), ("/r/loop", "loop"), ("/r/out", "../../../../secret"), ("/r/d/null", "/dev/null"), ("/r/me", "/proc/self/x"), ("/r/system/bin/sh", "toybox")];
        let (mut out, mut rest) = (Buf::new(), Buf::new());
        resolve(b"/r", base.as_bytes(), path.as_bytes(), last, &mut out, &mut rest, &mut |p, to| {
            let p = unsafe { std::ffi::CStr::from_ptr(p.cast()) }.to_str().unwrap();
            let t = links.iter().find(|l| l.0 == p)?.1;
            to[..t.len()].copy_from_slice(t.as_bytes());
            Some(t.len())
        })?;
        Ok(String::from_utf8(out.get().to_vec()).unwrap())
    }

    #[test]
    fn paths_stay_in_their_folder() {
        for (base, path, last, want) in [
            ("/", "/", true, "/r"),
            ("/", "/etc/name", true, "/r/etc/name"),
            ("/a/b", "c/./../d", true, "/r/a/b/d"),
            ("/a", "../../../x", true, "/r/x"),
            ("/", "/bin/sh", true, "/r/system/bin/toybox"),
            ("/", "/bin/sh", false, "/r/system/bin/sh"),
            ("/", "/bin", false, "/r/bin"),
            ("/", "/bin/", false, "/r/system/bin"),
            ("/", "/system/etc/init.cfg", true, "/r/vendor/etc/init.cfg"),
            ("/", "/out", true, "/r/secret"),
            ("/", "/dev/null", true, "/dev/null"),
            ("/", "/dev/pts/3", true, "/dev/pts/3"),
            ("/", "/dev/binder", true, "/r/dev/binder"),
            ("/", "/dev/kgsl-3d0", true, "/dev/kgsl-3d0"),
            ("/", "/d/null", true, "/dev/null"),
            ("/", "/me", true, "/proc/self/x"),
            ("/proc", "self/maps", true, "/proc/self/maps"),
            ("/", "/process", true, "/r/process"),
        ] { assert_eq!(at(base, path, last).as_deref(), Ok(want), "{path}"); }
        assert_eq!(at("/", "/loop", true), Err(ELOOP));
        assert_eq!(at("/", "", true), Err(ENOENT));
        assert_eq!(at("/", &"/long".repeat(900), true), Err(ENAMETOOLONG));
        assert_eq!(inside(b"/r", b"/r/a"), Some(&b"/a"[..]));
        assert_eq!(inside(b"/r", b"/r"), Some(&b"/"[..]));
        assert_eq!(inside(b"/r", b"/root"), None);
    }
}
