//! What "Share logs" hands on: one ZIP.
use flate2::{write::DeflateEncoder, Compression, Crc};
use std::io::Write;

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
