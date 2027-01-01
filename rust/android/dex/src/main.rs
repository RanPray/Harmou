//! Writes the APK's `classes.dex`. Android gives the answer of its file picker only to a method of a class of the app,
//! so there has to be one. It holds no code but the call of its parent's constructor; the method is native, in Rust:
//!
//!     public class HarmouActivity extends NativeActivity {
//!         protected native void onActivityResult(int request, int result, Intent data);
//!     }
use sha1::{Digest, Sha1};

fn main() {
    let out = std::env::args().nth(1).expect("the file to write");
    std::fs::write(out, dex()).expect("writing the dex file");
}

fn dex() -> Vec<u8> {
    let w = |v: u32| v.to_le_bytes();
    let h = |v: u16| v.to_le_bytes();
    // Sorted, as the format wants it; the numbers below are places in these lists.
    let strings = ["<init>", "I", "Landroid/app/NativeActivity;", "Landroid/content/Intent;", "Lapp/harmou/android/HarmouActivity;", "V", "VIIL", "onActivityResult"];
    let types = [1, 2, 3, 4, 5]; // int, NativeActivity, Intent, HarmouActivity, void
    let (string_ids, type_ids) = (0x70, 0x70 + 4 * strings.len() as u32);
    let proto_ids = type_ids + 4 * types.len() as u32;
    let method_ids = proto_ids + 2 * 12;
    let class_defs = method_ids + 3 * 8;
    let data = class_defs + 32;
    let arguments = data; // int, int, Intent
    let code = arguments + 12;
    let class_data = code + 24;
    let mut body: Vec<u8> = [&w(3)[..], &h(0), &h(0), &h(2), &h(0)].concat();
    // One register, one argument, one passed on: invoke-direct {v0} NativeActivity.<init>; return-void
    body.extend([&h(1)[..], &h(1), &h(1), &h(0), &w(0), &w(4), &h(0x1070), &h(0), &h(0), &h(0x0e)].concat());
    let uleb = |mut v: u32| { let mut o = vec![]; loop { let b = v as u8 & 0x7f; v >>= 7; if v == 0 { o.push(b); return o; } o.push(b | 0x80); } };
    // No fields, one constructor (public), one virtual method (protected native).
    for v in [0, 0, 1, 1, 1, 0x10001, code, 2, 0x104, 0] { body.extend(uleb(v)); }
    let string_data = data + body.len() as u32;
    let mut places = vec![];
    for s in strings { places.push(data + body.len() as u32); body.push(s.len() as u8); body.extend(s.as_bytes()); body.push(0); }
    while body.len() % 4 != 0 { body.push(0); }
    let map = data + body.len() as u32;
    let parts = [(0, 1, 0), (1, strings.len() as u32, string_ids), (2, types.len() as u32, type_ids), (3, 2, proto_ids), (5, 3, method_ids), (6, 1, class_defs),
        (0x1001, 1, arguments), (0x2001, 1, code), (0x2000, 1, class_data), (0x2002, strings.len() as u32, string_data), (0x1000, 1, map)];
    body.extend(w(parts.len() as u32));
    for (kind, count, at) in parts { body.extend([w(kind), w(count), w(at)].concat()); }

    let mut ids: Vec<u8> = places.into_iter().chain(types).flat_map(w).collect();
    ids.extend([5, 4, 0, 6, 4, arguments].into_iter().flat_map(w)); // ()V and (IILIntent;)V
    for (class, proto, name) in [(1, 0, 0), (3, 0, 0), (3, 1, 7)] { ids.extend([&h(class)[..], &h(proto), &w(name)].concat()); }
    ids.extend([3, 1, 1, 0, u32::MAX, 0, class_data, 0].into_iter().flat_map(w));

    let size = data + body.len() as u32;
    let head: Vec<u8> = [size, 0x70, 0x1234_5678, 0, 0, map, strings.len() as u32, string_ids, types.len() as u32, type_ids, 2, proto_ids, 0, 0, 3, method_ids, 1, class_defs, size - data, data].into_iter().flat_map(w).collect();
    let rest = [head, ids, body].concat();
    let signed = [&Sha1::digest(&rest)[..], &rest].concat();
    let (a, b) = signed.iter().fold((1u32, 0u32), |(a, b), x| { let a = (a + *x as u32) % 65521; (a, (b + a) % 65521) });
    [b"dex\n035\0", &w(b << 16 | a)[..], &signed].concat()
}
