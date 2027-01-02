//! What "Share logs" hands on: one ZIP.
use flate2::{write::DeflateEncoder, Compression, Crc};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

/// Init registers names before starting services. Only a parameter service write signals progress.
pub fn guest_parameter_set(log: &str, name: &str) -> bool {
    log.match_indices("key: ").any(|(at, prefix)| {
        log[at + prefix.len()..].strip_prefix(name)
            .is_some_and(|tail| tail.starts_with(|c: char| c.is_whitespace() || c == '[' || c == '<'))
    })
}

/// Keep the guest's display and launcher events even if a line contains
/// invalid UTF-8. The input is already bounded by the caller.
pub fn filter_guest_trace(input: impl Read) -> Vec<u8> {
    const TAGS: &[&[u8]] = &[
        b"/mshvk:", b"/skia:", b"/HwStartupGuide:", b"/HCODEC:", b"/Harmou:",
        b"/render_service/", b"/composer_host/", b"/com.ohos.sceneboard/",
        b"/accountmgr/", b"/appspawn/APPSPAWN:", b"bootevent.launcher.ready",
        b"bootevent.account.ready", b"bootevent.bms.main.bundles.ready",
    ];
    let mut output = Vec::new();
    let mut input = BufReader::new(input);
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line).is_ok_and(|len| len > 0) {
        if TAGS.iter().any(|tag| line.windows(tag.len()).any(|window| window == *tag)) {
            output.extend_from_slice(&line);
        }
        line.clear();
    }
    cap_trace(output)
}

fn cap_trace(mut output: Vec<u8>) -> Vec<u8> {
    const LIMIT: usize = 256 * 1024;
    if output.len() > LIMIT {
        let start = output.len() - LIMIT;
        let cut = output[start..].iter().position(|&b| b == b'\n').map_or(output.len(), |n| start + n + 1);
        output.drain(..cut);
    }
    output
}

/// Read recent Huawei HiLog rotations when the live socket has no matching graphics entries.
pub fn guest_graphics_from_disk(root: &Path) -> Vec<u8> {
    let mut logs: Vec<_> = std::fs::read_dir(root.join("data/log/hilog")).into_iter().flatten().flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|ty| ty.is_file())
                && entry.file_name().to_str().is_some_and(|n| n.starts_with("hilog.") && n.ends_with(".gz"))
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    logs.sort_unstable();
    let mut output = Vec::new();
    for (_, path) in logs.iter().rev().take(4).rev() {
        let Ok(file) = std::fs::File::open(path) else { continue };
        let gzip = flate2::read::MultiGzDecoder::new(file).take(4 << 20);
        output.extend_from_slice(&filter_guest_trace(gzip));
    }
    cap_trace(output)
}

/// HarmonyOS' own log with nothing left out, oldest first, then its newest reports of programs that crashed or hung.
pub fn guest_reports(root: &Path) -> Vec<u8> {
    fn newest(dir: &Path, most: usize) -> Vec<std::path::PathBuf> {
        let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        all.sort_unstable();
        all.drain(..all.len().saturating_sub(most));
        all.into_iter().map(|(_, p)| p).collect()
    }
    let mut out = Vec::new();
    for p in newest(&root.join("data/log/hilog"), 6) {
        let Ok(f) = std::fs::File::open(&p) else { continue };
        out.extend(format!("\n== {}\n", p.display()).bytes());
        let _ = if p.extension().is_some_and(|e| e == "gz") { flate2::read::MultiGzDecoder::new(f).take(16 << 20).read_to_end(&mut out) } else { f.take(4 << 20).read_to_end(&mut out) };
    }
    out = tail(out);
    for dir in ["data/log/eventlog/freeze", "data/log/faultlog/temp", "data/log/faultlog/faultlogger"] {
        for p in newest(&root.join(dir), 12) {
            let Ok(f) = std::fs::File::open(&p) else { continue };
            out.extend(format!("\n== {}\n", p.display()).bytes());
            let _ = f.take(64 << 10).read_to_end(&mut out);
        }
    }
    out
}

/// The last part of a log, as long logs say at their end what went wrong.
pub fn tail(mut b: Vec<u8>) -> Vec<u8> {
    const MOST: usize = 8 << 20;
    if b.len() > MOST { b.drain(..b.len() - MOST); }
    b
}

pub fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut table) = (vec![], vec![]);
    for (name, data) in files {
        let mut crc = Crc::new();
        crc.update(data);
        let mut z = DeflateEncoder::new(vec![], Compression::default());
        let packed = z.write_all(data).and_then(|_| z.finish()).expect("memory takes every write");
        // Version, no flags, deflate, no time; the sum and both sizes; the name's length, nothing extra.
        let mut head = [20u16, 0, 8, 0, 0x21].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        for v in [crc.sum(), packed.len() as u32, data.len() as u32] { head.extend(v.to_le_bytes()); }
        head.extend([(name.len() as u16).to_le_bytes(), [0, 0]].concat());
        table.extend([b"PK\x01\x02\x14\0", &head[..], &[0; 10], &(out.len() as u32).to_le_bytes(), name.as_bytes()].concat());
        out.extend([b"PK\x03\x04", &head[..], name.as_bytes(), &packed].concat());
    }
    let (at, count) = ((out.len() as u32).to_le_bytes(), (files.len() as u16).to_le_bytes());
    let len = (table.len() as u32).to_le_bytes();
    out.extend(table);
    out.extend([b"PK\x05\x06\0\0\0\0", &count[..], &count, &len, &at, &[0, 0]].concat());
    out
}

#[cfg(test)]
mod tests {
    use super::{Compression, Write};
    #[test]
    fn only_actual_parameter_writes_report_launcher_ready() {
        let key = "bootevent.launcher.ready";
        assert!(!super::guest_parameter_set("ServiceLaunch name: bootevent.launcher.ready", key));
        assert!(!super::guest_parameter_set("key: bootevent.launcher.ready.other", key));
        assert!(!super::guest_parameter_set("key: bootevent.launcher.ready", key));
        assert!(super::guest_parameter_set("Handle set param msgId 7 pid 130 key: bootevent.launcher.ready[pid=1]", key));
    }

    #[test]
    fn filters_persisted_guest_graphics_logs() {
        let root = std::env::temp_dir().join(format!("harmou-hilog-{}", std::process::id()));
        let dir = root.join("data/log/hilog");
        std::fs::create_dir_all(&dir).unwrap();
        let file = std::fs::File::create(dir.join("hilog.001.test.gz")).unwrap();
        let mut gzip = flate2::write::GzEncoder::new(file, Compression::default());
        gzip.write_all(b"render_service/mshvk: test graphics\nother/Tag: unrelated\n").unwrap();
        gzip.finish().unwrap();
        let observed = super::guest_graphics_from_disk(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(observed, b"render_service/mshvk: test graphics\n");
    }

    #[test]
    fn reports_hold_the_whole_log_and_the_crashes() {
        let root = std::env::temp_dir().join(format!("harmou-reports-{}", std::process::id()));
        for (name, text) in [("data/log/hilog/hilog.txt", "foundation: gone\n"), ("data/log/faultlog/temp/cppcrash-1-2", "Reason: SIGSEGV\n")] {
            let p = root.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let all = String::from_utf8(super::guest_reports(&root)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(all.find("foundation: gone").unwrap() < all.find("Reason: SIGSEGV").unwrap());
        assert!(super::guest_reports(&root).is_empty());
    }

    #[test]
    fn a_common_tool_reads_the_zip() {
        let p = std::env::temp_dir().join(format!("harmou-logs-{}.zip", std::process::id()));
        std::fs::write(&p, super::zip(&[("device.txt", b"a phone".to_vec()), ("harmou.log", b"line\n".repeat(5000)), ("empty.log", vec![])])).unwrap();
        let run = |a: &[&str]| std::process::Command::new("unzip").args(a).arg(&p).output();
        if let Ok(o) = run(&["-tq"]) {
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
            let o = std::process::Command::new("unzip").arg("-p").arg(&p).arg("harmou.log").output().unwrap();
            assert_eq!(o.stdout.len(), 25000);
        }
        std::fs::remove_file(p).unwrap();
    }
}
